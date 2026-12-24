//! 悬停顶栏 CPU / RAM 卡片时弹出的性能详情与趋势图。

use crate::ui::metrics::{HISTORY, MemoryStats, Metrics};
use crate::ui::popup;
use cpui::{
    Color, ColorStop, FillRule, Font, FontWeight, GradientShape, LineCap, LineJoin, Painter, Path,
    Rect, Sizing, StrokeStyle, Ui,
};
use std::collections::VecDeque;

const CPU_CARD_WIDTH: f32 = 640.;
const CPU_CARD_HEIGHT: f32 = 542.;
pub const CPU_WINDOW_SIZE: (f32, f32) = (
    CPU_CARD_WIDTH + popup::MARGIN * 2.,
    CPU_CARD_HEIGHT + popup::MARGIN * 2.,
);

const RAM_CARD_WIDTH: f32 = 520.;
const RAM_CARD_HEIGHT: f32 = 416.;
pub const RAM_WINDOW_SIZE: (f32, f32) = (
    RAM_CARD_WIDTH + popup::MARGIN * 2.,
    RAM_CARD_HEIGHT + popup::MARGIN * 2.,
);

const CPU_INNER_WIDTH: f32 = CPU_CARD_WIDTH - 32.;
const RAM_INNER_WIDTH: f32 = RAM_CARD_WIDTH - 32.;
const TILE_GAP: f32 = 8.;
const MAX_CORE_TILES: usize = 24;

const CARD: Color = Color::hex(0x111111);
const BORDER: Color = Color::hex(0x2e2e2e);
const TILE: Color = Color::hex(0x181818);
const TILE_BORDER: Color = Color::hex(0x202020);
const GRID: Color = Color::hex(0x242424);
const GRID_STRONG: Color = Color::hex(0x303030);
const TRACK: Color = Color::hex(0x202020);
const WHITE: Color = Color::hex(0xfafafa);
const LIGHT: Color = Color::hex(0xd4d4d4);
const SUBTLE: Color = Color::hex(0xa1a1a1);
const MUTED: Color = Color::hex(0x737373);
const CYAN: Color = Color::hex(0x4cd9fa);
const PURPLE: Color = Color::hex(0xab96ff);
const ICE: Color = Color::hex(0x9ecbff);

pub fn cpu_component() -> popup::Popup {
    popup::Popup::new("cpu-popup", "rbar CPU", CPU_WINDOW_SIZE)
}

pub fn ram_component() -> popup::Popup {
    popup::Popup::new("ram-popup", "rbar 内存", RAM_WINDOW_SIZE)
}

pub fn render_cpu(ui: &mut Ui<'_>, metrics: &Metrics) -> bool {
    popup::keep_style(ui);
    let mut hovered = false;
    ui.column().fill().p(popup::MARGIN).children(|ui| {
        let ((), card) = ui
            .column()
            .fill()
            .p(16.)
            .bg(CARD)
            .rounded(14.)
            .border(1., BORDER)
            .shadow_lg()
            .children_with_response(|ui| {
                ui.column().fill().gap(10.).children(|ui| {
                    cpu_header(ui, metrics);
                    cpu_summary(ui, metrics);
                    cpu_chart_section(ui, metrics);
                    cpu_cores_section(ui, metrics);
                });
            });
        hovered = card.hovered();
    });
    hovered
}

pub fn render_ram(ui: &mut Ui<'_>, metrics: &Metrics) -> bool {
    popup::keep_style(ui);
    let memory = *metrics.memory_stats();
    let mut hovered = false;
    ui.column().fill().p(popup::MARGIN).children(|ui| {
        let ((), card) = ui
            .column()
            .fill()
            .p(16.)
            .bg(CARD)
            .rounded(14.)
            .border(1., BORDER)
            .shadow_lg()
            .children_with_response(|ui| {
                ui.column().fill().gap(10.).children(|ui| {
                    ram_header(ui, &memory);
                    ram_chart_section(ui, metrics, &memory);
                    ui.column().w_fill().gap(6.).children(|ui| {
                        ram_legend(ui, &memory);
                        memory_bar(ui, &memory);
                    });
                    ram_tiles(ui, &memory);
                });
            });
        hovered = card.hovered();
    });
    hovered
}

fn cpu_header(ui: &mut Ui<'_>, metrics: &Metrics) {
    let info = metrics.info();
    let model = if info.name.trim().is_empty() {
        "未识别处理器型号"
    } else {
        info.name.trim()
    };
    ui.row()
        .w_fill()
        .h(38.)
        .items_center()
        .gap(8.)
        .children(|ui| {
            ui.column().w_fill().gap(2.).children(|ui| {
                ui.text("CPU")
                    .text_size(16.)
                    .line_height(20.)
                    .font_semibold()
                    .text_color(WHITE);
                ui.text(model)
                    .w_fill()
                    .truncate()
                    .text_size(11.)
                    .line_height(15.)
                    .text_color(SUBTLE);
            });
            ui.row()
                .h(20.)
                .px(8.)
                .gap(5.)
                .items_center()
                .rounded(10.)
                .bg(Color::hex(0x14242a))
                .border(1., Color::hex(0x203b44))
                .children(|ui| {
                    dot(ui, 6., CYAN);
                    ui.text("实时")
                        .text_size(10.)
                        .line_height(14.)
                        .font_semibold()
                        .text_color(CYAN);
                });
        });
}

fn cpu_summary(ui: &mut Ui<'_>, metrics: &Metrics) {
    let info = metrics.info();
    let tile_w = (CPU_INNER_WIDTH - TILE_GAP * 3.) / 4.;
    let history = metrics.cpu_history();
    let usages: Vec<f32> = history.iter().copied().collect();
    let peak_sub = if usages.is_empty() {
        "等待采样".to_owned()
    } else {
        let peak = usages.iter().copied().fold(0.0_f32, f32::max);
        format!("最高 {peak:.0}%")
    };
    let base_sub = if info.base_mhz > 0 {
        format!("基准 {}", format_speed(info.base_mhz))
    } else {
        String::new()
    };
    let cores_sub = if info.physical_cores > 0 {
        format!("{} 物理核心", info.physical_cores)
    } else {
        String::new()
    };
    let core_value = if info.logical_cores > 0 {
        format!("{} 线程", info.logical_cores)
    } else {
        "—".to_owned()
    };
    ui.row().w_fill().gap(TILE_GAP).children(|ui| {
        kpi_tile(
            ui,
            tile_w,
            "使用率",
            &peak_sub,
            &format_percent(metrics.cpu_latest()),
            CYAN,
        );
        kpi_tile(
            ui,
            tile_w,
            "速度",
            &base_sub,
            &format_speed(metrics.speed_mhz()),
            WHITE,
        );
        kpi_tile(ui, tile_w, "逻辑处理器", &cores_sub, &core_value, WHITE);
        kpi_tile(
            ui,
            tile_w,
            "运行时间",
            "系统运行",
            &format_uptime(metrics.uptime_secs()),
            WHITE,
        );
    });
}

fn kpi_tile(ui: &mut Ui<'_>, w: f32, label: &str, sub: &str, value: &str, value_color: Color) {
    tile_panel(ui, w, 58., |p| {
        let (pw, _) = p.size();
        let label_font = Font::ui(10.);
        p.text(label_font, (10., 8.), label, SUBTLE);
        if !sub.is_empty() {
            let sub_font = Font::ui(9.);
            let sw = p.measure(sub_font, sub);
            let lw = p.measure(label_font, label);
            let x = (pw - 10. - sw).max(10. + lw + 4.);
            p.text(sub_font, (x, 9.), sub, MUTED);
        }
        let font = fit_mono(
            p,
            value,
            (pw - 20.).max(20.),
            20.,
            14.,
            FontWeight::SEMIBOLD,
        );
        p.text(font, (10., 26.), value, value_color);
    });
}

fn cpu_chart_section(ui: &mut Ui<'_>, metrics: &Metrics) {
    let history = metrics.cpu_history();
    let summary = if history.is_empty() {
        "等待采样…".to_owned()
    } else {
        let sum: f32 = history.iter().sum();
        let avg = sum / history.len() as f32;
        let peak = history.iter().copied().fold(0.0_f32, f32::max);
        format!(
            "当前 {} · 平均 {avg:.0}% · 峰值 {peak:.0}%",
            format_percent(metrics.cpu_latest())
        )
    };
    ui.column().w_fill().gap(6.).children(|ui| {
        ui.row()
            .w_fill()
            .h(16.)
            .items_center()
            .gap(8.)
            .children(|ui| {
                ui.text("CPU 使用率")
                    .text_size(11.)
                    .line_height(16.)
                    .font_semibold()
                    .text_color(LIGHT);
                ui.spacer();
                ui.text(summary)
                    .mono()
                    .text_size(10.)
                    .line_height(14.)
                    .tabular_nums(true)
                    .text_color(SUBTLE);
            });
        chart_panel(ui, 126., |p| draw_cpu_chart(p, history));
    });
}

fn cpu_cores_section(ui: &mut Ui<'_>, metrics: &Metrics) {
    let total = metrics.logical_cores();
    let shown = total.min(MAX_CORE_TILES);
    let cols = if shown <= 4 {
        shown.max(1)
    } else if shown <= 6 {
        3
    } else if shown <= 12 {
        4
    } else {
        6
    };
    let rows = shown.div_ceil(cols);
    let cols_f = cols as f32;
    let tile_w = ((CPU_INNER_WIDTH - TILE_GAP * (cols_f - 1.)) / cols_f).max(24.);
    let tile_h = if rows <= 3 { 66. } else { 47.5 };
    let stats = *metrics.memory_stats();
    let mut summary = String::new();
    if shown < total {
        summary.push_str(&format!("显示 {shown}/{total} 线程 · "));
    }
    summary.push_str(&format!(
        "进程 {} · 线程 {} · 句柄 {}",
        format_count(stats.processes),
        format_count(stats.threads),
        format_count(stats.handles)
    ));
    ui.column().w_fill().gap(6.).children(|ui| {
        ui.row()
            .w_fill()
            .h(16.)
            .items_center()
            .gap(8.)
            .children(|ui| {
                ui.text("逻辑处理器")
                    .text_size(11.)
                    .line_height(16.)
                    .font_semibold()
                    .text_color(LIGHT);
                ui.spacer();
                ui.text(summary)
                    .mono()
                    .text_size(10.)
                    .line_height(14.)
                    .tabular_nums(true)
                    .text_color(SUBTLE);
            });
        ui.column().w_fill().gap(TILE_GAP).children(|ui| {
            for row in 0..rows {
                ui.row().w_fill().gap(TILE_GAP).children(|ui| {
                    for col in 0..cols {
                        let index = row * cols + col;
                        if index >= shown {
                            break;
                        }
                        core_tile(ui, tile_w, tile_h, index, metrics.core_history(index));
                    }
                });
            }
        });
    });
}

fn core_tile(ui: &mut Ui<'_>, w: f32, h: f32, index: usize, history: Option<&VecDeque<f32>>) {
    let empty = VecDeque::new();
    let history = history.unwrap_or(&empty);
    tile_panel(ui, w, h, |p| {
        let (pw, ph) = p.size();
        let top = if ph >= 60. { 8. } else { 5. };
        let label_font = Font::mono(10.);
        p.text(label_font, (10., top), format!("CPU {index}"), SUBTLE);
        let latest = history.back().copied();
        let percent = format_percent(latest);
        let percent_font = Font::mono(10.).weight(FontWeight::SEMIBOLD);
        let percent_w = p.measure(percent_font, &percent);
        p.text(
            percent_font,
            (pw - 10. - percent_w, top),
            &percent,
            if latest.is_some() { LIGHT } else { MUTED },
        );
        let plot_top = if ph >= 60. { 25. } else { 19. };
        let plot_bottom = (ph - 7.).max(plot_top + 4.);
        let plot = Rect::new(10., plot_top, (pw - 20.).max(4.), plot_bottom - plot_top);
        let mid_y = plot.y + plot.h * 0.5;
        p.line((plot.x, mid_y), (plot.right(), mid_y), 1., GRID);
        let Some(&(end_x, end_y)) = draw_series(p, plot, history, CYAN).last() else {
            return;
        };
        p.rounded(
            Rect::new(end_x - 4., end_y - 4., 8., 8.),
            4.,
            CYAN.alpha(0.22),
        );
        p.rounded(Rect::new(end_x - 2., end_y - 2., 4., 4.), 2., CYAN);
    });
}

fn ram_header(ui: &mut Ui<'_>, memory: &MemoryStats) {
    ui.column().w_fill().gap(3.).children(|ui| {
        ui.row()
            .w_fill()
            .h(22.)
            .items_center()
            .gap(8.)
            .children(|ui| {
                ui.text("内存")
                    .text_size(16.)
                    .line_height(20.)
                    .font_semibold()
                    .text_color(WHITE);
                ui.spacer();
                ui.text("总内存")
                    .text_size(10.)
                    .line_height(14.)
                    .text_color(SUBTLE);
                ui.text(format_bytes(memory.total_bytes))
                    .mono()
                    .text_size(18.)
                    .line_height(22.)
                    .font_semibold()
                    .tabular_nums(true)
                    .text_color(WHITE);
            });
        ui.text(format!(
            "已用 {} · {:.0}%   ·   可用 {}",
            format_bytes(memory.used_bytes),
            memory.usage_percent,
            format_bytes(memory.available_bytes)
        ))
        .w_fill()
        .truncate()
        .text_size(11.)
        .line_height(15.)
        .text_color(SUBTLE);
    });
}

fn ram_chart_section(ui: &mut Ui<'_>, metrics: &Metrics, memory: &MemoryStats) {
    let history = metrics.memory_history();
    let summary = if history.is_empty() {
        "等待采样…".to_owned()
    } else {
        let peak = history.iter().copied().fold(0.0_f32, f32::max);
        let peak_ratio = (peak / 100.).clamp(0., 1.) as f64;
        format!(
            "过去 60 秒 · 峰值 {}",
            format_bytes((memory.total_bytes as f64 * peak_ratio) as u64)
        )
    };
    ui.column().w_fill().gap(6.).children(|ui| {
        ui.row()
            .w_fill()
            .h(16.)
            .items_center()
            .gap(8.)
            .children(|ui| {
                ui.text("内存使用量")
                    .text_size(11.)
                    .line_height(16.)
                    .font_semibold()
                    .text_color(LIGHT);
                ui.spacer();
                ui.text(summary)
                    .mono()
                    .text_size(10.)
                    .line_height(14.)
                    .tabular_nums(true)
                    .text_color(SUBTLE);
            });
        chart_panel(ui, 126., |p| draw_ram_chart(p, history, memory));
    });
}

fn ram_legend(ui: &mut Ui<'_>, memory: &MemoryStats) {
    let available_percent = if memory.total_bytes > 0 {
        memory.available_bytes as f32 / memory.total_bytes as f32 * 100.
    } else {
        0.
    };
    ui.row()
        .w_fill()
        .h(14.)
        .items_center()
        .gap(6.)
        .children(|ui| {
            dot(ui, 7., PURPLE);
            ui.text(format!(
                "使用中 {} ({:.0}%)",
                format_bytes(memory.used_bytes),
                memory.usage_percent
            ))
            .text_size(10.)
            .line_height(14.)
            .text_color(SUBTLE);
            ui.spacer();
            dot(ui, 7., Color::hex(0x4b4b4b));
            ui.text(format!(
                "可用 {} ({available_percent:.0}%)",
                format_bytes(memory.available_bytes)
            ))
            .text_size(10.)
            .line_height(14.)
            .text_color(SUBTLE);
        });
}

fn memory_bar(ui: &mut Ui<'_>, memory: &MemoryStats) {
    ui.canvas(Sizing::FILL, 10.)
        .pointer_events_none()
        .paint(|p| {
            let (w, h) = p.size();
            if w <= 0. || h <= 0. {
                return;
            }
            let radius = h / 2.;
            p.rounded(Rect::new(0., 0., w, h), radius, TRACK);
            let ratio = if memory.total_bytes > 0 {
                (memory.used_bytes as f32 / memory.total_bytes as f32).clamp(0., 1.)
            } else {
                0.
            };
            if ratio > 0. {
                let used = (w * ratio).clamp(h.min(w), w);
                let stops = [
                    ColorStop::new(Color::hex(0x8b7cf6), 0.),
                    ColorStop::new(Color::hex(0xb9a7ff), 1.),
                ];
                p.fill_gradient(
                    Rect::new(0., 0., used, h),
                    radius,
                    GradientShape::Linear(90.),
                    &stops,
                );
            }
        });
}

fn ram_tiles(ui: &mut Ui<'_>, memory: &MemoryStats) {
    let tile_w = (RAM_INNER_WIDTH - TILE_GAP * 3.) / 4.;
    let available_percent = if memory.total_bytes > 0 {
        memory.available_bytes as f32 / memory.total_bytes as f32 * 100.
    } else {
        0.
    };
    let tiles: [(&str, String, String, Color); 8] = [
        (
            "使用中",
            format_bytes(memory.used_bytes),
            format!("{:.0}%", memory.usage_percent),
            PURPLE,
        ),
        (
            "可用",
            format_bytes(memory.available_bytes),
            format!("{available_percent:.0}%"),
            LIGHT,
        ),
        (
            "已提交",
            format_bytes(memory.commit_used_bytes),
            format!("限制 {}", format_bytes(memory.commit_limit_bytes)),
            WHITE,
        ),
        (
            "已缓存",
            format_bytes(memory.cache_bytes),
            "系统缓存".to_owned(),
            ICE,
        ),
        (
            "分页缓冲池",
            format_bytes(memory.paged_pool_bytes),
            "内核".to_owned(),
            WHITE,
        ),
        (
            "非分页缓冲池",
            format_bytes(memory.nonpaged_pool_bytes),
            "内核".to_owned(),
            WHITE,
        ),
        (
            "进程",
            format_count(memory.processes),
            format!("线程 {}", format_count(memory.threads)),
            WHITE,
        ),
        (
            "句柄",
            format_count(memory.handles),
            "系统句柄".to_owned(),
            WHITE,
        ),
    ];
    ui.column().w_fill().gap(TILE_GAP).children(|ui| {
        for row in tiles.chunks(4) {
            ui.row().w_fill().gap(TILE_GAP).children(|ui| {
                for (label, value, sub, color) in row {
                    ram_tile(ui, tile_w, label, value, sub, *color);
                }
            });
        }
    });
}

fn ram_tile(ui: &mut Ui<'_>, w: f32, label: &str, value: &str, sub: &str, value_color: Color) {
    tile_panel(ui, w, 64., |p| {
        let (pw, _) = p.size();
        let label_font = Font::ui(10.);
        p.text(label_font, (10., 7.), label, SUBTLE);
        let value_font = fit_mono(
            p,
            value,
            (pw - 20.).max(20.),
            18.,
            12.,
            FontWeight::SEMIBOLD,
        );
        p.text(value_font, (10., 23.), value, value_color);
        p.text(Font::ui(9.), (10., 47.), sub, MUTED);
    });
}

fn tile_panel(ui: &mut Ui<'_>, w: f32, h: f32, draw: impl FnOnce(&mut Painter<'_>)) {
    ui.column()
        .size(w, h)
        .rounded(8.)
        .bg(TILE)
        .border(1., TILE_BORDER)
        .overflow_hidden()
        .children(|ui| {
            ui.canvas(Sizing::FILL, Sizing::FILL)
                .pointer_events_none()
                .paint(draw);
        });
}

fn chart_panel(ui: &mut Ui<'_>, h: f32, draw: impl FnOnce(&mut Painter<'_>)) {
    ui.column()
        .w_fill()
        .h(h)
        .rounded(8.)
        .bg(TILE)
        .border(1., TILE_BORDER)
        .overflow_hidden()
        .children(|ui| {
            ui.canvas(Sizing::FILL, Sizing::FILL)
                .pointer_events_none()
                .paint(draw);
        });
}

fn dot(ui: &mut Ui<'_>, size: f32, color: Color) {
    ui.canvas(size, size).pointer_events_none().paint(|p| {
        let (w, h) = p.size();
        p.rounded(Rect::new(0., 0., w, h), w / 2., color);
    });
}

fn chart_plot(w: f32, h: f32) -> Rect {
    Rect::new(52., 12., (w - 52. - 12.).max(8.), (h - 12. - 24.).max(8.))
}

fn history_points(history: &VecDeque<f32>, x0: f32, x1: f32, y0: f32, y1: f32) -> Vec<(f32, f32)> {
    let len = history.len().min(HISTORY);
    if len == 0 {
        return Vec::new();
    }
    let start = HISTORY - len;
    let denom = (HISTORY - 1).max(1) as f32;
    history
        .iter()
        .skip(history.len().saturating_sub(len))
        .enumerate()
        .map(|(i, &value)| {
            let slot = (start + i) as f32;
            let x = x0 + slot / denom * (x1 - x0);
            let ratio = (value / 100.).clamp(0., 1.);
            let y = y1 - ratio * (y1 - y0);
            (x, y)
        })
        .collect()
}

fn draw_series(
    p: &mut Painter<'_>,
    plot: Rect,
    history: &VecDeque<f32>,
    color: Color,
) -> Vec<(f32, f32)> {
    let points = history_points(history, plot.x, plot.right(), plot.y, plot.bottom());
    if points.len() < 2 {
        return points;
    }
    let mut line = Path::new();
    line.move_to(points[0].0, points[0].1);
    for &(x, y) in &points[1..] {
        line.line_to(x, y);
    }
    let mut area = Path::new();
    area.move_to(points[0].0, plot.bottom());
    for &(x, y) in &points {
        area.line_to(x, y);
    }
    area.line_to(points[points.len() - 1].0, plot.bottom());
    area.close();
    let stops = [
        ColorStop::new(color.alpha(0.38), 0.),
        ColorStop::new(color.alpha(0.15), 0.55),
        ColorStop::new(color.alpha(0.01), 1.),
    ];
    p.fill_path_gradient(
        &area,
        FillRule::NonZero,
        GradientShape::Linear(180.),
        &stops,
        plot,
    );
    p.stroke_path(
        &line,
        StrokeStyle::new(4.5)
            .cap(LineCap::Round)
            .join(LineJoin::Round),
        color.alpha(0.14),
    );
    p.stroke_path(
        &line,
        StrokeStyle::new(1.8)
            .cap(LineCap::Round)
            .join(LineJoin::Round),
        color,
    );
    points
}

fn draw_grid(p: &mut Painter<'_>, plot: Rect, y_labels: &[String; 5]) {
    let label_font = Font::mono(9.);
    for (i, label) in y_labels.iter().enumerate() {
        let y = (plot.y + plot.h * i as f32 / 4.).round();
        let color = if i == 4 { GRID_STRONG } else { GRID };
        p.line((plot.x, y), (plot.right(), y), 1., color);
        let w = p.measure(label_font, label);
        p.text(label_font, (plot.x - 8. - w, y - 5.5), label, MUTED);
    }
    for i in 0..=4 {
        let x = plot.x + plot.w * i as f32 / 4.;
        p.line((x, plot.y), (x, plot.bottom()), 1., Color::hex(0x1f1f1f));
    }
    let time_font = Font::mono(9.);
    let y = plot.bottom() + 7.;
    p.text(time_font, (plot.x, y), "60 秒前", MUTED);
    let mid = "30 秒前";
    let mid_w = p.measure(time_font, mid);
    p.text(
        time_font,
        (plot.x + plot.w / 2. - mid_w / 2., y),
        mid,
        MUTED,
    );
    let now = "现在";
    let now_w = p.measure(time_font, now);
    p.text(time_font, (plot.right() - now_w, y), now, MUTED);
}

fn draw_empty(p: &mut Painter<'_>, plot: Rect) {
    let font = Font::ui(11.);
    let text = "正在采样…";
    let w = p.measure(font, text);
    p.text(
        font,
        (plot.x + (plot.w - w) / 2., plot.y + plot.h / 2. - 7.),
        text,
        MUTED,
    );
}

fn draw_endpoint(p: &mut Painter<'_>, plot: Rect, end: (f32, f32), color: Color) {
    if end.1 < plot.bottom() - 1. {
        let dashes = [3., 3.];
        let mut guide = Path::new();
        guide.move_to(end.0, end.1);
        guide.line_to(end.0, plot.bottom());
        p.stroke_path(
            &guide,
            StrokeStyle::new(1.).dash(&dashes, 0.),
            color.alpha(0.32),
        );
    }
    p.rounded(
        Rect::new(end.0 - 5., end.1 - 5., 10., 10.),
        5.5,
        color.alpha(0.22),
    );
    p.rounded(Rect::new(end.0 - 2.6, end.1 - 2.6, 5.2, 5.2), 2.6, color);
    p.rounded(
        Rect::new(end.0 - 1., end.1 - 1., 2., 2.),
        1.,
        Color::hex(0xffffff),
    );
}

fn draw_callout(p: &mut Painter<'_>, plot: Rect, end: (f32, f32), text: &str, color: Color) {
    let font = Font::mono(10.).weight(FontWeight::SEMIBOLD);
    let tw = p.measure(font, text);
    let w = (tw + 14.).ceil();
    let h = 20.;
    let max_x = (plot.right() - w - 2.).max(plot.x + 2.);
    let max_y = (plot.bottom() - h - 2.).max(plot.y + 2.);
    let x = (end.0 - w - 8.).clamp(plot.x + 2., max_x);
    let y = (end.1 - h - 9.).clamp(plot.y + 2., max_y);
    p.rounded(Rect::new(x, y, w, h), 6., color.alpha(0.42));
    p.rounded(
        Rect::new(x + 1., y + 1., w - 2., h - 2.),
        5.,
        Color::hex(0x10161a),
    );
    p.text(font, (x + 7., y + 4.), text, color);
}

fn draw_cpu_chart(p: &mut Painter<'_>, history: &VecDeque<f32>) {
    let (w, h) = p.size();
    if w < 80. || h < 50. {
        return;
    }
    let plot = chart_plot(w, h);
    let labels = [
        "100%".to_owned(),
        "75%".to_owned(),
        "50%".to_owned(),
        "25%".to_owned(),
        "0%".to_owned(),
    ];
    draw_grid(p, plot, &labels);
    let points = draw_series(p, plot, history, CYAN);
    let Some(&end) = points.last() else {
        draw_empty(p, plot);
        return;
    };
    draw_endpoint(p, plot, end, CYAN);
    if let Some(&value) = history.back() {
        draw_callout(p, plot, end, &format!("{value:.0}%"), CYAN);
    }
}

fn draw_ram_chart(p: &mut Painter<'_>, history: &VecDeque<f32>, memory: &MemoryStats) {
    let (w, h) = p.size();
    if w < 80. || h < 50. {
        return;
    }
    let plot = chart_plot(w, h);
    let gib = 1024. * 1024. * 1024.;
    let total = memory.total_bytes as f64 / gib;
    let labels = [
        format!("{total:.1} GB"),
        format!("{:.1}", total * 0.75),
        format!("{:.1}", total * 0.5),
        format!("{:.1}", total * 0.25),
        "0".to_owned(),
    ];
    draw_grid(p, plot, &labels);
    let points = draw_series(p, plot, history, PURPLE);
    let Some(&end) = points.last() else {
        draw_empty(p, plot);
        return;
    };
    draw_endpoint(p, plot, end, PURPLE);
    if let Some(&value) = history.back() {
        draw_callout(
            p,
            plot,
            end,
            &format!("{} · {value:.0}%", format_bytes(memory.used_bytes)),
            PURPLE,
        );
    }
}

fn fit_mono(
    p: &Painter<'_>,
    text: &str,
    max_width: f32,
    max: f32,
    min: f32,
    weight: FontWeight,
) -> Font {
    let mut size = max;
    loop {
        let font = Font::mono(size).weight(weight);
        if p.measure(font, text) <= max_width || size <= min {
            return font;
        }
        size -= 1.;
    }
}

fn format_percent(value: Option<f32>) -> String {
    value.map_or_else(|| "—".to_owned(), |v| format!("{:.0}%", v.clamp(0., 100.)))
}

fn format_speed(mhz: u32) -> String {
    if mhz == 0 {
        "—".to_owned()
    } else {
        format!("{:.2} GHz", mhz as f32 / 1000.)
    }
}

fn format_uptime(seconds: u64) -> String {
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;
    let secs = seconds % 60;
    if days > 0 {
        format!("{days}天 {hours:02}:{minutes:02}")
    } else {
        format!("{hours:02}:{minutes:02}:{secs:02}")
    }
}

fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.;
    const MIB: f64 = KIB * 1024.;
    const GIB: f64 = MIB * 1024.;
    let value = bytes as f64;
    if value >= GIB {
        return format!("{:.1} GB", value / GIB);
    }
    if value >= MIB {
        let mb = value / MIB;
        if mb >= 100. {
            return format!("{mb:.0} MB");
        }
        return format!("{mb:.1} MB");
    }
    if value >= KIB {
        return format!("{:.0} KB", value / KIB);
    }
    format!("{bytes} B")
}

fn format_count(value: u32) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    #[derive(Clone, Copy)]
    enum PreviewMode {
        Cpu,
        Ram,
    }

    struct Preview {
        mode: PreviewMode,
        metrics: Metrics,
    }

    impl App for Preview {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            match self.mode {
                PreviewMode::Cpu => {
                    render_cpu(ui, &self.metrics);
                }
                PreviewMode::Ram => {
                    render_ram(ui, &self.metrics);
                }
            }
        }
    }

    #[test]
    fn formats_memory_speeds_and_uptime() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1000), "1000 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_bytes(512 * 1024 * 1024), "512 MB");
        assert_eq!(format_bytes(34_250_000_000), "31.9 GB");
        assert_eq!(format_speed(0), "—");
        assert_eq!(format_speed(2904), "2.90 GHz");
        assert_eq!(format_speed(4118), "4.12 GHz");
        assert_eq!(format_uptime(42), "00:00:42");
        assert_eq!(format_uptime(3_661), "01:01:01");
        assert_eq!(
            format_uptime(2 * 86_400 + 3 * 3_600 + 15 * 60 + 59),
            "2天 03:15"
        );
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(2_481), "2,481");
        assert_eq!(format_count(123_456), "123,456");
        assert_eq!(format_percent(None), "—");
        assert_eq!(format_percent(Some(42.4)), "42%");
        assert_eq!(format_percent(Some(140.)), "100%");
    }

    fn render_preview(mode: PreviewMode, metrics: Metrics) -> (u32, u32, Vec<u32>) {
        let size = match mode {
            PreviewMode::Cpu => CPU_WINDOW_SIZE,
            PreviewMode::Ram => RAM_WINDOW_SIZE,
        };
        let mut target = Offscreen::new_transparent(size.0, size.1, 1.).expect("offscreen target");
        let mut ctx = Context::new(popup::theme());
        let mut preview = Preview { mode, metrics };
        ctx.frame(&mut target, &mut preview);
        ctx.frame(&mut target, &mut preview);
        let image = target.snapshot();
        if let Ok(dir) = std::env::var("RBAR_METRICS_PREVIEW") {
            let name = match mode {
                PreviewMode::Cpu => "cpu.rgba",
                PreviewMode::Ram => "ram.rgba",
            };
            let mut bytes = Vec::with_capacity(image.pixels.len() * 4);
            for pixel in image.pixels.iter().copied() {
                bytes.extend_from_slice(&[
                    (pixel >> 16) as u8,
                    (pixel >> 8) as u8,
                    pixel as u8,
                    (pixel >> 24) as u8,
                ]);
            }
            let path = std::path::Path::new(&dir).join(name);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(path, bytes);
        }
        (image.width, image.height, image.pixels.clone())
    }

    #[test]
    fn renders_cpu_popup_without_panicking() {
        let metrics = Metrics::preview();
        let (width, height, pixels) = render_preview(PreviewMode::Cpu, metrics);
        assert_eq!(
            (width, height),
            (CPU_WINDOW_SIZE.0 as u32, CPU_WINDOW_SIZE.1 as u32)
        );
        assert_eq!(pixels[0] >> 24, 0);
        let middle = (height / 2 * width + width / 2) as usize;
        assert_eq!(pixels[middle] >> 24, 0xff);
    }

    #[test]
    fn renders_ram_popup_without_panicking() {
        let metrics = Metrics::preview();
        let (width, height, pixels) = render_preview(PreviewMode::Ram, metrics);
        assert_eq!(
            (width, height),
            (RAM_WINDOW_SIZE.0 as u32, RAM_WINDOW_SIZE.1 as u32)
        );
        assert_eq!(pixels[0] >> 24, 0);
        let middle = (height / 2 * width + width / 2) as usize;
        assert_eq!(pixels[middle] >> 24, 0xff);
    }

    #[test]
    fn renders_empty_metrics_without_panicking() {
        for mode in [PreviewMode::Cpu, PreviewMode::Ram] {
            let (_, _, pixels) = render_preview(mode, Metrics::default());
            assert_eq!(pixels[0] >> 24, 0);
        }
    }

    #[test]
    fn history_points_align_newest_sample_to_the_right_edge() {
        let mut history = VecDeque::new();
        for value in 0..HISTORY {
            history.push_back(value as f32);
        }
        let points = history_points(&history, 0., 119., 0., 100.);
        assert_eq!(points.len(), HISTORY);
        assert_eq!(points[0].0, 0.);
        assert_eq!(points[HISTORY - 1].0, 119.);
        assert!((points[0].1 - 100.).abs() < 0.01);
        assert!(points[HISTORY - 1].1 < 1.);

        let short = VecDeque::from([50.]);
        let points = history_points(&short, 0., 119., 0., 100.);
        assert_eq!(points, vec![(119., 50.)]);
    }
}
