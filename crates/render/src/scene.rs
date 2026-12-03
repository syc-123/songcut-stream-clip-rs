//! An export's pictures, in memory: the background, the still layers (combined and cropped the
//! way the phase 1 filter graph wants them), the ASS overlays, the cover's mask and source,
//! 沉浸歌词's settings. The export writes them to files; the frame plan (`plan.rs`) and the
//! browser preview use them directly.

use serde_json::Value;
use songcut_core::py::{self, Num};
use songcut_core::themes::portrait;
use songcut_core::{canvas_size, theme_of, Layout};

use crate::ass::{ass_text, Only};
use crate::draw::Draw;
use crate::image::{Filter, Gray, Image};
use crate::layers::{clip_to_box, transform_layer, LayoutRenderer};

pub const ROTATING_COVER: [&str; 3] = ["vinyl-player", "center-record", "turntable-player"];

/// 沉浸歌词 settings.
#[derive(Clone, Debug)]
pub struct Immersive {
    pub geq: String,
    pub ten_bit: bool,
    pub backdrop: bool,
    pub video_backdrop: bool,
    pub backdrop_blur: i64,
    pub lyrics_box: (Num, Num, Num, Num),
    /// The field's three colours and whether it flows (what `geq` computes).
    pub colors: [[u8; 3]; 3],
    pub flowing: bool,
}

impl Immersive {
    /// The colour field at `seconds` as FFmpeg's geq makes it: FLUID_SIZE, 16 bits, updated
    /// FLUID_FPS times a second.
    pub fn field(&self, seconds: f64) -> crate::compose::Frame {
        let (width, height) = portrait::FLUID_SIZE;
        let fps = f64::from(portrait::FLUID_FPS);
        let t = if self.flowing { (seconds * fps).floor() / fps } else { 0.0 };
        let mut data = Vec::with_capacity((width * height * 6) as usize);
        for y in 0..height {
            for x in 0..width {
                let u = (f64::from(x) + 0.5) / f64::from(width);
                let v = (f64::from(y) + 0.5) / f64::from(height);
                for value in portrait::fluid_color(&self.colors, u, v, t) {
                    let level = (value * 65535.0 / 255.0).round().clamp(0.0, 65535.0) as u16;
                    data.extend_from_slice(&level.to_le_bytes());
                }
            }
        }
        crate::compose::Frame { width: width as usize, height: height as usize, data, deep: true }
    }
}

/// A still layer (or several combined), cropped to its content.
#[derive(Clone, Debug)]
pub struct Batch {
    /// The element whose depth it sits at (the last of the combined ones).
    pub key: String,
    /// File name in the export folder (`layout-layer-<key>.png`, `layout-batch-<n>.png`,
    /// `-crop` when cropped).
    pub file: String,
    pub image: Image,
    pub offset: (u32, u32),
    /// Contrast-adaptive layers are kept whole and have no offset entry.
    pub adaptive: bool,
}

/// Everything an export draws that does not move by itself.
#[derive(Clone, Debug)]
pub struct Scene {
    pub theme: String,
    pub layout: Layout,
    /// The renderer's background as painted (FFmpeg lays it over moving bases).
    pub background_layer: Image,
    /// `layout-background.png`: the background with the still layers below every moving
    /// element combined in, when the background itself is still; otherwise `background_layer`.
    pub background: Image,
    pub artwork: Image,
    pub lyrics_ass: String,
    pub progress_ass: String,
    /// 沉浸歌词: the other lines, the lyric area's feathering column mask, the settings.
    pub dim_ass: Option<String>,
    pub lyrics_mask: Option<Gray>,
    pub immersive: Option<Immersive>,
    pub dynamic_cover: bool,
    pub cover_box: Option<((i64, i64, i64, i64), i64)>,
    pub cover_mask: Option<Gray>,
    /// The still cover's pixels (when the cover does not come from the video).
    pub cover_source: Option<Image>,
    pub batches: Vec<Batch>,
    pub adaptive_groups: Vec<String>,
}

/// Where the animated cover sits: (x, y, width, height) and the corner radius (-1 = circle).
pub fn cover_box(theme: &str, layout: &Layout) -> ((i64, i64, i64, i64), i64) {
    let rounded = |key: &str| {
        let (x, y, w, h) = layout.group_box(key);
        let r = |v: f64| v.round_ties_even() as i64;
        (r(x), r(y), r(w), r(h))
    };
    match theme {
        "flow-player" => (rounded("cover"), 12),
        "immersive-lyrics" => (rounded("cover"), portrait::COVER_RADIUS as i64),
        "hydrogen-player" => ((78, 130, 420, 420), 0),
        "center-record" => ((800, 250, 320, 320), -1),
        "vinyl-player" => ((400, 360, 300, 300), -1),
        _ => ((340, 367, 400, 400), -1), // turntable-player
    }
}

thread_local! {
    /// The last build's painted elements (before the free layout moves them), by
    /// [`painted_key`] and element.
    static PAINTED: std::cell::RefCell<Vec<(u64, std::rc::Rc<Image>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Everything a painted element can depend on: the whole project except where the free layout
/// puts each element (x, y, scale), the video switch and whether the cover is cut out.
fn painted_key(project: &Value, use_video: bool, dynamic_cover: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (use_video, dynamic_cover, crate::fonts::generation()).hash(&mut hasher);
    let Value::Object(map) = project else {
        project.to_string().hash(&mut hasher);
        return hasher.finish();
    };
    for (key, value) in map {
        key.hash(&mut hasher);
        if key == "layouts" {
            let mut placed = value.clone();
            if let Value::Object(themes) = &mut placed {
                for elements in themes.values_mut().filter_map(Value::as_object_mut) {
                    for element in elements.values_mut().filter_map(Value::as_object_mut) {
                        for moved in ["x", "y", "scale"] {
                            element.remove(moved);
                        }
                    }
                }
            }
            placed.to_string().hash(&mut hasher);
        } else {
            value.to_string().hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// What the scene depends on besides the project.
#[derive(Clone, Debug, Default)]
pub struct SceneOptions {
    pub duration: f64,
    /// The cover comes from the source video.
    pub use_video: bool,
    /// A dynamic background video is laid under everything.
    pub background_video: bool,
    /// The lyrics' brightness timeline (contrast-adaptive ASS colours).
    pub contrast: Option<Vec<f64>>,
    /// Groups following the background's brightness.
    pub adaptive_groups: Vec<String>,
}

pub fn build_scene(project: &Value, options: &SceneOptions) -> Scene {
    let theme = theme_of(project);
    let use_video = options.use_video;
    let renderer = LayoutRenderer::new(project, use_video);
    let layout = renderer.layout.clone();
    let lyrics_ass = ass_text(project, options.duration, Only::Lyrics, options.contrast.as_deref());
    let progress_ass = ass_text(project, options.duration, Only::Progress, None);
    let mut dim_ass = None;
    let mut lyrics_mask = None;
    let mut immersive = None;
    if theme == "immersive-lyrics" {
        dim_ass = Some(ass_text(project, options.duration, Only::LyricsDim, None));
        let transform = layout.get("lyrics").cloned();
        let sizes = transform.as_ref().map(|t| t.sizes.clone()).unwrap_or_default();
        let settings = transform.as_ref().map(|t| t.options.clone()).unwrap_or_default();
        let frame = portrait::lyric_frame(theme, layout.group_box("lyrics"), &sizes, &settings);
        let column = portrait::lyrics_mask_column(&frame);
        let mut mask = Gray::new(1080, 1920);
        for (y, value) in column.iter().enumerate() {
            mask.data[y * 1080..(y + 1) * 1080].fill(*value);
        }
        lyrics_mask = Some(mask);
        let mut dark = project.clone();
        if let Value::Object(map) = &mut dark {
            map.insert("hydrogenAppearance".into(), serde_json::json!("dark"));
        }
        let colors = crate::layers::display_colors(&dark);
        let flowing = project.get("immersiveFlow") != Some(&Value::Bool(false));
        immersive = Some(Immersive {
            geq: portrait::fluid_geq(&colors, flowing),
            colors,
            flowing,
            ten_bit: project.get("immersive10bit") == Some(&Value::Bool(true)),
            backdrop: renderer.background.alpha_bbox().is_some(),
            video_backdrop: use_video && project.get("immersiveVideoBackdrop") != Some(&Value::Bool(false)),
            backdrop_blur: portrait::backdrop_blur(project),
            lyrics_box: layout.group_box_num("lyrics"),
        });
    }

    let cover_visible = layout.get("cover").is_some_and(|t| t.visible);
    let dynamic_cover = cover_visible && (use_video || ROTATING_COVER.contains(&theme));
    let mut cover = None;
    let mut cover_mask = None;
    let mut cover_source = None;
    if dynamic_cover {
        let ((x, y, width, height), radius) = cover_box(theme, &layout);
        let (w, h) = (width.max(0) as u32, height.max(0) as u32);
        let mut mask = Gray::new(w, h);
        {
            let mut draw = Draw::new(&mut mask);
            let area = [0.0, 0.0, width as f64 - 1.0, height as f64 - 1.0];
            if radius < 0 {
                draw.ellipse(area, Some(255), None, 1);
            } else if radius > 0 {
                draw.rounded_rectangle(area, radius as f64, Some(255), None, 1);
            } else {
                draw.rectangle(area, Some(255), None, 1);
            }
        }
        if !use_video {
            let mut backing = Image::filled(w, h, [0x17, 0x26, 0x31, 255]);
            backing.alpha_composite(&renderer.artwork.resize(w, h, Filter::Lanczos, None), 0, 0);
            cover_source = Some(backing);
        }
        cover = Some(((x, y, width, height), radius));
        cover_mask = Some(mask);
    }

    // Each element painted, cut out / clipped and moved by the free layout. The painted picture
    // does not depend on where the layout moves it, so the live preview keeps the last build's
    // pictures while an element is dragged or scaled.
    let paint_key = painted_key(project, use_video, dynamic_cover);
    let previous = PAINTED.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
    let mut painted: Vec<(u64, std::rc::Rc<Image>)> = Vec::new();
    let mut layers: Vec<(String, Image)> = Vec::new();
    for (key, transform) in &layout.items {
        if !transform.visible || *key == "lyrics" {
            continue;
        }
        let spec = layout.spec(key);
        let bounds = (spec["x"].as_f64().unwrap_or(0.0), spec["y"].as_f64().unwrap_or(0.0));
        let element_key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (paint_key, *key).hash(&mut hasher);
            hasher.finish()
        };
        if let Some((_, image)) = previous.iter().find(|(k, _)| *k == element_key) {
            layers.push((key.to_string(), transform_layer(image, bounds, transform)));
            painted.push((element_key, image.clone()));
            continue;
        }
        let mut image = if *key == "progress" { renderer.progress_layer() } else { renderer.paint(key, 0.0) };
        if *key == "cover" && dynamic_cover {
            if let (Some(((x, y, _, _), _)), Some(mask)) = (cover, &cover_mask) {
                Draw::new(&mut image).bitmap(x as i32, y as i32, mask, [0, 0, 0, 0]);
            }
            if theme == "vinyl-player" {
                Draw::new(&mut image).ellipse([399.0, 359.0, 701.0, 661.0], None, Some([241, 230, 208, 188]), 5);
            }
        }
        if spec.get("resizable").is_some_and(py::truthy) && spec.get("clip") != Some(&Value::Bool(false)) {
            image = clip_to_box(&image, layout.group_box(key));
        }
        layers.push((key.to_string(), transform_layer(&image, bounds, transform)));
        painted.push((element_key, std::rc::Rc::new(image)));
    }
    PAINTED.with(|cell| *cell.borrow_mut() = painted);

    // Pre-combine consecutive still layers, keeping their order. The animated cover, the ASS
    // overlays and contrast-adaptive groups stay at their own depth. Still layers below every
    // moving element go straight into the background when the background is that still image.
    let adaptive = &options.adaptive_groups;
    let static_base =
        !(theme == "immersive-lyrics" || options.background_video || (theme == "flow-player" && use_video));
    let mut background = static_base.then(|| renderer.background.clone());
    let (canvas_w, canvas_h) = canvas_size(theme);
    let mut moving_seen = false;
    // (element key, file name, picture): Python's `batches` dict.
    let mut combined: Vec<(String, String, Image)> = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    let layer_of = |key: &str| layers.iter().find(|(name, _)| name == key).map(|(_, image)| image);
    let flush = |pending: &mut Vec<String>,
                 moving_seen: bool,
                 background: &mut Option<Image>,
                 combined: &mut Vec<(String, String, Image)>| {
        if pending.is_empty() {
            return;
        }
        if let (Some(background), false) = (background.as_mut(), moving_seen) {
            for item in pending.iter() {
                if let Some(layer) = layer_of(item) {
                    background.alpha_composite(layer, 0, 0);
                }
            }
            pending.clear();
            return;
        }
        let (name, image) = if pending.len() == 1 {
            let image = layer_of(&pending[0]).cloned().unwrap_or_else(|| Image::new(canvas_w, canvas_h));
            (format!("layout-layer-{}.png", pending[0]), image)
        } else {
            let mut image = Image::new(canvas_w, canvas_h);
            for item in pending.iter() {
                if let Some(layer) = layer_of(item) {
                    image.alpha_composite(layer, 0, 0);
                }
            }
            (format!("layout-batch-{}.png", combined.len()), image)
        };
        let last = pending.last().cloned().unwrap_or_default();
        combined.push((last, name, image));
        pending.clear();
    };
    for (key, transform) in &layout.items {
        if !transform.visible {
            continue;
        }
        let key = key.to_string();
        if (key == "cover" && dynamic_cover) || adaptive.contains(&key) || key == "lyrics" || key == "progress" {
            flush(&mut pending, moving_seen, &mut background, &mut combined);
            moving_seen = true;
        }
        if layers.iter().any(|(name, _)| *name == key) {
            pending.push(key.clone());
        }
        if key == "progress" || adaptive.contains(&key) {
            flush(&mut pending, moving_seen, &mut background, &mut combined);
        }
    }
    flush(&mut pending, moving_seen, &mut background, &mut combined);

    // Each still layer keeps only the rectangle with content (plus a margin, on even pixels so
    // chroma subsampling lines up); empty ones are dropped. Contrast-adaptive layers stay full.
    let mut batches = Vec::new();
    for (key, file, image) in combined {
        if adaptive.contains(&key) {
            batches.push(Batch { key, file, image, offset: (0, 0), adaptive: true });
            continue;
        }
        let Some((c0, c1, c2, c3)) = image.alpha_bbox() else { continue };
        let left = ((c0 as i64 - 8).div_euclid(2) * 2).max(0) as u32;
        let top = ((c1 as i64 - 8).div_euclid(2) * 2).max(0) as u32;
        let right = ((-(-(c2 as i64 + 8)).div_euclid(2)) * 2).min(i64::from(canvas_w)) as u32;
        let bottom = ((-(-(c3 as i64 + 8)).div_euclid(2)) * 2).min(i64::from(canvas_h)) as u32;
        if (left, top, right, bottom) != (0, 0, canvas_w, canvas_h) {
            let cropped = image.crop(f64::from(left), f64::from(top), f64::from(right), f64::from(bottom));
            batches.push(Batch {
                key,
                file: file.replace(".png", "-crop.png"),
                image: cropped,
                offset: (left, top),
                adaptive: false,
            });
        } else {
            batches.push(Batch { key, file, image, offset: (left, top), adaptive: false });
        }
    }
    Scene {
        theme: theme.to_string(),
        layout,
        background: background.unwrap_or_else(|| renderer.background.clone()),
        background_layer: renderer.background.clone(),
        artwork: renderer.artwork.clone(),
        lyrics_ass,
        progress_ass,
        dim_ass,
        lyrics_mask,
        immersive,
        dynamic_cover,
        cover_box: cover,
        cover_mask,
        cover_source,
        batches,
        adaptive_groups: options.adaptive_groups.clone(),
    }
}
