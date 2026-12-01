//! Free play: whatever you play lights up, rises as a glowing ribbon, and is
//! named in a big readout with a tuner.

use crate::app::{App, Screen};
use crate::gfx::paint::{Color, Icon, Painter, Rect, Target};
use crate::gfx::text::Face;
use crate::ui::theme::*;
use crate::ui::{id, ButtonStyle, Key};
use piano_core::note::{midi_to_freq, note_name, octave, pitch_class_name, solfege_name};

pub fn draw(app: &mut App, p: &mut Painter) {
    let dt = app.ui.dt;
    if app.ui.input.key(Key::Escape) {
        app.go(Screen::Library);
        return;
    }
    app.audio.set_expected(None);
    app.audio.set_muted(app.time < app.mic_mute_until);
    let screen = p.screen();
    let area = super::play::stage_area(screen);
    let held: Vec<u8> = (0..128u8).filter(|&m| app.stage.keys[m as usize].held).collect();
    let l = app.stage.layout(area);
    app.stage.set_floor(&l);
    app.stage.ambient(&l, dt);
    for m in held {
        app.stage.smoulder(&l, m, dt);
    }
    app.stage.update(dt);
    let l = app.stage.layout(area);
    p.bg.hit_y = l.hit_y;
    p.bg.warmth = app.stage.warmth;

    // Ribbons rising from the keys.
    app.stage.draw_guides(p, &l);
    p.set_target(Target::Scene);
    p.new_layer();
    let speed = 170.0;
    let now = app.stage.time;
    for &(m, start, end) in &app.stage.ribbons {
        let (x, w) = app.stage.key_x(&l, m);
        let bottom = l.hit_y - end.map_or(0.0, |e| (now - e) * speed);
        let top = l.hit_y - (now - start) * speed;
        if bottom < l.area.y {
            continue;
        }
        let top = top.max(l.area.y - 20.0);
        let r = Rect::new(x + w * 0.12, top, w * 0.76, (bottom - top).max(2.0));
        let fade = ((bottom - l.area.y) / 200.0).clamp(0.0, 1.0);
        let black = piano_core::note::is_black(m);
        let (c0, c1) = crate::scene::tile_colors(black);
        p.glow(r.shrink(1.0), (w * 0.2).min(6.0), c1.intensity(0.6 * fade), 12.0, 0.4);
        p.rect_full(
            r,
            (w * 0.25).min(7.0),
            c0.intensity(1.2).mul_alpha(fade),
            c1.intensity(1.1).mul_alpha(fade),
            Color::hex(0xFFF1CF).intensity(1.2).mul_alpha(fade),
            1.0,
            0.0,
            0.0,
        );
    }
    app.stage.draw_hit_line(p, &l);
    app.stage.draw_keyboard(p, &l);
    p.set_target(Target::Scene);
    p.new_layer();
    app.stage.draw_particles(p);

    // ---------------- UI ----------------
    p.set_target(Target::Ui);
    p.new_layer();
    let bar = Rect::new(0.0, 0.0, screen.w, super::play::HUD_H);
    p.glass(bar, 0.0, Color::hexa(0x0D0E14, 0.78), Color::hexa(0xFFFFFF, 0.0), 1.0);
    p.rect(Rect::new(0.0, bar.h - 1.0, screen.w, 1.0), 0.0, Color::hexa(0xFFFFFF, 0.07));
    if app.ui.button(
        p,
        id("fp-back"),
        Rect::new(16.0, 12.0, 110.0, 40.0),
        ButtonStyle::Ghost,
        Some(Icon::Back),
        "Library",
    ) {
        app.go(Screen::Library);
    }
    p.text(Face::Serif, 22.0, 140.0, 17.0, TEXT, "Free Play");
    let hint = if app.audio.has_input() {
        "Play anything — I'm listening"
    } else {
        "Use your computer keys A W S E D F G … or click the piano"
    };
    p.text(Face::Regular, 13.0, 260.0, 23.0, TEXT_DIM, hint);
    // Zoom toggle.
    let full = app.stage.target_w > 50.0;
    let mut sel = if full { 0 } else { 1 };
    if app.ui.segmented(
        p,
        id("fp-zoom"),
        Rect::new(screen.w - 260.0, 14.0, 240.0, 36.0),
        &["88 keys", "C3 – C6"],
        &mut sel,
    ) {
        if sel == 0 {
            app.stage.focus_full(false);
        } else {
            app.stage.focus_range(48, 84, false);
        }
    }

    // Big readout.
    let live = app.audio.shared.best();
    let cy = l.area.y + (l.hit_y - l.area.y) * 0.38;
    let current = app.free.current.filter(|(_, t)| app.time - t < 3.0).map(|(m, _)| m);
    if let Some(m) = current.or(live.map(|b| b.0)) {
        let name = pitch_class_name(m);
        let oct = octave(m).to_string();
        let size = 120.0;
        let nw = p.measure(Face::Serif, size, name);
        let ow = p.measure(Face::Serif, size * 0.45, &oct);
        let x = screen.cx() - (nw + ow) * 0.5;
        // Frosted backdrop so rising ribbons never cover the readout.
        let back = Rect::centered(screen.cx(), cy + 10.0, 380.0, 250.0);
        p.glass(back, 28.0, Color::hexa(0x101119, 0.62), Color::hexa(0xFFFFFF, 0.06), 1.0);
        p.text(Face::Serif, size, x, cy - size * 0.75, Color::hex(0xFFF1CF), name);
        p.text(Face::Serif, size * 0.45, x + nw + 4.0, cy - size * 0.05, GOLD_HI, &oct);
        let sub = format!("{}  ·  {:.1} Hz", solfege_name(m), midi_to_freq(m as f32) * app.settings.a4 / 440.0);
        p.text_centered(
            Face::Medium,
            14.0,
            Rect::new(screen.cx() - 150.0, cy + size * 0.4, 300.0, 18.0),
            TEXT_DIM,
            &sub,
        );

        // Tuner.
        let tr = Rect::centered(screen.cx(), cy + size * 0.4 + 46.0, 300.0, 26.0);
        p.rect(Rect::new(tr.x, tr.cy() - 1.0, tr.w, 2.0), 1.0, Color::hexa(0xFFFFFF, 0.12));
        for i in -5..=5 {
            let x = tr.cx() + i as f32 * tr.w / 10.0;
            let hgt = if i == 0 {
                16.0
            } else if i % 5 == 0 {
                10.0
            } else {
                6.0
            };
            p.rect(
                Rect::new(x - 0.5, tr.cy() - hgt * 0.5, 1.0, hgt),
                0.5,
                Color::hexa(0xFFFFFF, if i == 0 { 0.5 } else { 0.18 }),
            );
        }
        let cents = live.filter(|b| b.0 == m).map(|b| b.1).unwrap_or(0.0);
        let cv = app.ui.anim(id("cents"), cents, 10.0).clamp(-50.0, 50.0);
        let nx = tr.cx() + cv / 50.0 * tr.w * 0.5;
        let good = cv.abs() < 8.0;
        let nc = if good { GREEN } else { GOLD_HI };
        p.rect(Rect::centered(nx, tr.cy(), 4.0, 22.0), 2.0, nc);
        p.text_centered(
            Face::Medium,
            12.0,
            Rect::new(tr.x, tr.bottom() + 6.0, tr.w, 16.0),
            TEXT_DIM,
            &format!("{:+.0} cents", cv),
        );
    } else {
        p.text_centered(
            Face::Serif,
            40.0,
            Rect::new(0.0, cy - 40.0, screen.w, 50.0),
            Color::hexa(0xFFFFFF, 0.25),
            "Play a note",
        );
        p.text_centered(
            Face::Regular,
            14.0,
            Rect::new(0.0, cy + 16.0, screen.w, 20.0),
            TEXT_FAINT,
            "Its name appears here with a tuner, and it rises from the keyboard in gold.",
        );
    }

    // Recent notes trail.
    let recent: Vec<u8> = app.free.recent.iter().map(|r| r.0).collect();
    if !recent.is_empty() {
        let chip_w = 52.0;
        let total = recent.len() as f32 * (chip_w + 8.0) - 8.0;
        let mut x = screen.cx() - total * 0.5;
        let y = l.area.y + 26.0;
        for (i, m) in recent.iter().enumerate() {
            let a = 0.35 + 0.65 * (i + 1) as f32 / recent.len() as f32;
            let r = Rect::new(x, y, chip_w, 30.0);
            p.rect_border(r, 15.0, Color::hexa(0xFFFFFF, 0.05 * a), Color::hexa(0xF2C35B, 0.3 * a), 1.0);
            p.text_centered(Face::Medium, 13.0, r, TEXT.mul_alpha(a), &note_name(*m));
            x += chip_w + 8.0;
        }
    }
}
