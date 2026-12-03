//! Timed ASS overlays (studio/ass.py): lyrics and progress animated by libass inside FFmpeg.
//!
//! The text is meant to be byte-identical to the Python studio's, so numbers keep Python's
//! int / float distinction ([`Num`]) and are printed the way Python prints them.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde_json::Value;
use songcut_core::py::{self, max, min, Num};
use songcut_core::themes::{center_record, hydrogen, portrait};
use songcut_core::{
    canvas_size, format_time, is_portrait, palette, parse_time, scroll_center_index, theme_of, Layout, Rgba,
};

use crate::fonts;
use crate::layers::display_colors;
use crate::text::{fit_text, Font};

const ASS_HEADER: &str = "[Script Info]
ScriptType: v4.00+
PlayResX: {width}
PlayResY: {height}
WrapStyle: 2
ScaledBorderAndShadow: yes

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Microsoft YaHei,30,&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,7,0,0,0,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
";

fn int(value: i64) -> Num {
    Num::Int(value)
}

fn float(value: f64) -> Num {
    Num::Float(value)
}

/// Keep user text literal inside an ASS Dialogue event.
pub fn escape_ass(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('{', "\\{")
        .replace('}', "\\}")
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\\N")
}

fn clock(centiseconds: i64) -> String {
    let centiseconds = centiseconds.max(0);
    let (hours, remainder) = (centiseconds / 360_000, centiseconds % 360_000);
    let (minutes, remainder) = (remainder / 6000, remainder % 6000);
    let (seconds, fraction) = (remainder / 100, remainder % 100);
    format!("{hours}:{minutes:02}:{seconds:02}.{fraction:02}")
}

/// An ASS colour from "#rrggbb" or an RGB triple.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub [u8; 3]);

impl Color {
    fn hex(text: &str) -> Color {
        Color(Rgba::parse(text).unwrap_or(Rgba::rgb(0, 0, 0)).rgb_array())
    }

    fn ass(self) -> String {
        let [red, green, blue] = self.0;
        format!("&H{blue:02X}{green:02X}{red:02X}&")
    }
}

/// `round((1 - min(1, max(0, alpha))) * 255)` as two hex digits.
fn inverse_alpha(alpha: f64) -> String {
    // Python min / max: a NaN alpha counts as 0.
    let clamped = min(int(1), max(int(0), float(alpha))).f();
    format!("{:02X}", ((1.0 - clamped) * 255.0).round_ties_even() as i64)
}

fn clip_text(clip: &[Num]) -> String {
    clip.iter().map(Num::to_string).collect::<Vec<_>>().join(",")
}

struct Events {
    lines: Vec<String>,
}

impl Events {
    fn event(&mut self, start: i64, end: i64, text: &str, layer: i64) {
        if end <= start {
            return;
        }
        self.lines.push(format!("Dialogue: {layer},{},{},Default,,0,0,0,,{text}", clock(start), clock(end)));
    }
}

/// _label options.
#[derive(Clone)]
struct LabelStyle<'a> {
    bold: bool,
    font_name: &'a str,
    alignment: i64,
    layer: i64,
    blur: f64,
    clip: Option<Vec<Num>>,
    scale: f64,
}

impl Default for LabelStyle<'_> {
    fn default() -> Self {
        LabelStyle {
            bold: false,
            font_name: "Microsoft YaHei",
            alignment: 7,
            layer: 2,
            blur: 0.0,
            clip: None,
            scale: 1.0,
        }
    }
}

#[allow(clippy::too_many_arguments)] // mirrors ass._label
fn label(
    events: &mut Events,
    start: i64,
    end: i64,
    value: &str,
    x: Num,
    y: Num,
    size: Num,
    color: Color,
    alpha: f64,
    style: &LabelStyle,
) {
    if value.is_empty() || alpha <= 0.0 {
        return;
    }
    let mut tags = format!(
        "\\an{}\\pos({x},{y})\\fn{}\\fs{size}\\b{}\\c{}\\alpha&H{}&",
        style.alignment,
        style.font_name,
        u8::from(style.bold),
        color.ass(),
        inverse_alpha(alpha)
    );
    if style.blur > 0.0 {
        let _ = write!(tags, "\\blur{:.2}", style.blur);
    }
    if let Some(clip) = style.clip.as_ref().filter(|clip| !clip.is_empty()) {
        let _ = write!(tags, "\\clip({})", clip_text(clip));
    }
    if style.scale != 1.0 {
        let _ = write!(tags, "\\fscx{:.2}\\fscy{:.2}", style.scale * 100.0, style.scale * 100.0);
    }
    events.event(start, end, &format!("{{{tags}}}{}", escape_ass(value)), style.layer);
}

#[allow(clippy::too_many_arguments)] // mirrors ass._rect
fn rect(
    events: &mut Events,
    start: i64,
    end: i64,
    x: Num,
    y: Num,
    width: Num,
    height: Num,
    color: Color,
    alpha: f64,
    layer: i64,
    clip: Option<&[Num]>,
    blur: f64,
) {
    if width.f() <= 0.0 || height.f() <= 0.0 || alpha <= 0.0 {
        return;
    }
    let mut tags = format!("\\an7\\pos({x},{y})\\c{}\\alpha&H{}&\\p1", color.ass(), inverse_alpha(alpha));
    if let Some(clip) = clip.filter(|clip| !clip.is_empty()) {
        let _ = write!(tags, "\\clip({})", clip_text(clip));
    }
    if blur > 0.0 {
        let _ = write!(tags, "\\blur{blur:.2}");
    }
    let shape = format!("m 0 0 l {width} 0 {width} {height} 0 {height}");
    events.event(start, end, &format!("{{{tags}}}{shape}{{\\p0}}"), layer);
}

/// (ascent, ascent + descent) of a theme font in em (Pillow metrics at 1000 px).
fn font_em(key: &str) -> (f64, f64) {
    let font = Font::theme(key, 1000.0).unwrap_or_else(|| Font::pillow_default(1000.0));
    let (ascent, descent) = font.metrics();
    (ascent as f64 / 1000.0, (ascent + descent) as f64 / 1000.0)
}

/// Like font_em for a chosen family (the theme font when it is not installed).
fn family_em(family: &str, bold: bool, fallback: &str) -> (f64, f64) {
    let font = Font::family(family, 1000.0, bold, fallback).unwrap_or_else(|| Font::pillow_default(1000.0));
    let (ascent, descent) = font.metrics();
    (ascent as f64 / 1000.0, (ascent + descent) as f64 / 1000.0)
}

fn installed(family: &str) -> bool {
    fonts::registry().font_face(family, false).is_some()
}

fn theme_font(name: &str, size: f64) -> Font {
    Font::theme(name, size).unwrap_or_else(|| Font::pillow_default(size))
}

fn family_font(family: &str, size: f64, bold: bool) -> Font {
    Font::family(family, size, bold, "sans").unwrap_or_else(|| Font::pillow_default(size))
}

/// ASS font size for a canvas font of `px` pixels (libass sizes by the line height).
pub fn ass_size(px: f64, key: &str) -> Num {
    float(py::round_float(px * font_em(key).1, 2))
}

/// _text options.
#[derive(Clone)]
struct TextStyle<'a> {
    bold: bool,
    key: &'a str,
    font_name: &'a str,
    family: Option<&'a str>,
    right: bool,
    layer: i64,
    blur: f64,
    clip: Option<Vec<Num>>,
}

impl Default for TextStyle<'_> {
    fn default() -> Self {
        TextStyle {
            bold: false,
            key: "sans",
            font_name: "Microsoft YaHei",
            family: None,
            right: false,
            layer: 2,
            blur: 0.0,
            clip: None,
        }
    }
}

/// Place text like canvas fillText: (x, baseline) with a px font, left or right aligned.
#[allow(clippy::too_many_arguments)] // mirrors ass._text
fn text(
    events: &mut Events,
    start: i64,
    end: i64,
    value: &str,
    x: Num,
    baseline: Num,
    px: Num,
    color: Color,
    alpha: f64,
    style: &TextStyle,
) {
    let family = style.family.filter(|family| !family.is_empty());
    let (ascent, height) = match family {
        Some(family) => family_em(family, style.bold, style.key),
        None => font_em(style.key),
    };
    let top = float(py::round_float(baseline.f() - px.f() * ascent, 2));
    let mut name = match family {
        Some(family) if installed(family) => family,
        _ => style.font_name,
    };
    if family.is_some_and(|family| !installed(family)) && style.key == "time" {
        name = "Consolas";
    }
    let label_style = LabelStyle {
        bold: style.bold,
        font_name: name,
        alignment: if style.right { 9 } else { 7 },
        layer: style.layer,
        blur: style.blur,
        clip: style.clip.clone(),
        scale: 1.0,
    };
    label(events, start, end, value, x, top, float(py::round_float(px.f() * height, 2)), color, alpha, &label_style);
}

/// Lyric colours as (colour, alpha): active, idle, active_translation, idle_translation.
type LyricColors = [(Color, f64); 4];

fn flow_lyrics() -> LyricColors {
    [
        (Color::hex("#fffaf7"), 1.0),
        (Color::hex("#fff8f5"), 0.72),
        (Color::hex("#fff8f5"), 0.82),
        (Color::hex("#fff8f5"), 0.5),
    ]
}

fn vinyl_lyrics() -> LyricColors {
    [
        (Color::hex("#fffaf4"), 1.0),
        (Color::hex("#d1dded"), 1.0),
        (Color::hex("#f0e3cf"), 1.0),
        (Color::hex("#b9cbe1"), 1.0),
    ]
}

/// Lyric colours over a dynamic background: 0 = light text, 1 = dark text.
pub fn contrast_colors(amount: f64) -> LyricColors {
    let table: [([f64; 3], [f64; 3], f64); 4] = [
        ([255.0, 250.0, 247.0], [21.0, 28.0, 36.0], 1.0),
        ([255.0, 248.0, 245.0], [32.0, 42.0, 53.0], 0.72),
        ([255.0, 248.0, 245.0], [37.0, 49.0, 62.0], 0.82),
        ([255.0, 248.0, 245.0], [52.0, 65.0, 77.0], 0.5),
    ];
    table.map(|(light, dark, alpha)| {
        let mix = |i: usize| (light[i] + (dark[i] - light[i]) * amount).round_ties_even() as u8;
        (Color([mix(0), mix(1), mix(2)]), alpha)
    })
}

/// The colours write_ass uses for a theme (PALETTES with the hydrogen / centre overrides).
struct ThemeColors {
    progress: Color,
    muted: Color,
    empty: Color,
}

fn knob_shape(d: f64) -> String {
    let r = d / 2.0;
    let g = py::format_g;
    format!(
        "m {} 0 b {} 0 {} {} {} {} b {} {} {} {} {} {} b {} {} 0 {} 0 {} b 0 {} {} 0 {} 0",
        g(r),
        g(r * 1.5),
        g(d),
        g(r * 0.5),
        g(d),
        g(r),
        g(d),
        g(r * 1.5),
        g(r * 1.5),
        g(d),
        g(r),
        g(d),
        g(r * 0.5),
        g(d),
        g(r * 1.5),
        g(r),
        g(r * 0.5),
        g(r * 0.5),
        g(r)
    )
}

fn box_clip((x, y, w, h): (Num, Num, Num, Num)) -> Vec<Num> {
    vec![x.round0(), y.round0(), (x + w).round0(), (y + h).round0()]
}

fn ceil_seconds(duration: f64) -> i64 {
    duration.ceil() as i64
}

fn add_progress(
    events: &mut Events,
    duration_cs: i64,
    duration: f64,
    theme: &str,
    colors: &ThemeColors,
    project: &Value,
    layout: &Layout,
) {
    let total_ms = (duration * 1000.0).round_ties_even() as i64;
    if theme == "center-record" {
        for (y, height, blur, alpha) in [(1073, 12, 14, 0.55), (1077, 3, 2, 0.9)] {
            let tags = format!(
                "\\an7\\pos(0,{y})\\c{}\\alpha&H{:02X}&\\blur{blur}\\fscx0\\t(0,{total_ms},\\fscx100)\\p1",
                colors.progress.ass(),
                ((1.0f64 - alpha) * 255.0).round_ties_even() as i64
            );
            events.event(0, duration_cs, &format!("{{{tags}}}m 0 0 l 1920 0 1920 {height} 0 {height}{{\\p0}}"), 3);
        }
        return;
    }
    if theme == "flow-player" {
        add_flow_progress(events, duration_cs, duration, project, colors, layout);
        return;
    }
    let (x, y, width, height) = if theme == "vinyl-player" { (110, 946, 1700, 3) } else { (79, 725, 418, 15) };
    let tags =
        format!("\\an7\\pos({x},{y})\\c{}\\alpha&H00&\\fscx0\\t(0,{total_ms},\\fscx100)\\p1", colors.progress.ass());
    events.event(0, duration_cs, &format!("{{{tags}}}m 0 0 l {width} 0 {width} {height} 0 {height}{{\\p0}}"), 3);
    if theme == "vinyl-player" {
        let (x0, x1, y, d) = (103, 1803, 940, 14.0);
        let tags = format!("\\an7\\move({x0},{y},{x1},{y},0,{total_ms})\\c{}\\alpha&H00&\\p1", colors.progress.ass());
        events.event(0, duration_cs, &format!("{{{tags}}}{}{{\\p0}}", knob_shape(d)), 4);
    }
    for second in 0..ceil_seconds(duration) {
        let start = second * 100;
        let end = duration_cs.min((second + 1) * 100);
        if theme == "vinyl-player" {
            let style = TextStyle { key: "time", font_name: "Consolas", bold: true, layer: 3, ..TextStyle::default() };
            let color = Color::hex("#eef6ff");
            text(events, start, end, &format_time(second as f64), int(110), int(922), int(20), color, 0.83, &style);
            let right = TextStyle { right: true, ..style };
            text(events, start, end, &format_time(duration), int(1810), int(922), int(20), color, 0.83, &right);
        } else {
            let style = LabelStyle { font_name: "Consolas", layer: 3, bold: true, ..LabelStyle::default() };
            label(
                events,
                start,
                end,
                &format_time(second as f64),
                int(78),
                int(693),
                int(21),
                colors.progress,
                1.0,
                &style,
            );
            let right = LabelStyle { alignment: 9, ..style };
            label(
                events,
                start,
                end,
                &format_time(duration),
                int(498),
                int(693),
                int(21),
                colors.progress,
                1.0,
                &right,
            );
        }
    }
}

fn add_flow_progress(
    events: &mut Events,
    duration_cs: i64,
    duration: f64,
    _project: &Value,
    colors: &ThemeColors,
    layout: &Layout,
) {
    let area = layout.group_box_num("progress");
    let (x, y, w, h) = area;
    let current = layout.group_size_num("progress", "current");
    let remaining_px = layout.group_size_num("progress", "remaining");
    let family = layout.group_font("progress");
    // layers.flow_progress_geometry with Python number types.
    let time_baseline = y + 6 + max(current, remaining_px);
    let left = x + 10;
    let bar_width = max(int(0), w - 22);
    let bar = time_baseline + 10;
    let right = x + w - 12;
    let _ = h;
    let clip = box_clip(area);
    let total_ms = (duration * 1000.0).round_ties_even() as i64;
    let clip_tag = format!("\\clip({})", clip_text(&clip));
    let tags = format!(
        "\\an7\\pos({},{})\\c&HFFFFFF&\\alpha&H{:02X}&\\fscx0\\t(0,{total_ms},\\fscx100){clip_tag}\\p1",
        left.g(),
        bar.g(),
        (0.04f64 * 255.0).round_ties_even() as i64
    );
    let width = bar_width.g();
    events.event(0, duration_cs, &format!("{{{tags}}}m 0 0 l {width} 0 {width} 3 0 3{{\\p0}}"), 3);
    let style = TextStyle {
        key: "time",
        family: Some(&family),
        bold: true,
        layer: 3,
        clip: Some(clip.clone()),
        ..TextStyle::default()
    };
    for second in 0..ceil_seconds(duration) {
        text(
            events,
            second * 100,
            duration_cs.min((second + 1) * 100),
            &format_time(second as f64),
            left,
            time_baseline,
            current,
            colors.muted,
            1.0,
            &style,
        );
    }
    // Remaining time counts down like the preview: floor(duration - t) seconds.
    let right_style = TextStyle { right: true, ..style };
    for remaining in 0..=(duration.floor() as i64) {
        let start = ((duration - remaining as f64 - 1.0) * 100.0).round_ties_even().max(0.0) as i64;
        let end = duration_cs.min(((duration - remaining as f64) * 100.0).round_ties_even() as i64);
        text(
            events,
            start,
            end,
            &format!("−{}", format_time(remaining as f64)),
            right,
            time_baseline,
            remaining_px,
            colors.muted,
            1.0,
            &right_style,
        );
    }
}

/// Area, font and sizes of the 流光 lyric element.
struct FlowFrame {
    x: Num,
    center: Num,
    width: Num,
    main: Num,
    zoom: f64,
    translation: Num,
    spacing: f64,
    gap: f64,
    family: String,
    clip: Vec<Num>,
}

fn flow_lyrics_frame(layout: &Layout) -> FlowFrame {
    let (x, y, w, h) = layout.group_box_num("lyrics");
    let zoom = layout.group_option_num("lyrics", "activeScale").unwrap_or(int(100)).f() / 100.0;
    let line_spacing = layout.group_option_num("lyrics", "lineSpacing").unwrap_or(int(100)).f() / 100.0;
    let main = layout.group_size_num("lyrics", "main");
    let translation = layout.group_size_num("lyrics", "translation");
    FlowFrame {
        x: x + 75,
        center: y + h / 2 - 20,
        width: max(int(0), w - 235),
        main,
        zoom,
        translation,
        spacing: 148.0 * main.f() * zoom / 39.0 * line_spacing,
        gap: 17.0 * main.f() * zoom / 39.0 + translation.f() * zoom,
        family: layout.group_font("lyrics"),
        clip: box_clip((x, y, w, h)),
    }
}

/// `bisect.bisect_right(times, value)`.
fn bisect_right(times: &[f64], value: f64) -> usize {
    times.partition_point(|time| *time <= value)
}

fn line_text(line: &Value) -> String {
    py::text_or(line.get("text"), "（空白歌词）").into_owned()
}

fn translation_of(line: &Value) -> Option<String> {
    line.get("translation").filter(|value| py::truthy(value)).map(|value| py::text_or(Some(value), "").into_owned())
}

#[allow(clippy::too_many_arguments)]
fn add_player_lyrics(
    events: &mut Events,
    start: i64,
    end: i64,
    lyrics: &[Value],
    times: &[f64],
    seconds: f64,
    colors: &LyricColors,
    scrolling: bool,
    frame: &FlowFrame,
) {
    let selected = (bisect_right(times, seconds + 0.02) as i64 - 1).max(0);
    let center = if scrolling { scroll_center_index(lyrics, seconds) } else { selected as f64 };
    let active_progress =
        if scrolling && selected > 0 { (center - selected as f64 + 1.0).clamp(0.0, 1.0) } else { 1.0 };
    let family = frame.family.as_str();
    let first = (center.floor() as i64 - 3).max(0);
    let last = (lyrics.len() as i64).min(center.floor() as i64 + 4);
    for index in first..last {
        let line = &lyrics[index as usize];
        let y = frame.center + float((index as f64 - center) * frame.spacing);
        let active = index == selected;
        let distance = (index as f64 - center).abs();
        let opacity = if active { active_progress } else { 0.13f64.max(1.0 - distance * 0.25) };
        let blur = if active { 0.0 } else { 5f64.min(distance * 1.35) };
        let px = frame.main * if active { float(frame.zoom) } else { int(1) };
        let (color, alpha) = colors[if active { 0 } else { 1 }];
        let font = family_font(family, px.f().round_ties_even().max(1.0), true);
        let content = fit_text(&line_text(line), &font, frame.width.f());
        let style = TextStyle {
            bold: true,
            blur,
            family: Some(family),
            clip: Some(frame.clip.clone()),
            ..TextStyle::default()
        };
        text(events, start, end, &content, frame.x, y, px, color, alpha * opacity, &style);
        if let Some(translation) = translation_of(line) {
            let px = frame.translation * if active { float(frame.zoom) } else { int(1) };
            let (color, alpha) = colors[if active { 2 } else { 3 }];
            let font = family_font(family, px.f().round_ties_even().max(1.0), false);
            let translation = fit_text(&translation, &font, frame.width.f());
            let style =
                TextStyle { blur, family: Some(family), clip: Some(frame.clip.clone()), ..TextStyle::default() };
            text(
                events,
                start,
                end,
                &translation,
                frame.x + 2,
                y + float(frame.gap),
                px,
                color,
                alpha * opacity,
                &style,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_vinyl_lyrics(
    events: &mut Events,
    start: i64,
    end: i64,
    lyrics: &[Value],
    times: &[f64],
    seconds: f64,
    colors: &LyricColors,
    scrolling: bool,
) {
    let selected = (bisect_right(times, seconds + 0.02) as i64 - 1).max(0);
    let center = if scrolling { scroll_center_index(lyrics, seconds) } else { selected as f64 };
    let first = center.floor() as i64;
    let fraction = center - first as f64;
    for offset in -3..4 {
        let index = first + offset;
        if index < 0 || index >= lyrics.len() as i64 {
            continue;
        }
        let y = 555.0 + (offset as f64 - fraction) * 88.0;
        if !(300.0..=817.0).contains(&y) {
            continue;
        }
        let active = index == selected;
        let edge = ((y - 300.0) / 85.0).min((817.0 - y) / 85.0).clamp(0.0, 1.0);
        let entering =
            if active && scrolling && selected > 0 { (center - selected as f64 + 1.0).clamp(0.0, 1.0) } else { 1.0 };
        let opacity = edge * if active { entering } else { 0.16f64.max(0.52 - (index as f64 - center).abs() * 0.1) };
        let px = if active { 36 } else { 29 };
        let line = &lyrics[index as usize];
        let (color, alpha) = colors[if active { 0 } else { 1 }];
        let key = if active { "sans_bold" } else { "sans" };
        let content = fit_text(&line_text(line), &theme_font(key, px as f64), 650.0);
        let style = TextStyle { bold: active, key, ..TextStyle::default() };
        text(events, start, end, &content, int(1058), float(y), int(px), color, alpha * opacity, &style);
        if let Some(translation) = translation_of(line) {
            let (color, alpha) = colors[if active { 2 } else { 3 }];
            let translation = fit_text(&translation, &theme_font("sans", 20.0), 650.0);
            text(
                events,
                start,
                end,
                &translation,
                int(1060),
                float(y + 30.0),
                int(20),
                color,
                alpha * opacity,
                &TextStyle::default(),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_hydrogen_lyrics(
    events: &mut Events,
    start: i64,
    end: i64,
    prepared: &[hydrogen::PreparedRow],
    seconds: f64,
    scrolling: bool,
    ink: [&str; 4],
) {
    let clip: Vec<Num> = vec![int(574), int(116), int(1868), int(1000)];
    let idle = Color::hex(ink[2]);
    let sub = Color::hex(ink[3]);
    for row in hydrogen::lyric_layout(prepared, seconds, scrolling).rows {
        let top = (row.top - row.lift).round_ties_even() as i64;
        let fill_width = (1294.0 * row.fill).round_ties_even() as i64;
        let height = row.row.height as i64; // an int in Python (max(88, 24 + ceil(...)))
        if fill_width > 0 {
            let depth = row.depth;
            let r = |v: f64| v.round_ties_even() as i64;
            rect(
                events,
                start,
                end,
                int(574),
                int(top + r(10.0 * depth)),
                int(fill_width),
                int(height - 10),
                Color::hex("#000000"),
                row.alpha * 0.45 * depth,
                0,
                Some(&clip),
                8.0 * depth,
            );
            rect(
                events,
                start,
                end,
                int(574),
                int(top + height - 10),
                int(fill_width),
                int(r(3.0 * depth)),
                Color::hex("#9eabb8"),
                row.alpha * depth,
                1,
                Some(&clip),
                0.0,
            );
            rect(
                events,
                start,
                end,
                int(574),
                int(top),
                int(fill_width),
                int(height - 10),
                Color::hex(hydrogen::WHITE),
                row.alpha,
                1,
                Some(&clip),
                0.0,
            );
            rect(
                events,
                start,
                end,
                int(574),
                int(top),
                int(fill_width),
                int(1),
                Color::hex("#ffffff"),
                row.alpha * depth,
                1,
                Some(&clip),
                0.0,
            );
            rect(
                events,
                start,
                end,
                int(574),
                int(top + height - 11),
                int(fill_width),
                int(1),
                Color::hex("#7e92a4"),
                row.alpha * 0.35 * depth,
                1,
                Some(&clip),
                0.0,
            );
        }
        let mut row_text = |dark: bool, text_clip: Vec<Num>, layer: i64| {
            for (index, line) in row.row.main.iter().enumerate() {
                let y = float(py::round_float(top as f64 + 10.0 + (index as f64 * 34.0 - 8.0) * row.scale, 2));
                let color = if dark { Color::hex("#111820") } else { idle };
                let style = LabelStyle {
                    bold: true,
                    clip: Some(text_clip.clone()),
                    layer,
                    blur: row.blur,
                    scale: row.scale,
                    ..LabelStyle::default()
                };
                label(events, start, end, line, int(602), y, ass_size(28.0, "sans_bold"), color, row.alpha, &style);
            }
            if !row.row.translation.is_empty() {
                let y =
                    float(py::round_float(top as f64 + 10.0 + (row.row.main.len() as f64 * 34.0 - 4.0) * row.scale, 2));
                let color = if dark { Color::hex("#17202a") } else { sub };
                let style = LabelStyle {
                    clip: Some(text_clip.clone()),
                    layer,
                    blur: row.blur,
                    scale: row.scale,
                    ..LabelStyle::default()
                };
                label(
                    events,
                    start,
                    end,
                    &row.row.translation,
                    int(602),
                    y,
                    ass_size(18.0, "sans"),
                    color,
                    row.alpha,
                    &style,
                );
            }
        };
        row_text(row.fill == 1.0, clip.clone(), 2);
        if fill_width > 0 && row.fill < 1.0 {
            let text_clip = vec![int(574), int(116.max(top)), int(574 + fill_width), int(1000.min(top + height - 10))];
            row_text(true, text_clip, 3);
        }
    }
}

/// Which part of the overlays to write (the exporter renders them as separate layers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Only {
    All,
    Lyrics,
    Progress,
    /// 沉浸歌词's non-current lines.
    LyricsDim,
}

impl Only {
    pub fn parse(value: Option<&str>) -> Only {
        match value {
            Some("lyrics") => Only::Lyrics,
            Some("progress") => Only::Progress,
            Some("lyrics-dim") => Only::LyricsDim,
            _ => Only::All,
        }
    }
}

fn sorted_lyrics(project: &Value) -> Vec<Value> {
    let mut lyrics: Vec<Value> = project.get("lyrics").and_then(Value::as_array).cloned().unwrap_or_default();
    lyrics.sort_by(|a, b| {
        let time = |line: &Value| line.get("time").map_or(0.0, parse_time);
        time(a).partial_cmp(&time(b)).unwrap_or(std::cmp::Ordering::Equal)
    });
    lyrics
}

/// ass.write_ass: theme-matched timed lyrics and playback indicators as ASS text.
pub fn ass_text(project: &Value, duration: f64, only: Only, contrast: Option<&[f64]>) -> String {
    let duration_cs = ((duration * 100.0).round_ties_even() as i64).max(1);
    let theme = theme_of(project);
    let (width, height) = canvas_size(theme);
    let mut header = ASS_HEADER.replace("{width}", &width.to_string()).replace("{height}", &height.to_string());
    // FFmpeg 8+ maps ASS colours through the script's YCbCr matrix, which defaults to TV range:
    // white comes out as 235 and text is never fully opaque. 存档1 wrote no matrix, so phase 1
    // keeps that; SONGCUT_ASS_YCBCR_NONE=1 (used by phase2_compare.py) asks for none.
    if std::env::var_os("SONGCUT_ASS_YCBCR_NONE").is_some() {
        header = header.replace("ScaledBorderAndShadow: yes\n", "ScaledBorderAndShadow: yes\nYCbCr Matrix: None\n");
    }
    let layout = songcut_core::normalize_layout(project);
    let mut events = Events { lines: Vec::new() };
    if is_portrait(theme) {
        if !matches!(only, Only::Lyrics | Only::LyricsDim) {
            add_portrait_progress(&mut events, duration_cs, duration, theme, &layout);
        }
        if only == Only::LyricsDim {
            add_portrait_lyrics(&mut events, duration_cs, duration, theme, project, &layout, true);
        } else if only != Only::Progress {
            add_portrait_lyrics(&mut events, duration_cs, duration, theme, project, &layout, false);
        }
        return header + &events.lines.join("\n") + "\n";
    }
    let base = palette(theme);
    let hydrogen_ink = hydrogen::theme_ink(project);
    let mut colors = ThemeColors {
        progress: Color(base.progress.rgb_array()),
        muted: Color(base.muted.rgb_array()),
        empty: Color(base.empty.rgb_array()),
    };
    if theme == "hydrogen-player" {
        colors = ThemeColors {
            progress: Color::hex(hydrogen_ink[0]),
            muted: Color::hex(hydrogen_ink[1]),
            empty: Color::hex(hydrogen_ink[1]),
        };
    }
    if theme == "center-record" {
        let accent = center_record::accent(&center_record::colors(project, || crate::layers::sample_cover(project)));
        colors.progress = Color(accent);
    }
    let lyrics = sorted_lyrics(project);
    let times: Vec<f64> = lyrics.iter().map(|line| line.get("time").map_or(0.0, parse_time)).collect();
    let scrolling = project.get("lyricDisplay").and_then(Value::as_str) == Some("scroll");
    let hydrogen_rows = if theme == "hydrogen-player" {
        let main = theme_font("sans_bold", 28.0);
        let translation = theme_font("sans", 18.0);
        hydrogen::prepare_lyrics(&lyrics, |text| main.length(text), |text| translation.length(text))
    } else {
        Vec::new()
    };
    if only != Only::Lyrics {
        add_progress(&mut events, duration_cs, duration, theme, &colors, project, &layout);
    }
    if only == Only::Progress {
        return header + &events.lines.join("\n") + "\n";
    }
    let contrast = contrast.filter(|samples| !samples.is_empty());
    if lyrics.is_empty() {
        match theme {
            "flow-player" => {
                let (color, alpha) = match contrast {
                    Some(samples) => contrast_colors(samples[0])[0],
                    None => (colors.empty, 1.0),
                };
                let frame = flow_lyrics_frame(&layout);
                let px = frame.main * float(frame.zoom) * 34 / 39;
                let style =
                    TextStyle { family: Some(&frame.family), clip: Some(frame.clip.clone()), ..TextStyle::default() };
                text(
                    &mut events,
                    0,
                    duration_cs,
                    "导入歌词后，会在这里逐句浮现",
                    frame.x,
                    frame.center,
                    px,
                    color,
                    alpha,
                    &style,
                );
            }
            "vinyl-player" => {
                let (color, alpha) = match contrast {
                    Some(samples) => contrast_colors(samples[0])[0],
                    None => (Color::hex("#ecf3ff"), 0.74),
                };
                text(
                    &mut events,
                    0,
                    duration_cs,
                    "导入歌词后，会在这里逐句浮现",
                    int(1058),
                    int(557),
                    int(30),
                    color,
                    alpha,
                    &TextStyle::default(),
                );
            }
            "hydrogen-player" => {
                label(
                    &mut events,
                    0,
                    duration_cs,
                    "导入歌词后，会在这里逐句显示",
                    int(602),
                    int(306),
                    ass_size(28.0, "sans"),
                    colors.empty,
                    1.0,
                    &LabelStyle::default(),
                );
            }
            _ => {}
        }
        return header + &events.lines.join("\n") + "\n";
    }
    let mut boundaries: BTreeSet<i64> = [0, duration_cs].into_iter().collect();
    if matches!(theme, "flow-player" | "vinyl-player") && contrast.is_some() {
        boundaries.extend((20..duration_cs).step_by(20));
    }
    let center_theme = theme == "center-record";
    let stamp = |value: f64| {
        if center_theme {
            (value * 100.0 - 1e-9).ceil() as i64
        } else {
            (value * 100.0).round_ties_even() as i64
        }
    };
    for (index, value) in times.iter().enumerate() {
        let timestamp = stamp(*value);
        if 0 < timestamp && timestamp < duration_cs {
            boundaries.insert(timestamp);
        }
        if matches!(theme, "hydrogen-player" | "center-record") || (scrolling && index > 0) {
            for frame in 1..19 {
                let sample = stamp(value + f64::from(frame) / 60.0);
                if 0 < sample && sample < duration_cs {
                    boundaries.insert(sample);
                }
            }
        }
    }
    let ordered: Vec<i64> = boundaries.into_iter().collect();
    let flow_frame = (theme == "flow-player").then(|| flow_lyrics_frame(&layout));
    let center_main = theme_font("sans", 31.0);
    let center_sub = theme_font("sans", 20.0);
    for pair in ordered.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let seconds = start as f64 / 100.0;
        match theme {
            "center-record" => {
                for row in center_record::lyric_motion(&lyrics, seconds) {
                    let line = &lyrics[row.index];
                    let main = fit_text(&line_text(line), &center_main, 1400.0);
                    let style = LabelStyle { alignment: 8, ..LabelStyle::default() };
                    label(
                        &mut events,
                        start,
                        end,
                        &main,
                        int(960),
                        (int(854) + row.offset_num).round_to(2),
                        ass_size(31.0, "sans"),
                        Color::hex("#ece3e5"),
                        row.alpha,
                        &style,
                    );
                    let sub_text = py::text_or(line.get("translation"), "").into_owned();
                    let sub = fit_text(&sub_text, &center_sub, 1400.0);
                    label(
                        &mut events,
                        start,
                        end,
                        &sub,
                        int(960),
                        (int(904) + row.offset_num).round_to(2),
                        ass_size(20.0, "sans"),
                        Color::hex("#b8a9ae"),
                        row.alpha,
                        &style,
                    );
                }
            }
            "flow-player" | "vinyl-player" => {
                let lyric_colors = match contrast {
                    Some(samples) => contrast_colors(samples[(samples.len() - 1).min((start / 20) as usize)]),
                    None if theme == "flow-player" => flow_lyrics(),
                    None => vinyl_lyrics(),
                };
                if let Some(frame) = &flow_frame {
                    add_player_lyrics(
                        &mut events,
                        start,
                        end,
                        &lyrics,
                        &times,
                        seconds,
                        &lyric_colors,
                        scrolling,
                        frame,
                    );
                } else {
                    add_vinyl_lyrics(&mut events, start, end, &lyrics, &times, seconds, &lyric_colors, scrolling);
                }
            }
            _ => add_hydrogen_lyrics(&mut events, start, end, &hydrogen_rows, seconds, scrolling, hydrogen_ink),
        }
    }
    header + &events.lines.join("\n") + "\n"
}

// ------------------------------------------------------------ portrait themes ----

/// Text revealed left to right: \clip grows from `clip_from` to `clip_to` between t0 and t1.
#[allow(clippy::too_many_arguments)] // mirrors ass._fill_text
fn fill_text(
    events: &mut Events,
    start: i64,
    end: i64,
    value: &str,
    x: Num,
    baseline: Num,
    px: Num,
    color: Color,
    bold: bool,
    family: &str,
    clip_from: &[Num; 4],
    clip_to: &[Num; 4],
    t0_ms: f64,
    t1_ms: f64,
    alpha: f64,
) {
    let (ascent, height) = family_em(family, bold, "sans");
    let top = py::round_float(baseline.f() - px.f() * ascent, 2);
    let name = if installed(family) { family } else { portrait::SANS };
    let clip = |values: &[Num; 4]| values.iter().map(|v| v.round_to(1).to_string()).collect::<Vec<_>>().join(",");
    let mut tags = format!(
        "\\an7\\pos({x},{})\\fn{name}\\fs{}\\b{}\\c{}\\alpha&H{:02X}&\\clip({})",
        py::repr_float(top),
        py::repr_float(py::round_float(px.f() * height, 2)),
        u8::from(bold),
        color.ass(),
        ((1.0 - alpha) * 255.0).round_ties_even() as i64,
        clip(clip_from)
    );
    if clip_to != clip_from {
        let _ = write!(
            tags,
            "\\t({},{},\\clip({}))",
            t0_ms.round_ties_even().max(0.0) as i64,
            t1_ms.round_ties_even().max(0.0) as i64,
            clip(clip_to)
        );
    }
    events.event(start, end, &format!("{{{tags}}}{}", escape_ass(value)), 3);
}

/// Word fill of one line over rows, for the event interval [a, b) (the line runs start..end).
#[allow(clippy::too_many_arguments)] // mirrors ass._row_fill_events
fn row_fill_events(
    events: &mut Events,
    a_cs: i64,
    b_cs: i64,
    rows: &[String],
    widths: &[f64],
    x: Num,
    baselines: &[Num],
    tops: &[Num],
    row_height: Num,
    px: Num,
    color: Color,
    bold: bool,
    family: &str,
    start: f64,
    end: f64,
    area: &[Num],
) {
    let total = {
        let sum: f64 = widths.iter().sum();
        if sum == 0.0 {
            1.0
        } else {
            sum
        }
    };
    let span = end - start;
    let mut before = 0.0;
    let (a, b) = (a_cs as f64 / 100.0, b_cs as f64 / 100.0);
    for (((row, width), baseline), top) in rows.iter().zip(widths).zip(baselines).zip(tops) {
        let width = *width;
        let t0 = if span > 0.0 { start + span * before / total } else { start };
        let t1 = if span > 0.0 { start + span * (before + width) / total } else { start };
        before += width;
        // fill_at returns 0.0, the (float) width, or a float in between.
        let fill_at = |t: f64| -> f64 {
            if t <= t0 {
                0.0
            } else if t >= t1 || t1 <= t0 {
                width
            } else {
                width * (t - t0) / (t1 - t0)
            }
        };
        let (lo, hi) = (a.max(t0), b.min(t1));
        let first = fill_at(a);
        let last = fill_at(if hi >= lo { b } else { a });
        if last <= 0.0 && first <= 0.0 {
            continue;
        }
        let y0 = max(*top, area[1]);
        let y1 = min(*top + row_height, area[3]);
        if y1.f() <= y0.f() {
            continue;
        }
        let clip = |filled: f64| -> [Num; 4] {
            let left = max(x, area[0]);
            let right = max(min(x + float(0.1f64.max(filled)), area[2]), left + 0.1);
            [left, y0, right, y1]
        };
        let to = if hi > lo { fill_at(hi) } else { first };
        fill_text(
            events,
            a_cs,
            b_cs,
            row,
            x,
            *baseline,
            px,
            color,
            bold,
            family,
            &clip(first),
            &clip(to),
            (lo - a) * 1000.0,
            (hi - a) * 1000.0,
            1.0,
        );
    }
}

/// (box, sizes, family, clip) of a portrait theme element, with Python number types.
struct PortraitGroup {
    area: (Num, Num, Num, Num),
    family: String,
    clip: Vec<Num>,
}

fn portrait_group(layout: &Layout, key: &str) -> PortraitGroup {
    let area = layout.group_box_num(key);
    PortraitGroup { area, family: layout.group_font(key), clip: box_clip(area) }
}

/// `sizes[text]` from the element's normalised sizes (Python KeyError if missing -> 0).
fn size_num(layout: &Layout, key: &str, text: &str) -> Num {
    layout.get(key).and_then(|t| t.nums.sizes.iter().find(|(name, _)| name == text).map(|(_, v)| *v)).unwrap_or(int(0))
}

fn add_portrait_progress(events: &mut Events, duration_cs: i64, duration: f64, theme: &str, layout: &Layout) {
    let group = portrait_group(layout, "progress");
    let (x, y, w, _) = group.area;
    let current = size_num(layout, "progress", "current");
    let turntable = theme == "turntable-player";
    // portrait.progress_layout with Python number types.
    let (gx, gwidth, gy, gheight, knob, time_baseline, end_size) = if turntable {
        let top = y + 30;
        let total = size_num(layout, "progress", "total");
        (x + 12, max(int(0), w - 24), top, int(4), 12i64, top + 4 + 32 + max(current, total), total)
    } else {
        let top = y + 40;
        let remaining = size_num(layout, "progress", "remaining");
        (x, w, top, int(10), 0i64, top + 10 + 22 + max(current, remaining), remaining)
    };
    let total_ms = (duration * 1000.0).round_ties_even() as i64;
    let (fill, color, alpha, fill_alpha) =
        if turntable { ("#1f1f1f", "#707070", 1.0, 1.0) } else { ("#ffffff", "#ffffff", 0.55, 0.72) };
    let clip_tag = format!("\\clip({})", clip_text(&group.clip));
    let width = gwidth.round_to(2);
    if width.f() > 0.0 {
        let tags = format!(
            "\\an7\\pos({},{})\\c{}\\alpha&H{:02X}&\\fscx0\\t(0,{total_ms},\\fscx100){clip_tag}\\p1",
            gx.g(),
            gy.g(),
            Color::hex(fill).ass(),
            ((1.0f64 - fill_alpha) * 255.0).round_ties_even() as i64
        );
        events.event(
            0,
            duration_cs,
            &format!("{{{tags}}}m 0 0 l {} 0 {} {gheight} 0 {gheight}{{\\p0}}", width.g(), width.g()),
            3,
        );
    }
    if knob != 0 {
        let knob_y = gy + gheight / 2 - knob;
        let tags = format!(
            "\\an7\\move({},{},{},{},0,{total_ms})\\c&H111111&{clip_tag}\\p1",
            (gx - knob).g(),
            knob_y.g(),
            (gx + gwidth - knob).g(),
            knob_y.g()
        );
        events.event(0, duration_cs, &format!("{{{tags}}}{}{{\\p0}}", knob_shape((knob * 2) as f64)), 4);
    }
    let style =
        TextStyle { layer: 3, family: Some(&group.family), clip: Some(group.clip.clone()), ..TextStyle::default() };
    let color = Color::hex(color);
    let right = gx + gwidth;
    for second in 0..ceil_seconds(duration) {
        let (start, end) = (second * 100, duration_cs.min((second + 1) * 100));
        text(events, start, end, &format_time(second as f64), gx, time_baseline, current, color, alpha, &style);
    }
    let right_style = TextStyle { right: true, ..style };
    if turntable {
        text(
            events,
            0,
            duration_cs,
            &format_time(duration),
            right,
            time_baseline,
            end_size,
            color,
            alpha,
            &right_style,
        );
    } else {
        for remaining in 0..=(duration.floor() as i64) {
            let start = ((duration - remaining as f64 - 1.0) * 100.0).round_ties_even().max(0.0) as i64;
            let end = duration_cs.min(((duration - remaining as f64) * 100.0).round_ties_even() as i64);
            text(
                events,
                start,
                end,
                &format!("−{}", format_time(remaining as f64)),
                right,
                time_baseline,
                end_size,
                color,
                alpha,
                &right_style,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_portrait_lyrics(
    events: &mut Events,
    duration_cs: i64,
    duration: f64,
    theme: &str,
    project: &Value,
    layout: &Layout,
    dim_layer: bool,
) {
    let lyrics = sorted_lyrics(project);
    let times: Vec<f64> = lyrics.iter().map(|line| line.get("time").map_or(0.0, parse_time)).collect();
    let end_of = |index: usize| times.get(index + 1).copied().unwrap_or(duration);
    let group = portrait_group(layout, "lyrics");
    let family = group.family.as_str();
    let pil = |px: f64, bold: bool| family_font(family, px.round_ties_even().max(1.0), bold);
    let (x, y, w, h) = group.area;
    let main = size_num(layout, "lyrics", "main");
    let translation_size = size_num(layout, "lyrics", "translation");
    if theme == "turntable-player" {
        let baseline = y + 19 + main;
        let translation_baseline = baseline + main * 29 / 46 + translation_size;
        let chosen = pil(main.f(), false);
        let style = TextStyle { family: Some(family), clip: Some(group.clip.clone()), ..TextStyle::default() };
        let gray = Color::hex("#b8b8b8");
        if lyrics.is_empty() {
            let hint = fit_text("导入歌词后，会在这里逐句显示", &chosen, w.f());
            text(events, 0, duration_cs, &hint, x, baseline, main, gray, 1.0, &style);
        }
        for (index, line) in lyrics.iter().enumerate() {
            let a_cs = (times[index] * 100.0).round_ties_even() as i64;
            let b_cs = duration_cs.min((end_of(index) * 100.0).round_ties_even() as i64);
            if b_cs <= a_cs {
                continue;
            }
            let content = fit_text(&line_text(line), &chosen, w.f());
            text(events, a_cs, b_cs, &content, x, baseline, main, gray, 1.0, &style);
            let top = baseline - main * 1.2;
            row_fill_events(
                events,
                a_cs,
                b_cs,
                std::slice::from_ref(&content),
                &[chosen.length(&content)],
                x,
                &[baseline],
                &[top],
                main * 1.6,
                main,
                Color::hex("#141414"),
                false,
                family,
                times[index],
                end_of(index),
                &group.clip,
            );
            if let Some(translation) = translation_of(line) {
                let translation = fit_text(&translation, &pil(translation_size.f(), false), w.f());
                text(
                    events,
                    a_cs,
                    b_cs,
                    &translation,
                    x,
                    translation_baseline,
                    translation_size,
                    Color::hex("#8a8a8a"),
                    1.0,
                    &style,
                );
            }
        }
        return;
    }
    // portrait.lyric_frame (沉浸歌词) with Python number types.
    let zoom = layout.group_option_num("lyrics", "activeScale").unwrap_or(int(100)) / 100;
    let spacing = layout.group_option_num("lyrics", "lineSpacing").unwrap_or(int(100)) / 100;
    let frame_x = x + 20;
    let frame_width = max(int(0), w - 40);
    let clip_top = y;
    let clip_bottom = y + h;
    let focus = y + h * 200 / 1080;
    let active_size = main * zoom;
    let row_height = active_size * 96 / 76;
    let ascent = active_size * 80 / 76;
    let translation_offset = translation_size * 44 / 38;
    let fade = min(int(160), h / 4);
    let frame = portrait::LyricFrame {
        x: frame_x.f(),
        width: frame_width.f(),
        size: main.f(),
        translation_size: translation_size.f(),
        baseline: None,
        translation_baseline: None,
        clip_top: Some(clip_top.f()),
        clip_bottom: Some(clip_bottom.f()),
        focus: Some(focus.f()),
        active_size: Some(active_size.f()),
        row: Some(row_height.f()),
        ascent: Some(ascent.f()),
        max_rows: Some(portrait::MAX_ROWS),
        translation_row: Some((translation_size * 54 / 38).f()),
        translation_offset: Some(translation_offset.f()),
        gap: Some((main * 64 / 76 * spacing).f()),
        fade: Some(fade.f()),
    };
    let active_font = pil(active_size.f(), true);
    let idle_font = pil(main.f(), true);
    let small = pil(translation_size.f(), false);
    if lyrics.is_empty() {
        if !dim_layer {
            let hint = fit_text("导入歌词后，会在这里逐句显示", &idle_font, frame_width.f());
            let style =
                TextStyle { bold: true, family: Some(family), clip: Some(group.clip.clone()), ..TextStyle::default() };
            text(events, 0, duration_cs, &hint, frame_x, focus + ascent, main, Color::hex("#ffffff"), 0.5, &style);
        }
        return;
    }
    let blocks = portrait::immersive_blocks(&lyrics, |t| active_font.length(t), |t| small.length(t), &frame);
    let mut boundaries: BTreeSet<i64> = [0, duration_cs].into_iter().collect();
    for value in &times {
        for step in 0..19 {
            let sample = ((value + f64::from(step) / 60.0) * 100.0).round_ties_even() as i64;
            if 0 < sample && sample < duration_cs {
                boundaries.insert(sample);
            }
        }
    }
    let ordered: Vec<i64> = boundaries.into_iter().collect();
    let tint = Color(portrait::dim_tint(&{
        let mut dark = project.clone();
        if let Value::Object(map) = &mut dark {
            map.insert("hydrogenAppearance".into(), serde_json::json!("dark"));
        }
        display_colors(&dark)
    }));
    let white = Color::hex("#ffffff");
    let clip = &group.clip;
    for pair in ordered.windows(2) {
        let (a_cs, b_cs) = (pair[0], pair[1]);
        let current = portrait::immersive_layout(&blocks, a_cs as f64 / 100.0, duration, &frame);
        for block in &current.blocks {
            let block_top = float(block.top);
            let tops: Vec<Num> = (0..block.block.rows.len()).map(|r| block_top + row_height * int(r as i64)).collect();
            let baselines: Vec<Num> = tops.iter().map(|top| *top + ascent).collect();
            let translation_y = block_top + int(block.block.rows.len() as i64) * row_height + translation_offset;
            if dim_layer {
                let dim = (1.0 - block.active) * block.dim_alpha;
                if dim <= 0.001 {
                    continue;
                }
                // Rendered at half size, where libass's \blur would count double: halve it.
                let blur = block.blur / 2.0;
                for (row, baseline) in block.block.rows.iter().zip(&baselines) {
                    let style = TextStyle {
                        bold: true,
                        family: Some(family),
                        blur,
                        clip: Some(clip.clone()),
                        ..TextStyle::default()
                    };
                    text(events, a_cs, b_cs, row, frame_x, *baseline, main, tint, dim, &style);
                }
                if !block.block.translation.is_empty() {
                    let style =
                        TextStyle { blur, family: Some(family), clip: Some(clip.clone()), ..TextStyle::default() };
                    text(
                        events,
                        a_cs,
                        b_cs,
                        &block.block.translation,
                        frame_x,
                        translation_y,
                        translation_size,
                        tint,
                        dim,
                        &style,
                    );
                }
                continue;
            }
            let alpha = block.active * block.edge;
            if alpha <= 0.001 {
                continue;
            }
            let px = active_size;
            let widths: Vec<f64> = block.block.rows.iter().map(|row| active_font.length(row)).collect();
            for (row, baseline) in block.block.rows.iter().zip(&baselines) {
                let style =
                    TextStyle { bold: true, family: Some(family), clip: Some(clip.clone()), ..TextStyle::default() };
                text(events, a_cs, b_cs, row, frame_x, *baseline, px, white, 0.4 * alpha, &style);
            }
            if block.current && alpha >= 0.999 {
                let end = end_of(block.block.index);
                row_fill_events(
                    events,
                    a_cs,
                    b_cs,
                    &block.block.rows,
                    &widths,
                    frame_x,
                    &baselines,
                    &tops,
                    row_height,
                    px,
                    white,
                    true,
                    family,
                    block.block.time,
                    end,
                    clip,
                );
            } else {
                // Fading (edge of the area or cross-fade): the filled part is drawn statically.
                let fills = portrait::row_fills(&widths, block.fill);
                for (((row, baseline), top), filled) in block.block.rows.iter().zip(&baselines).zip(&tops).zip(fills) {
                    let y0 = max(*top, clip[1]);
                    let y1 = min(*top + row_height, clip[3]);
                    if filled > 0.0 && y1.f() > y0.f() {
                        let right = min(frame_x + float(filled), clip[2]).round_to(1);
                        let area = [frame_x, y0, right, y1];
                        fill_text(
                            events, a_cs, b_cs, row, frame_x, *baseline, px, white, true, family, &area, &area, 0.0,
                            0.0, alpha,
                        );
                    }
                }
            }
            if !block.block.translation.is_empty() {
                let style = TextStyle { family: Some(family), clip: Some(clip.clone()), ..TextStyle::default() };
                text(
                    events,
                    a_cs,
                    b_cs,
                    &block.block.translation,
                    frame_x,
                    translation_y,
                    translation_size,
                    white,
                    0.7 * alpha,
                    &style,
                );
            }
        }
    }
}

/// ass.write_alpha_ass: the same events with every colour set to white.
pub fn alpha_ass_text(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(index) = rest.find("\\c&H") {
        out.push_str(&rest[..index]);
        let candidate = &rest[index..];
        let hex = candidate.get(4..10);
        if hex.is_some_and(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit())) && candidate.get(10..11) == Some("&") {
            out.push_str("\\c&HFFFFFF&");
            rest = &candidate[11..];
        } else {
            out.push_str("\\c&H");
            rest = &candidate[4..];
        }
    }
    out.push_str(rest);
    out
}

/// Text as Python's `Path.write_text` writes it: "\n" becomes the platform's line ending.
pub fn platform_newlines(text: &str) -> String {
    if cfg!(windows) {
        text.replace('\n', "\r\n")
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const LYRICS: [(&str, &str); 3] = [("00:01.00", "第一句"), ("00:02.50", "第二句"), ("00:04.00", "第三句")];

    fn project(theme: &str) -> Value {
        let lyrics: Vec<Value> = LYRICS.iter().map(|(time, text)| json!({"time": time, "text": text})).collect();
        json!({"theme": theme, "lyrics": lyrics})
    }

    #[test]
    fn every_theme_writes_each_lyric() {
        for theme in
            ["flow-player", "vinyl-player", "hydrogen-player", "center-record", "immersive-lyrics", "turntable-player"]
        {
            let text = ass_text(&project(theme), 6.0, Only::All, None);
            for (_, line) in LYRICS {
                assert!(text.contains(line), "{theme} misses {line}");
            }
        }
    }

    #[test]
    fn user_text_cannot_inject_override_tags() {
        assert_eq!(escape_ass("{\\b1}a\\b\nc"), "\\{\\\\b1\\}a\\\\b\\Nc");
    }

    #[test]
    fn alpha_copy_turns_every_colour_white() {
        let text = alpha_ass_text("{\\c&H123456&\\alpha&H00&}x{\\c&HABCDEF&}");
        assert_eq!(text, "{\\c&HFFFFFF&\\alpha&H00&}x{\\c&HFFFFFF&}");
    }

    #[test]
    fn progress_only_file_has_no_lyrics() {
        let text = ass_text(&project("flow-player"), 6.0, Only::Progress, None);
        assert!(!text.contains("第一句"));
    }
}
