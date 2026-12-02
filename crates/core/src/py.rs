//! Python value rules the studio relies on when reading project JSON, so that odd input
//! ("12", true, NaN, " 3 ") falls back exactly like the Python version (存档1).

use serde_json::Value;

/// Python `float(value)`: numbers, booleans and numeric strings; anything else is `None`.
pub fn float(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::Bool(flag) => Some(f64::from(u8::from(*flag))),
        Value::String(text) => float_str(text),
        _ => None,
    }
}

/// Python `float(text)`: surrounding whitespace, `inf`/`nan` and `1_000` digit groups allowed.
pub fn float_str(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.contains('_') {
        // Underscores are only allowed between two digits.
        let chars: Vec<char> = text.chars().collect();
        let valid = chars.iter().enumerate().all(|(index, &char)| {
            char != '_'
                || (index > 0
                    && chars[index - 1].is_ascii_digit()
                    && chars.get(index + 1).is_some_and(|next| next.is_ascii_digit()))
        });
        return if valid { float_str(&text.replace('_', "")) } else { None };
    }
    let lower = text.to_ascii_lowercase();
    let unsigned = lower.trim_start_matches(['+', '-']);
    if lower.len() - unsigned.len() > 1 {
        return None;
    }
    match unsigned {
        "inf" | "infinity" | "nan" => lower.parse().ok(),
        _ if unsigned.chars().all(|char| char.is_ascii_digit() || matches!(char, '.' | 'e' | '+' | '-'))
            && unsigned.chars().any(|char| char.is_ascii_digit()) =>
        {
            lower.parse().ok()
        }
        _ => None,
    }
}

/// A finite number from `value`, or `None` (layers.py `finite` before clamping).
pub fn finite_number(value: Option<&Value>) -> Option<f64> {
    value.and_then(float).filter(|number| number.is_finite())
}

/// layers.py / hydrogen.py `finite(value, default, low, high)`: clamped, or the default.
pub fn finite(value: Option<&Value>, default: f64, low: f64, high: f64) -> f64 {
    finite_number(value).map_or(default, |number| number.clamp(low, high))
}

/// Python `round()` (banker's rounding: halves go to the even neighbour).
pub fn round(value: f64) -> f64 {
    value.round_ties_even()
}

/// Python `str(value)` for the values project JSON can hold.
pub fn str(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(text) => text.clone(),
        Value::Number(number) if number.is_f64() => repr_float(number.as_f64().unwrap_or(0.0)),
        other => other.to_string(),
    }
}

/// Python `repr(float)`: shortest round-trip digits, always with a decimal point or exponent.
pub fn repr_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.into();
    }
    let magnitude = value.abs();
    if magnitude != 0.0 && !(1e-4..1e16).contains(&magnitude) {
        // Python switches to exponent notation: 1e+16, 1.5e-05.
        let text = format!("{value:e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        let exponent: i32 = exponent.parse().unwrap_or(0);
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exponent.abs());
    }
    let text = format!("{value}");
    if text.contains('.') {
        text
    } else {
        format!("{text}.0")
    }
}

/// Python truthiness of a JSON value (`if value:`).
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `project.get(key) or fallback` for text fields: the string, or `fallback` when missing,
/// empty or not text. Non-text truthy values are shown the way Python's `str()` would.
pub fn text_or<'a>(value: Option<&'a Value>, fallback: &'a str) -> std::borrow::Cow<'a, str> {
    match value {
        Some(Value::String(text)) if !text.is_empty() => std::borrow::Cow::Borrowed(text),
        Some(other) if truthy(other) => std::borrow::Cow::Owned(str(other)),
        _ => std::borrow::Cow::Borrowed(fallback),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn float_matches_python() {
        assert_eq!(float(&json!(" 12.5 ")), Some(12.5));
        assert_eq!(float(&json!("1_000")), Some(1000.0));
        assert_eq!(float(&json!("1__0")), None);
        assert_eq!(float(&json!("_1")), None);
        assert_eq!(float(&json!("Infinity")), Some(f64::INFINITY));
        assert!(float(&json!("-nan")).unwrap().is_nan());
        assert_eq!(float(&json!("--1")), None);
        assert_eq!(float(&json!("1e3")), Some(1000.0));
        assert_eq!(float(&json!(".5")), Some(0.5));
        assert_eq!(float(&json!("abc")), None);
        assert_eq!(float(&json!("")), None);
        assert_eq!(float(&json!(true)), Some(1.0));
        assert_eq!(float(&json!(null)), None);
        assert_eq!(float(&json!([1])), None);
    }

    #[test]
    fn finite_clamps_or_falls_back() {
        assert_eq!(finite(Some(&json!(9)), 1.0, 0.25, 2.0), 2.0);
        assert_eq!(finite(Some(&json!("inf")), 1.0, 0.25, 2.0), 1.0);
        assert_eq!(finite(None, 1.0, 0.25, 2.0), 1.0);
    }

    #[test]
    fn python_round_and_repr() {
        assert_eq!(round(2.5), 2.0);
        assert_eq!(round(3.5), 4.0);
        assert_eq!(round(-0.5), -0.0);
        assert_eq!(repr_float(1.0), "1.0");
        assert_eq!(repr_float(0.1), "0.1");
        assert_eq!(repr_float(1e16), "1e+16");
        assert_eq!(repr_float(1.5e-5), "1.5e-05");
        assert_eq!(str(&json!(2)), "2");
        assert_eq!(str(&json!(2.0)), "2.0");
    }
}
