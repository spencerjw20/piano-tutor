//! Application state shared by all screens.

use crate::audio::bank::{bank_infos, Bank, BankInfo};
use crate::audio::{Audio, AudioMsg, DeviceList};
use crate::gfx::paint::{Color, Painter, Rect, Target};
use crate::scene::Stage;
use crate::screens;
use crate::settings::{self, Progress, Settings};
use crate::ui::{Key, Ui};
use piano_core::game::judge::Judgement;
use piano_core::game::session::{Mode, Session, SessionConfig};
use piano_core::library::builtin_songs;
use piano_core::midi_import::import_midi;
use piano_core::song::{Category, Song};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Library,
    Setup,
    Play,
    FreePlay,
    Settings,
}

pub struct LibraryState {
    pub category: Option<Category>,
    pub search: String,
    pub scroll: f32,
    pub scroll_target: f32,
}

pub struct SetupState {
    pub song: usize,
    pub mode: Mode,
    pub tempo: f32,
    pub restart_phrase: bool,
    pub phrase_from: usize,
    pub phrase_to: usize,
    pub auto_speedup: bool,
}

/// A floating label ("Perfect", "Great"...) that drifts up and fades.
pub struct Floater {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub age: f32,
    pub color: Color,
}

pub struct PlayState {
    pub song_idx: usize,
    pub start_cfg: SessionConfig,
    pub session: Session,
    pub floaters: Vec<Floater>,
    pub banner: Option<(String, Color, f32)>,
    pub results_saved: bool,
    pub new_best: bool,
    pub results_t: f32,
    /// Real time until which detection stays muted (demo playback).
    pub mute_until: f32,
    pub autoplay: bool,
    pub heard: Option<(u8, f32)>,
    pub paused_menu: bool,
    /// Notes currently sounding from the demo: (midi, release time)
    pub demo_notes: Vec<(u8, f32)>,
}

pub struct FreePlayState {
    pub recent: Vec<(u8, f32)>,
    pub current: Option<(u8, f32)>,
}

pub struct Calibration {
    pub t: f32,
    pub samples: Vec<f32>,
}

pub struct SettingsState {
    pub devices: DeviceList,
    pub calibration: Option<Calibration>,
    pub return_to: Screen,
}

pub struct App {
    pub settings: Settings,
    pub progress: Progress,
    pub songs: Vec<Song>,
    pub screen: Screen,
    pub fade: f32,
    pub audio: Audio,
    pub banks: Vec<BankInfo>,
    pub bank_loading: Option<std::thread::JoinHandle<anyhow::Result<Bank>>>,
    pub bank_name: String,
    pub stage: Stage,
    pub ui: Ui,
    pub lib: LibraryState,
    pub setup: SetupState,
    pub play: Option<PlayState>,
    pub free: FreePlayState,
    pub set: SettingsState,
    pub time: f32,
    pub want_fullscreen: Option<bool>,
    pub want_quit: bool,
    pub headless: bool,
    pub toast: Option<(String, f32)>,
    /// Keys held on the computer keyboard / mouse (midi).
    pub manual_held: Vec<u8>,
    pub last_size: (f32, f32),
    /// Real time until which microphone input is ignored (our own speaker).
    pub mic_mute_until: f32,
    pub pending: Vec<piano_core::game::session::SessionEvent>,
}

impl App {
    pub fn new(headless: bool) -> App {
        let settings: Settings = if headless {
            Settings::default()
        } else {
            settings::load("settings.toml")
        };
        let progress: Progress = if headless {
            Progress::default()
        } else {
            settings::load("progress.toml")
        };
        let mut songs = builtin_songs();
        songs.sort_by(|a, b| a.difficulty.cmp(&b.difficulty).then(a.title.cmp(&b.title)));
        if !headless {
            songs.extend(load_imported());
        }
        let mut stage = Stage::new();
        stage.labels = settings.labels;
        stage.particles_on = settings.particles;
        let mut app = App {
            audio: Audio::new(),
            banks: bank_infos(),
            bank_loading: None,
            bank_name: String::new(),
            stage,
            ui: Ui::new(),
            lib: LibraryState {
                category: None,
                search: String::new(),
                scroll: 0.0,
                scroll_target: 0.0,
            },
            setup: SetupState {
                song: 0,
                mode: Mode::Learn,
                tempo: 1.0,
                restart_phrase: false,
                phrase_from: 0,
                phrase_to: 0,
                auto_speedup: true,
            },
            play: None,
            free: FreePlayState {
                recent: Vec::new(),
                current: None,
            },
            set: SettingsState {
                devices: DeviceList {
                    inputs: vec![],
                    outputs: vec![],
                },
                calibration: None,
                return_to: Screen::Library,
            },
            time: 0.0,
            want_fullscreen: None,
            want_quit: false,
            headless,
            toast: None,
            manual_held: Vec::new(),
            last_size: (1600.0, 900.0),
            mic_mute_until: 0.0,
            pending: Vec::new(),
            settings,
            progress,
            songs,
            screen: Screen::Library,
            fade: 1.0,
        };
        if !headless {
            let s = app.settings.clone();
            app.audio.set_volume(s.volume);
            app.audio.set_gate(s.gate_db);
            app.audio.set_a4(s.a4);
            app.audio.start_output(&s.output_device);
            app.audio.start_input(&s.input_device);
            app.load_bank(&s.piano_sound);
        }
        app
    }

    pub fn load_bank(&mut self, id: &str) {
        let id = id.to_string();
        self.bank_name = self.banks.iter().find(|b| b.id == id).map(|b| b.name.clone()).unwrap_or_default();
        self.bank_loading = Some(std::thread::spawn(move || Bank::load(&id)));
    }

    pub fn save(&self) {
        if !self.headless {
            settings::save("settings.toml", &self.settings);
            settings::save("progress.toml", &self.progress);
        }
    }

    pub fn go(&mut self, s: Screen) {
        if s != self.screen {
            self.screen = s;
            self.fade = 1.0;
            self.ui.focus = None;
            self.ui.close_popup();
            // Nothing stays held or sounding across screens.
            for m in std::mem::take(&mut self.manual_held) {
                self.stage.keys[m as usize].held = false;
            }
            for k in self.stage.keys.iter_mut() {
                k.held = false;
                k.demo_hold = false;
            }
            self.audio.all_off();
        }
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), 3.5));
    }

    pub fn start_session(&mut self) {
        let mut cfg = SessionConfig::new(self.setup.mode);
        cfg.tempo = if self.setup.mode == Mode::Echo {
            1.0
        } else {
            self.setup.tempo as f64
        };
        cfg.restart_scope = if self.setup.restart_phrase {
            piano_core::game::session::RestartScope::Phrase
        } else {
            piano_core::game::session::RestartScope::Song
        };
        cfg.auto_speedup = self.setup.auto_speedup;
        let song = &self.songs[self.setup.song];
        if self.setup.mode == Mode::Practice {
            let last = song.phrases.len().saturating_sub(1);
            let a = self.setup.phrase_from.min(last);
            let b = self.setup.phrase_to.clamp(a, last);
            cfg.phrases = Some((a, b));
        }
        self.start_with(self.setup.song, cfg);
    }

    /// Start a session for a song with an explicit configuration (also used
    /// to restart exactly what is being played, e.g. a Preview).
    pub fn start_with(&mut self, song_idx: usize, cfg: SessionConfig) {
        let song = self.songs[song_idx].clone();
        let (lo, hi) = song.range();
        if self.settings.full_keyboard {
            self.stage.focus_full(false);
        } else {
            self.stage.focus_range(lo, hi, false);
        }
        self.stage.particles.clear();
        for k in self.stage.keys.iter_mut() {
            *k = Default::default();
        }
        self.play = Some(PlayState {
            song_idx,
            start_cfg: cfg.clone(),
            session: Session::new(song, cfg),
            floaters: Vec::new(),
            banner: None,
            results_saved: false,
            new_best: false,
            results_t: 0.0,
            mute_until: 0.0,
            autoplay: false,
            heard: None,
            paused_menu: false,
            demo_notes: Vec::new(),
        });
        self.audio.all_off();
        self.go(Screen::Play);
    }

    /// Restart the current session with the configuration it started with.
    pub fn restart_session(&mut self) {
        if let Some(ps) = &self.play {
            let (i, cfg, autoplay) = (ps.song_idx, ps.start_cfg.clone(), ps.autoplay);
            self.start_with(i, cfg);
            if let Some(ps) = &mut self.play {
                ps.autoplay = autoplay;
            }
        }
    }

    pub fn import_midi_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("MIDI", &["mid", "midi"])
            .set_title("Import a MIDI file")
            .pick_file()
        else {
            return;
        };
        match std::fs::read(&path) {
            Ok(bytes) => {
                let title = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().replace(['_', '-'], " "))
                    .unwrap_or_else(|| "Imported".into());
                let id = format!("import-{}", title.to_lowercase().replace(' ', "-"));
                match import_midi(&id, &title, &bytes) {
                    Ok(song) => {
                        if let Some(dir) = settings::imports_dir() {
                            let _ = std::fs::create_dir_all(&dir);
                            let _ = std::fs::write(dir.join(format!("{id}.mid")), &bytes);
                        }
                        let n = song.notes.len();
                        self.songs.retain(|s| s.id != id);
                        self.songs.push(song);
                        self.lib.category = Some(Category::Imported);
                        self.toast(format!("Imported “{title}” ({n} melody notes)"));
                    }
                    Err(e) => self.toast(format!("Could not import: {e}")),
                }
            }
            Err(e) => self.toast(format!("Could not read file: {e}")),
        }
    }

    /// Feed a note played on the computer keyboard or by clicking a key.
    pub fn manual_note(&mut self, midi: u8) {
        self.audio.play(midi, 0.7, 8.0);
        // The microphone would hear our own speaker: ignore it briefly.
        self.mic_mute_until = self.time + 0.5;
        self.audio.set_muted(true);
        match self.screen {
            Screen::Play => {
                let Some(ps) = &mut self.play else { return };
                let expected = ps.session.expected();
                let j = match expected {
                    Some(e) if e == midi => Judgement::Hit { midi: e, time: 0.0 },
                    _ => Judgement::Wrong { midi, expected, time: 0.0 },
                };
                self.on_judgement(j, 0.0, false);
                self.stage.keys[midi as usize].held = true;
            }
            Screen::FreePlay => {
                self.on_free_note(midi);
                self.stage.keys[midi as usize].held = true;
            }
            _ => {}
        }
    }

    /// Release every computer-keyboard / mouse note (focus lost, screen change).
    pub fn release_all_manual(&mut self) {
        for m in std::mem::take(&mut self.manual_held) {
            self.manual_release(m);
        }
    }

    /// Whether clicking the on-screen piano should play it (no overlay on top).
    pub fn keys_clickable(&self) -> bool {
        match self.screen {
            Screen::FreePlay => true,
            Screen::Play => self
                .play
                .as_ref()
                .is_some_and(|p| !p.paused_menu && p.session.state != piano_core::game::session::State::Finished),
            _ => false,
        }
    }

    pub fn manual_release(&mut self, midi: u8) {
        self.audio.release(midi);
        self.stage.keys[midi as usize].held = false;
        if let Some(r) = self.stage.ribbons.iter_mut().rev().find(|r| r.0 == midi && r.2.is_none()) {
            r.2 = Some(self.stage.time);
        }
    }

    pub fn on_free_note(&mut self, midi: u8) {
        self.free.current = Some((midi, self.time));
        self.free.recent.push((midi, self.time));
        if self.free.recent.len() > 14 {
            self.free.recent.remove(0);
        }
        self.stage.ribbons.push((midi, self.stage.time, None));
        let area = Rect::new(0.0, 0.0, self.ui_size().0, self.ui_size().1);
        let l = self.stage.layout(screens::play::stage_area(area));
        self.stage.hit(&l, midi, 0.8);
    }

    fn ui_size(&self) -> (f32, f32) {
        (self.last_size.0, self.last_size.1)
    }

    /// Apply a judged note. The latency offset only applies to the microphone.
    pub fn on_judgement(&mut self, j: Judgement, age: f64, from_mic: bool) {
        let lat = if from_mic { self.settings.latency_ms as f64 / 1000.0 } else { 0.0 };
        let Some(ps) = &mut self.play else { return };
        match j {
            Judgement::Hit { midi, .. } => {
                if !ps.session.on_hit(midi, age + lat) {
                    ps.session.on_wrong(midi, age + lat);
                }
            }
            Judgement::Wrong { midi, .. } => ps.session.on_wrong(midi, age + lat),
        }
    }

    /// Drain audio messages and apply them.
    pub fn pump_audio(&mut self) {
        let now = Instant::now();
        let msgs: Vec<(Instant, AudioMsg)> = self.audio.rx.try_iter().collect();
        for (stamp, msg) in msgs {
            let extra = now.duration_since(stamp).as_secs_f64();
            match msg {
                AudioMsg::NoteOn { midi, cents, .. } => {
                    self.stage.keys[midi as usize].held = true;
                    if let Some(ps) = &mut self.play {
                        ps.heard = Some((midi, self.time));
                    }
                    if self.screen == Screen::FreePlay {
                        self.on_free_note(midi);
                    }
                    let _ = cents;
                }
                AudioMsg::NoteOff { midi } => {
                    if !self.manual_held.contains(&midi) {
                        self.stage.keys[midi as usize].held = false;
                    }
                    if let Some(r) = self.stage.ribbons.iter_mut().rev().find(|r| r.0 == midi && r.2.is_none()) {
                        r.2 = Some(self.stage.time);
                    }
                }
                AudioMsg::Judged { judgement, age } => {
                    if self.screen == Screen::Play && self.time >= self.mic_mute_until {
                        self.on_judgement(judgement, age + extra, true);
                    }
                }
            }
        }
    }

    /// Computer keyboard as a piano: two rows, starting at C4.
    pub fn key_to_midi(c: char) -> Option<u8> {
        let lower = "awsedftgyhujkolp;'";
        let base = 60u8;
        lower.find(c).map(|i| base + i as u8)
    }

    pub fn frame(&mut self, p: &mut Painter, dt: f32) {
        self.time += dt;
        self.last_size = (p.width, p.height);
        self.ui.begin(dt);
        self.fade = (self.fade - dt * 3.5).max(0.0);
        if let Some(h) = &self.bank_loading {
            if h.is_finished() {
                let h = self.bank_loading.take().unwrap();
                match h.join() {
                    Ok(Ok(b)) => {
                        if std::env::var_os("PIANO_DEBUG").is_some() {
                            eprintln!(
                                "[debug] bank '{}' loaded: {} samples; input='{}' err={:?}; output='{}' err={:?}",
                                b.id,
                                b.samples.len(),
                                self.audio.input_name,
                                self.audio.input_error,
                                self.audio.output_name,
                                self.audio.output_error
                            );
                        }
                        self.audio.set_bank(Arc::new(b));
                    }
                    Ok(Err(e)) => self.toast(format!("Could not load piano sound: {e}")),
                    Err(_) => self.toast("Could not load piano sound"),
                }
            }
        }
        self.pump_audio();
        self.audio.collect_garbage();
        if self.ui.input.key(Key::F11) {
            self.settings.fullscreen = !self.settings.fullscreen;
            self.want_fullscreen = Some(self.settings.fullscreen);
        }

        if !matches!(self.screen, Screen::Play | Screen::FreePlay) {
            self.audio.set_muted(self.time < self.mic_mute_until);
            self.audio.set_expected(None);
        }
        match self.screen {
            Screen::Library => screens::library::draw(self, p),
            Screen::Setup => screens::setup::draw(self, p),
            Screen::Play => screens::play::draw(self, p),
            Screen::FreePlay => screens::freeplay::draw(self, p),
            Screen::Settings => screens::settings::draw(self, p),
        }

        // Toast.
        if let Some((msg, t)) = &mut self.toast {
            *t -= dt;
            let a = (*t).clamp(0.0, 1.0) * (1.0 - (*t - 3.2).max(0.0) / 0.3);
            let msg = msg.clone();
            let gone = *t <= 0.0;
            p.set_target(Target::Ui);
            p.new_layer();
            let w = p.measure(crate::gfx::text::Face::Medium, 14.0, &msg) + 40.0;
            let r = Rect::centered(p.width * 0.5, p.height - 60.0, w, 42.0);
            p.shadow(r.translate(0.0, 8.0), 21.0, Color::hexa(0x000000, 0.5 * a), 18.0);
            p.glass(r, 21.0, Color::hexa(0x1A1B24, 0.9), Color::hexa(0xF2C35B, 0.35 * a), a);
            p.text_centered(crate::gfx::text::Face::Medium, 14.0, r, crate::ui::theme::TEXT.mul_alpha(a), &msg);
            if gone {
                self.toast = None;
            }
        }

        self.ui.finish(p);

        // Screen transition fade.
        if self.fade > 0.0 {
            p.set_target(Target::Ui);
            p.new_layer();
            let a = self.fade * self.fade;
            p.rect(p.screen(), 0.0, Color::hexa(0x050507, a * 0.85));
        }
        self.ui.input.end_frame();
    }
}

fn load_imported() -> Vec<Song> {
    let mut out = Vec::new();
    if let Some(dir) = settings::imports_dir() {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "mid") {
                    if let Ok(bytes) = std::fs::read(&p) {
                        let id = p.file_stem().unwrap().to_string_lossy().to_string();
                        let title = id.trim_start_matches("import-").replace('-', " ");
                        let title = title
                            .split(' ')
                            .map(|w| {
                                let mut c = w.chars();
                                c.next()
                                    .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                                    .unwrap_or_default()
                            })
                            .collect::<Vec<_>>()
                            .join(" ");
                        if let Ok(s) = import_midi(&id, &title, &bytes) {
                            out.push(s);
                        }
                    }
                }
            }
        }
    }
    out
}
