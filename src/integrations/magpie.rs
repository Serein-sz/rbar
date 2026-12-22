//! Magpie（yetone/magpie）本地网关状态、配额缓存与实时请求流。

use cpui::Waker;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

const DEFAULT_ADDR: &str = "127.0.0.1:3425";
const FAST_INTERVAL: Duration = Duration::from_secs(2);
const USAGE_INTERVAL: Duration = Duration::from_secs(5);
const QUOTA_INTERVAL: Duration = Duration::from_secs(30);
const LATEST_INTERVAL: Duration = Duration::from_secs(30);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(4);
const STREAM_TIMEOUT: Duration = Duration::from_secs(40);
const STREAM_RETRY: Duration = Duration::from_secs(2);

/// 剩余配额不高于该值时进入提醒状态。
pub const WARNING_REMAINING: f32 = 20.;
/// 剩余配额不高于该值时进入严重提醒状态。
pub const CRITICAL_REMAINING: f32 = 10.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum QuotaLevel {
    #[default]
    Normal,
    Warning,
    Critical,
}

impl QuotaLevel {
    pub fn from_remaining(remaining: f32) -> Self {
        if remaining <= CRITICAL_REMAINING {
            Self::Critical
        } else if remaining <= WARNING_REMAINING {
            Self::Warning
        } else {
            Self::Normal
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Today {
    pub calls: u64,
    pub errors: u64,
    pub cost: f64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Active {
    pub requests: u64,
    pub tools: u64,
    pub waiting: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LatestRequest {
    pub agent: String,
    pub model: String,
    pub provider: String,
    pub status: Option<u16>,
    pub ms: Option<u64>,
    pub cost: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuotaWindow {
    pub name: String,
    pub used: f32,
    pub remaining: f32,
    pub reset_at: Option<i64>,
}

impl QuotaWindow {
    /// 重置时间已过时视为恢复满额，避免把过期缓存继续标成告急。
    pub fn remaining_at(&self, now: i64) -> f32 {
        if self.reset_at.is_some_and(|reset| reset <= now) {
            100.
        } else {
            self.remaining.clamp(0., 100.)
        }
    }

    pub fn level_at(&self, now: i64) -> QuotaLevel {
        QuotaLevel::from_remaining(self.remaining_at(now))
    }

    pub fn reset_text(&self, now: i64) -> Option<String> {
        self.reset_at
            .map(|reset| format_remaining(reset.saturating_sub(now)))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuotaCard {
    pub provider: String,
    pub name: String,
    pub kind: String,
    pub plan: Option<String>,
    pub balance: Option<String>,
    pub windows: Vec<QuotaWindow>,
    pub resets: u32,
}

impl QuotaCard {
    pub fn title(&self) -> &str {
        if self.name.is_empty() {
            &self.provider
        } else {
            &self.name
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub online: bool,
    pub url: String,
    pub addr: String,
    pub version: String,
    pub role: String,
    pub today: Option<Today>,
    pub cards: Vec<QuotaCard>,
    pub active: Option<Active>,
    pub latest: Option<LatestRequest>,
    pub activity: u64,
    pub stream_connected: bool,
    pub refreshing: bool,
}

impl Snapshot {
    /// 所有配额窗口中最低的剩余百分比及其级别。
    pub fn worst_quota(&self, now: i64) -> Option<(f32, QuotaLevel)> {
        let mut lowest: Option<f32> = None;
        for card in &self.cards {
            for window in &card.windows {
                let remaining = window.remaining_at(now);
                lowest = Some(lowest.map_or(remaining, |current| current.min(remaining)));
            }
        }
        lowest.map(|remaining| (remaining, QuotaLevel::from_remaining(remaining)))
    }
}

pub struct Magpie {
    shared: Arc<Mutex<Arc<Snapshot>>>,
    actions: Sender<Action>,
}

impl Magpie {
    pub fn start(waker: Waker) -> Self {
        let endpoint = discover();
        let initial = Snapshot {
            addr: endpoint.addr,
            url: endpoint.url.clone(),
            version: endpoint.version,
            role: endpoint.role,
            ..Snapshot::default()
        };
        let shared = Arc::new(Mutex::new(Arc::new(initial)));
        let base = Arc::new(Mutex::new(endpoint.url));
        let (actions, receiver) = mpsc::channel();
        {
            let shared = Arc::clone(&shared);
            let base = Arc::clone(&base);
            let waker = waker.clone();
            thread::spawn(move || action_loop(receiver, shared, base, waker));
        }
        {
            let shared = Arc::clone(&shared);
            let base = Arc::clone(&base);
            let waker = waker.clone();
            thread::spawn(move || poll_loop(shared, base, waker));
        }
        {
            let shared = Arc::clone(&shared);
            thread::spawn(move || stream_loop(shared, base, waker));
        }
        Self { shared, actions }
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        Arc::clone(&self.shared.lock().unwrap())
    }

    pub fn open_panel(&self) {
        let _ = self.actions.send(Action::Panel);
    }

    pub fn open_app(&self) {
        let _ = self.actions.send(Action::App);
    }

    pub fn refresh_quotas(&self) {
        let _ = self.actions.send(Action::Refresh);
    }
}

enum Action {
    Panel,
    App,
    Refresh,
}

#[derive(Default)]
struct Endpoint {
    url: String,
    addr: String,
    version: String,
    role: String,
}

#[derive(Deserialize, Default)]
struct GatewayFile {
    #[serde(default)]
    addr: String,
    #[serde(default)]
    version: String,
    #[serde(default, alias = "serves")]
    role: String,
}

fn discover() -> Endpoint {
    let gateway = read_gateway();
    let env_addr = std::env::var("MAGPIE_ADDR")
        .ok()
        .map(|addr| addr.trim().to_owned())
        .filter(|addr| !addr.is_empty());
    let addr = env_addr
        .or_else(|| gateway.as_ref().map(|file| file.addr.clone()))
        .filter(|addr| !addr.is_empty())
        .unwrap_or_else(|| DEFAULT_ADDR.to_owned());
    let trimmed = addr.trim_end_matches('/');
    let url = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_owned()
    } else {
        format!("http://{trimmed}")
    };
    let (version, role) = gateway
        .map(|file| (file.version, file.role))
        .unwrap_or_default();
    Endpoint {
        url,
        addr: trimmed.to_owned(),
        version,
        role,
    }
}

fn read_gateway() -> Option<GatewayFile> {
    let text = fs::read_to_string(gateway_path()).ok()?;
    serde_json::from_str(&text).ok()
}

fn config_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config")
        .join("magpie")
}

fn gateway_path() -> PathBuf {
    config_dir().join("gateway.json")
}

fn local_key() -> Option<String> {
    fs::read_to_string(config_dir().join("local-key"))
        .ok()
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
}

fn mutate(shared: &Arc<Mutex<Arc<Snapshot>>>, waker: &Waker, update: impl FnOnce(&mut Snapshot)) {
    let mut guard = shared.lock().unwrap();
    let mut next = (**guard).clone();
    update(&mut next);
    if next != **guard {
        *guard = Arc::new(next);
        drop(guard);
        waker.wake();
    }
}

fn tls_config() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .build()
}

fn poll_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(tls_config())
        .timeout_global(Some(REQUEST_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into()
}

fn get_text(
    agent: &ureq::Agent,
    base: &str,
    path: &str,
    auth: Option<&str>,
) -> Result<String, String> {
    let url = format!("{base}{path}");
    let mut request = agent.get(&url);
    if let Some(key) = auth {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let mut response = request.call().map_err(|err| err.to_string())?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    response
        .body_mut()
        .read_to_string()
        .map_err(|err| err.to_string())
}

fn get_json<T: DeserializeOwned>(
    agent: &ureq::Agent,
    base: &str,
    path: &str,
    auth: Option<&str>,
) -> Result<T, String> {
    let text = get_text(agent, base, path, auth)?;
    serde_json::from_str(&text).map_err(|err| err.to_string())
}

fn action_loop(
    receiver: Receiver<Action>,
    shared: Arc<Mutex<Arc<Snapshot>>>,
    base: Arc<Mutex<String>>,
    waker: Waker,
) {
    for action in receiver {
        match action {
            Action::Panel => spawn_cli(vec!["panel".to_owned()]),
            Action::App => spawn_cli(Vec::new()),
            Action::Refresh => start_refresh(&shared, &base, &waker),
        }
    }
}

fn poll_loop(shared: Arc<Mutex<Arc<Snapshot>>>, base: Arc<Mutex<String>>, waker: Waker) {
    let agent = poll_agent();
    let mut online = false;
    let mut next_fast = Instant::now();
    let mut next_usage = Instant::now();
    let mut next_quota = Instant::now();
    let mut next_latest = Instant::now();
    loop {
        if Instant::now() >= next_fast {
            let connected = poll_fast(&agent, &shared, &base, &waker);
            if connected && !online {
                // 网关刚上线时立即补齐用量、配额与最近请求，而不是等各自周期。
                next_usage = Instant::now();
                next_quota = Instant::now();
                next_latest = Instant::now();
            }
            online = connected;
            next_fast = Instant::now() + FAST_INTERVAL;
        }
        if online {
            let now = Instant::now();
            if now >= next_usage {
                poll_usage(&agent, &shared, &base, &waker);
                next_usage = now + USAGE_INTERVAL;
            }
            if now >= next_quota {
                poll_quota(&agent, &shared, &base, &waker);
                next_quota = now + QUOTA_INTERVAL;
            }
            if now >= next_latest {
                poll_latest(&agent, &shared, &base, &waker);
                next_latest = now + LATEST_INTERVAL;
            }
        }
        let next = if online {
            next_fast.min(next_usage).min(next_quota).min(next_latest)
        } else {
            next_fast
        };
        let timeout = next.saturating_duration_since(Instant::now());
        if !timeout.is_zero() {
            thread::sleep(timeout);
        }
    }
}

fn poll_fast(
    agent: &ureq::Agent,
    shared: &Arc<Mutex<Arc<Snapshot>>>,
    base: &Arc<Mutex<String>>,
    waker: &Waker,
) -> bool {
    let endpoint = discover();
    *base.lock().unwrap() = endpoint.url.clone();
    let auth = local_key();
    let active = get_json::<Active>(
        agent,
        &endpoint.url,
        "/v1/magpie/concurrency",
        auth.as_deref(),
    );
    let connected = active.is_ok();
    mutate(shared, waker, |snapshot| {
        snapshot.addr = endpoint.addr.clone();
        snapshot.url = endpoint.url.clone();
        snapshot.version = endpoint.version.clone();
        snapshot.role = endpoint.role.clone();
        match active {
            Ok(active) => {
                snapshot.online = true;
                snapshot.active = Some(active);
            }
            Err(_) => {
                snapshot.online = false;
                snapshot.active = None;
            }
        }
    });
    connected
}

fn poll_usage(
    agent: &ureq::Agent,
    shared: &Arc<Mutex<Arc<Snapshot>>>,
    base: &Arc<Mutex<String>>,
    waker: &Waker,
) {
    let url = base.lock().unwrap().clone();
    let auth = local_key();
    if let Ok(today) = get_json::<TodayResponse>(
        agent,
        &url,
        "/v1/magpie/usage?period=today",
        auth.as_deref(),
    ) {
        let today = today.into();
        mutate(shared, waker, |snapshot| snapshot.today = Some(today));
    }
}

fn poll_quota(
    agent: &ureq::Agent,
    shared: &Arc<Mutex<Arc<Snapshot>>>,
    base: &Arc<Mutex<String>>,
    waker: &Waker,
) {
    let url = base.lock().unwrap().clone();
    let auth = local_key();
    if let Ok(response) = get_json::<QuotasResponse>(
        agent,
        &url,
        "/v1/magpie/quotas?kept=1&holds=0",
        auth.as_deref(),
    ) {
        let cards = parse_cards(response);
        mutate(shared, waker, |snapshot| snapshot.cards = cards);
    }
}

fn poll_latest(
    agent: &ureq::Agent,
    shared: &Arc<Mutex<Arc<Snapshot>>>,
    base: &Arc<Mutex<String>>,
    waker: &Waker,
) {
    let url = base.lock().unwrap().clone();
    let auth = local_key();
    if let Ok(response) = get_json::<RequestsResponse>(
        agent,
        &url,
        "/v1/magpie/usage/requests?limit=1&period=today",
        auth.as_deref(),
    ) && let Some(row) = response.rows.into_iter().next_back()
    {
        let latest = LatestRequest::from_row(row);
        mutate(shared, waker, |snapshot| snapshot.latest = Some(latest));
    }
}

fn start_refresh(shared: &Arc<Mutex<Arc<Snapshot>>>, base: &Arc<Mutex<String>>, waker: &Waker) {
    if shared.lock().unwrap().refreshing {
        return;
    }
    let mut providers: Vec<String> = shared
        .lock()
        .unwrap()
        .cards
        .iter()
        .filter(|card| !card.windows.is_empty())
        .map(|card| card.provider.clone())
        .collect();
    providers.sort();
    providers.dedup();
    mutate(shared, waker, |snapshot| snapshot.refreshing = true);
    let shared = Arc::clone(shared);
    let base = Arc::clone(base);
    let waker = waker.clone();
    thread::spawn(move || {
        for provider in providers {
            let _ = run_cli(
                &["quota".to_owned(), "refresh".to_owned(), provider],
                Duration::from_secs(20),
            );
        }
        let agent = poll_agent();
        poll_quota(&agent, &shared, &base, &waker);
        mutate(&shared, &waker, |snapshot| snapshot.refreshing = false);
    });
}

fn spawn_cli(args: Vec<String>) {
    thread::spawn(move || {
        let _ = run_cli(&args, Duration::from_secs(10));
    });
}

fn run_cli(args: &[String], timeout: Duration) -> bool {
    let mut command = Command::new(cli_path());
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW.0);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => return false,
    };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                thread::sleep(Duration::from_millis(40));
            }
            Err(_) => return false,
        }
    }
}

fn cli_path() -> PathBuf {
    if let Some(path) = std::env::var_os("MAGPIE_CLI").filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for name in ["magpie.com", "magpie.exe"] {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return candidate;
                }
            }
        }
    }
    PathBuf::from("magpie.com")
}

fn stream_loop(shared: Arc<Mutex<Arc<Snapshot>>>, base: Arc<Mutex<String>>, waker: Waker) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls_config())
        .timeout_connect(Some(Duration::from_secs(2)))
        .timeout_recv_response(Some(Duration::from_secs(5)))
        .timeout_per_read(Some(STREAM_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();
    loop {
        let url = base.lock().unwrap().clone();
        let auth = local_key();
        let _ = stream_session(&agent, &url, auth.as_deref(), &shared, &waker);
        mutate(&shared, &waker, |snapshot| {
            snapshot.stream_connected = false
        });
        thread::sleep(STREAM_RETRY);
    }
}

fn stream_session(
    agent: &ureq::Agent,
    base: &str,
    auth: Option<&str>,
    shared: &Arc<Mutex<Arc<Snapshot>>>,
    waker: &Waker,
) -> Result<(), String> {
    let url = format!("{base}/v1/magpie/usage/requests?cursor=now");
    let mut request = agent.get(&url).header("Accept", "text/event-stream");
    if let Some(key) = auth {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let response = request.call().map_err(|err| err.to_string())?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    mutate(shared, waker, |snapshot| snapshot.stream_connected = true);
    let mut reader = BufReader::new(response.into_body().into_reader());
    let mut event = SseEvent::default();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).map_err(|err| err.to_string())? == 0 {
            return Ok(());
        }
        if let Some((name, data)) = event.push_line(&line) {
            handle_event(&name, &data, shared, waker);
        }
    }
}

fn handle_event(event: &str, data: &str, shared: &Arc<Mutex<Arc<Snapshot>>>, waker: &Waker) {
    if !event.is_empty() && event != "rows" {
        return;
    }
    if let Some(rows) = parse_rows(data) {
        let count = rows.len() as u64;
        let latest = rows.into_iter().next_back().unwrap();
        mutate(shared, waker, |snapshot| {
            snapshot.activity = snapshot.activity.wrapping_add(count);
            snapshot.latest = Some(latest);
        });
    }
}

#[derive(Default)]
struct SseEvent {
    name: String,
    data: String,
}

impl SseEvent {
    /// 接收一行 SSE 文本；完整事件以 `(event, data)` 返回。
    fn push_line(&mut self, line: &str) -> Option<(String, String)> {
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            if self.data.is_empty() {
                self.name.clear();
                return None;
            }
            let name = std::mem::take(&mut self.name);
            let data = std::mem::take(&mut self.data);
            return Some((name, data));
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.name = value.to_owned(),
            "data" => {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(value);
            }
            _ => {}
        }
        None
    }
}

#[derive(Deserialize, Default)]
struct TodayResponse {
    #[serde(default)]
    calls: u64,
    #[serde(default)]
    errors: u64,
    #[serde(default)]
    cost: f64,
    #[serde(default)]
    input: u64,
    #[serde(default)]
    output: u64,
    #[serde(default, rename = "cache_read")]
    cache_read: u64,
}

impl From<TodayResponse> for Today {
    fn from(value: TodayResponse) -> Self {
        Self {
            calls: value.calls,
            errors: value.errors,
            cost: value.cost,
            input: value.input,
            output: value.output,
            cache_read: value.cache_read,
        }
    }
}

#[derive(Deserialize, Default)]
struct QuotasResponse {
    #[serde(default)]
    data: Vec<RawQuotaCard>,
}

#[derive(Deserialize, Default)]
struct RawQuotaCard {
    #[serde(default)]
    provider: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    plan: Option<String>,
    #[serde(default)]
    balance: Option<String>,
    #[serde(default)]
    windows: Vec<RawQuotaWindow>,
    #[serde(default)]
    resets: Option<RawResets>,
}

#[derive(Deserialize, Default)]
struct RawQuotaWindow {
    #[serde(default)]
    name: String,
    #[serde(default)]
    used: f32,
    #[serde(default)]
    remaining: Option<f32>,
    #[serde(default, rename = "resetsAt")]
    resets_at: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawResets {
    #[serde(default)]
    count: u32,
}

fn parse_cards(response: QuotasResponse) -> Vec<QuotaCard> {
    response
        .data
        .into_iter()
        .map(|raw| {
            let provider = raw.provider;
            let name = if raw.name.is_empty() {
                provider.clone()
            } else {
                raw.name
            };
            let windows = raw
                .windows
                .into_iter()
                .map(|window| {
                    let remaining = window
                        .remaining
                        .unwrap_or(100. - window.used)
                        .clamp(0., 100.);
                    QuotaWindow {
                        name: window.name,
                        used: window.used.clamp(0., 100.),
                        remaining,
                        reset_at: window.resets_at.as_deref().and_then(parse_rfc3339),
                    }
                })
                .collect();
            QuotaCard {
                provider,
                name,
                kind: raw.kind,
                plan: raw.plan.filter(|plan| !plan.is_empty()),
                balance: raw.balance.filter(|balance| !balance.is_empty()),
                windows,
                resets: raw.resets.map_or(0, |resets| resets.count),
            }
        })
        .collect()
}

#[derive(Deserialize, Default)]
struct RequestsResponse {
    #[serde(default)]
    rows: Vec<RawRequestRow>,
}

#[derive(Deserialize, Default)]
struct RawRequestRow {
    #[serde(default)]
    agent: String,
    #[serde(default, rename = "agentName")]
    agent_name: String,
    #[serde(default)]
    provider: String,
    #[serde(default)]
    model: String,
    #[serde(default, rename = "model_name")]
    model_name: String,
    #[serde(default)]
    served: String,
    #[serde(default)]
    req: String,
    #[serde(default)]
    status: Option<u16>,
    #[serde(default)]
    ms: Option<u64>,
    #[serde(default)]
    cost: Option<f64>,
}

impl LatestRequest {
    fn from_row(row: RawRequestRow) -> Self {
        let agent = pick(&[&row.agent_name, &row.agent, &row.provider]);
        let model = pick(&[&row.model_name, &row.served, &row.model, &row.req]);
        Self {
            agent,
            model,
            provider: row.provider,
            status: row.status,
            ms: row.ms,
            cost: row.cost,
        }
    }
}

fn pick(parts: &[&str]) -> String {
    parts
        .iter()
        .find(|part| !part.is_empty())
        .map_or_else(String::new, |part| (*part).to_owned())
}

fn parse_rows(data: &str) -> Option<Vec<LatestRequest>> {
    let response: RequestsResponse = serde_json::from_str(data).ok()?;
    if response.rows.is_empty() {
        return None;
    }
    Some(
        response
            .rows
            .into_iter()
            .map(LatestRequest::from_row)
            .collect(),
    )
}

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn parse_rfc3339(value: &str) -> Option<i64> {
    let value = value.trim();
    let split = value.find(['T', 't', ' '])?;
    let (date, rest) = value.split_at(split);
    let rest = &rest[1..];
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: i64 = date_parts.next()?.parse().ok()?;
    let day: i64 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() {
        return None;
    }
    let (time, offset) =
        if let Some(time) = rest.strip_suffix('Z').or_else(|| rest.strip_suffix('z')) {
            (time, 0)
        } else {
            let zone_at = rest.rfind(['+', '-'])?;
            let (time, zone) = rest.split_at(zone_at);
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            let zone = &zone[1..];
            let (hours, minutes) = match zone.split_once(':') {
                Some((hours, minutes)) => (hours, minutes),
                None if zone.len() == 4 => zone.split_at(2),
                None => return None,
            };
            let hours: i64 = hours.parse().ok()?;
            let minutes: i64 = minutes.parse().ok()?;
            (time, sign * (hours * 3600 + minutes * 60))
        };
    let time = time.split('.').next().unwrap_or(time);
    let mut time_parts = time.split(':');
    let hour: i64 = time_parts.next()?.parse().ok()?;
    let minute: i64 = time_parts.next()?.parse().ok()?;
    let second: i64 = time_parts.next().unwrap_or("0").parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(days * 86400 + hour * 3600 + minute * 60 + second - offset)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn format_remaining(seconds: i64) -> String {
    if seconds <= 0 {
        return "已重置".to_owned();
    }
    if seconds < 60 {
        "<1 分钟".to_owned()
    } else if seconds < 3600 {
        format!("{} 分钟", seconds / 60)
    } else if seconds < 86400 {
        let hours = seconds / 3600;
        let minutes = (seconds % 3600) / 60;
        if minutes == 0 {
            format!("{hours} 小时")
        } else {
            format!("{hours} 小时 {minutes} 分")
        }
    } else {
        let days = seconds / 86400;
        let hours = (seconds % 86400) / 3600;
        if hours == 0 {
            format!("{days} 天")
        } else {
            format!("{days} 天 {hours} 小时")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rfc3339_timestamps_with_offsets() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339("2026-12-22T18:51:26+08:00"),
            Some(1_797_936_686)
        );
        assert_eq!(
            parse_rfc3339("2026-12-22T10:51:26Z"),
            parse_rfc3339("2026-12-22T18:51:26+08:00")
        );
        assert_eq!(
            parse_rfc3339("2026-12-22T18:51:26.123+0800"),
            Some(1_797_936_686)
        );
        assert_eq!(parse_rfc3339("2026-12-28T00:00:00Z"), Some(1_798_416_000));
        assert_eq!(parse_rfc3339("not a date"), None);
        assert_eq!(parse_rfc3339("2026-13-01T00:00:00Z"), None);
    }

    #[test]
    fn formats_remaining_time() {
        assert_eq!(format_remaining(0), "已重置");
        assert_eq!(format_remaining(-5), "已重置");
        assert_eq!(format_remaining(30), "<1 分钟");
        assert_eq!(format_remaining(120), "2 分钟");
        assert_eq!(format_remaining(3600), "1 小时");
        assert_eq!(format_remaining(3660), "1 小时 1 分");
        assert_eq!(format_remaining(86400), "1 天");
        assert_eq!(format_remaining(90_000), "1 天 1 小时");
    }

    #[test]
    fn classifies_quota_levels_and_expiry() {
        let window = QuotaWindow {
            name: "5 hours".into(),
            used: 92.,
            remaining: 8.,
            reset_at: Some(1000),
        };
        assert_eq!(window.remaining_at(0), 8.);
        assert_eq!(window.level_at(0), QuotaLevel::Critical);
        assert_eq!(window.reset_text(0).as_deref(), Some("16 分钟"));
        assert_eq!(window.remaining_at(1000), 100.);
        assert_eq!(window.level_at(1000), QuotaLevel::Normal);
        assert_eq!(window.reset_text(1000).as_deref(), Some("已重置"));
        assert_eq!(QuotaLevel::from_remaining(20.), QuotaLevel::Warning);
        assert_eq!(QuotaLevel::from_remaining(21.), QuotaLevel::Normal);
        assert_eq!(QuotaLevel::from_remaining(10.), QuotaLevel::Critical);
    }

    #[test]
    fn parses_quota_cards_and_worst_window() {
        let response: QuotasResponse = serde_json::from_str(
            r#"{
                "data": [
                    {
                        "provider": "codex",
                        "name": "ChatGPT",
                        "kind": "subscription",
                        "plan": "plus",
                        "windows": [
                            {"name": "5 hours", "used": 92, "remaining": 8, "resetsAt": "2026-12-22T18:51:26+08:00"},
                            {"name": "7 days", "used": 19, "remaining": 81, "resetsAt": "2026-12-27T06:30:01+08:00"}
                        ],
                        "resets": {"count": 1}
                    },
                    {"provider": "deepseek", "name": "DeepSeek", "kind": "balance", "windows": [], "balance": "¥33.97"}
                ]
            }"#,
        )
        .unwrap();
        let cards = parse_cards(response);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].title(), "ChatGPT");
        assert_eq!(cards[0].resets, 1);
        assert_eq!(cards[0].windows[0].remaining, 8.);
        assert_eq!(cards[0].windows[0].reset_at, Some(1_797_936_686));
        assert_eq!(cards[1].balance.as_deref(), Some("¥33.97"));
        let snapshot = Snapshot {
            cards,
            ..Snapshot::default()
        };
        let (remaining, level) = snapshot.worst_quota(1_797_936_000).unwrap();
        assert_eq!((remaining, level), (8., QuotaLevel::Critical));
        assert_eq!(
            snapshot.worst_quota(1_797_936_686).unwrap().1,
            QuotaLevel::Normal
        );
    }

    #[test]
    fn parses_request_rows_from_polling_and_sse() {
        let rows = parse_rows(
            r#"{"rows":[{"agent":"claude","agentName":"Claude Code","provider":"opencode-go","model":"deepseek-v4.1-flash","served":"deepseek-v4.1-flash","status":200,"ms":1880,"cost":0.0004}]}"#,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].agent, "Claude Code");
        assert_eq!(rows[0].model, "deepseek-v4.1-flash");
        assert_eq!(rows[0].status, Some(200));
        assert_eq!(rows[0].ms, Some(1880));
        assert!(parse_rows(r#"{"rows":[]}"#).is_none());
        assert!(parse_rows("{}").is_none());
    }

    #[test]
    fn parses_sse_events_and_ignores_heartbeat() {
        let mut event = SseEvent::default();
        assert!(event.push_line("id: 1\r\n").is_none());
        assert!(event.push_line("event: rows\r\n").is_none());
        assert!(
            event
                .push_line("data: {\"rows\":[{\"agent\":\"claude\"}]}\r\n")
                .is_none()
        );
        let (name, data) = event.push_line("\r\n").unwrap();
        assert_eq!(name, "rows");
        assert_eq!(data, r#"{"rows":[{"agent":"claude"}]}"#);
        assert!(parse_rows(&data).is_some());

        assert!(event.push_line("event: heartbeat\n").is_none());
        assert!(event.push_line("data: {}\n").is_none());
        let (name, data) = event.push_line("\n").unwrap();
        assert_eq!(name, "heartbeat");
        assert!(parse_rows(&data).is_none());

        assert!(event.push_line(": keepalive\n").is_none());
        assert!(event.push_line("\n").is_none());
    }
}
