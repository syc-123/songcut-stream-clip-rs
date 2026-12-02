//! Parity probe: reads one JSON request per line on stdin and prints the Rust result, so
//! tests/parity/core_probe.py can compare it with the Python studio (存档1) on random input.

use std::io::{BufRead, Write};

use serde_json::{json, Value};
use songcut_core::themes::{center_record, contrast, hydrogen, portrait};
use songcut_core::*;

/// The fake text measure both sides use: every character has its own width.
fn measure(scale: f64) -> impl Fn(&str) -> f64 {
    move |text: &str| text.chars().map(|char| f64::from(char as u32 % 17 + 5)).sum::<f64>() * scale
}

fn sizes(value: &Value) -> Vec<(String, f64)> {
    value
        .as_object()
        .map_or_else(Vec::new, |map| map.iter().map(|(k, v)| (k.clone(), v.as_f64().unwrap_or(0.0))).collect())
}

fn area(value: &Value) -> (f64, f64, f64, f64) {
    let n = |index: usize| value[index].as_f64().unwrap_or(0.0);
    (n(0), n(1), n(2), n(3))
}

fn options(value: &Value) -> Vec<(String, OptionValue)> {
    value.as_object().map_or_else(Vec::new, |map| {
        map.iter().map(|(k, v)| (k.clone(), OptionValue::Number(v.as_f64().unwrap_or(0.0)))).collect()
    })
}

fn default_sample() -> Vec<String> {
    hydrogen::DEFAULT_GRADIENT.iter().map(|color| color.to_string()).collect()
}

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
            "hydrogen.normalize_settings" => json!(hydrogen::normalize_settings(arg)),
            "hydrogen.gradient_colors_from_pixels" => {
                let pixels: Vec<u8> = arg
                    .as_array()
                    .map_or_else(Vec::new, |items| items.iter().map(|v| v.as_u64().unwrap_or(0) as u8).collect());
                json!(hydrogen::gradient_colors_from_pixels(&pixels))
            }
            "hydrogen.display_colors" => json!(hydrogen::display_colors(arg, default_sample)),
            "hydrogen.theme_ink" => json!(hydrogen::theme_ink(arg)),
            "hydrogen.layout" => {
                let lines = arg["lines"].as_array().cloned().unwrap_or_default();
                let prepared = hydrogen::prepare_lyrics(&lines, measure(28.0 / 20.0), measure(18.0 / 20.0));
                let layout = hydrogen::lyric_layout(
                    &prepared,
                    arg["seconds"].as_f64().unwrap_or(0.0),
                    arg["scrolling"].as_bool().unwrap_or(true),
                );
                json!({"prepared": prepared, "layout": layout})
            }
            "center_record.lyric_motion" => {
                let lines = arg["lines"].as_array().cloned().unwrap_or_default();
                let rows = center_record::lyric_motion(&lines, arg["seconds"].as_f64().unwrap_or(0.0));
                json!(rows
                    .iter()
                    .map(|row| json!({"index": row.index, "alpha": row.alpha, "offset": row.offset}))
                    .collect::<Vec<_>>())
            }
            "center_record.accent" => json!(center_record::accent(&center_record::colors(arg, default_sample))),
            "portrait.geometry" => {
                let theme = arg["theme"].as_str().unwrap_or("");
                let sizes = sizes(&arg["sizes"]);
                let a = area(&arg["box"]);
                json!({
                    "info": portrait::info_layout(theme, a, &sizes),
                    "frame": portrait::lyric_frame(theme, a, &sizes, &options(&arg["options"])),
                    "progress": portrait::progress_layout(theme, a, &sizes),
                    "controls": portrait::controls_layout(theme, a),
                    "footer": portrait::footer_layout(a, arg["footer"].as_f64().unwrap_or(0.0)),
                })
            }
            "portrait.immersive" => {
                let lines = arg["lines"].as_array().cloned().unwrap_or_default();
                let sizes = sizes(&arg["sizes"]);
                let frame =
                    portrait::lyric_frame("immersive-lyrics", area(&arg["box"]), &sizes, &options(&arg["options"]));
                let blocks = portrait::immersive_blocks(&lines, measure(1.0), measure(0.5), &frame);
                let seconds = arg["seconds"].as_f64().unwrap_or(0.0);
                let duration = arg["duration"].as_f64().unwrap_or(0.0);
                let times: Vec<f64> = blocks.iter().map(|block| block.time).collect();
                json!({
                    "blocks": blocks,
                    "layout": portrait::immersive_layout(&blocks, seconds, duration, &frame),
                    "mask": portrait::lyrics_mask_column(&frame),
                    "active": portrait::active_line(&times, seconds),
                })
            }
            "portrait.colors" => {
                let colors = hydrogen::display_colors(arg, default_sample);
                let mut dark = arg.clone();
                if let Value::Object(map) = &mut dark {
                    map.insert("hydrogenAppearance".into(), json!("dark"));
                }
                let colors_dark = hydrogen::display_colors(&dark, default_sample);
                let t = arg["t"].as_f64().unwrap_or(0.0);
                json!({
                    "geq": portrait::fluid_geq(&colors_dark, true),
                    "still": portrait::fluid_geq(&colors_dark, false),
                    "fluid": portrait::fluid_color(&colors_dark, arg["u"].as_f64().unwrap_or(0.0), arg["v"].as_f64().unwrap_or(0.0), t),
                    "tint": portrait::dim_tint(&colors_dark),
                    "blur": portrait::backdrop_blur(arg),
                    "light": colors,
                })
            }
            "portrait.row_fills" => {
                let widths: Vec<f64> = arg["widths"]
                    .as_array()
                    .map_or_else(Vec::new, |items| items.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect());
                json!(portrait::row_fills(&widths, arg["fill"].as_f64().unwrap_or(0.0)))
            }
            "contrast" => {
                let project = &arg["project"];
                let groups: Vec<&str> = arg["groups"]
                    .as_array()
                    .map_or_else(Vec::new, |items| items.iter().filter_map(Value::as_str).collect());
                let samples: Vec<u8> = arg["samples"]
                    .as_array()
                    .map_or_else(Vec::new, |items| items.iter().map(|v| v.as_u64().unwrap_or(0) as u8).collect());
                json!({
                    "blur": contrast::background_blur(project),
                    "timeline": contrast::timeline(&samples, contrast::RATE),
                    "rects": groups.iter().map(|group| contrast::sample_rectangle(project, group)).collect::<Vec<_>>(),
                    "single": contrast::sample_filter(project, groups[0]),
                    "multi": contrast::sample_groups_filter(project, &groups),
                })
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
