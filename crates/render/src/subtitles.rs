//! Our own renderer for the ASS overlays the export writes (`ass.rs`): the lyrics and the
//! progress bar, drawn per frame in Rust instead of by libass inside FFmpeg.
//!
//! Only the subset of ASS that `ass.rs` produces is understood: `\an7`, `\pos`, `\move`,
//! `\fn`, `\fs`, `\b`, `\c`, `\alpha`, `\blur`, `\clip` (rectangles), `\fscx`, `\fscy`,
//! `\t` (on `\fscx` / `\fscy` / `\clip`) and `\p1` drawings (`m`, `l`, `b`). The geometry
//! follows libass so frames stay within the export tolerance of the libass ones:
//!
//! - font size is the font's Windows ascent + descent (libass FT_SIZE_REQUEST_TYPE_REAL_DIM
//!   after `set_font_metrics`), `\an7` puts the line's top (baseline − ascent) at `\pos`;
//! - outlines are unhinted, shaped with HarfBuzz (kerning and ligatures on);
//! - `\b1` uses the family's bold face, or emboldens the outline by ppem / 64 when there is none;
//! - `\blur` is a Gaussian with σ = blur · 2 / √ln 256;
//! - times are whole milliseconds, an event shows while start ≤ t < end.

use std::collections::HashMap;
use std::sync::Arc;

use ab_glyph_rasterizer::{point, Point, Rasterizer};
use rustybuzz::ttf_parser::{self, GlyphId, OutlineBuilder};

use crate::fonts::{self, FaceRef};
use crate::image::Image;

/// A point in pixels (x right, y down).
#[derive(Clone, Copy, Debug, PartialEq)]
struct P {
    x: f64,
    y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Seg {
    Line(P),
    Quad(P, P),
    Cubic(P, P, P),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Contour {
    start: Option<P>,
    segs: Vec<Seg>,
}

/// Closed contours in pixels.
#[derive(Clone, Debug, Default, PartialEq)]
struct Path {
    contours: Vec<Contour>,
}

impl Path {
    fn move_to(&mut self, p: P) {
        self.contours.push(Contour { start: Some(p), segs: Vec::new() });
    }

    fn seg(&mut self, seg: Seg) {
        if self.contours.is_empty() {
            self.move_to(P { x: 0.0, y: 0.0 });
        }
        self.contours.last_mut().expect("contour").segs.push(seg);
    }

    fn map(&self, f: impl Fn(P) -> P) -> Path {
        let contours = self
            .contours
            .iter()
            .map(|contour| Contour {
                start: contour.start.map(&f),
                segs: contour
                    .segs
                    .iter()
                    .map(|seg| match *seg {
                        Seg::Line(a) => Seg::Line(f(a)),
                        Seg::Quad(a, b) => Seg::Quad(f(a), f(b)),
                        Seg::Cubic(a, b, c) => Seg::Cubic(f(a), f(b), f(c)),
                    })
                    .collect(),
            })
            .collect();
        Path { contours }
    }

    fn extend(&mut self, other: Path) {
        self.contours.extend(other.contours);
    }

    fn points(&self) -> impl Iterator<Item = P> + '_ {
        self.contours.iter().flat_map(|contour| {
            contour.start.into_iter().chain(contour.segs.iter().flat_map(|seg| match *seg {
                Seg::Line(a) => vec![a],
                Seg::Quad(a, b) => vec![a, b],
                Seg::Cubic(a, b, c) => vec![a, b, c],
            }))
        })
    }

    fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let mut found: Option<(f64, f64, f64, f64)> = None;
        for p in self.points() {
            found = Some(match found {
                None => (p.x, p.y, p.x, p.y),
                Some((x0, y0, x1, y1)) => (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)),
            });
        }
        found
    }

    /// FT_Outline_Embolden-style: move every point (on- and off-curve) outwards along the
    /// bisector of its two edges so the outline grows by `strength` in total.
    fn embolden(&self, strength: f64) -> Path {
        let half = strength / 2.0;
        // Signed area decides which side is outside (pixel space, y down).
        let mut area = 0.0;
        let polygons: Vec<Vec<P>> = self
            .contours
            .iter()
            .map(|contour| {
                let mut points: Vec<P> = Vec::new();
                points.extend(contour.start);
                for seg in &contour.segs {
                    match *seg {
                        Seg::Line(a) => points.push(a),
                        Seg::Quad(a, b) => points.extend([a, b]),
                        Seg::Cubic(a, b, c) => points.extend([a, b, c]),
                    }
                }
                if points.len() > 1 && points.first() == points.last() {
                    points.pop();
                }
                points
            })
            .collect();
        for points in &polygons {
            for i in 0..points.len() {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                area += a.x * b.y - b.x * a.y;
            }
        }
        let side = if area >= 0.0 { 1.0 } else { -1.0 };
        let mut moved: Vec<Vec<P>> = Vec::new();
        for points in &polygons {
            let n = points.len();
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let prev = points[(i + n - 1) % n];
                let cur = points[i];
                let next = points[(i + 1) % n];
                let unit = |a: P, b: P| {
                    let (dx, dy) = (b.x - a.x, b.y - a.y);
                    let len = (dx * dx + dy * dy).sqrt();
                    if len < 1e-9 {
                        None
                    } else {
                        Some((dx / len, dy / len))
                    }
                };
                let (Some(din), Some(dout)) = (unit(prev, cur), unit(cur, next)) else {
                    out.push(cur);
                    continue;
                };
                // Outward normals of both edges.
                let nin = (-din.1 * side, din.0 * side);
                let nout = (-dout.1 * side, dout.0 * side);
                let d = 1.0 + nin.0 * nout.0 + nin.1 * nout.1;
                if d < 0.0625 {
                    out.push(cur);
                    continue;
                }
                out.push(P { x: cur.x - (nin.0 + nout.0) * half / d, y: cur.y - (nin.1 + nout.1) * half / d });
            }
            moved.push(out);
        }
        // Rebuild the contours with the moved points in the same order.
        let mut result = Path::default();
        for (contour, points) in self.contours.iter().zip(moved) {
            let mut iter = points.into_iter();
            let start = iter.next();
            let first = start;
            let mut next = || iter.next().or(first).unwrap_or(P { x: 0.0, y: 0.0 });
            let segs = contour
                .segs
                .iter()
                .map(|seg| match seg {
                    Seg::Line(_) => Seg::Line(next()),
                    Seg::Quad(..) => Seg::Quad(next(), next()),
                    Seg::Cubic(..) => Seg::Cubic(next(), next(), next()),
                })
                .collect();
            result.contours.push(Contour { start, segs });
        }
        result
    }
}

/// Glyph outline in font units (y up) → pixel path.
struct Outline<'a> {
    path: &'a mut Path,
    transform: &'a dyn Fn(f32, f32) -> P,
}

impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to((self.transform)(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.seg(Seg::Line((self.transform)(x, y)));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.path.seg(Seg::Quad((self.transform)(x1, y1), (self.transform)(x, y)));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.path.seg(Seg::Cubic((self.transform)(x1, y1), (self.transform)(x2, y2), (self.transform)(x, y)));
    }
    fn close(&mut self) {}
}

/// A coverage mask placed at (x, y) on the canvas.
#[derive(Clone, Debug)]
pub struct Mask {
    pub x: i32,
    pub y: i32,
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

fn rasterize(path: &Path) -> Option<Mask> {
    let (x0, y0, x1, y1) = path.bounds()?;
    let left = x0.floor() as i32;
    let top = y0.floor() as i32;
    let width = (x1.ceil() as i32 - left + 1).max(1) as usize;
    let height = (y1.ceil() as i32 - top + 1).max(1) as usize;
    if width > 8192 || height > 8192 {
        return None;
    }
    let mut raster = Rasterizer::new(width, height);
    let local = |p: P| -> Point { point((p.x - f64::from(left)) as f32, (p.y - f64::from(top)) as f32) };
    for contour in &path.contours {
        let Some(start) = contour.start else { continue };
        let mut current = start;
        for seg in &contour.segs {
            match *seg {
                Seg::Line(a) => {
                    raster.draw_line(local(current), local(a));
                    current = a;
                }
                Seg::Quad(a, b) => {
                    raster.draw_quad(local(current), local(a), local(b));
                    current = b;
                }
                Seg::Cubic(a, b, c) => {
                    raster.draw_cubic(local(current), local(a), local(b), local(c));
                    current = c;
                }
            }
        }
        if current != start {
            raster.draw_line(local(current), local(start));
        }
    }
    let mut data = vec![0u8; width * height];
    raster.for_each_pixel(|index, alpha| {
        data[index] = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    });
    Some(Mask { x: left, y: top, width, height, data })
}

/// Separable Gaussian blur of a mask, grown by 3σ on every side.
fn blur_mask(mask: &Mask, sigma: f64) -> Mask {
    if sigma <= 0.0 {
        return mask.clone();
    }
    let radius = (sigma * 3.0).ceil() as usize;
    let kernel: Vec<f32> = {
        let raw: Vec<f64> = (0..=2 * radius)
            .map(|i| {
                let x = i as f64 - radius as f64;
                (-x * x / (2.0 * sigma * sigma)).exp()
            })
            .collect();
        let sum: f64 = raw.iter().sum();
        raw.iter().map(|v| (v / sum) as f32).collect()
    };
    let (w, h) = (mask.width + 2 * radius, mask.height + 2 * radius);
    let mut horizontal = vec![0f32; w * mask.height];
    for y in 0..mask.height {
        let row = &mask.data[y * mask.width..(y + 1) * mask.width];
        let out = &mut horizontal[y * w..(y + 1) * w];
        for (x, &value) in row.iter().enumerate() {
            if value == 0 {
                continue;
            }
            let value = f32::from(value);
            for (k, weight) in kernel.iter().enumerate() {
                out[x + k] += value * weight;
            }
        }
    }
    let mut vertical = vec![0f32; w * h];
    for y in 0..mask.height {
        for x in 0..w {
            let value = horizontal[y * w + x];
            if value == 0.0 {
                continue;
            }
            for (k, weight) in kernel.iter().enumerate() {
                vertical[(y + k) * w + x] += value * weight;
            }
        }
    }
    Mask {
        x: mask.x - radius as i32,
        y: mask.y - radius as i32,
        width: w,
        height: h,
        data: vertical.iter().map(|v| v.round().clamp(0.0, 255.0) as u8).collect(),
    }
}

/// A resolved font face with libass's scale.
#[derive(Clone)]
struct Face {
    data: Arc<Vec<u8>>,
    index: u32,
    /// Real bold face (no synthetic emboldening needed).
    bold: bool,
    /// Windows ascent and descent (font units), libass `set_font_metrics`.
    ascent: f64,
    descent: f64,
    units_per_em: f64,
}

impl Face {
    fn load(face: &FaceRef, bold: bool) -> Option<Face> {
        let data = fonts::font_data(&face.path)?;
        let parsed = ttf_parser::Face::parse(&data, face.index).ok()?;
        let (mut ascent, mut descent) = (0.0, 0.0);
        if let Some(os2) = parsed.tables().os2 {
            let (a, d) = (f64::from(os2.windows_ascender()), f64::from(os2.windows_descender()));
            // usWinDescent is positive below the baseline (ttf-parser may report it negated).
            let d = d.abs();
            if a + d != 0.0 {
                (ascent, descent) = (a, d);
            }
        }
        if ascent + descent == 0.0 {
            ascent = f64::from(parsed.ascender());
            descent = -f64::from(parsed.descender());
        }
        if ascent + descent == 0.0 {
            let bbox = parsed.global_bounding_box();
            ascent = f64::from(bbox.y_max);
            descent = -f64::from(bbox.y_min);
        }
        let units_per_em = f64::from(parsed.units_per_em());
        Some(Face { data, index: face.index, bold, ascent, descent, units_per_em })
    }

    fn parse(&self) -> Option<ttf_parser::Face<'_>> {
        ttf_parser::Face::parse(&self.data, self.index).ok()
    }

    /// Pixels per font unit at an ASS font size.
    fn scale(&self, size: f64) -> f64 {
        size / (self.ascent + self.descent).max(1.0)
    }
}

/// Faces for one (family, bold): the family itself, then CJK fallbacks for missing glyphs.
fn resolve_faces(family: &str, bold: bool) -> Vec<Face> {
    let registry = fonts::registry();
    let mut faces = Vec::new();
    let mut seen: Vec<FaceRef> = Vec::new();
    let mut push = |family: &str| {
        let Some(entry) = registry.get(family) else { return };
        let face = if bold { entry.bold.as_ref().or(entry.regular.as_ref()) } else { entry.regular.as_ref() }
            .or(entry.bold.as_ref());
        let Some(face) = face else { return };
        if seen.contains(face) {
            return;
        }
        seen.push(face.clone());
        // A face counts as bold when it is the family's bold one (no synthetic emboldening).
        let real_bold = entry.bold.as_ref() == Some(face) && entry.regular.as_ref() != Some(face);
        faces.extend(Face::load(face, real_bold || !bold));
    };
    push(family);
    if family.eq_ignore_ascii_case("consolas") && registry.get(family).is_none() {
        for fallback in ["DejaVu Sans Mono", "Courier New"] {
            push(fallback);
        }
    }
    for fallback in ["Microsoft YaHei", "Noto Sans CJK SC", "Source Han Sans SC", "SimHei", "DejaVu Sans"] {
        push(fallback);
    }
    if std::env::var_os("SONGCUT_DEBUG_FONTS").is_some() {
        for face in &seen {
            eprintln!("songcut fonts: ({family}, bold {bold}) -> {}, {}", face.path.display(), face.index);
        }
    }
    if faces.is_empty() {
        let theme = if bold { "sans_bold" } else { "sans" };
        if let Some(path) = fonts::theme_font_path(theme) {
            faces.extend(Face::load(&FaceRef { path, index: 0 }, true));
        }
    }
    faces
}

/// Text style inside an event.
#[derive(Clone, Debug, PartialEq)]
struct Style {
    font: String,
    size: f64,
    bold: bool,
    color: [u8; 3],
    alpha: u8,
    blur: f64,
    fscx: f64,
    fscy: f64,
    drawing: u32,
}

impl Default for Style {
    fn default() -> Style {
        Style {
            font: "Microsoft YaHei".into(),
            size: 30.0,
            bold: false,
            color: [255, 255, 255],
            alpha: 0,
            blur: 0.0,
            fscx: 100.0,
            fscy: 100.0,
            drawing: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Content {
    Text(String),
    Drawing(Path),
}

#[derive(Clone, Debug, PartialEq)]
struct Segment {
    style: Style,
    content: Content,
}

/// `\t(t1, t2, accel, ...)` on the values this renderer animates.
#[derive(Clone, Debug, Default, PartialEq)]
struct Transition {
    t1: f64,
    t2: f64,
    accel: f64,
    fscx: Option<f64>,
    fscy: Option<f64>,
    clip: Option<[f64; 4]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub layer: i32,
    pub start: i64,
    pub end: i64,
    pos: (f64, f64),
    /// \an (numpad layout: 7 = top left, 8 = top centre, 9 = top right, ...).
    align: u8,
    movement: Option<(f64, f64, f64, f64, f64, f64)>,
    clip: Option<[f64; 4]>,
    transitions: Vec<Transition>,
    segments: Vec<Segment>,
}

/// A parsed ASS file.
#[derive(Clone, Debug, Default)]
pub struct Script {
    pub width: u32,
    pub height: u32,
    pub events: Vec<Event>,
}

fn parse_clock(text: &str) -> i64 {
    let mut parts = text.trim().split(':');
    let hours: i64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let minutes: i64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let seconds = parts.next().unwrap_or("0");
    let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, "0"));
    let whole: i64 = whole.parse().unwrap_or(0);
    let centis: i64 = format!("{fraction:0<2}")[..2].parse().unwrap_or(0);
    ((hours * 60 + minutes) * 60 + whole) * 1000 + centis * 10
}

fn color(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim_start_matches("&H").trim_start_matches("&h").trim_end_matches('&');
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some([(value & 0xff) as u8, ((value >> 8) & 0xff) as u8, ((value >> 16) & 0xff) as u8])
}

fn alpha(text: &str) -> Option<u8> {
    let hex = text.trim_start_matches("&H").trim_start_matches("&h").trim_end_matches('&');
    u32::from_str_radix(hex, 16).ok().map(|v| (v & 0xff) as u8)
}

fn numbers(text: &str) -> Vec<f64> {
    text.split(',').filter_map(|part| part.trim().parse().ok()).collect()
}

/// The tags of one override block: (name, argument).
fn tags(block: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let chars: Vec<char> = block.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '\\' {
            i += 1;
            continue;
        }
        i += 1;
        let start = i;
        // The name: letters (plus the digit of 1c..4c / 1a..4a).
        while i < chars.len() && (chars[i].is_ascii_alphabetic() || (i == start && chars[i].is_ascii_digit())) {
            i += 1;
            // \fn takes everything up to the next backslash as its argument.
            let name: String = chars[start..i].iter().collect();
            if name == "fn" {
                break;
            }
        }
        let name: String = chars[start..i].iter().collect();
        let argument_start = i;
        if chars.get(i) == Some(&'(') {
            let mut depth = 0;
            while i < chars.len() {
                match chars[i] {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
        } else {
            while i < chars.len() && chars[i] != '\\' {
                i += 1;
            }
        }
        let argument: String = chars[argument_start..i].iter().collect();
        found.push((name, argument));
    }
    found
}

fn tag_number(name: &str, argument: &str) -> Option<f64> {
    let _ = name;
    argument.trim().parse().ok()
}

fn parse_drawing(text: &str, scale: u32) -> Path {
    let unit = if scale > 1 { 1.0 / f64::from(1u32 << (scale - 1)) } else { 1.0 };
    let mut path = Path::default();
    let mut command = 'm';
    let mut values: Vec<f64> = Vec::new();
    let flush = |path: &mut Path, command: char, values: &mut Vec<f64>| {
        let points: Vec<P> = values.as_chunks::<2>().0.iter().map(|c| P { x: c[0] * unit, y: c[1] * unit }).collect();
        match command {
            'm' | 'n' => {
                if let Some(first) = points.first() {
                    path.move_to(*first);
                    for p in &points[1..] {
                        path.seg(Seg::Line(*p));
                    }
                }
            }
            'l' => points.iter().for_each(|p| path.seg(Seg::Line(*p))),
            'b' => points.as_chunks::<3>().0.iter().for_each(|c| path.seg(Seg::Cubic(c[0], c[1], c[2]))),
            _ => {}
        }
        values.clear();
    };
    for token in text.split_whitespace() {
        if let Ok(value) = token.parse::<f64>() {
            values.push(value);
        } else if let Some(letter) = token.chars().next() {
            flush(&mut path, command, &mut values);
            command = letter.to_ascii_lowercase();
        }
    }
    flush(&mut path, command, &mut values);
    path
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(char) = chars.next() {
        if char == '\\' {
            match chars.peek() {
                Some('N') | Some('n') => {
                    chars.next();
                    out.push('\n');
                }
                Some('h') => {
                    chars.next();
                    out.push('\u{a0}');
                }
                Some('{') | Some('}') | Some('\\') => out.push(chars.next().unwrap_or('\\')),
                _ => out.push('\\'),
            }
        } else {
            out.push(char);
        }
    }
    out
}

fn parse_event(line: &str, order: usize) -> Option<Event> {
    let body = line.strip_prefix("Dialogue:")?;
    let fields: Vec<&str> = body.splitn(10, ',').collect();
    if fields.len() < 10 {
        return None;
    }
    let _ = order;
    let mut event = Event {
        layer: fields[0].trim().parse().unwrap_or(0),
        start: parse_clock(fields[1]),
        end: parse_clock(fields[2]),
        pos: (0.0, 0.0),
        align: 7,
        movement: None,
        clip: None,
        transitions: Vec::new(),
        segments: Vec::new(),
    };
    let mut style = Style::default();
    let mut positioned = false;
    let text = fields[9];
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('{') {
            let end = after.find('}').unwrap_or(after.len());
            for (name, argument) in tags(&after[..end]) {
                apply_tag(&mut event, &mut style, &mut positioned, &name, &argument);
            }
            rest = after.get(end + 1..).unwrap_or("");
            continue;
        }
        // Plain text up to the next unescaped '{'.
        let bytes = rest.as_bytes();
        let mut end = 0;
        while end < bytes.len() {
            if bytes[end] == b'{' && (end == 0 || bytes[end - 1] != b'\\') {
                break;
            }
            end += 1;
        }
        let piece = &rest[..end];
        if !piece.is_empty() {
            let content = if style.drawing > 0 {
                Content::Drawing(parse_drawing(piece, style.drawing))
            } else {
                Content::Text(unescape(piece))
            };
            event.segments.push(Segment { style: style.clone(), content });
        }
        rest = &rest[end..];
    }
    Some(event)
}

fn apply_tag(event: &mut Event, style: &mut Style, positioned: &mut bool, name: &str, argument: &str) {
    let inner = argument.trim().trim_start_matches('(').trim_end_matches(')');
    match name {
        "an" => {
            if let Ok(value) = argument.trim().parse::<u8>() {
                if (1..=9).contains(&value) {
                    event.align = value;
                }
            }
        }
        "pos" if !*positioned => {
            let v = numbers(inner);
            if v.len() >= 2 {
                event.pos = (v[0], v[1]);
                *positioned = true;
            }
        }
        "move" if !*positioned => {
            let v = numbers(inner);
            if v.len() >= 4 {
                let (t1, t2) = if v.len() >= 6 { (v[4], v[5]) } else { (0.0, 0.0) };
                event.movement = Some((v[0], v[1], v[2], v[3], t1, t2));
                event.pos = (v[0], v[1]);
                *positioned = true;
            }
        }
        "clip" => {
            let v = numbers(inner);
            if v.len() == 4 {
                event.clip = Some([v[0], v[1], v[2], v[3]]);
            }
        }
        "fn" => style.font = argument.trim().to_string(),
        "fs" => {
            if let Some(v) = tag_number(name, argument) {
                style.size = v;
            }
        }
        "b" => {
            if let Some(v) = tag_number(name, argument) {
                style.bold = v == 1.0 || v >= 700.0;
            }
        }
        "c" | "1c" => {
            if let Some(v) = color(argument.trim()) {
                style.color = v;
            }
        }
        "alpha" | "1a" => {
            if let Some(v) = alpha(argument.trim()) {
                style.alpha = v;
            }
        }
        "blur" => {
            if let Some(v) = tag_number(name, argument) {
                style.blur = v.max(0.0);
            }
        }
        "fscx" => {
            if let Some(v) = tag_number(name, argument) {
                style.fscx = v.max(0.0);
            }
        }
        "fscy" => {
            if let Some(v) = tag_number(name, argument) {
                style.fscy = v.max(0.0);
            }
        }
        "p" => {
            if let Some(v) = tag_number(name, argument) {
                style.drawing = v.max(0.0) as u32;
            }
        }
        "t" => {
            // \t([t1,t2,][accel,]tags)
            let Some(slash) = inner.find('\\') else { return };
            let head = numbers(&inner[..slash]);
            let (t1, t2, accel) = match head.len() {
                0 => (0.0, 0.0, 1.0),
                1 => (0.0, 0.0, head[0]),
                2 => (head[0], head[1], 1.0),
                _ => (head[0], head[1], head[2]),
            };
            let mut transition = Transition { t1, t2, accel, ..Transition::default() };
            for (name, argument) in tags(&inner[slash..]) {
                let value = argument.trim().trim_start_matches('(').trim_end_matches(')');
                match name.as_str() {
                    "fscx" => transition.fscx = value.parse().ok(),
                    "fscy" => transition.fscy = value.parse().ok(),
                    "clip" => {
                        let v = numbers(value);
                        if v.len() == 4 {
                            transition.clip = Some([v[0], v[1], v[2], v[3]]);
                        }
                    }
                    _ => {}
                }
            }
            event.transitions.push(transition);
        }
        _ => {}
    }
}

impl Script {
    pub fn parse(text: &str) -> Script {
        let mut script = Script { width: 1920, height: 1080, events: Vec::new() };
        for (order, line) in text.lines().enumerate() {
            let line = line.trim_end_matches('\r');
            if let Some(value) = line.strip_prefix("PlayResX:") {
                script.width = value.trim().parse().unwrap_or(1920);
            } else if let Some(value) = line.strip_prefix("PlayResY:") {
                script.height = value.trim().parse().unwrap_or(1080);
            } else if let Some(event) = parse_event(line, order) {
                script.events.push(event);
            }
        }
        // libass draws by layer, then in file order.
        script.events.sort_by_key(|event| event.layer);
        script
    }
}

/// libass's \t progress at `now` ms into the event.
fn progress(t1: f64, t2: f64, accel: f64, now: f64, duration: f64) -> f64 {
    let (t1, t2) = if t1 == 0.0 && t2 == 0.0 { (0.0, duration) } else { (t1, t2) };
    if now < t1 {
        0.0
    } else if now >= t2 {
        1.0
    } else {
        ((now - t1) / (t2 - t1)).powf(accel)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct MaskKey {
    segment: usize,
    event: usize,
    fscx: u64,
    fscy: u64,
    subpixel: (i32, i32),
}

/// Rendered masks keyed by event / segment / scale / sub-pixel offset. One per thread.
#[derive(Default)]
pub struct Cache {
    masks: HashMap<MaskKey, Arc<Rendered>>,
    /// (advance, line height) of a segment, keyed like the masks without the sub-pixel offset.
    metrics: HashMap<MaskKey, (f64, f64)>,
    bytes: usize,
    faces: HashMap<(String, bool), Vec<Face>>,
}

const CACHE_LIMIT: usize = 384 << 20;
const SUBPIXEL: f64 = 8.0;

impl Cache {
    fn faces(&mut self, family: &str, bold: bool) -> Vec<Face> {
        self.faces.entry((family.to_string(), bold)).or_insert_with(|| resolve_faces(family, bold)).clone()
    }
}

/// The outline of a text segment at the origin (pen at x = 0, line top at y = 0), its advance
/// and its line height (ascent + descent).
fn text_path(cache: &mut Cache, style: &Style, text: &str, fscx: f64, fscy: f64) -> (Path, f64, f64) {
    let faces = cache.faces(&style.font, style.bold);
    let Some(primary) = faces.first() else { return (Path::default(), 0.0, 0.0) };
    let parsed: Vec<Option<ttf_parser::Face>> = faces.iter().map(Face::parse).collect();
    // Split into runs by the first face that has the glyph (per character fallback).
    let mut runs: Vec<(usize, String)> = Vec::new();
    for char in text.chars() {
        if char == '\n' {
            continue;
        }
        let index = parsed
            .iter()
            .position(|face| face.as_ref().is_some_and(|face| face.glyph_index(char).is_some_and(|g| g.0 != 0)))
            .unwrap_or(0);
        match runs.last_mut() {
            Some((face, run)) if *face == index => run.push(char),
            _ => runs.push((index, char.to_string())),
        }
    }
    let (sx, sy) = (fscx / 100.0, fscy / 100.0);
    // The line's ascent: the largest of the faces used (libass line metrics).
    let ascent = runs
        .iter()
        .map(|(index, _)| {
            let face = &faces[*index];
            face.ascent * face.scale(style.size)
        })
        .fold(primary.ascent * primary.scale(style.size), f64::max)
        * sy;
    let descent = runs
        .iter()
        .map(|(index, _)| {
            let face = &faces[*index];
            face.descent * face.scale(style.size)
        })
        .fold(primary.descent * primary.scale(style.size), f64::max)
        * sy;
    let mut path = Path::default();
    let mut pen = 0.0;
    for (index, run) in runs {
        let face = &faces[index];
        let Some(shaper) = rustybuzz::Face::from_slice(&face.data, face.index) else { continue };
        let Some(outlines) = parsed[index].as_ref() else { continue };
        let scale = face.scale(style.size);
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(&run);
        buffer.set_direction(rustybuzz::Direction::LeftToRight);
        let shaped = rustybuzz::shape(&shaper, &[], buffer);
        let ppem = face.units_per_em * scale;
        for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            let gx = pen + f64::from(position.x_offset) * scale * sx;
            let gy = ascent - f64::from(position.y_offset) * scale * sy;
            let mut glyph = Path::default();
            let transform = |x: f32, y: f32| P { x: gx + f64::from(x) * scale * sx, y: gy - f64::from(y) * scale * sy };
            outlines
                .outline_glyph(GlyphId(info.glyph_id as u16), &mut Outline { path: &mut glyph, transform: &transform });
            if style.bold && !face.bold {
                glyph = glyph.embolden(ppem / 64.0);
            }
            path.extend(glyph);
            pen += f64::from(position.x_advance) * scale * sx;
        }
    }
    (path, pen, ascent + descent)
}

/// A segment's mask (at the origin + sub-pixel offset) and its advance.
/// `scale`: canvas size / PlayRes (libass scales the script to the frame).
fn segment_mask(
    cache: &mut Cache,
    segment: &Segment,
    origin: (f64, f64),
    fscx: f64,
    fscy: f64,
    scale: f64,
) -> Rendered {
    let (path, advance, height) = match &segment.content {
        Content::Text(text) => {
            let mut style = segment.style.clone();
            style.size *= scale;
            text_path(cache, &style, text, fscx, fscy)
        }
        Content::Drawing(path) => {
            let (sx, sy) = (fscx / 100.0, fscy / 100.0);
            let path = path.map(|p| P { x: p.x * sx * scale, y: p.y * sy * scale });
            let (advance, height) = path.bounds().map_or((0.0, 0.0), |(x0, y0, x1, y1)| (x1 - x0, y1 - y0));
            (path, advance, height)
        }
    };
    let path = path.map(|p| P { x: p.x + origin.0, y: p.y + origin.1 });
    let sigma = segment.style.blur * scale * 2.0 / 256f64.ln().sqrt();
    let mask = rasterize(&path).map(|mask| if sigma > 0.0 { blur_mask(&mask, sigma) } else { mask });
    Rendered { mask, advance, height }
}

struct Rendered {
    mask: Option<Mask>,
    advance: f64,
    height: f64,
}

/// A premultiplied RGBA canvas.
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
    /// The rectangle drawn since the last clear: (x0, y0, x1, y1), exclusive.
    dirty: Option<(usize, usize, usize, usize)>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Canvas {
        Canvas { width, height, data: vec![0; width * height * 4], dirty: None }
    }

    /// Clear what was drawn.
    pub fn clear(&mut self) {
        if let Some((x0, y0, x1, y1)) = self.dirty.take() {
            for y in y0..y1 {
                self.data[(y * self.width + x0) * 4..(y * self.width + x1) * 4].fill(0);
            }
        }
    }

    pub fn dirty(&self) -> Option<(usize, usize, usize, usize)> {
        self.dirty
    }

    fn mark(&mut self, x0: usize, y0: usize, x1: usize, y1: usize) {
        self.dirty = Some(match self.dirty {
            None => (x0, y0, x1, y1),
            Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
        });
    }

    /// Straight-alpha RGBA of a rectangle (x1, y1 exclusive).
    pub fn straight_rect(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> Vec<u8> {
        let mut out = vec![0u8; (x1 - x0) * (y1 - y0) * 4];
        for y in y0..y1 {
            let src = &self.data[(y * self.width + x0) * 4..(y * self.width + x1) * 4];
            let dst = &mut out[(y - y0) * (x1 - x0) * 4..(y - y0 + 1) * (x1 - x0) * 4];
            for (o, px) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0.iter()) {
                let a = px[3];
                if a == 0 {
                    continue;
                }
                for c in 0..3 {
                    o[c] = if a == 255 { px[c] } else { ((u32::from(px[c]) * 255) / u32::from(a)).min(255) as u8 };
                }
                o[3] = a;
            }
        }
        out
    }

    /// Straight-alpha copy (what the phase 1 pipeline rebuilt with alphamerge + unpremultiply).
    pub fn to_image(&self) -> Image {
        let mut image = Image::new(self.width as u32, self.height as u32);
        for (out, px) in image.data.as_chunks_mut::<4>().0.iter_mut().zip(self.data.as_chunks::<4>().0.iter()) {
            let a = px[3];
            if a == 0 {
                continue;
            }
            for c in 0..3 {
                out[c] = if a == 255 { px[c] } else { ((u32::from(px[c]) * 255) / u32::from(a)).min(255) as u8 };
            }
            out[3] = a;
        }
        image
    }
}

impl Script {
    /// Draw the events visible at `now` (whole milliseconds) over `canvas` (premultiplied).
    /// The script is scaled to the canvas like libass scales PlayRes to the frame.
    pub fn render(&self, now: i64, cache: &mut Cache, canvas: &mut Canvas) {
        let scale = canvas.width as f64 / f64::from(self.width.max(1));
        if cache.bytes > CACHE_LIMIT {
            cache.masks.clear();
            cache.metrics.clear();
            cache.bytes = 0;
        }
        for (event_index, event) in self.events.iter().enumerate() {
            if !(event.start <= now && now < event.end) {
                continue;
            }
            let duration = (event.end - event.start) as f64;
            let t = (now - event.start) as f64;
            let (mut x, mut y) = event.pos;
            if let Some((x1, y1, x2, y2, t1, t2)) = event.movement {
                let (t1, t2) = if t1 <= 0.0 && t2 <= 0.0 { (0.0, duration) } else { (t1, t2) };
                let k = if t <= t1 {
                    0.0
                } else if t >= t2 {
                    1.0
                } else {
                    (t - t1) / (t2 - t1)
                };
                x = x1 + (x2 - x1) * k;
                y = y1 + (y2 - y1) * k;
            }
            let (x, y) = (x * scale, y * scale);
            let mut clip = event.clip;
            let mut animated = Vec::new();
            for transition in &event.transitions {
                let k = progress(transition.t1, transition.t2, transition.accel, t, duration);
                animated.push((k, transition));
            }
            // Animated scale and clip of each segment at this moment.
            let mut scales = Vec::with_capacity(event.segments.len());
            for segment in &event.segments {
                let (mut fscx, mut fscy) = (segment.style.fscx, segment.style.fscy);
                for (k, transition) in &animated {
                    if let Some(target) = transition.fscx {
                        fscx += (target - fscx) * k;
                    }
                    if let Some(target) = transition.fscy {
                        fscy += (target - fscy) * k;
                    }
                }
                scales.push((fscx, fscy));
            }
            for (k, transition) in &animated {
                if let (Some(target), Some(current)) = (transition.clip, clip) {
                    let mut next = current;
                    for i in 0..4 {
                        next[i] = current[i] + (target[i] - current[i]) * k;
                    }
                    clip = Some(next);
                }
            }
            // Line size for the alignment (advances, not ink, like libass).
            let (mut width, mut height) = (0.0, 0.0f64);
            if event.align != 7 {
                for (segment_index, segment) in event.segments.iter().enumerate() {
                    let (fscx, fscy) = scales[segment_index];
                    let key = MaskKey {
                        event: event_index,
                        segment: segment_index,
                        fscx: fscx.to_bits(),
                        fscy: fscy.to_bits(),
                        subpixel: (0, 0),
                    };
                    let (advance, line) = match cache.metrics.get(&key) {
                        Some(found) => *found,
                        None => {
                            let rendered = segment_mask(cache, segment, (0.0, 0.0), fscx, fscy, scale);
                            let found = (rendered.advance, rendered.height);
                            cache.metrics.insert(key, found);
                            found
                        }
                    };
                    width += advance;
                    height = height.max(line);
                }
            }
            let mut pen_x = match event.align % 3 {
                2 => x - width / 2.0,
                0 => x - width,
                _ => x,
            };
            let top = match event.align {
                1..=3 => y - height,
                4..=6 => y - height / 2.0,
                _ => y,
            };
            for (segment_index, segment) in event.segments.iter().enumerate() {
                let (fscx, fscy) = scales[segment_index];
                // Integer origin + sub-pixel offset quantised to 1/8 px (libass does the same).
                let (ix, iy) = (pen_x.floor(), top.floor());
                let sub = (((pen_x - ix) * SUBPIXEL).round() as i32, ((top - iy) * SUBPIXEL).round() as i32);
                let key = MaskKey {
                    event: event_index,
                    segment: segment_index,
                    fscx: fscx.to_bits(),
                    fscy: fscy.to_bits(),
                    subpixel: sub,
                };
                let rendered = match cache.masks.get(&key) {
                    Some(rendered) => rendered.clone(),
                    None => {
                        let origin = (f64::from(sub.0) / SUBPIXEL, f64::from(sub.1) / SUBPIXEL);
                        let rendered = Arc::new(segment_mask(cache, segment, origin, fscx, fscy, scale));
                        cache.bytes += rendered.mask.as_ref().map_or(0, |m| m.data.len()) + 64;
                        cache.masks.insert(key, rendered.clone());
                        rendered
                    }
                };
                if let Some(mask) = &rendered.mask {
                    let rect = clip.map(|c| {
                        let r = |v: f64| (v * scale).round_ties_even() as i64;
                        (r(c[0]), r(c[1]), r(c[2]), r(c[3]))
                    });
                    blend(canvas, mask, (ix as i64, iy as i64), rect, segment.style.color, 255 - segment.style.alpha);
                }
                pen_x += rendered.advance;
            }
        }
    }
}

/// Composite a coloured mask over the premultiplied canvas.
fn blend(
    canvas: &mut Canvas,
    mask: &Mask,
    offset: (i64, i64),
    clip: Option<(i64, i64, i64, i64)>,
    color: [u8; 3],
    opacity: u8,
) {
    if opacity == 0 {
        return;
    }
    let (cw, ch) = (canvas.width as i64, canvas.height as i64);
    let (mut x0, mut y0) = (offset.0 + i64::from(mask.x), offset.1 + i64::from(mask.y));
    let (mut x1, mut y1) = (x0 + mask.width as i64, y0 + mask.height as i64);
    let (bx, by) = (x0, y0);
    let (mut lx, mut ly, mut hx, mut hy) = (0, 0, cw, ch);
    if let Some((a, b, c, d)) = clip {
        lx = lx.max(a.min(c));
        ly = ly.max(b.min(d));
        hx = hx.min(a.max(c));
        hy = hy.min(b.max(d));
    }
    x0 = x0.max(lx);
    y0 = y0.max(ly);
    x1 = x1.min(hx);
    y1 = y1.min(hy);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    canvas.mark(x0 as usize, y0 as usize, x1 as usize, y1 as usize);
    let opacity = u32::from(opacity);
    for y in y0..y1 {
        let mask_row = &mask.data[((y - by) as usize) * mask.width..];
        let row = &mut canvas.data[(y as usize * canvas.width) * 4..];
        for x in x0..x1 {
            let coverage = u32::from(mask_row[(x - bx) as usize]);
            if coverage == 0 {
                continue;
            }
            let a = (coverage * opacity + 127) / 255; // 0..255
            if a == 0 {
                continue;
            }
            let px = &mut row[x as usize * 4..x as usize * 4 + 4];
            let inverse = 255 - a;
            for c in 0..3 {
                px[c] = ((u32::from(color[c]) * a + u32::from(px[c]) * inverse + 127) / 255) as u8;
            }
            px[3] = ((a * 255 + u32::from(px[3]) * inverse + 127) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_and_tags_are_parsed() {
        let script = Script::parse(
            "[Script Info]\nPlayResX: 1080\nPlayResY: 1920\n[Events]\n\
             Dialogue: 2,0:00:01.50,0:00:02.00,Default,,0,0,0,,{\\an7\\pos(10,20.5)\\fnMicrosoft YaHei\\fs56.39\\b1\\c&HF7FAFF&\\alpha&H2E&\\blur1.35\\clip(735,0,1920,1080)}第一句 \\{x\\}\n\
             Dialogue: 4,0:00:00.00,0:00:20.00,Default,,0,0,0,,{\\an7\\move(71,1600,985,1600,0,20000)\\c&H111111&\\fscx0\\t(0,20000,\\fscx100)\\p1}m 0 0 l 10 0 10 3 0 3{\\p0}\n",
        );
        assert_eq!((script.width, script.height), (1080, 1920));
        let text = &script.events[0];
        assert_eq!((text.start, text.end, text.pos), (1500, 2000, (10.0, 20.5)));
        assert_eq!(text.clip, Some([735.0, 0.0, 1920.0, 1080.0]));
        let style = &text.segments[0].style;
        assert_eq!((style.font.as_str(), style.size, style.bold), ("Microsoft YaHei", 56.39, true));
        assert_eq!((style.color, style.alpha, style.blur), ([0xff, 0xfa, 0xf7], 0x2e, 1.35));
        assert_eq!(text.segments[0].content, Content::Text("第一句 {x}".into()));
        let bar = &script.events[1];
        assert_eq!(bar.movement, Some((71.0, 1600.0, 985.0, 1600.0, 0.0, 20000.0)));
        assert_eq!(bar.transitions[0].fscx, Some(100.0));
        assert!(matches!(&bar.segments[0].content, Content::Drawing(path) if path.contours[0].segs.len() == 3));
    }

    #[test]
    fn drawings_fill_their_rectangle() {
        let script = Script::parse(
            "PlayResX: 20\nPlayResY: 10\n[Events]\nDialogue: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,{\\an7\\pos(4,2)\\c&H0000FF&\\p1}m 0 0 l 10 0 10 3 0 3{\\p0}\n",
        );
        let mut canvas = Canvas::new(20, 10);
        script.render(500, &mut Cache::default(), &mut canvas);
        let image = canvas.to_image();
        let at = |x: u32, y: u32| image.data[((y * 20 + x) * 4) as usize..][..4].to_vec();
        assert_eq!(at(5, 3), vec![255, 0, 0, 255]);
        assert_eq!(at(3, 3)[3], 0);
        assert_eq!(at(14, 3)[3], 0);
        assert_eq!(at(5, 5)[3], 0);
        // Not shown after the end.
        let mut later = Canvas::new(20, 10);
        script.render(1000, &mut Cache::default(), &mut later);
        assert!(later.data.iter().all(|&v| v == 0));
    }

    #[test]
    fn transitions_and_moves_interpolate() {
        let script = Script::parse(
            "PlayResX: 40\nPlayResY: 4\n[Events]\nDialogue: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,{\\an7\\move(0,0,10,0,0,1000)\\fscx0\\t(0,1000,\\fscx100)\\p1}m 0 0 l 10 0 10 2 0 2{\\p0}\n",
        );
        let mut canvas = Canvas::new(40, 4);
        script.render(500, &mut Cache::default(), &mut canvas);
        let image = canvas.to_image();
        let covered: Vec<u32> = (0..40).filter(|&x| image.data[((40 + x) * 4 + 3) as usize] > 128).collect();
        assert_eq!(covered, (5..10).collect::<Vec<_>>(), "half way: at x=5, half as wide");
    }
}
