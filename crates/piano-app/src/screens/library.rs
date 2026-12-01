//! Song library: categories, search and a grid of song cards.

use crate::app::{App, Screen};
use crate::gfx::paint::{Color, Icon, Painter, Rect, Target};
use crate::gfx::text::Face;
use crate::ui::theme::*;
use crate::ui::{id, ButtonStyle};
use piano_core::game::session::Mode;
use piano_core::note::note_name;
use piano_core::song::{Category, Song};

pub fn draw_topbar(app: &mut App, p: &mut Painter, title_click_home: bool) -> Rect {
    let w = p.width;
    let bar = Rect::new(0.0, 0.0, w, 76.0);
    // Logo.
    let logo = Rect::new(28.0, 18.0, 40.0, 40.0);
    p.shadow(logo.translate(0.0, 4.0), 20.0, Color::hexa(0xF2B544, 0.12), 6.0);
    p.rect_full(
        logo,
        20.0,
        Color::hex(0xFFE3A0),
        Color::hex(0xD9962A),
        Color::hexa(0xFFFFFF, 0.5),
        1.0,
        0.0,
        0.0,
    );
    p.icon(Icon::Note, Rect::centered(logo.cx(), logo.cy(), 20.0, 20.0), Color::hex(0x2A1C05));
    p.text(Face::Serif, 26.0, 80.0, 20.0, TEXT, "Piano Tutor");
    if title_click_home {
        let (_, clicked) = app.ui.interact(id("logo"), Rect::new(20.0, 10.0, 230.0, 56.0));
        if clicked {
            app.go(Screen::Library);
        }
    }

    // Right side: mic status, free play, settings.
    let mut x = w - 28.0;
    x -= 44.0;
    if app.ui.icon_button(
        p,
        id("tb-settings"),
        Rect::new(x, 16.0, 44.0, 44.0),
        Icon::Gear,
        app.screen == Screen::Settings,
    ) {
        app.set.return_to = if app.screen == Screen::Settings {
            app.set.return_to
        } else {
            app.screen
        };
        app.set.devices = crate::audio::list_devices();
        app.go(Screen::Settings);
    }
    x -= 12.0 + 132.0;
    if app.ui.button(
        p,
        id("tb-free"),
        Rect::new(x, 16.0, 132.0, 44.0),
        ButtonStyle::Secondary,
        Some(Icon::Keys),
        "Free Play",
    ) {
        app.stage.focus_full(false);
        app.stage.ribbons.clear();
        app.go(Screen::FreePlay);
    }
    // Mic pill.
    let has = app.audio.has_input();
    let lvl = app.audio.shared.level_db();
    let floor = app.audio.shared.floor_db();
    let k = ((lvl - floor) / 36.0).clamp(0.0, 1.0);
    let label = if has { "Listening" } else { "No microphone" };
    let pw = p.measure(Face::Medium, 13.0, label) + 86.0;
    x -= 12.0 + pw;
    let pill = Rect::new(x, 16.0, pw, 44.0);
    p.rect_full(
        pill,
        22.0,
        Color::hexa(0xFFFFFF, 0.04),
        Color::hexa(0xFFFFFF, 0.03),
        Color::hexa(0xFFFFFF, 0.08),
        1.0,
        0.0,
        0.0,
    );
    let col = if has { GOLD_HI } else { RED };
    p.icon(Icon::Mic, Rect::new(pill.x + 16.0, pill.cy() - 8.0, 16.0, 16.0), col);
    // Level bars.
    for i in 0..5 {
        let on = k * 5.0 > i as f32;
        let hgt = 6.0 + i as f32 * 3.0;
        let br = Rect::new(pill.x + 40.0 + i as f32 * 6.0, pill.cy() + 8.0 - hgt, 3.5, hgt);
        p.rect(br, 1.5, if on && has { GOLD_HI } else { Color::hexa(0xFFFFFF, 0.14) });
    }
    p.text_vcenter(
        Face::Medium,
        13.0,
        pill.x + 78.0,
        pill,
        if has { TEXT_DIM } else { Color::hex(0xFF8A94) },
        label,
    );
    let (_, c) = app.ui.interact(id("mic-pill"), pill);
    if c {
        app.set.return_to = app.screen;
        app.set.devices = crate::audio::list_devices();
        app.go(Screen::Settings);
    }
    bar
}

/// Menu backdrop: warm light rising from below with drifting bokeh (drawn by
/// the background shader).
pub fn draw_ambient(app: &mut App, p: &mut Painter) {
    p.set_target(Target::Scene);
    let h = p.height;
    p.bg.dim = 0.0;
    p.bg.hit_y = h * 1.02;
    p.bg.warmth = 0.25 + 0.08 * (app.time * 0.4).sin();
}

fn duration(s: &Song) -> String {
    let t = s.length_secs() as u32;
    format!("{}:{:02}", t / 60, t % 60)
}

pub fn draw(app: &mut App, p: &mut Painter) {
    draw_ambient(app, p);
    p.set_target(Target::Ui);
    p.new_layer();
    draw_topbar(app, p, false);

    let w = p.width;
    let h = p.height;
    // ---------------- sidebar ----------------
    let side = Rect::new(28.0, 100.0, 236.0, h - 128.0);
    p.glass(side, 22.0, Color::hexa(0x10111A, 0.55), Color::hexa(0xFFFFFF, 0.07), 1.0);
    p.text(Face::SemiBold, 11.0, side.x + 22.0, side.y + 24.0, TEXT_FAINT, "LIBRARY");
    let mut y = side.y + 48.0;
    let cats: Vec<(Option<Category>, String, usize)> = {
        let mut v = vec![(None, "All songs".to_string(), app.songs.len())];
        for c in Category::ALL {
            let n = app.songs.iter().filter(|s| s.category == c).count();
            if n > 0 || c == Category::Imported {
                v.push((Some(c), c.label().to_string(), n));
            }
        }
        v
    };
    for (c, label, n) in cats {
        let r = Rect::new(side.x + 10.0, y, side.w - 20.0, 40.0);
        let sel = app.lib.category == c;
        let (hov, clicked) = app.ui.interact(id(("cat", label.as_str())), r);
        let hv = app.ui.anim(id(("cat-h", label.as_str())), if hov { 1.0 } else { 0.0 }, 14.0);
        let sv = app.ui.anim(id(("cat-s", label.as_str())), if sel { 1.0 } else { 0.0 }, 12.0);
        if sv > 0.01 || hv > 0.01 {
            p.rect(r, 12.0, Color::hexa(0xFFFFFF, 0.04 * hv).lerp(Color::hexa(0xF2C35B, 0.13), sv));
        }
        if sv > 0.01 {
            p.rect(Rect::new(r.x + 2.0, r.y + 11.0, 3.0, 18.0), 1.5, GOLD_HI.mul_alpha(sv));
        }
        let dot = c.map(category_color).unwrap_or(Color::hex(0xEDE8DF));
        p.rect(Rect::centered(r.x + 22.0, r.cy(), 8.0, 8.0), 4.0, dot.mul_alpha(0.9));
        p.text_vcenter(
            Face::Medium,
            14.0,
            r.x + 38.0,
            r,
            if sel { Color::hex(0xFFE7B0) } else { TEXT },
            &label,
        );
        p.text_right(Face::Medium, 12.5, r.right() - 12.0, r.cy() - 8.0, TEXT_FAINT, &n.to_string());
        if clicked {
            app.lib.category = c;
            app.lib.scroll_target = 0.0;
        }
        y += 44.0;
    }
    // Import.
    let imp = Rect::new(side.x + 16.0, side.bottom() - 62.0, side.w - 32.0, 44.0);
    if app
        .ui
        .button(p, id("import"), imp, ButtonStyle::Secondary, Some(Icon::Plus), "Import MIDI…")
    {
        app.import_midi_dialog();
    }
    p.text_wrapped(
        Face::Regular,
        12.0,
        side.x + 22.0,
        imp.y - 62.0,
        side.w - 44.0,
        3.0,
        TEXT_FAINT,
        "Bring your own pieces: the melody line of any MIDI file becomes a lesson.",
    );

    // ---------------- content ----------------
    let content = Rect::new(side.right() + 32.0, 100.0, w - side.right() - 60.0, h - 100.0);
    let heading = app
        .lib
        .category
        .map(|c| c.label().to_string())
        .unwrap_or_else(|| "All songs".into());
    p.text(Face::Serif, 40.0, content.x, content.y - 6.0, TEXT, &heading);
    let search_r = Rect::new(content.right() - 300.0, content.y + 2.0, 300.0, 42.0);
    let mut search = std::mem::take(&mut app.lib.search);
    if app
        .ui
        .text_input(p, id("search"), search_r, &mut search, "Search songs or composers")
    {
        app.lib.scroll_target = 0.0;
    }
    app.lib.search = search;

    let q = app.lib.search.to_lowercase();
    let list: Vec<usize> = (0..app.songs.len())
        .filter(|&i| {
            let s = &app.songs[i];
            app.lib.category.is_none_or(|c| s.category == c)
                && (q.is_empty() || s.title.to_lowercase().contains(&q) || s.composer.to_lowercase().contains(&q))
        })
        .collect();
    let sub = format!("{} pieces  ·  pick one to choose how to play it", list.len());
    p.text(Face::Regular, 14.0, content.x + 2.0, content.y + 46.0, TEXT_DIM, &sub);

    let grid = Rect::new(content.x, content.y + 84.0, content.w, content.h - 84.0);
    let min_w = 290.0;
    let cols = ((grid.w + 18.0) / (min_w + 18.0)).floor().max(1.0) as usize;
    let cw = (grid.w - 18.0 * (cols as f32 - 1.0)) / cols as f32;
    let ch = 168.0;
    let rows = list.len().div_ceil(cols);
    let total_h = rows as f32 * (ch + 18.0);
    let max_scroll = (total_h - grid.h + 30.0).max(0.0);
    if app.ui.hovered(grid) && app.ui.input.scroll != 0.0 && !app.ui.popup_open() {
        app.lib.scroll_target = (app.lib.scroll_target - app.ui.input.scroll * 90.0).clamp(0.0, max_scroll);
    }
    app.lib.scroll_target = app.lib.scroll_target.clamp(0.0, max_scroll);
    let k = 1.0 - (-14.0 * app.ui.dt).exp();
    app.lib.scroll += (app.lib.scroll_target - app.lib.scroll) * k;

    if list.is_empty() {
        let msg = if app.lib.category == Some(Category::Imported) {
            "No imported songs yet — use “Import MIDI…” on the left."
        } else {
            "No songs match your search."
        };
        p.text_centered(Face::Regular, 15.0, Rect::new(grid.x, grid.y + 60.0, grid.w, 20.0), TEXT_DIM, msg);
    }

    for (n, &si) in list.iter().enumerate() {
        let col = n % cols;
        let row = n / cols;
        let r = Rect::new(
            grid.x + col as f32 * (cw + 18.0),
            grid.y + row as f32 * (ch + 18.0) - app.lib.scroll,
            cw,
            ch,
        );
        if r.bottom() < grid.y - 40.0 || r.y > h {
            continue;
        }
        // Fade cards near the top edge of the grid.
        let fade = ((r.y - (grid.y - 60.0)) / 60.0).clamp(0.0, 1.0);
        if fade <= 0.0 {
            continue;
        }
        let clicked = song_card(app, p, si, r, fade);
        if clicked {
            app.setup.song = si;
            let s = &app.songs[si];
            app.setup.phrase_from = 0;
            app.setup.phrase_to = s.phrases.len().saturating_sub(1).min(1);
            app.setup.mode = Mode::Learn;
            app.setup.tempo = 1.0;
            app.go(Screen::Setup);
        }
    }
    // Scroll fade at the bottom.
    p.new_layer();
    p.rect_grad(
        Rect::new(grid.x - 20.0, h - 70.0, grid.w + 40.0, 70.0),
        0.0,
        Color::hexa(0x08090E, 0.0),
        Color::hexa(0x08090E, 0.92),
    );
}

fn song_card(app: &mut App, p: &mut Painter, si: usize, r: Rect, fade: f32) -> bool {
    let key = id(("card", si));
    let (hov, clicked) = app.ui.interact(key, r);
    let hv = app.ui.anim(key, if hov { 1.0 } else { 0.0 }, 12.0);
    let s = &app.songs[si];
    let accent = category_color(s.category);
    let r = r.translate(0.0, -3.0 * hv);
    p.shadow(
        r.translate(0.0, 10.0 + 6.0 * hv).shrink(6.0),
        22.0,
        Color::hexa(0x000000, (0.30 + 0.2 * hv) * fade),
        20.0 + 8.0 * hv,
    );
    p.glass(
        r,
        20.0,
        Color::hexa(0x15161F, 0.62 + 0.1 * hv),
        Color::hexa(0xFFFFFF, 0.07).lerp(accent.alpha(0.55), hv),
        fade,
    );
    if hv > 0.01 {
        p.rect_full(
            r,
            20.0,
            Color::TRANSPARENT,
            Color::TRANSPARENT,
            accent.alpha(0.0),
            0.0,
            14.0,
            0.25 * hv * fade,
        );
    }
    // Accent glyph.
    let g = Rect::new(r.x + 20.0, r.y + 20.0, 34.0, 34.0);
    p.rect_full(
        g,
        17.0,
        accent.alpha(0.20 * fade),
        accent.alpha(0.10 * fade),
        accent.alpha(0.45 * fade),
        1.0,
        0.0,
        0.0,
    );
    let icon = match s.category {
        Category::Classical => Icon::Note,
        Category::Hymn => Icon::Star,
        Category::Holiday => Icon::Star,
        Category::Folk => Icon::Note,
        Category::Imported => Icon::Plus,
    };
    p.icon(icon, Rect::centered(g.cx(), g.cy(), 15.0, 15.0), accent.alpha(fade));
    p.text_fit(
        Face::Medium,
        11.5,
        g.right() + 12.0,
        g.y + 2.0,
        r.w - 140.0,
        accent.alpha(0.9 * fade),
        &s.category.label().to_uppercase(),
    );
    p.text_fit(
        Face::Regular,
        12.5,
        g.right() + 12.0,
        g.y + 18.0,
        r.w - 120.0,
        TEXT_DIM.mul_alpha(fade),
        &s.composer,
    );
    // Stars.
    let stars = app.progress.song_stars(&s.id);
    for i in 0..3 {
        let c = if (i as u8) < stars { GOLD_HI } else { Color::hexa(0xFFFFFF, 0.12) };
        p.icon(
            Icon::Star,
            Rect::new(r.right() - 66.0 + i as f32 * 16.0, r.y + 24.0, 14.0, 14.0),
            c.mul_alpha(fade),
        );
    }
    // Title.
    p.text_fit_shrink(
        Face::Serif,
        25.0,
        19.0,
        r.x + 20.0,
        r.y + 70.0,
        r.w - 40.0,
        TEXT.lerp(Color::WHITE, hv).mul_alpha(fade),
        &s.title,
    );
    // Footer: difficulty, length, range.
    let fy = r.bottom() - 34.0;
    for i in 0..5u8 {
        let on = i < s.difficulty;
        p.rect(
            Rect::new(r.x + 20.0 + i as f32 * 11.0, fy + 6.0, 7.0, 7.0),
            3.5,
            if on {
                GOLD_HI.mul_alpha(fade)
            } else {
                Color::hexa(0xFFFFFF, 0.13 * fade)
            },
        );
    }
    let (lo, hi) = s.range();
    let meta = format!("{}  ·  {}–{}  ·  {}", duration(s), note_name(lo), note_name(hi), s.key);
    p.text_fit(
        Face::Medium,
        12.0,
        r.x + 84.0,
        fy + 1.0,
        r.w - 104.0,
        TEXT_DIM.mul_alpha(fade),
        &meta,
    );
    // Play affordance on hover.
    if hv > 0.01 {
        let b = Rect::centered(r.right() - 34.0, r.y + 86.0, 38.0 * hv.max(0.3), 38.0 * hv.max(0.3));
        p.rect_full(
            b,
            b.w * 0.5,
            Color::hex(0xFFE3A0).mul_alpha(hv),
            Color::hex(0xD9962A).mul_alpha(hv),
            Color::hexa(0xFFFFFF, 0.5 * hv),
            1.0,
            0.0,
            0.0,
        );
        p.icon(
            Icon::Play,
            Rect::centered(b.cx() + 1.5, b.cy(), b.w * 0.36, b.w * 0.36),
            Color::hex(0x2A1C05).mul_alpha(hv),
        );
    }
    clicked
}
