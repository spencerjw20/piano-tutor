//! Platform-independent core of Piano Tutor: music theory, songs, pitch
//! detection and game rules. Nothing here touches the GPU or audio devices,
//! so all of it is unit-testable.

pub mod game;
pub mod library;
pub mod midi_import;
pub mod note;
pub mod pitch;
pub mod song;
pub mod song_format;
