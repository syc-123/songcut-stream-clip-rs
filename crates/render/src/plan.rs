//! The frame stack: every element of an export (or the browser preview) from bottom to top,
//! and [`Plan::render`], which draws frame n over the moving inputs (decoded video, colour
//! field). The export pipes these frames to x264; the preview puts them on the page's canvas.

use std::sync::{Arc, Mutex};

use serde_json::Value;
use songcut_core::{canvas_size, py, theme_of, vinyl_seconds_per_turn};

use crate::compose::{self, Frame};
use crate::image::{Filter, Image};
use crate::scene::Scene;
use crate::subtitles::{Cache, Canvas, Script};

/// One element of the stack, bottom to top.
pub enum Step {
    /// A still layer (straight RGBA) at (x, y); contrast-adaptive ones follow a brightness timeline.
    Layer { image: Image, x: i64, y: i64, adaptive: Option<Vec<u8>> },
    /// An ASS overlay drawn by songcut's subtitle renderer; scaled when the element is resized.
    Subtitles { script: Script, size: (u32, u32), x: i64, y: i64, adaptive: Option<Vec<u8>> },
    /// The cover, turning like a record (`period` seconds a turn) or still, cut by its mask.
    /// `rgb` is empty when the pixels come from the decoder (the source video).
    Cover { rgb: Vec<u8>, mask: Vec<u8>, width: usize, height: usize, period: f64, size: (u32, u32), x: i64, y: i64 },
    /// 沉浸歌词's other lines: drawn at half size, feathered by the lyric area's mask, scaled up.
    Dim {
        script: Script,
        half: (usize, usize),
        crop: (usize, usize, usize, usize),
        mask: Vec<u8>,
        size: (u32, u32),
        x: i64,
        y: i64,
    },
}

/// What one decoded frame brings.
#[derive(Default)]
pub struct Inputs {
    pub base: Option<Frame>,
    pub backdrop: Option<Frame>,
    pub cover: Option<Vec<u8>>,
}

/// How a frame's base is made.
pub enum Build {
    /// The still background, or the decoded base as is.
    Direct,
    /// 流光播放器's video ambient light: the half-size blurred frame scaled up, desaturated and
    /// covered by the background layer.
    Ambient(Image),
    /// 沉浸歌词's colour field: the small field scaled up (bicubic), then the backdrop.
    Fluid(Backdrop),
}

pub enum Backdrop {
    None,
    /// The still backdrop layer.
    Still(Image),
    /// The video, half size and blurred: scaled up, shaded, laid at the given alpha.
    Video {
        shade: f64,
        alpha: u8,
    },
}

/// Everything needed to draw any frame of an export or of the preview.
pub struct Plan {
    pub width: usize,
    pub height: usize,
    pub fps: u32,
    pub frames: usize,
    pub base: Frame,
    pub steps: Vec<Step>,
    /// 16 bits per channel (10-bit 沉浸歌词): rgb48le frames.
    pub deep: bool,
    pub build: Build,
    /// Scaled-up colour fields, by the small field's hash (shared by the workers).
    pub fields: Mutex<Vec<(u64, Arc<Frame>)>>,
    /// The contrast-adaptive steps (step index, element key), for [`Plan::set_tone`].
    pub adaptive: Vec<(usize, String)>,
    /// The lyrics' subtitles step, for [`Plan::set_lyrics`].
    pub lyrics: Option<usize>,
}

/// Frames in a `duration`-second export at `fps` (trim keeps frames with pts < duration).
pub fn frame_count(duration: f64, fps: u32) -> usize {
    let mut count = (duration * f64::from(fps)).ceil() as usize;
    while count > 0 && (count - 1) as f64 / f64::from(fps) >= duration {
        count -= 1;
    }
    count.max(1)
}

impl Plan {
    /// The phase 1 stack (the export's filter graph) as compositing steps, from the scene.
    /// `contrast`: the brightness timelines of the contrast-adaptive groups.
    pub fn from_scene(
        scene: &Scene,
        project: &Value,
        fps: u32,
        duration: f64,
        contrast: &[(String, Vec<f64>)],
    ) -> Plan {
        let theme = theme_of(project);
        let (canvas_w, canvas_h) = canvas_size(theme);
        let deep = scene.immersive.as_ref().is_some_and(|settings| settings.ten_bit);
        let background = &scene.background;
        let mut base = Frame::from_rgba(background.width as usize, background.height as usize, &background.data);
        if deep {
            base = base.to_deep();
        }
        let layout = &scene.layout;
        let round = |value: f64| value.round_ties_even() as i64;
        let timeline = |group: &str| -> Option<Vec<u8>> {
            contrast.iter().find(|(name, _)| name == group).map(|(_, values)| {
                values
                    .iter()
                    .map(|value| {
                        let clamped = py::min(py::Num::Int(1), py::max(py::Num::Int(0), py::Num::Float(*value))).f();
                        (clamped * 255.0).round_ties_even() as u8
                    })
                    .collect()
            })
        };
        let mut steps = Vec::new();
        let mut adaptive = Vec::new();
        let mut lyrics = None;
        for (key, transform) in &layout.items {
            if !transform.visible {
                continue;
            }
            let key = *key;
            if key == "cover" && scene.dynamic_cover {
                let ((x, y, width, height), _) = scene.cover_box.unwrap_or(((0, 0, 2, 2), 0));
                // Empty when the pixels come from the video (Inputs::cover).
                let rgb: Vec<u8> = scene
                    .cover_source
                    .as_ref()
                    .map(|source| source.data.as_chunks::<4>().0.iter().flat_map(|px| [px[0], px[1], px[2]]).collect())
                    .unwrap_or_default();
                let Some(cover_mask) = scene.cover_mask.as_ref() else { continue };
                let (mw, mh, mask) = (cover_mask.width as usize, cover_mask.height as usize, cover_mask.data.clone());
                let spec = layout.spec("cover");
                let (bx, by) = (spec["x"].as_f64().unwrap_or(0.0), spec["y"].as_f64().unwrap_or(0.0));
                let period = vinyl_seconds_per_turn(project.get("vinylSecondsPerTurn"));
                let rotating = matches!(theme, "vinyl-player" | "center-record" | "turntable-player") && period != 0.0;
                let scaled_w = round(width as f64 * transform.scale).max(2) as u32;
                let scaled_h = round(height as f64 * transform.scale).max(2) as u32;
                steps.push(Step::Cover {
                    rgb,
                    mask,
                    width: mw,
                    height: mh,
                    period: if rotating { period } else { 0.0 },
                    size: (scaled_w, scaled_h),
                    x: round(bx + transform.x + (x as f64 - bx) * transform.scale),
                    y: round(by + transform.y + (y as f64 - by) * transform.scale),
                });
            }
            if let Some(batch) = scene.batches.iter().find(|batch| batch.key == key) {
                if batch.adaptive {
                    adaptive.push((steps.len(), key.to_string()));
                }
                steps.push(Step::Layer {
                    image: batch.image.clone(),
                    x: i64::from(batch.offset.0),
                    y: i64::from(batch.offset.1),
                    adaptive: if batch.adaptive { timeline(key) } else { None },
                });
            }
            if let (true, Some(settings), Some(full_mask), Some(dim)) =
                (key == "lyrics", scene.immersive.as_ref(), scene.lyrics_mask.as_ref(), scene.dim_ass.as_ref())
            {
                // Same geometry as build_command's dim layer.
                let spec = layout.spec("lyrics");
                let (sx, sy) = (spec["x"].as_f64().unwrap_or(0.0), spec["y"].as_f64().unwrap_or(0.0));
                let scale = transform.scale;
                let (bx, by, bw, bh) = settings.lyrics_box;
                let half = |value: py::Num| value.f().div_euclid(2.0) as i64;
                let half_up = |value: py::Num| (-((-value.f()).div_euclid(2.0))) as i64;
                let (hw, hh) = (i64::from(canvas_w / 2), i64::from(canvas_h / 2));
                let left = half(bx).max(0);
                let top = half(by).max(0);
                let right = hw.min(half_up(bx + bw));
                let bottom = hh.min(half_up(by + bh));
                let (crop_w, crop_h) = ((right - left).max(2), (bottom - top).max(2));
                let (mw, mh) = (full_mask.width as usize, full_mask.height as usize);
                let full_mask = &full_mask.data;
                // scale=W/2:H/2:flags=area of a mask that only varies by row: average row pairs.
                let mut mask = vec![0u8; (crop_w * crop_h) as usize];
                for row in 0..crop_h {
                    let y = (top + row) as usize;
                    let value = |r: usize| u32::from(full_mask[(r.min(mh - 1)) * mw]);
                    let averaged = (value(2 * y) + value(2 * y + 1)).div_ceil(2) as u8;
                    mask[(row * crop_w) as usize..((row + 1) * crop_w) as usize].fill(averaged);
                }
                steps.push(Step::Dim {
                    script: Script::parse(dim),
                    half: (hw as usize, hh as usize),
                    crop: (left as usize, top as usize, crop_w as usize, crop_h as usize),
                    mask,
                    size: (
                        round(crop_w as f64 * 2.0 * scale).max(2) as u32,
                        round(crop_h as f64 * 2.0 * scale).max(2) as u32,
                    ),
                    x: round(sx + transform.x + ((left * 2) as f64 - sx) * scale),
                    y: round(sy + transform.y + ((top * 2) as f64 - sy) * scale),
                });
            }
            if key == "lyrics" || key == "progress" {
                let text = if key == "lyrics" { &scene.lyrics_ass } else { &scene.progress_ass };
                let spec = layout.spec(key);
                let (bx, by) = (spec["x"].as_f64().unwrap_or(0.0), spec["y"].as_f64().unwrap_or(0.0));
                let scale = transform.scale;
                if scene.adaptive_groups.iter().any(|g| g == key) {
                    adaptive.push((steps.len(), key.to_string()));
                }
                if key == "lyrics" {
                    lyrics = Some(steps.len());
                }
                steps.push(Step::Subtitles {
                    script: Script::parse(text),
                    size: (
                        round(f64::from(canvas_w) * scale).max(2) as u32,
                        round(f64::from(canvas_h) * scale).max(2) as u32,
                    ),
                    x: round(bx + transform.x - bx * scale),
                    y: round(by + transform.y - by * scale),
                    adaptive: if scene.adaptive_groups.iter().any(|g| g == key) { timeline(key) } else { None },
                });
            }
        }
        Plan {
            width: canvas_w as usize,
            height: canvas_h as usize,
            fps,
            frames: frame_count(duration, fps),
            base,
            steps,
            deep,
            build: Build::Direct,
            fields: Mutex::new(Vec::new()),
            adaptive,
            lyrics,
        }
    }

    /// Hold a contrast-adaptive element at one brightness tone (0 = light text, 1 = dark),
    /// whatever its timeline said: the live preview follows the background as it plays.
    pub fn set_tone(&mut self, group: &str, tone: f64) {
        let value = (tone.clamp(0.0, 1.0) * 255.0).round_ties_even() as u8;
        for (index, key) in &self.adaptive {
            if key != group {
                continue;
            }
            if let Some(Step::Layer { adaptive, .. } | Step::Subtitles { adaptive, .. }) = self.steps.get_mut(*index) {
                *adaptive = Some(vec![value]);
            }
        }
    }

    /// Swap the lyrics' subtitles (the live preview re-colours them for the background).
    pub fn set_lyrics(&mut self, text: &str) {
        if let Some(Step::Subtitles { script, .. }) = self.lyrics.and_then(|index| self.steps.get_mut(index)) {
            *script = Script::parse(text);
        }
    }
}

/// The contrast mask at timeline index `index` (5 per second, the last value held).
fn contrast_at(values: &[u8], index: usize) -> u8 {
    values.get(index).or(values.last()).copied().unwrap_or(0)
}

/// Per-thread scratch space.
#[derive(Default)]
pub struct Scratch {
    caches: Vec<Cache>,
    canvas: Option<Canvas>,
    half: Option<Canvas>,
}

impl Plan {
    /// Frame `n` (time n / fps) over the decoded `inputs`.
    pub fn render(&self, n: usize, inputs: &Inputs, scratch: &mut Scratch) -> Frame {
        // FFmpeg's frame time: pts * av_q2d(1/fps), and whole milliseconds for libass.
        let seconds = n as f64 * (1.0 / f64::from(self.fps));
        self.draw(seconds, (n * 5) / self.fps as usize, inputs, scratch)
    }

    /// The picture at any moment (the browser preview).
    pub fn render_at(&self, seconds: f64, inputs: &Inputs, scratch: &mut Scratch) -> Frame {
        let seconds = seconds.max(0.0);
        self.draw(seconds, (seconds * 5.0) as usize, inputs, scratch)
    }

    /// `contrast`: index into the 5-per-second brightness timelines.
    fn draw(&self, seconds: f64, contrast: usize, inputs: &Inputs, scratch: &mut Scratch) -> Frame {
        let mut frame = match (&inputs.base, &self.build) {
            (Some(small), Build::Ambient(background)) => {
                let mut frame = compose::ambient(small, self.width, self.height, 0.75);
                compose::overlay(
                    &mut frame,
                    &background.data,
                    background.width as usize,
                    background.height as usize,
                    0,
                    0,
                );
                frame
            }
            (Some(field), Build::Fluid(backdrop)) => {
                // The field changes 15 times a second: scale each one up once.
                let key = {
                    use std::hash::{Hash, Hasher};
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    field.data.hash(&mut hasher);
                    hasher.finish()
                };
                let cached = self
                    .fields
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, f)| f.clone());
                let big = match cached {
                    Some(found) => found,
                    None => {
                        let values = compose::to_floats(field);
                        let scale = if field.deep { 1.0 } else { 257.0 };
                        let values: Vec<f32> = values.iter().map(|v| v * scale).collect();
                        let made = Arc::new(compose::upscale_field(
                            &values,
                            field.width,
                            field.height,
                            self.width,
                            self.height,
                            self.deep,
                        ));
                        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                        fields.push((key, made.clone()));
                        let excess = fields.len().saturating_sub(16);
                        fields.drain(..excess);
                        made
                    }
                };
                let mut frame = (*big).clone();
                match (backdrop, &inputs.backdrop) {
                    (Backdrop::Still(image), _) => {
                        compose::overlay(&mut frame, &image.data, image.width as usize, image.height as usize, 0, 0)
                    }
                    (Backdrop::Video { shade, alpha }, Some(small)) => {
                        let pixels: Vec<u8> = if small.deep {
                            small
                                .data
                                .as_chunks::<2>()
                                .0
                                .iter()
                                .map(|v| ((u32::from(u16::from_le_bytes(*v)) + 128) / 257) as u8)
                                .collect()
                        } else {
                            small.data.clone()
                        };
                        if small.width * 2 == self.width && small.height * 2 == self.height {
                            compose::upscale2x_shade_blend(
                                &mut frame,
                                &pixels,
                                small.width,
                                small.height,
                                *shade,
                                *alpha,
                            );
                        } else {
                            let values: Vec<f32> = pixels.iter().map(|&v| f32::from(v)).collect();
                            let big = compose::resample(
                                &values,
                                small.width,
                                small.height,
                                self.width,
                                self.height,
                                compose::Kernel::Bilinear,
                            );
                            // colorchannelmixer rounds after scaling each channel.
                            let shaded: Vec<u8> = big
                                .iter()
                                .map(|v| ((v.round() as f64) * shade).round().clamp(0.0, 255.0) as u8)
                                .collect();
                            compose::blend_uniform(&mut frame, &shaded, *alpha);
                        }
                    }
                    _ => {}
                }
                frame
            }
            (Some(base), _) => {
                if self.deep {
                    base.to_deep()
                } else {
                    base.clone()
                }
            }
            _ => self.base.clone(),
        };
        let millis = (seconds * 1000.0) as i64;
        let mut subtitles = 0;
        for step in &self.steps {
            match step {
                Step::Layer { image, x, y, adaptive } => match adaptive {
                    Some(values) => {
                        let mut data = image.data.clone();
                        compose::adapt(&mut data, contrast_at(values, contrast));
                        compose::overlay(&mut frame, &data, image.width as usize, image.height as usize, *x, *y);
                    }
                    None => {
                        compose::overlay(&mut frame, &image.data, image.width as usize, image.height as usize, *x, *y)
                    }
                },
                Step::Subtitles { script, size, x, y, adaptive } => {
                    if scratch.caches.len() <= subtitles {
                        scratch.caches.push(Cache::default());
                    }
                    let canvas = scratch.canvas.get_or_insert_with(|| Canvas::new(self.width, self.height));
                    canvas.clear();
                    script.render(millis, &mut scratch.caches[subtitles], canvas);
                    subtitles += 1;
                    let Some((x0, y0, x1, y1)) = canvas.dirty() else { continue };
                    let full = (*size == (self.width as u32, self.height as u32)).then_some(());
                    let (mut layer, lw, lh, lx, ly) = if full.is_some() {
                        // Only the drawn rectangle, at its place.
                        let rect = canvas.straight_rect(x0, y0, x1, y1);
                        (rect, x1 - x0, y1 - y0, *x + x0 as i64, *y + y0 as i64)
                    } else {
                        let image = canvas.to_image().resize(size.0, size.1, Filter::Bilinear, None);
                        (image.data, size.0 as usize, size.1 as usize, *x, *y)
                    };
                    if let Some(values) = adaptive {
                        compose::adapt(&mut layer, contrast_at(values, contrast));
                    }
                    compose::overlay(&mut frame, &layer, lw, lh, lx, ly);
                }
                Step::Dim { script, half, crop, mask, size, x, y } => {
                    if scratch.caches.len() <= subtitles {
                        scratch.caches.push(Cache::default());
                    }
                    let canvas = scratch.half.get_or_insert_with(|| Canvas::new(half.0, half.1));
                    canvas.clear();
                    script.render(millis, &mut scratch.caches[subtitles], canvas);
                    subtitles += 1;
                    if canvas.dirty().is_none() {
                        continue;
                    }
                    let (left, top, cw, ch) = *crop;
                    // Phase 1: colours and alpha drawn on black, alpha × mask (blend multiply,
                    // truncating), then unpremultiply by the new alpha (truncating, max 255).
                    let mut layer = vec![0u8; cw * ch * 4];
                    for row in 0..ch {
                        for col in 0..cw {
                            let px = &canvas.data[((top + row) * canvas.width + left + col) * 4..][..4];
                            let alpha = u32::from(px[3]) * u32::from(mask[row * cw + col]) / 255;
                            let out = &mut layer[(row * cw + col) * 4..][..4];
                            out[3] = alpha as u8;
                            for c in 0..3 {
                                let premultiplied = u32::from(px[c]);
                                out[c] = if alpha > 0 && alpha < 255 {
                                    (premultiplied * 255 / alpha).min(255) as u8
                                } else {
                                    premultiplied as u8
                                };
                            }
                        }
                    }
                    let image =
                        Image::from_rgba(cw as u32, ch as u32, layer).resize(size.0, size.1, Filter::Bilinear, None);
                    compose::overlay(&mut frame, &image.data, size.0 as usize, size.1 as usize, *x, *y);
                }
                Step::Cover { rgb, mask, width, height, period, size, x, y } => {
                    let rgb = match (&inputs.cover, rgb.is_empty()) {
                        (Some(pixels), true) => pixels,
                        (None, true) => continue,
                        _ => rgb,
                    };
                    let pixels = if *period != 0.0 {
                        // rotate=2*PI*t/period, evaluated left to right like av_expr.
                        let angle = 2.0 * std::f64::consts::PI * seconds / period;
                        compose::rotate(rgb, *width, *height, angle)
                    } else {
                        rgb.clone()
                    };
                    let rgba = compose::alphamerge(&pixels, mask);
                    if *size == (*width as u32, *height as u32) {
                        compose::overlay(&mut frame, &rgba, *width, *height, *x, *y);
                    } else {
                        let image = Image::from_rgba(*width as u32, *height as u32, rgba).resize(
                            size.0,
                            size.1,
                            Filter::Lanczos,
                            None,
                        );
                        compose::overlay(&mut frame, &image.data, size.0 as usize, size.1 as usize, *x, *y);
                    }
                }
            }
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_counts_follow_trim() {
        assert_eq!(frame_count(2.0, 30), 60);
        assert_eq!(frame_count(2.01, 30), 61);
        assert_eq!(frame_count(0.01, 30), 1);
    }

    #[test]
    fn contrast_holds_the_last_value() {
        assert_eq!(contrast_at(&[1, 2, 3], 0), 1);
        assert_eq!(contrast_at(&[1, 2, 3], 1), 2);
        assert_eq!(contrast_at(&[1, 2, 3], 100), 3);
    }
}
