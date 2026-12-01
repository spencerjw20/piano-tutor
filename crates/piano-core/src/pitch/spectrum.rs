//! Windowed FFT magnitude spectra and spectral peak picking.

use realfft::{num_complex::Complex32, RealFftPlanner, RealToComplex};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub struct Peak {
    /// Interpolated frequency in Hz.
    pub freq: f32,
    /// Linear amplitude (a full-scale sine reads about 1.0).
    pub amp: f32,
}

/// A reusable analyser for one window size.
pub struct Analyzer {
    pub size: usize,
    sample_rate: f32,
    window: Vec<f32>,
    fft: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    output: Vec<Complex32>,
    scratch: Vec<Complex32>,
    /// Magnitude spectrum of the last analysis, amplitude-normalised.
    pub mag: Vec<f32>,
    sorted: Vec<f32>,
}

impl Analyzer {
    pub fn new(size: usize, sample_rate: f32) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(size);
        let window: Vec<f32> = (0..size)
            .map(|i| {
                let x = i as f32 / size as f32;
                0.5 - 0.5 * (2.0 * std::f32::consts::PI * x).cos()
            })
            .collect();
        let output = fft.make_output_vec();
        let scratch = fft.make_scratch_vec();
        Analyzer {
            size,
            sample_rate,
            window,
            fft,
            input: vec![0.0; size],
            output,
            scratch,
            mag: vec![0.0; size / 2 + 1],
            sorted: Vec::with_capacity(size / 2 + 1),
        }
    }

    pub fn bin_hz(&self) -> f32 {
        self.sample_rate / self.size as f32
    }

    /// Analyse the last `size` samples of `signal` (which must be at least that long).
    pub fn analyze(&mut self, signal: &[f32]) {
        let start = signal.len() - self.size;
        let win_sum: f32 = self.size as f32 * 0.5;
        for i in 0..self.size {
            self.input[i] = signal[start + i] * self.window[i];
        }
        self.fft
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .expect("fft");
        let norm = 2.0 / win_sum;
        for (m, c) in self.mag.iter_mut().zip(self.output.iter()) {
            *m = c.norm() * norm;
        }
    }

    /// Median magnitude in a frequency band: a robust estimate of the noise floor.
    pub fn band_median(&mut self, lo_hz: f32, hi_hz: f32) -> f32 {
        let lo = (lo_hz / self.bin_hz()) as usize;
        let hi = ((hi_hz / self.bin_hz()) as usize).min(self.mag.len() - 1);
        self.sorted.clear();
        self.sorted.extend_from_slice(&self.mag[lo..hi]);
        if self.sorted.is_empty() {
            return 0.0;
        }
        let mid = self.sorted.len() / 2;
        let (_, m, _) = self.sorted.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
        *m
    }

    /// Pick spectral peaks from `spec` (same length as `self.mag`).
    /// A peak must be a local maximum over +-2 bins and exceed `threshold`.
    /// Frequency is refined by quadratic interpolation on log magnitude.
    pub fn peaks_of(&self, spec: &[f32], lo_hz: f32, hi_hz: f32, threshold: f32, out: &mut Vec<Peak>) {
        out.clear();
        let bin = self.bin_hz();
        let lo = ((lo_hz / bin) as usize).max(2);
        let hi = ((hi_hz / bin) as usize).min(spec.len() - 3);
        for k in lo..hi {
            let v = spec[k];
            if v <= threshold {
                continue;
            }
            if v < spec[k - 1] || v < spec[k + 1] || v < spec[k - 2] || v < spec[k + 2] {
                continue;
            }
            if v == spec[k - 1] {
                continue; // plateau: keep only one
            }
            let a = (spec[k - 1] + 1e-12).ln();
            let b = (v + 1e-12).ln();
            let c = (spec[k + 1] + 1e-12).ln();
            let denom = a - 2.0 * b + c;
            let (delta, peak_ln) = if denom.abs() > 1e-12 {
                let d = 0.5 * (a - c) / denom;
                let d = d.clamp(-0.5, 0.5);
                (d, b - 0.25 * (a - c) * d)
            } else {
                (0.0, b)
            };
            out.push(Peak {
                freq: (k as f32 + delta) * bin,
                amp: peak_ln.exp(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_peak_is_accurate() {
        let sr = 48_000.0;
        let mut a = Analyzer::new(4096, sr);
        let f = 440.0;
        let sig: Vec<f32> = (0..4096)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * f * i as f32 / sr).sin())
            .collect();
        a.analyze(&sig);
        let mut peaks = Vec::new();
        a.peaks_of(&a.mag.clone(), 20.0, 20_000.0, 0.01, &mut peaks);
        assert_eq!(peaks.len(), 1);
        let p = peaks[0];
        let cents = 1200.0 * (p.freq / f).log2();
        assert!(cents.abs() < 3.0, "{cents} cents");
        assert!((p.amp - 0.5).abs() < 0.03, "amp {}", p.amp);
    }
}
