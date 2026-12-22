#![cfg_attr(windows, windows_subsystem = "windows")]

mod appbar;
mod desktop;
mod glaze;
mod ime;
mod metrics;
mod view;

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{App, AppControl, Appearance, Bitmap, FontSpec, Options, Ui, Window};
use cpui_desktop::{Tray, TrayEvent, TrayItem, TrayMenu};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, IsWindowVisible, SM_CXSCREEN};

const TRAY_ID: &str = "com.rbar.Rbar";

#[derive(Default)]
struct Rbar {
    glaze: Option<glaze::Glaze>,
    bar: Option<appbar::AppBar>,
    metrics: metrics::Metrics,
    input: Option<ime::Monitor>,
    tray: Option<Tray>,
    tray_tried: bool,
}

impl App for Rbar {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if self.bar.is_none()
            && let Ok(handle) = ui.window_handle()
            && let RawWindowHandle::Win32(win32) = handle.as_raw()
        {
            let hwnd = HWND(win32.hwnd.get() as *mut _);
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
        if let Some(name) = view::render(ui, glaze.desktop(), &mut self.metrics, input.current()) {
            glaze.focus(name);
        }
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if !self.tray_tried {
            self.tray_tried = true;
            match Tray::new(TRAY_ID, &tray_icon()) {
                Ok(tray) => {
                    tray.wake_with(app.waker());
                    tray.set_tooltip("rbar");
                    tray.set_menu(&TrayMenu::new().item(TrayItem::new("quit", "退出 rbar")));
                    self.tray = Some(tray);
                }
                Err(err) => eprintln!("无法创建托盘图标: {err}"),
            }
        }
        let events: Vec<_> = self.tray.iter().flat_map(Tray::events).collect();
        for event in events {
            if let TrayEvent::Menu(id) = event
                && id == "quit"
            {
                app.quit();
            }
        }
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        // 在 cpui 结束事件循环前归还工作区。
        self.bar = None;
        true
    }
}

struct Shape {
    rect: (f32, f32, f32, f32),
    radius: f32,
    color: [u8; 3],
}

impl Shape {
    const fn new(rect: (f32, f32, f32, f32), radius: f32, color: [u8; 3]) -> Self {
        Self {
            rect,
            radius,
            color,
        }
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        let (x0, y0, x1, y1) = self.rect;
        let cx = x.clamp(x0 + self.radius, x1 - self.radius);
        let cy = y.clamp(y0 + self.radius, y1 - self.radius);
        (x - cx).powi(2) + (y - cy).powi(2) <= self.radius * self.radius
    }
}

fn tray_icon() -> Bitmap {
    const SIZE: u32 = 32;
    const SAMPLES: u32 = 4;
    const BG: [u8; 3] = [0x1c, 0x1c, 0x1c];
    const FG: [u8; 3] = [0xfa, 0xfa, 0xfa];
    // 深色圆角底板上画出顶部栏和三个工作区格子，浅色与深色任务栏上都可辨认。
    let shapes = [
        Shape::new((2., 2., 30., 30.), 6., BG),
        Shape::new((6., 7., 26., 12.), 1.5, FG),
        Shape::new((6., 17., 11., 24.), 1.5, FG),
        Shape::new((13.5, 17., 18.5, 24.), 1.5, FG),
        Shape::new((21., 17., 26., 24.), 1.5, FG),
    ];
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    let step = 1. / SAMPLES as f32;
    for py in 0..SIZE {
        for px in 0..SIZE {
            let mut sum = [0f32; 3];
            let mut covered = 0u32;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = px as f32 + (sx as f32 + 0.5) * step;
                    let y = py as f32 + (sy as f32 + 0.5) * step;
                    if let Some(shape) = shapes.iter().rev().find(|shape| shape.contains(x, y)) {
                        for (total, channel) in sum.iter_mut().zip(shape.color) {
                            *total += f32::from(channel);
                        }
                        covered += 1;
                    }
                }
            }
            if covered == 0 {
                continue;
            }
            let i = ((py * SIZE + px) * 4) as usize;
            for c in 0..3 {
                rgba[i + c] = (sum[c] / covered as f32).round() as u8;
            }
            let total = (SAMPLES * SAMPLES) as f32;
            rgba[i + 3] = (covered as f32 / total * 255.0).round() as u8;
        }
    }
    Bitmap::from_rgba(SIZE, SIZE, rgba).expect("32 x 32 icon")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    // cpui 使用逻辑像素，首次显示时也尽量贴合主屏顶部。
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) as f32 * 96.0 / GetDpiForSystem() as f32 };
    let options = Options::new("rbar")
        .appearance(Appearance::Dark)
        .mono_font(FontSpec::Name("Cascadia Mono".into()))
        .focused(false)
        .skip_taskbar(true)
        .position(0, 0)
        .size(width, appbar::HEIGHT_DIP)
        .decorations(false)
        .resizable(false)
        .always_on_top(true);
    cpui::run(options, Rbar::default())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icon_has_opaque_center_and_transparent_corner() {
        let icon = tray_icon();
        assert_eq!(icon.size(), (32, 32));
        let rgba = icon.rgba();
        assert_eq!(rgba[3], 0);
        let center = (16 * 32 + 16) * 4;
        assert_eq!(rgba[center + 3], 255);
    }
}
