//! Light or dark text over a moving background (studio/contrast.py): which area of the video
//! to sample, how to turn its brightness into a smooth light/dark amount, and the FFmpeg
//! filters that sample it (the studio runs them).

use serde_json::{json, Map, Value};

use crate::layout::{layout_spec, normalize_layout};
use crate::py;

pub const RATE: u32 = 5;

/// Background blur of the dynamic background in px (vinyl 0-30, flow 0-100).
pub fn background_blur(project: &Value) -> f64 {
    let vinyl = project.get("theme").and_then(Value::as_str) == Some("vinyl-player");
    let key = if vinyl { "vinylBackgroundBlur" } else { "flowBackgroundBlur" };
    let value = match project.get(key) {
        None => Some(0.0),
        Some(value) => py::float(value),
    };
    let Some(value) = value else { return 0.0 };
    let limit = if vinyl { 30.0 } else { 100.0 };
    if value.is_finite() {
        value.clamp(0.0, limit)
    } else {
        0.0
    }
}

/// Brightness samples (0-255, RATE per second) -> amount of "light background" per sample,
/// with hysteresis and a 0.25 s smoothing.
pub fn timeline(samples: &[u8], rate: u32) -> Vec<f64> {
    let mut state: Option<f64> = None;
    let mut amount = 0.0;
    let mut result = Vec::with_capacity(samples.len());
    for &sample in samples {
        let brightness = f64::from(sample) / 255.0;
        let current = if brightness >= 0.58 {
            1.0
        } else if brightness <= 0.42 {
            0.0
        } else {
            state.unwrap_or(if brightness >= 0.5 { 1.0 } else { 0.0 })
        };
        state = Some(current);
        if result.is_empty() {
            amount = current;
        } else {
            amount += (current - amount) * (1.0 - (-1.0 / f64::from(rate) / 0.25).exp());
        }
        result.push(amount);
    }
    result
}

/// (left, top, width, height) of a layout group on the 320x180 sampling frame.
pub fn sample_rectangle(project: &Value, group: &str) -> (i64, i64, i64, i64) {
    let vinyl = project.get("theme").and_then(Value::as_str) == Some("vinyl-player");
    let theme = if vinyl { "vinyl-player" } else { "flow-player" };
    let spec = layout_spec(theme, group);
    let mut themed = match project {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };
    themed.insert("theme".into(), json!(theme));
    let layout = normalize_layout(&Value::Object(themed));
    let Some(transform) = layout.get(group) else { return (0, 0, 1, 1) };
    let number = |key: &str| spec.get(key).and_then(py::float).unwrap_or(0.0);
    let (spec_x, spec_y) = (number("x"), number("y"));
    let scale = transform.scale;
    let width = transform.width.unwrap_or_else(|| number("width"));
    let height = transform.height.unwrap_or_else(|| number("height"));
    let (sx, sy, w, h) = if group == "lyrics" && theme == "flow-player" {
        // The focus line (backgrounds.js flowContrast).
        (spec_x + 75.0, spec_y + height / 2.0 - 80.0, width - 235.0, 110.0)
    } else if group == "lyrics" {
        (1058.0, 500.0, 650.0, 110.0)
    } else {
        (spec_x, spec_y, width, height)
    };
    let x = spec_x + transform.x + (sx - spec_x) * scale;
    let y = spec_y + transform.y + (sy - spec_y) * scale;
    let (w, h) = (w * scale, h * scale);
    // Python int(): truncation towards zero.
    let left = ((x / 6.0) as i64).clamp(0, 319);
    let top = ((y / 6.0) as i64).clamp(0, 179);
    let right = ((x + w) / 6.0) as i64;
    let bottom = ((y + h) / 6.0) as i64;
    let right = (left + 1).max(right.min(320));
    let bottom = (top + 1).max(bottom.min(180));
    (left, top, right - left, bottom - top)
}

/// `-vf` of contrast.sample_background for one group.
pub fn sample_filter(project: &Value, group: &str) -> String {
    let (left, top, width, height) = sample_rectangle(project, group);
    let blur = background_blur(project) / 6.0;
    let blur_filter = if blur != 0.0 { format!("gblur=sigma={blur:.4},") } else { String::new() };
    format!(
        "fps={RATE},scale=320:180:force_original_aspect_ratio=increase,crop=320:180,{blur_filter}crop={width}:{height}:{left}:{top},scale=1:1:flags=area,format=gray"
    )
}

/// `-filter_complex` of contrast.sample_background_groups for two or more groups.
pub fn sample_groups_filter(project: &Value, groups: &[&str]) -> String {
    let blur = background_blur(project) / 6.0;
    let blur_filter = if blur != 0.0 { format!(",gblur=sigma={blur:.4}") } else { String::new() };
    let labels: String = (0..groups.len()).map(|index| format!("[sample{index}]")).collect();
    let mut filters = vec![format!(
        "[0:v]fps={RATE},scale=320:180:force_original_aspect_ratio=increase,crop=320:180{blur_filter},split={}{labels}",
        groups.len()
    )];
    for (index, group) in groups.iter().enumerate() {
        let (left, top, width, height) = sample_rectangle(project, group);
        filters.push(format!(
            "[sample{index}]crop={width}:{height}:{left}:{top},scale=1:1:flags=area,format=gray[pixel{index}]"
        ));
    }
    let pixels: String = (0..groups.len()).map(|index| format!("[pixel{index}]")).collect();
    filters.push(format!("{pixels}hstack=inputs={}[out]", groups.len()));
    filters.join(";")
}

/// Timeout of a sampling run in seconds.
pub fn sample_timeout(duration: f64) -> f64 {
    (duration * 3.0 + 30.0).clamp(30.0, 1800.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brightness_hysteresis() {
        let values = timeline(&[220, 128, 128, 20], 5);
        assert_eq!(values[..2], [1.0, 1.0]);
        assert!(0.0 < values[3] && values[3] < 1.0);
        assert!(timeline(&[], 5).is_empty());
    }

    #[test]
    fn sample_rectangles_follow_layout_and_theme() {
        let moved =
            json!({"theme": "flow-player", "layouts": {"flow-player": {"info": {"x": 120, "y": 30, "scale": 1}}}});
        assert_ne!(sample_rectangle(&moved, "info"), sample_rectangle(&json!({"theme": "flow-player"}), "info"));
        assert!(
            sample_rectangle(&json!({"theme": "vinyl-player"}), "lyrics").0
                > sample_rectangle(&json!({"theme": "flow-player"}), "lyrics").0
        );
    }
}
