//! A play session: the song clock, the rules of each mode, and the results.
//!
//! The session works in *song seconds* (seconds at the song's written tempo).
//! At a practice tempo of 50 % the clock advances half as fast as real time.

use super::scoring::{grade_for_offset, Grade, ScoreCard, GOOD_WINDOW};

/// Extra real time a note stays open after its Good window, so a late strike
/// that the microphone confirms a little later still counts.
pub const DETECTION_GRACE: f64 = 0.15;
use crate::song::Song;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    /// No timing: the song waits for each correct note.
    Learn,
    /// Timed; any mistake restarts the song or the phrase.
    PerfectRun,
    /// Timed with grades, combo and stars.
    Performance,
    /// A looped section at an adjustable tempo that can speed itself up.
    Practice,
    /// The app plays the song; just watch and listen.
    Listen,
    /// The app plays a phrase with the notes hidden; play it back by ear.
    Echo,
}

impl Mode {
    pub const ALL: [Mode; 6] = [
        Mode::Learn,
        Mode::PerfectRun,
        Mode::Performance,
        Mode::Practice,
        Mode::Listen,
        Mode::Echo,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Mode::Learn => "Learn",
            Mode::PerfectRun => "Perfect Run",
            Mode::Performance => "Performance",
            Mode::Practice => "Practice Loop",
            Mode::Listen => "Listen",
            Mode::Echo => "Echo",
        }
    }

    pub fn tagline(self) -> &'static str {
        match self {
            Mode::Learn => "No timing. The music waits for every note so you can learn the movements.",
            Mode::PerfectRun => "Play in time without a single mistake. One slip and it starts over.",
            Mode::Performance => "Play in time for points, combos and up to three stars.",
            Mode::Practice => "Loop a passage slowly. Each clean pass nudges the tempo up.",
            Mode::Listen => "Sit back and hear the piece played, with every key lit up.",
            Mode::Echo => "Hear a phrase, then play it back by ear. Real ear training.",
        }
    }

    pub fn timed(self) -> bool {
        matches!(self, Mode::PerfectRun | Mode::Performance | Mode::Practice)
    }

    pub fn judged(self) -> bool {
        !matches!(self, Mode::Listen)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RestartScope {
    Song,
    Phrase,
}

#[derive(Clone, Debug)]
pub struct SessionConfig {
    pub mode: Mode,
    /// Practice tempo, 0.25..=1.5 (1.0 = as written).
    pub tempo: f64,
    pub restart_scope: RestartScope,
    /// Phrase range [first, last] for Practice (and optional for other modes).
    pub phrases: Option<(usize, usize)>,
    pub auto_speedup: bool,
    /// Beats of count-in before the first note.
    pub lead_in_beats: f64,
}

impl SessionConfig {
    pub fn new(mode: Mode) -> Self {
        SessionConfig {
            mode,
            tempo: if mode == Mode::Practice { 0.7 } else { 1.0 },
            restart_scope: RestartScope::Song,
            phrases: None,
            auto_speedup: true,
            lead_in_beats: 4.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoteStatus {
    Pending,
    Hit { grade: Grade, offset: f64 },
    Missed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    /// Count-in before the first note.
    CountIn,
    Playing,
    /// Learn/Echo: waiting at a note for the player.
    Waiting,
    /// Echo: the app is demonstrating the phrase.
    EchoDemo,
    /// Perfect Run: a mistake was made; restarts at `until` (real seconds since start).
    Failed {
        until: f64,
    },
    Paused,
    Finished,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SessionEvent {
    Hit {
        idx: usize,
        midi: u8,
        grade: Grade,
    },
    Missed {
        idx: usize,
        midi: u8,
    },
    Wrong {
        midi: u8,
        expected: Option<u8>,
    },
    /// The app should sound this note (Listen/Echo demonstrations).
    Play {
        midi: u8,
        dur: f64,
    },
    Restarted {
        reason: String,
    },
    LoopDone {
        clean: bool,
        tempo: f64,
    },
    PhraseDone {
        phrase: usize,
    },
    Finished,
}

pub struct Session {
    pub song: Song,
    pub cfg: SessionConfig,
    /// Notes being played in this session (a slice of the song for loops).
    pub notes_range: (usize, usize),
    pub status: Vec<NoteStatus>,
    pub score: ScoreCard,
    pub state: State,
    /// Song clock in song seconds. Negative during the count-in.
    pub clock: f64,
    /// Real time since the session started.
    pub real: f64,
    pub events: VecDeque<SessionEvent>,
    pub loops_done: u32,
    pub restarts: u32,
    /// Echo: the phrase being worked on.
    pub echo_phrase: usize,
    resume_state: State,
    demo_next: usize,
    loop_clean: bool,
    wrong_since_hit: u32,
    restart_from: Option<usize>,
    /// First note of the configured range (phrase restarts move notes_range.0).
    range_origin: usize,
}

impl Session {
    pub fn new(song: Song, cfg: SessionConfig) -> Self {
        let n = song.notes.len();
        let mut s = Session {
            status: vec![NoteStatus::Pending; n],
            score: ScoreCard::new(0),
            notes_range: (0, n),
            song,
            cfg,
            state: State::CountIn,
            clock: 0.0,
            real: 0.0,
            events: VecDeque::new(),
            loops_done: 0,
            restarts: 0,
            echo_phrase: 0,
            resume_state: State::Playing,
            demo_next: 0,
            loop_clean: true,
            wrong_since_hit: 0,
            restart_from: None,
            range_origin: 0,
        };
        s.reset_range();
        s.start();
        s
    }

    fn spb(&self) -> f64 {
        self.song.secs_per_beat()
    }

    /// Song seconds of a note's start.
    pub fn note_time(&self, idx: usize) -> f64 {
        self.song.notes[idx].start * self.spb()
    }

    pub fn note_end_time(&self, idx: usize) -> f64 {
        self.song.notes[idx].end() * self.spb()
    }

    fn reset_range(&mut self) {
        let n = self.song.notes.len();
        let (a, b) = match (self.cfg.mode, self.cfg.phrases) {
            (Mode::Echo, _) => self.phrase_note_range(self.echo_phrase),
            (_, Some((p0, p1))) => {
                let (a, _) = self.phrase_note_range(p0);
                let (_, b) = self.phrase_note_range(p1);
                (a, b)
            }
            _ => (0, n),
        };
        self.notes_range = (a, b);
        self.range_origin = a;
        self.score = ScoreCard::new(b - a);
    }

    fn phrase_note_range(&self, p: usize) -> (usize, usize) {
        let notes = &self.song.notes;
        let a = notes.iter().position(|n| n.phrase >= p).unwrap_or(notes.len());
        let b = notes.iter().position(|n| n.phrase > p).unwrap_or(notes.len());
        (a, b.max(a))
    }

    /// Start (or restart) from the beginning of the current range.
    fn start(&mut self) {
        let (a, b) = self.notes_range;
        for st in &mut self.status[a..b] {
            *st = NoteStatus::Pending;
        }
        let first = if a < self.song.notes.len() { self.note_time(a) } else { 0.0 };
        self.clock = first - self.cfg.lead_in_beats * self.spb();
        self.demo_next = a;
        self.loop_clean = true;
        self.wrong_since_hit = 0;
        self.state = if self.cfg.mode == Mode::Echo {
            State::EchoDemo
        } else {
            State::CountIn
        };
        if self.cfg.mode == Mode::Echo {
            self.clock = first - 1.0 * self.spb();
        }
    }

    pub fn restart(&mut self, reason: &str) {
        self.restarts += 1;
        if let Some(from) = self.restart_from.take() {
            // Phrase restart: keep what was already played and the score so far.
            let b = self.notes_range.1;
            // Rebuild the score from everything kept before the phrase.
            let total = self.score.total_notes;
            self.score = ScoreCard::new(total as usize);
            for i in 0..from {
                match self.status[i] {
                    NoteStatus::Hit { grade, .. } => self.score.hit(grade),
                    NoteStatus::Missed => self.score.miss(),
                    NoteStatus::Pending => {}
                }
            }
            self.notes_range = (from, b);
            self.start();
            self.events.push_back(SessionEvent::Restarted {
                reason: reason.to_string(),
            });
            return;
        }
        self.reset_range();
        self.start();
        self.events.push_back(SessionEvent::Restarted {
            reason: reason.to_string(),
        });
    }

    pub fn toggle_pause(&mut self) {
        match self.state {
            State::Paused => self.state = self.resume_state,
            State::Finished => {}
            s => {
                self.resume_state = s;
                self.state = State::Paused;
            }
        }
    }

    pub fn is_paused(&self) -> bool {
        self.state == State::Paused
    }

    pub fn set_tempo(&mut self, tempo: f64) {
        self.cfg.tempo = tempo.clamp(0.25, 1.5);
    }

    /// Index of the next note still to be played (in order).
    pub fn next_pending(&self) -> Option<usize> {
        let (a, b) = self.notes_range;
        (a..b).find(|&i| self.status[i] == NoteStatus::Pending)
    }

    /// The note the player is expected to play right now.
    pub fn expected(&self) -> Option<u8> {
        if !self.cfg.mode.judged() || matches!(self.state, State::EchoDemo | State::Failed { .. } | State::Finished | State::Paused) {
            return None;
        }
        let i = self.next_pending()?;
        if self.cfg.mode.timed() {
            // Only once the note is close enough to be played.
            let early = GOOD_WINDOW * self.cfg.tempo;
            if self.clock < self.note_time(i) - early {
                return None;
            }
        }
        Some(self.song.notes[i].midi)
    }

    /// Advance by `dt` real seconds.
    pub fn update(&mut self, dt: f64) {
        self.real += dt;
        match self.state {
            State::Paused | State::Finished => return,
            State::Failed { until } => {
                if self.real >= until {
                    self.restart("mistake");
                }
                return;
            }
            State::Waiting => return,
            _ => {}
        }

        let prev = self.clock;
        self.clock += dt * self.cfg.tempo;
        let (a, b) = self.notes_range;
        if b <= a {
            self.finish();
            return;
        }
        if self.state == State::CountIn && self.clock >= self.note_time(a) - 1e-9 {
            self.state = State::Playing;
        }

        match self.cfg.mode {
            Mode::Listen => {
                self.emit_demo_notes(prev);
                if self.clock > self.note_end_time(b - 1) + 0.5 {
                    self.finish();
                }
            }
            Mode::Echo if self.state == State::EchoDemo => {
                self.emit_demo_notes(prev);
                if self.clock > self.note_end_time(b - 1) + 0.6 * self.spb() {
                    // Now the player repeats it: wait at the phrase's first note.
                    self.clock = self.note_time(a);
                    self.state = State::Waiting;
                }
            }
            Mode::Learn | Mode::Echo => {
                if let Some(i) = self.next_pending() {
                    let t = self.note_time(i);
                    if self.clock >= t {
                        self.clock = t;
                        self.state = State::Waiting;
                    }
                }
            }
            Mode::PerfectRun | Mode::Performance | Mode::Practice => {
                // Notes whose window has passed are missed.
                let late = (GOOD_WINDOW + DETECTION_GRACE) * self.cfg.tempo;
                while let Some(i) = self.next_pending() {
                    if self.clock > self.note_time(i) + late {
                        self.status[i] = NoteStatus::Missed;
                        self.score.miss();
                        self.loop_clean = false;
                        let midi = self.song.notes[i].midi;
                        self.events.push_back(SessionEvent::Missed { idx: i, midi });
                        if self.cfg.mode == Mode::PerfectRun {
                            self.fail(Some(i));
                            return;
                        }
                    } else {
                        break;
                    }
                }
                if self.next_pending().is_none() && self.clock > self.note_end_time(b - 1) {
                    if self.cfg.mode == Mode::Practice {
                        self.loop_done();
                    } else {
                        self.finish();
                    }
                }
            }
        }
    }

    fn emit_demo_notes(&mut self, prev: f64) {
        let (_, b) = self.notes_range;
        while self.demo_next < b {
            let t = self.note_time(self.demo_next);
            if t > self.clock {
                break;
            }
            if t >= prev - 0.25 {
                let n = self.song.notes[self.demo_next];
                let dur = n.dur * self.spb() / self.cfg.tempo;
                self.events.push_back(SessionEvent::Play { midi: n.midi, dur });
                if self.cfg.mode == Mode::Listen {
                    self.status[self.demo_next] = NoteStatus::Hit {
                        grade: Grade::Correct,
                        offset: 0.0,
                    };
                }
            }
            self.demo_next += 1;
        }
    }

    /// A mistake in Perfect Run. `at` is the note where it happened (a missed
    /// note), or the next note to play (a wrong note) when `None`.
    fn fail(&mut self, at: Option<usize>) {
        self.state = State::Failed { until: self.real + 1.2 };
        self.restart_from = None;
        if self.cfg.restart_scope == RestartScope::Phrase {
            // Restart from the start of the phrase the mistake happened in.
            let i = at
                .or(self.next_pending())
                .unwrap_or(self.notes_range.0)
                .min(self.song.notes.len().saturating_sub(1));
            let (a, _) = self.phrase_note_range(self.song.notes[i].phrase);
            self.restart_from = Some(a.max(self.notes_range.0));
        }
    }

    fn loop_done(&mut self) {
        self.loops_done += 1;
        let clean = self.loop_clean && self.score.wrong == 0;
        if clean && self.cfg.auto_speedup && self.cfg.tempo < 1.0 {
            self.cfg.tempo = (self.cfg.tempo + 0.05).min(1.0);
        }
        self.events.push_back(SessionEvent::LoopDone {
            clean,
            tempo: self.cfg.tempo,
        });
        let lead = self.cfg.lead_in_beats;
        self.cfg.lead_in_beats = 2.0;
        self.reset_range();
        self.start();
        self.cfg.lead_in_beats = lead;
    }

    fn finish(&mut self) {
        if self.state != State::Finished {
            self.state = State::Finished;
            self.events.push_back(SessionEvent::Finished);
        }
    }

    fn accepting(&self) -> bool {
        matches!(self.state, State::CountIn | State::Playing | State::Waiting)
    }

    /// Notes must match exactly. (Octave confusions of the microphone are
    /// resolved earlier by the judge, which reports the expected note.)
    fn same_pitch_class(a: u8, b: u8) -> bool {
        a == b
    }

    /// The player played `midi`, which the judge accepted as the expected
    /// note. `age` is how long ago (real seconds) the key was struck.
    /// Returns false if the session could not use it.
    pub fn on_hit(&mut self, midi: u8, age: f64) -> bool {
        if !self.accepting() || !self.cfg.mode.judged() {
            return false;
        }
        let Some(i) = self.next_pending() else { return false };
        let note = self.song.notes[i].midi;
        if !Self::same_pitch_class(midi, note) {
            return false;
        }
        let (grade, offset) = if self.cfg.mode.timed() {
            let struck = self.clock - age * self.cfg.tempo;
            let offset = struck - self.note_time(i);
            match grade_for_offset(offset / self.cfg.tempo) {
                Some(g) => (g, offset),
                None if offset > 0.0 => {
                    // Right note, but after the Good window: one late miss.
                    self.status[i] = NoteStatus::Missed;
                    self.score.miss();
                    self.loop_clean = false;
                    self.events.push_back(SessionEvent::Missed { idx: i, midi: note });
                    if self.cfg.mode == Mode::PerfectRun {
                        self.fail(Some(i));
                    }
                    return true;
                }
                None => return false, // far too early
            }
        } else {
            // Untimed: a note played early simply moves the music on to it.
            if self.clock < self.note_time(i) {
                self.clock = self.note_time(i);
            }
            if self.state == State::CountIn {
                self.state = State::Playing;
            }
            (Grade::Correct, 0.0)
        };
        self.status[i] = NoteStatus::Hit { grade, offset };
        self.score.hit(grade);
        self.wrong_since_hit = 0;
        self.events.push_back(SessionEvent::Hit { idx: i, midi: note, grade });
        if self.state == State::Waiting {
            self.state = State::Playing;
        }
        if self.next_pending().is_none() {
            match self.cfg.mode {
                Mode::Learn => self.finish(),
                Mode::Echo => {
                    let p = self.echo_phrase;
                    self.events.push_back(SessionEvent::PhraseDone { phrase: p });
                    if p + 1 < self.song.phrases.len() {
                        self.echo_phrase += 1;
                        let card = std::mem::take(&mut self.score);
                        self.reset_range();
                        // Keep the running totals across phrases.
                        let total = self.score.total_notes;
                        self.score = card;
                        self.score.total_notes += total;
                        self.start();
                    } else {
                        self.finish();
                    }
                }
                _ => {}
            }
        }
        true
    }

    /// The player played something other than the expected note.
    pub fn on_wrong(&mut self, midi: u8, age: f64) {
        if !self.accepting() || !self.cfg.mode.judged() || self.state == State::CountIn {
            return;
        }
        // Timed modes: if the expected note's window is over (it is only still
        // open for detection grace) and this is the following note, the
        // player simply skipped one: count a miss and take this hit.
        if self.cfg.mode.timed() {
            if let Some(i) = self.next_pending() {
                let past = self.clock > self.note_time(i) + GOOD_WINDOW * self.cfg.tempo;
                let next = ((i + 1)..self.notes_range.1).next();
                if let Some(j) = next {
                    if past && Self::same_pitch_class(midi, self.song.notes[j].midi) {
                        self.status[i] = NoteStatus::Missed;
                        self.score.miss();
                        self.loop_clean = false;
                        let m = self.song.notes[i].midi;
                        self.events.push_back(SessionEvent::Missed { idx: i, midi: m });
                        if self.cfg.mode == Mode::PerfectRun {
                            self.fail(Some(i));
                            return;
                        }
                        self.on_hit(midi, age);
                        return;
                    }
                }
            }
        }
        let expected = self.next_pending().map(|i| self.song.notes[i].midi);
        self.score.wrong();
        self.loop_clean = false;
        self.wrong_since_hit += 1;
        self.events.push_back(SessionEvent::Wrong { midi, expected });
        if self.cfg.mode == Mode::PerfectRun {
            self.fail(None);
        }
    }

    /// Number of wrong notes since the last correct one (used to show hints).
    pub fn wrong_streak(&self) -> u32 {
        self.wrong_since_hit
    }

    /// Progress through the current range, 0..1.
    pub fn progress(&self) -> f64 {
        // Measured over the whole selected range, even after a phrase restart.
        let (a, b) = (self.range_origin.min(self.notes_range.0), self.notes_range.1);
        if b <= a {
            return 1.0;
        }
        let t0 = self.note_time(a);
        let t1 = self.note_end_time(b - 1);
        ((self.clock - t0) / (t1 - t0)).clamp(0.0, 1.0)
    }

    /// Echo hides the note tiles while the player repeats the phrase.
    pub fn tiles_hidden(&self) -> bool {
        self.cfg.mode == Mode::Echo && self.state != State::EchoDemo
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song_format::parse_song;

    fn song() -> Song {
        parse_song("t", "tempo: 120\n---\nC4/q D4 E4 F4\nG4/q A4 B4 C5\n").unwrap()
    }

    fn run_until(s: &mut Session, t: f64) {
        while s.clock < t && !matches!(s.state, State::Finished | State::Waiting | State::Failed { .. }) {
            s.update(0.01);
        }
    }

    #[test]
    fn learn_waits_for_each_note() {
        let mut s = Session::new(song(), SessionConfig::new(Mode::Learn));
        run_until(&mut s, 10.0);
        assert_eq!(s.state, State::Waiting);
        assert_eq!(s.expected(), Some(60));
        // Clock stays put while waiting.
        let c = s.clock;
        s.update(1.0);
        assert_eq!(s.clock, c);
        s.on_wrong(61, 0.0);
        assert_eq!(s.score.wrong, 1);
        assert_eq!(s.state, State::Waiting);
        for _ in 0..8 {
            run_until(&mut s, 10.0);
            let e = s.expected().unwrap();
            assert!(e >= 60);
            s.on_hit(s.expected().unwrap_or(0), 0.0);
        }
        assert_eq!(s.state, State::Finished);
        assert_eq!(s.score.correct, 8);
    }

    #[test]
    fn perfect_run_restarts_on_mistake() {
        let mut s = Session::new(song(), SessionConfig::new(Mode::PerfectRun));
        run_until(&mut s, 0.0);
        s.on_hit(s.expected().unwrap_or(0), 0.0); // C4 on time
        assert!(matches!(s.status[0], NoteStatus::Hit { grade: Grade::Perfect, .. }));
        s.on_wrong(70, 0.0);
        assert!(matches!(s.state, State::Failed { .. }));
        for _ in 0..200 {
            s.update(0.01);
        }
        assert_eq!(s.restarts, 1);
        assert_eq!(s.status[0], NoteStatus::Pending);
        assert_eq!(s.state, State::CountIn);
    }

    #[test]
    fn perfect_run_phrase_restart_keeps_earlier_phrases() {
        let mut cfg = SessionConfig::new(Mode::PerfectRun);
        cfg.restart_scope = RestartScope::Phrase;
        let mut s = Session::new(song(), cfg);
        // Play the whole first phrase (4 notes) perfectly.
        for i in 0..4 {
            let t = s.note_time(i);
            run_until(&mut s, t);
            s.on_hit(s.expected().unwrap_or(0), 0.0);
        }
        assert_eq!(s.next_pending(), Some(4));
        // Mistake in phrase 2.
        let t4 = s.note_time(4);
        run_until(&mut s, t4);
        s.on_wrong(30, 0.0);
        for _ in 0..200 {
            s.update(0.01);
        }
        assert_eq!(s.restarts, 1);
        assert_eq!(s.notes_range.0, 4, "restarts at phrase 2");
        assert!(matches!(s.status[0], NoteStatus::Hit { .. }), "phrase 1 stays played");
        assert_eq!(s.status[4], NoteStatus::Pending);
        assert_eq!(s.score.perfect, 4, "score kept");
        assert!(s.clock < s.note_time(4), "count-in before phrase 2");
    }

    #[test]
    fn phrase_restart_does_not_double_count() {
        let mut cfg = SessionConfig::new(Mode::PerfectRun);
        cfg.restart_scope = RestartScope::Phrase;
        let mut s = Session::new(song(), cfg);
        // Phrase 1 clean, then 2 notes of phrase 2, then a mistake.
        for i in 0..6 {
            let t = s.note_time(i);
            run_until(&mut s, t);
            assert!(s.on_hit(s.song.notes[i].midi, 0.0));
        }
        s.on_wrong(30, 0.0);
        for _ in 0..200 {
            s.update(0.01);
        }
        assert_eq!(s.score.perfect, 4, "only phrase 1 is kept");
        for i in 4..8 {
            let t = s.note_time(i);
            run_until(&mut s, t);
            assert!(s.on_hit(s.song.notes[i].midi, 0.0));
        }
        for _ in 0..300 {
            s.update(0.01);
        }
        assert_eq!(s.state, State::Finished);
        assert_eq!(s.score.perfect, 8);
        assert_eq!(s.score.judged(), 8);
    }

    #[test]
    fn repeated_phrase_restarts_keep_score() {
        let mut cfg = SessionConfig::new(Mode::PerfectRun);
        cfg.restart_scope = RestartScope::Phrase;
        let mut s = Session::new(song(), cfg);
        for i in 0..6 {
            let t = s.note_time(i);
            run_until(&mut s, t);
            assert!(s.on_hit(s.song.notes[i].midi, 0.0));
        }
        for _ in 0..2 {
            s.on_wrong(30, 0.0);
            for _ in 0..200 {
                s.update(0.01);
            }
            let t = s.note_time(4);
            run_until(&mut s, t);
        }
        for i in 4..8 {
            let t = s.note_time(i);
            run_until(&mut s, t);
            assert!(s.on_hit(s.song.notes[i].midi, 0.0));
        }
        for _ in 0..300 {
            s.update(0.01);
        }
        assert_eq!(s.state, State::Finished);
        assert_eq!((s.score.perfect, s.score.judged()), (8, 8));
    }

    #[test]
    fn missing_last_note_of_phrase_restarts_that_phrase() {
        let mut cfg = SessionConfig::new(Mode::PerfectRun);
        cfg.restart_scope = RestartScope::Phrase;
        let mut s = Session::new(song(), cfg);
        for i in 0..3 {
            let t = s.note_time(i);
            run_until(&mut s, t);
            assert!(s.on_hit(s.song.notes[i].midi, 0.0));
        }
        // Note 3 (last of phrase 1) times out.
        for _ in 0..400 {
            s.update(0.005);
            if matches!(s.state, State::Failed { .. }) {
                break;
            }
        }
        for _ in 0..300 {
            s.update(0.01);
        }
        assert_eq!(s.notes_range.0, 0, "restarts the phrase that was failed");
    }

    #[test]
    fn late_note_is_one_miss_not_wrong() {
        let mut s = Session::new(song(), SessionConfig::new(Mode::Performance));
        let t = s.note_time(0) + 0.33;
        while s.clock < t {
            s.update(0.005);
        }
        assert!(s.on_hit(60, 0.08)); // struck 250 ms late
        assert_eq!(s.status[0], NoteStatus::Missed);
        let t = s.note_time(1);
        while s.clock < t {
            s.update(0.005);
        }
        assert_eq!((s.score.missed, s.score.wrong), (1, 0), "counted once, never as wrong");
    }

    #[test]
    fn late_note_detected_late_still_counts() {
        let mut s = Session::new(song(), SessionConfig::new(Mode::Performance));
        // Struck 150 ms late, confirmed by the detector 90 ms after that.
        let t = s.note_time(0) + 0.24;
        while s.clock < t {
            s.update(0.005);
        }
        assert_eq!(s.expected(), Some(60));
        assert!(s.on_hit(60, 0.09));
        assert!(matches!(s.status[0], NoteStatus::Hit { grade: Grade::Good, .. }));
        assert_eq!(s.score.missed, 0);
    }

    #[test]
    fn skipped_note_becomes_miss_and_next_hit() {
        let mut s = Session::new(song(), SessionConfig::new(Mode::Performance));
        let t = s.note_time(0) + 0.3;
        while s.clock < t {
            s.update(0.005);
        }
        // C4 never played (its window is over, still in grace); D4 played a little early.
        s.on_wrong(62, 0.0);
        assert_eq!(s.status[0], NoteStatus::Missed);
        assert!(matches!(s.status[1], NoteStatus::Hit { .. }));
        assert_eq!(s.score.wrong, 0);
    }

    #[test]
    fn learn_accepts_early_notes_and_rejects_wrong_pitch() {
        let mut s = Session::new(
            parse_song("t", "tempo: 60\n---\nC4/w D4/w E4/w\n").unwrap(),
            SessionConfig::new(Mode::Learn),
        );
        run_until(&mut s, 100.0);
        assert!(s.on_hit(60, 0.0));
        // D4 is 4 s away but played now: accepted, music jumps ahead.
        assert!(s.on_hit(62, 0.0));
        assert!(!s.on_hit(70, 0.0), "wrong pitch is never credited");
        assert_eq!(s.score.correct, 2);
        assert!(s.clock >= s.note_time(1));
    }

    #[test]
    fn no_hits_while_paused_or_failed() {
        let mut s = Session::new(song(), SessionConfig::new(Mode::Learn));
        run_until(&mut s, 100.0);
        s.toggle_pause();
        assert!(!s.on_hit(60, 0.0));
        s.on_wrong(61, 0.0);
        assert_eq!(s.score.wrong, 0);
    }

    #[test]
    fn perfect_run_restarts_on_missed_note() {
        let mut s = Session::new(song(), SessionConfig::new(Mode::PerfectRun));
        for _ in 0..400 {
            s.update(0.01);
            if matches!(s.state, State::Failed { .. }) {
                break;
            }
        }
        assert!(matches!(s.state, State::Failed { .. }));
        assert_eq!(s.score.missed, 1);
    }

    #[test]
    fn performance_grades_timing() {
        let mut s = Session::new(song(), SessionConfig::new(Mode::Performance));
        run_until(&mut s, 0.0);
        // Struck 100 ms ago, i.e. 100 ms early relative to now = on time? clock is ~0.0.
        s.on_hit(60, 0.1);
        assert!(matches!(s.status[0], NoteStatus::Hit { grade: Grade::Great, .. }));
        // Let everything else pass: all missed, then finished.
        for _ in 0..1000 {
            s.update(0.01);
        }
        assert_eq!(s.state, State::Finished);
        assert_eq!(s.score.missed, 7);
        assert_eq!(s.score.stars(), 0);
    }

    #[test]
    fn practice_loops_and_speeds_up() {
        let mut cfg = SessionConfig::new(Mode::Practice);
        cfg.phrases = Some((1, 1));
        cfg.tempo = 0.5;
        let mut s = Session::new(song(), cfg);
        assert_eq!(s.notes_range, (4, 8));
        let mut hits = 0;
        for _ in 0..4000 {
            s.update(0.005);
            if let Some(i) = s.next_pending() {
                if (s.clock - s.note_time(i)).abs() < 0.003 {
                    s.on_hit(s.expected().unwrap_or(0), 0.0);
                    hits += 1;
                }
            }
            if s.loops_done >= 1 {
                break;
            }
        }
        assert_eq!(hits, 4);
        assert!((s.cfg.tempo - 0.55).abs() < 1e-9);
        assert!(s.events.iter().any(|e| matches!(e, SessionEvent::LoopDone { clean: true, .. })));
    }

    #[test]
    fn listen_plays_every_note() {
        let mut s = Session::new(song(), SessionConfig::new(Mode::Listen));
        for _ in 0..1000 {
            s.update(0.01);
        }
        let plays = s.events.iter().filter(|e| matches!(e, SessionEvent::Play { .. })).count();
        assert_eq!(plays, 8);
        assert_eq!(s.state, State::Finished);
        assert_eq!(s.expected(), None);
    }

    #[test]
    fn echo_demo_then_repeat() {
        let mut s = Session::new(song(), SessionConfig::new(Mode::Echo));
        assert_eq!(s.state, State::EchoDemo);
        assert_eq!(s.notes_range, (0, 4));
        for _ in 0..1000 {
            s.update(0.01);
            if s.state == State::Waiting {
                break;
            }
        }
        assert_eq!(s.events.iter().filter(|e| matches!(e, SessionEvent::Play { .. })).count(), 4);
        assert!(s.tiles_hidden());
        for _ in 0..4 {
            run_until(&mut s, 100.0);
            s.on_hit(s.expected().unwrap_or(0), 0.0);
        }
        assert_eq!(s.echo_phrase, 1);
        assert_eq!(s.state, State::EchoDemo);
    }
}
