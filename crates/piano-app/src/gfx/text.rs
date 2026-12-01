//! Font rasterisation into a glyph atlas and simple text layout.

use super::paint::Glyph;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Regular,
    Medium,
    SemiBold,
    /// Display serif for titles.
    Serif,
}

const ATLAS: u32 = 2048;

#[derive(Clone, Copy)]
struct GlyphInfo {
    uv: [f32; 4],
    w: f32,
    h: f32,
    xmin: f32,
    ymin: f32,
    advance: f32,
}

pub struct TextSystem {
    fonts: Vec<fontdue::Font>,
    cache: HashMap<(Face, char, u32), GlyphInfo>,
    pub pixels: Vec<u8>,
    /// Rows [y0, y1) of the atlas that changed since the last upload.
    pub dirty: Option<(u32, u32)>,
    shelf_x: u32,
    shelf_y: u32,
    shelf_h: u32,
    pub generation: u64,
}

fn face_index(f: Face) -> usize {
    match f {
        Face::Regular => 0,
        Face::Medium => 1,
        Face::SemiBold => 2,
        Face::Serif => 3,
    }
}

impl TextSystem {
    pub fn new() -> Self {
        let load = |b: &[u8]| fontdue::Font::from_bytes(b, fontdue::FontSettings::default()).expect("font");
        let fonts = vec![
            load(include_bytes!("../../../../assets/fonts/Inter-Regular.ttf")),
            load(include_bytes!("../../../../assets/fonts/Inter-Medium.ttf")),
            load(include_bytes!("../../../../assets/fonts/Inter-SemiBold.ttf")),
            load(include_bytes!("../../../../assets/fonts/DMSerifDisplay-Regular.ttf")),
        ];
        TextSystem {
            fonts,
            cache: HashMap::new(),
            pixels: vec![0; (ATLAS * ATLAS) as usize],
            dirty: None,
            shelf_x: 1,
            shelf_y: 1,
            shelf_h: 0,
            generation: 0,
        }
    }

    pub fn atlas_size(&self) -> u32 {
        ATLAS
    }

    fn reset(&mut self) {
        self.cache.clear();
        self.pixels.fill(0);
        self.shelf_x = 1;
        self.shelf_y = 1;
        self.shelf_h = 0;
        self.dirty = Some((0, ATLAS));
        self.generation += 1;
    }

    fn glyph(&mut self, face: Face, ch: char, px: u32) -> GlyphInfo {
        if let Some(g) = self.cache.get(&(face, ch, px)) {
            return *g;
        }
        let font = &self.fonts[face_index(face)];
        let (m, bitmap) = font.rasterize(ch, px as f32);
        let (w, h) = (m.width as u32, m.height as u32);
        if self.shelf_x + w + 1 >= ATLAS {
            self.shelf_x = 1;
            self.shelf_y += self.shelf_h + 1;
            self.shelf_h = 0;
        }
        if self.shelf_y + h + 1 >= ATLAS {
            self.reset();
            return self.glyph(face, ch, px);
        }
        let (x0, y0) = (self.shelf_x, self.shelf_y);
        for row in 0..h {
            let dst = ((y0 + row) * ATLAS + x0) as usize;
            let src = (row * w) as usize;
            self.pixels[dst..dst + w as usize].copy_from_slice(&bitmap[src..src + w as usize]);
        }
        self.shelf_x += w + 1;
        self.shelf_h = self.shelf_h.max(h);
        let d = self.dirty.get_or_insert((y0, y0 + h));
        d.0 = d.0.min(y0);
        d.1 = d.1.max(y0 + h);
        let a = ATLAS as f32;
        let info = GlyphInfo {
            uv: [x0 as f32 / a, y0 as f32 / a, w as f32 / a, h as f32 / a],
            w: w as f32,
            h: h as f32,
            xmin: m.xmin as f32,
            ymin: m.ymin as f32,
            advance: m.advance_width,
        };
        self.cache.insert((face, ch, px), info);
        info
    }

    fn ascent(&self, face: Face, px: f32) -> f32 {
        self.fonts[face_index(face)]
            .horizontal_line_metrics(px)
            .map(|m| m.ascent)
            .unwrap_or(px * 0.8)
    }

    pub fn line_height(&self, face: Face, px: f32) -> f32 {
        let m = self.fonts[face_index(face)].horizontal_line_metrics(px);
        m.map(|m| m.ascent - m.descent).unwrap_or(px * 1.2)
    }

    pub fn measure(&mut self, face: Face, px: f32, text: &str) -> f32 {
        let p = px.round().max(1.0) as u32;
        let font = &self.fonts[face_index(face)];
        let mut w = 0.0;
        let mut prev: Option<char> = None;
        for ch in text.chars() {
            if let Some(pc) = prev {
                w += font.horizontal_kern(pc, ch, p as f32).unwrap_or(0.0);
            }
            w += font.metrics(ch, p as f32).advance_width;
            prev = Some(ch);
        }
        w
    }

    /// Lay out a single line with its top-left at (x, y) in physical pixels.
    pub fn layout(&mut self, face: Face, px: f32, x: f32, y: f32, color: [f32; 4], text: &str, out: &mut Vec<Glyph>) -> f32 {
        let p = px.round().max(1.0) as u32;
        let baseline = (y + self.ascent(face, p as f32)).round();
        let mut pen = x;
        let mut prev: Option<char> = None;
        for ch in text.chars() {
            if let Some(pc) = prev {
                pen += self.fonts[face_index(face)].horizontal_kern(pc, ch, p as f32).unwrap_or(0.0);
            }
            let g = self.glyph(face, ch, p);
            if g.w > 0.0 && g.h > 0.0 {
                let gx = (pen + g.xmin).round();
                let gy = baseline - g.ymin - g.h;
                out.push(Glyph {
                    rect: [gx, gy, g.w, g.h],
                    uv: g.uv,
                    color,
                });
            }
            pen += g.advance;
            prev = Some(ch);
        }
        pen - x
    }
}
