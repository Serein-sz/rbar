//! 应用状态与主栏、时钟弹窗之间的显示协调。

use std::time::Duration;

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{App, AppControl, Date, Ui, Window};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

use crate::integrations::{glaze, holidays};
use crate::platform::{appbar, ime};
use crate::tray::TrayIcon;
use crate::ui::{bar, clock_popup, metrics};

fn clock_popup_window() -> Window {
    Window::named("clock-popup")
}

#[derive(Default)]
pub struct Rbar {
    glaze: Option<glaze::Glaze>,
    bar: Option<appbar::AppBar>,
    metrics: metrics::Metrics,
    input: Option<ime::Monitor>,
    tray: TrayIcon,
    holidays: Option<holidays::Holidays>,
    bar_width: f32,
    clock_hovered: bool,
    clock_popup_created: bool,
    clock_popup_visible: bool,
    clock_popup_hovered: bool,
    clock_popup_pointer: bool,
    clock_popup_hwnd: Option<isize>,
    calendar_month: Option<Date>,
}

impl Rbar {
    pub fn new(bar_width: f32) -> Self {
        Self {
            bar_width,
            ..Self::default()
        }
    }
}

impl App for Rbar {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if ui.window() != Window::MAIN {
            if let Ok(handle) = ui.window_handle()
                && let RawWindowHandle::Win32(win32) = handle.as_raw()
            {
                self.clock_popup_hwnd = Some(win32.hwnd.get());
            }
            let holidays = self
                .holidays
                .as_ref()
                .map(holidays::Holidays::snapshot)
                .unwrap_or_default();
            let hovered = self.clock_popup_visible
                && clock_popup::render(ui, &holidays, &mut self.calendar_month);
            let pointer = self.clock_popup_hwnd.is_some_and(clock_popup::pointer_over);
            let mut wake = false;
            if self.clock_popup_hovered != hovered {
                self.clock_popup_hovered = hovered;
                wake = true;
            }
            if self.clock_popup_pointer != pointer {
                self.clock_popup_pointer = pointer;
                wake = true;
            }
            if self.clock_popup_visible && !hovered && pointer {
                // 指针在弹窗透明边距或顶部过渡带时，移出窗口不会有事件通知，主动轮询。
                ui.request_repaint_after(Duration::from_millis(40));
            }
            if wake {
                ui.waker().wake();
            }
            return;
        }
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
        let (selection, clock_hovered) =
            bar::render(ui, glaze.desktop(), &mut self.metrics, input.current());
        if let Some(name) = selection {
            glaze.focus(name);
        }
        if self.clock_hovered != clock_hovered {
            self.clock_hovered = clock_hovered;
            ui.waker().wake();
        }
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if self.tray.quit_requested(app.waker()) {
            app.quit();
            return;
        }
        self.holidays
            .get_or_insert_with(|| holidays::Holidays::start(app.waker()));
        if !self.clock_popup_created {
            self.clock_popup_created = true;
            let x = ((self.bar_width - clock_popup::WINDOW_SIZE.0) / 2.).round();
            app.open_window(
                clock_popup_window(),
                clock_popup::options(x, appbar::HEIGHT_DIP as f32),
            );
        }
        let pointer_in_popup = self.clock_popup_visible
            && self.clock_popup_hwnd.is_some_and(clock_popup::pointer_over);
        let keep_open = self.clock_hovered || self.clock_popup_hovered || pointer_in_popup;
        if self.clock_popup_visible != keep_open {
            self.clock_popup_visible = keep_open;
            if keep_open {
                self.calendar_month = None;
                app.show_window(clock_popup_window());
            } else {
                self.clock_popup_hovered = false;
                self.clock_popup_pointer = false;
                self.calendar_month = None;
                app.hide_window(clock_popup_window());
            }
        }
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        // 在 cpui 结束事件循环前归还工作区。
        self.bar = None;
        true
    }
}
