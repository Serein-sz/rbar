//! 查询前台窗口当前的输入法模式。

use cpui::Waker;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::SystemServices::{LANG_CHINESE, LANG_ENGLISH};
use windows::Win32::UI::Input::Ime::{IME_CMODE_NATIVE, ImmGetDefaultIMEWnd};
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
    SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT, SendMessageTimeoutW, WM_IME_CONTROL,
};

// WM_IME_CONTROL 的只读子命令，windows crate 未导出这两个常量。
const IMC_GETCONVERSIONMODE: usize = 0x0001;
const IMC_GETOPENSTATUS: usize = 0x0005;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    Chinese,
    English,
    #[default]
    Unknown,
}

pub struct Monitor(Arc<Mutex<Mode>>);

impl Monitor {
    pub fn start(waker: Waker) -> Self {
        let monitor = Self(Arc::default());
        let weak = Arc::downgrade(&monitor.0);
        // 跨进程查询放在后台，切换前台窗口或输入模式时才唤醒界面。
        thread::spawn(move || {
            while let Some(state) = weak.upgrade() {
                let mode = foreground_mode();
                let previous = std::mem::replace(&mut *state.lock().unwrap(), mode);
                if previous != mode {
                    waker.wake();
                }
                thread::sleep(Duration::from_millis(150));
            }
        });
        monitor
    }

    pub fn current(&self) -> Mode {
        *self.0.lock().unwrap()
    }
}

fn foreground_mode() -> Mode {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // 浏览器等程序可能由子窗口接收键盘输入。
    let focus = if unsafe { GetGUIThreadInfo(0, &mut info) }.is_ok() && !info.hwndFocus.is_invalid()
    {
        info.hwndFocus
    } else {
        unsafe { GetForegroundWindow() }
    };
    if focus.is_invalid() {
        return Mode::Unknown;
    }
    let thread_id = unsafe { GetWindowThreadProcessId(focus, None) };
    if thread_id == 0 {
        return Mode::Unknown;
    }
    let layout = unsafe { GetKeyboardLayout(thread_id) };
    let lang_id = layout.0 as u16;
    classify(lang_id, |command| {
        let ime = unsafe { ImmGetDefaultIMEWnd(focus) };
        query(ime, command)
    })
}

fn query(ime: HWND, command: usize) -> Option<usize> {
    if ime.is_invalid() {
        return None;
    }
    let mut result = 0;
    let sent = unsafe {
        SendMessageTimeoutW(
            ime,
            WM_IME_CONTROL,
            WPARAM(command),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            30,
            Some(&mut result),
        )
    };
    (sent.0 != 0).then_some(result)
}

fn classify(lang_id: u16, read: impl Fn(usize) -> Option<usize>) -> Mode {
    // LANGID 低 10 位是主语言，覆盖简体和繁体中文。
    match u32::from(lang_id) & 0x03ff {
        LANG_ENGLISH => Mode::English,
        LANG_CHINESE => match read(IMC_GETOPENSTATUS) {
            Some(0) => Mode::English,
            Some(_) => match read(IMC_GETCONVERSIONMODE) {
                Some(bits) if bits & IME_CMODE_NATIVE.0 as usize != 0 => Mode::Chinese,
                Some(_) => Mode::English,
                None => Mode::Unknown,
            },
            None => Mode::Unknown,
        },
        _ => Mode::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_chinese_layout_can_switch_input_mode() {
        for lang in [0x0804, 0x0404] {
            for (conversion, expected) in [
                (0, Mode::English),
                (0x400, Mode::English),
                (0x401, Mode::Chinese),
            ] {
                let mode = classify(lang, |cmd| {
                    Some(if cmd == IMC_GETOPENSTATUS {
                        1
                    } else {
                        conversion
                    })
                });
                assert_eq!(mode, expected);
            }
            assert_eq!(classify(lang, |_| Some(0)), Mode::English);
        }
    }

    #[test]
    fn missing_mode_does_not_imply_english() {
        assert_eq!(classify(0x0804, |_| None), Mode::Unknown);
        assert_eq!(
            classify(0x0804, |cmd| (cmd == IMC_GETOPENSTATUS).then_some(1)),
            Mode::Unknown
        );
        assert_eq!(classify(0x0409, |_| unreachable!()), Mode::English);
        assert_eq!(classify(0, |_| unreachable!()), Mode::Unknown);
    }
}
