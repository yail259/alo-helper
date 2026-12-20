//! The "Alo keep-alive" scheduled task (per user, every 5 minutes, no admin) and the cheap check the
//! task runs (`Alo.exe --keep-alive`). Same task name and XML as the Python app, so creating it here
//! replaces the old task and points it at the new exe.

use std::path::Path;

/// An update that started this recently may still be installing.
pub const UPDATE_GRACE_SECS: u64 = 30 * 60;

const TASK_XML: &str = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts Alo again if it ever stops. Does nothing while Alo is running.</Description></RegistrationInfo>
  <Triggers>
    <TimeTrigger><StartBoundary>2026-01-01T00:00:00</StartBoundary><Enabled>true</Enabled>
      <Repetition><Interval>PT5M</Interval><StopAtDurationEnd>false</StopAtDurationEnd></Repetition></TimeTrigger>
  </Triggers>
  <Principals><Principal id="Author"><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <StartWhenAvailable>true</StartWhenAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <Enabled>true</Enabled><Hidden>true</Hidden>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--keep-alive</Arguments></Exec></Actions>
</Task>"#;

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The task XML for this exe (as Python's `xml.sax.saxutils.escape`).
pub fn task_xml(exe: &Path) -> String {
    TASK_XML.replace("{exe}", &xml_escape(&exe.to_string_lossy()))
}

/// Create (or replace) the keep-alive task so it starts `exe --keep-alive` every 5 minutes.
/// Blocking (schtasks, up to ~20 s): call from a worker thread. Returns success.
pub fn ensure(exe: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let path = std::env::temp_dir().join(format!("alo-keep-alive-{}.xml", std::process::id()));
        // UTF-16 LE with a BOM, as Python's encoding="utf-16" writes it.
        let mut bytes = vec![0xFF, 0xFE];
        for u in task_xml(exe).encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        if let Err(e) = std::fs::write(&path, bytes) {
            log::warn!("keep-alive task failed: {e}");
            return false;
        }
        let out = std::process::Command::new("schtasks.exe")
            .args(["/Create", "/F", "/TN", super::KEEP_ALIVE_TASK, "/XML"])
            .arg(&path)
            .creation_flags(super::CREATE_NO_WINDOW)
            .output();
        let _ = std::fs::remove_file(&path);
        return match out {
            Ok(o) if o.status.success() => {
                log::info!("keep-alive task ready");
                true
            }
            Ok(o) => {
                let err = String::from_utf8_lossy(&o.stderr);
                log::info!("keep-alive task failed: {}", err.chars().take(200).collect::<String>());
                false
            }
            Err(e) => {
                log::warn!("keep-alive task failed: {e}");
                false
            }
        };
    }
    // the Mac: a login item that also restarts Alo if it ever stops by itself
    #[cfg(target_os = "macos")]
    {
        let ok = crate::mac::set_startup(true, exe);
        log::info!("login item {}", if ok { "ready" } else { "failed" });
        return ok;
    }
    #[allow(unreachable_code)]
    {
        let _ = exe;
        false
    }
}

/// The `--keep-alive` check: start only if Alo isn't running, no installer is running and no update
/// started in the last 30 minutes. Cheap: no UI, no models.
pub fn should_start() -> bool {
    if crate::paths::is_off() {
        return false;
    }
    if super::mutex_exists(super::RUNNING_MUTEX)
        || super::mutex_exists(super::SETUP_MUTEX)
        || super::mutex_exists(&format!("Global\\{}", super::SETUP_MUTEX))
    {
        return false;
    }
    !update_in_progress(&crate::paths::data_dir().join("updating"))
}

/// True if the `updating` marker exists and is younger than the grace period.
pub fn update_in_progress(marker: &Path) -> bool {
    std::fs::metadata(marker)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map(|age| age.as_secs() < UPDATE_GRACE_SECS)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_points_at_the_exe() {
        let x = task_xml(Path::new(r"C:\Users\A&B\AppData\Local\Programs\Alo\Alo.exe"));
        assert!(x.contains(r"<Command>C:\Users\A&amp;B\AppData\Local\Programs\Alo\Alo.exe</Command>"));
        assert!(x.contains("<Arguments>--keep-alive</Arguments>"));
        assert!(x.contains("<Interval>PT5M</Interval>"));
    }

    #[test]
    fn update_marker_grace() {
        let p = std::env::temp_dir().join(format!("alo-updating-test-{}", std::process::id()));
        let _ = std::fs::remove_file(&p);
        assert!(!update_in_progress(&p));
        std::fs::write(&p, "0.2.1").unwrap();
        assert!(update_in_progress(&p));
        let _ = std::fs::remove_file(&p);
    }
}
