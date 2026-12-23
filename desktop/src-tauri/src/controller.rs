//! The controller: what Alo is doing, and what each window shows.
//!
//! One `Core` (behind an Arc) owns the state. Shared state lives in ONE mutex (`St`) and every
//! check-and-set happens under it, so two quick presses can never start two recordings or two
//! sessions (a race in the Python app). Slow work (listening, sessions, network) runs on worker
//! threads; windows get whole snapshots by events, so a reloaded window never shows stale state.
mod family_help;

use crate::ai::{self, HelpSession, SessionOutcome, SessionUi};
use crate::audio::{self, Ear, MicState};
use crate::config::{self, Config};
use crate::logbook::Logbook;
use crate::voice::{self, EchoCanceller, Listener, ListenOpts, Speaker, StopWatcher, WakeWatcher};
use crate::windows::{self as w, Windows};
use crate::words::{self, t, tf};
use parking_lot::{Mutex, RwLock};
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

const FOLLOW_UP_SECONDS: f32 = 8.0;
const FOLLOW_UP_WINDOW: f64 = 60.0;
/// Turns in a row that start with no press and no "Alo" (follow-ups, talking over an answer).
/// A TV in the room can sound like her; past this she says "Alo" or presses the key again.
const MAX_UNASKED_TURNS: u8 = 3;
const UNSURE: f32 = -1.0;
const COMPANY_AFTER: f64 = 7.0;
const EVENING: &str = "21:00-07:00";

static CORRECTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(?:no|nope|not quite|不是|不对)\b[,，.!\s]*(?:i said|i meant|i asked|我说的是|我是说|我问的是)?[,，:\s]*").unwrap()
});
static SPOKEN: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    let r = |p: &str| Regex::new(&format!("(?i){p}")).unwrap();
    vec![
        ("slower", r(r"^\W*(?:please\W+)?(?:talk|speak|go)\W+(?:a\W+bit\W+|more\W+)?slow(?:er|ly)|^\W*slow\W+down|说慢(?:一)?点|慢(?:一)?点说")),
        ("faster", r(r"^\W*(?:please\W+)?(?:talk|speak|go)\W+(?:a\W+bit\W+)?(?:faster|quicker)|^\W*speed\W+up|说快(?:一)?点")),
        ("louder", r(r"^\W*(?:please\W+)?(?:talk|speak)?\W*(?:a\W+bit\W+)?louder|^\W*i\W+can'?t\W+hear\W+you|大声(?:一)?点|声音大(?:一)?点")),
        ("quieter", r(r"^\W*(?:please\W+)?(?:talk|speak)?\W*(?:a\W+bit\W+)?(?:quieter|softer|more\W+(?:quietly|softly))|^\W*too\W+loud|小声(?:一)?点|声音小(?:一)?点")),
    ]
});

fn now_secs() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

// ---------------------------------------------------------------------------------------------
// Window snapshots (contract.md)

#[derive(Serialize, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct FaceSnap {
    pub state: &'static str,
    pub mode: &'static str,
    pub level: f32,
    pub hide_shown: bool,
    pub lang: &'static str,
    pub font_size: u32,
    pub holding: bool,
    pub acting: bool,
}

#[derive(Serialize, Clone, PartialEq)]
pub struct ConfirmSnap {
    pub description: String,
    #[serde(rename = "allowVoice")]
    pub allow_voice: bool,
    /// instead of "Shall I do this for you?" and "Yes, do it"
    pub title: Option<String>,
    pub yes: Option<String>,
}

#[derive(Serialize, Clone, PartialEq)]
pub struct WarningSnap {
    pub title: String,
    pub text: String,
}

#[derive(Serialize, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PanelSnap {
    pub visible: bool,
    pub status: String,
    pub heard: String,
    pub text: String,
    pub highlight: String,
    pub typing: bool,
    pub helper: String,
    pub can_repeat: bool,
    pub lang: &'static str,
    pub font_size: u32,
    pub confirm: Option<ConfirmSnap>,
    pub warning: Option<WarningSnap>,
}

#[derive(Serialize, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PillSnap {
    pub state: &'static str,
    pub lang: &'static str,
    pub font_size: u32,
}

#[derive(Serialize, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct CoverSnap {
    pub visible: bool,
    pub lang: &'static str,
    pub font_size: u32,
    pub helper: String,
}

#[derive(Serialize, Clone, PartialEq, Default)]
pub struct Pointer {
    pub x: f64,
    pub y: f64,
    pub label: String,
}

#[derive(Default)]
struct Ui {
    face: FaceSnap,
    panel: PanelSnap,
    pill: PillSnap,
    cover: CoverSnap,
    pointers: Vec<Pointer>,
    pointers_at: Option<Instant>,
    pill_since: Option<Instant>,
}

// ---------------------------------------------------------------------------------------------
// Shared state

#[derive(Default)]
struct St {
    session: Option<Arc<HelpSession>>,
    listening: bool,
    holding: bool,
    done_now: bool,
    by_voice: bool,
    follow_up_until: Option<Instant>,
    /// turns since she last pressed the key, said "Alo" or typed (see MAX_UNASKED_TURNS)
    unasked_turns: u8,
    missed_until: Option<Instant>,
    paused_until: f64,
    preshot: Option<(Instant, ai::screen::Shot)>,
    covered: bool,
    setup_running: bool,
    last_answer: String,
    last_question: String,
    last_answer_at: Option<Instant>,
    waiting_for_internet: bool,
    night: bool,
    busy: bool,
    confirm: Option<crossbeam_channel::Sender<bool>>,
    /// a family member who is being let in, or is in (family_help.rs)
    visit: Option<family_help::Visit>,
    hear_test: Value,
    last_selftest: Vec<crate::selftest::Check>,
    /// Settings page wanted (request number, page, open the voice setup sheet). Part of state:settings,
    /// so a window that is still loading gets it too (a one-off event would be lost).
    settings_page: (u32, u32, bool),
}

pub struct Core {
    pub app: AppHandle,
    pub win: Windows,
    pub cfg: RwLock<Config>,
    st: Mutex<St>,
    ui: Mutex<Ui>,
    pub logbook: Arc<Logbook>,
    pub speaker: Arc<Speaker>,
    pub ear: OnceLock<Arc<Ear>>,
    pub listener: OnceLock<Arc<Listener>>,
    echo: Arc<EchoCanceller>,
    help_key: OnceLock<crate::hotkey::HelpKey>,
    watchers: Mutex<Option<(WakeWatcher, StopWatcher)>>,
    scanner: OnceLock<ai::scanner::ScamScanner>,
    pub wants_restart: AtomicBool,
    pub first_run: AtomicBool,
    started: Instant,
}

impl Core {
    pub fn new(app: AppHandle, cfg: Config) -> Arc<Core> {
        let speaker = Speaker::new(&cfg.tts_voice, &cfg.tts_voice_zh);
        let core = Arc::new(Core {
            win: Windows::new(app.clone()),
            app,
            cfg: RwLock::new(cfg),
            st: Mutex::new(St::default()),
            ui: Mutex::new(Ui::default()),
            logbook: Arc::new(Logbook::open()),
            speaker,
            ear: OnceLock::new(),
            listener: OnceLock::new(),
            echo: Arc::new(EchoCanceller::new()),
            help_key: OnceLock::new(),
            watchers: Mutex::new(None),
            scanner: OnceLock::new(),
            wants_restart: AtomicBool::new(false),
            first_run: AtomicBool::new(false),
            started: Instant::now(),
        });
        {
            let mut ui = core.ui.lock();
            ui.face.state = "idle";
            ui.face.mode = "idle";
            ui.pill.state = "off";
        }
        core
    }

    fn cfg(&self) -> Config {
        self.cfg.read().clone()
    }

    fn lang(&self) -> &'static str {
        words::current()
    }

    fn font_size(&self) -> u32 {
        self.cfg.read().font_size
    }

    // ------------------------------------------------------------------ start

    /// Everything after the windows exist (Python `start_helper` + Controller.__init__).
    pub fn start(self: &Arc<Self>, settings: Option<Value>) {
        if let Some(s) = settings.as_ref() {
            let mut c = self.cfg.write();
            c.apply_server(s);
            let _ = config::save(&c);
        }
        let lang = words::setting(&self.cfg.read().language);
        if lang != "auto" {
            words::set_language(lang);
        }
        // the microphone and the ears
        let me = Arc::downgrade(self);
        let ear = Ear::start(move || me.upgrade().map(|c| c.cfg.read().mic_device.clone()).unwrap_or_else(|| "auto".into()));
        {
            let me = Arc::downgrade(self);
            ear.on_state_change(move |s| {
                if let Some(c) = me.upgrade() {
                    c.on_mic_state(s)
                }
            });
            let sp = self.speaker.clone();
            ear.set_quiet(move || sp.idle());
        }
        let _ = self.ear.set(ear.clone());
        let listener = Listener::new(ear, lang);
        let _ = self.listener.set(listener);
        {
            let me = Arc::downgrade(self);
            self.speaker.on_sentence(move |s| {
                if let Some(c) = me.upgrade() {
                    c.update_panel(|p| p.highlight = s.clone());
                }
            });
        }
        // the help key
        let (a, b, c) = (Arc::downgrade(self), Arc::downgrade(self), Arc::downgrade(self));
        let hk = crate::hotkey::HelpKey::new(
            move || {
                if let Some(x) = a.upgrade() {
                    x.on_help()
                }
            },
            move || {
                if let Some(x) = b.upgrade() {
                    x.on_hold()
                }
            },
            move || {
                if let Some(x) = c.upgrade() {
                    x.st.lock().holding = false;
                }
            },
        );
        let _ = self.help_key.set(hk);
        self.apply_local();
        self.start_scanner();
        // Alo's spot, then show
        let spot = self.logbook.get_state("alo_spot").and_then(|v| serde_json::from_value(v).ok());
        self.win.restore(spot);
        self.win.show(w::FACE, false);
        self.emit_all();
        // housekeeping
        let lb = self.logbook.clone();
        thread::Builder::new()
            .name("tidy".into())
            .spawn(move || {
                let gone = lb.prune(90);
                if gone > 0 {
                    log::info!("tidied {gone} old log entries");
                }
                if let Ok(exe) = std::env::current_exe() {
                    if !cfg!(debug_assertions) {
                        crate::win::keepalive::ensure(&exe);
                    }
                }
            })
            .ok();
        self.speaker.warm(&[
            words::t_in("greet", "en"),
            words::t_in("greet", "zh"),
            words::t_in("looking_say", "en"),
            words::t_in("looking_say", "zh"),
        ]);
        if self.first_run.load(Ordering::SeqCst) {
            self.speaker.say(&t("hello_first"));
        }
        self.start_threads();
        let me = self.clone();
        thread::spawn(move || {
            if me.cfg.read().help_key_push {
                thread::sleep(Duration::from_secs(4));
                me.push_help_key();
            }
        });
        if !self.cfg.read().tour_done {
            let me = self.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(6));
                me.show_tour();
            });
        }
        let me = self.clone();
        thread::spawn(move || {
            // RustDesk left on by an Alo that stopped in the middle of a visit
            if crate::win::gate::available() && crate::win::gate::is_on() && me.st.lock().visit.is_none() {
                crate::win::gate::close();
            }
            me.report_remote();
            thread::sleep(Duration::from_secs(20));
            me.report_devices();
        });
    }

    fn start_threads(self: &Arc<Self>) {
        // face state, ducking and label: every 80 ms
        let me = Arc::downgrade(self);
        thread::Builder::new()
            .name("tick".into())
            .spawn(move || {
                let mut n: u64 = 0;
                while let Some(c) = me.upgrade() {
                    c.tick();
                    c.win.hits.update(&c.win);
                    if n % 750 == 0 {
                        c.every_minute();
                    }
                    if n % 375 == 0 && n > 0 {
                        // 30 s
                        if c.win.rescue() {
                            c.save_spot();
                        }
                    }
                    if n % 45000 == 750 {
                        // an hour (first at 1 min)
                        c.maybe_weekly_summary();
                    }
                    n += 1;
                    drop(c);
                    thread::sleep(Duration::from_millis(80));
                }
            })
            .ok();
        // the pill's voice bars: ~30 a second while it shows
        let me = Arc::downgrade(self);
        thread::Builder::new()
            .name("pill-level".into())
            .spawn(move || {
                while let Some(c) = me.upgrade() {
                    let pill = matches!(c.ui.lock().pill.state, "listen" | "hold");
                    let settings = c.win.visible(w::SETTINGS);
                    let on = pill || settings;
                    let rms = c.ear.get().map(|e| e.rms()).unwrap_or(0.0);
                    if pill {
                        let _ = c.app.emit_to(w::PILL, "level:pill", json!({ "rms": rms }));
                    }
                    if settings {
                        let _ = c.app.emit_to(w::SETTINGS, "level:settings", json!({ "rms": rms }));
                    }
                    drop(c);
                    thread::sleep(Duration::from_millis(if on { 33 } else { 150 }));
                }
            })
            .ok();
        // live messages from the family
        if let Some(remote) = crate::remote::Remote::current() {
            let rx = crate::live::start_live(remote);
            let me = Arc::downgrade(self);
            thread::Builder::new()
                .name("live-in".into())
                .spawn(move || {
                    for msg in rx.iter() {
                        let Some(c) = me.upgrade() else { break };
                        c.on_live(msg);
                    }
                })
                .ok();
        }
        // updates
        let me = Arc::downgrade(self);
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(180)).await;
            loop {
                let Some(c) = me.upgrade() else { break };
                c.check_updates_now().await;
                drop(c);
                tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
            }
        });
    }

    fn tick(self: &Arc<Self>) {
        let (listening, holding, missed, session, busy) = {
            let st = self.st.lock();
            (
                st.listening,
                st.holding,
                st.missed_until.map(|t| Instant::now() < t).unwrap_or(false),
                st.session.is_some(),
                st.busy,
            )
        };
        let talking = !self.speaker.idle();
        let state = if listening {
            "listening"
        } else if missed {
            "missed"
        } else if talking {
            "talking"
        } else if session {
            "thinking"
        } else {
            "idle"
        };
        let mode = if busy {
            "busy"
        } else if listening && !holding {
            "done"
        } else if talking {
            "speaking"
        } else {
            "idle"
        };
        let level = if listening { self.ear.get().map(|e| e.level()).unwrap_or(0.0) } else { 0.0 };
        // talking over Alo: turn it down while she speaks, back up gently
        if let Some(ear) = self.ear.get() {
            if talking && ear.talk_over_recent(0.6) {
                self.speaker.set_duck(0.3);
            } else if self.speaker.duck() < 1.0 {
                self.speaker.set_duck((self.speaker.duck() + 0.08).min(1.0));
            }
        }
        let acting = self.win.is_away();
        let snap = FaceSnap {
            state,
            mode,
            level: (level * 100.0).round() / 100.0,
            hide_shown: !busy && mode == "idle" && !acting && state == "idle",
            lang: self.lang(),
            font_size: self.font_size(),
            holding,
            acting,
        };
        let changed = {
            let mut ui = self.ui.lock();
            // pointers clear themselves after 30 s
            if ui.pointers_at.map(|t| t.elapsed() > Duration::from_secs(30)).unwrap_or(false) {
                ui.pointers.clear();
                ui.pointers_at = None;
                drop(ui);
                self.emit_pointers();
                ui = self.ui.lock();
            }
            // the pill never stays up by itself for more than a minute
            if ui.pill.state != "off" && ui.pill_since.map(|t| t.elapsed() > Duration::from_secs(60)).unwrap_or(false) {
                drop(ui);
                self.set_pill("off");
                ui = self.ui.lock();
            }
            if ui.face != snap {
                ui.face = snap.clone();
                true
            } else {
                false
            }
        };
        if changed {
            let _ = self.app.emit_to(w::FACE, "state:face", snap);
        }
    }

    fn every_minute(self: &Arc<Self>) {
        let paused = self.st.lock().paused_until;
        if paused > 0.0 && now_secs() >= paused {
            self.pause(false);
        }
        let want = self.cfg.read().night_quieter && self.is_evening();
        if want != self.st.lock().night {
            self.apply_local();
        }
    }

    // ------------------------------------------------------------------ window state

    pub fn emit_all(&self) {
        let (face, panel, pill, cover) = {
            let mut ui = self.ui.lock();
            let (lang, fs) = (self.lang(), self.font_size());
            ui.face.lang = lang;
            ui.face.font_size = fs;
            ui.panel.lang = lang;
            ui.panel.font_size = fs;
            ui.panel.helper = self.cfg.read().helper_name.clone();
            ui.pill.lang = lang;
            ui.pill.font_size = fs;
            ui.cover.lang = lang;
            ui.cover.font_size = fs;
            ui.cover.helper = self.cfg.read().helper_name.clone();
            (ui.face.clone(), ui.panel.clone(), ui.pill.clone(), ui.cover.clone())
        };
        let _ = self.app.emit_to(w::FACE, "state:face", face);
        let _ = self.app.emit_to(w::PANEL, "state:panel", panel);
        let _ = self.app.emit_to(w::PILL, "state:pill", pill);
        let _ = self.app.emit_to(w::COVER, "state:cover", cover);
        self.emit_pointers();
    }

    /// A window (re)loaded: send its whole state.
    pub fn ui_ready(self: &Arc<Self>, label: &str) {
        match label {
            w::SETTINGS => self.emit_settings(None),
            w::MENU => {
                let _ = self.app.emit_to(w::MENU, "state:menu", json!({"lang": self.lang(), "fontSize": self.font_size()}));
            }
            w::TOUR => {
                let _ = self.app.emit_to(w::TOUR, "state:tour", json!({"lang": self.lang(), "fontSize": self.font_size()}));
            }
            _ => self.emit_all(),
        }
    }

    fn emit_pointers(&self) {
        let pts = self.ui.lock().pointers.clone();
        let _ = self.app.emit_to(w::POINTERS, "state:pointers", json!({ "points": pts }));
        if pts.is_empty() {
            self.win.hide(w::POINTERS);
        } else {
            self.win.show(w::POINTERS, false);
        }
    }

    /// Change the panel, send it, show/hide/place its window to match.
    pub fn update_panel(&self, f: impl FnOnce(&mut PanelSnap)) {
        let (snap, was) = {
            let mut ui = self.ui.lock();
            let was = ui.panel.visible;
            f(&mut ui.panel);
            ui.panel.lang = self.lang();
            ui.panel.font_size = self.font_size();
            ui.panel.helper = self.cfg.read().helper_name.clone();
            ui.panel.can_repeat = !self.st.lock().last_answer.is_empty();
            (ui.panel.clone(), was)
        };
        let _ = self.app.emit_to(w::PANEL, "state:panel", snap.clone());
        if snap.visible && !was {
            if let Some(p) = self.win.place_beside(w::PANEL) {
                if let Some(win) = self.win.get(w::PANEL) {
                    let _ = win.set_position(tauri::PhysicalPosition::new(p.0, p.1));
                }
            }
            self.win.show(w::PANEL, snap.confirm.is_some());
        } else if !snap.visible && was {
            self.win.hide(w::PANEL);
        } else if snap.visible && snap.confirm.is_some() {
            self.win.show(w::PANEL, true);
        }
    }

    fn show_status(&self, text: &str) {
        let text = text.to_owned();
        self.update_panel(|p| {
            p.status = text;
            p.visible = true;
        });
    }

    /// Something stops her talking to Alo (mic muted, no mic): say so on a clean panel, with the
    /// typing box open, since typing still works.
    fn show_problem(&self, text: &str) {
        let text = text.to_owned();
        self.update_panel(|p| {
            p.status = text;
            p.text.clear();
            p.heard.clear();
            p.highlight.clear();
            p.typing = true;
            p.visible = true;
        });
    }

    fn show_heard(&self, text: &str) {
        let text = text.to_owned();
        self.update_panel(|p| p.heard = text);
    }

    fn show_answer(&self, text: &str) {
        let text = text.to_owned();
        self.update_panel(|p| {
            p.text = text;
            p.highlight.clear();
            p.visible = true;
        });
    }

    pub fn set_pill(&self, state: &'static str) {
        // nothing else to show: say that someone is helping, for as long as they are
        let state = if state == "off" && self.visit_open() { "help" } else { state };
        let snap = {
            let mut ui = self.ui.lock();
            if ui.pill.state == state {
                return;
            }
            ui.pill.state = state;
            ui.pill.lang = self.lang();
            ui.pill.font_size = self.font_size();
            ui.pill_since = Some(Instant::now());
            ui.pill.clone()
        };
        let _ = self.app.emit_to(w::PILL, "state:pill", snap);
        if state == "off" {
            self.win.hide(w::PILL);
        } else {
            self.win.place_pill();
            self.win.show(w::PILL, false);
        }
    }

    // ------------------------------------------------------------------ entry points

    /// Button click, help-key tap, tray "Ask", wake word without a question.
    pub fn on_help(self: &Arc<Self>) {
        self.st.lock().unasked_turns = 0;
        enum Next {
            Stop,
            Listen,
            Nothing,
        }
        let next = {
            let mut st = self.st.lock();
            if st.session.is_some() {
                Next::Stop
            } else if st.listening {
                if !st.holding {
                    st.done_now = true;
                }
                Next::Nothing
            } else if !self.speaker.idle() {
                self.speaker.stop();
                st.follow_up_until = None;
                Next::Nothing
            } else if !self.cfg.read().voice_input {
                Next::Nothing
            } else {
                st.listening = true; // claimed here, so a second press can't start a second recording
                st.done_now = false;
                Next::Listen
            }
        };
        match next {
            Next::Stop => self.stop_now(),
            Next::Listen => {
                self.update_panel(|p| {
                    p.heard.clear();
                    p.status.clear();
                    p.text = t("listening_now");
                    p.visible = true;
                });
                let me = self.clone();
                thread::spawn(move || me.listen_then_ask(false));
            }
            Next::Nothing => {
                if !self.cfg.read().voice_input && self.st.lock().session.is_none() {
                    // no voice: open the typing box
                    self.update_panel(|p| {
                        p.typing = true;
                        p.visible = true;
                    });
                }
            }
        }
    }

    /// Press and hold (button or help key): talk while holding.
    pub fn on_hold(self: &Arc<Self>) {
        if self.st.lock().session.is_some() {
            self.stop_now();
        }
        {
            let mut st = self.st.lock();
            if st.listening || !self.cfg.read().voice_input {
                return;
            }
            st.listening = true;
            st.holding = true;
            st.done_now = false;
        }
        self.speaker.stop();
        self.update_panel(|p| {
            p.heard.clear();
            p.status.clear();
            p.text = t("listening_now");
            p.visible = true;
        });
        let me = self.clone();
        thread::spawn(move || me.listen_then_ask(true));
    }

    pub fn hold_end(&self) {
        self.st.lock().holding = false;
    }

    /// Done: send what she said now.
    pub fn finish_talking(&self) {
        let mut st = self.st.lock();
        if st.listening && !st.holding {
            st.done_now = true;
        }
    }

    pub fn stop_now(self: &Arc<Self>) {
        let confirm = {
            let mut st = self.st.lock();
            if let Some(s) = &st.session {
                s.cancel();
            }
            st.follow_up_until = None;
            st.confirm.take()
        };
        if let Some(tx) = confirm {
            let _ = tx.send(false);
        }
        self.set_pill("off");
        self.speaker.stop();
        self.ui.lock().pointers.clear();
        self.emit_pointers();
        self.win.fly_home();
        self.update_panel(|p| {
            p.confirm = None;
            p.highlight.clear();
            p.status = t("stopped");
            p.visible = true;
        });
    }

    fn on_interrupt(self: &Arc<Self>, text: String) {
        if self.st.lock().session.is_some() || voice::text::is_filler(&text) {
            return; // "mm-hm" while Alo talks is listening along, not talking over it
        }
        if !self.unasked_turn_ok(&text) {
            return;
        }
        self.speaker.stop();
        self.follow_language();
        let me = self.clone();
        thread::spawn(move || me.handle_heard(Some(text), false));
    }

    /// May speech she didn't start with a press or "Alo" become a question? Not when it is in
    /// another language than the one Alo is speaking (a TV, a visitor), and not past
    /// MAX_UNASKED_TURNS in a row. Counts the turn when it may.
    fn unasked_turn_ok(&self, heard: &str) -> bool {
        if voice::find_wake(heard).0 {
            self.st.lock().unasked_turns = 0;
            return true;
        }
        if !voice::text::same_language(heard, words::current()) {
            log::info!("speech in another language while Alo talks: left alone");
            return false;
        }
        let mut st = self.st.lock();
        if st.unasked_turns >= MAX_UNASKED_TURNS {
            log::info!("{MAX_UNASKED_TURNS} turns in a row with no press or \"Alo\": waiting for her");
            return false;
        }
        st.unasked_turns += 1;
        true
    }

    fn on_wake(self: &Arc<Self>, rest: String) {
        {
            let st = self.st.lock();
            if st.session.is_some() || st.listening {
                return;
            }
        }
        self.st.lock().unasked_turns = 0;
        self.logbook.add("wake_word", json!({ "with_question": !rest.is_empty() }));
        let me = self.clone();
        thread::spawn(move || me.grab_screen());
        self.follow_language();
        if voice::is_question(&rest) {
            self.chime("heard");
            self.show_heard(&rest);
            self.set_pill("think");
            self.ask(&rest, true);
        } else {
            self.on_help();
        }
    }

    // ------------------------------------------------------------------ listening

    fn listen_then_ask(self: &Arc<Self>, hold: bool) {
        let mut heard = None;
        let mut asked = true;
        if self.check_mic() {
            let chime = self.chime("listening");
            if chime > 0.0 {
                thread::sleep(Duration::from_secs_f32(chime + 0.05));
            } else {
                self.speaker.say_wait(&t("greet"));
            }
            if hold && !self.st.lock().holding {
                asked = false; // let go during the chime
            } else if let Some(listener) = self.listener.get() {
                self.set_pill(if hold { "hold" } else { "listen" });
                self.st.lock().done_now = false;
                let (a, b, c) = (Arc::downgrade(self), Arc::downgrade(self), Arc::downgrade(self));
                heard = listener.listen_once(ListenOpts {
                    timeout: 8.0,
                    phrase_limit: if hold { 60.0 } else { 25.0 },
                    live: Some(Box::new(move |s| {
                        if let Some(x) = a.upgrade() {
                            x.show_heard(&format!("…{s}"));
                        }
                    })),
                    until: if hold {
                        Some(Box::new(move || b.upgrade().map(|x| !x.st.lock().holding).unwrap_or(true)))
                    } else {
                        None
                    },
                    finish: Some(Box::new(move || c.upgrade().map(|x| x.st.lock().done_now).unwrap_or(true))),
                    end_pause: None,
                    cancelled: None,
                });
            }
        }
        {
            let mut st = self.st.lock();
            st.listening = false;
            st.holding = false;
        }
        self.set_pill(if heard.is_some() { "think" } else { "off" });
        if !asked {
            return;
        }
        self.follow_language();
        self.handle_heard(heard, false);
    }

    fn check_mic(&self) -> bool {
        if let Some((muted, _)) = crate::win::volume::sound_state(true) {
            if muted {
                if self.cfg.read().auto_volume && crate::win::volume::fix_sound(true, 0.3) {
                    log::info!("microphone was muted; turned it on");
                    self.show_status(&t("mic_unmuted"));
                } else {
                    self.show_problem(&t("mic_muted"));
                    return false;
                }
            }
        }
        match self.ear.get().map(|e| e.state()) {
            Some(MicState::NoMicrophone) | None => {
                self.show_problem(&t("no_mic"));
                false
            }
            Some(MicState::Silent) => {
                self.show_status(&t("mic_silent"));
                true
            }
            _ => true,
        }
    }

    fn handle_heard(self: &Arc<Self>, heard: Option<String>, need_question: bool) {
        // a lone "嗯" or "um" is a thinking noise, not a question: treat it as nothing heard
        let heard = heard.map(|h| h.trim().to_owned()).filter(|h| !voice::text::is_filler(h));
        let Some(mut heard) = heard else {
            self.set_pill("off");
            if !need_question {
                self.st.lock().missed_until = Some(Instant::now() + Duration::from_secs(2));
                self.chime("missed");
                // the "I'm listening" line goes; only "didn't catch that" stays
                self.update_panel(|p| {
                    p.text.clear();
                    p.heard.clear();
                    p.status = t("didnt_catch");
                    p.typing = true; // the message says "type below": the box has to be there
                    p.visible = true;
                });
            }
            return;
        };
        self.show_heard(&heard);
        if self.is_pardon(&heard) {
            self.set_pill("off");
            self.chime("heard");
            let last = self.st.lock().last_answer.clone();
            self.speaker.say(&last);
            return;
        }
        if self.spoken_setting(&heard) || (need_question && !voice::is_question(&heard)) {
            self.set_pill("off");
            return;
        }
        self.chime("heard");
        if let Some(listener) = self.listener.get() {
            if listener.last_confidence() < UNSURE && heard.chars().count() > 2 {
                match self.check_heard_right(&heard) {
                    Some(h) => heard = h,
                    None => return,
                }
            }
        }
        self.ask(&heard, true);
    }

    fn is_pardon(&self, heard: &str) -> bool {
        let st = self.st.lock();
        if st.last_answer.is_empty() || st.last_answer_at.map(|t| t.elapsed() > Duration::from_secs(300)).unwrap_or(true) {
            return false;
        }
        if heard.split_whitespace().count() > 6 {
            return false;
        }
        let pattern = format!(r"(?i)^\W*(?:{})\W*(?:please)?\W*$", t("pardon_words"));
        Regex::new(&pattern).map(|r| r.is_match(&heard.to_lowercase())).unwrap_or(false)
    }

    fn spoken_setting(self: &Arc<Self>, heard: &str) -> bool {
        if heard.chars().count() > 60 {
            return false;
        }
        let Some((what, _)) = SPOKEN.iter().find(|(_, r)| r.is_match(heard)) else { return false };
        let (speed, vol) = {
            let c = self.cfg.read();
            (c.speech_speed, c.alo_volume)
        };
        let r2 = |x: f32| (x * 100.0).round() / 100.0;
        let (key, value) = match *what {
            "slower" => ("speech_speed", r2((speed - 0.1).max(0.6))),
            "faster" => ("speech_speed", r2((speed + 0.1).min(1.4))),
            "louder" => ("alo_volume", r2((vol + 0.2).min(1.5))),
            _ => ("alo_volume", r2((vol - 0.2).max(0.3))),
        };
        self.chime("heard");
        self.change_settings(&json!({ key: value }));
        if *what == "louder" && self.cfg.read().auto_volume {
            thread::spawn(|| crate::win::volume::fix_sound(false, 0.5));
        }
        self.speaker.say(&t(&format!("{what}_ok")));
        true
    }

    fn check_heard_right(self: &Arc<Self>, heard: &str) -> Option<String> {
        let q = tf("did_you_say", &[("q", heard)]);
        self.show_status(&q);
        self.speaker.say_wait(&q);
        self.st.lock().listening = true;
        self.set_pill("listen");
        let me = Arc::downgrade(self);
        let reply = self.listener.get().and_then(|l| {
            l.listen_once(ListenOpts {
                timeout: 6.0,
                phrase_limit: 20.0,
                live: Some(Box::new(move |s| {
                    if let Some(x) = me.upgrade() {
                        x.show_heard(&format!("…{s}"));
                    }
                })),
                until: None,
                finish: None,
                end_pause: None,
                cancelled: None,
            })
        });
        self.st.lock().listening = false;
        self.set_pill("think");
        let Some(reply) = reply else { return Some(heard.to_owned()) };
        let fixed = CORRECTION.replace(&reply, "").trim().to_owned();
        if !fixed.is_empty() && fixed != reply && voice::is_question(&fixed) {
            self.show_heard(&fixed);
            return Some(fixed);
        }
        match voice::interpret_yes_no(&reply) {
            Some(false) => {
                self.speaker.say_wait(&t("say_again"));
                let ok = {
                    let mut st = self.st.lock();
                    if st.listening {
                        false
                    } else {
                        st.listening = true;
                        true
                    }
                };
                if ok {
                    let me = self.clone();
                    thread::spawn(move || me.listen_then_ask(false));
                }
                None
            }
            None if voice::is_question(&reply) => Some(reply),
            _ => Some(heard.to_owned()),
        }
    }

    fn chime(&self, kind: &str) -> f32 {
        let c = self.cfg.read();
        if !c.chimes {
            return 0.0;
        }
        audio::chime(kind, c.alo_volume, &c.speaker_device)
    }

    fn grab_screen(&self) {
        if let Ok(shot) = ai::screen::capture(ai::screen::MAX_EDGE, ai::screen::MAX_TOKENS) {
            self.st.lock().preshot = Some((Instant::now(), shot));
        }
    }

    // ------------------------------------------------------------------ sessions

    pub fn ask(self: &Arc<Self>, question: &str, by_voice: bool) {
        // the Mac shows Alo only the desktop picture until Screen Recording is allowed for it
        #[cfg(target_os = "macos")]
        if !crate::mac::can_see_screen(false) {
            log::info!("can't see the screen yet: Screen Recording isn't allowed");
            crate::mac::open_privacy("ScreenCapture");
            self.show_heard(question);
            self.show_problem(&t("mac_need_screen"));
            self.speaker.say(&t("mac_need_screen"));
            return;
        }
        let session = {
            let mut st = self.st.lock();
            if st.session.is_some() {
                return;
            }
            st.by_voice = by_voice;
            if !by_voice {
                st.unasked_turns = 0; // typed: she is plainly there
            }
            let s = HelpSession::new(self.cfg(), self.logbook.clone(), Arc::new(Bridge(Arc::downgrade(self))), by_voice);
            if let Some((at, shot)) = st.preshot.take() {
                if at.elapsed() < Duration::from_secs(30) {
                    s.set_preshot(shot);
                }
            }
            st.last_question = question.to_owned();
            st.session = Some(s.clone());
            st.busy = true;
            s
        };
        if words::setting(&self.cfg.read().language) == "auto" && words::has_chinese(question) {
            self.set_language("zh");
        }
        // the question goes on the panel's top line (typed ones too); the body says what she hears
        self.show_heard(question);
        self.show_answer(&t("looking_say"));
        self.speaker.say(&t("looking_say"));
        let (me, q, s) = (self.clone(), question.to_owned(), session.clone());
        thread::Builder::new().name("session".into()).spawn(move || me.run_session(s, q)).ok();
        let me = self.clone();
        thread::spawn(move || me.keep_her_company(session));
    }

    fn keep_her_company(&self, session: Arc<HelpSession>) {
        let started = Instant::now();
        let mut n = 0usize;
        loop {
            thread::sleep(Duration::from_millis(500));
            let same = self.st.lock().session.as_ref().map(|s| Arc::ptr_eq(s, &session)).unwrap_or(false);
            if !same || session.cancelled() {
                return;
            }
            if self.st.lock().confirm.is_some() || !self.speaker.idle() {
                continue;
            }
            let quiet_for = self.speaker.quiet_for().min(started.elapsed()).as_secs_f64();
            if quiet_for > COMPANY_AFTER + 2.0 * (n.min(3) as f64) {
                self.speaker.say(&t(&format!("working_{}", n % 3 + 1)));
                n += 1;
            }
        }
    }

    fn run_session(self: &Arc<Self>, session: Arc<HelpSession>, question: String) {
        self.check_sound();
        let t0 = Instant::now();
        let outcome = session.run(&question);
        log::info!("timing: session took {:.1}s", t0.elapsed().as_secs_f64());
        {
            let mut st = self.st.lock();
            st.session = None;
            st.busy = false;
            st.confirm = None;
        }
        self.win.fly_home();
        let answer = match outcome {
            SessionOutcome::Answer(a) => a,
            SessionOutcome::Error(e) => e,
            SessionOutcome::Offline => self.offline_help(&question),
            SessionOutcome::Cancelled => {
                self.update_panel(|p| p.confirm = None);
                return;
            }
        };
        {
            let mut st = self.st.lock();
            st.last_answer = answer.clone();
            st.last_answer_at = Some(Instant::now());
        }
        self.set_pill("off");
        self.update_panel(|p| {
            p.text = answer.clone();
            p.status.clear();
            p.confirm = None;
            p.visible = true;
        });
        if !session.answer_spoken() {
            self.speaker.say(&answer);
        }
        let by_voice = self.st.lock().by_voice;
        if by_voice && self.cfg.read().voice_input && !session.cancelled() {
            self.st.lock().follow_up_until = Some(Instant::now() + Duration::from_secs_f64(FOLLOW_UP_WINDOW));
            let me = self.clone();
            thread::spawn(move || me.listen_for_follow_up());
        }
    }

    fn check_sound(&self) {
        let Some((muted, vol)) = crate::win::volume::sound_state(false) else { return };
        if muted || vol < 0.12 {
            if self.cfg.read().auto_volume && crate::win::volume::fix_sound(false, 0.5) {
                log::info!("sound was off; turned it up");
                self.show_status(&t("sound_fixed"));
                self.speaker.say(&t("sound_fixed"));
            } else {
                self.show_status(&t("sound_off"));
            }
        }
    }

    fn listen_for_follow_up(self: &Arc<Self>) {
        self.speaker.wait_quiet(Duration::from_secs(120));
        {
            let mut st = self.st.lock();
            let open = st.follow_up_until.map(|t| Instant::now() < t).unwrap_or(false);
            if st.session.is_some() || st.listening || !open {
                return;
            }
            st.listening = true;
            st.done_now = false;
        }
        self.show_status(&t("still_listening"));
        let (a, b) = (Arc::downgrade(self), Arc::downgrade(self));
        let heard = self.listener.get().and_then(|l| {
            l.listen_once(ListenOpts {
                timeout: FOLLOW_UP_SECONDS,
                phrase_limit: 25.0,
                live: Some(Box::new(move |s| {
                    if let Some(x) = a.upgrade() {
                        x.show_heard(&format!("…{s}"));
                    }
                })),
                until: None,
                finish: Some(Box::new(move || b.upgrade().map(|x| x.st.lock().done_now).unwrap_or(true))),
                end_pause: None,
                cancelled: None,
            })
        });
        let still = {
            let mut st = self.st.lock();
            st.listening = false;
            st.session.is_none()
                && st.follow_up_until.map(|t| Instant::now() < t + Duration::from_secs(30)).unwrap_or(false)
        };
        self.update_panel(|p| p.status.clear());
        let Some(heard) = heard else { return };
        if !still {
            return;
        }
        let (named, rest) = voice::find_wake(&heard);
        if named {
            self.st.lock().unasked_turns = 0;
        } else if !self.unasked_turn_ok(&heard) {
            return;
        }
        let text = if named { rest } else { heard };
        self.follow_language();
        self.handle_heard(Some(text), true);
    }

    fn offline_help(self: &Arc<Self>, question: &str) -> String {
        let server = crate::remote::Remote::server_url();
        let problem = ai::offline::diagnose(&server);
        if problem == "back" {
            return t("offline_back");
        }
        let start = {
            let mut st = self.st.lock();
            if st.waiting_for_internet {
                false
            } else {
                st.waiting_for_internet = true;
                true
            }
        };
        if start {
            let (me, q) = (self.clone(), question.to_owned());
            thread::spawn(move || me.wait_for_internet(q));
        }
        t(&format!("offline_{problem}"))
    }

    fn wait_for_internet(self: &Arc<Self>, question: String) {
        let since = Instant::now();
        let server = crate::remote::Remote::server_url();
        loop {
            thread::sleep(Duration::from_secs(10));
            if ai::offline::online(&server) {
                break;
            }
            if since.elapsed() > Duration::from_secs(3600) {
                self.st.lock().waiting_for_internet = false;
                return;
            }
        }
        self.st.lock().waiting_for_internet = false;
        let minutes = since.elapsed().as_secs() / 60;
        if minutes >= 10 {
            let c = self.cfg();
            let title = format!("{}'s internet was down", c.person_name);
            let msg = format!("Alo couldn't reach the internet for about {minutes} minutes. It's back now.");
            ai::alerts::notify_bg(&c, &title, &msg, "alert");
        }
        if self.st.lock().session.is_none() && since.elapsed() < Duration::from_secs(20 * 60) {
            self.speaker.say_wait(&t("offline_resumed"));
            let by_voice = self.st.lock().by_voice;
            self.ask(&question, by_voice);
        }
    }

    // ------------------------------------------------------------------ language and settings

    pub fn follow_language(&self) {
        let setting = words::setting(&self.cfg.read().language);
        let choice = if setting == "auto" {
            self.listener.get().and_then(|l| l.last_language()).unwrap_or_else(|| words::current().to_owned())
        } else {
            setting.to_owned()
        };
        if let Some(l) = self.listener.get() {
            l.set_language(setting);
        }
        self.set_language(&choice);
    }

    fn set_language(&self, lang: &str) {
        if lang != words::current() {
            words::set_language(lang);
            self.emit_all();
            crate::tray::relabel(&self.app, self.paused());
            self.emit_settings(None);
        }
    }

    fn is_evening(&self) -> bool {
        config::in_hours(EVENING, chrono::Local::now().time())
    }

    pub fn paused(&self) -> bool {
        now_secs() < self.st.lock().paused_until
    }

    pub fn can_hear_wake_word(&self) -> bool {
        let st = self.st.lock();
        st.session.is_none() && !st.listening && !st.setup_running && self.speaker.idle() && !self.quiet_now_unlocked(&st)
    }

    fn quiet_now_unlocked(&self, st: &St) -> bool {
        now_secs() < st.paused_until || config::in_hours(&self.cfg.read().quiet_hours, chrono::Local::now().time())
    }

    /// Alo is idle and nothing is on screen: safe to update.
    pub fn idle_for_update(&self) -> bool {
        let st = self.st.lock();
        st.session.is_none() && st.visit.is_none() && !st.listening && !st.setup_running && self.speaker.idle() && !self.ui.lock().panel.visible
    }

    pub fn apply_local(self: &Arc<Self>) {
        let c = self.cfg();
        let night = c.night_quieter && self.is_evening();
        self.st.lock().night = night;
        self.speaker.set(c.speech_speed, c.sentence_gap, c.alo_volume * if night { 0.7 } else { 1.0 }, &c.speaker_device);
        self.speaker.set_voices(&c.tts_voice, &c.tts_voice_zh);
        voice::set_aliases(&c.wake_aliases);
        let echo = if c.interrupt { Some(self.echo.clone()) } else { None };
        self.speaker.set_echo(echo.clone());
        if let Some(ear) = self.ear.get() {
            ear.set_echo(echo);
            ear.set_speech_ratio(c.speech_ratio);
        }
        if let Some(l) = self.listener.get() {
            l.set_end_pause(c.end_pause);
        }
        if let Some(hk) = self.help_key.get() {
            hk.set(if c.voice_input { &c.help_key } else { "off" });
        }
        self.update_wake_word();
        if let Some(s) = self.scanner.get() {
            s.set_enabled(c.scan_enabled);
        }
    }

    fn update_wake_word(self: &Arc<Self>) {
        let c = self.cfg();
        let want = c.wake_word && c.voice_input && self.listener.get().is_some();
        let mut ws = self.watchers.lock();
        if want && ws.is_none() {
            let (Some(listener), Some(ear)) = (self.listener.get(), self.ear.get()) else { return };
            let (a, b) = (Arc::downgrade(self), Arc::downgrade(self));
            let wake = WakeWatcher::start(
                listener.clone(),
                ear.clone(),
                move |rest| {
                    if let Some(c) = a.upgrade() {
                        c.on_wake(rest)
                    }
                },
                move || b.upgrade().map(|c| c.can_hear_wake_word()).unwrap_or(false),
            );
            let (s1, s2, s3, s4, s5) =
                (Arc::downgrade(self), Arc::downgrade(self), Arc::downgrade(self), Arc::downgrade(self), Arc::downgrade(self));
            let stop = StopWatcher::start(
                listener.clone(),
                ear.clone(),
                move || {
                    if let Some(c) = s1.upgrade() {
                        c.stop_now()
                    }
                },
                move || s2.upgrade().map(|c| c.st.lock().session.is_some() || !c.speaker.idle()).unwrap_or(false),
                move || s3.upgrade().map(|c| c.speaker.said_lately()).unwrap_or_default(),
                move |text| {
                    if let Some(c) = s4.upgrade() {
                        c.on_interrupt(text)
                    }
                },
                move || {
                    s5.upgrade()
                        .map(|c| c.cfg.read().interrupt && c.st.lock().session.is_none() && !c.speaker.idle())
                        .unwrap_or(false)
                },
            );
            *ws = Some((wake, stop));
        } else if !want {
            if let Some((wk, sw)) = ws.take() {
                wk.stop();
                sw.stop();
            }
        }
    }

    fn start_scanner(self: &Arc<Self>) {
        let (a, b, c, d, e) =
            (Arc::downgrade(self), Arc::downgrade(self), Arc::downgrade(self), Arc::downgrade(self), Arc::downgrade(self));
        let scanner = ai::scanner::ScamScanner::start(
            Box::new(move || a.upgrade().map(|c| c.cfg()).unwrap_or_default()),
            self.logbook.clone(),
            Box::new(move |what: String, advice: String| {
                if let Some(c) = b.upgrade() {
                    c.display_warning(&what, &advice)
                }
            }),
            Box::new(move |what: String, advice: String| {
                if let Some(c) = c.upgrade() {
                    c.display_cover(&what, &advice)
                }
            }),
            // not now: she is asking Alo, or Alo is paused or in quiet hours (no screenshots then)
            Box::new(move || {
                d.upgrade()
                    .map(|c| {
                        let st = c.st.lock();
                        st.session.is_some() || c.quiet_now_unlocked(&st)
                    })
                    .unwrap_or(true)
            }),
            Box::new(move || e.upgrade().map(|c| c.st.lock().covered).unwrap_or(false)),
        );
        scanner.set_enabled(self.cfg.read().scan_enabled);
        let _ = self.scanner.set(scanner);
    }

    /// From Settings or a spoken setting: apply at once, keep it, tell the server.
    pub fn change_settings(self: &Arc<Self>, values: &Value) {
        let Some(map) = values.as_object() else { return };
        let (font_changed, mic_changed, lang_changed) = {
            let mut c = self.cfg.write();
            let (fs, mic, lang) = (c.font_size, c.mic_device.clone(), c.language.clone());
            for (k, v) in map {
                if !c.set_json(k, v) {
                    log::warn!("unknown setting {k}");
                }
            }
            let _ = config::save(&c);
            (c.font_size != fs, c.mic_device != mic, c.language != lang)
        };
        if font_changed {
            self.win.resize_all(self.font_size());
        }
        if mic_changed {
            if let Some(e) = self.ear.get() {
                e.switch_now();
            }
        }
        self.apply_local();
        if lang_changed {
            self.follow_language();
        }
        self.emit_all();
        self.emit_settings(None);
        let editable: serde_json::Map<String, Value> =
            map.iter().filter(|(k, _)| config::PC_EDITABLE.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        if !editable.is_empty() {
            if let Some(r) = crate::remote::Remote::current() {
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = r.patch_settings(json!({ "settings": editable })).await {
                        log::info!("couldn't send settings to the server: {e}");
                    }
                });
            }
        }
    }

    fn push_help_key(&self) {
        let key = self.cfg.read().help_key.clone();
        if let Some(r) = crate::remote::Remote::current() {
            tauri::async_runtime::spawn(async move {
                if r.patch_settings(json!({ "settings": { "help_key": key } })).await.is_ok() {
                    log::info!("help key sent to the server");
                }
            });
        }
    }

    // ------------------------------------------------------------------ pause, menu, spots

    pub fn pause(self: &Arc<Self>, on: bool) {
        if on {
            self.speaker.say(&t("paused"));
            self.st.lock().paused_until = now_secs() + 3600.0;
            self.win.hide(w::FACE);
            self.update_panel(|p| {
                p.visible = false;
                p.typing = false;
            });
            self.set_pill("off");
        } else {
            self.st.lock().paused_until = 0.0;
            self.win.show(w::FACE, false);
        }
        crate::tray::relabel(&self.app, on);
    }

    /// "Turn Alo off": nothing listens, watches or talks to the server until she opens Alo again.
    pub fn turn_off(self: &Arc<Self>) {
        log::info!("turned off from the menu");
        crate::paths::set_off(true);
        if let Some(s) = self.scanner.get() {
            s.set_enabled(false);
        }
        if let Some((wk, sw)) = self.watchers.lock().take() {
            wk.stop();
            sw.stop();
        }
        if let Some(hk) = self.help_key.get() {
            hk.set("off");
        }
        let bye = t("off_bye");
        self.show_answer(&bye);
        self.speaker.say(&bye);
        let me = self.clone();
        thread::spawn(move || {
            me.end_visit(true);
            let c = me.cfg();
            let auth = ai::settings::WorkerAuth::current();
            let _ = ai::alerts::notify_blocking(
                auth.as_ref(),
                &format!("{} turned Alo off", c.person_name),
                "Alo is off on their computer: it isn't listening or looking at the screen. It starts again when they open Alo.",
                false,
                "turned_off",
            );
            me.speaker.wait_quiet(Duration::from_secs(20));
            me.app.exit(0);
        });
    }

    pub fn save_spot(&self) {
        if let Some(s) = self.win.remembered() {
            self.logbook.set_state("alo_spot", serde_json::to_value(s).unwrap_or(Value::Null));
        }
    }

    pub fn move_home(self: &Arc<Self>, where_: &str) {
        self.win.move_home(where_);
        let me = self.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(1500));
            me.save_spot();
        });
    }

    // ------------------------------------------------------------------ live messages and commands

    fn on_live(self: &Arc<Self>, msg: Value) {
        match msg.get("type").and_then(Value::as_str) {
            Some("settings") if msg.get("status").and_then(Value::as_str) == Some("active") => {
                {
                    let mut c = self.cfg.write();
                    c.apply_server(&msg);
                    let _ = config::save(&c);
                }
                self.apply_local();
                self.follow_language();
                self.emit_all();
                self.emit_settings(None);
            }
            Some("announce") => {
                let text: String = msg.get("text").and_then(Value::as_str).unwrap_or("").chars().take(300).collect();
                if !text.is_empty() {
                    self.show_answer(&text);
                    self.speaker.say(&text);
                }
            }
            Some("command") => self.run_command(&msg),
            Some(kind @ ("help_ask" | "help_end" | "unattended")) => self.on_help_message(kind, &msg),
            Some("revoked") => {
                self.end_visit(false);
                crate::remote::Remote::forget_token();
                if let Some(s) = self.scanner.get() {
                    s.set_enabled(false);
                }
                if let Some((wk, sw)) = self.watchers.lock().take() {
                    wk.stop();
                    sw.stop();
                }
                self.win.hide(w::FACE);
                self.update_panel(|p| p.visible = false);
                // start pairing again, so the family can add this PC back
                let me = self.clone();
                tauri::async_runtime::spawn(async move { crate::begin(me.app.clone()).await });
            }
            _ => {}
        }
    }

    fn run_command(self: &Arc<Self>, msg: &Value) {
        match msg.get("name").and_then(Value::as_str).unwrap_or("") {
            "restart" => {
                let me = self.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(500));
                    me.restart();
                });
            }
            "find_mic" => {
                if let Some(e) = self.ear.get() {
                    e.switch_now();
                    let me = self.clone();
                    thread::spawn(move || {
                        thread::sleep(Duration::from_secs(4));
                        me.report_devices();
                    });
                }
            }
            "update" => {
                let me = self.clone();
                tauri::async_runtime::spawn(async move { me.check_updates_now().await });
            }
            "self_test" => {
                let me = self.clone();
                thread::spawn(move || me.run_self_test(true));
            }
            "say" => {
                let text: String = msg.get("text").and_then(Value::as_str).unwrap_or("").trim().chars().take(300).collect();
                if !text.is_empty() {
                    let who: String = msg
                        .get("from")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .unwrap_or_else(|| self.cfg.read().helper_name.clone())
                        .chars()
                        .take(60)
                        .collect();
                    let line = tf("msg_from", &[("who", &who), ("text", &text)]);
                    self.show_answer(&line);
                    self.speaker.say(&line);
                }
            }
            _ => {}
        }
    }

    pub fn restart(&self) {
        self.wants_restart.store(true, Ordering::SeqCst);
        self.app.restart();
    }

    pub async fn check_updates_now(self: &Arc<Self>) {
        let Some(update) = crate::updater::check().await else { return };
        log::info!("update {} available", update.version);
        // install when Alo is idle (not blocked forever by quiet hours)
        for _ in 0..(6 * 60) {
            if self.idle_for_update() {
                if let Err(e) = crate::updater::install(update) {
                    log::warn!("update failed: {e}");
                }
                return;
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    }

    pub fn report_devices(&self) {
        let (Some(remote), Some(ear)) = (crate::remote::Remote::current(), self.ear.get().cloned()) else { return };
        let data = json!({
            "mics": ear.device_names().into_iter().take(40).collect::<Vec<_>>(),
            "speakers": audio::list_outputs().into_iter().take(40).collect::<Vec<_>>(),
            "using_mic": ear.device_name().unwrap_or_default(),
            "using_speaker": self.cfg.read().speaker_device,
            "version": crate::updater::current_version(),
        });
        tauri::async_runtime::spawn(async move {
            if let Err(e) = remote.report("devices", data).await {
                log::info!("couldn't report devices: {e}");
            }
            // last time's crash, if any: version and one line, so problems are seen without her family telling us
            if let Some(crash) = crate::win::crash::pending_report() {
                if remote.report("crash", crash).await.is_ok() {
                    crate::win::crash::clear_report();
                    log::info!("crash report sent");
                }
            }
        });
    }

    pub fn run_self_test(self: &Arc<Self>, send: bool) -> Vec<crate::selftest::Check> {
        let results = {
            let ear = self.ear.get().cloned();
            let probe = ear.as_ref().map(|e| EarProbe(e.clone()));
            let ready = self.listener.get().map(|l| l.ready()).unwrap_or(false);
            crate::selftest::run(&self.cfg(), probe.as_ref().map(|p| p as &dyn crate::selftest::MicProbe), ready, audio::list_outputs())
        };
        log::info!(
            "self-test: {}",
            results.iter().map(|c| format!("{} {}", c.name, if c.ok { "ok" } else { "FAIL" })).collect::<Vec<_>>().join("; ")
        );
        if send {
            if let Some(r) = crate::remote::Remote::current() {
                let data = crate::selftest::report(&results);
                tauri::async_runtime::spawn(async move {
                    let _ = r.report("self_test", data).await;
                });
            }
        }
        self.st.lock().last_selftest = results.clone();
        self.emit_settings(Some(&results));
        results
    }

    // ------------------------------------------------------------------ call helper, scams

    pub fn call_helper(self: &Arc<Self>) {
        let c = self.cfg();
        let (q, a) = {
            let st = self.st.lock();
            (st.last_question.clone(), st.last_answer.clone())
        };
        let mut msg = format!("{} pressed “Call {}”.", c.person_name, c.helper_name);
        if !q.is_empty() {
            msg.push_str(&format!("\nLast question: {q}\nHelper said: {a}"));
        }
        msg.push_str("\n\nOpen the app to connect, or give them a ring.");
        let title = format!("{} would like your help", c.person_name);
        let me = self.clone();
        tauri::async_runtime::spawn(async move {
            let sent = ai::alerts::notify(&c, &title, &msg, false, "call_helper").await;
            me.logbook.add("call_helper", json!({ "sent": sent }));
            let line = words::fill(&t(if sent { "sent_helper" } else { "send_failed" }), &[("helper", &c.helper_name)]);
            me.show_answer(&line);
            me.speaker.say(&line);
        });
    }

    fn scam_line(&self, advice: &str) -> String {
        let mut a = advice.trim().to_owned();
        if !a.is_empty() && !a.ends_with(['.', '。', '!', '！', '?', '？']) {
            a.push(if words::has_chinese(&a) { '。' } else { '.' });
        }
        words::fill(&t("scam_say"), &[("advice", &a), ("helper", &self.cfg.read().helper_name)])
    }

    fn display_warning(&self, _what: &str, advice: &str) {
        let text = format!("{advice}\n\n{}", t("scam_rules"));
        self.update_panel(|p| {
            p.warning = Some(WarningSnap { title: t("scam_title"), text });
            p.visible = true;
        });
        self.speaker.say(&self.scam_line(advice));
    }

    fn display_cover(&self, _what: &str, advice: &str) {
        self.update_panel(|p| p.warning = None);
        self.st.lock().covered = true;
        {
            let mut ui = self.ui.lock();
            ui.cover.visible = true;
        }
        self.emit_all();
        self.win.show(w::COVER, false);
        // Alo stays above the cover
        if let Some(f) = self.win.get(w::FACE) {
            let _ = f.set_always_on_top(true);
        }
        self.speaker.say(&self.scam_line(advice));
    }

    pub fn uncover(&self) {
        self.st.lock().covered = false;
        self.ui.lock().cover.visible = false;
        self.emit_all();
        self.win.hide(w::COVER);
    }

    pub fn close_scam_page(self: &Arc<Self>) {
        self.uncover();
        let me = self.clone();
        thread::spawn(move || {
            let closed = ai::scam_cover::close_scam_page();
            me.logbook.add("scam_page_closed", json!({ "closed": closed }));
            if let Some(s) = me.scanner.get() {
                s.cover_closed();
            }
        });
    }

    pub fn warning_ack(&self) {
        self.update_panel(|p| {
            p.warning = None;
            if p.text.is_empty() && p.status.is_empty() {
                p.visible = false;
            }
        });
    }

    pub fn confirm_answer(&self, yes: bool) {
        if let Some(tx) = self.st.lock().confirm.take() {
            let _ = tx.send(yes);
        }
        self.update_panel(|p| p.confirm = None);
    }

    pub fn panel_close(&self) {
        *self.win.panel_offset.lock() = None;
        self.update_panel(|p| {
            p.visible = false;
            p.typing = false;
        });
    }

    pub fn panel_moved(&self) {
        if let (Some(p), Some(f)) = (self.win.rect(w::PANEL), self.win.rect(w::FACE)) {
            *self.win.panel_offset.lock() = Some((p.x - f.x, p.y - f.y));
        }
    }

    pub fn repeat(&self) {
        let last = self.st.lock().last_answer.clone();
        if !last.is_empty() {
            self.speaker.say(&last);
        }
    }

    pub fn open_typing(&self) {
        self.update_panel(|p| {
            p.typing = true;
            p.visible = true;
        });
    }

    // ------------------------------------------------------------------ settings window, setup, tour

    pub fn open_settings(self: &Arc<Self>, page: Option<u32>, self_test: bool) {
        self.open_settings_at(page, false, self_test);
    }

    pub fn open_settings_at(self: &Arc<Self>, page: Option<u32>, setup_sheet: bool, self_test: bool) {
        self.report_devices();
        if page.is_some() || setup_sheet {
            let mut st = self.st.lock();
            let n = st.settings_page.0 + 1;
            st.settings_page = (n, page.unwrap_or(0), setup_sheet);
        }
        match self.win.create(w::SETTINGS, self.font_size()) {
            Ok(_) => {
                self.win.show(w::SETTINGS, true);
                self.emit_settings(None);
                if self_test {
                    let me = self.clone();
                    thread::spawn(move || {
                        thread::sleep(Duration::from_millis(200));
                        me.run_self_test(false);
                    });
                }
            }
            Err(e) => log::warn!("couldn't open settings: {e}"),
        }
    }

    pub fn emit_settings(&self, selftest: Option<&[crate::selftest::Check]>) {
        if self.win.get(w::SETTINGS).is_none() {
            return;
        }
        let ear = self.ear.get();
        let c = self.cfg();
        let mut v = json!({
            "config": c.to_json(),
            "devices": {
                "mics": ear.map(|e| e.device_names()).unwrap_or_default(),
                "speakers": audio::list_outputs(),
                "using_mic": ear.and_then(|e| e.device_name()).unwrap_or_default(),
            },
            "version": crate::updater::current_version(),
            "lastSetup": c.voice_setup_last,
            "paired": crate::remote::Remote::current().is_some(),
            "lang": self.lang(),
            "fontSize": c.font_size,
            "helper": c.helper_name,
            "mic": ear.map(|e| e.state().as_str()).unwrap_or("starting"),
            "hearTest": self.st.lock().hear_test.clone(),
        });
        {
            let st = self.st.lock();
            let (req, page, sheet) = st.settings_page;
            if req > 0 {
                v["pageReq"] = json!(req);
                v["page"] = json!(page);
                v["openSetup"] = json!(sheet);
            }
            match selftest {
                Some(s) => v["selftest"] = serde_json::to_value(s).unwrap_or(Value::Null),
                // the last results stay on the About page, also for a window opened after the check
                None if !st.last_selftest.is_empty() => {
                    v["selftest"] = serde_json::to_value(&st.last_selftest).unwrap_or(Value::Null)
                }
                None => {}
            }
        }
        let _ = self.app.emit_to(w::SETTINGS, "state:settings", v);
    }

    pub fn settings_action(self: &Arc<Self>, name: &str, args: &Value) {
        match name {
            "find_mic" => {
                if let Some(e) = self.ear.get() {
                    e.switch_now();
                }
            }
            "test_voice" => self.speaker.say(&t("greet")),
            "test_hear" => {
                let me = self.clone();
                thread::spawn(move || me.hear_test());
            }
            "copy_details" => {
                let text = self.details_text();
                thread::spawn(move || match arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
                    Ok(()) => log::info!("details copied"),
                    Err(e) => log::warn!("couldn't copy details: {e}"),
                });
            }
            "restart" => self.restart(),
            "check_updates" => {
                let me = self.clone();
                tauri::async_runtime::spawn(async move { me.check_updates_now().await });
            }
            "self_test" => {
                let me = self.clone();
                thread::spawn(move || {
                    me.run_self_test(false);
                });
            }
            "voice_setup_start" => self.start_voice_setup(false),
            "voice_setup_try" => self.start_voice_setup(true),
            "voice_setup_stop" => {
                voice::setup::cancel();
                self.st.lock().setup_running = false;
            }
            "move_home" => {
                let wh = args.get("where").and_then(Value::as_str).unwrap_or("bottom-right").to_owned();
                self.move_home(&wh);
            }
            "tour" => self.show_tour(),
            _ => log::warn!("unknown settings action {name}"),
        }
    }

    fn start_voice_setup(self: &Arc<Self>, try_only: bool) {
        let (Some(ear), Some(listener)) = (self.ear.get().cloned(), self.listener.get().cloned()) else { return };
        {
            let mut st = self.st.lock();
            if st.setup_running {
                return;
            }
            st.setup_running = true;
        }
        let me = self.clone();
        let speaker = self.speaker.clone();
        thread::spawn(move || {
            let ui = SetupForwarder(Arc::downgrade(&me));
            let cfg = me.cfg();
            let result = if try_only {
                voice::setup::try_now(ear, listener, speaker, &cfg, &ui);
                None
            } else {
                voice::setup::run(ear, listener, speaker, &cfg, &ui)
            };
            me.st.lock().setup_running = false;
            if let Some(r) = result {
                log::info!("voice setup: {}", serde_json::to_string(&r).unwrap_or_default());
                {
                    let mut c = me.cfg.write();
                    c.speech_ratio = r.speech_ratio;
                    c.wake_aliases = r.wake_aliases.clone();
                    c.voice_setup_last = r.last.clone();
                    let _ = config::save(&c);
                }
                me.apply_local();
                me.emit_settings(None);
            }
        });
    }

    pub fn show_tour(self: &Arc<Self>) {
        if self.win.create(w::TOUR, self.font_size()).is_ok() {
            self.win.center_on_primary(w::TOUR);
            self.win.show(w::TOUR, true);
            let _ = self.app.emit_to(w::TOUR, "state:tour", json!({"lang": self.lang(), "fontSize": self.font_size()}));
        }
    }

    pub fn tour_done(self: &Arc<Self>, want_setup: bool) {
        {
            let mut c = self.cfg.write();
            c.tour_done = true;
            let _ = config::save(&c);
        }
        self.win.hide(w::TOUR);
        if want_setup {
            self.open_settings_at(Some(0), true, false);
        }
    }

    // ------------------------------------------------------------------ misc

    fn on_mic_state(&self, s: MicState) {
        log::info!("microphone state: {:?} ({})", s, self.ear.get().and_then(|e| e.device_name()).unwrap_or_else(|| "none".into()));
        if self.st.lock().listening {
            match s {
                MicState::Silent => self.show_status(&t("mic_silent")),
                MicState::NoMicrophone => self.show_problem(&t("no_mic")),
                _ => {}
            }
        }
    }

    fn maybe_weekly_summary(self: &Arc<Self>) {
        let c = self.cfg();
        if !c.weekly_summary {
            return;
        }
        let now = chrono::Local::now();
        let last = self
            .logbook
            .get_state("last_summary")
            .and_then(|v| v.as_str().map(str::to_owned))
            .and_then(|s| chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%dT%H:%M:%S%.f").ok())
            .and_then(|d| d.and_local_timezone(chrono::Local).single());
        let stamp = now.naive_local().format("%Y-%m-%dT%H:%M:%S%.6f").to_string();
        let Some(last) = last else {
            self.logbook.set_state("last_summary", json!(stamp));
            return;
        };
        if now - last < chrono::Duration::days(7) {
            return;
        }
        self.logbook.set_state("last_summary", json!(stamp));
        let lb = self.logbook.clone();
        thread::spawn(move || {
            let entries = lb.entries(last);
            match ai::weekly_summary(&c, &entries) {
                Ok(text) => {
                    let title = format!("Weekly helper summary for {}", c.person_name);
                    ai::alerts::notify_bg(&c, &title, &text, "summary");
                }
                Err(e) => log::warn!("weekly summary failed: {e}"),
            }
        });
    }

    fn set_hear_test(&self, v: Value) {
        self.st.lock().hear_test = v;
        self.emit_settings(None);
    }

    /// Settings' "Test" beside the microphone: listen once and show what Alo heard.
    fn hear_test(self: &Arc<Self>) {
        {
            let mut st = self.st.lock();
            if st.listening || st.session.is_some() {
                return;
            }
            st.listening = true;
        }
        self.set_hear_test(json!({"phase": "listening", "text": ""}));
        let me = Arc::downgrade(self);
        let heard = self.listener.get().and_then(|l| {
            l.listen_once(ListenOpts {
                timeout: 8.0,
                phrase_limit: 15.0,
                live: Some(Box::new(move |p| {
                    if let Some(c) = me.upgrade() {
                        c.set_hear_test(json!({"phase": "partial", "text": p}));
                    }
                })),
                until: None,
                finish: None,
                end_pause: None,
                cancelled: None,
            })
        });
        self.st.lock().listening = false;
        match heard.filter(|h| !h.trim().is_empty()) {
            Some(h) => self.set_hear_test(json!({"phase": "heard", "text": h})),
            None => self.set_hear_test(json!({"phase": "nothing", "text": ""})),
        }
    }

    /// "Copy details" in Settings: what a helper needs to know, no secrets.
    fn details_text(&self) -> String {
        let c = self.cfg();
        let ear = self.ear.get();
        let mut out = format!(
            "Alo {}\nComputer: {}\nMicrophone: {} ({})\nSpeaker: {}\nLanguage: {}  Text size: {}\nPaired: {}\n",
            crate::updater::current_version(),
            crate::win::computer_name(),
            ear.and_then(|e| e.device_name()).unwrap_or_else(|| "none".into()),
            ear.map(|e| e.state().as_str()).unwrap_or("starting"),
            c.speaker_device,
            c.language,
            c.font_size,
            crate::remote::Remote::current().is_some(),
        );
        for ch in &self.st.lock().last_selftest {
            out.push_str(&format!("{}: {} {}\n", ch.name, if ch.ok { "ok" } else { "PROBLEM" }, ch.detail));
        }
        out
    }

    pub fn uptime(&self) -> Duration {
        self.started.elapsed()
    }
}

// ---------------------------------------------------------------------------------------------
// The AI session's view of the windows

struct Bridge(std::sync::Weak<Core>);

impl SessionUi for Bridge {
    fn status(&self, text: &str) {
        if let Some(c) = self.0.upgrade() {
            c.show_status(text);
        }
    }
    fn answer_so_far(&self, text: &str) {
        if let Some(c) = self.0.upgrade() {
            let text = text.to_owned();
            c.set_pill("off");
            c.update_panel(|p| {
                p.text = text;
                p.visible = true;
            });
        }
    }
    fn notice(&self, text: &str) {
        if let Some(c) = self.0.upgrade() {
            let text = text.to_owned();
            c.update_panel(|p| p.status = text);
        }
    }
    fn show_pointers(&self, points: Vec<ai::Pointer>) {
        if let Some(c) = self.0.upgrade() {
            {
                let mut ui = c.ui.lock();
                ui.pointers = points.into_iter().map(|p| Pointer { x: p.x, y: p.y, label: p.label }).collect();
                ui.pointers_at = Some(Instant::now());
            }
            c.emit_pointers();
        }
    }
    fn clear_pointers(&self) {
        if let Some(c) = self.0.upgrade() {
            c.ui.lock().pointers.clear();
            c.emit_pointers();
        }
    }
    fn confirm(&self, description: &str, allow_voice: bool) -> bool {
        let Some(c) = self.0.upgrade() else { return false };
        let (tx, rx) = crossbeam_channel::bounded::<bool>(2);
        c.st.lock().confirm = Some(tx.clone());
        let d = description.to_owned();
        c.update_panel(|p| {
            p.confirm = Some(ConfirmSnap { description: d, allow_voice, title: None, yes: None });
            p.visible = true;
        });
        if allow_voice && c.cfg.read().voice_input {
            // after Alo stops talking, listen up to 3 times for a yes or no
            let me = c.clone();
            let tx = tx.clone();
            thread::spawn(move || {
                me.speaker.wait_quiet(Duration::from_secs(30));
                for _ in 0..3 {
                    if me.st.lock().confirm.is_none() {
                        return;
                    }
                    let heard = me.listener.get().and_then(|l| {
                        l.listen_once(ListenOpts { timeout: 8.0, phrase_limit: 5.0, live: None, until: None, finish: None, end_pause: None, cancelled: None })
                    });
                    if let Some(answer) = heard.as_deref().and_then(voice::interpret_yes_no) {
                        let _ = tx.send(answer);
                        return;
                    }
                }
            });
        }
        let deadline = Instant::now() + Duration::from_secs(100);
        let answer = loop {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(a) => break a,
                Err(_) => {
                    let cancelled = c.st.lock().session.as_ref().map(|s| s.cancelled()).unwrap_or(true);
                    if cancelled || Instant::now() > deadline {
                        break false;
                    }
                }
            }
        };
        c.st.lock().confirm = None;
        c.update_panel(|p| p.confirm = None);
        answer
    }
    fn acting(&self, at: Option<(i32, i32)>) {
        if let Some(c) = self.0.upgrade() {
            c.win.fly_to(at);
        }
    }
    fn done_acting(&self) {
        if let Some(c) = self.0.upgrade() {
            c.win.fly_home();
        }
    }
    fn move_alo(&self, where_: &str) {
        if let Some(c) = self.0.upgrade() {
            c.move_home(where_);
        }
    }
    fn speak(&self, text: &str) {
        if let Some(c) = self.0.upgrade() {
            c.speaker.say(text);
        }
    }
    fn speaker_idle(&self) -> bool {
        self.0.upgrade().map(|c| c.speaker.idle()).unwrap_or(true)
    }
}

/// Voice setup → the Settings window.
struct SetupForwarder(std::sync::Weak<Core>);

impl voice::setup::SetupUi for SetupForwarder {
    fn update(&self, state: Value) {
        if let Some(c) = self.0.upgrade() {
            let _ = c.app.emit_to(w::SETTINGS, "state:setup", state);
        }
    }
    fn say_and_wait(&self, text: &str) {
        if let Some(c) = self.0.upgrade() {
            c.speaker.say_wait(text);
            c.speaker.wait_quiet(Duration::from_secs(30));
        }
    }
    fn chime(&self, kind: &str) -> f32 {
        self.0.upgrade().map(|c| c.chime(kind)).unwrap_or(0.0)
    }
}

struct EarProbe(Arc<Ear>);

impl crate::selftest::MicProbe for EarProbe {
    fn device_name(&self) -> Option<String> {
        self.0.device_name()
    }
    fn silent(&self) -> bool {
        self.0.state() == MicState::Silent
    }
    fn background(&self) -> f32 {
        self.0.floor()
    }
}
