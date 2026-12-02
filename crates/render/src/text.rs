//! Text measuring that agrees with Pillow (FreeType + Raqm/HarfBuzz) to the 1/64 pixel, so
//! that `fit_text`, `wrap_text` and the ASS layout cut lines at the same characters as 存档1.

use std::sync::Arc;

use rustybuzz::ttf_parser::{self, GlyphId, Tag};

use crate::fonts::{self, FaceRef};

/// A font face at a pixel size (Pillow `ImageFont.truetype(path, size, index)`).
#[derive(Clone)]
pub struct Font {
    pub data: Arc<Vec<u8>>,
    pub face: FaceRef,
    pub size: f64,
    /// Variation axis values (only the serif theme font sets weight 700).
    pub variations: Vec<(Tag, f32)>,
    /// Pillow's "basic" layout (hinted FreeType advances, no shaping): only Pillow's built-in
    /// fallback font uses it.
    pub basic_layout: bool,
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
        Some(Font { data, face: face.clone(), size, variations: Vec::new(), basic_layout: false })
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

    /// Advance width of `text` in pixels (Pillow `getlength`, Raqm layout).
    pub fn length(&self, text: &str) -> f64 {
        if text.is_empty() {
            return 0.0;
        }
        if self.basic_layout {
            return self.basic_length(text);
        }
        let face = self.face_ref();
        let upem = i64::from(face.units_per_em());
        let shaper = rustybuzz::Face::from_face(face.clone());
        let ft_scale = self.scale(upem);
        // HarfBuzz hb_ft: the font scale is derived from FreeType's, positions use em_mult.
        let hb_scale = (ft_scale * upem + (1 << 15)) >> 16;
        let em_mult = (hb_scale << 16) / upem;
        // Fonts with only an old-style 'kern' table: HarfBuzz scales each pair's kerning before
        // splitting it between the two glyphs, so it is applied here from the table directly.
        let kern_tag = Tag::from_bytes(b"kern");
        let gpos_kern = face.tables().gpos.is_some_and(|gpos| gpos.features.into_iter().any(|f| f.tag == kern_tag));
        let legacy_kern = face.tables().kern.filter(|_| !gpos_kern);
        let features: Vec<rustybuzz::Feature> =
            if legacy_kern.is_some() { vec![rustybuzz::Feature::new(kern_tag, 0, ..)] } else { Vec::new() };
        let mut total: i64 = 0;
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
            if let Some(kern) = legacy_kern {
                for pair in shaped.glyph_infos().windows(2) {
                    let (left, right) = (GlyphId(pair[0].glyph_id as u16), GlyphId(pair[1].glyph_id as u16));
                    for subtable in kern.subtables {
                        if subtable.horizontal && !subtable.variable && !subtable.has_cross_stream {
                            let value = i64::from(subtable.glyphs_kerning(left, right).unwrap_or(0));
                            total += (value * em_mult + 32768) >> 16;
                        }
                    }
                }
            }
            for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
                let glyph = GlyphId(info.glyph_id as u16);
                let nominal = i64::from(face.glyph_hor_advance(glyph).unwrap_or(0));
                // Advance: FreeType FT_Get_Advance (unhinted, 16.16) rounded to 26.6 by hb_ft.
                let advance = (((nominal * ft_scale + 32) >> 6) + 512) >> 10;
                // Kerning and other GPOS adjustments: HarfBuzz scaled by em_mult.
                let adjust = i64::from(position.x_advance) - nominal;
                total += advance + ((adjust * em_mult + 32768) >> 16);
            }
        }
        total as f64 / 64.0
    }

    /// Pillow text_layout_fallback: hinted FreeType advances plus (oddly scaled) legacy kerning.
    // FT_Pos is 32 bits on Windows and 64 bits elsewhere.
    #[allow(clippy::useless_conversion)]
    fn basic_length(&self, text: &str) -> f64 {
        let total = crate::ft::with_face(self, |face| {
            let has_kerning = face.has_kerning();
            let mut advances: Vec<i64> = Vec::new();
            let mut last_index = 0;
            for char in text.chars() {
                let index = face.get_char_index(char as usize).unwrap_or(0);
                face.load_glyph(index, freetype::face::LoadFlag::DEFAULT).ok()?;
                if has_kerning && last_index != 0 && index != 0 {
                    if let Ok(delta) = face.get_kerning(last_index, index, freetype::face::KerningMode::KerningDefault)
                    {
                        if let Some(previous) = advances.last_mut() {
                            *previous += ((i64::from(delta.x) + 32) & -64) >> 6;
                        }
                    }
                }
                advances.push(i64::from(face.glyph().metrics().horiAdvance));
                last_index = index;
            }
            Some(advances.iter().sum::<i64>())
        });
        total.flatten().unwrap_or(0) as f64 / 64.0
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

/// common.py `fit_text`: shorten with "…" until it fits `width` pixels.
pub fn fit_text(text: &str, font: &Font, width: f64) -> String {
    if font.length(text) <= width {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() && font.length(&(chars.iter().collect::<String>() + "…")) > width {
        chars.pop();
    }
    chars.into_iter().collect::<String>() + "…"
}

/// hydrogen.py `wrap_text`: break into at most `max_lines` rows of `width` pixels; the last
/// row is shortened with "…" when the text does not fit.
pub fn wrap_text(value: &str, measure: impl Fn(&str) -> f64, width: f64, max_lines: usize) -> Vec<String> {
    let mut rows = Vec::new();
    let mut line = String::new();
    for char in value.chars().filter(|&char| char != '\r') {
        if char != '\n' && measure(&format!("{line}{char}")) <= width {
            line.push(char);
            continue;
        }
        if rows.len() + 1 == max_lines {
            while !line.is_empty() && measure(&format!("{line}…")) > width {
                line.pop();
            }
            rows.push(format!("{line}…"));
            return rows;
        }
        rows.push(std::mem::take(&mut line));
        if char != '\n' {
            line.push(char);
        }
    }
    rows.push(line);
    rows
}
