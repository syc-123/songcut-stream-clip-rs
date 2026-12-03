//! Phase 2 export: songcut draws every frame and pipes it to FFmpeg, which only encodes.
//!
//! [`plan`] turns the files of `export::build_assets` into the same stack the phase 1 filter
//! graph (`export::build_command`) composited, step for step; [`encode`] renders the frames
//! on all cores and feeds them, in order, to an x264 encoder with the source's audio. Exports
//! the plan does not cover yet return `None` and keep the phase 1 filter graph.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use songcut_core::{canvas_size, py, theme_of, vinyl_seconds_per_turn};
use songcut_render::compose::{self, Frame};
use songcut_render::image::{Filter, Image};
use songcut_render::subtitles::{Cache, Canvas, Script};

use crate::export::{self, Assets, ExportJob};

/// One element of the stack, bottom to top.
pub enum Step {
    /// A still layer (straight RGBA) at (x, y); contrast-adaptive ones follow a brightness timeline.
    Layer { image: Image, x: i64, y: i64, adaptive: Option<Vec<u8>> },
    /// An ASS overlay drawn by songcut's subtitle renderer; scaled when the element is resized.
    Subtitles { script: Script, size: (u32, u32), x: i64, y: i64, adaptive: Option<Vec<u8>> },
    /// The cover, turning like a record (`period` seconds a turn) or still, cut by its mask.
    Cover { rgb: Vec<u8>, mask: Vec<u8>, width: usize, height: usize, period: f64, size: (u32, u32), x: i64, y: i64 },
}

pub struct Plan {
    pub width: usize,
    pub height: usize,
    pub fps: u32,
    pub frames: usize,
    pub base: Frame,
    pub steps: Vec<Step>,
}

fn load_png(path: &Path) -> Result<Image, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let decoded = image::load_from_memory(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let rgba = decoded.to_rgba8();
    Ok(Image::from_rgba(rgba.width(), rgba.height(), rgba.into_raw()))
}

fn load_gray(path: &Path) -> Result<(usize, usize, Vec<u8>), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let decoded = image::load_from_memory(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let gray = decoded.to_luma8();
    Ok((gray.width() as usize, gray.height() as usize, gray.into_raw()))
}

/// Whether songcut draws this export itself (`SONGCUT_RENDERER=ffmpeg` keeps phase 1).
pub fn supported(job: &ExportJob, assets: &Assets) -> bool {
    if std::env::var("SONGCUT_RENDERER").as_deref() == Ok("ffmpeg") {
        return false;
    }
    let theme = theme_of(&job.project);
    !(job.use_video || job.background.is_some() || theme == "immersive-lyrics" || assets.immersive.is_some())
}

/// Frames in a `duration`-second export at `fps` (trim keeps frames with pts < duration).
pub fn frame_count(duration: f64, fps: u32) -> usize {
    let mut count = (duration * f64::from(fps)).ceil() as usize;
    while count > 0 && (count - 1) as f64 / f64::from(fps) >= duration {
        count -= 1;
    }
    count.max(1)
}

/// The phase 1 stack (export::build_command) as compositing steps.
pub fn plan(job: &ExportJob, assets: &Assets, fps: u32) -> Result<Plan, String> {
    let path = &job.path;
    let project = &job.project;
    let theme = theme_of(project);
    let (canvas_w, canvas_h) = canvas_size(theme);
    let background = load_png(&path.join("layout-background.png"))?;
    let base = Frame::from_rgba(background.width as usize, background.height as usize, &background.data);
    let layout = &assets.layout;
    let round = |value: f64| value.round_ties_even() as i64;
    let contrast = |group: &str| -> Option<Vec<u8>> {
        job.adaptive_groups.iter().find(|(name, _)| name == group).map(|(_, values)| {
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
    for (key, transform) in &layout.items {
        if !transform.visible {
            continue;
        }
        let key = *key;
        if key == "cover" && assets.dynamic_cover {
            let ((x, y, width, height), _) = assets.cover_box.unwrap_or(((0, 0, 2, 2), 0));
            let source = load_png(&path.join("layout-cover-source.png"))?;
            let rgb: Vec<u8> = source.data.chunks_exact(4).flat_map(|px| [px[0], px[1], px[2]]).collect();
            let (mw, mh, mask) = load_gray(&path.join("layout-cover-mask.png"))?;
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
        if let Some((_, file)) = assets.layers.iter().find(|(name, _)| name == key) {
            let image = load_png(&path.join(file))?;
            let (ox, oy) = assets.offsets.iter().find(|(name, _)| name == key).map_or((0, 0), |(_, offset)| *offset);
            steps.push(Step::Layer {
                image,
                x: i64::from(ox),
                y: i64::from(oy),
                adaptive: if assets.adaptive_groups.iter().any(|g| g == key) { contrast(key) } else { None },
            });
        }
        if key == "lyrics" || key == "progress" {
            let text = std::fs::read_to_string(path.join(format!("layout-{key}.ass"))).map_err(|e| e.to_string())?;
            let spec = layout.spec(key);
            let (bx, by) = (spec["x"].as_f64().unwrap_or(0.0), spec["y"].as_f64().unwrap_or(0.0));
            let scale = transform.scale;
            steps.push(Step::Subtitles {
                script: Script::parse(&text),
                size: (
                    round(f64::from(canvas_w) * scale).max(2) as u32,
                    round(f64::from(canvas_h) * scale).max(2) as u32,
                ),
                x: round(bx + transform.x - bx * scale),
                y: round(by + transform.y - by * scale),
                adaptive: if assets.adaptive_groups.iter().any(|g| g == key) { contrast(key) } else { None },
            });
        }
    }
    Ok(Plan {
        width: canvas_w as usize,
        height: canvas_h as usize,
        fps,
        frames: frame_count(job.duration, fps),
        base,
        steps,
    })
}

/// The contrast mask of frame `n` (a 5 fps timeline, the last value held).
fn contrast_at(values: &[u8], n: usize, fps: u32) -> u8 {
    let index = (n * 5) / fps as usize;
    values.get(index).or(values.last()).copied().unwrap_or(0)
}

/// Per-thread scratch space.
#[derive(Default)]
pub struct Scratch {
    caches: Vec<Cache>,
    canvas: Option<Canvas>,
}

impl Plan {
    /// Frame `n` (time n / fps).
    pub fn render(&self, n: usize, scratch: &mut Scratch) -> Frame {
        let mut frame = self.base.clone();
        let fps = self.fps;
        // FFmpeg's frame time: pts * av_q2d(1/fps), and whole milliseconds for libass.
        let seconds = n as f64 * (1.0 / f64::from(fps));
        let millis = (seconds * 1000.0) as i64;
        let mut subtitles = 0;
        for step in &self.steps {
            match step {
                Step::Layer { image, x, y, adaptive } => match adaptive {
                    Some(values) => {
                        let mut data = image.data.clone();
                        compose::adapt(&mut data, contrast_at(values, n, fps));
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
                        compose::adapt(&mut layer, contrast_at(values, n, fps));
                    }
                    compose::overlay(&mut frame, &layer, lw, lh, lx, ly);
                }
                Step::Cover { rgb, mask, width, height, period, size, x, y } => {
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

/// The encoder: raw RGB frames on stdin, the source's audio, phase 1's x264 settings.
pub fn encoder_command(job: &ExportJob, ffmpeg: &Path, plan: &Plan, threads: usize) -> Vec<String> {
    let file = |name: &str| job.path.join(name).to_string_lossy().into_owned();
    let mut cmd: Vec<String> = vec![ffmpeg.to_string_lossy().into_owned()];
    cmd.extend(["-hide_banner", "-loglevel", "error", "-y"].map(String::from));
    cmd.extend(["-f", "rawvideo", "-pixel_format", "rgb24"].map(String::from));
    cmd.extend(["-video_size".to_string(), format!("{}x{}", plan.width, plan.height)]);
    cmd.extend(["-framerate".to_string(), plan.fps.to_string(), "-i".to_string(), "pipe:0".to_string()]);
    cmd.extend(["-threads".to_string(), threads.to_string(), "-i".to_string()]);
    cmd.push(job.source.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
    cmd.extend(["-map", "0:v", "-map", "1:a:0?", "-vf", "format=yuv420p"].map(String::from));
    cmd.extend(["-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-pix_fmt", "yuv420p", "-r"].map(String::from));
    cmd.push(plan.fps.to_string());
    cmd.extend(["-c:a", "aac", "-b:a", "192k", "-t"].map(String::from));
    cmd.push(format!("{:.6}", job.duration));
    cmd.extend(["-movflags", "+faststart", "-progress", "pipe:1", "-nostats"].map(String::from));
    cmd.push(file("output.mp4"));
    cmd
}

/// Render every frame on `workers` threads and write them in order to `sink`. Stops early
/// (returns Ok) when `stop` is set or the sink closes.
pub fn render_all(plan: &Plan, workers: usize, sink: &mut dyn Write, stop: &AtomicBool) -> std::io::Result<()> {
    let next = AtomicUsize::new(0);
    let done: Mutex<std::collections::BTreeMap<usize, Frame>> = Mutex::new(Default::default());
    let ready = std::sync::Condvar::new();
    let window = workers * 2 + 2;
    let written = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    std::thread::scope(|scope| -> std::io::Result<()> {
        for _ in 0..workers.max(1) {
            scope.spawn(|| {
                let mut scratch = Scratch::default();
                loop {
                    if stop.load(Ordering::Relaxed) || failed.load(Ordering::Relaxed) {
                        break;
                    }
                    // Don't run too far ahead of the writer.
                    while next.load(Ordering::Relaxed) >= written.load(Ordering::Relaxed) + window {
                        if stop.load(Ordering::Relaxed) || failed.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    if n >= plan.frames {
                        break;
                    }
                    let frame = plan.render(n, &mut scratch);
                    done.lock().unwrap_or_else(|e| e.into_inner()).insert(n, frame);
                    ready.notify_all();
                }
            });
        }
        let mut result = Ok(());
        for n in 0..plan.frames {
            let frame = {
                let mut queue = done.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(frame) = queue.remove(&n) {
                        break Some(frame);
                    }
                    if stop.load(Ordering::Relaxed) {
                        break None;
                    }
                    queue = ready
                        .wait_timeout(queue, std::time::Duration::from_millis(50))
                        .map(|(guard, _)| guard)
                        .unwrap_or_else(|e| e.into_inner().0);
                }
            };
            let Some(frame) = frame else { break };
            if let Err(error) = sink.write_all(&frame.data) {
                failed.store(true, Ordering::Relaxed);
                result = Err(error);
                break;
            }
            written.store(n + 1, Ordering::Relaxed);
        }
        failed.store(true, Ordering::Relaxed);
        result
    })
}

/// Workers for the frames: the cores left after the encoder's share.
pub fn worker_count() -> usize {
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    (cores - cores / 3).max(1)
}

/// Spawn the encoder, render into it, and report progress (0..1 of the duration).
pub fn encode(
    job: &ExportJob,
    ffmpeg: &Path,
    plan: &Plan,
    slot: &Mutex<Option<Child>>,
    progress: impl Fn(f64) + Send + Sync,
    stop: &AtomicBool,
) -> Result<(), String> {
    let command = encoder_command(job, ffmpeg, plan, export::export_threads());
    let mut process = crate::ffmpeg::command(Path::new(&command[0]));
    process
        .args(&command[1..])
        .current_dir(&job.path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = process.spawn().map_err(|e| format!("无法启动 FFmpeg：{e}"))?;
    let mut stdin = child.stdin.take().ok_or("FFmpeg 没有输入管道")?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
    let tail = Arc::new(Mutex::new(Vec::<String>::new()));
    let push = |tail: &Arc<Mutex<Vec<String>>>, line: String| {
        let mut lines = tail.lock().unwrap_or_else(|e| e.into_inner());
        lines.push(line);
        let excess = lines.len().saturating_sub(10);
        lines.drain(..excess);
    };
    let duration = job.duration;
    let rendered = std::thread::scope(|scope| {
        let errors = tail.clone();
        scope.spawn(move || {
            if let Some(stderr) = stderr {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    push(&errors, line.trim().to_string());
                }
            }
        });
        let progress_tail = tail.clone();
        let progress = &progress;
        scope.spawn(move || {
            if let Some(stdout) = stdout {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    let line = line.trim().to_string();
                    if let Some(value) = line.strip_prefix("out_time_us=") {
                        if let Ok(micros) = value.parse::<i64>() {
                            progress((micros as f64 / 1_000_000.0 / duration).min(1.0));
                        }
                    }
                    push(&progress_tail, line);
                }
            }
        });
        let mut writer = std::io::BufWriter::with_capacity(1 << 20, &mut stdin);
        let result = render_all(plan, worker_count(), &mut writer, stop).and_then(|_| writer.flush());
        drop(writer);
        drop(stdin);
        result
    });
    let status = slot.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(|child| child.wait());
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    let success = matches!(status, Some(Ok(status)) if status.success());
    if rendered.is_err() || !success || !job.path.join("output.mp4").is_file() {
        let lines = tail.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let last: Vec<String> = lines.iter().rev().take(5).rev().cloned().collect();
        let mut text = last.join(" ");
        if text.is_empty() {
            if let Err(error) = rendered {
                text = error.to_string();
            }
        }
        let text: String = text.chars().rev().take(900).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(format!("FFmpeg 合成失败：{text}"));
    }
    Ok(())
}

/// For tools: build the plan for an export folder made by `export::build_assets`.
pub fn plan_for(job: &ExportJob, assets: &Assets) -> Result<Plan, String> {
    plan(job, assets, export::export_fps(job))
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
        assert_eq!(contrast_at(&[1, 2, 3], 0, 30), 1);
        assert_eq!(contrast_at(&[1, 2, 3], 6, 30), 2);
        assert_eq!(contrast_at(&[1, 2, 3], 600, 30), 3);
    }
}
