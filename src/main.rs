#![cfg_attr(windows, windows_subsystem = "windows")]

mod appbar;
mod desktop;
mod glaze;
mod ime;
mod metrics;
mod view;

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{App, Appearance, FontSpec, Options, Ui, Window};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, IsWindowVisible, SM_CXSCREEN};

#[derive(Default)]
struct Rbar {
    glaze: Option<glaze::Glaze>,
    bar: Option<appbar::AppBar>,
    metrics: metrics::Metrics,
    input: Option<ime::Monitor>,
}

impl App for Rbar {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if self.bar.is_none()
            && let Ok(handle) = ui.window_handle()
            && let RawWindowHandle::Win32(win32) = handle.as_raw()
        {
            let hwnd = HWND(win32.hwnd.get() as *mut _);
            // cpui 在首次显示前可能多次调用 ui，winit 显示窗口时还会重设样式。
            if unsafe { IsWindowVisible(hwnd) }.as_bool() {
                match appbar::attach(hwnd) {
                    Ok(bar) => self.bar = Some(bar),
                    Err(err) => eprintln!("无法初始化顶部栏: {err}"),
                }
            } else {
                ui.request_repaint();
            }
        }
        let glaze = self
            .glaze
            .get_or_insert_with(|| glaze::Glaze::start(ui.waker()));
        let input = self
            .input
            .get_or_insert_with(|| ime::Monitor::start(ui.waker()));
        if let Some(name) = view::render(ui, glaze.desktop(), &mut self.metrics, input.current()) {
            glaze.focus(name);
        }
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        // 在 cpui 结束事件循环前归还工作区。
        self.bar = None;
        true
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    // cpui 使用逻辑像素，首次显示时也尽量贴合主屏顶部。
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) as f32 * 96.0 / GetDpiForSystem() as f32 };
    let options = Options::new("rbar")
        .appearance(Appearance::Dark)
        .mono_font(FontSpec::Name("Cascadia Mono".into()))
        .focused(false)
        .position(0, 0)
        .size(width, appbar::HEIGHT_DIP)
        .decorations(false)
        .resizable(false)
        .always_on_top(true);
    cpui::run(options, Rbar::default())?;
    Ok(())
}
