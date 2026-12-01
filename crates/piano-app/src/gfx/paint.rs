//! Immediate-mode drawing API. Screens push shapes and text into layers; the
//! renderer uploads and draws them in order every frame.

use super::text::{Face, TextSystem};
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Shape {
    pub rect: [f32; 4],
    pub radii: [f32; 4],
    pub c0: [f32; 4],
    pub c1: [f32; 4],
    pub border: [f32; 4],
    pub p: [f32; 4],
    pub p2: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Glyph {
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub color: [f32; 4],
}

/// Linear RGBA colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub [f32; 4]);

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

impl Color {
    pub const TRANSPARENT: Color = Color([0.0; 4]);
    pub const WHITE: Color = Color([1.0, 1.0, 1.0, 1.0]);

    /// From an sRGB hex value such as 0xF2C35B.
    pub fn hex(h: u32) -> Color {
        let r = ((h >> 16) & 0xff) as f32 / 255.0;
        let g = ((h >> 8) & 0xff) as f32 / 255.0;
        let b = (h & 0xff) as f32 / 255.0;
        Color([srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b), 1.0])
    }

    pub fn hexa(h: u32, a: f32) -> Color {
        Color::hex(h).alpha(a)
    }

    pub fn alpha(self, a: f32) -> Color {
        let mut c = self.0;
        c[3] = a;
        Color(c)
    }

    pub fn mul_alpha(self, a: f32) -> Color {
        let mut c = self.0;
        c[3] *= a;
        Color(c)
    }

    /// Multiply RGB (used for HDR emissive values above 1).
    pub fn intensity(self, k: f32) -> Color {
        let c = self.0;
        Color([c[0] * k, c[1] * k, c[2] * k, c[3]])
    }

    pub fn lerp(self, o: Color, t: f32) -> Color {
        let a = self.0;
        let b = o.0;
        Color([
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
            a[3] + (b[3] - a[3]) * t,
        ])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w * 0.5
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h * 0.5
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn shrink(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }
    pub fn expand(&self, d: f32) -> Rect {
        self.shrink(-d)
    }
    pub fn translate(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn centered(cx: f32, cy: f32, w: f32, h: f32) -> Rect {
        Rect::new(cx - w * 0.5, cy - h * 0.5, w, h)
    }
}

#[derive(Default)]
pub struct Layer {
    pub shapes: Vec<Shape>,
    pub add: Vec<Shape>,
    pub glyphs: Vec<Glyph>,
}

impl Layer {
    fn clear(&mut self) {
        self.shapes.clear();
        self.add.clear();
        self.glyphs.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// HDR scene, bloomed.
    Scene,
    /// Crisp interface on top.
    Ui,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BgParams {
    pub hit_y: f32,
    pub warmth: f32,
    pub dim: f32,
}

/// Icon identifiers matching `shapes.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play = 0,
    Pause = 1,
    Restart = 2,
    Back = 3,
    Gear = 4,
    Star = 5,
    Check = 6,
    #[allow(dead_code)]
    Close = 7,
    Mic = 8,
    Note = 9,
    Tempo = 10,
    Loop = 11,
    Echo = 12,
    Listen = 13,
    Target = 14,
    Learn = 15,
    Diamond = 16,
    Keys = 17,
    Plus = 18,
    Forward = 19,
    Search = 20,
    Speaker = 21,
    #[allow(dead_code)]
    Fullscreen = 22,
}

pub struct Painter {
    pub scene: Vec<Layer>,
    pub ui: Vec<Layer>,
    pub scene_n: usize,
    pub ui_n: usize,
    pub target: Target,
    pub scale: f32,
    /// Logical size of the window.
    pub width: f32,
    pub height: f32,
    pub bg: BgParams,
    pub time: f32,
    pub text: TextSystem,
}

impl Painter {
    pub fn new(text: TextSystem) -> Self {
        Painter {
            scene: Vec::new(),
            ui: Vec::new(),
            scene_n: 0,
            ui_n: 0,
            target: Target::Ui,
            scale: 1.0,
            width: 1280.0,
            height: 720.0,
            bg: BgParams::default(),
            time: 0.0,
            text,
        }
    }

    pub fn begin(&mut self, width: f32, height: f32, scale: f32, time: f32) {
        self.width = width;
        self.height = height;
        self.scale = scale;
        self.time = time;
        for l in self.scene.iter_mut().chain(self.ui.iter_mut()) {
            l.clear();
        }
        self.scene_n = 0;
        self.ui_n = 0;
        self.bg = BgParams {
            hit_y: height,
            warmth: 0.0,
            dim: 0.0,
        };
        self.set_target(Target::Scene);
        self.new_layer();
        self.set_target(Target::Ui);
        self.new_layer();
    }

    pub fn screen(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }

    pub fn set_target(&mut self, t: Target) {
        self.target = t;
    }

    /// Start a new layer on the current target: it draws above everything before it.
    pub fn new_layer(&mut self) {
        let (layers, n) = match self.target {
            Target::Scene => (&mut self.scene, &mut self.scene_n),
            Target::Ui => (&mut self.ui, &mut self.ui_n),
        };
        if layers.len() <= *n {
            layers.push(Layer::default());
        }
        layers[*n].clear();
        *n += 1;
    }

    fn layer(&mut self) -> &mut Layer {
        match self.target {
            Target::Scene => {
                if self.scene_n == 0 {
                    self.new_layer();
                }
                &mut self.scene[self.scene_n - 1]
            }
            Target::Ui => {
                if self.ui_n == 0 {
                    self.new_layer();
                }
                &mut self.ui[self.ui_n - 1]
            }
        }
    }

    pub fn push(&mut self, mut sh: Shape, additive: bool) {
        let s = self.scale;
        for v in &mut sh.rect {
            *v *= s;
        }
        for v in &mut sh.radii {
            *v *= s;
        }
        sh.p[0] *= s; // border width
        sh.p[1] *= s; // softness
        let l = self.layer();
        if additive {
            l.add.push(sh);
        } else {
            l.shapes.push(sh);
        }
    }

    fn base(r: Rect, radius: f32, c0: Color, c1: Color) -> Shape {
        Shape {
            rect: [r.x, r.y, r.w, r.h],
            radii: [radius; 4],
            c0: c0.0,
            c1: c1.0,
            border: [0.0; 4],
            p: [0.0, 0.0, 0.0, 0.0],
            p2: [0.0, 1.0, 0.0, 0.0],
        }
    }

    pub fn rect(&mut self, r: Rect, radius: f32, c: Color) {
        self.push(Self::base(r, radius, c, c), false);
    }

    pub fn rect_grad(&mut self, r: Rect, radius: f32, top: Color, bottom: Color) {
        self.push(Self::base(r, radius, top, bottom), false);
    }

    pub fn rect_radii(&mut self, r: Rect, radii: [f32; 4], top: Color, bottom: Color) {
        let mut s = Self::base(r, 0.0, top, bottom);
        s.radii = radii;
        self.push(s, false);
    }

    pub fn rect_border(&mut self, r: Rect, radius: f32, fill: Color, border: Color, width: f32) {
        let mut s = Self::base(r, radius, fill, fill);
        s.border = border.0;
        s.p[0] = width;
        self.push(s, false);
    }

    pub fn rect_full(&mut self, r: Rect, radius: f32, top: Color, bottom: Color, border: Color, bw: f32, glow: f32, glow_amt: f32) {
        let mut s = Self::base(r, radius, top, bottom);
        s.border = border.0;
        s.p = [bw, glow, 0.0, glow_amt];
        self.push(s, false);
    }

    /// Additive glow blob (core + exponential halo of `soft` pixels).
    pub fn glow(&mut self, r: Rect, radius: f32, c: Color, soft: f32, halo: f32) {
        let mut s = Self::base(r, radius, c, c);
        s.p = [0.0, soft, 1.0, halo];
        self.push(s, true);
    }

    /// Additive glow, rotated (radians).
    pub fn glow_rot(&mut self, r: Rect, radius: f32, c: Color, soft: f32, halo: f32, angle: f32) {
        let mut s = Self::base(r, radius, c, c);
        s.p = [0.0, soft, 1.0, halo];
        s.p2[0] = angle;
        self.push(s, true);
    }

    /// Alpha-blended soft blob (shadows).
    pub fn shadow(&mut self, r: Rect, radius: f32, c: Color, soft: f32) {
        let mut s = Self::base(r, radius, c, c);
        s.p = [0.0, soft, 1.0, 1.0];
        self.push(s, false);
    }

    pub fn icon(&mut self, icon: Icon, r: Rect, c: Color) {
        let mut s = Self::base(r, 0.0, c, c);
        s.p = [0.0, 0.0, 2.0, icon as u32 as f32];
        self.push(s, false);
    }

    pub fn icon_glow(&mut self, icon: Icon, r: Rect, c: Color, soft: f32) {
        let mut s = Self::base(r, 0.0, c, c);
        s.p = [0.0, soft, 2.0, icon as u32 as f32];
        self.push(s, false);
    }

    /// Progress ring (fraction 0..1).
    pub fn ring(&mut self, r: Rect, thickness: f32, frac: f32, on: Color, track: Color) {
        let mut s = Self::base(r, 0.0, on, on);
        s.border = track.0;
        s.p = [thickness, 0.0, 3.0, frac];
        self.push(s, false);
    }

    /// Frosted glass panel (UI target only).
    pub fn glass(&mut self, r: Rect, radius: f32, tint: Color, border: Color, opacity: f32) {
        let mut s = Self::base(r, radius, tint, tint);
        s.border = border.0;
        s.p = [1.0, 0.0, 4.0, 0.0];
        s.p2[1] = opacity;
        self.push(s, false);
    }

    // ---------- text ----------

    pub fn measure(&mut self, face: Face, size: f32, text: &str) -> f32 {
        self.text.measure(face, size * self.scale, text) / self.scale
    }

    pub fn line_height(&mut self, face: Face, size: f32) -> f32 {
        self.text.line_height(face, size * self.scale) / self.scale
    }

    /// Draw text with its top-left at (x, y). Returns the advance width.
    pub fn text(&mut self, face: Face, size: f32, x: f32, y: f32, c: Color, text: &str) -> f32 {
        let s = self.scale;
        let mut glyphs = std::mem::take(&mut self.layer().glyphs);
        let w = self
            .text
            .layout(face, size * s, (x * s).round(), (y * s).round(), c.0, text, &mut glyphs);
        self.layer().glyphs = glyphs;
        w / s
    }

    pub fn text_centered(&mut self, face: Face, size: f32, r: Rect, c: Color, text: &str) {
        let w = self.measure(face, size, text);
        let h = self.line_height(face, size);
        self.text(face, size, r.cx() - w * 0.5, r.cy() - h * 0.5, c, text);
    }

    pub fn text_right(&mut self, face: Face, size: f32, right: f32, y: f32, c: Color, text: &str) {
        let w = self.measure(face, size, text);
        self.text(face, size, right - w, y, c, text);
    }

    /// Left-aligned, vertically centred in `r`.
    pub fn text_vcenter(&mut self, face: Face, size: f32, x: f32, r: Rect, c: Color, text: &str) -> f32 {
        let h = self.line_height(face, size);
        self.text(face, size, x, r.cy() - h * 0.5, c, text)
    }

    /// Text clipped with an ellipsis to `max_w`.
    pub fn text_fit(&mut self, face: Face, size: f32, x: f32, y: f32, max_w: f32, c: Color, text: &str) {
        if self.measure(face, size, text) <= max_w {
            self.text(face, size, x, y, c, text);
            return;
        }
        let mut s: String = text.to_string();
        while !s.is_empty() && self.measure(face, size, &(s.clone() + "…")) > max_w {
            s.pop();
        }
        s = s.trim_end().to_string() + "…";
        self.text(face, size, x, y, c, &s);
    }

    /// Shrink the font (down to `min_size`) to fit, then ellipsize.
    pub fn text_fit_shrink(&mut self, face: Face, size: f32, min_size: f32, x: f32, y: f32, max_w: f32, c: Color, text: &str) {
        let mut s = size;
        while s > min_size && self.measure(face, s, text) > max_w {
            s -= 0.5;
        }
        let dy = (size - s) * 0.55;
        self.text_fit(face, s, x, y + dy, max_w, c, text);
    }

    /// Wrap text into lines no wider than `max_w`; returns the height used.
    pub fn text_wrapped(&mut self, face: Face, size: f32, x: f32, y: f32, max_w: f32, line_gap: f32, c: Color, text: &str) -> f32 {
        let lh = self.line_height(face, size) + line_gap;
        let mut line = String::new();
        let mut yy = y;
        for word in text.split_whitespace() {
            let cand = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if self.measure(face, size, &cand) > max_w && !line.is_empty() {
                self.text(face, size, x, yy, c, &line);
                yy += lh;
                line = word.to_string();
            } else {
                line = cand;
            }
        }
        if !line.is_empty() {
            self.text(face, size, x, yy, c, &line);
            yy += lh;
        }
        yy - y
    }
}
