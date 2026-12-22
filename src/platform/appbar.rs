//! Windows AppBar 注册、定位与窗口扩展样式。

use std::cell::Cell;
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{
    ABE_TOP, ABM_ACTIVATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABM_WINDOWPOSCHANGED,
    ABN_POSCHANGED, APPBARDATA, DefSubclassProc, RemoveWindowSubclass, SHAppBarMessage,
    SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, HWND_TOPMOST, MA_NOACTIVATE, MINMAXINFO,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW,
    SetWindowPos, WINDOWPOS, WM_ACTIVATE, WM_APP, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_GETMINMAXINFO, WM_MOUSEACTIVATE, WM_NCCALCSIZE, WM_WINDOWPOSCHANGED, WM_WINDOWPOSCHANGING,
    WS_CAPTION, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_THICKFRAME,
};
use windows::core::{Error, Result};

pub const HEIGHT_DIP: i32 = 32;
const CALLBACK: u32 = WM_APP + 1;
const SUBCLASS: usize = 1;

thread_local! {
    // 单个主屏栏。SetWindowPos 会同步重入窗口过程，必须先保存 Shell 分配的矩形。
    #[allow(clippy::missing_const_for_thread_local, reason = "Windows GNU 的 TLS 宏即使用 const 初始化也会触发此警告")]
    static BOUNDS: Cell<Option<RECT>> = const { Cell::new(None) };
}

fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: CALLBACK,
        uEdge: ABE_TOP,
        ..Default::default()
    }
}

pub struct AppBar(HWND);

impl Drop for AppBar {
    fn drop(&mut self) {
        if BOUNDS.get().is_some() {
            detach(self.0);
        }
    }
}

pub fn attach(hwnd: HWND) -> Result<AppBar> {
    unsafe {
        SetWindowSubclass(hwnd, Some(window_proc), SUBCLASS, 0).ok()?;
        if SHAppBarMessage(ABM_NEW, &mut data(hwnd)) == 0 {
            let _ = RemoveWindowSubclass(hwnd, Some(window_proc), SUBCLASS);
            return Err(Error::new(E_FAIL, "ABM_NEW failed"));
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let popup = (style & !(WS_CAPTION.0 | WS_THICKFRAME.0)) | WS_POPUP.0;
        SetWindowLongPtrW(hwnd, GWL_STYLE, popup as isize);
    }
    mark_tool_window(hwnd);
    if let Err(err) = position(hwnd) {
        detach(hwnd);
        return Err(err);
    }
    Ok(AppBar(hwnd))
}

/// 作为工具窗口，不出现在任务栏和 Alt+Tab 中。
pub fn mark_tool_window(hwnd: HWND) {
    mark_ex_style(hwnd, false);
}

/// 工具窗口，且点击时不激活、不抢走当前应用的焦点。
pub fn mark_popup_window(hwnd: HWND) {
    mark_ex_style(hwnd, true);
}

fn mark_ex_style(hwnd: HWND, no_activate: bool) {
    unsafe {
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let mut style = (ex_style & !(WS_EX_APPWINDOW.0 as isize)) | WS_EX_TOOLWINDOW.0 as isize;
        if no_activate {
            style |= WS_EX_NOACTIVATE.0 as isize;
        }
        if style != ex_style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

fn detach(hwnd: HWND) {
    BOUNDS.set(None);
    unsafe {
        let _ = RemoveWindowSubclass(hwnd, Some(window_proc), SUBCLASS);
        SHAppBarMessage(ABM_REMOVE, &mut data(hwnd));
    }
}

fn position(hwnd: HWND) -> Result<()> {
    let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(monitor, &mut info).ok()? };
    let height = (HEIGHT_DIP * unsafe { GetDpiForWindow(hwnd) } as i32 + 48) / 96;
    let mut bar = data(hwnd);
    bar.rc = info.rcMonitor;
    bar.rc.bottom = bar.rc.top + height;
    unsafe { SHAppBarMessage(ABM_QUERYPOS, &mut bar) };
    bar.rc.bottom = bar.rc.top + height;
    // ABM_SETPOS 本身也会触发 ABN_POSCHANGED。
    if BOUNDS.get() == Some(bar.rc) {
        return Ok(());
    }
    unsafe { SHAppBarMessage(ABM_SETPOS, &mut bar) };
    let r = bar.rc;
    let previous = BOUNDS.replace(Some(r));
    let result = unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
    };
    if result.is_err() {
        BOUNDS.set(previous);
    }
    result
}

fn constrain(pos: &mut WINDOWPOS, bounds: RECT) {
    if !pos.flags.contains(SWP_NOMOVE) {
        pos.x = bounds.left;
        pos.y = bounds.top;
    }
    if !pos.flags.contains(SWP_NOSIZE) {
        pos.cx = bounds.right - bounds.left;
        pos.cy = bounds.bottom - bounds.top;
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_GETMINMAXINFO => {
            if let Some(info) = unsafe { (lparam.0 as *mut MINMAXINFO).as_mut() } {
                info.ptMinTrackSize = POINT { x: 1, y: 1 };
            }
            return LRESULT(0);
        }
        WM_NCCALCSIZE => return LRESULT(0),
        WM_WINDOWPOSCHANGING => {
            let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            // 工作区变化后可能收到异步移动请求，直接写回消息中的 WINDOWPOS。
            if let Some(bounds) = BOUNDS.get()
                && let Some(pos) = unsafe { (lparam.0 as *mut WINDOWPOS).as_mut() }
            {
                constrain(pos, bounds);
            }
            return result;
        }
        WM_WINDOWPOSCHANGED | WM_ACTIVATE => {
            let event = if msg == WM_ACTIVATE {
                ABM_ACTIVATE
            } else {
                ABM_WINDOWPOSCHANGED
            };
            unsafe { SHAppBarMessage(event, &mut data(hwnd)) };
        }
        WM_DESTROY => detach(hwnd),
        _ => {}
    }
    let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    if (matches!(msg, WM_DISPLAYCHANGE | WM_DPICHANGED)
        || (msg == CALLBACK && wparam.0 == ABN_POSCHANGED as usize))
        && BOUNDS.get().is_some()
        && let Err(err) = position(hwnd)
    {
        eprintln!("无法更新顶部栏位置: {err}");
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_delayed_work_area_move_and_resize() {
        let mut pos = WINDOWPOS {
            y: 76,
            cx: 1920,
            cy: 39,
            flags: SWP_NOACTIVATE,
            ..Default::default()
        };
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: HEIGHT_DIP,
        };

        constrain(&mut pos, bounds);

        assert_eq!((pos.x, pos.y, pos.cx, pos.cy), (0, 0, 1920, HEIGHT_DIP));
        assert_eq!(pos.flags, SWP_NOACTIVATE);
    }

    #[test]
    fn respects_reserved_space_and_position_flags() {
        let bounds = RECT {
            left: 0,
            top: 24,
            right: 2560,
            bottom: 81,
        };
        let mut pos = WINDOWPOS {
            flags: SWP_NOSIZE,
            ..Default::default()
        };
        constrain(&mut pos, bounds);
        assert_eq!((pos.y, pos.cx, pos.cy), (24, 0, 0));

        pos.flags = SWP_NOMOVE;
        pos.y = 0;
        constrain(&mut pos, bounds);
        assert_eq!((pos.y, pos.cx, pos.cy), (0, 2560, 57));
    }
}
