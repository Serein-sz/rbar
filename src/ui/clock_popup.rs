//! 悬停时钟时弹出的月历与指针式时钟弹窗。

use crate::integrations::holidays::{Days, Kind};
use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{
    Color, Date, IconName, LineCap, Options, Painter, Path, Rect, StrokeStyle, Theme, Ui, Window,
};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, POINT, RECT, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect, IsWindowVisible};

const MARGIN: f32 = 12.;
const CARD_WIDTH: f32 = 432.;
const CARD_HEIGHT: f32 = 304.;
pub const WINDOW_SIZE: (f32, f32) = (CARD_WIDTH + MARGIN * 2., CARD_HEIGHT + MARGIN * 2.);

const CARD: Color = Color::hex(0x111111);
const LINE: Color = Color::hex(0x292929);
const BORDER: Color = Color::hex(0x2e2e2e);
const BLACK: Color = Color::hex(0x000000);
const WHITE: Color = Color::hex(0xfafafa);
const SUBTLE: Color = Color::hex(0xa1a1a1);
const MUTED: Color = Color::hex(0x5a5a5a);
const DAY: Color = Color::hex(0xe4e4e4);
const OUTSIDE: Color = Color::hex(0x555555);
const OFF: Color = Color::hex(0xf87171);
const WORK: Color = Color::hex(0xfbbf24);
const OFF_ON_WHITE: Color = Color::hex(0xb91c1c);
const WORK_ON_WHITE: Color = Color::hex(0x92400e);
const FACE: Color = Color::hex(0x161616);
const RIM: Color = Color::hex(0x383838);

const CLOCK_SIZE: f32 = 132.;
const CELL_WIDTH: f32 = 32.;
const CELL_HEIGHT: f32 = 34.;

pub fn theme() -> Theme {
    let mut theme = Theme::dark().with_accent(WHITE).with_font_size(13.0);
    theme.shadow = Color::hex(0x000000).alpha(0.55);
    theme
}

pub fn options(x: f32, y: f32) -> Options {
    Options::new("rbar 日历")
        .position(x, y)
        .size(WINDOW_SIZE.0, WINDOW_SIZE.1)
        .decorations(false)
        .resizable(false)
        .focused(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .transparent(true)
        .visible(false)
        .parent(Window::MAIN)
}

/// DIP band above the popup that keeps it open while the pointer crosses from the clock's hover
/// area (which is shorter than the bar) into the popup below.
const BRIDGE_DIP: f32 = 8.;

/// Whether the mouse pointer is inside the popup window or the narrow transition band directly
/// above it, so moving from the clock into the popup never crosses a dead zone.
pub fn pointer_over(hwnd: isize) -> bool {
    unsafe {
        let mut point = POINT::default();
        let mut rect = RECT::default();
        if GetCursorPos(&mut point).is_err()
            || GetWindowRect(HWND(hwnd as *mut _), &mut rect).is_err()
        {
            return false;
        }
        over_region(point, rect)
    }
}

fn over_region(point: POINT, rect: RECT) -> bool {
    let scale = (rect.right - rect.left) as f32 / WINDOW_SIZE.0;
    let bridge = (BRIDGE_DIP * scale).round() as i32;
    point.x >= rect.left
        && point.x < rect.right
        && point.y >= rect.top - bridge
        && point.y < rect.bottom
}

fn first_of_month(date: Date) -> Date {
    Date::new(date.year(), date.month(), 1).unwrap_or(date)
}

pub fn render(ui: &mut Ui<'_>, holidays: &Days, month: &mut Option<Date>) -> bool {
    let now = unsafe { GetLocalTime() };
    ui.request_repaint_after(Duration::from_millis(1000 - u64::from(now.wMilliseconds)));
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
    let today =
        Date::new(now.wYear.into(), now.wMonth as u8, now.wDay as u8).unwrap_or_else(Date::today);
    let visible_month = *month.get_or_insert_with(|| first_of_month(today));

    let mut hovered = false;
    ui.column().fill().p(MARGIN).children(|ui| {
        let ((), card) = ui
            .column()
            .fill()
            .p(16)
            .bg(CARD)
            .rounded(14)
            .border(1, BORDER)
            .shadow_lg()
            .children_with_response(|ui| {
                ui.row()
                    .fill()
                    .gap(18)
                    .items_center()
                    .justify_center()
                    .children(|ui| {
                        calendar(ui, today, visible_month, holidays, month);
                        ui.row().w(1).h_fill().bg(LINE);
                        clock_face(ui, &now);
                    });
            });
        hovered = card.hovered();
    });
    hovered
}

fn calendar(
    ui: &mut Ui<'_>,
    today: Date,
    month: Date,
    holidays: &Days,
    selected: &mut Option<Date>,
) {
    let first = first_of_month(month);
    let start = first.add_days(-i64::from(first.weekday()));
    ui.column().w(224.).gap(3).children(|ui| {
        ui.row().w_fill().items_center().children(|ui| {
            let previous = ui
                .button("上个月")
                .icon(IconName::ChevronLeft)
                .icon_only()
                .ghost()
                .small();
            if previous.tooltip("上个月").clicked() {
                *selected = Some(first.add_months(-1));
            }
            ui.row().fill().center().children(|ui| {
                ui.text(format_args!("{}年{}月", first.year(), first.month()))
                    .text_size(14)
                    .line_height(20)
                    .font_semibold()
                    .text_color(WHITE);
            });
            let next = ui
                .button("下个月")
                .icon(IconName::ChevronRight)
                .icon_only()
                .ghost()
                .small();
            if next.tooltip("下个月").clicked() {
                *selected = Some(first.add_months(1));
            }
        });
        ui.row().h(20).gap(0).children(|ui| {
            for weekday in ["一", "二", "三", "四", "五", "六", "日"] {
                ui.row().size(CELL_WIDTH, 20).center().children(|ui| {
                    ui.text(weekday)
                        .text_size(11)
                        .line_height(16)
                        .text_color(SUBTLE);
                });
            }
        });
        for week in 0..6 {
            ui.row().h(CELL_HEIGHT).gap(0).children(|ui| {
                for slot in 0..7 {
                    let date = start.add_days(i64::from(week * 7 + slot));
                    day_cell(ui, date, today, date.month() != first.month(), holidays);
                }
            });
        }
    });
}

fn day_cell(ui: &mut Ui<'_>, date: Date, today: Date, outside: bool, holidays: &Days) {
    let kind = holidays.get(&date_key(date)).copied();
    let is_today = date == today;
    let (label, label_color) = match kind {
        Some(Kind::Off) => ("休", if is_today { OFF_ON_WHITE } else { OFF }),
        Some(Kind::Work) => ("班", if is_today { WORK_ON_WHITE } else { WORK }),
        None => ("", SUBTLE),
    };
    let number_color = if is_today {
        BLACK
    } else if outside {
        OUTSIDE
    } else {
        match kind {
            Some(Kind::Off) => OFF,
            Some(Kind::Work) => WORK,
            None => DAY,
        }
    };
    let cell = ui.column().size(CELL_WIDTH, CELL_HEIGHT).center().gap(0);
    let cell = if is_today {
        cell.bg(WHITE).rounded(6)
    } else {
        cell
    };
    cell.children(|ui| {
        ui.text(date.day())
            .text_size(13)
            .line_height(16)
            .text_color(number_color)
            .when(is_today, |text| text.font_semibold());
        ui.text(label)
            .text_size(9)
            .line_height(11)
            .text_color(label_color);
    });
}

fn date_key(date: Date) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

fn clock_face(ui: &mut Ui<'_>, now: &SYSTEMTIME) {
    let day = ["日", "一", "二", "三", "四", "五", "六"][now.wDayOfWeek as usize];
    ui.column()
        .w(CLOCK_SIZE)
        .items_center()
        .gap(8)
        .children(|ui| {
            ui.canvas(CLOCK_SIZE, CLOCK_SIZE)
                .pointer_events_none()
                .paint(|p| draw_clock(p, now));
            ui.text(format_args!(
                "{:02}:{:02}:{:02}",
                now.wHour, now.wMinute, now.wSecond
            ))
            .mono()
            .text_size(14)
            .line_height(18)
            .tabular_nums(true)
            .text_color(WHITE);
            ui.text(format_args!(
                "{}年{}月{}日 周{day}",
                now.wYear, now.wMonth, now.wDay
            ))
            .text_size(11)
            .line_height(16)
            .text_color(SUBTLE);
        });
}

fn draw_clock(p: &mut Painter<'_>, now: &SYSTEMTIME) {
    let (width, height) = p.size();
    let radius = width.min(height) / 2. - 4.;
    let center = (width / 2., height / 2.);

    p.rounded(
        Rect::new(
            center.0 - radius,
            center.1 - radius,
            radius * 2.,
            radius * 2.,
        ),
        radius,
        FACE,
    );
    p.circle(center, radius - 0.75, 1.5, RIM);

    for tick in 0..60 {
        let angle = tick as f32 * 6.;
        let (inner, outer, width, color) = if tick % 5 == 0 {
            (radius - 12., radius - 4., 2.0, Color::hex(0xe4e4e4))
        } else {
            (radius - 7., radius - 4., 1.0, MUTED)
        };
        p.line(
            polar(center, inner, angle),
            polar(center, outer, angle),
            width,
            color,
        );
    }

    let (hour, minute, second) = hand_angles(now.wHour, now.wMinute, now.wSecond);
    stroke_line(p, center, polar(center, radius * 0.5, hour), 4.0, WHITE);
    stroke_line(p, center, polar(center, radius * 0.73, minute), 2.6, WHITE);
    stroke_line(
        p,
        polar(center, radius * 0.18, second + 180.),
        polar(center, radius * 0.8, second),
        1.2,
        SUBTLE,
    );

    p.rounded(
        Rect::new(center.0 - 3.6, center.1 - 3.6, 7.2, 7.2),
        3.6,
        WHITE,
    );
    p.rounded(
        Rect::new(center.0 - 1.3, center.1 - 1.3, 2.6, 2.6),
        1.3,
        SUBTLE,
    );
}

fn stroke_line(p: &mut Painter<'_>, from: (f32, f32), to: (f32, f32), width: f32, color: Color) {
    let mut path = Path::new();
    path.move_to(from.0, from.1).line_to(to.0, to.1);
    p.stroke_path(&path, StrokeStyle::new(width).cap(LineCap::Round), color);
}

/// Degrees clockwise from twelve o'clock for the hour, minute and second hands.
fn hand_angles(hour: u16, minute: u16, second: u16) -> (f32, f32, f32) {
    let hour = f32::from(hour % 12) + f32::from(minute) / 60.0 + f32::from(second) / 3600.0;
    let minute = f32::from(minute) + f32::from(second) / 60.0;
    (hour * 30.0, minute * 6.0, f32::from(second) * 6.0)
}

fn polar(center: (f32, f32), radius: f32, degrees: f32) -> (f32, f32) {
    let angle = degrees.to_radians();
    (
        center.0 + radius * angle.sin(),
        center.1 - radius * angle.cos(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    struct Preview {
        days: Days,
        month: Option<Date>,
    }

    impl App for Preview {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            render(ui, &self.days, &mut self.month);
        }
    }

    #[test]
    fn hands_point_where_the_time_says() {
        let (hour, minute, second) = hand_angles(3, 0, 0);
        assert_eq!((hour, minute, second), (90., 0., 0.));
        assert_eq!(hand_angles(12, 30, 45), (15.375, 184.5, 270.));

        let center = (10., 10.);
        let top = polar(center, 5., 0.);
        assert_eq!(top, (10., 5.));
        let right = polar(center, 5., 90.);
        assert!((right.0 - 15.).abs() < 1e-5 && (right.1 - 10.).abs() < 1e-5);
        let bottom = polar(center, 5., 180.);
        assert!((bottom.0 - 10.).abs() < 1e-5 && (bottom.1 - 15.).abs() < 1e-5);
    }

    #[test]
    fn keeps_open_across_the_gap_above_popup() {
        let rect = RECT {
            left: 732,
            top: 32,
            right: 1188,
            bottom: 360,
        };
        let at = |x, y| over_region(POINT { x, y }, rect);
        // 时钟悬停区底边（约为 y=29）与弹窗顶边之间的过渡带。
        assert!(at(850, 30));
        assert!(at(960, 30));
        assert!(at(1080, 31));
        assert!(at(850, 32));
        assert!(at(1080, 32));
        assert!(at(960, 359));
        // 弹窗与过渡带之外。
        assert!(!at(960, 23));
        assert!(!at(700, 30));
        assert!(!at(1200, 30));
        assert!(!at(960, 360));
        // 高 DPI 下按物理像素缩放。
        let hidpi = RECT {
            left: 1098,
            top: 48,
            right: 1782,
            bottom: 540,
        };
        assert!(over_region(POINT { x: 1440, y: 37 }, hidpi));
        assert!(!over_region(POINT { x: 1440, y: 35 }, hidpi));
        assert!(!over_region(POINT { x: 1050, y: 40 }, hidpi));
    }

    #[test]
    fn renders_calendar_and_clock() {
        let today = Date::today();
        let mut days = Days::new();
        days.insert(date_key(today), Kind::Off);
        days.insert(date_key(today.add_days(2)), Kind::Work);
        days.insert(date_key(today.add_days(-1)), Kind::Off);

        let mut target =
            Offscreen::new_transparent(WINDOW_SIZE.0, WINDOW_SIZE.1, 1.).expect("offscreen target");
        let mut ctx = Context::new(theme());
        let mut preview = Preview { days, month: None };
        ctx.frame(&mut target, &mut preview);
        assert!(preview.month.is_some());
        let snapshot = target.snapshot();
        assert_eq!(
            (snapshot.width, snapshot.height),
            (WINDOW_SIZE.0 as u32, WINDOW_SIZE.1 as u32)
        );
        assert_eq!(snapshot.pixels[0] >> 24, 0);
        let middle = (snapshot.height / 2 * snapshot.width + snapshot.width / 2) as usize;
        assert_eq!(snapshot.pixels[middle] >> 24, 0xff);
        if let Ok(path) = std::env::var("RBAR_POPUP_PREVIEW") {
            let bytes: Vec<u8> = snapshot
                .pixels
                .iter()
                .flat_map(|pixel| pixel.to_le_bytes())
                .collect();
            std::fs::write(path, bytes).expect("write preview");
        }
    }
}
