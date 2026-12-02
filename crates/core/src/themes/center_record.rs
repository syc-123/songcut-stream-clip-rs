//! Centre-record theme (studio/center_record.py): lyric motion and colours.

use serde_json::{json, Value};

use crate::parse_time;
use crate::themes::hydrogen;

pub const LABEL: (f64, f64, f64) = (800.0, 250.0, 320.0);

fn ease(value: f64) -> f64 {
    1.0 - (1.0 - value.clamp(0.0, 1.0)).powi(3)
}

/// A line on screen: index into the lyrics, opacity and vertical offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub index: usize,
    pub alpha: f64,
    pub offset: f64,
}

pub fn lyric_motion(lines: &[Value], seconds: f64) -> Vec<Motion> {
    let time = |index: usize| lines[index].get("time").map_or(0.0, parse_time);
    let mut selected: Option<usize> = None;
    for index in 0..lines.len() {
        if time(index) > seconds {
            break;
        }
        selected = Some(index);
    }
    let Some(selected) = selected else { return Vec::new() };
    let mut rows = Vec::new();
    for index in 0..selected {
        let (start, end) = (time(index), time(index + 1));
        if end <= start || seconds >= end + 0.3 {
            continue;
        }
        let entered = ease((end - start) / 0.3);
        let exited = ease((seconds - end) / 0.3);
        rows.push(Motion {
            index,
            alpha: entered * (1.0 - exited),
            offset: 72.0 * (1.0 - entered) * (1.0 - exited) - 72.0 * exited,
        });
    }
    let progress = ease((seconds - time(selected)) / 0.3);
    rows.push(Motion { index: selected, alpha: progress, offset: 72.0 * (1.0 - progress) });
    rows
}

/// center_record.colors: the hydrogen colours, always in the dark appearance.
pub fn colors(project: &Value, sample_cover: impl FnOnce() -> Vec<String>) -> [[u8; 3]; 3] {
    let mut dark = project.clone();
    if let Value::Object(map) = &mut dark {
        map.insert("hydrogenAppearance".into(), json!("dark"));
    }
    hydrogen::display_colors(&dark, sample_cover)
}

/// center_record.accent: the middle colour, brightened.
pub fn accent(colors: &[[u8; 3]; 3]) -> [u8; 3] {
    colors[1].map(|value| crate::py::round(f64::from(value) * 2.4 + 65.0).min(255.0) as u8)
}
