//! songcut.exe — 歌切制作台 (Rust).
//!
//! Double-click to start: if this version already runs on the port, just open the page;
//! if an older 歌切制作台 (for example the Python one) holds the port, offer to close it;
//! if something else holds it, explain and stop. The page opens once the service answers.
//! Closing the window (or 关闭制作台 on the page) stops the service.

use songcut_studio::{launch, server};

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::Notify;

struct Options {
    port: u16,
    open_browser: bool,
}

fn options() -> Result<Options, String> {
    let mut options = Options { port: server::DEFAULT_PORT, open_browser: true };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" => {
                options.port = args.next().and_then(|v| v.parse().ok()).ok_or("--port 需要一个端口号")?;
            }
            "--no-browser" => options.open_browser = false,
            "-h" | "--help" => {
                println!("用法：songcut [--port 端口] [--no-browser]");
                std::process::exit(0);
            }
            other => return Err(format!("不认识的参数：{other}")),
        }
    }
    Ok(options)
}

/// The tool's folder: next to the executable, or the repository root in development.
fn locate() -> (PathBuf, PathBuf) {
    if let Some(web) = std::env::var_os("SONGCUT_WEB") {
        let web = PathBuf::from(web);
        return (web.parent().map(PathBuf::from).unwrap_or_default(), web);
    }
    let exe_dir = std::env::current_exe().ok().and_then(|path| path.parent().map(PathBuf::from)).unwrap_or_default();
    if exe_dir.join("web").join("index.html").is_file() {
        return (exe_dir.clone(), exe_dir.join("web"));
    }
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    (repo.clone(), repo.join("web"))
}

fn pause_before_exit() {
    if cfg!(windows) {
        println!("\n按回车键关闭此窗口……");
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
    }
}

#[tokio::main]
async fn main() {
    let options = match options() {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    let (root, web) = locate();
    if !web.join("index.html").is_file() {
        eprintln!("找不到网页文件（{}）。请把 songcut.exe 和 web 文件夹放在同一个目录里。", web.display());
        pause_before_exit();
        std::process::exit(1);
    }
    let port = options.port;
    let url = format!("http://localhost:{port}/");
    let listener = match launch::prepare(port).await {
        launch::Outcome::AlreadyRunning => {
            println!("歌切制作台已经在运行：{url}");
            if options.open_browser {
                let _ = open::that(&url);
            }
            return;
        }
        launch::Outcome::Listen(listener) => listener,
        launch::Outcome::Stop(message) => {
            println!("{message}");
            pause_before_exit();
            std::process::exit(1);
        }
    };
    // Scan the fonts now (the bundled folder of this copy, then the system ones) so the editor's
    // font list and the first export do not wait for it.
    let bundled = web.join("fonts");
    std::thread::spawn(move || songcut_render::fonts::init(&bundled));
    let app = Arc::new(server::AppState { root, web, port, shutdown: Notify::new(), jobs: Default::default() });
    println!("歌切制作台已启动：{url}");
    println!("使用期间请保持此窗口打开；关闭窗口或在页面上点“关闭制作台”即可停止。");
    if options.open_browser {
        let _ = open::that(&url);
    }
    if let Err(error) = server::serve(listener, app).await {
        eprintln!("本机服务出错：{error}");
        pause_before_exit();
        std::process::exit(1);
    }
}
