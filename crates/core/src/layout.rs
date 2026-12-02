//! Free layout: every element's saved move / scale / size / font settings with schema defaults
//! (studio/layers.py normalize_transform, normalize_layout, group_box/font/option/size).

use serde_json::{json, Map, Value};

use crate::project::theme_of;
use crate::py::Num;
use crate::{py, schema};

/// One option of an element (all current options are percentages; booleans are kept for
/// schema entries of type "boolean").
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OptionValue {
    Bool(bool),
    Number(f64),
}

impl OptionValue {
    pub fn number(self) -> f64 {
        match self {
            OptionValue::Number(value) => value,
            OptionValue::Bool(flag) => f64::from(u8::from(flag)),
        }
    }
}

/// One element's settings after normalisation.
#[derive(Clone, Debug, PartialEq)]
pub struct Transform {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub visible: bool,
    /// Resizable elements only.
    pub width: Option<f64>,
    pub height: Option<f64>,
    /// Elements with texts only ("" = the schema font).
    pub font: Option<String>,
    pub sizes: Vec<(String, f64)>,
    pub options: Vec<(String, OptionValue)>,
    /// The same values as Python numbers (int or float), for text output that must match.
    pub nums: TransformNums,
}

/// Transform values with Python's int / float distinction (a missing value takes the schema's
/// int default; a saved value becomes a float, or the int bound it was clamped to).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TransformNums {
    pub x: Option<Num>,
    pub y: Option<Num>,
    pub scale: Option<Num>,
    pub width: Option<Num>,
    pub height: Option<Num>,
    pub sizes: Vec<(String, Num)>,
    pub options: Vec<(String, Num)>,
}

impl Transform {
    pub fn size(&self, text: &str) -> Option<f64> {
        self.sizes.iter().find(|(key, _)| key == text).map(|(_, size)| *size)
    }

    pub fn option(&self, name: &str) -> Option<OptionValue> {
        self.options.iter().find(|(key, _)| key == name).map(|(_, value)| *value)
    }

    /// The same dictionary the Python studio builds (used by tests and the parity probe).
    pub fn to_json(&self, spec: &Value) -> Value {
        let num = |value: Option<Num>, fallback: f64| match value {
            Some(Num::Int(v)) => json!(v),
            Some(Num::Float(v)) => json!(v),
            None => json!(fallback),
        };
        let mut map = Map::new();
        map.insert("x".into(), num(self.nums.x, self.x));
        map.insert("y".into(), num(self.nums.y, self.y));
        map.insert("scale".into(), num(self.nums.scale, self.scale));
        map.insert("visible".into(), json!(self.visible));
        if let (Some(width), Some(height)) = (self.width, self.height) {
            map.insert("width".into(), num(self.nums.width, width));
            map.insert("height".into(), num(self.nums.height, height));
        }
        if spec.get("texts").is_some_and(py::truthy) {
            map.insert("font".into(), json!(self.font.clone().unwrap_or_default()));
            let sizes: Map<String, Value> = self
                .sizes
                .iter()
                .map(|(key, size)| {
                    let exact = self.nums.sizes.iter().find(|(name, _)| name == key).map(|(_, value)| *value);
                    (key.clone(), num(exact, *size))
                })
                .collect();
            map.insert("sizes".into(), Value::Object(sizes));
        }
        if spec.get("options").is_some_and(py::truthy) {
            let options: Map<String, Value> = self
                .options
                .iter()
                .map(|(key, value)| {
                    let exact = self.nums.options.iter().find(|(name, _)| name == key).map(|(_, value)| *value);
                    let value = match value {
                        OptionValue::Bool(flag) => json!(flag),
                        OptionValue::Number(number) => num(exact, *number),
                    };
                    (key.clone(), value)
                })
                .collect();
            map.insert("options".into(), Value::Object(options));
        }
        Value::Object(map)
    }
}

/// A schema number as Python reads it (JSON ints stay ints).
fn spec_num(spec: &Value, key: &str) -> Num {
    spec.get(key).and_then(Num::from_json).unwrap_or(Num::Int(0))
}

fn spec_number(spec: &Value, key: &str) -> f64 {
    spec.get(key).and_then(py::float).unwrap_or(0.0)
}

/// One element's settings with schema defaults (mirrors normalizeTransform in layout-editor.js).
pub fn normalize_transform(spec: &Value, value: &Value) -> Transform {
    let empty = Map::new();
    let value = value.as_object().unwrap_or(&empty);
    let x = py::finite_num(value.get("x"), Num::Int(0), Num::Int(-1920), Num::Int(1920));
    let y = py::finite_num(value.get("y"), Num::Int(0), Num::Int(-1920), Num::Int(1920));
    let scale = py::finite_num(value.get("scale"), Num::Int(1), Num::Float(0.25), Num::Int(2));
    let mut result = Transform {
        x: x.f(),
        y: y.f(),
        scale: scale.f(),
        visible: value.get("visible") != Some(&Value::Bool(false)),
        width: None,
        height: None,
        font: None,
        sizes: Vec::new(),
        options: Vec::new(),
        nums: TransformNums { x: Some(x), y: Some(y), scale: Some(scale), ..TransformNums::default() },
    };
    if spec.get("resizable").is_some_and(py::truthy) {
        let width = py::finite_num(value.get("width"), spec_num(spec, "width"), Num::Int(20), Num::Int(3840));
        let height = py::finite_num(value.get("height"), spec_num(spec, "height"), Num::Int(20), Num::Int(2160));
        result.width = Some(width.f());
        result.height = Some(height.f());
        result.nums.width = Some(width);
        result.nums.height = Some(height);
    }
    let has_options = spec.get("options").is_some_and(py::truthy);
    if let Some(texts) = spec.get("texts").filter(|texts| py::truthy(texts)).and_then(Value::as_object) {
        // Python slices to 100 code points.
        result.font = Some(match value.get("font") {
            Some(Value::String(font)) => font.chars().take(100).collect(),
            _ => String::new(),
        });
        let sizes = value.get("sizes").and_then(Value::as_object);
        // Before an element had options, its saved sizes meant something else (schema "legacySizes").
        let legacy = if has_options && value.get("options").is_none_or(Value::is_null) {
            spec.get("legacySizes").and_then(Value::as_object)
        } else {
            None
        };
        for (key, text) in texts {
            let saved = py::finite_number(sizes.and_then(|sizes| sizes.get(key))).map(|size| size.clamp(-1e9, 1e9));
            let factor = legacy.and_then(|legacy| legacy.get(key)).and_then(py::float).unwrap_or(1.0);
            let default = spec_num(text, "size");
            let size = match saved {
                Some(saved) => {
                    let scaled = saved * factor;
                    if scaled.is_finite() {
                        py::min(Num::Int(300), py::max(Num::Int(6), Num::Float(scaled)))
                    } else {
                        default
                    }
                }
                None => default,
            };
            result.sizes.push((key.clone(), size.f()));
            result.nums.sizes.push((key.clone(), size));
        }
    }
    if let Some(options) = spec.get("options").filter(|options| py::truthy(options)).and_then(Value::as_object) {
        let saved_options = value.get("options").and_then(Value::as_object);
        for (key, option) in options {
            let saved = saved_options.and_then(|saved| saved.get(key)).filter(|saved| !saved.is_null());
            let value = if option.get("type").and_then(Value::as_str) == Some("boolean") {
                OptionValue::Bool(match saved {
                    None => option.get("default").is_some_and(py::truthy),
                    Some(saved) => saved != &Value::Bool(false),
                })
            } else {
                let number = py::finite_num(
                    saved,
                    spec_num(option, "default"),
                    spec_num(option, "min"),
                    spec_num(option, "max"),
                );
                result.nums.options.push((key.clone(), number));
                OptionValue::Number(number.f())
            };
            result.options.push((key.clone(), value));
        }
    }
    result
}

/// All elements of the project's theme, in schema (drawing) order.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub theme: &'static str,
    pub items: Vec<(&'static str, Transform)>,
}

impl Layout {
    pub fn get(&self, key: &str) -> Option<&Transform> {
        self.items.iter().find(|(name, _)| *name == key).map(|(_, transform)| transform)
    }

    /// The schema entry of an element.
    pub fn spec(&self, key: &str) -> &'static Value {
        layout_spec(self.theme, key)
    }

    /// (x, y, width, height) of an element in unscaled canvas coordinates.
    pub fn group_box(&self, key: &str) -> (f64, f64, f64, f64) {
        let spec = self.spec(key);
        let transform = self.get(key);
        (
            spec_number(spec, "x"),
            spec_number(spec, "y"),
            transform.and_then(|t| t.width).unwrap_or_else(|| spec_number(spec, "width")),
            transform.and_then(|t| t.height).unwrap_or_else(|| spec_number(spec, "height")),
        )
    }

    /// The chosen font family, else the schema font, else 微软雅黑.
    pub fn group_font(&self, key: &str) -> String {
        if let Some(font) = self.get(key).and_then(|t| t.font.as_deref()).filter(|font| !font.is_empty()) {
            return font.to_string();
        }
        match self.spec(key).get("font") {
            Some(Value::String(font)) if !font.is_empty() => font.clone(),
            _ => "Microsoft YaHei".into(),
        }
    }

    pub fn group_option(&self, key: &str, option: &str) -> Option<OptionValue> {
        self.get(key).and_then(|t| t.option(option)).or_else(|| {
            let default = self.spec(key).get("options")?.get(option)?.get("default")?;
            match default {
                Value::Bool(flag) => Some(OptionValue::Bool(*flag)),
                other => py::float(other).map(OptionValue::Number),
            }
        })
    }

    pub fn group_size(&self, key: &str, text: &str) -> f64 {
        self.get(key).and_then(|t| t.size(text)).unwrap_or_else(|| {
            self.spec(key).get("texts").and_then(|texts| texts.get(text)).map_or(16.0, |text| spec_number(text, "size"))
        })
    }

    /// group_box with Python number types.
    pub fn group_box_num(&self, key: &str) -> (Num, Num, Num, Num) {
        let spec = self.spec(key);
        let nums = self.get(key).map(|t| &t.nums);
        (
            spec_num(spec, "x"),
            spec_num(spec, "y"),
            nums.and_then(|n| n.width).unwrap_or_else(|| spec_num(spec, "width")),
            nums.and_then(|n| n.height).unwrap_or_else(|| spec_num(spec, "height")),
        )
    }

    /// group_size with Python number types.
    pub fn group_size_num(&self, key: &str, text: &str) -> Num {
        self.get(key)
            .and_then(|t| t.nums.sizes.iter().find(|(name, _)| name == text).map(|(_, value)| *value))
            .unwrap_or_else(|| {
                self.spec(key)
                    .get("texts")
                    .and_then(|texts| texts.get(text))
                    .map_or(Num::Int(16), |t| spec_num(t, "size"))
            })
    }

    /// group_option with Python number types.
    pub fn group_option_num(&self, key: &str, option: &str) -> Option<Num> {
        self.get(key)
            .and_then(|t| t.nums.options.iter().find(|(name, _)| name == option).map(|(_, value)| *value))
            .or_else(|| self.spec(key).get("options")?.get(option)?.get("default").and_then(Num::from_json))
    }

    pub fn to_json(&self) -> Value {
        let map: Map<String, Value> =
            self.items.iter().map(|(key, transform)| (key.to_string(), transform.to_json(self.spec(key)))).collect();
        Value::Object(map)
    }
}

/// The schema entry of an element (center-record has a fixed full-canvas schema).
pub fn layout_spec(theme: &str, key: &str) -> &'static Value {
    static NULL: Value = Value::Null;
    schema::layout_groups(theme).into_iter().find(|(name, _)| *name == key).map_or(&NULL, |(_, spec)| spec)
}

pub fn normalize_layout(project: &Value) -> Layout {
    let theme = theme_of(project);
    let empty = Value::Object(Map::new());
    let values = match project.get("layouts") {
        Some(Value::Object(layouts)) => layouts.get(theme).filter(|value| value.is_object()).unwrap_or(&empty),
        _ => &empty,
    };
    let mut items: Vec<(&'static str, Transform)> = Vec::new();
    for (key, spec) in schema::layout_groups(theme) {
        let mut value = values.get(key).cloned().unwrap_or_else(|| empty.clone());
        let cover = items.iter().find(|(name, _)| *name == "cover").map(|(_, cover)| cover);
        // Old vinyl projects only stored the cover transform; the tonearm moved with it.
        let legacy_arm = theme == "vinyl-player" && key == "arm" && values.get("arm").is_none_or(Value::is_null);
        if let (true, Some(cover)) = (legacy_arm, cover) {
            let origin = layout_spec(theme, "cover");
            value = json!({
                "x": cover.x + (spec_number(origin, "x") - spec_number(spec, "x")) * (1.0 - cover.scale),
                "y": cover.y + (spec_number(origin, "y") - spec_number(spec, "y")) * (1.0 - cover.scale),
                "scale": cover.scale,
                "visible": cover.visible,
            });
        }
        items.push((key, normalize_transform(spec, &value)));
    }
    Layout { theme, items }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(project: Value) -> Value {
        normalize_layout(&project).to_json()
    }

    #[test]
    fn bad_values_fall_back_to_identity() {
        let project = json!({"theme": "flow-player", "layouts": {"flow-player": {
            "cover": {"scale": "inf", "x": "nan"}, "info": {"visible": false}}}});
        let result = layout(project);
        assert_eq!(result["cover"], json!({"x": 0, "y": 0, "scale": 1, "visible": true, "width": 560, "height": 560}));
        assert_eq!(result["info"]["visible"], json!(false));
    }

    #[test]
    fn scale_is_clamped() {
        let result = layout(json!({"theme": "flow-player", "layouts": {"flow-player": {"cover": {"scale": 9}}}}));
        assert_eq!(result["cover"]["scale"], json!(2));
    }

    #[test]
    fn legacy_vinyl_cover_transform_moves_arm_with_it() {
        let result = layout(json!({"theme": "vinyl-player", "layouts": {"vinyl-player": {
            "cover": {"x": 100, "y": -30, "scale": 1.5, "visible": false}}}}));
        assert_eq!(result["arm"], json!({"x": 175.0, "y": -30.5, "scale": 1.5, "visible": false}));
    }

    #[test]
    fn removed_themes_open_as_flow_player() {
        assert!(layout(json!({"theme": "paper"})).get("footer").is_some());
    }

    #[test]
    fn progress_and_controls_are_one_element() {
        let result = layout(json!({"theme": "flow-player", "layouts": {"flow-player": {"controls": {"x": 50}}}}));
        assert!(result.get("controls").is_none());
        assert!(result.get("progress").is_some());
    }

    #[test]
    fn width_height_font_and_sizes() {
        let project = json!({"theme": "flow-player", "layouts": {"flow-player": {"info": {
            "width": 9999, "height": "40", "font": "SimHei", "sizes": {"title": 30, "artist": -5, "bogus": 3}}}}});
        let layout = normalize_layout(&project);
        let info = layout.get("info").unwrap();
        assert_eq!((info.width, info.height, info.font.as_deref()), (Some(3840.0), Some(40.0), Some("SimHei")));
        assert_eq!(layout.to_json()["info"]["sizes"], json!({"title": 30.0, "artist": 6, "album": 17}));
        assert_eq!(layout.group_box("info"), (90.0, 700.0, 3840.0, 40.0));
        assert_eq!(layout.group_font("info"), "SimHei");
        assert_eq!(layout.group_font("progress"), "Consolas");
        assert_eq!(layout.group_size("info", "album"), 17.0);
    }

    #[test]
    fn current_lyric_options_and_old_sizes() {
        let fresh = layout(json!({"theme": "flow-player"}));
        assert_eq!(fresh["lyrics"]["options"], json!({"activeScale": 118, "lineSpacing": 100}));
        let old =
            layout(json!({"theme": "flow-player", "layouts": {"flow-player": {"lyrics": {"sizes": {"main": 39}}}}}));
        assert!((old["lyrics"]["sizes"]["main"].as_f64().unwrap() - 33.0).abs() < 0.05);
        let new = layout(json!({"theme": "flow-player", "layouts": {"flow-player": {"lyrics": {
            "sizes": {"main": 39}, "options": {"activeBold": false, "activeScale": 50, "lineSpacing": 400}}}}}));
        assert_eq!(new["lyrics"]["sizes"]["main"], json!(39.0));
        assert_eq!(new["lyrics"]["options"], json!({"activeScale": 100, "lineSpacing": 300}));
    }

    #[test]
    fn other_themes_keep_the_simple_transform() {
        let result = layout(json!({"theme": "vinyl-player"}));
        assert_eq!(result["cover"], json!({"x": 0, "y": 0, "scale": 1, "visible": true}));
        let center = normalize_layout(&json!({"theme": "center-record"}));
        let keys: Vec<&str> = center.items.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, ["cover", "arm", "info", "lyrics", "progress"]);
        assert_eq!(center.group_box("info"), (0.0, 0.0, 1920.0, 1080.0));
    }
}
