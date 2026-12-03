//! RGBA images and the Pillow operations the still layers use, ported so results match
//! Pillow byte for byte: crop with rounded float boxes, resize (Resample.c, with RGBA
//! premultiplied like `Image.resize`), `ImageOps.fit`, and data-URI decoding.

use base64::Engine;

/// An 8-bit RGBA image (straight alpha, like Pillow mode "RGBA").
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Image({}x{})", self.width, self.height)
    }
}

/// An 8-bit greyscale image (Pillow mode "L"), used for masks.
#[derive(Clone, PartialEq, Eq)]
pub struct Gray {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for Gray {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Gray({}x{})", self.width, self.height)
    }
}

impl Gray {
    pub fn new(width: u32, height: u32) -> Gray {
        Gray { width, height, data: vec![0; width as usize * height as usize] }
    }

    pub fn pixel(&self, x: u32, y: u32) -> u8 {
        self.data[y as usize * self.width as usize + x as usize]
    }
}

/// Resampling filters (Pillow `Image.Resampling`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Box,
    Bilinear,
    Hamming,
    Bicubic,
    Lanczos,
}

impl Filter {
    fn support(self) -> f64 {
        match self {
            Filter::Box => 0.5,
            Filter::Bilinear | Filter::Hamming => 1.0,
            Filter::Bicubic => 2.0,
            Filter::Lanczos => 3.0,
        }
    }

    fn weight(self, x: f64) -> f64 {
        fn sinc(x: f64) -> f64 {
            if x == 0.0 {
                return 1.0;
            }
            let x = x * std::f64::consts::PI;
            x.sin() / x
        }
        match self {
            Filter::Box => {
                if x > -0.5 && x <= 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            Filter::Bilinear => {
                let x = x.abs();
                if x < 1.0 {
                    1.0 - x
                } else {
                    0.0
                }
            }
            Filter::Hamming => {
                let x = x.abs();
                if x == 0.0 {
                    1.0
                } else if x >= 1.0 {
                    0.0
                } else {
                    let x = x * std::f64::consts::PI;
                    // Pillow mixes float constants into the double expression.
                    x.sin() / x * (f64::from(0.54f32) + f64::from(0.46f32) * x.cos())
                }
            }
            Filter::Bicubic => {
                let a = -0.5;
                let x = x.abs();
                if x < 1.0 {
                    ((a + 2.0) * x - (a + 3.0)) * x * x + 1.0
                } else if x < 2.0 {
                    (((x - 5.0) * x + 8.0) * x - 4.0) * a
                } else {
                    0.0
                }
            }
            Filter::Lanczos => {
                if (-3.0..3.0).contains(&x) {
                    sinc(x) * sinc(x / 3.0)
                } else {
                    0.0
                }
            }
        }
    }
}

const PRECISION_BITS: u32 = 32 - 8 - 2;

fn clip8(value: i32) -> u8 {
    (value >> PRECISION_BITS).clamp(0, 255) as u8
}

fn accumulate(sums: &mut [i32; 4], pixel: &[u8], weight: i32) {
    for (sum, &channel) in sums.iter_mut().zip(pixel) {
        *sum += i32::from(channel) * weight;
    }
}

fn store(out: &mut [u8], sums: [i32; 4]) {
    for (channel, sum) in out.iter_mut().zip(sums) {
        *channel = clip8(sum);
    }
}

/// Resample.c precompute_coeffs: per output pixel the first source pixel, the count and the
/// fixed-point weights.
fn coefficients(
    in_size: u32,
    in0: f32,
    in1: f32,
    out_size: u32,
    filter: Filter,
) -> (usize, Vec<(usize, usize)>, Vec<i32>) {
    let scale = f64::from(in1 - in0) / f64::from(out_size);
    let filterscale = scale.max(1.0);
    let support = filter.support() * filterscale;
    let ksize = support.ceil() as usize * 2 + 1;
    let mut bounds = Vec::with_capacity(out_size as usize);
    let mut weights = vec![0i32; out_size as usize * ksize];
    for xx in 0..out_size as usize {
        let center = f64::from(in0) + (xx as f64 + 0.5) * scale;
        let ss = 1.0 / filterscale;
        let xmin = ((center - support + 0.5) as i32).max(0);
        let xmax = ((center + support + 0.5) as i32).min(in_size as i32) - xmin;
        let xmax = xmax.max(0) as usize;
        let mut k = vec![0f64; xmax];
        let mut total = 0.0;
        for (x, weight) in k.iter_mut().enumerate() {
            *weight = filter.weight((x as f64 + f64::from(xmin) - center + 0.5) * ss);
            total += *weight;
        }
        for (x, weight) in k.iter().enumerate() {
            let normalized = if total != 0.0 { weight / total } else { *weight };
            let fixed = normalized * f64::from(1u32 << PRECISION_BITS);
            weights[xx * ksize + x] = if normalized < 0.0 { (-0.5 + fixed) as i32 } else { (0.5 + fixed) as i32 };
        }
        bounds.push((xmin as usize, xmax));
    }
    (ksize, bounds, weights)
}

impl Image {
    pub fn new(width: u32, height: u32) -> Image {
        Image { width, height, data: vec![0; width as usize * height as usize * 4] }
    }

    pub fn filled(width: u32, height: u32, color: [u8; 4]) -> Image {
        let mut image = Image::new(width, height);
        for pixel in image.data.as_chunks_mut::<4>().0 {
            pixel.copy_from_slice(&color);
        }
        image
    }

    pub fn from_rgba(width: u32, height: u32, data: Vec<u8>) -> Image {
        assert_eq!(data.len(), width as usize * height as usize * 4);
        Image { width, height, data }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let index = (y as usize * self.width as usize + x as usize) * 4;
        [self.data[index], self.data[index + 1], self.data[index + 2], self.data[index + 3]]
    }

    pub fn put_pixel(&mut self, x: u32, y: u32, color: [u8; 4]) {
        let index = (y as usize * self.width as usize + x as usize) * 4;
        self.data[index..index + 4].copy_from_slice(&color);
    }

    /// Pillow `Image.crop(box)`: the box is rounded (Python `round`), outside pixels are clear.
    pub fn crop(&self, left: f64, top: f64, right: f64, bottom: f64) -> Image {
        let [x0, y0, x1, y1] = [left, top, right, bottom].map(|value| value.round_ties_even() as i64);
        let (width, height) = ((x1 - x0).max(0) as u32, (y1 - y0).max(0) as u32);
        let mut out = Image::new(width, height);
        for y in 0..height as i64 {
            let source_y = y + y0;
            if source_y < 0 || source_y >= i64::from(self.height) {
                continue;
            }
            let from = x0.max(0);
            let to = x1.min(i64::from(self.width));
            if from >= to {
                continue;
            }
            let source = (source_y as usize * self.width as usize + from as usize) * 4;
            let target = (y as usize * width as usize + (from - x0) as usize) * 4;
            let length = (to - from) as usize * 4;
            out.data[target..target + length].copy_from_slice(&self.data[source..source + length]);
        }
        out
    }

    /// Pillow `Image.resize(size, filter, box)` for mode RGBA: premultiply, resample, undo.
    pub fn resize(&self, width: u32, height: u32, filter: Filter, area: Option<[f32; 4]>) -> Image {
        let area = area.unwrap_or([0.0, 0.0, self.width as f32, self.height as f32]);
        if (width, height) == (self.width, self.height) && area == [0.0, 0.0, self.width as f32, self.height as f32] {
            return self.clone();
        }
        let premultiplied = self.premultiplied();
        premultiplied.resample(width, height, filter, area).unpremultiplied()
    }

    /// Pillow `ImageOps.fit(image, size, method)` with centred cropping and no bleed.
    pub fn fit(&self, width: u32, height: u32, filter: Filter) -> Image {
        let (live_width, live_height) = (f64::from(self.width), f64::from(self.height));
        let live_ratio = live_width / live_height;
        let output_ratio = f64::from(width) / f64::from(height);
        let (crop_width, crop_height) = if live_ratio == output_ratio {
            (live_width, live_height)
        } else if live_ratio >= output_ratio {
            (output_ratio * live_height, live_height)
        } else {
            (live_width, live_width / output_ratio)
        };
        let left = (live_width - crop_width) * 0.5;
        let top = (live_height - crop_height) * 0.5;
        let area = [left, top, left + crop_width, top + crop_height].map(|value| value as f32);
        self.resize(width, height, filter, Some(area))
    }

    /// Mode RGBA -> RGBa (premultiplied alpha), as Pillow converts before transforms.
    pub(crate) fn premultiplied_copy(&self) -> Image {
        self.premultiplied()
    }

    /// Mode RGBa -> RGBA.
    pub(crate) fn unpremultiplied_copy(self) -> Image {
        self.unpremultiplied()
    }

    /// Mode RGBA -> RGBa (Convert.c rgbA2rgba).
    fn premultiplied(&self) -> Image {
        let mut out = self.clone();
        for pixel in out.data.as_chunks_mut::<4>().0 {
            let alpha = u32::from(pixel[3]);
            for channel in &mut pixel[..3] {
                let tmp = u32::from(*channel) * alpha + 128;
                *channel = (((tmp >> 8) + tmp) >> 8) as u8;
            }
        }
        out
    }

    /// Mode RGBa -> RGBA (Convert.c rgba2rgbA).
    fn unpremultiplied(mut self) -> Image {
        for pixel in self.data.as_chunks_mut::<4>().0 {
            let alpha = u32::from(pixel[3]);
            if alpha != 0 && alpha != 255 {
                for channel in &mut pixel[..3] {
                    *channel = ((255 * u32::from(*channel)) / alpha).min(255) as u8;
                }
            }
        }
        self
    }

    /// Resample.c ImagingResampleInner (8 bits per channel, 4 bands).
    fn resample(&self, width: u32, height: u32, filter: Filter, area: [f32; 4]) -> Image {
        let need_horizontal = width != self.width || area[0] != 0.0 || area[2] != width as f32;
        let need_vertical = height != self.height || area[1] != 0.0 || area[3] != height as f32;
        let (ksize_h, bounds_h, weights_h) = coefficients(self.width, area[0], area[2], width, filter);
        let (ksize_v, mut bounds_v, weights_v) = coefficients(self.height, area[1], area[3], height, filter);
        let first_row = bounds_v[0].0;
        let last_row = bounds_v[height as usize - 1].0 + bounds_v[height as usize - 1].1;
        let mut source = std::borrow::Cow::Borrowed(self);
        if need_horizontal {
            for bound in &mut bounds_v {
                bound.0 -= first_row;
            }
            let rows = (last_row - first_row) as u32;
            let mut temp = Image::new(width, rows);
            let row_bytes = self.width as usize * 4;
            for yy in 0..rows as usize {
                let row = &self.data[(yy + first_row) * row_bytes..(yy + first_row + 1) * row_bytes];
                for (xx, &(xmin, xmax)) in bounds_h.iter().enumerate() {
                    let k = &weights_h[xx * ksize_h..xx * ksize_h + xmax];
                    let mut sums = [1i32 << (PRECISION_BITS - 1); 4];
                    for (x, weight) in k.iter().enumerate() {
                        accumulate(&mut sums, &row[(x + xmin) * 4..(x + xmin) * 4 + 4], *weight);
                    }
                    let target = (yy * width as usize + xx) * 4;
                    store(&mut temp.data[target..target + 4], sums);
                }
            }
            source = std::borrow::Cow::Owned(temp);
        }
        if !need_vertical {
            return source.into_owned();
        }
        let input = source.as_ref();
        let mut out = Image::new(input.width, height);
        let row_bytes = input.width as usize * 4;
        for (yy, &(ymin, ymax)) in bounds_v.iter().enumerate() {
            let k = &weights_v[yy * ksize_v..yy * ksize_v + ymax];
            for xx in 0..input.width as usize {
                let mut sums = [1i32 << (PRECISION_BITS - 1); 4];
                for (y, weight) in k.iter().enumerate() {
                    let index = (y + ymin) * row_bytes + xx * 4;
                    accumulate(&mut sums, &input.data[index..index + 4], *weight);
                }
                let target = (yy * input.width as usize + xx) * 4;
                store(&mut out.data[target..target + 4], sums);
            }
        }
        out
    }

    /// Pillow `Image.alpha_composite(im, dest)`: draw `top` over this image at (x, y);
    /// destinations off the image are clipped.
    pub fn alpha_composite(&mut self, top: &Image, x: i64, y: i64) {
        let (width, height) = (i64::from(self.width), i64::from(self.height));
        let (columns, rows) = (i64::from(top.width), i64::from(top.height));
        let (first_column, last_column) = ((-x).max(0), (width - x).min(columns));
        let (first_row, last_row) = ((-y).max(0), (height - y).min(rows));
        if first_column >= last_column || first_row >= last_row {
            return;
        }
        let span = (last_column - first_column) as usize * 4;
        for row in first_row..last_row {
            let from = (row * columns + first_column) as usize * 4;
            let to = ((row + y) * width + first_column + x) as usize * 4;
            let source = &top.data[from..from + span];
            let target = &mut self.data[to..to + span];
            for (destination, pixel) in target.chunks_exact_mut(4).zip(source.chunks_exact(4)) {
                // A transparent source pixel leaves the destination as it is.
                if pixel[3] != 0 {
                    let out = composite_pixel(
                        [destination[0], destination[1], destination[2], destination[3]],
                        [pixel[0], pixel[1], pixel[2], pixel[3]],
                    );
                    destination.copy_from_slice(&out);
                }
            }
        }
    }

    /// Decode PNG / JPEG / GIF / WebP / BMP bytes into RGBA (Pillow `Image.open(...).convert("RGBA")`).
    pub fn decode(bytes: &[u8]) -> Option<Image> {
        if bytes.starts_with(&[0xff, 0xd8]) {
            if let Some(image) = decode_jpeg(bytes) {
                return Some(image);
            }
        }
        let decoded = image::load_from_memory(bytes).ok()?;
        let rgba = decoded.to_rgba8();
        let (width, height) = rgba.dimensions();
        Some(Image { width, height, data: rgba.into_raw() })
    }

    /// Encode as PNG (for FFmpeg inputs and tests).
    pub fn encode_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new_with_quality(
            &mut out,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::Adaptive,
        );
        image::ImageEncoder::write_image(encoder, &self.data, self.width, self.height, image::ExtendedColorType::Rgba8)
            .expect("PNG encoding into memory");
        out
    }
}

/// WebAssembly has no mozjpeg: the `image` crate decodes JPEG (a level or two off Pillow).
#[cfg(target_arch = "wasm32")]
fn decode_jpeg(_bytes: &[u8]) -> Option<Image> {
    None
}

/// JPEG through libjpeg-turbo's decoder (mozjpeg), as Pillow does: same IDCT, same fancy
/// chroma upsampling, so the pixels are identical. CMYK files fall back to the `image` crate.
#[cfg(not(target_arch = "wasm32"))]
fn decode_jpeg(bytes: &[u8]) -> Option<Image> {
    std::panic::catch_unwind(|| {
        let decompress = mozjpeg::Decompress::new_mem(bytes).ok()?;
        if !matches!(
            decompress.color_space(),
            mozjpeg::ColorSpace::JCS_YCbCr | mozjpeg::ColorSpace::JCS_RGB | mozjpeg::ColorSpace::JCS_GRAYSCALE
        ) {
            return None;
        }
        let mut started = decompress.rgb().ok()?;
        let (width, height) = (started.width() as u32, started.height() as u32);
        let pixels: Vec<[u8; 3]> = started.read_scanlines().ok()?;
        started.finish().ok()?;
        let mut data = Vec::with_capacity(pixels.len() * 4);
        for [red, green, blue] in pixels {
            data.extend_from_slice(&[red, green, blue, 255]);
        }
        (data.len() == width as usize * height as usize * 4).then_some(Image { width, height, data })
    })
    .ok()
    .flatten()
}

/// AlphaComposite.c: Pillow's integer "over" operator for straight-alpha RGBA.
pub fn composite_pixel(destination: [u8; 4], source: [u8; 4]) -> [u8; 4] {
    if source[3] == 0 {
        return destination;
    }
    // blend = dst.a * (255 - src.a); outa255 = src.a * 255 + blend
    let src_a = u32::from(source[3]);
    let blend = u32::from(destination[3]) * (255 - src_a);
    let out_a255 = src_a * 255 + blend;
    let coef1 = src_a * 255 * 255 * (1 << 7) / out_a255;
    let coef2 = 255 * (1 << 7) - coef1;
    let mut out = [0u8; 4];
    for band in 0..3 {
        let tmp = u32::from(source[band]) * coef1 + u32::from(destination[band]) * coef2;
        let tmp = tmp + (0x80 << 7);
        out[band] = (((tmp >> 8) + tmp) >> (8 + 7)) as u8;
    }
    let tmp = out_a255 + 0x80;
    out[3] = (((tmp >> 8) + tmp) >> 8) as u8;
    out
}

/// The bytes of a `data:...;base64,` URI (Python `b64decode(..., validate=True)`).
pub fn data_uri_bytes(data_uri: &str) -> Option<Vec<u8>> {
    let (_, payload) = data_uri.split_once(',')?;
    let engine = base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::RequireCanonical),
    );
    engine.decode(payload).ok()
}

/// common.py `decode_image`: the full picture of a data URI, or `None`.
pub fn decode_image(data_uri: &str) -> Option<Image> {
    Image::decode(&data_uri_bytes(data_uri)?)
}
