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

use crate::ffmpeg;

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

/// Fonts for the layout editor. Phase 0 lists the bundled fixed-weight fonts (fonts.json);
/// the installed system fonts follow with the port of studio/common.py (Phase 1).
async fn fonts(State(app): State<Shared>) -> Response {
    let manifest = std::fs::read_to_string(app.web.join("fonts").join("fonts.json")).unwrap_or_default();
    let items: Vec<Value> = serde_json::from_str(&manifest).unwrap_or_default();
    let fonts: Vec<Value> = items
        .iter()
        .filter(|item| !item["weight"].as_str().unwrap_or("").contains(' '))
        .map(|item| json!({ "family": item["family"], "label": item["label"], "bundled": true }))
        .collect();
    json_response(StatusCode::OK, json!({ "fonts": fonts }))
}

async fn shutdown(State(app): State<Shared>, headers: HeaderMap) -> Response {
    if !local_origin(&headers, app.port) {
        return error(StatusCode::FORBIDDEN, "只允许本机页面调用合成服务");
    }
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
        let folder = std::env::temp_dir().join(format!("songcut-gif-{}", random_id()));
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

/// Exports arrive with the port of studio/export.py (Phase 1).
async fn exports_pending(State(app): State<Shared>, headers: HeaderMap) -> Response {
    if !local_origin(&headers, app.port) {
        return error(StatusCode::FORBIDDEN, "只允许本机页面调用合成服务");
    }
    error(StatusCode::BAD_REQUEST, "Rust 版的视频导出还在移植中，暂时请用 Python 版（存档1）导出")
}

async fn job_pending(UrlPath((_id, _action)): UrlPath<(String, String)>) -> Response {
    error(StatusCode::NOT_FOUND, "合成任务不存在")
}

async fn api_missing() -> Response {
    error(StatusCode::NOT_FOUND, "接口不存在")
}

pub fn random_id() -> String {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).expect("random bytes");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn router(app: Shared) -> Router {
    // The page is local and changes with each update: never serve stale scripts.
    let page = ServeDir::new(&app.web).append_index_html_on_directories(true);
    let no_cache = SetResponseHeaderLayer::overriding(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Router::new()
        .route("/api/status", get(status))
        .route("/api/fonts", get(fonts))
        .route("/api/shutdown", post(shutdown))
        .route("/api/gif-preview", post(gif_preview))
        .route("/api/exports", post(exports_pending))
        .route("/api/exports/{id}/{action}", get(job_pending).post(job_pending))
        .route("/api/{*rest}", get(api_missing).post(api_missing))
        .fallback_service(tower::ServiceBuilder::new().layer(no_cache).service(page))
        .layer(DefaultBodyLimit::max(300 * 1024 * 1024))
        .with_state(app)
}

/// Serve until /api/shutdown (or Ctrl+C).
pub async fn serve(listener: tokio::net::TcpListener, app: Shared) -> anyhow::Result<()> {
    let stop = app.clone();
    axum::serve(listener, router(app).into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = stop.shutdown.notified() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
        })
        .await?;
    Ok(())
}
