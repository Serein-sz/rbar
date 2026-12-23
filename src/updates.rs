//! 后台检查、下载并应用 GitHub Release 自更新。

use cpui::Waker;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, REG_EXPAND_SZ, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::core::PCWSTR;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/Serein-sz/rbar/releases/latest/download/latest.json";
const INITIAL_CHECK_DELAY: Duration = Duration::from_secs(45);
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DOWNLOAD_RESPONSE_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_DOWNLOAD_BYTES: u64 = 128 * 1024 * 1024;
const APPLY_FLAG: &str = "--apply-update";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{AD080EA2-79D4-48C8-9634-E88D897621F1}_is1";
const CLEANUP_AGE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Checking {
        manual: bool,
    },
    UpToDate {
        manual: bool,
    },
    Downloading {
        version: String,
    },
    Ready {
        version: String,
    },
    Applying {
        version: String,
    },
    Failed {
        message: String,
        manual: bool,
    },
}

pub struct Update {
    shared: Arc<Mutex<Arc<State>>>,
    actions: Sender<Action>,
    exit: Arc<AtomicBool>,
}

impl Update {
    pub fn start(waker: Waker) -> Self {
        let shared = Arc::new(Mutex::new(Arc::new(State::Idle)));
        let (actions, receiver) = mpsc::channel();
        let exit = Arc::new(AtomicBool::new(false));
        {
            let shared = Arc::clone(&shared);
            let exit = Arc::clone(&exit);
            thread::spawn(move || worker(receiver, shared, waker, exit));
        }
        Self {
            shared,
            actions,
            exit,
        }
    }

    pub fn snapshot(&self) -> Arc<State> {
        Arc::clone(&self.shared.lock().unwrap())
    }

    pub fn check_now(&self) {
        let _ = self.actions.send(Action::CheckNow);
    }

    pub fn apply(&self) {
        let _ = self.actions.send(Action::Apply);
    }

    pub fn should_exit(&self) -> bool {
        self.exit.load(Ordering::Acquire)
    }
}

enum Action {
    CheckNow,
    Apply,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AssetKind {
    Installer,
    Portable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ApplyTarget {
    kind: AssetKind,
    target_exe: PathBuf,
    install_dir: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct Manifest {
    version: String,
    assets: Assets,
}

#[derive(Debug, Deserialize)]
struct Assets {
    installer: Option<Asset>,
    portable: Option<Asset>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
struct Asset {
    url: String,
    sha256: String,
    #[serde(default)]
    size: Option<u64>,
}

#[derive(Clone, Debug)]
struct Staged {
    version: String,
    path: PathBuf,
    sha256: String,
    size: u64,
    target: ApplyTarget,
}

fn worker(
    receiver: Receiver<Action>,
    shared: Arc<Mutex<Arc<State>>>,
    waker: Waker,
    exit: Arc<AtomicBool>,
) {
    cleanup_old_updates();
    let mut next_check = Instant::now() + INITIAL_CHECK_DELAY;
    let mut ready: Option<Staged> = None;
    loop {
        let wait = next_check.saturating_duration_since(Instant::now());
        let action = if wait.is_zero() {
            None
        } else {
            match receiver.recv_timeout(wait) {
                Ok(action) => Some(action),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        };
        match action {
            Some(Action::CheckNow) => {
                next_check = Instant::now() + CHECK_INTERVAL;
                perform_check(&shared, &waker, &mut ready, true);
            }
            Some(Action::Apply) => {
                let Some(staged) = ready.take() else {
                    continue;
                };
                let version = staged.version.clone();
                if let Err(err) = verify_file(&staged.path, &staged.sha256, staged.size) {
                    log_line(&format!("更新包应用前校验失败：{err}"));
                    set_state(
                        &shared,
                        &waker,
                        State::Failed {
                            message: err,
                            manual: true,
                        },
                    );
                    continue;
                }
                match launch_helper(&staged) {
                    Ok(()) => {
                        set_state(
                            &shared,
                            &waker,
                            State::Applying {
                                version: version.clone(),
                            },
                        );
                        exit.store(true, Ordering::Release);
                        waker.wake();
                        break;
                    }
                    Err(err) => {
                        log_line(&format!("启动更新失败：{err}"));
                        set_state(
                            &shared,
                            &waker,
                            State::Failed {
                                message: err,
                                manual: true,
                            },
                        );
                    }
                }
            }
            None => {
                next_check = Instant::now() + CHECK_INTERVAL;
                perform_check(&shared, &waker, &mut ready, false);
            }
        }
    }
}

fn set_state(shared: &Arc<Mutex<Arc<State>>>, waker: &Waker, next: State) {
    let mut guard = shared.lock().unwrap();
    if **guard == next {
        return;
    }
    *guard = Arc::new(next);
    drop(guard);
    waker.wake();
}

fn perform_check(
    shared: &Arc<Mutex<Arc<State>>>,
    waker: &Waker,
    ready: &mut Option<Staged>,
    manual: bool,
) {
    set_state(shared, waker, State::Checking { manual });
    let manifest = match fetch_manifest(manual) {
        Ok(manifest) => manifest,
        Err(err) => {
            if manual {
                log_line(&format!("手动检查更新失败：{err}"));
            }
            set_state(
                shared,
                waker,
                State::Failed {
                    message: err,
                    manual,
                },
            );
            return;
        }
    };
    let current = match parse_version(CURRENT_VERSION) {
        Ok(version) => version,
        Err(err) => {
            set_state(
                shared,
                waker,
                State::Failed {
                    message: err,
                    manual,
                },
            );
            return;
        }
    };
    let latest = match parse_version(&manifest.version) {
        Ok(version) => version,
        Err(err) => {
            set_state(
                shared,
                waker,
                State::Failed {
                    message: err,
                    manual,
                },
            );
            return;
        }
    };
    if latest <= current {
        *ready = None;
        set_state(shared, waker, State::UpToDate { manual });
        return;
    }
    let version = latest.to_string();
    if let Some(staged) = ready.as_ref()
        && staged.version == version
        && verify_file(&staged.path, &staged.sha256, staged.size).is_ok()
    {
        set_state(shared, waker, State::Ready { version });
        return;
    }
    let target = match resolve_apply_target() {
        Ok(target) => target,
        Err(err) => {
            set_state(
                shared,
                waker,
                State::Failed {
                    message: err,
                    manual,
                },
            );
            return;
        }
    };
    set_state(
        shared,
        waker,
        State::Downloading {
            version: version.clone(),
        },
    );
    match download_asset(&manifest, &latest, target) {
        Ok(staged) => {
            let version = staged.version.clone();
            *ready = Some(staged);
            set_state(shared, waker, State::Ready { version });
        }
        Err(err) => {
            *ready = None;
            if manual {
                log_line(&format!("下载更新失败：{err}"));
            }
            set_state(
                shared,
                waker,
                State::Failed {
                    message: err,
                    manual,
                },
            );
        }
    }
}

fn fetch_manifest(manual: bool) -> Result<Manifest, String> {
    let (url, overridden) = manifest_url();
    let manifest = fetch_manifest_from(&url, overridden)?;
    if manual {
        log_line(&format!(
            "获取更新清单成功：latest={}",
            manifest.version.trim()
        ));
    }
    Ok(manifest)
}

fn fetch_manifest_from(url: &str, allow_local_http: bool) -> Result<Manifest, String> {
    if !url_allowed(url, allow_local_http) {
        return Err("更新清单地址必须使用 HTTPS".to_owned());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls_config())
        .timeout_global(Some(MANIFEST_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = agent
        .get(url)
        .header("Accept", "application/json")
        .header("User-Agent", format!("rbar/{CURRENT_VERSION}"))
        .call()
        .map_err(|err| format!("无法连接更新服务器：{err}"))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("更新服务器返回 HTTP {status}"));
    }
    let text = response
        .body_mut()
        .with_config()
        .limit(MAX_MANIFEST_BYTES)
        .read_to_string()
        .map_err(|err| format!("读取更新清单失败：{err}"))?;
    parse_manifest(&text)
}

fn manifest_url() -> (String, bool) {
    if let Ok(url) = std::env::var("RBAR_UPDATE_MANIFEST") {
        let url = url.trim();
        if !url.is_empty() {
            return (url.to_owned(), true);
        }
    }
    (DEFAULT_MANIFEST_URL.to_owned(), false)
}

fn url_allowed(url: &str, allow_local_http: bool) -> bool {
    url.starts_with("https://") || (allow_local_http && is_local_http(url))
}

fn is_local_http(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    authority == "127.0.0.1"
        || authority.starts_with("127.0.0.1:")
        || authority == "localhost"
        || authority.starts_with("localhost:")
}

fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let manifest: Manifest =
        serde_json::from_str(text).map_err(|err| format!("更新清单格式错误：{err}"))?;
    parse_version(&manifest.version)?;
    if manifest.assets.installer.is_none() && manifest.assets.portable.is_none() {
        return Err("更新清单缺少安装包".to_owned());
    }
    Ok(manifest)
}

fn parse_version(text: &str) -> Result<Version, String> {
    let trimmed = text.trim();
    let trimmed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    Version::parse(trimmed).map_err(|err| format!("版本号无效 {text:?}：{err}"))
}

fn tls_config() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .build()
}

fn download_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(tls_config())
        .timeout_connect(Some(DOWNLOAD_CONNECT_TIMEOUT))
        .timeout_recv_response(Some(DOWNLOAD_RESPONSE_TIMEOUT))
        .timeout_per_read(Some(DOWNLOAD_READ_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into()
}

fn download_asset(
    manifest: &Manifest,
    version: &Version,
    target: ApplyTarget,
) -> Result<Staged, String> {
    download_asset_to(manifest, version, target, manifest_url().1, &update_dir())
}

fn download_asset_to(
    manifest: &Manifest,
    version: &Version,
    target: ApplyTarget,
    allow_local_http: bool,
    dir: &Path,
) -> Result<Staged, String> {
    let asset = match target.kind {
        AssetKind::Installer => manifest.assets.installer.as_ref(),
        AssetKind::Portable => manifest.assets.portable.as_ref(),
    }
    .ok_or_else(|| "更新清单缺少当前安装方式对应的文件".to_owned())?;
    validate_asset(asset, allow_local_http)?;
    if let Some(size) = asset.size
        && size > MAX_DOWNLOAD_BYTES
    {
        return Err("更新包体积超出限制".to_owned());
    }
    fs::create_dir_all(dir).map_err(|err| format!("无法创建更新目录：{err}"))?;
    let suffix = match target.kind {
        AssetKind::Installer => "setup.exe",
        AssetKind::Portable => "rbar.exe",
    };
    let file_name = format!("rbar-{version}-{suffix}");
    let final_path = dir.join(&file_name);
    let tmp_path = dir.join(format!("{file_name}.part"));
    let _ = fs::remove_file(&tmp_path);

    let result = (|| -> Result<(u64, String), String> {
        let agent = download_agent();
        let response = agent
            .get(&asset.url)
            .header("Accept", "application/octet-stream")
            .header("User-Agent", format!("rbar/{CURRENT_VERSION}"))
            .call()
            .map_err(|err| format!("下载更新失败：{err}"))?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(format!("下载更新失败：HTTP {status}"));
        }
        let expected_len = response.body().content_length();
        if let Some(len) = expected_len
            && len > MAX_DOWNLOAD_BYTES
        {
            return Err("更新包体积超出限制".to_owned());
        }
        let mut reader = response.into_body().into_reader();
        let mut file = BufWriter::new(
            File::create(&tmp_path).map_err(|err| format!("无法创建更新文件：{err}"))?,
        );
        let mut hasher = Sha256::new();
        let mut total = 0u64;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = reader
                .read(&mut buffer)
                .map_err(|err| format!("下载更新中断：{err}"))?;
            if read == 0 {
                break;
            }
            total += read as u64;
            if total > MAX_DOWNLOAD_BYTES {
                return Err("更新包体积超出限制".to_owned());
            }
            hasher.update(&buffer[..read]);
            file.write_all(&buffer[..read])
                .map_err(|err| format!("写入更新文件失败：{err}"))?;
        }
        file.flush()
            .map_err(|err| format!("写入更新文件失败：{err}"))?;
        if let Some(expected) = expected_len
            && expected != total
        {
            return Err("更新包下载不完整".to_owned());
        }
        if let Some(expected) = asset.size
            && expected != total
        {
            return Err("更新包大小与清单不一致".to_owned());
        }
        let digest = hex(&hasher.finalize());
        if !digest.eq_ignore_ascii_case(&asset.sha256) {
            return Err("更新包 SHA-256 校验失败".to_owned());
        }
        Ok((total, digest))
    })();

    let (size, digest) = match result {
        Ok(value) => value,
        Err(err) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
    };
    if let Err(err) = fs::rename(&tmp_path, &final_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("无法保存更新文件：{err}"));
    }
    Ok(Staged {
        version: version.to_string(),
        path: final_path,
        sha256: digest,
        size,
        target,
    })
}

fn validate_asset(asset: &Asset, allow_local_http: bool) -> Result<(), String> {
    if !url_allowed(&asset.url, allow_local_http) {
        return Err("更新包地址必须使用 HTTPS".to_owned());
    }
    if asset.sha256.len() != 64 || !asset.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("更新清单中的 SHA-256 无效".to_owned());
    }
    Ok(())
}

fn verify_file(path: &Path, expected_sha256: &str, expected_size: u64) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|err| format!("无法读取更新包：{err}"))?;
    if metadata.len() != expected_size {
        return Err("更新包大小校验失败".to_owned());
    }
    let mut file = File::open(path).map_err(|err| format!("无法打开更新包：{err}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|err| format!("校验更新包失败：{err}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hex(&hasher.finalize());
    if !digest.eq_ignore_ascii_case(expected_sha256) {
        return Err("更新包 SHA-256 校验失败".to_owned());
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("rbar")
}

fn update_dir() -> PathBuf {
    data_dir().join("updates")
}

fn log_path() -> PathBuf {
    data_dir().join("update.log")
}

fn log_line(message: &str) {
    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "[{stamp}] {message}");
    }
}

fn cleanup_old_updates() {
    let Ok(entries) = fs::read_dir(update_dir()) else {
        return;
    };
    let Some(cutoff) = SystemTime::now().checked_sub(CLEANUP_AGE) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let old = entry
            .metadata()
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .is_some_and(|modified| modified < cutoff);
        if old {
            let _ = fs::remove_file(path);
        }
    }
}

fn resolve_apply_target() -> Result<ApplyTarget, String> {
    let current = std::env::current_exe().map_err(|err| format!("无法定位 rbar.exe：{err}"))?;
    let parent = current
        .parent()
        .ok_or_else(|| "无法定位 rbar.exe 所在目录".to_owned())?;
    if let Some(dir) = installed_dir()
        && same_path(&dir, parent)
    {
        return Ok(ApplyTarget {
            kind: AssetKind::Installer,
            target_exe: dir.join("rbar.exe"),
            install_dir: Some(dir),
        });
    }
    if parent.join("unins000.exe").is_file() {
        return Ok(ApplyTarget {
            kind: AssetKind::Installer,
            target_exe: parent.join("rbar.exe"),
            install_dir: Some(parent.to_path_buf()),
        });
    }
    Ok(ApplyTarget {
        kind: AssetKind::Portable,
        target_exe: current,
        install_dir: None,
    })
}

fn installed_dir() -> Option<PathBuf> {
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .find_map(|root| registry_value(root, UNINSTALL_KEY, "InstallLocation"))
        .map(|value| {
            let trimmed = value.trim().trim_matches('"');
            PathBuf::from(trimmed.trim_end_matches(['\\', '/']))
        })
}

fn registry_value(root: HKEY, subkey: &str, name: &str) -> Option<String> {
    let subkey = wide(subkey);
    let name = wide(name);
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let mut kind = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    let status = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS
        || size == 0
        || size > 32 * 1024
        || !(kind == REG_SZ || kind == REG_EXPAND_SZ)
    {
        let _ = unsafe { RegCloseKey(key) };
        return None;
    }
    let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
    let mut written = size;
    let status = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(buffer.as_mut_ptr().cast::<u8>()),
            Some(&mut written),
        )
    };
    let _ = unsafe { RegCloseKey(key) };
    if status != ERROR_SUCCESS {
        return None;
    }
    let len = (written as usize / 2).min(buffer.len());
    let text = String::from_utf16_lossy(&buffer[..len]);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn same_path(a: &Path, b: &Path) -> bool {
    fn normalize(path: &Path) -> String {
        let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        resolved
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    }
    normalize(a) == normalize(b)
}

fn launch_helper(staged: &Staged) -> Result<(), String> {
    let current = std::env::current_exe().map_err(|err| format!("无法定位 rbar.exe：{err}"))?;
    let dir = update_dir();
    fs::create_dir_all(&dir).map_err(|err| format!("无法创建更新目录：{err}"))?;
    let helper_path = dir.join(format!("rbar-update-helper-{}.exe", std::process::id()));
    let _ = fs::remove_file(&helper_path);
    fs::copy(&current, &helper_path).map_err(|err| format!("无法准备更新助手：{err}"))?;

    let mut command = Command::new(&helper_path);
    command
        .arg(APPLY_FLAG)
        .arg("--mode")
        .arg(match staged.target.kind {
            AssetKind::Installer => "installer",
            AssetKind::Portable => "portable",
        })
        .arg("--parent")
        .arg(std::process::id().to_string())
        .arg("--target")
        .arg(&staged.target.target_exe)
        .arg("--payload")
        .arg(&staged.path)
        .arg("--version")
        .arg(&staged.version)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(install_dir) = &staged.target.install_dir {
        command.arg("--dir").arg(install_dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW.0);
    }
    command.spawn().map_err(|err| {
        let _ = fs::remove_file(&helper_path);
        format!("无法启动更新助手：{err}")
    })?;
    log_line(&format!(
        "已启动更新助手：{} -> v{}",
        helper_path.display(),
        staged.version
    ));
    Ok(())
}

/// 主程序入口先调用；带 `--apply-update` 时运行更新助手并返回退出码。
pub fn run_helper_if_requested(args: &[String]) -> Option<i32> {
    if args.get(1).map(String::as_str) != Some(APPLY_FLAG) {
        return None;
    }
    let code = match parse_helper_args(&args[2..]) {
        Ok(helper) => {
            log_line(&format!(
                "更新助手启动：mode={:?} target={} payload={}",
                helper.kind,
                helper.target.display(),
                helper.payload.display()
            ));
            match apply_update(&helper) {
                Ok(()) => {
                    log_line("更新应用完成");
                    0
                }
                Err(err) => {
                    log_line(&format!("更新应用失败：{err}"));
                    1
                }
            }
        }
        Err(err) => {
            log_line(&format!("更新助手参数错误：{err}"));
            2
        }
    };
    Some(code)
}

#[derive(Debug, PartialEq, Eq)]
struct HelperArgs {
    kind: AssetKind,
    parent: u32,
    target: PathBuf,
    payload: PathBuf,
    install_dir: Option<PathBuf>,
    version: String,
}

fn parse_helper_args(args: &[String]) -> Result<HelperArgs, String> {
    let mut kind = None;
    let mut parent = None;
    let mut target = None;
    let mut payload = None;
    let mut install_dir = None;
    let mut version = String::new();
    let mut iter = args.iter();
    while let Some(flag) = iter.next() {
        let value = iter
            .next()
            .ok_or_else(|| format!("参数 {flag} 缺少值"))?
            .clone();
        match flag.as_str() {
            "--mode" => {
                kind = Some(match value.as_str() {
                    "installer" => AssetKind::Installer,
                    "portable" => AssetKind::Portable,
                    _ => return Err(format!("未知更新模式：{value}")),
                });
            }
            "--parent" => {
                parent = Some(
                    value
                        .parse::<u32>()
                        .map_err(|_| format!("无效进程号：{value}"))?,
                );
            }
            "--target" => target = Some(PathBuf::from(value)),
            "--payload" => payload = Some(PathBuf::from(value)),
            "--dir" => install_dir = Some(PathBuf::from(value)),
            "--version" => version = value,
            _ => return Err(format!("未知参数：{flag}")),
        }
    }
    let kind = kind.ok_or("缺少 --mode")?;
    let parent = parent.ok_or("缺少 --parent")?;
    let target = target.ok_or("缺少 --target")?;
    let payload = payload.ok_or("缺少 --payload")?;
    if kind == AssetKind::Installer && install_dir.is_none() {
        return Err("安装模式缺少 --dir".to_owned());
    }
    Ok(HelperArgs {
        kind,
        parent,
        target,
        payload,
        install_dir,
        version,
    })
}

fn apply_update(args: &HelperArgs) -> Result<(), String> {
    if args.version.is_empty() {
        log_line("更新助手未提供版本号");
    }
    wait_for_process(args.parent, Duration::from_secs(60));
    match args.kind {
        AssetKind::Installer => apply_installer(args),
        AssetKind::Portable => apply_portable(args),
    }
}

fn wait_for_process(pid: u32, timeout: Duration) {
    if pid == 0 {
        return;
    }
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let wait = timeout.as_millis().min(u128::from(u32::MAX)) as u32;
            let _ = WaitForSingleObject(handle, wait);
            let _ = CloseHandle(handle);
        }
    }
}

fn apply_installer(args: &HelperArgs) -> Result<(), String> {
    let install_dir = args
        .install_dir
        .as_ref()
        .ok_or_else(|| "安装模式缺少安装目录".to_owned())?;
    if !args.payload.is_file() {
        return Err("安装包不存在".to_owned());
    }
    let _ = fs::create_dir_all(update_dir());
    let install_log = update_dir().join("install.log");
    let raw_args = format!(
        "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /DIR=\"{}\" /LOG=\"{}\"",
        install_dir.display(),
        install_log.display()
    );
    let mut command = Command::new(&args.payload);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.raw_arg(raw_args);
        command.creation_flags(CREATE_NO_WINDOW.0);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let status = command
        .status()
        .map_err(|err| format!("无法启动安装程序：{err}"))?;
    let code = status.code().unwrap_or(-1);
    log_line(&format!("安装程序退出码：{code}"));
    if !matches!(code, 0 | 3010 | 3011) {
        let _ = launch_process(&args.target);
        return Err(format!("安装程序失败，退出码 {code}"));
    }
    launch_process(&args.target)?;
    let _ = fs::remove_file(&args.payload);
    Ok(())
}

fn apply_portable(args: &HelperArgs) -> Result<(), String> {
    if !args.payload.is_file() {
        return Err("更新文件不存在".to_owned());
    }
    let target = &args.target;
    let parent = target
        .parent()
        .ok_or_else(|| "无效的目标程序路径".to_owned())?;
    let file_name = target
        .file_name()
        .ok_or_else(|| "无效的目标文件名".to_owned())?
        .to_string_lossy();
    let tmp = parent.join(format!("{file_name}.update"));
    let backup = parent.join(format!("{file_name}.old"));
    let _ = fs::remove_file(&tmp);
    let _ = fs::remove_file(&backup);
    fs::copy(&args.payload, &tmp).map_err(|err| format!("复制更新文件失败：{err}"))?;
    let had_target = target.exists();
    if had_target && let Err(err) = fs::rename(target, &backup) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("备份旧版本失败：{err}"));
    }
    if let Err(err) = fs::rename(&tmp, target) {
        if had_target {
            let _ = fs::rename(&backup, target);
        }
        let _ = fs::remove_file(&tmp);
        return Err(format!("替换程序文件失败：{err}"));
    }
    let mut child = match launch_process(target) {
        Ok(child) => child,
        Err(err) => {
            restore_portable(target, &backup, had_target);
            return Err(err);
        }
    };
    thread::sleep(Duration::from_millis(1500));
    match child.try_wait() {
        Ok(Some(status)) => {
            restore_portable(target, &backup, had_target);
            Err(format!("新版本启动后立即退出：{status}"))
        }
        Ok(None) => {
            let _ = fs::remove_file(&backup);
            let _ = fs::remove_file(&args.payload);
            Ok(())
        }
        Err(_) => {
            let _ = fs::remove_file(&backup);
            let _ = fs::remove_file(&args.payload);
            Ok(())
        }
    }
}

fn restore_portable(target: &Path, backup: &Path, had_target: bool) {
    let _ = fs::remove_file(target);
    if had_target {
        let _ = fs::rename(backup, target);
        let _ = launch_process(target);
    }
}

fn launch_process(path: &Path) -> Result<Child, String> {
    Command::new(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("无法启动 {}：{err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions_with_optional_prefix() {
        assert_eq!(parse_version("v0.3.0").unwrap().to_string(), "0.3.0");
        assert_eq!(parse_version(" 1.2.3 ").unwrap().to_string(), "1.2.3");
        assert!(parse_version("not-a-version").is_err());
    }

    #[test]
    fn compares_versions_using_semver() {
        let current = parse_version("0.2.0").unwrap();
        assert!(parse_version("0.3.0").unwrap() > current);
        assert!(parse_version("0.2.1").unwrap() > current);
        assert!(parse_version("0.2.0").unwrap() <= current);
        assert!(parse_version("0.1.9").unwrap() <= current);
    }

    #[test]
    fn sha256_matches_known_vector() {
        let mut hasher = Sha256::new();
        hasher.update(b"abc");
        assert_eq!(
            hex(&hasher.finalize()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn parses_and_validates_manifest() {
        let text = r#"{
            "version": "0.3.0",
            "assets": {
                "installer": {
                    "url": "https://github.com/Serein-sz/rbar/releases/download/v0.3.0/rbar-v0.3.0-x86_64-pc-windows-msvc-setup.exe",
                    "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    "size": 1234
                },
                "portable": {
                    "url": "https://github.com/Serein-sz/rbar/releases/download/v0.3.0/rbar-v0.3.0-x86_64-pc-windows-msvc.exe",
                    "sha256": "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
                    "size": 456
                }
            }
        }"#;
        let manifest = parse_manifest(text).unwrap();
        assert_eq!(manifest.version, "0.3.0");
        assert!(validate_asset(manifest.assets.installer.as_ref().unwrap(), false).is_ok());
        assert!(validate_asset(manifest.assets.portable.as_ref().unwrap(), false).is_ok());
        assert!(parse_manifest("{}").is_err());
        assert!(
            parse_manifest(
                r#"{"version":"x","assets":{"portable":{"url":"https://a","sha256":"abcd"}}}"#
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_insecure_asset_urls() {
        let asset = Asset {
            url: "http://example.com/rbar.exe".into(),
            sha256: "0".repeat(64),
            size: None,
        };
        assert!(validate_asset(&asset, false).is_err());
        assert!(validate_asset(&asset, true).is_err());
        let local = Asset {
            url: "http://127.0.0.1:8080/rbar.exe".into(),
            ..asset.clone()
        };
        assert!(validate_asset(&local, false).is_err());
        assert!(validate_asset(&local, true).is_ok());
        let lookalike = Asset {
            url: "http://localhost.evil.example/rbar.exe".into(),
            ..asset.clone()
        };
        assert!(validate_asset(&lookalike, true).is_err());
        let bad_hash = Asset {
            url: "https://example.com/rbar.exe".into(),
            sha256: "zz".repeat(32),
            size: None,
        };
        assert!(validate_asset(&bad_hash, false).is_err());
    }

    #[test]
    fn parses_helper_arguments() {
        let args = vec![
            "--mode".into(),
            "installer".into(),
            "--parent".into(),
            "42".into(),
            "--target".into(),
            r"D:\soft\rbar\rbar.exe".into(),
            "--payload".into(),
            r"C:\Temp\setup.exe".into(),
            "--dir".into(),
            r"D:\soft\rbar".into(),
            "--version".into(),
            "0.3.0".into(),
        ];
        let helper = parse_helper_args(&args).unwrap();
        assert_eq!(helper.kind, AssetKind::Installer);
        assert_eq!(helper.parent, 42);
        assert_eq!(helper.version, "0.3.0");
        assert_eq!(helper.install_dir.unwrap(), PathBuf::from(r"D:\soft\rbar"));

        let portable = vec![
            "--mode".into(),
            "portable".into(),
            "--parent".into(),
            "7".into(),
            "--target".into(),
            r"C:\apps\rbar.exe".into(),
            "--payload".into(),
            r"C:\Temp\rbar-new.exe".into(),
        ];
        let helper = parse_helper_args(&portable).unwrap();
        assert_eq!(helper.kind, AssetKind::Portable);
        assert!(helper.install_dir.is_none());
        assert!(parse_helper_args(&args[..2]).is_err());
    }

    fn serve_once(body: Vec<u8>) -> (String, thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        });
        (format!("http://{addr}/latest.json"), handle)
    }

    #[test]
    fn fetches_manifest_over_http() {
        let json = r#"{
            "version": "0.3.0",
            "assets": {
                "portable": {
                    "url": "https://github.com/Serein-sz/rbar/releases/download/v0.3.0/rbar-v0.3.0-x86_64-pc-windows-msvc.exe",
                    "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    "size": 10
                }
            }
        }"#;
        let (url, handle) = serve_once(json.as_bytes().to_vec());
        let manifest = fetch_manifest_from(&url, true).unwrap();
        handle.join().unwrap();
        assert_eq!(
            parse_version(&manifest.version).unwrap().to_string(),
            "0.3.0"
        );
        assert!(fetch_manifest_from(&url, false).is_err());
    }

    #[test]
    fn downloads_and_verifies_asset_from_manifest() {
        let payload = b"verified update payload".to_vec();
        let mut hasher = Sha256::new();
        hasher.update(&payload);
        let digest = hex(&hasher.finalize());

        let dir = std::env::temp_dir().join(format!("rbar-update-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (url, handle) = serve_once(payload.clone());
        let manifest = Manifest {
            version: "0.3.0".into(),
            assets: Assets {
                installer: None,
                portable: Some(Asset {
                    url,
                    sha256: digest.clone(),
                    size: Some(payload.len() as u64),
                }),
            },
        };
        let target = ApplyTarget {
            kind: AssetKind::Portable,
            target_exe: PathBuf::from(r"C:\apps\rbar.exe"),
            install_dir: None,
        };
        let version = parse_version("0.3.0").unwrap();
        let staged = download_asset_to(&manifest, &version, target, true, &dir).unwrap();
        handle.join().unwrap();
        assert_eq!(fs::read(&staged.path).unwrap(), payload);
        assert_eq!(staged.sha256, digest);
        assert_eq!(staged.size, payload.len() as u64);
        assert!(verify_file(&staged.path, &digest, staged.size).is_ok());
        assert!(verify_file(&staged.path, &"0".repeat(64), staged.size).is_err());

        let (bad_url, bad_handle) = serve_once(payload.clone());
        let bad_manifest = Manifest {
            version: "0.3.0".into(),
            assets: Assets {
                installer: Some(Asset {
                    url: bad_url,
                    sha256: "0".repeat(64),
                    size: Some(payload.len() as u64),
                }),
                portable: None,
            },
        };
        let bad_target = ApplyTarget {
            kind: AssetKind::Installer,
            target_exe: PathBuf::from(r"C:\apps\rbar.exe"),
            install_dir: Some(PathBuf::from(r"C:\apps")),
        };
        let err = download_asset_to(&bad_manifest, &version, bad_target, true, &dir).unwrap_err();
        bad_handle.join().unwrap();
        assert!(err.contains("SHA-256"));
        assert!(!dir.join("rbar-0.3.0-setup.exe").exists());
        assert!(!dir.join("rbar-0.3.0-setup.exe.part").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
