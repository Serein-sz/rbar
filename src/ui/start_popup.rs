//! 开始按钮的悬停快速操作卡片，以及点击打开的开始面板。

use crate::integrations::start::{self, QuickAction, Snapshot};
use crate::ui::popup;
use cpui::{Color, CursorIcon, Font, FontWeight, Painter, Rect, Scrollbar, Ui};
use std::time::{Duration, Instant};

const HOVER_CARD_WIDTH: f32 = 360.;
const HOVER_CARD_HEIGHT: f32 = 196.;
const HOVER_WINDOW_SIZE: (f32, f32) = (
    HOVER_CARD_WIDTH + popup::MARGIN * 2.,
    HOVER_CARD_HEIGHT + popup::MARGIN * 2.,
);

const PANEL_CARD_WIDTH: f32 = 440.;
const PANEL_CARD_HEIGHT: f32 = 544.;
const PANEL_WINDOW_SIZE: (f32, f32) = (
    PANEL_CARD_WIDTH + popup::MARGIN * 2.,
    PANEL_CARD_HEIGHT + popup::MARGIN * 2.,
);

/// 重启、关机等待二次确认的时长。
pub const POWER_CONFIRM: Duration = Duration::from_secs(3);
/// 开始面板可见时轮询鼠标按键的间隔。
const PANEL_POLL: Duration = Duration::from_millis(50);

const CARD: Color = Color::hex(0x111111);
const LINE: Color = Color::hex(0x292929);
const BORDER: Color = Color::hex(0x2e2e2e);
const TILE: Color = Color::hex(0x181818);
const TILE_HOVER: Color = Color::hex(0x242424);
const DANGER_TILE: Color = Color::hex(0x3a1e1e);
const DANGER_HOVER: Color = Color::hex(0x4a2626);
const WHITE: Color = Color::hex(0xfafafa);
const LIGHT: Color = Color::hex(0xd4d4d4);
const SUBTLE: Color = Color::hex(0xa1a1a1);
const MUTED: Color = Color::hex(0x5a5a5a);
const RED: Color = Color::hex(0xf87171);

#[derive(Default)]
pub struct HoverRendered {
    pub hovered: bool,
    pub action: Option<QuickAction>,
}

#[derive(Default)]
pub struct PanelRendered {
    pub action: Option<PanelAction>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelAction {
    Quick(QuickAction),
    Shortcut(usize),
}

pub fn hover_component() -> popup::Popup {
    popup::Popup::new("start-hover", "rbar 快速操作", HOVER_WINDOW_SIZE)
}

pub fn panel_component() -> popup::Popup {
    popup::Popup::new("start-panel", "rbar 开始", PANEL_WINDOW_SIZE)
}

/// 在 `rect` 内绘制四格 Windows 徽标。
pub fn windows_logo(p: &mut Painter<'_>, rect: Rect, color: Color) {
    let gap = (rect.w * 0.14).max(1.);
    let pane = (rect.w - gap) / 2.;
    let radius = (pane * 0.14).clamp(0.5, 1.4);
    for (col, row) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
        p.rounded(
            Rect::new(
                rect.x + col * (pane + gap),
                rect.y + row * (pane + gap),
                pane,
                pane,
            ),
            radius,
            color,
        );
    }
}

pub fn render_hover(ui: &mut Ui<'_>) -> HoverRendered {
    popup::keep_style(ui);
    let mut rendered = HoverRendered::default();
    ui.column().fill().p(popup::MARGIN).children(|ui| {
        let ((), card) = ui
            .column()
            .fill()
            .p(16)
            .bg(CARD)
            .rounded(14)
            .border(1, BORDER)
            .shadow_lg()
            .children_with_response(|ui| {
                ui.column().fill().gap(10).children(|ui| {
                    header(ui, "快速操作", None);
                    divider(ui);
                    ui.grid_cols(3).w_fill().gap(8.).children(|ui| {
                        for action in start::QUICK_ACTIONS {
                            if action_tile(ui, action.label(), false, 44.) {
                                rendered.action = Some(action);
                            }
                        }
                    });
                    ui.text("点击开始按钮查看所有应用")
                        .text_size(10.)
                        .line_height(14.)
                        .text_color(MUTED);
                });
            });
        rendered.hovered = card.hovered();
    });
    rendered
}

pub fn render_panel(
    ui: &mut Ui<'_>,
    snapshot: &Snapshot,
    pending: &mut Option<(QuickAction, Instant)>,
) -> PanelRendered {
    popup::keep_style(ui);
    ui.request_repaint_after(PANEL_POLL);
    let now = Instant::now();
    if let Some((_, until)) = *pending {
        if now >= until {
            *pending = None;
        } else {
            ui.request_repaint_after(until - now);
        }
    }
    let mut rendered = PanelRendered::default();
    ui.column().fill().p(popup::MARGIN).children(|ui| {
        ui.column()
            .fill()
            .p(16)
            .bg(CARD)
            .rounded(14)
            .border(1, BORDER)
            .shadow_lg()
            .children(|ui| {
                ui.column().fill().gap(10).children(|ui| {
                    header(ui, "开始", Some(app_subtitle(snapshot)));
                    divider(ui);
                    section_title(ui, "快捷操作");
                    panel_actions(ui, &start::PANEL_ACTIONS, pending, &mut rendered.action);
                    section_title(ui, "电源");
                    panel_actions(ui, &start::POWER_ACTIONS, pending, &mut rendered.action);
                    section_title(ui, "应用");
                    app_list(ui, snapshot, &mut rendered.action);
                    footer(ui, &mut rendered.action);
                });
            });
    });
    rendered
}

fn header(ui: &mut Ui<'_>, title: &str, subtitle: Option<String>) {
    ui.row().w_fill().items_center().gap(8.).children(|ui| {
        ui.canvas(18., 18.).pointer_events_none().paint(|p| {
            windows_logo(p, Rect::new(0., 0., 18., 18.), WHITE);
        });
        ui.text(title)
            .text_size(15.)
            .line_height(20.)
            .font_semibold()
            .text_color(WHITE);
        ui.spacer();
        if let Some(subtitle) = subtitle {
            ui.text(subtitle)
                .text_size(11.)
                .line_height(16.)
                .text_color(SUBTLE);
        }
    });
}

fn app_subtitle(snapshot: &Snapshot) -> String {
    if !snapshot.loaded {
        "加载中…".to_owned()
    } else if snapshot.shortcuts.is_empty() {
        "暂无应用".to_owned()
    } else {
        format!("{} 个应用", snapshot.shortcuts.len())
    }
}

fn divider(ui: &mut Ui<'_>) {
    ui.row().w_fill().h(1).bg(LINE);
}

fn section_title(ui: &mut Ui<'_>, title: &str) {
    ui.text(title)
        .text_size(11.)
        .line_height(16.)
        .font_semibold()
        .text_color(SUBTLE);
}

fn action_tile(ui: &mut Ui<'_>, label: &str, confirm: bool, height: f32) -> bool {
    let bg = if confirm { DANGER_TILE } else { TILE };
    let hover_bg = if confirm { DANGER_HOVER } else { TILE_HOVER };
    let text_color = if confirm { RED } else { LIGHT };
    let ((), response) = ui
        .row()
        .h(height)
        .center()
        .rounded(8.)
        .bg(bg)
        .hover(move |style| style.bg(hover_bg))
        .children_with_response(|ui| {
            ui.text(label)
                .text_size(12.)
                .line_height(16.)
                .font_semibold()
                .text_color(text_color);
        });
    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    response.clicked()
}

fn panel_actions(
    ui: &mut Ui<'_>,
    actions: &[QuickAction],
    pending: &mut Option<(QuickAction, Instant)>,
    out: &mut Option<PanelAction>,
) {
    ui.grid_cols(4).w_fill().gap(8.).children(|ui| {
        for &action in actions {
            let armed = pending.is_some_and(|(current, _)| current == action);
            let label = if armed {
                format!("确认{}？", action.label())
            } else {
                action.label().to_owned()
            };
            if action_tile(ui, &label, armed, 40.) {
                if action.needs_confirm() && !armed {
                    *pending = Some((action, Instant::now() + POWER_CONFIRM));
                } else {
                    *pending = None;
                    *out = Some(PanelAction::Quick(action));
                }
            }
        }
    });
}

fn app_list(ui: &mut Ui<'_>, snapshot: &Snapshot, action: &mut Option<PanelAction>) {
    ui.scroll()
        .w_fill()
        .h_fill()
        .gap(6.)
        .scrollbar(Scrollbar::Hover)
        .children(|ui| {
            if !snapshot.loaded {
                empty_hint(ui, "正在加载应用…");
                return;
            }
            if snapshot.shortcuts.is_empty() {
                empty_hint(ui, "未找到开始菜单快捷方式");
                return;
            }
            ui.grid_cols(2).w_fill().gap(6.).children(|ui| {
                for (index, shortcut) in snapshot.shortcuts.iter().enumerate() {
                    let ((), response) = ui
                        .row()
                        .h(38.)
                        .items_center()
                        .gap(8.)
                        .px(6.)
                        .rounded(6.)
                        .hover(|style| style.bg(TILE_HOVER))
                        .children_with_response(|ui| {
                            app_icon(ui, shortcut);
                            ui.text(&shortcut.name)
                                .w_fill()
                                .truncate()
                                .text_size(12.)
                                .line_height(16.)
                                .text_color(LIGHT);
                        });
                    if response.hovered() {
                        ui.set_cursor(CursorIcon::Pointer);
                    }
                    if response.clicked() {
                        *action = Some(PanelAction::Shortcut(index));
                    }
                }
            });
        });
}

fn empty_hint(ui: &mut Ui<'_>, text: &str) {
    ui.column().w_fill().h(100.).center().children(|ui| {
        ui.text(text)
            .text_size(12.)
            .line_height(18.)
            .text_color(SUBTLE);
    });
}

fn app_icon(ui: &mut Ui<'_>, shortcut: &start::Shortcut) {
    if let Some(icon) = &shortcut.icon {
        ui.image(icon).size(22, 22);
        return;
    }
    let initial = shortcut
        .name
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    ui.canvas(22., 22.).pointer_events_none().paint(move |p| {
        p.rounded(Rect::new(0., 0., 22., 22.), 5., TILE);
        let font = Font::ui(11.).weight(FontWeight::SEMIBOLD);
        let width = p.measure(font, &initial);
        p.text(
            font,
            ((22. - width) / 2., (22. - 16.) / 2.),
            &initial,
            SUBTLE,
        );
    });
}

fn footer(ui: &mut Ui<'_>, action: &mut Option<PanelAction>) {
    ui.row().w_fill().items_center().gap(6.).children(|ui| {
        ui.text("点击外部或再次点击开始按钮关闭")
            .text_size(10.)
            .line_height(14.)
            .text_color(MUTED);
        ui.spacer();
        if ui
            .button(QuickAction::AllApps.label())
            .small()
            .ghost()
            .clicked()
        {
            *action = Some(PanelAction::Quick(QuickAction::AllApps));
        }
        if ui
            .button(QuickAction::NativeStart.label())
            .small()
            .ghost()
            .clicked()
        {
            *action = Some(PanelAction::Quick(QuickAction::NativeStart));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrations::start::Shortcut;
    use cpui::{App, Context, Offscreen, Theme};
    use std::path::PathBuf;

    struct Preview {
        snapshot: Snapshot,
        hover_mode: bool,
        pending: Option<(QuickAction, Instant)>,
        hovered: bool,
        hover_actions: Vec<QuickAction>,
        panel_actions: Vec<PanelAction>,
    }

    impl App for Preview {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if self.hover_mode {
                let rendered = render_hover(ui);
                self.hovered = rendered.hovered;
                if let Some(action) = rendered.action {
                    self.hover_actions.push(action);
                }
            } else {
                let rendered = render_panel(ui, &self.snapshot, &mut self.pending);
                if let Some(action) = rendered.action {
                    self.panel_actions.push(action);
                }
            }
        }
    }

    fn sample_snapshot(loaded: bool) -> Snapshot {
        Snapshot {
            loaded,
            shortcuts: vec![
                Shortcut {
                    name: "Visual Studio Code".into(),
                    path: PathBuf::from(r"C:\Start Menu\Visual Studio Code.lnk"),
                    icon: None,
                },
                Shortcut {
                    name: "记事本".into(),
                    path: PathBuf::from(r"C:\Start Menu\记事本.lnk"),
                    icon: None,
                },
            ],
        }
    }

    fn preview(snapshot: Snapshot, hover_mode: bool) -> Preview {
        Preview {
            snapshot,
            hover_mode,
            pending: None,
            hovered: false,
            hover_actions: Vec::new(),
            panel_actions: Vec::new(),
        }
    }

    fn click(ctx: &mut Context, target: &mut Offscreen, app: &mut Preview, x: f32, y: f32) {
        ctx.input.pointer = Some((x, y));
        ctx.frame(target, app);
        ctx.input.pressed = true;
        ctx.frame(target, app);
        ctx.input.released = true;
        ctx.frame(target, app);
        ctx.input.pointer = None;
        ctx.frame(target, app);
    }

    #[test]
    fn renders_hover_card_without_actions() {
        let mut target =
            Offscreen::new_transparent(HOVER_WINDOW_SIZE.0, HOVER_WINDOW_SIZE.1, 1.).unwrap();
        let mut ctx = Context::new(popup::theme());
        let mut app = preview(sample_snapshot(true), true);
        ctx.frame(&mut target, &mut app);
        assert!(app.hover_actions.is_empty());
        let snapshot = target.snapshot();
        assert_eq!(snapshot.pixels[0] >> 24, 0);
        let middle = (snapshot.height / 2 * snapshot.width + snapshot.width / 2) as usize;
        assert_eq!(snapshot.pixels[middle] >> 24, 0xff);
    }

    #[test]
    fn renders_panel_with_loaded_and_loading_apps() {
        for loaded in [false, true] {
            let mut target =
                Offscreen::new_transparent(PANEL_WINDOW_SIZE.0, PANEL_WINDOW_SIZE.1, 1.).unwrap();
            let mut ctx = Context::new(popup::theme());
            let mut app = preview(sample_snapshot(loaded), false);
            ctx.frame(&mut target, &mut app);
            assert!(app.panel_actions.is_empty());
            let snapshot = target.snapshot();
            assert_eq!(snapshot.pixels[0] >> 24, 0);
            let middle = (snapshot.height / 2 * snapshot.width + snapshot.width / 2) as usize;
            assert_eq!(snapshot.pixels[middle] >> 24, 0xff);
        }
    }

    #[test]
    fn clicking_quick_action_reports_action() {
        let mut target =
            Offscreen::new_transparent(HOVER_WINDOW_SIZE.0, HOVER_WINDOW_SIZE.1, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        let mut app = preview(sample_snapshot(true), true);
        ctx.frame(&mut target, &mut app);
        // 3 列网格第一格“终端”：卡片左上角 (12, 12)，内边距 16，标题 20、分隔与间距后为网格。
        let cx = popup::MARGIN + 16. + (HOVER_CARD_WIDTH - 32. - 16.) / 6.;
        let cy = popup::MARGIN + 16. + 20. + 10. + 1. + 10. + 22.;
        click(&mut ctx, &mut target, &mut app, cx, cy);
        assert_eq!(app.hover_actions, [QuickAction::Terminal]);
    }

    #[test]
    fn destructive_action_requires_confirmation() {
        let mut target =
            Offscreen::new_transparent(PANEL_WINDOW_SIZE.0, PANEL_WINDOW_SIZE.1, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        let mut app = preview(sample_snapshot(true), false);
        ctx.frame(&mut target, &mut app);
        // 电源行第四格“关机”：标题 20 + 间距 10 + 分隔 1 + 间距 10 + 快捷操作标题 16 + 间距 10
        // + 网格 40 + 间距 10 + 电源标题 16 + 间距 10，再取该行中心。
        let row_top =
            popup::MARGIN + 16. + 20. + 10. + 1. + 10. + 16. + 10. + 40. + 10. + 16. + 10.;
        let col_w = (PANEL_CARD_WIDTH - 32. - 24.) / 4.;
        let cx = popup::MARGIN + 16. + 3. * (col_w + 8.) + col_w / 2.;
        let cy = row_top + 20.;
        click(&mut ctx, &mut target, &mut app, cx, cy);
        assert!(app.panel_actions.is_empty());
        assert_eq!(
            app.pending.map(|(action, _)| action),
            Some(QuickAction::Shutdown)
        );
        click(&mut ctx, &mut target, &mut app, cx, cy);
        assert_eq!(
            app.panel_actions,
            [PanelAction::Quick(QuickAction::Shutdown)]
        );
        assert!(app.pending.is_none());
    }

    #[test]
    fn clicking_shortcut_reports_its_index() {
        let mut target =
            Offscreen::new_transparent(PANEL_WINDOW_SIZE.0, PANEL_WINDOW_SIZE.1, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        let mut app = preview(sample_snapshot(true), false);
        ctx.frame(&mut target, &mut app);
        let cx = popup::MARGIN + 16. + 30.;
        let cy = popup::MARGIN
            + 16.
            + 20.
            + 10.
            + 1.
            + 10.
            + 16.
            + 10.
            + 40.
            + 10.
            + 16.
            + 10.
            + 40.
            + 10.
            + 16.
            + 10.
            + 19.;
        click(&mut ctx, &mut target, &mut app, cx, cy);
        assert_eq!(app.panel_actions, [PanelAction::Shortcut(0)]);
    }
}
