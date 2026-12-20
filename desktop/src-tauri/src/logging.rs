//! system area: the debug log. A `log` crate backend writing `%APPDATA%\Alo\helper-debug.log` in the
//! Python line format (`2026-12-14 00:49:32,600 INFO alo_lib::hotkey: ...`; the logger name is the Rust
//! module path), rotating at 2 MB with 3 backups (`.1` .. `.3`), plus stderr in debug builds.
//!
//! Levels: INFO for Alo's own modules, WARNING for other crates (hyper, rustls, tungstenite, tao...).
//! `ALO_LOG=debug` (or trace) raises Alo's own level. Secrets are masked before writing: bearer tokens,
//! `x-api-key` values, `sk-...` keys and JSON `"token"` / `"password"` values.

use log::{Level, LevelFilter, Log, Metadata, Record};
use parking_lot::Mutex;
use regex::Regex;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
pub const BACKUPS: usize = 3;

struct Sink {
    path: PathBuf,
    file: Option<File>,
    size: u64,
}

impl Sink {
    fn open(path: PathBuf) -> Self {
        let file = OpenOptions::new().create(true).append(true).open(&path).ok();
        let size = file.as_ref().and_then(|f| f.metadata().ok()).map(|m| m.len()).unwrap_or(0);
        Sink { path, file, size }
    }

    fn write(&mut self, line: &str) {
        if self.size + line.len() as u64 > MAX_BYTES {
            self.rotate();
        }
        if let Some(f) = self.file.as_mut() {
            if f.write_all(line.as_bytes()).is_ok() {
                self.size += line.len() as u64;
            }
        }
    }

    fn rotate(&mut self) {
        self.file = None; // close before renaming (Windows)
        rotate_files(&self.path, BACKUPS);
        *self = Sink::open(self.path.clone());
        // if the rename failed (another process holds the file), keep appending rather than looping
        if self.size + 1 > MAX_BYTES {
            self.size = 0;
        }
    }
}

/// helper-debug.log -> .1 -> .2 -> .3 (the oldest is dropped). Errors are ignored.
fn rotate_files(path: &Path, backups: usize) {
    let numbered = |n: usize| {
        let mut s = path.as_os_str().to_owned();
        s.push(format!(".{n}"));
        PathBuf::from(s)
    };
    let _ = std::fs::remove_file(numbered(backups));
    for n in (1..backups).rev() {
        let _ = std::fs::rename(numbered(n), numbered(n + 1));
    }
    let _ = std::fs::rename(path, numbered(1));
}

struct AloLogger {
    sink: Mutex<Sink>,
    own_level: LevelFilter,
}

fn level_name(l: Level) -> &'static str {
    match l {
        Level::Error => "ERROR",
        Level::Warn => "WARNING",
        Level::Info => "INFO",
        Level::Debug => "DEBUG",
        Level::Trace => "TRACE",
    }
}

fn is_own(target: &str) -> bool {
    target.starts_with("alo_lib") || target.starts_with("alo")
}

static SECRETS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    vec![
        (Regex::new(r"(?i)(bearer\s+)[A-Za-z0-9._~+/=-]{6,}").unwrap(), "${1}***"),
        (Regex::new(r"(?i)(x-api-key\W{1,4})[A-Za-z0-9._~+/=-]{6,}").unwrap(), "${1}***"),
        (Regex::new(r"sk-[A-Za-z0-9_-]{8,}").unwrap(), "sk-***"),
        (Regex::new(r#"(?i)("(?:token|password|rustdesk_password|api_key)"\s*:\s*")[^"]*""#).unwrap(), "${1}***\""),
    ]
});

/// Mask anything that looks like a secret.
pub fn redact(text: &str) -> String {
    let mut out = text.to_owned();
    for (re, with) in SECRETS.iter() {
        if re.is_match(&out) {
            out = re.replace_all(&out, *with).into_owned();
        }
    }
    out
}

/// One log line, Python format.
pub fn format_line(now: chrono::DateTime<chrono::Local>, level: Level, target: &str, msg: &str) -> String {
    format!("{} {} {}: {}\n", now.format("%Y-%m-%d %H:%M:%S,%3f"), level_name(level), target, redact(msg))
}

impl Log for AloLogger {
    fn enabled(&self, m: &Metadata) -> bool {
        if is_own(m.target()) { m.level() <= self.own_level } else { m.level() <= Level::Warn }
    }

    fn log(&self, r: &Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let line = format_line(chrono::Local::now(), r.level(), r.target(), &r.args().to_string());
        if cfg!(debug_assertions) {
            eprint!("{line}");
        }
        self.sink.lock().write(&line);
    }

    fn flush(&self) {
        if let Some(f) = self.sink.lock().file.as_mut() {
            let _ = f.flush();
        }
    }
}

/// Start logging to helper-debug.log (call once, first thing; later calls do nothing).
pub fn init() {
    init_at(crate::paths::log_file());
}

/// Same, to a chosen file.
pub fn init_at(path: PathBuf) {
    let own_level = match std::env::var("ALO_LOG").unwrap_or_default().to_lowercase().as_str() {
        "trace" => LevelFilter::Trace,
        "debug" => LevelFilter::Debug,
        "warn" | "warning" => LevelFilter::Warn,
        "error" => LevelFilter::Error,
        _ => LevelFilter::Info,
    };
    let logger = AloLogger { sink: Mutex::new(Sink::open(path)), own_level };
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(own_level.max(LevelFilter::Warn));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn python_line_format() {
        let t = chrono::Local.with_ymd_and_hms(2026, 12, 14, 0, 49, 32).unwrap() + chrono::Duration::milliseconds(600);
        assert_eq!(
            format_line(t, Level::Info, "alo_lib::hotkey", "help key: rctrl"),
            "2026-12-14 00:49:32,600 INFO alo_lib::hotkey: help key: rctrl\n"
        );
        assert!(format_line(t, Level::Warn, "x", "y").contains(" WARNING x: y"));
    }

    #[test]
    fn secrets_are_masked() {
        assert_eq!(redact("Authorization: Bearer abcdefghijklmnop"), "Authorization: Bearer ***");
        assert_eq!(redact(r#"{"token": "abc123", "match_code": "123456"}"#), r#"{"token": "***", "match_code": "123456"}"#);
        assert_eq!(redact("key sk-ant-api03-xxxxxxxxxxxx"), "key sk-***");
        assert_eq!(redact("nothing here"), "nothing here");
    }

    #[test]
    fn rotation() {
        let d = std::env::temp_dir().join(format!("alo-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("helper-debug.log");
        let mut s = Sink::open(p.clone());
        let line = "x".repeat(1000) + "\n";
        for _ in 0..(MAX_BYTES as usize / 1001 * 5) {
            s.write(&line);
        }
        drop(s);
        assert!(p.exists());
        assert!(d.join("helper-debug.log.1").exists());
        assert!(d.join("helper-debug.log.3").exists());
        assert!(!d.join("helper-debug.log.4").exists());
        assert!(std::fs::metadata(&p).unwrap().len() <= MAX_BYTES);
        let _ = std::fs::remove_dir_all(&d);
    }
}
