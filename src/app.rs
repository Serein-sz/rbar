//! 应用状态与主栏、时钟/Magpie 弹窗之间的显示协调。

use std::thread;
use std::time::{Duration, Instant};

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{App, AppControl, Date, Ui, Window};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

use crate::integrations::{glaze, holidays, magpie};
use crate::platform::{appbar, ime};
use crate::tray::{TrayAction, TrayIcon};
use crate::ui::{bar, clock_popup, magpie_popup, metrics, popup};
use crate::updates;

const MAGPIE_FLASH: Duration = Duration::from_millis(700);
const UPDATE_NOTICE: Duration = Duration::from_secs(5);

fn clock_popup_window() -> Window {
    Window::named("clock-popup")
}

fn magpie_popup_window() -> Window {
    Window::named("magpie-popup")
}

fn window_hwnd(ui: &Ui<'_>) -> Option<isize> {
    match ui.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
        _ => None,
    }
}

/// 弹窗水平位置：优先以顶栏 Magpie 状态点为中心，并限制在屏幕范围内。
fn magpie_popup_x(bar_width: f32, anchor: Option<(f32, f32)>) -> f32 {
    let (x, width) = anchor.unwrap_or_else(|| {
        let clock_width = if bar_width >= 640. { 220. } else { 88. };
        let side = ((bar_width - clock_width) / 2. - 12.).max(0.);
        let show_metrics = side >= 283.;
        let content = 26. + 6. + 88. + if show_metrics { 10. + 153. } else { 0. };
        let badge_x = bar_width - 12. - content + 26. + 6.;
        (badge_x, 88.)
    });
    let centered = x + width / 2. - magpie_popup::WINDOW_SIZE.0 / 2.;
    let max = (bar_width - magpie_popup::WINDOW_SIZE.0 - 4.).max(4.);
    centered.clamp(4., max).round()
}

#[derive(Default)]
pub struct Rbar {
    glaze: Option<glaze::Glaze>,
    bar: Option<appbar::AppBar>,
    metrics: metrics::Metrics,
    input: Option<ime::Monitor>,
    tray: TrayIcon,
    holidays: Option<holidays::Holidays>,
    magpie: Option<magpie::Magpie>,
    updates: Option<updates::Update>,
    update_last_state: updates::State,
    update_notice_until: Option<Instant>,
    bar_width: f32,
    clock_hovered: bool,
    clock_popup_created: bool,
    clock_popup_visible: bool,
    clock_popup_hovered: bool,
    clock_popup_pointer: bool,
    clock_popup_hwnd: Option<isize>,
    calendar_month: Option<Date>,
    magpie_hovered: bool,
    magpie_anchor: Option<(f32, f32)>,
    magpie_popup_created: bool,
    magpie_popup_visible: bool,
    magpie_popup_hovered: bool,
    magpie_popup_pointer: bool,
    magpie_popup_hwnd: Option<isize>,
    magpie_activity_seen: u64,
    magpie_flash_until: Option<Instant>,
}

impl Rbar {
    pub fn new(bar_width: f32) -> Self {
        Self {
            bar_width,
            ..Self::default()
        }
    }

    fn clock_popup_ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(hwnd) = window_hwnd(ui) {
            self.clock_popup_hwnd = Some(hwnd);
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
    }

    fn magpie_popup_ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(hwnd) = window_hwnd(ui) {
            self.magpie_popup_hwnd = Some(hwnd);
        }
        let snapshot = self
            .magpie
            .as_ref()
            .map(magpie::Magpie::snapshot)
            .unwrap_or_default();
        let rendered = if self.magpie_popup_visible {
            magpie_popup::render(ui, &snapshot)
        } else {
            magpie_popup::Rendered::default()
        };
        if let Some(action) = rendered.action
            && let Some(magpie) = &self.magpie
        {
            match action {
                magpie_popup::Action::OpenPanel => magpie.open_panel(),
                magpie_popup::Action::OpenApp => magpie.open_app(),
                magpie_popup::Action::Refresh => magpie.refresh_quotas(),
            }
        }
        let hovered = self.magpie_popup_visible && rendered.hovered;
        let pointer = self
            .magpie_popup_hwnd
            .is_some_and(|hwnd| popup::pointer_over(hwnd, magpie_popup::WINDOW_SIZE.0));
        let mut wake = false;
        if self.magpie_popup_hovered != hovered {
            self.magpie_popup_hovered = hovered;
            wake = true;
        }
        if self.magpie_popup_pointer != pointer {
            self.magpie_popup_pointer = pointer;
            wake = true;
        }
        if self.magpie_popup_visible && !hovered && pointer {
            ui.request_repaint_after(Duration::from_millis(40));
        }
        if wake {
            ui.waker().wake();
        }
    }
}

impl App for Rbar {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if ui.window() != Window::MAIN {
            if ui.window() == clock_popup_window() {
                self.clock_popup_ui(ui);
            } else {
                self.magpie_popup_ui(ui);
            }
            return;
        }
        if self.bar.is_none()
            && let Some(raw) = window_hwnd(ui)
        {
            let hwnd = HWND(raw as *mut _);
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
        let snapshot = self
            .magpie
            .get_or_insert_with(|| magpie::Magpie::start(ui.waker()))
            .snapshot();
        let now = Instant::now();
        if snapshot.activity != self.magpie_activity_seen {
            self.magpie_activity_seen = snapshot.activity;
            self.magpie_flash_until = Some(now + MAGPIE_FLASH);
        }
        let flash = match self.magpie_flash_until {
            Some(until) if until > now => {
                ui.request_repaint_after(until.saturating_duration_since(now));
                true
            }
            Some(_) => {
                self.magpie_flash_until = None;
                false
            }
            None => false,
        };
        let update_state = self
            .updates
            .get_or_insert_with(|| updates::Update::start(ui.waker()))
            .snapshot();
        let result = bar::render(
            ui,
            glaze.desktop(),
            &mut self.metrics,
            input.current(),
            &snapshot,
            flash,
            &update_state,
        );
        if let Some(name) = result.selection {
            glaze.focus(name);
        }
        if let Some(anchor) = result.magpie_anchor {
            self.magpie_anchor = Some(anchor);
        }
        if result.magpie_clicked
            && let Some(magpie) = &self.magpie
        {
            magpie.open_panel();
        }
        if result.update_clicked
            && let Some(update) = &self.updates
        {
            update.apply();
        }
        let mut wake = false;
        if self.clock_hovered != result.clock_hovered {
            self.clock_hovered = result.clock_hovered;
            wake = true;
        }
        if self.magpie_hovered != result.magpie_hovered {
            self.magpie_hovered = result.magpie_hovered;
            wake = true;
        }
        if wake {
            ui.waker().wake();
        }
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        let update = self
            .updates
            .get_or_insert_with(|| updates::Update::start(app.waker()));
        let state = update.snapshot();
        if *state != self.update_last_state {
            match &*state {
                updates::State::UpToDate { manual: true }
                | updates::State::Failed { manual: true, .. } => {
                    self.update_notice_until = Some(Instant::now() + UPDATE_NOTICE);
                    let waker = app.waker().clone();
                    thread::spawn(move || {
                        thread::sleep(UPDATE_NOTICE);
                        waker.wake();
                    });
                }
                _ => self.update_notice_until = None,
            }
            self.update_last_state = (*state).clone();
        }
        if self
            .update_notice_until
            .is_some_and(|until| until <= Instant::now())
        {
            self.update_notice_until = None;
        }
        let notice_active = self.update_notice_until.is_some();
        match self.tray.poll(app.waker(), &state, notice_active) {
            Some(TrayAction::CheckUpdate) => update.check_now(),
            Some(TrayAction::RestartUpdate) => update.apply(),
            Some(TrayAction::Quit) => {
                app.quit();
                return;
            }
            None => {}
        }
        if update.should_exit() {
            app.quit();
            return;
        }
        self.holidays
            .get_or_insert_with(|| holidays::Holidays::start(app.waker()));
        self.magpie
            .get_or_insert_with(|| magpie::Magpie::start(app.waker()));
        if !self.clock_popup_created {
            self.clock_popup_created = true;
            let x = ((self.bar_width - clock_popup::WINDOW_SIZE.0) / 2.).round();
            app.open_window(
                clock_popup_window(),
                clock_popup::options(x, appbar::HEIGHT_DIP as f32),
            );
        }
        if !self.magpie_popup_created {
            self.magpie_popup_created = true;
            let x = magpie_popup_x(self.bar_width, self.magpie_anchor);
            app.open_window(
                magpie_popup_window(),
                magpie_popup::options(x, appbar::HEIGHT_DIP as f32),
            );
        }
        let pointer_in_clock = self.clock_popup_visible
            && self.clock_popup_hwnd.is_some_and(clock_popup::pointer_over);
        let keep_clock = self.clock_hovered || self.clock_popup_hovered || pointer_in_clock;
        if self.clock_popup_visible != keep_clock {
            self.clock_popup_visible = keep_clock;
            if keep_clock {
                self.calendar_month = None;
                app.show_window(clock_popup_window());
            } else {
                self.clock_popup_hovered = false;
                self.clock_popup_pointer = false;
                self.calendar_month = None;
                app.hide_window(clock_popup_window());
            }
        }
        let pointer_in_magpie = self.magpie_popup_visible
            && self
                .magpie_popup_hwnd
                .is_some_and(|hwnd| popup::pointer_over(hwnd, magpie_popup::WINDOW_SIZE.0));
        let keep_magpie = self.magpie_hovered || self.magpie_popup_hovered || pointer_in_magpie;
        if self.magpie_popup_visible != keep_magpie {
            self.magpie_popup_visible = keep_magpie;
            if keep_magpie {
                app.show_window(magpie_popup_window());
            } else {
                self.magpie_popup_hovered = false;
                self.magpie_popup_pointer = false;
                app.hide_window(magpie_popup_window());
            }
        }
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        // 在 cpui 结束事件循环前归还工作区。
        self.bar = None;
        true
    }
}
