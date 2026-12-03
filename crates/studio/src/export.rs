//! The video export (studio/export.py): still layers from the Rust renderer + ASS animation,
//! composed by FFmpeg. No video frame passes through this process.

use std::path::{Path, PathBuf};

use serde_json::Value;
use songcut_core::py::{self, Num};
use songcut_core::themes::{contrast, portrait};
use songcut_core::{canvas_size, theme_of, vinyl_seconds_per_turn, Layout};
use songcut_render::ass::{alpha_ass_text, platform_newlines};
use songcut_render::fonts;
use songcut_render::image::{Gray, Image};
use songcut_render::layers::ambient_blur;
use songcut_render::scene::{self, Scene, SceneOptions, ROTATING_COVER};

pub const VIDEO_FPS: u32 = 60; // source video drives the cover: keep its motion smooth
pub const STILL_FPS: u32 = 30; // audio + cover: only ASS and the rotating record move

/// Placement of the source video in the cover editor (validated in the request).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub dx: f64,
    pub dy: f64,
    pub dw: f64,
    pub dh: f64,
}

/// What an export needs (the Python job dict).
#[derive(Clone, Debug)]
pub struct ExportJob {
    pub path: PathBuf,
    pub project: Value,
    pub duration: f64,
    pub use_video: bool,
    pub placement: Option<Placement>,
    pub source: Option<PathBuf>,
    pub background: Option<PathBuf>,
    /// Brightness timelines of the contrast-adaptive groups, in group order.
    pub adaptive_groups: Vec<(String, Vec<f64>)>,
}

pub use songcut_render::scene::Immersive;

/// The files build_assets wrote, and what build_command needs to know about them.
#[derive(Clone, Debug)]
pub struct Assets {
    pub layout: Layout,
    /// Still inputs in compositing order: (element key, file name).
    pub layers: Vec<(String, String)>,
    pub offsets: Vec<(String, (u32, u32))>,
    pub cover_box: Option<((i64, i64, i64, i64), i64)>,
    pub fonts: bool,
    pub dynamic_cover: bool,
    pub adaptive_groups: Vec<String>,
    pub immersive: Option<Immersive>,
}

pub fn export_fps(job: &ExportJob) -> u32 {
    if job.use_video {
        VIDEO_FPS
    } else {
        STILL_FPS
    }
}

fn write_png(path: &Path, width: u32, height: u32, data: &[u8], color: image::ExtendedColorType) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("写入 {} 失败：{e}", path.display()))?;
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        std::io::BufWriter::new(file),
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Adaptive,
    );
    image::ImageEncoder::write_image(encoder, data, width, height, color).map_err(|e| e.to_string())
}

fn save_rgba(path: &Path, image: &Image) -> Result<(), String> {
    write_png(path, image.width, image.height, &image.data, image::ExtendedColorType::Rgba8)
}

fn save_rgb(path: &Path, image: &Image) -> Result<(), String> {
    let rgb: Vec<u8> = image.data.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    write_png(path, image.width, image.height, &rgb, image::ExtendedColorType::Rgb8)
}

fn save_gray(path: &Path, gray: &Gray) -> Result<(), String> {
    write_png(path, gray.width, gray.height, &gray.data, image::ExtendedColorType::L8)
}

fn write_text(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, platform_newlines(text)).map_err(|e| format!("写入 {} 失败：{e}", path.display()))
}

/// Copy the font files chosen in the free layout so libass uses exactly those fonts.
fn copy_fonts(layout: &Layout, folder: &Path) -> bool {
    let registry = fonts::registry();
    let mut copied = false;
    for (_, transform) in &layout.items {
        let Some(family) = transform.font.as_deref().filter(|family| !family.is_empty()) else { continue };
        for bold in [false, true] {
            if let Some(face) = registry.font_face(family, bold) {
                let _ = std::fs::create_dir_all(folder);
                if let Some(name) = face.path.file_name() {
                    let target = folder.join(name);
                    if !target.exists() {
                        let _ = std::fs::copy(&face.path, &target);
                    }
                }
                copied = true;
            }
        }
    }
    copied
}

/// export.build_assets: still layers, cover mask / source, ASS files, contrast masks, fonts.
pub fn build_assets(job: &ExportJob, contrast: Option<&[f64]>) -> Result<Assets, String> {
    let scene = build_scene(job, contrast);
    write_scene(job, &scene)
}

/// The export's pictures in memory (songcut_render::scene).
pub fn build_scene(job: &ExportJob, contrast: Option<&[f64]>) -> Scene {
    scene::build_scene(
        &job.project,
        &SceneOptions {
            duration: job.duration,
            use_video: job.use_video,
            background_video: job.background.is_some(),
            contrast: contrast.map(<[f64]>::to_vec),
            adaptive_groups: job.adaptive_groups.iter().map(|(group, _)| group.clone()).collect(),
        },
    )
}

/// Write the scene's files into the export folder (what the phase 1 filter graph reads).
pub fn write_scene(job: &ExportJob, scene: &Scene) -> Result<Assets, String> {
    let path = &job.path;
    save_rgba(&path.join("layout-background.png"), &scene.background)?;
    for (key, text) in [("lyrics", &scene.lyrics_ass), ("progress", &scene.progress_ass)] {
        write_text(&path.join(format!("layout-{key}.ass")), text)?;
        write_text(&path.join(format!("layout-{key}-alpha.ass")), &alpha_ass_text(text))?;
    }
    if let Some(dim) = &scene.dim_ass {
        write_text(&path.join("layout-lyrics-dim.ass"), dim)?;
        write_text(&path.join("layout-lyrics-dim-alpha.ass"), &alpha_ass_text(dim))?;
    }
    if let Some(mask) = &scene.lyrics_mask {
        save_gray(&path.join("layout-lyrics-mask.png"), mask)?;
    }
    if let Some(mask) = &scene.cover_mask {
        save_gray(&path.join("layout-cover-mask.png"), mask)?;
    }
    if let Some(source) = &scene.cover_source {
        save_rgb(&path.join("layout-cover-source.png"), source)?;
    }
    for (group, values) in &job.adaptive_groups {
        let bytes: Vec<u8> = values
            .iter()
            .flat_map(|value| {
                let clamped = py::min(Num::Int(1), py::max(Num::Int(0), Num::Float(*value))).f();
                [(clamped * 255.0).round_ties_even() as u8; 4]
            })
            .collect();
        std::fs::write(path.join(format!("layout-contrast-{group}.raw")), bytes).map_err(|e| e.to_string())?;
    }
    let mut files = Vec::new();
    let mut offsets = Vec::new();
    for batch in &scene.batches {
        save_rgba(&path.join(&batch.file), &batch.image)?;
        files.push((batch.key.clone(), batch.file.clone()));
        if !batch.adaptive {
            offsets.push((batch.key.clone(), batch.offset));
        }
    }
    let fonts = copy_fonts(&scene.layout, &path.join("fonts"));
    Ok(Assets {
        layout: scene.layout.clone(),
        layers: files,
        offsets,
        cover_box: scene.cover_box,
        fonts,
        dynamic_cover: scene.dynamic_cover,
        adaptive_groups: scene.adaptive_groups.clone(),
        immersive: scene.immersive.clone(),
    })
}

/// Threads for the filter graph and the video decoders: one per CPU core (2-16).
pub fn export_threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(2, 16)
}

fn f6(value: f64) -> String {
    format!("{value:.6}")
}

/// export.build_command: the FFmpeg command line (run with the job folder as working directory).
pub fn build_command(job: &ExportJob, ffmpeg: &Path, fps: u32, assets: &Assets, threads: usize) -> Vec<String> {
    let path = &job.path;
    let project = &job.project;
    let theme = theme_of(project);
    let duration = job.duration;
    let (canvas_w, canvas_h) = canvas_size(theme);
    let threads = threads.to_string();
    let file = |name: &str| path.join(name).to_string_lossy().into_owned();
    let still = ["-threads".to_string(), "1".to_string(), "-i".to_string()];
    // With a video source the still background stays a looped image input (built from one
    // frame with hold(), the ASS layers came out one frame early at 60 fps).
    let looped_base = job.use_video && job.background.is_none() && !matches!(theme, "flow-player" | "immersive-lyrics");
    let base_input: Vec<String> = if looped_base {
        ["-loop", "1", "-framerate", &fps.to_string(), "-t", &f6(duration), "-threads", "1", "-i"]
            .map(String::from)
            .to_vec()
    } else {
        still.to_vec()
    };
    let mut cmd: Vec<String> = vec![
        ffmpeg.to_string_lossy().into_owned(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-filter_complex_threads".into(),
        threads.clone(),
    ];
    cmd.extend(base_input);
    cmd.push(file("layout-background.png"));
    cmd.extend(["-threads".to_string(), threads.clone(), "-i".to_string()]);
    cmd.push(job.source.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
    let mut index = 2;
    let mut inputs: Vec<(String, usize)> = Vec::new();
    let input = |inputs: &[(String, usize)], key: &str| inputs.iter().find(|(name, _)| name == key).map(|(_, i)| *i);
    if let Some(background) = &job.background {
        inputs.push(("background_video".into(), index));
        index += 1;
        cmd.extend(["-stream_loop", "-1", "-t", &f6(duration), "-threads", &threads, "-i"].map(String::from));
        cmd.push(background.to_string_lossy().into_owned());
    }
    for group in &assets.adaptive_groups {
        inputs.push((format!("contrast_{group}"), index));
        index += 1;
        cmd.extend(
            ["-f", "rawvideo", "-pixel_format", "gray", "-video_size", "2x2", "-framerate", "5", "-i"]
                .map(String::from),
        );
        cmd.push(file(&format!("layout-contrast-{group}.raw")));
    }
    for (key, name) in &assets.layers {
        inputs.push((key.clone(), index));
        index += 1;
        cmd.extend(still.clone());
        cmd.push(file(name));
    }
    let immersive = assets.immersive.as_ref();
    let ten_bit = immersive.is_some_and(|settings| settings.ten_bit);
    if immersive.is_some() {
        inputs.push(("lyrics_mask".into(), index));
        index += 1;
        cmd.extend(still.clone());
        cmd.push(file("layout-lyrics-mask.png"));
    }
    if assets.dynamic_cover {
        inputs.push(("mask".into(), index));
        index += 1;
        cmd.extend(still.clone());
        cmd.push(file("layout-cover-mask.png"));
        if !job.use_video {
            inputs.push(("cover_source".into(), index));
            cmd.extend(still.clone());
            cmd.push(file("layout-cover-source.png"));
        }
    }

    let mut graph: Vec<String> = Vec::new();
    // A one-frame still input as a full-length stream at the export frame rate.
    let hold = |index: usize, pixel_format: &str| {
        format!(
            "[{index}:v]format={pixel_format},loop=loop=-1:size=1,settb=1/{fps},setpts=N,trim=duration={}",
            f6(duration)
        )
    };

    if matches!(theme, "flow-player" | "vinyl-player") && job.background.is_some() {
        let radius = contrast::background_blur(project);
        let blur_filter = if radius != 0.0 { format!(",gblur=sigma={}", py::format_g(radius)) } else { String::new() };
        graph.push(format!(
            "[{}:v]fps={fps},scale=1920:1080:force_original_aspect_ratio=increase,crop=1920:1080,setsar=1{blur_filter},format=rgba[base0]",
            input(&inputs, "background_video").unwrap_or(0)
        ));
        if assets.dynamic_cover && job.use_video {
            graph.push("[1:v]null[cover_src]".into());
        }
    } else if theme == "flow-player" && job.use_video {
        graph.push(if assets.dynamic_cover {
            "[1:v]split=2[ambient_src][cover_src]".into()
        } else {
            "[1:v]null[ambient_src]".into()
        });
        let blur = ambient_blur(project); // px at full size; blurred at half size like the preview
        let blur_filter =
            if blur != 0.0 { format!("gblur=sigma={},", py::format_g(blur / 2.0)) } else { String::new() };
        graph.push(format!(
            "[ambient_src]tpad=stop_mode=clone:stop_duration={},fps={fps},scale=960:540:force_original_aspect_ratio=increase:flags=bilinear,crop=960:540,{blur_filter}scale=1920:1080:flags=bilinear,eq=saturation=0.75[ambient]",
            f6(duration)
        ));
        graph.push("[ambient][0:v]overlay=0:0:format=auto[base0]".into());
    } else if let Some(settings) = immersive {
        // 沉浸歌词: the colour field in 16 bits at 1/24 size and 15 fps, scaled up smoothly.
        let (fw, fh) = portrait::FLUID_SIZE;
        let output = if ten_bit { "format=yuv444p10le" } else { "format=yuv444p,format=rgba" };
        graph.push(format!(
            "color=c=black:s={fw}x{fh}:r={}:d={},format=gbrp16le,{},scale={canvas_w}:{canvas_h}:flags=bicubic,{output},fps={fps}[field]",
            portrait::FLUID_FPS,
            f6(duration),
            settings.geq
        ));
        let overlay_fmt = if ten_bit { "yuv444p10" } else { "auto" };
        if settings.video_backdrop {
            graph.push(if assets.dynamic_cover {
                "[1:v]split=2[backdrop_src][cover_src]".into()
            } else {
                "[1:v]null[backdrop_src]".into()
            });
            let (half_w, half_h, blur) = (canvas_w / 2, canvas_h / 2, settings.backdrop_blur);
            let blur_filter =
                if blur != 0 { format!("gblur=sigma={},", py::format_g(blur as f64 / 2.0)) } else { String::new() };
            let shade = py::repr_float(portrait::FLUID_SHADE);
            graph.push(format!(
                "[backdrop_src]tpad=stop_mode=clone:stop_duration={},fps={fps},scale={half_w}:{half_h}:force_original_aspect_ratio=increase:flags=bilinear,crop={half_w}:{half_h},{blur_filter}scale={canvas_w}:{canvas_h}:flags=bilinear,format=rgba,colorchannelmixer=rr={shade}:gg={shade}:bb={shade}:aa=0.45[backdrop]",
                f6(duration)
            ));
            graph.push(format!("[field][backdrop]overlay=0:0:format={overlay_fmt}[base0]"));
        } else if settings.backdrop {
            graph.push(format!("[field][0:v]overlay=0:0:format={overlay_fmt}[base0]"));
        } else {
            graph.push("[field]null[base0]".into());
        }
        if assets.dynamic_cover && job.use_video && !settings.video_backdrop {
            graph.push("[1:v]null[cover_src]".into());
        }
    } else {
        graph.push(if looped_base { "[0:v]format=rgba[base0]".into() } else { hold(0, "rgba") + "[base0]" });
        if assets.dynamic_cover && job.use_video {
            graph.push("[1:v]null[cover_src]".into());
        }
    }

    let mut contrast_count: Vec<(String, usize)> = assets.adaptive_groups.iter().map(|g| (g.clone(), 0)).collect();
    for group in &assets.adaptive_groups {
        let count = if group == "progress" && assets.layers.iter().any(|(key, _)| key == group) { 2 } else { 1 };
        let labels: String = (0..count).map(|i| format!("[contrast_{group}_{i}]")).collect();
        graph.push(format!(
            "[{}:v]scale=1920:1080:flags=neighbor,format=gray,split={count}{labels}",
            input(&inputs, &format!("contrast_{group}")).unwrap_or(0)
        ));
    }
    let overlay_format = if ten_bit { "yuv444p10" } else { "auto" };
    let mut current = "base0".to_string();
    let mut counter = 0;
    let mut overlay = |graph: &mut Vec<String>, current: &mut String, layer: &str, x: i64, y: i64| {
        counter += 1;
        let out = format!("base{counter}");
        graph.push(format!("[{current}][{layer}]overlay={x}:{y}:format={overlay_format}:eof_action=repeat[{out}]"));
        *current = out;
    };
    // Blend a light layer with its inverted copy following the sampled brightness.
    let adapt = |graph: &mut Vec<String>,
                 contrast_count: &mut Vec<(String, usize)>,
                 layer: &str,
                 group: &str|
     -> String {
        let Some(entry) = contrast_count.iter_mut().find(|(name, _)| name == group) else { return layer.to_string() };
        let number = entry.1;
        entry.1 += 1;
        let base = format!("contrast_layer_{group}_{number}");
        graph.push(format!("[{layer}]format=gbrap,split=2[{base}_light][{base}_tmp]"));
        graph.push(format!("[{base}_tmp]lutrgb=r=negval:g=negval:b=negval[{base}_dark]"));
        graph
            .push(format!("[{base}_light][{base}_dark][contrast_{group}_{number}]maskedmerge,format=rgba[{base}_out]"));
        base + "_out"
    };
    let round = |value: f64| value.round_ties_even() as i64;
    let layout = &assets.layout;
    // Size and position of a full-canvas layer after the element's layout transform.
    let placement = |key: &str| {
        let transform = layout.get(key).expect("layout element");
        let spec = layout.spec(key);
        let (bx, by) = (spec["x"].as_f64().unwrap_or(0.0), spec["y"].as_f64().unwrap_or(0.0));
        let scale = transform.scale;
        (
            round(f64::from(canvas_w) * scale).max(2),
            round(f64::from(canvas_h) * scale).max(2),
            round(bx + transform.x - bx * scale),
            round(by + transform.y - by * scale),
        )
    };
    let fonts_option = if assets.fonts { ":fontsdir=fonts" } else { "" };
    for (key, transform) in &layout.items {
        if !transform.visible {
            continue;
        }
        let key = *key;
        if key == "cover" && assets.dynamic_cover {
            let ((x, y, width, height), _) = assets.cover_box.unwrap_or(((0, 0, 2, 2), 0));
            let side = width.max(height);
            let spec = layout.spec("cover");
            let (bx, by) = (spec["x"].as_f64().unwrap_or(0.0), spec["y"].as_f64().unwrap_or(0.0));
            if job.use_video {
                // Same placement as the preview: the square 643 px crop, scaled to the larger
                // side of the area, then the centre width x height of it.
                let pos = job.placement.unwrap_or(Placement { dx: 0.0, dy: 0.0, dw: 643.0, dh: 643.0 });
                let w = round(pos.dw).max(643);
                let h = round(pos.dh).max(643);
                let cx = (w - 643).min(round(-pos.dx).max(0));
                let cy = (h - 643).min(round(-pos.dy).max(0));
                graph.push(format!(
                    "[cover_src]tpad=stop_mode=clone:stop_duration={},fps={fps},scale={w}:{h}:flags=lanczos,setsar=1,crop=643:643:{cx}:{cy},scale={side}:{side}:flags=lanczos,crop={width}:{height}:{}:{},format=rgb24[cover_pixels]",
                    f6(duration),
                    (side - width).div_euclid(2),
                    (side - height).div_euclid(2)
                ));
            } else {
                graph.push(hold(input(&inputs, "cover_source").unwrap_or(0), "rgb24") + "[cover_pixels]");
            }
            let mut src = "cover_pixels".to_string();
            let period = vinyl_seconds_per_turn(project.get("vinylSecondsPerTurn"));
            if ROTATING_COVER.contains(&theme) && period != 0.0 {
                // FFmpeg turns angle * 2^20 into a 32-bit int, which overflows after ~2048
                // radians; keep the angle within one turn (SONGCUT_LEGACY=1: 存档1's expression).
                let angle = if songcut_render::legacy() {
                    format!("2*PI*t/{}", py::format_g(period))
                } else {
                    format!("'mod(2*PI*t/{},2*PI)'", py::format_g(period))
                };
                graph.push(format!("[{src}]rotate={angle}:ow={width}:oh={height}:fillcolor=black[cover_rotated]"));
                src = "cover_rotated".into();
            }
            graph.push(format!("[{}:v]format=gray[cover_mask]", input(&inputs, "mask").unwrap_or(0)));
            let scaled_w = round(width as f64 * transform.scale).max(2);
            let scaled_h = round(height as f64 * transform.scale).max(2);
            graph.push(format!(
                "[{src}][cover_mask]alphamerge,format=rgba,scale={scaled_w}:{scaled_h}:flags=lanczos[cover_video]"
            ));
            let px = round(bx + transform.x + (x as f64 - bx) * transform.scale);
            let py = round(by + transform.y + (y as f64 - by) * transform.scale);
            overlay(&mut graph, &mut current, "cover_video", px, py);
        }
        if let Some(number) = input(&inputs, key) {
            let layer = adapt(&mut graph, &mut contrast_count, &format!("{number}:v"), key);
            let (ox, oy) = assets.offsets.iter().find(|(name, _)| name == key).map_or((0, 0), |(_, offset)| *offset);
            overlay(&mut graph, &mut current, &layer, i64::from(ox), i64::from(oy));
        }
        if key == "lyrics" {
            if let Some(settings) = immersive {
                // 沉浸歌词 non-current lines: rendered at half size (always blurred), feathered
                // per pixel at the lyric area's edges, then the area is scaled up and overlaid.
                let spec = layout.spec("lyrics");
                let (sx, sy) = (spec["x"].as_f64().unwrap_or(0.0), spec["y"].as_f64().unwrap_or(0.0));
                let scale = transform.scale;
                let (bx, by, bw, bh) = settings.lyrics_box;
                let half = |value: Num| value.f().div_euclid(2.0) as i64;
                let half_up = |value: Num| (-((-value.f()).div_euclid(2.0))) as i64;
                let left = half(bx).max(0);
                let top = half(by).max(0);
                let right = i64::from(canvas_w / 2).min(half_up(bx + bw));
                let bottom = i64::from(canvas_h / 2).min(half_up(by + bh));
                let (crop_w, crop_h) = ((right - left).max(2), (bottom - top).max(2));
                let out_w = round(crop_w as f64 * 2.0 * scale).max(2);
                let out_h = round(crop_h as f64 * 2.0 * scale).max(2);
                let x = round(sx + transform.x + ((left * 2) as f64 - sx) * scale);
                let y = round(sy + transform.y + ((top * 2) as f64 - sy) * scale);
                let canvas = format!(
                    "color=c=black:s={}x{}:r={fps}:d={},format=rgb24",
                    canvas_w / 2,
                    canvas_h / 2,
                    f6(duration)
                );
                let crop = format!("crop={crop_w}:{crop_h}:{left}:{top}");
                graph.push(format!("{canvas},ass=layout-lyrics-dim.ass{fonts_option},{crop}[dim_color]"));
                graph.push(format!(
                    "{canvas},ass=layout-lyrics-dim-alpha.ass{fonts_option},{crop},format=gray[dim_alpha_raw]"
                ));
                graph.push(format!(
                    "[{}:v]scale={}:{}:flags=area,{crop},format=gray[dim_mask]",
                    input(&inputs, "lyrics_mask").unwrap_or(0),
                    canvas_w / 2,
                    canvas_h / 2
                ));
                graph.push("[dim_alpha_raw][dim_mask]blend=all_mode=multiply[dim_alpha]".into());
                graph.push(format!(
                    "[dim_color][dim_alpha]alphamerge,unpremultiply=inplace=1,format=rgba,scale={out_w}:{out_h}:flags=bilinear[dim_layer]"
                ));
                overlay(&mut graph, &mut current, "dim_layer", x, y);
            }
        }
        if key == "lyrics" || key == "progress" {
            let (width, height, x, y) = placement(key);
            // Render on opaque black twice (real colours, then all white) and rebuild straight
            // alpha: drawing on a transparent canvas would square the alpha of faded text.
            let canvas = format!("color=c=black:s={canvas_w}x{canvas_h}:r={fps}:d={},format=rgb24", f6(duration));
            graph.push(format!("{canvas},ass=layout-{key}.ass{fonts_option}[ass_{key}_color]"));
            graph.push(format!("{canvas},ass=layout-{key}-alpha.ass{fonts_option},format=gray[ass_{key}_alpha]"));
            graph.push(format!(
                "[ass_{key}_color][ass_{key}_alpha]alphamerge,unpremultiply=inplace=1,format=rgba,scale={width}:{height}:flags=bilinear[ass_{key}]"
            ));
            let layer = adapt(&mut graph, &mut contrast_count, &format!("ass_{key}"), key);
            overlay(&mut graph, &mut current, &layer, x, y);
        }
    }
    let pixel_format = if ten_bit { "yuv420p10le" } else { "yuv420p" };
    graph.push(format!("[{current}]format={pixel_format}[v]"));
    cmd.extend([
        "-filter_complex".to_string(),
        graph.join(";"),
        "-map".into(),
        "[v]".into(),
        "-map".into(),
        "1:a:0?".into(),
    ]);
    cmd.extend(video_codec_args(assets));
    cmd.extend(["-r".to_string(), fps.to_string()]);
    cmd.extend(["-c:a", "aac", "-b:a", "192k", "-t"].map(String::from));
    cmd.push(f6(duration));
    cmd.extend(["-movflags", "+faststart", "-progress", "pipe:1", "-nostats"].map(String::from));
    cmd.push(file("output.mp4"));
    cmd
}

/// The x264 settings of an export: 沉浸歌词's large dark gradients get more bits (lower CRF,
/// adaptive quantisation) and, when asked, 10 bits.
pub fn video_codec_args(assets: &Assets) -> Vec<String> {
    let immersive = assets.immersive.as_ref();
    let ten_bit = immersive.is_some_and(|settings| settings.ten_bit);
    let mut args: Vec<String> = ["-c:v", "libx264", "-preset", "veryfast"].map(String::from).to_vec();
    if immersive.is_some() {
        args.extend(
            ["-crf", "16", "-x264-params", "aq-mode=3:aq-strength=1.0:deblock=-2,-2:psy-rd=1.0,0.15"].map(String::from),
        );
    } else {
        args.extend(["-crf", "18"].map(String::from));
    }
    if ten_bit {
        args.extend(["-profile:v", "high10"].map(String::from));
    }
    args.extend(["-pix_fmt".to_string(), if ten_bit { "yuv420p10le" } else { "yuv420p" }.to_string()]);
    args
}

/// contrast.sample_background_groups: brightness timelines of layout groups over the dynamic
/// background (one FFmpeg run; 1x1 grey pixels at 5 fps).
pub fn sample_background_groups(
    ffmpeg: &Path,
    background: &Path,
    duration: f64,
    project: &Value,
    groups: &[&str],
) -> Result<Vec<(String, Vec<f64>)>, String> {
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    let failed = || "背景亮度分析失败，请检查背景素材".to_string();
    let timeout = std::time::Duration::from_secs_f64(contrast::sample_timeout(duration));
    let mut command = crate::ffmpeg::command(ffmpeg);
    command.args(["-v", "error", "-stream_loop", "-1", "-i"]).arg(background).args(["-t", &f6(duration)]);
    if groups.len() == 1 {
        command.args(["-vf", &contrast::sample_filter(project, groups[0])]);
    } else {
        command.args(["-filter_complex", &contrast::sample_groups_filter(project, groups), "-map", "[out]"]);
    }
    command.args(["-f", "rawvideo", "-pix_fmt", "gray", "pipe:1"]);
    let output = crate::ffmpeg::output_with_timeout(command, timeout).map_err(|_| failed())?;
    if !output.status.success() || output.stdout.is_empty() || output.stdout.len() % groups.len() != 0 {
        return Err(failed());
    }
    Ok(groups
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let samples: Vec<u8> = output.stdout.iter().skip(index).step_by(groups.len()).copied().collect();
            (group.to_string(), contrast::timeline(&samples, contrast::RATE))
        })
        .collect())
}

/// export.embed_cover: attach the 视频封面 JPEG to output.mp4 as its thumbnail.
pub fn embed_cover(ffmpeg: &Path, folder: &Path, jpeg: &[u8]) -> Result<(), String> {
    std::fs::write(folder.join("cover-embed.jpg"), jpeg).map_err(|e| e.to_string())?;
    let output = crate::ffmpeg::command(ffmpeg)
        .current_dir(folder)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-i",
            "output.mp4",
            "-i",
            "cover-embed.jpg",
            "-map",
            "0",
            "-map",
            "1",
            "-c",
            "copy",
            "-c:v:1",
            "mjpeg",
            "-disposition:v:1",
            "attached_pic",
            "-movflags",
            "+faststart",
            "output-cover.mp4",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() || !folder.join("output-cover.mp4").is_file() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: String = stderr.trim().chars().rev().take(600).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(format!("嵌入视频封面失败：{tail}"));
    }
    std::fs::rename(folder.join("output-cover.mp4"), folder.join("output.mp4")).map_err(|e| e.to_string())
}
