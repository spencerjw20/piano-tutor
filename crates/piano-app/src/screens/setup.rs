//! Song details and mode selection.

use crate::app::{App, Screen};
use crate::gfx::paint::{Color, Icon, Painter, Rect, Target};
use crate::gfx::text::Face;
use crate::ui::theme::*;
use crate::ui::{id, ButtonStyle, Key};
use piano_core::game::session::Mode;
use piano_core::note::{is_black, key_geom, note_name, white_index};

fn mode_icon(m: Mode) -> Icon {
    match m {
        Mode::Learn => Icon::Learn,
        Mode::PerfectRun => Icon::Diamond,
        Mode::Performance => Icon::Target,
        Mode::Practice => Icon::Loop,
        Mode::Listen => Icon::Listen,
        Mode::Echo => Icon::Echo,
    }
}

pub fn draw(app: &mut App, p: &mut Painter) {
    super::library::draw_ambient(app, p);
    p.set_target(Target::Ui);
    p.new_layer();
    super::library::draw_topbar(app, p, true);
    if app.ui.input.key(Key::Escape) {
        app.go(Screen::Library);
        return;
    }
    if app.ui.input.key(Key::Enter) {
        app.start_session();
        return;
    }
    let w = p.width;
    let h = p.height;
    let song = app.songs[app.setup.song].clone();
    let accent = category_color(song.category);

    // Back.
    if app.ui.button(
        p,
        id("setup-back"),
        Rect::new(28.0, 96.0, 118.0, 40.0),
        ButtonStyle::Ghost,
        Some(Icon::Back),
        "Library",
    ) {
        app.go(Screen::Library);
        return;
    }

    // ---------------- left: song details ----------------
    // Centre the content vertically on tall windows.
    let top = (150.0 + ((h - 900.0) * 0.5).max(0.0)).min(260.0);
    let left = Rect::new(36.0, top, (w * 0.36).clamp(380.0, 560.0), h - top - 30.0);
    let chip_txt = song.category.label().to_uppercase();
    let cw = p.measure(Face::SemiBold, 11.0, &chip_txt) + 22.0;
    let chip = Rect::new(left.x, left.y, cw, 24.0);
    p.rect_border(chip, 12.0, accent.alpha(0.14), accent.alpha(0.5), 1.0);
    p.text_centered(Face::SemiBold, 11.0, chip, accent, &chip_txt);
    let th = p.text_wrapped(Face::Serif, 52.0, left.x, left.y + 36.0, left.w, -6.0, TEXT, &song.title);
    let mut y = left.y + 40.0 + th;
    p.text(Face::Regular, 17.0, left.x, y, TEXT_DIM, &song.composer);
    y += 44.0;

    // Facts grid.
    let (lo, hi) = song.range();
    let secs = song.length_secs() as u32;
    let facts = [
        ("KEY", song.key.clone()),
        ("TIME", format!("{}/{}", song.time_sig.0, song.time_sig.1)),
        ("TEMPO", format!("{:.0} BPM", song.tempo)),
        ("LENGTH", format!("{}:{:02}", secs / 60, secs % 60)),
        ("NOTES", song.notes.len().to_string()),
        ("RANGE", format!("{} – {}", note_name(lo), note_name(hi))),
    ];
    let fw = left.w / 3.0;
    for (i, (k, v)) in facts.iter().enumerate() {
        let fx = left.x + (i % 3) as f32 * fw;
        let fy = y + (i / 3) as f32 * 58.0;
        p.text(Face::SemiBold, 10.5, fx, fy, TEXT_FAINT, k);
        p.text(Face::Medium, 17.0, fx, fy + 18.0, TEXT, v);
    }
    y += 128.0;
    // Difficulty.
    p.text(Face::SemiBold, 10.5, left.x, y, TEXT_FAINT, "DIFFICULTY");
    for i in 0..5u8 {
        let on = i < song.difficulty;
        p.rect(
            Rect::new(left.x + 90.0 + i as f32 * 16.0, y + 1.0, 10.0, 10.0),
            5.0,
            if on { GOLD_HI } else { Color::hexa(0xFFFFFF, 0.12) },
        );
    }
    y += 34.0;

    // Mini keyboard showing the notes this song uses.
    let kb = Rect::new(left.x, y, left.w, 70.0);
    draw_mini_keyboard(p, kb, &song);
    y += 96.0;

    // Personal bests.
    p.text(Face::SemiBold, 10.5, left.x, y, TEXT_FAINT, "YOUR BEST");
    y += 22.0;
    let mut any = false;
    for m in Mode::ALL {
        if let Some(b) = app.progress.get(&song.id, m) {
            if y > h - 40.0 {
                break;
            }
            any = true;
            p.text(Face::Medium, 13.5, left.x, y, TEXT, m.title());
            for i in 0..3 {
                let c = if (i as u8) < b.stars {
                    GOLD_HI
                } else {
                    Color::hexa(0xFFFFFF, 0.12)
                };
                p.icon(Icon::Star, Rect::new(left.x + 130.0 + i as f32 * 16.0, y + 2.0, 13.0, 13.0), c);
            }
            p.text(
                Face::Regular,
                13.0,
                left.x + 190.0,
                y,
                TEXT_DIM,
                &format!("{:.1}%  ·  {} plays", b.accuracy, b.plays),
            );
            y += 24.0;
        }
    }
    if !any {
        p.text(
            Face::Regular,
            13.5,
            left.x,
            y,
            TEXT_DIM,
            "Not played yet. Try Listen first, then Learn.",
        );
    }

    // ---------------- right: modes ----------------
    let right = Rect::new(left.right() + 48.0, top, w - left.right() - 84.0, h - top - 30.0);
    p.text(Face::Serif, 30.0, right.x, right.y - 8.0, TEXT, "How would you like to play?");
    let grid_y = right.y + 44.0;
    let cols = if right.w > 760.0 { 3 } else { 2 };
    let gap = 14.0;
    let mw = (right.w - gap * (cols as f32 - 1.0)) / cols as f32;
    // Mode cards grow with the window so large screens aren't half empty.
    let mh = ((h - top - 400.0) / 2.6).clamp(128.0, 190.0);
    for (i, m) in Mode::ALL.iter().enumerate() {
        let r = Rect::new(
            right.x + (i % cols) as f32 * (mw + gap),
            grid_y + (i / cols) as f32 * (mh + gap),
            mw,
            mh,
        );
        let key = id(("mode", i));
        let (hov, clicked) = app.ui.interact(key, r);
        let sel = app.setup.mode == *m;
        let hv = app.ui.anim(key, if hov { 1.0 } else { 0.0 }, 14.0);
        let sv = app.ui.anim(key ^ 1, if sel { 1.0 } else { 0.0 }, 12.0);
        if clicked {
            app.setup.mode = *m;
            if *m == Mode::Practice && app.setup.tempo >= 0.999 {
                app.setup.tempo = 0.7;
            }
        }
        p.shadow(r.translate(0.0, 8.0).shrink(6.0), 18.0, Color::hexa(0x000000, 0.4), 16.0);
        p.glass(
            r,
            18.0,
            Color::hexa(0x15161F, 0.6 + 0.1 * hv),
            Color::hexa(0xFFFFFF, 0.07 + 0.06 * hv).lerp(Color::hexa(0xF2C35B, 0.75), sv),
            1.0,
        );
        if sv > 0.01 {
            p.rect_full(
                r,
                18.0,
                Color::hexa(0xF2C35B, 0.07 * sv),
                Color::hexa(0xF2C35B, 0.02 * sv),
                Color::hexa(0xF2C35B, 0.0),
                0.0,
                16.0,
                0.35 * sv,
            );
        }
        let ic = Rect::new(r.x + 18.0, r.y + 18.0, 38.0, 38.0);
        p.rect_full(
            ic,
            19.0,
            Color::hexa(0xFFFFFF, 0.06).lerp(Color::hex(0xFFE3A0), sv),
            Color::hexa(0xFFFFFF, 0.04).lerp(Color::hex(0xD9962A), sv),
            Color::hexa(0xFFFFFF, 0.12).lerp(Color::hexa(0xFFFFFF, 0.5), sv),
            1.0,
            0.0,
            0.0,
        );
        p.icon(
            mode_icon(*m),
            Rect::centered(ic.cx(), ic.cy(), 17.0, 17.0),
            TEXT.lerp(Color::hex(0x2A1C05), sv),
        );
        p.text(
            Face::SemiBold,
            16.0,
            ic.right() + 14.0,
            r.y + 27.0,
            if sel { Color::hex(0xFFE7B0) } else { TEXT },
            m.title(),
        );
        p.text_wrapped(Face::Regular, 12.5, r.x + 18.0, r.y + 68.0, r.w - 36.0, 2.0, TEXT_DIM, m.tagline());
    }
    let rows = Mode::ALL.len().div_ceil(cols);
    let mut oy = grid_y + rows as f32 * (mh + gap) + 14.0;

    // ---------------- options ----------------
    let opt = Rect::new(right.x, oy, right.w, (h - oy - 34.0).clamp(150.0, 210.0));
    p.glass(opt, 18.0, Color::hexa(0x11121A, 0.55), Color::hexa(0xFFFFFF, 0.06), 1.0);
    oy = opt.y + 22.0;
    let lx = opt.x + 24.0;
    let mode = app.setup.mode;
    // Tempo.
    if mode != Mode::Echo {
        p.icon(Icon::Tempo, Rect::new(lx, oy + 1.0, 15.0, 15.0), TEXT_DIM);
        p.text(Face::Medium, 14.0, lx + 24.0, oy, TEXT, "Tempo");
        let bpm = song.tempo * app.setup.tempo as f64;
        p.text(
            Face::Regular,
            13.0,
            lx + 24.0,
            oy + 20.0,
            TEXT_DIM,
            &format!("{:.0}%  ·  {:.0} BPM", app.setup.tempo * 100.0, bpm),
        );
        let sr = Rect::new(lx + 190.0, oy + 4.0, (opt.w - 260.0).min(360.0), 26.0);
        let mut t = app.setup.tempo;
        if app.ui.slider(p, id("tempo"), sr, &mut t, 0.25, 1.5) {
            app.setup.tempo = (t * 20.0).round() / 20.0;
        }
        oy += 52.0;
    }
    match mode {
        Mode::PerfectRun => {
            p.text(Face::Medium, 14.0, lx + 24.0, oy, TEXT, "After a mistake, restart");
            let mut sel = if app.setup.restart_phrase { 1 } else { 0 };
            if app.ui.segmented(
                p,
                id("restart-scope"),
                Rect::new(lx + 230.0, oy - 6.0, 240.0, 32.0),
                &["Whole song", "This phrase"],
                &mut sel,
            ) {
                app.setup.restart_phrase = sel == 1;
            }
            oy += 44.0;
        }
        Mode::Practice => {
            let names: Vec<String> = (0..song.phrases.len()).map(|i| format!("Phrase {}", i + 1)).collect();
            p.text(Face::Medium, 14.0, lx + 24.0, oy, TEXT, "Loop from");
            let mut a = app.setup.phrase_from.min(names.len() - 1);
            app.ui
                .dropdown(p, id("from"), Rect::new(lx + 130.0, oy - 8.0, 150.0, 34.0), &names, &mut a);
            p.text(Face::Medium, 14.0, lx + 296.0, oy, TEXT, "to");
            let mut b = app.setup.phrase_to.clamp(a, names.len() - 1);
            app.ui
                .dropdown(p, id("to"), Rect::new(lx + 324.0, oy - 8.0, 150.0, 34.0), &names, &mut b);
            app.setup.phrase_from = a;
            app.setup.phrase_to = b.max(a);
            oy += 46.0;
            p.text(Face::Medium, 14.0, lx + 24.0, oy, TEXT, "Speed up 5% after each clean loop");
            let mut auto = app.setup.auto_speedup;
            app.ui
                .toggle(p, id("autospeed"), Rect::new(lx + 380.0, oy - 4.0, 60.0, 26.0), &mut auto);
            app.setup.auto_speedup = auto;
            oy += 40.0;
        }
        Mode::Learn => {
            p.text_wrapped(
                Face::Regular,
                13.0,
                lx + 24.0,
                oy,
                opt.w - 80.0,
                3.0,
                TEXT_DIM,
                "The next key glows and a label shows its name. Wrong notes are counted but never punished.",
            );
            oy += 40.0;
        }
        Mode::Echo => {
            p.text_wrapped(Face::Regular, 13.0, lx + 24.0, oy, opt.w - 80.0, 3.0, TEXT_DIM, "Each phrase plays once with the keys lit in blue. Then the notes vanish and it's your turn. After two wrong notes a hint appears.");
            oy += 44.0;
        }
        _ => {}
    }
    let _ = oy;
    // Start.
    let sb = Rect::new(opt.right() - 230.0, opt.bottom() - 70.0, 206.0, 52.0);
    let label = format!("Start {}", mode.title());
    if app.ui.button(p, id("start"), sb, ButtonStyle::Primary, Some(Icon::Play), &label) {
        app.start_session();
    }
    if mode != Mode::Listen {
        let lb = Rect::new(sb.x - 150.0, sb.y + 4.0, 136.0, 44.0);
        if app
            .ui
            .button(p, id("preview"), lb, ButtonStyle::Secondary, Some(Icon::Listen), "Preview")
        {
            let m = app.setup.mode;
            app.setup.mode = Mode::Listen;
            app.start_session();
            app.setup.mode = m;
        }
    }
}

fn draw_mini_keyboard(p: &mut Painter, r: Rect, song: &piano_core::song::Song) {
    let (lo, hi) = song.range();
    let lo = lo.saturating_sub(5).max(21);
    let hi = (hi + 5).min(108);
    let lo_w = white_index(lo) as f32;
    let hi_w = white_index(hi) as f32 + 1.0;
    let n = hi_w - lo_w;
    let ww = r.w / n;
    let mut used = [0u32; 128];
    for note in &song.notes {
        used[note.midi as usize] += 1;
    }
    let max = *used.iter().max().unwrap_or(&1) as f32;
    p.rect(r.expand(3.0), 8.0, Color::hex(0x07070A));
    for m in lo..=hi {
        if is_black(m) {
            continue;
        }
        let g = key_geom(m);
        let x = r.x + (g.x - lo_w) * ww;
        let kr = Rect::new(x + 0.5, r.y, ww - 1.0, r.h);
        p.rect_radii(kr, [0.0, 0.0, 3.0, 3.0], Color::hex(0xE6E1D6), Color::hex(0xFBF8F1));
        if used[m as usize] > 0 {
            let k = 0.35 + 0.65 * used[m as usize] as f32 / max;
            p.rect_radii(
                kr,
                [0.0, 0.0, 3.0, 3.0],
                Color::hex(0xFFC255).mul_alpha(0.55 + 0.35 * k),
                Color::hex(0xE8962A).mul_alpha(0.7 + 0.3 * k),
            );
        }
        if m % 12 == 0 && ww > 9.0 {
            p.text_centered(
                Face::Medium,
                9.0,
                Rect::new(kr.x, kr.bottom() - 16.0, kr.w, 12.0),
                Color::hex(0x6A645C),
                &format!("C{}", m / 12 - 1),
            );
        }
    }
    for m in lo..=hi {
        if !is_black(m) {
            continue;
        }
        let g = key_geom(m);
        let x = r.x + (g.x - lo_w) * ww;
        let kr = Rect::new(x, r.y, g.width * ww, r.h * 0.6);
        p.rect_radii(kr, [0.0, 0.0, 2.0, 2.0], Color::hex(0x1A1A1E), Color::hex(0x2E2E34));
        if used[m as usize] > 0 {
            let k = 0.35 + 0.65 * used[m as usize] as f32 / max;
            p.rect_radii(
                kr,
                [0.0, 0.0, 2.0, 2.0],
                Color::hex(0xC9821F).mul_alpha(0.7 + 0.3 * k),
                Color::hex(0xFFC255).mul_alpha(0.8 + 0.2 * k),
            );
        }
    }
}
