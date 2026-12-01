# Piano Tutor

Learn piano with nothing but your own piano and a microphone. Piano Tutor
listens to what you play, recognises every note, and teaches you classical
pieces, hymns and holiday songs with golden falling notes, a glowing 88-key
keyboard and six ways to practise.

Written in Rust with a custom wgpu renderer. Runs on Linux and Windows from a
single executable: the piano sounds, fonts and songs are built in.

![Learn mode, Ode to Joy](docs/screenshots/learn-live.jpg)

| | |
|---|---|
| ![Performance mode](docs/screenshots/play.jpg) | ![Settings](docs/screenshots/settings.jpg) |
| ![Library](docs/screenshots/library.jpg) | ![Song setup](docs/screenshots/setup.jpg) |
| ![Learn mode](docs/screenshots/learn.jpg) | ![Results](docs/screenshots/results.jpg) |
| ![Echo mode](docs/screenshots/echo.jpg) | ![Free play](docs/screenshots/freeplay.jpg) |

## Features

- **Hears your real piano.** A pitch detector built for piano tone (inharmonic
  strings, weak bass fundamentals, sympathetic resonance) names each note you
  play through the microphone.
- **Six modes:**
  - **Learn**: no timing. The music waits for each note and the next key
    glows, so you learn the movements.
  - **Perfect Run**: play in time without a single mistake; any slip restarts
    the song or just the phrase.
  - **Performance**: graded timing (Perfect / Great / Good), combo, score,
    accuracy and stars.
  - **Practice Loop**: loop a range of phrases at a slower tempo; every clean
    pass speeds it up by 5%.
  - **Listen**: the app plays the piece with real piano samples while the
    keys light up.
  - **Echo**: hear a phrase, then play it back by ear with the notes hidden.
- **Free Play**: whatever you play lights up and rises as a golden ribbon,
  with a big note readout and a tuner.
- **30 built-in songs**: Ode to Joy, Für Elise, Canon in D, Minuet in G,
  In the Hall of the Mountain King, Swan Lake, Rondo alla Turca, Jesu Joy,
  Amazing Grace, Silent Night, Joy to the World, O Come All Ye Faithful,
  Hark! The Herald Angels Sing, Jingle Bells, Deck the Halls, and more.
  You can also **import your own MIDI files**; the melody line becomes a lesson.
- **Three sampled pianos**: Concert Grand (Yamaha C5), Living Room Upright
  (Kawai) and Studio Steinway (Model B).
- **Every white key is labelled** (C D E, C4 D4, Do Re Mi, or off), with
  note names on the falling tiles.
- **No microphone? No problem.** Play with your computer keyboard
  (`A W S E D F T G Y H U J K` = C4 to C5) or click the on-screen keys.
- Progress and personal bests are saved per song and mode.

## Getting started

Download a build from the Releases page (when one is published), or build it
yourself with Rust 1.90 or newer ([rustup.rs](https://rustup.rs)):

```bash
# Linux needs the ALSA development headers once:
sudo apt install libasound2-dev pkg-config      # Debian/Ubuntu
# sudo dnf install alsa-lib-devel               # Fedora

cargo run --release
```

On Windows, `cargo run --release` works out of the box.

Then:

1. Put your microphone near the piano (a laptop mic on the music stand works).
2. Open **Settings → Listening**, press **Calibrate** and stay quiet for two
   seconds. Then play a few notes under **Try it** and check the names match.
3. Pick a song and start with **Listen**, then **Learn**.

Keys: `Space`/`Esc` pause, `Ctrl+R` restart, `Enter` start or retry, `F11` full screen.

## How the note detection works

The detector (`crates/piano-core/src/pitch/`) runs on its own thread:

1. **Onsets.** A hammer strike shows up as a fast energy rise, plus
   broadband spectral flux and "novelty" (new energy at new frequencies). That
   is how repeated notes are counted, and why the slow beating of a decaying
   string is not.
2. **Harmonic template matching.** Every one of the 88 keys is scored against
   spectral peaks from a short (43 ms) and a long (170 ms, for bass)
   window. The score combines how much energy the key's stretched,
   inharmonic partials explain with how many of its partials are present.
   This makes octave errors rare: a sub-octave lacks odd partials, and an
   octave-up guess leaves the fundamental unexplained.
3. **Voting.** After each strike, candidate scores are added up over the next
   frames until one note clearly leads. The attack spectrum is compared with
   the spectrum just before the strike, so a note that was already ringing
   (or a fan's hum) cannot win. The event is time-stamped at the attack, so
   timing grades are fair even though recognition takes about 90 ms.
4. **Score-informed judging.** In lessons the app knows which note comes next
   and uses that note's own score to settle octave ambiguity.

### Accuracy

`tools/pitch-bench` plays real recordings through the streaming detector
under five conditions: clean, room noise with hum and fan whine, a cheap
laptop microphone, a reverberant room, and soft playing far from the mic.
Results:

| Piano | Clean | Noisy room | Cheap mic | Reverb | Soft/far |
|---|---|---|---|---|---|
| Concert Grand (480 recordings, 16 dynamics) | 99.7% | 99.1% | 99.1% | 97.6% | 98.8% |
| Studio Steinway (260 recordings, pp/mf/ff, every key) | 98.4% | 85.3%\* | 87.4%\* | 96.2% | 96.2% |
| Living Room Upright (66 recordings) | 100% | 100% | 97.8% | 93.3% | 100% |

Single notes C2–C7. \*Most misses are the *pianissimo* recordings, which sit
barely above the added noise.

Whole melodies (all 30 songs, judged the way the game judges them):
**99.3%** (Grand), **98.7%** (Steinway) and **99.2%** (Upright) of notes recognised in
a clean room, and 95–99% through a cheap mic. The app's own sampler was
also tested end to end through real audio devices: every bank's scale was
recognised note for note.

To reproduce (downloads about 1.8 GB of samples once):

```bash
cargo run --release -p fetch-samples      # download + convert sample libraries
cargo run --release -p pitch-bench        # accuracy report
```

## Project layout

```
crates/piano-core   music theory, song format, MIDI import, pitch detection,
                    judging, scoring and game modes (unit-tested, no GPU/audio)
crates/piano-app    the application: wgpu renderer + WGSL shaders, custom UI,
                    sampler, microphone input, screens
tools/fetch-samples downloads and converts the free piano sample libraries
tools/pitch-bench   detection accuracy benchmark
assets/             songs (.song text format), fonts, samples, licenses
```

### Adding songs

Songs are plain text in `assets/songs/` (one phrase per line):

```text
title: Ode to Joy
composer: Ludwig van Beethoven
category: classical
tempo: 104
time: 4/4
key: C major
difficulty: 1
---
E4/q E4 F4 G4 | G4 F4 E4 D4 | C4 C4 D4 E4 | E4/q. D4/e D4/h
```

Durations: `w h q e s t`, dotted with `.`, triplets with `3`, combined with `+`
(e.g. `h+q`). A duration carries over to following notes until changed; `r` is a rest.

### Development screenshots

The app renders any screen headless to a PNG, which is how its visuals are
reviewed:

```bash
cargo run --release -- --screenshot out.png --scene play --song fur-elise --mode performance --t 9
# scenes: library, setup, play, results, freeplay, settings
```

## Contributing

Issues and pull requests are welcome. Before sending a change:

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## License

Code: MIT. Bundled samples and fonts keep their own free licenses; see
[assets/LICENSES.md](assets/LICENSES.md).
