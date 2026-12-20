//! voice area: the Ear (one microphone stream), playback, chimes, echo canceller.
//!
//! One capture stream (cpal / WASAPI), every channel resampled to 16 kHz, cut into 30 ms frames.
//! Per channel: RMS, a room-floor learner, a streaming AGC and Silero VAD (sherpa-onnx). "Voiced" =
//! Silero says speech AND the frame is louder than the room floor × speech ratio (silence never counts).
//! Frames fan out to subscribers over bounded channels (dropped when full).
pub mod aec;
pub mod devices;
pub mod dsp;
pub mod play;

pub use aec::EchoCanceller;
pub use devices::list_outputs;
pub use dsp::{louder, rms};
pub use play::chime;

use cpal::traits::{DeviceTrait, StreamTrait};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TrySendError, bounded};
use parking_lot::Mutex;
use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

pub const SR: u32 = 16000;
pub const FRAME: usize = 480;
pub const SILENT_RMS: f32 = 1e-5;
/// s of total silence before looking for another mic (auto mode only)
pub const DEAD_AFTER: f64 = 8.0;
/// s between routine looks for newly plugged-in devices
pub const REFRESH_EVERY: f64 = 120.0;
/// Below this RMS a frame is never speech, whatever the VAD says.
pub const MIN_LOUD: f32 = 0.0008;
const SUB_MAX: usize = 400;

static T0: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Monotonic seconds (shared clock for mic frames, playback and the echo canceller).
pub fn now() -> f64 {
    T0.elapsed().as_secs_f64()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum MicState {
    Starting,
    Ok,
    Silent,
    NoMicrophone,
}

impl MicState {
    pub fn as_str(&self) -> &'static str {
        match self {
            MicState::Starting => "starting",
            MicState::Ok => "ok",
            MicState::Silent => "silent",
            MicState::NoMicrophone => "no_microphone",
        }
    }
}

/// 30 ms of audio from every channel.
#[derive(Clone, Debug)]
pub struct Frame {
    pub t: f64,
    /// per channel, 480 samples each (raw)
    pub samples: Vec<Vec<f32>>,
    pub voiced: Vec<bool>,
    pub rms: Vec<f32>,
    /// the chosen channel is above the room (high-passed RMS > 2 × floor, or voiced): someone may be talking.
    /// Cheap gate for the keyword spotter.
    pub active: bool,
    /// learned channel of her voice at this frame
    pub channel: usize,
    /// the chosen channel after the streaming AGC (what KWS / VAD hear)
    pub boosted: Vec<f32>,
    /// echo-cancelled chosen channel (only when the echo canceller is on)
    pub clean: Option<Vec<f32>>,
    pub clean_voiced: bool,
}

impl Frame {
    pub fn any_voiced(&self) -> bool {
        self.voiced.iter().any(|&v| v)
    }
    pub fn chosen(&self) -> &[f32] {
        &self.samples[self.channel.min(self.samples.len() - 1)]
    }
}

/// Silero VAD from models_dir()/vad/silero_vad.onnx, tuned for frame-level decisions.
pub fn make_vad() -> Option<VoiceActivityDetector> {
    let path = crate::paths::models_dir().join("vad").join("silero_vad.onnx");
    if !path.exists() {
        return None;
    }
    let cfg = VadModelConfig {
        silero_vad: SileroVadModelConfig {
            model: Some(path.to_string_lossy().into_owned()),
            threshold: 0.5,
            min_silence_duration: 0.15,
            min_speech_duration: 0.1,
            window_size: 512,
            max_speech_duration: 30.0,
        },
        sample_rate: SR as i32,
        num_threads: 1,
        provider: Some("cpu".into()),
        debug: false,
        ..Default::default()
    };
    VoiceActivityDetector::create(&cfg, 30.0)
}

static VAD_WARNED: AtomicBool = AtomicBool::new(false);

/// Speech decision per channel per 30 ms frame: room floor + Silero.
pub struct Gate {
    pub floor: Option<f32>,
    block: Vec<f32>,
    mins: VecDeque<f32>,
    pub voiced_frames: u32,
    pub frames: u32,
    vad: Option<VoiceActivityDetector>,
    agc: dsp::Agc,
    hp: dsp::HighPass,
    vad_fed: usize,
    /// RMS of the last high-passed frame
    pub last_rms: f32,
}

impl Gate {
    pub fn new(with_vad: bool) -> Self {
        let vad = if with_vad { make_vad() } else { None };
        if with_vad && vad.is_none() && !VAD_WARNED.swap(true, Ordering::Relaxed) {
            log::warn!("voice detector unavailable; using loudness only");
        }
        Gate { floor: None, block: vec![], mins: VecDeque::new(), voiced_frames: 0, frames: 0, vad, agc: dsp::Agc::default(), hp: dsp::HighPass::default(), vad_fed: 0, last_rms: 0.0 }
    }

    fn learn(&mut self, rms: f32) {
        self.block.push(rms);
        if self.block.len() >= 10 {
            self.mins.push_back(self.block.iter().sum::<f32>() / self.block.len() as f32);
            if self.mins.len() > 15 {
                self.mins.pop_front();
            }
            self.block.clear();
            self.floor = self.mins.iter().cloned().reduce(f32::min);
        } else if self.floor.is_none() {
            self.floor = Some(rms);
        }
    }

    pub fn gain(&self) -> f32 {
        self.agc.gain()
    }

    /// Returns (voiced, boosted samples). Floor, loudness, AGC and VAD all work on the 200 Hz
    /// high-passed signal (room rumble out); `_raw_rms` is kept for callers.
    pub fn call(&mut self, x: &[f32], _raw_rms: f32, ratio: f32) -> (bool, Vec<f32>) {
        let x = self.hp.process(x);
        let rms = dsp::rms(&x);
        self.last_rms = rms;
        self.learn(rms);
        let floor_v = match self.floor {
            Some(f) if f > 0.0 => f,
            _ => rms,
        }
        .max(1e-5);
        // Silero decides speech; the floor only keeps silence and room hum out, so the bar is gentler than
        // the Python loudness-only gate: ratio 2.5 -> 1.15x the room floor (1.8 -> 1.08x, 3.5 -> 1.25x).
        // (The owner's H6 puts her speech only barely above the room after the high-pass.)
        let bar = 1.0 + (ratio - 1.0) * 0.1;
        let loud = rms > MIN_LOUD.max(floor_v * bar) && self.mins.len() >= 2;
        let boosted = self.agc.process(&x);
        let voiced = match &self.vad {
            Some(vad) => {
                vad.accept_waveform(&boosted);
                self.vad_fed += boosted.len();
                if self.vad_fed > SR as usize * 20 && !vad.detected() {
                    // segments pile up inside the detector; we only use detected()
                    vad.clear();
                    self.vad_fed = 0;
                }
                loud && vad.detected()
            }
            None => loud && rms > 0.006f32.max(floor_v * 3.0),
        };
        self.frames += 1;
        self.voiced_frames += voiced as u32;
        (voiced, boosted)
    }
}

/// Everything the feed step keeps between frames.
struct Processor {
    gates: Vec<Gate>,
    speech_energy: HashMap<usize, f32>,
    clean_gate: Option<Gate>,
    silent_since: Option<f64>,
    diag_at: f64,
    with_vad: bool,
}

impl Processor {
    fn new(with_vad: bool) -> Self {
        Processor { gates: vec![], speech_energy: HashMap::new(), clean_gate: None, silent_since: None, diag_at: now(), with_vad }
    }
}

type StateCb = Arc<dyn Fn(MicState) + Send + Sync>;

struct Shared {
    state: MicState,
    level: f32,
    rms: f32,
    floor: f32,
    device: Option<String>,
    devices: Vec<String>,
    channel: usize,
    voice_at: f64,
    talk_over_at: f64,
    subs: Vec<Sender<Arc<Frame>>>,
    echo: Option<Arc<EchoCanceller>>,
    pending: Option<String>,
}

pub struct Ear {
    sh: Mutex<Shared>,
    proc_: Mutex<Processor>,
    on_change: Mutex<Vec<StateCb>>,
    quiet: Mutex<Arc<dyn Fn() -> bool + Send + Sync>>,
    choice: Arc<dyn Fn() -> String + Send + Sync>,
    ratio: AtomicU32,
    switch: AtomicBool,
    stop: AtomicBool,
}

/// One utterance recording options (see `Ear::record_phrase`).
pub struct RecordOpts<'a> {
    pub timeout: f32,
    pub phrase_limit: f32,
    pub end_pause: f32,
    /// live partial transcript (for the UNFINISHED 1.8× rule)
    pub partial: Option<&'a (dyn Fn() -> String + Sync)>,
    pub use_clean: bool,
    /// called with the growing phrase audio after each frame
    pub on_audio: Option<&'a mut dyn FnMut(&[f32])>,
    pub cancelled: Option<&'a (dyn Fn() -> bool + Sync)>,
    /// hold-to-talk: record from the first frame until this is true
    pub until: Option<&'a (dyn Fn() -> bool + Sync)>,
    /// Done button: return what was heard so far
    pub finish: Option<&'a (dyn Fn() -> bool + Sync)>,
}

impl Default for RecordOpts<'_> {
    fn default() -> Self {
        RecordOpts {
            timeout: 8.0,
            phrase_limit: 25.0,
            end_pause: 0.8,
            partial: None,
            use_clean: false,
            on_audio: None,
            cancelled: None,
            until: None,
            finish: None,
        }
    }
}

impl Ear {
    fn new_inner(choice: Arc<dyn Fn() -> String + Send + Sync>, with_vad: bool) -> Ear {
        Ear {
            sh: Mutex::new(Shared {
                state: MicState::Starting,
                level: 0.0,
                rms: 0.0,
                floor: 0.0,
                device: None,
                devices: vec![],
                channel: 0,
                voice_at: 0.0,
                talk_over_at: -1e9,
                subs: vec![],
                echo: None,
                pending: None,
            }),
            proc_: Mutex::new(Processor::new(with_vad)),
            on_change: Mutex::new(vec![]),
            quiet: Mutex::new(Arc::new(|| true)),
            choice,
            ratio: AtomicU32::new(2.5f32.to_bits()),
            switch: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        }
    }

    /// Start hearing: picks a microphone (`choice()` = cfg.mic_device, "auto" = best working) on its
    /// own thread and keeps it running (rebuilds on errors, follows new devices).
    pub fn start(choice: impl Fn() -> String + Send + Sync + 'static) -> Arc<Ear> {
        let ear = Arc::new(Ear::new_inner(Arc::new(choice), true));
        let e = ear.clone();
        let _ = std::thread::Builder::new().name("ear".into()).spawn(move || e.run());
        let e = ear.clone();
        let _ = std::thread::Builder::new().name("ear-watch".into()).spawn(move || e.watch());
        ear
    }

    /// An Ear with no device: feed it with `feed()` (tests, wav files).
    pub fn offline() -> Arc<Ear> {
        let ear = Arc::new(Ear::new_inner(Arc::new(|| "auto".to_string()), true));
        ear.sh.lock().device = Some("offline".into());
        ear
    }

    pub fn state(&self) -> MicState {
        self.sh.lock().state
    }
    /// 0..1 for the face ring: moves with her voice whatever the mic's gain.
    pub fn level(&self) -> f32 {
        self.sh.lock().level
    }
    /// Raw RMS of the chosen channel (last frame), for the pill bars.
    pub fn rms(&self) -> f32 {
        self.sh.lock().rms
    }
    /// Room floor (RMS) of the chosen channel.
    pub fn floor(&self) -> f32 {
        self.sh.lock().floor
    }
    pub fn channel(&self) -> usize {
        self.sh.lock().channel
    }
    pub fn device_name(&self) -> Option<String> {
        self.sh.lock().device.clone()
    }
    pub fn device_names(&self) -> Vec<String> {
        let names = self.sh.lock().devices.clone();
        if names.is_empty() { devices::input_names() } else { names }
    }
    /// Seconds since a voiced frame.
    pub fn voice_ago(&self) -> f64 {
        now() - self.sh.lock().voice_at
    }
    pub fn switch_now(&self) {
        self.switch.store(true, Ordering::SeqCst);
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
    pub fn on_state_change(&self, f: impl Fn(MicState) + Send + Sync + 'static) {
        self.on_change.lock().push(Arc::new(f));
    }
    pub fn set_echo(&self, e: Option<Arc<EchoCanceller>>) {
        self.sh.lock().echo = e;
    }
    /// Nothing is playing (safe to switch devices).
    pub fn set_quiet(&self, f: impl Fn() -> bool + Send + Sync + 'static) {
        *self.quiet.lock() = Arc::new(f);
    }
    /// Voice setup's learned speech bar (room floor × ratio), clamped 1.8..3.5.
    pub fn set_speech_ratio(&self, r: f32) {
        let r = if r.is_finite() { r.clamp(1.8, 3.5) } else { 2.5 };
        self.ratio.store(r.to_bits(), Ordering::Relaxed);
    }
    pub fn speech_ratio(&self) -> f32 {
        f32::from_bits(self.ratio.load(Ordering::Relaxed))
    }
    /// She spoke over Alo within the last `secs` (echo-cancelled path).
    pub fn talk_over_recent(&self, secs: f32) -> bool {
        now() - self.sh.lock().talk_over_at < secs as f64
    }

    pub fn subscribe(&self) -> Receiver<Arc<Frame>> {
        let (tx, rx) = bounded(SUB_MAX);
        self.sh.lock().subs.push(tx);
        rx
    }

    fn set_state(&self, s: MicState) {
        let changed = {
            let mut sh = self.sh.lock();
            let c = sh.state != s;
            sh.state = s;
            c
        };
        if changed {
            let cbs = self.on_change.lock().clone();
            for cb in cbs {
                cb(s);
            }
        }
    }

    /// Feed 16 kHz planar audio (whole 480-sample frames are used). `t0` = monotonic time of the
    /// first sample.
    pub fn feed(&self, chans: &[Vec<f32>], t0: f64) {
        if chans.is_empty() {
            return;
        }
        let n = chans.iter().map(|c| c.len()).min().unwrap_or(0);
        let ratio = self.speech_ratio();
        let mut p = self.proc_.lock();
        if p.gates.len() != chans.len() {
            let wv = p.with_vad;
            p.gates = (0..chans.len()).map(|_| Gate::new(wv)).collect();
        }
        let mut i = 0;
        while i + FRAME <= n {
            let t = t0 + i as f64 / SR as f64;
            let x: Vec<Vec<f32>> = chans.iter().map(|c| c[i..i + FRAME].to_vec()).collect();
            let rmss: Vec<f32> = x.iter().map(|c| dsp::rms(c)).collect();
            let mut voiced = vec![false; x.len()];
            let mut boosted_all = Vec::with_capacity(x.len());
            for c in 0..x.len() {
                let (v, b) = p.gates[c].call(&x[c], rmss[c], ratio);
                voiced[c] = v;
                boosted_all.push(b);
            }
            for c in 0..x.len() {
                if voiced[c] {
                    let e = p.speech_energy.entry(c).or_insert(0.0);
                    *e = *e * 0.98 + rmss[c];
                }
            }
            let prev_channel = self.sh.lock().channel;
            let channel = p
                .speech_energy
                .iter()
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(c, _)| *c)
                .unwrap_or(prev_channel)
                .min(x.len() - 1);
            let echo = self.sh.lock().echo.clone();
            let mut clean = None;
            let mut clean_voiced = false;
            let mut talk_over = false;
            if let Some(echo) = &echo {
                let cl = echo.process_mic(&x[channel], t);
                let cr = dsp::rms(&cl);
                let wv = p.with_vad;
                let g = p.clean_gate.get_or_insert_with(|| Gate::new(wv));
                clean_voiced = if cr > 1e-6 { g.call(&cl, cr, ratio).0 } else { false };
                if clean_voiced && echo.working() && echo.playing_near(t) {
                    talk_over = true;
                }
                clean = Some(cl);
            }
            let g = &p.gates[channel];
            let floor = g.floor.unwrap_or(g.last_rms);
            let above = (g.last_rms - floor * 1.5).max(0.0) * g.gain();
            let target = (above / 0.08).min(1.0);
            let maxr = rmss.iter().cloned().fold(0.0, f32::max);
            let mut new_state = None;
            if maxr < SILENT_RMS {
                match p.silent_since {
                    None => p.silent_since = Some(t),
                    Some(s) if t - s > 3.0 => new_state = Some(MicState::Silent),
                    _ => {}
                }
            } else {
                p.silent_since = None;
                if self.state() == MicState::Silent {
                    new_state = Some(MicState::Ok);
                }
            }
            if t - p.diag_at > 60.0 {
                p.diag_at = t;
                let parts: Vec<String> = (0..x.len())
                    .map(|c| {
                        let g = &p.gates[c];
                        format!(
                            "input {} level {:.4} background {:.4} speech {:.0}%",
                            c + 1,
                            rmss[c],
                            g.floor.unwrap_or(0.0),
                            100.0 * g.voiced_frames as f32 / g.frames.max(1) as f32
                        )
                    })
                    .collect();
                log::info!("hearing: {}; using input {}", parts.join("; "), channel + 1);
                for g in p.gates.iter_mut() {
                    g.voiced_frames = 0;
                    g.frames = 0;
                }
            }
            let g = &p.gates[channel];
            let active = g.last_rms > MIN_LOUD.max(g.floor.unwrap_or(0.0) * 2.0) || voiced[channel];
            let frame = Arc::new(Frame {
                t,
                active,
                boosted: boosted_all.swap_remove(channel),
                samples: x,
                voiced: voiced.clone(),
                rms: rmss.clone(),
                channel,
                clean,
                clean_voiced,
            });
            {
                let mut sh = self.sh.lock();
                if voiced.iter().any(|&v| v) {
                    sh.voice_at = now();
                }
                if talk_over {
                    sh.talk_over_at = t;
                }
                sh.channel = channel;
                sh.rms = rmss[channel];
                sh.floor = floor;
                sh.level = if target > sh.level { target } else { sh.level * 0.85 + target * 0.15 };
                sh.subs.retain(|s| match s.try_send(frame.clone()) {
                    Ok(()) | Err(TrySendError::Full(_)) => true,
                    Err(TrySendError::Disconnected(_)) => false,
                });
            }
            if let Some(s) = new_state {
                self.set_state(s);
            }
            i += FRAME;
        }
    }

    /// One utterance (blocking). Speech starts at ≥ 4 voiced frames among the last 8 (300 ms
    /// pre-roll kept); ends after `end_pause` s of unvoiced frames (× 1.8 if the partial transcript is
    /// unfinished), or at `phrase_limit`. Hold mode (`until`) records from the first frame.
    pub fn record_phrase(&self, mut o: RecordOpts) -> Option<Vec<f32>> {
        let q = self.subscribe();
        let start = Instant::now();
        let mut pre: VecDeque<Arc<Frame>> = VecDeque::new();
        let mut recent: VecDeque<bool> = VecDeque::new();
        let mut frames: Vec<Arc<Frame>> = vec![];
        let mut live: Vec<f32> = vec![];
        let mut quiet = 0.0f32;
        let is = |f: Option<&(dyn Fn() -> bool + Sync)>| f.is_some_and(|f| f());
        loop {
            if is(o.cancelled) || self.stop.load(Ordering::Relaxed) {
                return None;
            }
            if (is(o.until) || is(o.finish)) && q.is_empty() {
                return if frames.is_empty() { None } else { Some(mono(&frames, o.use_clean, self.channel())) };
            }
            let f = match q.recv_timeout(Duration::from_millis(100)) {
                Ok(f) => f,
                Err(RecvTimeoutError::Timeout) => {
                    let el = start.elapsed().as_secs_f32();
                    if frames.is_empty() && o.until.is_none() && el > o.timeout {
                        return None;
                    }
                    if frames.is_empty() && o.until.is_some() && el > o.phrase_limit {
                        return None;
                    }
                    continue;
                }
                Err(_) => return None,
            };
            let v = if o.use_clean && f.clean.is_some() { f.clean_voiced } else { f.any_voiced() };
            if frames.is_empty() && o.until.is_some() {
                // holding: everything counts
                live.extend_from_slice(f.chosen());
                frames.push(f);
                continue;
            }
            if frames.is_empty() {
                pre.push_back(f.clone());
                if pre.len() > 10 {
                    pre.pop_front();
                }
                recent.push_back(v);
                if recent.len() > 8 {
                    recent.pop_front();
                }
                if recent.iter().filter(|&&r| r).count() >= 4 {
                    frames = pre.drain(..).collect();
                    for fr in &frames {
                        live.extend_from_slice(fr.chosen());
                    }
                } else if start.elapsed().as_secs_f32() > o.timeout {
                    return None;
                }
                continue;
            }
            live.extend_from_slice(f.chosen());
            frames.push(f);
            if let Some(cb) = o.on_audio.as_mut() {
                cb(&live);
            }
            quiet = if v { 0.0 } else { quiet + FRAME as f32 / SR as f32 };
            let unfinished = o.partial.is_some_and(|p| crate::voice::text::unfinished(&p()));
            let need = o.end_pause * if unfinished { 1.8 } else { 1.0 };
            let span = (frames[frames.len() - 1].t - frames[0].t) as f32;
            if (o.until.is_none() && quiet >= need) || span > o.phrase_limit {
                break;
            }
        }
        Some(mono(&frames, o.use_clean, self.channel()))
    }

    // ---- device thread ----

    fn run(self: Arc<Self>) {
        let mut last_name: Option<String> = None;
        while !self.stop.load(Ordering::Relaxed) {
            let pending = self.sh.lock().pending.take();
            let want = (self.choice)();
            let picked = match pending {
                Some(name) => devices::inputs().into_iter().find(|(n, ..)| *n == name).map(|(n, d, ch, def)| {
                    (devices::InputInfo { name: n, channels: ch, is_default: def, rms: vec![], error: None }, d)
                }),
                None => devices::pick(&want),
            };
            self.sh.lock().devices = devices::input_names();
            let Some((info, dev)) = picked else {
                self.set_state(MicState::NoMicrophone);
                self.sleep(5.0);
                continue;
            };
            if last_name.as_deref() != Some(info.name.as_str()) {
                log::info!(
                    "microphone: {} ({} channel{})",
                    info.name,
                    info.channels,
                    if info.channels > 1 { "s" } else { "" }
                );
                self.proc_.lock().speech_energy.clear();
                self.sh.lock().channel = 0;
            }
            last_name = Some(info.name.clone());
            self.sh.lock().device = Some(info.name.clone());
            {
                let mut p = self.proc_.lock();
                p.gates.clear(); // fresh gates every (re)open
                p.clean_gate = None;
            }
            self.switch.store(false, Ordering::SeqCst);
            if let Err(e) = self.hear(&dev, &want) {
                log::warn!("microphone stopped ({e}); trying again");
                self.sleep(1.0);
            }
            devices::clear_output_cache();
        }
    }

    fn sleep(&self, secs: f64) {
        let until = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < until && !self.stop.load(Ordering::Relaxed) && !self.switch.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        self.switch.store(false, Ordering::SeqCst);
    }

    /// Run one stream until it errors, stalls, goes silent (auto) or a switch is asked for.
    fn hear(&self, dev: &cpal::Device, want: &str) -> Result<(), String> {
        enum Msg {
            Data(f64, Vec<f32>),
            Err(String),
        }
        let cfg = dev.default_input_config().map_err(|e| e.to_string())?;
        let ch_dev = (cfg.channels() as usize).max(1);
        let rate = cfg.sample_rate().0;
        let fmt = cfg.sample_format();
        let sc: cpal::StreamConfig = cfg.into();
        let (tx, rx) = bounded::<Msg>(256);
        let tx2 = tx.clone();
        let stream = devices::build_input(
            dev,
            &sc,
            fmt,
            move |d| {
                let _ = tx.try_send(Msg::Data(now(), d));
            },
            move |e| {
                let _ = tx2.try_send(Msg::Err(e.to_string()));
            },
        )?;
        stream.play().map_err(|e| e.to_string())?;
        self.set_state(MicState::Ok);
        let ch = ch_dev.min(devices::MAX_CHANNELS);
        let mut rs = dsp::Resample::new(rate, SR, ch, 1024);
        let mut pend: Vec<Vec<f32>> = vec![vec![]; ch];
        let mut received: u64 = 0;
        let mut emitted: u64 = 0;
        let mut anchor: Option<f64> = None;
        let mut last_data = Instant::now();
        let auto = want.is_empty() || want == "auto";
        loop {
            if self.stop.load(Ordering::Relaxed) || self.switch.load(Ordering::Relaxed) {
                return Ok(());
            }
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(Msg::Data(tc, data)) => {
                    last_data = Instant::now();
                    let frames_in = data.len() / ch_dev;
                    received += frames_in as u64;
                    let est = tc - received as f64 / rate as f64;
                    anchor = Some(match anchor {
                        None => est,
                        Some(a) if est < a => est,
                        Some(a) => a + (est - a) * 0.01,
                    });
                    let mut planar = vec![Vec::with_capacity(frames_in); ch];
                    for f in 0..frames_in {
                        for (c, p) in planar.iter_mut().enumerate() {
                            p.push(data[f * ch_dev + c]);
                        }
                    }
                    let out = rs.push(&planar);
                    for (p, o) in pend.iter_mut().zip(out) {
                        p.extend(o);
                    }
                    let whole = pend[0].len() / FRAME * FRAME;
                    if whole > 0 {
                        let chunk: Vec<Vec<f32>> = pend.iter_mut().map(|p| p.drain(..whole).collect()).collect();
                        let t0 = anchor.unwrap_or(tc) + (emitted as f64 - rs.delay() as f64) / SR as f64;
                        emitted += whole as u64;
                        self.feed(&chunk, t0);
                    }
                }
                Ok(Msg::Err(e)) => return Err(e),
                Err(RecvTimeoutError::Timeout) => {
                    if last_data.elapsed() > Duration::from_secs(3) {
                        return Err("no sound arriving".into());
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Err("stream closed".into()),
            }
            if auto && self.state() == MicState::Silent {
                let since = self.proc_.lock().silent_since;
                if let Some(s) = since {
                    if now() - s > DEAD_AFTER {
                        log::info!("microphone has gone silent; looking for another");
                        return Ok(());
                    }
                }
            }
        }
    }

    /// Routine look for new microphones, without stopping hearing (probes on this thread).
    fn watch(self: Arc<Self>) {
        let mut last = Instant::now();
        let mut known: Vec<String> = vec![];
        while !self.stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(500));
            if last.elapsed().as_secs_f64() < REFRESH_EVERY {
                continue;
            }
            let want = (self.choice)();
            let quiet = (self.quiet.lock().clone())();
            if !(want.is_empty() || want == "auto") || !quiet || self.voice_ago() < 3.0 {
                continue;
            }
            last = Instant::now();
            let names = devices::input_names();
            let current = self.device_name();
            let changed = names != known;
            known = names.clone();
            self.sh.lock().devices = names;
            if !changed || current.is_none() {
                continue;
            }
            let probed = devices::list_inputs_probed();
            let cur_score =
                probed.iter().find(|(i, _)| Some(&i.name) == current.as_ref()).map(|(i, _)| i.score()).unwrap_or(-1000);
            if let Some((best, _)) = probed.iter().max_by_key(|(i, _)| i.score()) {
                if Some(&best.name) != current.as_ref() && best.score() > cur_score && best.score() > -500 {
                    log::info!("a better microphone appeared: {}", best.name);
                    self.sh.lock().pending = Some(best.name.clone());
                    self.switch_now();
                }
            }
        }
    }
}

/// The phrase as one mono track: clean copy if asked, else the channel her voice was loudest on.
fn mono(frames: &[Arc<Frame>], use_clean: bool, channel: usize) -> Vec<f32> {
    if use_clean && frames.iter().all(|f| f.clean.is_some()) {
        return frames.iter().flat_map(|f| f.clean.clone().unwrap_or_default()).collect();
    }
    let chs = frames.first().map_or(1, |f| f.samples.len());
    let c = if chs == 1 {
        0
    } else {
        let mut score = vec![0.0f32; chs];
        for f in frames {
            for c in 0..chs.min(f.voiced.len()) {
                if f.voiced[c] {
                    score[c] += f.rms[c];
                }
            }
        }
        let (best, max) = score.iter().enumerate().fold((0, 0.0), |a, (i, &s)| if s > a.1 { (i, s) } else { a });
        if max > 0.0 { best } else { channel.min(chs - 1) }
    };
    frames.iter().flat_map(|f| f.samples[c.min(f.samples.len() - 1)].clone()).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn hear_dir() -> std::path::PathBuf {
        crate::paths::models_dir().join("test").join("hear")
    }

    /// Feed a recording through the Ear and print what it decides per channel.
    #[test]
    fn ear_on_h6_recordings() {
        if !crate::audio::tests::hear_dir().join("spk_en.wav").exists() {
            eprintln!("skipped: the owner's H6 recordings are only on the dev PC");
            return;
        }
        for name in ["room", "spk_zh", "spk_en"] {
            let (chans, sr) = dsp::read_wav(&hear_dir().join(format!("{name}.wav"))).unwrap();
            assert_eq!(sr, 16000);
            let ear = Ear::offline();
            let rx = ear.subscribe();
            let t0 = now();
            for (k, i) in (0..chans[0].len() / FRAME).enumerate() {
                let block: Vec<Vec<f32>> = chans.iter().map(|c| c[i * FRAME..(i + 1) * FRAME].to_vec()).collect();
                ear.feed(&block, t0 + k as f64 * 0.03);
            }
            let frames: Vec<Arc<Frame>> = rx.try_iter().collect();
            let voiced = frames.iter().filter(|f| f.any_voiced()).count();
            let maxr = frames.iter().map(|f| f.rms[f.channel]).fold(0.0, f32::max);
            let maxlevel = frames.len();
            println!(
                "{name}: {} ch, {} frames, voiced {voiced}, channel {}, floor {:.5}, max rms {:.4}, rms per ch {:?}",
                chans.len(),
                maxlevel,
                ear.channel(),
                ear.floor(),
                maxr,
                chans.iter().map(|c| dsp::rms(c)).collect::<Vec<_>>()
            );
            if name == "room" {
                assert!(voiced * 20 < frames.len(), "room should be mostly unvoiced");
            } else {
                assert!(voiced > 10, "{name}: speech should be voiced");
            }
        }
    }

    #[test]
    fn record_phrase_from_feed() {
        if !crate::audio::tests::hear_dir().join("spk_en.wav").exists() {
            eprintln!("skipped: the owner's H6 recordings are only on the dev PC");
            return;
        }
        let (chans, _) = dsp::read_wav(&hear_dir().join("spk_en.wav")).unwrap();
        let ear = Ear::offline();
        let e2 = ear.clone();
        let feeder = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            let t0 = now();
            let n = chans.len();
            for (k, i) in (0..chans[0].len() / FRAME).enumerate() {
                let block: Vec<Vec<f32>> = chans.iter().map(|c| c[i * FRAME..(i + 1) * FRAME].to_vec()).collect();
                e2.feed(&block, t0 + k as f64 * 0.03);
                if k % 8 == 0 {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            for k in 0..60 {
                e2.feed(&vec![vec![0.0001; FRAME]; n], t0 + 1000.0 + k as f64 * 0.03);
            }
        });
        let audio = ear.record_phrase(RecordOpts { timeout: 5.0, phrase_limit: 10.0, end_pause: 0.8, ..Default::default() });
        feeder.join().unwrap();
        let audio = audio.expect("a phrase");
        println!("phrase {:.2}s", audio.len() as f32 / 16000.0);
        assert!(audio.len() > 16000 / 2);
    }
}

