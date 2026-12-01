//! Score-informed checking: when the song tells us which note to expect, a
//! detection that differs only by octave can be resolved using the expected
//! note's own score.

use super::harmonic::CandidateScore;

/// Decide whether a detected note should count as the expected one.
pub fn accept_as_expected(scores: &[CandidateScore; 128], heard: u8, expected: u8) -> bool {
    if heard == expected {
        return true;
    }
    let diff = (heard as i32 - expected as i32).abs();
    if diff == 12 || diff == 24 {
        let e = scores[expected as usize].score;
        let h = scores[heard as usize].score;
        return e >= 0.75 * h && e > 0.3;
    }
    false
}

/// Whether the expected note is clearly sounding right now, used to accept a
/// note a frame earlier than the tracker would confirm it.
pub fn expected_sounding(scores: &[CandidateScore; 128], expected: u8) -> bool {
    let e = scores[expected as usize];
    if e.score < 0.55 {
        return false;
    }
    // It must beat its semitone neighbours clearly.
    let lo = scores[expected.saturating_sub(1) as usize].score;
    let hi = scores[(expected + 1).min(127) as usize].score;
    e.score > lo * 1.5 && e.score > hi * 1.5
}
