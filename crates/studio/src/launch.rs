//! What is already listening on the port (same rules as studio/launch.py):
//!   this version                    -> just open the page
//!   another 歌切制作台 (e.g. Python)  -> offer to close it, then start this one
//!   something else                  -> explain and stop (never open the wrong page)

use std::io::Write;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::server::{APP_ID, APP_VERSION};

pub enum Outcome {
    AlreadyRunning,
    Listen(TcpListener),
    Stop(String),
}

enum Found {
    This,
    Other,
    Studio,
    Free,
}

/// A tiny HTTP/1.0 request to 127.0.0.1 (no client library needed for two calls).
async fn request(port: u16, method: &str, path: &str) -> Option<(u16, String)> {
    let attempt = async {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        let head = format!(
            "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://localhost:{port}\r\nContent-Length: 0\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).await.ok()?;
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.ok()?;
        let text = String::from_utf8_lossy(&raw).to_string();
        let code = text.split_whitespace().nth(1)?.parse().ok()?;
        let body = text.split_once("\r\n\r\n").map(|(_, body)| body.to_string()).unwrap_or_default();
        Some((code, body))
    };
    tokio::time::timeout(Duration::from_secs(3), attempt).await.ok().flatten()
}

async fn port_open(port: u16) -> bool {
    matches!(tokio::time::timeout(Duration::from_millis(500), TcpStream::connect(("127.0.0.1", port))).await, Ok(Ok(_)))
}

async fn detect(port: u16) -> Found {
    if !port_open(port).await {
        return Found::Free;
    }
    let Some((200, body)) = request(port, "GET", "/api/status").await else {
        return Found::Other;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) else {
        return Found::Other;
    };
    if value["app"] == APP_ID && value["version"] == APP_VERSION {
        return Found::This;
    }
    // Every 歌切制作台 answers /api/status with an FFmpeg "available" flag.
    if value.get("available").is_some() {
        Found::Studio
    } else {
        Found::Other
    }
}

fn ask_yes(question: &str) -> bool {
    print!("{question} [Y/n] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).unwrap_or(0) == 0 {
        return false;
    }
    matches!(answer.trim().to_lowercase().as_str(), "" | "y" | "yes" | "是")
}

async fn wait_closed(port: u16, seconds: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline {
        if !port_open(port).await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    !port_open(port).await
}

async fn bind(port: u16) -> Result<TcpListener, String> {
    TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|error| format!("端口 {port} 无法使用（{error}）。请关闭占用它的程序后重试。"))
}

pub async fn prepare(port: u16) -> Outcome {
    match detect(port).await {
        Found::This => Outcome::AlreadyRunning,
        Found::Free => bind(port).await.map_or_else(Outcome::Stop, Outcome::Listen),
        Found::Other => Outcome::Stop(format!(
            "端口 {port} 被其他程序占用，无法启动歌切制作台。\n请关闭占用该端口的程序（或在任务管理器里结束残留的 songcut.exe / python.exe）后重试。"
        )),
        Found::Studio => {
            println!("检测到另一个版本的歌切制作台正在运行（例如 Python 版），它占用了端口 {port}。");
            let ask = tokio::task::spawn_blocking(|| ask_yes("关闭它（会停止它正在进行的合成）并启动这个版本吗？"));
            if !ask.await.unwrap_or(false) {
                return Outcome::Stop("已取消。另一个版本仍在运行。".into());
            }
            let closed = matches!(request(port, "POST", "/api/shutdown").await, Some((200, _)));
            if !closed || !wait_closed(port, 10).await {
                return Outcome::Stop(
                    "没能自动关闭它。请在它的页面右上角点“关闭制作台”，或在任务管理器里结束 python.exe / pythonw.exe，然后重新打开。"
                        .into(),
                );
            }
            println!("已关闭。");
            bind(port).await.map_or_else(Outcome::Stop, Outcome::Listen)
        }
    }
}
