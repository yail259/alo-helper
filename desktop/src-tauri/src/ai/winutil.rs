//! Small Win32 helpers this area needs (foreground title, ShellExecute, raw wheel, cursor).
//! Non-Windows builds get harmless stand-ins so the crate compiles.

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    };
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowTextW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNORMAL,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    pub fn foreground_window_title() -> String {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return String::new();
            }
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(hwnd, &mut buf);
            if n <= 0 {
                return String::new();
            }
            String::from_utf16_lossy(&buf[..n as usize])
        }
    }

    pub fn shell_open(target: &str) -> bool {
        let file = HSTRING::from(target);
        let r = unsafe { ShellExecuteW(None, w!("open"), &file, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
        // ShellExecute returns a value > 32 on success
        (r.0 as isize) > 32
    }

    /// One wheel event with the raw `mouseData` (pyautogui sent `scroll(n)` as mouseData = n).
    pub fn wheel(amount: i32) -> bool {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: amount as u32, dwFlags: MOUSEEVENTF_WHEEL, time: 0, dwExtraInfo: 0 },
            },
        };
        unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) == 1 }
    }

    pub fn cursor_pos() -> Option<(i32, i32)> {
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p).ok().map(|_| (p.x, p.y)) }
    }

    pub fn primary_size() -> (i32, i32) {
        unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    pub fn foreground_window_title() -> String {
        crate::mac::front_app_name()
    }
    pub fn shell_open(target: &str) -> bool {
        crate::mac::open(target)
    }
    pub fn wheel(_amount: i32) -> bool {
        false
    }
    pub fn cursor_pos() -> Option<(i32, i32)> {
        None
    }
    pub fn primary_size() -> (i32, i32) {
        crate::mac::primary_size()
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    pub fn foreground_window_title() -> String {
        String::new()
    }
    pub fn shell_open(_target: &str) -> bool {
        false
    }
    pub fn wheel(_amount: i32) -> bool {
        false
    }
    pub fn cursor_pos() -> Option<(i32, i32)> {
        None
    }
    pub fn primary_size() -> (i32, i32) {
        (0, 0)
    }
}

pub use imp::*;

/// pyautogui's FAILSAFE: the mouse slammed into a corner of the primary screen aborts the action.
pub fn in_failsafe_corner() -> bool {
    let (w, h) = primary_size();
    match cursor_pos() {
        Some((x, y)) if w > 0 && h > 0 => [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)].contains(&(x, y)),
        _ => false,
    }
}
