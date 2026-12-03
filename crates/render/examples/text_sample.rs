//! Render a sample line with the theme font to a PNG (compare the FreeType and pure-Rust text
//! backends: `--features pure-text`).
fn main() {
    let out = std::env::args().nth(1).expect("output png");
    songcut_render::fonts::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/fonts"));
    let font = songcut_render::text::Font::theme("sans_bold", 56.0).expect("font");
    let (mask, _) = font.render("第二句歌词 Hello 0123", "la", (0.0, 0.0)).expect("render");
    let file = std::fs::File::create(out).unwrap();
    let encoder = image::codecs::png::PngEncoder::new(std::io::BufWriter::new(file));
    image::ImageEncoder::write_image(encoder, &mask.data, mask.width, mask.height, image::ExtendedColorType::L8)
        .unwrap();
}
