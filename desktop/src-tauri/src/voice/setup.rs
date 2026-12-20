//! Voice setup (port of voice_setup.py, about a minute): learns the speech bar from room vs voice
//! loudness and how the recogniser writes her "Alo" (aliases, only counted after a greeting).
//! Fixed vs Python: the room level is the raw RMS of the chosen channel (Python used the face-ring
//! level, which is 0 on unvoiced frames, so the ratio nearly always clamped to 3.5).
//!
//! The worker drives a `SetupUi` with whole snapshots of the screen (`Screen`, JSON shape documented in
//! desktop/spec/NOTES.md "## voice").
use super::listener::Listener;
use super::speaker::Speaker;
use super::text;
use crate::audio::{Ear, RecordOpts, dsp};
use parking_lot::Mutex;
use serde::Serialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const TRIES: usize = 3;
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

static CANCEL: AtomicBool = AtomicBool::new(false);

/// Implemented by the controller: forwards snapshots to the Settings window, speaks, chimes.
pub trait SetupUi: Send + Sync {
    fn update(&self, state: serde_json::Value);
    fn say_and_wait(&self, text: &str);
    /// Plays a chime (honouring the chimes setting); returns its length in seconds.
    fn chime(&self, kind: &str) -> f32;
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct SetupResult {
    pub speech_ratio: f32,
    pub wake_aliases: Vec<String>,
    pub voice_rms: f32,
    pub room_rms: f32,
    pub hits: u32,
    pub last: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct HeardLine {
    pub ok: bool,
    pub text: String,
}

/// The whole voice-setup screen.
#[derive(Serialize, Clone, Debug, Default)]
pub struct Screen {
    /// ready | quiet | countdown | listen | hit | miss | done | try | try_result | no_mic
    pub step: String,
    pub running: bool,
    pub lang: String,
    pub eyebrow: String,
    pub title: String,
    /// body line ("" = hidden)
    pub line: String,
    /// big phrase to say ("" = hidden)
    pub phrase: String,
    /// small note under the phrase ("" = hidden)
    pub alt: String,
    /// quiet-room progress bar 0..1 (None = hidden)
    pub quiet: Option<f32>,
    /// live microphone meter level 0..1 (~10 updates/s while shown; None = hidden)
    pub meter: Option<f32>,
    /// one per try: wait | listen | hit | miss (empty when hidden)
    pub rings: Vec<String>,
    #[serde(skip)]
    pub show_rings: bool,
    pub heard: Vec<HeardLine>,
    /// tip box text ("" = hidden)
    pub tips: String,
    /// idle | listening | worried
    pub face: String,
    /// bumped each time the success nod should play
    pub nod: u32,
    /// ready (Close + Start) | busy (Stop) | done (Close + Try again) | done_ok (Close + Try again + Try it now)
    pub buttons: String,
}

/// A voice-setup word in `lang`.
pub fn w(key: &str, lang: &str) -> String {
    crate::words::all()
        .get("voice_setup.W")
        .and_then(|t| t.get(key))
        .and_then(|e| e.get(lang).or_else(|| e.get("en")))
        .and_then(|v| v.as_str())
        .unwrap_or(key)
        .to_string()
}

fn wf(key: &str, lang: &str, vals: &[(&str, &str)]) -> String {
    crate::words::fill(&w(key, lang), vals)
}

/// "3/3 2026-12-13" -> "Last setup: heard 3 of 3, 13 Dec" ("" if it doesn't parse).
pub fn last_setup_text(last: &str, lang: &str) -> String {
    let re = regex::Regex::new(r"^(\d)/(\d) (\d{4})-(\d{2})-(\d{2})$").unwrap();
    let Some(c) = re.captures(last) else { return String::new() };
    let mo: usize = c[4].parse().unwrap_or(0);
    let d: u32 = c[5].parse().unwrap_or(0);
    if !(1..=12).contains(&mo) {
        return String::new();
    }
    let day = if lang == "zh" { format!("{mo}月{d}日") } else { format!("{d} {}", MONTHS[mo - 1]) };
    wf("last", lang, &[("hits", &c[1]), ("total", &c[2]), ("day", &day)])
}

/// Stop a running setup (Stop button / window closed). The worker returns None at its next step.
pub fn cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

fn cancelled() -> bool {
    CANCEL.load(Ordering::SeqCst)
}

struct Run<'a> {
    ui: &'a dyn SetupUi,
    ear: Arc<Ear>,
    screen: Mutex<Screen>,
    lang: String,
}

impl Run<'_> {
    fn push(&self) {
        if cancelled() {
            return; // worker -> UI updates are dropped once cancelled
        }
        let mut s = self.screen.lock().clone();
        if !s.show_rings {
            s.rings.clear();
        }
        self.ui.update(serde_json::to_value(&s).unwrap_or_default());
    }

    fn set(&self, f: impl FnOnce(&mut Screen)) {
        f(&mut self.screen.lock());
        self.push();
    }

    fn say(&self, key: &str) {
        if !cancelled() {
            self.ui.say_and_wait(&w(key, &self.lang));
        }
    }

    /// Sleep in small steps; false if cancelled.
    fn wait(&self, secs: f32) -> bool {
        let t0 = Instant::now();
        while t0.elapsed().as_secs_f32() < secs {
            if cancelled() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        !cancelled()
    }

    /// Record one phrase while sending the meter ~10/s.
    fn record(&self) -> Option<Vec<f32>> {
        let done = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                while !done.load(Ordering::SeqCst) && !cancelled() {
                    {
                        let mut sc = self.screen.lock();
                        if sc.meter.is_some() {
                            sc.meter = Some(self.ear.level());
                        }
                    }
                    self.push();
                    std::thread::sleep(Duration::from_millis(100));
                }
            });
            let c = || cancelled();
            let a = self.ear.record_phrase(RecordOpts {
                timeout: 7.0,
                phrase_limit: 5.0,
                end_pause: 0.8,
                cancelled: Some(&c),
                ..Default::default()
            });
            done.store(true, Ordering::SeqCst);
            a
        })
    }
}

fn lang_of(cfg: &crate::config::Config) -> String {
    match crate::words::setting(&cfg.language) {
        "zh" => "zh".into(),
        "en" => "en".into(),
        _ => crate::words::current().into(),
    }
}

fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v[v.len() / 2]
}

fn ready_screen(lang: &str) -> Screen {
    Screen {
        step: "ready".into(),
        lang: lang.into(),
        eyebrow: w("eyebrow", lang),
        title: w("hello", lang),
        line: w("intro", lang),
        rings: vec!["wait".into(); TRIES],
        show_rings: true,
        face: "idle".into(),
        buttons: "ready".into(),
        ..Default::default()
    }
}

/// The first screen (before Start), for the Settings window.
pub fn initial_screen(cfg: &crate::config::Config) -> serde_json::Value {
    serde_json::to_value(ready_screen(&lang_of(cfg))).unwrap_or_default()
}

/// Run the whole setup (blocking, on a worker thread). None if cancelled or nothing to save.
pub fn run(
    ear: Arc<Ear>,
    listener: Arc<Listener>,
    _speaker: Arc<Speaker>,
    cfg: &crate::config::Config,
    ui: &dyn SetupUi,
) -> Option<SetupResult> {
    CANCEL.store(false, Ordering::SeqCst);
    let lang = lang_of(cfg);
    let r = Run { ui, ear: ear.clone(), screen: Mutex::new(ready_screen(&lang)), lang: lang.clone() };
    r.set(|s| {
        s.running = true;
        s.buttons = "busy".into();
        s.heard.clear();
    });
    let l = &lang;
    // 1. a microphone and the recogniser
    if ear.device_name().is_none() || ear.state() == crate::audio::MicState::NoMicrophone || !listener.wait_ready(Duration::from_secs(30)) {
        r.set(|s| {
            s.step = "no_mic".into();
            s.running = false;
            s.title = w("t_no", l);
            s.line = w("no_mic", l);
            s.tips = w("tip_mic", l);
            s.show_rings = false;
            s.face = "worried".into();
            s.buttons = "done".into();
        });
        return None;
    }
    // 2. the room: raw RMS of the chosen channel for 3 s
    r.set(|s| {
        s.step = "quiet".into();
        s.eyebrow = w("room", l);
        s.title = w("quiet", l);
        s.line = w("quiet_show", l);
        s.quiet = Some(0.0);
        s.show_rings = false;
        s.face = "listening".into();
    });
    r.say("quiet_say");
    if cancelled() {
        return None;
    }
    let rx = ear.subscribe();
    let mut levels = vec![];
    let t0 = Instant::now();
    let mut last_bar = 0;
    while t0.elapsed().as_secs_f32() < 3.0 {
        if cancelled() {
            return None;
        }
        if let Ok(f) = rx.recv_timeout(Duration::from_millis(100)) {
            levels.push(f.rms[f.channel.min(f.rms.len() - 1)]);
        }
        let i = (t0.elapsed().as_secs_f32() / 0.15) as usize;
        if i != last_bar {
            last_bar = i;
            r.set(|s| s.quiet = Some((t0.elapsed().as_secs_f32() / 3.0).min(1.0)));
        }
    }
    drop(rx);
    let room = median(&mut levels).max(1e-4);
    // 3.
    if room > 0.02 {
        r.say("noisy_early");
    }
    r.set(|s| {
        s.quiet = None;
        s.line = w("how_say", l);
        s.face = "idle".into();
    });
    r.say("how_say");
    // 4. three tries
    let mut hits = 0u32;
    let mut loud = vec![];
    let mut aliases: Vec<String> = vec![];
    for i in 0..TRIES {
        let label = wf("try_n", l, &[("n", &(i + 1).to_string()), ("total", &TRIES.to_string())]);
        for c in (1..=3).rev() {
            r.set(|s| {
                s.step = "countdown".into();
                s.eyebrow = label.clone();
                s.title = wf("get_ready", l, &[("n", &c.to_string())]);
                s.line = String::new();
                s.phrase = w("phrase", l);
                s.alt = w("alt", l);
                s.meter = Some(0.0);
                s.show_rings = true;
            });
            if !r.wait(0.5) {
                return None;
            }
        }
        r.set(|s| {
            s.step = "listen".into();
            s.rings[i] = "listen".into();
            s.eyebrow = format!("{label} · {}", w("listening", l));
            s.title = w("say_now", l);
            s.face = "listening".into();
        });
        ui.chime("listening");
        let audio = r.record();
        if cancelled() {
            return None;
        }
        let mut heard_text = String::new();
        let mut heard = false;
        if let Some(a) = audio.filter(|a| !a.is_empty()) {
            loud.push(dsp::rms(&a));
            heard_text = listener.transcribe_quick(&a).unwrap_or_default().trim().to_string();
            heard = text::find_wake_transcript(&heard_text).0;
        }
        if heard {
            hits += 1;
        } else if let Some(a) = text::alias_from(&heard_text) {
            if !aliases.contains(&a) {
                aliases.push(a);
            }
        }
        ui.chime(if heard { "heard" } else { "missed" });
        let shown: String = heard_text.chars().take(40).collect();
        r.set(|s| {
            s.step = if heard { "hit" } else { "miss" }.into();
            s.rings[i] = if heard { "hit" } else { "miss" }.into();
            s.heard.push(HeardLine {
                ok: heard,
                text: if shown.is_empty() { w("nothing", l) } else { wf("heard_q", l, &[("q", &shown)]) },
            });
            s.title = w(if heard { "t_hit" } else { "t_miss" }, l);
            s.face = if heard { "idle" } else { "worried" }.into();
            if heard {
                s.nod += 1;
            }
            s.meter = None;
        });
        if !r.wait(0.8) {
            return None;
        }
    }
    // 5. the verdict
    let voice = median(&mut loud);
    let ratio = text::gate_ratio(voice, room);
    let known = cfg.wake_aliases.clone();
    let learned: Vec<String> = aliases.into_iter().filter(|a| !known.contains(a)).collect();
    let ok = hits > 0 || !learned.is_empty();
    let total = TRIES as u32;
    let headline = if hits == total {
        w("all", l)
    } else if ok {
        if hits > 0 { wf("some", l, &[("n", &hits.to_string()), ("total", &total.to_string())]) } else { w("learned", l) }
    } else {
        w("none", l)
    };
    let noisy = !loud.is_empty() && voice / room < 3.0;
    let fix = if noisy {
        w("tip_noisy", l)
    } else if !ok || hits < total {
        w("tip_closer", l)
    } else {
        String::new()
    };
    let tip = if !fix.is_empty() { fix } else if ok { String::new() } else { w("tip_mic", l) };
    r.set(|s| {
        s.step = "done".into();
        s.running = false;
        s.eyebrow = w("eyebrow", l);
        s.title = w(if ok { "t_ok" } else { "t_no" }, l);
        s.line = headline.clone();
        s.phrase = String::new();
        s.alt = String::new();
        s.tips = tip;
        s.show_rings = s.rings.iter().any(|r| r != "wait");
        s.face = if ok { "idle" } else { "worried" }.into();
        if ok {
            s.nod += 1;
        }
        s.buttons = if ok { "done_ok" } else { "done" }.into();
    });
    if !cancelled() {
        ui.say_and_wait(&headline);
    }
    if cancelled() {
        return None;
    }
    let mut all = known;
    all.extend(learned);
    let keep = all.len().saturating_sub(8);
    let result = SetupResult {
        speech_ratio: ratio,
        wake_aliases: all[keep..].to_vec(),
        voice_rms: (voice * 1e5).round() / 1e5,
        room_rms: (room * 1e5).round() / 1e5,
        hits,
        last: format!("{hits}/{TRIES} {}", chrono::Local::now().format("%Y-%m-%d")),
    };
    log::info!("voice setup: {}", serde_json::to_string(&result).unwrap_or_default());
    Some(result)
}

/// "Try it now" after a successful setup: one real try. Some(heard) unless cancelled.
pub fn try_now(
    ear: Arc<Ear>,
    listener: Arc<Listener>,
    _speaker: Arc<Speaker>,
    cfg: &crate::config::Config,
    ui: &dyn SetupUi,
) -> Option<bool> {
    CANCEL.store(false, Ordering::SeqCst);
    let lang = lang_of(cfg);
    let l = &lang;
    let mut first = ready_screen(l);
    first.show_rings = false;
    let r = Run { ui, ear, screen: Mutex::new(first), lang: lang.clone() };
    r.set(|s| {
        s.step = "try".into();
        s.running = true;
        s.eyebrow = w("t_try", l);
        s.title = w("say_now", l);
        s.line = String::new();
        s.phrase = w("phrase", l);
        s.meter = Some(0.0);
        s.face = "listening".into();
        s.buttons = "busy".into();
    });
    ui.chime("listening");
    let audio = r.record();
    if cancelled() {
        return None;
    }
    let text = audio.and_then(|a| listener.transcribe_quick(&a)).unwrap_or_default();
    let ok = text::find_wake_transcript(&text).0;
    ui.chime(if ok { "heard" } else { "missed" });
    r.set(|s| {
        s.step = "try_result".into();
        s.running = false;
        s.title = w(if ok { "try_yes" } else { "try_no" }, l);
        s.phrase = String::new();
        s.meter = None;
        s.tips = if ok { String::new() } else { w("tip_closer", l) };
        s.face = if ok { "idle" } else { "worried" }.into();
        if ok {
            s.nod += 1;
        }
        s.buttons = "done_ok".into();
    });
    Some(ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_setup_line() {
        assert_eq!(last_setup_text("3/3 2026-12-13", "en"), "Last setup: heard 3 of 3, 13 Dec");
        assert_eq!(last_setup_text("2/3 2026-01-05", "zh"), "上次设置：听到 2/3，1月5日");
        assert_eq!(last_setup_text("3/3 2026-13-01", "en"), "");
        assert_eq!(last_setup_text("", "en"), "");
    }

    #[test]
    fn words_exist() {
        for k in ["title", "hello", "intro", "quiet_say", "how_say", "try_n", "get_ready", "t_hit", "all", "tip_mic"] {
            assert_ne!(w(k, "en"), k, "{k}");
            assert_ne!(w(k, "zh"), k, "{k}");
        }
    }
}
