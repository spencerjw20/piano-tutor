//! User settings and progress, stored as TOML in the platform config folder.

use piano_core::game::session::Mode;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LabelStyle {
    Letters,
    WithOctave,
    Solfege,
    Off,
}

impl LabelStyle {
    pub const ALL: [LabelStyle; 4] = [LabelStyle::Letters, LabelStyle::WithOctave, LabelStyle::Solfege, LabelStyle::Off];
    pub fn label(self) -> &'static str {
        match self {
            LabelStyle::Letters => "C D E",
            LabelStyle::WithOctave => "C4 D4",
            LabelStyle::Solfege => "Do Re Mi",
            LabelStyle::Off => "Off",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub input_device: String,
    pub output_device: String,
    pub piano_sound: String,
    pub volume: f32,
    pub gate_db: f32,
    pub a4: f32,
    pub labels: LabelStyle,
    pub tile_labels: bool,
    /// Extra latency compensation in milliseconds (added to the measured age).
    pub latency_ms: f32,
    pub bloom: f32,
    pub particles: bool,
    pub fullscreen: bool,
    pub play_my_notes: bool,
    pub metronome: bool,
    /// Always show all 88 keys instead of zooming to the song's range.
    pub full_keyboard: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            input_device: String::new(),
            output_device: String::new(),
            piano_sound: "grand".into(),
            volume: 0.8,
            gate_db: -66.0,
            a4: 440.0,
            labels: LabelStyle::WithOctave,
            tile_labels: true,
            latency_ms: 0.0,
            bloom: 0.9,
            particles: true,
            fullscreen: false,
            play_my_notes: false,
            metronome: false,
            full_keyboard: false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Best {
    pub stars: u8,
    pub accuracy: f64,
    pub points: u64,
    pub plays: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    /// key: "<song id>/<mode>"
    pub best: BTreeMap<String, Best>,
}

fn mode_key(m: Mode) -> &'static str {
    match m {
        Mode::Learn => "learn",
        Mode::PerfectRun => "perfect",
        Mode::Performance => "performance",
        Mode::Practice => "practice",
        Mode::Listen => "listen",
        Mode::Echo => "echo",
    }
}

impl Progress {
    pub fn get(&self, song: &str, mode: Mode) -> Option<&Best> {
        self.best.get(&format!("{song}/{}", mode_key(mode)))
    }

    /// Best stars over all modes (for the library cards).
    pub fn song_stars(&self, song: &str) -> u8 {
        self.best
            .iter()
            .filter(|(k, _)| k.split('/').next() == Some(song))
            .map(|(_, b)| b.stars)
            .max()
            .unwrap_or(0)
    }

    /// Record a result; returns true if it is a new best.
    pub fn record(&mut self, song: &str, mode: Mode, stars: u8, accuracy: f64, points: u64) -> bool {
        let e = self.best.entry(format!("{song}/{}", mode_key(mode))).or_default();
        e.plays += 1;
        let better = accuracy > e.accuracy + 1e-9 || points > e.points;
        if better {
            e.accuracy = e.accuracy.max(accuracy);
            e.points = e.points.max(points);
        }
        e.stars = e.stars.max(stars);
        better
    }
}

pub fn config_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("org", "PianoTutor", "Piano Tutor").map(|d| d.config_dir().to_path_buf())
}

pub fn load<T: for<'de> Deserialize<'de> + Default>(name: &str) -> T {
    config_dir()
        .and_then(|d| std::fs::read_to_string(d.join(name)).ok())
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save<T: Serialize>(name: &str, v: &T) {
    if let Some(d) = config_dir() {
        let _ = std::fs::create_dir_all(&d);
        if let Ok(s) = toml::to_string_pretty(v) {
            let _ = std::fs::write(d.join(name), s);
        }
    }
}

/// Imported MIDI songs are copied here.
pub fn imports_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("imported"))
}
