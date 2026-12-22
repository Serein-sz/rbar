#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod integrations;
mod platform;
mod tray;
mod ui;

use cpui::{Appearance, FontSpec, Locale, Options};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    // cpui 使用逻辑像素，首次显示时也尽量贴合主屏顶部。
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) as f32 * 96.0 / GetDpiForSystem() as f32 };
    let options = Options::new("rbar")
        .appearance(Appearance::Dark)
        .theme(ui::clock_popup::theme())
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
