//! 托盘图标绘制与退出菜单事件。

use cpui::{Bitmap, Waker};
use cpui_desktop::{Tray, TrayEvent, TrayItem, TrayMenu};

const TRAY_ID: &str = "com.rbar.Rbar";
const QUIT_ID: &str = "quit";

#[derive(Default)]
pub struct TrayIcon {
    started: bool,
    tray: Option<Tray>,
}

impl TrayIcon {
    /// 首次调用时创建托盘图标；返回用户是否从菜单选择了退出。
    pub fn quit_requested(&mut self, waker: Waker) -> bool {
        if !self.started {
            self.started = true;
            match Tray::new(TRAY_ID, &icon()) {
                Ok(tray) => {
                    tray.wake_with(waker);
                    tray.set_tooltip("rbar");
                    tray.set_menu(&TrayMenu::new().item(TrayItem::new(QUIT_ID, "退出 rbar")));
                    self.tray = Some(tray);
                }
                Err(err) => eprintln!("无法创建托盘图标: {err}"),
            }
        }
        self.tray.as_ref().is_some_and(|tray| {
            tray.events()
                .any(|event| matches!(event, TrayEvent::Menu(id) if id == QUIT_ID))
        })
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

fn icon() -> Bitmap {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icon_has_opaque_center_and_transparent_corner() {
        let icon = icon();
        assert_eq!(icon.size(), (32, 32));
        let rgba = icon.rgba();
        assert_eq!(rgba[3], 0);
        let center = (16 * 32 + 16) * 4;
        assert_eq!(rgba[center + 3], 255);
    }
}
