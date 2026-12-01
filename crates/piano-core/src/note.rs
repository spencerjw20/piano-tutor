//! Note naming, frequencies and the 88-key piano layout.

/// Lowest key on an 88-key piano (A0).
pub const LOWEST: u8 = 21;
/// Highest key on an 88-key piano (C8).
pub const HIGHEST: u8 = 108;

const NAMES_SHARP: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const SOLFEGE: [&str; 12] = ["Do", "Do#", "Re", "Re#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si"];

/// Frequency in Hz of a MIDI note (A4 = 440 Hz, equal temperament).
pub fn midi_to_freq(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

/// Fractional MIDI number for a frequency.
pub fn freq_to_midi(freq: f32) -> f32 {
    69.0 + 12.0 * (freq / 440.0).log2()
}

pub fn is_black(midi: u8) -> bool {
    matches!(midi % 12, 1 | 3 | 6 | 8 | 10)
}

pub fn octave(midi: u8) -> i32 {
    midi as i32 / 12 - 1
}

/// Pitch class name, e.g. "C#".
pub fn pitch_class_name(midi: u8) -> &'static str {
    NAMES_SHARP[(midi % 12) as usize]
}

pub fn solfege_name(midi: u8) -> &'static str {
    SOLFEGE[(midi % 12) as usize]
}

/// Full name with octave, e.g. "C#4".
pub fn note_name(midi: u8) -> String {
    format!("{}{}", pitch_class_name(midi), octave(midi))
}

/// Parse a note name such as `C4`, `F#3`, `Bb5`, `E-1`.
pub fn parse_note_name(s: &str) -> Option<u8> {
    let mut chars = s.chars().peekable();
    let letter = chars.next()?.to_ascii_uppercase();
    let base: i32 = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut acc = 0i32;
    while let Some(&c) = chars.peek() {
        match c {
            '#' => acc += 1,
            'b' => acc -= 1,
            _ => break,
        }
        chars.next();
    }
    let rest: String = chars.collect();
    let oct: i32 = rest.parse().ok()?;
    let midi = (oct + 1) * 12 + base + acc;
    if (0..=127).contains(&midi) {
        Some(midi as u8)
    } else {
        None
    }
}

/// Number of white keys strictly below `midi` counted from A0.
pub fn white_index(midi: u8) -> i32 {
    // Count white keys in [LOWEST, midi).
    let mut n = 0;
    for m in LOWEST..midi {
        if !is_black(m) {
            n += 1;
        }
    }
    n
}

pub const WHITE_KEY_COUNT: i32 = 52;

/// Horizontal geometry of one key, in units of white-key widths, measured from
/// the left edge of A0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyGeom {
    pub x: f32,
    pub width: f32,
    pub black: bool,
}

/// Black keys are not centred between white keys on a real piano; these offsets
/// (fraction of a white key) reproduce the classic grouped look.
fn black_offset(pc: u8) -> f32 {
    match pc {
        1 => -0.10, // C#
        3 => 0.10,  // D#
        6 => -0.12, // F#
        8 => 0.0,   // G#
        10 => 0.12, // A#
        _ => 0.0,
    }
}

pub const BLACK_WIDTH: f32 = 0.58;

pub fn key_geom(midi: u8) -> KeyGeom {
    if is_black(midi) {
        let wi = white_index(midi) as f32; // white keys left of the black key
        let centre = wi + black_offset(midi % 12);
        KeyGeom {
            x: centre - BLACK_WIDTH / 2.0,
            width: BLACK_WIDTH,
            black: true,
        }
    } else {
        KeyGeom {
            x: white_index(midi) as f32,
            width: 1.0,
            black: false,
        }
    }
}

/// Centre x of a key in white-key units.
pub fn key_centre(midi: u8) -> f32 {
    let g = key_geom(midi);
    g.x + g.width / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_roundtrip() {
        for m in 0..=127u8 {
            assert_eq!(parse_note_name(&note_name(m)), Some(m), "{}", note_name(m));
        }
        assert_eq!(parse_note_name("C4"), Some(60));
        assert_eq!(parse_note_name("A4"), Some(69));
        assert_eq!(parse_note_name("Bb3"), Some(58));
        assert_eq!(parse_note_name("A0"), Some(21));
        assert_eq!(parse_note_name("C8"), Some(108));
    }

    #[test]
    fn freq() {
        assert!((midi_to_freq(69.0) - 440.0).abs() < 1e-3);
        assert!((midi_to_freq(21.0) - 27.5).abs() < 1e-3);
        assert!((freq_to_midi(261.6256) - 60.0).abs() < 1e-3);
    }

    #[test]
    fn layout() {
        assert_eq!(white_index(LOWEST), 0);
        assert_eq!(white_index(HIGHEST), WHITE_KEY_COUNT - 1);
        let whites = (LOWEST..=HIGHEST).filter(|m| !is_black(*m)).count();
        assert_eq!(whites as i32, WHITE_KEY_COUNT);
        // C#4 sits between C4 and D4
        let c = key_centre(60);
        let cs = key_centre(61);
        let d = key_centre(62);
        assert!(c < cs && cs < d);
    }
}
