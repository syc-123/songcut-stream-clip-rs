//! Parity probe for fonts and text measuring; see tests/parity/render_probe.py.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use songcut_render::fonts::{self, FaceRef};
use songcut_render::{fit_text, wrap_text, Font};

fn font_of(arg: &Value) -> Option<Font> {
    if let Some(theme) = arg["theme"].as_str() {
        return Font::theme(theme, arg["size"].as_f64()?);
    }
    let face = FaceRef { path: PathBuf::from(arg["path"].as_str()?), index: arg["index"].as_u64()? as u32 };
    Font::load(&face, arg["size"].as_f64()?)
}

fn main() {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in std::io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line.expect("stdin")).expect("JSON request");
        let arg = &request["arg"];
        let result = match request["fn"].as_str().unwrap_or("") {
            "names" => {
                let data = std::fs::read(arg["path"].as_str().unwrap_or("")).unwrap_or_default();
                match fonts::face_names(&data, arg["index"].as_u64().unwrap_or(0) as u32) {
                    Some((family, style)) => json!([family, style]),
                    None => json!("error"),
                }
            }
            "length" => font_of(arg).map_or(json!(null), |font| json!(font.length(arg["text"].as_str().unwrap_or("")))),
            "metrics" => font_of(arg).map_or(json!(null), |font| json!(font.metrics())),
            "fit_text" => font_of(arg).map_or(json!(null), |font| {
                json!(fit_text(arg["text"].as_str().unwrap_or(""), &font, arg["width"].as_f64().unwrap_or(0.0)))
            }),
            "wrap_text" => font_of(arg).map_or(json!(null), |font| {
                json!(wrap_text(
                    arg["text"].as_str().unwrap_or(""),
                    |text| font.length(text),
                    arg["width"].as_f64().unwrap_or(0.0),
                    arg["lines"].as_u64().unwrap_or(2) as usize
                ))
            }),
            "system_fonts" => {
                let bundled = Path::new(arg["bundled"].as_str().unwrap_or(""));
                fonts::init(bundled);
                let registry = fonts::registry();
                let face = |face: &Option<FaceRef>| face.as_ref().map(|f| json!([f.path, f.index]));
                let families: Vec<Value> = registry
                    .families
                    .iter()
                    .map(|(name, f)| json!([name, f.label, face(&f.regular), face(&f.bold), f.bundled]))
                    .collect();
                let list: Vec<Value> = registry.font_list().iter().map(|(name, _)| json!(name)).collect();
                json!({"families": families, "list": list})
            }
            other => json!({"error": format!("unknown fn {other}")}),
        };
        writeln!(out, "{result}").expect("stdout");
    }
}
