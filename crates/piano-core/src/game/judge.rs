//! Score-informed note judging: decides whether the player hit the note the
//! song expects, using the detector's events plus its per-note scores.

use crate::pitch::verify::{accept_as_expected, expected_sounding};
use crate::pitch::{Detector, NoteEvent};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Judgement {
    /// The expected note was played; `time` is the attack time in detector seconds.
    Hit { midi: u8, time: f64 },
    /// A different note was played.
    Wrong { midi: u8, expected: Option<u8>, time: f64 },
}

#[derive(Default)]
pub struct NoteJudge {
    consumed_onset: u64,
    early_frames: u32,
    early_onset: u64,
}

impl NoteJudge {
    pub fn new() -> Self {
        Self::default()
    }

    /// Call after every `Detector::process` call with the events it produced
    /// and the note currently expected (if any).
    pub fn update(&mut self, det: &Detector, events: &[NoteEvent], expected: Option<u8>, out: &mut Vec<Judgement>) {
        for ev in events {
            if let NoteEvent::On { midi, time, onset, .. } = *ev {
                if onset != 0 && onset == self.consumed_onset {
                    continue; // already judged early
                }
                self.consumed_onset = onset;
                match expected {
                    Some(e) if accept_as_expected(det.scores(), midi, e) => out.push(Judgement::Hit { midi: e, time }),
                    _ => out.push(Judgement::Wrong { midi, expected, time }),
                }
            }
        }
        // Early acceptance: while the detector is still deciding, the expected
        // note is already clearly sounding for several frames.
        if let Some(e) = expected {
            let id = det.onset_id();
            if det.deciding() && id != self.consumed_onset && det.hops_since_onset() >= 3 {
                if self.early_onset != id {
                    self.early_onset = id;
                    self.early_frames = 0;
                }
                if expected_sounding(det.scores(), e) {
                    self.early_frames += 1;
                } else {
                    self.early_frames = 0;
                }
                let needed = if e < 55 { 6 } else { 3 };
                if self.early_frames >= needed {
                    self.consumed_onset = id;
                    out.push(Judgement::Hit {
                        midi: e,
                        time: det.onset_time(),
                    });
                }
            }
        }
    }
}
