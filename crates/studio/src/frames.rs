//! Phase 2 export: songcut draws every frame and pipes it to FFmpeg, which only encodes.
//!
//! [`plan`] turns the files of `export::build_assets` into the same stack the phase 1 filter
//! graph (`export::build_command`) composited, step for step; [`encode`] renders the frames
//! on all cores and feeds them, in order, to an x264 encoder with the source's audio. Exports
//! the plan does not cover yet return `None` and keep the phase 1 filter graph.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use songcut_core::themes::portrait;
use songcut_core::{canvas_size, py, theme_of};
use songcut_render::compose::Frame;
use songcut_render::plan::{Backdrop, Build, Inputs, Plan, Scratch};
use songcut_render::scene::Scene;

use crate::export::{self, Assets, ExportJob};

/// FFmpeg decoding the moving inputs: each raw frame stacks the parts (named outputs of the
/// phase 1 graph, each padded to the widest), top to bottom.
pub struct Decoder {
    pub command: Vec<String>,
    /// (role, width, height): "base", "backdrop" or "cover".
    pub parts: Vec<(&'static str, usize, usize)>,
    /// Frames come as rgb48le.
    pub deep: bool,
}

/// Whether songcut draws this export itself (`SONGCUT_RENDERER=ffmpeg` keeps phase 1).
pub fn supported(job: &ExportJob, assets: &Assets) -> bool {
    if std::env::var("SONGCUT_RENDERER").as_deref() == Ok("ffmpeg") {
        return false;
    }
    let _ = (job, assets);
    true
}

/// A filter graph chain split into its input and output labels.
struct Chain {
    inputs: Vec<String>,
    outputs: Vec<String>,
    text: String,
}

fn chain(text: &str) -> Chain {
    let mut inputs = Vec::new();
    let mut rest = text;
    while let Some(after) = rest.strip_prefix('[') {
        let Some(end) = after.find(']') else { break };
        inputs.push(after[..end].to_string());
        rest = &after[end + 1..];
    }
    let mut outputs = Vec::new();
    let mut body = rest;
    while body.ends_with(']') {
        let Some(start) = body.rfind('[') else { break };
        outputs.insert(0, body[start + 1..body.len() - 1].to_string());
        body = &body[..start];
    }
    Chain { inputs, outputs, text: text.to_string() }
}

/// Split a filter graph at the ';' between chains (not inside quoted geq expressions).
fn split_graph(graph: &str) -> Vec<String> {
    let mut chains = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for char in graph.chars() {
        match char {
            '\'' => {
                quoted = !quoted;
                current.push(char);
            }
            ';' if !quoted => chains.push(std::mem::take(&mut current)),
            _ => current.push(char),
        }
    }
    chains.push(current);
    chains
}

/// The decoder: phase 1's command cut down to the chains producing `wanted`, written out as raw
/// RGB frames on stdout.
fn decoder_command(
    full: &[String],
    wanted: &[&str],
    tail: &str,
    fps: u32,
    duration: f64,
    raw: &str,
) -> Option<Vec<String>> {
    let at = full.iter().position(|arg| arg == "-filter_complex")?;
    let chains: Vec<Chain> = split_graph(&full[at + 1]).iter().map(|text| chain(text)).collect();
    let mut needed: Vec<String> = wanted.iter().map(|w| w.to_string()).collect();
    let mut keep = vec![false; chains.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for (index, item) in chains.iter().enumerate() {
            if !keep[index] && item.outputs.iter().any(|out| needed.contains(out)) {
                keep[index] = true;
                changed = true;
                for input in &item.inputs {
                    if !input.contains(':') && !needed.contains(input) {
                        needed.push(input.clone());
                    }
                }
            }
        }
    }
    let mut graph: Vec<String> = chains.iter().zip(&keep).filter(|(_, k)| **k).map(|(c, _)| c.text.clone()).collect();
    // A split feeding a chain we dropped would stall: give unused split outputs a null sink.
    for item in chains.iter().zip(&keep).filter(|(_, k)| **k).map(|(c, _)| c) {
        for out in &item.outputs {
            if !needed.contains(out) && !wanted.contains(&out.as_str()) {
                graph.push(format!("[{out}]nullsink"));
            }
        }
    }
    graph.push(tail.to_string());
    let mut command: Vec<String> = full[..at].to_vec();
    command.extend(["-filter_complex".to_string(), graph.join(";"), "-map".to_string(), "[out]".to_string()]);
    command.extend(["-an", "-r"].map(String::from));
    command.push(fps.to_string());
    command.push("-t".into());
    command.push(format!("{duration:.6}"));
    command.extend(["-f".to_string(), "rawvideo".to_string(), "-pix_fmt".to_string(), raw.to_string()]);
    command.push("pipe:1".into());
    Some(command)
}

/// An export's frame plan, with the FFmpeg decoder for its moving inputs and the x264 settings.
pub struct ExportPlan {
    pub plan: Plan,
    pub decoder: Option<Decoder>,
    /// x264 settings (export::video_codec_args).
    pub codec: Vec<String>,
}

impl std::ops::Deref for ExportPlan {
    type Target = Plan;
    fn deref(&self) -> &Plan {
        &self.plan
    }
}

/// The scene's frame plan, and the decoder cut from the phase 1 command for what moves.
pub fn plan(job: &ExportJob, scene: &Scene, assets: &Assets, fps: u32) -> Result<ExportPlan, String> {
    let project = &job.project;
    let theme = theme_of(project);
    let (canvas_w, canvas_h) = canvas_size(theme);
    let mut plan = Plan::from_scene(scene, project, fps, job.duration, &job.adaptive_groups);
    let deep = plan.deep;
    let background = &scene.background;
    // The moving inputs come from FFmpeg: the base (dynamic background, the source video's
    // ambient light, 沉浸歌词's colour field) and the cover's video pixels.
    let dynamic_base =
        job.background.is_some() || (theme == "flow-player" && job.use_video) || assets.immersive.is_some();
    let video_cover = assets.dynamic_cover && job.use_video;
    let mut build = Build::Direct;
    let decoder = if dynamic_base || video_cover {
        let mut full = export::build_command(job, Path::new("ffmpeg"), fps, assets, export::export_threads());
        let at = full.iter().position(|arg| arg == "-filter_complex").ok_or("无法生成解码命令")?;
        let mut parts: Vec<(&'static str, &'static str, usize, usize)> = Vec::new(); // role, label, size
        let mut raw = if deep { "rgb48le" } else { "rgb24" };
        if theme == "flow-player" && job.use_video && job.background.is_none() {
            // FFmpeg stops at the blurred half-size ambient light; songcut scales it up,
            // desaturates it and lays the background over it, on all cores.
            let suffix = ",scale=1920:1080:flags=bilinear,eq=saturation=0.75[ambient]";
            if full[at + 1].contains(suffix) {
                full[at + 1] = full[at + 1].replace(suffix, "[ambient_small]");
                parts.push(("base", "ambient_small", 960, 540));
                build = Build::Ambient(background.clone());
            }
        } else if let (Some(settings), true) = (assets.immersive.as_ref(), job.background.is_none()) {
            // The colour field stays small (FLUID_SIZE, 16 bits) in FFmpeg; songcut scales it up.
            let (fw, fh) = portrait::FLUID_SIZE;
            let output = if deep { "format=yuv444p10le" } else { "format=yuv444p,format=rgba" };
            let field = format!(",scale={canvas_w}:{canvas_h}:flags=bicubic,{output},fps={fps}[field]");
            if full[at + 1].contains(&field) {
                full[at + 1] = full[at + 1].replace(&field, &format!(",fps={fps}[field_small]"));
                parts.push(("base", "field_small", fw as usize, fh as usize));
                raw = "rgb48le";
                let backdrop = if settings.video_backdrop {
                    let (half_w, half_h) = (canvas_w / 2, canvas_h / 2);
                    let shade = py::repr_float(portrait::FLUID_SHADE);
                    let suffix = format!(
                        "scale={canvas_w}:{canvas_h}:flags=bilinear,format=rgba,colorchannelmixer=rr={shade}:gg={shade}:bb={shade}:aa=0.45[backdrop]"
                    );
                    let graph = &mut full[at + 1];
                    match graph.find(&suffix) {
                        Some(found) => {
                            // Drop the "," before the scale too.
                            let start = graph[..found].rfind(',').map_or(found, |comma| comma + 1);
                            let start = if graph[..found].ends_with(',') { found - 1 } else { start };
                            graph.replace_range(start..found + suffix.len(), "[backdrop_small]");
                            parts.push(("backdrop", "backdrop_small", half_w as usize, half_h as usize));
                            Backdrop::Video { shade: portrait::FLUID_SHADE, alpha: (0.45f64 * 255.0).round() as u8 }
                        }
                        None => return Err("无法生成解码命令".into()),
                    }
                } else if settings.backdrop {
                    Backdrop::Still(background.clone())
                } else {
                    Backdrop::None
                };
                build = Build::Fluid(backdrop);
            }
        }
        if parts.is_empty() && dynamic_base {
            parts.push(("base", "base0", canvas_w as usize, canvas_h as usize));
        }
        if video_cover {
            let ((_, _, width, height), _) = assets.cover_box.unwrap_or(((0, 0, 2, 2), 0));
            parts.push(("cover", "cover_pixels", width.max(1) as usize, height.max(1) as usize));
        }
        let width = parts.iter().map(|part| part.2).max().unwrap_or(1);
        let mut tail: Vec<String> = Vec::new();
        for (index, (_, label, _, height)) in parts.iter().enumerate() {
            tail.push(format!("[{label}]format={raw},pad={width}:{height}:0:0:black[songcut_{index}]"));
        }
        let stacked: String = (0..parts.len()).map(|index| format!("[songcut_{index}]")).collect();
        tail.push(if parts.len() > 1 {
            format!("{stacked}vstack=inputs={}[out]", parts.len())
        } else {
            format!("{stacked}null[out]")
        });
        let wanted: Vec<&str> = parts.iter().map(|part| part.1).collect();
        let mut command =
            decoder_command(&full, &wanted, &tail.join(";"), fps, job.duration, raw).ok_or("无法生成解码命令")?;
        command[0] = String::new(); // the caller's FFmpeg
        Some(Decoder {
            command,
            parts: parts.iter().map(|(role, _, w, h)| (*role, *w, *h)).collect(),
            deep: raw == "rgb48le",
        })
    } else {
        None
    };
    plan.build = build;
    Ok(ExportPlan { plan, decoder, codec: export::video_codec_args(assets) })
}

/// The encoder: raw RGB frames on stdin, the source's audio, phase 1's x264 settings.
pub fn encoder_command(job: &ExportJob, ffmpeg: &Path, plan: &ExportPlan, threads: usize) -> Vec<String> {
    let file = |name: &str| job.path.join(name).to_string_lossy().into_owned();
    let mut cmd: Vec<String> = vec![ffmpeg.to_string_lossy().into_owned()];
    cmd.extend(["-hide_banner", "-loglevel", "error", "-y"].map(String::from));
    let raw = if plan.deep { "rgb48le" } else { "rgb24" };
    cmd.extend(["-f".to_string(), "rawvideo".to_string(), "-pixel_format".to_string(), raw.to_string()]);
    cmd.extend(["-video_size".to_string(), format!("{}x{}", plan.width, plan.height)]);
    cmd.extend(["-framerate".to_string(), plan.fps.to_string(), "-i".to_string(), "pipe:0".to_string()]);
    cmd.extend(["-threads".to_string(), threads.to_string(), "-i".to_string()]);
    cmd.push(job.source.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
    let pixel_format = if plan.deep { "yuv420p10le" } else { "yuv420p" };
    cmd.extend(["-map", "0:v", "-map", "1:a:0?", "-vf"].map(String::from));
    cmd.push(format!("format={pixel_format}"));
    cmd.extend(plan.codec.iter().cloned());
    cmd.extend(["-r".to_string(), plan.fps.to_string()]);
    cmd.extend(["-c:a", "aac", "-b:a", "192k", "-t"].map(String::from));
    cmd.push(format!("{:.6}", job.duration));
    cmd.extend(["-movflags", "+faststart", "-progress", "pipe:1", "-nostats"].map(String::from));
    cmd.push(file("output.mp4"));
    cmd
}

/// Split one raw decoder frame into the base and the cover pixels.
fn split_inputs(plan: &ExportPlan, decoder: &Decoder, raw: &[u8]) -> Inputs {
    let _ = plan;
    let bytes = if decoder.deep { 6 } else { 3 };
    let stride = stack_width(decoder) * bytes;
    let mut inputs = Inputs::default();
    let mut top = 0;
    for &(role, w, h) in &decoder.parts {
        let mut data = Vec::with_capacity(w * h * bytes);
        for row in top..top + h {
            data.extend_from_slice(&raw[row * stride..row * stride + w * bytes]);
        }
        top += h;
        let part = Frame { width: w, height: h, data, deep: decoder.deep };
        match role {
            "cover" => {
                // The cover is cut and blended in 8 bits.
                inputs.cover = Some(if part.deep {
                    part.data
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|v| ((u32::from(u16::from_le_bytes(*v)) + 128) / 257) as u8)
                        .collect()
                } else {
                    part.data
                });
            }
            "backdrop" => inputs.backdrop = Some(part),
            _ => inputs.base = Some(part),
        }
    }
    inputs
}

/// Width of the decoder's frames (the parts padded to the widest).
fn stack_width(decoder: &Decoder) -> usize {
    decoder.parts.iter().map(|part| part.1).max().unwrap_or(0)
}

/// Bytes of one raw decoder frame.
fn decoder_frame_len(plan: &ExportPlan, decoder: &Decoder) -> usize {
    let _ = plan;
    let bytes = if decoder.deep { 6 } else { 3 };
    stack_width(decoder) * decoder.parts.iter().map(|part| part.2).sum::<usize>() * bytes
}

/// Render every frame on `workers` threads and write them in order to `sink`; `source` is the
/// decoder's stdout when the plan has one. Stops early when `stop` is set or the sink closes.
pub fn render_all(
    plan: &ExportPlan,
    workers: usize,
    sink: &mut dyn Write,
    stop: &AtomicBool,
    source: Option<&mut (dyn std::io::Read + Send)>,
) -> std::io::Result<()> {
    let window = workers * 2 + 2;
    let (send, receive) = std::sync::mpsc::sync_channel::<(usize, Arc<Inputs>)>(window);
    let receive = Mutex::new(receive);
    let done: Mutex<std::collections::BTreeMap<usize, Frame>> = Mutex::new(Default::default());
    let ready = std::sync::Condvar::new();
    let finished = AtomicBool::new(false);
    let no_input = AtomicBool::new(false);
    std::thread::scope(|scope| -> std::io::Result<()> {
        // The producer: decoded inputs (or nothing) for each frame, in order.
        let finished_ref = &finished;
        let no_input = &no_input;
        scope.spawn(move || {
            let mut source = source;
            let mut last = Arc::new(Inputs::default());
            let mut raw = plan.decoder.as_ref().map(|decoder| vec![0u8; decoder_frame_len(plan, decoder)]);
            let mut ended = false;
            for n in 0..plan.frames {
                if stop.load(Ordering::Relaxed) || finished_ref.load(Ordering::Relaxed) {
                    break;
                }
                if let (Some(decoder), Some(buffer), Some(reader), false) =
                    (plan.decoder.as_ref(), raw.as_mut(), source.as_mut(), ended)
                {
                    // A source that ends early repeats its last frame (eof_action=repeat).
                    if reader.read_exact(buffer).is_ok() {
                        last = Arc::new(split_inputs(plan, decoder, buffer));
                    } else if n == 0 {
                        no_input.store(true, Ordering::Relaxed);
                        break;
                    } else {
                        ended = true;
                    }
                }
                if send.send((n, last.clone())).is_err() {
                    break;
                }
            }
        });
        for _ in 0..workers.max(1) {
            scope.spawn(|| {
                let mut scratch = Scratch::default();
                loop {
                    let item = receive.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok((n, inputs)) = item else { break };
                    if stop.load(Ordering::Relaxed) || finished.load(Ordering::Relaxed) {
                        break;
                    }
                    let frame = plan.render(n, &inputs, &mut scratch);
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
                    if stop.load(Ordering::Relaxed) || no_input.load(Ordering::Relaxed) {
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
                result = Err(error);
                break;
            }
        }
        finished.store(true, Ordering::Relaxed);
        // Unblock the producer and the workers.
        while receive.lock().unwrap_or_else(|e| e.into_inner()).try_recv().is_ok() {}
        if no_input.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("素材解码失败"));
        }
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
    plan: &ExportPlan,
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
    // The decoder first (when there are moving inputs), then the encoder.
    let mut decoder = match &plan.decoder {
        Some(spec) => {
            let mut decode = crate::ffmpeg::command(ffmpeg);
            decode
                .args(&spec.command[1..])
                .current_dir(&job.path)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            Some(decode.spawn().map_err(|e| format!("无法启动 FFmpeg：{e}"))?)
        }
        None => None,
    };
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
    let mut decoded = decoder.as_mut().and_then(|child| child.stdout.take());
    let decoder_errors = decoder.as_mut().and_then(|child| child.stderr.take());
    let rendered = std::thread::scope(|scope| {
        let errors = tail.clone();
        scope.spawn(move || {
            if let Some(stderr) = decoder_errors {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    push(&errors, line.trim().to_string());
                }
            }
        });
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
        let source = decoded.as_mut().map(|stdout| stdout as &mut (dyn std::io::Read + Send));
        let result = render_all(plan, worker_count(), &mut writer, stop, source).and_then(|_| writer.flush());
        drop(writer);
        drop(stdin);
        result
    });
    drop(decoded);
    if let Some(mut child) = decoder {
        let _ = child.kill();
        let _ = child.wait();
    }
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

/// For tools: the scene, its files and the plan of an export.
pub fn plan_for(job: &ExportJob) -> Result<ExportPlan, String> {
    let scene = export::build_scene(job, None);
    let assets = export::write_scene(job, &scene)?;
    plan(job, &scene, &assets, export::export_fps(job))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphs_split_outside_quotes() {
        assert_eq!(
            split_graph("a,geq=r='st(1,2);ld(1)'[x];[x]null[y]"),
            vec!["a,geq=r='st(1,2);ld(1)'[x]", "[x]null[y]"]
        );
        let item = chain("[1:v]split=2[a][b]");
        assert_eq!((item.inputs, item.outputs), (vec!["1:v".to_string()], vec!["a".to_string(), "b".to_string()]));
    }
}
