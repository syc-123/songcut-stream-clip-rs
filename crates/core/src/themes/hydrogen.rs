//! Hydrogen-player theme (studio/hydrogen.py): settings, background colours, lyric motion.

use serde::Serialize;
use serde_json::Value;

use crate::{parse_time, py};

pub const ART: (f64, f64, f64) = (78.0, 130.0, 420.0);

/// Lyric column (hydrogen.LYRICS).
pub mod lyrics {
    pub const X: f64 = 574.0;
    pub const TEXT_X: f64 = 602.0;
    pub const WIDTH: f64 = 1294.0;
    pub const TEXT_WIDTH: f64 = 1238.0;
    pub const TOP: f64 = 116.0;
    pub const BOTTOM: f64 = 1000.0;
    pub const FOCUS: f64 = 302.0;
}

pub const DEFAULT_GRADIENT: [&str; 3] = ["#14283b", "#293d4c", "#594636"];
pub const WHITE: &str = "#eff1f3";

/// hydrogen.normalize_settings.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Settings {
    #[serde(rename = "hydrogenAppearance")]
    pub appearance: &'static str,
    #[serde(rename = "hydrogenBackgroundColors")]
    pub colors: Vec<String>,
    #[serde(rename = "hydrogenBrightness")]
    pub brightness: f64,
    #[serde(rename = "hydrogenGradientStrength")]
    pub strength: f64,
}

fn is_hex6(text: &str) -> bool {
    text.len() == 7 && text.starts_with('#') && text[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn normalize_settings(project: &Value) -> Settings {
    let colors = match project.get("hydrogenBackgroundColors") {
        Some(Value::Array(items))
            if items.len() == 3 && items.iter().all(|item| item.as_str().is_some_and(is_hex6)) =>
        {
            items.iter().map(|item| item.as_str().unwrap_or_default().to_lowercase()).collect()
        }
        _ => DEFAULT_GRADIENT.iter().map(|color| color.to_string()).collect(),
    };
    Settings {
        appearance: if project.get("hydrogenAppearance").and_then(Value::as_str) == Some("light") {
            "light"
        } else {
            "dark"
        },
        colors,
        brightness: py::finite(project.get("hydrogenBrightness"), 1.0, 0.6, 1.4),
        strength: py::finite(project.get("hydrogenGradientStrength"), 1.0, 0.0, 1.0),
    }
}

fn mix(left: [f64; 3], right: [f64; 3], fraction: f64) -> [f64; 3] {
    [0, 1, 2].map(|index| left[index] + (right[index] - left[index]) * fraction)
}

/// hydrogen._rounded: floor(v + 0.5), clamped to 0-255.
pub fn rounded(values: [f64; 3]) -> [u8; 3] {
    values.map(|value| (value + 0.5).floor().clamp(0.0, 255.0) as u8)
}

fn hex([red, green, blue]: [u8; 3]) -> String {
    format!("#{red:02x}{green:02x}{blue:02x}")
}

fn rgb_of(color: &str) -> [f64; 3] {
    let parsed = crate::Rgba::parse(color).unwrap_or(crate::Rgba::rgb(0, 0, 0));
    parsed.rgb_array().map(f64::from)
}

/// Background colours sampled from the cover's RGBA pixels (32x32, BILINEAR in the caller).
pub fn gradient_colors_from_pixels(pixels: &[u8]) -> Vec<String> {
    let mut all: Vec<[f64; 3]> = Vec::new();
    let mut cool = Vec::new();
    let mut warm = Vec::new();
    // Python: range(0, len(pixels) - 3, 4).
    let mut index = 0;
    while index + 3 < pixels.len() {
        let [red, green, blue, alpha] = [0, 1, 2, 3].map(|offset| f64::from(pixels[index + offset]));
        index += 4;
        let light = (red + green + blue) / 3.0;
        if alpha < 180.0 || !(12.0..=244.0).contains(&light) {
            continue;
        }
        let color = [red, green, blue];
        all.push(color);
        if blue > red * 1.1 || green > red * 1.1 {
            cool.push(color);
        }
        if red > blue * 1.1 && red > green * 0.9 {
            warm.push(color);
        }
    }
    if all.is_empty() {
        return DEFAULT_GRADIENT.iter().map(|color| color.to_string()).collect();
    }
    let groups = [if cool.is_empty() { &all } else { &cool }, &all, if warm.is_empty() { &all } else { &warm }];
    let bases = [[8.0, 20.0, 35.0], [31.0, 43.0, 53.0], [45.0, 35.0, 29.0]];
    let amounts = [0.4, 0.3, 0.4];
    (0..3)
        .map(|slot| {
            let group = groups[slot];
            // Python sums the ints first, then divides.
            let average =
                [0, 1, 2].map(|channel| group.iter().map(|color| color[channel]).sum::<f64>() / group.len() as f64);
            hex(rounded(mix(bases[slot], average, amounts[slot])))
        })
        .collect()
}

/// hydrogen.display_colors. `sample_cover` gives the cover's colours for projects that have not
/// saved any (older or imported JSON).
pub fn display_colors(project: &Value, sample_cover: impl FnOnce() -> Vec<String>) -> [[u8; 3]; 3] {
    let mut settings = normalize_settings(project);
    if project.get("hydrogenBackgroundColors").is_none() {
        settings.colors = sample_cover();
    }
    let pale = [225.0, 241.0, 244.0];
    let mut result = [[0u8; 3]; 3];
    for (slot, color) in settings.colors.iter().take(3).enumerate() {
        let color = rgb_of(color);
        result[slot] = if settings.appearance == "light" {
            let tinted = mix(pale, mix(color, pale, 0.87), settings.strength);
            rounded(tinted.map(|value| value + (settings.brightness - 1.0) * 50.0))
        } else {
            rounded(mix([40.0, 46.0, 54.0], color, settings.strength).map(|value| value * settings.brightness))
        };
    }
    result
}

/// Colour at (x, y) of the 192x108 gradient that hydrogen.background scales up.
pub fn gradient_pixel(colors: &[[u8; 3]; 3], x: u32, y: u32) -> [u8; 3] {
    let t = f64::from(x * 10 * 1920 + y * 10 * 1080) / f64::from(1920u32 * 1920 + 1080 * 1080);
    let colors = colors.map(|color| color.map(f64::from));
    let (left, right, part) =
        if t < 0.56 { (colors[0], colors[1], t / 0.56) } else { (colors[1], colors[2], (t - 0.56) / 0.44) };
    rounded(mix(left, right, part.min(1.0)))
}

/// hydrogen.theme_ink: (ink, muted, idle, sub).
pub fn theme_ink(project: &Value) -> [&'static str; 4] {
    if project.get("hydrogenAppearance").and_then(Value::as_str) == Some("light") {
        ["#101c23", "#4b606a", "#304853", "#5a707a"]
    } else {
        [WHITE, "#c4ced5", WHITE, "#c4ced5"]
    }
}

fn ease(progress: f64) -> f64 {
    1.0 - (1.0 - progress.clamp(0.0, 1.0)).powf(3.0)
}

/// One lyric line wrapped for the hydrogen column (hydrogen.prepare_lyrics).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PreparedRow {
    pub index: usize,
    pub time: f64,
    pub main: Vec<String>,
    pub translation: String,
    pub height: f64,
    pub offset: f64,
}

/// `measure_main` measures with the bold 28 px theme font, `measure_translation` with the
/// regular 18 px one.
pub fn prepare_lyrics(
    lines: &[Value],
    measure_main: impl Fn(&str) -> f64,
    measure_translation: impl Fn(&str) -> f64,
) -> Vec<PreparedRow> {
    let width = lyrics::TEXT_WIDTH / 1.08;
    let mut rows = Vec::new();
    let mut offset = 0.0;
    for (index, line) in lines.iter().enumerate() {
        let text = py::text_or(line.get("text"), "（空白歌词）");
        let main = crate::text::wrap_text(&text, &measure_main, width, 2);
        let translation_text = py::text_or(line.get("translation"), "");
        let translation = crate::text::wrap_text(&translation_text, &measure_translation, width, 1).remove(0);
        let content = (main.len() as f64 * 34.0 + if translation.is_empty() { 0.0 } else { 24.0 }) * 1.08;
        let height = 88f64.max(24.0 + content.ceil());
        rows.push(PreparedRow {
            index,
            time: line.get("time").map_or(0.0, parse_time),
            main,
            translation,
            height,
            offset,
        });
        offset += height;
    }
    rows
}

/// A visible row of hydrogen.lyric_layout.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LayoutRow {
    #[serde(flatten)]
    pub row: PreparedRow,
    pub top: f64,
    pub alpha: f64,
    pub active: bool,
    pub fill: f64,
    pub blur: f64,
    pub depth: f64,
    pub scale: f64,
    pub lift: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LyricLayout {
    pub selected: i64,
    pub anchor: f64,
    pub rows: Vec<LayoutRow>,
}

pub fn lyric_layout(prepared: &[PreparedRow], seconds: f64, scrolling: bool) -> LyricLayout {
    let (mut selected, mut start, mut origin, mut target) = (-1i64, 0.0, 0.0, 0.0);
    for row in prepared {
        if row.time > seconds {
            break;
        }
        origin += (target - origin) * ease((row.time - start) / 0.3);
        target = row.offset;
        start = row.time;
        selected = row.index as i64;
    }
    let anchor = if scrolling { origin + (target - origin) * ease((seconds - start) / 0.3) } else { target };
    let mut rows = Vec::new();
    for row in prepared {
        let top = lyrics::FOCUS + row.offset - anchor;
        let center = top + row.height / 2.0;
        let alpha = ((center - lyrics::TOP) / 55.0).min((lyrics::BOTTOM - center) / 55.0).clamp(0.0, 1.0);
        if top + row.height > lyrics::TOP && top < lyrics::BOTTOM && alpha > 0.0 {
            let active = row.index as i64 == selected;
            let next_time = prepared.get(row.index + 1).map(|next| next.time);
            let mut fill = if active { ease((seconds - row.time) / 0.3) } else { 0.0 };
            if let (false, Some(next_time)) = (active, next_time) {
                if seconds >= next_time {
                    fill = ease((next_time - row.time) / 0.3) * (1.0 - ease((seconds - next_time) / 0.3));
                }
            }
            rows.push(LayoutRow {
                row: row.clone(),
                top,
                alpha,
                active,
                fill,
                blur: if active { 0.0 } else { 2.0 },
                depth: fill,
                scale: 1.0 + 0.08 * fill,
                lift: 4.0 * fill,
            });
        }
    }
    LyricLayout { selected, anchor, rows }
}
