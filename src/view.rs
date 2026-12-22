use crate::appbar::HEIGHT_DIP;
use crate::desktop::{Desktop, Workspace};
use cpui::{
    Color, CursorIcon, Font, FontWeight, IconName, Key, Painter, Rect, Ui, accesskit::Role,
};
use std::time::Duration;
use windows::Win32::System::SystemInformation::GetLocalTime;

const BLACK: Color = Color::hex(0x000000);
const WHITE: Color = Color::hex(0xfafafa);
const SUBTLE: Color = Color::hex(0xa1a1a1);
const LINE: Color = Color::hex(0x292929);

pub fn render(ui: &mut Ui<'_>, desktop: Option<&Desktop>) -> Option<String> {
    let width = ui.window_size().0;
    let now = unsafe { GetLocalTime() };
    ui.request_repaint_after(Duration::from_millis(1000 - u64::from(now.wMilliseconds)));
    let mut selection = None;
    ui.column().fill().gap(0).bg(BLACK).children(|ui| {
        ui.row().fill().px(12).gap(0).items_center().children(|ui| {
            if let Some(desk) = desktop {
                selection = workspaces(ui, desk, width);
            } else {
                ui.spacer();
            }
            if width >= 800. || desktop.is_none() {
                connection(ui, desktop);
                divider(ui);
            }
            if width >= 800. {
                let day = ["日", "一", "二", "三", "四", "五", "六"][now.wDayOfWeek as usize];
                ui.canvas(22, 16).pointer_events_none().paint(|p| {
                    p.icon(IconName::Calendar, Rect::new(0., 1., 14., 14.), SUBTLE);
                });
                ui.text(format_args!("{}月{}日  周{day}", now.wMonth, now.wDay))
                    .text_size(12)
                    .text_color(Color::hex(0xcccccc));
                ui.row().w(14);
            }
            ui.text(format_args!(
                "{:02}:{:02}:{:02}",
                now.wHour, now.wMinute, now.wSecond
            ))
            .mono()
            .text_size(13)
            .tabular_nums(true)
            .text_color(WHITE);
        });
        ui.row().w_fill().h(1).bg(LINE);
    });
    selection
}

fn workspaces(ui: &mut Ui<'_>, desk: &Desktop, width: f32) -> Option<String> {
    let mut selection = None;
    let mut hover = None;
    let available = width - if width >= 800. { 334. } else { 96. };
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
    if width - pitch * desk.spaces.len() as f32 > 448. {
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

fn divider(ui: &mut Ui<'_>) {
    ui.canvas(33, 16).pointer_events_none().paint(|p| {
        p.rect(Rect::new(16., 0., 1., 16.), LINE);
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

fn connection(ui: &mut Ui<'_>, desktop: Option<&Desktop>) {
    let (color, label) = match desktop {
        None => (SUBTLE, "GlazeWM 未连接"),
        Some(desk) if desk.paused => (Color::hex(0xffb224), "GlazeWM 已暂停"),
        Some(_) => (Color::hex(0x46d694), "GlazeWM"),
    };
    ui.canvas(16, 14).pointer_events_none().paint(|p| {
        p.rounded(Rect::new(0., 1., 12., 12.), 6., color.alpha(0.13));
        p.rounded(Rect::new(3., 4., 6., 6.), 3., color);
    });
    ui.text(label)
        .text_size(12)
        .font_medium()
        .text_color(SUBTLE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen, Theme};

    struct TestBar {
        desktop: Desktop,
        clicks: Vec<String>,
    }

    impl App for TestBar {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(name) = render(ui, Some(&self.desktop)) {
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
