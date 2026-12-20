//! Listener: SenseVoice speech to text, one utterance at a time (port of voice.py Listener).
use super::{models, text};
use crate::audio::{self, Ear, RecordOpts};
use parking_lot::{Condvar, Mutex};
use sherpa_onnx::OfflineRecognizer;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

pub struct ListenOpts {
    pub timeout: f32,
    pub phrase_limit: f32,
    /// live partial transcript (~every 0.7 s while she talks)
    pub live: Option<Box<dyn Fn(String) + Send + Sync>>,
    /// hold-to-talk: true once released
    pub until: Option<Box<dyn Fn() -> bool + Send + Sync>>,
    /// Done button pressed
    pub finish: Option<Box<dyn Fn() -> bool + Send + Sync>>,
    pub end_pause: Option<f32>,
    pub cancelled: Option<Box<dyn Fn() -> bool + Send + Sync>>,
}

impl Default for ListenOpts {
    fn default() -> Self {
        ListenOpts { timeout: 8.0, phrase_limit: 25.0, live: None, until: None, finish: None, end_pause: None, cancelled: None }
    }
}

pub struct Transcript {
    pub text: String,
    /// "zh" | "en" | … as detected by SenseVoice
    pub lang: String,
    pub confidence: f32,
}

pub struct Listener {
    ear: Arc<Ear>,
    rec: Mutex<Option<OfflineRecognizer>>,
    loaded_lang: Mutex<String>,
    language: Mutex<String>,
    last_language: Mutex<Option<String>>,
    last_conf: AtomicU32,
    end_pause: AtomicU32,
    ready: AtomicBool,
    ready_cv: (Mutex<bool>, Condvar),
    failed: AtomicBool,
}

pub const ASR_THREADS: i32 = 2;

impl Listener {
    /// Loads SenseVoice on its own thread; `ready()` turns true when done.
    pub fn new(ear: Arc<Ear>, language: &str) -> Arc<Listener> {
        let l = Arc::new(Listener {
            ear,
            rec: Mutex::new(None),
            loaded_lang: Mutex::new(String::new()),
            language: Mutex::new(crate::words::setting(language).to_string()),
            last_language: Mutex::new(None),
            last_conf: AtomicU32::new((-9.0f32).to_bits()),
            end_pause: AtomicU32::new(0.8f32.to_bits()),
            ready: AtomicBool::new(false),
            ready_cv: (Mutex::new(false), Condvar::new()),
            failed: AtomicBool::new(false),
        });
        let l2 = l.clone();
        let _ = std::thread::Builder::new().name("asr-load".into()).spawn(move || l2.load());
        l
    }

    fn load(&self) {
        let lang = self.language.lock().clone();
        let t0 = Instant::now();
        match models::sense_voice(&lang, ASR_THREADS) {
            Ok(r) => {
                *self.rec.lock() = Some(r);
                *self.loaded_lang.lock() = lang;
                log::info!("speech recogniser ready in {:.1}s", t0.elapsed().as_secs_f32());
                self.ready.store(true, Ordering::SeqCst);
            }
            Err(e) => {
                log::error!("speech recogniser unavailable: {e}");
                self.failed.store(true, Ordering::SeqCst);
            }
        }
        let (m, cv) = &self.ready_cv;
        *m.lock() = true;
        cv.notify_all();
    }

    pub fn ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    /// Wait until the model has loaded (or failed). Returns ready().
    pub fn wait_ready(&self, timeout: Duration) -> bool {
        let (m, cv) = &self.ready_cv;
        let mut done = m.lock();
        if !*done {
            cv.wait_for(&mut done, timeout);
        }
        self.ready()
    }

    pub fn ear(&self) -> &Arc<Ear> {
        &self.ear
    }

    /// zh | en | auto. Reloads the recogniser in the background when it changes.
    pub fn set_language(self: &Arc<Self>, lang: &str) {
        let lang = crate::words::setting(lang).to_string();
        *self.language.lock() = lang.clone();
        if self.ready() && *self.loaded_lang.lock() != lang {
            let me = self.clone();
            let _ = std::thread::Builder::new().name("asr-load".into()).spawn(move || {
                if let Ok(r) = models::sense_voice(&lang, ASR_THREADS) {
                    *me.rec.lock() = Some(r);
                    *me.loaded_lang.lock() = lang;
                }
            });
        }
    }

    pub fn language(&self) -> String {
        self.language.lock().clone()
    }
    pub fn last_language(&self) -> Option<String> {
        self.last_language.lock().clone()
    }
    pub fn last_confidence(&self) -> f32 {
        f32::from_bits(self.last_conf.load(Ordering::Relaxed))
    }
    pub fn set_end_pause(&self, s: f32) {
        self.end_pause.store(s.clamp(0.3, 3.0).to_bits(), Ordering::Relaxed);
    }
    pub fn end_pause(&self) -> f32 {
        f32::from_bits(self.end_pause.load(Ordering::Relaxed))
    }

    /// Raw recognition (louder() first). `language` overrides the configured one for this call.
    pub fn recognise(&self, audio: &[f32], language: Option<&str>) -> Option<Transcript> {
        if audio.len() < 1600 {
            return None;
        }
        if !self.ready() && !self.wait_ready(Duration::from_secs(60)) {
            return None;
        }
        let audio = audio::louder(audio);
        let guard = self.rec.lock();
        let rec = guard.as_ref()?;
        let st = rec.create_stream();
        if let Some(l) = language.filter(|l| *l == "zh" || *l == "en") {
            st.set_option("language", l);
        }
        // a little silence at the end helps the last word
        let mut padded = audio;
        padded.extend(std::iter::repeat_n(0.0, 4800));
        st.accept_waveform(16000, &padded);
        rec.decode(&st);
        let r = st.get_result()?;
        let text = text::clean_transcript(&r.text);
        let lang = r.lang.trim_start_matches("<|").trim_end_matches("|>").to_string();
        let confidence = if r.ys_log_probs.is_empty() {
            if text.is_empty() { -9.0 } else { 0.0 }
        } else {
            r.ys_log_probs.iter().sum::<f32>() / r.ys_log_probs.len() as f32
        };
        Some(Transcript { text, lang, confidence })
    }

    /// Careful transcript of what she said (updates last_language / last_confidence).
    pub fn transcribe(&self, audio: &[f32], language: Option<&str>) -> Option<String> {
        let r = self.recognise(audio, language);
        match r {
            Some(t) if !t.text.is_empty() => {
                self.last_conf.store(t.confidence.to_bits(), Ordering::Relaxed);
                if t.lang == "zh" || t.lang == "en" {
                    *self.last_language.lock() = Some(t.lang.clone());
                } else if !t.lang.is_empty() {
                    let l = if text::has_cjk(&t.text) { "zh" } else { "en" };
                    *self.last_language.lock() = Some(l.into());
                }
                Some(t.text)
            }
            _ => {
                self.last_conf.store((-9.0f32).to_bits(), Ordering::Relaxed);
                None
            }
        }
    }

    /// Wake / stop checks: no side effects on last_language.
    pub fn transcribe_quick(&self, audio: &[f32]) -> Option<String> {
        self.recognise(audio, None).map(|t| t.text).filter(|t| !t.is_empty())
    }

    /// One utterance (blocking; call from a worker thread). Live partials are computed every 0.7 s
    /// whether or not `live` is given, so the UNFINISHED rule ("…and", "um", 然后) always works.
    pub fn listen_once(&self, o: ListenOpts) -> Option<String> {
        let shown: Mutex<String> = Mutex::new(String::new());
        let busy = AtomicBool::new(false);
        let at: Mutex<Option<Instant>> = Mutex::new(None);
        let live = o.live;
        let until = o.until;
        let finish = o.finish;
        let cancelled = o.cancelled;
        let end_pause = o.end_pause.unwrap_or_else(|| self.end_pause());
        let audio = std::thread::scope(|s| {
            let partial = || shown.lock().clone();
            let mut on_audio = |a: &[f32]| {
                if !self.ready() || busy.load(Ordering::SeqCst) || a.len() < 16000 * 6 / 10 {
                    return;
                }
                let mut at = at.lock();
                if at.is_some_and(|t| t.elapsed() < Duration::from_millis(700)) {
                    return;
                }
                *at = Some(Instant::now());
                busy.store(true, Ordering::SeqCst);
                let a = a.to_vec();
                let (shown, busy, live) = (&shown, &busy, &live);
                s.spawn(move || {
                    if let Some(t) = self.transcribe_quick(&a) {
                        *shown.lock() = t.clone();
                        if let Some(l) = live {
                            l(t);
                        }
                    }
                    busy.store(false, Ordering::SeqCst);
                });
            };
            let until_f = until.as_ref().map(|f| move || f());
            let finish_f = finish.as_ref().map(|f| move || f());
            let cancel_f = cancelled.as_ref().map(|f| move || f());
            let opts = RecordOpts {
                timeout: o.timeout,
                phrase_limit: o.phrase_limit,
                end_pause,
                partial: Some(&partial),
                use_clean: false,
                on_audio: Some(&mut on_audio),
                cancelled: cancel_f.as_ref().map(|f| f as &(dyn Fn() -> bool + Sync)),
                until: until_f.as_ref().map(|f| f as &(dyn Fn() -> bool + Sync)),
                finish: finish_f.as_ref().map(|f| f as &(dyn Fn() -> bool + Sync)),
            };
            self.ear.record_phrase(opts)
        })?;
        let t0 = Instant::now();
        let text = self.transcribe(&audio, None);
        log::info!("timing: {:.1}s of speech read in {:.2}s", audio.len() as f32 / 16000.0, t0.elapsed().as_secs_f32());
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::dsp;

    /// SenseVoice on the H6 recordings (real, very quiet speech) + latency for a 3 s clip.
    #[test]
    fn stt_on_h6_recordings() {
        if !crate::audio::tests::hear_dir().join("spk_en.wav").exists() {
            eprintln!("skipped: the owner's H6 recordings are only on the dev PC");
            return;
        }
        let l = Listener::new(Ear::offline(), "auto");
        assert!(l.wait_ready(Duration::from_secs(120)), "model loads");
        let dir = crate::audio::tests::hear_dir();
        for name in ["spk_zh", "spk_en", "room"] {
            let (chans, _) = dsp::read_wav(&dir.join(format!("{name}.wav"))).unwrap();
            for (c, ch) in chans.iter().enumerate() {
                let t0 = Instant::now();
                let r = l.recognise(ch, None);
                let (text, lang) = r.map(|t| (t.text, t.lang)).unwrap_or_default();
                println!("{name} ch{c}: {:?} [{lang}] in {:.2}s, wake {:?}", text, t0.elapsed().as_secs_f32(), text::find_wake(&text));
                let hp = l.recognise(&dsp::high_pass(ch), None).map(|t| t.text).unwrap_or_default();
                println!("   high-passed: {hp:?}");
            }
        }
        let (zh, _) = dsp::read_wav(&dir.join("spk_zh.wav")).unwrap();
        let three = &zh[1][..48000.min(zh[1].len())];
        let mut best = f32::MAX;
        for _ in 0..3 {
            let t0 = Instant::now();
            let _ = l.recognise(three, None);
            best = best.min(t0.elapsed().as_secs_f32());
        }
        println!("SenseVoice latency for a 3 s clip ({ASR_THREADS} threads): {:.0} ms", best * 1000.0);
        let zh_text = l.recognise(&zh[1], None).map(|t| t.text).unwrap_or_default();
        assert!(text::has_cjk(&zh_text), "Mandarin read back: {zh_text}");
    }

    #[test]
    #[ignore]
    fn language_option_changes_output() {
        let l = Listener::new(Ear::offline(), "auto");
        assert!(l.wait_ready(Duration::from_secs(120)));
        let dir = crate::audio::tests::hear_dir();
        let (zh, _) = dsp::read_wav(&dir.join("spk_zh.wav")).unwrap();
        for lang in [None, Some("zh"), Some("en")] {
            println!("{lang:?}: {:?}", l.recognise(&zh[1], lang).map(|t| (t.text, t.lang)));
        }
    }
}
