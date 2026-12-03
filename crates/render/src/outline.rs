//! Glyph and drawing outlines in pixels, rasterised to coverage masks (pure Rust, so the
//! renderer also builds for WebAssembly).

use ab_glyph_rasterizer::{point, Point, Rasterizer};
use rustybuzz::ttf_parser::OutlineBuilder;

/// A point in pixels (x right, y down).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct P {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Seg {
    Line(P),
    Quad(P, P),
    Cubic(P, P, P),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Contour {
    pub start: Option<P>,
    pub segs: Vec<Seg>,
}

/// Closed contours in pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Path {
    pub contours: Vec<Contour>,
}

impl Path {
    pub(crate) fn move_to(&mut self, p: P) {
        self.contours.push(Contour { start: Some(p), segs: Vec::new() });
    }

    pub(crate) fn seg(&mut self, seg: Seg) {
        if self.contours.is_empty() {
            self.move_to(P { x: 0.0, y: 0.0 });
        }
        self.contours.last_mut().expect("contour").segs.push(seg);
    }

    pub(crate) fn map(&self, f: impl Fn(P) -> P) -> Path {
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

    pub(crate) fn extend(&mut self, other: Path) {
        self.contours.extend(other.contours);
    }

    pub(crate) fn points(&self) -> impl Iterator<Item = P> + '_ {
        self.contours.iter().flat_map(|contour| {
            contour.start.into_iter().chain(contour.segs.iter().flat_map(|seg| match *seg {
                Seg::Line(a) => vec![a],
                Seg::Quad(a, b) => vec![a, b],
                Seg::Cubic(a, b, c) => vec![a, b, c],
            }))
        })
    }

    pub(crate) fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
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
    pub(crate) fn embolden(&self, strength: f64) -> Path {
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
pub(crate) struct Outline<'a> {
    pub path: &'a mut Path,
    pub transform: &'a dyn Fn(f32, f32) -> P,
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

pub(crate) fn rasterize(path: &Path) -> Option<Mask> {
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
pub(crate) fn blur_mask(mask: &Mask, sigma: f64) -> Mask {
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
