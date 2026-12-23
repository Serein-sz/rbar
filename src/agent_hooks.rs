//! AI 状态 hook 助手与 Claude Code / Codex hooks 配置安装、移除命令。

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};
use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE,
    STD_OUTPUT_HANDLE, WriteConsoleW,
};

use crate::integrations::agents::{self, Source};

const HOOK_FLAG: &str = "--agent-hook";
const HOOK_MARKER: &str = "--agent-hook";
const MAX_HOOK_STDIN: u64 = 256 * 1024;
const NOTIFICATION_MATCHER: &str = "agent_needs_input|elicitation_dialog|permission_prompt";

const CLAUDE_EVENTS: &[(&str, Option<&str>)] = &[
    ("SessionStart", None),
    ("UserPromptSubmit", None),
    ("PermissionRequest", None),
    ("Notification", Some(NOTIFICATION_MATCHER)),
    ("Interrupt", None),
    ("Stop", None),
    ("StopFailure", None),
    ("SessionEnd", None),
];

const CODEX_EVENTS: &[(&str, Option<&str>)] = &[
    ("SessionStart", None),
    ("UserPromptSubmit", None),
    ("PermissionRequest", None),
    ("Interrupt", None),
    ("Stop", None),
    ("SessionEnd", None),
];

pub fn run_if_requested(args: &[String]) -> Option<i32> {
    match args.get(1).map(String::as_str) {
        Some("--agent-hook") => {
            run_agent_hook(args.get(2).map(String::as_str));
            Some(0)
        }
        Some("--install-agent-hooks") => Some(run_install()),
        Some("--remove-agent-hooks") => Some(run_remove()),
        _ => None,
    }
}

/// hooks 在子进程里运行：只读 stdin，写事件文件，始终成功退出且不输出任何内容。
fn run_agent_hook(source: Option<&str>) {
    let Some(source) = source.and_then(Source::from_arg) else {
        return;
    };
    let stdin = std::io::stdin();
    let mut bytes = Vec::new();
    let mut reader = stdin.lock().take(MAX_HOOK_STDIN + 1);
    if reader.read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX_HOOK_STDIN {
        return;
    }
    let payload = String::from_utf8_lossy(&bytes);
    let _ = agents::record_hook_event(source, &payload);
}

#[derive(Default)]
struct HookPaths {
    claude: PathBuf,
    codex: PathBuf,
}

fn user_hook_paths() -> HookPaths {
    let home = env_dir("USERPROFILE")
        .or_else(|| env_dir("HOME"))
        .unwrap_or_else(|| PathBuf::from("."));
    let claude = env_dir("CLAUDE_CONFIG_DIR")
        .map(|dir| dir.join("settings.json"))
        .unwrap_or_else(|| home.join(".claude").join("settings.json"));
    let codex = env_dir("CODEX_HOME")
        .map(|dir| dir.join("hooks.json"))
        .unwrap_or_else(|| home.join(".codex").join("hooks.json"));
    HookPaths { claude, codex }
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn hook_command(exe: &Path, source: &str) -> String {
    let escaped = exe.to_string_lossy().replace('"', "\\\"");
    format!("\"{escaped}\" {HOOK_FLAG} {source}")
}

fn is_rbar_command(command: &str) -> bool {
    let tokens: Vec<&str> = command.split_whitespace().collect();
    tokens
        .windows(2)
        .any(|pair| pair[0] == HOOK_MARKER && matches!(pair[1], "claude" | "codex"))
}

fn handler_is_rbar(handler: &Value) -> bool {
    handler
        .as_object()
        .and_then(|object| object.get("command"))
        .and_then(Value::as_str)
        .is_some_and(is_rbar_command)
}

fn load_object(path: &Path) -> Result<Option<Map<String, Value>>, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("无法读取 {}：{err}", path.display())),
    };
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|err| format!("{} 不是有效的 JSON：{err}", path.display()))?;
    let object = value
        .as_object()
        .cloned()
        .ok_or_else(|| format!("{} 顶层必须是 JSON 对象", path.display()))?;
    Ok(Some(object))
}

fn strip_rbar_handlers(root: &mut Map<String, Value>) -> usize {
    let Some(hooks_val) = root.get_mut("hooks") else {
        return 0;
    };
    let Some(hooks) = hooks_val.as_object_mut() else {
        return 0;
    };
    let mut removed = 0;
    let mut empty_events = Vec::new();
    for (event, groups_val) in hooks.iter_mut() {
        let Some(groups) = groups_val.as_array_mut() else {
            continue;
        };
        let mut kept_groups = Vec::with_capacity(groups.len());
        for mut group in groups.drain(..) {
            let mut drop_group = false;
            if let Some(group_obj) = group.as_object_mut()
                && let Some(handlers) = group_obj.get_mut("hooks").and_then(Value::as_array_mut)
            {
                let before = handlers.len();
                handlers.retain(|handler| !handler_is_rbar(handler));
                let removed_here = before - handlers.len();
                removed += removed_here;
                if removed_here > 0 && handlers.is_empty() {
                    drop_group = true;
                }
            }
            if !drop_group {
                kept_groups.push(group);
            }
        }
        *groups = kept_groups;
        if groups.is_empty() {
            empty_events.push(event.clone());
        }
    }
    for event in empty_events {
        hooks.remove(&event);
    }
    if removed > 0 && hooks.is_empty() {
        root.remove("hooks");
    }
    removed
}

fn add_hook(
    root: &mut Map<String, Value>,
    event: &str,
    matcher: Option<&str>,
    command: &str,
) -> Result<(), String> {
    if !root.contains_key("hooks") {
        root.insert("hooks".into(), Value::Object(Map::new()));
    }
    let hooks = root
        .get_mut("hooks")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| "hooks 字段不是 JSON 对象".to_owned())?;
    if !hooks.contains_key(event) {
        hooks.insert(event.into(), Value::Array(Vec::new()));
    }
    let groups = hooks
        .get_mut(event)
        .and_then(Value::as_array_mut)
        .ok_or_else(|| format!("hooks.{event} 字段不是数组"))?;
    let mut handler = Map::new();
    handler.insert("type".into(), Value::String("command".into()));
    handler.insert("command".into(), Value::String(command.into()));
    let mut group = Map::new();
    if let Some(matcher) = matcher {
        group.insert("matcher".into(), Value::String(matcher.into()));
    }
    group.insert("hooks".into(), Value::Array(vec![Value::Object(handler)]));
    groups.push(Value::Object(group));
    Ok(())
}

fn install_root(
    root: &mut Map<String, Value>,
    specs: &[(&str, Option<&str>)],
    command: &str,
) -> Result<(), String> {
    strip_rbar_handlers(root);
    for (event, matcher) in specs {
        add_hook(root, event, *matcher, command)?;
    }
    Ok(())
}

fn serialize_object(root: &Map<String, Value>) -> Result<Vec<u8>, String> {
    let mut text = serde_json::to_string_pretty(&Value::Object(root.clone()))
        .map_err(|err| format!("无法序列化配置：{err}"))?;
    text.push('\n');
    Ok(text.into_bytes())
}

fn backup_path(path: &Path) -> PathBuf {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config".to_owned());
    let mut suffix = 0u32;
    loop {
        let extra = if suffix == 0 {
            String::new()
        } else {
            format!("-{suffix}")
        };
        let candidate = path.with_file_name(format!("{name}.rbar-{secs}{extra}.bak"));
        if !candidate.exists() {
            return candidate;
        }
        suffix += 1;
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("无法创建 {}：{err}", parent.display()))?;
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config".to_owned());
    let tmp = path.with_file_name(format!("{name}.rbar-tmp-{}", std::process::id()));
    fs::write(&tmp, bytes).map_err(|err| format!("无法写入 {}：{err}", tmp.display()))?;
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("无法更新 {}：{err}", path.display()));
    }
    Ok(())
}

fn write_config(root: &Map<String, Value>, path: &Path) -> Result<Option<PathBuf>, String> {
    let bytes = serialize_object(root)?;
    let backup = if path.exists() {
        let backup = backup_path(path);
        fs::copy(path, &backup)
            .map_err(|err| format!("无法备份 {} 到 {}：{err}", path.display(), backup.display()))?;
        Some(backup)
    } else {
        None
    };
    write_atomic(path, &bytes)?;
    Ok(backup)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct InstallReport {
    claude_changed: bool,
    codex_changed: bool,
    claude_backup: Option<PathBuf>,
    codex_backup: Option<PathBuf>,
}

fn install_hooks_at(
    claude_path: &Path,
    codex_path: &Path,
    exe: &Path,
) -> Result<InstallReport, String> {
    let claude_old = load_object(claude_path)?;
    let codex_old = load_object(codex_path)?;
    let claude_command = hook_command(exe, "claude");
    let codex_command = hook_command(exe, "codex");

    let (claude_old_value, claude_new) = match claude_old {
        Some(mut root) => {
            let old = Value::Object(root.clone());
            install_root(&mut root, CLAUDE_EVENTS, &claude_command)?;
            (old, root)
        }
        None => {
            let mut root = Map::new();
            install_root(&mut root, CLAUDE_EVENTS, &claude_command)?;
            (Value::Null, root)
        }
    };
    let (codex_old_value, codex_new) = match codex_old {
        Some(mut root) => {
            let old = Value::Object(root.clone());
            install_root(&mut root, CODEX_EVENTS, &codex_command)?;
            (old, root)
        }
        None => {
            let mut root = Map::new();
            install_root(&mut root, CODEX_EVENTS, &codex_command)?;
            (Value::Null, root)
        }
    };

    let claude_changed = Value::Object(claude_new.clone()) != claude_old_value;
    let codex_changed = Value::Object(codex_new.clone()) != codex_old_value;

    let mut report = InstallReport::default();
    if claude_changed {
        report.claude_backup = write_config(&claude_new, claude_path)?;
        report.claude_changed = true;
    }
    if codex_changed {
        report.codex_backup = write_config(&codex_new, codex_path)?;
        report.codex_changed = true;
    }
    Ok(report)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct RemoveReport {
    claude_removed: usize,
    codex_removed: usize,
    claude_backup: Option<PathBuf>,
    codex_backup: Option<PathBuf>,
    codex_file_removed: bool,
}

fn remove_hooks_at(claude_path: &Path, codex_path: &Path) -> Result<RemoveReport, String> {
    let claude_old = load_object(claude_path)?;
    let codex_old = load_object(codex_path)?;

    let mut claude_new = claude_old.clone();
    let mut claude_removed = 0;
    if let Some(root) = claude_new.as_mut() {
        claude_removed = strip_rbar_handlers(root);
    }
    let mut codex_new = codex_old.clone();
    let mut codex_removed = 0;
    if let Some(root) = codex_new.as_mut() {
        codex_removed = strip_rbar_handlers(root);
    }

    let mut report = RemoveReport {
        claude_removed,
        codex_removed,
        ..RemoveReport::default()
    };
    if claude_removed > 0
        && let Some(root) = claude_new.as_ref()
    {
        report.claude_backup = write_config(root, claude_path)?;
    }
    if codex_removed > 0
        && let Some(root) = codex_new.as_ref()
    {
        if root.is_empty() {
            if codex_path.exists() {
                let backup = backup_path(codex_path);
                fs::copy(codex_path, &backup).map_err(|err| {
                    format!(
                        "无法备份 {} 到 {}：{err}",
                        codex_path.display(),
                        backup.display()
                    )
                })?;
                fs::remove_file(codex_path)
                    .map_err(|err| format!("无法删除 {}：{err}", codex_path.display()))?;
                report.codex_backup = Some(backup);
                report.codex_file_removed = true;
            }
        } else {
            report.codex_backup = write_config(root, codex_path)?;
        }
    }
    Ok(report)
}

fn run_install() -> i32 {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(err) => {
            cli_err(&format!("安装 hooks 失败：无法定位当前程序：{err}\n"));
            return 1;
        }
    };
    let paths = user_hook_paths();
    match install_hooks_at(&paths.claude, &paths.codex, &exe) {
        Ok(report) => {
            let mut out = String::from("已安装 rbar AI 运行状态 hooks\n");
            out.push_str(&format!(
                "  Claude Code：{}（{}）\n",
                paths.claude.display(),
                if report.claude_changed {
                    "已更新"
                } else {
                    "已是最新"
                }
            ));
            if let Some(backup) = &report.claude_backup {
                out.push_str(&format!("    备份：{}\n", backup.display()));
            }
            out.push_str(&format!(
                "  Codex：{}（{}）\n",
                paths.codex.display(),
                if report.codex_changed {
                    "已更新"
                } else {
                    "已是最新"
                }
            ));
            if let Some(backup) = &report.codex_backup {
                out.push_str(&format!("    备份：{}\n", backup.display()));
            }
            out.push_str(&format!(
                "  Hook 命令：\"{}\" {HOOK_FLAG} claude|codex\n",
                exe.display()
            ));
            out.push_str(
                "  Codex 首次使用请在 /hooks 或桌面端 Settings → Hooks / Review hooks 中信任 rbar hooks。\n",
            );
            out.push_str("  已运行的 Claude Code / Codex 会话可能需要重启后才会加载 hooks。\n");
            cli_out(&out);
            0
        }
        Err(err) => {
            cli_err(&format!("安装 hooks 失败：{err}\n"));
            1
        }
    }
}

fn run_remove() -> i32 {
    let paths = user_hook_paths();
    match remove_hooks_at(&paths.claude, &paths.codex) {
        Ok(report) => {
            let mut out = String::from("已移除 rbar AI 运行状态 hooks\n");
            out.push_str(&format!(
                "  Claude Code：{}（{}）\n",
                paths.claude.display(),
                if report.claude_removed > 0 {
                    format!("移除 {} 条", report.claude_removed)
                } else {
                    "未发现 rbar hooks".to_owned()
                }
            ));
            if let Some(backup) = &report.claude_backup {
                out.push_str(&format!("    备份：{}\n", backup.display()));
            }
            out.push_str(&format!(
                "  Codex：{}（{}）\n",
                paths.codex.display(),
                if report.codex_file_removed {
                    format!("移除 {} 条并删除文件", report.codex_removed)
                } else if report.codex_removed > 0 {
                    format!("移除 {} 条", report.codex_removed)
                } else {
                    "未发现 rbar hooks".to_owned()
                }
            ));
            if let Some(backup) = &report.codex_backup {
                out.push_str(&format!("    备份：{}\n", backup.display()));
            }
            if let Err(err) = agents::request_clear() {
                out.push_str(&format!("  警告：无法清理运行状态：{err}\n"));
            }
            cli_out(&out);
            0
        }
        Err(err) => {
            cli_err(&format!("移除 hooks 失败：{err}\n"));
            1
        }
    }
}

fn write_cli(text: &str, error: bool) {
    let handle_id = if error {
        STD_ERROR_HANDLE
    } else {
        STD_OUTPUT_HANDLE
    };
    if write_handle(handle_id, text) {
        return;
    }
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
    if write_handle(handle_id, text) {
        return;
    }
    if let Ok(mut file) = fs::OpenOptions::new().write(true).open("CONOUT$") {
        use std::os::windows::io::AsRawHandle;
        let handle = HANDLE(file.as_raw_handle() as *mut _);
        let wide: Vec<u16> = text.encode_utf16().collect();
        if unsafe { WriteConsoleW(handle, &wide, None, None) }.is_err() {
            let _ = file.write_all(text.as_bytes());
        }
    }
}

fn write_handle(handle_id: STD_HANDLE, text: &str) -> bool {
    let Ok(handle) = (unsafe { GetStdHandle(handle_id) }) else {
        return false;
    };
    if handle.0.is_null() || handle == INVALID_HANDLE_VALUE {
        return false;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    if unsafe { WriteConsoleW(handle, &wide, None, None) }.is_ok() {
        return true;
    }
    use std::os::windows::io::FromRawHandle;
    let mut file = unsafe { fs::File::from_raw_handle(handle.0 as _) };
    let ok = file.write_all(text.as_bytes()).is_ok();
    std::mem::forget(file);
    ok
}

fn cli_out(text: &str) {
    write_cli(text, false);
}

fn cli_err(text: &str) {
    write_cli(text, true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "rbar-agent-hooks-{name}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos())
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn read_json(path: &Path) -> Value {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    fn hook_commands<'a>(root: &'a Value, event: &str) -> Vec<&'a str> {
        root["hooks"][event]
            .as_array()
            .map(|groups| {
                groups
                    .iter()
                    .flat_map(|group| {
                        group["hooks"]
                            .as_array()
                            .map(|handlers| handlers.as_slice())
                            .unwrap_or(&[])
                    })
                    .filter_map(|handler| handler["command"].as_str())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn installs_hooks_and_preserves_non_rbar_entries() {
        let temp = TempDir::new("preserve");
        let claude_path = temp.path().join("claude").join("settings.json");
        let codex_path = temp.path().join("codex").join("hooks.json");
        fs::create_dir_all(claude_path.parent().unwrap()).unwrap();
        fs::create_dir_all(codex_path.parent().unwrap()).unwrap();
        fs::write(
            &claude_path,
            serde_json::to_vec_pretty(&json!({
                "model": "claude",
                "hooks": {
                    "Stop": [
                        {"hooks": [{"type": "command", "command": "echo user"}]},
                        {"hooks": [{"type": "command", "command": "\"C:\\old\\rbar.exe\" --agent-hook claude"}]}
                    ],
                    "PreToolUse": [
                        {"matcher": "Bash", "hooks": [{"type": "command", "command": "echo guard"}]}
                    ]
                }
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            &codex_path,
            serde_json::to_vec_pretty(&json!({
                "hooks": {
                    "SessionStart": [
                        {"hooks": [{"type": "command", "command": "echo plugin"}]}
                    ]
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let exe = Path::new("C:\\Program Files\\rbar\\rbar.exe");
        let report = install_hooks_at(&claude_path, &codex_path, exe).unwrap();
        assert!(report.claude_changed && report.codex_changed);
        assert!(report.claude_backup.is_some() && report.codex_backup.is_some());

        let claude = read_json(&claude_path);
        assert_eq!(claude["model"], "claude");
        assert_eq!(hook_commands(&claude, "Stop").len(), 2);
        assert!(hook_commands(&claude, "Stop").contains(&"echo user"));
        assert_eq!(hook_commands(&claude, "PreToolUse"), ["echo guard"]);
        for (event, matcher) in CLAUDE_EVENTS {
            let commands = hook_commands(&claude, event);
            let rbar_commands: Vec<_> = commands
                .into_iter()
                .filter(|command| is_rbar_command(command))
                .collect();
            assert_eq!(rbar_commands.len(), 1, "{event} should have one rbar hook");
            assert_eq!(
                rbar_commands[0],
                "\"C:\\Program Files\\rbar\\rbar.exe\" --agent-hook claude"
            );
            if let Some(matcher) = matcher {
                let group = &claude["hooks"][event][0];
                assert_eq!(group["matcher"], *matcher);
            }
        }

        let codex = read_json(&codex_path);
        assert_eq!(hook_commands(&codex, "SessionStart").len(), 2);
        assert!(hook_commands(&codex, "SessionStart").contains(&"echo plugin"));
        for (event, _) in CODEX_EVENTS {
            let commands = hook_commands(&codex, event);
            let rbar_commands: Vec<_> = commands
                .into_iter()
                .filter(|command| is_rbar_command(command))
                .collect();
            assert_eq!(rbar_commands.len(), 1, "{event} should have one rbar hook");
            assert_eq!(
                rbar_commands[0],
                "\"C:\\Program Files\\rbar\\rbar.exe\" --agent-hook codex"
            );
        }
        assert!(hook_commands(&codex, "StopFailure").is_empty());
    }

    #[test]
    fn install_is_idempotent_and_replaces_old_rbar_path() {
        let temp = TempDir::new("idempotent");
        let claude_path = temp.path().join("settings.json");
        let codex_path = temp.path().join("hooks.json");
        let exe1 = Path::new("C:\\Apps\\rbar.exe");
        let first = install_hooks_at(&claude_path, &codex_path, exe1).unwrap();
        assert!(first.claude_changed && first.codex_changed);
        assert!(first.claude_backup.is_none() && first.codex_backup.is_none());

        let before_claude = fs::read(&claude_path).unwrap();
        let before_codex = fs::read(&codex_path).unwrap();
        let second = install_hooks_at(&claude_path, &codex_path, exe1).unwrap();
        assert!(!second.claude_changed && !second.codex_changed);
        assert!(second.claude_backup.is_none() && second.codex_backup.is_none());
        assert_eq!(fs::read(&claude_path).unwrap(), before_claude);
        assert_eq!(fs::read(&codex_path).unwrap(), before_codex);

        let exe2 = Path::new("D:\\Tools\\rbar.exe");
        let third = install_hooks_at(&claude_path, &codex_path, exe2).unwrap();
        assert!(third.claude_changed && third.codex_changed);
        assert!(third.claude_backup.is_some() && third.codex_backup.is_some());
        let claude = read_json(&claude_path);
        assert_eq!(
            hook_commands(&claude, "Stop"),
            ["\"D:\\Tools\\rbar.exe\" --agent-hook claude"]
        );
        let codex = read_json(&codex_path);
        assert_eq!(
            hook_commands(&codex, "Stop"),
            ["\"D:\\Tools\\rbar.exe\" --agent-hook codex"]
        );
        let backup = third.claude_backup.unwrap();
        assert_eq!(fs::read(backup).unwrap(), before_claude);
    }

    #[test]
    fn remove_only_removes_rbar_hooks_and_cleans_empty_files() {
        let temp = TempDir::new("remove");
        let claude_path = temp.path().join("settings.json");
        let codex_path = temp.path().join("hooks.json");
        fs::write(
            &claude_path,
            serde_json::to_vec_pretty(&json!({
                "theme": "dark",
                "hooks": {
                    "Stop": [{"hooks": [{"type": "command", "command": "echo keep"}]}]
                }
            }))
            .unwrap(),
        )
        .unwrap();
        install_hooks_at(&claude_path, &codex_path, Path::new("C:\\Apps\\rbar.exe")).unwrap();
        assert!(codex_path.exists());

        let report = remove_hooks_at(&claude_path, &codex_path).unwrap();
        assert_eq!(report.claude_removed, CLAUDE_EVENTS.len());
        assert_eq!(report.codex_removed, CODEX_EVENTS.len());
        assert!(report.codex_file_removed);
        assert!(!codex_path.exists());
        assert!(report.claude_backup.is_some() && report.codex_backup.is_some());

        let claude = read_json(&claude_path);
        assert_eq!(claude["theme"], "dark");
        assert_eq!(hook_commands(&claude, "Stop"), ["echo keep"]);
        for (event, _) in CLAUDE_EVENTS {
            if *event == "Stop" {
                continue;
            }
            assert!(
                claude["hooks"].get(*event).is_none(),
                "{event} should be removed"
            );
        }

        let again = remove_hooks_at(&claude_path, &codex_path).unwrap();
        assert_eq!(again, RemoveReport::default());
    }

    #[test]
    fn removing_settings_with_only_rbar_hooks_keeps_valid_settings_object() {
        let temp = TempDir::new("remove-only");
        let claude_path = temp.path().join("settings.json");
        let codex_path = temp.path().join("hooks.json");
        install_hooks_at(&claude_path, &codex_path, Path::new("C:\\Apps\\rbar.exe")).unwrap();
        let report = remove_hooks_at(&claude_path, &codex_path).unwrap();
        assert_eq!(report.claude_removed, CLAUDE_EVENTS.len());
        assert!(report.codex_file_removed);
        assert_eq!(read_json(&claude_path), json!({}));
    }

    #[test]
    fn invalid_json_aborts_without_modifying_either_file() {
        let temp = TempDir::new("invalid");
        let claude_path = temp.path().join("settings.json");
        let codex_path = temp.path().join("hooks.json");
        let original = b"{\"hooks\":{";
        fs::write(&claude_path, b"{\"ok\":true}").unwrap();
        fs::write(&codex_path, original).unwrap();
        let err = install_hooks_at(&claude_path, &codex_path, Path::new("C:\\Apps\\rbar.exe"))
            .unwrap_err();
        assert!(err.contains("不是有效的 JSON"));
        assert_eq!(fs::read(&claude_path).unwrap(), b"{\"ok\":true}");
        assert_eq!(fs::read(&codex_path).unwrap(), original);

        let remove_err = remove_hooks_at(&claude_path, &codex_path).unwrap_err();
        assert!(remove_err.contains("不是有效的 JSON"));
        assert_eq!(fs::read(&claude_path).unwrap(), b"{\"ok\":true}");
        assert_eq!(fs::read(&codex_path).unwrap(), original);
    }

    #[test]
    fn recognizes_only_rbar_agent_hook_commands() {
        assert!(is_rbar_command("\"C:\\a b\\rbar.exe\" --agent-hook claude"));
        assert!(is_rbar_command("\"C:\\a b\\rbar.exe\" --agent-hook codex"));
        assert!(!is_rbar_command("rbar.exe --agent-hook"));
        assert!(!is_rbar_command("sh -c \"--agent-hook claude\""));
        assert!(!is_rbar_command("echo --agent-hook other"));
        assert!(handler_is_rbar(
            &json!({"type": "command", "command": "\"x\" --agent-hook claude"})
        ));
        assert!(!handler_is_rbar(
            &json!({"type": "command", "command": "echo hi"})
        ));
        assert!(!handler_is_rbar(&json!("not object")));
    }
}
