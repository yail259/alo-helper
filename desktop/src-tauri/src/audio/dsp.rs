//! Small signal helpers: rms, louder(), a streaming AGC, a resampler wrapper, WAV reading for tests.
use rubato::{FftFixedInOut, Resampler};

pub fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

/// Loudest 30 ms block RMS.
pub fn loudest(audio: &[f32]) -> f32 {
    audio.chunks_exact(480).map(rms).fold(0.0, f32::max)
}

/// Bring quiet speech up so the loudest 30 ms block reaches `target` RMS (never turns down, gain ≤ `cap`).
pub fn louder_with(audio: &[f32], target: f32, cap: f32) -> Vec<f32> {
    let loud = loudest(audio);
    let gain = if loud > 0.0 { (target / loud).min(cap) } else { 1.0 };
    if gain <= 1.0 {
        return audio.to_vec();
    }
    audio.iter().map(|v| (v * gain).clamp(-1.0, 1.0)).collect()
}

pub fn louder(audio: &[f32]) -> Vec<f32> {
    louder_with(audio, 0.1, 30.0)
}

/// Streaming automatic gain: like `louder()` but for a live stream. Peak-hold envelope of the block RMS
/// with a slow release (halves in ~3 s), gain = target / envelope clamped to 1..cap, ramped per block.
#[derive(Clone)]
pub struct Agc {
    env: f32,
    recent: std::collections::VecDeque<f32>,
    gain: f32,
    pub target: f32,
    pub cap: f32,
}

impl Default for Agc {
    fn default() -> Self {
        Agc { env: 0.0, recent: Default::default(), gain: 1.0, target: 0.1, cap: 30.0 }
    }
}

impl Agc {
    pub fn gain(&self) -> f32 {
        self.gain
    }

    /// Process one block (any length; tuned for 480 samples).
    pub fn process(&mut self, x: &[f32]) -> Vec<f32> {
        // envelope from the mean of the last 5 blocks (~150 ms): a knock or a click (one loud block)
        // doesn't turn the gain down for seconds, a syllable does
        self.recent.push_back(rms(x));
        if self.recent.len() > 5 {
            self.recent.pop_front();
        }
        let r = self.recent.iter().sum::<f32>() / self.recent.len() as f32;
        let decay = 0.5f32.powf(x.len() as f32 / 16000.0 / 3.0);
        self.env = r.max(self.env * decay);
        let want = if self.env > 0.0 { (self.target / self.env).clamp(1.0, self.cap) } else { 1.0 };
        let from = self.gain;
        self.gain = want;
        let n = x.len().max(1) as f32;
        x.iter()
            .enumerate()
            .map(|(i, v)| {
                // ramp down at once if needed (no clipping), up across the block
                let g = if want < from { want } else { from + (want - from) * (i as f32 + 1.0) / n };
                (v * g).clamp(-1.0, 1.0)
            })
            .collect()
    }
}

/// Fixed-ratio resampler for any number of channels (pass-through when the rates match).
pub struct Resample {
    inner: Option<FftFixedInOut<f32>>,
    pending: Vec<Vec<f32>>,
    channels: usize,
}

impl Resample {
    pub fn new(from: u32, to: u32, channels: usize, chunk: usize) -> Self {
        let inner = if from == to {
            None
        } else {
            FftFixedInOut::<f32>::new(from as usize, to as usize, chunk, channels.max(1)).ok()
        };
        Resample { inner, pending: vec![Vec::new(); channels.max(1)], channels: channels.max(1) }
    }

    /// Samples of delay the resampler adds, at the output rate.
    pub fn delay(&self) -> usize {
        self.inner.as_ref().map_or(0, |r| r.output_delay())
    }

    /// Push planar input; returns whatever planar output is ready.
    pub fn push(&mut self, input: &[Vec<f32>]) -> Vec<Vec<f32>> {
        let Some(r) = self.inner.as_mut() else {
            return input.to_vec();
        };
        for (c, p) in self.pending.iter_mut().enumerate() {
            if let Some(x) = input.get(c) {
                p.extend_from_slice(x);
            }
        }
        let mut out = vec![Vec::new(); self.channels];
        loop {
            let need = r.input_frames_next();
            if self.pending[0].len() < need {
                break;
            }
            let chunk: Vec<Vec<f32>> = self.pending.iter_mut().map(|p| p.drain(..need).collect()).collect();
            match r.process(&chunk, None) {
                Ok(res) => {
                    for (o, x) in out.iter_mut().zip(res) {
                        o.extend(x);
                    }
                }
                Err(_) => break,
            }
        }
        out
    }

    /// Flush what's left (end of a sentence), padding with silence.
    pub fn flush(&mut self) -> Vec<Vec<f32>> {
        if self.inner.is_none() || self.pending[0].is_empty() {
            return vec![Vec::new(); self.channels];
        }
        let need = self.inner.as_ref().map_or(0, |r| r.input_frames_next());
        let delay = self.delay();
        let pad: Vec<Vec<f32>> = self
            .pending
            .iter()
            .map(|p| vec![0.0; need.saturating_sub(p.len() % need.max(1)) + need])
            .collect();
        let real = self.pending[0].len();
        let mut out = self.push(&pad);
        // keep only the real part (+ delay)
        let ratio = self.inner.as_ref().map_or(1.0, |r| r.output_frames_next() as f32 / need.max(1) as f32);
        let keep = ((real as f32 * ratio) as usize + delay).min(out[0].len());
        for o in out.iter_mut() {
            o.truncate(keep);
        }
        for p in self.pending.iter_mut() {
            p.clear();
        }
        out
    }
}

/// Read a WAV file as planar f32 channels + sample rate.
pub fn read_wav(path: &std::path::Path) -> anyhow::Result<(Vec<Vec<f32>>, u32)> {
    let mut r = hound::WavReader::open(path)?;
    let spec = r.spec();
    let ch = spec.channels as usize;
    let inter: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.map(|v| v as f32 / scale)).collect::<Result<_, _>>()?
        }
    };
    let mut out = vec![Vec::with_capacity(inter.len() / ch.max(1)); ch];
    for (i, v) in inter.into_iter().enumerate() {
        out[i % ch].push(v);
    }
    Ok((out, spec.sample_rate))
}

pub fn write_wav(path: &std::path::Path, samples: &[f32], rate: u32) -> anyhow::Result<()> {
    let spec = hound::WavSpec { channels: 1, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec)?;
    for &s in samples {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
    }
    w.finalize()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn louder_boosts_quiet_only() {
        let quiet: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.1).sin() * 0.01).collect();
        let l = louder(&quiet);
        assert!((loudest(&l) - 0.1).abs() < 0.01);
        let loud: Vec<f32> = quiet.iter().map(|v| v * 30.0).collect();
        assert_eq!(louder(&loud), loud);
    }

    #[test]
    fn agc_brings_quiet_up() {
        let mut agc = Agc::default();
        let x: Vec<f32> = (0..480).map(|i| (i as f32 * 0.2).sin() * 0.005).collect();
        let mut y = Vec::new();
        for _ in 0..20 {
            y = agc.process(&x);
        }
        assert!(rms(&y) > 0.08, "{}", rms(&y));
    }

    #[test]
    fn resample_48_to_16() {
        let mut r = Resample::new(48000, 16000, 2, 960);
        let x: Vec<f32> = (0..48000).map(|i| (i as f32 * 2.0 * std::f32::consts::PI * 440.0 / 48000.0).sin()).collect();
        let mut n = 0;
        for c in x.chunks(441) {
            let out = r.push(&[c.to_vec(), c.to_vec()]);
            n += out[0].len();
        }
        n += r.flush()[0].len();
        assert!((15800..=16400).contains(&n), "{n}");
    }
}

/// High-pass biquad (RBJ, Q 0.707). Room rumble and hum sit below ~200 Hz; speech mostly above.
/// On the owner's ZOOM H6 a 200 Hz high-pass took Silero from 0 to 146 speech frames on "Hey Alo"
/// while room noise stayed at 0.
#[derive(Clone)]
pub struct HighPass {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

pub const HIGH_PASS_HZ: f32 = 200.0;

impl HighPass {
    pub fn new(fc: f32, rate: f32) -> Self {
        let w = 2.0 * std::f32::consts::PI * fc / rate;
        let (s, c) = w.sin_cos();
        let al = s / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + al;
        HighPass {
            b: [(1.0 + c) / 2.0 / a0, -(1.0 + c) / a0, (1.0 + c) / 2.0 / a0],
            a: [-2.0 * c / a0, (1.0 - al) / a0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    pub fn process(&mut self, x: &[f32]) -> Vec<f32> {
        x.iter()
            .map(|&v| {
                let y = self.b[0] * v + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
                self.x = [v, self.x[0]];
                self.y = [y, self.y[0]];
                y
            })
            .collect()
    }
}

impl Default for HighPass {
    fn default() -> Self {
        HighPass::new(HIGH_PASS_HZ, 16000.0)
    }
}

/// One-shot high-pass of a clip.
pub fn high_pass(audio: &[f32]) -> Vec<f32> {
    HighPass::default().process(audio)
}
