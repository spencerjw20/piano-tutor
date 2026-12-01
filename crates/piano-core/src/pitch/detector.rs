//! Streaming note detector: feed it microphone samples, get note-on/off events.

#![allow(clippy::needless_range_loop)]

use super::harmonic::{score_all, CandidateScore};
use super::spectrum::{Analyzer, Peak};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug)]
pub struct DetectorConfig {
    pub sample_rate: f32,
    /// Reference pitch for A4 in Hz.
    pub a4: f32,
    /// Input level (dBFS) below which everything is treated as silence.
    pub gate_db: f32,
}

impl Default for DetectorConfig {
    fn default() -> Self {
        DetectorConfig {
            sample_rate: 48_000.0,
            a4: 440.0,
            gate_db: -75.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoteEvent {
    /// `time` is when the attack started; `latency` how long confirming it took.
    /// `onset` identifies the attack, shared with [`Detector::onset_id`].
    On {
        midi: u8,
        time: f64,
        latency: f32,
        velocity: f32,
        cents: f32,
        onset: u64,
    },
    Off {
        midi: u8,
        time: f64,
    },
}

/// Lowest note analysed with the short window. Notes below this use the long
/// window, which resolves closely spaced bass partials.
const SPLIT_MIDI: u8 = 55;
/// The short window looks at partials up to this frequency.
const SHORT_MAX_HZ: f32 = 9_000.0;
const LONG_MAX_HZ: f32 = 4_000.0;
const SCORE_ON: f32 = 0.42;
const FLUX_MIN: f32 = 0.25;
const CLEAR_RATIO: f32 = 1.6;
const OCTAVE_RATIO: f32 = 1.25;

pub struct Detector {
    cfg: DetectorConfig,
    hop: usize,
    buf: Vec<f32>,
    pending: Vec<f32>,
    short: Analyzer,
    long: Analyzer,
    short_hist: VecDeque<Vec<f32>>,
    long_hist: VecDeque<Vec<f32>>,
    short_ref: Vec<f32>,
    long_ref: Vec<f32>,
    work: Vec<f32>,
    peaks_short: Vec<Peak>,
    peaks_long: Vec<Peak>,
    scores_short: Box<[CandidateScore; 128]>,
    scores_long: Box<[CandidateScore; 128]>,
    scores: Box<[CandidateScore; 128]>,
    used: Vec<bool>,
    energy_hist: VecDeque<f32>,
    env_peak: f32,
    noise_floor: f32,
    last_fired: Option<u8>,
    hops_since_onset: u32,
    candidate: Option<u8>,
    cand_count: u32,
    current: Option<u8>,
    armed: bool,
    onset_peak_db: f32,
    level_db: f32,
    best: Option<(u8, CandidateScore)>,
    hops: u64,
    muted: bool,
    effective_gate: f32,
    dipped: bool,
    last_flux: f32,
    last_novelty: f32,
    onset_time: f64,
    acc: Box<[f32; 128]>,
    acc_frames: u32,
    recent: Box<[f32; 128]>,
    onset_id: u64,
    fired_snapshot: Box<[f32; 128]>,
    pre_scores: Box<[f32; 128]>,
    fired_strength: Box<[f32; 128]>,
}

impl Detector {
    pub fn new(cfg: DetectorConfig) -> Self {
        let short_size = (cfg.sample_rate * 0.0427).round() as usize;
        let short_size = short_size.next_power_of_two().max(512);
        let short_size = if short_size as f32 > cfg.sample_rate * 0.06 {
            short_size / 2
        } else {
            short_size
        };
        let long_size = short_size * 4;
        let hop = short_size / 8;
        let short = Analyzer::new(short_size, cfg.sample_rate);
        let long = Analyzer::new(long_size, cfg.sample_rate);
        Detector {
            cfg,
            hop,
            buf: vec![0.0; long_size],
            pending: Vec::with_capacity(hop * 4),
            short_hist: VecDeque::new(),
            long_hist: VecDeque::new(),
            short_ref: vec![0.0; short_size / 2 + 1],
            long_ref: vec![0.0; long_size / 2 + 1],
            work: vec![0.0; long_size / 2 + 1],
            short,
            long,
            peaks_short: Vec::new(),
            peaks_long: Vec::new(),
            scores_short: Box::new([CandidateScore::default(); 128]),
            scores_long: Box::new([CandidateScore::default(); 128]),
            scores: Box::new([CandidateScore::default(); 128]),
            used: Vec::new(),
            energy_hist: VecDeque::new(),
            env_peak: -140.0,
            noise_floor: -100.0,
            last_fired: None,
            hops_since_onset: 1000,
            candidate: None,
            cand_count: 0,
            current: None,
            armed: false,
            onset_peak_db: -120.0,
            level_db: -120.0,
            best: None,
            hops: 0,
            muted: false,
            effective_gate: -60.0,
            dipped: true,
            last_flux: 0.0,
            last_novelty: 0.0,
            onset_time: 0.0,
            acc: Box::new([0.0; 128]),
            acc_frames: 0,
            recent: Box::new([0.0; 128]),
            onset_id: 0,
            fired_snapshot: Box::new([0.0; 128]),
            pre_scores: Box::new([0.0; 128]),
            fired_strength: Box::new([0.0; 128]),
        }
    }

    pub fn config(&self) -> &DetectorConfig {
        &self.cfg
    }

    pub fn set_a4(&mut self, a4: f32) {
        self.cfg.a4 = a4;
    }

    pub fn set_gate_db(&mut self, db: f32) {
        self.cfg.gate_db = db;
    }

    /// While muted (the app itself is playing notes) no events are produced.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    pub fn hop_secs(&self) -> f64 {
        self.hop as f64 / self.cfg.sample_rate as f64
    }

    /// Current time in seconds of the end of the analysed audio.
    pub fn time(&self) -> f64 {
        self.hops as f64 * self.hop_secs()
    }

    /// Gate actually in use (configured gate or adaptive noise floor, whichever is higher).
    pub fn effective_gate_db(&self) -> f32 {
        self.effective_gate
    }

    pub fn level_db(&self) -> f32 {
        self.level_db
    }

    /// The note currently held according to the tracker.
    pub fn current(&self) -> Option<u8> {
        self.current
    }

    /// Identifier of the most recent attack.
    pub fn onset_id(&self) -> u64 {
        self.onset_id
    }

    /// Time (s) of the most recent attack.
    pub fn onset_time(&self) -> f64 {
        self.onset_time
    }

    /// Frames since the most recent attack.
    pub fn hops_since_onset(&self) -> u32 {
        self.hops_since_onset
    }

    /// True while an attack has been seen but its pitch not yet decided.
    pub fn deciding(&self) -> bool {
        self.armed
    }

    /// Best candidate in the last frame, regardless of confirmation.
    pub fn best(&self) -> Option<(u8, CandidateScore)> {
        self.best
    }

    /// Candidate scores of the last frame (index by MIDI note).
    pub fn scores(&self) -> &[CandidateScore; 128] {
        &self.scores
    }

    /// Feed samples; returns any note events that resulted.
    pub fn process(&mut self, samples: &[f32], events: &mut Vec<NoteEvent>) {
        for &s in samples {
            self.pending.push(s);
            if self.pending.len() == self.hop {
                // Shift the analysis buffer and append the new hop.
                let n = self.hop;
                self.buf.copy_within(n.., 0);
                let len = self.buf.len();
                self.buf[len - n..].copy_from_slice(&self.pending);
                self.pending.clear();
                self.hops += 1;
                self.analyze_hop(events);
            }
        }
    }

    fn rms_db(x: &[f32]) -> f32 {
        let e: f32 = x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32;
        10.0 * (e + 1e-14).log10() + 3.01 // +3 dB so a full-scale sine reads 0 dBFS
    }

    fn analyze_hop(&mut self, events: &mut Vec<NoteEvent>) {
        let t = self.time();
        let len = self.buf.len();
        let short_n = self.short.size;
        self.level_db = Self::rms_db(&self.buf[len - short_n / 2..]);
        let e_db = Self::rms_db(&self.buf[len - short_n..]);

        // --- adaptive noise floor: follows the quietest recent level ---
        let hop_s = self.hop_secs() as f32;
        if self.hops < 20 {
            // Start from the level of the first moments of audio.
            self.noise_floor = if self.hops == 1 {
                self.level_db
            } else {
                self.noise_floor.min(self.level_db)
            };
        } else if self.level_db < self.noise_floor {
            self.noise_floor = self.level_db.max(-100.0);
        } else {
            self.noise_floor += 1.5 * hop_s; // rises slowly (1.5 dB/s)
        }
        let gate = self.cfg.gate_db.max(self.noise_floor + 6.0);
        self.effective_gate = gate;

        // --- onset detection: a fast energy rise after a dip ---
        self.hops_since_onset = self.hops_since_onset.saturating_add(1);
        let recent_min = self.energy_hist.iter().rev().take(10).copied().fold(f32::INFINITY, f32::min);
        let e3 = self.energy_hist.iter().rev().nth(2).copied().unwrap_or(-140.0);
        self.energy_hist.push_back(e_db);
        if self.energy_hist.len() > 32 {
            self.energy_hist.pop_front();
        }
        // After an onset, wait until the attack has peaked and the level has
        // started to fall before accepting another one.
        if e_db > self.env_peak {
            self.env_peak = e_db;
        } else if e_db < self.env_peak - 1.0 {
            self.dipped = true;
        }
        let rise = e_db - recent_min;
        let fast = e_db - e3;
        let candidate_onset = e_db > gate + 3.0 && self.hops_since_onset > 8 && self.dipped && rise > 4.5 && fast > 2.5;

        // --- spectra ---
        self.short.analyze(&self.buf);
        self.long.analyze(&self.buf);

        // Spectral flux against the spectrum two hops back: a hammer strike
        // raises energy across many bins, string beating only in a few.
        let noise_s = self.short.band_median(100.0, 8_000.0);
        let flux = match self.short_hist.iter().rev().nth(1) {
            Some(prev) => {
                let eps = noise_s * 3.0 + 1e-7;
                let bin = self.short.bin_hz();
                let lo = (200.0 / bin) as usize;
                let hi = ((8_000.0 / bin) as usize).min(prev.len() - 1);
                let mut acc = 0.0;
                for k in lo..hi {
                    acc += ((self.short.mag[k] + eps) / (prev[k] + eps)).ln().max(0.0);
                }
                acc / (hi - lo) as f32
            }
            None => 0.0,
        };
        self.last_flux = flux;
        // Novelty: the share of the current spectral energy that is new since
        // two hops ago. A new note under a ringing one is new energy at new
        // frequencies even when the overall level hardly changes.
        let novelty = match self.short_hist.iter().rev().nth(1) {
            Some(prev) => {
                let bin = self.short.bin_hz();
                let lo = (80.0 / bin) as usize;
                let hi = ((8_000.0 / bin) as usize).min(prev.len() - 1);
                let mut new_e = 0.0;
                let mut tot = 1e-12;
                for k in lo..hi {
                    let m = self.short.mag[k];
                    let d = (m - prev[k] * 1.12).max(0.0);
                    new_e += d * d;
                    tot += m * m;
                }
                new_e / tot
            }
            None => 0.0,
        };
        self.last_novelty = novelty;
        // A re-strike far down the decay of the same note needs a clearly broadband attack.
        let from_silence = recent_min < gate - 12.0;
        // A soft note under a loud ringing one barely raises the level, but its
        // new partials still show up as strong broadband flux.
        let legato_onset = e_db > gate + 3.0 && self.hops_since_onset > 8 && self.dipped && fast > 0.8 && flux > FLUX_MIN * 1.2;
        // A large rise is a strike even if noise dilutes the flux; beating
        // strings never rise that much.
        let flux_needed = if rise > 9.0 {
            FLUX_MIN * 0.35
        } else if from_silence {
            FLUX_MIN * 0.6
        } else {
            FLUX_MIN
        };
        let onset = (candidate_onset && flux > flux_needed) || legato_onset;
        if onset {
            self.env_peak = e_db;
            self.dipped = false;
        }

        if onset {
            // Scores from just before the attack: anything already sounding
            // then (a steady hum, the previous note) is not the new note.
            for (pre, sc) in self.pre_scores.iter_mut().zip(self.scores.iter()) {
                *pre = sc.score;
            }
            self.hops_since_onset = 0;
            self.armed = true;
            self.onset_id += 1;
            // The attack began roughly half an energy window before it was seen.
            self.onset_time = t - 0.5 * (self.short.size as f64 / self.cfg.sample_rate as f64);
            self.acc.iter_mut().for_each(|a| *a = 0.0);
            self.recent.iter_mut().for_each(|a| *a = 0.0);
            self.acc_frames = 0;
            self.onset_peak_db = e_db;
            // Reference spectra from before the attack.
            if let Some(s) = self.short_hist.front() {
                self.short_ref.copy_from_slice(s);
            }
            if let Some(l) = self.long_hist.front() {
                self.long_ref.copy_from_slice(l);
            }
        }
        if self.hops_since_onset <= 2 {
            self.onset_peak_db = self.onset_peak_db.max(e_db);
        }

        // Keep the last few spectra for onset references.
        push_hist(&mut self.short_hist, &self.short.mag, 3);
        push_hist(&mut self.long_hist, &self.long.mag, 3);

        // --- peak picking (on the attack-only spectrum right after an onset) ---
        let short_new = self.hops_since_onset < 24;
        let long_new = self.hops_since_onset < 64;
        let gate_amp = 10f32.powf(self.cfg.gate_db / 20.0);

        let thr_s = (noise_s * 5.0).max(gate_amp * 0.02);
        if short_new {
            diff_into(&self.short.mag, &self.short_ref, &mut self.work);
            let w = &self.work[..self.short.mag.len()];
            self.short.peaks_of(w, 60.0, SHORT_MAX_HZ, thr_s, &mut self.peaks_short);
        } else {
            let mag = std::mem::take(&mut self.short.mag);
            self.short.peaks_of(&mag, 60.0, SHORT_MAX_HZ, thr_s, &mut self.peaks_short);
            self.short.mag = mag;
        }
        prune_weak(&mut self.peaks_short, 0.01);

        let noise_l = self.long.band_median(25.0, 4_000.0);
        let thr_l = (noise_l * 5.0).max(gate_amp * 0.02);
        if long_new {
            diff_into(&self.long.mag, &self.long_ref, &mut self.work);
            let w = &self.work[..self.long.mag.len()];
            self.long.peaks_of(w, 24.0, LONG_MAX_HZ, thr_l, &mut self.peaks_long);
        } else {
            let mag = std::mem::take(&mut self.long.mag);
            self.long.peaks_of(&mag, 24.0, LONG_MAX_HZ, thr_l, &mut self.peaks_long);
            self.long.mag = mag;
        }
        prune_weak(&mut self.peaks_long, 0.01);

        score_all(self.cfg.a4, &self.peaks_short, SHORT_MAX_HZ, &mut self.scores_short, &mut self.used);
        score_all(self.cfg.a4, &self.peaks_long, LONG_MAX_HZ, &mut self.scores_long, &mut self.used);
        for m in 0..128usize {
            self.scores[m] = if (m as u8) < SPLIT_MIDI {
                self.scores_long[m]
            } else {
                self.scores_short[m]
            };
        }

        // Weight each candidate by how loud its partials are relative to the
        // loudest candidate: a faint steady tone (fan, hum) cannot outvote the
        // note that was just played.
        let max_strength = self.scores.iter().map(|c| c.strength).fold(0.0f32, f32::max);
        if max_strength > 0.0 {
            for c in self.scores.iter_mut() {
                // Only candidates far (>20 dB) below the loudest are penalised.
                let rel = (c.strength / max_strength / 0.1).min(1.0);
                c.score *= rel.powf(0.5);
            }
        }
        let mut best: Option<(u8, CandidateScore)> = None;
        for m in crate::note::LOWEST..=crate::note::HIGHEST {
            let s = self.scores[m as usize];
            if best.is_none_or(|(_, b)| s.score > b.score) {
                best = Some((m, s));
            }
        }
        // Octave sanity: prefer the upper octave if the lower one only wins by
        // explaining the same partials.
        if let Some((m, s)) = best {
            if m + 12 <= crate::note::HIGHEST {
                let up = self.scores[(m + 12) as usize];
                if up.score > s.score * 0.92 && s.fill < 0.5 {
                    best = Some((m + 12, up));
                }
            }
        }
        self.best = best.filter(|(_, s)| s.score > 0.05);
        if std::env::var_os("PIANO_TRACE").is_some() {
            let (bm, bs) = self.best.unwrap_or((0, CandidateScore::default()));
            eprintln!(
                "t={:.3} lvl={:6.1} e={:6.1} fl={:.2} nv={:.2} on={} since={:3} best={:3} sc={:.2} ex={:.2} fi={:.2} np={}/{}",
                t,
                self.level_db,
                e_db,
                self.last_flux,
                self.last_novelty,
                onset as u8,
                self.hops_since_onset,
                bm,
                bs.score,
                bs.explained,
                bs.fill,
                self.peaks_short.len(),
                self.peaks_long.len()
            );
            if let Some(n) = std::env::var("PIANO_TRACE_NOTE").ok().and_then(|v| v.parse::<usize>().ok()) {
                let c = self.scores[n];
                eprintln!(
                    "      note {n}: sc={:.2} ex={:.2} fi={:.2} cents={:.0} peaks={:?}",
                    c.score,
                    c.explained,
                    c.fill,
                    c.cents,
                    self.peaks_short
                        .iter()
                        .map(|p| (p.freq as i32, (20.0 * p.amp.log10()) as i32))
                        .collect::<Vec<_>>()
                );
            }
        }

        // --- tracking ---
        if self.level_db < gate {
            if let Some(cur) = self.current.take() {
                events.push(NoteEvent::Off { midi: cur, time: t });
            }
            self.candidate = None;
            self.cand_count = 0;
            self.armed = false;
            return;
        }

        if self.muted {
            self.armed = false;
            self.cand_count = 0;
            return;
        }

        // After an attack: vote over the following frames and decide once one
        // note clearly leads. The event is stamped with the attack time.
        if self.armed {
            if self.hops_since_onset >= 2 {
                for m in crate::note::LOWEST..=crate::note::HIGHEST {
                    let mut sc = self.scores[m as usize].score;
                    // A re-struck note keeps its votes; anything else that was
                    // already sounding before the attack only counts its increase.
                    if self.last_fired != Some(m) {
                        sc = (sc - 0.85 * self.pre_scores[m as usize]).max(0.0);
                    }
                    if sc > 0.1 {
                        self.acc[m as usize] += sc;
                    }
                    let r = &mut self.recent[m as usize];
                    *r = 0.5 * *r + 0.5 * sc;
                }
                self.acc_frames += 1;
            }
            let mut bm = 0u8;
            let mut bv = 0.0f32;
            for m in crate::note::LOWEST..=crate::note::HIGHEST {
                if self.acc[m as usize] > bv {
                    bv = self.acc[m as usize];
                    bm = m;
                }
            }
            let second = (crate::note::LOWEST..=crate::note::HIGHEST)
                .filter(|&m| m != bm && !matches!((m as i32 - bm as i32).abs(), 12 | 19 | 24))
                .map(|m| self.acc[m as usize])
                .fold(0.0f32, f32::max);
            let second_rel = (crate::note::LOWEST..=crate::note::HIGHEST)
                .filter(|&m| matches!((m as i32 - bm as i32).abs(), 12 | 19 | 24))
                .map(|m| self.acc[m as usize])
                .fold(0.0f32, f32::max);
            let since = self.hops_since_onset;
            // Notes within an octave of the long-window range must wait for the
            // long window, so a bass note missing its fundamental can win.
            let min_wait = if bm < SPLIT_MIDI + 12 { 12 } else { 5 };
            let avg = bv / self.acc_frames.max(1) as f32;
            let clear = bv >= second * CLEAR_RATIO && bv >= second_rel * OCTAVE_RATIO && avg >= SCORE_ON;
            let timeout = since >= 40 && avg >= 0.3;
            if bv > 0.0 && since >= min_wait && (clear || timeout) {
                // Between octave relatives, trust the latest frames: early
                // frames favour the upper octave before the long window fills.
                let mut bm = bm;
                while bm >= crate::note::LOWEST + 12
                    && self.recent[(bm - 12) as usize] >= 0.95 * self.recent[bm as usize]
                    && self.recent[(bm - 12) as usize] > 0.3
                {
                    bm -= 12;
                }
                let cents = self.scores[bm as usize].cents;
                self.fire(bm, cents, events);
            } else if since >= 60 {
                self.armed = false;
            }
            return;
        }

        // Without a detected attack, only a clear takeover counts: a new note
        // (not an octave/twelfth of the ringing one, which is what sympathetic
        // resonance looks like) dominates for a while, the previous note has
        // faded from the analysis, and the level is not deep in a decay.
        // Steady tones (fans, hum) never satisfy this because nothing was
        // fired before them at that level.
        let Some((m, s)) = self.best else {
            self.cand_count = 0;
            return;
        };
        if s.score < 0.7 || self.last_fired == Some(m) {
            self.cand_count = 0;
            return;
        }
        if self.candidate == Some(m) {
            self.cand_count += 1;
        } else {
            self.candidate = Some(m);
            self.cand_count = 1;
        }
        let Some(prev) = self.last_fired else { return };
        let related = matches!((m as i32 - prev as i32).abs(), 12 | 19 | 24 | 28 | 31 | 36);
        let prev_gone = self.scores[prev as usize].score < 0.35;
        let was_absent = self.fired_snapshot[m as usize] < 0.3;
        // A note taking over grows louder; a steady tone (fan, hum) does not.
        let grew = s.strength > 1.8 * self.fired_strength[m as usize] + 1e-6;
        let near_peak = self.level_db > self.env_peak - 15.0;
        let needed = if m < SPLIT_MIDI { 16 } else { 8 };
        if !related && prev_gone && was_absent && grew && near_peak && self.cand_count >= needed {
            self.onset_time = t - (self.cand_count as f64 + 4.0) * self.hop_secs();
            self.onset_id += 1;
            self.fire(m, s.cents, events);
        }
    }

    fn fire(&mut self, m: u8, cents: f32, events: &mut Vec<NoteEvent>) {
        let t = self.time();
        if let Some(cur) = self.current {
            events.push(NoteEvent::Off { midi: cur, time: t });
        }
        let velocity = ((self.onset_peak_db.max(self.level_db) + 60.0) / 60.0).clamp(0.05, 1.0);
        events.push(NoteEvent::On {
            midi: m,
            time: self.onset_time,
            latency: (t - self.onset_time) as f32,
            velocity,
            cents,
            onset: self.onset_id,
        });
        self.current = Some(m);
        self.last_fired = Some(m);
        for (i, sc) in self.scores.iter().enumerate() {
            self.fired_snapshot[i] = sc.score;
            self.fired_strength[i] = sc.strength;
        }
        self.armed = false;
        self.cand_count = 0;
    }
}

fn push_hist(hist: &mut VecDeque<Vec<f32>>, mag: &[f32], keep: usize) {
    let mut v = if hist.len() >= keep {
        hist.pop_front().unwrap()
    } else {
        Vec::new()
    };
    v.clear();
    v.extend_from_slice(mag);
    hist.push_back(v);
}

fn diff_into(mag: &[f32], reference: &[f32], out: &mut Vec<f32>) {
    out.resize(mag.len().max(out.len()), 0.0);
    for i in 0..mag.len() {
        out[i] = (mag[i] - reference[i]).max(0.0);
    }
}

/// Drop peaks far below the strongest one (they are mostly noise or room).
fn prune_weak(peaks: &mut Vec<Peak>, rel: f32) {
    let max = peaks.iter().map(|p| p.amp).fold(0.0, f32::max);
    peaks.retain(|p| p.amp >= max * rel);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::synth::{render_note, ToneParams};

    fn detect(sig: &[f32]) -> Vec<NoteEvent> {
        let mut d = Detector::new(DetectorConfig::default());
        let mut ev = Vec::new();
        d.process(sig, &mut ev);
        d.process(&vec![0.0; 48_000], &mut ev);
        ev
    }

    fn ons(ev: &[NoteEvent]) -> Vec<u8> {
        ev.iter()
            .filter_map(|e| match e {
                NoteEvent::On { midi, .. } => Some(*midi),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn single_notes_across_range() {
        let mut wrong = Vec::new();
        for m in (24..=105u8).step_by(1) {
            let mut sig = vec![0.0; 4800];
            render_note(&mut sig, 4800, m, 0.8, 48_000.0, &ToneParams::default());
            let got = ons(&detect(&sig));
            if got != vec![m] {
                wrong.push((m, got));
            }
        }
        assert!(wrong.is_empty(), "wrong: {wrong:?}");
    }

    #[test]
    fn repeated_and_legato_notes() {
        let sr = 48_000.0;
        let seq = [64u8, 64, 64, 65, 67, 67, 65, 64, 62, 60, 60, 62, 64, 64, 62, 62];
        let mut sig = vec![0.0; 4800];
        let step = 0.32;
        for (i, &m) in seq.iter().enumerate() {
            let off = 4800 + (i as f32 * step * sr) as usize;
            // Repeating a key requires lifting it first.
            let lift = if seq.get(i + 1) == Some(&m) { 0.06 } else { -0.05 };
            render_note(&mut sig, off, m, step - lift, sr, &ToneParams::default());
        }
        let got = ons(&detect(&sig));
        assert_eq!(got, seq.to_vec());
    }
}
