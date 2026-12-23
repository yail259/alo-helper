//! Remote help's switch (rustdesk/gate.ps1). RustDesk is off, and Alo, which has no administrator rights,
//! can only ask Windows to run two fixed tasks: "open" (RustDesk on, with a new password for this visit)
//! and "close" (off again). The password comes back in a file only this person and administrators can read.

use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, Instant};

const GATE: &str = r"C:\Program Files\Alo Remote Help\gate.ps1";
const SESSION: &str = r"C:\ProgramData\Alo\help.json";
/// RustDesk can take most of a minute to start on an old PC.
const OPEN_LIMIT: Duration = Duration::from_secs(100);

/// Is remote help set up on this PC?
pub fn available() -> bool {
    cfg!(windows) && Path::new(GATE).exists()
}

#[cfg(windows)]
fn quiet(program: &str, args: &[&str]) -> Option<std::process::Output> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new(program).args(args).creation_flags(super::CREATE_NO_WINDOW).output().ok()
}
#[cfg(not(windows))]
fn quiet(_: &str, _: &[&str]) -> Option<std::process::Output> {
    None
}

fn run_task(what: &str) -> bool {
    let ok = quiet("schtasks.exe", &["/Run", "/TN", &format!("Alo remote help {what}")]).is_some_and(|o| o.status.success());
    if !ok {
        log::warn!("remote help: Windows didn't run the {what} task");
    }
    ok
}

/// Is RustDesk's service running? (4 = running, whatever the Windows language)
pub fn is_on() -> bool {
    quiet("sc.exe", &["query", "RustDesk"]).is_some_and(|o| service_running(&String::from_utf8_lossy(&o.stdout)))
}

fn service_running(text: &str) -> bool {
    text.lines().any(|l| l.split_once(':').is_some_and(|(k, v)| !k.contains("TYPE") && v.trim_start().starts_with("4 ") ))
}

/// Switch RustDesk off and wait until it is. Blocking, up to 30 s. True once it's off.
pub fn close() -> bool {
    if !available() {
        return true;
    }
    run_task("close");
    let until = Instant::now() + Duration::from_secs(30);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(700));
        if !is_on() {
            return true;
        }
    }
    log::warn!("remote help: RustDesk is still running");
    false
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// This visit's (ID, password) from the hand-over file; None while it isn't there or is an earlier visit's.
fn read_session(text: &str, since: i64) -> Option<Result<(String, String)>> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    if v.get("at").and_then(Value::as_i64)? < since {
        return None;
    }
    if let Some(e) = v.get("error").and_then(Value::as_str) {
        return Some(Err(anyhow!("{e}")));
    }
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    let (id, password) = (s("id"), s("password"));
    (!id.is_empty() && !password.is_empty()).then_some(Ok((id, password)))
}

/// Switch RustDesk on for one visit. Blocking, up to 100 s. `cancelled` stops the wait.
pub fn open(cancelled: impl Fn() -> bool) -> Result<(String, String)> {
    if !available() {
        bail!("remote help isn't set up");
    }
    if is_on() {
        close();
        std::thread::sleep(Duration::from_secs(3)); // the earlier visit's task notices and ends
    }
    let since = now() - 1;
    if !run_task("open") {
        bail!("Windows didn't start remote help");
    }
    let until = Instant::now() + OPEN_LIMIT;
    while Instant::now() < until && !cancelled() {
        std::thread::sleep(Duration::from_millis(400));
        if let Some(r) = std::fs::read_to_string(SESSION).ok().and_then(|t| read_session(&t, since)) {
            return r;
        }
    }
    close();
    bail!("RustDesk took too long to start")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hand_over_file() {
        let ok = r#"{"id":"123456789","password":"pw","at":1000}"#;
        assert_eq!(read_session(ok, 999).unwrap().unwrap(), ("123456789".into(), "pw".into()));
        assert!(read_session(ok, 1001).is_none(), "an earlier visit's");
        assert!(read_session(r#"{"id":"1","at":1000}"#, 999).is_none());
        assert!(read_session("{", 0).is_none(), "half written");
        assert!(read_session(r#"{"error":"no ID","at":1000}"#, 999).unwrap().is_err());
    }

    #[test]
    fn service_state() {
        let text = |n: &str| format!("\r\nSERVICE_NAME: RustDesk\r\n        TYPE               : 10  WIN32_OWN_PROCESS\r\n        STATE              : {n}\r\n        WIN32_EXIT_CODE    : 0  (0x0)\r\n");
        assert!(service_running(&text("4  RUNNING")));
        assert!(!service_running(&text("1  STOPPED")));
        assert!(!service_running("[SC] EnumQueryServicesStatus:OpenService FAILED 1060:"));
    }
}
