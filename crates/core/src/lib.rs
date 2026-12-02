//! Data and rules shared by the renderer and the studio: lyric timing, the free-layout
//! schema and (with Phase 1) the project model and theme geometry.
//!
//! Every function here mirrors the Python studio (studio/common.py …) and the web page
//! (web/js/…), so the three agree on the same project file.

pub mod color;
pub mod layout;
pub mod project;
pub mod py;
pub mod schema;
pub mod text;
pub mod themes;
pub mod time;

pub use color::{palette, Palette, Rgba};
pub use layout::{normalize_layout, normalize_transform, Layout, OptionValue, Transform};
pub use project::{canvas_size, is_portrait, scroll_center_index, theme_of, vinyl_seconds_per_turn};
pub use time::{format_time, parse_time};
