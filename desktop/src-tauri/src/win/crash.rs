//! Crash log (controller.md §11). `install()` (call right after `logging::init()`):
//! 1. If `crash.log` from the last run is non-empty, log `Alo crashed last time:\n<last 6000 chars>` at
//!    ERROR into the debug log, then start a fresh crash.log. A `crash.dmp` from last time is kept as
//!    `crash-prev.dmp`.
//! 2. A panic hook appends the panic message, thread, location and a backtrace to crash.log (and the
//!    debug log), then runs the previous hook.
//! 3. `SetUnhandledExceptionFilter`: a native crash writes `crash.dmp` (MiniDumpWriteDump) and one line
//!    to crash.log, then the process ends quietly (no Windows error box for her; the keep-alive task
//!    starts Alo again within 5 minutes).

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

static CRASH_LOG: OnceLock<PathBuf> = OnceLock::new();

fn crash_log() -> PathBuf {
    CRASH_LOG.get_or_init(|| crate::paths::data_dir().join("crash.log")).clone()
}

/// The last `max` characters of a text (on a char boundary).
pub fn tail(text: &str, max: usize) -> &str {
    let n = text.chars().count();
    if n <= max {
        return text;
    }
    let skip = n - max;
    let (i, _) = text.char_indices().nth(skip).unwrap_or((0, ' '));
    &text[i..]
}

/// What a crash report sends: Alo's version and the one line saying where it failed. Nothing from
/// her screen or questions; her home folder is written as `~`.
pub fn report_line(crash_text: &str) -> Option<String> {
    let line = crash_text.lines().find(|l| l.contains("panic in thread") || l.contains("native crash"))?;
    // drop the leading "YYYY-MM-DD HH:MM:SS "
    let line = line.splitn(3, ' ').nth(2).unwrap_or(line);
    let mut line = line.to_owned();
    if let Some(home) = dirs::home_dir() {
        let home = home.to_string_lossy().into_owned();
        line = line.replace(&home, "~").replace(&home.replace('\\', "/"), "~");
    }
    Some(line.chars().take(300).collect())
}

fn report_path() -> PathBuf {
    crate::paths::data_dir().join("crash-report.json")
}

fn save_report(crash_text: &str) {
    if let Some(line) = report_line(crash_text) {
        let body = serde_json::json!({ "line": line, "version": crate::updater::current_version() });
        let _ = std::fs::write(report_path(), body.to_string());
    }
}

/// A crash report from last time that hasn't reached the server yet.
pub fn pending_report() -> Option<serde_json::Value> {
    serde_json::from_str(&std::fs::read_to_string(report_path()).ok()?).ok()
}

pub fn clear_report() {
    let _ = std::fs::remove_file(report_path());
}

fn append(line: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crash_log()) {
        let _ = f.write_all(line.as_bytes());
        let _ = f.flush();
    }
}

pub fn install() {
    static ONCE: OnceLock<()> = OnceLock::new();
    if ONCE.set(()).is_err() {
        return;
    }
    let path = crash_log();
    match std::fs::read(&path) {
        Ok(bytes) if !bytes.iter().all(|b| b.is_ascii_whitespace()) => {
            let text = String::from_utf8_lossy(&bytes);
            log::error!("Alo crashed last time:\n{}", tail(&text, 6000));
            save_report(&text);
        }
        _ => {}
    }
    let dmp = path.with_file_name("crash.dmp");
    if dmp.exists() {
        let _ = std::fs::rename(&dmp, path.with_file_name("crash-prev.dmp"));
    }
    if let Err(e) = std::fs::write(&path, b"") {
        log::warn!("couldn't set up the crash log: {e}");
    }

    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed").to_owned();
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_owned()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic".to_owned()
        };
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let bt = std::backtrace::Backtrace::force_capture();
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        append(&format!("{now} panic in thread '{name}' at {place}: {msg}\n{bt}\n"));
        log::error!("panic in thread '{name}' at {place}: {msg}");
        previous(info);
    }));

    #[cfg(windows)]
    native::install(&path);
}

#[cfg(windows)]
mod native {
    use std::path::Path;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::{CloseHandle, GENERIC_WRITE};
    use windows::Win32::Storage::FileSystem::{CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_MODE};
    use windows::Win32::System::Diagnostics::Debug::{
        EXCEPTION_POINTERS, MINIDUMP_EXCEPTION_INFORMATION, MINIDUMP_TYPE, MiniDumpNormal, MiniDumpWithThreadInfo,
        MiniDumpWriteDump, SetUnhandledExceptionFilter,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId};
    use windows::core::PCWSTR;

    static DMP: OnceLock<Vec<u16>> = OnceLock::new();

    pub fn install(crash_log: &Path) {
        let dmp = crash_log.with_file_name("crash.dmp");
        let _ = DMP.set(super::super::wide(&dmp.to_string_lossy()));
        unsafe {
            SetUnhandledExceptionFilter(Some(filter));
        }
    }

    unsafe extern "system" fn filter(ep: *const EXCEPTION_POINTERS) -> i32 {
        let (code, addr) = unsafe {
            if !ep.is_null() && !(*ep).ExceptionRecord.is_null() {
                let r = &*(*ep).ExceptionRecord;
                (r.ExceptionCode.0 as u32, r.ExceptionAddress as usize)
            } else {
                (0, 0)
            }
        };
        let mut wrote = false;
        if let Some(path) = DMP.get() {
            unsafe {
                if let Ok(file) = CreateFileW(
                    PCWSTR(path.as_ptr()),
                    GENERIC_WRITE.0,
                    FILE_SHARE_MODE(0),
                    None,
                    CREATE_ALWAYS,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                ) {
                    let info = MINIDUMP_EXCEPTION_INFORMATION {
                        ThreadId: GetCurrentThreadId(),
                        ExceptionPointers: ep as *mut EXCEPTION_POINTERS,
                        ClientPointers: false.into(),
                    };
                    wrote = MiniDumpWriteDump(
                        GetCurrentProcess(),
                        GetCurrentProcessId(),
                        file,
                        MINIDUMP_TYPE(MiniDumpNormal.0 | MiniDumpWithThreadInfo.0),
                        Some(&info),
                        None,
                        None,
                    )
                    .is_ok();
                    let _ = CloseHandle(file);
                }
            }
        }
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        super::append(&format!(
            "{now} native crash: exception 0x{code:08X} at 0x{addr:X}; minidump {}\n",
            if wrote { "written to crash.dmp" } else { "not written" }
        ));
        1 // EXCEPTION_EXECUTE_HANDLER: end quietly, no error box
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_keeps_the_end() {
        assert_eq!(tail("abcdef", 3), "def");
        assert_eq!(tail("ab", 3), "ab");
        assert_eq!(tail("阿洛你好", 2), "你好");
    }
}

#[cfg(test)]
mod report_tests {
    #[test]
    fn one_line_without_the_time_or_her_folder() {
        let home = dirs::home_dir().unwrap().to_string_lossy().into_owned();
        let text = format!("2026-12-21 10:00:00 panic in thread 'main' at src\\lib.rs:9: can't open {home}\\x\nstack backtrace:\n  0: foo\n");
        let line = super::report_line(&text).unwrap();
        assert_eq!(line, "panic in thread 'main' at src\\lib.rs:9: can't open ~\\x");
        assert_eq!(super::report_line("   \n"), None);
        assert!(super::report_line("2026-12-21 10:00:00 native crash: exception 0xC0000005 at 0x1; minidump not written").unwrap().starts_with("native crash"));
    }
}
