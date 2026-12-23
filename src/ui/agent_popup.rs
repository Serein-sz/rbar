//! 点击顶部栏 AI 徽章后弹出的运行状态列表。

use crate::integrations::agents::{SessionView, Snapshot, Source, Status};
use crate::ui::popup;
use cpui::{Color, Rect, Scrollbar, Ui};
use std::time::Duration;

const CARD_WIDTH: f32 = 380.;
const CARD_HEIGHT: f32 = 320.;
pub const WINDOW_SIZE: (f32, f32) = (
    CARD_WIDTH + popup::MARGIN * 2.,
    CARD_HEIGHT + popup::MARGIN * 2.,
);

const CARD: Color = Color::hex(0x111111);
const LINE: Color = Color::hex(0x292929);
const BORDER: Color = Color::hex(0x2e2e2e);
const TILE: Color = Color::hex(0x181818);
const WHITE: Color = Color::hex(0xfafafa);
const SUBTLE: Color = Color::hex(0xa1a1a1);
const MUTED: Color = Color::hex(0x5a5a5a);
const GREEN: Color = Color::hex(0x34d399);
const CYAN: Color = Color::hex(0x4cd9fa);
const AMBER: Color = Color::hex(0xfbbf24);
const RED: Color = Color::hex(0xf87171);

pub fn options(x: f32, y: f32) -> cpui::Options {
    popup::options("rbar AI 状态", WINDOW_SIZE, x, y)
}

pub fn render(ui: &mut Ui<'_>, snapshot: &Snapshot, now_ms: i64) -> bool {
    popup::keep_style(ui);
    ui.request_repaint_after(Duration::from_secs(1));
    let mut hovered = false;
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
                    header(ui, snapshot);
                    divider(ui);
                    summary(ui, snapshot);
                    session_list(ui, snapshot, now_ms);
                    divider(ui);
                    ui.row().w_fill().items_center().children(|ui| {
                        ui.text("点击 AI 徽章、点击外部或按 Esc 关闭")
                            .text_size(10.)
                            .line_height(14.)
                            .text_color(MUTED);
                    });
                });
            });
        hovered = card.hovered();
    });
    hovered
}

fn divider(ui: &mut Ui<'_>) {
    ui.row().w_fill().h(1).bg(LINE);
}

fn header(ui: &mut Ui<'_>, snapshot: &Snapshot) {
    ui.row().w_fill().items_center().gap(8).children(|ui| {
        ui.text("AI 运行状态")
            .text_size(15.)
            .line_height(20.)
            .font_semibold()
            .text_color(WHITE);
        if let Some(status) = snapshot.aggregate_status() {
            let color = status_color(status);
            ui.row().items_center().gap(5).children(|ui| {
                dot(ui, 7., color);
                ui.text(status.label())
                    .text_size(11.)
                    .line_height(16.)
                    .text_color(color);
            });
        }
        ui.spacer();
        ui.text(format!("{} 个会话", snapshot.sessions.len()))
            .text_size(11.)
            .line_height(16.)
            .text_color(SUBTLE);
    });
}

fn summary(ui: &mut Ui<'_>, snapshot: &Snapshot) {
    ui.row().w_fill().items_center().gap(12.).children(|ui| {
        for source in [Source::Claude, Source::Codex] {
            let count = snapshot.count_source(source);
            if count > 0 {
                ui.text(format!("{} {count}", source.label()))
                    .text_size(11.)
                    .line_height(16.)
                    .text_color(SUBTLE);
            }
        }
        ui.spacer();
        let mut states = Vec::new();
        for status in [
            Status::Waiting,
            Status::Error,
            Status::Working,
            Status::Idle,
        ] {
            let count = snapshot.count_status(status);
            if count > 0 {
                states.push(format!("{} {count}", status.label()));
            }
        }
        if !states.is_empty() {
            ui.text(states.join(" · "))
                .text_size(11.)
                .line_height(16.)
                .text_color(if let Some(status) = snapshot.aggregate_status() {
                    status_color(status)
                } else {
                    SUBTLE
                });
        }
    });
}

fn session_list(ui: &mut Ui<'_>, snapshot: &Snapshot, now_ms: i64) {
    ui.scroll()
        .w_fill()
        .h_fill()
        .gap(10.)
        .scrollbar(Scrollbar::Hover)
        .children(|ui| {
            if snapshot.sessions.is_empty() {
                ui.column()
                    .w_fill()
                    .h(120.)
                    .center()
                    .gap(4.)
                    .children(|ui| {
                        ui.text("暂无运行中的会话")
                            .text_size(12.)
                            .line_height(18.)
                            .text_color(SUBTLE);
                    });
                return;
            }
            for source in [Source::Claude, Source::Codex] {
                let sessions: Vec<&SessionView> = snapshot
                    .sessions
                    .iter()
                    .filter(|session| session.source == source)
                    .collect();
                if sessions.is_empty() {
                    continue;
                }
                session_group(ui, source, &sessions, now_ms);
            }
        });
}

fn session_group(ui: &mut Ui<'_>, source: Source, sessions: &[&SessionView], now_ms: i64) {
    ui.column().w_fill().gap(6.).children(|ui| {
        ui.row().w_fill().items_center().gap(6.).children(|ui| {
            ui.text(source.label())
                .text_size(11.)
                .line_height(16.)
                .font_semibold()
                .text_color(SUBTLE);
            ui.text(format!("{}", sessions.len()))
                .mono()
                .text_size(10.)
                .line_height(14.)
                .text_color(MUTED);
        });
        for session in sessions {
            session_row(ui, session, now_ms);
        }
    });
}

fn session_row(ui: &mut Ui<'_>, session: &SessionView, now_ms: i64) {
    let status_color = status_color(session.status);
    let project = if session.project.trim().is_empty() {
        "未知项目"
    } else {
        session.project.trim()
    };
    let model = if session.model.trim().is_empty() {
        "模型未知"
    } else {
        session.model.trim()
    };
    ui.column()
        .w_fill()
        .gap(4.)
        .p(10.)
        .rounded(8.)
        .bg(TILE)
        .children(|ui| {
            ui.row().w_fill().items_center().gap(6.).children(|ui| {
                dot(ui, 7., status_color);
                ui.text(session.status.label())
                    .text_size(11.)
                    .line_height(16.)
                    .font_semibold()
                    .text_color(status_color);
                ui.text(project)
                    .w_fill()
                    .truncate()
                    .text_size(12.)
                    .line_height(16.)
                    .font_semibold()
                    .text_color(WHITE);
                ui.text(elapsed_label(session.updated_at_ms, now_ms))
                    .mono()
                    .text_size(10.)
                    .line_height(14.)
                    .tabular_nums(true)
                    .text_color(MUTED);
            });
            ui.row().w_fill().items_center().gap(6.).children(|ui| {
                ui.text("模型")
                    .text_size(10.)
                    .line_height(14.)
                    .text_color(MUTED);
                ui.text(model)
                    .w_fill()
                    .truncate()
                    .text_size(10.)
                    .line_height(14.)
                    .text_color(SUBTLE);
            });
        });
}

fn status_color(status: Status) -> Color {
    match status {
        Status::Idle => GREEN,
        Status::Working => CYAN,
        Status::Waiting => AMBER,
        Status::Error => RED,
    }
}

fn dot(ui: &mut Ui<'_>, size: f32, color: Color) {
    ui.canvas(size, size).pointer_events_none().paint(|p| {
        p.rounded(Rect::new(0., 0., size, size), size / 2., color);
    });
}

fn elapsed_label(updated_at_ms: i64, now_ms: i64) -> String {
    let diff = now_ms.saturating_sub(updated_at_ms).max(0);
    if diff < 5_000 {
        "刚刚".to_owned()
    } else if diff < 60_000 {
        format!("{} 秒前", diff / 1_000)
    } else if diff < 3_600_000 {
        format!("{} 分钟前", diff / 60_000)
    } else if diff < 86_400_000 {
        format!("{} 小时前", diff / 3_600_000)
    } else {
        format!("{} 天前", diff / 86_400_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    struct Preview {
        snapshot: Snapshot,
        now_ms: i64,
    }

    impl App for Preview {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            render(ui, &self.snapshot, self.now_ms);
        }
    }

    fn session(source: Source, project: &str, model: &str, status: Status) -> SessionView {
        SessionView {
            source,
            project: project.into(),
            model: model.into(),
            status,
            updated_at_ms: 100_000,
        }
    }

    #[test]
    fn formats_relative_elapsed_time() {
        assert_eq!(elapsed_label(1_000, 1_000), "刚刚");
        assert_eq!(elapsed_label(1_000, 5_999), "刚刚");
        assert_eq!(elapsed_label(1_000, 12_000), "11 秒前");
        assert_eq!(elapsed_label(1_000, 181_000), "3 分钟前");
        assert_eq!(elapsed_label(1_000, 7_201_000), "2 小时前");
        assert_eq!(elapsed_label(1_000, 172_801_000), "2 天前");
        assert_eq!(elapsed_label(500_000, 1_000), "刚刚");
    }

    #[test]
    fn renders_session_list_with_transparent_margin() {
        let snapshot = Snapshot {
            sessions: vec![
                session(Source::Claude, "rbar", "claude-opus", Status::Waiting),
                session(Source::Codex, "demo", "gpt-5-codex", Status::Working),
            ],
            completion: 1,
        };
        let mut target =
            Offscreen::new_transparent(WINDOW_SIZE.0, WINDOW_SIZE.1, 1.).expect("offscreen target");
        let mut ctx = Context::new(popup::theme());
        let mut preview = Preview {
            snapshot,
            now_ms: 130_000,
        };
        ctx.frame(&mut target, &mut preview);
        let image = target.snapshot();
        assert_eq!(
            (image.width, image.height),
            (WINDOW_SIZE.0 as u32, WINDOW_SIZE.1 as u32)
        );
        assert_eq!(image.pixels[0] >> 24, 0);
        let middle = (image.height / 2 * image.width + image.width / 2) as usize;
        assert_eq!(image.pixels[middle] >> 24, 0xff);
        if let Ok(path) = std::env::var("RBAR_AGENT_PREVIEW") {
            let bytes: Vec<u8> = image
                .pixels
                .iter()
                .flat_map(|pixel| pixel.to_le_bytes())
                .collect();
            std::fs::write(path, bytes).expect("write preview");
        }
    }

    #[test]
    fn renders_empty_state_without_panicking() {
        let snapshot = Snapshot::default();
        let mut target =
            Offscreen::new_transparent(WINDOW_SIZE.0, WINDOW_SIZE.1, 1.).expect("offscreen target");
        let mut ctx = Context::new(popup::theme());
        let mut preview = Preview {
            snapshot,
            now_ms: 100_000,
        };
        ctx.frame(&mut target, &mut preview);
        let image = target.snapshot();
        assert_eq!(image.pixels[0] >> 24, 0);
    }
}
