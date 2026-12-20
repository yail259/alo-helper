//! Window helpers for Alo's own windows (raw HWNDs as `isize`, e.g. from tauri's `hwnd()`).

/// Hide a window from screenshots (SetWindowDisplayAffinity WDA_EXCLUDEFROMCAPTURE = 0x11; Windows 10
/// 2004+), so the AI sees her screen, not Alo. Returns false if not supported.
pub fn exclude_from_capture(hwnd: isize) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WINDOW_DISPLAY_AFFINITY};
        return SetWindowDisplayAffinity(HWND(hwnd as *mut core::ffi::c_void), WINDOW_DISPLAY_AFFINITY(0x11)).is_ok();
    }
    #[allow(unreachable_code)]
    {
        let _ = hwnd;
        false
    }
}

/// `exclude_from_capture` on each window; true only if all succeeded (Python's `protect_windows`).
pub fn protect_all(hwnds: &[isize]) -> bool {
    hwnds.iter().fold(true, |all, &h| exclude_from_capture(h) && all)
}

/// Never take focus and stay out of the taskbar / Alt+Tab (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).
pub fn no_activate(hwnd: isize) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
            SetWindowLongPtrW, SetWindowPos, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        };
        let h = HWND(hwnd as *mut core::ffi::c_void);
        let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let new = (style | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) as isize) & !(WS_EX_APPWINDOW.0 as isize);
        if new != style {
            SetWindowLongPtrW(h, GWL_EXSTYLE, new);
            let _ = SetWindowPos(
                h,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// Work area (screen minus taskbar) of the monitor at or nearest to a point, in physical pixels:
/// `(left, top, width, height)`. Off Windows: a 1920x1080 guess.
pub fn work_area_at(x: i32, y: i32) -> (i32, i32, i32, i32) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            let r = info.rcWork;
            return (r.left, r.top, r.right - r.left, r.bottom - r.top);
        }
    }
    let _ = (x, y);
    (0, 0, 1920, 1080)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_area_is_sane() {
        let (_, _, w, h) = work_area_at(0, 0);
        assert!(w > 100 && h > 100);
    }

    #[test]
    fn bad_hwnd_is_refused() {
        assert!(!exclude_from_capture(0));
    }
}
