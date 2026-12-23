#![cfg_attr(windows, windows_subsystem = "windows")]

mod agent_hooks;
mod app;
mod integrations;
mod platform;
mod tray;
mod ui;
mod updates;

use cpui::{Appearance, FontSpec, Locale, Options};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    if let Some(code) = updates::run_helper_if_requested(&args) {
        std::process::exit(code);
    }
    if let Some(code) = agent_hooks::run_if_requested(&args) {
        std::process::exit(code);
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    // cpui 使用逻辑像素，首次显示时也尽量贴合主屏顶部。
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) as f32 * 96.0 / GetDpiForSystem() as f32 };
    let options = Options::new("rbar")
        .appearance(Appearance::Dark)
        .theme(ui::popup::theme())
        .locale(Locale::zh_cn())
        .mono_font(FontSpec::Name("Cascadia Mono".into()))
        .focused(false)
        .skip_taskbar(true)
        .position(0, 0)
        .size(width, platform::appbar::HEIGHT_DIP)
        .decorations(false)
        .resizable(false)
        .always_on_top(true);
    cpui::run(options, app::Rbar::new(width))?;
    Ok(())
}
