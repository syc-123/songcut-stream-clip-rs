//! Export jobs (studio/server.py jobs + export.render_job): validation, uploads, the render
//! thread, status, cancellation, clean-up.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use base64::Engine;
use serde_json::{Map, Value};
use songcut_core::project::THEMES;
use songcut_core::{normalize_layout, parse_time, py, theme_of};

use crate::export::{self, ExportJob, Placement};
use crate::ffmpeg;
use crate::frames;

pub const MAX_DURATION: f64 = 3600.0;
const TERMINAL_STATES: [&str; 4] = ["done", "error", "cancelled", "delivered"];

/// The validated fields of POST /api/exports.
#[derive(Clone, Debug)]
pub struct Request {
    pub duration: f64,
    pub project: Value,
    pub use_video: bool,
    pub placement: Option<Placement>,
    pub filename: String,
    pub embed_cover: Option<Vec<u8>>,
}

/// Python `re.fullmatch(r"\d+(?::\d{1,2}){0,2}(?:\.\d{1,3})?", text)`. Python's \d also takes
/// non-ASCII decimal digits; the page only ever writes ASCII timestamps.
fn valid_time(text: &str) -> bool {
    fn digit(char: char) -> bool {
        char.is_ascii_digit()
    }
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    let run = |index: &mut usize, min: usize, max: usize| -> bool {
        let start = *index;
        while *index < chars.len() && digit(chars[*index]) && *index - start < max {
            *index += 1;
        }
        *index - start >= min
    };
    if !run(&mut index, 1, usize::MAX) {
        return false;
    }
    for _ in 0..2 {
        if chars.get(index) == Some(&':') {
            let save = index;
            index += 1;
            if !run(&mut index, 1, 2) {
                index = save;
                break;
            }
        } else {
            break;
        }
    }
    if chars.get(index) == Some(&'.') {
        let save = index;
        index += 1;
        if !run(&mut index, 1, 3) {
            index = save;
        }
    }
    index == chars.len()
}

/// The message of Python's float(value) failing (shown to the page as is).
fn float_error(value: &Value) -> String {
    match value {
        Value::String(text) => format!("could not convert string to float: {}", repr_str(text)),
        other => {
            let name = match other {
                Value::Null => "NoneType",
                Value::Array(_) => "list",
                _ => "dict",
            };
            format!("float() argument must be a string or a real number, not '{name}'")
        }
    }
}

/// Python repr() of a str (printable text; control characters escaped).
fn repr_str(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') { '"' } else { '\'' };
    let mut out = String::from(quote);
    for char in text.chars() {
        match char {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// server.safe_filename.
pub fn safe_filename(value: Option<&Value>) -> String {
    let text = py::text_or(value, "歌切视频");
    let cleaned: String = text.chars().filter(|char| !"\\/:*?\"<>|".contains(*char)).take(60).collect();
    if cleaned.is_empty() {
        "歌切视频".into()
    } else {
        cleaned
    }
}

/// server.validate_export_request.
pub fn validate(value: &Map<String, Value>) -> Result<Request, String> {
    let duration = match value.get("duration") {
        None => return Err("'duration'".into()),
        Some(raw) => py::float(raw).ok_or_else(|| float_error(raw))?,
    };
    if !duration.is_finite() || !(0.0 < duration && duration <= MAX_DURATION) {
        return Err("歌曲时长不在支持范围内（最长 60 分钟）".into());
    }
    let Some(Value::Object(project)) = value.get("project") else { return Err("项目信息无效".into()) };
    let lyrics = match project.get("lyrics") {
        None => Vec::new(),
        Some(Value::Array(lines)) => lines.clone(),
        Some(_) => return Err("项目信息无效".into()),
    };
    let theme = project.get("theme").and_then(Value::as_str).unwrap_or("");
    if !THEMES.contains(&theme) {
        return Err("不支持的主题".into());
    }
    for line in &lyrics {
        let Value::Object(line) = line else { return Err("歌词时间格式无效，请检查时间戳".into()) };
        let time = match line.get("time") {
            None => String::new(),
            Some(value) => py::str(value),
        };
        if !valid_time(&time) {
            return Err("歌词时间格式无效，请检查时间戳".into());
        }
    }
    // Lines after the end of the song can never be shown; drop them instead of failing.
    let kept: Vec<Value> =
        lyrics.into_iter().filter(|line| line.get("time").map_or(0.0, parse_time) < duration).collect();
    let mut project = project.clone();
    project.insert("lyrics".into(), Value::Array(kept));
    let use_video = value.get("useVideo") == Some(&Value::Bool(true));
    let mut placement = None;
    if use_video {
        let invalid = || "视频位置无效".to_string();
        let source = value.get("placement").and_then(Value::as_object).ok_or_else(invalid)?;
        let number = |key: &str| source.get(key).and_then(py::float).ok_or_else(invalid);
        let found = Placement { dx: number("dx")?, dy: number("dy")?, dw: number("dw")?, dh: number("dh")? };
        let all_finite = [found.dx, found.dy, found.dw, found.dh].iter().all(|v| v.is_finite());
        if !all_finite || !(643.0..=20000.0).contains(&found.dw) || !(643.0..=20000.0).contains(&found.dh) {
            return Err(invalid());
        }
        placement = Some(found);
    }
    let mut embed_cover = None;
    if let Some(embed) = value.get("embedCover").filter(|v| py::truthy(v)) {
        let invalid = || "视频封面格式无效".to_string();
        let prefix = "data:image/jpeg;base64,";
        let text = embed.as_str().filter(|text| text.starts_with(prefix)).ok_or_else(invalid)?;
        let engine = base64::engine::GeneralPurpose::new(
            &base64::alphabet::STANDARD,
            base64::engine::GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
        );
        let bytes = engine.decode(&text[prefix.len()..]).map_err(|_| invalid())?;
        if !bytes.starts_with(&[0xff, 0xd8]) || bytes.len() > 20_000_000 {
            return Err(invalid());
        }
        embed_cover = Some(bytes);
    }
    Ok(Request {
        duration,
        project: Value::Object(project),
        use_video,
        placement,
        filename: safe_filename(value.get("filename")),
        embed_cover,
    })
}

/// Mutable state of a job (behind its lock).
#[derive(Debug, Default)]
pub struct JobState {
    pub state: String,
    /// Kept as JSON so ints stay ints (Python reports 0 and 1, not 0.0 and 1.0).
    pub progress: Value,
    pub error: String,
    pub uploading: bool,
    pub downloading: bool,
    pub running: bool,
    pub terminal_at: Option<Instant>,
    pub source: Option<PathBuf>,
    pub background: Option<PathBuf>,
}

pub struct Job {
    pub id: String,
    pub path: PathBuf,
    pub request: Request,
    pub created_at: Instant,
    pub state: Mutex<JobState>,
    pub process: Mutex<Option<Child>>,
}

impl Job {
    pub fn snapshot(&self) -> (String, Value, String) {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (state.state.clone(), state.progress.clone(), state.error.clone())
    }

    fn set_error(&self, message: String) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.state != "cancelled" {
            state.state = "error".into();
            state.terminal_at = Some(Instant::now());
            state.error = message;
        }
    }

    pub fn is_state(&self, name: &str) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).state == name
    }
}

#[derive(Default)]
pub struct Jobs {
    pub jobs: Mutex<HashMap<String, Arc<Job>>>,
}

pub fn random_id() -> String {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).expect("random bytes");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Jobs {
    pub fn create(&self, request: Request) -> Result<Arc<Job>, String> {
        let id = random_id();
        let path = std::env::temp_dir().join(format!("songcut-{id}"));
        std::fs::create_dir_all(&path).map_err(|e| format!("无法创建临时文件夹：{e}"))?;
        let job = Arc::new(Job {
            id: id.clone(),
            path,
            request,
            created_at: Instant::now(),
            state: Mutex::new(JobState { state: "preparing".into(), progress: Value::from(0), ..JobState::default() }),
            process: Mutex::new(None),
        });
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).insert(id, job.clone());
        Ok(job)
    }

    pub fn get(&self, id: &str) -> Result<Arc<Job>, String> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned().ok_or_else(|| "合成任务不存在".to_string())
    }

    pub fn remove(&self, id: &str) {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }

    pub fn all(&self) -> Vec<Arc<Job>> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect()
    }

    /// reap_stale_jobs: finished jobs after 15 minutes, never-started ones after 30.
    pub fn reap(&self) {
        let now = Instant::now();
        for job in self.all() {
            {
                let mut state = job.state.lock().unwrap_or_else(|e| e.into_inner());
                let finished = matches!(state.state.as_str(), "done" | "error" | "cancelled")
                    && state.terminal_at.is_some_and(|at| now.duration_since(at).as_secs() > 900);
                let abandoned = state.state == "preparing" && now.duration_since(job.created_at).as_secs() > 1800;
                if !(finished || abandoned) || state.uploading || state.downloading || state.running {
                    continue;
                }
                state.state = "expired".into();
            }
            self.remove(&job.id);
            clean_job_files(&job, false);
        }
    }

    pub fn cleanup_all(&self) {
        for job in self.all() {
            cancel_job(&job);
            let _ = std::fs::remove_dir_all(&job.path);
        }
    }
}

pub fn clean_job_files(job: &Job, keep_output: bool) {
    if !keep_output {
        let _ = std::fs::remove_dir_all(&job.path);
        return;
    }
    if let Ok(entries) = std::fs::read_dir(&job.path) {
        for entry in entries.flatten() {
            if entry.file_name() != "output.mp4" {
                let path = entry.path();
                let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
            }
        }
    }
}

pub fn cancel_job(job: &Job) {
    let cleanup_now = {
        let mut state = job.state.lock().unwrap_or_else(|e| e.into_inner());
        if TERMINAL_STATES.contains(&state.state.as_str()) {
            return;
        }
        state.state = "cancelled".into();
        state.terminal_at = Some(Instant::now());
        !state.running && !state.uploading
    };
    if let Some(child) = job.process.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = child.kill();
    }
    if cleanup_now {
        clean_job_files(job, false);
    }
}

/// server.probe_video_source: the upload has a decodable video stream.
pub fn probe_video_source(path: &Path, ffmpeg_path: &Path) -> Result<(u32, u32), String> {
    let Some(ffprobe) = ffmpeg::find_ffprobe(ffmpeg_path) else {
        return Err("当前 FFmpeg 缺少 ffprobe，无法检查导入视频".into());
    };
    let general = || "视频检查失败，请确认文件完整且格式可播放".to_string();
    let timeout = std::time::Duration::from_secs(20);
    let mut command = ffmpeg::command(&ffprobe);
    command
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "json"])
        .arg(path);
    let output = ffmpeg::output_with_timeout(command, timeout).map_err(|_| general())?;
    let parsed: Value = if output.status.success() {
        serde_json::from_slice(&output.stdout).map_err(|_| general())?
    } else {
        Value::Null
    };
    let stream = parsed.get("streams").and_then(Value::as_array).and_then(|streams| streams.first()).cloned();
    let size = |key: &str| stream.as_ref().and_then(|s| s.get(key)).and_then(Value::as_i64).unwrap_or(0);
    let (width, height) = (size("width"), size("height"));
    if width <= 0 || height <= 0 {
        return Err("导入的素材没有可用的视频画面，请重新选择视频文件".into());
    }
    let mut decode = ffmpeg::command(ffmpeg_path);
    decode.args(["-hide_banner", "-loglevel", "error", "-i"]).arg(path).args([
        "-map",
        "0:v:0",
        "-frames:v",
        "1",
        "-f",
        "null",
        "-",
    ]);
    let decoded = ffmpeg::output_with_timeout(decode, timeout).map_err(|_| general())?;
    if !decoded.status.success() {
        return Err("导入的视频无法解码，请换一个可正常播放的视频文件".into());
    }
    Ok((width as u32, height as u32))
}

/// export.render_job: run one export to completion, updating the job's state / progress.
pub fn render_job(job: Arc<Job>, ffmpeg_path: PathBuf) {
    let result = run_export(&job, &ffmpeg_path);
    if let Err(message) = result {
        let tail: String = message.chars().rev().take(900).collect::<Vec<_>>().into_iter().rev().collect();
        job.set_error(format!("视频合成失败：{tail}"));
    }
    if let Some(mut child) = job.process.lock().unwrap_or_else(|e| e.into_inner()).take() {
        if child.try_wait().ok().flatten().is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    let done = {
        let mut state = job.state.lock().unwrap_or_else(|e| e.into_inner());
        state.running = false;
        state.state == "done"
    };
    if !done {
        clean_job_files(&job, false);
    }
}

fn run_export(job: &Arc<Job>, ffmpeg_path: &Path) -> Result<(), String> {
    let (source, background) = {
        let state = job.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.state == "cancelled" {
            return Ok(());
        }
        (state.source.clone(), state.background.clone())
    };
    let request = &job.request;
    let mut export = ExportJob {
        path: job.path.clone(),
        project: request.project.clone(),
        duration: request.duration,
        use_video: request.use_video,
        placement: request.placement,
        source,
        background: background.clone(),
        adaptive_groups: Vec::new(),
    };
    let theme = theme_of(&request.project);
    let mut contrast = None;
    if let (Some(background), true) = (&background, matches!(theme, "flow-player" | "vinyl-player")) {
        let layout = normalize_layout(&request.project);
        let mut groups = vec!["lyrics"];
        for group in ["info", "progress", "controls", "footer"] {
            if layout.get(group).is_some_and(|t| t.visible) {
                groups.push(group);
            }
        }
        let mut samples =
            export::sample_background_groups(ffmpeg_path, background, request.duration, &request.project, &groups)?;
        let lyrics = samples.remove(0);
        contrast = Some(lyrics.1);
        export.adaptive_groups = samples;
    }
    let scene = export::build_scene(&export, contrast.as_deref());
    let assets = export::write_scene(&export, &scene)?;
    {
        let mut state = job.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.state == "cancelled" {
            return Ok(());
        }
        state.state = "rendering".into();
        state.progress = Value::from(0.03);
    }
    if frames::supported(&export, &assets) {
        // Phase 2: songcut draws the frames, FFmpeg encodes.
        let plan = frames::plan(&export, &scene, &assets, export::export_fps(&export))?;
        let stop = std::sync::atomic::AtomicBool::new(false);
        let progress = |done: f64| {
            job.state.lock().unwrap_or_else(|e| e.into_inner()).progress = Value::from(0.03 + 0.97 * done);
        };
        let result = frames::encode(&export, ffmpeg_path, &plan, &job.process, progress, &stop);
        if job.is_state("cancelled") {
            return Ok(());
        }
        result?;
        return finish_export(job, ffmpeg_path);
    }
    let command =
        export::build_command(&export, ffmpeg_path, export::export_fps(&export), &assets, export::export_threads());
    let mut process = ffmpeg::command(&command[0]);
    process
        .args(&command[1..])
        .current_dir(&job.path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = process.spawn().map_err(|e| format!("无法启动 FFmpeg：{e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    {
        let cancelled = job.is_state("cancelled");
        let mut slot = job.process.lock().unwrap_or_else(|e| e.into_inner());
        *slot = Some(child);
        if cancelled {
            if let Some(child) = slot.as_mut() {
                let _ = child.kill();
            }
        }
    }
    let tail = Arc::new(Mutex::new(Vec::<String>::new()));
    let push = |tail: &Arc<Mutex<Vec<String>>>, line: String| {
        let mut lines = tail.lock().unwrap_or_else(|e| e.into_inner());
        lines.push(line);
        let excess = lines.len().saturating_sub(10);
        lines.drain(..excess);
    };
    let stderr_tail = tail.clone();
    let stderr_reader = std::thread::spawn(move || {
        if let Some(stderr) = stderr {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                push(&stderr_tail, line.trim().to_string());
            }
        }
    });
    if let Some(stdout) = stdout {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let line = line.trim().to_string();
            if let Some(value) = line.strip_prefix("out_time_us=") {
                if let Ok(micros) = value.parse::<i64>() {
                    let done = (micros as f64 / 1_000_000.0 / request.duration).min(1.0);
                    job.state.lock().unwrap_or_else(|e| e.into_inner()).progress = Value::from(0.03 + 0.97 * done);
                }
            }
            push(&tail, line);
        }
    }
    let _ = stderr_reader.join();
    let status = job.process.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(|child| child.wait());
    let success = matches!(status, Some(Ok(status)) if status.success());
    if job.is_state("cancelled") {
        return Ok(());
    }
    if !success || !job.path.join("output.mp4").is_file() {
        let lines = tail.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let last: Vec<String> = lines.iter().rev().take(5).rev().cloned().collect();
        let text = last.join(" ");
        let text: String = text.chars().rev().take(900).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(format!("FFmpeg 合成失败：{text}"));
    }
    finish_export(job, ffmpeg_path)
}

/// After the encoder: embed the cover, mark the job done, keep only output.mp4.
fn finish_export(job: &Arc<Job>, ffmpeg_path: &Path) -> Result<(), String> {
    if let Some(jpeg) = &job.request.embed_cover {
        if !job.is_state("cancelled") {
            export::embed_cover(ffmpeg_path, &job.path, jpeg)?;
        }
    }
    {
        let mut state = job.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.state == "cancelled" {
            return Ok(());
        }
        state.state = "done".into();
        state.progress = Value::from(1);
        state.terminal_at = Some(Instant::now());
    }
    clean_job_files(job, true);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(value: Value) -> Result<Request, String> {
        validate(value.as_object().unwrap())
    }

    #[test]
    fn lyric_times_must_be_timestamps() {
        assert!(valid_time("1:02.5"));
        assert!(valid_time("01:02:03.123"));
        assert!(valid_time("75"));
        assert!(!valid_time("1:2:3:4"));
        assert!(!valid_time("1.2345"));
        assert!(!valid_time(""));
        assert!(!valid_time("abc"));
        let bad = json!({"duration": 10, "project": {"theme": "flow-player", "lyrics": [{"time": "x"}]}});
        assert_eq!(request(bad).unwrap_err(), "歌词时间格式无效，请检查时间戳");
    }

    #[test]
    fn duration_errors_read_like_python() {
        let message = |value: Value| request(json!({"duration": value, "project": {}})).unwrap_err();
        assert_eq!(message(json!("x")), "could not convert string to float: 'x'");
        assert_eq!(message(json!("it's")), "could not convert string to float: \"it's\"");
        assert_eq!(message(json!(null)), "float() argument must be a string or a real number, not 'NoneType'");
        assert_eq!(message(json!([1])), "float() argument must be a string or a real number, not 'list'");
    }

    #[test]
    fn requests_are_checked_like_the_python_studio() {
        assert_eq!(
            request(json!({"duration": 0, "project": {}})).unwrap_err(),
            "歌曲时长不在支持范围内（最长 60 分钟）"
        );
        assert_eq!(request(json!({"duration": 5, "project": []})).unwrap_err(), "项目信息无效");
        assert_eq!(request(json!({"duration": 5, "project": {"theme": "paper"}})).unwrap_err(), "不支持的主题");
        let ok = request(json!({"duration": 5, "filename": "a/b:c", "project": {"theme": "flow-player",
            "lyrics": [{"time": "00:01", "text": "x"}, {"time": "00:09", "text": "late"}]}}))
        .unwrap();
        assert_eq!(ok.filename, "abc");
        assert_eq!(ok.project["lyrics"].as_array().unwrap().len(), 1, "lines after the end are dropped");
        let video = json!({"duration": 5, "useVideo": true, "placement": {"dx": 0, "dy": 0, "dw": 100, "dh": 700},
            "project": {"theme": "flow-player"}});
        assert_eq!(request(video).unwrap_err(), "视频位置无效");
    }
}
