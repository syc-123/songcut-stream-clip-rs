//! Time the compositing helpers on export-sized inputs.
use songcut_render::compose::{self, Frame};

fn main() {
    let small: Vec<f32> = (0..45 * 80 * 3).map(|i| (i % 65536) as f32).collect();
    let started = std::time::Instant::now();
    for _ in 0..20 {
        std::hint::black_box(compose::upscale_field(&small, 45, 80, 1080, 1920, false));
    }
    eprintln!("field bicubic: {:.1} ms", started.elapsed().as_secs_f64() * 1000.0 / 20.0);
    let mut frame = Frame::new(1080, 1920);
    let backdrop: Vec<u8> = (0..540 * 960 * 3).map(|i| (i % 251) as u8).collect();
    let started = std::time::Instant::now();
    for _ in 0..20 {
        compose::upscale2x_shade_blend(&mut frame, &backdrop, 540, 960, 0.82, 115);
    }
    eprintln!("backdrop 2x: {:.1} ms", started.elapsed().as_secs_f64() * 1000.0 / 20.0);
    let small =
        Frame { width: 960, height: 540, data: (0..960 * 540 * 3).map(|i| (i % 253) as u8).collect(), deep: false };
    let started = std::time::Instant::now();
    for _ in 0..20 {
        std::hint::black_box(compose::ambient(&small, 1920, 1080, 0.75));
    }
    eprintln!("ambient 2x: {:.1} ms", started.elapsed().as_secs_f64() * 1000.0 / 20.0);
    let started = std::time::Instant::now();
    for _ in 0..20 {
        std::hint::black_box(frame.clone());
    }
    eprintln!("frame clone: {:.1} ms", started.elapsed().as_secs_f64() * 1000.0 / 20.0);
}
