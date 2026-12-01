//! Import a Standard MIDI File as a melody-only song.
//!
//! The track with the most notes in the treble range is chosen, and chords are
//! reduced to their top note (the "skyline" algorithm), which is how melodies
//! are usually voiced.

use crate::song::{Category, Song, SongNote};
use anyhow::{bail, Result};
use midly::{MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};

struct RawNote {
    midi: u8,
    start: u64,
    end: u64,
}

pub fn import_midi(id: &str, title: &str, bytes: &[u8]) -> Result<Song> {
    let smf = Smf::parse(bytes)?;
    let tpq = match smf.header.timing {
        Timing::Metrical(t) => t.as_int() as f64,
        Timing::Timecode(..) => bail!("SMPTE-timed MIDI files are not supported"),
    };

    let mut tempo_us = 500_000u32;
    let mut time_sig = (4u32, 4u32);
    let mut tracks: Vec<Vec<RawNote>> = Vec::new();

    for track in &smf.tracks {
        let mut t = 0u64;
        let mut open: [Option<u64>; 128] = [None; 128];
        let mut notes = Vec::new();
        for ev in track {
            t += ev.delta.as_int() as u64;
            match ev.kind {
                TrackEventKind::Meta(MetaMessage::Tempo(us)) if t == 0 || tempo_us == 500_000 => tempo_us = us.as_int(),
                TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, ..)) if t == 0 => time_sig = (n as u32, 1u32 << d),
                TrackEventKind::Midi { channel, message } => {
                    if channel.as_int() == 9 {
                        continue; // drums
                    }
                    let (key, on) = match message {
                        MidiMessage::NoteOn { key, vel } => (key.as_int(), vel.as_int() > 0),
                        MidiMessage::NoteOff { key, .. } => (key.as_int(), false),
                        _ => continue,
                    };
                    if on {
                        if let Some(s) = open[key as usize].take() {
                            notes.push(RawNote {
                                midi: key,
                                start: s,
                                end: t,
                            });
                        }
                        open[key as usize] = Some(t);
                    } else if let Some(s) = open[key as usize].take() {
                        notes.push(RawNote {
                            midi: key,
                            start: s,
                            end: t,
                        });
                    }
                }
                _ => {}
            }
        }
        if !notes.is_empty() {
            tracks.push(notes);
        }
    }

    // Pick the track that looks most like a melody: many notes, high average pitch.
    let best = tracks
        .into_iter()
        .max_by(|a, b| melody_score(a).total_cmp(&melody_score(b)))
        .ok_or_else(|| anyhow::anyhow!("no notes found in MIDI file"))?;

    let notes = skyline(best);
    if notes.is_empty() {
        bail!("no notes found in MIDI file");
    }

    let quant = |ticks: u64| -> f64 {
        // Quantise to 1/48 of a beat to remove tiny timing jitter.
        ((ticks as f64 / tpq) * 48.0).round() / 48.0
    };

    let mut out: Vec<SongNote> = Vec::new();
    for n in &notes {
        let start = quant(n.start);
        let mut end = quant(n.end).max(start + 1.0 / 16.0);
        if let Some(prev) = out.last_mut() {
            if prev.end() > start {
                prev.dur = (start - prev.start).max(1.0 / 48.0);
            }
        }
        if end <= start {
            end = start + 0.25;
        }
        let midi = n.midi.clamp(crate::note::LOWEST, crate::note::HIGHEST);
        out.push(SongNote {
            midi,
            start,
            dur: end - start,
            phrase: 0,
        });
    }

    // Shift so the song starts at beat 0.
    let first = out[0].start;
    for n in &mut out {
        n.start -= first;
    }

    // Phrases: break wherever there's a rest of a beat or more, or every 8 bars.
    let beats_per_bar = time_sig.0 as f64 * 4.0 / time_sig.1 as f64;
    let mut phrases = vec![0.0];
    let mut last_break = 0.0;
    for i in 1..out.len() {
        let gap = out[i].start - out[i - 1].end();
        if gap >= 1.0 || out[i].start - last_break >= beats_per_bar * 8.0 {
            phrases.push(out[i].start);
            last_break = out[i].start;
        }
        out[i].phrase = phrases.len() - 1;
    }

    Ok(Song {
        id: id.to_string(),
        title: title.to_string(),
        composer: "Imported MIDI".into(),
        category: Category::Imported,
        tempo: 60_000_000.0 / tempo_us as f64,
        time_sig,
        key: String::from("—"),
        difficulty: 3,
        notes: out,
        phrases,
    })
}

fn melody_score(notes: &[RawNote]) -> f64 {
    if notes.is_empty() {
        return f64::MIN;
    }
    let avg = notes.iter().map(|n| n.midi as f64).sum::<f64>() / notes.len() as f64;
    (notes.len() as f64).ln() * 10.0 + avg
}

/// Keep only the highest sounding note at each onset.
fn skyline(mut notes: Vec<RawNote>) -> Vec<RawNote> {
    notes.sort_by(|a, b| a.start.cmp(&b.start).then(b.midi.cmp(&a.midi)));
    let mut out: Vec<RawNote> = Vec::new();
    for n in notes {
        if let Some(last) = out.last() {
            if last.start == n.start {
                continue; // lower note of a chord
            }
        }
        out.push(n);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use midly::{num::*, Format, Header, TrackEvent};

    #[test]
    fn imports_simple_file() {
        let mut track = Vec::new();
        let ev = |d: u32, kind| TrackEvent { delta: u28::new(d), kind };
        track.push(ev(0, TrackEventKind::Meta(MetaMessage::Tempo(u24::new(500_000)))));
        for key in [60u8, 62, 64].iter() {
            track.push(ev(
                0,
                TrackEventKind::Midi {
                    channel: u4::new(0),
                    message: MidiMessage::NoteOn {
                        key: u7::new(*key),
                        vel: u7::new(90),
                    },
                },
            ));
            // a lower chord note at the same time, must be dropped
            track.push(ev(
                0,
                TrackEventKind::Midi {
                    channel: u4::new(0),
                    message: MidiMessage::NoteOn {
                        key: u7::new(*key - 12),
                        vel: u7::new(90),
                    },
                },
            ));
            track.push(ev(
                480,
                TrackEventKind::Midi {
                    channel: u4::new(0),
                    message: MidiMessage::NoteOff {
                        key: u7::new(*key),
                        vel: u7::new(0),
                    },
                },
            ));
            track.push(ev(
                0,
                TrackEventKind::Midi {
                    channel: u4::new(0),
                    message: MidiMessage::NoteOff {
                        key: u7::new(*key - 12),
                        vel: u7::new(0),
                    },
                },
            ));
        }
        track.push(ev(0, TrackEventKind::Meta(MetaMessage::EndOfTrack)));
        let smf = Smf {
            header: Header::new(Format::SingleTrack, Timing::Metrical(u15::new(480))),
            tracks: vec![track],
        };
        let mut bytes = Vec::new();
        smf.write_std(&mut bytes).unwrap();
        let song = import_midi("x", "X", &bytes).unwrap();
        let pitches: Vec<u8> = song.notes.iter().map(|n| n.midi).collect();
        assert_eq!(pitches, vec![60, 62, 64]);
        assert_eq!(song.notes[1].start, 1.0);
        assert!((song.tempo - 120.0).abs() < 1e-6);
    }
}
