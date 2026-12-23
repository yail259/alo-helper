//! system area: self-update (port of helper/updater.py; controller.md §8).
//!
//! `check()` reads `<server>/download/latest.json`; when a newer version is out (and wasn't tried in the
//! last 24 h) it downloads `update.file` to `%APPDATA%\Alo\updates`, checks its SHA-256 and returns it
//! (the update is also kept as "pending"). `install()` writes `updates/tried.json` and the `updating`
//! marker and starts the installer detached; the installer closes Alo, swaps the files and starts it.
//!
//! `start(is_busy)` runs the Python schedule on its own thread: first check after 3 min, then every 6 h;
//! while an update is pending, every 60 s install it if Alo isn't busy and nobody touched the mouse or
//! keyboard for 4 min.
//!
//! Fixes / deviations:
//! - Bug 4: quiet hours and pause no longer block updates. `is_busy` must mean "in use right now"
//!   (session, listening, speaking, voice setup, a card on screen), NOT quiet hours.
//! - Bug 5: checks never overlap (one check at a time; `check()` returns the pending update instead of
//!   downloading again). `check_now()` is the guarded version for the family's "update" command.
//! - `current_version()` = `version.json` beside the exe, else the crate version.
//! - latest.json must be signed (Ed25519, `signature`): the key lives on the publisher's own computer, never
//!   on the server, so someone who breaks into the server still can't put a program on every PC.
//! - Installer arguments are ours, never the server's: `msiexec /i <file> /qn /norestart` for an `.msi`; else `/S` (this app's NSIS
//!   installer; the Python app's Inno installer is never installed by this updater).
//! - `start()` does nothing in debug builds unless `ALO_UPDATE_DEV=1`.

use parking_lot::Mutex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const FIRST_CHECK: Duration = Duration::from_secs(180);
pub const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
pub const IDLE_POLL: Duration = Duration::from_secs(60);
pub const AWAY_SECONDS: f64 = 240.0;
pub const RETRY_AFTER_SECS: f64 = 86_400.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    pub version: String,
    /// The downloaded, checked installer.
    pub path: PathBuf,
    /// Arguments for the installer (`{log}` already filled in).
    pub args: Vec<String>,
}

/// Who may publish updates: the public half of the key `installer/publish.py` signs with. Building your
/// own Alo? Set ALO_UPDATE_PUBKEY (64 hex digits) when you build.
const PUBLISHER: &str = match option_env!("ALO_UPDATE_PUBKEY") {
    Some(k) => k,
    None => "d107c86921708a770d1089396f5c54376add3f87ea849e28da3e876d82fa848b",
};

/// What is signed: the channel, version, file and checksum together, so none can be swapped.
fn signed_text(channel: &str, version: &str, file: &str, sha256: &str) -> String {
    format!("alo-update-v1\n{channel}\n{version}\n{file}\n{sha256}")
}

/// Did the publisher sign this latest.json?
pub fn signature_ok(latest: &Value, channel: &str, public_key: &str) -> bool {
    let s = |p: &str| latest.pointer(p).and_then(Value::as_str).unwrap_or("");
    let (Ok(key), Ok(sig)) = (hex::decode(public_key), hex::decode(s("/signature"))) else { return false };
    let text = signed_text(channel, s("/version"), s("/update/file"), s("/update/sha256"));
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(text.as_bytes(), &sig).is_ok()
}

static BUSY: AtomicBool = AtomicBool::new(false);
static PENDING: Mutex<Option<Update>> = Mutex::new(None);

/// The version this copy is: `version.json` beside the exe (`{"version": "0.2.N"}`), else the crate's.
static APP_VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The build's version as Tauri knows it (CI stamps it with `--config`; the crate stays 0.2.0).
pub fn set_app_version(v: String) {
    let _ = APP_VERSION.set(v);
}

pub fn current_version() -> String {
    version_in(&crate::paths::app_dir())
        .or_else(|| APP_VERSION.get().cloned())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

fn version_in(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("version.json")).ok()?;
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    v.get("version")?.as_str().map(str::to_owned)
}

fn parts(v: &str) -> Vec<u64> {
    let p: Result<Vec<u64>, _> = v.trim().split('.').map(str::parse).collect();
    p.unwrap_or_else(|_| vec![0])
}

/// Is `candidate` newer than `current`? (dot-separated numbers; unparsable counts as 0)
pub fn newer(candidate: &str, current: &str) -> bool {
    parts(candidate) > parts(current)
}

pub fn updates_dir() -> PathBuf {
    crate::paths::data_dir().join("updates")
}

/// The update waiting to be installed, if any.
pub fn pending() -> Option<Update> {
    PENDING.lock().clone()
}

fn now_secs() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn recently_tried(folder: &Path, version: &str, now: f64) -> bool {
    let Ok(text) = std::fs::read_to_string(folder.join("tried.json")) else { return false };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return false };
    v.get("version").and_then(Value::as_str) == Some(version)
        && now - v.get("at").and_then(Value::as_f64).unwrap_or(0.0) < RETRY_AFTER_SECS
}

fn remember_try(folder: &Path, version: &str) {
    let _ = std::fs::create_dir_all(folder);
    let _ = std::fs::write(folder.join("tried.json"), serde_json::json!({"version": version, "at": now_secs()}).to_string());
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// Installer arguments for an update file (see the module notes).
pub fn installer_args(file: &str, log_path: &Path) -> Vec<String> {
    let log = log_path.to_string_lossy().to_string();
    if file.to_ascii_lowercase().ends_with(".msi") {
        return vec!["/qn".into(), "/norestart".into(), "/l*v".into(), log];
    }
    vec!["/S".into()]
}

/// What to do with a latest.json: Some((version, update object)) if it should be fetched.
pub fn wanted(latest: &Value, current: &str, folder: &Path, now: f64) -> Option<(String, Value)> {
    let version = latest.get("version").and_then(Value::as_str).unwrap_or("").to_owned();
    let update = latest.get("update").cloned().unwrap_or(Value::Null);
    let file = update.get("file").and_then(Value::as_str).unwrap_or("");
    if !newer(&version, current) || file.is_empty() || file.contains(['/', '\\']) || recently_tried(folder, &version, now) {
        return None;
    }
    Some((version, update))
}

/// The update channel: Windows and the Mac have their own builds (and version numbers).
pub const LATEST: &str = if cfg!(target_os = "macos") { "latest-mac.json" } else { "latest.json" };

async fn fetch(server: &str, folder: &Path, current: &str) -> anyhow::Result<Option<Update>> {
    let client = reqwest::Client::builder().user_agent(crate::remote::USER_AGENT).build()?;
    let latest: Value = client
        .get(format!("{server}/download/{LATEST}"))
        .timeout(Duration::from_secs(30))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let Some((version, update)) = wanted(&latest, current, folder, now_secs()) else { return Ok(None) };
    if !signature_ok(&latest, LATEST, PUBLISHER) {
        anyhow::bail!("update {version} isn't signed by Alo's publisher: ignored");
    }
    let file = update["file"].as_str().unwrap_or_default().to_owned();
    let want_sha = update.get("sha256").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    if want_sha.is_empty() {
        anyhow::bail!("update {version} has no checksum");
    }
    std::fs::create_dir_all(folder)?;
    if let Ok(rd) = std::fs::read_dir(folder) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("Alo-Update-") && name != file && (name.ends_with(".exe") || name.ends_with(".msi") || name.ends_with(".tar.gz")) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let target = folder.join(&file);
    let reuse = target.exists() && sha256_file(&target).map(|s| s == want_sha).unwrap_or(false);
    if !reuse {
        let part = target.with_extension("part");
        let mut resp = client
            .get(format!("{server}/download/{file}"))
            .timeout(Duration::from_secs(120))
            .send()
            .await?
            .error_for_status()?;
        {
            use std::io::Write;
            let mut out = std::fs::File::create(&part)?;
            while let Some(chunk) = resp.chunk().await? {
                out.write_all(&chunk)?;
            }
            out.sync_all()?;
        }
        if sha256_file(&part)? != want_sha {
            let _ = std::fs::remove_file(&part);
            anyhow::bail!("update {version} didn't match its checksum");
        }
        std::fs::rename(&part, &target)?;
    }
    log::info!("update {version} downloaded");
    let args = installer_args(&file, &folder.join("install.log"));
    Ok(Some(Update { version, path: target, args }))
}

/// Look for a newer version and download it. Returns the pending update (already downloaded or just
/// now), or None (nothing new, offline, a check already running, or a bad download: logged).
pub async fn check() -> Option<Update> {
    if let Some(p) = pending() {
        return Some(p);
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return None;
    }
    let server = crate::remote::Remote::server_url();
    let r = fetch(&server, &updates_dir(), &current_version()).await;
    BUSY.store(false, Ordering::SeqCst);
    match r {
        Ok(Some(u)) => {
            *PENDING.lock() = Some(u.clone());
            Some(u)
        }
        Ok(None) => None,
        Err(e) => {
            log::warn!("update check failed: {e}");
            None
        }
    }
}

/// A guarded check on a background thread (the family's "update" command, Settings' button).
pub fn check_now() {
    let _ = std::thread::Builder::new().name("update-check".into()).spawn(|| {
        crate::remote::block_on(check());
    });
}

/// Start the installer (detached) and return; the installer stops Alo, so the app should be ready to
/// exit. Writes `updates/tried.json` and the `updating` marker first.
pub fn install(u: Update) -> anyhow::Result<()> {
    let folder = u.path.parent().map(Path::to_path_buf).unwrap_or_else(updates_dir);
    remember_try(&folder, &u.version);
    *PENDING.lock() = None;
    log::info!("installing update {}", u.version);
    let _ = std::fs::write(crate::paths::data_dir().join("updating"), &u.version);
    #[cfg(target_os = "macos")]
    return install_mac(&u);
    #[allow(unreachable_code)]
    let is_msi = u.path.extension().map(|e| e.eq_ignore_ascii_case("msi")).unwrap_or(false);
    let mut cmd = if is_msi {
        let mut c = std::process::Command::new("msiexec.exe");
        c.arg("/i").arg(&u.path);
        c
    } else {
        std::process::Command::new(&u.path)
    };
    cmd.args(&u.args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0008 | 0x0000_0200); // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    }
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    cmd.spawn()?;
    Ok(())
}

/// The Mac: a small detached script unpacks the new Alo.app, stops this one, swaps the bundle in place
/// (putting the old one back if the swap fails) and opens it again.
#[cfg(target_os = "macos")]
fn install_mac(u: &Update) -> anyhow::Result<()> {
    let app = crate::mac::app_bundle().ok_or_else(|| anyhow::anyhow!("not running from an Alo.app"))?;
    let script = mac_install_script(std::process::id(), &app, &u.path);
    let path = u.path.with_extension("sh");
    std::fs::write(&path, script)?;
    std::process::Command::new("/bin/sh")
        .arg(&path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    Ok(())
}

/// The swap script (pure, so it can be tested anywhere). Paths are single-quoted for the shell.
pub fn mac_install_script(pid: u32, app: &Path, archive: &Path) -> String {
    let q = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', "'\\''"));
    let (app, archive) = (q(app), q(archive));
    format!(
        r#"#!/bin/sh
APP={app}
TMP=$(/usr/bin/mktemp -d)
/usr/bin/tar -xzf {archive} -C "$TMP" || exit 1
[ -x "$TMP/Alo.app/Contents/MacOS/Alo" ] || exit 1
kill {pid} 2>/dev/null
i=0
while kill -0 {pid} 2>/dev/null && [ $i -lt 50 ]; do sleep 0.2; i=$((i+1)); done
kill -9 {pid} 2>/dev/null
rm -rf "$APP.old"
if mv "$APP" "$APP.old" && mv "$TMP/Alo.app" "$APP"; then
  rm -rf "$APP.old"
else
  [ -d "$APP.old" ] && [ ! -d "$APP" ] && mv "$APP.old" "$APP"
fi
/usr/bin/xattr -dr com.apple.quarantine "$APP" 2>/dev/null
rm -rf "$TMP"
/usr/bin/open "$APP"
"#
    )
}

/// May a pending update be installed now?
pub fn ready_to_install(busy: bool, away_seconds: f64) -> bool {
    !busy && away_seconds >= AWAY_SECONDS
}

/// Run the update schedule on its own thread. `is_busy` = Alo is in use right now (not quiet hours).
/// `on_installing` runs just before the installer starts (e.g. to let the app exit cleanly).
pub fn start(is_busy: impl Fn() -> bool + Send + Sync + 'static, on_installing: impl Fn() + Send + Sync + 'static) {
    if cfg!(debug_assertions) && std::env::var("ALO_UPDATE_DEV").as_deref() != Ok("1") {
        log::info!("updates are off while developing");
        return;
    }
    let _ = std::thread::Builder::new().name("updater".into()).spawn(move || {
        std::thread::sleep(FIRST_CHECK);
        let mut next_check = std::time::Instant::now();
        loop {
            if pending().is_none() && std::time::Instant::now() >= next_check {
                crate::remote::block_on(check());
                next_check = std::time::Instant::now() + CHECK_EVERY;
            }
            if let Some(u) = pending() {
                if ready_to_install(is_busy(), crate::win::seconds_since_input()) {
                    on_installing();
                    if let Err(e) = install(u) {
                        log::warn!("couldn't start the update: {e}");
                    }
                }
            }
            std::thread::sleep(IDLE_POLL);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mac_script_swaps_safely() {
        let s = mac_install_script(42, Path::new("/Applications/Alo.app"), Path::new("/Users/a b/Alo-Update-0.3.2.tar.gz"));
        assert!(s.contains("APP='/Applications/Alo.app'"));
        assert!(s.contains("tar -xzf '/Users/a b/Alo-Update-0.3.2.tar.gz'"));
        assert!(s.contains("kill 42"));
        assert!(s.find("tar -xzf").unwrap() < s.find("kill 42").unwrap(), "unpack before stopping Alo");
        let q = mac_install_script(1, Path::new("/x/it's/Alo.app"), Path::new("/t.tar.gz"));
        assert!(q.contains(r"APP='/x/it'\''s/Alo.app'"));
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("alo-upd-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn version_compare() {
        assert!(newer("0.1.24", "0.1.23"));
        assert!(newer("0.2.0", "0.1.99"));
        assert!(!newer("0.1.23", "0.1.23"));
        assert!(!newer("junk", "0.0.1"));
        assert!(newer("0.0.1", "junk"));
        assert!(!current_version().is_empty());
    }

    #[test]
    fn version_json_beside_the_exe() {
        let d = temp_dir("ver");
        assert_eq!(version_in(&d), None);
        std::fs::write(d.join("version.json"), "\u{feff}{\"version\": \"0.2.7\"}").unwrap();
        assert_eq!(version_in(&d).as_deref(), Some("0.2.7"));
    }

    #[test]
    fn what_to_fetch() {
        let d = temp_dir("want");
        let latest = json!({"version": "0.2.5", "update": {"file": "Alo-Update-0.2.5.exe", "sha256": "ab"}});
        assert!(wanted(&latest, "0.2.4", &d, now_secs()).is_some());
        assert!(wanted(&latest, "0.2.5", &d, now_secs()).is_none());
        assert!(wanted(&json!({"version": "0.2.5", "update": {}}), "0.2.4", &d, now_secs()).is_none());
        assert!(wanted(&json!({"version": "0.2.5", "update": {"file": "..\\x.exe"}}), "0.2.4", &d, now_secs()).is_none());
        remember_try(&d, "0.2.5");
        assert!(wanted(&latest, "0.2.4", &d, now_secs()).is_none(), "tried in the last day");
        assert!(wanted(&latest, "0.2.4", &d, now_secs() + RETRY_AFTER_SECS + 1.0).is_some());
    }

    #[test]
    fn only_the_publisher_can_update() {
        use ring::signature::KeyPair;
        let key = ring::signature::Ed25519KeyPair::from_seed_unchecked(&[7u8; 32]).unwrap();
        let public = hex::encode(key.public_key().as_ref());
        let sig = hex::encode(key.sign(signed_text("latest.json", "0.2.5", "Alo-Update-0.2.5.exe", "ab").as_bytes()));
        let good = json!({"version": "0.2.5", "update": {"file": "Alo-Update-0.2.5.exe", "sha256": "ab"}, "signature": sig});
        assert!(signature_ok(&good, "latest.json", &public));
        assert!(!signature_ok(&good, "latest-mac.json", &public));
        assert!(!signature_ok(&good, "latest.json", PUBLISHER), "someone else's key");
        for (at, v) in [("/version", "9.9.9"), ("/update/file", "Alo-Update-9.9.9.exe"), ("/update/sha256", "cd"), ("/signature", "")] {
            let mut bad = good.clone();
            *bad.pointer_mut(at).unwrap() = json!(v);
            assert!(!signature_ok(&bad, "latest.json", &public), "{at}");
        }
        assert_eq!(hex::decode(PUBLISHER).unwrap().len(), 32);
    }

    /// The live latest.json really is signed: `cargo test live_update_is_signed -- --ignored`
    #[test]
    #[ignore]
    fn live_update_is_signed() {
        let v: Value = crate::remote::block_on(async {
            reqwest::Client::builder().user_agent(crate::remote::USER_AGENT).build().unwrap()
                .get(format!("{}/download/latest.json", crate::remote::DEFAULT_SERVER)).send().await.unwrap().json().await.unwrap()
        });
        assert!(signature_ok(&v, "latest.json", PUBLISHER), "{v}");
    }

    #[test]
    fn installer_arguments() {
        let log = Path::new(r"C:\A\updates\install.log");
        assert_eq!(
            installer_args("Alo-Update-0.2.5.exe", log),
            vec!["/S"]
        );
        assert_eq!(installer_args("Alo-Update-0.2.5.msi", log)[0], "/qn");
    }

    #[test]
    fn install_gate_ignores_quiet_hours() {
        assert!(ready_to_install(false, 300.0));
        assert!(!ready_to_install(true, 300.0));
        assert!(!ready_to_install(false, 30.0));
    }

    #[test]
    fn checksum() {
        let d = temp_dir("sha");
        std::fs::write(d.join("f"), b"abc").unwrap();
        assert_eq!(sha256_file(&d.join("f")).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
