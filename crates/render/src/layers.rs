//! Still component layers (studio/layers.py, studio/portrait.py paint, common.placeholder_art):
//! every theme element painted once on a transparent canvas, then moved / scaled by the free
//! layout. Lyrics and the moving progress come from ASS, so they are not painted here.

use serde_json::Value;
use songcut_core::themes::{center_record, hydrogen, portrait as geometry};
use songcut_core::{canvas_size, is_portrait, palette, py, theme_of, vinyl_seconds_per_turn, Layout, Palette, Rgba};

use crate::artwork::{cover_image, COVER_SIZE};
use crate::draw::Draw;
use crate::fonts;
use crate::image::{data_uri_bytes, decode_image, Filter, Gray, Image};
use crate::text::{fit_text, wrap_text, Font};

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;

type Ink = [u8; 4];

/// A Pillow colour argument: "#rrggbb" strings and RGB tuples are opaque.
fn hex(color: &str) -> Ink {
    Rgba::parse(color).unwrap_or(Rgba::rgb(0, 0, 0)).0
}

fn rgba(color: Rgba) -> Ink {
    color.0
}

/// Python `round()` to an integer.
fn round(value: f64) -> f64 {
    value.round_ties_even()
}

/// A theme font that always exists (Pillow falls back to its built-in font).
fn theme_font(name: &str, size: f64) -> Font {
    Font::theme(name, size).unwrap_or_else(|| Font::pillow_default(size))
}

fn family_font(family: &str, size: f64, bold: bool, fallback: &str) -> Font {
    Font::family(family, size, bold, fallback).unwrap_or_else(|| Font::pillow_default(size))
}

/// common.label: shorten to `width` (when given) and draw at the anchor.
fn label(
    draw: &mut Draw<Image>,
    xy: (f64, f64),
    value: &str,
    font: &Font,
    color: Ink,
    width: Option<f64>,
    anchor: &str,
) {
    let text = match width {
        // Python `if width`: a zero width draws the whole text.
        Some(width) if width != 0.0 => fit_text(value, font, width),
        _ => value.to_string(),
    };
    draw.text(xy, &text, font, color, anchor);
}

/// `project.get(key) or fallback` as text.
fn text_of(project: &Value, key: &str, fallback: &str) -> String {
    py::text_or(project.get(key), fallback).into_owned()
}

// ---------------------------------------------------------------- artwork ----

/// common.placeholder_art: the gradient-and-rings stand-in when there is no cover.
pub fn placeholder_art(theme: &str) -> Image {
    let colors = palette(if is_portrait(theme) { "vinyl-player" } else { theme });
    let (top, middle, bottom) = (colors.cover_start.0, colors.cover_middle.0, colors.cover_end.0);
    let mut art = Image::new(COVER_SIZE, COVER_SIZE);
    {
        let mut draw = Draw::new(&mut art);
        for y in 0..643 {
            let t = f64::from(y) / 642.0;
            let (left, right, fraction) =
                if t < 0.55 { (top, middle, t / 0.55) } else { (middle, bottom, (t - 0.55) / 0.45) };
            let mix = |a: u8, b: u8| round(f64::from(a) + (f64::from(b) - f64::from(a)) * fraction) as u8;
            let color = [mix(left[0], right[0]), mix(left[1], right[1]), mix(left[2], right[2]), 255];
            draw.line(&[(0.0, f64::from(y)), (642.0, f64::from(y))], color, 1, false);
        }
        for index in 0..4 {
            let radius = round(643.0 * (0.16 + f64::from(index) * 0.14));
            let (cx, cy) = (round(643.0 * 0.5), round(643.0 * 0.55));
            draw.ellipse([cx - radius, cy - radius, cx + radius, cy + radius], None, Some(rgba(colors.cover_ring)), 6);
        }
        if theme != "vinyl-player" {
            label(
                &mut draw,
                (321.0, 335.0),
                "COVER ART",
                &theme_font("english", 32.0),
                rgba(colors.cover_text),
                None,
                "ms",
            );
        }
    }
    art
}

/// The cover of a project, or the placeholder.
pub fn project_artwork(project: &Value, theme: &str) -> Image {
    let data = project.get("coverData").and_then(Value::as_str).unwrap_or("");
    cover_image(data, project.get("coverTransform")).unwrap_or_else(|| placeholder_art(theme))
}

/// hydrogen.sample_cover: background colours from the cover (32x32 BILINEAR sample).
pub fn sample_cover(project: &Value) -> Vec<String> {
    let data = project.get("coverData").and_then(Value::as_str).unwrap_or("");
    match data_uri_bytes(data).and_then(|bytes| Image::decode(&bytes)) {
        Some(image) => hydrogen::gradient_colors_from_pixels(&image.resize(32, 32, Filter::Bilinear, None).data),
        None => hydrogen::DEFAULT_GRADIENT.iter().map(|color| color.to_string()).collect(),
    }
}

pub fn display_colors(project: &Value) -> [[u8; 3]; 3] {
    hydrogen::display_colors(project, || sample_cover(project))
}

/// Cover for a width x height area: centre of the square picture, rounded corners
/// (layers.flow_cover_art radius 12, portrait.area_cover).
pub fn area_cover(artwork: &Image, width: f64, height: f64, radius: f64) -> Image {
    let (width, height) = (round(width).max(1.0) as u32, round(height).max(1.0) as u32);
    let side = width.max(height);
    let mut square = Image::filled(side, side, [23, 38, 49, 255]);
    square.alpha_composite(&artwork.resize(side, side, Filter::Lanczos, None), 0, 0);
    let (left, top) = (f64::from((side - width) / 2), f64::from((side - height) / 2));
    let mut art = square.crop(left, top, left + f64::from(width), top + f64::from(height));
    let mut mask = Gray::new(width, height);
    Draw::new(&mut mask).rounded_rectangle(
        [0.0, 0.0, f64::from(width) - 1.0, f64::from(height) - 1.0],
        radius,
        Some(255),
        None,
        1,
    );
    art.put_alpha(&mask);
    art
}

/// layers.transform_layer: move / scale the painted ink of a layer by the free layout.
pub fn transform_layer(layer: &Image, bounds: (f64, f64), transform: &songcut_core::Transform) -> Image {
    if transform.visible && transform.x == 0.0 && transform.y == 0.0 && transform.scale == 1.0 {
        // Compositing onto a transparent canvas copies every visible pixel exactly; pixels
        // with zero alpha come out all zero.
        let mut result = layer.clone();
        for pixel in result.data.as_chunks_mut::<4>().0.iter_mut().filter(|pixel| pixel[3] == 0) {
            pixel.fill(0);
        }
        return result;
    }
    let mut result = Image::new(layer.width, layer.height);
    if !transform.visible {
        return result;
    }
    let Some((left, top, right, bottom)) = layer.alpha_bbox() else { return result };
    let scale = transform.scale;
    let mut ink = layer.crop(f64::from(left), f64::from(top), f64::from(right), f64::from(bottom));
    if scale != 1.0 {
        let width = round(f64::from(ink.width) * scale).max(1.0) as u32;
        let height = round(f64::from(ink.height) * scale).max(1.0) as u32;
        ink = ink.resize(width, height, Filter::Lanczos, None);
    }
    let x = round(bounds.0 + transform.x + (f64::from(left) - bounds.0) * scale) as i64;
    let y = round(bounds.1 + transform.y + (f64::from(top) - bounds.1) * scale) as i64;
    composite_clipped(&mut result, &ink, x, y);
    result
}

/// Pillow `alpha_composite(im, (x, y))` with negative / off-frame destinations clipped.
fn composite_clipped(target: &mut Image, top: &Image, x: i64, y: i64) {
    target.alpha_composite(top, x, y);
}

/// layers.clip_to_box: keep only the pixels inside an element's area.
pub fn clip_to_box(image: &Image, area: (f64, f64, f64, f64)) -> Image {
    let [x, y, w, h] = [area.0, area.1, area.2, area.3].map(round);
    if w >= 1.0 && h >= 1.0 {
        // A full-strength rectangular mask copies the pixels inside and clears the rest.
        let (width, height) = (i64::from(image.width), i64::from(image.height));
        let (x0, x1) = ((x as i64).clamp(0, width), ((x + w) as i64).clamp(0, width));
        let (y0, y1) = ((y as i64).clamp(0, height), ((y + h) as i64).clamp(0, height));
        let mut clipped = Image::new(image.width, image.height);
        let stride = image.width as usize * 4;
        for row in y0 as usize..y1 as usize {
            let span = row * stride + x0 as usize * 4..row * stride + x1 as usize * 4;
            clipped.data[span.clone()].copy_from_slice(&image.data[span]);
        }
        return clipped;
    }
    let mut mask = Gray::new(image.width, image.height);
    Draw::new(&mut mask).rectangle([x, y, x + w - 1.0, y + h - 1.0], Some(255), None, 1);
    let mut clipped = Image::new(image.width, image.height);
    clipped.paste(image, 0, 0, Some(&mask));
    clipped
}

/// layers.ambient_blur: 流光 backdrop blur in px (0-100, default 40).
pub fn ambient_blur(project: &Value) -> f64 {
    py::finite(project.get("flowAmbientBlur"), 40.0, 0.0, 100.0)
}

/// layers.flow_progress_geometry.
pub struct FlowProgress {
    pub time_baseline: f64,
    pub left: f64,
    pub right: f64,
    pub bar_width: f64,
    pub bar: f64,
    pub controls_y: f64,
    pub controls_x: [f64; 3],
}

pub fn flow_progress_geometry((x, y, w, h): (f64, f64, f64, f64), current: f64, remaining: f64) -> FlowProgress {
    let time_baseline = y + 6.0 + current.max(remaining);
    let (left, bar_width) = (x + 10.0, (w - 22.0).max(0.0));
    let bar = time_baseline + 10.0;
    FlowProgress {
        time_baseline,
        left,
        right: x + w - 12.0,
        bar_width,
        bar,
        controls_y: (bar + 40.0).max((bar + y + h) / 2.0),
        controls_x: [0.1774, 0.4731, 0.7724].map(|fraction| left + bar_width * fraction),
    }
}

/// The 494 px record face of the vinyl theme (layers._vinyl_disc).
fn vinyl_disc() -> &'static Image {
    static DISC: std::sync::OnceLock<Image> = std::sync::OnceLock::new();
    DISC.get_or_init(|| {
        let (size, r) = (494u32, 247.0);
        let stops: [(f64, [f64; 3]); 5] = [
            (0.0, [11.0, 13.0, 18.0]),
            (0.25, [28.0, 38.0, 56.0]),
            (0.48, [8.0, 10.0, 16.0]),
            (0.72, [38.0, 58.0, 98.0]),
            (1.0, [9.0, 11.0, 16.0]),
        ];
        let (x0, y0, dx, dy) = (r - 210.0, r - 230.0, 425.0, 460.0);
        let length = dx * dx + dy * dy;
        let mut disc = Image::new(size, size);
        for y in 0..size {
            for x in 0..size {
                let t = (((f64::from(x) - x0) * dx + (f64::from(y) - y0) * dy) / length).clamp(0.0, 1.0);
                for pair in stops.windows(2) {
                    let ((a, ca), (b, cb)) = (pair[0], pair[1]);
                    if t <= b {
                        let f = (t - a) / (b - a);
                        let channel = |i: usize| round(ca[i] + (cb[i] - ca[i]) * f) as u8;
                        disc.put_pixel(x, y, [channel(0), channel(1), channel(2), 255]);
                        break;
                    }
                }
            }
        }
        let mut mask = Gray::new(size, size);
        Draw::new(&mut mask).ellipse([0.0, 0.0, f64::from(size) - 1.0, f64::from(size) - 1.0], Some(255), None, 1);
        disc.put_alpha(&mask);
        let mut grooves = Image::new(size, size);
        {
            let mut draw = Draw::new(&mut grooves);
            for ring in 0..47 {
                let radius = 166.0 + f64::from(ring) * 1.62;
                let strength = if ring % 5 == 0 { 1.4 } else { 0.6 };
                let color = if ring % 4 == 0 {
                    [180, 196, 223, round(255.0 * 0.10 * strength) as u8]
                } else {
                    [0, 0, 0, round(255.0 * 0.19 * strength) as u8]
                };
                draw.ellipse([r - radius, r - radius, r + radius, r + radius], None, Some(color), 1);
            }
        }
        disc.alpha_composite(&grooves, 0, 0);
        disc
    })
}

// ---------------------------------------------------------------- hydrogen helpers ----

/// hydrogen._text: one line at its top-left ("lt"), shortened to `width` when given.
#[allow(clippy::too_many_arguments)] // mirrors hydrogen._text
fn hydrogen_text(
    draw: &mut Draw<Image>,
    value: &str,
    x: f64,
    y: f64,
    size: f64,
    width: Option<f64>,
    color: Ink,
    bold: bool,
    mono: bool,
) {
    let font = theme_font(
        if mono {
            "time"
        } else if bold {
            "sans_bold"
        } else {
            "sans"
        },
        size,
    );
    let value = match width {
        Some(width) if width != 0.0 => wrap_text(value, |text| font.length(text), width, 1).remove(0),
        _ => value.to_string(),
    };
    draw.text((x, y), &value, &font, color, "lt");
}

fn corner(draw: &mut Draw<Image>, x: f64, y: f64, dx: f64, dy: f64, length: f64, color: Ink) {
    draw.line(&[(x + dx * length, y), (x, y), (x, y + dy * length)], color, 2, false);
}

/// hydrogen.background: the 192x108 gradient scaled up, with the cover panel.
pub fn hydrogen_background(project: &Value) -> Image {
    let colors = display_colors(project);
    let mut small = Image::new(192, 108);
    for y in 0..108 {
        for x in 0..192 {
            let [red, green, blue] = hydrogen::gradient_pixel(&colors, x, y);
            small.put_pixel(x, y, [red, green, blue, 255]);
        }
    }
    let mut image = small.resize(WIDTH, HEIGHT, Filter::Bilinear, None);
    let mut panel = Image::new(WIDTH, HEIGHT);
    let light = project.get("hydrogenAppearance").and_then(Value::as_str) == Some("light");
    let fill = if light { [255, 255, 255, 51] } else { [239, 241, 243, 9] };
    Draw::new(&mut panel).rectangle([48.0, 92.0, 533.0, 1019.0], Some(fill), None, 1);
    image.alpha_composite(&panel, 0, 0);
    image
}

// ---------------------------------------------------------------- portrait helpers ----

fn mix_round(a: [f64; 3], b: [f64; 3], fraction: f64) -> [f64; 3] {
    [0, 1, 2].map(|i| round(a[i] + (b[i] - a[i]) * fraction))
}

/// portrait._vertical_gradient: a 480-step column scaled to the canvas (BILINEAR).
fn vertical_gradient(stops: &[(f64, [f64; 3])], width: u32, height: u32) -> Image {
    let mut column = Image::new(1, 480);
    for y in 0..480 {
        let t = f64::from(y) / 479.0;
        for pair in stops.windows(2) {
            let ((a, ca), (b, cb)) = (pair[0], pair[1]);
            if t <= b {
                let color = mix_round(ca, cb, if b > a { (t - a) / (b - a) } else { 0.0 });
                column.put_pixel(0, y, [color[0] as u8, color[1] as u8, color[2] as u8, 255]);
                break;
            }
        }
    }
    column.resize(width, height, Filter::Bilinear, None)
}

/// portrait._diagonal_gradient: 64x64 diagonal blend scaled up (BILINEAR).
fn diagonal_gradient(width: u32, height: u32, start: [f64; 3], end: [f64; 3]) -> Image {
    let mut small = Image::new(64, 64);
    for y in 0..64 {
        for x in 0..64 {
            let color = mix_round(start, end, f64::from(x + y) / 126.0);
            small.put_pixel(x, y, [color[0] as u8, color[1] as u8, color[2] as u8, 255]);
        }
    }
    small.resize(width, height, Filter::Bilinear, None)
}

/// portrait._vinyl: the 唱机 record (disc plus faint grooves).
fn turntable_vinyl() -> &'static Image {
    static VINYL: std::sync::OnceLock<Image> = std::sync::OnceLock::new();
    VINYL.get_or_init(|| {
        let r = geometry::turntable::PLATTER.3;
        let size = (r * 2) as u32;
        let mut disc = Image::new(size, size);
        Draw::new(&mut disc).ellipse(
            [0.0, 0.0, f64::from(size) - 1.0, f64::from(size) - 1.0],
            Some(hex("#121214")),
            None,
            1,
        );
        let mut grooves = Image::new(size, size);
        {
            let mut draw = Draw::new(&mut grooves);
            let mut radius = 222;
            while radius < r - 6 {
                let alpha = round(255.0 * if radius % 30 == 0 { 0.07 } else { 0.03 }) as u8;
                let (c, rr) = (r as f64, radius as f64);
                draw.ellipse([c - rr, c - rr, c + rr, c + rr], None, Some([255, 255, 255, alpha]), 1);
                radius += 6;
            }
        }
        disc.alpha_composite(&grooves, 0, 0);
        disc
    })
}

/// portrait.background: 沉浸歌词's blurred cover (its colour field is FFmpeg's), 唱机's paper.
pub fn portrait_background(theme: &str, project: &Value, use_video: bool) -> Image {
    let (width, height) = (1080u32, 1920u32);
    if theme == "immersive-lyrics" {
        let cover = decode_image(project.get("coverData").and_then(Value::as_str).unwrap_or(""));
        let (Some(cover), false) = (cover, use_video) else { return Image::new(width, height) };
        let blur = geometry::backdrop_blur(project);
        let mut rgb = cover;
        rgb.fill_alpha(255); // convert("RGB")
        let mut small = rgb.fit(width / 2, height / 2, Filter::Lanczos);
        if blur != 0 {
            small = small.gaussian_blur(blur as f64 / 2.0);
        }
        let blurred = small.resize(width, height, Filter::Bilinear, None);
        let mut shade = [0u8; 256];
        for (value, entry) in shade.iter_mut().enumerate() {
            *entry = round(value as f64 * geometry::FLUID_SHADE).clamp(0.0, 255.0) as u8;
        }
        let blurred = blurred.point_rgb(&shade);
        let noise = Gray::effect_noise(width, height, 0.7);
        let bands: Vec<Gray> = (0..3).map(|band| blurred.channel(band).add(&noise, 1.0, -128)).collect();
        let mut image = Image::merge(&[&bands[0], &bands[1], &bands[2]]);
        image.fill_alpha(round(255.0 * 0.45) as u8);
        return image;
    }
    let settings = hydrogen::normalize_settings(project);
    let base = Rgba::parse(&settings.colors[2]).unwrap_or(Rgba::rgb(0, 0, 0)).rgb_array().map(f64::from);
    let tint = mix_round(base, [255.0; 3], 0.5);
    vertical_gradient(&[(0.0, [247.0, 247.0, 248.0]), (0.5, [242.0, 241.0, 240.0]), (1.0, tint)], width, height)
}

// ---------------------------------------------------------------- the renderer ----

thread_local! {
    /// The last project's artwork and background: the preview rebuilds after every edit, and
    /// most edits (texts, lyrics, the free layout) leave both unchanged.
    static STILLS: std::cell::RefCell<Option<(u64, Image, Image)>> = const { std::cell::RefCell::new(None) };
}

/// What the artwork and the background depend on: the project without its texts, lyrics and
/// layout (none of which they read), and the video switch.
fn still_key(project: &Value, use_video: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    const UNUSED: [&str; 10] =
        ["title", "artist", "album", "footer", "tags", "description", "lyrics", "layouts", "lyricDisplay", "cover"];
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (use_video, crate::fonts::generation()).hash(&mut hasher);
    if let Value::Object(map) = project {
        for (key, value) in map.iter().filter(|(key, _)| !UNUSED.contains(&key.as_str())) {
            key.hash(&mut hasher);
            value.to_string().hash(&mut hasher);
        }
    } else {
        project.to_string().hash(&mut hasher);
    }
    hasher.finish()
}

/// A shadow whose shape never changes (fixed theme geometry), blurred once per thread.
fn fixed_shadow(name: &'static str, make: impl FnOnce() -> Image) -> std::rc::Rc<Image> {
    thread_local! {
        static SHADOWS: std::cell::RefCell<Vec<(&'static str, std::rc::Rc<Image>)>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    if let Some(found) = SHADOWS.with(|cell| cell.borrow().iter().find(|(n, _)| *n == name).map(|(_, s)| s.clone())) {
        return found;
    }
    let shadow = std::rc::Rc::new(make());
    SHADOWS.with(|cell| cell.borrow_mut().push((name, shadow.clone())));
    shadow
}

/// Paints the still layers of one project (layers.LayoutRenderer).
pub struct LayoutRenderer<'a> {
    pub project: &'a Value,
    pub theme: &'static str,
    pub layout: Layout,
    pub colors: &'static Palette,
    pub artwork: Image,
    pub size: (u32, u32),
    pub use_video: bool,
    pub background: Image,
}

impl<'a> LayoutRenderer<'a> {
    pub fn new(project: &'a Value, use_video: bool) -> LayoutRenderer<'a> {
        let theme = theme_of(project);
        let layout = songcut_core::normalize_layout(project);
        let key = still_key(project, use_video);
        let cached = STILLS
            .with(|cell| cell.borrow().as_ref().filter(|(k, _, _)| *k == key).map(|(_, a, b)| (a.clone(), b.clone())));
        let mut renderer = LayoutRenderer {
            project,
            theme,
            layout,
            colors: palette(theme),
            artwork: Image::new(1, 1),
            size: canvas_size(theme),
            use_video,
            background: Image::new(1, 1),
        };
        if let Some((artwork, background)) = cached {
            renderer.artwork = artwork;
            renderer.background = background;
        } else {
            renderer.artwork = project_artwork(project, theme);
            renderer.background = renderer.make_background();
            let entry = (key, renderer.artwork.clone(), renderer.background.clone());
            STILLS.with(|cell| *cell.borrow_mut() = Some(entry));
        }
        renderer
    }

    /// The painted elements (every layout element but lyrics and progress), in order.
    pub fn keys(&self) -> Vec<&'static str> {
        self.layout.items.iter().map(|(key, _)| *key).filter(|key| !matches!(*key, "lyrics" | "progress")).collect()
    }

    fn canvas(&self) -> Image {
        Image::new(self.size.0, self.size.1)
    }

    fn area(&self, key: &str) -> (f64, f64, f64, f64) {
        self.layout.group_box(key)
    }

    fn sizes(&self, key: &str) -> Vec<(String, f64)> {
        let texts = self.layout.spec(key).get("texts").and_then(Value::as_object);
        texts.map_or_else(Vec::new, |texts| {
            texts.keys().map(|text| (text.clone(), self.layout.group_size(key, text))).collect()
        })
    }

    /// layers._text_font / _flow_font: the element's font at its text size.
    fn text_font(&self, key: &str, text: &str, bold: bool, fallback: &str) -> Font {
        let size = round(self.layout.group_size(key, text)).max(1.0);
        family_font(&self.layout.group_font(key), size, bold, fallback)
    }

    fn make_background(&self) -> Image {
        if is_portrait(self.theme) {
            return portrait_background(self.theme, self.project, self.use_video);
        }
        match self.theme {
            "center-record" => {
                let stops =
                    center_record::colors(self.project, || sample_cover(self.project)).map(|c| c.map(f64::from));
                let mut small = Image::new(1, 270);
                for y in 0..270 {
                    let t = f64::from(y) / 269.0;
                    let (a, b, p) = if t < 0.55 {
                        (stops[0], stops[1], t / 0.55)
                    } else {
                        (stops[1], [5.0, 7.0, 12.0], (t - 0.55) / 0.45)
                    };
                    let color = mix_round(a, b, p);
                    small.put_pixel(0, y, [color[0] as u8, color[1] as u8, color[2] as u8, 255]);
                }
                small.resize(WIDTH, HEIGHT, Filter::Bilinear, None)
            }
            "hydrogen-player" => {
                let mut image = hydrogen_background(self.project);
                let ink = hex(hydrogen::theme_ink(self.project)[0]);
                let mut draw = Draw::new(&mut image);
                for (x, y) in [(48.0, 92.0), (534.0, 92.0), (48.0, 1020.0), (534.0, 1020.0)] {
                    draw.rectangle([x - 8.0, y - 8.0, x + 7.0, y + 7.0], Some(ink), None, 1);
                }
                for (x, y) in [(574.0, 92.0), (1868.0, 92.0), (574.0, 1020.0), (1868.0, 1020.0)] {
                    draw.rectangle([x - 8.0, y - 8.0, x + 8.0, y + 8.0], None, Some(ink), 1);
                }
                image
            }
            "vinyl-player" => self.vinyl_background(),
            _ => self.flow_background(),
        }
    }

    fn vinyl_background(&self) -> Image {
        let colors: Vec<String> = match self.project.get("vinylBackgroundColors") {
            Some(Value::Array(items))
                if items.len() == 3
                    && items
                        .iter()
                        .all(|item| item.as_str().is_some_and(|v| v.chars().count() == 7 && v.starts_with('#'))) =>
            {
                items.iter().map(|item| item.as_str().unwrap_or_default().to_string()).collect()
            }
            _ => vec!["#102553".into(), "#183d79".into(), "#5b71bd".into()],
        };
        if self.project.get("vinylBackgroundMode").and_then(Value::as_str) == Some("custom-image") {
            let data = self.project.get("vinylBackgroundData").and_then(Value::as_str).unwrap_or("");
            if let Some(source) = data_uri_bytes(data).and_then(|bytes| Image::decode(&bytes)) {
                let mut image = source.fit(WIDTH, HEIGHT, Filter::Lanczos);
                image.alpha_composite(&Image::filled(WIDTH, HEIGHT, [5, 13, 29, 59]), 0, 0);
                return image;
            }
        }
        // Pillow ImageColor.getrgb on a 7-character "#..." string (an invalid one raised).
        let stops: Vec<[f64; 3]> = colors
            .iter()
            .map(|color| Rgba::parse(color).unwrap_or(Rgba::rgb(0, 0, 0)).rgb_array().map(f64::from))
            .collect();
        let (w, h) = (f64::from(WIDTH), f64::from(HEIGHT));
        let mut low = Image::new(480, 270);
        for y in 0..270 {
            for x in 0..480 {
                let position = ((f64::from(x) / 479.0) * w * w + (f64::from(y) / 269.0) * h * h) / (w * w + h * h);
                let (first, second, part) = if position <= 0.56 {
                    (stops[0], stops[1], position / 0.56)
                } else {
                    (stops[1], stops[2], (position - 0.56) / 0.44)
                };
                let color = mix_round(first, second, part);
                low.put_pixel(x, y, [color[0] as u8, color[1] as u8, color[2] as u8, 255]);
            }
        }
        low.resize(WIDTH, HEIGHT, Filter::Bilinear, None)
    }

    fn flow_background(&self) -> Image {
        let settings = hydrogen::normalize_settings(self.project);
        let stops: Vec<[f64; 3]> = settings
            .colors
            .iter()
            .map(|c| Rgba::parse(c).unwrap_or(Rgba::rgb(0, 0, 0)).rgb_array().map(f64::from))
            .collect();
        let (w, h) = (f64::from(WIDTH), f64::from(HEIGHT));
        let mut wash = Image::new(480, 270);
        for y in 0..270 {
            for x in 0..480 {
                let position = (f64::from(x) * 4.0 * w + f64::from(y) * 4.0 * h) / (w * w + h * h);
                let (first, second, amount) = if position < 0.56 {
                    (stops[0], stops[1], position / 0.56)
                } else {
                    (stops[1], stops[2], (position - 0.56) / 0.44)
                };
                let color = mix_round(first, second, amount.min(1.0));
                wash.put_pixel(x, y, [color[0] as u8, color[1] as u8, color[2] as u8, 204]);
            }
        }
        let wash = wash.resize(WIDTH, HEIGHT, Filter::Bilinear, None);
        if self.use_video {
            return wash;
        }
        let data = self.project.get("coverData").and_then(Value::as_str).unwrap_or("");
        let mut ambient = Image::filled(WIDTH, HEIGHT, [23, 38, 49, 255]);
        if let Some(artwork) = cover_image(data, None) {
            let mut source = artwork.fit(WIDTH, HEIGHT, Filter::Lanczos);
            let blur = ambient_blur(self.project);
            if blur != 0.0 {
                source = source.gaussian_blur(blur);
            }
            source = source.enhance_color(0.75);
            ambient.alpha_composite(&source, 0, 0);
        }
        ambient.alpha_composite(&wash, 0, 0);
        ambient
    }

    /// Paint one element (`painters[key](seconds)`).
    pub fn paint(&self, key: &str, seconds: f64) -> Image {
        if is_portrait(self.theme) {
            return self.paint_portrait(key);
        }
        match (self.theme, key) {
            ("center-record", "cover") => self.center_cover(),
            ("center-record", "arm") => self.center_arm(),
            ("center-record", "info") => self.center_info(),
            ("vinyl-player", "cover") => self.vinyl_cover(seconds),
            ("vinyl-player", "arm") => self.vinyl_arm(),
            ("vinyl-player", "info") => self.vinyl_info(),
            ("vinyl-player", "controls") => self.vinyl_controls(),
            ("vinyl-player", "footer") => self.vinyl_footer(),
            ("hydrogen-player", "cover") => self.hydrogen_cover(),
            ("hydrogen-player", "header") => self.hydrogen_header(),
            ("hydrogen-player", "info") => self.hydrogen_info(),
            ("hydrogen-player", "controls") => self.hydrogen_controls(),
            ("hydrogen-player", "volume") => self.hydrogen_volume(),
            ("hydrogen-player", "footer") => self.hydrogen_footer(),
            ("flow-player", "cover") => self.flow_cover(),
            ("flow-player", "info") => self.flow_info(),
            ("flow-player", "footer") => self.flow_footer(),
            _ => self.canvas(),
        }
    }

    // ---- centre record ----

    fn center_cover(&self) -> Image {
        let mut image = self.canvas();
        let mut draw = Draw::new(&mut image);
        draw.ellipse([686.0, 136.0, 1234.0, 684.0], Some([0, 0, 0, 55]), None, 1);
        draw.ellipse([700.0, 150.0, 1220.0, 670.0], Some(hex("#0c0d10")), Some(hex("#303036")), 3);
        for n in 0..50 {
            let r = 169.0 + f64::from(n) * 1.75;
            let shade = if n % 5 == 0 { 29 } else { 20 };
            draw.ellipse([960.0 - r, 410.0 - r, 960.0 + r, 410.0 + r], None, Some([shade, shade, shade + 2, 255]), 1);
        }
        image
    }

    fn center_arm(&self) -> Image {
        let mut image = self.canvas();
        let mut draw = Draw::new(&mut image);
        draw.line(&[(960.0, 34.0), (980.0, 135.0), (1001.0, 188.0), (1094.0, 270.0)], hex("#f6f4f1"), 12, true);
        draw.ellipse([944.0, 18.0, 976.0, 50.0], Some(hex("#f8f7f5")), None, 1);
        draw.polygon(&[(1083.0, 254.0), (1101.0, 251.0), (1127.0, 273.0), (1110.0, 291.0)], hex("#f8f7f5"));
        image
    }

    fn center_info(&self) -> Image {
        let mut image = self.canvas();
        let mut draw = Draw::new(&mut image);
        let lines = [
            (text_of(self.project, "title", "未命名歌曲"), 715.0, 44.0, "#f4f1ef"),
            (text_of(self.project, "artist", "未填写主播"), 778.0, 25.0, "#b8abb0"),
        ];
        for (value, y, size, color) in lines {
            let font = theme_font("sans", size);
            let text = wrap_text(&value, |text| font.length(text), 1000.0, 1).remove(0);
            draw.text((960.0, y), &text, &font, hex(color), "mt");
        }
        image
    }

    // ---- vinyl ----

    fn vinyl_cover(&self, seconds: f64) -> Image {
        let mut image = self.canvas();
        let (cx, cy) = (550.0, 510.0);
        let shadow = fixed_shadow("vinyl-cover", || {
            let mut shadow = self.canvas();
            Draw::new(&mut shadow).ellipse(
                [cx - 256.0, cy + 18.0 - 256.0, cx + 256.0, cy + 18.0 + 256.0],
                Some([0, 0, 0, 122]),
                None,
                1,
            );
            shadow.gaussian_blur(21.0)
        });
        image.alpha_composite(&shadow, 0, 0);
        Draw::new(&mut image).ellipse([cx - 256.0, cy - 256.0, cx + 256.0, cy + 256.0], Some(hex("#0d111a")), None, 1);
        image.alpha_composite(vinyl_disc(), (cx - 247.0) as i64, (cy - 247.0) as i64);
        let mut art = self.artwork.resize(300, 300, Filter::Lanczos, None);
        let period = vinyl_seconds_per_turn(self.project.get("vinylSecondsPerTurn"));
        if period != 0.0 {
            art = art.rotate_bicubic(-360.0 * (seconds.max(0.0).rem_euclid(period) / period), false);
        }
        let mut mask = Gray::new(300, 300);
        Draw::new(&mut mask).ellipse([0.0, 0.0, 299.0, 299.0], Some(255), None, 1);
        image.paste(&art, 400, 360, Some(&mask));
        Draw::new(&mut image).ellipse([399.0, 359.0, 701.0, 661.0], None, Some([241, 230, 208, 184]), 5);
        image
    }

    fn vinyl_arm(&self) -> Image {
        let mut image = self.canvas();
        let points = [(448.0, 185.0), (610.0, 300.0), (735.0, 327.0)];
        let shadow = fixed_shadow("vinyl-arm", || {
            let mut shadow = self.canvas();
            let shifted: Vec<(f64, f64)> = points.iter().map(|&(x, y)| (x, y + 4.0)).collect();
            Draw::new(&mut shadow).line(&shifted, [0, 0, 0, 140], 17, true);
            shadow.gaussian_blur(4.0)
        });
        image.alpha_composite(&shadow, 0, 0);
        let mut draw = Draw::new(&mut image);
        draw.line(&points, hex("#e7e9ed"), 17, true);
        let (x, y) = points[2];
        draw.ellipse([x - 8.0, y - 8.0, x + 8.0, y + 8.0], Some(hex("#e7e9ed")), None, 1);
        draw.ellipse([430.0, 167.0, 466.0, 203.0], Some(hex("#dce1e9")), None, 1);
        draw.ellipse([440.0, 177.0, 456.0, 193.0], Some(hex("#1c2536")), None, 1);
        draw.rectangle([728.0, 314.0, 767.0, 340.0], Some(hex("#f6f7f8")), None, 1);
        image
    }

    fn vinyl_info(&self) -> Image {
        let mut image = self.canvas();
        let mut draw = Draw::new(&mut image);
        let colors = self.colors;
        let artist = colors.artist.unwrap_or(colors.title);
        let album = colors.album.unwrap_or(colors.title);
        label(
            &mut draw,
            (1055.0, 170.0),
            &text_of(self.project, "title", "未命名歌曲"),
            &theme_font("sans_bold", 48.0),
            rgba(colors.title),
            Some(670.0),
            "ls",
        );
        label(
            &mut draw,
            (1058.0, 220.0),
            &text_of(self.project, "artist", "未填写主播"),
            &theme_font("sans", 25.0),
            rgba(artist),
            Some(665.0),
            "ls",
        );
        label(
            &mut draw,
            (1058.0, 258.0),
            &text_of(self.project, "album", "歌回切片"),
            &theme_font("sans", 20.0),
            rgba(album),
            Some(670.0),
            "ls",
        );
        image
    }

    fn vinyl_controls(&self) -> Image {
        let mut image = self.canvas();
        let mut draw = Draw::new(&mut image);
        let light = [255, 250, 244, 230];
        draw.polygon(&[(876.0, 994.0), (854.0, 1008.0), (876.0, 1022.0)], light);
        draw.rectangle([850.0, 995.0, 854.0, 1022.0], Some(light), None, 1);
        draw.ellipse([927.0, 975.0, 993.0, 1041.0], Some(light), None, 1);
        draw.rounded_rectangle([951.0, 993.0, 957.0, 1022.0], 3.0, Some(hex("#223657")), None, 1);
        draw.rounded_rectangle([963.0, 993.0, 969.0, 1022.0], 3.0, Some(hex("#223657")), None, 1);
        draw.polygon(&[(1044.0, 994.0), (1066.0, 1008.0), (1044.0, 1022.0)], light);
        draw.rectangle([1067.0, 995.0, 1071.0, 1022.0], Some(light), None, 1);
        image
    }

    fn vinyl_footer(&self) -> Image {
        let mut image = self.canvas();
        let mut draw = Draw::new(&mut image);
        label(
            &mut draw,
            (110.0, 1022.0),
            &text_of(self.project, "footer", ""),
            &theme_font("sans", 18.0),
            [238, 246, 255, 148],
            Some(500.0),
            "ls",
        );
        image
    }

    // ---- hydrogen ----

    fn ink(&self) -> [&'static str; 4] {
        hydrogen::theme_ink(self.project)
    }

    fn hydrogen_cover(&self) -> Image {
        let mut image = self.canvas();
        Draw::new(&mut image).rectangle([78.0, 130.0, 497.0, 549.0], Some(hex("#172631")), None, 1);
        image.alpha_composite(&self.artwork.resize(420, 420, Filter::Lanczos, None), 78, 130);
        let ink = hex(self.ink()[0]);
        let mut draw = Draw::new(&mut image);
        for (x, y, dx, dy) in
            [(64.0, 116.0, 1.0, 1.0), (512.0, 116.0, -1.0, 1.0), (64.0, 564.0, 1.0, -1.0), (512.0, 564.0, -1.0, -1.0)]
        {
            corner(&mut draw, x, y, dx, dy, 43.0, ink);
        }
        image
    }

    fn hydrogen_header(&self) -> Image {
        let mut image = self.canvas();
        let ink = hex(self.ink()[0]);
        {
            let mut draw = Draw::new(&mut image);
            hydrogen_text(
                &mut draw,
                &text_of(self.project, "artist", "主播名称"),
                48.0,
                26.0,
                32.0,
                Some(310.0),
                ink,
                true,
                false,
            );
        }
        let title = text_of(self.project, "title", "未命名歌曲");
        let header_font = theme_font("sans_bold", 16.0);
        // re.sub(r"\s+", " ", title).strip() (Python \s: Unicode whitespace).
        let collapsed = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let collapsed = if collapsed.is_empty() { "未命名歌曲".to_string() } else { collapsed };
        let header_title = wrap_text(&collapsed, |text| header_font.length(text), 316.0, 1).remove(0);
        let header_width = (header_font.length(&header_title).ceil() + 44.0).max(100.0);
        {
            let mut draw = Draw::new(&mut image);
            for (x, y, dx, dy) in [
                (398.0, 30.0, 1.0, 1.0),
                (398.0, 58.0, 1.0, -1.0),
                (398.0 + header_width, 30.0, -1.0, 1.0),
                (398.0 + header_width, 58.0, -1.0, -1.0),
            ] {
                corner(&mut draw, x, y, dx, dy, 7.0, ink);
            }
        }
        let mut header_ink = Image::new(header_font.length(&header_title).ceil() as u32 + 8, 40);
        Draw::new(&mut header_ink).text((4.0, 4.0), &header_title, &header_font, ink, "lt");
        let mut threshold = [0u8; 256];
        for (alpha, entry) in threshold.iter_mut().enumerate() {
            *entry = if alpha >= 128 { 255 } else { 0 };
        }
        if let Some((left, top, right, bottom)) = header_ink.channel(3).point(&threshold).bbox() {
            let x = (398.0 + header_width / 2.0 - f64::from(left + right) / 2.0 + 0.5).floor() as i64;
            let y = (44.0 - f64::from(top + bottom) / 2.0 + 0.5).floor() as i64;
            image.alpha_composite(&header_ink, x, y);
        }
        image
    }

    fn hydrogen_info(&self) -> Image {
        let mut image = self.canvas();
        let [ink, muted, ..] = self.ink().map(hex);
        let title = text_of(self.project, "title", "未命名歌曲");
        let mut title_size = 32.0;
        while title_size > 22.0 && theme_font("sans_bold", title_size).length(&title) > 402.0 {
            title_size -= 1.0;
        }
        let mut draw = Draw::new(&mut image);
        draw.rectangle([78.0, 588.0, 82.0, 622.0], Some(ink), None, 1);
        hydrogen_text(&mut draw, &title, 96.0, 588.0, title_size, Some(402.0), ink, true, false);
        let artist = text_of(self.project, "artist", "未填写主播");
        let mut parts = vec![artist];
        if let Some(album) = self.project.get("album").filter(|value| py::truthy(value)) {
            parts.push(py::str(album));
        }
        hydrogen_text(&mut draw, &parts.join(" / "), 78.0, 642.0, 14.0, Some(420.0), muted, false, false);
        image
    }

    fn hydrogen_controls(&self) -> Image {
        let mut image = self.canvas();
        let ink = hex(self.ink()[0]);
        let mut draw = Draw::new(&mut image);
        draw.line(&[(185.0, 804.0), (150.0, 825.0), (185.0, 846.0)], ink, 2, false);
        draw.line(&[(395.0, 804.0), (430.0, 825.0), (395.0, 846.0)], ink, 2, false);
        draw.rectangle([278.0, 802.0, 279.0, 847.0], Some(ink), None, 1);
        draw.rectangle([307.0, 802.0, 308.0, 847.0], Some(ink), None, 1);
        image
    }

    fn hydrogen_volume(&self) -> Image {
        let mut image = self.canvas();
        let ink = hex(self.ink()[0]);
        let mut draw = Draw::new(&mut image);
        draw.rectangle([78.0, 908.0, 497.0, 924.0], None, Some(ink), 1);
        draw.rectangle([79.0, 909.0, 496.0, 923.0], Some(ink), None, 1);
        hydrogen_text(&mut draw, "VOLUME", 78.0, 930.0, 15.0, None, ink, false, true);
        hydrogen_text(&mut draw, "100", 464.0, 930.0, 15.0, None, ink, false, true);
        image
    }

    fn hydrogen_footer(&self) -> Image {
        let mut image = self.canvas();
        let muted = hex(self.ink()[1]);
        let mut draw = Draw::new(&mut image);
        hydrogen_text(
            &mut draw,
            &text_of(self.project, "footer", "CREATED LOCALLY"),
            78.0,
            1041.0,
            13.0,
            Some(650.0),
            muted,
            false,
            true,
        );
        hydrogen_text(&mut draw, "1920 x 1080 / LYRIC VIDEO", 1564.0, 1041.0, 13.0, Some(300.0), muted, false, true);
        image
    }

    // ---- 流光播放器 ----

    fn flow_font(&self, key: &str, text: &str, bold: bool) -> Font {
        let fallback =
            if self.layout.spec(key).get("font").and_then(Value::as_str) == Some("Consolas") { "time" } else { "sans" };
        self.text_font(key, text, bold, fallback)
    }

    fn flow_cover(&self) -> Image {
        let (x, y, w, h) = self.area("cover");
        let mut image = self.canvas();
        image.alpha_composite(&area_cover(&self.artwork, w, h, 12.0), x as i64, y as i64);
        Draw::new(&mut image).rounded_rectangle(
            [x - 1.0, y - 1.0, x + w, y + h],
            12.0,
            None,
            Some([255, 255, 255, 71]),
            1,
        );
        image
    }

    fn flow_info(&self) -> Image {
        let (x, y, w, _) = self.area("info");
        let mut image = self.canvas();
        let inner = (w - 20.0).max(0.0);
        let size = |text: &str| self.layout.group_size("info", text);
        let title_baseline = y + 8.0 + size("title");
        let line_baseline = title_baseline + 14.0 + size("artist").max(size("album"));
        let mut draw = Draw::new(&mut image);
        label(
            &mut draw,
            (x + 6.0, title_baseline),
            &text_of(self.project, "title", "未命名歌曲"),
            &self.flow_font("info", "title", true),
            [255, 255, 255, 209],
            Some(inner),
            "ls",
        );
        label(
            &mut draw,
            (x + 6.0, line_baseline),
            &text_of(self.project, "artist", "未填写主播"),
            &self.flow_font("info", "artist", false),
            [255, 255, 255, 168],
            Some(inner * 360.0 / 560.0),
            "ls",
        );
        label(
            &mut draw,
            (x + w - 16.0, line_baseline),
            &text_of(self.project, "album", "歌回切片 / SIDE A"),
            &self.flow_font("info", "album", true),
            [255, 255, 255, 204],
            Some(inner * 260.0 / 560.0),
            "rs",
        );
        image
    }

    fn flow_footer(&self) -> Image {
        let (x, y, w, _) = self.area("footer");
        let mut image = self.canvas();
        let baseline = y + 10.0 + self.layout.group_size("footer", "footer");
        label(
            &mut Draw::new(&mut image),
            (x + 6.0, baseline),
            &text_of(self.project, "footer", ""),
            &self.flow_font("footer", "footer", true),
            [255, 255, 255, 194],
            Some((w - 15.0).max(0.0)),
            "ls",
        );
        image
    }

    fn flow_progress_static(&self) -> Image {
        let mut image = self.canvas();
        let g = flow_progress_geometry(
            self.area("progress"),
            self.layout.group_size("progress", "current"),
            self.layout.group_size("progress", "remaining"),
        );
        let mut draw = Draw::new(&mut image);
        let (left, width) = (g.left, g.bar_width);
        draw.rectangle([left, g.bar, left + width - 1.0, g.bar + 2.0], Some([255, 255, 255, 97]), None, 1);
        let [prev, play, next] = g.controls_x;
        let cy = g.controls_y;
        let (dim, bright) = ([255, 255, 255, 133], [255, 255, 255, 235]);
        draw.rectangle([prev - 19.0, cy - 10.0, prev - 16.0, cy + 11.0], Some(dim), None, 1);
        draw.polygon(&[(prev + 19.0, cy - 11.0), (prev - 3.0, cy), (prev + 19.0, cy + 11.0)], dim);
        draw.ellipse([play - 29.0, cy - 29.0, play + 29.0, cy + 29.0], Some([255, 248, 244, 255]), None, 1);
        // A video plays while it is exported, so show the pause symbol.
        draw.rectangle([play - 8.0, cy - 11.0, play - 3.0, cy + 10.0], Some(hex("#403541")), None, 1);
        draw.rectangle([play + 3.0, cy - 11.0, play + 8.0, cy + 10.0], Some(hex("#403541")), None, 1);
        draw.polygon(&[(next - 19.0, cy - 11.0), (next + 3.0, cy), (next - 19.0, cy + 11.0)], bright);
        draw.rectangle([next + 15.0, cy - 10.0, next + 18.0, cy + 11.0], Some(bright), None, 1);
        image
    }

    /// Static part of the progress element; the moving bar and times come from ASS.
    pub fn progress_layer(&self) -> Image {
        if self.theme == "flow-player" {
            return self.flow_progress_static();
        }
        if is_portrait(self.theme) {
            return self.portrait_progress();
        }
        let mut image = self.canvas();
        let mut draw = Draw::new(&mut image);
        if self.theme == "vinyl-player" {
            draw.rectangle([110.0, 946.0, 1810.0, 949.0], Some([244, 249, 255, 102]), None, 1);
        } else if self.theme == "hydrogen-player" {
            draw.rectangle([78.0, 724.0, 497.0, 740.0], None, Some(hex(self.ink()[0])), 1);
        }
        image
    }

    // ---- portrait themes (portrait.paint / progress_layer) ----

    fn portrait_progress(&self) -> Image {
        let mut image = self.canvas();
        let g = geometry::progress_layout(self.theme, self.area("progress"), &self.sizes("progress"));
        if g.width <= 0.0 {
            return image;
        }
        let mut draw = Draw::new(&mut image);
        let area = [g.x, g.y, g.x + g.width - 1.0, g.y + g.height - 1.0];
        if self.theme == "immersive-lyrics" {
            draw.rounded_rectangle(area, (g.height / 2.0).floor(), Some([255, 255, 255, 56]), None, 1);
        } else {
            draw.rectangle(area, Some(hex("#cfcfcf")), None, 1);
        }
        image
    }

    fn play_pause(draw: &mut Draw<Image>, x: f64, y: f64, scale: f64, color: Ink) {
        for left in [x - 30.0 * scale, x + 8.0 * scale] {
            draw.rounded_rectangle(
                [left, y - 44.0 * scale, left + 22.0 * scale, y + 44.0 * scale],
                5.0 * scale,
                Some(color),
                None,
                1,
            );
        }
    }

    fn paint_portrait(&self, key: &str) -> Image {
        let mut image = self.canvas();
        let immersive = self.theme == "immersive-lyrics";
        match key {
            "info" => {
                let g = geometry::info_layout(self.theme, self.area("info"), &self.sizes("info"));
                let colors = if immersive {
                    ([255, 255, 255, 242], [255, 255, 255, 153])
                } else {
                    (hex("#141414"), hex("#5f5f5f"))
                };
                let mut draw = Draw::new(&mut image);
                label(
                    &mut draw,
                    (g.x, g.title_baseline),
                    &text_of(self.project, "title", "未命名歌曲"),
                    &self.text_font("info", "title", true, "sans"),
                    colors.0,
                    Some(g.width),
                    "ls",
                );
                label(
                    &mut draw,
                    (g.x, g.artist_baseline),
                    &text_of(self.project, "artist", "未填写主播"),
                    &self.text_font("info", "artist", false, "sans"),
                    colors.1,
                    Some(g.width),
                    "ls",
                );
            }
            "footer" => {
                if self.project.get("footer").is_some_and(py::truthy) {
                    let g = geometry::footer_layout(self.area("footer"), self.layout.group_size("footer", "footer"));
                    let color = if immersive { [255, 255, 255, 140] } else { hex("#8a8a8a") };
                    let footer = text_of(self.project, "footer", "");
                    label(
                        &mut Draw::new(&mut image),
                        (g.right, g.baseline),
                        &footer,
                        &self.text_font("footer", "footer", false, "sans"),
                        color,
                        Some(g.width),
                        "rs",
                    );
                }
            }
            "controls" => {
                let c = geometry::controls_layout(self.theme, self.area("controls"));
                let (k, cy) = (c.scale, c.y);
                let mut draw = Draw::new(&mut image);
                if immersive {
                    for (x, direction) in [(c.prev, -1.0), (c.next, 1.0)] {
                        for shift in [0.0, 52.0] {
                            let tip = x + direction * (52.0 - shift) * k;
                            let back = x - direction * shift * k;
                            draw.polygon(&[(back, cy - 30.0 * k), (back, cy + 30.0 * k), (tip, cy)], hex("#ffffff"));
                        }
                    }
                    Self::play_pause(&mut draw, c.play, cy, k, hex("#ffffff"));
                } else {
                    let r = c.play_radius;
                    let dark = hex("#151515");
                    draw.ellipse([c.play - r, cy - r, c.play + r, cy + r], Some(dark), None, 1);
                    Self::play_pause(&mut draw, c.play, cy, 0.8 * k, hex("#ffffff"));
                    let (prev, next) = (c.prev, c.next);
                    draw.rectangle(
                        [prev - 34.0 * k, cy - 32.0 * k, prev - 24.0 * k - 1.0, cy + 32.0 * k - 1.0],
                        Some(dark),
                        None,
                        1,
                    );
                    draw.polygon(
                        &[(prev + 30.0 * k, cy - 34.0 * k), (prev + 30.0 * k, cy + 34.0 * k), (prev - 22.0 * k, cy)],
                        dark,
                    );
                    draw.rectangle(
                        [next + 24.0 * k, cy - 32.0 * k, next + 34.0 * k - 1.0, cy + 32.0 * k - 1.0],
                        Some(dark),
                        None,
                        1,
                    );
                    draw.polygon(
                        &[(next - 30.0 * k, cy - 34.0 * k), (next - 30.0 * k, cy + 34.0 * k), (next + 22.0 * k, cy)],
                        dark,
                    );
                }
            }
            "cover" if immersive => {
                let (x, y, w, h) = self.area("cover");
                let [x, y, w, h] = [x, y, w, h].map(round);
                let mut shadow = self.canvas();
                Draw::new(&mut shadow).rounded_rectangle(
                    [x, y + 8.0, x + w, y + 8.0 + h],
                    geometry::COVER_RADIUS,
                    Some([0, 0, 0, 90]),
                    None,
                    1,
                );
                image.alpha_composite(&shadow.gaussian_blur(12.0), 0, 0);
                image.alpha_composite(&area_cover(&self.artwork, w, h, geometry::COVER_RADIUS), x as i64, y as i64);
            }
            _ if immersive => {}
            "deck" => self.turntable_deck(&mut image),
            "cover" => self.turntable_record(&mut image),
            "arm" => self.turntable_arm(&mut image),
            _ => {}
        }
        image
    }

    fn turntable_deck(&self, image: &mut Image) {
        let (dx, dy, dw, dh, dr) = geometry::turntable::DECK;
        let [dx, dy, dw, dh, dr] = [dx, dy, dw, dh, dr].map(|v| v as f64);
        let shadow = fixed_shadow("turntable-deck", || {
            let mut shadow = self.canvas();
            Draw::new(&mut shadow).rounded_rectangle(
                [dx, dy + 18.0, dx + dw, dy + 18.0 + dh],
                dr,
                Some([0, 0, 0, 46]),
                None,
                1,
            );
            shadow.gaussian_blur(20.0)
        });
        image.alpha_composite(&shadow, 0, 0);
        let mut deck = diagonal_gradient(dw as u32, dh as u32, [220.0, 221.0, 223.0], [185.0, 187.0, 190.0]);
        let mut mask = Gray::new(dw as u32, dh as u32);
        Draw::new(&mut mask).rounded_rectangle([0.0, 0.0, dw - 1.0, dh - 1.0], dr, Some(255), None, 1);
        deck.put_alpha(&mask);
        image.alpha_composite(&deck, dx as i64, dy as i64);
        Draw::new(image).rounded_rectangle([dx, dy, dx + dw, dy + dh], dr, None, Some([0, 0, 0, 20]), 2);
        let (cx, cy, ring_radius, _, _) = geometry::turntable::PLATTER;
        let side = (ring_radius * 2) as u32;
        let mut ring = diagonal_gradient(side, side, [198.0, 200.0, 203.0], [143.0, 145.0, 148.0]);
        let mut ring_mask = Gray::new(side, side);
        Draw::new(&mut ring_mask).ellipse([0.0, 0.0, f64::from(side) - 1.0, f64::from(side) - 1.0], Some(255), None, 1);
        ring.put_alpha(&ring_mask);
        image.alpha_composite(&ring, cx - ring_radius, cy - ring_radius);
        let mut draw = Draw::new(image);
        // Lever, light and pitch slider.
        draw.ellipse([152.0 - 18.0, 830.0 - 18.0, 152.0 + 18.0, 830.0 + 18.0], Some(hex("#44b553")), None, 1);
        draw.rounded_rectangle([136.0, 864.0, 168.0, 956.0], 16.0, Some(hex("#2b2b2b")), None, 1);
        draw.rounded_rectangle([872.0, 860.0, 920.0, 980.0], 10.0, Some(hex("#2f2f2f")), None, 1);
        draw.rectangle([880.0, 900.0, 911.0, 921.0], Some(hex("#5a5a5c")), None, 1);
    }

    fn turntable_record(&self, image: &mut Image) {
        let (cx, cy, _, vinyl, rim) = geometry::turntable::PLATTER;
        let (_, _, _, lx, ly, lsize) = geometry::turntable::LABEL;
        image.alpha_composite(turntable_vinyl(), cx - vinyl, cy - vinyl);
        let [fcx, fcy, frim] = [cx, cy, rim].map(|v| v as f64);
        Draw::new(image).ellipse([fcx - frim, fcy - frim, fcx + frim, fcy + frim], Some(hex("#1b1b1d")), None, 1);
        let side = lsize as u32;
        let art = self.artwork.resize(side, side, Filter::Lanczos, None);
        let mut backing = Image::filled(side, side, [23, 38, 49, 255]);
        backing.alpha_composite(&art, 0, 0);
        let mut mask = Gray::new(side, side);
        Draw::new(&mut mask).ellipse([0.0, 0.0, f64::from(side) - 1.0, f64::from(side) - 1.0], Some(255), None, 1);
        image.paste(&backing, lx, ly, Some(&mask));
    }

    fn turntable_arm(&self, image: &mut Image) {
        let (pivot_x, pivot_y, elbow_y, head_x, head_y) = geometry::turntable::ARM;
        Draw::new(image).rounded_rectangle(
            [pivot_x - 26.0, 100.0, pivot_x + 26.0, 148.0],
            8.0,
            Some(hex("#6c6e71")),
            None,
            1,
        );
        let points = [(pivot_x, pivot_y), (pivot_x, elbow_y), (head_x, head_y)];
        let shadow = fixed_shadow("turntable-arm", || {
            let mut shadow = self.canvas();
            let shifted: Vec<(f64, f64)> = points.iter().map(|&(x, y)| (x, y + 6.0)).collect();
            Draw::new(&mut shadow).line(&shifted, [0, 0, 0, 77], 16, true);
            shadow.gaussian_blur(5.0)
        });
        image.alpha_composite(&shadow, 0, 0);
        {
            let mut draw = Draw::new(image);
            draw.line(&points, hex("#a9abae"), 16, true);
            for &(x, y) in &points[1..] {
                draw.ellipse([x - 8.0, y - 8.0, x + 8.0, y + 8.0], Some(hex("#a9abae")), None, 1);
            }
        }
        let mut head = Image::new(76, 40);
        Draw::new(&mut head).rounded_rectangle([0.0, 0.0, 75.0, 39.0], 6.0, Some(hex("#3a3a3c")), None, 1);
        let head = head.rotate_bicubic((std::f64::consts::PI * 0.18).to_degrees(), true);
        let x = round(head_x - f64::from(head.width) / 2.0) as i64;
        let y = round(head_y - f64::from(head.height) / 2.0) as i64;
        image.alpha_composite(&head, x, y);
        let mut draw = Draw::new(image);
        for (radius, color) in [(72.0, "#2c2c2e"), (46.0, "#9b9da0"), (22.0, "#c9cbce")] {
            draw.ellipse(
                [pivot_x - radius, pivot_y - radius, pivot_x + radius, pivot_y + radius],
                Some(hex(color)),
                None,
                1,
            );
        }
    }
}

/// Make sure the font registry is ready (the studio calls fonts::init with its web folder).
pub fn ensure_fonts() {
    let _ = fonts::registry();
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use serde_json::json;

    #[test]
    fn unmoved_layers_match_the_composite() {
        let mut layer = Image::new(50, 40);
        for (i, byte) in layer.data.iter_mut().enumerate() {
            *byte = (i * 53 % 256) as u8;
        }
        let layout = songcut_core::normalize_layout(&json!({"theme": "flow-player"}));
        let transform = layout.get("info").cloned().expect("info");
        assert_eq!((transform.x, transform.y, transform.scale, transform.visible), (0.0, 0.0, 1.0, true));
        let mut expected = Image::new(50, 40);
        if let Some((left, top, right, bottom)) = layer.alpha_bbox() {
            let ink = layer.crop(f64::from(left), f64::from(top), f64::from(right), f64::from(bottom));
            expected.alpha_composite(&ink, i64::from(left), i64::from(top));
        }
        assert!(transform_layer(&layer, (3.0, 4.0), &transform).data == expected.data);
    }

    #[test]
    fn clip_to_box_matches_the_masked_paste() {
        let mut image = Image::new(64, 48);
        for (i, byte) in image.data.iter_mut().enumerate() {
            *byte = (i * 37 % 251) as u8;
        }
        for area in [
            (10.0, 5.0, 20.0, 30.0),
            (-8.0, -3.0, 30.0, 20.0),
            (50.0, 40.0, 40.0, 40.0),
            (3.4, 2.6, 7.5, 1.0),
            (70.0, 10.0, 5.0, 5.0),
            (0.0, 0.0, 64.0, 48.0),
        ] {
            let [x, y, w, h] = [area.0, area.1, area.2, area.3].map(round);
            let mut mask = Gray::new(64, 48);
            Draw::new(&mut mask).rectangle([x, y, x + w - 1.0, y + h - 1.0], Some(255), None, 1);
            let mut masked = Image::new(64, 48);
            masked.paste(&image, 0, 0, Some(&mask));
            assert!(clip_to_box(&image, area).data == masked.data, "{area:?}");
        }
    }

    fn data_uri(image: &Image) -> String {
        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(image.encode_png()))
    }

    fn solid_cover(color: [u8; 4], size: u32) -> String {
        data_uri(&Image::filled(size, size, color))
    }

    const THEMES: [&str; 6] =
        ["flow-player", "vinyl-player", "hydrogen-player", "center-record", "immersive-lyrics", "turntable-player"];

    #[test]
    fn every_theme_paints_every_still_group() {
        for theme in THEMES {
            let project = json!({"theme": theme, "title": "歌名", "artist": "主播", "footer": "页脚"});
            let renderer = LayoutRenderer::new(&project, false);
            assert_eq!((renderer.background.width, renderer.background.height), canvas_size(theme));
            let keys = renderer.keys();
            assert!(!keys.contains(&"lyrics") && !keys.contains(&"progress"));
            for key in keys {
                assert!(renderer.paint(key, 0.0).alpha_bbox().is_some(), "{theme}/{key} painted nothing");
            }
        }
    }

    #[test]
    fn rectangular_cover_crops_instead_of_stretching() {
        let art = area_cover(&Image::filled(643, 643, [200, 30, 30, 255]), 400.0, 200.0, 12.0);
        assert_eq!((art.width, art.height), (400, 200));
        assert_eq!(art.pixel(200, 100), [200, 30, 30, 255]);
        assert_eq!(art.pixel(0, 0)[3], 0, "rounded corner");
    }

    #[test]
    fn text_is_clipped_to_a_shrunken_area() {
        let project = json!({"theme": "flow-player", "title": "很长的歌名".repeat(10),
            "layouts": {"flow-player": {"info": {"width": 200, "sizes": {"title": 40}}}}});
        let renderer = LayoutRenderer::new(&project, false);
        let image = clip_to_box(&renderer.paint("info", 0.0), renderer.layout.group_box("info"));
        assert!(image.alpha_bbox().unwrap().2 <= 90 + 200);
    }

    #[test]
    fn transparent_cover_keeps_solid_backing() {
        let cover = solid_cover([255, 0, 0, 0], 32);
        let flow = json!({"theme": "flow-player", "coverData": cover});
        assert_eq!(LayoutRenderer::new(&flow, false).paint("cover", 0.0).pixel(374, 406), [23, 38, 49, 255]);
        let hydrogen = json!({"theme": "hydrogen-player", "coverData": cover});
        assert_eq!(LayoutRenderer::new(&hydrogen, false).paint("cover", 0.0).pixel(288, 340), [23, 38, 49, 255]);
    }

    #[test]
    fn vinyl_custom_background_image() {
        let project = json!({"theme": "vinyl-player", "vinylBackgroundMode": "custom-image",
            "vinylBackgroundData": solid_cover([0x20, 0xc0, 0x60, 255], 32)});
        let [r, g, b, _] = LayoutRenderer::new(&project, false).background.pixel(1800, 60);
        assert!(g > r && g > b);
    }

    #[test]
    fn hydrogen_light_appearance_is_lighter() {
        let dark = LayoutRenderer::new(&json!({"theme": "hydrogen-player"}), false).background.pixel(1200, 600);
        let light = LayoutRenderer::new(&json!({"theme": "hydrogen-player", "hydrogenAppearance": "light"}), false)
            .background
            .pixel(1200, 600);
        let sum = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
        assert!(sum(light) > sum(dark));
    }

    #[test]
    fn flow_background_follows_cover_colours() {
        let warm = json!({"theme": "flow-player", "coverData": solid_cover([0xd4, 0x2e, 0x1c, 255], 64),
            "hydrogenBackgroundColors": ["#4a1516", "#51221e", "#392321"]});
        let cool = json!({"theme": "flow-player", "coverData": solid_cover([0x18, 0x3b, 0xd4, 255], 64),
            "hydrogenBackgroundColors": ["#101c49", "#1b2550", "#262d52"]});
        let w = LayoutRenderer::new(&warm, false).background.pixel(1700, 150);
        let c = LayoutRenderer::new(&cool, false).background.pixel(1700, 150);
        assert!(w[0] > w[2]);
        assert!(c[2] > c[0]);
    }

    #[test]
    fn transform_moves_and_scales_only_ink() {
        let mut image = Image::new(1920, 1080);
        image.put_pixel(100, 100, [255, 0, 0, 255]);
        let mut transform = songcut_core::normalize_transform(&json!({}), &json!({"x": 50, "y": 20, "scale": 2}));
        transform.visible = true;
        let moved = transform_layer(&image, (100.0, 100.0), &transform);
        assert_eq!(moved.pixel(10, 10), [0, 0, 0, 0]);
        assert!(moved.pixel(150, 120)[3] > 0);
        assert_eq!(moved.pixel(100, 100)[3], 0);
    }
}
