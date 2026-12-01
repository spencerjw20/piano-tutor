//! Harmonic template matching for piano tones.
//!
//! Each candidate note is scored on two numbers:
//! * explained energy: how much of the nearby spectral peak energy falls on the
//!   candidate's (inharmonic, stretched) partials, and
//! * fill: how many of its first partials are actually present.
//!
//! True pitch scores high on both. A sub-octave scores ~1 on explained energy
//! but only ~0.5 on fill (its odd partials are missing). An octave-up or
//! fifth-up error has full fill but leaves the true fundamental and other
//! partials unexplained. Multiplying the two makes octave errors rare.

#![allow(clippy::needless_range_loop)]

use super::spectrum::Peak;
use crate::note::{HIGHEST, LOWEST};

/// Approximate inharmonicity coefficient B of a piano string for MIDI note `m`.
/// Partial n of a stiff string sits at n·f0·sqrt(1 + B n²).
pub fn inharmonicity(m: u8) -> f32 {
    let m = m as f32;
    if m >= 45.0 {
        1.2e-4 * 2f32.powf((m - 45.0) / 10.0)
    } else {
        1.2e-4 * 2f32.powf((45.0 - m) / 14.0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CandidateScore {
    /// Combined score in [0, 1].
    pub score: f32,
    /// Fraction of local peak energy explained.
    pub explained: f32,
    /// Fraction of the first partials present.
    pub fill: f32,
    /// Sum of matched (compressed) peak strength: a loudness-like measure.
    pub strength: f32,
    /// Detuning of the estimated fundamental relative to the nominal pitch.
    pub cents: f32,
}

pub const MAX_HARMONICS: usize = 16;
const FILL_HARMONICS: usize = 8;

/// Score a single candidate note against a set of frequency-sorted peaks.
pub fn score_candidate(m: u8, a4: f32, peaks: &[Peak], max_hz: f32, used: &mut Vec<bool>) -> CandidateScore {
    let f0 = a4 * 2f32.powf((m as f32 - 69.0) / 12.0);
    let b = inharmonicity(m);
    let h_max = ((max_hz / f0) as usize).clamp(1, MAX_HARMONICS);
    let stretch_top = (1.0 + b * (h_max * h_max) as f32).sqrt();
    let range_lo = f0 * 0.45;
    let range_hi = f0 * (h_max as f32 + 0.5) * stretch_top;

    // Peaks in range.
    let start = peaks.partition_point(|p| p.freq < range_lo);
    let end = peaks.partition_point(|p| p.freq <= range_hi);
    let local = &peaks[start..end];
    if local.is_empty() {
        return CandidateScore::default();
    }
    used.clear();
    used.resize(local.len(), false);

    let weight = |p: &Peak| p.amp.powf(1.0);
    let denom: f32 = local.iter().map(weight).sum();

    let mut matched = 0.0f32;
    let mut fill_hits = 0.0f32;
    let fill_n = h_max.min(FILL_HARMONICS);
    let fill_total: f32 = (1..=fill_n).map(|h| 1.0 / h as f32).sum();
    let mut f0_est_num = 0.0f32;
    let mut f0_est_den = 0.0f32;
    // Amplitude of the first six partials, for the odd/even check.
    let mut part = [0.0f32; 7];

    for h in 1..=h_max {
        let hf = h as f32;
        let stretch = (1.0 + b * hf * hf).sqrt();
        let expected = hf * f0 * stretch;
        let tol_cents = 30.0 + 2.5 * hf;
        let ratio = 2f32.powf(tol_cents / 1200.0);
        let lo = expected / ratio;
        let hi = expected * ratio;
        let i0 = local.partition_point(|p| p.freq < lo);
        let mut best: Option<usize> = None;
        let mut i = i0;
        while i < local.len() && local[i].freq <= hi {
            if !used[i] && best.is_none_or(|bi| local[i].amp > local[bi].amp) {
                best = Some(i);
            }
            i += 1;
        }
        if let Some(bi) = best {
            used[bi] = true;
            if h <= 6 {
                part[h] = local[bi].amp;
            }
            let w = weight(&local[bi]);
            matched += w;
            if h <= fill_n {
                fill_hits += 1.0 / hf;
            }
            // Estimate f0 from this partial, weighted by strength (low partials are more reliable).
            let est = local[bi].freq / (hf * stretch);
            let ww = w / hf;
            f0_est_num += est * ww;
            f0_est_den += ww;
        }
    }

    let explained = if denom > 0.0 { matched / denom } else { 0.0 };
    let fill = fill_hits / fill_total;
    let cents = if f0_est_den > 0.0 {
        1200.0 * (f0_est_num / f0_est_den / f0).log2()
    } else {
        0.0
    };
    // Off-centre estimates belong to the neighbouring semitone.
    let detune_penalty = (1.0 - (cents.abs() / 60.0).powi(2)).max(0.0);
    // A real note has strong odd partials (1, 3, 5). A sub-octave "ghost"
    // made of another note's partials has only even ones.
    let odd = part[1] + part[3] + part[5];
    let even = part[2] + part[4] + part[6];
    let odd_penalty = if h_max >= 4 && even > 0.0 && odd < 0.1 * even { 0.55 } else { 1.0 };
    let score = explained * fill.powf(0.7) * detune_penalty * odd_penalty;
    CandidateScore {
        score,
        explained,
        fill,
        strength: matched,
        cents,
    }
}

/// Score every piano key. `scores[m]` is filled for m in LOWEST..=HIGHEST.
pub fn score_all(a4: f32, peaks: &[Peak], max_hz: f32, scores: &mut [CandidateScore; 128], used: &mut Vec<bool>) {
    for s in scores.iter_mut() {
        *s = CandidateScore::default();
    }
    if peaks.is_empty() {
        return;
    }
    for m in LOWEST..=HIGHEST {
        scores[m as usize] = score_candidate(m, a4, peaks, max_hz, used);
    }
}
