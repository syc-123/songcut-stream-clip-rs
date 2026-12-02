//! Text fitting with any measuring function (common.py fit_text, hydrogen.py wrap_text).

/// common.py `fit_text`: shorten with "…" until `measure` fits `width` pixels.
pub fn fit_text(text: &str, measure: impl Fn(&str) -> f64, width: f64) -> String {
    if measure(text) <= width {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() && measure(&(chars.iter().collect::<String>() + "…")) > width {
        chars.pop();
    }
    chars.into_iter().collect::<String>() + "…"
}

/// hydrogen.py `wrap_text`: break into at most `max_lines` rows of `width` pixels; the last
/// row is shortened with "…" when the text does not fit.
pub fn wrap_text(value: &str, measure: impl Fn(&str) -> f64, width: f64, max_lines: usize) -> Vec<String> {
    let mut rows = Vec::new();
    let mut line = String::new();
    for char in value.chars().filter(|&char| char != '\r') {
        if char != '\n' && measure(&format!("{line}{char}")) <= width {
            line.push(char);
            continue;
        }
        if rows.len() + 1 == max_lines {
            while !line.is_empty() && measure(&format!("{line}…")) > width {
                line.pop();
            }
            rows.push(format!("{line}…"));
            return rows;
        }
        rows.push(std::mem::take(&mut line));
        if char != '\n' {
            line.push(char);
        }
    }
    rows.push(line);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(text: &str) -> f64 {
        text.chars().count() as f64 * 10.0
    }

    #[test]
    fn fit_and_wrap() {
        assert_eq!(fit_text("abcdef", count, 60.0), "abcdef");
        assert_eq!(fit_text("abcdef", count, 45.0), "abc…");
        assert_eq!(wrap_text("abcdef", count, 30.0, 3), ["abc", "def"]);
        assert_eq!(wrap_text("abcdefgh", count, 30.0, 2), ["abc", "de…"]);
        assert_eq!(wrap_text("a\nb", count, 30.0, 2), ["a", "b"]);
        assert_eq!(wrap_text("", count, 30.0, 1), [""]);
    }
}
