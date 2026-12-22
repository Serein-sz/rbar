//! 悬停 Magpie 状态点时弹出的用量、配额与活跃请求卡片。

use crate::integrations::magpie::{self, QuotaCard, QuotaLevel, QuotaWindow, Snapshot};
use crate::ui::popup;
use cpui::{Color, IconName, Rect, Scrollbar, Sizing, Ui};
use std::time::Duration;

const CARD_WIDTH: f32 = 404.;
const CARD_HEIGHT: f32 = 464.;
pub const WINDOW_SIZE: (f32, f32) = (
    CARD_WIDTH + popup::MARGIN * 2.,
    CARD_HEIGHT + popup::MARGIN * 2.,
);

const CARD: Color = Color::hex(0x111111);
const LINE: Color = Color::hex(0x292929);
const BORDER: Color = Color::hex(0x2e2e2e);
const TILE: Color = Color::hex(0x181818);
const TRACK: Color = Color::hex(0x2a2a2a);
const WHITE: Color = Color::hex(0xfafafa);
const LIGHT: Color = Color::hex(0xd4d4d4);
const SUBTLE: Color = Color::hex(0xa1a1a1);
const MUTED: Color = Color::hex(0x5a5a5a);
const OFFLINE: Color = Color::hex(0x666666);
const GREEN: Color = Color::hex(0x34d399);
const CYAN: Color = Color::hex(0x4cd9fa);
const AMBER: Color = Color::hex(0xfbbf24);
const RED: Color = Color::hex(0xf87171);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    OpenPanel,
    OpenApp,
    Refresh,
}

#[derive(Default)]
pub struct Rendered {
    pub hovered: bool,
    pub action: Option<Action>,
}

pub fn options(x: f32, y: f32) -> cpui::Options {
    popup::options("rbar Magpie", WINDOW_SIZE, x, y)
}

pub fn render(ui: &mut Ui<'_>, snapshot: &Snapshot) -> Rendered {
    popup::keep_style(ui);
    ui.request_repaint_after(if snapshot.refreshing {
        Duration::from_millis(150)
    } else {
        Duration::from_secs(1)
    });
    let now = magpie::unix_now();
    let mut rendered = Rendered::default();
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
                    header(ui, snapshot, now);
                    divider(ui);
                    today_section(ui, snapshot);
                    active_section(ui, snapshot);
                    quota_header(ui, snapshot, now);
                    quota_list(ui, snapshot, now);
                    footer(ui, snapshot, &mut rendered.action);
                });
            });
        rendered.hovered = card.hovered();
    });
    rendered
}

fn divider(ui: &mut Ui<'_>) {
    ui.row().w_fill().h(1).bg(LINE);
}

fn header(ui: &mut Ui<'_>, snapshot: &Snapshot, now: i64) {
    let (dot_color, status) = if snapshot.online {
        let color = snapshot
            .worst_quota(now)
            .map_or(GREEN, |(_, level)| level_color(level));
        (color, "运行中")
    } else {
        (OFFLINE, "未连接")
    };
    ui.row().w_fill().items_center().gap(8).children(|ui| {
        ui.text("Magpie")
            .text_size(15)
            .line_height(20)
            .font_semibold()
            .text_color(WHITE);
        ui.row().items_center().gap(5).children(|ui| {
            dot(ui, 7., dot_color);
            ui.text(status)
                .text_size(11)
                .line_height(16)
                .text_color(if snapshot.online { SUBTLE } else { MUTED });
        });
        ui.spacer();
        if !snapshot.version.is_empty() {
            ui.text(format!("v{}", snapshot.version.trim_start_matches('v')))
                .mono()
                .text_size(10)
                .line_height(14)
                .text_color(MUTED);
        } else if !snapshot.role.is_empty() {
            ui.text(&snapshot.role)
                .text_size(10)
                .line_height(14)
                .text_color(MUTED);
        }
    });
}

fn today_section(ui: &mut Ui<'_>, snapshot: &Snapshot) {
    let has = snapshot.today.is_some();
    let today = snapshot.today.clone().unwrap_or_default();
    ui.column().w_fill().gap(6).children(|ui| {
        section_title(ui, "今日用量");
        ui.row().w_fill().gap(6).children(|ui| {
            stat_tile(
                ui,
                "调用",
                if has {
                    format_count(today.calls)
                } else {
                    "—".into()
                },
                WHITE,
            );
            stat_tile(
                ui,
                "费用",
                if has {
                    format_cost(today.cost)
                } else {
                    "—".into()
                },
                WHITE,
            );
            let error_color = if has && today.errors > 0 {
                AMBER
            } else {
                WHITE
            };
            stat_tile(
                ui,
                "错误",
                if has {
                    format_count(today.errors)
                } else {
                    "—".into()
                },
                error_color,
            );
        });
        let tokens = if has {
            format!(
                "输入 {} · 输出 {} · 缓存 {}",
                format_tokens(today.input),
                format_tokens(today.output),
                format_tokens(today.cache_read)
            )
        } else {
            "输入 — · 输出 — · 缓存 —".to_owned()
        };
        ui.text(tokens)
            .text_size(10)
            .line_height(14)
            .text_color(SUBTLE);
    });
}

fn section_title(ui: &mut Ui<'_>, title: &str) {
    ui.text(title)
        .text_size(11)
        .line_height(16)
        .font_semibold()
        .text_color(SUBTLE);
}

fn stat_tile(ui: &mut Ui<'_>, label: &str, value: String, value_color: Color) {
    ui.column()
        .w(120.)
        .h(54.)
        .px(10.)
        .justify_center()
        .gap(2.)
        .rounded(8.)
        .bg(TILE)
        .children(|ui| {
            ui.text(label)
                .text_size(10.)
                .line_height(13.)
                .text_color(SUBTLE);
            ui.text(value)
                .mono()
                .text_size(15.)
                .line_height(20.)
                .text_color(value_color);
        });
}

fn active_section(ui: &mut Ui<'_>, snapshot: &Snapshot) {
    let active = snapshot.active.clone().unwrap_or_default();
    let has_active = snapshot.active.is_some();
    ui.column().w_fill().gap(4).children(|ui| {
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.row().items_center().gap(6).children(|ui| {
                    section_title(ui, "活跃请求");
                    live_indicator(ui, snapshot);
                });
                let counts = if has_active {
                    format!(
                        "{} 请求 · {} 工具 · {} 等待",
                        active.requests, active.tools, active.waiting
                    )
                } else {
                    "—".to_owned()
                };
                ui.text(counts)
                    .text_size(10)
                    .line_height(14)
                    .text_color(if has_active { LIGHT } else { MUTED });
            });
        ui.text(latest_text(snapshot))
            .w_fill()
            .truncate()
            .text_size(11)
            .line_height(16)
            .text_color(SUBTLE);
    });
}

fn live_indicator(ui: &mut Ui<'_>, snapshot: &Snapshot) {
    let (color, label) = if snapshot.stream_connected {
        (CYAN, "实时")
    } else if snapshot.online {
        (MUTED, "连接中")
    } else {
        (MUTED, "离线")
    };
    ui.row().items_center().gap(4).children(|ui| {
        dot(ui, 5., color);
        ui.text(label)
            .text_size(9)
            .line_height(12)
            .text_color(color);
    });
}

fn latest_text(snapshot: &Snapshot) -> String {
    let Some(latest) = &snapshot.latest else {
        return "最近  暂无请求".to_owned();
    };
    let agent = if latest.agent.is_empty() {
        "—"
    } else {
        latest.agent.as_str()
    };
    let model = if !latest.model.is_empty() {
        latest.model.as_str()
    } else if !latest.provider.is_empty() {
        latest.provider.as_str()
    } else {
        "—"
    };
    let mut line = format!("最近  {agent} · {model}");
    if let Some(status) = latest.status {
        line.push_str(&format!(" · {status}"));
    }
    if let Some(ms) = latest.ms {
        if ms < 1000 {
            line.push_str(&format!(" · {ms}ms"));
        } else {
            line.push_str(&format!(" · {:.1}s", ms as f64 / 1000.));
        }
    }
    line
}

fn quota_header(ui: &mut Ui<'_>, snapshot: &Snapshot, now: i64) {
    ui.row().w_fill().items_center().gap(6).children(|ui| {
        section_title(ui, "配额");
        let worst = snapshot.worst_quota(now);
        if let Some((_, level)) = worst
            && level != QuotaLevel::Normal
        {
            let label = if level == QuotaLevel::Critical {
                "配额不足"
            } else {
                "配额偏低"
            };
            ui.text(label)
                .text_size(10)
                .line_height(14)
                .font_semibold()
                .text_color(level_color(level));
        }
        ui.spacer();
        if let Some((lowest, level)) = worst {
            ui.text(format!("最低剩余 {:.0}%", lowest))
                .mono()
                .text_size(10)
                .line_height(14)
                .text_color(if level == QuotaLevel::Normal {
                    SUBTLE
                } else {
                    level_color(level)
                });
        }
    });
}

fn quota_list(ui: &mut Ui<'_>, snapshot: &Snapshot, now: i64) {
    ui.scroll()
        .w_fill()
        .h_fill()
        .gap(8)
        .scrollbar(Scrollbar::Hover)
        .children(|ui| {
            if !snapshot.online && !snapshot.cards.is_empty() {
                ui.text("网关未连接，显示最近缓存")
                    .text_size(10.)
                    .line_height(14.)
                    .text_color(MUTED);
            }
            if snapshot.cards.is_empty() {
                ui.column()
                    .w_fill()
                    .h(110.)
                    .center()
                    .gap(4.)
                    .children(|ui| {
                        ui.text(if snapshot.online {
                            "暂无配额数据"
                        } else {
                            "Magpie 未运行"
                        })
                        .text_size(12.)
                        .line_height(18.)
                        .text_color(SUBTLE);
                        if !snapshot.online && !snapshot.url.is_empty() {
                            ui.text(&snapshot.url)
                                .mono()
                                .text_size(10.)
                                .line_height(14.)
                                .text_color(MUTED);
                        }
                    });
                return;
            }
            for card in &snapshot.cards {
                quota_card(ui, card, now);
            }
        });
}

fn quota_card(ui: &mut Ui<'_>, card: &QuotaCard, now: i64) {
    ui.column()
        .w_fill()
        .gap(8.)
        .p(10.)
        .rounded(8.)
        .bg(TILE)
        .children(|ui| {
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                ui.text(card.title())
                    .text_size(12.)
                    .line_height(16.)
                    .font_semibold()
                    .text_color(WHITE);
                let tag = card
                    .plan
                    .as_deref()
                    .filter(|plan| !plan.is_empty())
                    .or_else(|| {
                        Some(card.kind.as_str())
                            .filter(|kind| !kind.is_empty())
                            .map(kind_label)
                    });
                if let Some(tag) = tag {
                    ui.text(tag)
                        .text_size(10.)
                        .line_height(14.)
                        .text_color(MUTED);
                }
                ui.spacer();
                if let Some(balance) = &card.balance {
                    ui.text(balance)
                        .mono()
                        .text_size(11.)
                        .line_height(16.)
                        .text_color(WHITE);
                } else if card.resets > 0 {
                    ui.text(format!("{} 次重置", card.resets))
                        .text_size(10.)
                        .line_height(14.)
                        .text_color(SUBTLE);
                }
            });
            for window in &card.windows {
                quota_window(ui, window, now);
            }
        });
}

fn quota_window(ui: &mut Ui<'_>, window: &QuotaWindow, now: i64) {
    let remaining = window.remaining_at(now);
    let level = window.level_at(now);
    ui.column().w_fill().gap(4.).children(|ui| {
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.text(window_label(&window.name))
                    .text_size(10.)
                    .line_height(14.)
                    .text_color(SUBTLE);
                ui.row().items_center().gap(8.).children(|ui| {
                    if let Some(reset) = window.reset_text(now) {
                        ui.text(reset)
                            .mono()
                            .text_size(10.)
                            .line_height(14.)
                            .tabular_nums(true)
                            .text_color(MUTED);
                    }
                    ui.text(format!("剩余 {remaining:.0}%"))
                        .mono()
                        .text_size(11.)
                        .line_height(14.)
                        .font_semibold()
                        .text_color(if level == QuotaLevel::Normal {
                            LIGHT
                        } else {
                            level_color(level)
                        });
                });
            });
        ui.canvas(Sizing::FILL, 4.)
            .pointer_events_none()
            .paint(|p| {
                let (w, h) = p.size();
                if w <= 0. || h <= 0. {
                    return;
                }
                p.rounded(Rect::new(0., 0., w, h), 2., TRACK);
                let fill = w * (remaining / 100.).clamp(0., 1.);
                if fill > 0. {
                    p.rounded(Rect::new(0., 0., fill, h), 2., level_color(level));
                }
            });
    });
}

fn footer(ui: &mut Ui<'_>, snapshot: &Snapshot, action: &mut Option<Action>) {
    ui.row().w_fill().items_center().gap(6.).children(|ui| {
        if ui
            .button("打开面板")
            .small()
            .ghost()
            .icon(IconName::PanelRight)
            .clicked()
        {
            *action = Some(Action::OpenPanel);
        }
        if ui
            .button("主窗口")
            .small()
            .ghost()
            .icon(IconName::Monitor)
            .clicked()
        {
            *action = Some(Action::OpenApp);
        }
        ui.spacer();
        if ui
            .button("刷新配额")
            .small()
            .ghost()
            .icon(IconName::Refresh)
            .loading(snapshot.refreshing)
            .clicked()
        {
            *action = Some(Action::Refresh);
        }
        let copy = ui
            .button("复制网关地址")
            .small()
            .ghost()
            .icon(IconName::Copy)
            .icon_only();
        if copy.tooltip("复制网关地址").clicked() {
            ui.copy_text(&snapshot.url);
        }
    });
}

fn dot(ui: &mut Ui<'_>, size: f32, color: Color) {
    ui.canvas(size, size).pointer_events_none().paint(|p| {
        p.rounded(Rect::new(0., 0., size, size), size / 2., color);
    });
}

fn level_color(level: QuotaLevel) -> Color {
    match level {
        QuotaLevel::Normal => GREEN,
        QuotaLevel::Warning => AMBER,
        QuotaLevel::Critical => RED,
    }
}

fn format_count(value: u64) -> String {
    if value >= 1_000_000 {
        format_tokens(value)
    } else {
        value.to_string()
    }
}

fn kind_label(kind: &str) -> &str {
    match kind {
        "subscription" => "订阅",
        "plan" => "套餐",
        "balance" => "余额",
        "api" => "API",
        other => other,
    }
}

fn format_tokens(value: u64) -> String {
    const UNITS: [(f64, &str); 3] = [(1_000_000_000., "B"), (1_000_000., "M"), (1_000., "K")];
    for (scale, suffix) in UNITS {
        if value as f64 >= scale * 0.9995 {
            let scaled = value as f64 / scale;
            let text = if scaled >= 10. {
                format!("{scaled:.0}")
            } else {
                format!("{scaled:.1}")
            };
            let text = text.trim_end_matches(".0");
            return format!("{text}{suffix}");
        }
    }
    value.to_string()
}

fn format_cost(cost: f64) -> String {
    if !cost.is_finite() || cost <= 0. {
        return "$0.00".to_owned();
    }
    if cost < 0.01 {
        format!("${cost:.4}")
    } else if cost < 100. {
        format!("${cost:.2}")
    } else {
        format!("${cost:.0}")
    }
}

fn window_label(name: &str) -> String {
    match name.trim() {
        "5 hours" => "5 小时".to_owned(),
        "5 hour" => "5 小时".to_owned(),
        "7 days" => "7 天".to_owned(),
        "7 day" => "7 天".to_owned(),
        "1 day" => "1 天".to_owned(),
        "24 hours" => "24 小时".to_owned(),
        "Week" | "Weekly" | "week" => "每周".to_owned(),
        "Month" | "Monthly" | "month" => "每月".to_owned(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrations::magpie::{QuotaCard, QuotaWindow, Today};
    use cpui::{App, Context, Offscreen};

    struct Preview {
        snapshot: Snapshot,
        rendered: Rendered,
    }

    impl App for Preview {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.rendered = render(ui, &self.snapshot);
        }
    }

    fn sample_snapshot() -> Snapshot {
        Snapshot {
            online: true,
            url: "http://127.0.0.1:3425".into(),
            addr: "127.0.0.1:3425".into(),
            version: "0.1.6651".into(),
            role: "tray".into(),
            today: Some(Today {
                calls: 128,
                errors: 2,
                cost: 1.238,
                input: 1_200_000,
                output: 34_500,
                cache_read: 900_000,
            }),
            cards: vec![
                QuotaCard {
                    provider: "codex".into(),
                    name: "ChatGPT".into(),
                    kind: "subscription".into(),
                    plan: Some("plus".into()),
                    windows: vec![
                        QuotaWindow {
                            name: "5 hours".into(),
                            used: 92.,
                            remaining: 8.,
                            reset_at: Some(magpie::unix_now() + 16 * 60),
                        },
                        QuotaWindow {
                            name: "7 days".into(),
                            used: 19.,
                            remaining: 81.,
                            reset_at: Some(magpie::unix_now() + 90_000),
                        },
                    ],
                    resets: 1,
                    ..QuotaCard::default()
                },
                QuotaCard {
                    provider: "deepseek".into(),
                    name: "DeepSeek".into(),
                    kind: "balance".into(),
                    balance: Some("¥33.97".into()),
                    ..QuotaCard::default()
                },
            ],
            active: Some(magpie::Active {
                requests: 1,
                tools: 0,
                waiting: 0,
            }),
            latest: Some(magpie::LatestRequest {
                agent: "Claude Code".into(),
                model: "deepseek-v4.1-flash".into(),
                provider: "opencode-go".into(),
                status: Some(200),
                ms: Some(1880),
                cost: Some(0.0004),
            }),
            activity: 3,
            stream_connected: true,
            refreshing: false,
        }
    }

    #[test]
    fn formats_counts_costs_and_window_names() {
        assert_eq!(format_tokens(999), "999");
        assert_eq!(format_tokens(1_500), "1.5K");
        assert_eq!(format_tokens(12_000), "12K");
        assert_eq!(format_tokens(999_600), "1M");
        assert_eq!(format_tokens(1_200_000), "1.2M");
        assert_eq!(format_tokens(3_000_000_000), "3B");
        assert_eq!(kind_label("subscription"), "订阅");
        assert_eq!(kind_label("balance"), "余额");
        assert_eq!(kind_label("other"), "other");
        assert_eq!(format_cost(0.), "$0.00");
        assert_eq!(format_cost(0.0042), "$0.0042");
        assert_eq!(format_cost(1.238), "$1.24");
        assert_eq!(format_cost(123.4), "$123");
        assert_eq!(window_label("5 hours"), "5 小时");
        assert_eq!(window_label("7 days"), "7 天");
        assert_eq!(window_label("custom"), "custom");
    }

    #[test]
    fn renders_popup_card_with_transparent_margin() {
        let snapshot = sample_snapshot();
        let mut target =
            Offscreen::new_transparent(WINDOW_SIZE.0, WINDOW_SIZE.1, 1.).expect("offscreen target");
        let mut ctx = Context::new(popup::theme());
        let mut preview = Preview {
            snapshot,
            rendered: Rendered::default(),
        };
        ctx.frame(&mut target, &mut preview);
        let snapshot = target.snapshot();
        assert_eq!(
            (snapshot.width, snapshot.height),
            (WINDOW_SIZE.0 as u32, WINDOW_SIZE.1 as u32)
        );
        assert_eq!(snapshot.pixels[0] >> 24, 0);
        let middle = (snapshot.height / 2 * snapshot.width + snapshot.width / 2) as usize;
        assert_eq!(snapshot.pixels[middle] >> 24, 0xff);
        if let Ok(path) = std::env::var("RBAR_MAGPIE_PREVIEW") {
            let bytes: Vec<u8> = snapshot
                .pixels
                .iter()
                .flat_map(|pixel| pixel.to_le_bytes())
                .collect();
            std::fs::write(path, bytes).expect("write preview");
        }
    }

    #[test]
    fn renders_offline_and_empty_state() {
        let snapshot = Snapshot {
            url: "http://127.0.0.1:3425".into(),
            ..Snapshot::default()
        };
        let mut target =
            Offscreen::new_transparent(WINDOW_SIZE.0, WINDOW_SIZE.1, 1.).expect("offscreen target");
        let mut ctx = Context::new(popup::theme());
        let mut preview = Preview {
            snapshot,
            rendered: Rendered::default(),
        };
        ctx.frame(&mut target, &mut preview);
        assert!(!preview.rendered.hovered);
        let snapshot = target.snapshot();
        assert_eq!(snapshot.pixels[0] >> 24, 0);
    }
}
