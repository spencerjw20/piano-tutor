//! Microphone pitch detection tuned for piano.

pub mod detector;
pub mod harmonic;
pub mod spectrum;
pub mod synth;
pub mod verify;

pub use detector::{Detector, DetectorConfig, NoteEvent};
