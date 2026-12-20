//! Microphone and speaker devices over cpal (WASAPI on Windows).
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;
use regex::Regex;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

pub const SILENT_RMS: f32 = 1e-5;
pub const MAX_CHANNELS: usize = 8;

static VIRTUAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)steam streaming|vb-audio|cable output|voicemeeter|stereo mix|what u hear|loopback|wave out|virtual|sound mapper|primary sound capture").unwrap()
});
static LIKELY_MIC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)microphone|mic\b|headset|array|webcam|camera|usb audio|rode|yeti|blue|shure|麦克风|耳机").unwrap()
});

#[derive(Clone, Debug)]
pub struct InputInfo {
    pub name: String,
    pub channels: usize,
    pub is_default: bool,
    pub rms: Vec<f32>,
    pub error: Option<String>,
}

impl InputInfo {
    pub fn dead(&self) -> bool {
        self.error.is_none() && !self.rms.is_empty() && self.rms.iter().cloned().fold(0.0, f32::max) < SILENT_RMS
    }

    pub fn score(&self) -> i32 {
        if self.error.is_some() {
            return -1000;
        }
        if self.dead() {
            return -500;
        }
        score_name(&self.name, self.is_default)
    }
}

pub fn score_name(name: &str, is_default: bool) -> i32 {
    let mut s = 0;
    if VIRTUAL.is_match(name) {
        s -= 200;
    }
    if LIKELY_MIC.is_match(name) {
        s += 20;
    }
    if is_default {
        s += 10;
    }
    s
}

/// A saved name matches a device: exactly, or a saved MME name (≤ 31 chars, MME truncates) is the
/// start of the WASAPI name.
pub fn name_matches(saved: &str, device: &str) -> bool {
    if saved.is_empty() {
        return false;
    }
    saved == device || (saved.chars().count() <= 31 && device.starts_with(saved))
}

pub fn host() -> cpal::Host {
    cpal::default_host()
}

/// Input devices (name, device, channels, is_default), default first.
pub fn inputs() -> Vec<(String, cpal::Device, usize, bool)> {
    let h = host();
    let default = h.default_input_device().and_then(|d| d.name().ok());
    let mut out = Vec::new();
    if let Ok(devs) = h.input_devices() {
        for d in devs {
            let Ok(name) = d.name() else { continue };
            let ch = d.default_input_config().map(|c| c.channels() as usize).unwrap_or(1);
            let is_default = default.as_deref() == Some(name.as_str());
            out.push((name, d, ch.clamp(1, MAX_CHANNELS), is_default));
        }
    }
    out.sort_by_key(|x| !x.3);
    out
}

pub fn input_names() -> Vec<String> {
    inputs().into_iter().map(|x| x.0).collect()
}

/// Open the device for ~0.6 s and measure per-channel RMS over the last 0.5 s.
pub fn probe(dev: &cpal::Device) -> (Vec<f32>, Option<String>) {
    let cfg = match dev.default_input_config() {
        Ok(c) => c,
        Err(e) => return (vec![], Some(short(e.to_string()))),
    };
    let ch = cfg.channels() as usize;
    let rate = cfg.sample_rate().0 as usize;
    let fmt = cfg.sample_format();
    let sc: cpal::StreamConfig = cfg.into();
    let buf: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
    let err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let b2 = buf.clone();
    let e2 = err.clone();
    let push = move |x: Vec<f32>| {
        let mut b = b2.lock();
        if b.len() < rate * ch * 2 {
            b.extend(x);
        }
    };
    let on_err = move |e: cpal::StreamError| {
        *e2.lock() = Some(short(e.to_string()));
    };
    let stream = build_input(dev, &sc, fmt, push, on_err);
    let stream = match stream {
        Ok(s) => s,
        Err(e) => return (vec![], Some(short(e))),
    };
    if let Err(e) = stream.play() {
        return (vec![], Some(short(e.to_string())));
    }
    std::thread::sleep(Duration::from_millis(650));
    drop(stream);
    if let Some(e) = err.lock().take() {
        return (vec![], Some(e));
    }
    let b = buf.lock();
    let frames = b.len() / ch.max(1);
    let settle = (rate * 30 / 1000).min(frames);
    let take = (rate / 2).min(frames - settle);
    if take == 0 {
        return (vec![], Some("no audio arrived".into()));
    }
    let start = frames - take;
    let mut rms = vec![0.0f32; ch.min(MAX_CHANNELS)];
    for (c, r) in rms.iter_mut().enumerate() {
        let s: f32 = (start..frames).map(|i| b[i * ch + c].powi(2)).sum();
        *r = (s / take as f32).sqrt();
    }
    (rms, None)
}

fn short(s: String) -> String {
    s.chars().take(120).collect()
}

/// Every input with probe results, default first.
pub fn list_inputs_probed() -> Vec<(InputInfo, cpal::Device)> {
    inputs()
        .into_iter()
        .map(|(name, dev, channels, is_default)| {
            let (rms, error) = probe(&dev);
            (InputInfo { name, channels, is_default, rms, error }, dev)
        })
        .collect()
}

/// Pick a microphone: the chosen one if it works, else the best scoring (never a dead/erroring one).
pub fn pick(want: &str) -> Option<(InputInfo, cpal::Device)> {
    let devices = list_inputs_probed();
    if !want.is_empty() && want != "auto" {
        if let Some(d) = devices.iter().find(|(i, _)| name_matches(want, &i.name) && i.error.is_none()) {
            return Some(d.clone());
        }
        log::warn!("chosen microphone {want:?} not found; choosing automatically");
    }
    let mut ranked = devices;
    ranked.sort_by_key(|(i, _)| -i.score());
    ranked.into_iter().next().filter(|(i, _)| i.score() > -500)
}

/// Build an input stream delivering interleaved f32 whatever the device's sample format.
pub fn build_input<F, E>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    fmt: cpal::SampleFormat,
    mut on_data: F,
    on_err: E,
) -> Result<cpal::Stream, String>
where
    F: FnMut(Vec<f32>) + Send + 'static,
    E: FnMut(cpal::StreamError) + Send + 'static,
{
    use cpal::SampleFormat as S;
    let r = match fmt {
        S::F32 => dev.build_input_stream(cfg, move |d: &[f32], _: &_| on_data(d.to_vec()), on_err, None),
        S::I16 => dev.build_input_stream(
            cfg,
            move |d: &[i16], _: &_| on_data(d.iter().map(|&v| v as f32 / 32768.0).collect()),
            on_err,
            None,
        ),
        S::I32 => dev.build_input_stream(
            cfg,
            move |d: &[i32], _: &_| on_data(d.iter().map(|&v| v as f32 / 2147483648.0).collect()),
            on_err,
            None,
        ),
        S::U16 => dev.build_input_stream(
            cfg,
            move |d: &[u16], _: &_| on_data(d.iter().map(|&v| (v as f32 - 32768.0) / 32768.0).collect()),
            on_err,
            None,
        ),
        other => return Err(format!("unsupported sample format {other:?}")),
    };
    r.map_err(|e| e.to_string())
}

static OUT_CACHE: LazyLock<Mutex<HashMap<String, Option<cpal::Device>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn list_outputs() -> Vec<String> {
    let h = host();
    let mut v: Vec<String> = h
        .output_devices()
        .map(|it| it.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    v.dedup();
    v
}

/// The output device for a saved name; "" / "auto" = Windows default (follows headphones). Cached.
pub fn output_device(name: &str) -> Option<cpal::Device> {
    let h = host();
    if name.is_empty() || name == "auto" {
        return h.default_output_device();
    }
    if let Some(d) = OUT_CACHE.lock().get(name) {
        return d.clone().or_else(|| h.default_output_device());
    }
    let found = h
        .output_devices()
        .ok()
        .and_then(|mut it| it.find(|d| d.name().map(|n| name_matches(name, &n)).unwrap_or(false)));
    OUT_CACHE.lock().insert(name.to_string(), found.clone());
    found.or_else(|| h.default_output_device())
}

pub fn clear_output_cache() {
    OUT_CACHE.lock().clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_scores() {
        assert!(name_matches("Microphone (Realtek(R) Audio)", "Microphone (Realtek(R) Audio)"));
        assert!(name_matches("Microphone (ZOOM H6 Audio Inte", "Microphone (ZOOM H6 Audio Interface)"));
        assert!(!name_matches("Microphone (ZOOM H6 Audio Interface) extra long name", "Microphone (ZOOM H6 Audio Interface)"));
        assert!(!name_matches("", "x"));
        assert!(score_name("Microphone (USB Audio)", true) == 30);
        assert!(score_name("CABLE Output (VB-Audio Virtual Cable)", false) < -100);
        let dead = InputInfo { name: "Mic".into(), channels: 1, is_default: false, rms: vec![0.0], error: None };
        assert_eq!(dead.score(), -500);
    }
}
