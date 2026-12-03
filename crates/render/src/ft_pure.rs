//! The FreeType wrapper's API (`ft.rs`) in pure Rust, for WebAssembly: outlines from
//! ttf-parser, rasterised by `outline.rs`, no hinting. Text comes out within a pixel's
//! antialiasing of the FreeType version, which is what the browser preview needs; exports keep
//! FreeType for Pillow-identical pixels.

use rustybuzz::ttf_parser::{self, GlyphId};

use crate::outline::{rasterize, Outline, Path, P};
use crate::text::Font;

/// A face at a size (variations applied).
pub struct Face<'a> {
    face: ttf_parser::Face<'a>,
    /// Pixels per font unit.
    scale: f64,
}

/// A rendered glyph: coverage rows and its position relative to the pen (FreeType's
/// bitmap_left / bitmap_top).
#[derive(Clone, Debug)]
pub struct GlyphBitmap {
    pub width: usize,
    pub rows: usize,
    pub left: i32,
    pub top: i32,
    pub pixels: Vec<u8>,
}

/// Glyph metrics after loading (26.6 pixels).
#[derive(Clone, Copy, Debug)]
pub struct GlyphMetrics {
    pub hori_advance: i64,
}

fn pix_round(value: i64) -> i64 {
    (value + 32) & -64
}

impl Face<'_> {
    pub fn char_index(&self, char: char) -> u32 {
        self.face.glyph_index(char).map_or(0, |glyph| u32::from(glyph.0))
    }

    pub fn has_kerning(&self) -> bool {
        self.face.tables().kern.is_some()
    }

    /// The `kern` table's x delta in 26.6 pixels, grid-fitted like FT_KERNING_DEFAULT.
    pub fn kerning(&self, left: u32, right: u32) -> Option<i64> {
        let kern = self.face.tables().kern?;
        let (left, right) = (GlyphId(left as u16), GlyphId(right as u16));
        let value = kern
            .subtables
            .into_iter()
            .filter(|table| table.horizontal && !table.variable)
            .find_map(|table| table.glyphs_kerning(left, right))
            .unwrap_or(0);
        Some(pix_round((f64::from(value) * self.scale * 64.0).round() as i64))
    }

    /// The advance, rounded to whole pixels as a hinted FreeType load does.
    pub fn load_glyph(&self, index: u32, _flags: i32) -> Option<GlyphMetrics> {
        let advance = self.face.glyph_hor_advance(GlyphId(index as u16)).unwrap_or(0);
        Some(GlyphMetrics { hori_advance: pix_round((f64::from(advance) * self.scale * 64.0).round() as i64) })
    }

    fn outline(&self, index: u32) -> Path {
        let mut path = Path::default();
        let scale = self.scale;
        let transform = |x: f32, y: f32| P { x: f64::from(x) * scale, y: -f64::from(y) * scale };
        self.face.outline_glyph(GlyphId(index as u16), &mut Outline { path: &mut path, transform: &transform });
        path
    }

    pub fn render_glyph(&self, index: u32, _flags: i32) -> Option<GlyphBitmap> {
        let path = self.outline(index);
        match rasterize(&path) {
            Some(mask) => Some(GlyphBitmap {
                width: mask.width,
                rows: mask.height,
                left: mask.x,
                top: -mask.y,
                pixels: mask.data,
            }),
            None => Some(GlyphBitmap { width: 0, rows: 0, left: 0, top: 0, pixels: Vec::new() }),
        }
    }

    /// FT_GLYPH_BBOX_PIXELS: (x_min, y_min, x_max, y_max) in whole pixels, y up.
    pub fn glyph_cbox(&self, index: u32, _flags: i32) -> Option<(i64, i64, i64, i64)> {
        let path = self.outline(index);
        let Some((x0, y0, x1, y1)) = path.bounds() else { return Some((0, 0, 0, 0)) };
        // Pixel space has y down: flip back.
        Some((x0.floor() as i64, (-y1).floor() as i64, x1.ceil() as i64, (-y0).ceil() as i64))
    }

    /// Size metrics ascender / descender (26.6), grid-fitted like FreeType's.
    pub fn ascender_descender(&self) -> (i64, i64) {
        let ascender = (f64::from(self.face.ascender()) * self.scale * 64.0).round() as i64;
        let descender = (f64::from(self.face.descender()) * self.scale * 64.0).round() as i64;
        ((ascender + 63) & -64, descender & -64)
    }
}

/// Run `action` with the face of `font` at its size.
pub fn with_face<T>(font: &Font, action: impl FnOnce(&Face) -> T) -> Option<T> {
    let mut face = ttf_parser::Face::parse(&font.data, font.face.index).ok()?;
    for (tag, value) in &font.variations {
        face.set_variation(*tag, *value);
    }
    let units = f64::from(face.units_per_em().max(1));
    let face = Face { face, scale: font.size / units };
    Some(action(&face))
}
