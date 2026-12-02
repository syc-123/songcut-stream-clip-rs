//! FreeType (the library Pillow uses to measure and draw text), through a small safe wrapper.
//! Faces are cached per thread; FreeType objects never leave the thread that made them.

// FreeType's C `long` is 32 bits on Windows and 64 bits elsewhere: the casts are needed there.
#![allow(clippy::unnecessary_cast)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use freetype_sys_nopng as sys;

use crate::text::Font;

/// An open face. The font bytes stay alive as long as the face.
pub struct Face {
    raw: sys::FT_Face,
    _data: Arc<Vec<u8>>,
}

impl Drop for Face {
    fn drop(&mut self) {
        // SAFETY: `raw` came from FT_New_Memory_Face and is dropped once.
        unsafe { sys::FT_Done_Face(self.raw) };
    }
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

impl Face {
    pub fn char_index(&self, char: char) -> u32 {
        // SAFETY: valid face.
        unsafe { sys::FT_Get_Char_Index(self.raw, char as sys::FT_ULong) }
    }

    pub fn has_kerning(&self) -> bool {
        // SAFETY: valid face; FT_HAS_KERNING reads face_flags.
        unsafe { (*self.raw).face_flags & sys::FT_FACE_FLAG_KERNING != 0 }
    }

    /// FT_Get_Kerning with FT_KERNING_DEFAULT: the x delta in 26.6 pixels.
    pub fn kerning(&self, left: u32, right: u32) -> Option<i64> {
        let mut delta = sys::FT_Vector { x: 0, y: 0 };
        // SAFETY: valid face and out-pointer.
        let error = unsafe { sys::FT_Get_Kerning(self.raw, left, right, sys::FT_KERNING_DEFAULT, &mut delta) };
        (error == 0).then_some(delta.x as i64)
    }

    /// FT_Load_Glyph; returns the slot's metrics.
    pub fn load_glyph(&self, index: u32, flags: i32) -> Option<GlyphMetrics> {
        // SAFETY: valid face; the glyph slot belongs to it.
        unsafe {
            if sys::FT_Load_Glyph(self.raw, index, flags) != 0 {
                return None;
            }
            let slot = (*self.raw).glyph;
            Some(GlyphMetrics { hori_advance: (*slot).metrics.horiAdvance as i64 })
        }
    }

    /// FT_Load_Glyph with FT_LOAD_RENDER: the glyph's 8-bit coverage bitmap (1-bit embedded
    /// bitmaps are expanded to 0 / 255, like Pillow's FT_Bitmap_Convert + convert_scale).
    pub fn render_glyph(&self, index: u32, flags: i32) -> Option<GlyphBitmap> {
        // SAFETY: valid face; the slot's bitmap is read before the next load.
        unsafe {
            if sys::FT_Load_Glyph(self.raw, index, flags | sys::FT_LOAD_RENDER) != 0 {
                return None;
            }
            let slot = &*(*self.raw).glyph;
            let bitmap = &slot.bitmap;
            let (width, rows, pitch) =
                (bitmap.width.max(0) as usize, bitmap.rows.max(0) as usize, bitmap.pitch as isize);
            let mut pixels = vec![0u8; width * rows];
            if !bitmap.buffer.is_null() {
                for row in 0..rows {
                    let source = bitmap.buffer.offset(row as isize * pitch);
                    for column in 0..width {
                        pixels[row * width + column] = match bitmap.pixel_mode as u8 as sys::FT_Pixel_Mode {
                            sys::FT_PIXEL_MODE_MONO => {
                                let byte = *source.add(column / 8);
                                if byte & (0x80 >> (column % 8)) != 0 {
                                    255
                                } else {
                                    0
                                }
                            }
                            sys::FT_PIXEL_MODE_GRAY => *source.add(column),
                            _ => return None, // Pillow: "unsupported bitmap pixel mode"
                        };
                    }
                }
            }
            Some(GlyphBitmap { width, rows, left: slot.bitmap_left as i32, top: slot.bitmap_top as i32, pixels })
        }
    }

    /// FT_Glyph_Get_CBox(FT_GLYPH_BBOX_PIXELS) of a loaded glyph: (x_min, y_min, x_max, y_max).
    pub fn glyph_cbox(&self, index: u32, flags: i32) -> Option<(i64, i64, i64, i64)> {
        // SAFETY: valid face; the FT_Glyph copy is released before returning.
        unsafe {
            if sys::FT_Load_Glyph(self.raw, index, flags) != 0 {
                return None;
            }
            let mut glyph = std::ptr::null_mut();
            if sys::FT_Get_Glyph((*self.raw).glyph, &mut glyph) != 0 {
                return None;
            }
            let mut bbox = sys::FT_BBox { xMin: 0, yMin: 0, xMax: 0, yMax: 0 };
            sys::FT_Glyph_Get_CBox(glyph, sys::FT_GLYPH_BBOX_PIXELS as sys::FT_UInt, &mut bbox);
            sys::FT_Done_Glyph(glyph);
            Some((bbox.xMin as i64, bbox.yMin as i64, bbox.xMax as i64, bbox.yMax as i64))
        }
    }

    /// Size metrics ascender / descender (26.6).
    pub fn ascender_descender(&self) -> (i64, i64) {
        // SAFETY: valid face with a size set.
        unsafe {
            let metrics = &(*(*self.raw).size).metrics;
            (metrics.ascender as i64, metrics.descender as i64)
        }
    }

    fn set_variations(&self, values: &[f32]) {
        if values.is_empty() {
            return;
        }
        let mut coords: Vec<sys::FT_Fixed> =
            values.iter().map(|value| (f64::from(*value) * 65536.0) as sys::FT_Fixed).collect();
        // SAFETY: valid face; `coords` outlives the call.
        unsafe { sys::FT_Set_Var_Design_Coordinates(self.raw, coords.len() as sys::FT_UInt, coords.as_mut_ptr()) };
    }

    fn set_size(&self, size: f64) -> bool {
        let size = (size * 64.0) as sys::FT_F26Dot6;
        // SAFETY: valid face. Pillow: FT_Request_Size, nominal, width = height = size * 64.
        unsafe { sys::FT_Set_Char_Size(self.raw, size, size, 72, 72) == 0 }
    }
}

#[derive(Default)]
struct Cache {
    library: Option<Library>,
    faces: HashMap<(PathBuf, u32), Face>,
}

struct Library(sys::FT_Library);

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: created by FT_Init_FreeType; faces are dropped first (field order in Cache
        // is library, faces — so drop them explicitly before the library goes).
        unsafe { sys::FT_Done_FreeType(self.0) };
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        self.faces.clear();
    }
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

/// Run `action` with a FreeType face for `font`, sized like Pillow. `None` when FreeType
/// cannot open the face.
pub fn with_face<T>(font: &Font, action: impl FnOnce(&Face) -> T) -> Option<T> {
    CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.library.is_none() {
            let mut library = std::ptr::null_mut();
            // SAFETY: out-pointer.
            if unsafe { sys::FT_Init_FreeType(&mut library) } != 0 {
                return None;
            }
            cache.library = Some(Library(library));
        }
        let key = (font.face.path.clone(), font.face.index);
        if !cache.faces.contains_key(&key) {
            let library = cache.library.as_ref()?.0;
            let data = font.data.clone();
            let mut raw = std::ptr::null_mut();
            // SAFETY: the bytes are kept alive by `Face::_data`.
            let error = unsafe {
                sys::FT_New_Memory_Face(
                    library,
                    data.as_ptr(),
                    data.len() as sys::FT_Long,
                    font.face.index as sys::FT_Long,
                    &mut raw,
                )
            };
            if error != 0 {
                return None;
            }
            cache.faces.insert(key.clone(), Face { raw, _data: data });
        }
        let face = cache.faces.get(&key)?;
        let values: Vec<f32> = font.variations.iter().map(|(_, value)| *value).collect();
        face.set_variations(&values);
        face.set_size(font.size).then(|| action(face))
    })
}
