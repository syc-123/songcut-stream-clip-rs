//! Text measuring that agrees with Pillow (FreeType + Raqm/HarfBuzz) to the 1/64 pixel, so
//! that `fit_text`, `wrap_text` and the ASS layout cut lines at the same characters as 存档1.

use std::collections::HashMap;
use std::sync::Arc;

use rustybuzz::ttf_parser::{self, GlyphId, Tag};

use crate::fonts::{self, FaceRef};
use crate::image::Gray;

/// One laid-out glyph (Pillow GlyphInfo): glyph index and 26.6 pixel advance / offsets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlyphInfo {
    pub index: u32,
    pub x_advance: i64,
    pub x_offset: i64,
    pub y_offset: i64,
}

/// Pillow PIXEL(): 26.6 to whole pixels, rounded.
fn pixel(value: i64) -> i64 {
    ((value + 32) & -64) >> 6
}

/// The text box of laid-out glyphs (bounding_box_and_anchors, horizontal text):
/// (width, height, x_offset, y_offset). `None` for an unknown anchor.
fn bounding_box(face: &crate::ft::Face, glyphs: &[GlyphInfo], anchor: &str) -> Option<(i64, i64, i64, i64)> {
    let (mut position, mut x_min, mut x_max, mut y_min, mut y_max) = (0i64, 0i64, 0i64, 0i64, 0i64);
    for glyph in glyphs {
        let px = pixel(position + glyph.x_offset);
        let py = pixel(glyph.y_offset);
        position += glyph.x_advance;
        x_max = x_max.max(pixel(position));
        let (bx_min, by_min, bx_max, by_max) = face.glyph_cbox(glyph.index, 0)?;
        x_max = x_max.max(bx_max + px);
        x_min = x_min.min(bx_min + px);
        y_max = y_max.max(by_max + py);
        y_min = y_min.min(by_min + py);
    }
    let anchor: Vec<char> = anchor.chars().collect();
    if anchor.len() != 2 {
        return None;
    }
    let (mut x_anchor, mut y_anchor) = (0, 0);
    if !glyphs.is_empty() {
        x_anchor = match anchor[0] {
            'l' => 0,
            'm' => pixel(position / 2),
            'r' => pixel(position),
            _ => return None,
        };
        let (ascender, descender) = face.ascender_descender();
        y_anchor = match anchor[1] {
            'a' => pixel(ascender),
            't' => y_max,
            'm' => pixel((ascender + descender) / 2),
            's' => 0,
            'b' => y_min,
            'd' => pixel(descender),
            _ => return None,
        };
    }
    Some((x_max - x_min, y_max - y_min, -x_anchor + x_min, -(-y_anchor + y_max)))
}

/// font_render_impl for mode "L" without stroke.
fn render_glyphs(
    face: &crate::ft::Face,
    glyphs: &[GlyphInfo],
    anchor: &str,
    start: (f64, f64),
) -> Option<(Gray, (i32, i32))> {
    let (width, height, x_offset, y_offset) = bounding_box(face, glyphs, anchor)?;
    let (x_start, y_start) = (start.0 as f32, start.1 as f32);
    let width = width + f64::from(x_start).ceil() as i64;
    let height = height + f64::from(y_start).ceil() as i64;
    let mut mask = Gray::new(width.max(0) as u32, height.max(0) as u32);
    let offset = (x_offset as i32, y_offset as i32);
    if glyphs.is_empty() || width <= 0 || height <= 0 {
        return Some((mask, offset));
    }
    // x_min and y_max of the rendered bitmaps.
    let (mut x, mut x_min, mut y_max) = (0i64, 0i64, 0i64);
    for glyph in glyphs {
        let px = pixel(x + glyph.x_offset);
        let py = pixel(glyph.y_offset);
        let bitmap = face.render_glyph(glyph.index, 0)?;
        y_max = y_max.max(i64::from(bitmap.top) + py);
        x_min = x_min.min(i64::from(bitmap.left) + px);
        x += glyph.x_advance;
    }
    // Pen position at the text origin (C float arithmetic, rounded half away from zero).
    let mut x = f64::from((-x_min as f32 + x_start) * 64.0).round() as i64;
    let y = f64::from((-y_max as f32 - y_start) * 64.0).round() as i64;
    let (mask_width, mask_height) = (mask.width as i64, mask.height as i64);
    for glyph in glyphs {
        let px = pixel(x + glyph.x_offset);
        let py = pixel(y + glyph.y_offset);
        let bitmap = face.render_glyph(glyph.index, 0)?;
        let xx = px + i64::from(bitmap.left);
        let mut yy = -(py + i64::from(bitmap.top));
        let x0 = if xx < 0 { -xx } else { 0 };
        let x1 = (bitmap.width as i64).min(mask_width - xx);
        for row in 0..bitmap.rows {
            if yy >= 0 && yy < mask_height {
                for k in x0.max(0)..x1.max(0) {
                    let source = u32::from(bitmap.pixels[row * bitmap.width + k as usize]);
                    if source == 0 {
                        continue;
                    }
                    let index = (yy * mask_width + xx + k) as usize;
                    let target = u32::from(mask.data[index]);
                    mask.data[index] = if target > 0 {
                        let tmp = target * (255 - source) + 128;
                        (source + (((tmp >> 8) + tmp) >> 8)).min(255) as u8
                    } else {
                        source as u8
                    };
                }
            }
            yy += 1;
        }
        x += glyph.x_advance;
    }
    Some((mask, offset))
}

/// A font face at a pixel size (Pillow `ImageFont.truetype(path, size, index)`).
#[derive(Clone)]
pub struct Font {
    pub data: Arc<Vec<u8>>,
    pub face: FaceRef,
    pub size: f64,
    /// Variation axis values (only the serif theme font sets weight 700).
    pub variations: Vec<(Tag, f32)>,
    /// Pillow's "basic" layout (hinted FreeType advances, no shaping): Pillow's built-in
    /// fallback font, and every font where Pillow has no Raqm (see `pillow_has_raqm`).
    pub basic_layout: bool,
}

/// Whether the Python studio's Pillow lays text out with Raqm (HarfBuzz). Pillow's Windows
/// wheels ship Raqm without the FriBiDi library it needs, so there `ImageFont` falls back to
/// the basic layout; the Linux and macOS wheels have it. `SONGCUT_TEXT_LAYOUT=raqm|basic`
/// overrides this (parity probes against a Pillow built the other way).
pub fn pillow_has_raqm() -> bool {
    static RAQM: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *RAQM.get_or_init(|| match std::env::var("SONGCUT_TEXT_LAYOUT").as_deref() {
        Ok("raqm") => true,
        Ok("basic") => false,
        _ => !cfg!(windows),
    })
}

impl std::fmt::Debug for Font {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Font").field("face", &self.face).field("size", &self.size).finish()
    }
}

impl Font {
    pub fn load(face: &FaceRef, size: f64) -> Option<Font> {
        let data = fonts::font_data(&face.path)?;
        ttf_parser::Face::parse(&data, face.index).ok()?;
        Some(Font { data, face: face.clone(), size, variations: Vec::new(), basic_layout: !pillow_has_raqm() })
    }

    /// A theme font (common.py `font(name, size)`); when it is not installed, Pillow's built-in
    /// font (`ImageFont.load_default(size)`), like the Python studio.
    pub fn theme(name: &str, size: f64) -> Option<Font> {
        let Some(path) = fonts::theme_font_path(name) else {
            return Some(Font::pillow_default(size));
        };
        let mut font = Font::load(&FaceRef { path: path.clone(), index: 0 }, size)?;
        if path.file_name().is_some_and(|file| file == "NotoSerifSC-VF.ttf") {
            // Pillow set_variation_by_axes([700]): the first axis (weight) at 700.
            if let Some(axis) = font.face_ref().variation_axes().into_iter().next() {
                font.variations.push((axis.tag, 700.0));
            }
        }
        Some(font)
    }

    /// Pillow's built-in font: the reduced Aileron Regular embedded in ImageFont.load_default.
    pub fn pillow_default(size: f64) -> Font {
        static DATA: std::sync::OnceLock<Arc<Vec<u8>>> = std::sync::OnceLock::new();
        let data = DATA.get_or_init(|| Arc::new(include_bytes!("../assets/pillow-default-aileron.ttf").to_vec()));
        let face = FaceRef { path: "<pillow-default>".into(), index: 0 };
        Font { data: data.clone(), face, size, variations: Vec::new(), basic_layout: true }
    }

    /// common.py `family_font`: a chosen family, else the theme font `fallback`.
    pub fn family(family: &str, size: f64, bold: bool, fallback: &str) -> Option<Font> {
        if !family.is_empty() {
            if let Some(face) = fonts::registry().font_face(family, bold) {
                return Font::load(face, size);
            }
        }
        let name = if bold && fallback == "sans" { "sans_bold".to_string() } else { fallback.to_string() };
        Font::theme(&name, size)
    }

    pub fn with_size(&self, size: f64) -> Font {
        Font { size, ..self.clone() }
    }

    fn face_ref(&self) -> ttf_parser::Face<'_> {
        let mut face = ttf_parser::Face::parse(&self.data, self.face.index).expect("checked in Font::load");
        for (tag, value) in &self.variations {
            face.set_variation(*tag, *value);
        }
        face
    }

    /// The requested size in 26.6 pixels (FreeType FT_Request_Size).
    fn size_26_6(&self) -> i64 {
        (self.size * 64.0) as i64
    }

    /// FreeType's 16.16 x/y scale for this size.
    fn scale(&self, upem: i64) -> i64 {
        div_fix(self.size_26_6(), upem)
    }

    /// Advance width of `text` in pixels (Pillow `getlength`).
    pub fn length(&self, text: &str) -> f64 {
        self.layout(text).iter().map(|glyph| glyph.x_advance).sum::<i64>() as f64 / 64.0
    }

    /// Glyphs with their 26.6 advances and offsets, like Pillow's `text_layout`.
    pub fn layout(&self, text: &str) -> Vec<GlyphInfo> {
        if text.is_empty() {
            return Vec::new();
        }
        // Layouts are pure in (font file, face, size, variations, mode, text); measuring repeats
        // the same strings a lot (fit_text, every rebuild of the live preview).
        type Key = (std::path::PathBuf, u32, u64, Vec<(Tag, u32)>, bool, String);
        thread_local! {
            static LAYOUTS: std::cell::RefCell<HashMap<Key, Vec<GlyphInfo>>> = std::cell::RefCell::new(HashMap::new());
        }
        let key: Key = (
            self.face.path.clone(),
            self.face.index,
            self.size.to_bits(),
            self.variations.iter().map(|(tag, value)| (*tag, value.to_bits())).collect(),
            self.basic_layout,
            text.to_string(),
        );
        if let Some(found) = LAYOUTS.with(|cache| cache.borrow().get(&key).cloned()) {
            return found;
        }
        let glyphs = if self.basic_layout { self.basic_layout(text) } else { self.raqm_layout(text) };
        LAYOUTS.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() > 20_000 {
                cache.clear();
            }
            cache.insert(key, glyphs.clone());
        });
        glyphs
    }

    /// Raqm + HarfBuzz (hb_ft without hinting) layout.
    fn raqm_layout(&self, text: &str) -> Vec<GlyphInfo> {
        let face = self.face_ref();
        let upem = i64::from(face.units_per_em());
        let shaper = rustybuzz::Face::from_face(face.clone());
        let ft_scale = self.scale(upem);
        // HarfBuzz hb_ft: the font scale is derived from FreeType's, positions use em_mult.
        let hb_scale = (ft_scale * upem + (1 << 15)) >> 16;
        let em_mult = (hb_scale << 16) / upem;
        let em_scale = |value: i64| (value * em_mult + 32768) >> 16;
        // Fonts with only an old-style 'kern' table: HarfBuzz scales each pair's kerning before
        // splitting it between the two glyphs, so it is applied here from the table directly.
        let kern_tag = Tag::from_bytes(b"kern");
        let gpos_kern = face.tables().gpos.is_some_and(|gpos| gpos.features.into_iter().any(|f| f.tag == kern_tag));
        let legacy_kern = face.tables().kern.filter(|_| !gpos_kern);
        let features: Vec<rustybuzz::Feature> =
            if legacy_kern.is_some() { vec![rustybuzz::Feature::new(kern_tag, 0, ..)] } else { Vec::new() };
        let mut glyphs = Vec::new();
        for (range, script) in script_runs(text) {
            let mut buffer = rustybuzz::UnicodeBuffer::new();
            buffer.push_str(&text[range.clone()]);
            buffer.set_pre_context(&text[..range.start]);
            buffer.set_post_context(&text[range.end..]);
            buffer.set_direction(rustybuzz::Direction::LeftToRight);
            if let Some(script) = script {
                buffer.set_script(script);
            }
            buffer.set_flags(
                rustybuzz::BufferFlags::BEGINNING_OF_TEXT
                    | rustybuzz::BufferFlags::END_OF_TEXT
                    | rustybuzz::BufferFlags::REMOVE_DEFAULT_IGNORABLES,
            );
            let shaped = rustybuzz::shape(&shaper, &features, buffer);
            let start = glyphs.len();
            for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
                let glyph = GlyphId(info.glyph_id as u16);
                let nominal = i64::from(face.glyph_hor_advance(glyph).unwrap_or(0));
                // Advance: FreeType FT_Get_Advance (unhinted, 16.16) rounded to 26.6 by hb_ft;
                // kerning and other GPOS adjustments: HarfBuzz scaled by em_mult.
                let advance = (((nominal * ft_scale + 32) >> 6) + 512) >> 10;
                glyphs.push(GlyphInfo {
                    index: info.glyph_id,
                    x_advance: advance + em_scale(i64::from(position.x_advance) - nominal),
                    x_offset: em_scale(i64::from(position.x_offset)),
                    y_offset: em_scale(i64::from(position.y_offset)),
                });
            }
            if let Some(kern) = legacy_kern {
                for i in start + 1..glyphs.len() {
                    let (left, right) = (GlyphId(glyphs[i - 1].index as u16), GlyphId(glyphs[i].index as u16));
                    for subtable in kern.subtables {
                        if subtable.horizontal && !subtable.variable && !subtable.has_cross_stream {
                            let value = i64::from(subtable.glyphs_kerning(left, right).unwrap_or(0));
                            if value == 0 {
                                continue;
                            }
                            let kern = em_scale(value);
                            let (first, second) = (kern >> 1, kern - (kern >> 1));
                            glyphs[i - 1].x_advance += first;
                            glyphs[i].x_advance += second;
                            glyphs[i].x_offset += second;
                        }
                    }
                }
            }
        }
        glyphs
    }

    /// Pillow text_layout_fallback: hinted FreeType advances plus (oddly scaled) legacy kerning.
    fn basic_layout(&self, text: &str) -> Vec<GlyphInfo> {
        let glyphs = crate::ft::with_face(self, |face| {
            let has_kerning = face.has_kerning();
            let mut glyphs: Vec<GlyphInfo> = Vec::new();
            let mut last_index = 0;
            for char in text.chars() {
                let index = face.char_index(char);
                let metrics = face.load_glyph(index, 0)?;
                if has_kerning && last_index != 0 && index != 0 {
                    if let (Some(delta), Some(previous)) = (face.kerning(last_index, index), glyphs.last_mut()) {
                        // Pillow adds whole pixels to a 26.6 advance here.
                        previous.x_advance += ((delta + 32) & -64) >> 6;
                    }
                }
                glyphs.push(GlyphInfo { index, x_advance: metrics.hori_advance, x_offset: 0, y_offset: 0 });
                last_index = index;
            }
            Some(glyphs)
        });
        glyphs.flatten().unwrap_or_default()
    }

    /// Pillow `font.render(text, mode "L", anchor, start)`: the text's coverage mask and the
    /// offset of its top-left corner from the anchor point.
    pub fn render(&self, text: &str, anchor: &str, start: (f64, f64)) -> Option<(Gray, (i32, i32))> {
        let glyphs = self.layout(text);
        crate::ft::with_face(self, |face| render_glyphs(face, &glyphs, anchor, start)).flatten()
    }

    /// Render explicit glyphs (debugging and parity probes).
    pub fn render_layout(&self, glyphs: &[GlyphInfo], anchor: &str) -> Option<(Gray, (i32, i32))> {
        crate::ft::with_face(self, |face| render_glyphs(face, glyphs, anchor, (0.0, 0.0))).flatten()
    }

    /// Pillow `font.getbbox(text)` (mode "L", anchor "la"): (left, top, right, bottom).
    pub fn bbox(&self, text: &str) -> Option<(i64, i64, i64, i64)> {
        let glyphs = self.layout(text);
        let (width, height, x_offset, y_offset) =
            crate::ft::with_face(self, |face| bounding_box(face, &glyphs, "la")).flatten()?;
        Some((x_offset, y_offset, x_offset + width, y_offset + height))
    }

    /// (ascent, descent) in whole pixels (Pillow `getmetrics`).
    pub fn metrics(&self) -> (i64, i64) {
        let face = self.face_ref();
        let upem = i64::from(face.units_per_em());
        let (ascender, descender) = design_ascender_descender(&face);
        let scale = self.scale(upem);
        // FreeType ft_recompute_scaled_metrics: ascender rounded up, descender down.
        let (ascent, descent) = (pix_ceil(mul_fix(ascender, scale)), pix_floor(mul_fix(descender, scale)));
        (ascent >> 6, -(descent >> 6))
    }
}

/// FreeType face->ascender / descender in font units: OS/2 typo metrics when the font sets
/// USE_TYPO_METRICS, else hhea, else OS/2 typo, else OS/2 win.
fn design_ascender_descender(face: &ttf_parser::Face) -> (i64, i64) {
    let read_i16 = |table: &[u8], offset: usize| i64::from(i16::from_be_bytes([table[offset], table[offset + 1]]));
    if let Some(os2) = face.raw_face().table(Tag::from_bytes(b"OS/2")).filter(|t| t.len() >= 72) {
        let fs_selection = u16::from_be_bytes([os2[62], os2[63]]);
        if fs_selection & 128 != 0 {
            return (read_i16(os2, 68), read_i16(os2, 70));
        }
    }
    let hhea = face.raw_face().table(Tag::from_bytes(b"hhea"));
    let (ascender, descender) = hhea.filter(|t| t.len() >= 8).map_or((0, 0), |t| (read_i16(t, 4), read_i16(t, 6)));
    if ascender != 0 || descender != 0 {
        return (ascender, descender);
    }
    let Some(os2) = face.raw_face().table(Tag::from_bytes(b"OS/2")).filter(|t| t.len() >= 78) else {
        return (0, 0);
    };
    let (typo_ascender, typo_descender) = (read_i16(os2, 68), read_i16(os2, 70));
    if typo_ascender != 0 || typo_descender != 0 {
        return (typo_ascender, typo_descender);
    }
    let read_u16 = |offset: usize| i64::from(u16::from_be_bytes([os2[offset], os2[offset + 1]]));
    (read_u16(74), -read_u16(76))
}

fn div_fix(a: i64, b: i64) -> i64 {
    // FT_DivFix: (a << 16) / b, rounded.
    let sign = if (a < 0) != (b < 0) { -1 } else { 1 };
    let (a, b) = (a.abs(), b.abs());
    sign * (((a << 16) + (b >> 1)) / b)
}

fn mul_fix(a: i64, b: i64) -> i64 {
    // FT_MulFix: (a * b) >> 16, rounded half away from zero.
    let sign = if (a < 0) != (b < 0) { -1 } else { 1 };
    sign * ((a.abs() * b.abs() + 0x8000) >> 16)
}

fn pix_ceil(value: i64) -> i64 {
    (value + 63) & !63
}

fn pix_floor(value: i64) -> i64 {
    value & !63
}

/// Paired punctuation that takes the script of its opening partner (libraqm paired_chars).
const PAIRED: [u32; 34] = [
    0x28, 0x29, 0x3c, 0x3e, 0x5b, 0x5d, 0x7b, 0x7d, 0xab, 0xbb, 0x2018, 0x2019, 0x201c, 0x201d, 0x2039, 0x203a, 0x3008,
    0x3009, 0x300a, 0x300b, 0x300c, 0x300d, 0x300e, 0x300f, 0x3010, 0x3011, 0x3014, 0x3015, 0x3016, 0x3017, 0x3018,
    0x3019, 0x301a, 0x301b,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CharScript {
    Common,
    Inherited,
    Real(unicode_script::Script),
}

fn char_script(char: char) -> CharScript {
    use unicode_general_category::{get_general_category, GeneralCategory};
    use unicode_script::{Script, UnicodeScript};
    // Combining marks inherit the script of their base, regardless of their own script.
    if get_general_category(char) == GeneralCategory::NonspacingMark {
        return CharScript::Inherited;
    }
    match char.script() {
        Script::Common | Script::Unknown => CharScript::Common,
        Script::Inherited => CharScript::Inherited,
        script => CharScript::Real(script),
    }
}

/// Byte ranges of `text` with one script each (libraqm `_raqm_resolve_scripts`).
fn script_runs(text: &str) -> Vec<(std::ops::Range<usize>, Option<rustybuzz::Script>)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut scripts: Vec<CharScript> = chars.iter().map(|&(_, char)| char_script(char)).collect();
    let mut last_script_index: Option<usize> = None;
    let mut last_set_index: isize = -1;
    let mut last_script = CharScript::Common;
    let mut stack: Vec<(CharScript, usize)> = Vec::new();
    for index in 0..chars.len() {
        let script = scripts[index];
        if script == CharScript::Common && last_script_index.is_some() {
            let pair = PAIRED.iter().position(|&code| code == chars[index].1 as u32);
            match pair {
                Some(pair) if pair % 2 == 0 => {
                    scripts[index] = last_script;
                    stack.push((last_script, pair));
                }
                Some(pair) => {
                    while stack.last().is_some_and(|&(_, open)| open != pair & !1) {
                        stack.pop();
                    }
                    if let Some(&(open_script, _)) = stack.last() {
                        scripts[index] = open_script;
                        last_script = open_script;
                    } else {
                        scripts[index] = last_script;
                    }
                }
                None => scripts[index] = last_script,
            }
            last_set_index = index as isize;
        } else if script == CharScript::Inherited && last_script_index.is_some() {
            scripts[index] = last_script;
            last_set_index = index as isize;
        } else {
            scripts[(last_set_index + 1) as usize..index].fill(script);
            last_script = script;
            last_script_index = Some(index);
            last_set_index = index as isize;
        }
    }
    for index in (0..chars.len().saturating_sub(1)).rev() {
        if matches!(scripts[index], CharScript::Common | CharScript::Inherited) {
            scripts[index] = scripts[index + 1];
        }
    }
    let to_hb = |script: CharScript| match script {
        CharScript::Real(script) => {
            rustybuzz::Script::from_iso15924_tag(Tag::from_bytes_lossy(script.short_name().as_bytes()))
        }
        CharScript::Common => Some(rustybuzz::script::COMMON),
        CharScript::Inherited => Some(rustybuzz::script::INHERITED),
    };
    let mut runs: Vec<(std::ops::Range<usize>, Option<rustybuzz::Script>)> = Vec::new();
    for (index, &(start, char)) in chars.iter().enumerate() {
        let end = start + char.len_utf8();
        match runs.last_mut() {
            Some((range, _)) if scripts[index] == scripts[index - 1] => range.end = end,
            _ => runs.push((start..end, to_hb(scripts[index]))),
        }
    }
    runs
}

/// common.py `fit_text` with a Pillow font.
pub fn fit_text(text: &str, font: &Font, width: f64) -> String {
    songcut_core::text::fit_text(text, |value| font.length(value), width)
}

pub use songcut_core::text::wrap_text;
