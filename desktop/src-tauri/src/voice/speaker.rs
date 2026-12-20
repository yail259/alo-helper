//! Speaker: Kokoro (sherpa-onnx OfflineTts) text -> sentences -> 24 kHz audio, played in 50 ms pieces
//! so stop and duck act at once. Thread "speaker" synthesises, thread "speaker-out" plays.
use super::{models, text};
use crate::audio::play::{OutQueue, OutStream};
use crate::audio::{self, EchoCanceller};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use parking_lot::{Condvar, Mutex};
use sherpa_onnx::{GenerationConfig, OfflineTts};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const CACHE_MAX: usize = 64;
pub const CACHE_LEN: usize = 80;
/// Kokoro threads: RTF 1.26 with 1, 0.79 with 2, 0.55 with 4 (measured, release). Up to 4, leaving a core free.
pub fn tts_threads() -> i32 {
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
    (n.saturating_sub(1)).clamp(1, 4) as i32
}

type CacheKey = (String, String, String, u32);

struct St {
    generation: u64,
    busy: i32,
    recent: VecDeque<String>,
    speed: f32,
    gap: f32,
    volume: f32,
    device: String,
    duck: f32,
    voice_en: String,
    voice_zh: String,
    echo: Option<Arc<EchoCanceller>>,
    last_sound: Instant,
}

pub struct Speaker {
    st: Mutex<St>,
    idle_cv: Condvar,
    q: Sender<(u64, String, bool)>,
    audio: Sender<(u64, Arc<Vec<f32>>, u32, String)>,
    out_queue: Mutex<Option<OutQueue>>,
    on_sentence: Mutex<Option<Arc<dyn Fn(String) + Send + Sync>>>,
    cache: Mutex<(HashMap<CacheKey, Arc<Vec<f32>>>, VecDeque<CacheKey>)>,
}

impl Speaker {
    pub fn new(voice_en: &str, voice_zh: &str) -> Arc<Speaker> {
        let (q, q_rx) = unbounded();
        let (audio, a_rx) = unbounded();
        let sp = Arc::new(Speaker {
            st: Mutex::new(St {
                generation: 0,
                busy: 0,
                recent: VecDeque::new(),
                speed: 0.9,
                gap: 0.15,
                volume: 1.0,
                device: "auto".into(),
                duck: 1.0,
                voice_en: voice_en.into(),
                voice_zh: voice_zh.into(),
                echo: None,
                last_sound: Instant::now(),
            }),
            idle_cv: Condvar::new(),
            q,
            audio,
            out_queue: Mutex::new(None),
            on_sentence: Mutex::new(None),
            cache: Mutex::new((HashMap::new(), VecDeque::new())),
        });
        let s = sp.clone();
        let _ = std::thread::Builder::new().name("speaker".into()).spawn(move || s.make_loop(q_rx));
        let s = sp.clone();
        let _ = std::thread::Builder::new().name("speaker-out".into()).spawn(move || s.play_loop(a_rx));
        sp
    }

    fn add(&self, generation: u64, n: i32) -> bool {
        let mut st = self.st.lock();
        if generation != st.generation {
            return false;
        }
        st.busy += n;
        if st.busy <= 0 {
            st.busy = 0;
            self.idle_cv.notify_all();
        }
        true
    }

    fn generation(&self) -> u64 {
        self.st.lock().generation
    }

    pub fn say(&self, text: &str) {
        let generation = self.generation();
        if self.add(generation, 1) {
            let _ = self.q.send((generation, text.to_string(), true));
        }
    }

    /// Say and block until spoken.
    pub fn say_wait(&self, text: &str) {
        self.say(text);
        self.wait(Duration::from_secs(120));
    }

    /// Synthesise into the cache without playing.
    pub fn warm(&self, texts: &[String]) {
        let generation = self.generation();
        for t in texts {
            let _ = self.q.send((generation, t.clone(), false));
        }
    }

    /// Stop at once: the current piece is cut within one device period, queued sentences dropped.
    pub fn stop(&self) {
        {
            let mut st = self.st.lock();
            st.generation += 1;
            st.busy = 0;
            self.idle_cv.notify_all();
        }
        if let Some(q) = self.out_queue.lock().as_ref() {
            q.clear();
        }
    }

    pub fn idle(&self) -> bool {
        self.st.lock().busy == 0
    }

    /// Wait for idle; true if it became idle.
    pub fn wait(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut st = self.st.lock();
        while st.busy > 0 {
            if self.idle_cv.wait_until(&mut st, deadline).timed_out() {
                return st.busy == 0;
            }
        }
        true
    }

    /// Wait for idle, then a breath (0.35 s) so the mic doesn't hear Alo.
    pub fn wait_quiet(&self, timeout: Duration) {
        if self.wait(timeout) {
            std::thread::sleep(Duration::from_millis(350));
        }
    }

    /// Time since the last sound ended (zero while talking).
    pub fn quiet_for(&self) -> Duration {
        let st = self.st.lock();
        if st.busy > 0 { Duration::ZERO } else { st.last_sound.elapsed() }
    }

    /// The last few sentences Alo played (to tell its own "stop" from hers).
    pub fn said_lately(&self) -> String {
        self.st.lock().recent.iter().cloned().collect::<Vec<_>>().join(" ")
    }

    pub fn set(&self, speed: f32, gap: f32, volume: f32, device: &str) {
        let mut st = self.st.lock();
        st.speed = speed.clamp(0.5, 2.0);
        st.gap = gap.clamp(0.0, 2.0);
        st.volume = volume.clamp(0.0, 2.0);
        st.device = device.to_string();
    }

    pub fn set_voices(&self, en: &str, zh: &str) {
        let mut st = self.st.lock();
        st.voice_en = en.into();
        st.voice_zh = zh.into();
    }

    pub fn set_duck(&self, d: f32) {
        self.st.lock().duck = d.clamp(0.0, 1.0);
    }

    pub fn duck(&self) -> f32 {
        self.st.lock().duck
    }

    pub fn set_echo(&self, e: Option<Arc<EchoCanceller>>) {
        self.st.lock().echo = e;
    }

    pub fn on_sentence(&self, f: impl Fn(String) + Send + Sync + 'static) {
        *self.on_sentence.lock() = Some(Arc::new(f));
    }

    // ---- synthesis ----

    fn make_loop(self: Arc<Self>, rx: Receiver<(u64, String, bool)>) {
        let tts = match models::kokoro(tts_threads()) {
            Ok(t) => Some(t),
            Err(e) => {
                log::error!("text-to-speech unavailable: {e}");
                None
            }
        };
        while let Ok((generation, txt, play)) = rx.recv() {
            if let Some(tts) = &tts {
                for sentence in text::split_sentences(&txt) {
                    if play && generation != self.generation() {
                        break;
                    }
                    let Some(samples) = self.make(tts, &sentence) else {
                        log::error!("speech failed");
                        continue;
                    };
                    if play && self.add(generation, 1) {
                        let _ = self.audio.send((generation, samples, tts.sample_rate() as u32, sentence));
                    }
                }
            }
            if play {
                self.add(generation, -1);
            }
        }
    }

    fn make(&self, tts: &OfflineTts, sentence: &str) -> Option<Arc<Vec<f32>>> {
        let (voice_en, voice_zh, speed) = {
            let st = self.st.lock();
            (st.voice_en.clone(), st.voice_zh.clone(), st.speed)
        };
        let key = (sentence.to_string(), voice_en.clone(), voice_zh.clone(), speed.to_bits());
        if let Some(s) = self.cache.lock().0.get(&key) {
            return Some(s.clone());
        }
        let samples = Arc::new(synth(tts, sentence, &voice_en, &voice_zh, speed)?);
        if sentence.chars().count() <= CACHE_LEN {
            let mut c = self.cache.lock();
            if c.0.len() >= CACHE_MAX {
                if let Some(old) = c.1.pop_front() {
                    c.0.remove(&old);
                }
            }
            c.0.insert(key.clone(), samples.clone());
            c.1.push_back(key);
        }
        Some(samples)
    }

    // ---- playback ----

    fn play_loop(self: Arc<Self>, rx: Receiver<(u64, Arc<Vec<f32>>, u32, String)>) {
        let mut out: Option<(OutStream, String)> = None;
        loop {
            let (generation, samples, rate, sentence) = match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => {
                    out = None; // release the device when idle
                    *self.out_queue.lock() = None;
                    continue;
                }
                Err(_) => return,
            };
            if generation != self.generation() {
                continue;
            }
            let (volume, device, echo) = {
                let st = self.st.lock();
                (st.volume, st.device.clone(), st.echo.clone())
            };
            if out.as_ref().is_none_or(|(s, d)| *d != device || s.in_rate() != rate) {
                out = None;
                match OutStream::open(&device, rate) {
                    Ok(s) => {
                        *self.out_queue.lock() = Some(s.queue());
                        out = Some((s, device.clone()));
                    }
                    Err(e) => {
                        log::error!("playing speech failed: {e}");
                        self.add(generation, -1);
                        continue;
                    }
                }
            }
            let Some((stream, _)) = out.as_mut() else { continue };
            {
                let mut st = self.st.lock();
                st.recent.push_back(sentence.clone());
                while st.recent.len() > 4 {
                    st.recent.pop_front();
                }
            }
            if let Some(cb) = self.on_sentence.lock().clone() {
                cb(sentence.clone());
            }
            let me = self.clone();
            let aborted = move || me.generation() != generation;
            let chunk = (rate as usize / 20).max(1);
            for piece in samples.chunks(chunk) {
                if aborted() {
                    break;
                }
                let duck = self.duck();
                let p: Vec<f32> = piece.iter().map(|v| (v * volume).clamp(-1.0, 1.0) * duck).collect();
                if let Some(e) = &echo {
                    e.add_reference(&p, rate, audio::now() + stream.queued_secs() as f64);
                }
                stream.write(&p, &aborted);
            }
            stream.finish(&aborted);
            if self.st.lock().busy <= 1 {
                // last queued sentence done: nothing is being spoken now
                if let Some(cb) = self.on_sentence.lock().clone() {
                    cb(String::new());
                }
            }
            let gap = self.st.lock().gap;
            let t0 = Instant::now();
            while t0.elapsed().as_secs_f32() < gap && !aborted() {
                std::thread::sleep(Duration::from_millis(30));
            }
            self.st.lock().last_sound = Instant::now();
            self.add(generation, -1);
        }
    }
}

/// One sentence to 24 kHz samples. Sentences with CJK go wholly to the Mandarin voice.
pub fn synth(tts: &OfflineTts, sentence: &str, voice_en: &str, voice_zh: &str, speed: f32) -> Option<Vec<f32>> {
    let voice = if text::has_cjk(sentence) { voice_zh } else { voice_en };
    let sid = models::speaker_id(voice).unwrap_or(if text::has_cjk(sentence) { 47 } else { 3 });
    let cfg = GenerationConfig { sid, speed, ..Default::default() };
    let a = tts.generate_with_config(sentence, &cfg, None::<fn(&[f32], f32) -> bool>)?;
    let s = a.samples().to_vec();
    if s.is_empty() { None } else { Some(s) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::listener::Listener;

    fn to16k(x: &[f32], rate: u32) -> Vec<f32> {
        let mut r = crate::audio::dsp::Resample::new(rate, 16000, 1, 1200);
        let mut out = r.push(&[x.to_vec()]).remove(0);
        out.extend(r.flush().remove(0));
        out
    }

    /// Kokoro Mandarin + English, read back by SenseVoice (proves Mandarin works without misaki).
    #[test]
    fn tts_read_back() {
        let listener = Listener::new(crate::audio::Ear::offline(), "auto");
        let tts = models::kokoro(tts_threads()).expect("kokoro loads");
        let _ = synth(&tts, "Hi.", "af_heart", "zf_xiaoxiao", 1.0);
        let cases = [
            ("我已经帮你把字放大了。", vec!["字", "放大"]),
            ("I have made the writing bigger for you.", vec!["writing", "big"]),
        ];
        assert!(listener.wait_ready(Duration::from_secs(120)));
        for (sentence, keys) in cases {
            let t0 = Instant::now();
            let a = synth(&tts, sentence, "af_heart", "zf_xiaoxiao", 0.9).expect("audio");
            let took = t0.elapsed().as_secs_f32();
            let secs = a.len() as f32 / tts.sample_rate() as f32;
            let back = listener.recognise(&to16k(&a, tts.sample_rate() as u32), None).map(|t| t.text).unwrap_or_default();
            println!("TTS {sentence:?}: {secs:.1}s audio in {took:.2}s (RTF {:.2}), read back {back:?}", took / secs);
            let low = back.to_lowercase();
            for k in keys {
                assert!(low.contains(k), "{k:?} missing from read-back {back:?}");
            }
        }
    }

    /// Real-time factor with different thread counts (release build recommended).
    #[test]
    #[ignore]
    fn tts_rtf_threads() {
        for threads in [1, 2, 4] {
            let tts = models::kokoro(threads).unwrap();
            let _ = synth(&tts, "Hi.", "af_heart", "zf_xiaoxiao", 1.0);
            for s in ["I've made the writing bigger. If it's still hard to read, just call me again.", "我已经帮你把字放大了。如果还是看不清，就再叫我一声。"] {
                let t0 = Instant::now();
                let a = synth(&tts, s, "af_heart", "zf_xiaoxiao", 1.0).unwrap();
                let took = t0.elapsed().as_secs_f32();
                let secs = a.len() as f32 / 24000.0;
                println!("threads {threads}: {:.1}s audio in {took:.2}s RTF {:.2} ({})", secs, took / secs, &s[..12]);
            }
        }
    }
}
