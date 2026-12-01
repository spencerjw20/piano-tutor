//! The play screen: falling notes, the keyboard, HUD, overlays and results.

use crate::app::{App, Floater, Screen};
use crate::gfx::paint::{Color, Icon, Painter, Rect, Target};
use crate::gfx::text::Face;
use crate::scene::{draw_tile, StageLayout, TileState};
use crate::ui::theme::*;
use crate::ui::{id, ButtonStyle, Key};
use piano_core::game::scoring::Grade;
use piano_core::game::session::{Mode, NoteStatus, SessionEvent, State};
use piano_core::note::{is_black, note_name};

pub const HUD_H: f32 = 64.0;

pub fn stage_area(screen: Rect) -> Rect {
    Rect::new(screen.x, screen.y + HUD_H, screen.w, screen.h - HUD_H)
}

/// Song seconds visible above the hit line.
const LOOKAHEAD: f64 = 2.8;

pub fn draw(app: &mut App, p: &mut Painter) {
    let dt = app.ui.dt;
    if app.play.is_none() {
        app.go(Screen::Library);
        return;
    }
    let screen = p.screen();
    let area = stage_area(screen);

    // ---------------- input ----------------
    let finished = app.play.as_ref().is_some_and(|ps| ps.session.state == State::Finished);
    if (app.ui.input.key(Key::Escape) || app.ui.input.key(Key::Space)) && !finished {
        let ps = app.play.as_mut().unwrap();
        ps.session.toggle_pause();
        ps.paused_menu = ps.session.is_paused();
        app.audio.all_off();
    }
    if app.ui.input.key(Key::R) && !finished {
        restart(app);
    }

    // ---------------- update ----------------
    let mut events = Vec::new();
    {
        let ps = app.play.as_mut().unwrap();
        ps.session.update(dt as f64);
        events.extend(ps.session.events.drain(..));
    }
    let l = app.stage.layout(area);
    app.stage.set_floor(&l);
    for ev in events {
        handle_event(app, &l, ev);
    }
    {
        let ps = app.play.as_mut().unwrap();
        let now = app.time;
        // Release demo notes.
        let stage = &mut app.stage;
        ps.demo_notes.retain(|(m, until)| {
            if now >= *until {
                stage.keys[*m as usize].held = false;
                stage.keys[*m as usize].demo_hold = false;
                false
            } else {
                true
            }
        });
        // Detection is muted while the app itself plays, plus a short tail.
        let demo_playing = !ps.demo_notes.is_empty() || ps.session.state == State::EchoDemo || ps.session.cfg.mode == Mode::Listen;
        if demo_playing {
            ps.mute_until = now + 0.45;
        }
        let muted = now < ps.mute_until || now < app.mic_mute_until;
        app.audio.set_muted(muted);
        app.audio.set_expected(if muted { None } else { ps.session.expected() });

        // Autoplay (demos and screenshots): hit every note on time.
        if ps.autoplay && ps.session.cfg.mode != Mode::Listen {
            if let Some(i) = ps.session.next_pending() {
                let due = ps.session.note_time(i);
                if ps.session.clock >= due && ps.session.expected().is_some() {
                    let midi = ps.session.song.notes[i].midi;
                    let dur = (ps.session.note_end_time(i) - due) / ps.session.cfg.tempo;
                    ps.session.on_hit(midi, 0.0);
                    stage.keys[midi as usize].held = true;
                    ps.demo_notes.push((midi, now + (dur as f32 * 0.9).max(0.12)));
                    let evs: Vec<_> = ps.session.events.drain(..).collect();
                    for ev in evs {
                        app_events_deferred(&mut app.pending, ev);
                    }
                }
            }
        }
    }
    let pending = std::mem::take(&mut app.pending);
    for ev in pending {
        handle_event(app, &l, ev);
    }

    // Hints, smouldering embers above sounding notes.
    {
        let ps = app.play.as_ref().unwrap();
        for k in app.stage.keys.iter_mut() {
            k.hint = false;
        }
        let s = &ps.session;
        if let Some(i) = s.next_pending() {
            let show = match s.cfg.mode {
                Mode::Learn => s.state == State::Waiting || s.clock > s.note_time(i) - 0.6 * s.song.secs_per_beat(),
                Mode::Echo => s.state == State::Waiting && s.wrong_streak() >= 2,
                _ => false,
            };
            if show {
                app.stage.keys[s.song.notes[i].midi as usize].hint = true;
            }
        }
        app.stage.ambient(&l, dt);
        let sounding: Vec<u8> = (0..128u8)
            .filter(|&m| app.stage.keys[m as usize].held && !app.stage.keys[m as usize].demo_hold)
            .collect();
        for m in sounding {
            app.stage.smoulder(&l, m, dt);
        }
    }
    app.stage.update(dt);

    // ---------------- draw stage ----------------
    p.bg.hit_y = l.hit_y;
    p.bg.warmth = app.stage.warmth;
    app.stage.draw_guides(p, &l);
    draw_notes(app, p, &l);
    app.stage.draw_hit_line(p, &l);
    app.stage.draw_keyboard(p, &l);
    p.set_target(Target::Scene);
    p.new_layer();
    app.stage.draw_particles(p);

    // ---------------- overlays ----------------
    p.set_target(Target::Ui);
    draw_floaters(app, p, dt);
    draw_hud(app, p, screen);
    draw_center_overlays(app, p, &l);
    let state = app.play.as_ref().unwrap().session.state;
    if state == State::Finished {
        draw_results(app, p, screen);
    } else if app.play.as_ref().unwrap().paused_menu {
        draw_pause(app, p, screen);
    }
}

// ------------------------------------------------------------------ events

fn app_events_deferred(pending: &mut Vec<SessionEvent>, ev: SessionEvent) {
    pending.push(ev);
}

fn handle_event(app: &mut App, l: &StageLayout, ev: SessionEvent) {
    let now = app.time;
    match ev {
        SessionEvent::Play { midi, dur } => {
            app.audio.play(midi, 0.62, dur as f32 * 0.98);
            let ps = app.play.as_mut().unwrap();
            ps.demo_notes.push((midi, now + (dur as f32 * 0.92).max(0.1)));
            app.stage.keys[midi as usize].held = true;
            let listen = ps.session.cfg.mode == Mode::Listen;
            app.stage.keys[midi as usize].demo_hold = !listen;
            if listen {
                app.stage.hit(l, midi, 0.9);
            } else {
                app.stage.keys[midi as usize].demo = 1.0;
            }
        }
        SessionEvent::Hit { idx, midi, grade } => {
            let strength = match grade {
                Grade::Perfect | Grade::Correct => 1.0,
                Grade::Great => 0.8,
                Grade::Good => 0.55,
            };
            app.stage.hit(l, midi, strength);
            let (x, w) = app.stage.key_x(l, midi);
            let ps = app.play.as_mut().unwrap();
            let _ = idx;
            if ps.session.cfg.mode.timed() || grade != Grade::Correct {
                let color = match grade {
                    Grade::Perfect => Color::hex(0xFFD978),
                    Grade::Great => Color::hex(0x8FE0B0),
                    Grade::Good => Color::hex(0x9FB7FF),
                    Grade::Correct => Color::hex(0xFFD978),
                };
                // Stack above any label still fresh nearby so they never overlap.
                let mut y = l.hit_y - 70.0;
                let cx = x + w * 0.5;
                while ps
                    .floaters
                    .iter()
                    .any(|f| f.age < 0.5 && (f.x - cx).abs() < 70.0 && (f.y - y).abs() < 22.0)
                {
                    y -= 24.0;
                }
                ps.floaters.push(Floater {
                    text: grade.label().to_string(),
                    x: cx,
                    y,
                    age: 0.0,
                    color,
                });
            }
            if ps.session.score.combo > 0 && ps.session.score.combo.is_multiple_of(25) && ps.session.cfg.mode.timed() {
                ps.banner = Some((format!("{} in a row!", ps.session.score.combo), GOLD_HI, 1.6));
            }
        }
        SessionEvent::Missed { midi, .. } => {
            let (x, w) = app.stage.key_x(l, midi);
            let ps = app.play.as_mut().unwrap();
            ps.floaters.push(Floater {
                text: "Miss".into(),
                x: x + w * 0.5,
                y: l.hit_y - 34.0,
                age: 0.0,
                color: Color::hex(0x8A8790),
            });
        }
        SessionEvent::Wrong { midi, expected } => {
            app.stage.wrong(midi, expected);
            let (x, w) = app.stage.key_x(l, midi);
            let ps = app.play.as_mut().unwrap();
            ps.floaters.push(Floater {
                text: note_name(midi),
                x: x + w * 0.5,
                y: l.hit_y - 34.0,
                age: 0.0,
                color: RED,
            });
        }
        SessionEvent::Restarted { .. } => {
            let ps = app.play.as_mut().unwrap();
            ps.banner = Some(("Starting over — you've got this".into(), Color::hex(0xFF8A94), 1.8));
            app.audio.all_off();
        }
        SessionEvent::LoopDone { clean, tempo } => {
            let ps = app.play.as_mut().unwrap();
            let msg = if clean {
                format!("Clean loop! Tempo now {:.0}%", tempo * 100.0)
            } else {
                "Loop again — aim for zero mistakes".to_string()
            };
            ps.banner = Some((msg, if clean { GREEN } else { TEXT_DIM }, 2.0));
        }
        SessionEvent::PhraseDone { phrase } => {
            let ps = app.play.as_mut().unwrap();
            ps.banner = Some((format!("Phrase {} done — listen to the next one", phrase + 1), GREEN, 1.8));
        }
        SessionEvent::Finished => {
            app.audio.set_expected(None);
        }
    }
}

fn restart(app: &mut App) {
    app.audio.all_off();
    app.restart_session();
    app.fade = 0.4;
}

// ------------------------------------------------------------------ notes

fn draw_notes(app: &mut App, p: &mut Painter, l: &StageLayout) {
    let ps = app.play.as_ref().unwrap();
    let s = &ps.session;
    p.set_target(Target::Scene);
    p.new_layer();
    let top = l.area.y;
    let pps = ((l.hit_y - top) as f64 / LOOKAHEAD) as f32;
    let clock = s.clock;
    let next = s.next_pending();
    let hidden = s.tiles_hidden();
    let labels = app.settings.tile_labels;
    let (a, b) = s.notes_range;
    for i in 0..s.song.notes.len() {
        let n = s.song.notes[i];
        let t0 = s.note_time(i);
        let t1 = s.note_end_time(i);
        if t0 > clock + LOOKAHEAD + 0.2 || t1 < clock - 1.0 {
            continue;
        }
        let in_range = i >= a && i < b;
        if hidden && in_range {
            continue;
        }
        let y_bottom = l.hit_y - ((t0 - clock) as f32) * pps;
        let y_top = l.hit_y - ((t1 - clock) as f32) * pps;
        let gap = 2.0;
        let mut r_top = y_top + gap * 0.5;
        let mut r_bot = y_bottom - gap * 0.5;
        if r_bot > l.hit_y {
            r_bot = l.hit_y;
        }
        // Tiles appear just below the header, never behind it.
        if r_top < top + 2.0 {
            r_top = top + 2.0;
        }
        if r_bot <= r_top + 1.0 {
            continue;
        }
        if r_bot - r_top < 3.0 {
            if y_bottom > l.hit_y {
                continue;
            }
            r_top = r_bot - 3.0;
        }
        let (x, w) = app.stage.key_x(l, n.midi);
        let black = is_black(n.midi);
        let inset = if black { w * 0.04 } else { w * 0.09 };
        let r = Rect::new(x + inset, r_top, w - inset * 2.0, r_bot - r_top);
        if r.right() < l.area.x || r.x > l.area.right() {
            continue;
        }
        let state = if !in_range {
            TileState::Done { fade: 0.45 }
        } else {
            match s.status[i] {
                NoteStatus::Hit { .. } => {
                    if clock < t1 && s.cfg.mode != Mode::Listen || (s.cfg.mode == Mode::Listen && clock >= t0 && clock < t1) {
                        TileState::Playing
                    } else {
                        TileState::Done {
                            fade: 1.0 - ((clock - t1) as f32 / 0.6).clamp(0.0, 1.0),
                        }
                    }
                }
                NoteStatus::Missed => TileState::Missed,
                NoteStatus::Pending => {
                    if s.cfg.mode == Mode::Echo {
                        TileState::Demo
                    } else {
                        TileState::Upcoming {
                            next: Some(i) == next && s.cfg.mode != Mode::Listen,
                        }
                    }
                }
            }
        };
        let label = if labels {
            Some(piano_core::note::pitch_class_name(n.midi))
        } else {
            None
        };
        draw_tile(p, r, black, state, label, app.stage.time);
    }
}

// ------------------------------------------------------------------ HUD

fn draw_floaters(app: &mut App, p: &mut Painter, dt: f32) {
    let Some(ps) = &mut app.play else { return };
    p.new_layer();
    ps.floaters.retain_mut(|f| {
        f.age += dt;
        f.age < 0.9
    });
    for f in &ps.floaters {
        let t = f.age / 0.9;
        let y = f.y - 34.0 * (1.0 - (1.0 - t).powi(3));
        let a = if t < 0.15 { t / 0.15 } else { 1.0 - ((t - 0.15) / 0.85).powi(2) };
        let size = 15.0 + 3.0 * (1.0 - t);
        let w = p.measure(Face::SemiBold, size, &f.text);
        p.shadow(
            Rect::centered(f.x, y + size * 0.6, w + 18.0, size + 8.0),
            (size + 8.0) * 0.5,
            Color::hexa(0x000000, 0.45 * a),
            8.0,
        );
        p.text(Face::SemiBold, size, f.x - w * 0.5, y, f.color.mul_alpha(a), &f.text);
    }
}

fn draw_hud(app: &mut App, p: &mut Painter, screen: Rect) {
    p.new_layer();
    let bar = Rect::new(0.0, 0.0, screen.w, HUD_H);
    p.glass(bar, 0.0, Color::hexa(0x0D0E14, 0.78), Color::hexa(0xFFFFFF, 0.0), 1.0);
    p.rect(Rect::new(0.0, HUD_H - 1.0, screen.w, 1.0), 0.0, Color::hexa(0xFFFFFF, 0.07));

    // Pause / menu.
    let finished = app.play.as_ref().unwrap().session.state == State::Finished;
    let paused = app.play.as_ref().unwrap().session.is_paused();
    let pause_icon = if paused { Icon::Play } else { Icon::Pause };
    if app
        .ui
        .icon_button(p, id("hud-pause"), Rect::new(16.0, 12.0, 40.0, 40.0), pause_icon, paused)
        && !finished
    {
        let ps = app.play.as_mut().unwrap();
        ps.session.toggle_pause();
        ps.paused_menu = ps.session.is_paused();
        app.audio.all_off();
    }
    if app
        .ui
        .icon_button(p, id("hud-restart"), Rect::new(64.0, 12.0, 40.0, 40.0), Icon::Restart, false)
        && !finished
    {
        restart(app);
        return;
    }

    let ps = app.play.as_ref().unwrap();
    let s = &ps.session;
    // Title + mode chip.
    let tx = 122.0;
    p.text_fit(Face::Serif, 22.0, tx, 9.0, screen.w * 0.28, TEXT, &s.song.title);
    let mode = s.cfg.mode.title().to_uppercase();
    let mw = p.measure(Face::SemiBold, 10.5, &mode) + 16.0;
    let chip = Rect::new(tx, 38.0, mw, 18.0);
    p.rect_border(chip, 9.0, Color::hexa(0xF2C35B, 0.12), Color::hexa(0xF2C35B, 0.45), 1.0);
    p.text_centered(Face::SemiBold, 10.5, chip, GOLD_HI, &mode);
    let tempo_txt = format!("{:.0}% tempo", s.cfg.tempo * 100.0);
    p.text(Face::Medium, 12.0, chip.right() + 10.0, 39.0, TEXT_DIM, &tempo_txt);

    // Progress.
    let pw = (screen.w * 0.3).clamp(200.0, 460.0);
    let pr = Rect::new(screen.w * 0.5 - pw * 0.5, 30.0, pw, 4.0);
    p.rect(pr, 2.0, Color::hexa(0xFFFFFF, 0.1));
    let prog = s.progress() as f32;
    p.rect_grad(Rect::new(pr.x, pr.y, pr.w * prog, pr.h), 2.0, GOLD_HI, GOLD_LO);
    p.shadow(
        Rect::centered(pr.x + pr.w * prog, pr.cy(), 6.0, 6.0),
        3.0,
        Color::hexa(0xF6C863, 0.6),
        6.0,
    );
    p.rect(Rect::centered(pr.x + pr.w * prog, pr.cy(), 8.0, 8.0), 4.0, Color::hex(0xFFF1CF));
    // Phrase ticks.
    let (a, b) = s.notes_range;
    if b > a {
        let t0 = s.note_time(a);
        let t1 = s.note_end_time(b - 1);
        for (pi, &pb) in s.song.phrases.iter().enumerate() {
            let t = pb * s.song.secs_per_beat();
            if pi == 0 || t <= t0 || t >= t1 {
                continue;
            }
            let x = pr.x + pr.w * ((t - t0) / (t1 - t0)) as f32;
            p.rect(Rect::new(x - 0.5, pr.y - 3.0, 1.0, 10.0), 0.5, Color::hexa(0xFFFFFF, 0.22));
        }
    }
    let label = match s.cfg.mode {
        Mode::Practice => format!(
            "Loop {}  ·  phrases {}–{}",
            s.loops_done + 1,
            s.cfg.phrases.map_or(1, |p| p.0 + 1),
            s.cfg.phrases.map_or(1, |p| p.1 + 1)
        ),
        Mode::Echo => format!("Phrase {} of {}", s.echo_phrase + 1, s.song.phrases.len()),
        _ => {
            let done = s.status[a..b].iter().filter(|x| **x != NoteStatus::Pending).count();
            format!("{done} / {} notes", b - a)
        }
    };
    p.text_centered(Face::Medium, 12.0, Rect::new(pr.x, 8.0, pr.w, 16.0), TEXT_DIM, &label);

    // Stats (right side).
    let mut x = screen.w - 20.0;
    let sc = &s.score;
    let stat = |p: &mut Painter, x: &mut f32, value: String, label: &str, col: Color| {
        let vw = p.measure(Face::SemiBold, 20.0, &value).max(p.measure(Face::Medium, 10.5, label));
        *x -= vw;
        p.text(Face::SemiBold, 20.0, *x, 10.0, col, &value);
        p.text(Face::Medium, 10.5, *x, 38.0, TEXT_DIM, label);
        *x -= 26.0;
    };
    // Microphone meter.
    {
        let lvl = app.audio.shared.level_db();
        let floor = app.audio.shared.floor_db();
        let mr = Rect::new(x - 40.0, 14.0, 36.0, 36.0);
        let has_mic = app.audio.has_input();
        let k = ((lvl - floor) / 40.0).clamp(0.0, 1.0);
        let col = if !has_mic {
            RED
        } else if k > 0.05 {
            GOLD_HI
        } else {
            TEXT_DIM
        };
        p.ring(mr, 3.0, k, col, Color::hexa(0xFFFFFF, 0.08));
        p.icon(Icon::Mic, Rect::centered(mr.cx(), mr.cy(), 15.0, 15.0), col);
        x = mr.x - 22.0;
    }
    match s.cfg.mode {
        Mode::Performance | Mode::Practice | Mode::PerfectRun => {
            stat(p, &mut x, format!("{:.1}%", sc.accuracy()), "ACCURACY", TEXT);
            stat(
                p,
                &mut x,
                format!("×{}", sc.combo),
                "COMBO",
                if sc.combo >= 10 { GOLD_HI } else { TEXT },
            );
            stat(p, &mut x, format!("{}", sc.points), "SCORE", GOLD_HI);
        }
        Mode::Learn | Mode::Echo => {
            stat(
                p,
                &mut x,
                format!("{}", sc.wrong),
                "WRONG",
                if sc.wrong > 0 { Color::hex(0xFF8A94) } else { TEXT },
            );
            stat(p, &mut x, format!("{}", sc.correct), "CORRECT", GREEN);
        }
        Mode::Listen => {
            let total = s.song.length_secs();
            let t = s.clock.max(0.0).min(total);
            stat(
                p,
                &mut x,
                format!(
                    "{}:{:02} / {}:{:02}",
                    t as u32 / 60,
                    t as u32 % 60,
                    total as u32 / 60,
                    total as u32 % 60
                ),
                "TIME",
                TEXT,
            );
        }
    }
    let _ = paused;
}

fn draw_center_overlays(app: &mut App, p: &mut Painter, l: &StageLayout) {
    let dt = app.ui.dt;
    p.new_layer();
    let ps = app.play.as_mut().unwrap();
    let s = &ps.session;
    let cx = l.area.cx();
    let cy = l.area.y + (l.hit_y - l.area.y) * 0.42;

    // Count-in.
    if s.state == State::CountIn {
        let first = s.note_time(s.notes_range.0);
        let beats = ((first - s.clock) / s.song.secs_per_beat()).max(0.0);
        let n = beats.ceil() as i32;
        if (1..=4).contains(&n) {
            let frac = (beats.ceil() - beats) as f32; // 0 at the start of a beat
            let scale = 1.0 + 0.35 * (1.0 - frac).powi(3);
            let a = 1.0 - frac.powi(2);
            // On a frosted disc so it reads cleanly over the tiles.
            let disc = Rect::centered(cx, cy, 168.0, 168.0);
            p.shadow(disc.translate(0.0, 10.0), 84.0, Color::hexa(0x000000, 0.45), 24.0);
            p.glass(disc, 84.0, Color::hexa(0x12131A, 0.72), Color::hexa(0xF2C35B, 0.25 + 0.35 * a), 1.0);
            p.ring(disc.shrink(6.0), 2.5, frac, GOLD_HI, Color::hexa(0xFFFFFF, 0.06));
            let size = 78.0 * scale;
            let txt = format!("{n}");
            let w = p.measure(Face::Serif, size, &txt);
            p.text(
                Face::Serif,
                size,
                cx - w * 0.5,
                cy - size * 0.68,
                Color::hexa(0xFFF1CF, 0.4 + 0.6 * a),
                &txt,
            );
            let sub = if s.cfg.mode == Mode::Listen { "Listen" } else { "Get ready" };
            p.text_centered(Face::Medium, 13.0, Rect::new(cx - 80.0, cy + 40.0, 160.0, 18.0), TEXT_DIM, sub);
        }
    }

    // Echo banners.
    if s.cfg.mode == Mode::Echo && s.state != State::Finished {
        let (txt, sub, col) = if s.state == State::EchoDemo {
            (
                "Listen…",
                "The phrase plays once. The notes are hidden when it's your turn.",
                Color::hex(0x9FB7FF),
            )
        } else {
            ("Your turn", "Play the phrase back from memory.", GOLD_HI)
        };
        let r = Rect::centered(cx, l.area.y + 58.0, 460.0, 64.0);
        p.glass(r, 18.0, Color::hexa(0x12131A, 0.7), col.mul_alpha(0.35), 1.0);
        p.text_centered(Face::Serif, 26.0, Rect::new(r.x, r.y + 6.0, r.w, 30.0), col, txt);
        p.text_centered(Face::Regular, 12.5, Rect::new(r.x, r.y + 38.0, r.w, 18.0), TEXT_DIM, sub);
    }

    // Waiting hint (Learn): a pill above the next key.
    if s.state == State::Waiting && s.cfg.mode == Mode::Learn {
        if let Some(i) = s.next_pending() {
            let midi = s.song.notes[i].midi;
            let (x, w) = app.stage.key_x(l, midi);
            let txt = format!("Play {}", note_name(midi));
            let tw = p.measure(Face::SemiBold, 14.0, &txt) + 26.0;
            let bob = (app.stage.time * 4.0).sin() * 2.0;
            // Beside the waiting tile (left if there is room), pointing at it.
            let y = l.hit_y - 44.0;
            let left = x - tw - 14.0 > l.area.x + 8.0;
            let rx = if left { x - tw - 14.0 + bob } else { x + w + 14.0 - bob };
            let r = Rect::new(rx, y - 16.0, tw, 32.0);
            p.shadow(r.translate(0.0, 6.0), 16.0, Color::hexa(0x000000, 0.5), 12.0);
            p.rect_full(
                r,
                16.0,
                Color::hex(0xFFE3A0),
                Color::hex(0xF2B544),
                Color::hexa(0xFFFFFF, 0.6),
                1.0,
                0.0,
                0.0,
            );
            p.text_centered(Face::SemiBold, 14.0, r, Color::hex(0x2A1C05), &txt);
            let (ax, icon) = if left {
                (r.right() + 7.0, Icon::Forward)
            } else {
                (r.x - 7.0, Icon::Back)
            };
            p.icon(icon, Rect::centered(ax, r.cy(), 9.0, 9.0), GOLD_HI);
        }
    }

    // Perfect Run failure.
    if let State::Failed { .. } = s.state {
        let r = Rect::centered(cx, cy, 420.0, 92.0);
        p.glass(r, 20.0, Color::hexa(0x2A0E12, 0.75), Color::hexa(0xFF5F6D, 0.45), 1.0);
        p.text_centered(
            Face::Serif,
            30.0,
            Rect::new(r.x, r.y + 12.0, r.w, 36.0),
            Color::hex(0xFF8A94),
            "Not quite",
        );
        p.text_centered(
            Face::Regular,
            13.5,
            Rect::new(r.x, r.y + 54.0, r.w, 20.0),
            TEXT_DIM,
            "Perfect Run restarts on any slip. Breathe — again.",
        );
    }

    // Generic banner.
    if let Some((txt, col, t)) = &mut ps.banner {
        *t -= dt;
        let a = (*t / 0.4).clamp(0.0, 1.0);
        let txt = txt.clone();
        let col = *col;
        if *t <= 0.0 {
            ps.banner = None;
        } else {
            let w = p.measure(Face::SemiBold, 16.0, &txt) + 40.0;
            let r = Rect::centered(cx, l.area.y + 130.0, w, 40.0);
            p.glass(r, 20.0, Color::hexa(0x12131A, 0.75 * a), col.mul_alpha(0.4 * a), a);
            p.text_centered(Face::SemiBold, 16.0, r, col.mul_alpha(a), &txt);
        }
    }

    // What the microphone hears.
    if let Some((m, t)) = ps.heard {
        let age = app.time - t;
        if age < 1.6 {
            let a = (1.0 - (age - 1.1).max(0.0) / 0.5).clamp(0.0, 1.0);
            let r = Rect::new(l.area.x + 18.0, l.keyboard.y - 52.0, 118.0, 34.0);
            p.glass(r, 17.0, Color::hexa(0x12131A, 0.7 * a), Color::hexa(0xFFFFFF, 0.1 * a), a);
            p.icon(Icon::Mic, Rect::new(r.x + 13.0, r.cy() - 7.0, 14.0, 14.0), GOLD_HI.mul_alpha(a));
            p.text_vcenter(Face::Medium, 12.5, r.x + 34.0, r, TEXT_DIM.mul_alpha(a), "Heard");
            p.text_vcenter(Face::SemiBold, 15.0, r.x + 78.0, r, TEXT.mul_alpha(a), &note_name(m));
        }
    }

    // No microphone.
    if !app.audio.has_input() && !app.headless {
        let msg = "No microphone — play with your computer keys (A W S E D F …) or click the piano";
        let w = p.measure(Face::Medium, 13.0, msg) + 36.0;
        let r = Rect::centered(cx, l.area.y + 24.0, w, 32.0);
        p.glass(r, 16.0, Color::hexa(0x2A0E12, 0.7), Color::hexa(0xFF5F6D, 0.4), 1.0);
        p.text_centered(Face::Medium, 13.0, r, Color::hex(0xFFB0B7), msg);
    }
}

// ------------------------------------------------------------------ menus

fn card(p: &mut Painter, r: Rect) {
    p.shadow(r.translate(0.0, 18.0), 26.0, Color::hexa(0x000000, 0.65), 40.0);
    p.glass(r, 26.0, Color::hexa(0x13141B, 0.82), Color::hexa(0xFFFFFF, 0.10), 1.0);
}

fn draw_pause(app: &mut App, p: &mut Painter, screen: Rect) {
    p.new_layer();
    p.rect(screen, 0.0, Color::hexa(0x000000, 0.35));
    let r = Rect::centered(screen.cx(), screen.cy(), 380.0, 360.0);
    card(p, r);
    p.text_centered(Face::Serif, 34.0, Rect::new(r.x, r.y + 26.0, r.w, 40.0), TEXT, "Paused");
    let title = app.play.as_ref().unwrap().session.song.title.clone();
    p.text_centered(Face::Regular, 13.5, Rect::new(r.x, r.y + 70.0, r.w, 20.0), TEXT_DIM, &title);
    let bw = r.w - 80.0;
    let mut y = r.y + 112.0;
    if app.ui.button(
        p,
        id("p-resume"),
        Rect::new(r.x + 40.0, y, bw, 46.0),
        ButtonStyle::Primary,
        Some(Icon::Play),
        "Resume",
    ) {
        let ps = app.play.as_mut().unwrap();
        ps.session.toggle_pause();
        ps.paused_menu = false;
    }
    y += 58.0;
    if app.ui.button(
        p,
        id("p-restart"),
        Rect::new(r.x + 40.0, y, bw, 42.0),
        ButtonStyle::Secondary,
        Some(Icon::Restart),
        "Restart",
    ) {
        restart(app);
        return;
    }
    y += 52.0;
    if app.ui.button(
        p,
        id("p-setup"),
        Rect::new(r.x + 40.0, y, bw, 42.0),
        ButtonStyle::Secondary,
        Some(Icon::Tempo),
        "Change mode or tempo",
    ) {
        app.audio.all_off();
        app.go(Screen::Setup);
    }
    y += 52.0;
    if app.ui.button(
        p,
        id("p-lib"),
        Rect::new(r.x + 40.0, y, bw, 42.0),
        ButtonStyle::Ghost,
        Some(Icon::Back),
        "Song library",
    ) {
        app.audio.all_off();
        app.go(Screen::Library);
    }
}

fn draw_results(app: &mut App, p: &mut Painter, screen: Rect) {
    let dt = app.ui.dt;
    {
        let ps = app.play.as_mut().unwrap();
        ps.results_t += dt;
        if !ps.results_saved {
            ps.results_saved = true;
            // The piece is over: let every key come to rest under the card.
            for k in app.stage.keys.iter_mut() {
                k.held = false;
                k.demo_hold = false;
                k.glow = 0.0;
            }
            ps.demo_notes.clear();
            let s = &ps.session;
            if s.cfg.mode != Mode::Listen && !ps.autoplay {
                let sc = &s.score;
                ps.new_best = app.progress.record(&s.song.id, s.cfg.mode, sc.stars(), sc.accuracy(), sc.points);
                app.save();
            }
        }
    }
    let ps = app.play.as_ref().unwrap();
    let t = ps.results_t;
    let appear = (t / 0.5).min(1.0);
    let ease = 1.0 - (1.0 - appear).powi(3);
    p.new_layer();
    p.rect(screen, 0.0, Color::hexa(0x000000, 0.45 * ease));
    let s = &ps.session;
    let sc = &s.score;
    let listen = s.cfg.mode == Mode::Listen;
    // Keep the card above the keyboard.
    let kb_top = app.stage.layout(stage_area(screen)).hit_y;
    let card_h: f32 = if listen {
        300.0
    } else {
        (kb_top - HUD_H - 24.0).clamp(420.0, 470.0)
    };
    let cy = (screen.cy() + 30.0 * (1.0 - ease))
        .min(kb_top - card_h * 0.5 - 12.0)
        .max(HUD_H + card_h * 0.5 + 8.0);
    let r = Rect::centered(screen.cx(), cy, 560.0, card_h);
    card(p, r);
    let stars = sc.stars();
    let title = if listen {
        "That was lovely"
    } else {
        match stars {
            3 => "Magnificent!",
            2 => "Well played",
            1 => "Nice work",
            _ => "Keep practising",
        }
    };
    p.text_centered(Face::Serif, 38.0, Rect::new(r.x, r.y + 24.0, r.w, 46.0), TEXT, title);
    p.text_centered(
        Face::Regular,
        14.0,
        Rect::new(r.x, r.y + 74.0, r.w, 20.0),
        TEXT_DIM,
        &format!("{}  ·  {}", s.song.title, s.cfg.mode.title()),
    );
    let mut y = r.y + 108.0;
    if !listen {
        // Stars.
        for i in 0..3 {
            let delay = 0.35 + i as f32 * 0.22;
            let k = ((t - delay) / 0.35).clamp(0.0, 1.0);
            let pop = if k < 1.0 {
                1.0 + 0.35 * (k * std::f32::consts::PI).sin()
            } else {
                1.0
            };
            let sz = 46.0 * if i == 1 { 1.2 } else { 1.0 } * pop * k.max(0.001);
            let cx = r.cx() + (i as f32 - 1.0) * 70.0;
            let cyy = y + 34.0 - if i == 1 { 8.0 } else { 0.0 };
            let earned = (i as u8) < stars;
            if earned {
                p.icon_glow(Icon::Star, Rect::centered(cx, cyy, sz, sz), GOLD_HI, 10.0);
            } else {
                p.icon(
                    Icon::Star,
                    Rect::centered(
                        cx,
                        cyy,
                        46.0 * if i == 1 { 1.2 } else { 1.0 },
                        46.0 * if i == 1 { 1.2 } else { 1.0 },
                    ),
                    Color::hexa(0xFFFFFF, 0.10),
                );
            }
        }
        y += 86.0;
        let acc = sc.accuracy() * (((t - 0.2) / 0.8).clamp(0.0, 1.0) as f64);
        p.text_centered(Face::SemiBold, 44.0, Rect::new(r.x, y, r.w, 50.0), GOLD_HI, &format!("{acc:.1}%"));
        p.text_centered(Face::Medium, 12.0, Rect::new(r.x, y + 52.0, r.w, 16.0), TEXT_DIM, "ACCURACY");
        if ps.new_best && t > 1.0 {
            let b = Rect::centered(r.cx() + 120.0, y + 20.0, 86.0, 24.0);
            p.rect_border(b, 12.0, Color::hexa(0x5FD69C, 0.15), Color::hexa(0x5FD69C, 0.6), 1.0);
            p.text_centered(Face::SemiBold, 11.0, b, GREEN, "NEW BEST");
        }
        y += 84.0;
        let items: Vec<(String, &str, Color)> = if s.cfg.mode.timed() {
            vec![
                (sc.perfect.to_string(), "Perfect", Color::hex(0xFFD978)),
                (sc.great.to_string(), "Great", Color::hex(0x8FE0B0)),
                (sc.good.to_string(), "Good", Color::hex(0x9FB7FF)),
                (sc.missed.to_string(), "Missed", TEXT_DIM),
                (sc.wrong.to_string(), "Wrong", Color::hex(0xFF8A94)),
                (sc.max_combo.to_string(), "Best combo", TEXT),
            ]
        } else {
            vec![
                (sc.correct.to_string(), "Correct", GREEN),
                (sc.wrong.to_string(), "Wrong notes", Color::hex(0xFF8A94)),
                (format!("{}:{:02}", s.real as u32 / 60, s.real as u32 % 60), "Time", TEXT),
            ]
        };
        let cw = (r.w - 60.0) / items.len() as f32;
        for (k, (v, lab, c)) in items.iter().enumerate() {
            let cell = Rect::new(r.x + 30.0 + k as f32 * cw, y, cw, 50.0);
            p.text_centered(Face::SemiBold, 22.0, Rect::new(cell.x, cell.y, cell.w, 26.0), *c, v);
            p.text_centered(Face::Medium, 11.0, Rect::new(cell.x, cell.y + 30.0, cell.w, 14.0), TEXT_DIM, lab);
        }
        y += 74.0;
    } else {
        p.text_centered(
            Face::Regular,
            14.0,
            Rect::new(r.x + 40.0, y + 10.0, r.w - 80.0, 20.0),
            TEXT_DIM,
            "Ready to try it yourself? Start with Learn — it waits for you.",
        );
        y += 60.0;
    }
    let mode = s.cfg.mode;
    let bw = (r.w - 80.0 - 24.0) / 3.0;
    let bx = r.x + 40.0;
    let next_mode = match mode {
        Mode::Listen => Mode::Learn,
        Mode::Learn => Mode::Practice,
        Mode::Practice => Mode::Performance,
        Mode::Echo => Mode::Learn,
        Mode::Performance => Mode::PerfectRun,
        Mode::PerfectRun => Mode::Performance,
    };
    if app.ui.button(
        p,
        id("r-again"),
        Rect::new(bx, y, bw, 46.0),
        ButtonStyle::Secondary,
        Some(Icon::Restart),
        "Again",
    ) {
        restart(app);
        return;
    }
    if app.ui.button(
        p,
        id("r-next"),
        Rect::new(bx + bw + 12.0, y, bw, 46.0),
        ButtonStyle::Primary,
        Some(Icon::Forward),
        next_mode.title(),
    ) {
        app.setup.song = app.play.as_ref().map_or(app.setup.song, |p| p.song_idx);
        app.setup.mode = next_mode;
        app.setup.tempo = if next_mode == Mode::Practice { 0.7 } else { 1.0 };
        app.start_session();
        return;
    }
    if app.ui.button(
        p,
        id("r-lib"),
        Rect::new(bx + (bw + 12.0) * 2.0, y, bw, 46.0),
        ButtonStyle::Ghost,
        Some(Icon::Back),
        "Library",
    ) {
        app.go(Screen::Library);
    }
    if app.ui.input.key(Key::Enter) {
        restart(app);
    }
    if app.ui.input.key(Key::Escape) {
        app.go(Screen::Setup);
    }
}
