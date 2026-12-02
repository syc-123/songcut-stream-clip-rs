//! Project-level rules from studio/common.py: themes, canvas size, record speed, lyric scroll.

use serde_json::Value;

use crate::{parse_time, py};

pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;
pub const THEMES: [&str; 6] =
    ["flow-player", "vinyl-player", "hydrogen-player", "center-record", "immersive-lyrics", "turntable-player"];
pub const PORTRAIT_THEMES: [&str; 2] = ["immersive-lyrics", "turntable-player"];
pub const DEFAULT_THEME: &str = "flow-player";

/// A supported theme; projects from removed themes ("paper", "rainy-night") open as flow-player.
pub fn theme_of(project: &Value) -> &'static str {
    let theme = project.get("theme").and_then(Value::as_str).unwrap_or("");
    THEMES.into_iter().find(|known| *known == theme).unwrap_or(DEFAULT_THEME)
}

pub fn is_portrait(theme: &str) -> bool {
    PORTRAIT_THEMES.contains(&theme)
}

/// Output size: portrait themes are 1080x1920, all others 1920x1080.
pub fn canvas_size(theme: &str) -> (u32, u32) {
    if is_portrait(theme) {
        (HEIGHT, WIDTH)
    } else {
        (WIDTH, HEIGHT)
    }
}

/// Seconds per record turn, 5-80; 0 means the record does not turn (不旋转); 40 for bad values.
pub fn vinyl_seconds_per_turn(value: Option<&Value>) -> f64 {
    let Some(value) = value else { return 40.0 };
    // Python: str(value).strip() in ("0", "0.0") for numbers and strings, not booleans.
    if matches!(value, Value::Number(_) | Value::String(_)) && matches!(py::str(value).trim(), "0" | "0.0") {
        return 0.0;
    }
    match py::float(value) {
        Some(seconds) if seconds.is_finite() && seconds > 0.0 => seconds.clamp(5.0, 80.0),
        _ => 40.0,
    }
}

/// Fractional row index used by the 0.3 s eased lyric scroll (mirrors the preview).
pub fn scroll_center_index(lyrics: &[Value], seconds: f64) -> f64 {
    if lyrics.is_empty() {
        return 0.0;
    }
    let times: Vec<f64> = lyrics.iter().map(|line| line.get("time").map_or(0.0, parse_time)).collect();
    if seconds <= times[0] {
        return 0.0;
    }
    let mut target = 0;
    for (index, time) in times.iter().enumerate().skip(1) {
        if *time <= seconds {
            target = index;
        } else {
            break;
        }
    }
    if target == 0 {
        return 0.0;
    }
    let start = times[target];
    if start <= times[target - 1] {
        return target as f64;
    }
    let progress = ((seconds - start) / 0.3).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - progress).powf(3.0);
    (target - 1) as f64 + eased
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn themes_and_sizes() {
        for legacy in [json!({"theme": "paper"}), json!({"theme": "rainy-night"}), json!({"theme": null}), json!({})] {
            assert_eq!(theme_of(&legacy), "flow-player");
        }
        assert_eq!(theme_of(&json!({"theme": "turntable-player"})), "turntable-player");
        for theme in PORTRAIT_THEMES {
            assert_eq!(canvas_size(theme), (1080, 1920));
        }
        assert_eq!(canvas_size("flow-player"), (1920, 1080));
    }

    #[test]
    fn record_speed() {
        let speed = |value: Value| vinyl_seconds_per_turn(Some(&value));
        assert_eq!(speed(json!(0)), 0.0);
        assert_eq!(speed(json!("0")), 0.0);
        assert_eq!(speed(json!(" 0.0 ")), 0.0);
        assert_eq!(speed(json!(0.0)), 0.0);
        assert_eq!(speed(json!(false)), 40.0);
        assert_eq!(speed(json!(true)), 5.0);
        assert_eq!(speed(json!(2)), 5.0);
        assert_eq!(speed(json!("120")), 80.0);
        assert_eq!(speed(json!(-3)), 40.0);
        assert_eq!(speed(json!("abc")), 40.0);
        assert_eq!(vinyl_seconds_per_turn(None), 40.0);
    }

    #[test]
    fn scroll_index_eases_between_rows() {
        let lyrics = [json!({"time": "00:01"}), json!({"time": "00:03"}), json!({"time": "00:03"})];
        assert_eq!(scroll_center_index(&lyrics, 0.5), 0.0);
        assert_eq!(scroll_center_index(&lyrics, 2.0), 0.0);
        assert_eq!(scroll_center_index(&lyrics, 3.0), 2.0, "same start time jumps");
        let two = [json!({"time": 1}), json!({"time": 3})];
        assert!((scroll_center_index(&two, 3.15) - 0.875).abs() < 1e-12);
        assert_eq!(scroll_center_index(&two, 9.0), 1.0);
    }
}
