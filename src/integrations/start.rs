//! 开始面板：开始菜单快捷方式枚举、应用启动与系统快捷操作。

use cpui::{Bitmap, Waker};
use std::collections::HashSet;
use std::ffi::c_void;
use std::fs;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP, HGDIOBJ,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::{
    EWX_REBOOT, EWX_SHUTDOWN, ExitWindowsEx, LockWorkStation, SHTDN_REASON_FLAG_PLANNED,
    SHTDN_REASON_MAJOR_APPLICATION,
};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_LBUTTON, VK_LWIN,
    VK_RBUTTON, VK_X,
};
use windows::Win32::UI::Shell::{
    SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, HICON, ICONINFO, SW_SHOWNORMAL,
};
use windows::core::{PCWSTR, w};

/// 重新打开面板时，超过该时长的应用列表会在后台刷新。
pub const REFRESH_AFTER: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuickAction {
    Terminal,
    Explorer,
    TaskManager,
    Settings,
    Lock,
    Sleep,
    Restart,
    Shutdown,
    AllApps,
    NativeStart,
}

impl QuickAction {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Terminal => "终端",
            Self::Explorer => "资源管理器",
            Self::TaskManager => "任务管理器",
            Self::Settings => "设置",
            Self::Lock => "锁定",
            Self::Sleep => "睡眠",
            Self::Restart => "重启",
            Self::Shutdown => "关机",
            Self::AllApps => "所有应用",
            Self::NativeStart => "系统开始菜单",
        }
    }

    /// 重启与关机需要二次确认，避免误触。
    pub const fn needs_confirm(self) -> bool {
        matches!(self, Self::Restart | Self::Shutdown)
    }
}

/// 悬停快速操作卡片上展示的安全操作。
pub const QUICK_ACTIONS: [QuickAction; 6] = [
    QuickAction::Terminal,
    QuickAction::Explorer,
    QuickAction::TaskManager,
    QuickAction::Settings,
    QuickAction::Lock,
    QuickAction::Sleep,
];

/// 开始面板中的快捷操作。
pub const PANEL_ACTIONS: [QuickAction; 4] = [
    QuickAction::Terminal,
    QuickAction::Explorer,
    QuickAction::TaskManager,
    QuickAction::Settings,
];

/// 开始面板中的电源操作。
pub const POWER_ACTIONS: [QuickAction; 4] = [
    QuickAction::Lock,
    QuickAction::Sleep,
    QuickAction::Restart,
    QuickAction::Shutdown,
];

pub fn run(action: QuickAction) {
    match action {
        QuickAction::Terminal => open_terminal(),
        QuickAction::Explorer => spawn("explorer.exe", &[]),
        QuickAction::TaskManager => spawn("taskmgr.exe", &[]),
        QuickAction::Settings => shell_open("ms-settings:"),
        QuickAction::Lock => unsafe {
            let _ = LockWorkStation();
        },
        QuickAction::Sleep => sleep(),
        QuickAction::Restart => power(false),
        QuickAction::Shutdown => power(true),
        QuickAction::AllApps => spawn("explorer.exe", &["shell:AppsFolder"]),
        QuickAction::NativeStart => send_win_key(),
    }
}

/// 模拟单独按下 Win 键，打开或关闭 Windows 开始菜单。
pub fn send_win_key() {
    send_keys(&[
        (VK_LWIN, KEYEVENTF_EXTENDEDKEY),
        (VK_LWIN, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
    ]);
}

/// 模拟 Win+X，打开系统快捷链接菜单。
pub fn send_quick_links() {
    send_keys(&[
        (VK_LWIN, KEYEVENTF_EXTENDEDKEY),
        (VK_X, KEYBD_EVENT_FLAGS::default()),
        (VK_X, KEYEVENTF_KEYUP),
        (VK_LWIN, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
    ]);
}

fn send_keys(keys: &[(VIRTUAL_KEY, KEYBD_EVENT_FLAGS)]) {
    let inputs: Vec<INPUT> = keys
        .iter()
        .map(|&(key, flags)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
        .collect();
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

/// 左键、右键当前是否按下，用于检测是否点击了开始面板外部。
pub fn mouse_buttons_down() -> (bool, bool) {
    unsafe {
        (
            GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000 != 0,
            GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000 != 0,
        )
    }
}

fn open_terminal() {
    if Command::new("wt.exe").spawn().is_ok() {
        return;
    }
    let _ = Command::new("powershell.exe").spawn();
}

fn spawn(program: &str, args: &[&str]) {
    let _ = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn shell_open(target: &str) {
    let target = wide(target);
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn sleep() {
    if unsafe { SetSuspendState(0, 0, 0) } == 0 {
        let _ = Command::new("rundll32.exe")
            .args(["powrprof.dll,SetSuspendState", "0,1,0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn();
    }
}

fn power(shutdown: bool) {
    let flags = if shutdown { EWX_SHUTDOWN } else { EWX_REBOOT };
    let reason = SHTDN_REASON_MAJOR_APPLICATION | SHTDN_REASON_FLAG_PLANNED;
    let requested = enable_shutdown_privilege() && unsafe { ExitWindowsEx(flags, reason) }.is_ok();
    if !requested {
        // 策略限制导致无法启用关机特权时，退回系统 shutdown 命令。
        let arg = if shutdown { "/s" } else { "/r" };
        let _ = Command::new("shutdown.exe")
            .args([arg, "/t", "0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn();
    }
}

fn enable_shutdown_privilege() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return false;
        }
        let mut enabled = false;
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(PCWSTR::null(), w!("SeShutdownPrivilege"), &mut luid).is_ok() {
            let privileges = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            enabled = AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None).is_ok();
        }
        let _ = CloseHandle(token);
        enabled
    }
}

/// 开始菜单中的单个应用快捷方式。
#[derive(Clone)]
pub struct Shortcut {
    pub name: String,
    pub path: PathBuf,
    pub icon: Option<Bitmap>,
}

#[derive(Default)]
pub struct Snapshot {
    pub shortcuts: Vec<Shortcut>,
    pub loaded: bool,
}

struct State {
    snapshot: Arc<Snapshot>,
    scanning: bool,
    scanned_at: Option<Instant>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            snapshot: Arc::new(Snapshot::default()),
            scanning: false,
            scanned_at: None,
        }
    }
}

/// 后台枚举开始菜单快捷方式并缓存图标。
pub struct Start {
    shared: Arc<Mutex<State>>,
    waker: Waker,
}

impl Start {
    pub fn new(waker: Waker) -> Self {
        let start = Self {
            shared: Arc::new(Mutex::new(State::default())),
            waker,
        };
        start.refresh();
        start
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        Arc::clone(&self.shared.lock().unwrap().snapshot)
    }

    pub fn refresh_if_stale(&self, max_age: Duration) {
        let stale = {
            let state = self.shared.lock().unwrap();
            state.scanned_at.is_none_or(|at| at.elapsed() >= max_age)
        };
        if stale {
            self.refresh();
        }
    }

    fn refresh(&self) {
        {
            let mut state = self.shared.lock().unwrap();
            if state.scanning {
                return;
            }
            state.scanning = true;
        }
        let shared = Arc::clone(&self.shared);
        let waker = self.waker.clone();
        thread::spawn(move || {
            let shortcuts = scan_shortcuts();
            let mut state = shared.lock().unwrap();
            state.snapshot = Arc::new(Snapshot {
                shortcuts,
                loaded: true,
            });
            state.scanning = false;
            state.scanned_at = Some(Instant::now());
            drop(state);
            waker.wake();
        });
    }
}

/// 打开开始菜单快捷方式，交给 Shell 解析目标与运行参数。
pub fn launch_shortcut(path: &Path) {
    let path = wide_os(path.as_os_str());
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn scan_shortcuts() -> Vec<Shortcut> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for dir in start_menu_dirs() {
        collect_shortcuts(&dir, &mut seen, &mut found);
    }
    found.sort_by(|a, b| {
        a.0.to_lowercase()
            .cmp(&b.0.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    found
        .into_iter()
        .map(|(name, path)| {
            let icon = icon_bitmap(&path);
            Shortcut { name, path, icon }
        })
        .collect()
}

fn start_menu_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    if let Some(program_data) = std::env::var_os("ProgramData") {
        dirs.push(
            PathBuf::from(program_data)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    dirs
}

fn collect_shortcuts(dir: &Path, seen: &mut HashSet<String>, out: &mut Vec<(String, PathBuf)>) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("Startup")
                {
                    continue;
                }
                stack.push(path);
            } else {
                add_shortcut(&path, seen, out);
            }
        }
    }
}

fn add_shortcut(path: &Path, seen: &mut HashSet<String>, out: &mut Vec<(String, PathBuf)>) {
    if !is_shortcut(path) {
        return;
    }
    let Some(name) = shortcut_name(path) else {
        return;
    };
    if is_skipped(&name) {
        return;
    }
    if seen.insert(name.to_lowercase()) {
        out.push((name, path.to_path_buf()));
    }
}

fn is_shortcut(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "lnk" | "url" | "appref-ms"
            )
        })
}

fn shortcut_name(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    let mut name = stem.trim();
    for suffix in [" - Shortcut", " - 快捷方式"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped.trim();
            break;
        }
    }
    (!name.is_empty()).then(|| name.to_owned())
}

fn is_skipped(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.starts_with("uninstall") || lower.starts_with("卸载")
}

fn icon_bitmap(path: &Path) -> Option<Bitmap> {
    let path = wide_os(path.as_os_str());
    unsafe {
        let mut info = SHFILEINFOW::default();
        let ok = SHGetFileInfoW(
            PCWSTR(path.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if ok == 0 || info.hIcon.0.is_null() {
            return None;
        }
        let bitmap = icon_to_bitmap(info.hIcon);
        let _ = DestroyIcon(info.hIcon);
        bitmap
    }
}

fn icon_to_bitmap(icon: HICON) -> Option<Bitmap> {
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(icon, &mut info).ok()?;
        let result = if info.hbmColor.0.is_null() {
            None
        } else {
            color_bitmap_to_rgba(info.hbmColor, info.hbmMask)
        };
        if !info.hbmColor.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
        }
        if !info.hbmMask.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        }
        result
    }
}

fn color_bitmap_to_rgba(hbm_color: HBITMAP, hbm_mask: HBITMAP) -> Option<Bitmap> {
    unsafe {
        let mut bitmap = BITMAP::default();
        if GetObjectW(
            HGDIOBJ(hbm_color.0),
            size_of::<BITMAP>() as i32,
            Some(&mut bitmap as *mut _ as *mut c_void),
        ) == 0
        {
            return None;
        }
        let (width, height) = (bitmap.bmWidth, bitmap.bmHeight);
        if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
            return None;
        }
        let hdc = CreateCompatibleDC(None);
        if hdc.0.is_null() {
            return None;
        }
        let length = width as usize * height as usize * 4;
        let mut pixels = vec![0u8; length];
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = GetDIBits(
            hdc,
            hbm_color,
            0,
            height as u32,
            Some(pixels.as_mut_ptr() as *mut c_void),
            &mut header,
            DIB_RGB_COLORS,
        );
        let result = if lines == 0 {
            None
        } else {
            let has_alpha = pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0);
            if !has_alpha {
                apply_mask_alpha(hdc, hbm_mask, width, height, &mut pixels);
            }
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            Bitmap::from_rgba(width as u32, height as u32, pixels)
        };
        let _ = DeleteDC(hdc);
        result
    }
}

/// 旧式 32 位图标没有 alpha 时，用 AND 掩码还原透明度（掩码为白处透明）。
unsafe fn apply_mask_alpha(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    hbm_mask: HBITMAP,
    width: i32,
    height: i32,
    pixels: &mut [u8],
) {
    if hbm_mask.0.is_null() {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        return;
    }
    let mut header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut mask = vec![0u8; width as usize * height as usize * 4];
    let lines = unsafe {
        GetDIBits(
            hdc,
            hbm_mask,
            0,
            height as u32,
            Some(mask.as_mut_ptr() as *mut c_void),
            &mut header,
            DIB_RGB_COLORS,
        )
    };
    if lines == 0 {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        return;
    }
    for (pixel, mask_pixel) in pixels
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(mask.as_chunks::<4>().0)
    {
        let transparent = mask_pixel[0] != 0 || mask_pixel[1] != 0 || mask_pixel[2] != 0;
        pixel[3] = if transparent { 0 } else { 255 };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn wide_os(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_names_strip_common_suffixes() {
        assert_eq!(
            shortcut_name(Path::new("Visual Studio Code.lnk")).as_deref(),
            Some("Visual Studio Code")
        );
        assert_eq!(
            shortcut_name(Path::new("Edge - Shortcut.lnk")).as_deref(),
            Some("Edge")
        );
        assert_eq!(
            shortcut_name(Path::new("记事本 - 快捷方式.lnk")).as_deref(),
            Some("记事本")
        );
        assert_eq!(shortcut_name(Path::new(" .lnk")), None);
    }

    #[test]
    fn shortcuts_deduplicate_by_name_and_skip_uninstallers() {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        add_shortcut(Path::new(r"C:\user\Chrome.lnk"), &mut seen, &mut out);
        add_shortcut(Path::new(r"C:\common\chrome.lnk"), &mut seen, &mut out);
        add_shortcut(
            Path::new(r"C:\common\Uninstall Foo.lnk"),
            &mut seen,
            &mut out,
        );
        add_shortcut(Path::new(r"C:\common\Notes.txt"), &mut seen, &mut out);
        add_shortcut(Path::new(r"C:\common\App.url"), &mut seen, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, "Chrome");
        assert_eq!(out[0].1, Path::new(r"C:\user\Chrome.lnk"));
        assert_eq!(out[1].0, "App");
    }

    #[test]
    fn action_labels_and_confirmation_flags() {
        assert_eq!(QuickAction::Terminal.label(), "终端");
        assert_eq!(QuickAction::Shutdown.label(), "关机");
        assert!(QuickAction::Restart.needs_confirm());
        assert!(QuickAction::Shutdown.needs_confirm());
        assert!(!QuickAction::Terminal.needs_confirm());
        assert!(!QUICK_ACTIONS.iter().any(|action| action.needs_confirm()));
        assert!(POWER_ACTIONS.iter().any(|action| action.needs_confirm()));
    }
}
