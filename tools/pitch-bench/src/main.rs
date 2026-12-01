//! Pitch detection accuracy bench.
//!
//! Runs every recording in `samples-cache/bench/<set>/` (made by fetch-samples)
//! through the real streaming detector under several acoustic conditions, then
//! plays every built-in song's melody built from real recordings.
//!
//! Usage: cargo run --release -p pitch-bench [-- --verbose] [--set NAME] [--cond NAME]

use anyhow::Result;
use piano_core::game::judge::{Judgement, NoteJudge};
use piano_core::library::builtin_songs;
use piano_core::note::note_name;
use piano_core::pitch::verify::accept_as_expected;
use piano_core::pitch::{Detector, DetectorConfig, NoteEvent};
use std::collections::BTreeMap;
use std::path::PathBuf;

const SR: f32 = 48_000.0;

struct Rec {
    midi: u8,
    tag: String,
    data: Vec<f32>,
}

fn load_set(dir: &PathBuf) -> Result<Vec<Rec>> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        let stem = p.file_stem().unwrap().to_string_lossy().to_string();
        let Some((m, tag)) = stem.split_once('_') else { continue };
        let midi: u8 = m.parse()?;
        let mut r = hound::WavReader::open(&p)?;
        let data: Vec<f32> = r.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
        v.push(Rec {
            midi,
            tag: tag.to_string(),
            data,
        });
    }
    v.sort_by(|a, b| a.midi.cmp(&b.midi).then(a.tag.cmp(&b.tag)));
    // Gain staging as a user would set it: the loudest recording of the set
    // peaks at -6 dBFS; relative dynamics are preserved.
    let peak = v.iter().flat_map(|r| r.data.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
    let g = 0.5 / peak.max(1e-6);
    for r in &mut v {
        for x in &mut r.data {
            *x *= g;
        }
    }
    Ok(v)
}

// ---------- acoustic conditions ----------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Cond {
    Clean,
    Noise,
    CheapMic,
    Reverb,
    Quiet,
}

const CONDS: [Cond; 5] = [Cond::Clean, Cond::Noise, Cond::CheapMic, Cond::Reverb, Cond::Quiet];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
    }
}

fn biquad(x: &mut [f32], b0: f32, b1: f32, b2: f32, a1: f32, a2: f32) {
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    for s in x.iter_mut() {
        let y = b0 * *s + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        x2 = x1;
        x1 = *s;
        y2 = y1;
        y1 = y;
        *s = y;
    }
}

fn highpass(x: &mut [f32], f: f32) {
    let w = std::f32::consts::TAU * f / SR;
    let (c, s) = (w.cos(), w.sin());
    let alpha = s / (2.0 * 0.707);
    let a0 = 1.0 + alpha;
    biquad(
        x,
        (1.0 + c) / 2.0 / a0,
        -(1.0 + c) / a0,
        (1.0 + c) / 2.0 / a0,
        -2.0 * c / a0,
        (1.0 - alpha) / a0,
    );
}

fn lowpass(x: &mut [f32], f: f32) {
    let w = std::f32::consts::TAU * f / SR;
    let (c, s) = (w.cos(), w.sin());
    let alpha = s / (2.0 * 0.707);
    let a0 = 1.0 + alpha;
    biquad(
        x,
        (1.0 - c) / 2.0 / a0,
        (1.0 - c) / a0,
        (1.0 - c) / 2.0 / a0,
        -2.0 * c / a0,
        (1.0 - alpha) / a0,
    );
}

fn apply(cond: Cond, x: &mut Vec<f32>, seed: u64) {
    let mut rng = Rng(seed.wrapping_mul(2654435761).max(1));
    match cond {
        Cond::Clean => {}
        Cond::Noise => {
            // Room noise (brown-ish), about -58 dBFS overall, with 50 Hz hum and a fan whine.
            let mut b = 0.0f32;
            for (i, s) in x.iter_mut().enumerate() {
                b = 0.98 * b + 0.02 * rng.next();
                let t = i as f32 / SR;
                *s += 0.012 * b
                    + 0.001 * rng.next()
                    + 0.001 * (std::f32::consts::TAU * 50.0 * t).sin()
                    + 0.0003 * (std::f32::consts::TAU * 3150.0 * t).sin();
            }
        }
        Cond::CheapMic => {
            // Laptop mic: no bass, rolled-off treble, a little noise and clipping.
            highpass(x, 180.0);
            highpass(x, 180.0);
            lowpass(x, 6500.0);
            for s in x.iter_mut() {
                *s = (*s * 2.5).tanh() * 0.5 + 0.002 * rng.next();
            }
        }
        Cond::Reverb => {
            // Exponentially decaying noise impulse response (RT60 ~ 0.9 s).
            let len = (0.9 * SR) as usize;
            let mut ir: Vec<(usize, f32)> = Vec::new();
            let mut i = 200usize;
            while i < len {
                let a = 0.35 * (-6.9 * i as f32 / len as f32).exp() * rng.next();
                ir.push((i, a));
                i += 37 + (rng.next().abs() * 120.0) as usize;
            }
            let dry = x.clone();
            x.resize(dry.len() + len, 0.0);
            for (d, a) in ir {
                for (j, v) in dry.iter().enumerate() {
                    x[j + d] += v * a;
                }
            }
        }
        Cond::Quiet => {
            for s in x.iter_mut() {
                *s *= 0.2; // -14 dB: a soft player far from the mic
            }
        }
    }
}

// ---------- single notes ----------

#[derive(Default, Clone)]
struct Stats {
    total: u32,
    correct: u32,
    octave: u32,
    wrong: u32,
    missed: u32,
    extra: u32,
    verify_ok: u32,
    verify_total: u32,
    lat: Vec<f32>,
}

impl Stats {
    fn add(&mut self, o: &Stats) {
        self.total += o.total;
        self.correct += o.correct;
        self.octave += o.octave;
        self.wrong += o.wrong;
        self.missed += o.missed;
        self.extra += o.extra;
        self.verify_ok += o.verify_ok;
        self.verify_total += o.verify_total;
        self.lat.extend_from_slice(&o.lat);
    }
    fn pct(&self) -> f32 {
        100.0 * self.correct as f32 / self.total.max(1) as f32
    }
    fn median_lat(&self) -> f32 {
        let mut l = self.lat.clone();
        if l.is_empty() {
            return 0.0;
        }
        l.sort_by(|a, b| a.total_cmp(b));
        l[l.len() / 2]
    }
}

fn onset_index(x: &[f32]) -> usize {
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    x.iter().position(|v| v.abs() > peak * 0.05).unwrap_or(0)
}

/// Returns (stats, description of failure if any)
fn run_note(rec: &Rec, cond: Cond, seed: u64) -> (Stats, Option<String>) {
    let lead = (0.25 * SR) as usize;
    let n = rec.data.len().min((2.2 * SR) as usize);
    let mut x = vec![0.0f32; lead];
    x.extend_from_slice(&rec.data[..n]);
    // Key release: dampers fade the note out over ~60 ms instead of a hard cut.
    let fade = (0.06 * SR) as usize;
    let len = x.len();
    for i in 0..fade.min(n) {
        x[len - 1 - i] *= i as f32 / fade as f32;
    }
    x.extend(std::iter::repeat_n(0.0, (0.6 * SR) as usize));
    apply(cond, &mut x, seed);
    let onset = (lead + onset_index(&rec.data[..n])) as f64 / SR as f64;

    let mut d = Detector::new(DetectorConfig::default());
    let mut ev = Vec::new();
    let mut st = Stats {
        total: 1,
        ..Default::default()
    };
    let mut verified = false;
    for chunk in x.chunks(256) {
        let before = ev.len();
        d.process(chunk, &mut ev);
        for e in &ev[before..] {
            if let NoteEvent::On { midi, .. } = e {
                if !verified {
                    verified = true;
                    // Score-informed check on the frame of the first detection.
                    let sc = d.scores();
                    let mut ok = accept_as_expected(sc, *midi, rec.midi);
                    for wrong in [rec.midi.saturating_sub(1), rec.midi + 1] {
                        if accept_as_expected(sc, *midi, wrong) {
                            ok = false;
                        }
                    }
                    st.verify_total += 1;
                    st.verify_ok += ok as u32;
                }
            }
        }
    }
    let ons: Vec<(u8, f64, f32)> = ev
        .iter()
        .filter_map(|e| match e {
            NoteEvent::On { midi, time, latency, .. } => Some((*midi, *time, *latency)),
            _ => None,
        })
        .collect();
    let first = ons.iter().find(|(_, t, _)| *t >= onset - 0.08);
    let fail;
    match first {
        None => {
            st.missed = 1;
            fail = Some("missed".to_string());
        }
        Some(&(m, _t, lat)) => {
            let diff = (m as i32 - rec.midi as i32).abs();
            if m == rec.midi {
                st.correct = 1;
                st.lat.push(lat * 1000.0);
                fail = None;
            } else if diff % 12 == 0 {
                st.octave = 1;
                fail = Some(format!("octave: got {}", note_name(m)));
            } else {
                st.wrong = 1;
                fail = Some(format!("wrong: got {}", note_name(m)));
            }
        }
    }
    let extras = ons.len().saturating_sub(1) as u32;
    st.extra = extras;
    let fail = if extras > 0 && fail.is_none() {
        Some(format!(
            "extra: {:?}",
            ons.iter()
                .map(|(m, t, _)| format!("{}@{:.2}", note_name(*m), t - onset))
                .collect::<Vec<_>>()
        ))
    } else {
        fail
    };
    (st, fail)
}

// ---------- melodies ----------

fn edit_distance(a: &[u8], b: &[u8]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let c = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + c);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Linear-interpolation resample to shift pitch by `semis`.
fn shift(x: &[f32], semis: i32) -> Vec<f32> {
    if semis == 0 {
        return x.to_vec();
    }
    let r = 2f32.powf(semis as f32 / 12.0);
    let n = (x.len() as f32 / r) as usize;
    (0..n)
        .map(|i| {
            let p = i as f32 * r;
            let j = p as usize;
            let f = p - j as f32;
            x[j] * (1.0 - f) + x.get(j + 1).copied().unwrap_or(0.0) * f
        })
        .collect()
}

fn loudness_rank(tag: &str) -> u32 {
    match tag {
        "pp" => 1,
        "mf" => 2,
        "ff" => 3,
        "vL" => 1,
        "vH" => 2,
        t => t.trim_start_matches('v').parse().unwrap_or(0),
    }
}

fn melody_test(set: &[Rec], cond: Cond, verbose: bool, hits: &mut usize, wrongs: &mut usize) -> (usize, usize) {
    let mut errs = 0;
    let mut total = 0;
    let only_song = std::env::args()
        .collect::<Vec<_>>()
        .windows(2)
        .find(|w| w[0] == "--song")
        .map(|w| w[1].clone());
    for (si, song) in builtin_songs().iter().enumerate() {
        if only_song.as_ref().is_some_and(|s| s != &song.id) {
            continue;
        }
        let spb = song.secs_per_beat();
        let len = song.length_secs() as f32 + 3.0;
        let mut x = vec![0.0f32; (len * SR) as usize + (0.3 * SR) as usize];
        for (i, n) in song.notes.iter().enumerate() {
            // Nearest recorded key, played at a steady mezzo-forte with a little
            // natural variation (one dynamic layer up or down).
            let dist = |r: &Rec| (r.midi as i32 - n.midi as i32).abs();
            let nearest = set.iter().map(dist).min().unwrap_or(0);
            let mut layers: Vec<&Rec> = set.iter().filter(|r| dist(r) == nearest).collect();
            layers.sort_by_key(|r| loudness_rank(&r.tag));
            let base = ((layers.len() as f32 - 1.0) * 0.7).round() as i32;
            let var = if layers.len() >= 6 { [0, 1, -1, 0, -1, 1][i % 6] } else { 0 };
            let idx = (base + var).clamp(0, layers.len() as i32 - 1) as usize;
            let best = layers.get(idx).copied();
            let Some(rec) = best else { continue };
            let y = shift(&rec.data, n.midi as i32 - rec.midi as i32);
            let start = (0.3 * SR) as usize + (n.start * spb * SR as f64) as usize;
            // Key release: the note is damped shortly after its written length.
            // To repeat a key the player must lift it first, so the damper
            // touches the string shortly before the next strike.
            let repeated = song.notes.get(i + 1).is_some_and(|nx| nx.midi == n.midi);
            let lift = if repeated { 0.07 } else { 0.0 };
            let hold = (((n.dur * spb) as f32 - lift).max(0.05) * SR) as usize;
            let off = onset_index(&y);
            for (k, v) in y.iter().skip(off).enumerate() {
                let damp = if k > hold {
                    (-((k - hold) as f32) / (0.08 * SR)).exp()
                } else {
                    1.0
                };
                if damp < 1e-3 || start + k >= x.len() {
                    break;
                }
                x[start + k] += v * damp;
            }
        }
        apply(cond, &mut x, si as u64 + 7);
        let mut d = Detector::new(DetectorConfig::default());
        let mut ev = Vec::new();
        // Game-style judging (Performance mode): the expected note is the one
        // whose time slot the song clock is in; each note may be hit once.
        let mut judge = NoteJudge::new();
        let mut judged = Vec::new();
        let mut hit = vec![false; song.notes.len()];
        let slot_start = |i: usize| 0.3 + song.notes[i].start * spb - 0.08;
        for chunk in x.chunks(256) {
            let before = ev.len();
            d.process(chunk, &mut ev);
            let now = d.time();
            // Judge against the slot in which the latest attack happened.
            let at = if d.onset_id() > 0 { d.onset_time() } else { now };
            let idx = (0..song.notes.len()).rev().find(|&i| slot_start(i) <= at);
            let expected = idx.filter(|&i| !hit[i]).map(|i| song.notes[i].midi);
            judged.clear();
            judge.update(&d, &ev[before..], expected, &mut judged);
            for j in &judged {
                if std::env::var_os("JUDGE_TRACE").is_some() {
                    println!("   judge t={now:.2} expected={:?} -> {j:?}", expected.map(note_name));
                }
                match j {
                    Judgement::Hit { .. } => {
                        if let Some(i) = idx {
                            if !hit[i] {
                                hit[i] = true;
                                *hits += 1;
                            }
                        }
                    }
                    Judgement::Wrong { time, .. } => {
                        // A late-confirmed detection of the previous note is not a wrong note.
                        let prev_ok = idx.is_some_and(|i| i > 0 && *time < slot_start(i) + 0.03);
                        if !prev_ok {
                            *wrongs += 1;
                        }
                    }
                }
            }
        }
        let got: Vec<u8> = ev
            .iter()
            .filter_map(|e| match e {
                NoteEvent::On { midi, .. } => Some(*midi),
                _ => None,
            })
            .collect();
        let want: Vec<u8> = song.notes.iter().map(|n| n.midi).collect();
        let e = edit_distance(&got, &want);
        if only_song.is_some() {
            let mut lines: Vec<(f64, String)> = song
                .notes
                .iter()
                .map(|n| (0.3 + n.start * spb, format!("want {}", note_name(n.midi))))
                .collect();
            for ev in &ev {
                if let NoteEvent::On { midi, time, latency, .. } = ev {
                    lines.push((
                        *time,
                        format!("                got {} (+{:.0}ms)", note_name(*midi), latency * 1000.0),
                    ));
                }
            }
            lines.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (t, l) in lines {
                println!("{t:7.3} {l}");
            }
        }
        if verbose && e > 0 {
            println!(
                "    {:28} {:3} errors / {} notes\n      want {:?}\n      got  {:?}",
                song.title,
                e,
                want.len(),
                want.iter().map(|m| note_name(*m)).collect::<Vec<_>>().join(" "),
                got.iter().map(|m| note_name(*m)).collect::<Vec<_>>().join(" ")
            );
        }
        errs += e;
        total += want.len();
    }
    (errs, total)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let verbose = args.iter().any(|a| a == "--verbose");
    let only_set = args.iter().position(|a| a == "--set").map(|i| args[i + 1].clone());
    let only_cond = args.iter().position(|a| a == "--cond").map(|i| args[i + 1].clone());
    let no_melody = args.iter().any(|a| a == "--no-melody");
    let only_note: Option<u8> = args.iter().position(|a| a == "--note").map(|i| args[i + 1].parse().unwrap());
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples-cache/bench");
    let mut sets: Vec<_> = std::fs::read_dir(&root)?.flatten().map(|e| e.path()).collect();
    sets.sort();

    println!(
        "{:10} {:9} {:>6} {:>8} {:>7} {:>6} {:>6} {:>6} {:>6} {:>8} {:>8}",
        "set", "cond", "notes", "correct", "C2-C7", "oct", "wrong", "miss", "extra", "verify", "lat ms"
    );
    let mut grand = Stats::default();
    let mut grand_core = Stats::default();
    for dir in &sets {
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        if only_set.as_ref().is_some_and(|s| s != &name) {
            continue;
        }
        let mut recs = load_set(dir)?;
        if let Some(n) = only_note {
            recs.retain(|r| r.midi == n);
            if let Some(t) = args.iter().position(|a| a == "--tag").map(|i| args[i + 1].clone()) {
                recs.retain(|r| r.tag == t);
            }
            if recs.is_empty() {
                continue;
            }
        }
        let melody_only = args.iter().any(|a| a == "--melody-only");
        for cond in CONDS {
            if melody_only {
                break;
            }
            if only_cond.as_ref().is_some_and(|c| !format!("{cond:?}").eq_ignore_ascii_case(c)) {
                continue;
            }
            // Detection is independent per recording: run them in parallel.
            let results: Vec<(u8, String, Stats, Option<String>)> = std::thread::scope(|s| {
                let chunks: Vec<_> = recs.chunks(recs.len().div_ceil(12).max(1)).collect();
                let handles: Vec<_> = chunks
                    .into_iter()
                    .map(|c| {
                        s.spawn(move || {
                            c.iter()
                                .enumerate()
                                .map(|(i, r)| {
                                    let (st, f) = run_note(r, cond, r.midi as u64 * 31 + i as u64);
                                    (r.midi, r.tag.clone(), st, f)
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
            });
            let mut all = Stats::default();
            let mut core = Stats::default();
            for (m, tag, st, f) in &results {
                all.add(st);
                if (36..=96).contains(m) {
                    core.add(st);
                }
                if verbose {
                    if let Some(f) = f {
                        println!("    {name}/{cond:?} {} {tag}: {f}", note_name(*m));
                    }
                }
            }
            println!(
                "{:10} {:9} {:>6} {:>7.2}% {:>6.2}% {:>6} {:>6} {:>6} {:>6} {:>7.2}% {:>8.1}",
                name,
                format!("{cond:?}"),
                all.total,
                all.pct(),
                core.pct(),
                all.octave,
                all.wrong,
                all.missed,
                all.extra,
                100.0 * all.verify_ok as f32 / all.verify_total.max(1) as f32,
                all.median_lat()
            );
            grand.add(&all);
            grand_core.add(&core);
        }
        if !no_melody {
            let mut by_cond = BTreeMap::new();
            for cond in [Cond::Clean, Cond::Reverb, Cond::CheapMic] {
                if only_cond.as_ref().is_some_and(|c| !format!("{cond:?}").eq_ignore_ascii_case(c)) {
                    continue;
                }
                let (mut hits, mut wrongs) = (0, 0);
                let (e, t) = melody_test(&recs, cond, verbose, &mut hits, &mut wrongs);
                by_cond.insert(
                    format!("{cond:?}"),
                    (100.0 * (1.0 - e as f32 / t as f32), 100.0 * hits as f32 / t as f32, wrongs),
                );
            }
            println!(
                "{:10} melodies  {}",
                name,
                by_cond
                    .iter()
                    .map(|(k, (free, judged, wrong))| format!("{k}: free {free:.1}% judged {judged:.1}% ({wrong} false wrongs)"))
                    .collect::<Vec<_>>()
                    .join("  ")
            );
        }
    }
    println!(
        "\nOVERALL single notes: {:.2}% correct ({:.2}% on C2-C7), {} octave errors, median latency {:.1} ms",
        grand.pct(),
        grand_core.pct(),
        grand.octave,
        grand.median_lat()
    );
    Ok(())
}
