//! Developer tool: download free piano sample libraries and convert them into
//! (1) compact Ogg Vorbis sets bundled with the app under `assets/samples/`
//! and (2) 48 kHz mono WAV test files for `pitch-bench` under `samples-cache/bench/`.
//!
//! Needs `curl`, `7z`, `tar` and `ffmpeg` on PATH. End users never run this:
//! the converted sets are committed to the repository.
//!
//! Usage: cargo run --release -p fetch-samples [-- --skip-download]

use anyhow::{bail, Context, Result};
use piano_core::note::parse_note_name;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

struct SetDef {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    license: &'static str,
    url: &'static str,
    archive: &'static str,
}

const SETS: &[SetDef] = &[
    SetDef {
        id: "grand",
        name: "Concert Grand",
        description: "Yamaha C5 grand piano (Salamander Grand Piano V3)",
        license: "Salamander Grand Piano V3 by Alexander Holm, CC-BY 3.0",
        url: "https://freepats.zenvoid.org/Piano/SalamanderGrandPiano/SalamanderGrandPianoV3+20161209_44khz16bit.tar.xz",
        archive: "salamander/sal.tar.xz",
    },
    SetDef {
        id: "upright",
        name: "Living Room Upright",
        description: "Kawai upright piano recorded in a home (Upright Piano KW)",
        license: "Upright Piano KW by FreePats, CC0 1.0",
        url: "https://freepats.zenvoid.org/Piano/UprightPianoKW/UprightPianoKW-SFZ+FLAC-20220221.7z",
        archive: "upright-kw/kw.7z",
    },
    SetDef {
        id: "studio",
        name: "Studio Steinway",
        description: "Steinway & Sons Model B recorded in an anechoic chamber (University of Iowa MIS)",
        license: "University of Iowa Electronic Music Studios, free for any use",
        url: "https://theremin.music.uiowa.edu/MISpiano.html",
        archive: "iowa",
    },
];

/// One source recording.
#[derive(Clone)]
struct Src {
    path: PathBuf,
    midi: u8,
    /// Dynamic level 0..1 (soft..loud).
    dyn_level: f32,
    tag: String,
    /// Leading silence must be trimmed.
    trim: bool,
}

fn run(cmd: &mut Command) -> Result<String> {
    let out = cmd.output().with_context(|| format!("running {cmd:?}"))?;
    if !out.status.success() {
        bail!("{cmd:?} failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout))
}

fn find_files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                find_files(&p, ext, out);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)) {
                out.push(p);
            }
        }
    }
}

fn flat_to_sharp(name: &str) -> String {
    // "Bb0" -> "A#0", "Db1" -> "C#1"
    let map = [("Cb", "B"), ("Db", "C#"), ("Eb", "D#"), ("Gb", "F#"), ("Ab", "G#"), ("Bb", "A#")];
    for (f, s) in map {
        if let Some(rest) = name.strip_prefix(f) {
            return format!("{s}{rest}");
        }
    }
    name.to_string()
}

fn sources(cache: &Path, set: &SetDef) -> Result<Vec<Src>> {
    let mut v = Vec::new();
    match set.id {
        "grand" => {
            let mut files = Vec::new();
            find_files(&cache.join("ex/sal"), "wav", &mut files);
            for p in files {
                let stem = p.file_stem().unwrap().to_string_lossy().to_string();
                let Some((note, vel)) = stem.rsplit_once('v') else { continue };
                let (Some(midi), Ok(vel)) = (parse_note_name(note), vel.parse::<u32>()) else {
                    continue;
                };
                v.push(Src {
                    path: p.clone(),
                    midi,
                    dyn_level: (vel as f32 - 1.0) / 15.0,
                    tag: format!("v{vel}"),
                    trim: false,
                });
            }
        }
        "upright" => {
            let mut files = Vec::new();
            find_files(&cache.join("ex/kw"), "flac", &mut files);
            for p in files {
                let stem = p.file_stem().unwrap().to_string_lossy().to_string();
                let (note, lvl) = if let Some(n) = stem.strip_suffix("vL") {
                    (n, 0.35)
                } else if let Some(n) = stem.strip_suffix("vH") {
                    (n, 1.0)
                } else {
                    continue;
                };
                let Some(midi) = parse_note_name(note) else { continue };
                v.push(Src {
                    path: p.clone(),
                    midi,
                    dyn_level: lvl,
                    tag: if lvl < 0.5 { "vL".into() } else { "vH".into() },
                    trim: false,
                });
            }
        }
        "studio" => {
            let mut files = Vec::new();
            find_files(&cache.join("iowa"), "aiff", &mut files);
            for p in files {
                let stem = p.file_stem().unwrap().to_string_lossy().to_string();
                let parts: Vec<&str> = stem.split('.').collect();
                if parts.len() != 3 {
                    continue;
                }
                let lvl = match parts[1] {
                    "pp" => 0.15,
                    "mf" => 0.55,
                    "ff" => 1.0,
                    _ => continue,
                };
                let Some(midi) = parse_note_name(&flat_to_sharp(parts[2])) else {
                    continue;
                };
                v.push(Src {
                    path: p.clone(),
                    midi,
                    dyn_level: lvl,
                    tag: parts[1].into(),
                    trim: true,
                });
            }
        }
        _ => unreachable!(),
    }
    v.sort_by(|a, b| a.midi.cmp(&b.midi).then(a.dyn_level.total_cmp(&b.dyn_level)));
    Ok(v)
}

fn download(cache: &Path, set: &SetDef) -> Result<()> {
    let dest = cache.join(set.archive);
    if set.id == "studio" {
        std::fs::create_dir_all(&dest)?;
        let html = run(Command::new("curl").args(["-sL", set.url]))?;
        for part in html.split("href=\"").skip(1) {
            let link = part.split('"').next().unwrap_or("");
            if !link.ends_with(".aiff") {
                continue;
            }
            let file = dest.join(link.rsplit('/').next().unwrap());
            if file.exists() {
                continue;
            }
            let url = format!("https://theremin.music.uiowa.edu/{}", link.replace(' ', "%20"));
            run(Command::new("curl").args(["-sL", "-o"]).arg(&file).arg(&url))?;
        }
        return Ok(());
    }
    if !dest.exists() {
        std::fs::create_dir_all(dest.parent().unwrap())?;
        eprintln!("downloading {}", set.url);
        run(Command::new("curl").args(["-sL", "-o"]).arg(&dest).arg(set.url))?;
    }
    let ex = cache.join(if set.id == "grand" { "ex/sal" } else { "ex/kw" });
    if !ex.exists() {
        std::fs::create_dir_all(&ex)?;
        if set.archive.ends_with(".7z") {
            run(Command::new("7z").arg("x").arg("-y").arg(format!("-o{}", ex.display())).arg(&dest))?;
        } else {
            run(Command::new("tar").arg("-xJf").arg(&dest).arg("-C").arg(&ex))?;
        }
    }
    Ok(())
}

/// Seconds to keep of a note: bass rings much longer than treble.
fn keep_secs(midi: u8) -> f32 {
    let t = (midi as f32 - 21.0) / 87.0;
    9.0 - 6.5 * t
}

fn par_for<T: Sync>(items: &[T], f: impl Fn(&T) -> Result<()> + Sync) -> Result<()> {
    let next = Mutex::new(0usize);
    let err = Mutex::new(None);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| loop {
                let i = {
                    let mut n = next.lock().unwrap();
                    let i = *n;
                    *n += 1;
                    i
                };
                if i >= items.len() {
                    break;
                }
                if let Err(e) = f(&items[i]) {
                    *err.lock().unwrap() = Some(e);
                }
            });
        }
    });
    match err.into_inner().unwrap() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

const TRIM: &str = "silenceremove=start_periods=1:start_threshold=-55dB:start_silence=0.004";

fn main() -> Result<()> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cache = root.join("samples-cache");
    let skip_download = std::env::args().any(|a| a == "--skip-download");

    for set in SETS {
        if !skip_download {
            download(&cache, set)?;
        }
        let srcs = sources(&cache, set)?;
        if srcs.is_empty() {
            bail!("no samples found for {}", set.id);
        }
        eprintln!("{}: {} source recordings", set.id, srcs.len());

        // ---- bench WAVs: every recording, 48 kHz mono, 3 s ----
        let bench = cache.join("bench").join(set.id);
        std::fs::create_dir_all(&bench)?;
        par_for(&srcs, |s| {
            let out = bench.join(format!("{}_{}.wav", s.midi, s.tag));
            if out.exists() {
                return Ok(());
            }
            let mut c = Command::new("ffmpeg");
            c.args(["-v", "error", "-y", "-i"]).arg(&s.path);
            let mut af = String::new();
            if s.trim {
                af.push_str(TRIM);
            }
            if !af.is_empty() {
                c.args(["-af", &af]);
            }
            c.args(["-t", "3", "-ac", "1", "-ar", "48000", "-c:a", "pcm_s16le"]).arg(&out);
            run(&mut c).map(|_| ())
        })?;

        // ---- app set: a subset of keys and up to 4 dynamic layers ----
        let mut chosen: Vec<Src> = Vec::new();
        let mut keys: Vec<u8> = srcs.iter().map(|s| s.midi).collect();
        keys.dedup();
        // Keep every second key at most, so pitch-shifting never exceeds +-1 semitone... or
        // the library's own spacing if it's sparser.
        let keys: Vec<u8> = if keys.len() > 60 {
            keys.into_iter().filter(|m| m % 2 == 0).collect()
        } else {
            keys
        };
        for &k in &keys {
            let mut layers: Vec<&Src> = srcs.iter().filter(|s| s.midi == k).collect();
            if layers.len() > 4 {
                let n = layers.len();
                let pick = [n / 4 - 1, n / 2 - 1, (3 * n) / 4 - 1, n - 1];
                layers = pick.iter().map(|&i| layers[i]).collect();
            }
            chosen.extend(layers.into_iter().cloned());
        }
        let out_dir = root.join("assets/samples").join(set.id);
        let _ = std::fs::remove_dir_all(&out_dir);
        std::fs::create_dir_all(&out_dir)?;

        // Measure set loudness on the loudest layer of mid keys for a common gain.
        let mut peaks = Vec::new();
        for s in chosen.iter().filter(|s| s.dyn_level > 0.9 && (55..=80).contains(&s.midi)) {
            let o = run(Command::new("ffmpeg")
                .args(["-v", "info", "-i"])
                .arg(&s.path)
                .args(["-af", "volumedetect", "-f", "null", "-"]))?;
            if let Some(l) = o.lines().find(|l| l.contains("max_volume")) {
                if let Some(v) = l
                    .split(':')
                    .nth(1)
                    .and_then(|x| x.trim().trim_end_matches(" dB").parse::<f32>().ok())
                {
                    peaks.push(v);
                }
            }
        }
        let max_peak = peaks.iter().copied().fold(-100.0f32, f32::max);
        let gain_db = (-3.0 - max_peak).clamp(-20.0, 30.0);

        let mut manifest = String::new();
        manifest.push_str(&format!(
            "name = \"{}\"\ndescription = \"{}\"\nlicense = \"{}\"\ngain_db = {:.1}\n\n",
            set.name, set.description, set.license, gain_db
        ));
        let entries = Mutex::new(Vec::new());
        par_for(&chosen, |s| {
            let file = format!("{}_{}.ogg", s.midi, s.tag);
            let keep = keep_secs(s.midi);
            let mut af = String::new();
            if s.trim {
                af.push_str(TRIM);
                af.push(',');
            }
            af.push_str(&format!("afade=t=out:st={:.2}:d=0.6", keep - 0.6));
            run(Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-i"])
                .arg(&s.path)
                .args([
                    "-af",
                    &af,
                    "-t",
                    &format!("{keep:.2}"),
                    "-ar",
                    "44100",
                    "-ac",
                    "2",
                    "-c:a",
                    "libvorbis",
                    "-q:a",
                    "4",
                ])
                .arg(out_dir.join(&file)))?;
            entries.lock().unwrap().push(format!(
                "[[sample]]\nfile = \"{file}\"\nmidi = {}\nlevel = {:.2}\n",
                s.midi, s.dyn_level
            ));
            Ok(())
        })?;
        let mut entries = entries.into_inner().unwrap();
        entries.sort();
        manifest.push_str(&entries.join("\n"));
        std::fs::write(out_dir.join("set.toml"), manifest)?;
        eprintln!("{}: wrote {} samples (gain {gain_db:.1} dB)", set.id, chosen.len());
    }
    Ok(())
}
