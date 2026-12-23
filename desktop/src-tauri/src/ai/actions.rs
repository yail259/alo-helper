//! Executing an approved action (spec/ai.md §3) with enigo + arboard + ShellExecute.
//! Every pause watches the session's Cancel, so Stop interrupts a wait, a glide or typing at once.
use super::cancel::Cancel;
use super::prompts::py_str;
use super::screen::Shot;
use super::winutil;
use anyhow::{Result, anyhow, bail};
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;
use std::time::Duration;

/// pyautogui.PAUSE: 0.3 s after every input call.
pub const PAUSE: f64 = 0.3;

const KEY_NAMES: &[(&str, &str)] = &[
    ("plus", "+"), ("minus", "-"), ("escape", "esc"), ("windows", "win"), ("control", "ctrl"),
    ("return", "enter"), ("del", "delete"), ("pgup", "pageup"), ("pgdn", "pagedown"), ("cmd", "win"),
    ("spacebar", "space"), ("arrowup", "up"), ("arrowdown", "down"), ("arrowleft", "left"), ("arrowright", "right"),
];

/// The Mac's versions: a System Settings pane URL, or "app:Name" for an app.
pub const MAC_OPEN_NAMES: &[(&str, &str)] = &[
    ("settings", "app:System Settings"),
    ("system settings", "app:System Settings"),
    ("control panel", "app:System Settings"),
    ("display settings", "x-apple.systempreferences:com.apple.Displays-Settings.extension"),
    ("text size", "x-apple.systempreferences:com.apple.Accessibility-Settings.extension"),
    ("magnifier", "x-apple.systempreferences:com.apple.Accessibility-Settings.extension"),
    ("accessibility", "x-apple.systempreferences:com.apple.Accessibility-Settings.extension"),
    ("sound settings", "x-apple.systempreferences:com.apple.Sound-Settings.extension"),
    ("wifi", "x-apple.systempreferences:com.apple.wifi-settings-extension"),
    ("wi-fi", "x-apple.systempreferences:com.apple.wifi-settings-extension"),
    ("bluetooth", "x-apple.systempreferences:com.apple.BluetoothSettings"),
    ("printers", "x-apple.systempreferences:com.apple.Print-Scan-Settings.extension"),
    ("software update", "x-apple.systempreferences:com.apple.Software-Update-Settings.extension"),
    ("windows update", "x-apple.systempreferences:com.apple.Software-Update-Settings.extension"),
    ("mouse settings", "x-apple.systempreferences:com.apple.Mouse-Settings.extension"),
    ("date and time", "x-apple.systempreferences:com.apple.Date-Time-Settings.extension"),
    ("notepad", "app:TextEdit"),
    ("calculator", "app:Calculator"),
    ("paint", "app:Preview"),
    ("file explorer", "app:Finder"),
    ("files", "app:Finder"),
    ("finder", "app:Finder"),
    ("edge", "app:Microsoft Edge"),
    ("chrome", "app:Google Chrome"),
    ("safari", "app:Safari"),
    ("photos", "app:Photos"),
    ("camera", "app:Photo Booth"),
    ("mail", "app:Mail"),
    ("calendar", "app:Calendar"),
    ("facetime", "app:FaceTime"),
    ("messages", "app:Messages"),
];

pub const OPEN_NAMES: &[(&str, &str)] = &[
    ("settings", "ms-settings:"),
    ("display settings", "ms-settings:display"),
    ("text size", "ms-settings:easeofaccess-display"),
    ("magnifier", "ms-settings:easeofaccess-magnifier"),
    ("sound settings", "ms-settings:sound"),
    ("wifi", "ms-settings:network-wifi"),
    ("wi-fi", "ms-settings:network-wifi"),
    ("bluetooth", "ms-settings:bluetooth"),
    ("printers", "ms-settings:printers"),
    ("windows update", "ms-settings:windowsupdate"),
    ("mouse settings", "ms-settings:mousetouchpad"),
    ("date and time", "ms-settings:dateandtime"),
    ("notepad", "notepad"),
    ("calculator", "calc"),
    ("paint", "mspaint"),
    ("file explorer", "explorer"),
    ("files", "explorer"),
    ("edge", "microsoft-edge:"),
    ("photos", "ms-photos:"),
    ("camera", "microsoft.windows.camera:"),
    ("mail", "outlookmail:"),
    ("calendar", "outlookcal:"),
    ("control panel", "control"),
];

/// Windows virtual-key codes for pyautogui's named keys.
fn named_vk(name: &str) -> Option<u32> {
    Some(match name {
        "enter" | "\n" | "\r" => 0x0D,
        "esc" => 0x1B,
        "tab" | "\t" => 0x09,
        "space" | " " => 0x20,
        "backspace" | "\x08" => 0x08,
        "delete" => 0x2E,
        "insert" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "ctrl" | "ctrlleft" => 0xA2,
        "ctrlright" => 0xA3,
        "alt" | "altleft" | "option" | "optionleft" => 0xA4,
        "altright" | "optionright" => 0xA5,
        "shift" | "shiftleft" => 0xA0,
        "shiftright" => 0xA1,
        "win" | "winleft" | "command" => 0x5B,
        "winright" => 0x5C,
        "apps" => 0x5D,
        "capslock" => 0x14,
        "numlock" => 0x90,
        "scrolllock" => 0x91,
        "pause" => 0x13,
        "printscreen" | "prtsc" | "prtscr" | "prntscrn" | "print" => 0x2C,
        "volumeup" => 0xAF,
        "volumedown" => 0xAE,
        "volumemute" => 0xAD,
        "playpause" => 0xB3,
        "nexttrack" => 0xB0,
        "prevtrack" => 0xB1,
        "stop" => 0xB2,
        "browserback" => 0xA6,
        "browserforward" => 0xA7,
        "browserrefresh" => 0xA8,
        "browserstop" => 0xA9,
        "browsersearch" => 0xAA,
        "browserfavorites" => 0xAB,
        "browserhome" => 0xAC,
        "launchmail" => 0xB4,
        "launchmediaselect" => 0xB5,
        "launchapp1" => 0xB6,
        "launchapp2" => 0xB7,
        "sleep" => 0x5F,
        "help" => 0x2F,
        "select" => 0x29,
        "execute" => 0x2B,
        "clear" => 0x0C,
        "separator" => 0x6C,
        "add" => 0x6B,
        "subtract" => 0x6D,
        "multiply" => 0x6A,
        "divide" => 0x6F,
        "decimal" => 0x6E,
        "accept" => 0x1E,
        "convert" => 0x1C,
        "nonconvert" => 0x1D,
        "modechange" => 0x1F,
        "kana" | "hangul" | "hanguel" => 0x15,
        "junja" => 0x17,
        "final" => 0x18,
        "hanja" | "kanji" => 0x19,
        "+" => 0xBB, // the =/+ key: ctrl and plus zooms in like pyautogui did
        "-" => 0xBD,
        _ => {
            if let Some(n) = name.strip_prefix("num").and_then(|d| d.parse::<u32>().ok()).filter(|n| *n <= 9) {
                return Some(0x60 + n);
            }
            if let Some(n) = name.strip_prefix('f').and_then(|d| d.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) {
                return Some(0x70 + n - 1);
            }
            return None;
        }
    })
}

/// The Mac: enigo's own named keys (Mac key codes differ from Windows virtual keys). "win" is Command.
#[cfg(target_os = "macos")]
fn mac_key(name: &str) -> Option<Key> {
    Some(match name {
        "enter" | "\n" | "\r" => Key::Return,
        "esc" => Key::Escape,
        "tab" | "\t" => Key::Tab,
        "space" | " " => Key::Space,
        "backspace" | "\x08" => Key::Backspace,
        "delete" => Key::Delete,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "up" => Key::UpArrow,
        "down" => Key::DownArrow,
        "left" => Key::LeftArrow,
        "right" => Key::RightArrow,
        "ctrl" | "ctrlleft" | "ctrlright" => Key::Control,
        "alt" | "altleft" | "altright" | "option" | "optionleft" | "optionright" => Key::Alt,
        "shift" | "shiftleft" | "shiftright" => Key::Shift,
        "win" | "winleft" | "winright" | "command" => Key::Meta,
        "capslock" => Key::CapsLock,
        "volumeup" => Key::VolumeUp,
        "volumedown" => Key::VolumeDown,
        "volumemute" => Key::VolumeMute,
        "+" => Key::Unicode('='), // command and plus zooms in: the =/+ key
        "f1" => Key::F1,
        "f2" => Key::F2,
        "f3" => Key::F3,
        "f4" => Key::F4,
        "f5" => Key::F5,
        "f6" => Key::F6,
        "f7" => Key::F7,
        "f8" => Key::F8,
        "f9" => Key::F9,
        "f10" => Key::F10,
        "f11" => Key::F11,
        "f12" => Key::F12,
        _ => {
            let mut chars = name.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else { return None };
            if c.is_ascii_graphic() {
                return Some(Key::Unicode(c));
            }
            return None;
        }
    })
}

/// The key that goes with letters for copy, paste, close: Command on the Mac, Ctrl elsewhere.
pub const SHORTCUT_KEY: &str = if cfg!(target_os = "macos") { "win" } else { "ctrl" };

/// pyautogui name -> enigo key. Letters and digits go by virtual key (layout-proof in shortcuts).
pub fn to_key(name: &str) -> Option<Key> {
    #[cfg(target_os = "macos")]
    return mac_key(name);
    #[allow(unreachable_code)]
    if let Some(vk) = named_vk(name) {
        return Some(Key::Other(vk));
    }
    let mut chars = name.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    if c.is_ascii_lowercase() {
        return Some(Key::Other(c.to_ascii_uppercase() as u32));
    }
    if c.is_ascii_digit() {
        return Some(Key::Other(c as u32));
    }
    if c.is_ascii_graphic() {
        return Some(Key::Unicode(c));
    }
    None
}

/// Normalise and split keys into (known, bad), like `key_list`.
pub fn key_list(keys: &[Value]) -> (Vec<String>, Vec<String>) {
    let mut known = Vec::new();
    let mut bad = Vec::new();
    for k in keys {
        let raw = py_str(k);
        let name = raw.trim().to_lowercase();
        let name = KEY_NAMES.iter().find(|(a, _)| *a == name).map(|(_, b)| b.to_string()).unwrap_or(name);
        if to_key(&name).is_some() { known.push(name) } else { bad.push(name) }
    }
    (known, bad)
}

static URI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(https?://|ms-settings:|mailto:|x-apple\.systempreferences:)").unwrap());
static BARE_DOMAIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w-]+(\.[\w-]+)+(/\S*)?$").unwrap());

/// A plain app name ("Notepad", "Zoom Workplace"): the only thing worth typing into the Start menu, which
/// would also run a path or a command line.
pub fn is_app_name(target: &str) -> bool {
    let t = target.trim();
    !t.is_empty() && t.chars().count() <= 60 && !t.contains(['\\', '/', ':', '|', '<', '>', '"', '%', ';', '`', '$', '=', '\n', '\r'])
}

pub fn resolve_open(target: &str) -> Option<String> {
    let trimmed = target.trim();
    let low = trimmed.to_lowercase();
    let names = if cfg!(target_os = "macos") { MAC_OPEN_NAMES } else { OPEN_NAMES };
    if let Some((_, v)) = names.iter().find(|(k, _)| *k == low) {
        return Some(v.to_string());
    }
    if URI.is_match(&low) {
        return Some(trimmed.to_owned());
    }
    if BARE_DOMAIN.is_match(&low) {
        return Some(format!("https://{trimmed}"));
    }
    None
}

fn py_list(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|s| super::prompts::py_repr(s)).collect::<Vec<_>>().join(", "))
}

struct Input<'a> {
    enigo: Enigo,
    cancel: &'a Cancel,
}

impl<'a> Input<'a> {
    fn new(cancel: &'a Cancel) -> Result<Self> {
        let enigo = Enigo::new(&Settings::default()).map_err(|e| anyhow!("input unavailable: {e}"))?;
        Ok(Self { enigo, cancel })
    }

    fn guard(&self) -> Result<()> {
        if self.cancel.is_cancelled() {
            bail!("stopped");
        }
        if winutil::in_failsafe_corner() {
            bail!("the mouse is in a corner of the screen (fail-safe)");
        }
        Ok(())
    }

    fn pause(&self, s: f64) -> Result<()> {
        if !self.cancel.sleep_secs(s) {
            bail!("stopped");
        }
        Ok(())
    }

    fn pos(&self) -> (i32, i32) {
        winutil::cursor_pos().or_else(|| self.enigo.location().ok()).unwrap_or((0, 0))
    }

    /// A visible straight glide, like pyautogui's moveTo(duration).
    fn glide(&mut self, x: i32, y: i32, duration: f64) -> Result<()> {
        self.guard()?;
        let (x0, y0) = self.pos();
        let steps = ((duration / 0.02) as i32).max(1);
        for i in 1..=steps {
            let t = i as f64 / steps as f64;
            let xi = x0 + ((x - x0) as f64 * t).round() as i32;
            let yi = y0 + ((y - y0) as f64 * t).round() as i32;
            self.enigo.move_mouse(xi, yi, Coordinate::Abs).map_err(|e| anyhow!("{e}"))?;
            if !self.cancel.sleep_secs(duration / steps as f64) {
                bail!("stopped");
            }
        }
        self.pause(PAUSE)
    }

    fn button(&mut self, b: Button, dir: Direction) -> Result<()> {
        self.enigo.button(b, dir).map_err(|e| anyhow!("{e}"))
    }

    fn key(&mut self, k: Key, dir: Direction) -> Result<()> {
        self.enigo.key(k, dir).map_err(|e| anyhow!("{e}"))
    }

    fn press(&mut self, name: &str) -> Result<()> {
        self.guard()?;
        let k = to_key(name).ok_or_else(|| anyhow!("unknown key {name}"))?;
        self.key(k, Direction::Click)?;
        self.pause(PAUSE)
    }

    /// Press in order, release in reverse.
    fn hotkey(&mut self, names: &[String]) -> Result<()> {
        self.guard()?;
        let keys: Vec<Key> = names.iter().filter_map(|n| to_key(n)).collect();
        let mut pressed = Vec::new();
        let mut result = Ok(());
        for k in &keys {
            if let Err(e) = self.key(*k, Direction::Press) {
                result = Err(e);
                break;
            }
            pressed.push(*k);
            std::thread::sleep(Duration::from_millis(20));
        }
        for k in pressed.iter().rev() {
            let _ = self.key(*k, Direction::Release);
        }
        result?;
        self.pause(PAUSE)
    }

    fn type_text(&mut self, text: &str) -> Result<()> {
        if text.is_ascii() {
            for c in text.chars() {
                self.guard()?;
                match c {
                    '\n' | '\r' => self.key(to_key("enter").unwrap_or(Key::Return), Direction::Click)?,
                    '\t' => self.key(to_key("tab").unwrap_or(Key::Tab), Direction::Click)?,
                    c => self.enigo.text(&c.to_string()).map_err(|e| anyhow!("{e}"))?,
                }
                if !self.cancel.sleep_secs(0.04) {
                    bail!("stopped");
                }
            }
            return self.pause(PAUSE);
        }
        // Not ASCII (Chinese, accents): paste it, then put her clipboard back.
        self.guard()?;
        let mut clip = arboard::Clipboard::new().map_err(|e| anyhow!("clipboard: {e}"))?;
        let old = clip.get_text().ok();
        clip.set_text(text.to_owned()).map_err(|e| anyhow!("clipboard: {e}"))?;
        let r = self.hotkey(&[SHORTCUT_KEY.into(), "v".into()]);
        std::thread::sleep(Duration::from_millis(300));
        if let Some(old) = old {
            let _ = clip.set_text(old);
        }
        r
    }
}

fn int_arg(action: &Value, k: &str) -> Option<i64> {
    match action.get(k)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f as i64),
        _ => None,
    }
}

fn num_arg(action: &Value, k: &str) -> Option<f64> {
    match action.get(k)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn open(input: &mut Input, target: &str) -> Result<String> {
    let opened = match resolve_open(target) {
        Some(r) => match r.strip_prefix("app:") {
            Some(app) => crate::mac::open(app),
            None => crate::mac::open(&r),
        },
        // an app by its own name ("Notes", "Zoom")
        None => crate::mac::open(target.trim()),
    };
    if opened {
        return Ok("Done.".into());
    }
    input.hotkey(&["win".into(), "space".into()])?;
    input.pause(0.8)?;
    input.type_text(target.trim())?;
    input.pause(1.2)?;
    input.press("enter")?;
    Ok("Done (searched for it with Spotlight).".into())
}

#[cfg(not(target_os = "macos"))]
fn open(input: &mut Input, target: &str) -> Result<String> {
    if let Some(uri) = resolve_open(target)
        && cfg!(windows)
        && winutil::shell_open(&uri)
    {
        return Ok("Done.".into());
    }
    input.press("win")?;
    input.pause(0.8)?;
    input.type_text(target.trim())?;
    input.pause(1.2)?;
    input.press("enter")?;
    Ok("Done (searched for it in the Start menu).".into())
}

/// The input device, or (on a Mac that hasn't allowed Alo to use the mouse and keyboard) the message
/// for the model, after System Settings is opened at the right switch.
fn input_for(cancel: &Cancel) -> Result<std::result::Result<Input<'_>, String>> {
    #[cfg(target_os = "macos")]
    if !crate::mac::can_control(false) {
        crate::mac::open_privacy("Accessibility");
        return Ok(Err("Error: the Mac hasn't allowed Alo to use the mouse and keyboard yet. System Settings is now open at \
                       Privacy & Security, Accessibility: tell them they (or their family helper) need to switch Alo on \
                       there, then ask you again. Meanwhile show them where to click with point_at."
            .into()));
    }
    Ok(Ok(Input::new(cancel)?))
}

/// Physical screen pixels -> what the mouse uses. The Mac moves the mouse in points (a Retina screen
/// has 2 pixels per point); Windows in pixels.
pub fn input_point(shot: &Shot, p: (i32, i32)) -> (i32, i32) {
    #[cfg(target_os = "macos")]
    {
        let (pw, _) = crate::mac::primary_size();
        if pw > 0 && shot.screen_width > 0 {
            let s = shot.screen_width as f64 / pw as f64;
            return ((p.0 as f64 / s).round() as i32, (p.1 as f64 / s).round() as i32);
        }
    }
    let _ = shot;
    p
}

/// Run one approved action. Validation problems come back as `Ok("Error: ...")` strings for the model;
/// input failures (and Stop) are `Err`.
pub fn execute(action: &Value, shot: Option<&Shot>, cancel: &Cancel) -> Result<String> {
    let kind = action.get("kind").map(py_str).unwrap_or_default();
    match kind.as_str() {
        "click" | "double_click" | "right_click" | "scroll" | "drag" => {
            let (Some(x), Some(y), Some(shot)) = (num_arg(action, "x"), num_arg(action, "y"), shot) else {
                return Ok("Error: this action needs x and y.".into());
            };
            let (sx, sy) = input_point(shot, shot.to_screen(x, y));
            let drag_to = if kind == "drag" {
                match (num_arg(action, "x2"), num_arg(action, "y2")) {
                    (Some(x2), Some(y2)) => Some(input_point(shot, shot.to_screen(x2, y2))),
                    _ => return Ok("Error: drag needs x2 and y2 (where to let go).".into()),
                }
            } else {
                None
            };
            let mut input = match input_for(cancel)? {
                Ok(i) => i,
                Err(m) => return Ok(m),
            };
            input.glide(sx, sy, 0.6)?;
            input.guard()?;
            match kind.as_str() {
                "click" => input.button(Button::Left, Direction::Click)?,
                "double_click" => {
                    input.button(Button::Left, Direction::Click)?;
                    std::thread::sleep(Duration::from_millis(60));
                    input.button(Button::Left, Direction::Click)?;
                }
                "right_click" => input.button(Button::Right, Direction::Click)?,
                "scroll" => {
                    let amount = int_arg(action, "amount").filter(|a| *a != 0).unwrap_or(-5);
                    let data = (amount * 100).clamp(-30000, 30000) as i32;
                    if !winutil::wheel(data) {
                        // not Windows: enigo counts notches, positive is down
                        let notches = (-(data as f64) / 120.0).round() as i32;
                        input.enigo.scroll(notches, Axis::Vertical).map_err(|e| anyhow!("{e}"))?;
                    }
                }
                _ => {
                    let (x2, y2) = drag_to.unwrap_or((sx, sy));
                    input.button(Button::Left, Direction::Press)?;
                    let moved = input.glide(x2, y2, 1.0);
                    let _ = input.button(Button::Left, Direction::Release);
                    moved?;
                }
            }
            input.pause(PAUSE)?;
            Ok("Done.".into())
        }
        "type_text" => {
            let text = action.get("text").map(py_str).unwrap_or_else(|| "None".into());
            match input_for(cancel)? {
                Ok(mut i) => i.type_text(&text)?,
                Err(m) => return Ok(m),
            }
            Ok("Done.".into())
        }
        "press_keys" => {
            let keys = match action.get("keys") {
                Some(Value::Array(a)) => a.clone(),
                Some(Value::String(s)) => vec![Value::String(s.clone())],
                _ => Vec::new(),
            };
            let (known, bad) = key_list(&keys);
            if !bad.is_empty() || known.is_empty() {
                let what = if bad.is_empty() { "none given".to_owned() } else { py_list(&bad) };
                return Ok(format!("Error: keys not known: {what}"));
            }
            let times = int_arg(action, "times").filter(|t| *t != 0).unwrap_or(1).clamp(1, 10);
            let mut input = match input_for(cancel)? {
                Ok(i) => i,
                Err(m) => return Ok(m),
            };
            for _ in 0..times {
                input.hotkey(&known)?;
                input.pause(0.25)?;
            }
            Ok("Done.".into())
        }
        "open" => {
            let target = action.get("target").map(py_str).unwrap_or_default();
            let target = target.trim();
            if target.is_empty() {
                return Ok("Error: open needs a target (an app name, a web address or a Settings page).".into());
            }
            if resolve_open(target).is_none() && !is_app_name(target) {
                return Ok("Error: open takes an app's name, a web address or a Settings page, not a file path or a command.".into());
            }
            let mut input = Input::new(cancel)?;
            open(&mut input, target)
        }
        "wait" => {
            let s = num_arg(action, "seconds").filter(|s| *s != 0.0).unwrap_or(2.0).clamp(0.5, 15.0);
            if !cancel.sleep_secs(s) {
                bail!("stopped");
            }
            Ok("Done.".into())
        }
        other => Ok(format!("Error: unknown action kind {}", super::prompts::py_repr(other))),
    }
}

/// Keys for `close_scam_page`: esc twice, then ctrl+w only if a browser is in front.
pub(crate) fn press_keys_simple(names: &[&str], cancel: &Cancel) -> Result<()> {
    let mut input = Input::new(cancel)?;
    let names: Vec<String> = names.iter().map(|s| s.to_string()).collect();
    if names.len() == 1 { input.press(&names[0]) } else { input.hotkey(&names) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_are_normalised_and_checked() {
        let (k, b) = key_list(&[json!("Ctrl"), json!("plus")]);
        assert_eq!(k, ["ctrl", "+"]);
        assert!(b.is_empty());
        let (k, b) = key_list(&[json!(" WIN "), json!("d"), json!("ArrowUp"), json!("F11"), json!("del")]);
        assert_eq!(k, ["win", "d", "up", "f11", "delete"]);
        assert!(b.is_empty());
        let (_, b) = key_list(&[json!("ctrl"), json!("foo")]);
        assert_eq!(b, ["foo"]);
        assert_eq!(py_list(&b), "['foo']");
        assert!(to_key("f25").is_none());
        if cfg!(windows) {
            assert!(to_key("num7").is_some());
        }
    }

    #[test]
    fn open_targets_resolve() {
        if cfg!(target_os = "macos") {
            assert_eq!(resolve_open(" Text Size ").as_deref(), Some("x-apple.systempreferences:com.apple.Accessibility-Settings.extension"));
            assert_eq!(resolve_open("calculator").as_deref(), Some("app:Calculator"));
        } else {
            assert_eq!(resolve_open(" Text Size ").as_deref(), Some("ms-settings:easeofaccess-display"));
            assert_eq!(resolve_open("calculator").as_deref(), Some("calc"));
        }
        assert_eq!(resolve_open("ms-settings:display").as_deref(), Some("ms-settings:display"));
        assert_eq!(resolve_open("HTTPS://Example.com/A").as_deref(), Some("HTTPS://Example.com/A"));
        assert_eq!(resolve_open("bbc.co.uk/news").as_deref(), Some("https://bbc.co.uk/news"));
        assert_eq!(resolve_open("solitaire"), None);
        assert_eq!(resolve_open("microsoft word"), None);
    }

    #[test]
    fn only_app_names_reach_the_start_menu() {
        for ok in ["Zoom Workplace", "微信", "Notepad++", "Solitaire & Casual Games"] {
            assert!(is_app_name(ok), "{ok}");
        }
        for bad in ["", r"C:\Users\x\a.exe", r"\\evil\share\a.exe", "file:///c:/a.exe", "x | y", "a\nb"] {
            assert!(!is_app_name(bad), "{bad}");
        }
    }

    #[test]
    fn validation_errors_need_no_input() {
        let c = Cancel::new();
        assert_eq!(execute(&json!({"kind": "click"}), None, &c).unwrap(), "Error: this action needs x and y.");
        assert_eq!(
            execute(&json!({"kind": "press_keys", "keys": ["hyper"]}), None, &c).unwrap(),
            "Error: keys not known: ['hyper']"
        );
        assert_eq!(execute(&json!({"kind": "press_keys"}), None, &c).unwrap(), "Error: keys not known: none given");
        assert!(execute(&json!({"kind": "open", "target": "  "}), None, &c).unwrap().starts_with("Error: open needs"));
        assert_eq!(execute(&json!({"kind": "fly"}), None, &c).unwrap(), "Error: unknown action kind 'fly'");
        c.cancel();
        assert!(execute(&json!({"kind": "wait", "seconds": 15}), None, &c).is_err());
    }
}
