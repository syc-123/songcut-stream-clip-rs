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

/// A Python number: arithmetic keeps int / float like Python, and `Display` prints like
/// Python's `str()`. The ASS writer needs this to produce byte-identical text ("12" vs "12.0").
#[derive(Clone, Copy, Debug)]
pub enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    pub fn f(self) -> f64 {
        match self {
            Num::Int(value) => value as f64,
            Num::Float(value) => value,
        }
    }

    pub fn is_int(self) -> bool {
        matches!(self, Num::Int(_))
    }

    /// A JSON number as Python's json module reads it (ints stay ints).
    pub fn from_json(value: &Value) -> Option<Num> {
        match value {
            Value::Number(number) => number.as_i64().map(Num::Int).or_else(|| number.as_f64().map(Num::Float)),
            _ => None,
        }
    }

    /// Python `round(x)`: an int (halves to even).
    pub fn round0(self) -> Num {
        match self {
            Num::Int(value) => Num::Int(value),
            Num::Float(value) => Num::Int(value.round_ties_even() as i64),
        }
    }

    /// Python `round(x, digits)`: ints stay ints, floats round through their exact decimal value.
    pub fn round_to(self, digits: usize) -> Num {
        match self {
            Num::Int(value) => Num::Int(value),
            Num::Float(value) => Num::Float(round_float(value, digits)),
        }
    }

    /// Python `math.floor` / `math.ceil` (ints).
    pub fn floor(self) -> i64 {
        self.f().floor() as i64
    }

    pub fn ceil(self) -> i64 {
        self.f().ceil() as i64
    }

    /// Python `format(x, "g")`.
    pub fn g(self) -> String {
        format_g(self.f())
    }
}

/// Python `round(value, digits)` for a float: correctly rounded (half to even on the exact
/// binary value, like CPython's dtoa-based rounding).
pub fn round_float(value: f64, digits: usize) -> f64 {
    if !value.is_finite() {
        return value;
    }
    format!("{value:.digits$}").parse().unwrap_or(value)
}

/// Python `format(value, "g")`: 6 significant digits, trailing zeros removed.
pub fn format_g(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.into();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.into();
    }
    // Exponent after rounding to 6 significant digits.
    let scientific = format!("{value:.5e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if !(-4..6).contains(&exponent) {
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exponent.abs());
    }
    let decimals = (5 - exponent).max(0) as usize;
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text
    }
}

impl std::fmt::Display for Num {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Num::Int(value) => write!(formatter, "{value}"),
            Num::Float(value) => write!(formatter, "{}", repr_float(*value)),
        }
    }
}

impl PartialEq for Num {
    fn eq(&self, other: &Num) -> bool {
        self.f() == other.f()
    }
}

impl PartialOrd for Num {
    fn partial_cmp(&self, other: &Num) -> Option<std::cmp::Ordering> {
        self.f().partial_cmp(&other.f())
    }
}

macro_rules! num_op {
    ($trait:ident, $method:ident, $op:tt) => {
        impl std::ops::$trait for Num {
            type Output = Num;
            fn $method(self, other: Num) -> Num {
                match (self, other) {
                    (Num::Int(a), Num::Int(b)) => Num::Int(a $op b),
                    (a, b) => Num::Float(a.f() $op b.f()),
                }
            }
        }
        impl std::ops::$trait<i64> for Num {
            type Output = Num;
            fn $method(self, other: i64) -> Num {
                self $op Num::Int(other)
            }
        }
        impl std::ops::$trait<f64> for Num {
            type Output = Num;
            fn $method(self, other: f64) -> Num {
                self $op Num::Float(other)
            }
        }
    };
}

num_op!(Add, add, +);
num_op!(Sub, sub, -);
num_op!(Mul, mul, *);

/// Python true division: always a float.
impl std::ops::Div for Num {
    type Output = Num;
    fn div(self, other: Num) -> Num {
        Num::Float(self.f() / other.f())
    }
}

impl std::ops::Div<f64> for Num {
    type Output = Num;
    fn div(self, other: f64) -> Num {
        Num::Float(self.f() / other)
    }
}

impl std::ops::Div<i64> for Num {
    type Output = Num;
    fn div(self, other: i64) -> Num {
        Num::Float(self.f() / other as f64)
    }
}

impl std::ops::Neg for Num {
    type Output = Num;
    fn neg(self) -> Num {
        match self {
            Num::Int(value) => Num::Int(-value),
            Num::Float(value) => Num::Float(-value),
        }
    }
}

impl From<i64> for Num {
    fn from(value: i64) -> Num {
        Num::Int(value)
    }
}

impl From<f64> for Num {
    fn from(value: f64) -> Num {
        Num::Float(value)
    }
}

/// Python `max(a, b)`: the first argument unless the second is greater.
pub fn max(a: Num, b: Num) -> Num {
    if b.f() > a.f() {
        b
    } else {
        a
    }
}

/// Python `min(a, b)`: the first argument unless the second is smaller.
pub fn min(a: Num, b: Num) -> Num {
    if b.f() < a.f() {
        b
    } else {
        a
    }
}

/// layers.py `finite(value, default, low, high)` keeping Python's int / float result.
pub fn finite_num(value: Option<&Value>, default: Num, low: Num, high: Num) -> Num {
    match finite_number(value) {
        Some(number) => min(high, max(low, Num::Float(number))),
        None => default,
    }
}

#[cfg(test)]
mod num_tests {
    use super::*;

    #[test]
    fn python_number_rules() {
        assert_eq!(format!("{}", Num::Int(3) + Num::Int(4)), "7");
        assert_eq!(format!("{}", Num::Int(3) + Num::Float(4.0)), "7.0");
        assert_eq!(format!("{}", Num::Int(3) / Num::Int(3)), "1.0");
        assert_eq!(format!("{}", max(Num::Int(20), Num::Float(5.0))), "20");
        assert_eq!(format!("{}", min(Num::Int(3840), Num::Float(9999.0))), "3840");
        assert_eq!(format!("{}", Num::Float(12.345).round_to(2)), "12.35".parse::<f64>().map(|_| "12.35").unwrap());
        assert_eq!(round_float(0.125, 2), 0.12);
        assert_eq!(round_float(2.675, 2), 2.67);
        assert_eq!(format_g(105.0), "105");
        assert_eq!(format_g(12.5), "12.5");
        assert_eq!(format_g(0.1), "0.1");
        assert_eq!(format_g(1234567.0), "1.23457e+06");
        assert_eq!(format_g(0.00001234), "1.234e-05");
        assert_eq!(format_g(3.0000001), "3");
        assert_eq!(format_g(999999.5), "1e+06");
    }
}
