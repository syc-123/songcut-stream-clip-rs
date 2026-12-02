//! Portrait (1080x1920) themes 沉浸歌词 / 唱机 (studio/portrait.py): geometry, lyric motion,
//! the flowing colour field. Mirrors web/js/lib/portrait-themes.js.

use serde::Serialize;
use serde_json::Value;

use crate::{parse_time, py, text::wrap_text, OptionValue};

pub const WIDTH: f64 = 1080.0;
pub const HEIGHT: f64 = 1920.0;
pub const SANS: &str = "Microsoft YaHei";
pub const COVER_RADIUS: f64 = 14.0;
pub const MAX_ROWS: usize = 3;
pub const CROSSFADE: f64 = 0.3;

/// Fixed artwork of 唱机 (the deck, record and arm move / scale as whole elements).
pub mod turntable {
    pub const DECK: (i64, i64, i64, i64, i64) = (83, 130, 914, 880, 46); // x, y, width, height, radius
    pub const PLATTER: (i64, i64, i64, i64, i64) = (540, 567, 384, 356, 212); // cx, cy, ring, vinyl, rim
    pub const LABEL: (i64, i64, i64, i64, i64, i64) = (540, 567, 200, 340, 367, 400); // cx, cy, radius, x, y, size
    pub const ARM: (f64, f64, f64, f64, f64) = (884.0, 282.0, 770.0, 800.0, 900.0);
    // pivotX, pivotY, elbowY, headX, headY
}

pub fn ease(value: f64) -> f64 {
    1.0 - (1.0 - value.clamp(0.0, 1.0)).powf(3.0)
}

/// A text size of an element (`sizes[key]`; missing sizes are 0).
pub fn size_of(sizes: &[(String, f64)], key: &str) -> f64 {
    sizes.iter().find(|(name, _)| name == key).map_or(0.0, |(_, size)| *size)
}

type Area = (f64, f64, f64, f64);

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InfoLayout {
    pub x: f64,
    pub width: f64,
    pub title_baseline: f64,
    pub artist_baseline: f64,
}

pub fn info_layout(theme: &str, (x, y, w, _): Area, sizes: &[(String, f64)]) -> InfoLayout {
    let gap = if theme == "turntable-player" { 41.0 } else { 20.0 };
    let title = y + 10.0 + size_of(sizes, "title");
    InfoLayout { x, width: w, title_baseline: title, artist_baseline: title + gap + size_of(sizes, "artist") }
}

/// Lyric area of a portrait theme (lyricFrame). 唱机 shows one line; 沉浸歌词 scrolls.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricFrame {
    pub x: f64,
    pub width: f64,
    pub size: f64,
    pub translation_size: f64,
    // 唱机
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation_baseline: Option<f64>,
    // 沉浸歌词
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_top: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_bottom: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_size: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ascent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_rows: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation_row: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation_offset: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fade: Option<f64>,
}

pub fn lyric_frame(
    theme: &str,
    (x, y, w, h): Area,
    sizes: &[(String, f64)],
    options: &[(String, OptionValue)],
) -> LyricFrame {
    let (main, translation) = (size_of(sizes, "main"), size_of(sizes, "translation"));
    let empty = LyricFrame {
        x,
        width: w,
        size: main,
        translation_size: translation,
        baseline: None,
        translation_baseline: None,
        clip_top: None,
        clip_bottom: None,
        focus: None,
        active_size: None,
        row: None,
        ascent: None,
        max_rows: None,
        translation_row: None,
        translation_offset: None,
        gap: None,
        fade: None,
    };
    if theme == "turntable-player" {
        let baseline = y + 19.0 + main;
        return LyricFrame {
            baseline: Some(baseline),
            translation_baseline: Some(baseline + main * 29.0 / 46.0 + translation),
            ..empty
        };
    }
    let option = |name: &str| options.iter().find(|(key, _)| key == name).map_or(100.0, |(_, value)| value.number());
    let zoom = option("activeScale") / 100.0;
    let spacing = option("lineSpacing") / 100.0;
    let active = main * zoom;
    LyricFrame {
        x: x + 20.0,
        width: (w - 40.0).max(0.0),
        clip_top: Some(y),
        clip_bottom: Some(y + h),
        focus: Some(y + h * 200.0 / 1080.0),
        active_size: Some(active),
        row: Some(active * 96.0 / 76.0),
        ascent: Some(active * 80.0 / 76.0),
        max_rows: Some(MAX_ROWS),
        translation_row: Some(translation * 54.0 / 38.0),
        translation_offset: Some(translation * 44.0 / 38.0),
        gap: Some(main * 64.0 / 76.0 * spacing),
        fade: Some(160f64.min(h / 4.0)),
        ..empty
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressLayout {
    pub x: f64,
    pub width: f64,
    pub y: f64,
    pub height: f64,
    pub knob: f64,
    pub time_baseline: f64,
    pub current_size: f64,
    pub end_size: f64,
}

pub fn progress_layout(theme: &str, (x, y, w, _): Area, sizes: &[(String, f64)]) -> ProgressLayout {
    let current = size_of(sizes, "current");
    if theme == "turntable-player" {
        let top = y + 30.0;
        let total = size_of(sizes, "total");
        return ProgressLayout {
            x: x + 12.0,
            width: (w - 24.0).max(0.0),
            y: top,
            height: 4.0,
            knob: 12.0,
            time_baseline: top + 4.0 + 32.0 + current.max(total),
            current_size: current,
            end_size: total,
        };
    }
    let top = y + 40.0;
    let remaining = size_of(sizes, "remaining");
    ProgressLayout {
        x,
        width: w,
        y: top,
        height: 10.0,
        knob: 0.0,
        time_baseline: top + 10.0 + 22.0 + current.max(remaining),
        current_size: current,
        end_size: remaining,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlsLayout {
    pub y: f64,
    pub prev: f64,
    pub play: f64,
    pub next: f64,
    pub scale: f64,
    pub play_radius: f64,
}

pub fn controls_layout(theme: &str, (x, y, w, h): Area) -> ControlsLayout {
    let turntable = theme == "turntable-player";
    let scale = (w / 640.0).min(h / if turntable { 184.0 } else { 130.0 });
    let play = x + w / 2.0;
    let spread = if turntable { 222.0 } else { 250.0 } * w / 640.0;
    ControlsLayout { y: y + h / 2.0, prev: play - spread, play, next: play + spread, scale, play_radius: 92.0 * scale }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FooterLayout {
    pub right: f64,
    pub baseline: f64,
    pub width: f64,
}

pub fn footer_layout((x, y, w, _): Area, size: f64) -> FooterLayout {
    FooterLayout { right: x + w, baseline: y + 10.0 + size, width: w }
}

/// Fraction of a line already sung: linear from its start to the next line (or the song end).
pub fn line_fill(times: &[f64], index: i64, seconds: f64, duration: f64) -> f64 {
    if index < 0 || index as usize >= times.len() {
        return 0.0;
    }
    let index = index as usize;
    let start = times[index];
    let end = times.get(index + 1).copied().unwrap_or(duration);
    // Python `not end > start` (also true when a time is NaN).
    if end.partial_cmp(&start) != Some(std::cmp::Ordering::Greater) {
        return if seconds >= start { 1.0 } else { 0.0 };
    }
    ((seconds - start) / (end - start)).clamp(0.0, 1.0)
}

pub fn active_line(times: &[f64], seconds: f64) -> i64 {
    let mut index = -1;
    for (i, value) in times.iter().enumerate() {
        if *value <= seconds + 0.02 {
            index = i as i64;
        } else {
            break;
        }
    }
    index
}

/// A lyric line wrapped for 沉浸歌词.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Block {
    pub index: usize,
    pub time: f64,
    pub rows: Vec<String>,
    pub translation: String,
    pub height: f64,
    pub offset: f64,
}

pub fn immersive_blocks(
    lines: &[Value],
    measure_main: impl Fn(&str) -> f64,
    measure_translation: impl Fn(&str) -> f64,
    frame: &LyricFrame,
) -> Vec<Block> {
    let row = frame.row.unwrap_or(0.0);
    let translation_row = frame.translation_row.unwrap_or(0.0);
    let gap = frame.gap.unwrap_or(0.0);
    let mut offset = 0.0;
    let mut blocks = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let text = py::text_or(line.get("text"), "（空白歌词）");
        let rows = wrap_text(&text, &measure_main, frame.width, frame.max_rows.unwrap_or(MAX_ROWS));
        let translation = match line.get("translation") {
            Some(value) if py::truthy(value) => {
                wrap_text(&py::text_or(Some(value), ""), &measure_translation, frame.width, 1).remove(0)
            }
            _ => String::new(),
        };
        let height = rows.len() as f64 * row + if translation.is_empty() { 0.0 } else { translation_row };
        blocks.push(Block { index, time: line.get("time").map_or(0.0, parse_time), rows, translation, height, offset });
        offset += height + gap;
    }
    blocks
}

pub fn dim_alpha(distance: i64) -> f64 {
    if distance < 0 {
        0.3
    } else {
        0.28f64.max(0.5 - 0.06 * (distance - 1) as f64)
    }
}

pub fn dim_blur(distance: i64) -> f64 {
    if distance < 0 {
        5.0
    } else {
        10f64.min(2.0 + 2.5 * (distance - 1) as f64)
    }
}

/// (active, alpha, blur) of a line while `selected` is the current one.
pub fn line_state(index: i64, selected: i64) -> (f64, f64, f64) {
    if index == selected {
        return (1.0, dim_alpha(1), 0.0);
    }
    let distance = if selected < 0 { index + 1 } else { index - selected };
    (0.0, dim_alpha(distance), dim_blur(distance))
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisibleBlock {
    #[serde(flatten)]
    pub block: Block,
    pub top: f64,
    pub edge: f64,
    pub active: f64,
    pub dim_alpha: f64,
    pub blur: f64,
    pub current: bool,
    pub fill: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ImmersiveLayout {
    pub selected: i64,
    pub anchor: f64,
    pub blocks: Vec<VisibleBlock>,
}

/// Mirror of immersiveLayout (portrait-themes.js): scroll, cross-fade, word fill.
pub fn immersive_layout(blocks: &[Block], seconds: f64, duration: f64, frame: &LyricFrame) -> ImmersiveLayout {
    let (mut selected, mut previous, mut start, mut origin, mut target) = (-1i64, -1i64, 0.0, 0.0, 0.0);
    for block in blocks {
        if block.time > seconds + 0.02 {
            break;
        }
        origin += (target - origin) * ease((block.time - start) / 0.3);
        target = block.offset;
        start = block.time;
        previous = selected;
        selected = block.index as i64;
    }
    let anchor = origin + (target - origin) * ease((seconds - start) / 0.3);
    let mixing = if selected < 0 { 1.0 } else { ease((seconds - start) / CROSSFADE) };
    let times: Vec<f64> = blocks.iter().map(|block| block.time).collect();
    let (clip_top, clip_bottom) = (frame.clip_top.unwrap_or(0.0), frame.clip_bottom.unwrap_or(HEIGHT));
    let (focus, fade) = (frame.focus.unwrap_or(0.0), frame.fade.unwrap_or(1.0));
    let mut visible = Vec::new();
    for block in blocks {
        let top = focus + block.offset - anchor;
        if top + block.height <= clip_top || top >= clip_bottom {
            continue;
        }
        let center = top + block.height / 2.0;
        let edge = ((center - clip_top) / fade).min((clip_bottom - center) / fade).clamp(0.0, 1.0);
        let index = block.index as i64;
        let before = line_state(index, previous);
        let after = line_state(index, selected);
        let lerp = |a: f64, b: f64| a + (b - a) * mixing;
        let fill = if index <= selected {
            if index == selected {
                line_fill(&times, index, seconds, duration)
            } else {
                1.0
            }
        } else {
            0.0
        };
        visible.push(VisibleBlock {
            block: block.clone(),
            top,
            edge,
            active: lerp(before.0, after.0),
            dim_alpha: lerp(before.1, after.1),
            blur: lerp(before.2, after.2),
            current: index == selected,
            fill,
        });
    }
    ImmersiveLayout { selected, anchor, blocks: visible }
}

/// Opacity column of the dim lyric layer: feathered at the top / bottom of the lyric area
/// (one value per canvas row; portrait.lyrics_mask spreads it across the width).
pub fn lyrics_mask_column(frame: &LyricFrame) -> Vec<u8> {
    let (clip_top, clip_bottom) = (frame.clip_top.unwrap_or(0.0), frame.clip_bottom.unwrap_or(HEIGHT));
    let fade = frame.fade.unwrap_or(1.0);
    (0..HEIGHT as usize)
        .map(|y| {
            let centre = y as f64 + 0.5;
            if clip_top <= centre && centre < clip_bottom {
                let value = 1f64.min((centre - clip_top) / fade).min((clip_bottom - centre) / fade);
                py::round(255.0 * value.max(0.0)) as u8
            } else {
                0
            }
        })
        .collect()
}

/// One moving blob of the 沉浸歌词 colour field. Values are kept as Python wrote them, because
/// the FFmpeg expression prints them verbatim.
struct Blob {
    color: usize,
    cx: &'static str,
    ax: &'static str,
    fx: &'static str,
    px: &'static str,
    cy: &'static str,
    ay: &'static str,
    fy: &'static str,
    py: &'static str,
    r: &'static str,
    k: &'static str,
}

#[rustfmt::skip]
const FLUID_BLOBS: [Blob; 4] = [
    Blob { color: 0, cx: "0.2", ax: "0.18", fx: "0.21", px: "0", cy: "0.15", ay: "0.1", fy: "0.17", py: "0", r: "0.38", k: "2.2" },
    Blob { color: 1, cx: "0.8", ax: "0.16", fx: "0.13", px: "1", cy: "0.5", ay: "0.14", fy: "0.11", py: "0.5", r: "0.42", k: "2" },
    Blob { color: 2, cx: "0.3", ax: "0.2", fx: "0.09", px: "2", cy: "0.88", ay: "0.08", fy: "0.19", py: "1", r: "0.4", k: "2.2" },
    Blob { color: 1, cx: "0.25", ax: "0.12", fx: "0.16", px: "3", cy: "0.55", ay: "0.16", fy: "0.07", py: "2", r: "0.3", k: "1.2" },
];
pub const FLUID_SHADE: f64 = 0.82;
pub const FLUID_SIZE: (u32, u32) = (45, 80);
pub const FLUID_FPS: u32 = 15;

fn number(text: &str) -> f64 {
    text.parse().unwrap_or(0.0)
}

/// The colour field at (u, v) in 0-1 and time t (fluidColor).
pub fn fluid_color(colors: &[[u8; 3]; 3], u: f64, v: f64, t: f64) -> [f64; 3] {
    let colors = colors.map(|color| color.map(f64::from));
    let mut total = [0, 1, 2].map(|i| (colors[0][i] + colors[2][i]) / 2.0 * 0.7);
    let mut weights = 1.0;
    for blob in &FLUID_BLOBS {
        let x = number(blob.cx) + number(blob.ax) * (number(blob.fx) * t + number(blob.px)).sin();
        let y = number(blob.cy) + number(blob.ay) * (number(blob.fy) * t + number(blob.py)).cos();
        let (dx, dy) = ((u - x) * WIDTH / HEIGHT, v - y);
        let weight = number(blob.k) * (-(dx * dx + dy * dy) / number(blob.r).powi(2)).exp();
        weights += weight;
        for (i, value) in total.iter_mut().enumerate() {
            *value += weight * colors[blob.color][i];
        }
    }
    total.map(|value| value / weights * FLUID_SHADE)
}

/// FFmpeg geq filter computing fluid_color on a 16-bit frame of FLUID_SIZE (X, Y, W, H, T).
pub fn fluid_geq(colors: &[[u8; 3]; 3], flowing: bool) -> String {
    let t = if flowing { "T" } else { "0" };
    let mut weights = Vec::new();
    for (i, blob) in FLUID_BLOBS.iter().enumerate() {
        let i = i + 1;
        let x = format!("({}+{}*sin({}*{t}+{}))", blob.cx, blob.ax, blob.fx, blob.px);
        let y = format!("({}+{}*cos({}*{t}+{}))", blob.cy, blob.ay, blob.fy, blob.py);
        let dx = format!("(((X+0.5)/W-{x})*{:.6})", WIDTH / HEIGHT);
        let dy = format!("((Y+0.5)/H-{y})");
        weights.push(format!("st({i},{}*exp(-({dx}*{dx}+{dy}*{dy})/{:.6}))", blob.k, number(blob.r).powi(2)));
    }
    let prefix = weights.join(";") + ";";
    let total = format!("(1+{})", (1..=FLUID_BLOBS.len()).map(|i| format!("ld({i})")).collect::<Vec<_>>().join("+"));
    let scale = 65535.0 / 255.0 * FLUID_SHADE;
    let planes: Vec<String> = [(0, "r"), (1, "g"), (2, "b")]
        .iter()
        .map(|&(channel, name)| {
            let base = (f64::from(colors[0][channel]) + f64::from(colors[2][channel])) / 2.0 * 0.7;
            let mix = FLUID_BLOBS
                .iter()
                .enumerate()
                .map(|(i, blob)| format!("ld({})*{}", i + 1, colors[blob.color][channel]))
                .collect::<Vec<_>>()
                .join("+");
            format!("{name}='{prefix}({base:.4}+{mix})/{total}*{scale:.6}'")
        })
        .collect();
    format!("geq={}", planes.join(":"))
}

/// 沉浸歌词 background blur in px at full size (0-200, default 80).
pub fn backdrop_blur(project: &Value) -> i64 {
    let value = match project.get("immersiveBackdropBlur") {
        None => Some(80.0),
        Some(value) => py::float(value),
    };
    match value {
        Some(value) if value.is_finite() => py::round(value).clamp(0.0, 200.0) as i64,
        _ => 80,
    }
}

/// Colour of non-current lyrics: the background's middle colour, lifted towards white.
pub fn dim_tint(colors: &[[u8; 3]; 3]) -> [u8; 3] {
    colors[1].map(|value| {
        let value = f64::from(value);
        py::round(value + (255.0 - value) * 0.62) as u8
    })
}

pub fn row_fills(widths: &[f64], fill: f64) -> Vec<f64> {
    let mut remaining = widths.iter().sum::<f64>() * fill;
    widths
        .iter()
        .map(|width| {
            let value = remaining.min(*width).max(0.0);
            remaining -= width;
            value
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sizes(values: &[(&str, f64)]) -> Vec<(String, f64)> {
        values.iter().map(|(key, size)| (key.to_string(), *size)).collect()
    }

    #[test]
    fn fill_and_rows_match_the_preview_rules() {
        assert_eq!(line_fill(&[1.0, 3.0, 4.0], 0, 2.0, 6.0), 0.5);
        assert_eq!(line_fill(&[1.0, 3.0, 4.0], 2, 5.0, 6.0), 0.5);
        assert_eq!(active_line(&[1.0, 2.0], 1.99), 1);
        assert_eq!(row_fills(&[100.0, 50.0], 0.5), [75.0, 0.0]);
    }

    #[test]
    fn immersive_layout_focuses_the_current_line() {
        let frame = lyric_frame(
            "immersive-lyrics",
            (66.0, 360.0, 948.0, 1080.0),
            &sizes(&[("main", 76.0), ("translation", 38.0)]),
            &[],
        );
        assert_eq!(
            (frame.x, frame.width, frame.focus, frame.row, frame.gap, frame.fade),
            (86.0, 908.0, Some(560.0), Some(96.0), Some(64.0), Some(160.0))
        );
        let lines: Vec<Value> = [0, 2, 4, 6].iter().map(|t| json!({"time": t, "text": format!("第{t}句")})).collect();
        let blocks = immersive_blocks(&lines, |_| 100.0, |_| 50.0, &frame);
        let layout = immersive_layout(&blocks, 2.5, 10.0, &frame);
        let current = layout.blocks.iter().find(|block| block.current).unwrap();
        assert_eq!(current.block.index, 1);
        assert_eq!(current.top.round(), 560.0);
        assert_eq!(current.fill, 0.25);
        assert_eq!(current.active, 1.0);
        assert!(layout.blocks.iter().filter(|b| !b.current).all(|b| b.blur > 0.0 && b.active == 0.0));
        let middle = immersive_layout(&blocks, 2.1, 10.0, &frame);
        let old = middle.blocks.iter().find(|b| b.block.index == 0).unwrap();
        assert!(0.0 < old.active && old.active < 1.0, "the previous line is cross-fading");
    }

    #[test]
    fn geometry_matches_the_preview_defaults() {
        let g = progress_layout(
            "turntable-player",
            (71.0, 1580.0, 938.0, 120.0),
            &sizes(&[("current", 34.0), ("total", 34.0)]),
        );
        assert_eq!((g.x, g.width, g.y, g.time_baseline), (83.0, 914.0, 1610.0, 1680.0));
        let c = controls_layout("immersive-lyrics", (220.0, 1680.0, 640.0, 130.0));
        assert_eq!((c.prev, c.play, c.next, c.y, c.scale), (290.0, 540.0, 790.0, 1745.0, 1.0));
        let i =
            info_layout("turntable-player", (83.0, 1093.0, 914.0, 190.0), &sizes(&[("title", 72.0), ("artist", 46.0)]));
        assert_eq!((i.title_baseline, i.artist_baseline), (1175.0, 1262.0));
        let f = footer_layout((594.0, 1840.0, 400.0, 60.0), 24.0);
        assert_eq!((f.right, f.baseline), (994.0, 1874.0));
    }

    #[test]
    fn mask_feathers_the_lyric_area() {
        let frame = lyric_frame(
            "immersive-lyrics",
            (66.0, 360.0, 948.0, 1080.0),
            &sizes(&[("main", 76.0), ("translation", 38.0)]),
            &[],
        );
        let mask = lyrics_mask_column(&frame);
        assert_eq!(mask.len(), 1920);
        assert_eq!(mask[300], 0);
        assert_eq!(mask[900], 255);
        assert!(100 < mask[440] && mask[440] < 155);
    }
}
