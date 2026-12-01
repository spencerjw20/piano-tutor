//! Built-in song library (embedded at compile time).

use crate::song::Song;
use crate::song_format::parse_song;

pub const BUILTIN: &[(&str, &str)] = &[
    ("amazing-grace", include_str!("../../../assets/songs/amazing-grace.song")),
    ("auld-lang-syne", include_str!("../../../assets/songs/auld-lang-syne.song")),
    ("away-in-a-manger", include_str!("../../../assets/songs/away-in-a-manger.song")),
    ("brahms-lullaby", include_str!("../../../assets/songs/brahms-lullaby.song")),
    ("canon-in-d", include_str!("../../../assets/songs/canon-in-d.song")),
    ("deck-the-halls", include_str!("../../../assets/songs/deck-the-halls.song")),
    ("doxology", include_str!("../../../assets/songs/doxology.song")),
    ("fur-elise", include_str!("../../../assets/songs/fur-elise.song")),
    ("god-rest-ye", include_str!("../../../assets/songs/god-rest-ye.song")),
    ("going-home", include_str!("../../../assets/songs/going-home.song")),
    (
        "good-king-wenceslas",
        include_str!("../../../assets/songs/good-king-wenceslas.song"),
    ),
    ("greensleeves", include_str!("../../../assets/songs/greensleeves.song")),
    (
        "hall-of-the-mountain-king",
        include_str!("../../../assets/songs/hall-of-the-mountain-king.song"),
    ),
    ("hark-the-herald", include_str!("../../../assets/songs/hark-the-herald.song")),
    ("jesu-joy", include_str!("../../../assets/songs/jesu-joy.song")),
    ("jesus-loves-me", include_str!("../../../assets/songs/jesus-loves-me.song")),
    ("jingle-bells", include_str!("../../../assets/songs/jingle-bells.song")),
    ("joy-to-the-world", include_str!("../../../assets/songs/joy-to-the-world.song")),
    ("minuet-in-g", include_str!("../../../assets/songs/minuet-in-g.song")),
    ("o-christmas-tree", include_str!("../../../assets/songs/o-christmas-tree.song")),
    (
        "o-come-all-ye-faithful",
        include_str!("../../../assets/songs/o-come-all-ye-faithful.song"),
    ),
    ("ode-to-joy", include_str!("../../../assets/songs/ode-to-joy.song")),
    ("rondo-alla-turca", include_str!("../../../assets/songs/rondo-alla-turca.song")),
    ("silent-night", include_str!("../../../assets/songs/silent-night.song")),
    ("spring-vivaldi", include_str!("../../../assets/songs/spring-vivaldi.song")),
    ("swan-lake", include_str!("../../../assets/songs/swan-lake.song")),
    ("the-first-noel", include_str!("../../../assets/songs/the-first-noel.song")),
    ("twinkle-twinkle", include_str!("../../../assets/songs/twinkle-twinkle.song")),
    ("we-wish-you", include_str!("../../../assets/songs/we-wish-you.song")),
    ("when-the-saints", include_str!("../../../assets/songs/when-the-saints.song")),
];

/// Parse every built-in song. Panics only if an embedded song is malformed,
/// which the test below guards against.
pub fn builtin_songs() -> Vec<Song> {
    BUILTIN
        .iter()
        .map(|(id, text)| parse_song(id, text).unwrap_or_else(|e| panic!("song {id}: {e:#}")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{HIGHEST, LOWEST};

    #[test]
    fn all_songs_parse_and_are_sane() {
        let songs = builtin_songs();
        assert!(songs.len() >= 30);
        for s in &songs {
            assert!(s.notes.len() >= 12, "{} too short", s.id);
            assert!(s.tempo >= 40.0 && s.tempo <= 220.0, "{} tempo", s.id);
            assert!((1..=5).contains(&s.difficulty), "{} difficulty", s.id);
            for n in &s.notes {
                assert!(n.midi >= LOWEST && n.midi <= HIGHEST, "{} note out of range", s.id);
                assert!(n.dur > 0.0);
            }
            // Notes must be monophonic and in order.
            for w in s.notes.windows(2) {
                assert!(w[1].start >= w[0].end() - 1e-9, "{} overlapping notes", s.id);
            }
            let secs = s.length_secs();
            assert!(secs > 8.0 && secs < 400.0, "{} length {secs}", s.id);
            // Melodies should not leap absurdly (catches octave typos).
            for w in s.notes.windows(2) {
                let leap = (w[1].midi as i32 - w[0].midi as i32).abs();
                assert!(leap <= 19, "{} leap of {leap} at beat {}", s.id, w[1].start);
            }
        }
    }
}
