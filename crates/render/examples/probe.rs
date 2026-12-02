//! Parity probe for fonts, text measuring and images; see tests/parity/render_probe.py and
//! tests/parity/image_probe.py.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use songcut_render::draw::{Canvas, Draw};
use songcut_render::fonts::{self, FaceRef};
use songcut_render::image::{data_uri_bytes, Filter, Gray, Image};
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

fn ink4(value: &Value) -> Option<[u8; 4]> {
    let items = value.as_array()?;
    let channel = |index: usize| items.get(index).and_then(Value::as_u64).unwrap_or(255) as u8;
    Some([channel(0), channel(1), channel(2), channel(3)])
}

fn points(value: &Value) -> Vec<(f64, f64)> {
    value.as_array().map_or_else(Vec::new, |items| {
        items.iter().map(|point| (point[0].as_f64().unwrap_or(0.0), point[1].as_f64().unwrap_or(0.0))).collect()
    })
}

fn quad(value: &Value) -> [f64; 4] {
    let n = |index: usize| value[index].as_f64().unwrap_or(0.0);
    [n(0), n(1), n(2), n(3)]
}

/// Apply the drawing operations of tests/parity/draw_probe.py.
fn run_ops<C: Canvas>(canvas: &mut C, ops: &[Value], ink: impl Fn(&Value) -> Option<C::Ink>) {
    let mut draw = Draw::new(canvas);
    for op in ops {
        let width = op["width"].as_i64().unwrap_or(1) as i32;
        match op["op"].as_str().unwrap_or("") {
            "rectangle" => draw.rectangle(quad(&op["xy"]), ink(&op["fill"]), ink(&op["outline"]), width),
            "ellipse" => draw.ellipse(quad(&op["xy"]), ink(&op["fill"]), ink(&op["outline"]), width),
            "rounded_rectangle" => draw.rounded_rectangle(
                quad(&op["xy"]),
                op["radius"].as_f64().unwrap_or(0.0),
                ink(&op["fill"]),
                ink(&op["outline"]),
                width,
            ),
            "pieslice" => {
                if let Some(fill) = ink(&op["fill"]) {
                    draw.pieslice(
                        quad(&op["xy"]),
                        op["start"].as_f64().unwrap_or(0.0),
                        op["end"].as_f64().unwrap_or(0.0),
                        fill,
                    )
                }
            }
            "arc" => {
                if let Some(fill) = ink(&op["fill"]) {
                    draw.arc(
                        quad(&op["xy"]),
                        op["start"].as_f64().unwrap_or(0.0),
                        op["end"].as_f64().unwrap_or(0.0),
                        fill,
                        width,
                    )
                }
            }
            "polygon" => {
                if let Some(fill) = ink(&op["fill"]) {
                    draw.polygon(&points(&op["xy"]), fill)
                }
            }
            "line" => {
                if let Some(fill) = ink(&op["fill"]) {
                    draw.line(&points(&op["xy"]), fill, width, op["joint"].as_str() == Some("curve"))
                }
            }
            "fill_rect" => {
                if let Some(fill) = ink(&op["fill"]) {
                    draw.rectangle(quad(&op["xy"]), Some(fill), None, 1)
                }
            }
            "text" => {
                if let (Some(fill), Some(font)) = (ink(&op["fill"]), font_of(&op["font"])) {
                    let xy = quad(&op["xy"]);
                    draw.text(
                        (xy[0], xy[1]),
                        op["text"].as_str().unwrap_or(""),
                        &font,
                        fill,
                        op["anchor"].as_str().unwrap_or("la"),
                    )
                }
            }
            "point" => {
                if let Some(fill) = ink(&op["fill"]) {
                    let xy = quad(&op["xy"]);
                    draw.point(xy[0], xy[1], fill)
                }
            }
            _ => {}
        }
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
            "render" => font_of(arg).and_then(|font| {
                let start = (arg["start"][0].as_f64().unwrap_or(0.0), arg["start"][1].as_f64().unwrap_or(0.0));
                font.render(arg["text"].as_str().unwrap_or(""), arg["anchor"].as_str().unwrap_or("la"), start)
            }).map_or(json!(null), |(mask, offset)| {
                use base64::Engine;
                json!({"size": [mask.width, mask.height], "offset": [offset.0, offset.1], "data": base64::engine::general_purpose::STANDARD.encode(&mask.data)})
            }),
            "layout" => font_of(arg).map_or(json!(null), |font| {
                json!(font.layout(arg["text"].as_str().unwrap_or("")).iter().map(|g| json!([g.index, g.x_advance, g.x_offset, g.y_offset])).collect::<Vec<_>>())
            }),
            "render_glyphs" => font_of(arg).and_then(|font| {
                let glyphs: Vec<songcut_render::text::GlyphInfo> = arg["glyphs"].as_array().map_or_else(Vec::new, |items| items.iter().map(|g| songcut_render::text::GlyphInfo {
                    index: g[0].as_u64().unwrap_or(0) as u32, x_advance: g[1].as_i64().unwrap_or(0), x_offset: g[2].as_i64().unwrap_or(0), y_offset: g[3].as_i64().unwrap_or(0) }).collect());
                font.render_layout(&glyphs, arg["anchor"].as_str().unwrap_or("la"))
            }).map_or(json!(null), |(mask, offset)| {
                use base64::Engine;
                json!({"size": [mask.width, mask.height], "offset": [offset.0, offset.1], "data": base64::engine::general_purpose::STANDARD.encode(&mask.data)})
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
            "draw" => {
                let (width, height) =
                    (arg["width"].as_u64().unwrap_or(1) as u32, arg["height"].as_u64().unwrap_or(1) as u32);
                let ops = arg["ops"].as_array().cloned().unwrap_or_default();
                if arg["mode"] == "L" {
                    let mut gray = Gray::new(width, height);
                    run_ops(&mut gray, &ops, |value| value.as_u64().map(|v| v as u8));
                    let data = gray.data;
                    json!([
                        width,
                        height,
                        Sha256::digest(&data).iter().map(|byte| format!("{byte:02x}")).collect::<String>()
                    ])
                } else {
                    let mut image = Image::new(width, height);
                    run_ops(&mut image, &ops, ink4);
                    digest(Some(image))
                }
            }
            "filter" => {
                let image = data_uri_bytes(arg["uri"].as_str().unwrap_or("")).and_then(|bytes| Image::decode(&bytes));
                let other = data_uri_bytes(arg["other"].as_str().unwrap_or("")).and_then(|bytes| Image::decode(&bytes));
                let value = arg["value"].as_f64().unwrap_or(0.0);
                let gray_digest = |gray: Gray| json!([gray.width, gray.height, Sha256::digest(&gray.data).iter().map(|byte| format!("{byte:02x}")).collect::<String>()]);
                match (arg["op"].as_str().unwrap_or(""), image) {
                    ("blur", Some(image)) => digest(Some(image.gaussian_blur(value))),
                    ("blur_gray", Some(image)) => gray_digest(image.channel(0).gaussian_blur(value)),
                    ("color", Some(image)) => digest(Some(image.enhance_color(value))),
                    ("rotate", Some(image)) => digest(Some(image.rotate_bicubic(value, arg["expand"].as_bool().unwrap_or(false)))),
                    ("gray", Some(image)) => gray_digest(image.to_gray()),
                    ("add", Some(image)) => gray_digest(image.channel(0).add(&image.channel(1), 1.0, -128)),
                    ("paste", Some(mut image)) => {
                        if let Some(other) = other {
                            let mask = other.channel(3);
                            image.paste(&other, arg["x"].as_i64().unwrap_or(0), arg["y"].as_i64().unwrap_or(0), Some(&mask));
                        }
                        digest(Some(image))
                    }
                    _ => json!(null),
                }
            }
            "layers" => {
                use songcut_render::layers::{clip_to_box, transform_layer, LayoutRenderer};
                let project = &arg["project"];
                let renderer = LayoutRenderer::new(project, arg["use_video"].as_bool().unwrap_or(false));
                let seconds = arg["seconds"].as_f64().unwrap_or(0.0);
                let mut painters = serde_json::Map::new();
                let mut moved = serde_json::Map::new();
                for key in renderer.keys() {
                    let image = renderer.paint(key, seconds);
                    let spec = renderer.layout.spec(key);
                    let bounds = (spec["x"].as_f64().unwrap_or(0.0), spec["y"].as_f64().unwrap_or(0.0));
                    let clipped = if spec.get("clip") == Some(&json!(false)) || spec.get("resizable").is_none() {
                        image.clone()
                    } else {
                        clip_to_box(&image, renderer.layout.group_box(key))
                    };
                    moved.insert(key.to_string(), digest(Some(transform_layer(&clipped, bounds, renderer.layout.get(key).unwrap()))));
                    painters.insert(key.to_string(), digest(Some(image)));
                }
                json!({"background": digest(Some(renderer.background.clone())), "painters": painters, "progress": digest(Some(renderer.progress_layer())), "moved": moved})
            }
            "ass" => {
                use songcut_render::ass::{alpha_ass_text, ass_text, Only};
                let contrast: Option<Vec<f64>> = arg["contrast"].as_array().map(|items| items.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect());
                let text = ass_text(&arg["project"], arg["duration"].as_f64().unwrap_or(1.0), Only::parse(arg["only"].as_str()), contrast.as_deref());
                json!({"text": text, "alpha": alpha_ass_text(&text)})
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
