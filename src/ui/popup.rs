//! 顶部栏悬停弹窗组件：统一窗口参数、定位、指针检测与显隐生命周期。

use std::time::Duration;

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{AppControl, Color, Options, Theme, Ui, Window};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, GetWindowRect, IsWindowVisible, SM_CXSCREEN, SWP_NOACTIVATE,
    SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
};

use crate::platform::appbar::HEIGHT_DIP;

pub const MARGIN: f32 = 12.;

/// 弹窗窗口距离屏幕左右边缘的最小间距（DIP）。
const EDGE_MARGIN: f32 = 4.;
/// 指针位于透明边距或过渡带时的轮询间隔。
const POINTER_POLL: Duration = Duration::from_millis(40);
/// 弹窗上方用于衔接顶部栏悬停区的过渡带高度（DIP）。
const BRIDGE_DIP: f32 = 8.;

/// 顶栏控件的逻辑像素范围；弹窗以该范围的中心定位，并以它限定上方过渡带。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Anchor {
    pub x: f32,
    pub width: f32,
}

impl Anchor {
    pub const fn new(x: f32, width: f32) -> Self {
        Self { x, width }
    }
}

/// 顶栏弹窗的统一状态与窗口生命周期。
pub struct Popup {
    window: Window,
    title: &'static str,
    size: (f32, f32),
    anchor: Option<Anchor>,
    created: bool,
    visible: bool,
    hovered: bool,
    pointer: bool,
    hwnd: Option<isize>,
    positioned_x: Option<f32>,
}

impl Popup {
    pub fn new(name: &'static str, title: &'static str, size: (f32, f32)) -> Self {
        Self {
            window: Window::named(name),
            title,
            size,
            anchor: None,
            created: false,
            visible: false,
            hovered: false,
            pointer: false,
            hwnd: None,
            positioned_x: None,
        }
    }

    pub fn window(&self) -> Window {
        self.window
    }

    pub fn set_anchor(&mut self, anchor: Anchor) {
        self.anchor = Some(anchor);
    }

    /// 统一水平定位：以锚点中心居中，并裁剪到屏幕内。
    pub fn x(&self, bar_width: f32) -> f32 {
        anchored_x(bar_width, self.size.0, self.anchor)
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    pub fn hovered(&self) -> bool {
        self.hovered
    }

    pub fn pointer_over(&self) -> bool {
        self.visible
            && self
                .hwnd
                .is_some_and(|hwnd| pointer_over_anchored(hwnd, self.size.0, self.anchor))
    }

    /// 指针位于弹窗卡片内容区域内（扣除透明边距，不含上方过渡带）。
    pub fn pointer_inside_content(&self) -> bool {
        self.visible
            && self
                .hwnd
                .is_some_and(|hwnd| pointer_in_window_content(hwnd, self.size.0))
    }

    pub fn attach(&mut self, ui: &Ui<'_>) {
        if let Some(hwnd) = window_hwnd(ui) {
            self.hwnd = Some(hwnd);
        }
    }

    /// 根据本帧渲染结果更新弹窗悬停与指针状态，并安排必要的轮询。
    pub fn sync_hover(&mut self, ui: &mut Ui<'_>, hovered: bool) {
        let pointer = self.pointer_over();
        let mut wake = false;
        if self.hovered != hovered {
            self.hovered = hovered;
            wake = true;
        }
        if self.pointer != pointer {
            self.pointer = pointer;
            wake = true;
        }
        if self.visible && !hovered && pointer {
            // 指针在弹窗透明边距或顶部过渡带时，移出窗口不会有事件通知，主动轮询。
            ui.request_repaint_after(POINTER_POLL);
        }
        if wake {
            ui.waker().wake();
        }
    }

    /// 创建、显示或隐藏弹窗，并在锚点变化时同步窗口位置。
    pub fn set_visible(&mut self, app: &mut AppControl<'_>, bar_width: f32, show: bool) {
        if !show {
            if self.visible {
                self.visible = false;
                self.hovered = false;
                self.pointer = false;
                app.hide_window(self.window);
            }
            return;
        }
        if !self.created {
            self.created = true;
            self.hwnd = None;
            let x = self.x(bar_width);
            app.open_window(self.window, self.options(x));
            self.positioned_x = Some(x);
        }
        self.move_to(bar_width);
        if !self.visible {
            self.visible = true;
            app.show_window(self.window);
        }
    }

    fn options(&self, x: f32) -> Options {
        options(self.title, self.size, x, HEIGHT_DIP as f32)
    }

    fn move_to(&mut self, bar_width: f32) {
        let target = self.x(bar_width);
        if self.positioned_x == Some(target) {
            return;
        }
        let Some(hwnd) = self.hwnd else {
            return;
        };
        move_window(hwnd, target, bar_width);
        self.positioned_x = Some(target);
    }
}

/// 以锚点中心定位弹窗并裁剪到屏幕左右边界内；无锚点时按屏幕居中。
pub fn anchored_x(bar_width: f32, popup_width: f32, anchor: Option<Anchor>) -> f32 {
    let (anchor_x, anchor_width) = anchor.map_or((bar_width / 2., 0.), |a| (a.x, a.width));
    let centered = anchor_x + anchor_width / 2. - popup_width / 2.;
    let max = (bar_width - popup_width - EDGE_MARGIN).max(EDGE_MARGIN);
    centered.clamp(EDGE_MARGIN, max).round()
}

pub fn window_hwnd(ui: &Ui<'_>) -> Option<isize> {
    match ui.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
        _ => None,
    }
}

fn move_window(hwnd: isize, x: f32, bar_width: f32) {
    let physical = unsafe { GetSystemMetrics(SM_CXSCREEN) } as f32;
    if physical <= 0. || bar_width <= 0. {
        return;
    }
    let scale = physical / bar_width;
    let px = (x * scale).round() as i32;
    let py = (HEIGHT_DIP as f32 * scale).round() as i32;
    unsafe {
        let _ = SetWindowPos(
            HWND(hwnd as *mut _),
            None,
            px,
            py,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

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

fn pointer_in_window_content(hwnd: isize, window_width: f32) -> bool {
    unsafe {
        let mut point = POINT::default();
        let mut rect = RECT::default();
        if GetCursorPos(&mut point).is_err()
            || GetWindowRect(HWND(hwnd as *mut _), &mut rect).is_err()
        {
            return false;
        }
        in_window_content(point, rect, window_width)
    }
}

/// 指针位于弹窗窗口内，且不在四周的透明边距中。
fn in_window_content(point: POINT, rect: RECT, window_width: f32) -> bool {
    let scale = (rect.right - rect.left) as f32 / window_width;
    if scale <= 0. {
        return false;
    }
    let inset = (MARGIN * scale).round() as i32;
    point.x >= rect.left + inset
        && point.x < rect.right - inset
        && point.y >= rect.top + inset
        && point.y < rect.bottom - inset
}

/// 指针是否位于主栏顶部、锚点的水平范围内，例如开始按钮。
pub fn pointer_on_anchor(bar_width: f32, anchor: Anchor) -> bool {
    let physical = unsafe { GetSystemMetrics(SM_CXSCREEN) } as f32;
    if physical <= 0. || bar_width <= 0. {
        return false;
    }
    unsafe {
        let mut point = POINT::default();
        if GetCursorPos(&mut point).is_err() {
            return false;
        }
        in_bar_anchor(point, physical, bar_width, anchor)
    }
}

fn in_bar_anchor(point: POINT, physical: f32, bar_width: f32, anchor: Anchor) -> bool {
    let scale = physical / bar_width;
    let x = point.x as f32 / scale;
    let y = point.y as f32 / scale;
    point.y >= 0 && y < HEIGHT_DIP as f32 && x >= anchor.x && x < anchor.x + anchor.width
}

pub fn over_region(point: POINT, rect: RECT, window_width: f32) -> bool {
    let scale = (rect.right - rect.left) as f32 / window_width;
    let bridge = (BRIDGE_DIP * scale).round() as i32;
    point.x >= rect.left
        && point.x < rect.right
        && point.y >= rect.top - bridge
        && point.y < rect.bottom
}

/// 与 `pointer_over` 相同，但弹窗上方过渡带仅限对应顶栏锚点卡片的水平范围内，
/// 避免指针沿顶栏底部滑过其他区域时仍保持弹窗。
pub fn pointer_over_anchored(hwnd: isize, window_width: f32, anchor: Option<Anchor>) -> bool {
    let Some(anchor) = anchor else {
        return pointer_over(hwnd, window_width);
    };
    unsafe {
        let mut point = POINT::default();
        let mut rect = RECT::default();
        if GetCursorPos(&mut point).is_err()
            || GetWindowRect(HWND(hwnd as *mut _), &mut rect).is_err()
        {
            return false;
        }
        over_region_anchored(point, rect, window_width, anchor)
    }
}

/// 判断指针是否位于弹窗内，或位于弹窗上方、水平范围不超过锚点的过渡带内。
pub fn over_region_anchored(point: POINT, rect: RECT, window_width: f32, anchor: Anchor) -> bool {
    if point.x >= rect.left && point.x < rect.right && point.y >= rect.top && point.y < rect.bottom
    {
        return true;
    }
    let scale = (rect.right - rect.left) as f32 / window_width;
    if scale <= 0. {
        return false;
    }
    let bridge = (BRIDGE_DIP * scale).round() as i32;
    if point.y < rect.top - bridge || point.y >= rect.top {
        return false;
    }
    let logical_x = point.x as f32 / scale;
    logical_x >= anchor.x && logical_x < anchor.x + anchor.width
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_centers_popup_and_clamps_to_screen_edges() {
        // 1920 宽屏，456 宽弹窗：锚点中心 1920 边附近居中并裁剪。
        assert_eq!(
            anchored_x(1920., 456., Some(Anchor::new(1000., 220.))),
            882.
        );
        assert_eq!(anchored_x(1920., 456., Some(Anchor::new(0., 88.))), 4.);
        assert_eq!(
            anchored_x(1920., 456., Some(Anchor::new(1900., 20.))),
            1460.
        );
        // 无锚点时按屏幕居中。
        assert_eq!(anchored_x(1920., 456., None), 732.);
        // 弹窗比屏幕还宽时贴左边距。
        assert_eq!(anchored_x(400., 664., Some(Anchor::new(100., 74.))), 4.);
        // 居中结果四舍五入到整数逻辑像素。
        assert_eq!(anchored_x(1200., 404., Some(Anchor::new(600., 95.))), 446.);
    }

    #[test]
    fn bridge_above_popup_is_limited_to_anchor_range() {
        let rect = RECT {
            left: 100,
            top: 32,
            right: 556,
            bottom: 566,
        };
        let anchor = Anchor::new(200., 88.);
        let at = |x, y| over_region_anchored(POINT { x, y }, rect, 456., anchor);
        // 弹窗内部。
        assert!(at(100, 32));
        assert!(at(555, 565));
        assert!(!at(99, 40));
        assert!(!at(100, 566));
        // 弹窗上方过渡带只覆盖锚点水平范围 [200, 288)。
        assert!(at(200, 24));
        assert!(at(287, 31));
        assert!(!at(199, 24));
        assert!(!at(288, 24));
        assert!(!at(250, 23));
        assert!(at(250, 32));
        assert!(!at(250, 566));
        // 锚点靠近屏幕边缘时，过渡带仍按锚点范围判定，不受弹窗裁剪影响。
        let edge = Anchor::new(0., 88.);
        assert!(over_region_anchored(
            POINT { x: 2, y: 24 },
            rect,
            456.,
            edge
        ));
        assert!(over_region_anchored(
            POINT { x: 87, y: 24 },
            rect,
            456.,
            edge
        ));
        assert!(!over_region_anchored(
            POINT { x: 88, y: 24 },
            rect,
            456.,
            edge
        ));
    }

    #[test]
    fn anchor_hit_test_scales_with_dpi() {
        let anchor = Anchor::new(12., 34.);
        // 100% 缩放：顶栏 32 逻辑像素即 32 物理像素。
        assert!(in_bar_anchor(POINT { x: 12, y: 0 }, 1920., 1920., anchor));
        assert!(in_bar_anchor(POINT { x: 45, y: 31 }, 1920., 1920., anchor));
        assert!(!in_bar_anchor(POINT { x: 46, y: 10 }, 1920., 1920., anchor));
        assert!(!in_bar_anchor(POINT { x: 20, y: 32 }, 1920., 1920., anchor));
        // 200% 缩放：逻辑 12..46、高度 32 对应物理 24..92、64。
        assert!(in_bar_anchor(POINT { x: 24, y: 63 }, 3840., 1920., anchor));
        assert!(!in_bar_anchor(POINT { x: 92, y: 32 }, 3840., 1920., anchor));
        assert!(!in_bar_anchor(POINT { x: 40, y: 64 }, 3840., 1920., anchor));
        // 顶栏上方与副屏负坐标不算命中。
        assert!(!in_bar_anchor(POINT { x: 40, y: -1 }, 1920., 1920., anchor));
    }

    #[test]
    fn bridge_scales_with_window_dpi() {
        let rect = RECT {
            left: 150,
            top: 48,
            right: 834,
            bottom: 849,
        };
        let anchor = Anchor::new(200., 88.);
        let at = |x, y| over_region_anchored(POINT { x, y }, rect, 456., anchor);
        // 物理像素 / 逻辑 = 684 / 456 = 1.5；过渡带 8 * 1.5 = 12 像素。
        assert!(at(300, 36));
        assert!(!at(300, 35));
        assert!(at(431, 40));
        assert!(!at(432, 40));
        assert!(!at(297, 40));
        assert!(at(150, 48));
        assert!(!at(150, 47));
    }

    #[test]
    fn popup_content_hit_test_excludes_transparent_margin() {
        let rect = RECT {
            left: 4,
            top: 32,
            right: 468,
            bottom: 600,
        };
        let at = |x, y| in_window_content(POINT { x, y }, rect, 464.);
        assert!(at(16, 44));
        assert!(at(455, 587));
        // 透明边距不算卡片内容。
        assert!(!at(4, 32));
        assert!(!at(15, 44));
        assert!(!at(16, 43));
        assert!(!at(456, 44));
        assert!(!at(16, 588));
        // 2x DPI 下边距同步缩放。
        let hidpi = RECT {
            left: 8,
            top: 64,
            right: 936,
            bottom: 1200,
        };
        assert!(!in_window_content(POINT { x: 31, y: 100 }, hidpi, 464.));
        assert!(in_window_content(POINT { x: 32, y: 100 }, hidpi, 464.));
    }
}
