//! The Rust renderer.
//!
//! Phase 1 draws the still layers of every theme (what Pillow draws in the Python studio);
//! Phase 2 draws every frame of the export; Phase 3 compiles it to WebAssembly for the
//! page's preview, so the preview and the export come from the same code.

pub mod artwork;
pub mod ass;
pub mod compose;
pub mod draw;
pub mod filters;
pub mod fonts;
// FreeType (Pillow's text rasteriser) natively; pure Rust for WebAssembly, or with the
// `pure-text` feature to compare the two.
#[cfg(not(any(target_arch = "wasm32", feature = "pure-text")))]
mod ft;
#[cfg(any(target_arch = "wasm32", feature = "pure-text"))]
#[path = "ft_pure.rs"]
mod ft;
pub mod image;
pub mod layers;
pub(crate) mod outline;
pub mod plan;
pub mod scene;
pub mod subtitles;
pub mod text;

pub use artwork::cover_image;

/// `SONGCUT_LEGACY=1` reproduces 存档1 byte for byte, including the problems newer FFmpeg
/// versions have with it (ASS colours in TV range, the rotate angle overflow). Only the
/// comparison tools set it; exports get the fixed behaviour.
pub fn legacy() -> bool {
    std::env::var_os("SONGCUT_LEGACY").is_some_and(|value| value == "1")
}
pub use image::{decode_image, Filter, Gray, Image};
pub use text::{fit_text, wrap_text, Font};
