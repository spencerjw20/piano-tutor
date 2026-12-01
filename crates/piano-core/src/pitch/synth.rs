//! Piano-like test tones: stiff-string partials with register-dependent
//! brightness, fast attack and two-stage decay. Used by tests and the bench.

use super::harmonic::inharmonicity;
use crate::note::midi_to_freq;

pub struct ToneParams {
    pub velocity: f32,
    /// Detune in cents applied to the whole note.
    pub detune_cents: f32,
    /// Make the fundamental weak, like small upright bass strings.
    pub weak_fundamental: bool,
}

impl Default for ToneParams {
    fn default() -> Self {
        ToneParams {
            velocity: 0.7,
            detune_cents: 0.0,
            weak_fundamental: false,
        }
    }
}

/// Render `secs` of note `midi` at `sr` and add it into `out` starting at `offset`.
pub fn render_note(out: &mut Vec<f32>, offset: usize, midi: u8, secs: f32, sr: f32, p: &ToneParams) {
    let n = (secs * sr) as usize;
    if out.len() < offset + n {
        out.resize(offset + n, 0.0);
    }
    let f0 = midi_to_freq(midi as f32) * 2f32.powf(p.detune_cents / 1200.0);
    let b = inharmonicity(midi);
    let amp = 0.25 * p.velocity;
    // Higher notes decay faster.
    let decay = 0.6 + (midi as f32 - 21.0) / 87.0 * 6.0;
    let mut seed = midi as u32 * 7919 + 13;
    for h in 1..=40u32 {
        let hf = h as f32;
        let f = hf * f0 * (1.0 + b * hf * hf).sqrt();
        if f > sr * 0.45 {
            break;
        }
        let bright = 1.0 / hf.powf(1.1 - 0.3 * p.velocity);
        let mut a = amp * bright;
        if h == 1 && p.weak_fundamental {
            a *= 0.15;
        }
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        let phase = (seed >> 8) as f32 / (1u32 << 24) as f32 * std::f32::consts::TAU;
        let dk = decay * (1.0 + 0.15 * hf);
        let w = std::f32::consts::TAU * f / sr;
        for i in 0..n {
            let t = i as f32 / sr;
            // Damper: a 40 ms fade at the end of the note.
            let release = ((n - i) as f32 / (0.04 * sr)).min(1.0);
            let env = release * (1.0 - (-t * 400.0).exp()) * (0.6 * (-t * dk).exp() + 0.4 * (-t * dk * 0.25).exp());
            out[offset + i] += a * env * (w * i as f32 + phase).sin();
        }
    }
    // Hammer thump: short noise burst.
    for i in 0..((0.01 * sr) as usize).min(n) {
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        let r = (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
        out[offset + i] += r * amp * 0.05 * (1.0 - i as f32 / (0.01 * sr));
    }
}
