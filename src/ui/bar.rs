//! 顶部栏：工作区、时钟、AI / Magpie 状态与系统指标。

use crate::integrations::agents::{self, Status as AgentStatus};
use crate::integrations::desktop::{Desktop, Workspace};
use crate::integrations::magpie::{self, QuotaLevel, Snapshot};
use crate::platform::appbar::HEIGHT_DIP;
use crate::platform::ime::Mode;
use crate::ui::metrics::Metrics;
use crate::ui::popup::Anchor;
use crate::updates::State as UpdateState;
use cpui::{
    Color, CursorIcon, Font, FontWeight, IconName, Key, Painter, Rect, Ui, accesskit::Role,
};
use std::time::Duration;
use windows::Win32::System::SystemInformation::GetLocalTime;

const BLACK: Color = Color::hex(0x000000);
const WHITE: Color = Color::hex(0xfafafa);
const LIGHT: Color = Color::hex(0xd4d4d4);
const SUBTLE: Color = Color::hex(0xa1a1a1);
const LINE: Color = Color::hex(0x292929);
const GREEN: Color = Color::hex(0x34d399);
const CYAN: Color = Color::hex(0x4cd9fa);
const AMBER: Color = Color::hex(0xfbbf24);
const RED: Color = Color::hex(0xf87171);
const OFFLINE: Color = Color::hex(0x666666);
const HOVER: Color = Color::hex(0x1a1a1a);
const FLASH: Color = Color::hex(0x193027);
const FLASH_HOVER: Color = Color::hex(0x234436);
const BUSY_BG: Color = Color::hex(0x141414);

const START_WIDTH: f32 = 34.;
/// 开始按钮、按钮后间距、分隔线与其后间距占用的总宽度。
const START_RESERVED: f32 = START_WIDTH + 12.;
const AGENT_WIDTH: f32 = 96.;
const AGENT_GAP: f32 = 6.;
const MAGPIE_WIDTH: f32 = 88.;
const MAGPIE_GAP: f32 = 6.;
const UPDATE_WIDTH: f32 = 88.;
const UPDATE_GAP: f32 = 6.;
const METRICS_GAP: f32 = 10.;
const METRICS_WIDTH: f32 = 153.;

pub struct BarResult {
    pub selection: Option<String>,
    pub start_hovered: bool,
    pub start_anchor: Option<Anchor>,
    pub start_clicked: bool,
    pub start_secondary: bool,
    pub clock_hovered: bool,
    pub clock_anchor: Option<Anchor>,
    pub agent_hovered: bool,
    pub agent_anchor: Option<Anchor>,
    pub magpie_hovered: bool,
    pub magpie_anchor: Option<Anchor>,
    pub magpie_clicked: bool,
    pub update_hovered: bool,
    pub update_anchor: Option<Anchor>,
    pub update_clicked: bool,
    pub cpu_hovered: bool,
    pub cpu_anchor: Option<Anchor>,
    pub ram_hovered: bool,
    pub ram_anchor: Option<Anchor>,
}

pub struct Badges<'a> {
    pub agents: &'a agents::Snapshot,
    pub agent_flash: bool,
    pub magpie: &'a Snapshot,
    pub magpie_flash: bool,
    pub update: &'a UpdateState,
    pub start_open: bool,
}

pub fn render(
    ui: &mut Ui<'_>,
    desktop: Option<&Desktop>,
    metrics: &mut Metrics,
    input: Mode,
    badges: &Badges<'_>,
) -> BarResult {
    let agents = badges.agents;
    let agent_flash = badges.agent_flash;
    let magpie = badges.magpie;
    let magpie_flash = badges.magpie_flash;
    let update = badges.update;
    let start_open = badges.start_open;
    let width = ui.window_size().0;
    let show_date = width >= 640.;
    let clock_width = if show_date { 220. } else { 88. };
    // 左右两侧等宽，标题和工作区数量变化时，时钟仍在屏幕正中。
    let side = ((width - clock_width) / 2. - 12.).max(0.);
    let mut result = BarResult {
        selection: None,
        start_hovered: false,
        start_anchor: None,
        start_clicked: false,
        start_secondary: false,
        clock_hovered: false,
        clock_anchor: None,
        agent_hovered: false,
        agent_anchor: None,
        magpie_hovered: false,
        magpie_anchor: None,
        magpie_clicked: false,
        update_hovered: false,
        update_anchor: None,
        update_clicked: false,
        cpu_hovered: false,
        cpu_anchor: None,
        ram_hovered: false,
        ram_anchor: None,
    };
    ui.column().fill().gap(0).bg(BLACK).children(|ui| {
        ui.row().fill().px(12).gap(0).items_center().children(|ui| {
            ui.row()
                .w(side)
                .h_fill()
                .gap(0)
                .items_center()
                .overflow_hidden()
                .children(|ui| {
                    let (hovered, clicked, secondary, anchor) = start_button(ui, start_open);
                    result.start_hovered = hovered;
                    result.start_clicked = clicked;
                    result.start_secondary = secondary;
                    result.start_anchor = Some(anchor);
                    ui.row().w(5.);
                    ui.row().w(1.).h(14.).bg(LINE);
                    ui.row().w(6.);
                    if let Some(desk) = desktop {
                        result.selection = workspaces(ui, desk, (side - START_RESERVED).max(0.));
                    }
                });
            ui.row().w(clock_width).gap(0).center().children(|ui| {
                let (hovered, anchor) = clock(ui, show_date);
                result.clock_hovered = hovered;
                result.clock_anchor = anchor;
            });
            ui.row()
                .w(side)
                .gap(0)
                .items_center()
                .justify_end()
                .children(|ui| {
                    input_badge(ui, input);
                    let mut used = 26.;
                    let update_view = update_badge_state(update);
                    let show_update =
                        update_view.is_some() && side >= used + UPDATE_GAP + UPDATE_WIDTH;
                    if show_update {
                        ui.row().w(UPDATE_GAP);
                        let (hovered, clicked, anchor) =
                            update_badge(ui, update_view.expect("checked above"));
                        result.update_hovered = hovered;
                        result.update_clicked = clicked;
                        result.update_anchor = anchor;
                        used += UPDATE_GAP + UPDATE_WIDTH;
                    }
                    let agent_view = agent_badge_state(agents);
                    let show_agent = agent_view.is_some() && side >= used + AGENT_GAP + AGENT_WIDTH;
                    if show_agent {
                        ui.row().w(AGENT_GAP);
                        let (hovered, anchor) =
                            agent_badge(ui, agent_view.expect("checked above"), agent_flash);
                        result.agent_hovered = hovered;
                        result.agent_anchor = Some(anchor);
                        used += AGENT_GAP + AGENT_WIDTH;
                    }
                    let show_magpie = side >= used + MAGPIE_GAP + MAGPIE_WIDTH;
                    if show_magpie {
                        ui.row().w(MAGPIE_GAP);
                        let (hovered, clicked, anchor) = magpie_badge(ui, magpie, magpie_flash);
                        result.magpie_hovered = hovered;
                        result.magpie_clicked = clicked;
                        result.magpie_anchor = anchor;
                        used += MAGPIE_GAP + MAGPIE_WIDTH;
                    }
                    let show_metrics = side >= used + METRICS_GAP + METRICS_WIDTH;
                    if show_metrics {
                        ui.row().w(METRICS_GAP);
                        let hover = metrics.draw(ui);
                        result.cpu_hovered = hover.cpu_hovered;
                        result.cpu_anchor = Some(hover.cpu_anchor);
                        result.ram_hovered = hover.ram_hovered;
                        result.ram_anchor = Some(hover.ram_anchor);
                    }
                });
        });
        ui.row().w_fill().h(1).bg(LINE);
    });
    result
}

fn start_button(ui: &mut Ui<'_>, open: bool) -> (bool, bool, bool, Anchor) {
    let response = ui
        .canvas(START_WIDTH, 26.)
        .aria_role(Role::Button)
        .aria_label("开始菜单")
        .keys(&[Key::Space, Key::Enter])
        .paint(|p| {
            let (w, h) = p.size();
            let state = p.response();
            let hovered = state.hovered() || state.focus_ring() > 0.;
            if state.pressed() {
                p.rounded(Rect::new(0., 0., w, h), 5., Color::hex(0x333333));
            } else if hovered || open {
                p.rounded(Rect::new(0., 0., w, h), 5., HOVER);
            }
            crate::ui::start_popup::windows_logo(
                p,
                Rect::new((w - 12.) / 2., (h - 12.) / 2., 12., 12.),
                WHITE,
            );
        });
    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    let clicked = response.clicked()
        || ui.key_pressed_on(&response, Key::Space)
        || ui.key_pressed_on(&response, Key::Enter);
    let rect = response.rect();
    (
        response.hovered(),
        clicked,
        response.secondary_clicked(),
        Anchor::new(rect.x, rect.w),
    )
}

fn magpie_badge(ui: &mut Ui<'_>, snapshot: &Snapshot, flash: bool) -> (bool, bool, Option<Anchor>) {
    let (dot_color, label, label_color, tooltip) = badge_state(snapshot, magpie::unix_now());
    let response = ui
        .canvas(MAGPIE_WIDTH, 26.)
        .aria_role(Role::Button)
        .aria_label(&tooltip)
        .keys(&[Key::Space, Key::Enter])
        .paint(|p| {
            let (w, h) = p.size();
            let state = p.response();
            let hovered = state.hovered() || state.focus_ring() > 0.;
            let bg = if hovered {
                if flash { FLASH_HOVER } else { HOVER }
            } else {
                FLASH
            };
            if hovered || flash {
                p.rounded(Rect::new(0., 0., w, h), 5., bg);
            }
            let dot_size = 8.;
            let dot_x = 9.;
            p.rounded(
                Rect::new(dot_x, (h - dot_size) / 2., dot_size, dot_size),
                dot_size / 2.,
                dot_color,
            );
            let font = Font::ui(11.).weight(FontWeight::SEMIBOLD);
            p.text(
                font,
                (dot_x + dot_size + 6., (h - 16.) / 2.),
                &label,
                label_color,
            );
        });
    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    let clicked = response.clicked()
        || ui.key_pressed_on(&response, Key::Space)
        || ui.key_pressed_on(&response, Key::Enter);
    let rect = response.rect();
    (
        response.hovered(),
        clicked,
        Some(Anchor::new(rect.x, rect.w)),
    )
}

fn badge_state(snapshot: &Snapshot, now: i64) -> (Color, String, Color, String) {
    let worst = snapshot.worst_quota(now).filter(|_| snapshot.online);
    let (dot_color, label, label_color) = match worst {
        Some((lowest, QuotaLevel::Critical)) => (RED, format!("Magpie {lowest:.0}%"), RED),
        Some((lowest, QuotaLevel::Warning)) => (AMBER, format!("Magpie {lowest:.0}%"), AMBER),
        _ if snapshot.online => (GREEN, "Magpie".to_owned(), LIGHT),
        _ => (OFFLINE, "Magpie".to_owned(), SUBTLE),
    };
    let mut tooltip = if snapshot.online {
        "Magpie 运行中".to_owned()
    } else {
        "Magpie 未连接".to_owned()
    };
    if let Some((lowest, level)) = worst {
        let hint = match level {
            QuotaLevel::Critical => "（不足）",
            QuotaLevel::Warning => "（偏低）",
            QuotaLevel::Normal => "",
        };
        tooltip.push_str(&format!(" · 最低配额 {lowest:.0}%{hint}"));
    }
    tooltip.push_str(" · 点击打开面板");
    (dot_color, label, label_color, tooltip)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdateAction {
    Downloading,
    Ready,
    Applying,
}

struct UpdateView {
    action: UpdateAction,
    label: &'static str,
    tooltip: String,
}

fn update_badge_state(state: &UpdateState) -> Option<UpdateView> {
    match state {
        UpdateState::Downloading { version } => Some(UpdateView {
            action: UpdateAction::Downloading,
            label: "下载中",
            tooltip: format!("正在后台下载更新 v{version}…"),
        }),
        UpdateState::Ready { version } => Some(UpdateView {
            action: UpdateAction::Ready,
            label: "重启更新",
            tooltip: format!("已下载 v{version}，点击重启并更新"),
        }),
        UpdateState::Applying { version } => Some(UpdateView {
            action: UpdateAction::Applying,
            label: "更新中",
            tooltip: format!("正在更新到 v{version}，rbar 将自动重启"),
        }),
        _ => None,
    }
}

fn update_badge(ui: &mut Ui<'_>, view: UpdateView) -> (bool, bool, Option<Anchor>) {
    let enabled = view.action == UpdateAction::Ready;
    let mut canvas = ui
        .canvas(UPDATE_WIDTH, 26.)
        .aria_role(Role::Button)
        .aria_label(&view.tooltip);
    if enabled {
        canvas = canvas.keys(&[Key::Space, Key::Enter]);
    }
    let response = canvas.paint(|p| {
        let (w, h) = p.size();
        let state = p.response();
        let hovered = enabled && (state.hovered() || state.focus_ring() > 0.);
        match view.action {
            UpdateAction::Ready => {
                p.rounded(
                    Rect::new(0., 0., w, h),
                    5.,
                    if hovered { FLASH_HOVER } else { FLASH },
                );
                let font = Font::ui(11.).weight(FontWeight::SEMIBOLD);
                let icon = 13.;
                let gap = 4.;
                let text_w = p.measure(font, view.label);
                let x = ((w - (icon + gap + text_w)) / 2.).round();
                p.icon(
                    IconName::RotateCcw,
                    Rect::new(x, (h - icon) / 2., icon, icon),
                    GREEN,
                );
                p.text(font, (x + icon + gap, (h - 16.) / 2.), view.label, GREEN);
            }
            UpdateAction::Downloading | UpdateAction::Applying => {
                p.rounded(Rect::new(0., 0., w, h), 5., BUSY_BG);
                let font = Font::ui(11.).weight(FontWeight::MEDIUM);
                let icon = 12.;
                let gap = 5.;
                let text_w = p.measure(font, view.label);
                let x = ((w - (icon + gap + text_w)) / 2.).round();
                p.icon(
                    IconName::Loader,
                    Rect::new(x, (h - icon) / 2., icon, icon),
                    SUBTLE,
                );
                p.text(font, (x + icon + gap, (h - 16.) / 2.), view.label, SUBTLE);
            }
        }
    });
    if enabled && response.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    ui.tooltip(&response, &view.tooltip);
    let clicked = enabled
        && (response.clicked()
            || ui.key_pressed_on(&response, Key::Space)
            || ui.key_pressed_on(&response, Key::Enter));
    let rect = response.rect();
    (
        response.hovered(),
        clicked,
        Some(Anchor::new(rect.x, rect.w)),
    )
}

struct AgentView {
    status: AgentStatus,
    label: String,
    dot: Color,
    text: Color,
    description: String,
}

fn agent_badge_state(snapshot: &agents::Snapshot) -> Option<AgentView> {
    let status = snapshot.aggregate_status()?;
    let total = snapshot.sessions.len();
    let mut label = format!("AI {}", status.label());
    if total > 1 {
        label.push_str(&format!(" {total}"));
    }
    let (dot, text) = match status {
        AgentStatus::Waiting => (AMBER, AMBER),
        AgentStatus::Error => (RED, RED),
        AgentStatus::Working => (CYAN, LIGHT),
        AgentStatus::Idle => (GREEN, LIGHT),
    };
    let mut sources = Vec::new();
    for source in [agents::Source::Claude, agents::Source::Codex] {
        let count = snapshot.count_source(source);
        if count > 0 {
            sources.push(format!("{} {count}", source.label()));
        }
    }
    let mut states = Vec::new();
    for state in [
        AgentStatus::Waiting,
        AgentStatus::Error,
        AgentStatus::Working,
        AgentStatus::Idle,
    ] {
        let count = snapshot.count_status(state);
        if count > 0 {
            states.push(format!("{} {count}", state.label()));
        }
    }
    let description = format!(
        "AI 运行状态 · 共 {total} 个会话（{}）· {}",
        sources.join("、"),
        states.join("，")
    );
    Some(AgentView {
        status,
        label,
        dot,
        text,
        description,
    })
}

fn agent_badge(ui: &mut Ui<'_>, view: AgentView, flash: bool) -> (bool, Anchor) {
    let flash = flash && !matches!(view.status, AgentStatus::Waiting | AgentStatus::Error);
    let response = ui
        .canvas(AGENT_WIDTH, 26.)
        .aria_role(Role::Group)
        .aria_label(&view.description)
        .paint(|p| {
            let (w, h) = p.size();
            let state = p.response();
            let hovered = state.hovered() || state.focus_ring() > 0.;
            let bg = if hovered {
                if flash { FLASH_HOVER } else { HOVER }
            } else {
                FLASH
            };
            if hovered || flash {
                p.rounded(Rect::new(0., 0., w, h), 5., bg);
            }
            let dot_size = 8.;
            let dot_x = 9.;
            p.rounded(
                Rect::new(dot_x, (h - dot_size) / 2., dot_size, dot_size),
                dot_size / 2.,
                view.dot,
            );
            let font = Font::ui(11.).weight(FontWeight::SEMIBOLD);
            p.text(
                font,
                (dot_x + dot_size + 6., (h - 16.) / 2.),
                &view.label,
                view.text,
            );
        });
    let rect = response.rect();
    (response.hovered(), Anchor::new(rect.x, rect.w))
}

fn input_badge(ui: &mut Ui<'_>, input: Mode) {
    let (label, fg) = match input {
        Mode::Chinese => ("中", WHITE),
        Mode::English => ("英", WHITE),
        Mode::Unknown => ("—", SUBTLE),
    };
    ui.row().size(26, 22).center().children(|ui| {
        ui.text(label)
            .text_size(13)
            .line_height(18)
            .font_semibold()
            .text_color(fg);
    });
}

fn clock(ui: &mut Ui<'_>, show_date: bool) -> (bool, Option<Anchor>) {
    let now = unsafe { GetLocalTime() };
    ui.request_repaint_after(Duration::from_millis(1000 - u64::from(now.wMilliseconds)));
    let (_, response) = ui
        .row()
        .h(26)
        .px(10)
        .gap(0)
        .items_center()
        .rounded(5)
        .hover(|style| style.bg(Color::hex(0x1a1a1a)))
        .children_with_response(|ui| {
            if show_date {
                let day = ["日", "一", "二", "三", "四", "五", "六"][now.wDayOfWeek as usize];
                ui.canvas(22, 16).pointer_events_none().paint(|p| {
                    p.icon(IconName::Calendar, Rect::new(0., 1., 14., 14.), SUBTLE);
                });
                ui.text(format_args!("{}月{}日  周{day}", now.wMonth, now.wDay))
                    .text_size(12)
                    .line_height(18)
                    .text_color(Color::hex(0xcccccc));
                ui.row().w(14);
            }
            ui.text(format_args!(
                "{:02}:{:02}:{:02}",
                now.wHour, now.wMinute, now.wSecond
            ))
            .mono()
            .text_size(13)
            .line_height(18)
            .tabular_nums(true)
            .text_color(WHITE);
        });
    let rect = response.rect();
    (response.hovered(), Some(Anchor::new(rect.x, rect.w)))
}

fn workspaces(ui: &mut Ui<'_>, desk: &Desktop, available: f32) -> Option<String> {
    let mut selection = None;
    let mut hover = None;
    let pitch = (available / desk.spaces.len().max(1) as f32).clamp(16., 32.);
    for space in &desk.spaces {
        let response = ui.key(&space.name, |ui| {
            ui.canvas(pitch, HEIGHT_DIP - 2)
                .aria_role(Role::Button)
                .aria_label(format_args!(
                    "工作区 {} {}",
                    space.name,
                    space.alias.as_deref().unwrap_or("")
                ))
                .keys(&[Key::Space, Key::Enter])
                .paint(|p| tab(p, space))
        });
        if response.hovered() {
            hover = Some(space);
            ui.set_cursor(CursorIcon::Pointer);
        }
        if !space.current
            && (response.clicked()
                || ui.key_pressed_on(&response, Key::Space)
                || ui.key_pressed_on(&response, Key::Enter))
        {
            selection = Some(space.name.clone());
        }
    }
    if available - pitch * desk.spaces.len() as f32 > 120. {
        slash(ui);
        context(ui, desk, hover);
    } else {
        ui.spacer();
    }
    selection
}

fn slash(ui: &mut Ui<'_>) {
    ui.canvas(34, 20).pointer_events_none().paint(|p| {
        p.line((13., 19.), (21., 1.), 1., Color::hex(0x414141));
    });
}

fn tab(p: &mut Painter<'_>, space: &Workspace) {
    let (w, h) = p.size();
    if w < 4. {
        return;
    }
    let response = p.response();
    let hover = response.hovered() || response.focus_ring() > 0.;
    let button = (w - 4.).min(24.);
    let rect = Rect::new(((w - button) / 2.).round(), (h - 22.) / 2., button, 22.);
    if space.current {
        p.rounded(rect, 5., WHITE);
    } else if hover {
        p.rounded(
            rect,
            5.,
            if response.pressed() {
                Color::hex(0x333333)
            } else {
                Color::hex(0x1f1f1f)
            },
        );
    }
    let color = if space.current {
        BLACK
    } else if hover || space.windows > 0 {
        WHITE
    } else {
        Color::hex(0x888888)
    };
    let font = Font::mono(13.).weight(if space.current {
        FontWeight::BOLD
    } else {
        FontWeight::MEDIUM
    });
    let mut label = space.name.as_str();
    while label.chars().count() > 1 && p.measure(font, label) > button - 2. {
        label = &label[..label.char_indices().next_back().unwrap().0];
    }
    let x = ((w - p.measure(font, label)) / 2.).round();
    p.text(font, (x, (h - 16.) / 2.), label, color);
    if !space.current && space.windows > 0 {
        p.rounded(Rect::new(w / 2. - 1.5, h - 5., 3., 3.), 1.5, SUBTLE);
    }
}

fn context(ui: &mut Ui<'_>, desk: &Desktop, hover: Option<&Workspace>) {
    let label = match hover {
        Some(space) => {
            let name = space.alias.as_deref().unwrap_or(&space.name);
            format!("{name}   ·   {} 个窗口", space.windows)
        }
        None if desk.title.is_empty() => "空工作区".to_owned(),
        None => desk.title.clone(),
    };
    ui.text(label)
        .w_fill()
        .truncate()
        .text_size(13)
        .text_color(Color::hex(0xd4d4d4));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrations::magpie::{QuotaCard, QuotaWindow};
    use cpui::{App, Context, Offscreen, Theme};

    struct TestBar {
        desktop: Desktop,
        snapshot: Snapshot,
        agents: agents::Snapshot,
        agent_flash: bool,
        update: UpdateState,
        clicks: Vec<String>,
        start_hovered: bool,
        start_anchor: Option<Anchor>,
        start_clicks: usize,
        start_secondary: usize,
        clock_hovered: bool,
        clock_anchor: Option<Anchor>,
        agent_hovered: bool,
        agent_anchor: Option<Anchor>,
        magpie_clicks: usize,
        magpie_hovered: bool,
        magpie_anchor: Option<Anchor>,
        update_clicks: usize,
        update_hovered: bool,
        update_anchor: Option<Anchor>,
        cpu_hovered: bool,
        cpu_anchor: Option<Anchor>,
        ram_hovered: bool,
        ram_anchor: Option<Anchor>,
        metrics: Metrics,
    }

    impl App for TestBar {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let badges = Badges {
                agents: &self.agents,
                agent_flash: self.agent_flash,
                magpie: &self.snapshot,
                magpie_flash: false,
                update: &self.update,
                start_open: false,
            };
            let result = render(
                ui,
                Some(&self.desktop),
                &mut self.metrics,
                Mode::Chinese,
                &badges,
            );
            if let Some(name) = result.selection {
                self.clicks.push(name);
            }
            self.start_hovered = result.start_hovered;
            self.start_anchor = result.start_anchor;
            if result.start_clicked {
                self.start_clicks += 1;
            }
            if result.start_secondary {
                self.start_secondary += 1;
            }
            self.clock_hovered = result.clock_hovered;
            self.clock_anchor = result.clock_anchor;
            self.agent_hovered = result.agent_hovered;
            self.agent_anchor = result.agent_anchor;
            if result.magpie_clicked {
                self.magpie_clicks += 1;
            }
            self.magpie_hovered = result.magpie_hovered;
            self.magpie_anchor = result.magpie_anchor;
            if result.update_clicked {
                self.update_clicks += 1;
            }
            self.update_hovered = result.update_hovered;
            self.update_anchor = result.update_anchor;
            self.cpu_hovered = result.cpu_hovered;
            self.cpu_anchor = result.cpu_anchor;
            self.ram_hovered = result.ram_hovered;
            self.ram_anchor = result.ram_anchor;
        }
    }

    fn test_bar(desktop: Desktop) -> TestBar {
        TestBar {
            desktop,
            snapshot: Snapshot::default(),
            agents: agents::Snapshot::default(),
            agent_flash: false,
            update: UpdateState::Idle,
            clicks: Vec::new(),
            start_hovered: false,
            start_anchor: None,
            start_clicks: 0,
            start_secondary: 0,
            clock_hovered: false,
            clock_anchor: None,
            agent_hovered: false,
            agent_anchor: None,
            magpie_clicks: 0,
            magpie_hovered: false,
            magpie_anchor: None,
            update_clicks: 0,
            update_hovered: false,
            update_anchor: None,
            cpu_hovered: false,
            cpu_anchor: None,
            ram_hovered: false,
            ram_anchor: None,
            metrics: Metrics::default(),
        }
    }

    #[test]
    fn clicking_empty_workspace_sends_only_its_real_name_once() {
        let mut app = test_bar(Desktop {
            spaces: vec![
                Workspace {
                    name: "1".into(),
                    current: true,
                    ..Default::default()
                },
                Workspace {
                    name: "2".into(),
                    alias: Some("Terminal".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        let mut target = Offscreen::new(1200., HEIGHT_DIP as f32, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut app);
        for x in [74., 106.] {
            ctx.input.pointer = Some((x, HEIGHT_DIP as f32 / 2.));
            ctx.input.pressed = true;
            ctx.frame(&mut target, &mut app);
            ctx.input.released = true;
            ctx.frame(&mut target, &mut app);
        }
        assert_eq!(app.clicks, ["2"]);
        assert_eq!(app.start_clicks, 0);
    }

    #[test]
    fn start_button_sits_left_of_workspaces_and_reports_clicks() {
        let mut app = test_bar(Desktop {
            spaces: vec![Workspace {
                name: "1".into(),
                current: true,
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut target = Offscreen::new(1200., HEIGHT_DIP as f32, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut app);
        let anchor = app.start_anchor.expect("start anchor");
        assert_eq!((anchor.x, anchor.width), (12., START_WIDTH));
        let center = (anchor.x + anchor.width / 2., HEIGHT_DIP as f32 / 2.);
        ctx.input.pointer = Some(center);
        ctx.frame(&mut target, &mut app);
        assert!(app.start_hovered);
        ctx.input.pressed = true;
        ctx.frame(&mut target, &mut app);
        ctx.input.released = true;
        ctx.frame(&mut target, &mut app);
        assert_eq!(app.start_clicks, 1);
        assert!(app.clicks.is_empty());

        ctx.input.secondary = true;
        ctx.frame(&mut target, &mut app);
        assert_eq!(app.start_secondary, 1);
        ctx.input.secondary = false;
        ctx.input.pointer = None;
        ctx.frame(&mut target, &mut app);
        assert!(!app.start_hovered);
    }

    #[test]
    fn clicking_magpie_badge_reports_hover_and_click() {
        let mut app = test_bar(Desktop::default());
        let mut target = Offscreen::new(1200., HEIGHT_DIP as f32, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut app);
        let anchor = app.magpie_anchor.expect("badge anchor");
        let (x, width) = (anchor.x, anchor.width);
        assert!(width > 0.);
        let center = (x + width / 2., HEIGHT_DIP as f32 / 2.);
        ctx.input.pointer = Some(center);
        ctx.frame(&mut target, &mut app);
        assert!(app.magpie_hovered);
        ctx.input.pressed = true;
        ctx.frame(&mut target, &mut app);
        ctx.input.released = true;
        ctx.frame(&mut target, &mut app);
        assert_eq!(app.magpie_clicks, 1);
    }

    #[test]
    fn update_button_is_hidden_unless_update_is_active() {
        let mut app = test_bar(Desktop::default());
        let mut target = Offscreen::new(1200., HEIGHT_DIP as f32, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut app);
        assert!(app.update_anchor.is_none());

        app.update = UpdateState::Ready {
            version: "0.3.0".into(),
        };
        ctx.frame(&mut target, &mut app);
        assert!(app.update_anchor.is_some());
    }

    #[test]
    fn clicking_ready_update_button_reports_click_once() {
        let mut app = test_bar(Desktop::default());
        app.update = UpdateState::Ready {
            version: "0.3.0".into(),
        };
        let mut target = Offscreen::new(1200., HEIGHT_DIP as f32, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut app);
        let anchor = app.update_anchor.expect("update anchor");
        let (x, width) = (anchor.x, anchor.width);
        assert!(width > 0.);
        let center = (x + width / 2., HEIGHT_DIP as f32 / 2.);
        ctx.input.pointer = Some(center);
        ctx.frame(&mut target, &mut app);
        assert!(app.update_hovered);
        ctx.input.pressed = true;
        ctx.frame(&mut target, &mut app);
        ctx.input.released = true;
        ctx.frame(&mut target, &mut app);
        assert_eq!(app.update_clicks, 1);
    }

    #[test]
    fn downloading_update_button_ignores_clicks() {
        let mut app = test_bar(Desktop::default());
        app.update = UpdateState::Downloading {
            version: "0.3.0".into(),
        };
        let mut target = Offscreen::new(1200., HEIGHT_DIP as f32, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut app);
        let anchor = app.update_anchor.expect("update anchor");
        let (x, width) = (anchor.x, anchor.width);
        let center = (x + width / 2., HEIGHT_DIP as f32 / 2.);
        ctx.input.pointer = Some(center);
        ctx.frame(&mut target, &mut app);
        ctx.input.pressed = true;
        ctx.frame(&mut target, &mut app);
        ctx.input.released = true;
        ctx.frame(&mut target, &mut app);
        assert_eq!(app.update_clicks, 0);
    }

    #[test]
    fn narrow_bar_keeps_update_button_and_hides_magpie_badge() {
        let mut app = test_bar(Desktop::default());
        app.update = UpdateState::Ready {
            version: "0.3.0".into(),
        };
        let mut target = Offscreen::new(500., HEIGHT_DIP as f32, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut app);
        assert!(app.update_anchor.is_some());
        assert!(app.magpie_anchor.is_none());
    }

    #[test]
    fn update_badge_state_maps_update_states() {
        assert!(update_badge_state(&UpdateState::Idle).is_none());
        assert!(update_badge_state(&UpdateState::Checking { manual: true }).is_none());
        assert!(update_badge_state(&UpdateState::UpToDate { manual: true }).is_none());

        let downloading = update_badge_state(&UpdateState::Downloading {
            version: "0.3.0".into(),
        })
        .unwrap();
        assert_eq!(downloading.action, UpdateAction::Downloading);
        assert_eq!(downloading.label, "下载中");
        assert!(downloading.tooltip.contains("v0.3.0"));

        let ready = update_badge_state(&UpdateState::Ready {
            version: "0.3.0".into(),
        })
        .unwrap();
        assert_eq!(ready.action, UpdateAction::Ready);
        assert_eq!(ready.label, "重启更新");

        let applying = update_badge_state(&UpdateState::Applying {
            version: "0.3.0".into(),
        })
        .unwrap();
        assert_eq!(applying.action, UpdateAction::Applying);
        assert_eq!(applying.label, "更新中");
    }

    #[test]
    fn magpie_badge_reflects_status_and_quota_thresholds() {
        let mut snapshot = Snapshot {
            online: true,
            ..Snapshot::default()
        };
        let state = badge_state(&snapshot, 100);
        assert_eq!(state.0, GREEN);
        assert_eq!(state.1, "Magpie");

        let mut card = QuotaCard {
            provider: "codex".into(),
            name: "ChatGPT".into(),
            ..QuotaCard::default()
        };
        card.windows.push(QuotaWindow {
            name: "5 hours".into(),
            used: 80.,
            remaining: 20.,
            reset_at: None,
        });
        snapshot.cards = vec![card];
        let state = badge_state(&snapshot, 100);
        assert_eq!(state.0, AMBER);
        assert_eq!(state.1, "Magpie 20%");

        snapshot.cards[0].windows[0].remaining = 10.;
        let state = badge_state(&snapshot, 100);
        assert_eq!(state.0, RED);
        assert_eq!(state.1, "Magpie 10%");

        snapshot.cards[0].windows[0].reset_at = Some(99);
        let state = badge_state(&snapshot, 100);
        assert_eq!(state.0, GREEN);
        assert_eq!(state.1, "Magpie");

        snapshot.online = false;
        snapshot.cards[0].windows[0].reset_at = None;
        snapshot.cards[0].windows[0].remaining = 5.;
        let state = badge_state(&snapshot, 100);
        assert_eq!(state.0, OFFLINE);
        assert_eq!(state.1, "Magpie");
    }
    fn agent_session(
        source: agents::Source,
        status: AgentStatus,
        project: &str,
    ) -> agents::SessionView {
        agents::SessionView {
            source,
            project: project.into(),
            model: "test-model".into(),
            status,
            updated_at_ms: 1,
        }
    }

    #[test]
    fn agent_badge_hidden_without_sessions_and_aggregates_priority() {
        assert!(agent_badge_state(&agents::Snapshot::default()).is_none());

        let snapshot = agents::Snapshot {
            sessions: vec![
                agent_session(agents::Source::Claude, AgentStatus::Idle, "a"),
                agent_session(agents::Source::Codex, AgentStatus::Working, "b"),
            ],
            completion: 0,
        };
        let view = agent_badge_state(&snapshot).unwrap();
        assert_eq!(view.label, "AI 运行中 2");
        assert_eq!(view.dot, CYAN);
        assert!(view.description.contains("Claude Code 1"));
        assert!(view.description.contains("Codex 1"));

        let snapshot = agents::Snapshot {
            sessions: vec![
                agent_session(agents::Source::Claude, AgentStatus::Error, "a"),
                agent_session(agents::Source::Codex, AgentStatus::Waiting, "b"),
            ],
            completion: 0,
        };
        let view = agent_badge_state(&snapshot).unwrap();
        assert_eq!(view.label, "AI 待确认 2");
        assert_eq!(view.dot, AMBER);

        let snapshot = agents::Snapshot {
            sessions: vec![agent_session(
                agents::Source::Claude,
                AgentStatus::Error,
                "a",
            )],
            completion: 0,
        };
        let view = agent_badge_state(&snapshot).unwrap();
        assert_eq!(view.label, "AI 出错");
        assert_eq!(view.dot, RED);

        let snapshot = agents::Snapshot {
            sessions: vec![agent_session(
                agents::Source::Claude,
                AgentStatus::Idle,
                "a",
            )],
            completion: 0,
        };
        let view = agent_badge_state(&snapshot).unwrap();
        assert_eq!(view.label, "AI 空闲");
        assert_eq!(view.dot, GREEN);
    }

    #[test]
    fn hovering_agent_badge_reports_hover_and_anchor() {
        let mut app = test_bar(Desktop::default());
        app.agents = agents::Snapshot {
            sessions: vec![agent_session(
                agents::Source::Claude,
                AgentStatus::Working,
                "demo",
            )],
            completion: 0,
        };
        let mut target = Offscreen::new(1200., HEIGHT_DIP as f32, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut app);
        let anchor = app.agent_anchor.expect("agent anchor");
        let (x, width) = (anchor.x, anchor.width);
        assert!(width > 0.);
        let center = (x + width / 2., HEIGHT_DIP as f32 / 2.);
        ctx.input.pointer = Some(center);
        ctx.frame(&mut target, &mut app);
        assert!(app.agent_hovered);
        ctx.input.pointer = None;
        ctx.frame(&mut target, &mut app);
        assert!(!app.agent_hovered);
    }

    #[test]
    fn agent_badge_sits_between_update_and_magpie() {
        let mut app = test_bar(Desktop::default());
        app.agents = agents::Snapshot {
            sessions: vec![agent_session(
                agents::Source::Codex,
                AgentStatus::Idle,
                "demo",
            )],
            completion: 0,
        };
        let mut target = Offscreen::new(1200., HEIGHT_DIP as f32, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut app);
        let agent = app.agent_anchor.unwrap();
        let (agent_x, agent_w) = (agent.x, agent.width);
        let magpie_x = app.magpie_anchor.unwrap().x;
        assert!(agent_x + agent_w < magpie_x);

        app.update = UpdateState::Ready {
            version: "0.3.0".into(),
        };
        ctx.frame(&mut target, &mut app);
        let update = app.update_anchor.unwrap();
        let (update_x, update_w) = (update.x, update.width);
        let agent_x = app.agent_anchor.unwrap().x;
        assert!(update_x + update_w < agent_x);
    }

    #[test]
    fn hovering_metrics_cards_reports_hover_and_anchor() {
        let mut app = test_bar(Desktop::default());
        let mut target = Offscreen::new(1200., HEIGHT_DIP as f32, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut app);
        let cpu = app.cpu_anchor.expect("cpu anchor");
        let (cpu_x, cpu_w) = (cpu.x, cpu.width);
        let ram = app.ram_anchor.expect("ram anchor");
        let (ram_x, ram_w) = (ram.x, ram.width);
        assert!(cpu_w > 0. && ram_w > 0.);
        assert!(cpu_x + cpu_w < ram_x);

        ctx.input.pointer = Some((cpu_x + cpu_w / 2., HEIGHT_DIP as f32 / 2.));
        ctx.frame(&mut target, &mut app);
        assert!(app.cpu_hovered);
        assert!(!app.ram_hovered);

        ctx.input.pointer = Some((ram_x + ram_w / 2., HEIGHT_DIP as f32 / 2.));
        ctx.frame(&mut target, &mut app);
        assert!(!app.cpu_hovered);
        assert!(app.ram_hovered);

        ctx.input.pointer = None;
        ctx.frame(&mut target, &mut app);
        assert!(!app.cpu_hovered);
        assert!(!app.ram_hovered);
    }

    #[test]
    fn narrow_bar_hides_agent_badge_before_update_button() {
        let mut app = test_bar(Desktop::default());
        app.agents = agents::Snapshot {
            sessions: vec![agent_session(
                agents::Source::Claude,
                AgentStatus::Idle,
                "demo",
            )],
            completion: 0,
        };
        app.update = UpdateState::Ready {
            version: "0.3.0".into(),
        };
        let mut target = Offscreen::new(400., HEIGHT_DIP as f32, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut app);
        assert!(app.update_anchor.is_some());
        assert!(app.agent_anchor.is_none());
        assert!(app.magpie_anchor.is_none());
    }
}
