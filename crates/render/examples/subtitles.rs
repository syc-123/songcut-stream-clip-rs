//! Render an ASS file with songcut's subtitle renderer at given moments, as straight-alpha PNGs.
//!
//! Usage: subtitles <file.ass> <out-prefix> <ms> [ms...]   (writes <out-prefix>-<ms>.png)
use songcut_render::subtitles::{Cache, Canvas, Script};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let script = Script::parse(&std::fs::read_to_string(&args[1]).expect("ass file"));
    let mut cache = Cache::default();
    for ms in &args[3..] {
        let now: i64 = ms.parse().expect("milliseconds");
        let mut canvas = Canvas::new(script.width as usize, script.height as usize);
        let started = std::time::Instant::now();
        script.render(now, &mut cache, &mut canvas);
        eprintln!("{ms} ms: {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
        let image = canvas.to_image();
        let file = std::fs::File::create(format!("{}-{ms}.png", args[2])).expect("png");
        let encoder = image::codecs::png::PngEncoder::new(std::io::BufWriter::new(file));
        image::ImageEncoder::write_image(
            encoder,
            &image.data,
            image.width,
            image.height,
            image::ExtendedColorType::Rgba8,
        )
        .expect("write png");
    }
}
