//! Data and rules shared by the renderer and the studio: lyric timing, the free-layout
//! schema and (with Phase 1) the project model and theme geometry.
//!
//! Every function here mirrors the Python studio (studio/common.py …) and the web page
//! (web/js/…), so the three agree on the same project file.

pub mod schema;
pub mod time;

pub use time::{format_time, parse_time};
