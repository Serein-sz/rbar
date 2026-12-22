//! 顶部栏：工作区、平铺标题、时钟与系统状态。

use crate::integrations::desktop::{Desktop, Workspace};
use crate::platform::appbar::HEIGHT_DIP;
use crate::platform::ime::Mode;
use crate::ui::metrics::Metrics;
use cpui::{
    Color, CursorIcon, Font, FontWeight, IconName, Key, Painter, Rect, Ui, accesskit::Role,
};
use std::time::Duration;
use windows::Win32::System::SystemInformation::GetLocalTime;

const BLACK: Color = Color::hex(0x000000);
const WHITE: Color = Color::hex(0xfafafa);
const SUBTLE: Color = Color::hex(0xa1a1a1);
const LINE: Color = Color::hex(0x292929);

pub fn render(
    ui: &mut Ui<'_>,
    desktop: Option<&Desktop>,
    metrics: &mut Metrics,
    input: Mode,
) -> (Option<String>, bool) {
    let width = ui.window_size().0;
    let show_date = width >= 640.;
    let clock_width = if show_date { 220. } else { 88. };
    // 左右两侧等宽，标题和工作区数量变化时，时钟仍在屏幕正中。
    let side = ((width - clock_width) / 2. - 12.).max(0.);
    let mut selection = None;
    let mut clock_hovered = false;
    ui.column().fill().gap(0).bg(BLACK).children(|ui| {
        ui.row().fill().px(12).gap(0).items_center().children(|ui| {
            ui.row()
                .w(side)
                .h_fill()
                .gap(0)
                .items_center()
                .overflow_hidden()
                .children(|ui| {
                    if let Some(desk) = desktop {
                        selection = workspaces(ui, desk, side);
                    }
                });
            ui.row()
                .w(clock_width)
                .gap(0)
                .center()
                .children(|ui| clock_hovered = clock(ui, show_date));
            ui.row()
                .w(side)
                .gap(0)
                .items_center()
                .justify_end()
                .children(|ui| {
                    input_badge(ui, input);
                    if side >= 189. {
                        ui.row().w(10);
                        metrics.draw(ui);
                    }
                });
        });
        ui.row().w_fill().h(1).bg(LINE);
    });
    (selection, clock_hovered)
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

fn clock(ui: &mut Ui<'_>, show_date: bool) -> bool {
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
    response.hovered()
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
    ui.canvas(23, 16).pointer_events_none().paint(|p| {
        p.rounded(Rect::new(0., 1., 16., 14.), 3., SUBTLE);
        p.rounded(Rect::new(1.25, 2.25, 13.5, 11.5), 2., BLACK);
        let split = if desk.vertical {
            Rect::new(1., 7.4, 14., 1.2)
        } else {
            Rect::new(7.4, 1., 1.2, 14.)
        };
        p.rect(split, SUBTLE);
    });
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
    use cpui::{App, Context, Offscreen, Theme};

    struct TestBar {
        desktop: Desktop,
        clicks: Vec<String>,
        metrics: Metrics,
    }

    impl App for TestBar {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let (selection, _) = render(ui, Some(&self.desktop), &mut self.metrics, Mode::Chinese);
            if let Some(name) = selection {
                self.clicks.push(name);
            }
        }
    }

    #[test]
    fn clicking_empty_workspace_sends_only_its_real_name_once() {
        let mut app = TestBar {
            desktop: Desktop {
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
            },
            clicks: Vec::new(),
            metrics: Metrics::default(),
        };
        let mut target = Offscreen::new(1200., HEIGHT_DIP as f32, 1.).unwrap();
        let mut ctx = Context::new(Theme::dark());
        ctx.frame(&mut target, &mut app);
        for x in [28., 60.] {
            ctx.input.pointer = Some((x, HEIGHT_DIP as f32 / 2.));
            ctx.input.pressed = true;
            ctx.frame(&mut target, &mut app);
            ctx.input.released = true;
            ctx.frame(&mut target, &mut app);
        }
        assert_eq!(app.clicks, ["2"]);
    }
}
