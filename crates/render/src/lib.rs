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
mod ft;
pub mod image;
pub mod layers;
pub mod subtitles;
pub mod text;

pub use artwork::cover_image;
pub use image::{decode_image, Filter, Gray, Image};
pub use text::{fit_text, wrap_text, Font};
