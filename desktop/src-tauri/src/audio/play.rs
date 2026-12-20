//! Playback: mono f32 at any rate to a named or default output device, written in small pieces so
//! stop and duck act at once (at most ~`AHEAD` seconds are queued in front of the device).
use super::devices;
use super::dsp::Resample;
use cpal::traits::{DeviceTrait, StreamTrait};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

/// Seconds queued ahead of the device at most.
pub const AHEAD: f32 = 0.08;

/// Shared queue of interleaved device-rate samples. Cloneable handle so another thread can clear it.
#[derive(Clone, Default)]
pub struct OutQueue(Arc<Mutex<VecDeque<f32>>>);

impl OutQueue {
    pub fn clear(&self) {
        self.0.lock().clear();
    }
    pub fn len(&self) -> usize {
        self.0.lock().len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// One output stream (not Send: keep it on the thread that opened it).
pub struct OutStream {
    _stream: cpal::Stream,
    queue: OutQueue,
    rate: u32,
    channels: usize,
    in_rate: u32,
    rs: Resample,
}

impl OutStream {
    pub fn open(device: &str, in_rate: u32) -> anyhow::Result<OutStream> {
        let dev = devices::output_device(device).ok_or_else(|| anyhow::anyhow!("no speaker"))?;
        let cfg = dev.default_output_config()?;
        let rate = cfg.sample_rate().0;
        let channels = cfg.channels() as usize;
        let fmt = cfg.sample_format();
        let sc: cpal::StreamConfig = cfg.into();
        let queue = OutQueue::default();
        let q = queue.0.clone();
        let err = |e: cpal::StreamError| log::debug!("speaker stream: {e}");
        use cpal::SampleFormat as S;
        let stream = match fmt {
            S::F32 => dev.build_output_stream(
                &sc,
                move |d: &mut [f32], _: &_| {
                    let mut q = q.lock();
                    for v in d.iter_mut() {
                        *v = q.pop_front().unwrap_or(0.0);
                    }
                },
                err,
                None,
            )?,
            S::I16 => dev.build_output_stream(
                &sc,
                move |d: &mut [i16], _: &_| {
                    let mut q = q.lock();
                    for v in d.iter_mut() {
                        *v = (q.pop_front().unwrap_or(0.0).clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                },
                err,
                None,
            )?,
            S::I32 => dev.build_output_stream(
                &sc,
                move |d: &mut [i32], _: &_| {
                    let mut q = q.lock();
                    for v in d.iter_mut() {
                        *v = (q.pop_front().unwrap_or(0.0).clamp(-1.0, 1.0) as f64 * 2147483647.0) as i32;
                    }
                },
                err,
                None,
            )?,
            other => anyhow::bail!("unsupported speaker format {other:?}"),
        };
        stream.play()?;
        let chunk = (in_rate as usize / 20).max(1);
        Ok(OutStream { _stream: stream, queue, rate, channels, in_rate, rs: Resample::new(in_rate, rate, 1, chunk) })
    }

    pub fn queue(&self) -> OutQueue {
        self.queue.clone()
    }

    /// Seconds of sound queued in front of the device.
    pub fn queued_secs(&self) -> f32 {
        self.queue.len() as f32 / (self.rate as f32 * self.channels as f32)
    }

    fn push_device(&mut self, mono: &[f32]) {
        let mut q = self.queue.0.lock();
        for &v in mono {
            for _ in 0..self.channels {
                q.push_back(v);
            }
        }
    }

    /// Write a piece (blocking until the queue has room), resampled to the device. `abort` is checked
    /// while waiting.
    pub fn write(&mut self, mono: &[f32], abort: &dyn Fn() -> bool) {
        let out = self.rs.push(&[mono.to_vec()]);
        self.wait_room(abort);
        if abort() {
            return;
        }
        self.push_device(&out[0]);
    }

    fn wait_room(&self, abort: &dyn Fn() -> bool) {
        while self.queued_secs() > AHEAD && !abort() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Flush the resampler and wait until everything has played (or abort / timeout).
    pub fn finish(&mut self, abort: &dyn Fn() -> bool) {
        let tail = self.rs.flush();
        if !abort() {
            self.push_device(&tail[0]);
        }
        let t0 = std::time::Instant::now();
        while !self.queue.is_empty() && !abort() && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        // the device buffer itself (~10-20 ms)
        if !abort() {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn in_rate(&self) -> u32 {
        self.in_rate
    }
}

/// Play mono samples to the end (blocking). Errors are logged at debug.
pub fn play_blocking(samples: &[f32], rate: u32, device: &str) {
    match OutStream::open(device, rate) {
        Ok(mut s) => {
            let piece = (rate as usize / 20).max(1);
            for c in samples.chunks(piece) {
                s.write(c, &|| false);
            }
            s.finish(&|| false);
        }
        Err(e) => log::debug!("couldn't play a sound: {e}"),
    }
}

/// Chime tones: fundamental + 2nd harmonic, 12 ms attack, 40 ms release.
pub fn tone(parts: &[(f32, f32)], rate: u32, volume: f32) -> Vec<f32> {
    let mut out = Vec::new();
    for &(freq, dur) in parts {
        let n = (rate as f32 * dur) as usize;
        for i in 0..n {
            let t = i as f32 / rate as f32;
            let env = (t / 0.012).min((dur - t) / 0.04).min(1.0);
            let w = 2.0 * std::f32::consts::PI * freq * t;
            out.push((w.sin() * env * 0.8 + (2.0 * w).sin() * env * 0.2) * volume);
        }
    }
    out
}

pub fn chime_samples(kind: &str) -> Option<Vec<f32>> {
    let parts: &[(f32, f32)] = match kind {
        "listening" => &[(659.3, 0.09), (987.8, 0.12)], // E5 -> B5 rising: "I'm listening"
        "heard" => &[(987.8, 0.08), (740.0, 0.11)],     // falling: "got it"
        "missed" => &[(392.0, 0.12), (349.2, 0.16)],    // low: "didn't catch that"
        _ => return None,
    };
    Some(tone(parts, 24000, 0.18))
}

/// Play a chime without blocking; returns its length in seconds (0 for an unknown kind).
pub fn chime(kind: &str, volume: f32, device: &str) -> f32 {
    let Some(base) = chime_samples(kind) else { return 0.0 };
    let v = volume.clamp(0.0, 1.5);
    let samples: Vec<f32> = base.iter().map(|s| s * v).collect();
    let secs = samples.len() as f32 / 24000.0;
    let device = device.to_string();
    let _ = std::thread::Builder::new().name("chime".into()).spawn(move || play_blocking(&samples, 24000, &device));
    secs
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chime_lengths() {
        assert!((chime_samples("listening").unwrap().len() as f32 / 24000.0 - 0.21).abs() < 0.001);
        assert!((chime_samples("heard").unwrap().len() as f32 / 24000.0 - 0.19).abs() < 0.001);
        assert!((chime_samples("missed").unwrap().len() as f32 / 24000.0 - 0.28).abs() < 0.001);
        assert!(chime_samples("nope").is_none());
        let s = chime_samples("listening").unwrap();
        assert!(s.iter().all(|v| v.abs() <= 0.18 + 1e-6));
    }
}
