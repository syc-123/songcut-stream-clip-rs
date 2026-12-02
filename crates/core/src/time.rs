//! Lyric timestamps ("mm:ss.xx", "h:mm:ss", seconds) — studio/common.py parse_time / format_time.

use serde_json::Value;

/// Seconds from a timestamp; anything unreadable is 0, negatives clamp to 0.
pub fn parse_time(value: &Value) -> f64 {
    let seconds = match value {
        Value::Number(number) => number.as_f64().unwrap_or(0.0),
        Value::String(text) => parse_text(text),
        Value::Null => 0.0,
        Value::Bool(flag) => f64::from(u8::from(*flag)), // Python: float(True) == 1
        _ => 0.0,
    };
    0f64.max(seconds)
}

/// Seconds from a text timestamp: "75", "1:15.5", "1:01:15".
pub fn parse_text(text: &str) -> f64 {
    let text = if text.is_empty() { "0" } else { text };
    let parts: Option<Vec<f64>> = text.split(':').map(|part| part.trim().parse::<f64>().ok()).collect();
    let Some(parts) = parts else { return 0.0 };
    let seconds = match parts.as_slice() {
        [hours, minutes, seconds] => hours * 3600.0 + minutes * 60.0 + seconds,
        [minutes, seconds] => minutes * 60.0 + seconds,
        [seconds] => *seconds,
        _ => 0.0,
    };
    0f64.max(seconds)
}

/// "mm:ss", or "hh:mm:ss" from one hour on (whole seconds, rounded down).
pub fn format_time(seconds: f64) -> String {
    let safe = if seconds.is_finite() { seconds.floor().max(0.0) as u64 } else { 0 };
    let (hours, remainder) = (safe / 3600, safe % 3600);
    let (minutes, second) = (remainder / 60, remainder % 60);
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{second:02}")
    } else {
        format!("{minutes:02}:{second:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_like_the_python_studio() {
        assert_eq!(parse_time(&json!("01:15.50")), 75.5);
        assert_eq!(parse_time(&json!("1:01:15")), 3675.0);
        assert_eq!(parse_time(&json!("42")), 42.0);
        assert_eq!(parse_time(&json!(12.25)), 12.25);
        assert_eq!(parse_time(&json!(-3)), 0.0);
        assert_eq!(parse_time(&json!("")), 0.0);
        assert_eq!(parse_time(&json!(null)), 0.0);
        assert_eq!(parse_time(&json!("abc")), 0.0);
        assert_eq!(parse_time(&json!("1:2:3:4")), 0.0);
        assert_eq!(parse_time(&json!(" 1 : 05 ")), 65.0);
    }

    #[test]
    fn formats_whole_seconds() {
        assert_eq!(format_time(0.0), "00:00");
        assert_eq!(format_time(75.9), "01:15");
        assert_eq!(format_time(3675.0), "01:01:15");
        assert_eq!(format_time(-5.0), "00:00");
        assert_eq!(format_time(f64::NAN), "00:00");
    }
}
