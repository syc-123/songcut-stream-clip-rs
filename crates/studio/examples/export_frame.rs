//! Render frames of an export with the phase 2 compositor, as PNGs (to compare with the phase 1
//! filter graph frame by frame, before encoding).
//!
//! Usage: export_frame <request.json> <job-folder> <source-media> <out-prefix> <n> [n...]
use std::path::PathBuf;

use songcut_studio::export::{self, ExportJob};
use songcut_studio::frames;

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
        source: Some(PathBuf::from(&args[3])),
        background: None,
        adaptive_groups: Vec::new(),
    };
    let assets = export::build_assets(&job, None).unwrap();
    let plan = frames::plan_for(&job, &assets).unwrap();
    let mut scratch = frames::Scratch::default();
    for n in &args[5..] {
        let n: usize = n.parse().unwrap();
        let started = std::time::Instant::now();
        let frame = plan.render(n, &frames::Inputs::default(), &mut scratch);
        eprintln!("frame {n}: {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
        let file = std::fs::File::create(format!("{}-{n}.png", args[4])).unwrap();
        let encoder = image::codecs::png::PngEncoder::new(std::io::BufWriter::new(file));
        image::ImageEncoder::write_image(
            encoder,
            &frame.data,
            frame.width as u32,
            frame.height as u32,
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    }
}
