//! "Hey Alo" (WakeWatcher), "stop" and talk-over (StopWatcher).
//!
//! Wake word, two paths, either wakes Alo:
//! a. KWS (streaming zipformer) on the AGC-boosted mic, decoded only while the room is "active" (the
//!    chosen channel above the room floor, or voiced), so a quiet room costs only the VAD. A KWS hit is
//!    confirmed by SenseVoice on the same audio: it wakes unless the transcript is clearly other words.
//!    (sherpa-onnx 2.0.4 exposes no keyword score, so there is no "very sure, skip the check" shortcut.)
//! b. Each VAD speech segment while idle (first 4 s checked) -> SenseVoice -> find_wake (+ SenseVoice
//!    spellings, learned aliases).
//! Gated on can_listen(): when Alo may not listen, nothing is decoded.
use super::listener::Listener;
use super::{models, text};
use crate::audio::{Ear, FRAME, Frame, SR, dsp};
use regex::Regex;
use sherpa_onnx::{KeywordSpotter, OnlineStream};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

pub const KWS_BOOST: f32 = 1.5;
pub const KWS_THRESHOLD: f32 = 0.25;
pub const KWS_THREADS: i32 = 1;
/// Longest stretch of a segment sent to SenseVoice for the wake check.
pub const CHECK_SECS: f32 = 4.0;
/// Longest wake phrase kept (for the rest of what she said).
pub const PHRASE_SECS: f32 = 10.0;
/// Pre-roll kept before a VAD-started segment (the VAD and the room-floor learner start late).
const PRE_VAD: usize = 68; // ~2.0 s: a quiet greeting ("诶", "hey") often isn't voiced yet
/// Pre-roll kept before a KWS-started segment.
const PRE_KWS: usize = 84; // ~2.5 s
/// KWS keeps decoding this long after the last active frame.
const ACTIVE_HOLD: usize = 34; // ~1.0 s

/// A name-ish sound in a transcript: a KWS hit with this in the transcript isn't "clearly other words".
static NAME_LIKE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[洛罗落乐珞羅樂喽楼漏咯啰萝箩逻螺骆络]|alo|allo|hallo|hello|halo|\blo\b|low|arlo|aloe|ello|hey|嘿|嗨|黑").unwrap()
});

/// What the wake check decided about one segment.
#[derive(Debug, Clone)]
pub struct WakeCheck {
    pub heard: bool,
    pub rest: String,
    /// the spotter fired in this segment
    pub kws: bool,
    pub words: usize,
    pub secs: f32,
    pub loudest: f32,
    pub took: f32,
    pub transcribed: bool,
    /// the transcript (tests only: never log it)
    pub text: String,
}

struct Seg {
    audio: Vec<f32>,
    quiet: f32,
    started: bool,
    kws: bool,
    voiced_frames: usize,
}

impl Seg {
    fn new() -> Self {
        Seg { audio: vec![], quiet: 0.0, started: false, kws: false, voiced_frames: 0 }
    }
}

pub type Transcribe = Arc<dyn Fn(&[f32]) -> Option<String> + Send + Sync>;

/// The synchronous wake detector (one owner thread): push frames, get decisions.
pub struct WakeDetector {
    kws: Option<KeywordSpotter>,
    stream: Option<OnlineStream>,
    transcribe: Transcribe,
    pre: VecDeque<Vec<f32>>,       // last 2.5 s of the chosen channel (raw)
    kws_pre: VecDeque<Vec<f32>>,   // last 0.5 s of KWS input, fed when activity starts
    recent: VecDeque<bool>,        // voiced flags of the last 8 frames
    since_active: usize,
    kws_live: bool,
    seg: Seg,
    pub end_pause: f32,
    /// time spent decoding KWS (for the CPU figure)
    pub kws_secs: f64,
    pub vad_path: bool,
    pub kws_path: bool,
    /// KWS input: true = the Ear's high-passed AGC copy, false = own AGC on the raw channel
    pub kws_on_highpass: bool,
    /// decode KWS only while the room is active (false = always, for comparison)
    pub kws_gated: bool,
    agc: dsp::Agc,
}

impl WakeDetector {
    pub fn new(transcribe: Transcribe) -> Self {
        let kws = match models::kws(KWS_BOOST, KWS_THRESHOLD, KWS_THREADS) {
            Ok(k) => Some(k),
            Err(e) => {
                log::warn!("wake word spotter unavailable ({e}); using the recogniser only");
                None
            }
        };
        let stream = kws.as_ref().map(|k| k.create_stream());
        WakeDetector {
            kws,
            stream,
            transcribe,
            pre: VecDeque::new(),
            kws_pre: VecDeque::new(),
            recent: VecDeque::new(),
            since_active: usize::MAX,
            kws_live: false,
            seg: Seg::new(),
            end_pause: 0.8,
            kws_secs: 0.0,
            vad_path: true,
            kws_path: true,
            kws_on_highpass: false,
            kws_gated: true,
            agc: dsp::Agc::default(),
        }
    }

    /// Forget everything (Alo talked, or she's being listened to by someone else).
    pub fn reset(&mut self) {
        if let (Some(k), Some(s)) = (&self.kws, &self.stream) {
            k.reset(s);
        }
        self.pre.clear();
        self.kws_pre.clear();
        self.recent.clear();
        self.since_active = usize::MAX;
        self.kws_live = false;
        self.seg = Seg::new();
        self.agc = dsp::Agc::default();
    }

    fn kws_decode(&mut self, input: &[f32]) -> bool {
        let (Some(k), Some(s)) = (&self.kws, &self.stream) else { return false };
        let t0 = Instant::now();
        let mut hit = false;
        s.accept_waveform(SR as i32, input);
        while k.is_ready(s) {
            k.decode(s);
            if let Some(r) = k.get_result(s) {
                if !r.keyword.is_empty() {
                    k.reset(s);
                    hit = true;
                }
            }
        }
        self.kws_secs += t0.elapsed().as_secs_f64();
        hit
    }

    /// Feed the spotter (only while active); true on a keyword.
    fn kws_feed(&mut self, f: &Frame, x: &[f32]) -> bool {
        if !self.kws_path || self.kws.is_none() {
            return false;
        }
        let input = if self.kws_on_highpass { f.boosted.clone() } else { self.agc.process(x) };
        self.since_active = if f.active { 0 } else { self.since_active.saturating_add(1) };
        let want = !self.kws_gated || self.since_active <= ACTIVE_HOLD;
        let mut hit = false;
        if want {
            if !self.kws_live {
                self.kws_live = true;
                let pre: Vec<f32> = self.kws_pre.drain(..).flatten().collect();
                if !pre.is_empty() {
                    hit |= self.kws_decode(&pre);
                }
            }
            hit |= self.kws_decode(&input);
        } else {
            if self.kws_live {
                self.kws_live = false;
                if let (Some(k), Some(s)) = (&self.kws, &self.stream) {
                    k.reset(s);
                }
            }
            self.kws_pre.push_back(input);
            while self.kws_pre.len() > 17 {
                self.kws_pre.pop_front();
            }
        }
        hit
    }

    /// One frame in; Some(check) when a segment was finished and checked.
    pub fn push(&mut self, f: &Frame) -> Option<WakeCheck> {
        let x = f.chosen().to_vec();
        let voiced = f.any_voiced() && self.vad_path;
        let hit = self.kws_feed(f, &x);
        self.recent.push_back(voiced);
        if self.recent.len() > 8 {
            self.recent.pop_front();
        }
        if !self.seg.started {
            let start_vad = self.recent.iter().filter(|&&v| v).count() >= 4;
            if start_vad || hit {
                let keep = if hit { PRE_KWS } else { PRE_VAD };
                let skip = self.pre.len().saturating_sub(keep);
                let seg = &mut self.seg;
                seg.started = true;
                seg.voiced_frames = self.recent.iter().filter(|&&v| v).count();
                for p in self.pre.iter().skip(skip) {
                    seg.audio.extend_from_slice(p);
                }
                seg.quiet = 0.0;
            }
        }
        let seg = &mut self.seg;
        if seg.started {
            seg.audio.extend_from_slice(&x);
            seg.kws |= hit;
            seg.voiced_frames += voiced as usize;
            seg.quiet = if voiced { 0.0 } else { seg.quiet + FRAME as f32 / SR as f32 };
            let secs = seg.audio.len() as f32 / SR as f32;
            // a KWS-only segment (VAD never fired: very quiet mic) ends after the pause too
            if seg.quiet >= self.end_pause || secs >= PHRASE_SECS {
                let done = std::mem::replace(&mut self.seg, Seg::new());
                self.pre.clear();
                return Some(self.check(done));
            }
        }
        self.pre.push_back(x);
        while self.pre.len() > PRE_KWS {
            self.pre.pop_front();
        }
        None
    }

    /// End of input (tests): close any open segment.
    pub fn finish(&mut self) -> Option<WakeCheck> {
        if self.seg.started {
            let done = std::mem::replace(&mut self.seg, Seg::new());
            return Some(self.check(done));
        }
        None
    }

    fn check(&self, seg: Seg) -> WakeCheck {
        let t0 = Instant::now();
        let secs = seg.audio.len() as f32 / SR as f32;
        let head_n = ((CHECK_SECS * SR as f32) as usize).min(seg.audio.len());
        // a KWS-started segment: check around the keyword too (it may sit late in the pre-roll)
        let head = &seg.audio[..head_n];
        let loudest = dsp::loudest(head);
        let mut out = WakeCheck {
            heard: false,
            rest: String::new(),
            kws: seg.kws,
            words: 0,
            secs,
            loudest,
            took: 0.0,
            transcribed: false,
            text: String::new(),
        };
        // a blip (< ~150 ms voiced) and no spotter hit: not worth SenseVoice
        if !seg.kws && (seg.voiced_frames < 4 || !self.vad_path) {
            return out;
        }
        let text = (self.transcribe)(head).unwrap_or_default();
        let (mut heard, mut rest) = text::find_wake_transcript(&text);
        if heard && head_n < seg.audio.len() {
            // she kept talking: the whole phrase for the rest of the question
            let full = (self.transcribe)(&seg.audio).unwrap_or_default();
            let (h2, r2) = text::find_wake_transcript(&full);
            if h2 {
                rest = r2;
            }
        }
        if !heard && seg.kws && !clearly_other_words(&text) {
            heard = true; // the spotter heard the name and the recogniser didn't hear anything else
            rest = String::new();
        }
        out.heard = heard;
        out.rest = rest;
        out.words = word_count(&text);
        out.took = t0.elapsed().as_secs_f32();
        out.transcribed = true;
        out.text = text;
        out
    }
}

fn word_count(t: &str) -> usize {
    if text::has_cjk(t) { t.chars().filter(|c| text::has_cjk(&c.to_string())).count() } else { t.split_whitespace().count() }
}

/// A transcript that is plainly something else (not empty, not a near-miss of the name).
pub fn clearly_other_words(t: &str) -> bool {
    let t = t.trim_matches(|c: char| text::PUNCT.contains(c) || c.is_whitespace());
    if t.is_empty() {
        return false;
    }
    let n = word_count(t);
    // a garbled name ("嘿阿乐", "hey hallo") or one odd word is not "other words"; a sentence is
    !(n <= 1 || (n <= 3 && NAME_LIKE.is_match(t)))
}

// ---------------------------------------------------------------------------------------------

pub struct WakeWatcher {
    stop: Arc<AtomicBool>,
}

impl WakeWatcher {
    /// Start listening for "Hey Alo". `on_wake(rest)` gets what she said after the name.
    pub fn start(
        listener: Arc<Listener>,
        ear: Arc<Ear>,
        on_wake: impl Fn(String) + Send + Sync + 'static,
        can_listen: impl Fn() -> bool + Send + Sync + 'static,
    ) -> WakeWatcher {
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let _ = std::thread::Builder::new().name("wake".into()).spawn(move || {
            let l2 = listener.clone();
            let tr: Transcribe = Arc::new(move |a: &[f32]| l2.transcribe_quick(a));
            let mut det = WakeDetector::new(tr);
            let rx = ear.subscribe();
            let mut was_listening = false;
            let mut last_wake = Instant::now() - Duration::from_secs(60);
            while !s2.load(Ordering::Relaxed) {
                let f = match rx.recv_timeout(Duration::from_millis(300)) {
                    Ok(f) => f,
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
                    Err(_) => {
                        log::warn!("wake word: microphone unavailable");
                        std::thread::sleep(Duration::from_secs(5));
                        continue;
                    }
                };
                let can = can_listen() && listener.ready();
                if !can {
                    if was_listening {
                        det.reset();
                    }
                    was_listening = false;
                    continue;
                }
                if !was_listening {
                    det.reset();
                    // drop what queued up while we weren't listening (Alo's own voice)
                    while rx.try_recv().is_ok() {}
                    was_listening = true;
                    continue;
                }
                det.end_pause = listener.end_pause();
                if let Some(c) = det.push(&f) {
                    if c.transcribed {
                        log::info!(
                            "wake check: {:.1}s of audio, loudest {:.3}, {} words, name {}{}, {:.2}s",
                            c.secs,
                            c.loudest,
                            c.words,
                            if c.heard { "heard" } else { "not heard" },
                            if c.kws { " (spotter)" } else { "" },
                            c.took
                        );
                    } else {
                        log::debug!("wake check: no speech ({:.2}s)", c.secs);
                    }
                    if c.heard && can_listen() && !s2.load(Ordering::Relaxed) && last_wake.elapsed() > Duration::from_secs(2) {
                        last_wake = Instant::now();
                        log::info!("wake word heard");
                        on_wake(c.rest);
                        det.reset();
                    }
                }
            }
        });
        WakeWatcher { stop }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for WakeWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---------------------------------------------------------------------------------------------

pub struct StopWatcher {
    stop: Arc<AtomicBool>,
}

impl StopWatcher {
    /// While Alo talks or works: "stop" stops it; a new question while it reads an answer interrupts.
    pub fn start(
        listener: Arc<Listener>,
        ear: Arc<Ear>,
        on_stop: impl Fn() + Send + Sync + 'static,
        busy: impl Fn() -> bool + Send + Sync + 'static,
        alo_said: impl Fn() -> String + Send + Sync + 'static,
        on_interrupt: impl Fn(String) + Send + Sync + 'static,
        can_interrupt: impl Fn() -> bool + Send + Sync + 'static,
    ) -> StopWatcher {
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let _ = std::thread::Builder::new().name("talk-over".into()).spawn(move || {
            while !s2.load(Ordering::Relaxed) {
                if !busy() || !listener.ready() {
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                }
                let s3 = s2.clone();
                let cancelled = move || s3.load(Ordering::Relaxed);
                // until the echo filter works, what it hears may be Alo itself: checks below compare
                let audio = ear.record_phrase(crate::audio::RecordOpts {
                    timeout: 2.0,
                    phrase_limit: 8.0,
                    end_pause: 0.5,
                    use_clean: true,
                    cancelled: Some(&cancelled),
                    ..Default::default()
                });
                let Some(audio) = audio else { continue };
                if !busy() {
                    continue;
                }
                let heard = listener.transcribe_quick(&audio).unwrap_or_default();
                let said = alo_said();
                if text::is_stop(&heard, &said) {
                    log::info!("heard stop");
                    on_stop();
                } else if can_interrupt() && text::is_question(&heard) && !text::echo_of(&heard, &said) {
                    log::info!("she talked over Alo with a new question");
                    on_interrupt(heard);
                }
            }
        });
        StopWatcher { stop }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for StopWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::dsp::read_wav;

    #[test]
    fn other_words_rule() {
        assert!(clearly_other_words("阿姨你好吃饭了吗"));
        assert!(!clearly_other_words(""));
        assert!(!clearly_other_words("啊罗"));
        assert!(!clearly_other_words("hello"));
        assert!(clearly_other_words("turn the oven down"));
        assert!(!clearly_other_words("嘿"));
    }

    /// Which test clips contain the wake word (kws_bench.py: 14 positives, 14 negatives, then the
    /// H6 recordings spk_en / spk_zh (positive) and room (negative)).
    fn label(i: usize) -> (bool, &'static str) {
        const TEXTS: [&str; 31] = [
            "Hey Alo, what time is it? v0", "Hey Alo, what time is it? v1", "Hey Alo, what time is it? v2",
            "Hey Alo, how do I make the writing bigger? v0", "Hey Alo, how do I make the writing bigger? v2",
            "嘿，阿洛，现在几点了？ v3", "嘿，阿洛，现在几点了？ v20", "嘿，阿洛，现在几点了？ v50", "嘿，阿洛，现在几点了？ v80",
            "阿洛，怎么把字变大？ v10", "阿洛，怎么把字变大？ v40", "阿洛，怎么把字变大？ v70",
            "嘿阿洛，帮我打电话给女儿。 v30", "嘿阿洛，帮我打电话给女儿。 v90",
            "Hello, how are you today? v0", "Hello, how are you today? v1",
            "That is a really low price for a sofa. v0", "That is a really low price for a sofa. v2",
            "Hey, are you coming to dinner? v1", "Hello Ada, the weather is lovely. v2", "Turn the oven down a little. v0",
            "阿姨，你好，吃饭了吗？ v3", "阿姨，你好，吃饭了吗？ v50", "哈喽，今天天气不错。 v20", "罗老师明天来上课。 v40",
            "啊，我来了，等一下。 v70", "新闻报道说明天会下雨。 v80", "阿罗他们家住在楼下。 v90",
            "H6 spk_en", "H6 spk_zh", "H6 room",
        ];
        (i < 14 || i == 28 || i == 29, TEXTS[i])
    }

    /// Speak `text` with the computer's own voices into a 16 kHz wav (Mac: say, Tingting for
    /// Mandarin; Windows: System.Speech, a zh-CN voice for Mandarin). False when there is no voice.
    fn speak_to_wav(zh: bool, text: &str, p: &std::path::Path) -> bool {
        let ps = p.to_string_lossy().to_string();
        #[cfg(target_os = "macos")]
        {
            let voices = crate::mac::run("/usr/bin/say", &["-v", "?"]).unwrap_or_default();
            let mut args = vec!["-o", ps.as_str(), "--file-format=WAVE", "--data-format=LEI16@16000"];
            if zh {
                // Tingting is the standard Mandarin voice; the novelty voices can come out silent
                if !voices.lines().any(|l| l.starts_with("Tingting")) {
                    return false;
                }
                args.extend(["-v", "Tingting"]);
            }
            args.push(text);
            return crate::mac::run("/usr/bin/say", &args).is_some();
        }
        #[cfg(windows)]
        {
            let pick = if zh { "$v = $s.GetInstalledVoices() | ? { $_.VoiceInfo.Culture.Name -eq 'zh-CN' } | select -first 1; if (-not $v) { exit 3 }; $s.SelectVoice($v.VoiceInfo.Name);" } else { "" };
            let script = format!(
                "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; {pick} \
                 $f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono); \
                 $s.SetOutputToWaveFile('{ps}', $f); $s.Speak([IO.File]::ReadAllText('{ps}.txt')); $s.Dispose()"
            );
            std::fs::write(format!("{ps}.txt"), text).unwrap();
            return std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).status().is_ok_and(|s| s.success());
        }
        #[allow(unreachable_code)]
        false
    }

    /// Alo's ears with the computer's own voices (the Mac build runs it with `--ignored live_`):
    /// "Hey Alo ..." wakes it and other sentences don't, in English and Mandarin, and the recogniser
    /// reads them back.
    #[test]
    #[ignore]
    fn live_ears_tts() {
        let listener = Listener::new(Ear::offline(), "auto");
        assert!(listener.wait_ready(Duration::from_secs(120)), "voice models load");
        let l2 = listener.clone();
        let tr: Transcribe = Arc::new(move |a: &[f32]| l2.transcribe_quick(a));
        let dir = std::env::temp_dir().join("alo-ears");
        std::fs::create_dir_all(&dir).unwrap();
        let cases = [
            ("en_wake", false, "Hey Alo, how do I make the writing bigger?", true),
            ("en_other", false, "The weather is lovely today, shall we go for a walk after lunch?", false),
            ("zh_wake", true, "嘿，阿乐，怎么把字变大？", true),
            ("zh_other", true, "今天天气很好，我们吃完饭去公园散步吧。", false),
        ];
        let mut failed = vec![];
        for (name, zh, text, wake) in cases {
            let p = dir.join(format!("{name}.wav"));
            if !speak_to_wav(zh, text, &p) {
                eprintln!("{name}: no voice for it on this computer, skipped");
                continue;
            }
            let (ch, sr) = read_wav(&p).unwrap();
            assert_eq!(sr, SR);
            // a real microphone is never digitally silent: a second of faint room noise first, and
            // under the voice (pure zeros make the room floor zero and nothing reads as speech)
            let mut seed = 11u32;
            let mut room = || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.002
            };
            let mut a: Vec<f32> = (0..SR as usize).map(|_| room()).collect();
            a.extend(ch[0].iter().map(|x| x * 0.6 + room()));
            // how much of it the voice detector calls speech
            let ear = Ear::offline();
            let rx = ear.subscribe();
            let t0 = crate::audio::now();
            let (mut frames, mut voiced) = (0, 0);
            for (k, c) in a.chunks_exact(FRAME).enumerate() {
                ear.feed(&[c.to_vec()], t0 + k as f64 * 0.03);
                for f in rx.try_iter() {
                    frames += 1;
                    voiced += f.any_voiced() as usize;
                }
            }
            let mut det = WakeDetector::new(tr.clone());
            let (heard, checks) = run_clip(&mut det, &a);
            let said = listener.recognise(&a, None).map(|t| t.text).unwrap_or_default();
            eprintln!("{name}: {:.1} s, voiced {voiced}/{frames} frames, woke {heard} (want {wake}); recognised {said:?}; checks {:?}",
                a.len() as f32 / SR as f32, checks.iter().map(|c| (c.kws, c.words, c.text.clone())).collect::<Vec<_>>());
            if heard != wake {
                failed.push(name);
            }
            if name == "en_wake" && !said.to_lowercase().contains("bigger") {
                failed.push("en_recognise");
            }
            if name == "zh_other" && word_count(&said) < 6 {
                failed.push("zh_recognise");
            }
        }
        assert!(failed.is_empty(), "failed: {failed:?}");
    }

    fn run_clip(det: &mut WakeDetector, ear_samples: &[f32]) -> (bool, Vec<WakeCheck>) {
        let ear = Ear::offline();
        let rx = ear.subscribe();
        det.reset();
        let mut checks = vec![];
        let t0 = crate::audio::now();
        let mut all = ear_samples.to_vec();
        // trailing quiet room so the last segment closes
        let mut seed = 7u32;
        for _ in 0..(SR as usize * 3 / 2) {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            all.push(((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.0004);
        }
        for (k, c) in all.chunks_exact(FRAME).enumerate() {
            ear.feed(&[c.to_vec()], t0 + k as f64 * 0.03);
            for f in rx.try_iter() {
                if let Some(ch) = det.push(&f) {
                    checks.push(ch);
                }
            }
        }
        if let Some(ch) = det.finish() {
            checks.push(ch);
        }
        (checks.iter().any(|c| c.heard), checks)
    }

    /// Recall / false wakes of the combined detector over models/test/kws (+ each path alone).
    #[test]
    #[ignore]
    fn wake_benchmark() {
        let listener = Listener::new(Ear::offline(), "auto");
        assert!(listener.wait_ready(Duration::from_secs(120)));
        let l2 = listener.clone();
        let tr: Transcribe = Arc::new(move |a: &[f32]| l2.transcribe_quick(a));
        let dir = crate::paths::models_dir().join("test").join("kws");
        let mut clips = vec![];
        for i in 0..31 {
            for cond in ["clean", "quiet"] {
                let p = dir.join(format!("{i:02}_{cond}.wav"));
                if i >= 28 && cond == "clean" {
                    continue; // H6 recordings: same file both ways
                }
                let (ch, sr) = read_wav(&p).unwrap();
                assert_eq!(sr, SR);
                let mut a = ch[0].clone();
                if i == 28 || i == 29 {
                    // the mic was on before she spoke: 1.5 s of the same room first
                    let (room, _) = read_wav(&dir.join("30_quiet.wav")).unwrap();
                    let mut r = room[0][..24000.min(room[0].len())].to_vec();
                    r.extend(a);
                    a = r;
                }
                clips.push((i, cond, a));
            }
        }
        let audio_secs: f64 = clips.iter().map(|c| c.2.len() as f64 / SR as f64).sum();
        let modes: Vec<(&str, bool, bool, bool)> = vec![("combined", true, true, true), ("combined, KWS never gated", true, true, false), ("KWS only", false, true, true), ("VAD+SenseVoice only", true, false, true)];
        for (mode, vad_path, kws_path, hp) in modes {
            let mut det = WakeDetector::new(tr.clone());
            det.vad_path = vad_path;
            det.kws_path = kws_path;
            det.kws_gated = hp;
            let (mut tp, mut fneg, mut fp, mut tn) = (0, 0, 0, 0);
            let (mut en_tp, mut en_n) = (0, 0);
            let mut misses = vec![];
            let t0 = Instant::now();
            for (i, cond, a) in &clips {
                let (pos, text) = label(*i);
                let (heard, checks) = run_clip(&mut det, a);
                if *i < 5 {
                    en_n += 1;
                    en_tp += heard as usize;
                }
                match (pos, heard) {
                    (true, true) => tp += 1,
                    (true, false) => {
                        fneg += 1;
                        misses.push(format!("miss {cond} {text} {:?}", checks.iter().map(|c| (c.kws, c.secs, c.text.clone())).collect::<Vec<_>>()))
                    }
                    (false, true) => {
                        fp += 1;
                        misses.push(format!("FALSE WAKE {cond} {text} {:?}", checks.iter().map(|c| (c.kws, c.words, c.text.clone())).collect::<Vec<_>>()))
                    }
                    (false, false) => tn += 1,
                }
            }
            println!(
                "{mode}: recall {tp}/{} (English {en_tp}/{en_n}), false wakes {fp}/{}, KWS CPU {:.1} ms per s of audio, total {:.1}s",
                tp + fneg,
                fp + tn,
                det.kws_secs * 1000.0 / audio_secs,
                t0.elapsed().as_secs_f32()
            );
            for m in misses {
                println!("   {m}");
            }
        }
    }
}


#[cfg(test)]
mod cpu_tests {
    use super::*;

    /// CPU in a quiet room: Ear (2 channels: high-pass, AGC, Silero each) + wake detector (KWS gated).
    #[test]
    #[ignore]
    fn idle_cpu() {
        let (room, _) = dsp::read_wav(&crate::audio::tests::hear_dir().join("room.wav")).unwrap();
        let tr: Transcribe = Arc::new(|_: &[f32]| None);
        let mut det = WakeDetector::new(tr);
        let ear = Ear::offline();
        let rx = ear.subscribe();
        let n = room[0].len() / FRAME;
        let reps = 3;
        let (mut ear_s, mut det_s) = (0.0f64, 0.0f64);
        let mut k = 0usize;
        for _ in 0..reps {
            for i in 0..n {
                let block: Vec<Vec<f32>> = room.iter().map(|c| c[i * FRAME..(i + 1) * FRAME].to_vec()).collect();
                let t0 = Instant::now();
                ear.feed(&block, k as f64 * 0.03);
                ear_s += t0.elapsed().as_secs_f64();
                k += 1;
                let t1 = Instant::now();
                for f in rx.try_iter() {
                    let _ = det.push(&f);
                }
                det_s += t1.elapsed().as_secs_f64();
            }
        }
        let secs = (reps * n) as f64 * 0.03;
        println!(
            "idle room {:.0}s: Ear {:.1} ms/s (2 ch), wake detector {:.1} ms/s (of which KWS {:.1} ms/s)",
            secs,
            ear_s * 1000.0 / secs,
            det_s * 1000.0 / secs,
            det.kws_secs * 1000.0 / secs
        );
    }
}
