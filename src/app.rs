//! 应用状态与主栏、时钟/Magpie 弹窗之间的显示协调。

use std::thread;
use std::time::{Duration, Instant};

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{App, AppControl, Date, Ui, Window};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, IsWindowVisible, SM_CXSCREEN, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowPos,
};

use crate::integrations::{agents, glaze, holidays, magpie};
use crate::platform::{appbar, ime};
use crate::tray::{TrayAction, TrayIcon};
use crate::ui::{agent_popup, bar, clock_popup, magpie_popup, metrics, popup};
use crate::updates;

const MAGPIE_FLASH: Duration = Duration::from_millis(700);
const UPDATE_NOTICE: Duration = Duration::from_secs(5);
const AGENT_FLASH: Duration = Duration::from_millis(900);

fn clock_popup_window() -> Window {
    Window::named("clock-popup")
}

fn magpie_popup_window() -> Window {
    Window::named("magpie-popup")
}

fn agent_popup_window() -> Window {
    Window::named("agent-popup")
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

/// 弹窗水平位置：优先以顶栏 AI 徽章为中心，并限制在屏幕范围内。
fn agent_popup_x(bar_width: f32, anchor: Option<(f32, f32)>) -> f32 {
    let (x, width) = anchor.unwrap_or((bar_width - 12. - 96., 96.));
    let centered = x + width / 2. - agent_popup::WINDOW_SIZE.0 / 2.;
    let max = (bar_width - agent_popup::WINDOW_SIZE.0 - 4.).max(4.);
    centered.clamp(4., max).round()
}

fn key_down(vk: u16) -> bool {
    unsafe { (GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000) != 0 }
}

/// 同时检查按下的最低位，避免 40ms 轮询错过两次采样之间的快速点按。
fn key_active(vk: u16) -> bool {
    let state = unsafe { GetAsyncKeyState(i32::from(vk)) } as u16;
    state & 0x8001 != 0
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
    agents: Option<agents::Agents>,
    agent_completion_seen: u64,
    agent_flash_until: Option<Instant>,
    agent_hovered: bool,
    agent_anchor: Option<(f32, f32)>,
    agent_popup_created: bool,
    agent_popup_open: bool,
    agent_popup_visible: bool,
    agent_popup_hwnd: Option<isize>,
    agent_escape_down: bool,
    agent_lbutton_down: bool,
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

    fn agent_popup_ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(hwnd) = window_hwnd(ui) {
            self.agent_popup_hwnd = Some(hwnd);
        }
        if !self.agent_popup_open {
            return;
        }
        let escape = key_active(VK_ESCAPE.0);
        let escape_edge = escape && !self.agent_escape_down;
        self.agent_escape_down = escape;
        let lbutton = key_active(VK_LBUTTON.0);
        let lbutton_edge = lbutton && !self.agent_lbutton_down;
        self.agent_lbutton_down = lbutton;
        if escape_edge {
            self.agent_popup_open = false;
            ui.waker().wake();
            return;
        }
        if lbutton_edge {
            let over_popup = self
                .agent_popup_hwnd
                .is_some_and(|hwnd| popup::pointer_over(hwnd, agent_popup::WINDOW_SIZE.0));
            if !over_popup && !self.cursor_in_agent_badge() {
                self.agent_popup_open = false;
                ui.waker().wake();
                return;
            }
        }
        let snapshot = self
            .agents
            .as_ref()
            .map(agents::Agents::snapshot)
            .unwrap_or_default();
        agent_popup::render(ui, &snapshot, agents::unix_now_ms());
        ui.request_repaint_after(Duration::from_millis(40));
    }

    fn cursor_in_agent_badge(&self) -> bool {
        let Some((x, width)) = self.agent_anchor else {
            return false;
        };
        let mut point = POINT::default();
        if unsafe { GetCursorPos(&mut point) }.is_err() {
            return false;
        }
        let physical = unsafe { GetSystemMetrics(SM_CXSCREEN) } as f32;
        if physical <= 0. || self.bar_width <= 0. {
            return false;
        }
        let scale = physical / self.bar_width;
        let left = (x * scale).floor() as i32 - 1;
        let right = ((x + width) * scale).ceil() as i32 + 1;
        let bottom = (appbar::HEIGHT_DIP as f32 * scale).ceil() as i32 + 1;
        point.x >= left && point.x <= right && point.y >= -1 && point.y <= bottom
    }

    fn move_agent_popup(&self, hwnd: isize, x: f32) {
        let physical = unsafe { GetSystemMetrics(SM_CXSCREEN) } as f32;
        if physical <= 0. || self.bar_width <= 0. {
            return;
        }
        let scale = physical / self.bar_width;
        let px = (x * scale).round() as i32;
        let py = (appbar::HEIGHT_DIP as f32 * scale).round() as i32;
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
}

impl App for Rbar {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if ui.window() != Window::MAIN {
            if ui.window() == clock_popup_window() {
                self.clock_popup_ui(ui);
            } else if ui.window() == magpie_popup_window() {
                self.magpie_popup_ui(ui);
            } else if ui.window() == agent_popup_window() {
                self.agent_popup_ui(ui);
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
        let agent_snapshot = self
            .agents
            .get_or_insert_with(|| agents::Agents::start(ui.waker()))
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
        if agent_snapshot.completion != self.agent_completion_seen {
            self.agent_completion_seen = agent_snapshot.completion;
            if agent_snapshot.completion > 0 {
                self.agent_flash_until = Some(now + AGENT_FLASH);
            }
        }
        let agent_flash = match self.agent_flash_until {
            Some(until) if until > now => {
                ui.request_repaint_after(until.saturating_duration_since(now));
                true
            }
            Some(_) => {
                self.agent_flash_until = None;
                false
            }
            None => false,
        };
        let update_state = self
            .updates
            .get_or_insert_with(|| updates::Update::start(ui.waker()))
            .snapshot();
        let badges = bar::Badges {
            agents: &agent_snapshot,
            agent_flash,
            magpie: &snapshot,
            magpie_flash: flash,
            update: &update_state,
        };
        let result = bar::render(
            ui,
            glaze.desktop(),
            &mut self.metrics,
            input.current(),
            &badges,
        );
        if let Some(name) = result.selection {
            glaze.focus(name);
        }
        let mut wake = false;
        self.agent_anchor = result.agent_anchor;
        if result.agent_clicked {
            self.agent_popup_open = !self.agent_popup_open;
            wake = true;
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
        if self.clock_hovered != result.clock_hovered {
            self.clock_hovered = result.clock_hovered;
            wake = true;
        }
        if self.agent_hovered != result.agent_hovered {
            self.agent_hovered = result.agent_hovered;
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
        let agent_snapshot = self
            .agents
            .get_or_insert_with(|| agents::Agents::start(app.waker()))
            .snapshot();
        if agent_snapshot.sessions.is_empty() {
            self.agent_popup_open = false;
        }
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
        let show_agent_popup = self.agent_popup_open && !agent_snapshot.sessions.is_empty();
        if show_agent_popup && !self.agent_popup_created {
            self.agent_popup_created = true;
            let x = agent_popup_x(self.bar_width, self.agent_anchor);
            app.open_window(
                agent_popup_window(),
                agent_popup::options(x, appbar::HEIGHT_DIP as f32),
            );
        }
        if self.agent_popup_visible != show_agent_popup {
            self.agent_popup_visible = show_agent_popup;
            if show_agent_popup {
                self.agent_escape_down = key_down(VK_ESCAPE.0);
                self.agent_lbutton_down = key_down(VK_LBUTTON.0);
                let x = agent_popup_x(self.bar_width, self.agent_anchor);
                if let Some(hwnd) = self.agent_popup_hwnd {
                    self.move_agent_popup(hwnd, x);
                }
                app.show_window(agent_popup_window());
            } else {
                app.hide_window(agent_popup_window());
            }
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
