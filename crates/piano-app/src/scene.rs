//! The stage: an 88-key piano with falling note tiles, a glowing hit line,
//! sparks and embers. Shared by the play, listen and free-play screens.

use crate::gfx::paint::{Color, Painter, Rect, Target};
use crate::gfx::text::Face;
use crate::settings::LabelStyle;
use piano_core::note::{self, is_black, key_geom, HIGHEST, LOWEST, WHITE_KEY_COUNT};

#[derive(Clone, Copy)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub life: f32,
    pub max: f32,
    pub size: f32,
    pub color: Color,
    pub kind: u8, // 0 spark (streak), 1 ember (soft dot), 2 flare (big soft glow)
}

pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }
    pub fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

/// Visual state of one key.
#[derive(Clone, Copy, Default)]
pub struct KeyState {
    /// 0..1 how far the key is pressed (animated).
    pub press: f32,
    /// Target press (1 while held).
    pub held: bool,
    /// Gold glow from a correct hit (decays).
    pub glow: f32,
    /// Red flash from a wrong note (decays).
    pub wrong: f32,
    /// Pulsing hint: this is the key to play next.
    pub hint: bool,
    /// Blue-ish glow for demo playback.
    pub demo: f32,
    /// Shake for "this was the key you should have played".
    pub shake: f32,
    /// Held by the app's own demonstration (drawn blue, no embers).
    pub demo_hold: bool,
}

pub struct Stage {
    pub keys: [KeyState; 128],
    pub particles: Vec<Particle>,
    rng: Rng,
    /// Camera: left edge and width in white-key units (animated).
    pub cam_x: f32,
    pub cam_w: f32,
    pub target_x: f32,
    pub target_w: f32,
    pub labels: LabelStyle,
    pub particles_on: bool,
    pub warmth: f32,
    /// Rising ribbons in free play: (midi, start time, end time or None)
    pub ribbons: Vec<(u8, f32, Option<f32>)>,
    pub time: f32,
    /// Last known hit line (sparks die when they fall onto the keys).
    pub floor_y: f32,
}

pub struct StageLayout {
    pub area: Rect,
    pub keyboard: Rect,
    pub hit_y: f32,
    pub white_w: f32,
}

impl Stage {
    pub fn new() -> Self {
        Stage {
            keys: [KeyState::default(); 128],
            particles: Vec::with_capacity(4096),
            rng: Rng::new(0x9E3779B97F4A7C15),
            cam_x: 0.0,
            cam_w: WHITE_KEY_COUNT as f32,
            target_x: 0.0,
            target_w: WHITE_KEY_COUNT as f32,
            labels: LabelStyle::WithOctave,
            particles_on: true,
            warmth: 0.0,
            ribbons: Vec::new(),
            time: 0.0,
            floor_y: f32::MAX,
        }
    }

    /// Frame the camera on a note range (with some margin), or the full piano.
    pub fn focus_range(&mut self, lo: u8, hi: u8, instant: bool) {
        let lo_w = note::white_index(lo.clamp(LOWEST, HIGHEST)) as f32;
        let hi_w = note::white_index(hi.clamp(LOWEST, HIGHEST)) as f32 + 1.0;
        let min_w = 22.0;
        let mut w = (hi_w - lo_w + 6.0).max(min_w);
        w = w.min(WHITE_KEY_COUNT as f32);
        let c = (lo_w + hi_w) * 0.5;
        let x = (c - w * 0.5).clamp(0.0, WHITE_KEY_COUNT as f32 - w);
        self.target_x = x;
        self.target_w = w;
        if instant {
            self.cam_x = x;
            self.cam_w = w;
        }
    }

    pub fn focus_full(&mut self, instant: bool) {
        self.target_x = 0.0;
        self.target_w = WHITE_KEY_COUNT as f32;
        if instant {
            self.cam_x = 0.0;
            self.cam_w = WHITE_KEY_COUNT as f32;
        }
    }

    pub fn update(&mut self, dt: f32) {
        self.time += dt;
        let k = 1.0 - (-4.0 * dt).exp();
        self.cam_x += (self.target_x - self.cam_x) * k;
        self.cam_w += (self.target_w - self.cam_w) * k;
        for ks in self.keys.iter_mut() {
            let target = if ks.held { 1.0 } else { 0.0 };
            let speed = if ks.held { 40.0 } else { 14.0 };
            ks.press += (target - ks.press) * (1.0 - (-speed * dt).exp());
            ks.glow *= (-3.2 * dt).exp();
            ks.wrong *= (-4.0 * dt).exp();
            ks.demo *= (-2.5 * dt).exp();
            ks.shake *= (-5.0 * dt).exp();
        }
        self.warmth *= (-2.0 * dt).exp();
        // Particles.
        let floor = self.floor_y;
        self.particles.retain_mut(|p| {
            p.life -= dt;
            if p.life <= 0.0 || (p.kind == 0 && p.y > floor + 2.0) {
                return false;
            }
            match p.kind {
                0 => {
                    p.vy += 900.0 * dt;
                    p.vx *= (-1.2 * dt).exp();
                }
                1 => {
                    p.vy -= 30.0 * dt; // embers float up
                    p.vx += (p.y * 0.05 + p.life * 7.0).sin() * 40.0 * dt;
                    p.vx *= (-0.8 * dt).exp();
                    p.vy *= (-0.6 * dt).exp();
                }
                _ => {}
            }
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            true
        });
        self.ribbons.retain(|(_, _, end)| end.is_none_or(|e| self.time - e < 4.0));
    }

    pub fn layout(&self, area: Rect) -> StageLayout {
        let white_w = area.w / self.cam_w;
        let kb_h = (white_w * 5.6).min(area.h * 0.30).clamp(110.0, 220.0);
        let keyboard = Rect::new(area.x, area.bottom() - kb_h, area.w, kb_h);
        StageLayout {
            area,
            keyboard,
            hit_y: keyboard.y - 6.0,
            white_w,
        }
    }

    pub fn set_floor(&mut self, l: &StageLayout) {
        self.floor_y = l.hit_y;
    }

    /// Horizontal span of a key in screen pixels.
    pub fn key_x(&self, l: &StageLayout, midi: u8) -> (f32, f32) {
        let g = key_geom(midi);
        let x = l.area.x + (g.x - self.cam_x) * l.white_w;
        (x, g.width * l.white_w)
    }

    /// The key under a point on the keyboard (black keys take priority).
    pub fn key_at(&self, l: &StageLayout, x: f32, y: f32) -> Option<u8> {
        if !l.keyboard.contains(x, y) {
            return None;
        }
        let black_bottom = l.keyboard.y + (l.keyboard.h - 2.0) * 0.63;
        if y < black_bottom {
            for m in LOWEST..=HIGHEST {
                if is_black(m) {
                    let (kx, w) = self.key_x(l, m);
                    if x >= kx && x < kx + w {
                        return Some(m);
                    }
                }
            }
        }
        (LOWEST..=HIGHEST).filter(|m| !is_black(*m)).find(|&m| {
            let (kx, w) = self.key_x(l, m);
            x >= kx && x < kx + w
        })
    }

    // ------------------------------------------------------------ effects

    pub fn hit(&mut self, l: &StageLayout, midi: u8, strength: f32) {
        let k = &mut self.keys[midi as usize];
        k.glow = 1.0;
        self.warmth = (self.warmth + 0.35 * strength).min(1.0);
        if !self.particles_on {
            return;
        }
        let (x, w) = self.key_x(l, midi);
        let cx = x + w * 0.5;
        let y = l.hit_y;
        let n = (60.0 * strength) as usize + 20;
        for _ in 0..n {
            let a = self.rng.range(-2.6, -0.55); // mostly upward
            let sp = self.rng.range(180.0, 620.0) * (0.6 + strength * 0.5);
            let hue = self.rng.f();
            let c = Color::hex(0xFFD27A).lerp(Color::hex(0xFF8A2A), hue);
            self.particles.push(Particle {
                x: cx + self.rng.range(-w * 0.4, w * 0.4),
                y,
                vx: a.cos() * sp * 0.6,
                vy: a.sin() * sp,
                life: self.rng.range(0.35, 0.9),
                max: 0.9,
                size: self.rng.range(1.2, 2.6),
                color: c.intensity(self.rng.range(2.5, 5.0)),
                kind: 0,
            });
        }
        for _ in 0..(14.0 * strength) as usize + 6 {
            let c = Color::hex(0xFFB347).lerp(Color::hex(0xFFE7A8), self.rng.f());
            self.particles.push(Particle {
                x: cx + self.rng.range(-w * 0.6, w * 0.6),
                y: y - self.rng.range(0.0, 30.0),
                vx: self.rng.range(-30.0, 30.0),
                vy: self.rng.range(-120.0, -30.0),
                life: self.rng.range(0.8, 2.2),
                max: 2.2,
                size: self.rng.range(1.2, 2.6),
                color: c.intensity(self.rng.range(1.4, 2.6)),
                kind: 1,
            });
        }
        self.particles.push(Particle {
            x: cx,
            y,
            vx: 0.0,
            vy: 0.0,
            life: 0.45,
            max: 0.45,
            size: w * 1.2,
            color: Color::hex(0xFFC45E).intensity(1.6 * strength),
            kind: 2,
        });
    }

    /// Faint embers drifting up through the whole stage: atmosphere.
    pub fn ambient(&mut self, l: &StageLayout, dt: f32) {
        if !self.particles_on {
            return;
        }
        let rate = 7.0 * dt;
        let mut n = rate.floor() as usize;
        if self.rng.f() < rate.fract() {
            n += 1;
        }
        for _ in 0..n {
            let c = Color::hex(0xFFB347).lerp(Color::hex(0xFFE0A0), self.rng.f());
            self.particles.push(Particle {
                x: l.area.x + self.rng.f() * l.area.w,
                y: l.hit_y - self.rng.range(0.0, 40.0),
                vx: self.rng.range(-8.0, 8.0),
                vy: self.rng.range(-45.0, -18.0),
                life: self.rng.range(4.0, 9.0),
                max: 9.0,
                size: self.rng.range(1.0, 2.0),
                color: c.intensity(self.rng.range(0.5, 1.2)),
                kind: 1,
            });
        }
    }

    /// Continuous embers above a sounding note.
    pub fn smoulder(&mut self, l: &StageLayout, midi: u8, dt: f32) {
        if !self.particles_on {
            return;
        }
        let (x, w) = self.key_x(l, midi);
        let rate = 16.0 * dt;
        let mut n = rate.floor() as usize;
        if self.rng.f() < rate.fract() {
            n += 1;
        }
        for _ in 0..n {
            let c = Color::hex(0xFFB347).lerp(Color::hex(0xFFE7A8), self.rng.f());
            self.particles.push(Particle {
                x: x + self.rng.range(0.1, 0.9) * w,
                y: l.hit_y - self.rng.range(0.0, 6.0),
                vx: self.rng.range(-20.0, 20.0),
                vy: self.rng.range(-160.0, -50.0),
                life: self.rng.range(0.5, 1.4),
                max: 1.4,
                size: self.rng.range(1.0, 2.4),
                color: c.intensity(self.rng.range(1.5, 3.5)),
                kind: 1,
            });
        }
    }

    pub fn wrong(&mut self, midi: u8, expected: Option<u8>) {
        self.keys[midi as usize].wrong = 1.0;
        if let Some(e) = expected {
            self.keys[e as usize].shake = 1.0;
        }
    }

    // ------------------------------------------------------------ drawing

    /// Vertical guide lines (drawn behind the notes), and a soft light lane
    /// above any key that is hinted.
    pub fn draw_guides(&self, p: &mut Painter, l: &StageLayout) {
        p.set_target(Target::Scene);
        for m in LOWEST..=HIGHEST {
            if !self.keys[m as usize].hint {
                continue;
            }
            let (x, w) = self.key_x(l, m);
            let pulse = 0.75 + 0.25 * (self.time * 3.0).sin();
            p.rect_grad(
                Rect::new(x, l.area.y, w, l.hit_y - l.area.y),
                0.0,
                Color::hexa(0xFFC766, 0.0),
                Color::hexa(0xFFC766, 0.10 * pulse),
            );
        }
        // Faint darker lanes above the black keys give the stage structure.
        for m in LOWEST..=HIGHEST {
            if !is_black(m) {
                continue;
            }
            let (x, w) = self.key_x(l, m);
            if x + w < l.area.x || x > l.area.right() {
                continue;
            }
            p.rect_grad(
                Rect::new(x, l.area.y, w, l.hit_y - l.area.y),
                0.0,
                Color::hexa(0x000000, 0.0),
                Color::hexa(0x000000, 0.16),
            );
        }
        for m in LOWEST..=HIGHEST {
            if m % 12 != 0 && m % 12 != 5 {
                continue;
            }
            let (x, _) = self.key_x(l, m);
            if x < l.area.x - 2.0 || x > l.area.right() + 2.0 {
                continue;
            }
            let strong = m % 12 == 0;
            let a = if strong { 0.075 } else { 0.03 };
            p.rect_grad(
                Rect::new(x - 0.5, l.area.y, 1.0, l.hit_y - l.area.y),
                0.0,
                Color::hexa(0xFFFFFF, 0.0),
                Color::hexa(0xFFFFFF, a),
            );
            if strong && l.white_w > 14.0 {
                let label = format!("C{}", note::octave(m));
                p.text(Face::Medium, 11.0, x + 5.0, l.hit_y - 20.0, Color::hexa(0xFFFFFF, 0.16), &label);
            }
        }
    }

    pub fn draw_hit_line(&self, p: &mut Painter, l: &StageLayout) {
        p.set_target(Target::Scene);
        let y = l.hit_y;
        let w = 0.6 + self.warmth * 0.6;
        p.glow(
            Rect::new(l.area.x, y - 1.0, l.area.w, 2.0),
            1.0,
            Color::hex(0xFFC766).intensity(0.9 * w),
            6.0,
            0.6,
        );
        p.glow(
            Rect::new(l.area.x, y - 0.5, l.area.w, 1.0),
            0.5,
            Color::hex(0xFFF0C8).intensity(1.8 * w),
            2.0,
            0.4,
        );
    }

    pub fn draw_particles(&self, p: &mut Painter) {
        p.set_target(Target::Scene);
        for pt in &self.particles {
            let t = (pt.life / pt.max).clamp(0.0, 1.0);
            match pt.kind {
                0 => {
                    let speed = (pt.vx * pt.vx + pt.vy * pt.vy).sqrt();
                    let len = (speed * 0.022).clamp(2.0, 18.0);
                    let ang = pt.vy.atan2(pt.vx) + std::f32::consts::FRAC_PI_2;
                    let c = pt.color.lerp(Color::hex(0xFF7A1A).intensity(1.6), 1.0 - t).mul_alpha(t.powf(0.6));
                    p.glow_rot(Rect::centered(pt.x, pt.y, pt.size, len), pt.size * 0.5, c, 2.5, 0.5, ang);
                }
                1 => {
                    let fade = (t * 3.0).min(1.0) * t.powf(0.5);
                    let c = pt.color.mul_alpha(fade);
                    p.glow(Rect::centered(pt.x, pt.y, pt.size, pt.size), pt.size * 0.5, c, pt.size * 1.2, 0.35);
                }
                _ => {
                    // Lens-flare: a thin horizontal streak and a small soft core.
                    let k = t * t;
                    let s = pt.size;
                    p.glow(Rect::centered(pt.x, pt.y, s * (2.2 - t), 2.0), 1.0, pt.color.mul_alpha(k), 3.0, 0.5);
                    p.glow(
                        Rect::centered(pt.x, pt.y, s * 0.18, s * 0.18),
                        s * 0.09,
                        pt.color.mul_alpha(k * 0.9),
                        s * 0.12,
                        0.35,
                    );
                }
            }
        }
    }

    fn label_for(&self, midi: u8) -> Option<String> {
        match self.labels {
            LabelStyle::Off => None,
            LabelStyle::Letters => Some(note::pitch_class_name(midi).to_string()),
            LabelStyle::WithOctave => Some(note::note_name(midi)),
            LabelStyle::Solfege => Some(note::solfege_name(midi).to_string()),
        }
    }

    pub fn draw_keyboard(&self, p: &mut Painter, l: &StageLayout) {
        p.set_target(Target::Scene);
        p.new_layer();
        let kb = l.keyboard;
        let ww = l.white_w;
        // Key bed and fallboard rail.
        p.rect(Rect::new(kb.x, kb.y - 8.0, kb.w, kb.h + 8.0), 0.0, Color::hex(0x050507));
        p.rect_grad(
            Rect::new(kb.x, kb.y - 7.0, kb.w, 6.0),
            0.0,
            Color::hex(0x3A3A40),
            Color::hex(0x16161A),
        );
        p.rect(Rect::new(kb.x, kb.y - 7.0, kb.w, 1.0), 0.0, Color::hexa(0xFFFFFF, 0.18));
        // Felt strip.
        p.rect(Rect::new(kb.x, kb.y - 1.5, kb.w, 2.0), 0.0, Color::hex(0x4A0F12));

        let key_h = kb.h - 2.0;
        let black_h = key_h * 0.63;
        let gap = (ww * 0.06).clamp(1.0, 2.0);

        // White keys.
        for m in LOWEST..=HIGHEST {
            if is_black(m) {
                continue;
            }
            let (x, w) = self.key_x(l, m);
            if x + w < kb.x || x > kb.right() {
                continue;
            }
            let ks = &self.keys[m as usize];
            let shake = (self.time * 60.0).sin() * 3.0 * ks.shake;
            let dy = ks.press * 2.5;
            let r = Rect::new(x + gap * 0.5 + shake, kb.y + dy, w - gap, key_h - dy * 0.3);
            let rad = (ww * 0.12).clamp(2.0, 5.0);
            let pressed_tint = ks.press * 0.12;
            let top = Color::hex(0xE9E5DC).lerp(Color::hex(0xD8D2C4), pressed_tint * 3.0);
            let bot = Color::hex(0xFDFBF6).lerp(Color::hex(0xEDE6D6), pressed_tint * 3.0);
            p.rect_radii(r, [0.0, 0.0, rad, rad], top, bot);
            // Front lip shading.
            p.rect_radii(
                Rect::new(r.x, r.bottom() - 7.0, r.w, 7.0),
                [0.0, 0.0, rad, rad],
                Color::hexa(0x000000, 0.0),
                Color::hexa(0x000000, 0.16 + ks.press * 0.1),
            );
            // Upper shadow from the fallboard.
            p.rect_grad(
                Rect::new(r.x, r.y, r.w, 14.0),
                0.0,
                Color::hexa(0x000000, 0.35),
                Color::hexa(0x000000, 0.0),
            );
            // Lit states.
            let lit = ks.glow.max(if ks.held && !ks.demo_hold { 0.75 } else { 0.0 });
            let demo = ks.demo.max(if ks.held && ks.demo_hold { 0.8 } else { 0.0 });
            if lit > 0.01 {
                p.rect_radii(
                    r,
                    [0.0, 0.0, rad, rad],
                    Color::hex(0xFFC255).mul_alpha(0.55 * lit),
                    Color::hex(0xFFE2A0).mul_alpha(0.35 * lit),
                );
            }
            if demo > 0.01 {
                p.rect_radii(
                    r,
                    [0.0, 0.0, rad, rad],
                    Color::hex(0x8FB2FF).mul_alpha(0.45 * demo),
                    Color::hex(0xC7D8FF).mul_alpha(0.3 * demo),
                );
            }
            if ks.wrong > 0.01 {
                p.rect_radii(
                    r,
                    [0.0, 0.0, rad, rad],
                    Color::hex(0xFF4D5E).mul_alpha(0.6 * ks.wrong),
                    Color::hex(0xFF8A94).mul_alpha(0.4 * ks.wrong),
                );
            }
            if ks.hint {
                let pulse = 0.5 + 0.5 * (self.time * 5.0).sin();
                p.rect_radii(
                    r,
                    [0.0, 0.0, rad, rad],
                    Color::hex(0xFFD27A).mul_alpha(0.15 + 0.25 * pulse),
                    Color::hex(0xFFD27A).mul_alpha(0.35 + 0.3 * pulse),
                );
            }
        }

        // Shadows cast by black keys.
        for m in LOWEST..=HIGHEST {
            if !is_black(m) {
                continue;
            }
            let (x, w) = self.key_x(l, m);
            if x + w < kb.x || x > kb.right() {
                continue;
            }
            p.shadow(
                Rect::new(x + w * 0.1, kb.y + 4.0, w * 0.95, black_h),
                2.0,
                Color::hexa(0x000000, 0.35),
                (ww * 0.18).max(2.0),
            );
        }

        // Labels on white keys.
        let label_size = (ww * 0.38).clamp(8.0, 13.0);
        if self.labels != LabelStyle::Off && ww > 11.0 {
            for m in LOWEST..=HIGHEST {
                if is_black(m) {
                    continue;
                }
                let (x, w) = self.key_x(l, m);
                if x + w < kb.x || x > kb.right() {
                    continue;
                }
                if x < kb.x - 0.5 || x + w > kb.right() + 0.5 {
                    continue; // partly off screen: a clipped label looks broken
                }
                let Some(mut text) = self.label_for(m) else { continue };
                let ks = &self.keys[m as usize];
                let dy = ks.press * 2.5;
                let is_c = m % 12 == 0;
                if self.labels == LabelStyle::WithOctave && !is_c && ww < 24.0 {
                    text = note::pitch_class_name(m).to_string();
                }
                let face = if is_c { Face::SemiBold } else { Face::Medium };
                let size = if is_c { label_size + 0.5 } else { label_size };
                let tw = p.measure(face, size, &text);
                let col = if m == 60 {
                    Color::hex(0xA8701A)
                } else if is_c {
                    Color::hex(0x3A3631)
                } else {
                    Color::hex(0x6E6962)
                };
                let ty = kb.y + key_h - size * 1.9 + dy;
                p.text(face, size, x + (w - tw) * 0.5, ty, col, &text);
                if m == 60 {
                    p.rect(Rect::centered(x + w * 0.5, ty - 6.0, 4.0, 4.0), 2.0, Color::hex(0xC98F2A));
                }
            }
        }

        // Black keys.
        for m in LOWEST..=HIGHEST {
            if !is_black(m) {
                continue;
            }
            let (x, w) = self.key_x(l, m);
            if x + w < kb.x || x > kb.right() {
                continue;
            }
            let ks = &self.keys[m as usize];
            let shake = (self.time * 60.0).sin() * 3.0 * ks.shake;
            let dy = ks.press * 2.0;
            let r = Rect::new(x + shake, kb.y + dy - 1.0, w, black_h - dy * 0.5);
            let rad = (w * 0.12).clamp(1.5, 4.0);
            p.rect_radii(r, [0.0, 0.0, rad, rad], Color::hex(0x18181B), Color::hex(0x2B2B30));
            // Front bevel (lighter face at the bottom).
            let bevel = (r.h * 0.11).max(4.0) * (1.0 - ks.press * 0.5);
            p.rect_radii(
                Rect::new(r.x + 1.0, r.bottom() - bevel, r.w - 2.0, bevel),
                [1.0, 1.0, rad, rad],
                Color::hex(0x3C3C42),
                Color::hex(0x1A1A1D),
            );
            // Top-surface sheen.
            p.rect_grad(
                Rect::new(r.x + r.w * 0.22, r.y + 3.0, r.w * 0.56, r.h - bevel - 8.0),
                r.w * 0.2,
                Color::hexa(0xFFFFFF, 0.0),
                Color::hexa(0xFFFFFF, 0.07),
            );
            // Side highlights.
            p.rect_grad(
                Rect::new(r.x + 1.5, r.y + 2.0, (r.w * 0.16).max(1.0), r.h - bevel - 3.0),
                1.0,
                Color::hexa(0xFFFFFF, 0.03),
                Color::hexa(0xFFFFFF, 0.10),
            );
            let lit = ks.glow.max(if ks.held && !ks.demo_hold { 0.75 } else { 0.0 });
            let demo = ks.demo.max(if ks.held && ks.demo_hold { 0.8 } else { 0.0 });
            if lit > 0.01 {
                p.rect_radii(
                    r,
                    [0.0, 0.0, rad, rad],
                    Color::hex(0xD98A1E).mul_alpha(0.6 * lit),
                    Color::hex(0xFFC255).mul_alpha(0.7 * lit),
                );
            }
            if demo > 0.01 {
                p.rect_radii(
                    r,
                    [0.0, 0.0, rad, rad],
                    Color::hex(0x5D7FD6).mul_alpha(0.5 * demo),
                    Color::hex(0x8FB2FF).mul_alpha(0.6 * demo),
                );
            }
            if ks.wrong > 0.01 {
                p.rect_radii(
                    r,
                    [0.0, 0.0, rad, rad],
                    Color::hex(0xC8303E).mul_alpha(0.7 * ks.wrong),
                    Color::hex(0xFF5F6D).mul_alpha(0.7 * ks.wrong),
                );
            }
            if ks.hint {
                let pulse = 0.5 + 0.5 * (self.time * 5.0).sin();
                p.rect_radii(
                    r,
                    [0.0, 0.0, rad, rad],
                    Color::hex(0xD99A2B).mul_alpha(0.3 + 0.3 * pulse),
                    Color::hex(0xFFD27A).mul_alpha(0.4 + 0.3 * pulse),
                );
            }
        }

        // Emissive glow above lit keys (bloom does the rest).
        for m in LOWEST..=HIGHEST {
            let ks = &self.keys[m as usize];
            let (x, w) = self.key_x(l, m);
            let lit = ks.glow.max(if ks.held && !ks.demo_hold { 0.6 } else { 0.0 });
            if lit > 0.02 {
                p.glow(
                    Rect::new(x + w * 0.15, l.hit_y - 2.0, w * 0.7, 3.0),
                    1.5,
                    Color::hex(0xFFC766).intensity(2.5 * lit),
                    w * 0.6,
                    0.7,
                );
            }
            let demo = ks.demo.max(if ks.held && ks.demo_hold { 0.7 } else { 0.0 });
            if demo > 0.02 {
                p.glow(
                    Rect::new(x + w * 0.15, l.hit_y - 2.0, w * 0.7, 3.0),
                    1.5,
                    Color::hex(0x8FB2FF).intensity(2.0 * demo),
                    w * 0.6,
                    0.7,
                );
            }
        }
        // Warm reflections of the lit keys on the glossy fallboard rail.
        for m in LOWEST..=HIGHEST {
            let ks = &self.keys[m as usize];
            let lit = ks.glow.max(if ks.held && !ks.demo_hold { 0.6 } else { 0.0 });
            if lit < 0.05 {
                continue;
            }
            let (x, w) = self.key_x(l, m);
            p.glow(
                Rect::new(x - w * 0.3, kb.y - 6.0, w * 1.6, 3.0),
                1.5,
                Color::hex(0xFFB940).intensity(0.9 * lit),
                4.0,
                0.5,
            );
        }
        // Soft vignette at the keyboard edges.
        p.rect_grad(
            Rect::new(kb.x, kb.bottom() - 18.0, kb.w, 18.0),
            0.0,
            Color::hexa(0x000000, 0.0),
            Color::hexa(0x000000, 0.35),
        );
    }
}

/// Colours for falling tiles.
pub fn tile_colors(black: bool) -> (Color, Color) {
    if black {
        (Color::hex(0xF2B23F), Color::hex(0xB86A12))
    } else {
        (Color::hex(0xFFDA7E), Color::hex(0xEDA22E))
    }
}

/// Draw a single falling note tile.
pub fn draw_tile(p: &mut Painter, r: Rect, black: bool, state: TileState, label: Option<&str>, time: f32) {
    let (top, bot) = tile_colors(black);
    let rad = (r.w * 0.28).clamp(2.0, 7.0).min(r.h * 0.5);
    match state {
        TileState::Upcoming { next } => {
            let pulse = if next { 0.5 + 0.5 * (time * 6.0).sin() } else { 0.0 };
            let k = 0.97 + 0.06 * pulse;
            p.glow(
                r.shrink(1.0),
                rad,
                bot.intensity(0.45 + 0.25 * pulse),
                12.0 + 6.0 * pulse,
                0.4 + 0.15 * pulse,
            );
            p.rect_full(
                r,
                rad,
                top.intensity(k),
                bot.intensity(k * 0.95),
                Color::hex(0xFFF1CF).intensity(1.3),
                1.0,
                0.0,
                0.0,
            );
            // Lower bevel: a warm shade toward the bottom edge gives depth.
            let lo = (r.h * 0.45).min(18.0);
            p.rect_radii(
                Rect::new(r.x + 1.0, r.bottom() - lo - 1.0, (r.w - 2.0).max(0.0), lo),
                [2.0, 2.0, rad - 1.0, rad - 1.0],
                Color::hexa(0x8A4A00, 0.0),
                Color::hexa(0x8A4A00, 0.28),
            );
            // Glassy sheen on the upper part and a crisp rim of light on top.
            p.rect_radii(
                Rect::new(r.x + 2.0, r.y + 2.0, (r.w - 4.0).max(0.0), (r.h * 0.38).min(15.0)),
                [rad - 1.0, rad - 1.0, 2.0, 2.0],
                Color::hexa(0xFFFFFF, 0.38),
                Color::hexa(0xFFFFFF, 0.0),
            );
            p.rect_radii(
                Rect::new(r.x + rad * 0.6, r.y + 1.0, (r.w - rad * 1.2).max(0.0), 1.5),
                [0.75; 4],
                Color::hexa(0xFFFBEA, 0.85),
                Color::hexa(0xFFFBEA, 0.85),
            );
        }
        TileState::Playing => {
            p.glow(r.expand(1.0), rad, Color::hex(0xFFB940).intensity(1.1), 16.0, 0.6);
            p.rect_full(
                r,
                rad,
                Color::hex(0xFFE09A).intensity(1.12),
                Color::hex(0xFFB53A).intensity(1.1),
                Color::hex(0xFFF3D6).intensity(1.5),
                1.0,
                0.0,
                0.0,
            );
            p.rect_radii(
                Rect::new(r.x + 2.0, r.y + 2.0, (r.w - 4.0).max(0.0), (r.h * 0.35).min(14.0)),
                [rad - 1.0, rad - 1.0, 2.0, 2.0],
                Color::hexa(0xFFFFFF, 0.5),
                Color::hexa(0xFFFFFF, 0.0),
            );
        }
        TileState::Done { fade } => {
            let a = fade.clamp(0.0, 1.0);
            p.rect_full(
                r,
                rad,
                top.mul_alpha(0.25 * a),
                bot.mul_alpha(0.18 * a),
                Color::hexa(0xFFF1CF, 0.25 * a),
                1.0,
                0.0,
                0.0,
            );
        }
        TileState::Missed => {
            p.rect_full(
                r,
                rad,
                Color::hexa(0x8A6C6C, 0.35),
                Color::hexa(0x5C4040, 0.3),
                Color::hexa(0xFF6B6B, 0.35),
                1.0,
                0.0,
                0.0,
            );
        }
        TileState::Demo => {
            p.glow(r.shrink(1.0), rad, Color::hex(0x7FA2FF).intensity(0.6), 12.0, 0.4);
            p.rect_full(
                r,
                rad,
                Color::hex(0xCFDBFF).intensity(1.2),
                Color::hex(0x7FA2FF).intensity(1.1),
                Color::hex(0xE8EEFF).intensity(1.3),
                1.0,
                0.0,
                0.0,
            );
        }
    }
    if let Some(t) = label {
        if r.h >= 22.0 && r.w >= 14.0 {
            let size = (r.w * 0.46).clamp(9.0, 14.0);
            let tw = p.measure(Face::SemiBold, size, t);
            let c = match state {
                TileState::Missed => Color::hexa(0xFFFFFF, 0.5),
                TileState::Done { .. } => Color::hexa(0xFFFFFF, 0.0),
                _ => Color::hex(0x2B1803),
            };
            p.text(Face::SemiBold, size, r.cx() - tw * 0.5, r.bottom() - size * 1.6, c, t);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum TileState {
    Upcoming { next: bool },
    Playing,
    Done { fade: f32 },
    Missed,
    Demo,
}
