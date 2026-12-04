//! Build an export's overlay assets and print its FFmpeg command (one argument per line),
//! for profiling the filter graph by hand.
//!
//! Usage: export_command <request.json> <job-folder> [source-media]
//! With SONGCUT_PRINT=decoder / encoder: phase 2's decoder or encoder command instead.
use std::path::PathBuf;

use songcut_studio::export::{self, ExportJob};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let request: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    let parsed = songcut_studio::jobs::validate(request.as_object().unwrap()).unwrap();
    let path = PathBuf::from(&args[2]);
    std::fs::create_dir_all(&path).unwrap();
    songcut_render::fonts::init(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/fonts"));
    let job = ExportJob {
        path,
        project: parsed.project,
        duration: parsed.duration,
        use_video: parsed.use_video,
        placement: parsed.placement,
        source: args.get(3).map(PathBuf::from),
        background: None,
        adaptive_groups: Vec::new(),
    };
    let started = std::time::Instant::now();
    let assets = export::build_assets(&job, None).unwrap();
    eprintln!("assets: {:.2}s", started.elapsed().as_secs_f64());
    let ffmpeg = songcut_studio::ffmpeg::find_ffmpeg(std::path::Path::new(".")).unwrap();
    let mut command = export::build_command(&job, &ffmpeg, export::export_fps(&job), &assets, export::export_threads());
    match std::env::var("SONGCUT_PRINT").as_deref() {
        Ok("decoder") => {
            let plan = songcut_studio::frames::plan_for(&job, &assets).unwrap();
            command = plan.decoder.map(|d| d.command).unwrap_or_default();
            if let Some(first) = command.first_mut() {
                *first = ffmpeg.to_string_lossy().into_owned();
            }
        }
        Ok("encoder") => {
            let plan = songcut_studio::frames::plan_for(&job, &assets).unwrap();
            command = songcut_studio::frames::encoder_command(&job, &ffmpeg, &plan, export::export_threads());
        }
        _ => {}
    }
    for part in command {
        println!("{part}");
    }
}
