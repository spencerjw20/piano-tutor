//! A small immediate-mode UI toolkit drawn with the SDF painter, with
//! animated hover/press states.

pub mod theme;

use crate::gfx::paint::{Color, Icon, Painter, Rect, Target};
use crate::gfx::text::Face;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use theme::*;

pub type Id = u64;

pub fn id<T: Hash>(v: T) -> Id {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Escape,
    Enter,
    Space,
    Left,
    Right,
    Up,
    Down,
    Backspace,
    Tab,
    F11,
    R,
    P,
}

#[derive(Default)]
pub struct Input {
    pub mouse: (f32, f32),
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
    pub scroll: f32,
    pub keys: Vec<Key>,
    pub text: String,
}

impl Input {
    pub fn key(&self, k: Key) -> bool {
        self.keys.contains(&k)
    }
    pub fn end_frame(&mut self) {
        self.pressed = false;
        self.released = false;
        self.scroll = 0.0;
        self.keys.clear();
        self.text.clear();
    }
}

struct Popup {
    owner: Id,
    rect: Rect,
    options: Vec<String>,
    selected: usize,
}

pub struct Ui {
    pub input: Input,
    anims: HashMap<Id, f32>,
    pub active: Option<Id>,
    pub dt: f32,
    pub hand_cursor: bool,
    pub focus: Option<Id>,
    popup: Option<Popup>,
    popup_rect_last: Option<Rect>,
    popup_result: Option<(Id, usize)>,
    pub time: f32,
    /// Ignore the current press (it was used to close a popup).
    swallow: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum ButtonStyle {
    /// Gold call to action.
    Primary,
    /// Subtle glass button.
    Secondary,
    /// Text-only.
    Ghost,
}

impl Ui {
    pub fn new() -> Self {
        Ui {
            input: Input::default(),
            anims: HashMap::new(),
            active: None,
            dt: 1.0 / 60.0,
            hand_cursor: false,
            focus: None,
            popup: None,
            popup_rect_last: None,
            popup_result: None,
            time: 0.0,
            swallow: false,
        }
    }

    pub fn begin(&mut self, dt: f32) {
        self.dt = dt.min(0.1);
        self.time += self.dt;
        self.hand_cursor = false;
        if !self.input.down && !self.input.released {
            self.swallow = false;
        }
        // A press outside an open popup only closes it.
        if self.input.pressed {
            let (x, y) = self.input.mouse;
            if self.popup.is_some() && !self.popup_rect_last.is_some_and(|r| r.contains(x, y)) {
                self.swallow = true;
            }
        }
    }

    /// Smoothly approach `target`; returns the current value.
    pub fn anim(&mut self, id: Id, target: f32, speed: f32) -> f32 {
        let v = self.anims.entry(id).or_insert(target);
        let k = 1.0 - (-speed * self.dt).exp();
        *v += (target - *v) * k;
        *v
    }

    fn blocked(&self) -> bool {
        if self.swallow {
            return true;
        }
        let (x, y) = self.input.mouse;
        self.popup_rect_last.is_some_and(|r| r.contains(x, y))
    }

    pub fn hovered(&self, r: Rect) -> bool {
        let (x, y) = self.input.mouse;
        r.contains(x, y) && !self.blocked()
    }

    /// Generic clickable region. Returns (hovered, clicked).
    pub fn interact(&mut self, id: Id, r: Rect) -> (bool, bool) {
        let hov = self.hovered(r);
        if hov {
            self.hand_cursor = true;
            if self.input.pressed {
                self.active = Some(id);
            }
        }
        let mut clicked = false;
        if self.input.released && self.active == Some(id) {
            clicked = hov;
            self.active = None;
        }
        (hov, clicked)
    }

    pub fn button(&mut self, p: &mut Painter, id: Id, r: Rect, style: ButtonStyle, icon: Option<Icon>, label: &str) -> bool {
        let (hov, clicked) = self.interact(id, r);
        let pressed = self.active == Some(id) && self.input.down;
        let h = self.anim(id, if hov { 1.0 } else { 0.0 }, 14.0);
        let pr = self.anim(id ^ 0x55, if pressed { 1.0 } else { 0.0 }, 30.0);
        let lift = h * 1.5 - pr * 1.0;
        let r2 = r.translate(0.0, -lift);
        let radius = r.h.min(40.0) * 0.5;
        match style {
            ButtonStyle::Primary => {
                p.shadow(
                    r2.translate(0.0, 6.0).shrink(4.0),
                    radius,
                    Color::hexa(0xF2B544, 0.25 + 0.25 * h),
                    14.0,
                );
                p.rect_full(
                    r2,
                    radius,
                    GOLD_HI.lerp(Color::hex(0xFFE3A0), h * 0.35),
                    GOLD_LO.lerp(Color::hex(0xE9A93A), h * 0.3),
                    Color::hexa(0xFFF1C8, 0.55),
                    1.0,
                    0.0,
                    0.0,
                );
                // top sheen
                p.rect_radii(
                    Rect::new(r2.x + 2.0, r2.y + 1.5, r2.w - 4.0, r2.h * 0.45),
                    [radius - 2.0, radius - 2.0, 4.0, 4.0],
                    Color::hexa(0xFFFFFF, 0.28),
                    Color::hexa(0xFFFFFF, 0.0),
                );
                self.label(p, r2, icon, label, Color::hex(0x2A1C05), Face::SemiBold);
            }
            ButtonStyle::Secondary => {
                p.rect_full(
                    r2,
                    radius,
                    Color::hexa(0xFFFFFF, 0.06 + 0.06 * h),
                    Color::hexa(0xFFFFFF, 0.035 + 0.05 * h),
                    Color::hexa(0xFFFFFF, 0.10 + 0.12 * h),
                    1.0,
                    0.0,
                    0.0,
                );
                self.label(p, r2, icon, label, TEXT.lerp(Color::WHITE, h), Face::Medium);
            }
            ButtonStyle::Ghost => {
                if h > 0.01 {
                    p.rect(r2, radius, Color::hexa(0xFFFFFF, 0.06 * h));
                }
                self.label(p, r2, icon, label, TEXT_DIM.lerp(TEXT, h), Face::Medium);
            }
        }
        clicked
    }

    fn label(&mut self, p: &mut Painter, r: Rect, icon: Option<Icon>, label: &str, c: Color, face: Face) {
        let size = if r.h >= 48.0 { 17.0 } else { 15.0 };
        let tw = if label.is_empty() { 0.0 } else { p.measure(face, size, label) };
        let is = (r.h * 0.38).min(18.0);
        let gap = if icon.is_some() && !label.is_empty() { 9.0 } else { 0.0 };
        let total = tw + gap + if icon.is_some() { is } else { 0.0 };
        let mut x = r.cx() - total * 0.5;
        if let Some(ic) = icon {
            p.icon(ic, Rect::new(x, r.cy() - is * 0.5, is, is), c);
            x += is + gap;
        }
        if !label.is_empty() {
            p.text_vcenter(face, size, x, r, c, label);
        }
    }

    /// Round icon-only button.
    pub fn icon_button(&mut self, p: &mut Painter, id: Id, r: Rect, icon: Icon, active: bool) -> bool {
        let (hov, clicked) = self.interact(id, r);
        let h = self.anim(id, if hov { 1.0 } else { 0.0 }, 14.0);
        let a = self.anim(id ^ 0xA1, if active { 1.0 } else { 0.0 }, 10.0);
        let radius = r.w.min(r.h) * 0.5;
        p.rect_full(
            r,
            radius,
            Color::hexa(0xFFFFFF, 0.05 + 0.07 * h).lerp(Color::hexa(0xF2C35B, 0.22), a),
            Color::hexa(0xFFFFFF, 0.03 + 0.05 * h).lerp(Color::hexa(0xF2C35B, 0.14), a),
            Color::hexa(0xFFFFFF, 0.08 + 0.12 * h).lerp(Color::hexa(0xF2C35B, 0.5), a),
            1.0,
            0.0,
            0.0,
        );
        let is = r.h * 0.42;
        p.icon(
            icon,
            Rect::centered(r.cx(), r.cy(), is, is),
            TEXT.lerp(Color::WHITE, h).lerp(GOLD_HI, a),
        );
        clicked
    }

    pub fn slider(&mut self, p: &mut Painter, id: Id, r: Rect, value: &mut f32, min: f32, max: f32) -> bool {
        let track = Rect::new(r.x, r.cy() - 3.0, r.w, 6.0);
        let (hov, _) = self.interact(id, r.expand(4.0));
        let dragging = self.active == Some(id) && self.input.down;
        let mut changed = false;
        if dragging {
            let t = ((self.input.mouse.0 - r.x) / r.w).clamp(0.0, 1.0);
            let nv = min + t * (max - min);
            if (nv - *value).abs() > f32::EPSILON {
                *value = nv;
                changed = true;
            }
        }
        if hov && self.input.scroll != 0.0 {
            *value = (*value + self.input.scroll.signum() * (max - min) * 0.02).clamp(min, max);
            changed = true;
        }
        let t = ((*value - min) / (max - min)).clamp(0.0, 1.0);
        let h = self.anim(id, if hov || dragging { 1.0 } else { 0.0 }, 14.0);
        p.rect(track, 3.0, Color::hexa(0xFFFFFF, 0.10));
        p.rect_grad(Rect::new(track.x, track.y, track.w * t, track.h), 3.0, GOLD_HI, GOLD_LO);
        let kx = r.x + r.w * t;
        let kr = 8.0 + 2.0 * h;
        p.shadow(
            Rect::centered(kx, r.cy() + 2.0, kr * 2.0, kr * 2.0),
            kr,
            Color::hexa(0x000000, 0.5),
            6.0,
        );
        p.rect_full(
            Rect::centered(kx, r.cy(), kr * 2.0, kr * 2.0),
            kr,
            Color::hex(0xFFF6E2),
            Color::hex(0xE9DCC0),
            Color::hexa(0xFFFFFF, 0.8),
            1.0,
            0.0,
            0.0,
        );
        changed
    }

    pub fn toggle(&mut self, p: &mut Painter, id: Id, r: Rect, value: &mut bool) -> bool {
        let (hov, clicked) = self.interact(id, r);
        if clicked {
            *value = !*value;
        }
        let t = self.anim(id, if *value { 1.0 } else { 0.0 }, 16.0);
        let h = self.anim(id ^ 7, if hov { 1.0 } else { 0.0 }, 14.0);
        let tr = Rect::new(r.right() - 46.0, r.cy() - 13.0, 46.0, 26.0);
        p.rect_full(
            tr,
            13.0,
            Color::hexa(0xFFFFFF, 0.10 + 0.04 * h).lerp(GOLD_HI, t),
            Color::hexa(0xFFFFFF, 0.07 + 0.04 * h).lerp(GOLD_LO, t),
            Color::hexa(0xFFFFFF, 0.12),
            1.0,
            0.0,
            0.0,
        );
        let kx = tr.x + 13.0 + t * 20.0;
        p.shadow(
            Rect::centered(kx, tr.cy() + 1.5, 20.0, 20.0),
            10.0,
            Color::hexa(0x000000, 0.45),
            4.0,
        );
        p.rect(Rect::centered(kx, tr.cy(), 20.0, 20.0), 10.0, Color::hex(0xFFF8EA));
        clicked
    }

    pub fn segmented(&mut self, p: &mut Painter, id: Id, r: Rect, options: &[&str], sel: &mut usize) -> bool {
        let n = options.len().max(1);
        let w = r.w / n as f32;
        p.rect_full(
            r,
            r.h * 0.5,
            Color::hexa(0xFFFFFF, 0.05),
            Color::hexa(0xFFFFFF, 0.04),
            Color::hexa(0xFFFFFF, 0.08),
            1.0,
            0.0,
            0.0,
        );
        let x = self.anim(id, *sel as f32, 14.0);
        let pill = Rect::new(r.x + 3.0 + x * w, r.y + 3.0, w - 6.0, r.h - 6.0);
        p.rect_full(
            pill,
            pill.h * 0.5,
            Color::hexa(0xF2C35B, 0.28),
            Color::hexa(0xD99A2B, 0.22),
            Color::hexa(0xF2C35B, 0.55),
            1.0,
            0.0,
            0.0,
        );
        let mut changed = false;
        for (i, o) in options.iter().enumerate() {
            let cell = Rect::new(r.x + i as f32 * w, r.y, w, r.h);
            let (hov, clicked) = self.interact(id ^ ((i as u64 + 1) * 0x9E37), cell);
            if clicked && *sel != i {
                *sel = i;
                changed = true;
            }
            let c = if i == *sel {
                Color::hex(0xFFE7B0)
            } else if hov {
                TEXT
            } else {
                TEXT_DIM
            };
            p.text_centered(Face::Medium, 14.0, cell, c, o);
        }
        changed
    }

    /// Dropdown; the list opens in a popup drawn by `finish`.
    pub fn dropdown(&mut self, p: &mut Painter, id: Id, r: Rect, options: &[String], sel: &mut usize) -> bool {
        let mut changed = false;
        if let Some((owner, idx)) = self.popup_result {
            if owner == id {
                self.popup_result = None;
                if idx != *sel {
                    *sel = idx;
                    changed = true;
                }
            }
        }
        let (hov, clicked) = self.interact(id, r);
        let h = self.anim(id, if hov { 1.0 } else { 0.0 }, 14.0);
        p.rect_full(
            r,
            10.0,
            Color::hexa(0xFFFFFF, 0.05 + 0.04 * h),
            Color::hexa(0xFFFFFF, 0.04 + 0.03 * h),
            Color::hexa(0xFFFFFF, 0.10 + 0.08 * h),
            1.0,
            0.0,
            0.0,
        );
        let label = options.get(*sel).cloned().unwrap_or_else(|| "—".into());
        let ty = r.cy() - p.line_height(Face::Regular, 14.0) * 0.5;
        p.text_fit(Face::Regular, 14.0, r.x + 14.0, ty, r.w - 44.0, TEXT, &label);
        p.icon(Icon::Forward, Rect::centered(r.right() - 18.0, r.cy(), 10.0, 10.0), TEXT_DIM);
        if clicked {
            if self.popup.as_ref().is_some_and(|pp| pp.owner == id) {
                self.popup = None;
            } else {
                let item_h = 34.0;
                let hgt = (options.len() as f32 * item_h + 8.0).min(320.0);
                let mut pr = Rect::new(r.x, r.bottom() + 6.0, r.w.max(220.0), hgt);
                if pr.bottom() > p.height - 10.0 {
                    pr.y = r.y - hgt - 6.0;
                }
                self.popup = Some(Popup {
                    owner: id,
                    rect: pr,
                    options: options.to_vec(),
                    selected: *sel,
                });
            }
        }
        changed
    }

    pub fn close_popup(&mut self) {
        self.popup = None;
        self.popup_rect_last = None;
    }

    pub fn popup_open(&self) -> bool {
        self.popup.is_some()
    }

    /// Draw any open popup on top of everything; call at the end of the frame.
    pub fn finish(&mut self, p: &mut Painter) {
        self.popup_rect_last = self.popup.as_ref().map(|pp| pp.rect);
        let Some(pop) = self.popup.take() else { return };
        p.set_target(Target::Ui);
        p.new_layer();
        let r = pop.rect;
        p.shadow(r.translate(0.0, 10.0), 12.0, Color::hexa(0x000000, 0.6), 24.0);
        p.glass(r, 12.0, Color::hexa(0x16171F, 0.92), Color::hexa(0xFFFFFF, 0.12), 1.0);
        let item_h = 34.0;
        let (mx, my) = self.input.mouse;
        let mut keep = true;
        for (i, o) in pop.options.iter().enumerate() {
            let ir = Rect::new(r.x + 4.0, r.y + 4.0 + i as f32 * item_h, r.w - 8.0, item_h);
            if ir.bottom() > r.bottom() {
                break;
            }
            let hov = ir.contains(mx, my);
            if hov {
                p.rect(ir, 8.0, Color::hexa(0xFFFFFF, 0.07));
                self.hand_cursor = true;
                if self.input.released {
                    self.popup_result = Some((pop.owner, i));
                    keep = false;
                }
            }
            let c = if i == pop.selected { GOLD_HI } else { TEXT };
            if i == pop.selected {
                p.icon(Icon::Check, Rect::new(ir.x + 10.0, ir.cy() - 6.0, 12.0, 12.0), GOLD_HI);
            }
            let ty = ir.cy() - p.line_height(Face::Regular, 14.0) * 0.5;
            p.text_fit(Face::Regular, 14.0, ir.x + 30.0, ty, ir.w - 40.0, c, o);
        }
        if self.input.pressed && !r.contains(mx, my) {
            // The click that closes the popup must not reach what's underneath.
            keep = false;
            self.swallow = true;
        }
        if self.input.key(Key::Escape) {
            keep = false;
        }
        if keep {
            self.popup = Some(pop);
        }
    }

    /// Single-line text field.
    pub fn text_input(&mut self, p: &mut Painter, id: Id, r: Rect, text: &mut String, placeholder: &str) -> bool {
        let (hov, clicked) = self.interact(id, r);
        if clicked {
            self.focus = Some(id);
        } else if self.input.pressed && !hov && self.focus == Some(id) {
            self.focus = None;
        }
        let focused = self.focus == Some(id);
        let mut changed = false;
        if focused {
            for ch in self.input.text.chars() {
                if !ch.is_control() {
                    text.push(ch);
                    changed = true;
                }
            }
            if self.input.key(Key::Backspace) {
                text.pop();
                changed = true;
            }
            if self.input.key(Key::Escape) {
                self.focus = None;
            }
        }
        let f = self.anim(id, if focused { 1.0 } else { 0.0 }, 14.0);
        let h = self.anim(id ^ 3, if hov { 1.0 } else { 0.0 }, 14.0);
        p.rect_full(
            r,
            r.h * 0.5,
            Color::hexa(0xFFFFFF, 0.05 + 0.03 * h),
            Color::hexa(0xFFFFFF, 0.04 + 0.02 * h),
            Color::hexa(0xFFFFFF, 0.10).lerp(Color::hexa(0xF2C35B, 0.6), f),
            1.0,
            0.0,
            0.0,
        );
        p.icon(Icon::Search, Rect::new(r.x + 14.0, r.cy() - 7.0, 14.0, 14.0), TEXT_DIM);
        let ty = r.cy() - p.line_height(Face::Regular, 14.0) * 0.5;
        if text.is_empty() {
            p.text(Face::Regular, 14.0, r.x + 38.0, ty, TEXT_FAINT, placeholder);
        } else {
            p.text_fit(Face::Regular, 14.0, r.x + 38.0, ty, r.w - 50.0, TEXT, text);
        }
        if focused && (self.time * 2.0).fract() < 0.55 {
            let w = if text.is_empty() {
                0.0
            } else {
                p.measure(Face::Regular, 14.0, text)
            };
            p.rect(Rect::new(r.x + 39.0 + w, r.cy() - 8.0, 1.5, 16.0), 0.5, GOLD_HI);
        }
        changed
    }
}
