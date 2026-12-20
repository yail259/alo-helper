//! system area: the Mac versions of what `win` does on Windows (volume, idle time, the help key, the
//! front app, start at login, computer name, language, opening things). Small CoreGraphics calls
//! where they need no permission; the system's own command-line tools for the rest.

use std::path::{Path, PathBuf};
use std::process::Command;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    fn CGEventSourceFlagsState(state: i32) -> u64;
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayPixelsWide(display: u32) -> usize;
    fn CGDisplayPixelsHigh(display: u32) -> usize;
}

const COMBINED: i32 = 0; // kCGEventSourceStateCombinedSessionState
const HID: i32 = 1; // kCGEventSourceStateHIDSystemState

/// Run a tool and return its trimmed output when it succeeded.
pub fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn osascript(script: &str) -> Option<String> {
    run("/usr/bin/osascript", &["-e", script])
}

// ------------------------------------------------------------------ sound

/// (muted, volume 0..1) of the output (or the microphone's input level). The Mac has no mute for the
/// microphone: an input volume of 0 counts as muted.
pub fn sound_state(mic: bool) -> Option<(bool, f32)> {
    let s = osascript("set v to get volume settings\nreturn ((output volume of v) as text) & \",\" & ((output muted of v) as text) & \",\" & ((input volume of v) as text)")?;
    let parts: Vec<&str> = s.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return None;
    }
    if mic {
        let v: f32 = parts[2].parse().ok()?;
        return Some((v <= 0.0, v / 100.0));
    }
    // "missing value" when the output device has no volume control (some HDMI screens)
    let v: f32 = parts[0].parse().ok()?;
    Some((parts[1] == "true", v / 100.0))
}

/// Unmute, and turn up to `at_least` if lower. True if anything changed.
pub fn fix_sound(mic: bool, at_least: f32) -> bool {
    let Some((muted, vol)) = sound_state(mic) else { return false };
    let want = (at_least.clamp(0.0, 1.0) * 100.0).round() as i32;
    if mic {
        if !muted && vol * 100.0 >= want as f32 {
            return false;
        }
        return osascript(&format!("set volume input volume {}", want.max(50))).is_some();
    }
    let mut changed = false;
    if muted {
        changed |= osascript("set volume output muted false").is_some();
    }
    if vol * 100.0 < want as f32 {
        changed |= osascript(&format!("set volume output volume {want}")).is_some();
    }
    changed
}

// ------------------------------------------------------------------ input

/// Seconds since the mouse or keyboard was last used.
pub fn seconds_since_input() -> f64 {
    unsafe { CGEventSourceSecondsSinceLastEventType(COMBINED, u32::MAX) }
}

/// Mac key codes of the keys the help key can be.
pub const KEY_RIGHT_OPTION: u16 = 0x3D;
pub const KEY_RIGHT_COMMAND: u16 = 0x36;
pub const KEY_RIGHT_CONTROL: u16 = 0x3E;
pub const KEY_F8: u16 = 0x64;
pub const KEY_F9: u16 = 0x65;

/// The right-hand modifier keys are read from the modifier flags (no permission needed); the device
/// bits tell right from left.
pub fn key_down(code: u16) -> bool {
    let flags = unsafe { CGEventSourceFlagsState(HID) };
    match code {
        KEY_RIGHT_OPTION => flags & 0x40 != 0,
        KEY_RIGHT_COMMAND => flags & 0x10 != 0,
        KEY_RIGHT_CONTROL => flags & 0x2000 != 0,
        c => unsafe { CGEventSourceKeyState(HID, c) },
    }
}

/// Any other key or a mouse button held (so Option+letter stays a shortcut).
pub fn others_down(except: u16) -> bool {
    let flags = unsafe { CGEventSourceFlagsState(HID) };
    // the other modifiers: left/right shift, left control, left option, left/right command, caps
    let mut other_mods: u64 = 0x2 | 0x4 | 0x1 | 0x20 | 0x8 | 0x10 | 0x40 | 0x2000;
    other_mods &= !match except {
        KEY_RIGHT_OPTION => 0x40,
        KEY_RIGHT_COMMAND => 0x10,
        KEY_RIGHT_CONTROL => 0x2000,
        _ => 0,
    };
    if flags & other_mods != 0 {
        return true;
    }
    // ordinary keys (0x00..0x35 letters, digits, punctuation, return, tab, space, delete, escape)
    if (0u16..0x36).any(|k| unsafe { CGEventSourceKeyState(HID, k) }) {
        return true;
    }
    (0..3).any(|b| unsafe { CGEventSourceButtonState(HID, b) })
}

/// Main display size in points (what clicks and the mouse use).
pub fn primary_size() -> (i32, i32) {
    unsafe {
        let d = CGMainDisplayID();
        (CGDisplayPixelsWide(d) as i32, CGDisplayPixelsHigh(d) as i32)
    }
}

// ------------------------------------------------------------------ apps and the system

/// Name of the app in front ("Safari"), from lsappinfo (no permission needed).
pub fn front_app_name() -> String {
    let Some(front) = run("/usr/bin/lsappinfo", &["front"]) else { return String::new() };
    let Some(info) = run("/usr/bin/lsappinfo", &["info", "-only", "name", &front]) else { return String::new() };
    // "LSDisplayName"="Safari"  or  "name"="Safari"
    info.rsplit_once('=').map(|(_, v)| v.trim().trim_matches('"').to_owned()).unwrap_or_default()
}

/// Open a web address, a mailto:, a Settings pane URL or an app by name.
pub fn open(target: &str) -> bool {
    let t = target.trim();
    let is_url = t.contains("://") || t.starts_with("mailto:") || t.starts_with("x-apple.systempreferences:");
    let status = if is_url {
        Command::new("/usr/bin/open").arg(t).status()
    } else {
        Command::new("/usr/bin/open").args(["-a", t]).status()
    };
    status.map(|s| s.success()).unwrap_or(false)
}

pub fn computer_name() -> Option<String> {
    run("/usr/sbin/scutil", &["--get", "ComputerName"]).filter(|s| !s.is_empty())
}

/// "zh" when the Mac's first language is Chinese, else "en".
pub fn language() -> &'static str {
    let langs = run("/usr/bin/defaults", &["read", "-g", "AppleLanguages"]).unwrap_or_default();
    let first = langs.split(|c| c == ',' || c == '(' || c == '\n').map(|s| s.trim().trim_matches('"')).find(|s| !s.is_empty());
    if first.is_some_and(|l| l.starts_with("zh")) { "zh" } else { "en" }
}

pub const AGENT_LABEL: &str = "pro.blueprintlab.alo";

fn agent_path() -> Option<PathBuf> {
    Some(dirs::home_dir()?.join("Library/LaunchAgents").join(format!("{AGENT_LABEL}.plist")))
}

/// The login item: starts Alo when she logs in, and (keep_alive) again if it ever stops by itself.
pub fn agent_plist(app_binary: &Path, keep_alive: bool) -> String {
    let bin = app_binary.display().to_string().replace('&', "&amp;").replace('<', "&lt;");
    let keep = if keep_alive {
        // only after a crash: quitting from the menu (exit 0) stays quit
        "<key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>"
    } else {
        ""
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{AGENT_LABEL}</string>
  <key>ProgramArguments</key><array><string>{bin}</string><string>--startup</string></array>
  <key>RunAtLoad</key><true/>
  {keep}
  <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#
    )
}

/// Write (or remove) the login item. Takes effect at the next login; nothing is started now.
pub fn set_startup(enabled: bool, app_binary: &Path) -> bool {
    let Some(path) = agent_path() else { return false };
    if !enabled {
        return std::fs::remove_file(&path).is_ok() || !path.exists();
    }
    let body = agent_plist(app_binary, true);
    if std::fs::read_to_string(&path).ok().as_deref() == Some(body.as_str()) {
        return true;
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&path, body).is_ok()
}

/// The .app bundle this binary runs from (…/Alo.app), if it runs from one.
pub fn app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_names_the_binary_and_only_restarts_after_a_crash() {
        let p = agent_plist(Path::new("/Applications/Alo.app/Contents/MacOS/Alo"), true);
        assert!(p.contains("<string>/Applications/Alo.app/Contents/MacOS/Alo</string>"));
        assert!(p.contains("<key>SuccessfulExit</key><false/>"));
        assert!(!agent_plist(Path::new("/x"), false).contains("KeepAlive"));
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreateKeyboardEvent(src: *const std::ffi::c_void, key: u16, down: bool) -> *mut std::ffi::c_void;
        fn CGEventSetFlags(e: *mut std::ffi::c_void, flags: u64);
        fn CGEventPost(tap: u32, e: *mut std::ffi::c_void);
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(p: *const std::ffi::c_void);
    }

    fn post_key(code: u16, down: bool, flags: u64) {
        unsafe {
            let e = CGEventCreateKeyboardEvent(std::ptr::null(), code, down);
            CGEventSetFlags(e, flags);
            CGEventPost(0, e);
            CFRelease(e);
        }
    }

    /// The help key on a real Mac: Right Option held reads as held (and Left Option doesn't), and
    /// F8 reads as held while down.
    #[test]
    #[ignore]
    fn mac_live_help_key() {
        let wait = || std::thread::sleep(std::time::Duration::from_millis(150));
        assert!(!key_down(KEY_RIGHT_OPTION));
        post_key(KEY_RIGHT_OPTION, true, 0x80000 | 0x40 | 0x100);
        wait();
        let held = key_down(KEY_RIGHT_OPTION);
        let others = others_down(KEY_RIGHT_OPTION);
        post_key(KEY_RIGHT_OPTION, false, 0x100);
        wait();
        let released = !key_down(KEY_RIGHT_OPTION);
        // left option (0x3A) is a different key: not the help key
        post_key(0x3A, true, 0x80000 | 0x20 | 0x100);
        wait();
        let left_is_not_right = !key_down(KEY_RIGHT_OPTION);
        post_key(0x3A, false, 0x100);
        wait();
        post_key(KEY_F8, true, 0);
        wait();
        let f8 = key_down(KEY_F8);
        post_key(KEY_F8, false, 0);
        wait();
        let f8_up = !key_down(KEY_F8);
        eprintln!("right option held {held}, others {others}, released {released}, left is not right {left_is_not_right}, f8 {f8}/{f8_up}");
        assert!(held && !others && released && left_is_not_right && f8 && f8_up);
    }

    /// Alo's hands on a real Mac desktop (the Mac build runs it: `cargo test -- --ignored mac_live`):
    /// typing English and Chinese into TextEdit, Command shortcuts, a click landing where the
    /// screenshot said (Retina pixels -> points), and the volume.
    #[test]
    #[ignore]
    fn mac_live_hands() {
        use crate::ai::{actions::execute, actions::input_point, cancel::Cancel, screen};
        use enigo::{Enigo, Mouse, Settings};
        use serde_json::json;
        use std::time::Duration;
        let wait = |s: f64| std::thread::sleep(Duration::from_secs_f64(s));
        let c = Cancel::new();
        assert!(can_control(false), "accessibility");
        assert!(sound_state(false).is_some(), "volume readable");

        assert!(open("TextEdit"));
        wait(5.0);
        assert_eq!(execute(&json!({"kind": "press_keys", "keys": ["command", "n"]}), None, &c).unwrap(), "Done.");
        wait(2.0);
        let text = "Hello Alo 你好";
        assert_eq!(execute(&json!({"kind": "type_text", "text": "Hello Alo "}), None, &c).unwrap(), "Done.");
        assert_eq!(execute(&json!({"kind": "type_text", "text": "你好"}), None, &c).unwrap(), "Done.");
        wait(0.5);
        execute(&json!({"kind": "press_keys", "keys": ["command", "a"]}), None, &c).unwrap();
        execute(&json!({"kind": "press_keys", "keys": ["command", "c"]}), None, &c).unwrap();
        wait(0.5);
        let got = arboard::Clipboard::new().unwrap().get_text().unwrap();
        assert_eq!(got.trim(), text, "typed text came back");
        eprintln!("typed and copied back: {got:?}");

        let shot = screen::capture(screen::MAX_EDGE, screen::MAX_TOKENS).unwrap();
        let (x, y) = (shot.width as f64 * 0.3, shot.height as f64 * 0.6);
        let want = input_point(&shot, shot.to_screen(x, y));
        assert_eq!(execute(&json!({"kind": "click", "x": x, "y": y}), Some(&shot), &c).unwrap(), "Done.");
        let at = Enigo::new(&Settings::default()).unwrap().location().unwrap();
        eprintln!("screenshot {}x{} of {}x{} px, display {:?} pt: click at {want:?}, mouse at {at:?}",
            shot.width, shot.height, shot.screen_width, shot.screen_height, primary_size());
        assert!((at.0 - want.0).abs() <= 2 && (at.1 - want.1).abs() <= 2, "mouse went where the screenshot said");
        let _ = run("/usr/bin/osascript", &["-e", "tell application \"TextEdit\" to quit saving no"]);
    }

    #[test]
    fn system_calls_answer() {
        assert!(seconds_since_input() >= 0.0);
        let (w, h) = primary_size();
        assert!(w >= 0 && h >= 0);
        let _ = key_down(KEY_RIGHT_OPTION);
        let _ = others_down(KEY_RIGHT_OPTION);
        assert!(matches!(language(), "zh" | "en"));
    }
}

// ------------------------------------------------------------------ permissions

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrustedWithOptions(options: *const std::ffi::c_void) -> bool;
    static kAXTrustedCheckOptionPrompt: *const std::ffi::c_void;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: *const std::ffi::c_void;
    static kCFBooleanFalse: *const std::ffi::c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    fn CFDictionaryCreate(
        alloc: *const std::ffi::c_void,
        keys: *const *const std::ffi::c_void,
        values: *const *const std::ffi::c_void,
        n: isize,
        key_cb: *const u8,
        value_cb: *const u8,
    ) -> *const std::ffi::c_void;
    fn CFRelease(p: *const std::ffi::c_void);
}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

/// May Alo use the mouse and keyboard (Privacy & Security > Accessibility)? `ask` also shows the
/// system's own question (once per app; after that only the Settings switch changes it).
pub fn can_control(ask: bool) -> bool {
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt];
        let values = [if ask { kCFBooleanTrue } else { kCFBooleanFalse }];
        let dict = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        );
        let ok = AXIsProcessTrustedWithOptions(dict);
        if !dict.is_null() {
            CFRelease(dict);
        }
        ok
    }
}

/// May Alo see the screen (Privacy & Security > Screen Recording)? Without it a screenshot shows
/// only the desktop picture. `ask` shows the system's question (once per app).
pub fn can_see_screen(ask: bool) -> bool {
    unsafe {
        if CGPreflightScreenCaptureAccess() {
            return true;
        }
        if ask {
            return CGRequestScreenCaptureAccess();
        }
        false
    }
}

/// Open System Settings at a Privacy & Security list ("ScreenCapture", "Accessibility", "Microphone").
pub fn open_privacy(list: &str) -> bool {
    open(&format!("x-apple.systempreferences:com.apple.preference.security?Privacy_{list}"))
}
