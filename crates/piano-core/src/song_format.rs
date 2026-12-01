//! The `.song` text format.
//!
//! ```text
//! title: Ode to Joy
//! composer: Ludwig van Beethoven
//! category: classical
//! tempo: 108            # quarter notes per minute
//! time: 4/4
//! key: D major
//! difficulty: 1
//! ---
//! # every non-empty line is one phrase
//! F#4/q F#4 G4 A4 | A4 G4 F#4 E4 | D4 D4 E4 F#4 | F#4/q. E4/e E4/h
//! ```
//!
//! Note tokens are `<name>[/<duration>]`. The duration is sticky: when it is
//! left out, the previous one is used. Durations: `w` whole, `h` half, `q`
//! quarter, `e` eighth, `s` sixteenth, `t` thirty-second, with an optional `.`
//! (dotted), `3` (triplet) suffix, and `+` to add several (`h+q`). A number
//! such as `/1.5` is a duration in beats. Rests are `r`. `|` bar lines are
//! ignored. `#` starts a comment.

use crate::note::parse_note_name;
use crate::song::{Category, Song, SongNote};
use anyhow::{anyhow, bail, Context, Result};

fn parse_single_duration(s: &str) -> Result<f64> {
    if let Ok(v) = s.parse::<f64>() {
        if v > 0.0 {
            return Ok(v);
        }
        bail!("duration must be positive: {s}");
    }
    let mut chars = s.chars();
    let base = match chars.next() {
        Some('w') => 4.0,
        Some('h') => 2.0,
        Some('q') => 1.0,
        Some('e') => 0.5,
        Some('s') => 0.25,
        Some('t') => 0.125,
        _ => bail!("bad duration '{s}'"),
    };
    let mut d = base;
    let mut dot_add = base / 2.0;
    for c in chars {
        match c {
            '.' => {
                d += dot_add;
                dot_add /= 2.0;
            }
            '3' => d *= 2.0 / 3.0,
            _ => bail!("bad duration modifier '{c}' in '{s}'"),
        }
    }
    Ok(d)
}

pub fn parse_duration(s: &str) -> Result<f64> {
    s.split('+').map(parse_single_duration).sum()
}

pub fn parse_song(id: &str, text: &str) -> Result<Song> {
    let mut song = Song {
        id: id.to_string(),
        title: id.to_string(),
        composer: String::from("Traditional"),
        category: Category::Folk,
        tempo: 100.0,
        time_sig: (4, 4),
        key: String::from("C major"),
        difficulty: 1,
        notes: Vec::new(),
        phrases: Vec::new(),
    };

    let mut in_body = false;
    let mut beat = 0.0f64;
    let mut dur = 1.0f64;

    for (lineno, raw) in text.lines().enumerate() {
        let line = match raw.find('#') {
            // '#' is also a sharp sign: only treat it as a comment when it starts a word.
            Some(pos) if pos == 0 || raw.as_bytes()[pos - 1].is_ascii_whitespace() => &raw[..pos],
            _ => raw,
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if !in_body {
            if line == "---" {
                in_body = true;
                continue;
            }
            let (k, v) = line
                .split_once(':')
                .ok_or_else(|| anyhow!("line {}: expected 'key: value'", lineno + 1))?;
            let v = v.trim();
            match k.trim() {
                "title" => song.title = v.to_string(),
                "composer" => song.composer = v.to_string(),
                "category" => song.category = Category::parse(v).ok_or_else(|| anyhow!("unknown category '{v}'"))?,
                "tempo" => song.tempo = v.parse().context("tempo")?,
                "time" => {
                    let (a, b) = v.split_once('/').ok_or_else(|| anyhow!("time must be N/D"))?;
                    song.time_sig = (a.trim().parse()?, b.trim().parse()?);
                }
                "key" => song.key = v.to_string(),
                "difficulty" => song.difficulty = v.parse().context("difficulty")?,
                other => bail!("line {}: unknown header '{other}'", lineno + 1),
            }
            continue;
        }

        // Body: one phrase per line.
        let phrase = song.phrases.len();
        song.phrases.push(beat);
        for tok in line.split_whitespace() {
            if tok == "|" {
                continue;
            }
            let (name, d) = match tok.split_once('/') {
                Some((n, d)) => (n, Some(d)),
                None => (tok, None),
            };
            if let Some(d) = d {
                dur = parse_duration(d).with_context(|| format!("line {}: token '{tok}'", lineno + 1))?;
            }
            if name == "r" {
                beat += dur;
                continue;
            }
            let midi = parse_note_name(name).ok_or_else(|| anyhow!("line {}: bad note '{name}'", lineno + 1))?;
            song.notes.push(SongNote {
                midi,
                start: beat,
                dur,
                phrase,
            });
            beat += dur;
        }
    }

    if song.notes.is_empty() {
        bail!("song '{id}' has no notes");
    }
    // Drop empty trailing phrases (lines with only rests).
    while song.phrases.len() > 1 && !song.notes.iter().any(|n| n.phrase == song.phrases.len() - 1) {
        song.phrases.pop();
    }
    Ok(song)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(parse_duration("q").unwrap(), 1.0);
        assert_eq!(parse_duration("q.").unwrap(), 1.5);
        assert_eq!(parse_duration("h.").unwrap(), 3.0);
        assert_eq!(parse_duration("e").unwrap(), 0.5);
        assert_eq!(parse_duration("h+q").unwrap(), 3.0);
        assert!((parse_duration("e3").unwrap() - 1.0 / 3.0).abs() < 1e-9);
        assert_eq!(parse_duration("1.5").unwrap(), 1.5);
        assert!(parse_duration("x").is_err());
    }

    #[test]
    fn basic_song() {
        let s = parse_song(
            "t",
            "title: Test\ncategory: hymn\ntempo: 90\ntime: 3/4\n---\nC4/q D4 E4/h # comment\nr/q F#4/e G4\n",
        )
        .unwrap();
        assert_eq!(s.title, "Test");
        assert_eq!(s.category, Category::Hymn);
        assert_eq!(s.time_sig, (3, 4));
        assert_eq!(s.notes.len(), 5);
        assert_eq!(s.notes[2].start, 2.0);
        assert_eq!(s.notes[2].dur, 2.0);
        assert_eq!(s.notes[3].midi, 66);
        assert_eq!(s.notes[3].start, 5.0);
        assert_eq!(s.notes[4].dur, 0.5);
        assert_eq!(s.phrases, vec![0.0, 4.0]);
        assert_eq!(s.notes[3].phrase, 1);
    }
}
