//! Parity probe: reads one JSON request per line on stdin and prints the Rust result, so
//! tests/parity/core_probe.py can compare it with the Python studio (存档1) on random input.

use std::io::{BufRead, Write};

use serde_json::{json, Value};
use songcut_core::*;

fn main() {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in std::io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line.expect("stdin")).expect("JSON request");
        let arg = &request["arg"];
        let result = match request["fn"].as_str().unwrap_or("") {
            "normalize_layout" => normalize_layout(arg).to_json(),
            "theme_of" => json!(theme_of(arg)),
            "vinyl_seconds_per_turn" => json!(vinyl_seconds_per_turn(Some(arg))),
            "parse_time" => number(parse_time(arg)),
            "scroll_center_index" => {
                json!(scroll_center_index(
                    arg["lyrics"].as_array().map_or(&[][..], Vec::as_slice),
                    arg["seconds"].as_f64().unwrap_or(0.0)
                ))
            }
            "group_info" => {
                let layout = normalize_layout(&arg["project"]);
                let key = arg["key"].as_str().unwrap_or("");
                let (x, y, w, h) = layout.group_box(key);
                json!({"box": [x, y, w, h], "font": layout.group_font(key)})
            }
            other => json!({"error": format!("unknown fn {other}")}),
        };
        writeln!(out, "{result}").expect("stdout");
    }
}

/// JSON has no infinity / NaN: send them as the strings Python's float() reads back.
fn number(value: f64) -> Value {
    if value.is_finite() {
        json!(value)
    } else {
        json!(value.to_string())
    }
}
