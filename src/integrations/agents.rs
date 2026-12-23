//! Claude Code / Codex hooks 的运行状态聚合。
//!
//! hook 助手只把白名单元数据写入本地事件队列，后台线程消费事件并维护会话状态。
//! 不保存提示词、回复、工具参数或 transcript 内容。

use cpui::Waker;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const POLL_INTERVAL: Duration = Duration::from_millis(200);
const WORKING_STALE_MS: i64 = 2 * 60 * 60 * 1000;
const SESSION_TTL_MS: i64 = 24 * 60 * 60 * 1000;
const MAX_EVENT_BYTES: u64 = 1024 * 1024;
const MAX_SESSION_ID: usize = 512;
const MAX_EVENT_NAME: usize = 64;
const MAX_PROJECT: usize = 160;
const MAX_MODEL: usize = 160;
const MAX_NOTIFICATION_TYPE: usize = 64;
const CONTROL_CLEAR: &str = "clear";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Claude,
    Codex,
}

impl Source {
    pub fn from_arg(value: &str) -> Option<Self> {
        match value {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Idle,
    Working,
    Waiting,
    Error,
}

impl Status {
    /// 数字越大优先级越高：待确认 > 出错 > 运行中 > 空闲。
    pub fn priority(self) -> u8 {
        match self {
            Self::Waiting => 4,
            Self::Error => 3,
            Self::Working => 2,
            Self::Idle => 1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "空闲",
            Self::Working => "运行中",
            Self::Waiting => "待确认",
            Self::Error => "出错",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookEvent {
    pub source: Source,
    pub event: String,
    pub session_id: String,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub notification_type: Option<String>,
    pub timestamp_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionView {
    pub source: Source,
    pub project: String,
    pub model: String,
    pub status: Status,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub sessions: Vec<SessionView>,
    pub completion: u64,
}

impl Snapshot {
    pub fn aggregate_status(&self) -> Option<Status> {
        self.sessions
            .iter()
            .map(|session| session.status)
            .max_by_key(|status| status.priority())
    }

    pub fn count_status(&self, status: Status) -> usize {
        self.sessions
            .iter()
            .filter(|session| session.status == status)
            .count()
    }

    pub fn count_source(&self, source: Source) -> usize {
        self.sessions
            .iter()
            .filter(|session| session.source == source)
            .count()
    }
}

pub fn unix_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis() as i64)
}

fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("rbar")
        .join("agents")
}

fn events_dir() -> PathBuf {
    data_dir().join("events")
}

fn sessions_path() -> PathBuf {
    data_dir().join("sessions.json")
}

fn trim_limited(text: &str, max: usize) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let limited: String = trimmed.chars().take(max).collect();
    Some(limited)
}

fn project_name(cwd: &str) -> String {
    let trimmed = cwd.trim().trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        return String::new();
    }
    let name = Path::new(trimmed)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(trimmed);
    name.chars().take(MAX_PROJECT).collect()
}

/// 从 hook 的 stdin JSON 中只提取状态所需元数据。
pub fn parse_hook_payload(source: Source, payload: &str, timestamp_ms: i64) -> Option<HookEvent> {
    let value: serde_json::Value = serde_json::from_str(payload).ok()?;
    let object = value.as_object()?;
    let event = object.get("hook_event_name")?.as_str()?;
    let event = trim_limited(event, MAX_EVENT_NAME)?;
    let session_id = trim_limited(object.get("session_id")?.as_str()?, MAX_SESSION_ID)?;
    let project = object
        .get("cwd")
        .and_then(serde_json::Value::as_str)
        .map(project_name)
        .unwrap_or_default();
    let model = object
        .get("model")
        .and_then(serde_json::Value::as_str)
        .and_then(|model| trim_limited(model, MAX_MODEL))
        .unwrap_or_default();
    let notification_type = object
        .get("notification_type")
        .and_then(serde_json::Value::as_str)
        .and_then(|kind| trim_limited(kind, MAX_NOTIFICATION_TYPE));
    Some(HookEvent {
        source,
        event,
        session_id,
        project,
        model,
        notification_type,
        timestamp_ms,
    })
}

/// 写入一个 hook 事件文件。失败时返回错误，由调用方静默忽略。
pub fn record_hook_event(source: Source, payload: &str) -> Result<(), String> {
    let now = SystemTime::now();
    let elapsed = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let timestamp_ms = elapsed.as_millis() as i64;
    let Some(event) = parse_hook_payload(source, payload, timestamp_ms) else {
        return Ok(());
    };
    let dir = events_dir();
    fs::create_dir_all(&dir).map_err(|err| format!("无法创建事件目录：{err}"))?;
    let name = format!(
        "{:013}-{:06}-{}.json",
        timestamp_ms,
        elapsed.subsec_micros(),
        std::process::id()
    );
    let json = serde_json::to_vec(&event).map_err(|err| format!("无法编码事件：{err}"))?;
    write_atomic(&dir.join(name), &json).map_err(|err| format!("无法写入事件：{err}"))
}

#[derive(Clone, Serialize, Deserialize)]
struct ClearEvent {
    control: String,
}

/// 清除待处理事件、持久化会话并通知运行中的 rbar 清除状态。
pub fn request_clear() -> Result<(), String> {
    let events = events_dir();
    let sessions = sessions_path();
    if let Some(parent) = sessions.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("无法创建状态目录：{err}"))?;
    }
    let _ = fs::remove_file(&sessions);
    if events.is_dir()
        && let Ok(entries) = fs::read_dir(&events)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
                let _ = fs::remove_file(path);
            }
        }
    }
    fs::create_dir_all(&events).map_err(|err| format!("无法创建事件目录：{err}"))?;
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let timestamp_ms = elapsed.as_millis() as i64;
    let name = format!(
        "{:013}-{:06}-{}-clear.json",
        timestamp_ms,
        elapsed.subsec_micros(),
        std::process::id()
    );
    let json = serde_json::to_vec(&ClearEvent {
        control: CONTROL_CLEAR.to_owned(),
    })
    .map_err(|err| format!("无法编码清除事件：{err}"))?;
    write_atomic(&events.join(name), &json).map_err(|err| format!("无法写入清除事件：{err}"))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SessionRecord {
    source: Source,
    session_id: String,
    #[serde(default)]
    project: String,
    #[serde(default)]
    model: String,
    status: Status,
    updated_at_ms: i64,
}

#[derive(Serialize, Deserialize)]
struct Persisted {
    version: u32,
    sessions: Vec<SessionRecord>,
}

impl Default for Persisted {
    fn default() -> Self {
        Self {
            version: 1,
            sessions: Vec::new(),
        }
    }
}

struct Core {
    sessions: BTreeMap<(Source, String), SessionRecord>,
    completion: u64,
}

impl Core {
    fn load(path: &Path) -> Self {
        let persisted: Persisted = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut sessions = BTreeMap::new();
        for record in persisted.sessions {
            if record.session_id.is_empty() || persisted.version != 1 {
                continue;
            }
            sessions.insert((record.source, record.session_id.clone()), record);
        }
        Self {
            sessions,
            completion: 0,
        }
    }

    fn snapshot(&self) -> Snapshot {
        let mut sessions: Vec<SessionView> = self
            .sessions
            .values()
            .map(|record| SessionView {
                source: record.source,
                project: record.project.clone(),
                model: record.model.clone(),
                status: record.status,
                updated_at_ms: record.updated_at_ms,
            })
            .collect();
        sessions.sort_by(|a, b| {
            a.source
                .cmp(&b.source)
                .then_with(|| b.status.priority().cmp(&a.status.priority()))
                .then_with(|| a.project.to_lowercase().cmp(&b.project.to_lowercase()))
                .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
        });
        Snapshot {
            sessions,
            completion: self.completion,
        }
    }

    fn apply(&mut self, event: &HookEvent) -> bool {
        let key = (event.source, event.session_id.clone());
        let timestamp = event.timestamp_ms.max(0);
        let mut changed = false;
        let existed = self.sessions.contains_key(&key);

        match event.event.as_str() {
            "SessionStart" => {
                let record = self.entry(event, Status::Idle, timestamp);
                record.status = Status::Idle;
                changed = true;
            }
            "UserPromptSubmit" => {
                let record = self.entry(event, Status::Working, timestamp);
                record.status = Status::Working;
                changed = true;
            }
            "PermissionRequest" => {
                let record = self.entry(event, Status::Waiting, timestamp);
                record.status = Status::Waiting;
                changed = true;
            }
            "Notification" => {
                let waiting = matches!(
                    event.notification_type.as_deref(),
                    Some("agent_needs_input" | "elicitation_dialog" | "permission_prompt")
                );
                if waiting {
                    let record = self.entry(event, Status::Waiting, timestamp);
                    record.status = Status::Waiting;
                    changed = true;
                }
            }
            "Stop" => {
                let previous = self.sessions.get(&key).map(|record| record.status);
                let record = self.entry(event, Status::Idle, timestamp);
                record.status = Status::Idle;
                if matches!(previous, Some(Status::Working | Status::Waiting)) {
                    self.completion = self.completion.wrapping_add(1);
                }
                changed = true;
            }
            "StopFailure" => {
                let record = self.entry(event, Status::Error, timestamp);
                record.status = Status::Error;
                changed = true;
            }
            "Interrupt" => {
                let record = self.entry(event, Status::Idle, timestamp);
                record.status = Status::Idle;
                changed = true;
            }
            "SessionEnd" => {
                if existed {
                    self.sessions.remove(&key);
                    changed = true;
                }
            }
            _ => return false,
        }

        if changed && let Some(record) = self.sessions.get_mut(&key) {
            if !event.project.is_empty() {
                record.project.clone_from(&event.project);
            }
            if !event.model.is_empty() {
                record.model.clone_from(&event.model);
            }
            record.updated_at_ms = timestamp.max(record.updated_at_ms);
        }
        changed
    }

    fn entry(&mut self, event: &HookEvent, status: Status, timestamp: i64) -> &mut SessionRecord {
        let key = (event.source, event.session_id.clone());
        self.sessions.entry(key).or_insert_with(|| SessionRecord {
            source: event.source,
            session_id: event.session_id.clone(),
            project: event.project.clone(),
            model: event.model.clone(),
            status,
            updated_at_ms: timestamp,
        })
    }

    fn prune(&mut self, now_ms: i64) -> bool {
        let mut changed = false;
        let keys: Vec<(Source, String)> = self.sessions.keys().cloned().collect();
        for key in keys {
            let Some(record) = self.sessions.get_mut(&key) else {
                continue;
            };
            let age = now_ms.saturating_sub(record.updated_at_ms);
            if age > SESSION_TTL_MS {
                self.sessions.remove(&key);
                changed = true;
            } else if record.status == Status::Working && age > WORKING_STALE_MS {
                record.status = Status::Idle;
                changed = true;
            }
        }
        changed
    }

    fn process_pending_in(&mut self, events_dir: &Path) -> bool {
        let Ok(entries) = fs::read_dir(events_dir) else {
            return false;
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("json")
            })
            .collect();
        files.sort();
        if files.is_empty() {
            return false;
        }
        let mut changed = false;
        let mut processed = Vec::with_capacity(files.len());
        for path in files {
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            if metadata.len() > MAX_EVENT_BYTES {
                let _ = fs::remove_file(&path);
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let value: serde_json::Value = match serde_json::from_slice(&bytes) {
                Ok(value) => value,
                Err(_) => {
                    let _ = fs::remove_file(&path);
                    continue;
                }
            };
            if value.get("control").and_then(serde_json::Value::as_str) == Some(CONTROL_CLEAR) {
                if !self.sessions.is_empty() {
                    self.sessions.clear();
                    changed = true;
                }
            } else if let Ok(event) = serde_json::from_value::<HookEvent>(value)
                && self.apply(&event)
            {
                changed = true;
            }
            processed.push(path);
        }
        for path in processed {
            let _ = fs::remove_file(path);
        }
        changed
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "event".to_owned());
    let tmp = path.with_file_name(format!("{file_name}.tmp-{}", std::process::id()));
    fs::write(&tmp, bytes)?;
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fs::remove_file(&tmp);
            Err(err)
        }
    }
}

fn persist_sessions(path: &Path, core: &Core) {
    let persisted = Persisted {
        version: 1,
        sessions: core.sessions.values().cloned().collect(),
    };
    if let Ok(bytes) = serde_json::to_vec(&persisted) {
        let _ = write_atomic(path, &bytes);
    }
}

pub struct Agents {
    shared: Arc<Mutex<Arc<Snapshot>>>,
}

impl Agents {
    pub fn start(waker: Waker) -> Self {
        let dir = data_dir();
        let events = dir.join("events");
        let sessions = dir.join("sessions.json");
        let mut core = Core::load(&sessions);
        let mut changed = core.process_pending_in(&events);
        changed |= core.prune(unix_now_ms());
        if changed {
            persist_sessions(&sessions, &core);
        }
        let initial = Arc::new(core.snapshot());
        let shared = Arc::new(Mutex::new(Arc::clone(&initial)));
        let thread_shared = Arc::clone(&shared);
        thread::spawn(move || {
            let mut core = core;
            loop {
                thread::sleep(POLL_INTERVAL);
                let now = unix_now_ms();
                let mut changed = core.process_pending_in(&events);
                changed |= core.prune(now);
                if !changed {
                    continue;
                }
                persist_sessions(&sessions, &core);
                *thread_shared.lock().unwrap() = Arc::new(core.snapshot());
                waker.wake();
            }
        });
        Self { shared }
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        Arc::clone(&self.shared.lock().unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: Source, json: &serde_json::Value) -> Option<HookEvent> {
        parse_hook_payload(source, &json.to_string(), 1000)
    }

    fn event(source: Source, name: &str, session: &str, ts: i64) -> HookEvent {
        HookEvent {
            source,
            event: name.into(),
            session_id: session.into(),
            project: "project".into(),
            model: "model".into(),
            notification_type: None,
            timestamp_ms: ts,
        }
    }

    #[test]
    fn parses_only_whitelisted_metadata() {
        let payload = serde_json::json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "abc",
            "cwd": "D:\\work\\my-project",
            "model": "claude-sonnet",
            "prompt": "secret prompt",
            "transcript_path": "C:\\secret.jsonl",
            "tool_input": {"command": "rm -rf"}
        });
        let event = parse(Source::Claude, &payload).expect("parsed");
        assert_eq!(event.source, Source::Claude);
        assert_eq!(event.event, "UserPromptSubmit");
        assert_eq!(event.session_id, "abc");
        assert_eq!(event.project, "my-project");
        assert_eq!(event.model, "claude-sonnet");
        let stored = serde_json::to_string(&event).unwrap();
        assert!(!stored.contains("secret"));
        assert!(!stored.contains("transcript_path"));
        assert!(!stored.contains("rm -rf"));
    }

    #[test]
    fn rejects_payload_missing_session_or_event() {
        assert!(
            parse(
                Source::Claude,
                &serde_json::json!({"hook_event_name": "Stop"})
            )
            .is_none()
        );
        assert!(parse(Source::Claude, &serde_json::json!({"session_id": "s"})).is_none());
        assert!(parse(Source::Claude, &serde_json::json!("not an object")).is_none());
    }

    #[test]
    fn notification_mapping_only_treats_attention_types_as_waiting() {
        let mut core = Core {
            sessions: BTreeMap::new(),
            completion: 0,
        };
        let mut idle = event(Source::Claude, "SessionStart", "s1", 100);
        core.apply(&idle);
        idle.event = "Notification".into();
        idle.notification_type = Some("auth_success".into());
        core.apply(&idle);
        assert_eq!(core.snapshot().sessions[0].status, Status::Idle);

        idle.notification_type = Some("agent_needs_input".into());
        idle.timestamp_ms = 200;
        core.apply(&idle);
        assert_eq!(core.snapshot().sessions[0].status, Status::Waiting);

        idle.notification_type = Some("elicitation_dialog".into());
        idle.timestamp_ms = 300;
        core.apply(&idle);
        assert_eq!(core.snapshot().sessions[0].status, Status::Waiting);
    }

    #[test]
    fn lifecycle_transitions_and_completion_flash_counter() {
        let mut core = Core {
            sessions: BTreeMap::new(),
            completion: 0,
        };
        assert!(core.apply(&event(Source::Claude, "SessionStart", "s1", 100)));
        assert_eq!(core.snapshot().sessions[0].status, Status::Idle);
        core.apply(&event(Source::Claude, "UserPromptSubmit", "s1", 200));
        assert_eq!(core.snapshot().sessions[0].status, Status::Working);
        core.apply(&event(Source::Claude, "PermissionRequest", "s1", 300));
        assert_eq!(core.snapshot().sessions[0].status, Status::Waiting);
        core.apply(&event(Source::Claude, "Stop", "s1", 400));
        let snapshot = core.snapshot();
        assert_eq!(snapshot.sessions[0].status, Status::Idle);
        assert_eq!(snapshot.completion, 1);
        // A second Stop without active work must not flash again.
        core.apply(&event(Source::Claude, "Stop", "s1", 500));
        assert_eq!(core.snapshot().completion, 1);
        core.apply(&event(Source::Claude, "StopFailure", "s1", 600));
        assert_eq!(core.snapshot().sessions[0].status, Status::Error);
        core.apply(&event(Source::Claude, "SessionEnd", "s1", 700));
        assert!(core.snapshot().sessions.is_empty());
    }

    #[test]
    fn interrupt_returns_to_idle_without_completion_flash() {
        let mut core = Core {
            sessions: BTreeMap::new(),
            completion: 0,
        };
        core.apply(&event(Source::Codex, "UserPromptSubmit", "codex-1", 100));
        core.apply(&event(Source::Codex, "Interrupt", "codex-1", 200));
        let snapshot = core.snapshot();
        assert_eq!(snapshot.sessions[0].status, Status::Idle);
        assert_eq!(snapshot.completion, 0);
    }

    #[test]
    fn aggregates_priority_and_counts_across_sources() {
        let mut core = Core {
            sessions: BTreeMap::new(),
            completion: 0,
        };
        core.apply(&event(Source::Claude, "SessionStart", "idle", 100));
        core.apply(&event(Source::Codex, "UserPromptSubmit", "work", 200));
        core.apply(&event(Source::Claude, "StopFailure", "err", 300));
        core.apply(&event(Source::Codex, "PermissionRequest", "wait", 400));
        let snapshot = core.snapshot();
        assert_eq!(snapshot.aggregate_status(), Some(Status::Waiting));
        assert_eq!(snapshot.count_source(Source::Claude), 2);
        assert_eq!(snapshot.count_source(Source::Codex), 2);
        assert_eq!(snapshot.count_status(Status::Working), 1);
        assert_eq!(snapshot.sessions[0].source, Source::Claude);
        assert_eq!(snapshot.sessions[0].status, Status::Error);
        assert_eq!(snapshot.sessions[1].status, Status::Idle);
        assert_eq!(snapshot.sessions[2].source, Source::Codex);
        assert_eq!(snapshot.sessions[2].status, Status::Waiting);
    }

    #[test]
    fn stale_working_degrades_and_old_sessions_expire() {
        let mut core = Core {
            sessions: BTreeMap::new(),
            completion: 0,
        };
        core.apply(&event(Source::Claude, "UserPromptSubmit", "working", 0));
        core.apply(&event(Source::Codex, "SessionStart", "idle", 1000));
        assert!(core.prune(WORKING_STALE_MS + 1));
        let snapshot = core.snapshot();
        assert_eq!(snapshot.sessions[0].status, Status::Idle);
        assert_eq!(snapshot.sessions[1].status, Status::Idle);
        assert!(core.prune(SESSION_TTL_MS + 1001));
        assert!(core.snapshot().sessions.is_empty());
    }

    #[test]
    fn processes_event_files_sorted_and_removes_them() {
        let dir = std::env::temp_dir().join(format!(
            "rbar-agents-test-{}-{}",
            std::process::id(),
            unix_now_ms()
        ));
        fs::create_dir_all(&dir).unwrap();
        let first = HookEvent {
            source: Source::Claude,
            event: "UserPromptSubmit".into(),
            session_id: "s1".into(),
            project: "demo".into(),
            model: "m".into(),
            notification_type: None,
            timestamp_ms: 100,
        };
        let second = HookEvent {
            timestamp_ms: 200,
            event: "Stop".into(),
            ..first.clone()
        };
        fs::write(
            dir.join("0000000000100-0.json"),
            serde_json::to_vec(&first).unwrap(),
        )
        .unwrap();
        fs::write(
            dir.join("0000000000200-0.json"),
            serde_json::to_vec(&second).unwrap(),
        )
        .unwrap();
        let mut core = Core {
            sessions: BTreeMap::new(),
            completion: 0,
        };
        assert!(core.process_pending_in(&dir));
        let snapshot = core.snapshot();
        assert_eq!(snapshot.sessions.len(), 1);
        assert_eq!(snapshot.sessions[0].project, "demo");
        assert_eq!(snapshot.sessions[0].status, Status::Idle);
        assert_eq!(snapshot.completion, 1);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_control_event_removes_sessions() {
        let dir = std::env::temp_dir().join(format!(
            "rbar-agents-clear-{}-{}",
            std::process::id(),
            unix_now_ms()
        ));
        fs::create_dir_all(&dir).unwrap();
        let event = event(Source::Claude, "SessionStart", "s1", 100);
        fs::write(
            dir.join("0000000000100-0.json"),
            serde_json::to_vec(&event).unwrap(),
        )
        .unwrap();
        fs::write(dir.join("0000000000200-0.json"), br#"{"control":"clear"}"#).unwrap();
        let mut core = Core {
            sessions: BTreeMap::new(),
            completion: 0,
        };
        assert!(core.process_pending_in(&dir));
        assert!(core.snapshot().sessions.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
