//! system area: Windows-only helpers (port of helper/winutil.py, keepalive.py, the volume part of
//! audio.py and the crash log of main.py). Every function compiles on other systems and does nothing
//! harmful there.
//!
//! Deviations from contract.md (all additive):
//! - `keepalive::ensure` returns `bool` (whether the task was created); callers may ignore it.
//! - `window::work_area_at` returns `(left, top, width, height)` of the work area (physical px).
//! - Extra items: `foreground_window_title`, `set_startup`, `hold_mutex`, `mutex_exists`,
//!   `hold_running_mutex`, `keepalive::should_start`, `stop_old_python_alo`, `seconds_since_input`,
//!   `computer_name`, `window::protect_all`.

pub mod crash;
pub mod dpapi;
pub mod gate;
pub mod keepalive;
pub mod volume;
pub mod window;

#[allow(unused_imports)]
use std::path::{Path, PathBuf};

pub const RUNNING_MUTEX: &str = "Local\\AloRunning";
pub const SETUP_MUTEX: &str = "AloSetup";
pub const KEEP_ALIVE_TASK: &str = "Alo keep-alive";
/// CREATE_NO_WINDOW for child processes (schtasks, powershell, taskkill).
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
pub(crate) fn wide(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// "zh" when Windows itself is in Chinese, else "en".
pub fn windows_language() -> &'static str {
    #[cfg(windows)]
    {
        let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
        if id & 0x3FF == 0x04 {
            return "zh";
        }
    }
    #[cfg(target_os = "macos")]
    return crate::mac::language();
    #[allow(unreachable_code)]
    "en"
}

/// Title of the window in front (empty if none or not Windows).
pub fn foreground_window_title() -> String {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW};
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return String::new();
        }
        let len = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let n = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
        return String::from_utf16_lossy(&buf[..n.min(buf.len())]);
    }
    #[cfg(target_os = "macos")]
    return crate::mac::front_app_name();
    #[allow(unreachable_code)]
    String::new()
}

/// The PC's network name, as Python's `platform.node()` gives it (DNS host name).
pub fn computer_name() -> String {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::SystemInformation::{ComputerNamePhysicalDnsHostname, GetComputerNameExW};
        use windows::core::PWSTR;
        let mut size: u32 = 0;
        let _ = GetComputerNameExW(ComputerNamePhysicalDnsHostname, None, &mut size);
        if size > 0 {
            let mut buf = vec![0u16; size as usize + 1];
            let mut size2 = buf.len() as u32;
            if GetComputerNameExW(ComputerNamePhysicalDnsHostname, Some(PWSTR(buf.as_mut_ptr())), &mut size2).is_ok() {
                return String::from_utf16_lossy(&buf[..size2 as usize]);
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(n) = crate::mac::computer_name() {
        return n;
    }
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "PC".into())
}

/// Start Alo when she logs in: HKCU `...\CurrentVersion\Run`, value `Alo` (REG_SZ), set or deleted.
pub fn set_startup(enabled: bool, command: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Registry::*;
        use windows::core::PCWSTR;
        let sub = wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), KEY_SET_VALUE, &mut key).is_err() {
            return false;
        }
        let name = wide("Alo");
        let ok = if enabled {
            let value = wide(command);
            let bytes = std::slice::from_raw_parts(value.as_ptr() as *const u8, value.len() * 2);
            RegSetValueExW(key, PCWSTR(name.as_ptr()), Some(0), REG_SZ, Some(bytes)).is_ok()
        } else {
            let r = RegDeleteValueW(key, PCWSTR(name.as_ptr()));
            r.is_ok() || r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND
        };
        let _ = RegCloseKey(key);
        return ok;
    }
    #[allow(unreachable_code)]
    {
        let _ = (enabled, command);
        false
    }
}

/// A named mutex held for the life of the process (the handle is leaked on purpose).
pub fn hold_mutex(name: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::CreateMutexW;
        use windows::core::PCWSTR;
        let w = wide(name);
        return CreateMutexW(None, false, PCWSTR(w.as_ptr())).is_ok();
    }
    #[allow(unreachable_code)]
    {
        let _ = name;
        false
    }
}

/// Hold `Local\AloRunning` (the keep-alive check, old and new, looks for it).
pub fn hold_running_mutex() -> bool {
    hold_mutex(RUNNING_MUTEX)
}

pub fn mutex_exists(name: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};
        use windows::core::PCWSTR;
        let w = wide(name);
        if let Ok(h) = OpenMutexW(SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), false, PCWSTR(w.as_ptr())) {
            let _ = CloseHandle(h);
            return true;
        }
        return false;
    }
    #[allow(unreachable_code)]
    {
        let _ = name;
        false
    }
}

/// Seconds since the mouse or keyboard was last used (a very large number off Windows).
pub fn seconds_since_input() -> f64 {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::SystemInformation::GetTickCount;
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        if !GetLastInputInfo(&mut info).as_bool() {
            return 0.0;
        }
        return GetTickCount().wrapping_sub(info.dwTime) as f64 / 1000.0;
    }
    #[cfg(target_os = "macos")]
    return crate::mac::seconds_since_input();
    #[allow(unreachable_code)]
    1e9
}

/// Is this process (name, exe path, command line) a copy of the old Python Alo?
/// - `Alo.exe` built by PyInstaller: an `_internal` folder sits beside it, or it runs from the old
///   all-users install in Program Files.
/// - Python running the helper from source: `run_helper.pyw` or `-m helper` on its command line.
pub fn is_old_python_alo(name: &str, exe: &str, cmdline: &str, program_files: &[PathBuf]) -> bool {
    let name = name.to_ascii_lowercase();
    if name == "alo.exe" {
        if exe.is_empty() {
            return false;
        }
        let exe_l = exe.to_ascii_lowercase();
        if program_files
            .iter()
            .any(|p| exe_l.starts_with(&(p.join("Alo").to_string_lossy().to_ascii_lowercase() + "\\")))
        {
            return true;
        }
        return Path::new(exe).parent().map(|d| d.join("_internal").is_dir()).unwrap_or(false);
    }
    if name == "pythonw.exe" || name == "python.exe" {
        let c = cmdline.to_ascii_lowercase();
        return c.contains("run_helper.pyw") || c.contains("-m helper");
    }
    false
}

/// Stops copies of the old Python Alo (PyInstaller `Alo.exe`, or pythonw running the helper from source),
/// so the new app takes over on its first start. Returns whether anything was stopped. Blocking (runs
/// PowerShell once, a second or two): call it from a worker thread.
pub fn stop_old_python_alo() -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        let me = std::process::id();
        let pf: Vec<PathBuf> =
            ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(|v| std::env::var_os(v)).map(PathBuf::from).collect();
        let script = "Get-CimInstance Win32_Process -Filter \"Name='Alo.exe' or Name='pythonw.exe' or Name='python.exe'\" | \
                      ForEach-Object { [string]$_.ProcessId + '|' + $_.Name + '|' + $_.ExecutablePath + '|' + $_.CommandLine }";
        let out = match Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            Ok(o) => String::from_utf8_lossy(&o.stdout).into_owned(),
            Err(e) => {
                log::warn!("couldn't list old Alo copies: {e}");
                return false;
            }
        };
        let mut stopped = false;
        for line in out.lines() {
            let mut parts = line.splitn(4, '|');
            let (Some(pid), Some(name), exe, cmd) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            let Ok(pid) = pid.trim().parse::<u32>() else { continue };
            if pid == me || !is_old_python_alo(name.trim(), exe.unwrap_or("").trim(), cmd.unwrap_or(""), &pf) {
                continue;
            }
            log::info!("stopping the old Python Alo (pid {pid})");
            let ok = Command::new("taskkill.exe")
                .args(["/PID", &pid.to_string(), "/F"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            stopped |= ok;
        }
        if stopped {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        return stopped;
    }
    #[allow(unreachable_code)]
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_is_known() {
        assert!(matches!(windows_language(), "zh" | "en"));
    }

    #[test]
    #[cfg(windows)] // Windows paths (backslashes, Program Files)
    fn old_python_copies() {
        let pf = vec![PathBuf::from(r"C:\Program Files")];
        assert!(is_old_python_alo("Alo.exe", r"C:\Program Files\Alo\Alo.exe", "", &pf));
        assert!(is_old_python_alo("pythonw.exe", r"C:\x\pythonw.exe", r#""pythonw.exe" "C:\alo\run_helper.pyw""#, &pf));
        assert!(is_old_python_alo("python.exe", r"C:\x\python.exe", "python -m helper", &pf));
        assert!(!is_old_python_alo("python.exe", r"C:\x\python.exe", "python -m pytest", &pf));
        // a new-style Alo.exe without _internal beside it
        let dir = std::env::temp_dir().join(format!("alo-win-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Alo.exe");
        assert!(!is_old_python_alo("Alo.exe", exe.to_str().unwrap(), "", &pf));
        std::fs::create_dir_all(dir.join("_internal")).unwrap();
        assert!(is_old_python_alo("ALO.EXE", exe.to_str().unwrap(), "", &pf));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mutexes() {
        let name = format!("Local\\AloTest{}", std::process::id());
        assert!(!mutex_exists(&name));
        if cfg!(windows) {
            assert!(hold_mutex(&name));
            assert!(mutex_exists(&name));
        }
    }

    #[test]
    fn small_things_do_not_panic() {
        let _ = foreground_window_title();
        assert!(!computer_name().is_empty());
        assert!(seconds_since_input() >= 0.0);
    }
}
