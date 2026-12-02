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
        face.set_size(font.size).then(|| action(face))
    })
}
