//! Parity probe for fonts, text measuring and images; see tests/parity/render_probe.py and
//! tests/parity/image_probe.py.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use songcut_render::fonts::{self, FaceRef};
use songcut_render::image::{data_uri_bytes, Filter, Image};
use songcut_render::{cover_image, decode_image, fit_text, wrap_text, Font};

/// [width, height, sha256 of the RGBA bytes] (what the Python side computes from tobytes()).
fn digest(image: Option<Image>) -> Value {
    match image {
        Some(image) => json!([
            image.width,
            image.height,
            Sha256::digest(&image.data).iter().map(|byte| format!("{byte:02x}")).collect::<String>()
        ]),
        None => json!(null),
    }
}

fn filter(name: &str) -> Filter {
    match name {
        "box" => Filter::Box,
        "bilinear" => Filter::Bilinear,
        "hamming" => Filter::Hamming,
        "bicubic" => Filter::Bicubic,
        _ => Filter::Lanczos,
    }
}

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
            "decode_raw" => decode_image(arg["uri"].as_str().unwrap_or("")).map_or(json!(null), |image| {
                use base64::Engine;
                json!(base64::engine::general_purpose::STANDARD.encode(&image.data))
            }),
            "decode_image" => digest(decode_image(arg["uri"].as_str().unwrap_or(""))),
            "cover_image" => {
                let transform = arg.get("transform").filter(|value| !value.is_null());
                digest(cover_image(arg["uri"].as_str().unwrap_or(""), transform))
            }
            "resize" => {
                let image = data_uri_bytes(arg["uri"].as_str().unwrap_or("")).and_then(|bytes| Image::decode(&bytes));
                let area = arg["box"].as_array().map(|values| {
                    let value = |index: usize| values[index].as_f64().unwrap_or(0.0) as f32;
                    [value(0), value(1), value(2), value(3)]
                });
                let size = |key: &str| arg[key].as_u64().unwrap_or(1) as u32;
                digest(image.map(|image| {
                    image.resize(size("width"), size("height"), filter(arg["filter"].as_str().unwrap_or("")), area)
                }))
            }
            "fit" => {
                let image = data_uri_bytes(arg["uri"].as_str().unwrap_or("")).and_then(|bytes| Image::decode(&bytes));
                let size = |key: &str| arg[key].as_u64().unwrap_or(1) as u32;
                digest(image.map(|image| image.fit(size("width"), size("height"), Filter::Lanczos)))
            }
            "crop_composite" => {
                let image = data_uri_bytes(arg["uri"].as_str().unwrap_or("")).and_then(|bytes| Image::decode(&bytes));
                let top = data_uri_bytes(arg["top"].as_str().unwrap_or("")).and_then(|bytes| Image::decode(&bytes));
                let b = |index: usize| arg["box"][index].as_f64().unwrap_or(0.0);
                digest(image.zip(top).map(|(image, top)| {
                    let mut cropped = image.crop(b(0), b(1), b(2), b(3));
                    cropped.alpha_composite(&top, arg["x"].as_i64().unwrap_or(0), arg["y"].as_i64().unwrap_or(0));
                    cropped
                }))
            }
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
