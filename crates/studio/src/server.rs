//! Local HTTP service: serves the editor page and runs exports.
//! The API is the same as the Python studio (studio/server.py), so the web page and the
//! end-to-end tests work with either.
//!
//!   GET  /api/status                    {app, version, available, ass}
//!   GET  /api/fonts                     {fonts: [{family, label, bundled}]}
//!   POST /api/exports                   JSON {duration, useVideo, placement, filename, project} -> {id}
//!   POST /api/exports/<id>/background   raw bytes of the dynamic background (optional)
//!   POST /api/exports/<id>/media        raw bytes of the song audio / video
//!   POST /api/exports/<id>/finish       start rendering
//!   GET  /api/exports/<id>/status       {state, progress, error}
//!   GET  /api/exports/<id>/download     the MP4 (the job is removed afterwards)
//!   POST /api/exports/<id>/cancel
//!   POST /api/gif-preview               GIF bytes -> MP4 the browser can seek
//!   POST /api/shutdown

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path as UrlPath, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::sync::Notify;
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;

use futures_util::StreamExt as _;

use crate::ffmpeg;
use crate::jobs::{self, Job, Jobs};

/// Returned by /api/status so launchers can tell this tool and its version apart.
/// The Python studio is version 2; it sees this one as "another version" and vice versa.
pub const APP_ID: &str = "songcut-stream-clip";
pub const APP_VERSION: u32 = 3;
pub const DEFAULT_PORT: u16 = 8765;

pub struct AppState {
    /// Folder of the tool (portable FFmpeg lives in `ffmpeg/` next to it).
    pub root: PathBuf,
    /// The web page (index.html, js/, fonts/ …).
    pub web: PathBuf,
    pub port: u16,
    pub shutdown: Notify,
    pub jobs: Jobs,
}

type Shared = Arc<AppState>;

fn json_response(code: StatusCode, value: Value) -> Response {
    let mut response = (code, Json(value)).into_response();
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn error(code: StatusCode, message: impl Into<String>) -> Response {
    json_response(code, json!({ "error": message.into() }))
}

/// Only pages served by this studio may call the POST endpoints.
fn local_origin(headers: &HeaderMap, port: u16) -> bool {
    match headers.get(header::ORIGIN).and_then(|value| value.to_str().ok()) {
        None | Some("") => true,
        Some(origin) => origin == format!("http://localhost:{port}") || origin == format!("http://127.0.0.1:{port}"),
    }
}

async fn status(State(app): State<Shared>) -> Response {
    let found = ffmpeg::find_ffmpeg(&app.root);
    let ass = match &found {
        Some(path) => {
            let path = path.clone();
            tokio::task::spawn_blocking(move || ffmpeg::supports_ass(&path)).await.unwrap_or(false)
        }
        None => false,
    };
    json_response(
        StatusCode::OK,
        json!({ "app": APP_ID, "version": APP_VERSION, "available": found.is_some(), "ass": ass }),
    )
}

/// Fonts for the layout editor: bundled fonts (fonts.json order), Chinese-named common fonts,
/// then the other installed families A-Z (server.font_list).
/// The font registry for the browser preview's renderer (songcut_render::fonts::init_remote).
async fn font_registry(State(app): State<Shared>) -> Response {
    let web = app.web.clone();
    let description = tokio::task::spawn_blocking(move || {
        songcut_render::fonts::init(&web.join("fonts"));
        songcut_render::fonts::registry_json()
    })
    .await
    .unwrap_or(Value::Null);
    json_response(StatusCode::OK, description)
}

/// One font file of the registry, for the browser preview (`?path=` as the registry names it).
async fn font_file(
    State(app): State<Shared>,
    axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let Some(path) = query.get("path").map(PathBuf::from) else {
        return error(StatusCode::BAD_REQUEST, "缺少字体路径");
    };
    let web = app.web.clone();
    let data = tokio::task::spawn_blocking(move || {
        songcut_render::fonts::init(&web.join("fonts"));
        if songcut_render::fonts::is_known_font(&path) {
            std::fs::read(&path).ok()
        } else {
            None
        }
    })
    .await
    .ok()
    .flatten();
    match data {
        Some(bytes) => Response::builder()
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .header(header::CACHE_CONTROL, "max-age=3600")
            .body(Body::from(bytes))
            .unwrap(),
        None => error(StatusCode::NOT_FOUND, "字体不存在"),
    }
}

async fn fonts(State(app): State<Shared>) -> Response {
    let web = app.web.clone();
    let fonts = tokio::task::spawn_blocking(move || {
        songcut_render::fonts::init(&web.join("fonts"));
        songcut_render::fonts::registry()
            .font_list()
            .into_iter()
            .map(|(family, entry)| json!({ "family": family, "label": entry.label, "bundled": entry.bundled }))
            .collect::<Vec<Value>>()
    })
    .await
    .unwrap_or_default();
    json_response(StatusCode::OK, json!({ "fonts": fonts }))
}

async fn shutdown(State(app): State<Shared>, headers: HeaderMap) -> Response {
    if !local_origin(&headers, app.port) {
        return error(StatusCode::FORBIDDEN, "只允许本机页面调用合成服务");
    }
    let jobs = app.clone();
    tokio::task::spawn_blocking(move || jobs.jobs.all().iter().for_each(|job| jobs::cancel_job(job)));
    app.shutdown.notify_one();
    json_response(StatusCode::OK, json!({ "state": "stopping" }))
}

/// Browsers cannot seek GIFs like video: convert one to MP4 for the preview.
async fn gif_preview(State(app): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if !local_origin(&headers, app.port) {
        return error(StatusCode::FORBIDDEN, "只允许本机页面调用合成服务");
    }
    let Some(ffmpeg) = ffmpeg::find_ffmpeg(&app.root) else {
        return error(StatusCode::BAD_REQUEST, "需要 FFmpeg 才能读取 GIF 背景");
    };
    if body.is_empty() || body.len() > 256 * 1024 * 1024 {
        return error(StatusCode::BAD_REQUEST, "GIF 文件大小无效或超过 256 MB");
    }
    if !(body.starts_with(b"GIF87a") || body.starts_with(b"GIF89a")) {
        return error(StatusCode::BAD_REQUEST, "GIF 文件无效");
    }
    let converted = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let folder = std::env::temp_dir().join(format!("songcut-gif-{}", jobs::random_id()));
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let source = folder.join("background.gif");
        let output = folder.join("preview.mp4");
        let result = (|| {
            std::fs::write(&source, &body).map_err(|e| e.to_string())?;
            let status = ffmpeg::command(&ffmpeg)
                .args(["-hide_banner", "-loglevel", "error", "-y", "-ignore_loop", "1", "-i"])
                .arg(&source)
                .args([
                    "-an",
                    "-vf",
                    "scale=trunc(iw/2)*2:trunc(ih/2)*2",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-pix_fmt",
                    "yuv420p",
                    "-movflags",
                    "+faststart",
                ])
                .arg(&output)
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err("GIF 转换失败，请检查文件".to_string());
            }
            std::fs::read(&output).map_err(|e| e.to_string())
        })();
        let _ = std::fs::remove_dir_all(&folder);
        result
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match converted {
        Ok(data) => Response::builder()
            .header(header::CONTENT_TYPE, "video/mp4")
            .header(header::CACHE_CONTROL, "no-store")
            .body(Body::from(data))
            .unwrap(),
        Err(message) => error(StatusCode::BAD_REQUEST, message),
    }
}

fn bad_request(message: impl Into<String>) -> Response {
    error(StatusCode::BAD_REQUEST, message)
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|e| format!("本机服务出错：{e}"))
}

async fn require_ffmpeg(app: &Shared) -> Result<PathBuf, String> {
    let root = app.root.clone();
    blocking(move || ffmpeg::require_ffmpeg(&root)).await?
}

/// POST /api/exports: check the request and create a job waiting for its uploads.
async fn exports_create(State(app): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if !local_origin(&headers, app.port) {
        return error(StatusCode::FORBIDDEN, "只允许本机页面调用合成服务");
    }
    let result = async {
        require_ffmpeg(&app).await?;
        if body.is_empty() || body.len() > 32_000_000 {
            return Err("请求数据大小无效".to_string());
        }
        let value: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
        let Value::Object(value) = value else { return Err("请求格式无效".to_string()) };
        let request = jobs::validate(&value)?;
        let job = app.jobs.create(request)?;
        Ok(json!({ "id": job.id }))
    }
    .await;
    match result {
        Ok(value) => json_response(StatusCode::OK, value),
        Err(message) => bad_request(message),
    }
}

/// GET /api/exports/<id>/status and /download.
async fn job_get(State(app): State<Shared>, UrlPath((id, action)): UrlPath<(String, String)>) -> Response {
    let job = match app.jobs.get(&id) {
        Ok(job) => job,
        Err(message) => return error(StatusCode::NOT_FOUND, message),
    };
    match action.as_str() {
        "status" => {
            let (state, progress, message) = job.snapshot();
            json_response(StatusCode::OK, json!({ "state": state, "progress": progress, "error": message }))
        }
        "download" => download(app, job).await,
        _ => api_missing().await,
    }
}

/// Frees the download slot if the transfer stopped early; deletes a delivered job's files.
struct DownloadGuard {
    job: Arc<Job>,
    completed: bool,
}

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        if self.completed {
            jobs::clean_job_files(&self.job, false);
        } else {
            self.job.state.lock().unwrap_or_else(|e| e.into_inner()).downloading = false;
        }
    }
}

async fn download(app: Shared, job: Arc<Job>) -> Response {
    {
        let mut state = job.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.state != "done" {
            return error(StatusCode::GONE, "视频尚未完成或下载已过期，请重新合成");
        }
        if state.downloading {
            return error(StatusCode::CONFLICT, "视频正在下载");
        }
        state.downloading = true;
    }
    let mut guard = DownloadGuard { job: job.clone(), completed: false };
    let output = job.path.join("output.mp4");
    let (file, size) = match tokio::fs::File::open(&output).await {
        Ok(file) => {
            let size = file.metadata().await.map(|meta| meta.len()).unwrap_or(0);
            (file, size)
        }
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, format!("本机服务出错：{e}")),
    };
    let name = format!("{}-歌词视频.mp4", job.request.filename);
    let quoted = percent_encoding::utf8_percent_encode(&name, PYTHON_QUOTE).to_string();
    // The job is delivered (and gone from the list) before its last bytes go out, so a client
    // that has the whole file never sees it again, as with the Python studio.
    let mut sent = 0u64;
    let stream = tokio_util::io::ReaderStream::with_capacity(file, 1024 * 1024).map(move |chunk| {
        if let Ok(bytes) = &chunk {
            sent += bytes.len() as u64;
            if sent >= size && !guard.completed {
                guard.completed = true;
                guard.job.state.lock().unwrap_or_else(|e| e.into_inner()).state = "delivered".into();
                app.jobs.remove(&guard.job.id);
            }
        }
        chunk
    });
    Response::builder()
        .header(header::CONTENT_TYPE, "video/mp4")
        .header(header::CONTENT_LENGTH, size)
        .header(header::CONTENT_DISPOSITION, format!("attachment; filename*=UTF-8''{quoted}"))
        .body(Body::from_stream(stream))
        .unwrap()
}

/// urllib.parse.quote: everything but letters, digits, "_.-~" and "/" is escaped.
const PYTHON_QUOTE: &percent_encoding::AsciiSet =
    &percent_encoding::NON_ALPHANUMERIC.remove(b'_').remove(b'.').remove(b'-').remove(b'~').remove(b'/');

/// POST /api/exports/<id>/{background,media,finish,cancel}.
async fn job_post(
    State(app): State<Shared>,
    UrlPath((id, action)): UrlPath<(String, String)>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if !local_origin(&headers, app.port) {
        return error(StatusCode::FORBIDDEN, "只允许本机页面调用合成服务");
    }
    let job = match app.jobs.get(&id) {
        Ok(job) => job,
        Err(message) => return bad_request(message),
    };
    let result = match action.as_str() {
        "background" => {
            let theme = job.request.project.get("theme").and_then(Value::as_str);
            if !matches!(theme, Some("flow-player" | "vinyl-player")) {
                Err("动态背景仅支持流光播放器和黑胶歌词".to_string())
            } else {
                upload(&app, &job, &headers, body, true).await
            }
        }
        "media" => upload(&app, &job, &headers, body, false).await,
        "finish" => finish(&app, &job).await,
        "cancel" => {
            let cancelled = job.clone();
            let _ = blocking(move || jobs::cancel_job(&cancelled)).await;
            Ok(json!({ "state": job.snapshot().0 }))
        }
        _ => return api_missing().await,
    };
    match result {
        Ok(value) => json_response(StatusCode::OK, value),
        Err(message) => bad_request(message),
    }
}

/// Stream a request body into the job folder (素材 may be several GB).
async fn upload(
    app: &Shared,
    job: &Arc<Job>,
    headers: &HeaderMap,
    body: Body,
    check_video: bool,
) -> Result<Value, String> {
    {
        let mut state = job.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.state != "preparing" || state.uploading {
            return Err("合成任务已开始或已结束".into());
        }
        state.uploading = true;
    }
    let result = receive(app, job, headers, body, check_video).await;
    let cancelled = {
        let mut state = job.state.lock().unwrap_or_else(|e| e.into_inner());
        state.uploading = false;
        state.state == "cancelled"
    };
    if cancelled {
        let job = job.clone();
        let _ = blocking(move || jobs::clean_job_files(&job, false)).await;
    }
    result
}

async fn receive(
    app: &Shared,
    job: &Arc<Job>,
    headers: &HeaderMap,
    body: Body,
    check_video: bool,
) -> Result<Value, String> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;
    let length: u64 = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0);
    if !(1..=8_000_000_000).contains(&length) {
        return Err("素材文件大小无效".into());
    }
    let filename = if check_video { "background.media" } else { "source.media" };
    let target = job.path.join(filename);
    let mut file = tokio::fs::File::create(&target).await.map_err(|e| e.to_string())?;
    let mut stream = body.into_data_stream();
    let mut remaining = length;
    while remaining > 0 {
        let chunk = match stream.next().await {
            Some(Ok(chunk)) if !chunk.is_empty() => chunk,
            Some(Ok(_)) => continue,
            _ => return Err("素材上传中断".into()),
        };
        let take = chunk.len().min(remaining as usize);
        file.write_all(&chunk[..take]).await.map_err(|e| e.to_string())?;
        remaining -= take as u64;
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);
    if check_video {
        let ffmpeg = require_ffmpeg(app).await?;
        let probed = target.clone();
        blocking(move || jobs::probe_video_source(&probed, &ffmpeg)).await??;
    }
    let mut state = job.state.lock().unwrap_or_else(|e| e.into_inner());
    if state.state == "cancelled" {
        return Err("合成已停止".into());
    }
    if check_video {
        state.background = Some(target);
    } else {
        state.source = Some(target);
    }
    Ok(json!({ "received": length }))
}

/// POST /api/exports/<id>/finish: check the uploads and start rendering in the background.
async fn finish(app: &Shared, job: &Arc<Job>) -> Result<Value, String> {
    let ffmpeg = require_ffmpeg(app).await?;
    let source = {
        let mut state = job.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.state != "preparing" || state.source.is_none() || state.uploading {
            return Err("请先完整上传素材".into());
        }
        state.state = "validating".into();
        state.source.clone().unwrap_or_default()
    };
    if job.request.use_video {
        let probe_ffmpeg = ffmpeg.clone();
        let probed = blocking(move || jobs::probe_video_source(&source, &probe_ffmpeg)).await?;
        if let Err(message) = probed {
            {
                let mut state = job.state.lock().unwrap_or_else(|e| e.into_inner());
                if state.state != "cancelled" {
                    state.state = "error".into();
                    state.terminal_at = Some(std::time::Instant::now());
                    state.error = message.clone();
                }
            }
            let cleaned = job.clone();
            let _ = blocking(move || jobs::clean_job_files(&cleaned, false)).await;
            return Err(message);
        }
    }
    {
        let mut state = job.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.state == "cancelled" {
            return Err("合成已停止".into());
        }
        state.state = "preparing-overlay".into();
        state.running = true;
    }
    let rendering = job.clone();
    std::thread::spawn(move || jobs::render_job(rendering, ffmpeg));
    Ok(json!({ "state": "preparing-overlay" }))
}

/// Where the preview renderer is: packed next to the page (`web/wasm/`), or — in a checkout —
/// the wasm build's output (`cargo build --release --target wasm32-unknown-unknown -p
/// songcut-wasm`). `SONGCUT_WASM` names another file.
pub fn preview_wasm(app: &AppState) -> Option<PathBuf> {
    let candidates = [
        std::env::var_os("SONGCUT_WASM").map(PathBuf::from),
        Some(app.web.join("wasm").join("songcut_wasm.wasm")),
        Some(app.root.join("target").join("wasm32-unknown-unknown").join("release").join("songcut_wasm.wasm")),
    ];
    candidates.into_iter().flatten().find(|path| path.is_file())
}

async fn wasm(State(app): State<Shared>) -> Response {
    let data = match preview_wasm(&app) {
        Some(path) => tokio::fs::read(path).await.ok(),
        None => None,
    };
    match data {
        Some(bytes) => Response::builder()
            .header(header::CONTENT_TYPE, "application/wasm")
            .header(header::CACHE_CONTROL, "no-cache")
            .body(Body::from(bytes))
            .unwrap(),
        None => error(StatusCode::NOT_FOUND, "预览渲染器（songcut_wasm.wasm）不存在，请先构建"),
    }
}

async fn api_missing() -> Response {
    error(StatusCode::NOT_FOUND, "接口不存在")
}

pub fn router(app: Shared) -> Router {
    // The page is local and changes with each update: never serve stale scripts.
    let page = ServeDir::new(&app.web).append_index_html_on_directories(true);
    let no_cache = SetResponseHeaderLayer::overriding(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Router::new()
        .route("/api/status", get(status))
        .route("/api/fonts", get(fonts))
        .route("/api/font-registry", get(font_registry))
        .route("/api/font-file", get(font_file))
        .route("/api/shutdown", post(shutdown))
        .route("/api/gif-preview", post(gif_preview))
        .route("/api/exports", post(exports_create))
        .route("/api/exports/{id}/{action}", get(job_get).post(job_post))
        .route("/api/{*rest}", get(api_missing).post(api_missing))
        .route("/wasm/songcut_wasm.wasm", get(wasm))
        .fallback_service(tower::ServiceBuilder::new().layer(no_cache).service(page))
        .layer(DefaultBodyLimit::max(300 * 1024 * 1024))
        .with_state(app)
}

/// Serve until /api/shutdown (or Ctrl+C).
pub async fn serve(listener: tokio::net::TcpListener, app: Shared) -> anyhow::Result<()> {
    let reaper = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            let jobs = reaper.clone();
            let _ = tokio::task::spawn_blocking(move || jobs.jobs.reap()).await;
        }
    });
    let cleanup = app.clone();
    let stop = app.clone();
    axum::serve(listener, router(app).into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = stop.shutdown.notified() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
        })
        .await?;
    tokio::task::spawn_blocking(move || cleanup.jobs.cleanup_all()).await?;
    Ok(())
}
