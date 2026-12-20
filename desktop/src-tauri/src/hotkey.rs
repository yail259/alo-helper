//! system area: one key that means "Alo, help" from anywhere (port of helper/hotkey.py;
//! controller.md §7). Right Ctrl by default (polled with GetAsyncKeyState every 25 ms: it can't be
//! registered on its own); F8, F9, Pause and the Play/Pause media key via RegisterHotKey on a
//! message-loop thread; "off" = nothing.
//!
//! Like a walkie-talkie: hold (>= 0.35 s) and talk, let go when done; a quick tap means "listen until I
//! stop talking". Right Ctrl only counts when no other key or mouse button is pressed with it (Ctrl+C
//! stays Ctrl+C), and a lone press longer than 1 s without a hold callback is a resting finger.
//! Callbacks run on the hotkey thread.
//!
//! Fixes: bug 17 (a failed registration is retried by `set` with the same key), and if RegisterHotKey
//! fails (key taken by another program) the key is polled instead of being dead.

use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const HOLD_S: f64 = 0.35;
pub const TAP_MAX_S: f64 = 1.0;
pub const VK_RCONTROL: i32 = 0xA3;
/// Ctrl itself (generic / left / right) doesn't count as "another key".
pub const IGNORE: [i32; 3] = [0x11, 0xA2, 0xA3];
const WM_HOTKEY: u32 = 0x0312;
const WM_QUIT: u32 = 0x0012;
const MOD_NOREPEAT: u32 = 0x4000;

/// Registered keys: name -> virtual key.
pub fn registered_vk(key: &str) -> Option<u32> {
    match key {
        "f8" => Some(0x77),
        "f9" => Some(0x78),
        "pause" => Some(0x13),
        "media" => Some(0xB3),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Tap,
    Hold,
    Combo,
}

/// After a registered key went down: wait for release. Held past `hold_s` -> hold (start fires then,
/// end on release); released sooner -> tap.
pub fn watch_press(
    mut is_down: impl FnMut() -> bool,
    on_tap: &dyn Fn(),
    on_hold_start: &dyn Fn(),
    on_hold_end: &dyn Fn(),
    hold_s: f64,
    mut clock: impl FnMut() -> f64,
    mut sleep: impl FnMut(f64),
) -> Press {
    let t0 = clock();
    let mut held = false;
    while is_down() {
        if !held && clock() - t0 >= hold_s {
            held = true;
            on_hold_start();
        }
        sleep(0.02);
    }
    if held {
        on_hold_end();
        return Press::Hold;
    }
    on_tap();
    Press::Tap
}

/// Right Ctrl has just gone down. Like `watch_press`, but another key or mouse button pressed before the
/// hold starts makes it a shortcut (nothing happens), and a lone press longer than `TAP_MAX_S` that never
/// became a hold is ignored.
pub fn watch_lone_key(
    mut is_down: impl FnMut() -> bool,
    mut others_down: impl FnMut() -> bool,
    on_tap: &dyn Fn(),
    on_hold_start: &dyn Fn(),
    on_hold_end: &dyn Fn(),
    hold_s: f64,
    mut clock: impl FnMut() -> f64,
    mut sleep: impl FnMut(f64),
) -> Press {
    let t0 = clock();
    let (mut held, mut combo) = (false, false);
    while is_down() {
        if !held && !combo && others_down() {
            combo = true;
        }
        if !held && !combo && clock() - t0 >= hold_s {
            held = true;
            on_hold_start();
        }
        sleep(0.02);
    }
    if held {
        on_hold_end();
        return Press::Hold;
    }
    if combo || clock() - t0 > TAP_MAX_S {
        return Press::Combo;
    }
    on_tap();
    Press::Tap
}

type Cb = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Callbacks {
    tap: Cb,
    hold_start: Cb,
    hold_end: Cb,
}

struct Running {
    key: String,
    stop: Arc<AtomicBool>,
    /// message-loop thread id (registered keys), 0 if polled
    tid: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

pub struct HelpKey {
    cbs: Callbacks,
    running: Mutex<Option<Running>>,
}

#[cfg(windows)]
fn key_down(vk: i32) -> bool {
    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk) as u16 & 0x8000 != 0 }
}
/// On the Mac `vk` is a Mac key code (`crate::mac::KEY_*`).
#[cfg(target_os = "macos")]
fn key_down(vk: i32) -> bool {
    crate::mac::key_down(vk as u16)
}
#[cfg(not(any(windows, target_os = "macos")))]
fn key_down(_vk: i32) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
fn others_down() -> bool {
    (0x01..0xFF).filter(|k| !IGNORE.contains(k)).any(key_down)
}
#[cfg(target_os = "macos")]
fn others_down() -> bool {
    crate::mac::others_down(crate::mac::KEY_RIGHT_OPTION)
}

/// The key polled for "hold to talk": Right Ctrl on Windows; on the Mac (whose laptops have no right
/// Control key) the right Option key.
fn lone_key() -> i32 {
    #[cfg(target_os = "macos")]
    return crate::mac::KEY_RIGHT_OPTION as i32;
    #[allow(unreachable_code)]
    VK_RCONTROL
}

fn mono() -> impl FnMut() -> f64 {
    let start = Instant::now();
    move || start.elapsed().as_secs_f64()
}

fn real_sleep(s: f64) {
    std::thread::sleep(Duration::from_secs_f64(s));
}

impl HelpKey {
    pub fn new(
        on_tap: impl Fn() + Send + Sync + 'static,
        on_hold_start: impl Fn() + Send + Sync + 'static,
        on_hold_end: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        HelpKey {
            cbs: Callbacks { tap: Arc::new(on_tap), hold_start: Arc::new(on_hold_start), hold_end: Arc::new(on_hold_end) },
            running: Mutex::new(None),
        }
    }

    /// The key in use ("off" when none).
    pub fn key(&self) -> String {
        self.running.lock().as_ref().map(|r| r.key.clone()).unwrap_or_else(|| "off".into())
    }

    /// Switch to `key` (off | rctrl | f8 | f9 | pause | media). Same key and still running = no-op.
    pub fn set(&self, key: &str) {
        let key = key.trim().to_ascii_lowercase();
        let mut running = self.running.lock();
        if let Some(r) = running.as_ref() {
            let alive = r.thread.as_ref().is_some_and(|t| !t.is_finished());
            if r.key == key && alive {
                return;
            }
        } else if key == "off" {
            return;
        }
        if let Some(r) = running.take() {
            stop(r);
        }
        if !(cfg!(windows) || cfg!(target_os = "macos")) || key == "off" {
            return;
        }
        let stopf = Arc::new(AtomicBool::new(false));
        let tid = Arc::new(AtomicU32::new(0));
        let cbs = self.cbs.clone();
        let thread = if key == "rctrl" {
            let s = stopf.clone();
            std::thread::Builder::new().name("help-key".into()).spawn(move || poll(lone_key(), true, s, cbs)).ok()
        } else if cfg!(target_os = "macos") {
            // the Mac: F8/F9 are polled (no RegisterHotKey); the rest isn't offered there
            let code = match key.as_str() {
                #[cfg(target_os = "macos")]
                "f8" => Some(crate::mac::KEY_F8 as i32),
                #[cfg(target_os = "macos")]
                "f9" => Some(crate::mac::KEY_F9 as i32),
                _ => None,
            };
            match code {
                Some(c) => {
                    let s = stopf.clone();
                    std::thread::Builder::new().name("help-key".into()).spawn(move || poll(c, false, s, cbs)).ok()
                }
                None => {
                    log::warn!("help key {key:?} isn't available on the Mac");
                    None
                }
            }
        } else if let Some(vk) = registered_vk(&key) {
            let (ready_tx, ready_rx) = crossbeam_channel::bounded::<()>(1);
            let (s, t, k) = (stopf.clone(), tid.clone(), key.clone());
            let h = std::thread::Builder::new()
                .name("help-key".into())
                .spawn(move || registered(vk, &k, s, t, cbs, ready_tx))
                .ok();
            let _ = ready_rx.recv_timeout(Duration::from_secs(2));
            h
        } else {
            log::warn!("unknown help key {key:?}");
            None
        };
        *running = Some(Running { key, stop: stopf, tid, thread });
    }

    pub fn stop(&self) {
        if let Some(r) = self.running.lock().take() {
            stop(r);
        }
    }
}

impl Drop for HelpKey {
    fn drop(&mut self) {
        self.stop();
    }
}

fn stop(mut r: Running) {
    r.stop.store(true, Ordering::SeqCst);
    #[cfg(windows)]
    {
        let tid = r.tid.load(Ordering::SeqCst);
        if tid != 0 {
            unsafe {
                use windows::Win32::Foundation::{LPARAM, WPARAM};
                let _ = windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
    if let Some(t) = r.thread.take() {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !t.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if t.is_finished() {
            let _ = t.join();
        }
    }
}

/// Poll a key every 25 ms. `lone` = Right Ctrl rules (shortcuts ignored); else plain press/hold.
fn poll(vk: i32, lone: bool, stop: Arc<AtomicBool>, cbs: Callbacks) {
    log::info!("help key: polling 0x{vk:02X} (hold to talk)");
    let stopped = || stop.load(Ordering::SeqCst);
    while !stopped() {
        std::thread::sleep(Duration::from_millis(25));
        if !key_down(vk) {
            continue;
        }
        if lone {
            if others_down() {
                // already part of a shortcut before Ctrl went down
                while key_down(vk) && !stopped() {
                    std::thread::sleep(Duration::from_millis(25));
                }
                continue;
            }
            watch_lone_key(
                || key_down(vk) && !stopped(),
                others_down,
                &*cbs.tap,
                &*cbs.hold_start,
                &*cbs.hold_end,
                HOLD_S,
                mono(),
                real_sleep,
            );
        } else {
            watch_press(|| key_down(vk) && !stopped(), &*cbs.tap, &*cbs.hold_start, &*cbs.hold_end, HOLD_S, mono(), real_sleep);
        }
    }
}

#[allow(unused_variables)]
fn registered(vk: u32, key: &str, stop: Arc<AtomicBool>, tid: Arc<AtomicU32>, cbs: Callbacks, ready: crossbeam_channel::Sender<()>) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey};
        use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG};
        tid.store(GetCurrentThreadId(), Ordering::SeqCst);
        let ok = RegisterHotKey(None, 1, HOT_KEY_MODIFIERS(MOD_NOREPEAT), vk).is_ok();
        let _ = ready.send(());
        if !ok {
            log::warn!("help key {key} is taken by another program; watching it instead");
            tid.store(0, Ordering::SeqCst);
            poll(vk as i32, false, stop, cbs);
            return;
        }
        log::info!("help key: {key}");
        let mut msg = MSG::default();
        while !stop.load(Ordering::SeqCst) && GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_HOTKEY {
                let v = vk as i32;
                watch_press(|| key_down(v), &*cbs.tap, &*cbs.hold_start, &*cbs.hold_end, HOLD_S, mono(), real_sleep);
            }
        }
        let _ = UnregisterHotKey(None, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// A fake key held for `hold` seconds, with another key pressed at `other_at` (if any).
    fn run_lone(hold: f64, other_at: Option<f64>) -> (Press, Vec<&'static str>) {
        let t = Cell::new(0.0);
        let events = RefCell::new(vec![]);
        let r = watch_lone_key(
            || t.get() < hold,
            || other_at.is_some_and(|o| t.get() >= o),
            &|| events.borrow_mut().push("tap"),
            &|| events.borrow_mut().push("hold_start"),
            &|| events.borrow_mut().push("hold_end"),
            HOLD_S,
            || t.get(),
            |s| t.set(t.get() + s),
        );
        (r, events.into_inner())
    }

    #[test]
    fn lone_key_tap_hold_combo() {
        assert_eq!(run_lone(0.2, None), (Press::Tap, vec!["tap"]));
        assert_eq!(run_lone(2.0, None), (Press::Hold, vec!["hold_start", "hold_end"]));
        assert_eq!(run_lone(0.2, Some(0.1)), (Press::Combo, vec![]));
        // another key after the hold started doesn't cancel the hold
        assert_eq!(run_lone(2.0, Some(1.0)), (Press::Hold, vec!["hold_start", "hold_end"]));
        // Ctrl held with C pressed before the hold time: a shortcut, even if held long
        assert_eq!(run_lone(3.0, Some(0.05)), (Press::Combo, vec![]));
    }

    #[test]
    fn registered_press_tap_and_hold() {
        for (hold, want) in [(0.1, Press::Tap), (1.0, Press::Hold)] {
            let t = Cell::new(0.0);
            let n = Cell::new(0);
            let r = watch_press(|| t.get() < hold, &|| n.set(n.get() + 1), &|| n.set(n.get() + 10), &|| n.set(n.get() + 100), HOLD_S, || t.get(), |s| t.set(t.get() + s));
            assert_eq!(r, want);
            assert_eq!(n.get(), if want == Press::Tap { 1 } else { 110 });
        }
    }

    #[test]
    fn keys() {
        assert_eq!(registered_vk("f8"), Some(0x77));
        assert_eq!(registered_vk("media"), Some(0xB3));
        assert_eq!(registered_vk("rctrl"), None);
        let hk = HelpKey::new(|| {}, || {}, || {});
        hk.set("off");
        assert_eq!(hk.key(), "off");
        hk.set("rctrl");
        if cfg!(windows) {
            assert_eq!(hk.key(), "rctrl");
        }
        hk.set("off");
        assert_eq!(hk.key(), "off");
    }
}
