//! 托盘图标绘制、更新菜单与退出事件。

use std::thread;

use cpui::{Bitmap, Waker};
use cpui_desktop::{Tray, TrayEvent, TrayItem, TrayMenu};
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MessageBoxW,
};
use windows::core::PCWSTR;

use crate::updates::{self, State as UpdateState};

const TRAY_ID: &str = "com.rbar.Rbar";
const VERSION_ID: &str = "version-info";
const CHECK_ID: &str = "check-update";
const RESTART_ID: &str = "restart-update";
const QUIT_ID: &str = "quit";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    ShowVersion,
    CheckUpdate,
    RestartUpdate,
    Quit,
}

#[derive(Default)]
pub struct TrayIcon {
    started: bool,
    tray: Option<Tray>,
    menu: Option<TrayMenu>,
    tooltip: String,
}

impl TrayIcon {
    /// 首次调用时创建托盘图标，并在更新状态变化时刷新菜单与提示。
    pub fn poll(
        &mut self,
        waker: Waker,
        update: &UpdateState,
        notice_active: bool,
    ) -> Option<TrayAction> {
        if !self.started {
            self.started = true;
            match Tray::new(TRAY_ID, &icon()) {
                Ok(tray) => {
                    tray.wake_with(waker);
                    self.tray = Some(tray);
                }
                Err(err) => eprintln!("无法创建托盘图标: {err}"),
            }
        }
        let tray = self.tray.as_ref()?;
        let tooltip = update_tooltip(update, notice_active, updates::CURRENT_VERSION);
        if self.tooltip != tooltip {
            tray.set_tooltip(&tooltip);
            self.tooltip = tooltip;
        }
        let menu = update_menu(update, notice_active, updates::CURRENT_VERSION);
        if self.menu.as_ref() != Some(&menu) {
            tray.set_menu(&menu);
            self.menu = Some(menu);
        }
        let mut action = None;
        for event in tray.events() {
            let TrayEvent::Menu(id) = event else {
                continue;
            };
            match id.as_str() {
                VERSION_ID if action.is_none() => action = Some(TrayAction::ShowVersion),
                CHECK_ID if action.is_none() => action = Some(TrayAction::CheckUpdate),
                RESTART_ID if action.is_none() => action = Some(TrayAction::RestartUpdate),
                QUIT_ID => return Some(TrayAction::Quit),
                _ => {}
            }
        }
        action
    }
}

fn update_menu(state: &UpdateState, notice_active: bool, current: &str) -> TrayMenu {
    let mut menu = TrayMenu::new().item(TrayItem::new(VERSION_ID, "查看版本信息"));
    match state {
        UpdateState::Checking { .. } => {
            menu = menu.item(TrayItem::new(CHECK_ID, "正在检查更新…").disabled(true));
        }
        UpdateState::Downloading { version } => {
            menu = menu
                .item(TrayItem::new(CHECK_ID, format!("正在下载更新 v{version}…")).disabled(true));
        }
        UpdateState::Applying { version } => {
            menu = menu
                .item(TrayItem::new(CHECK_ID, format!("正在更新到 v{version}…")).disabled(true));
        }
        UpdateState::Ready { version } => {
            menu = menu
                .item(TrayItem::new(CHECK_ID, "检查更新"))
                .item(TrayItem::new(
                    RESTART_ID,
                    format!("重启并更新到 v{version}"),
                ));
        }
        UpdateState::UpToDate { manual: true } if notice_active => {
            menu = menu
                .item(TrayItem::new(CHECK_ID, format!("已是最新版本 v{current}")).disabled(true));
        }
        UpdateState::Failed { manual: true, .. } if notice_active => {
            menu = menu.item(TrayItem::new(CHECK_ID, "检查更新失败，点击重试"));
        }
        _ => {
            menu = menu.item(TrayItem::new(CHECK_ID, "检查更新"));
        }
    }
    menu.separator().item(TrayItem::new(QUIT_ID, "退出 rbar"))
}

fn version_info_text(current: &str) -> String {
    format!("rbar {current}\nGlazeWM 顶部栏\n\n项目地址：https://github.com/Serein-sz/rbar")
}

/// 在独立线程弹出原生信息框，避免阻塞顶部栏刷新和托盘事件。
pub fn show_version_info() {
    let current = updates::CURRENT_VERSION;
    thread::spawn(move || {
        let text = wide_string(&version_info_text(current));
        let caption = wide_string("rbar 版本信息");
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(text.as_ptr()),
                PCWSTR(caption.as_ptr()),
                MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
            );
        }
    });
}

fn wide_string(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn update_tooltip(state: &UpdateState, notice_active: bool, current: &str) -> String {
    match state {
        UpdateState::Downloading { version } => {
            format!("rbar {current} · 正在下载更新 v{version}")
        }
        UpdateState::Ready { version } => {
            format!("rbar {current} · 已下载 v{version}，点击「重启更新」安装")
        }
        UpdateState::Applying { version } => format!("rbar {current} · 正在更新到 v{version}"),
        UpdateState::UpToDate { manual: true } if notice_active => {
            format!("rbar {current} · 已是最新版本")
        }
        UpdateState::Failed { manual: true, .. } if notice_active => {
            format!("rbar {current} · 检查更新失败")
        }
        _ => format!("rbar {current}"),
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

    #[test]
    fn tray_menu_offers_check_and_restart_when_ready() {
        let menu = update_menu(
            &UpdateState::Ready {
                version: "0.3.0".into(),
            },
            false,
            "0.2.0",
        );
        let expected = TrayMenu::new()
            .item(TrayItem::new(VERSION_ID, "查看版本信息"))
            .item(TrayItem::new(CHECK_ID, "检查更新"))
            .item(TrayItem::new(RESTART_ID, "重启并更新到 v0.3.0"))
            .separator()
            .item(TrayItem::new(QUIT_ID, "退出 rbar"));
        assert_eq!(menu, expected);
    }

    #[test]
    fn tray_menu_disables_check_while_busy() {
        let checking = update_menu(&UpdateState::Checking { manual: true }, false, "0.2.0");
        let expected = TrayMenu::new()
            .item(TrayItem::new(VERSION_ID, "查看版本信息"))
            .item(TrayItem::new(CHECK_ID, "正在检查更新…").disabled(true))
            .separator()
            .item(TrayItem::new(QUIT_ID, "退出 rbar"));
        assert_eq!(checking, expected);

        let downloading = update_menu(
            &UpdateState::Downloading {
                version: "0.3.0".into(),
            },
            false,
            "0.2.0",
        );
        let expected = TrayMenu::new()
            .item(TrayItem::new(VERSION_ID, "查看版本信息"))
            .item(TrayItem::new(CHECK_ID, "正在下载更新 v0.3.0…").disabled(true))
            .separator()
            .item(TrayItem::new(QUIT_ID, "退出 rbar"));
        assert_eq!(downloading, expected);

        let applying = update_menu(
            &UpdateState::Applying {
                version: "0.3.0".into(),
            },
            false,
            "0.2.0",
        );
        let expected = TrayMenu::new()
            .item(TrayItem::new(VERSION_ID, "查看版本信息"))
            .item(TrayItem::new(CHECK_ID, "正在更新到 v0.3.0…").disabled(true))
            .separator()
            .item(TrayItem::new(QUIT_ID, "退出 rbar"));
        assert_eq!(applying, expected);
    }

    #[test]
    fn tray_menu_reports_manual_check_result_temporarily() {
        let up_to_date = update_menu(&UpdateState::UpToDate { manual: true }, true, "0.2.0");
        let expected = TrayMenu::new()
            .item(TrayItem::new(VERSION_ID, "查看版本信息"))
            .item(TrayItem::new(CHECK_ID, "已是最新版本 v0.2.0").disabled(true))
            .separator()
            .item(TrayItem::new(QUIT_ID, "退出 rbar"));
        assert_eq!(up_to_date, expected);

        let expired = update_menu(&UpdateState::UpToDate { manual: true }, false, "0.2.0");
        let expected = TrayMenu::new()
            .item(TrayItem::new(VERSION_ID, "查看版本信息"))
            .item(TrayItem::new(CHECK_ID, "检查更新"))
            .separator()
            .item(TrayItem::new(QUIT_ID, "退出 rbar"));
        assert_eq!(expired, expected);

        let failed = update_menu(
            &UpdateState::Failed {
                message: "offline".into(),
                manual: true,
            },
            true,
            "0.2.0",
        );
        let expected = TrayMenu::new()
            .item(TrayItem::new(VERSION_ID, "查看版本信息"))
            .item(TrayItem::new(CHECK_ID, "检查更新失败，点击重试"))
            .separator()
            .item(TrayItem::new(QUIT_ID, "退出 rbar"));
        assert_eq!(failed, expected);
    }

    #[test]
    fn version_info_text_includes_version_and_repository() {
        let text = version_info_text("0.3.0");
        assert!(text.contains("rbar 0.3.0"));
        assert!(text.contains("https://github.com/Serein-sz/rbar"));
    }

    #[test]
    fn tray_tooltip_reflects_update_state() {
        assert_eq!(
            update_tooltip(&UpdateState::Idle, false, "0.2.0"),
            "rbar 0.2.0"
        );
        assert_eq!(
            update_tooltip(
                &UpdateState::Ready {
                    version: "0.3.0".into()
                },
                false,
                "0.2.0"
            ),
            "rbar 0.2.0 · 已下载 v0.3.0，点击「重启更新」安装"
        );
    }
}
