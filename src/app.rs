//! 应用状态与主栏、时钟/Magpie 弹窗之间的显示协调。

use std::thread;
use std::time::{Duration, Instant};

use cpui::{App, AppControl, Date, Ui, Window};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

use crate::integrations::{agents, glaze, holidays, magpie, start};
use crate::platform::{appbar, ime};
use crate::tray::{self, TrayAction, TrayIcon};
use crate::ui::{
    agent_popup, bar, clock_popup, magpie_popup, metrics, metrics_popup, popup, start_popup,
};
use crate::updates;

const MAGPIE_FLASH: Duration = Duration::from_millis(700);
const UPDATE_NOTICE: Duration = Duration::from_secs(5);
const AGENT_FLASH: Duration = Duration::from_millis(900);
/// 悬停开始按钮后弹出快速操作卡片前的停留时间。
const START_HOVER_DELAY: Duration = Duration::from_millis(150);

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
    update_hovered: bool,
    update_notice_until: Option<Instant>,
    bar_width: f32,
    clock_hovered: bool,
    clock_popup: popup::Popup,
    calendar_month: Option<Date>,
    magpie_hovered: bool,
    magpie_popup: popup::Popup,
    magpie_activity_seen: u64,
    magpie_flash_until: Option<Instant>,
    agents: Option<agents::Agents>,
    agent_completion_seen: u64,
    agent_flash_until: Option<Instant>,
    agent_hovered: bool,
    agent_popup: popup::Popup,
    cpu_hovered: bool,
    cpu_popup: popup::Popup,
    ram_hovered: bool,
    ram_popup: popup::Popup,
    start: Option<start::Start>,
    start_hovered: bool,
    start_anchor: Option<popup::Anchor>,
    start_hover_since: Option<Instant>,
    start_hover_suppressed: bool,
    start_hover_popup: popup::Popup,
    start_panel_open: bool,
    start_panel_popup: popup::Popup,
    start_panel_left_down: bool,
    start_panel_right_down: bool,
    start_power_pending: Option<(start::QuickAction, Instant)>,
}

impl Rbar {
    pub fn new(bar_width: f32) -> Self {
        Self {
            glaze: None,
            bar: None,
            metrics: metrics::Metrics::default(),
            input: None,
            tray: TrayIcon::default(),
            holidays: None,
            magpie: None,
            updates: None,
            update_last_state: updates::State::default(),
            update_hovered: false,
            update_notice_until: None,
            bar_width,
            clock_hovered: false,
            clock_popup: clock_popup::component(),
            calendar_month: None,
            magpie_hovered: false,
            magpie_popup: magpie_popup::component(),
            magpie_activity_seen: 0,
            magpie_flash_until: None,
            agents: None,
            agent_completion_seen: 0,
            agent_flash_until: None,
            agent_hovered: false,
            agent_popup: agent_popup::component(),
            cpu_hovered: false,
            cpu_popup: metrics_popup::cpu_component(),
            ram_hovered: false,
            ram_popup: metrics_popup::ram_component(),
            start: None,
            start_hovered: false,
            start_anchor: None,
            start_hover_since: None,
            start_hover_suppressed: false,
            start_hover_popup: start_popup::hover_component(),
            start_panel_open: false,
            start_panel_popup: start_popup::panel_component(),
            start_panel_left_down: false,
            start_panel_right_down: false,
            start_power_pending: None,
        }
    }

    fn clock_popup_ui(&mut self, ui: &mut Ui<'_>) {
        self.clock_popup.attach(ui);
        let holidays = self
            .holidays
            .as_ref()
            .map(holidays::Holidays::snapshot)
            .unwrap_or_default();
        let hovered = self.clock_popup.visible()
            && clock_popup::render(ui, &holidays, &mut self.calendar_month);
        self.clock_popup.sync_hover(ui, hovered);
    }

    fn magpie_popup_ui(&mut self, ui: &mut Ui<'_>) {
        self.magpie_popup.attach(ui);
        let snapshot = self
            .magpie
            .as_ref()
            .map(magpie::Magpie::snapshot)
            .unwrap_or_default();
        let rendered = if self.magpie_popup.visible() {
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
        let hovered = self.magpie_popup.visible() && rendered.hovered;
        self.magpie_popup.sync_hover(ui, hovered);
    }

    fn agent_popup_ui(&mut self, ui: &mut Ui<'_>) {
        self.agent_popup.attach(ui);
        let snapshot = self
            .agents
            .as_ref()
            .map(agents::Agents::snapshot)
            .unwrap_or_default();
        let hovered =
            self.agent_popup.visible() && agent_popup::render(ui, &snapshot, agents::unix_now_ms());
        self.agent_popup.sync_hover(ui, hovered);
    }

    fn cpu_popup_ui(&mut self, ui: &mut Ui<'_>) {
        self.cpu_popup.attach(ui);
        let mut hovered = false;
        if self.cpu_popup.visible() {
            let delay = self.metrics.refresh();
            hovered = metrics_popup::render_cpu(ui, &self.metrics);
            ui.request_repaint_after(delay);
        }
        self.cpu_popup.sync_hover(ui, hovered);
    }

    fn ram_popup_ui(&mut self, ui: &mut Ui<'_>) {
        self.ram_popup.attach(ui);
        let mut hovered = false;
        if self.ram_popup.visible() {
            let delay = self.metrics.refresh();
            hovered = metrics_popup::render_ram(ui, &self.metrics);
            ui.request_repaint_after(delay);
        }
        self.ram_popup.sync_hover(ui, hovered);
    }

    fn start_hover_popup_ui(&mut self, ui: &mut Ui<'_>) {
        self.start_hover_popup.attach(ui);
        let rendered = if self.start_hover_popup.visible() {
            start_popup::render_hover(ui)
        } else {
            start_popup::HoverRendered::default()
        };
        if let Some(action) = rendered.action {
            start::run(action);
            self.start_hover_suppressed = true;
            self.start_hover_since = None;
            ui.waker().wake();
        }
        let hovered = self.start_hover_popup.visible() && rendered.hovered;
        self.start_hover_popup.sync_hover(ui, hovered);
    }

    fn start_panel_popup_ui(&mut self, ui: &mut Ui<'_>) {
        self.start_panel_popup.attach(ui);
        let snapshot = self
            .start
            .as_ref()
            .map(start::Start::snapshot)
            .unwrap_or_default();
        let rendered = if self.start_panel_popup.visible() {
            start_popup::render_panel(ui, &snapshot, &mut self.start_power_pending)
        } else {
            start_popup::PanelRendered::default()
        };
        if let Some(action) = rendered.action {
            match action {
                start_popup::PanelAction::Quick(action) => start::run(action),
                start_popup::PanelAction::Shortcut(index) => {
                    if let Some(shortcut) = snapshot.shortcuts.get(index) {
                        start::launch_shortcut(&shortcut.path);
                    }
                }
            }
            self.close_start_panel();
            self.start_hover_since = None;
            ui.waker().wake();
        } else if self.start_panel_popup.visible() && self.start_panel_outside_clicked() {
            self.close_start_panel();
            ui.waker().wake();
        }
    }

    fn close_start_panel(&mut self) {
        self.start_panel_open = false;
        self.start_power_pending = None;
    }

    /// 开始面板打开时，检测鼠标是否在面板和开始按钮之外按下。
    fn start_panel_outside_clicked(&mut self) -> bool {
        let (left, right) = start::mouse_buttons_down();
        let pressed =
            (left && !self.start_panel_left_down) || (right && !self.start_panel_right_down);
        self.start_panel_left_down = left;
        self.start_panel_right_down = right;
        if !pressed {
            return false;
        }
        let on_panel = self.start_panel_popup.pointer_inside_content();
        let on_start = self
            .start_anchor
            .is_some_and(|anchor| popup::pointer_on_anchor(self.bar_width, anchor));
        !on_panel && !on_start
    }
}

impl App for Rbar {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if ui.window() != Window::MAIN {
            if ui.window() == self.clock_popup.window() {
                self.clock_popup_ui(ui);
            } else if ui.window() == self.magpie_popup.window() {
                self.magpie_popup_ui(ui);
            } else if ui.window() == self.agent_popup.window() {
                self.agent_popup_ui(ui);
            } else if ui.window() == self.cpu_popup.window() {
                self.cpu_popup_ui(ui);
            } else if ui.window() == self.ram_popup.window() {
                self.ram_popup_ui(ui);
            } else if ui.window() == self.start_hover_popup.window() {
                self.start_hover_popup_ui(ui);
            } else if ui.window() == self.start_panel_popup.window() {
                self.start_panel_popup_ui(ui);
            }
            return;
        }
        if self.bar.is_none()
            && let Some(raw) = popup::window_hwnd(ui)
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
        self.start
            .get_or_insert_with(|| start::Start::new(ui.waker()));
        let badges = bar::Badges {
            agents: &agent_snapshot,
            agent_flash,
            magpie: &snapshot,
            magpie_flash: flash,
            update: &update_state,
            start_open: self.start_panel_open,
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
        if let Some(anchor) = result.start_anchor {
            self.start_anchor = Some(anchor);
            self.start_hover_popup.set_anchor(anchor);
            self.start_panel_popup.set_anchor(anchor);
        }
        if result.start_clicked {
            if self.start_panel_open {
                self.close_start_panel();
            } else {
                self.start_panel_open = true;
                self.start_power_pending = None;
                if let Some(start) = &self.start {
                    start.refresh_if_stale(start::REFRESH_AFTER);
                }
            }
            self.start_hover_suppressed = true;
            self.start_hover_since = None;
            wake = true;
        }
        if result.start_secondary {
            start::send_quick_links();
            if self.start_panel_open {
                self.close_start_panel();
            }
            self.start_hover_suppressed = true;
            self.start_hover_since = None;
            wake = true;
        }
        if self.start_hovered != result.start_hovered {
            self.start_hovered = result.start_hovered;
            wake = true;
        }
        if !result.start_hovered {
            // 指针离开开始按钮后，重新允许悬停卡片显示。
            self.start_hover_since = None;
            self.start_hover_suppressed = false;
        } else if !self.start_panel_open && !self.start_hover_suppressed {
            let since = *self.start_hover_since.get_or_insert_with(Instant::now);
            if !self.start_hover_popup.visible() {
                let elapsed = since.elapsed();
                if elapsed < START_HOVER_DELAY {
                    ui.request_repaint_after(START_HOVER_DELAY - elapsed);
                } else {
                    ui.waker().wake();
                }
            }
        }
        if let Some(anchor) = result.clock_anchor {
            self.clock_popup.set_anchor(anchor);
        }
        if let Some(anchor) = result.agent_anchor {
            self.agent_popup.set_anchor(anchor);
        }
        if let Some(anchor) = result.magpie_anchor {
            self.magpie_popup.set_anchor(anchor);
        }
        if let Some(anchor) = result.cpu_anchor {
            self.cpu_popup.set_anchor(anchor);
        }
        if let Some(anchor) = result.ram_anchor {
            self.ram_popup.set_anchor(anchor);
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
        if self.update_hovered != result.update_hovered {
            self.update_hovered = result.update_hovered;
            wake = true;
        }
        if self.cpu_hovered != result.cpu_hovered {
            self.cpu_hovered = result.cpu_hovered;
            wake = true;
        }
        if self.ram_hovered != result.ram_hovered {
            self.ram_hovered = result.ram_hovered;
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
            Some(TrayAction::ShowVersion) => tray::show_version_info(),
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
        let show_agent_popup = !agent_snapshot.sessions.is_empty()
            && (self.agent_hovered
                || self.agent_popup.hovered()
                || self.agent_popup.pointer_over());
        self.agent_popup
            .set_visible(app, self.bar_width, show_agent_popup);
        let other_bar_hover =
            self.clock_hovered || self.magpie_hovered || self.agent_hovered || self.update_hovered;
        let show_cpu_popup = self.cpu_hovered
            || (!self.ram_hovered
                && !other_bar_hover
                && (self.cpu_popup.hovered() || self.cpu_popup.pointer_over()));
        self.cpu_popup
            .set_visible(app, self.bar_width, show_cpu_popup);
        let show_ram_popup = self.ram_hovered
            || (!self.cpu_hovered
                && !other_bar_hover
                && (self.ram_popup.hovered() || self.ram_popup.pointer_over()));
        self.ram_popup
            .set_visible(app, self.bar_width, show_ram_popup);
        let keep_clock =
            self.clock_hovered || self.clock_popup.hovered() || self.clock_popup.pointer_over();
        let clock_was_visible = self.clock_popup.visible();
        if clock_was_visible != keep_clock {
            self.calendar_month = None;
        }
        self.clock_popup
            .set_visible(app, self.bar_width, keep_clock);
        let keep_magpie =
            self.magpie_hovered || self.magpie_popup.hovered() || self.magpie_popup.pointer_over();
        self.magpie_popup
            .set_visible(app, self.bar_width, keep_magpie);
        let pointer_in_card =
            self.start_hover_popup.hovered() || self.start_hover_popup.pointer_over();
        let hover_interest = self.start_hovered || pointer_in_card;
        let show_hover = !self.start_panel_open
            && !self.start_hover_suppressed
            && hover_interest
            && (pointer_in_card
                || self.start_hover_popup.visible()
                || self
                    .start_hover_since
                    .is_some_and(|since| since.elapsed() >= START_HOVER_DELAY));
        self.start_hover_popup
            .set_visible(app, self.bar_width, show_hover);
        self.start_panel_popup
            .set_visible(app, self.bar_width, self.start_panel_open);
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        // 在 cpui 结束事件循环前归还工作区。
        self.bar = None;
        true
    }
}
