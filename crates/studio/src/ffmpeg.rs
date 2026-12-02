//! Finding FFmpeg (same order as the Python studio): SONGCUT_FFMPEG, PATH, a portable copy
//! next to the tool, then a few known install locations.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// CREATE_NO_WINDOW: FFmpeg must not flash a console window on Windows.
#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;

/// A `Command` that never opens a console window on Windows.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    command.creation_flags(NO_WINDOW);
    command
}

fn executable(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn on_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|dir| dir.join(executable(name))).find(|candidate| candidate.is_file())
}

pub fn find_ffmpeg(root: &Path) -> Option<PathBuf> {
    if let Some(configured) = std::env::var_os("SONGCUT_FFMPEG") {
        let path = PathBuf::from(configured);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Some(found) = on_path("ffmpeg") {
        return Some(found);
    }
    let known = [
        root.join("ffmpeg").join("bin").join(executable("ffmpeg")),
        root.join("ffmpeg").join(executable("ffmpeg")),
        PathBuf::from(r"C:\Program Files\Shutter Encoder\app\Library\ffmpeg.exe"),
        PathBuf::from(r"C:\Program Files (x86)\Lenovo\LegionZone\2.0.29.9292\SEGamingAI\services\editor\ffmpeg.exe"),
    ];
    known.into_iter().find(|path| path.is_file())
}

/// ffprobe next to the given ffmpeg, or on PATH.
pub fn find_ffprobe(ffmpeg: &Path) -> Option<PathBuf> {
    let sibling = ffmpeg.with_file_name(executable("ffprobe"));
    if sibling.is_file() {
        return Some(sibling);
    }
    on_path("ffprobe")
}

static ASS_SUPPORT: Mutex<Vec<(PathBuf, bool)>> = Mutex::new(Vec::new());

/// Whether this FFmpeg has the libass `ass` filter (cached per executable).
pub fn supports_ass(ffmpeg: &Path) -> bool {
    if let Some((_, known)) = ASS_SUPPORT.lock().unwrap().iter().find(|(path, _)| path == ffmpeg) {
        return *known;
    }
    let found = command(ffmpeg)
        .args(["-hide_banner", "-filters"])
        .output()
        .map(|output| {
            output.status.success()
                && String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .any(|line| line.split_whitespace().nth(1) == Some("ass"))
        })
        .unwrap_or(false);
    ASS_SUPPORT.lock().unwrap().push((ffmpeg.to_path_buf(), found));
    found
}

/// The FFmpeg to export with, or the message to show when there is none.
pub fn require_ffmpeg(root: &Path) -> Result<PathBuf, String> {
    let ffmpeg = find_ffmpeg(root).ok_or("找不到 FFmpeg，请安装或设置 SONGCUT_FFMPEG")?;
    if !supports_ass(&ffmpeg) {
        return Err("当前 FFmpeg 缺少 ASS 字幕（libass）功能，请换用完整版 FFmpeg".into());
    }
    Ok(ffmpeg)
}

/// Run a command, collecting stdout / stderr, killed after `timeout`.
pub fn output_with_timeout(
    mut command: Command,
    timeout: std::time::Duration,
) -> std::io::Result<std::process::Output> {
    use std::io::Read;
    use std::process::Stdio;
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let out_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stdout.read_to_end(&mut buffer);
        buffer
    });
    let err_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stderr.read_to_end(&mut buffer);
        buffer
    });
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out"));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    Ok(std::process::Output {
        status,
        stdout: out_reader.join().unwrap_or_default(),
        stderr: err_reader.join().unwrap_or_default(),
    })
}
