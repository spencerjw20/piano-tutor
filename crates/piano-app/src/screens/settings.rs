//! Settings: audio devices, piano sound, microphone sensitivity, display.

use crate::app::{App, Calibration, Screen};
use crate::gfx::paint::{Color, Icon, Painter, Rect, Target};
use crate::gfx::text::Face;
use crate::settings::LabelStyle;
use crate::ui::theme::*;
use crate::ui::{id, ButtonStyle, Key};
use piano_core::note::note_name;

fn section(p: &mut Painter, r: Rect, icon: Icon, title: &str) -> f32 {
    p.shadow(r.translate(0.0, 10.0).shrink(6.0), 20.0, Color::hexa(0x000000, 0.4), 20.0);
    p.glass(r, 20.0, Color::hexa(0x12131B, 0.66), Color::hexa(0xFFFFFF, 0.07), 1.0);
    p.icon(icon, Rect::new(r.x + 24.0, r.y + 24.0, 16.0, 16.0), GOLD_HI);
    p.text(Face::SemiBold, 15.0, r.x + 50.0, r.y + 22.0, TEXT, title);
    r.y + 64.0
}

fn row_label(p: &mut Painter, x: f32, y: f32, label: &str, sub: &str) {
    p.text(Face::Medium, 14.0, x, y, TEXT, label);
    if !sub.is_empty() {
        p.text(Face::Regular, 12.0, x, y + 19.0, TEXT_DIM, sub);
    }
}

pub fn draw(app: &mut App, p: &mut Painter) {
    super::library::draw_ambient(app, p);
    p.set_target(Target::Ui);
    p.new_layer();
    super::library::draw_topbar(app, p, true);
    let back_to = if app.set.return_to == Screen::Settings || app.set.return_to == Screen::Play {
        Screen::Library
    } else {
        app.set.return_to
    };
    if app.ui.input.key(Key::Escape) && !app.ui.popup_open() {
        app.save();
        app.go(back_to);
        return;
    }
    let w = p.width;
    let h = p.height;
    if app.ui.button(
        p,
        id("set-back"),
        Rect::new(28.0, 96.0, 110.0, 40.0),
        ButtonStyle::Ghost,
        Some(Icon::Back),
        "Back",
    ) {
        app.save();
        app.go(back_to);
        return;
    }
    p.text(Face::Serif, 40.0, 40.0, 140.0, TEXT, "Settings");

    let top = 204.0;
    let gap = 24.0;
    let col_w = ((w - 80.0 - gap) / 2.0).min(640.0);
    let x0 = (w - (col_w * 2.0 + gap)) * 0.5;
    let x1 = x0 + col_w + gap;
    let mut dirty = false;

    // ---------------- Audio ----------------
    let ar = Rect::new(x0, top, col_w, 300.0);
    let mut y = section(p, ar, Icon::Speaker, "Sound");
    let lx = ar.x + 24.0;
    let cx = ar.x + col_w * 0.42;
    let cw = ar.right() - 24.0 - cx;

    row_label(p, lx, y, "Microphone", "Point it at your piano");
    let mut inputs = vec!["System default".to_string()];
    inputs.extend(app.set.devices.inputs.iter().cloned());
    let mut sel = inputs.iter().position(|d| *d == app.settings.input_device).unwrap_or(0);
    if app
        .ui
        .dropdown(p, id("in-dev"), Rect::new(cx, y - 4.0, cw, 36.0), &inputs, &mut sel)
    {
        app.settings.input_device = if sel == 0 { String::new() } else { inputs[sel].clone() };
        let d = app.settings.input_device.clone();
        app.audio.start_input(&d);
        dirty = true;
    }
    y += 54.0;
    row_label(p, lx, y, "Speakers", "Where the piano plays");
    let mut outputs = vec!["System default".to_string()];
    outputs.extend(app.set.devices.outputs.iter().cloned());
    let mut sel = outputs.iter().position(|d| *d == app.settings.output_device).unwrap_or(0);
    if app
        .ui
        .dropdown(p, id("out-dev"), Rect::new(cx, y - 4.0, cw, 36.0), &outputs, &mut sel)
    {
        app.settings.output_device = if sel == 0 { String::new() } else { outputs[sel].clone() };
        let d = app.settings.output_device.clone();
        app.audio.start_output(&d);
        dirty = true;
    }
    y += 54.0;
    row_label(p, lx, y, "Piano sound", "");
    let names: Vec<String> = app.banks.iter().map(|b| b.name.clone()).collect();
    let mut sel = app.banks.iter().position(|b| b.id == app.settings.piano_sound).unwrap_or(0);
    if app.ui.dropdown(p, id("bank"), Rect::new(cx, y - 4.0, cw, 36.0), &names, &mut sel) {
        app.settings.piano_sound = app.banks[sel].id.clone();
        let b = app.settings.piano_sound.clone();
        app.load_bank(&b);
        dirty = true;
    }
    if let Some(b) = app.banks.get(sel) {
        p.text_fit(Face::Regular, 12.0, lx, y + 19.0, cx - lx - 12.0, TEXT_DIM, &b.description);
    }
    y += 54.0;
    row_label(p, lx, y, "Volume", "");
    let mut v = app.settings.volume;
    if app
        .ui
        .slider(p, id("vol"), Rect::new(cx + 8.0, y - 2.0, cw - 60.0, 24.0), &mut v, 0.0, 1.0)
    {
        app.settings.volume = v;
        app.audio.set_volume(v);
        dirty = true;
    }
    p.text_right(Face::Medium, 13.0, ar.right() - 24.0, y, TEXT_DIM, &format!("{:.0}%", v * 100.0));
    let tb = Rect::new(cx + cw - 40.0 - 120.0, y + 30.0, 0.0, 0.0);
    let _ = tb;

    // ---------------- Detection ----------------
    let dr = Rect::new(x0, ar.bottom() + gap, col_w, 356.0);
    let mut y = section(p, dr, Icon::Mic, "Listening");
    let lx = dr.x + 24.0;
    // Live meter.
    let lvl = app.audio.shared.level_db();
    let floor = app.audio.shared.floor_db();
    row_label(
        p,
        lx,
        y,
        "Input level",
        if app.audio.has_input() {
            &app.audio.input_name
        } else {
            "No microphone connected"
        },
    );
    let mr = Rect::new(cx, y + 2.0, cw, 12.0);
    p.rect(mr, 6.0, Color::hexa(0xFFFFFF, 0.08));
    let to_x = |db: f32| ((db + 90.0) / 90.0).clamp(0.0, 1.0);
    let lv = app.ui.anim(id("meter"), to_x(lvl), 18.0);
    p.rect_grad(
        Rect::new(mr.x, mr.y, mr.w * lv, mr.h),
        6.0,
        Color::hex(0x5FD69C),
        Color::hex(0x3FB57C),
    );
    let gx = mr.x + mr.w * to_x(app.settings.gate_db);
    p.rect(Rect::new(gx - 1.0, mr.y - 4.0, 2.0, mr.h + 8.0), 1.0, GOLD_HI);
    let fx = mr.x + mr.w * to_x(floor);
    p.rect(Rect::new(fx - 0.5, mr.y - 2.0, 1.0, mr.h + 4.0), 0.5, Color::hexa(0xFFFFFF, 0.35));
    p.text(
        Face::Regular,
        11.5,
        mr.x,
        mr.bottom() + 6.0,
        TEXT_FAINT,
        &format!("{:.0} dB  ·  gold line = sensitivity", lvl.max(-99.0)),
    );
    y += 58.0;
    row_label(p, lx, y, "Sensitivity", "Lower picks up softer playing");
    let mut g = app.settings.gate_db;
    if app
        .ui
        .slider(p, id("gate"), Rect::new(cx + 8.0, y - 2.0, cw - 60.0, 24.0), &mut g, -85.0, -35.0)
    {
        app.settings.gate_db = g.round();
        app.audio.set_gate(app.settings.gate_db);
        dirty = true;
    }
    p.text_right(
        Face::Medium,
        13.0,
        dr.right() - 24.0,
        y,
        TEXT_DIM,
        &format!("{:.0} dB", app.settings.gate_db),
    );
    y += 52.0;
    // Calibration.
    let calibrating = app.set.calibration.is_some();
    let cal_label = if calibrating { "Measuring room…" } else { "Calibrate" };
    if app.ui.button(
        p,
        id("calib"),
        Rect::new(lx, y - 4.0, 150.0, 40.0),
        ButtonStyle::Secondary,
        Some(Icon::Mic),
        cal_label,
    ) && !calibrating
    {
        app.set.calibration = Some(Calibration {
            t: 0.0,
            samples: Vec::new(),
        });
    }
    let txt = "Stay quiet for two seconds: the sensitivity is set just above your room's noise.";
    p.text_wrapped(Face::Regular, 12.0, lx + 168.0, y, dr.right() - lx - 192.0, 2.0, TEXT_DIM, txt);
    if let Some(c) = &mut app.set.calibration {
        c.t += app.ui.dt;
        c.samples.push(lvl);
        let k = (c.t / 2.0).min(1.0);
        p.rect(Rect::new(lx, y + 40.0, 150.0 * k, 3.0), 1.5, GOLD_HI);
        if c.t >= 2.0 {
            let mut s = c.samples.clone();
            s.sort_by(|a, b| a.total_cmp(b));
            let noise = s[(s.len() as f32 * 0.9) as usize % s.len().max(1)];
            app.settings.gate_db = (noise + 8.0).clamp(-85.0, -35.0).round();
            app.audio.set_gate(app.settings.gate_db);
            app.set.calibration = None;
            let msg = format!("Sensitivity set to {:.0} dB", app.settings.gate_db);
            app.toast(msg);
            dirty = true;
        }
    }
    y += 62.0;
    row_label(p, lx, y, "Tuning (A4)", "Match an older or detuned piano");
    let mut a4 = app.settings.a4;
    if app
        .ui
        .slider(p, id("a4"), Rect::new(cx + 8.0, y - 2.0, cw - 76.0, 24.0), &mut a4, 430.0, 450.0)
    {
        app.settings.a4 = (a4 * 2.0).round() / 2.0;
        app.audio.set_a4(app.settings.a4);
        dirty = true;
    }
    p.text_right(
        Face::Medium,
        13.0,
        dr.right() - 24.0,
        y,
        TEXT_DIM,
        &format!("{:.1} Hz", app.settings.a4),
    );
    y += 52.0;
    row_label(p, lx, y, "Timing offset", "If hits feel late, raise this");
    let mut lat = app.settings.latency_ms;
    if app
        .ui
        .slider(p, id("lat"), Rect::new(cx + 8.0, y - 2.0, cw - 76.0, 24.0), &mut lat, -100.0, 150.0)
    {
        app.settings.latency_ms = (lat / 5.0).round() * 5.0;
        dirty = true;
    }
    p.text_right(
        Face::Medium,
        13.0,
        dr.right() - 24.0,
        y,
        TEXT_DIM,
        &format!("{:+.0} ms", app.settings.latency_ms),
    );

    // ---------------- Display ----------------
    let vr = Rect::new(x1, top, col_w, 358.0);
    let mut y = section(p, vr, Icon::Keys, "Display");
    let lx = vr.x + 24.0;
    let cx = vr.x + col_w * 0.42;
    let cw = vr.right() - 24.0 - cx;
    row_label(p, lx, y, "Key labels", "Shown on every white key");
    let opts: Vec<&str> = LabelStyle::ALL.iter().map(|l| l.label()).collect();
    let mut sel = LabelStyle::ALL.iter().position(|l| *l == app.settings.labels).unwrap_or(1);
    if app.ui.segmented(p, id("labels"), Rect::new(cx, y - 6.0, cw, 34.0), &opts, &mut sel) {
        app.settings.labels = LabelStyle::ALL[sel];
        app.stage.labels = app.settings.labels;
        dirty = true;
    }
    y += 54.0;
    row_label(p, lx, y, "Note names on tiles", "");
    let mut v = app.settings.tile_labels;
    if app
        .ui
        .toggle(p, id("tile-labels"), Rect::new(vr.right() - 84.0, y - 4.0, 60.0, 26.0), &mut v)
    {
        app.settings.tile_labels = v;
        dirty = true;
    }
    y += 46.0;
    row_label(p, lx, y, "Sparks and embers", "");
    let mut v = app.settings.particles;
    if app
        .ui
        .toggle(p, id("particles"), Rect::new(vr.right() - 84.0, y - 4.0, 60.0, 26.0), &mut v)
    {
        app.settings.particles = v;
        app.stage.particles_on = v;
        dirty = true;
    }
    y += 46.0;
    row_label(p, lx, y, "Glow", "");
    let mut b = app.settings.bloom;
    if app
        .ui
        .slider(p, id("bloom"), Rect::new(cx + 8.0, y - 2.0, cw - 60.0, 24.0), &mut b, 0.0, 1.6)
    {
        app.settings.bloom = b;
        dirty = true;
    }
    p.text_right(
        Face::Medium,
        13.0,
        vr.right() - 24.0,
        y,
        TEXT_DIM,
        &format!("{:.0}%", b / 1.6 * 100.0),
    );
    y += 46.0;
    row_label(p, lx, y, "Keyboard while playing", "");
    let mut sel = if app.settings.full_keyboard { 1 } else { 0 };
    if app.ui.segmented(
        p,
        id("kb-view"),
        Rect::new(cx, y - 6.0, cw, 34.0),
        &["Zoom to song", "All 88 keys"],
        &mut sel,
    ) {
        app.settings.full_keyboard = sel == 1;
        dirty = true;
    }
    y += 46.0;
    row_label(p, lx, y, "Full screen", "F11");
    let mut v = app.settings.fullscreen;
    if app
        .ui
        .toggle(p, id("fullscreen"), Rect::new(vr.right() - 84.0, y - 4.0, 60.0, 26.0), &mut v)
    {
        app.settings.fullscreen = v;
        app.want_fullscreen = Some(v);
        dirty = true;
    }

    // ---------------- Test & about ----------------
    let tr = Rect::new(x1, vr.bottom() + gap, col_w, 298.0);
    let mut y = section(p, tr, Icon::Note, "Try it");
    let lx = tr.x + 24.0;
    let live = app.audio.shared.best();
    let big = Rect::new(lx, y - 6.0, 140.0, 90.0);
    p.rect_border(big, 16.0, Color::hexa(0xFFFFFF, 0.04), Color::hexa(0xFFFFFF, 0.08), 1.0);
    match live {
        Some((m, cents, _)) => {
            p.text_centered(
                Face::Serif,
                46.0,
                Rect::new(big.x, big.y + 8.0, big.w, 56.0),
                Color::hex(0xFFF1CF),
                &note_name(m),
            );
            p.text_centered(
                Face::Medium,
                12.0,
                Rect::new(big.x, big.bottom() - 24.0, big.w, 16.0),
                TEXT_DIM,
                &format!("{cents:+.0} cents"),
            );
        }
        None => {
            p.text_centered(Face::Regular, 13.0, big, TEXT_FAINT, "Play a note…");
        }
    }
    p.text_wrapped(
        Face::Regular,
        13.0,
        big.right() + 20.0,
        y,
        tr.right() - big.right() - 44.0,
        3.0,
        TEXT_DIM,
        "Play a few notes on your piano. The name should match the key you pressed. If nothing shows, lower the sensitivity or move the microphone closer.",
    );
    y += 112.0;
    p.text(Face::SemiBold, 10.5, lx, y, TEXT_FAINT, "CREDITS");
    y += 20.0;
    let credits = [
        "Concert Grand — Salamander Grand Piano V3 by Alexander Holm (CC-BY 3.0)",
        "Living Room Upright — Upright Piano KW by FreePats (CC0)",
        "Studio Steinway — University of Iowa Electronic Music Studios",
        "Inter typeface by Rasmus Andersson · DM Serif Display by Colophon (OFL)",
    ];
    for c in credits {
        p.text_fit(Face::Regular, 12.0, lx, y, tr.w - 48.0, TEXT_DIM, c);
        y += 20.0;
    }
    let _ = h;
    if dirty {
        app.save();
    }
}
