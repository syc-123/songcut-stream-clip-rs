//! Pillow's ImageDraw on RGBA and greyscale images, ported from Draw.c and ImageDraw.py so the
//! still layers come out pixel for pixel like the Python studio's.
//!
//! Like `ImageDraw.Draw(rgba_image)` (also with mode "RGBA": that only blends on RGB images),
//! drawing replaces pixels, alpha included; it does not blend. Shapes are not anti-aliased.

// The private functions keep Draw.c's signatures, so they can be compared line by line.
#![allow(clippy::too_many_arguments)]

use crate::image::{Gray, Image};
use crate::text::Font;

/// Something Pillow can draw on: RGBA images take `[u8; 4]` ink, greyscale images `u8`.
pub trait Canvas {
    type Ink: Copy + PartialEq;
    /// Pillow's default ink (`draw_ink(-1)`): white on RGBA, 0 on greyscale.
    const DEFAULT_INK: Self::Ink;
    fn size(&self) -> (i32, i32);
    /// Set one pixel (inside the image).
    fn put(&mut self, x: i32, y: i32, ink: Self::Ink);
    /// Paste.c fill_mask_L: blend `ink` through a coverage mask (one pixel of each).
    fn blend(&mut self, x: i32, y: i32, coverage: u8, ink: Self::Ink);
}

/// Pillow BLEND(mask, in1, in2) = DIV255(in1 * (255 - mask) + in2 * mask).
fn blend_channel(mask: u32, background: u32, ink: u32) -> u8 {
    let tmp = background * (255 - mask) + ink * mask + 128;
    (((tmp >> 8) + tmp) >> 8) as u8
}

impl Canvas for Image {
    type Ink = [u8; 4];
    const DEFAULT_INK: [u8; 4] = [255; 4];
    fn size(&self) -> (i32, i32) {
        (self.width as i32, self.height as i32)
    }
    fn put(&mut self, x: i32, y: i32, ink: [u8; 4]) {
        let index = (y as usize * self.width as usize + x as usize) * 4;
        self.data[index..index + 4].copy_from_slice(&ink);
    }
    fn blend(&mut self, x: i32, y: i32, coverage: u8, ink: [u8; 4]) {
        let index = (y as usize * self.width as usize + x as usize) * 4;
        let pixel = &mut self.data[index..index + 4];
        for channel in 0..4 {
            let mut mask = u32::from(coverage);
            // A clear pixel takes the ink colour whole (integer division in Pillow: the factor
            // is 0 only when the pixel's alpha is 0). Alpha itself blends normally.
            if channel != 3 && mask != 0 && pixel[3] == 0 {
                mask = 255;
            }
            pixel[channel] = blend_channel(mask, u32::from(pixel[channel]), u32::from(ink[channel]));
        }
    }
}

impl Canvas for Gray {
    type Ink = u8;
    const DEFAULT_INK: u8 = 0;
    fn size(&self) -> (i32, i32) {
        (self.width as i32, self.height as i32)
    }
    fn put(&mut self, x: i32, y: i32, ink: u8) {
        self.data[y as usize * self.width as usize + x as usize] = ink;
    }
    fn blend(&mut self, x: i32, y: i32, coverage: u8, ink: u8) {
        let index = y as usize * self.width as usize + x as usize;
        self.data[index] = blend_channel(u32::from(coverage), u32::from(self.data[index]), u32::from(ink));
    }
}

// ---------------------------------------------------------------- primitives (Draw.c) ----

/// ROUND_UP: halves away from zero (on doubles).
fn round_up(value: f64) -> i32 {
    if value >= 0.0 {
        (value + 0.5).floor() as i32
    } else {
        -((value.abs() + 0.5).floor() as i32)
    }
}

/// ROUND_DOWN: halves towards zero (on doubles).
fn round_down(value: f64) -> i32 {
    if value >= 0.0 {
        (value - 0.5).ceil() as i32
    } else {
        -((value.abs() - 0.5).ceil() as i32)
    }
}

/// ROUND_UP / ROUND_DOWN on a C float: `f + 0.5F` is computed in single precision.
fn round_up_f32(value: f32) -> i32 {
    if value >= 0.0 {
        f64::from(value + 0.5).floor() as i32
    } else {
        -(f64::from(value.abs() + 0.5).floor() as i32)
    }
}

fn round_down_f32(value: f32) -> i32 {
    if value >= 0.0 {
        f64::from(value - 0.5).ceil() as i32
    } else {
        -(f64::from(value.abs() - 0.5).ceil() as i32)
    }
}

fn point<C: Canvas>(canvas: &mut C, x: i32, y: i32, ink: C::Ink) {
    let (width, height) = canvas.size();
    if x >= 0 && x < width && y >= 0 && y < height {
        canvas.put(x, y, ink);
    }
}

fn hline<C: Canvas>(canvas: &mut C, mut x0: i32, y0: i32, mut x1: i32, ink: C::Ink) {
    let (width, height) = canvas.size();
    if y0 < 0 || y0 >= height {
        return;
    }
    if x0 < 0 {
        x0 = 0;
    } else if x0 >= width {
        return;
    }
    if x1 < 0 {
        return;
    } else if x1 >= width {
        x1 = width - 1;
    }
    for x in x0..=x1 {
        canvas.put(x, y0, ink);
    }
}

/// Bresenham line without its end point (line8 / line32).
fn line<C: Canvas>(canvas: &mut C, mut x0: i32, mut y0: i32, x1: i32, y1: i32, ink: C::Ink) {
    let (mut dx, xs) = if x1 - x0 < 0 { (x0 - x1, -1) } else { (x1 - x0, 1) };
    let (mut dy, ys) = if y1 - y0 < 0 { (y0 - y1, -1) } else { (y1 - y0, 1) };
    if dx == 0 {
        for _ in 0..dy {
            point(canvas, x0, y0, ink);
            y0 += ys;
        }
    } else if dy == 0 {
        for _ in 0..dx {
            point(canvas, x0, y0, ink);
            x0 += xs;
        }
    } else if dx > dy {
        let n = dx;
        dy += dy;
        let mut e = dy - dx;
        dx += dx;
        for _ in 0..n {
            point(canvas, x0, y0, ink);
            if e >= 0 {
                y0 += ys;
                e -= dx;
            }
            e += dy;
            x0 += xs;
        }
    } else {
        let n = dy;
        dx += dx;
        let mut e = dx - dy;
        dy += dy;
        for _ in 0..n {
            point(canvas, x0, y0, ink);
            if e >= 0 {
                x0 += xs;
                e -= dy;
            }
            e += dx;
            y0 += ys;
        }
    }
}

/// Polygon edge (Draw.c Edge; `dx` is a C float).
#[derive(Clone, Copy, Debug)]
struct Edge {
    x0: i32,
    y0: i32,
    xmin: i32,
    ymin: i32,
    xmax: i32,
    ymax: i32,
    dx: f32,
}

fn edge(x0: i32, y0: i32, x1: i32, y1: i32) -> Edge {
    let dx = if y0 == y1 { 0.0 } else { (x1 - x0) as f32 / (y1 - y0) as f32 };
    Edge { x0, y0, xmin: x0.min(x1), xmax: x0.max(x1), ymin: y0.min(y1), ymax: y0.max(y1), dx }
}

impl Edge {
    fn x_at(&self, y: i32) -> f32 {
        (y - self.y0) as f32 * self.dx + self.x0 as f32
    }
}

/// Scan-line polygon filler (polygon_generic, non-blending path).
fn polygon_generic<C: Canvas>(canvas: &mut C, edges: &[Edge], ink: C::Ink) {
    if edges.is_empty() {
        return;
    }
    let (_, height) = canvas.size();
    let mut ymin = height - 1;
    let mut ymax = 0;
    let mut table: Vec<&Edge> = Vec::new();
    for edge in edges {
        ymin = ymin.min(edge.ymin);
        ymax = ymax.max(edge.ymax);
        if edge.ymin == edge.ymax {
            hline(canvas, edge.xmin, edge.ymin, edge.xmax, ink);
            continue;
        }
        table.push(edge);
    }
    ymin = ymin.max(0);
    ymax = ymax.min(height);
    let mut xx: Vec<f32> = Vec::with_capacity(table.len() * 2);
    let mut y = ymin;
    while y <= ymax {
        xx.clear();
        for (i, current) in table.iter().enumerate() {
            if y < current.ymin || y > current.ymax {
                continue;
            }
            xx.push(current.x_at(y));
            if y == current.ymax && y < ymax {
                // Needed to draw consistent polygons.
                xx.push(xx[xx.len() - 1]);
            } else if (y == current.ymin || y == current.ymax) && current.dx != 0.0 {
                // Connect discontiguous corners.
                for other in &table[..i] {
                    if (y != other.ymin && y != other.ymax) || other.dx == 0.0 {
                        continue;
                    }
                    let last = xx.len() - 1;
                    if xx[last].round() != other.x_at(y).round() {
                        continue;
                    }
                    let offset = if y == current.ymax { -1 } else { 1 };
                    let adjacent = current.x_at(y + offset);
                    if y + offset >= other.ymin && y + offset <= other.ymax {
                        let adjacent_other = other.x_at(y + offset);
                        if xx[last] > adjacent + 1.0 && xx[last] > adjacent_other + 1.0 {
                            xx[last] = adjacent.max(adjacent_other).round() + 1.0;
                        } else if xx[last] < adjacent - 1.0 && xx[last] < adjacent_other - 1.0 {
                            xx[last] = adjacent.min(adjacent_other).round() - 1.0;
                        }
                        break;
                    }
                }
            }
        }
        xx.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut i = 1;
        while i < xx.len() {
            hline(canvas, round_up_f32(xx[i - 1]), y, round_down_f32(xx[i]), ink);
            i += 2;
        }
        y += 1;
    }
}

/// ImagingDrawWideLine: a thick segment as a 4-sided polygon.
fn wide_line<C: Canvas>(canvas: &mut C, x0: i32, y0: i32, x1: i32, y1: i32, ink: C::Ink, width: i32) {
    let (dx, dy) = (x1 - x0, y1 - y0);
    if dx == 0 && dy == 0 {
        point(canvas, x0, y0, ink);
        return;
    }
    let big = f64::from(dx).hypot(f64::from(dy));
    let small = f64::from(width - 1) / 2.0;
    let ratio_max = f64::from(round_up(small)) / big;
    let ratio_min = f64::from(round_down(small)) / big;
    let dxmin = round_down(ratio_min * f64::from(dy));
    let dxmax = round_down(ratio_max * f64::from(dy));
    let dymin = round_down(ratio_min * f64::from(dx));
    let dymax = round_down(ratio_max * f64::from(dx));
    let v = [(x0 - dxmin, y0 + dymax), (x1 - dxmin, y1 + dymax), (x1 + dxmax, y1 - dymin), (x0 + dxmax, y0 - dymin)];
    let edges = [
        edge(v[0].0, v[0].1, v[1].0, v[1].1),
        edge(v[1].0, v[1].1, v[2].0, v[2].1),
        edge(v[2].0, v[2].1, v[3].0, v[3].1),
        edge(v[3].0, v[3].1, v[0].0, v[0].1),
    ];
    polygon_generic(canvas, &edges, ink);
}

/// ImagingDrawRectangle.
fn draw_rectangle<C: Canvas>(
    canvas: &mut C,
    x0: i32,
    mut y0: i32,
    x1: i32,
    mut y1: i32,
    ink: C::Ink,
    fill: bool,
    width: i32,
) {
    let (_, height) = canvas.size();
    if y0 > y1 {
        std::mem::swap(&mut y0, &mut y1);
    }
    if fill {
        if y0 < 0 {
            y0 = 0;
        } else if y0 >= height {
            return;
        }
        if y1 < 0 {
            return;
        } else if y1 > height {
            y1 = height;
        }
        for y in y0..=y1 {
            hline(canvas, x0, y, x1, ink);
        }
    } else {
        let width = if width == 0 { 1 } else { width };
        for i in 0..width {
            hline(canvas, x0, y0 + i, x1, ink);
            hline(canvas, x0, y1 - i, x1, ink);
            line(canvas, x1 - i, y0 + width, x1 - i, y1 - width + 1, ink);
            line(canvas, x0 + i, y0 + width, x0 + i, y1 - width + 1, ink);
        }
    }
}

/// ImagingDrawPolygon, filled.
fn draw_polygon_fill<C: Canvas>(canvas: &mut C, xy: &[(i32, i32)], ink: C::Ink) {
    let count = xy.len();
    if count == 0 {
        return;
    }
    let mut edges: Vec<Edge> = Vec::with_capacity(count);
    let mut i = 0;
    while i + 1 < count {
        let ((x0, y0), (x1, y1)) = (xy[i], xy[i + 1]);
        if y0 == y1 && i != 0 && y0 == xy[i - 1].1 {
            // A horizontal line right after another horizontal line.
            let previous_x = xy[i - 1].0;
            if let Some(last) = edges.last_mut() {
                if x1 > x0 && x0 > previous_x {
                    last.xmax = x1;
                    i += 1;
                    continue;
                } else if x1 < x0 && x0 < previous_x {
                    last.xmin = x1;
                    i += 1;
                    continue;
                }
            }
        }
        edges.push(edge(x0, y0, x1, y1));
        i += 1;
    }
    if xy[i] != xy[0] {
        edges.push(edge(xy[i].0, xy[i].1, xy[0].0, xy[0].1));
    }
    polygon_generic(canvas, &edges, ink);
}

// ---------------------------------------------------------------- ellipses (Draw.c) ----

struct Quarter {
    cx: i32,
    cy: i32,
    ex: i32,
    ey: i32,
    a2: i64,
    b2: i64,
    a2b2: i64,
    finished: bool,
}

impl Quarter {
    fn new(a: i32, b: i32) -> Quarter {
        if a < 0 || b < 0 {
            return Quarter { cx: 0, cy: 0, ex: 0, ey: 0, a2: 0, b2: 0, a2b2: 0, finished: true };
        }
        let (a2, b2) = (i64::from(a) * i64::from(a), i64::from(b) * i64::from(b));
        Quarter { cx: a, cy: b % 2, ex: a % 2, ey: b, a2, b2, a2b2: a2 * b2, finished: false }
    }

    fn delta(&self, x: i64, y: i64) -> i64 {
        (self.a2 * y * y + self.b2 * x * x - self.a2b2).abs()
    }

    fn next(&mut self) -> Option<(i32, i32)> {
        if self.finished {
            return None;
        }
        let result = (self.cx, self.cy);
        if self.cx == self.ex && self.cy == self.ey {
            self.finished = true;
        } else {
            let mut nx = self.cx;
            let mut ny = self.cy + 2;
            let mut ndelta = self.delta(i64::from(nx), i64::from(ny));
            if nx > 1 {
                let newdelta = self.delta(i64::from(self.cx - 2), i64::from(self.cy + 2));
                if ndelta > newdelta {
                    nx = self.cx - 2;
                    ny = self.cy + 2;
                    ndelta = newdelta;
                }
                let newdelta = self.delta(i64::from(self.cx - 2), i64::from(self.cy));
                if ndelta > newdelta {
                    nx = self.cx - 2;
                    ny = self.cy;
                }
            }
            self.cx = nx;
            self.cy = ny;
        }
        Some(result)
    }
}

struct EllipseState {
    outer: Quarter,
    inner: Quarter,
    py: i32,
    pl: i32,
    pr: i32,
    buffer: Vec<(i32, i32, i32)>,
    finished: bool,
    leftmost: i32,
}

impl EllipseState {
    fn new(a: i32, b: i32, w: i32) -> EllipseState {
        let mut outer = Quarter::new(a, b);
        let leftmost = a % 2;
        let first = if w < 1 { None } else { outer.next() };
        match first {
            None => EllipseState {
                outer,
                inner: Quarter::new(-1, -1),
                py: 0,
                pl: 0,
                pr: 0,
                buffer: Vec::new(),
                finished: true,
                leftmost,
            },
            Some((pr, py)) => EllipseState {
                outer,
                inner: Quarter::new(a - 2 * (w - 1), b - 2 * (w - 1)),
                py,
                pl: leftmost,
                pr,
                buffer: Vec::new(),
                finished: false,
                leftmost,
            },
        }
    }

    /// Next horizontal segment (x0, y, x1) on the doubled grid.
    fn next(&mut self) -> Option<(i32, i32, i32)> {
        if self.buffer.is_empty() {
            if self.finished {
                return None;
            }
            let y = self.py;
            let mut l = self.pl;
            let r = self.pr;
            let mut next;
            loop {
                next = self.outer.next();
                match next {
                    Some((_, cy)) if cy <= y => continue,
                    _ => break,
                }
            }
            match next {
                None => self.finished = true,
                Some((cx, cy)) => {
                    self.pr = cx;
                    self.py = cy;
                }
            }
            let mut inner_next;
            loop {
                inner_next = self.inner.next();
                match inner_next {
                    Some((cx, cy)) if cy <= y => l = cx,
                    _ => break,
                }
            }
            self.pl = inner_next.map_or(self.leftmost, |(cx, _)| cx);
            if (l > 0 || l < r) && y > 0 {
                self.buffer.push((if l == 0 { 2 } else { l }, y, r));
            }
            if y > 0 {
                self.buffer.push((-r, y, -l));
            }
            if l > 0 || l < r {
                self.buffer.push((if l == 0 { 2 } else { l }, -y, r));
            }
            self.buffer.push((-r, -y, -l));
        }
        self.buffer.pop()
    }
}

#[derive(Clone, Debug)]
enum Clip {
    And(Box<Clip>, Box<Clip>),
    Or(Box<Clip>, Box<Clip>),
    /// Half-plane a*x + b*y + c > 0.
    Half(f64, f64, f64),
}

impl Clip {
    fn transpose(&mut self) {
        match self {
            Clip::Half(a, b, _) => std::mem::swap(a, b),
            Clip::And(l, r) | Clip::Or(l, r) => {
                l.transpose();
                r.transpose();
            }
        }
    }
}

/// clip_tree_do_clip: sorted (x, +1 open / -1 close) events of the clipped segment.
fn do_clip(root: Option<&Clip>, mut x0: i32, y: i32, mut x1: i32) -> Vec<(i32, i8)> {
    let Some(root) = root else { return vec![(x0, 1), (x1, -1)] };
    match root {
        Clip::Half(a, b, c) => {
            let eps = 1e-9;
            let (a, b, c) = (*a, *b, *c);
            let y = f64::from(y);
            if a.abs() < eps {
                if b * y + c < -eps {
                    x0 = 1;
                    x1 = 0;
                }
            } else {
                let ix = -(b * y + c) / a;
                if a * f64::from(x0) + b * y + c < eps {
                    x0 = f64::from(x0).max(ix).round() as i32;
                }
                if a * f64::from(x1) + b * y + c < eps {
                    x1 = f64::from(x1).min(ix).round() as i32;
                }
            }
            if x0 <= x1 {
                vec![(x0, 1), (x1, -1)]
            } else {
                Vec::new()
            }
        }
        Clip::And(left, right) | Clip::Or(left, right) => {
            let is_or = matches!(root, Clip::Or(..));
            let l1 = do_clip(Some(left), x0, y, x1);
            let l2 = do_clip(Some(right), x0, y, x1);
            let (mut i1, mut i2) = (0, 0);
            let (mut k1, mut k2) = (0i32, 0i32);
            let mut out: Vec<(i32, i8)> = Vec::new();
            while i1 < l1.len() || i2 < l2.len() {
                let take_first = i2 >= l2.len()
                    || (i1 < l1.len() && (l1[i1].0 < l2[i2].0 || (l1[i1].0 == l2[i2].0 && l1[i1].1 > l2[i2].1)));
                let t = if take_first {
                    let t = l1[i1];
                    k1 += i32::from(t.1);
                    i1 += 1;
                    t
                } else {
                    let t = l2[i2];
                    k2 += i32::from(t.1);
                    i2 += 1;
                    t
                };
                let tail = out.last().map(|event| event.1);
                let keep = if is_or {
                    (t.1 == 1 && (tail.is_none() || tail == Some(-1))) || (t.1 == -1 && k1 == 0 && k2 == 0)
                } else {
                    (t.1 == 1 && (tail.is_none() || tail == Some(-1)) && k1 > 0 && k2 > 0)
                        || (t.1 == -1 && tail == Some(1) && (k1 == 0 || k2 == 0))
                };
                if keep {
                    out.push(t);
                }
            }
            out
        }
    }
}

/// normalize_angles on C floats: 0 <= al < 360, al <= ar <= al + 360.
fn normalize_angles(al: &mut f32, ar: &mut f32) {
    if *ar - *al >= 360.0 {
        *al = 0.0;
        *ar = 360.0;
    } else {
        let start = if *al < 0.0 { 360.0 - (-f64::from(*al)) % 360.0 } else { f64::from(*al) };
        *al = (start % 360.0) as f32;
        let span = if *ar < *al { 360.0 - (f64::from(*al) - f64::from(*ar)) % 360.0 } else { f64::from(*ar - *al) };
        *ar = (f64::from(*al) + span % 360.0) as f32;
    }
}

struct ClipEllipse {
    ellipse: EllipseState,
    root: Option<Clip>,
}

fn clip_half(a: f64, b: f64, c: f64) -> Box<Clip> {
    Box::new(Clip::Half(a, b, c))
}

/// arc_init: an arc with caps orthogonal to the ellipse curve.
fn arc_init(a: i32, b: i32, w: i32, mut al: f32, mut ar: f32) -> ClipEllipse {
    if a < b {
        let mut transposed = arc_init(b, a, w, 90.0 - ar, 90.0 - al);
        let ellipse = EllipseState::new(a, b, w);
        if let Some(root) = &mut transposed.root {
            root.transpose();
        }
        return ClipEllipse { ellipse, root: transposed.root };
    }
    let ellipse = EllipseState::new(a, b, w);
    normalize_angles(&mut al, &mut ar);
    if ar == al + 360.0 {
        return ClipEllipse { ellipse, root: None };
    }
    let (fa, fb) = (f64::from(a), f64::from(b));
    let (al64, ar64) = (f64::from(al), f64::from(ar));
    let pi = std::f64::consts::PI;
    let lc = clip_half(
        -fa * (al64 * pi / 180.0).sin(),
        fb * (al64 * pi / 180.0).cos(),
        (fa * fa - fb * fb) * (al64 * pi / 90.0).sin() / 2.0,
    );
    let rc = clip_half(
        fa * (ar64 * pi / 180.0).sin(),
        -fb * (ar64 * pi / 180.0).cos(),
        (fb * fb - fa * fa) * (ar64 * pi / 90.0).sin() / 2.0,
    );
    let half_turns = |angle: f32| (angle / 180.0) as i32;
    let root = if al64 % 180.0 == 0.0 || ar64 % 180.0 == 0.0 {
        if ar - al < 180.0 {
            Clip::And(lc, rc)
        } else {
            Clip::Or(lc, rc)
        }
    } else if (half_turns(al) + half_turns(ar)) % 2 == 1 {
        let left_side = clip_half(0.0, if half_turns(al) % 2 == 0 { 1.0 } else { -1.0 }, 0.0);
        let right_side = clip_half(0.0, if half_turns(ar) % 2 == 0 { 1.0 } else { -1.0 }, 0.0);
        Clip::Or(Box::new(Clip::And(left_side, lc)), Box::new(Clip::And(right_side, rc)))
    } else {
        let inner = if ar - al < 180.0 { Clip::And(lc, rc) } else { Clip::Or(lc, rc) };
        let side = clip_half(0.0, if !(180.0..=540.0).contains(&ar) { 1.0 } else { -1.0 }, 0.0);
        if ar - al < 180.0 {
            Clip::And(Box::new(inner), side)
        } else {
            Clip::Or(Box::new(inner), side)
        }
    };
    ClipEllipse { ellipse, root: Some(root) }
}

/// pie_init: a pie (filled sector).
fn pie_init(a: i32, b: i32, w: i32, al: f32, ar: f32) -> ClipEllipse {
    let ellipse = EllipseState::new(a, b, w);
    let pi = std::f64::consts::PI;
    let (fa, fb) = (f64::from(a), f64::from(b));
    let xl = fa * (f64::from(al) * pi / 180.0).cos();
    let xr = fa * (f64::from(ar) * pi / 180.0).cos();
    let yl = fb * (f64::from(al) * pi / 180.0).sin();
    let yr = fb * (f64::from(ar) * pi / 180.0).sin();
    let lc = clip_half(-yl, xl, 0.0);
    let rc = clip_half(yr, -xr, 0.0);
    let mut root = if ar - al < 180.0 { Clip::And(lc, rc) } else { Clip::Or(lc, rc) };
    if ar - al < 90.0 {
        // One more half-plane to avoid spikes.
        root = Clip::And(Box::new(root), clip_half((xl + xr) / 2.0, (yl + yr) / 2.0, 0.0));
    }
    ClipEllipse { ellipse, root: Some(root) }
}

fn draw_clip_ellipse<C: Canvas>(
    canvas: &mut C,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    ink: C::Ink,
    mut state: ClipEllipse,
) {
    let (a, b) = (x1 - x0, y1 - y0);
    while let Some((sx0, sy, sx1)) = state.ellipse.next() {
        let events = do_clip(state.root.as_ref(), sx0, sy, sx1);
        for pair in events.chunks(2) {
            if let [(start, _), (end, _)] = pair {
                hline(canvas, x0 + (start + a) / 2, y0 + (sy + b) / 2, x0 + (end + a) / 2, ink);
            }
        }
    }
}

/// ellipseNew.
fn draw_ellipse<C: Canvas>(canvas: &mut C, x0: i32, y0: i32, x1: i32, y1: i32, ink: C::Ink, fill: bool, width: i32) {
    let (a, b) = (x1 - x0, y1 - y0);
    if a < 0 || b < 0 {
        return;
    }
    let width = if fill { a + b } else { width };
    let mut state = EllipseState::new(a, b, width);
    while let Some((sx0, sy, sx1)) = state.next() {
        hline(canvas, x0 + (sx0 + a) / 2, y0 + (sy + b) / 2, x0 + (sx1 + a) / 2, ink);
    }
}

/// ImagingDrawArc.
fn draw_arc<C: Canvas>(
    canvas: &mut C,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    mut start: f32,
    mut end: f32,
    ink: C::Ink,
    width: i32,
) {
    normalize_angles(&mut start, &mut end);
    if start + 360.0 == end {
        draw_ellipse(canvas, x0, y0, x1, y1, ink, false, width);
        return;
    }
    if start == end {
        return;
    }
    let (a, b) = (x1 - x0, y1 - y0);
    if a < 0 || b < 0 {
        return;
    }
    draw_clip_ellipse(canvas, x0, y0, x1, y1, ink, arc_init(a, b, width, start, end));
}

/// ImagingDrawPieslice, filled.
fn draw_pieslice_fill<C: Canvas>(
    canvas: &mut C,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    mut start: f32,
    mut end: f32,
    ink: C::Ink,
) {
    normalize_angles(&mut start, &mut end);
    if start + 360.0 == end {
        draw_ellipse(canvas, x0, y0, x1, y1, ink, true, 0);
        return;
    }
    if start == end {
        return;
    }
    let (a, b) = (x1 - x0, y1 - y0);
    if a < 0 || b < 0 {
        return;
    }
    draw_clip_ellipse(canvas, x0, y0, x1, y1, ink, pie_init(a, b, x1 + y1 - x0 - y0, start, end));
}

// ---------------------------------------------------------------- ImageDraw.py API ----

/// ImageDraw._getink(outline, fill): with neither, the outline gets the default ink.
fn inks<I: Copy>(fill: Option<I>, outline: Option<I>, white: I) -> (Option<I>, Option<I>) {
    if fill.is_none() && outline.is_none() {
        (None, Some(white))
    } else {
        (fill, outline)
    }
}

/// Python `(int)` of a coordinate: truncation towards zero.
fn coord(value: f64) -> i32 {
    value as i32
}

/// ImageDraw.Draw: the drawing calls the studio uses, with Pillow's argument rules.
pub struct Draw<'a, C: Canvas> {
    pub canvas: &'a mut C,
}

impl<'a, C: Canvas> Draw<'a, C> {
    pub fn new(canvas: &'a mut C) -> Draw<'a, C> {
        Draw { canvas }
    }

    pub fn point(&mut self, x: f64, y: f64, ink: C::Ink) {
        point(self.canvas, coord(x), coord(y), ink);
    }

    /// `draw.rectangle(xy, fill, outline, width)`.
    pub fn rectangle(&mut self, xy: [f64; 4], fill: Option<C::Ink>, outline: Option<C::Ink>, width: i32) {
        if xy[2] < xy[0] || xy[3] < xy[1] {
            return; // Pillow raises ValueError
        }
        let [x0, y0, x1, y1] = xy.map(coord);
        let (fill, outline) = inks(fill, outline, C::DEFAULT_INK);
        if let Some(fill) = fill {
            draw_rectangle(self.canvas, x0, y0, x1, y1, fill, true, 0);
        }
        if let Some(outline) = outline.filter(|ink| Some(*ink) != fill && width != 0) {
            draw_rectangle(self.canvas, x0, y0, x1, y1, outline, false, width);
        }
    }

    /// `draw.ellipse(xy, fill, outline, width)`.
    pub fn ellipse(&mut self, xy: [f64; 4], fill: Option<C::Ink>, outline: Option<C::Ink>, width: i32) {
        if xy[2] < xy[0] || xy[3] < xy[1] {
            return; // Pillow raises ValueError
        }
        let [x0, y0, x1, y1] = xy.map(coord);
        let (fill, outline) = inks(fill, outline, C::DEFAULT_INK);
        if let Some(fill) = fill {
            draw_ellipse(self.canvas, x0, y0, x1, y1, fill, true, 0);
        }
        if let Some(outline) = outline.filter(|ink| Some(*ink) != fill && width != 0) {
            draw_ellipse(self.canvas, x0, y0, x1, y1, outline, false, width);
        }
    }

    /// `draw.pieslice(xy, start, end, fill)` (filled only; outlines are not used).
    pub fn pieslice(&mut self, xy: [f64; 4], start: f64, end: f64, fill: C::Ink) {
        if xy[2] < xy[0] || xy[3] < xy[1] {
            return;
        }
        let [x0, y0, x1, y1] = xy.map(coord);
        draw_pieslice_fill(self.canvas, x0, y0, x1, y1, start as f32, end as f32, fill);
    }

    /// `draw.arc(xy, start, end, fill, width)`.
    pub fn arc(&mut self, xy: [f64; 4], start: f64, end: f64, ink: C::Ink, width: i32) {
        if xy[2] < xy[0] || xy[3] < xy[1] {
            return;
        }
        let [x0, y0, x1, y1] = xy.map(coord);
        draw_arc(self.canvas, x0, y0, x1, y1, start as f32, end as f32, ink, width);
    }

    /// `draw.polygon(xy, fill)` (outlines are not used by the studio).
    pub fn polygon(&mut self, points: &[(f64, f64)], fill: C::Ink) {
        if points.len() < 2 {
            return;
        }
        let points: Vec<(i32, i32)> = points.iter().map(|&(x, y)| (coord(x), coord(y))).collect();
        draw_polygon_fill(self.canvas, &points, fill);
    }

    /// `draw.line(xy, fill, width, joint)`; `curve` adds round joints like Pillow.
    pub fn line(&mut self, points: &[(f64, f64)], ink: C::Ink, width: i32, curve: bool) {
        if width == 0 {
            return;
        }
        let ints: Vec<(i32, i32)> = points.iter().map(|&(x, y)| (coord(x), coord(y))).collect();
        if width == 1 {
            for pair in ints.windows(2) {
                line(self.canvas, pair[0].0, pair[0].1, pair[1].0, pair[1].1, ink);
            }
            if let Some(last) = ints.get(1..).and_then(|rest| rest.last()) {
                point(self.canvas, last.0, last.1, ink);
            }
        } else {
            for pair in ints.windows(2) {
                wide_line(self.canvas, pair[0].0, pair[0].1, pair[1].0, pair[1].1, ink, width);
            }
        }
        if !(curve && width > 4) {
            return;
        }
        let width_f = f64::from(width);
        for i in 1..points.len().saturating_sub(1) {
            let point_i = points[i];
            let angle = |start: (f64, f64), end: (f64, f64)| {
                (end.0 - start.0).atan2(start.1 - end.1).to_degrees().rem_euclid(360.0)
            };
            let angles = [angle(points[i - 1], point_i), angle(point_i, points[i + 1])];
            if angles[0] == angles[1] {
                continue;
            }
            let coord_at_angle = |coord: (f64, f64), angle: f64| {
                let angle = angle - 90.0;
                let distance = width_f / 2.0 - 1.0;
                let shift = |p: f64, d: f64| p + if d > 0.0 { d.floor() } else { d.ceil() };
                (
                    shift(coord.0, distance * angle.to_radians().cos()),
                    shift(coord.1, distance * angle.to_radians().sin()),
                )
            };
            let flipped = (angles[1] > angles[0] && angles[1] - 180.0 > angles[0])
                || (angles[1] < angles[0] && angles[1] + 180.0 > angles[0]);
            let coords = [
                point_i.0 - width_f / 2.0 + 1.0,
                point_i.1 - width_f / 2.0 + 1.0,
                point_i.0 + width_f / 2.0 - 1.0,
                point_i.1 + width_f / 2.0 - 1.0,
            ];
            let (start, end) =
                if flipped { (angles[1] + 90.0, angles[0] + 90.0) } else { (angles[0] - 90.0, angles[1] - 90.0) };
            self.pieslice(coords, start - 90.0, end - 90.0, ink);
            if width > 8 {
                // Cover potential gaps between the line and the joint.
                let turn = if flipped { 90.0 } else { -90.0 };
                let gap =
                    [coord_at_angle(point_i, angles[0] + turn), point_i, coord_at_angle(point_i, angles[1] + turn)];
                self.line(&gap, ink, 3, false);
            }
        }
    }

    /// ImagingFill2 with an "L" mask: blend `ink` through `mask` placed at (x, y).
    pub fn bitmap(&mut self, x: i32, y: i32, mask: &Gray, ink: C::Ink) {
        let (width, height) = self.canvas.size();
        for row in 0..mask.height as i32 {
            let target_y = y + row;
            if target_y < 0 || target_y >= height {
                continue;
            }
            for column in 0..mask.width as i32 {
                let target_x = x + column;
                if target_x < 0 || target_x >= width {
                    continue;
                }
                self.canvas.blend(target_x, target_y, mask.pixel(column as u32, row as u32), ink);
            }
        }
    }

    /// `draw.text(xy, text, fill, font, anchor)` with Pillow's default spacing (4) and left
    /// alignment. Multi-line text with a top / bottom anchor is refused, like Pillow.
    pub fn text(&mut self, xy: (f64, f64), text: &str, font: &Font, ink: C::Ink, anchor: &str) {
        let lines: Vec<&str> = text.split('\n').collect();
        let anchor_chars: Vec<char> = anchor.chars().collect();
        if anchor_chars.len() != 2 {
            return;
        }
        let mut parts: Vec<(f64, f64, &str)> = Vec::new();
        if lines.len() == 1 {
            parts.push((xy.0, xy.1, lines[0]));
        } else {
            if matches!(anchor_chars[1], 't' | 'b') {
                return; // Pillow: "anchor not supported for multiline text"
            }
            let Some((_, _, _, bottom)) = font.bbox("A") else { return };
            let spacing = bottom as f64 + 4.0;
            let widths: Vec<f64> = lines.iter().map(|line| font.length(line)).collect();
            let max_width = widths.iter().copied().fold(0.0, f64::max);
            let mut top = xy.1;
            if anchor_chars[1] == 'm' {
                top -= (lines.len() - 1) as f64 * spacing / 2.0;
            } else if anchor_chars[1] == 'd' {
                top -= (lines.len() - 1) as f64 * spacing;
            }
            for (line, width) in lines.iter().zip(&widths) {
                let difference = max_width - width;
                let mut left = xy.0;
                if anchor_chars[0] == 'm' {
                    left -= difference / 2.0;
                } else if anchor_chars[0] == 'r' {
                    left -= difference;
                }
                parts.push((left, top, line));
                top += spacing;
            }
        }
        for (x, y, line) in parts {
            let start = (x.fract(), y.fract());
            let Some((mask, offset)) = font.render(line, anchor, start) else { continue };
            self.bitmap(x.trunc() as i32 + offset.0, y.trunc() as i32 + offset.1, &mask, ink);
        }
    }

    /// `draw.rounded_rectangle(xy, radius, fill, outline, width)` (all four corners).
    pub fn rounded_rectangle(
        &mut self,
        xy: [f64; 4],
        radius: f64,
        fill: Option<C::Ink>,
        outline: Option<C::Ink>,
        width: i32,
    ) {
        let (fill, outline) = inks(fill, outline, C::DEFAULT_INK);
        let [fx0, fy0, fx1, fy1] = xy;
        if fx1 < fx0 || fy1 < fy0 {
            return; // Pillow raises ValueError
        }
        let mut d = (fx1 - fx0).min(fy1 - fy0).min(radius * 2.0);
        let [x0, y0, x1, y1] = xy.map(|value| value.round_ties_even());
        let full_x = d >= x1 - x0 - 1.0;
        if full_x {
            d = x1 - x0;
        }
        let full_y = d >= y1 - y0 - 1.0;
        if full_y {
            d = y1 - y0;
        }
        if full_x && full_y {
            self.ellipse(xy, fill, outline, width);
            return;
        }
        if d == 0.0 {
            self.rectangle(xy, fill, outline, width);
            return;
        }
        let r = (d / 2.0).floor();
        let parts: Vec<([f64; 4], f64, f64)> = if full_x {
            vec![([x0, y0, x0 + d, y0 + d], 180.0, 360.0), ([x0, y1 - d, x0 + d, y1], 0.0, 180.0)]
        } else if full_y {
            vec![([x0, y0, x0 + d, y0 + d], 90.0, 270.0), ([x1 - d, y0, x1, y0 + d], 270.0, 90.0)]
        } else {
            vec![
                ([x0, y0, x0 + d, y0 + d], 180.0, 270.0),
                ([x1 - d, y0, x1, y0 + d], 270.0, 360.0),
                ([x1 - d, y1 - d, x1, y1], 0.0, 90.0),
                ([x0, y1 - d, x0 + d, y1], 90.0, 180.0),
            ]
        };
        // The C rectangle calls take integer-valued coordinates here.
        let rect = |draw: &mut Self, coords: [f64; 4], ink: C::Ink| {
            let [a, b, c, e] = coords.map(coord);
            if c >= a && e >= b {
                draw_rectangle(draw.canvas, a, b, c, e, ink, true, 0);
            } else {
                // Pillow's C call checks the order too (ValueError); the studio never hits it.
            }
        };
        if let Some(fill) = fill {
            for (coords, start, end) in &parts {
                self.pieslice(*coords, *start, *end, fill);
            }
            if full_x {
                rect(self, [x0, y0 + r + 1.0, x1, y1 - r - 1.0], fill);
            } else if x1 - r - 1.0 >= x0 + r + 1.0 {
                rect(self, [x0 + r + 1.0, y0, x1 - r - 1.0, y1], fill);
            }
            if !full_x && !full_y {
                rect(self, [x0, y0 + r + 1.0, x0 + r, y1 - r - 1.0], fill);
                rect(self, [x1 - r, y0 + r + 1.0, x1, y1 - r - 1.0], fill);
            }
        }
        if let Some(ink) = outline.filter(|ink| Some(*ink) != fill && width != 0) {
            for (coords, start, end) in &parts {
                self.arc(*coords, *start, *end, ink, width);
            }
            let w = f64::from(width);
            if !full_x {
                rect(self, [x0 + r + 1.0, y0, x1 - r - 1.0, y0 + w - 1.0], ink);
                rect(self, [x0 + r + 1.0, y1 - w + 1.0, x1 - r - 1.0, y1], ink);
            }
            if !full_y {
                rect(self, [x0, y0 + r + 1.0, x0 + w - 1.0, y1 - r - 1.0], ink);
                rect(self, [x1 - w + 1.0, y0 + r + 1.0, x1, y1 - r - 1.0], ink);
            }
        }
    }
}
