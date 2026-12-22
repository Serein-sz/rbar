//! 顶部栏悬停弹窗共用的窗口参数、主题与指针检测。

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{Color, Options, Theme, Ui, Window};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect, IsWindowVisible};

pub const MARGIN: f32 = 12.;

/// 弹窗上方用于衔接顶部栏悬停区的过渡带高度（DIP）。
const BRIDGE_DIP: f32 = 8.;

pub fn theme() -> Theme {
    let mut theme = Theme::dark()
        .with_accent(Color::hex(0xfafafa))
        .with_font_size(13.0);
    theme.shadow = Color::hex(0x000000).alpha(0.55);
    theme
}

pub fn options(title: &str, size: (f32, f32), x: f32, y: f32) -> Options {
    Options::new(title)
        .position(x, y)
        .size(size.0, size.1)
        .decorations(false)
        .resizable(false)
        .focused(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .transparent(true)
        .visible(false)
        .parent(Window::MAIN)
}

/// 鼠标位于弹窗内，或位于弹窗正上方的过渡带时返回 true。
pub fn pointer_over(hwnd: isize, window_width: f32) -> bool {
    unsafe {
        let mut point = POINT::default();
        let mut rect = RECT::default();
        if GetCursorPos(&mut point).is_err()
            || GetWindowRect(HWND(hwnd as *mut _), &mut rect).is_err()
        {
            return false;
        }
        over_region(point, rect, window_width)
    }
}

pub fn over_region(point: POINT, rect: RECT, window_width: f32) -> bool {
    let scale = (rect.right - rect.left) as f32 / window_width;
    let bridge = (BRIDGE_DIP * scale).round() as i32;
    point.x >= rect.left
        && point.x < rect.right
        && point.y >= rect.top - bridge
        && point.y < rect.bottom
}

/// 保持弹窗不进入任务栏/Alt+Tab，且不抢焦点；窗口显示后补画一帧以恢复样式。
pub fn keep_style(ui: &mut Ui<'_>) {
    if let Ok(handle) = ui.window_handle()
        && let RawWindowHandle::Win32(win32) = handle.as_raw()
    {
        let hwnd = HWND(win32.hwnd.get() as *mut _);
        crate::platform::appbar::mark_popup_window(hwnd);
        // winit 在显示窗口时会重写扩展样式；显示后再画一帧以恢复工具窗口和 no-activate 样式。
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            ui.request_repaint();
        }
    }
}
