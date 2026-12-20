//! Echo canceller for talk-over (port of aec.py): partitioned-block frequency-domain adaptive filter,
//! ~0.4 s echo path. One instance shared by the Speaker (reference in) and the Ear (mic in).
use parking_lot::Mutex;
use realfft::num_complex::Complex64;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::collections::VecDeque;
use std::sync::Arc;

const SR: f64 = 16000.0;
const N: usize = 480;
const P: usize = 14;
const MU: f64 = 0.35;
const BINS: usize = N + 1;

struct State {
    w: Vec<Vec<Complex64>>, // learned echo path (P × BINS)
    x: VecDeque<Vec<Complex64>>, // recent reference spectra, newest first
    xbuf: Vec<f64>,
    power: Vec<f64>,
    erle: f64,
    best: f64,
    fwd: Arc<dyn RealToComplex<f64>>,
    inv: Arc<dyn ComplexToReal<f64>>,
}

pub struct EchoCanceller {
    st: Mutex<State>,
    refs: Mutex<VecDeque<(i64, Vec<f64>)>>,
}

impl Default for EchoCanceller {
    fn default() -> Self {
        Self::new()
    }
}

impl EchoCanceller {
    pub fn new() -> Self {
        let mut planner = RealFftPlanner::<f64>::new();
        let fwd = planner.plan_fft_forward(2 * N);
        let inv = planner.plan_fft_inverse(2 * N);
        EchoCanceller {
            st: Mutex::new(State {
                w: vec![vec![Complex64::default(); BINS]; P],
                x: (0..P).map(|_| vec![Complex64::default(); BINS]).collect(),
                xbuf: vec![0.0; 2 * N],
                power: vec![1e-6; BINS],
                erle: 0.0,
                best: 0.0,
                fwd,
                inv,
            }),
            refs: Mutex::new(VecDeque::new()),
        }
    }

    /// What Alo is playing, with the monotonic time (crate::audio::now()) its first sample is heard.
    pub fn add_reference(&self, samples: &[f32], rate: u32, started: f64) {
        let x: Vec<f64> = if rate as f64 == SR {
            samples.iter().map(|&v| v as f64).collect()
        } else {
            let n = (samples.len() as f64 * SR / rate as f64) as usize;
            let len = samples.len();
            (0..n)
                .map(|i| {
                    if n <= 1 || len == 0 {
                        return samples.first().copied().unwrap_or(0.0) as f64;
                    }
                    let pos = i as f64 * (len - 1) as f64 / (n - 1) as f64;
                    let j = pos.floor() as usize;
                    let f = pos - j as f64;
                    let a = samples[j] as f64;
                    let b = samples[(j + 1).min(len - 1)] as f64;
                    a + (b - a) * f
                })
                .collect()
        };
        let mut r = self.refs.lock();
        r.push_back(((started * SR).round() as i64, x));
        while r.len() > 200 {
            r.pop_front();
        }
    }

    fn reference(&self, first: i64, n: usize) -> Vec<f64> {
        let mut out = vec![0.0; n];
        for (start, x) in self.refs.lock().iter() {
            let lo = first.max(*start);
            let hi = (first + n as i64).min(start + x.len() as i64);
            for idx in lo..hi {
                out[(idx - first) as usize] += x[(idx - start) as usize];
            }
        }
        out
    }

    /// The filter has shown it removes most of Alo's voice in this room.
    pub fn working(&self) -> bool {
        self.st.lock().best > 10.0
    }

    pub fn erle(&self) -> f64 {
        self.st.lock().erle
    }

    /// Alo is playing (100 ms before to 500 ms after) around time `t`.
    pub fn playing_near(&self, t: f64) -> bool {
        let idx = (t * SR).round() as i64;
        self.refs
            .lock()
            .iter()
            .any(|(start, x)| start - 1600 <= idx && idx <= start + x.len() as i64 + 8000)
    }

    /// Clean one 480-sample mic block captured at time `t`.
    pub fn process_mic(&self, d: &[f32], t: f64) -> Vec<f32> {
        if d.len() != N || !self.playing_near(t) {
            return d.to_vec();
        }
        let x = self.reference((t * SR).round() as i64, d.len());
        let dd: Vec<f64> = d.iter().map(|&v| v as f64).collect();
        self.process(&x, &dd).into_iter().map(|v| v as f32).collect()
    }

    pub fn process(&self, x: &[f64], d: &[f64]) -> Vec<f64> {
        assert_eq!(x.len(), N, "block size");
        let mut guard = self.st.lock();
        let s = &mut *guard;
        let n2 = 2 * N;
        let scale = 1.0 / n2 as f64;
        s.xbuf.copy_within(N.., 0);
        s.xbuf[N..].copy_from_slice(x);
        let mut tmp = s.xbuf.clone();
        let mut xk = vec![Complex64::default(); BINS];
        let _ = s.fwd.process(&mut tmp, &mut xk);
        let oldest = s.x.pop_back().unwrap_or_else(|| vec![Complex64::default(); BINS]);
        drop(oldest);
        s.x.push_front(xk.clone());
        // y = irfft(sum_p W[p] X[p])[N:]
        let mut acc = vec![Complex64::default(); BINS];
        for p in 0..P {
            for k in 0..BINS {
                acc[k] += s.w[p][k] * s.x[p][k];
            }
        }
        acc[0].im = 0.0;
        acc[BINS - 1].im = 0.0;
        let mut yt = vec![0.0; n2];
        let _ = s.inv.process(&mut acc, &mut yt);
        let e: Vec<f64> = (0..N).map(|i| d[i] - yt[N + i] * scale).collect();
        let ed: f64 = d.iter().map(|v| v * v).sum();
        let ee: f64 = e.iter().map(|v| v * v).sum();
        let ex: f64 = x.iter().map(|v| v * v).sum();
        if ed > 1e-10 {
            s.erle = 0.9 * s.erle + 0.1 * 10.0 * (ed / ee.max(1e-12)).log10();
            s.best = (s.best * 0.999).max(s.erle);
        }
        let talking_over = s.erle > 6.0 && ee > 0.5 * ed && ed > 1e-8;
        if ex > 1e-9 && !talking_over {
            for k in 0..BINS {
                s.power[k] = 0.85 * s.power[k] + 0.15 * xk[k].norm_sqr();
            }
            let mut ein = vec![0.0; n2];
            ein[N..].copy_from_slice(&e);
            let mut ek = vec![Complex64::default(); BINS];
            let _ = s.fwd.process(&mut ein, &mut ek);
            for p in 0..P {
                let mut g: Vec<Complex64> = (0..BINS)
                    .map(|k| MU * s.x[p][k].conj() * ek[k] / (P as f64 * s.power[k] + 1e-8))
                    .collect();
                g[0].im = 0.0;
                g[BINS - 1].im = 0.0;
                let mut gt = vec![0.0; n2];
                let _ = s.inv.process(&mut g, &mut gt);
                for v in gt.iter_mut().take(N) {
                    *v *= scale;
                }
                for v in gt.iter_mut().skip(N) {
                    *v = 0.0; // causal, right length
                }
                let mut gk = vec![Complex64::default(); BINS];
                let _ = s.fwd.process(&mut gt, &mut gk);
                for k in 0..BINS {
                    s.w[p][k] += gk[k];
                }
            }
        }
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learns_a_delayed_echo() {
        let aec = EchoCanceller::new();
        let mut seed = 1u64;
        let mut noise = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as f64 / (1u64 << 31) as f64) - 0.5
        };
        let total = 16000 * 6;
        let x: Vec<f64> = (0..total).map(|_| noise() * 0.3).collect();
        // echo: 2400 samples (150 ms) late, 0.5 gain
        let d: Vec<f64> = (0..total).map(|i| if i >= 2400 { x[i - 2400] * 0.5 } else { 0.0 }).collect();
        let mut last_ratio = 1.0;
        for b in 0..total / N {
            let r = b * N..(b + 1) * N;
            let e = aec.process(&x[r.clone()], &d[r.clone()]);
            let ed: f64 = d[r].iter().map(|v| v * v).sum();
            let ee: f64 = e.iter().map(|v| v * v).sum();
            if ed > 0.0 {
                last_ratio = ee / ed;
            }
        }
        assert!(last_ratio < 0.1, "echo left: {last_ratio}");
        assert!(aec.working());
    }
}
