//! Songs: a melody line with timing in beats (quarter note = 1 beat).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Category {
    Classical,
    Hymn,
    Holiday,
    Folk,
    Imported,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Classical => "Classical",
            Category::Hymn => "Hymns & Sacred",
            Category::Holiday => "Holiday",
            Category::Folk => "Folk & Traditional",
            Category::Imported => "Imported",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "classical" => Some(Category::Classical),
            "hymn" | "religious" | "sacred" => Some(Category::Hymn),
            "holiday" | "christmas" => Some(Category::Holiday),
            "folk" | "traditional" => Some(Category::Folk),
            "imported" => Some(Category::Imported),
            _ => None,
        }
    }

    pub const ALL: [Category; 5] = [
        Category::Classical,
        Category::Hymn,
        Category::Holiday,
        Category::Folk,
        Category::Imported,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SongNote {
    pub midi: u8,
    /// Start in beats from the beginning of the song.
    pub start: f64,
    /// Duration in beats.
    pub dur: f64,
    /// Index of the phrase this note belongs to.
    pub phrase: usize,
}

impl SongNote {
    pub fn end(&self) -> f64 {
        self.start + self.dur
    }
}

#[derive(Clone, Debug)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub composer: String,
    pub category: Category,
    /// Quarter notes per minute.
    pub tempo: f64,
    pub time_sig: (u32, u32),
    pub key: String,
    /// 1 (easiest) to 5.
    pub difficulty: u8,
    pub notes: Vec<SongNote>,
    /// Start beat of each phrase.
    pub phrases: Vec<f64>,
}

impl Song {
    pub fn secs_per_beat(&self) -> f64 {
        60.0 / self.tempo
    }

    pub fn beats_per_bar(&self) -> f64 {
        self.time_sig.0 as f64 * 4.0 / self.time_sig.1 as f64
    }

    pub fn length_beats(&self) -> f64 {
        self.notes.iter().map(|n| n.end()).fold(0.0, f64::max)
    }

    pub fn length_secs(&self) -> f64 {
        self.length_beats() * self.secs_per_beat()
    }

    /// (lowest, highest) MIDI note used.
    pub fn range(&self) -> (u8, u8) {
        let lo = self.notes.iter().map(|n| n.midi).min().unwrap_or(60);
        let hi = self.notes.iter().map(|n| n.midi).max().unwrap_or(72);
        (lo, hi)
    }

    /// Beat range [start, end) of a phrase.
    pub fn phrase_span(&self, idx: usize) -> (f64, f64) {
        let start = self.phrases.get(idx).copied().unwrap_or(0.0);
        let end = self.phrases.get(idx + 1).copied().unwrap_or_else(|| self.length_beats());
        (start, end)
    }

    /// Return a copy containing only the notes whose start lies in [from, to),
    /// shifted so the first one starts at beat 0.
    pub fn excerpt(&self, from: f64, to: f64) -> Song {
        let mut s = self.clone();
        s.notes = self
            .notes
            .iter()
            .filter(|n| n.start >= from - 1e-9 && n.start < to - 1e-9)
            .map(|n| SongNote {
                start: n.start - from,
                ..*n
            })
            .collect();
        s.phrases = vec![0.0];
        s
    }
}
