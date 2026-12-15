//! Remembers window positions and keeps windows on a connected monitor.

use serde::{Deserialize, Serialize};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect,
        MonitorFromWindow,
    },
    UI::WindowsAndMessaging::{
        GetWindowPlacement, IsIconic, SW_SHOWMAXIMIZED, SW_SHOWNORMAL, SetWindowPlacement, WINDOWPLACEMENT,
        WPF_RESTORETOMAXIMIZED,
    },
};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub maximized: bool,
}

fn handle(hwnd: isize) -> HWND {
    HWND(hwnd as *mut core::ffi::c_void)
}

fn empty() -> WINDOWPLACEMENT {
    WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() }
}

pub fn read(hwnd: isize) -> Option<Placement> {
    let mut wp = empty();
    unsafe { GetWindowPlacement(handle(hwnd), &mut wp) }.ok()?;
    let RECT { left, top, right, bottom } = wp.rcNormalPosition;
    let maximized = wp.showCmd == SW_SHOWMAXIMIZED.0 as u32 || wp.flags.contains(WPF_RESTORETOMAXIMIZED);
    Some(Placement { left, top, right, bottom, maximized })
}

/// Shows the window where it was, moved onto the nearest monitor if that place no longer exists.
pub fn restore(hwnd: isize, saved: Placement) {
    let rect = RECT { left: saved.left, top: saved.top, right: saved.right, bottom: saved.bottom };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !unsafe { GetMonitorInfoW(MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool() {
        return;
    }
    let mut wp = empty();
    wp.rcNormalPosition = fit(rect, info.rcWork);
    wp.showCmd = if saved.maximized { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL }.0 as u32;
    let _ = unsafe { SetWindowPlacement(handle(hwnd), &wp) };
}

/// Brings the window back if its monitor was unplugged while the app was open.
pub fn ensure_visible(hwnd: isize) {
    let lost = unsafe {
        !IsIconic(handle(hwnd)).as_bool() && MonitorFromWindow(handle(hwnd), MONITOR_DEFAULTTONULL).is_invalid()
    };
    if lost && let Some(now) = read(hwnd) {
        restore(hwnd, now);
    }
}

fn fit(r: RECT, work: RECT) -> RECT {
    let (max_w, max_h) = (work.right - work.left, work.bottom - work.top);
    let (w, h) = (r.right.saturating_sub(r.left), r.bottom.saturating_sub(r.top));
    let broken = w <= 0 || h <= 0;
    let (w, h) = if broken { (1280, 800) } else { (w, h) };
    let (w, h) = (w.min(max_w), h.min(max_h));
    let (left, top) = if broken {
        (work.left + (max_w - w) / 2, work.top + (max_h - h) / 2)
    } else {
        (r.left.clamp(work.left, work.right - w), r.top.clamp(work.top, work.bottom - h))
    };
    RECT { left, top, right: left + w, bottom: top + h }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn windows_always_end_up_inside_the_work_area() {
        let laptop = rect(0, 0, 1920, 1032);
        let cases = [
            (rect(100, 50, 1300, 850), rect(100, 50, 1300, 850)),         // visible: unchanged
            (rect(2600, 100, 3800, 900), rect(720, 100, 1920, 900)),      // monitor on the right is gone
            (rect(-1900, -700, -700, 100), rect(0, 0, 1200, 800)),        // monitor on the left is gone
            (rect(744, 152, 1702, 1296), rect(744, 0, 1702, 1032)),       // taller than the laptop screen
            (rect(1500, 800, 2300, 1400), rect(1120, 432, 1920, 1032)),   // partly outside
            (rect(500, 500, 400, 400), rect(320, 116, 1600, 916)),        // broken file: centred default
        ];
        for (saved, expected) in cases {
            assert_eq!(fit(saved, laptop), expected);
        }
        fit(rect(i32::MIN, i32::MIN, i32::MAX, i32::MAX), laptop);
    }
}
