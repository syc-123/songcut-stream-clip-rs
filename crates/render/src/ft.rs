//! FreeType faces (the library Pillow uses to measure and draw text), cached per thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use crate::text::Font;

#[derive(Default)]
struct Cache {
    library: Option<freetype::Library>,
    faces: HashMap<(PathBuf, u32), freetype::Face>,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

/// Run `action` with a FreeType face for `font`, sized like Pillow (FT_Request_Size, nominal
/// size `font.size` pixels). `None` when FreeType cannot open the face.
pub fn with_face<T>(font: &Font, action: impl FnOnce(&freetype::Face) -> T) -> Option<T> {
    CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.library.is_none() {
            cache.library = Some(freetype::Library::init().ok()?);
        }
        let key = (font.face.path.clone(), font.face.index);
        if !cache.faces.contains_key(&key) {
            let library = cache.library.as_ref()?;
            let face = library.new_memory_face(Rc::new(font.data.as_ref().clone()), font.face.index as isize).ok()?;
            cache.faces.insert(key.clone(), face);
        }
        let face = cache.faces.get(&key)?;
        let size = (font.size * 64.0) as isize;
        face.set_char_size(size, size, 72, 72).ok()?;
        Some(action(face))
    })
}
