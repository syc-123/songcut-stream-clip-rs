//! The other Pillow image operations the still layers use, ported byte for byte:
//! GaussianBlur (BoxBlur.c), rotate with BICUBIC (Geometry.c), ImageEnhance.Color + blend,
//! paste with a mask, ImageChops.add, point tables, channel access, effect_noise.

use crate::image::{Gray, Image};

// ---------------------------------------------------------------- blur (BoxBlur.c) ----

/// _gaussian_blur_radius: box radius giving a Gaussian of `radius` after `passes` boxes
/// (C float arithmetic, with the double steps where the C code uses doubles).
fn gaussian_box_radius(radius: f32, passes: i32) -> f32 {
    let sigma2 = radius * radius / passes as f32;
    let length = (12.0 * f64::from(sigma2) + 1.0).sqrt() as f32;
    let l = ((f64::from(length) - 1.0) / 2.0).floor() as f32;
    let mut a = (2.0 * l + 1.0) * (l * (l + 1.0) - 3.0 * sigma2);
    a /= 6.0 * (sigma2 - (l + 1.0) * (l + 1.0));
    l + a
}

/// ImagingLineBoxBlur for `bands` interleaved channels (u32 wrapping like the C code).
fn line_box_blur(out: &mut [u8], input: &[u8], bands: usize, radius: usize, ww: u32, fw: u32) {
    let size = input.len() / bands;
    let lastx = size - 1;
    let edge_a = (radius + 1).min(size);
    let edge_b = size.saturating_sub(radius + 1);
    let at = |x: usize, band: usize| u32::from(input[x * bands + band]);
    for band in 0..bands {
        let mut acc = at(0, band).wrapping_mul(radius as u32 + 1);
        for x in 0..edge_a.saturating_sub(1) {
            acc = acc.wrapping_add(at(x, band));
        }
        acc = acc.wrapping_add(at(lastx, band).wrapping_mul((radius + 1 - edge_a) as u32));
        let mut step = |x: usize, subtract: usize, add: usize, left: usize, right: usize, acc: &mut u32| {
            *acc = acc.wrapping_add(at(add, band)).wrapping_sub(at(subtract, band));
            let bulk = acc.wrapping_mul(ww).wrapping_add((at(left, band) + at(right, band)).wrapping_mul(fw));
            out[x * bands + band] = (bulk.wrapping_add(1 << 23) >> 24) as u8;
        };
        if edge_a <= edge_b {
            for x in 0..edge_a {
                step(x, 0, x + radius, 0, x + radius + 1, &mut acc);
            }
            for x in edge_a..edge_b {
                step(x, x - radius - 1, x + radius, x - radius - 1, x + radius + 1, &mut acc);
            }
            for x in edge_b..=lastx {
                step(x, x - radius - 1, lastx, x - radius - 1, lastx, &mut acc);
            }
        } else {
            for x in 0..edge_b {
                step(x, 0, x + radius, 0, x + radius + 1, &mut acc);
            }
            for x in edge_b..edge_a {
                step(x, 0, lastx, 0, lastx, &mut acc);
            }
            for x in edge_a..=lastx {
                step(x, x - radius - 1, lastx, x - radius - 1, lastx, &mut acc);
            }
        }
    }
}

/// ImagingHorizontalBoxBlur on rows of `width` pixels with `bands` channels, in place.
fn horizontal_box_blur(data: &mut [u8], width: usize, bands: usize, float_radius: f32) {
    if width == 0 {
        return;
    }
    let radius = float_radius as usize;
    let ww = (16_777_216.0f32 / (float_radius * 2.0 + 1.0)) as u32;
    let fw = (16_777_216u32.wrapping_sub((radius as u32 * 2 + 1).wrapping_mul(ww))) / 2;
    let mut line = vec![0u8; width * bands];
    for row in data.chunks_mut(width * bands) {
        line_box_blur(&mut line, row, bands, radius, ww, fw);
        row.copy_from_slice(&line);
    }
}

fn transpose(data: &[u8], width: usize, height: usize, bands: usize) -> Vec<u8> {
    let mut out = vec![0u8; data.len()];
    for y in 0..height {
        for x in 0..width {
            let from = (y * width + x) * bands;
            let to = (x * height + y) * bands;
            out[to..to + bands].copy_from_slice(&data[from..from + bands]);
        }
    }
    out
}

/// ImagingBoxBlur with `passes` passes in each direction.
fn box_blur(data: &mut Vec<u8>, width: usize, height: usize, bands: usize, radius: f32, passes: i32) {
    if width == 0 || height == 0 || radius == 0.0 {
        return;
    }
    for _ in 0..passes {
        horizontal_box_blur(data, width, bands, radius);
    }
    let mut transposed = transpose(data, width, height, bands);
    for _ in 0..passes {
        horizontal_box_blur(&mut transposed, height, bands, radius);
    }
    *data = transpose(&transposed, height, width, bands);
}

/// [`box_blur`] restricted to the part of the picture it can change. Zero stays zero under a
/// box pass (the rounding bias is below one), so pixels further than `passes * (radius + 1)`
/// from any non-zero pixel stay zero, and a crop whose border stays zero blurs exactly like the
/// whole picture (the clamped edge repeats zeros). Shadows are small on a full canvas: this
/// is what makes a preview rebuild quick.
fn sparse_box_blur(data: &mut Vec<u8>, width: usize, height: usize, bands: usize, radius: f32, passes: i32) {
    if width == 0 || height == 0 || radius == 0.0 {
        return;
    }
    let stride = width * bands;
    let row_used = |y: usize| data[y * stride..(y + 1) * stride].iter().any(|&v| v != 0);
    let Some(top) = (0..height).find(|&y| row_used(y)) else { return };
    let bottom = (0..height).rev().find(|&y| row_used(y)).unwrap_or(top);
    let mut left = width;
    let mut right = 0;
    for y in top..=bottom {
        let row = &data[y * stride..(y + 1) * stride];
        if let Some(x) = row.chunks_exact(bands).position(|px| px.iter().any(|&v| v != 0)) {
            left = left.min(x);
            right = right
                .max(width - 1 - row.chunks_exact(bands).rev().position(|px| px.iter().any(|&v| v != 0)).unwrap_or(0));
        }
    }
    let margin = passes.max(0) as usize * (radius as usize + 2) + 1;
    let (x0, x1) = (left.saturating_sub(margin), (right + margin + 1).min(width));
    let (y0, y1) = (top.saturating_sub(margin), (bottom + margin + 1).min(height));
    let (w, h) = (x1 - x0, y1 - y0);
    if w * h * 10 >= width * height * 7 {
        box_blur(data, width, height, bands, radius, passes);
        return;
    }
    let mut crop = Vec::with_capacity(w * h * bands);
    for y in y0..y1 {
        crop.extend_from_slice(&data[y * stride + x0 * bands..y * stride + x1 * bands]);
    }
    box_blur(&mut crop, w, h, bands, radius, passes);
    for (y, row) in (y0..y1).zip(crop.chunks_exact(w * bands)) {
        data[y * stride + x0 * bands..y * stride + x1 * bands].copy_from_slice(row);
    }
}

impl Image {
    /// `image.filter(ImageFilter.GaussianBlur(radius))` (straight alpha, like Pillow).
    pub fn gaussian_blur(&self, radius: f64) -> Image {
        let mut out = self.clone();
        if radius == 0.0 {
            return out;
        }
        let box_radius = gaussian_box_radius(radius as f32, 3);
        sparse_box_blur(&mut out.data, self.width as usize, self.height as usize, 4, box_radius, 3);
        out
    }
}

impl Gray {
    /// `image.filter(ImageFilter.GaussianBlur(radius))` on a greyscale image.
    pub fn gaussian_blur(&self, radius: f64) -> Gray {
        let mut out = self.clone();
        if radius == 0.0 {
            return out;
        }
        let box_radius = gaussian_box_radius(radius as f32, 3);
        sparse_box_blur(&mut out.data, self.width as usize, self.height as usize, 1, box_radius, 3);
        out
    }
}

// ---------------------------------------------------------------- colour ----

/// Convert.c L24: ITU-R 601-2 luma, rounded.
pub fn luma(red: u8, green: u8, blue: u8) -> u8 {
    ((u32::from(red) * 19595 + u32::from(green) * 38470 + u32::from(blue) * 7471 + 0x8000) >> 16) as u8
}

/// Blend.c ImagingBlend on every byte (C float `alpha`).
fn blend_bytes(first: &[u8], second: &[u8], alpha: f32) -> Vec<u8> {
    if alpha == 0.0 {
        return first.to_vec();
    }
    if alpha == 1.0 {
        return second.to_vec();
    }
    first
        .iter()
        .zip(second)
        .map(|(&a, &b)| {
            let value = f32::from(a) + alpha * (f32::from(b) - f32::from(a));
            if (0.0..=1.0).contains(&alpha) {
                value as u8
            } else if value <= 0.0 {
                0
            } else if value >= 255.0 {
                255
            } else {
                value as u8
            }
        })
        .collect()
}

impl Image {
    /// `Image.blend(self, other, alpha)`.
    pub fn blend(&self, other: &Image, alpha: f64) -> Image {
        Image { width: self.width, height: self.height, data: blend_bytes(&self.data, &other.data, alpha as f32) }
    }

    /// `ImageEnhance.Color(image).enhance(factor)` for an RGBA image (an RGB image is the same
    /// with alpha 255): blend from the greyscale version.
    pub fn enhance_color(&self, factor: f64) -> Image {
        let mut grey = self.clone();
        for pixel in grey.data.as_chunks_mut::<4>().0 {
            let value = luma(pixel[0], pixel[1], pixel[2]);
            pixel[..3].fill(value);
        }
        grey.blend(self, factor)
    }

    /// `image.convert("L")`.
    pub fn to_gray(&self) -> Gray {
        let data = self.data.as_chunks::<4>().0.iter().map(|p| luma(p[0], p[1], p[2])).collect();
        Gray { width: self.width, height: self.height, data }
    }

    /// `image.getchannel(index)`.
    pub fn channel(&self, index: usize) -> Gray {
        let data = self.data.as_chunks::<4>().0.iter().map(|pixel| pixel[index]).collect();
        Gray { width: self.width, height: self.height, data }
    }

    /// `image.putalpha(mask)`.
    pub fn put_alpha(&mut self, mask: &Gray) {
        for (pixel, alpha) in self.data.as_chunks_mut::<4>().0.iter_mut().zip(&mask.data) {
            pixel[3] = *alpha;
        }
    }

    /// `image.putalpha(value)`.
    pub fn fill_alpha(&mut self, alpha: u8) {
        for pixel in self.data.as_chunks_mut::<4>().0 {
            pixel[3] = alpha;
        }
    }

    /// `image.point(table)` on the colour channels only (alpha kept), like Pillow does for RGB
    /// images. `table` maps each 0-255 value.
    pub fn point_rgb(&self, table: &[u8; 256]) -> Image {
        let mut out = self.clone();
        for pixel in out.data.as_chunks_mut::<4>().0 {
            for channel in &mut pixel[..3] {
                *channel = table[*channel as usize];
            }
        }
        out
    }

    /// Bounding box of pixels with non-zero alpha (`getchannel("A").getbbox()`).
    pub fn alpha_bbox(&self) -> Option<(u32, u32, u32, u32)> {
        let width = self.width as usize;
        let row_alpha =
            |y: usize| self.data[y * width * 4..(y + 1) * width * 4].as_chunks::<4>().0.iter().map(|px| px[3]);
        let height = self.height as usize;
        let top = (0..height).find(|&y| row_alpha(y).any(|a| a != 0))?;
        let bottom = (top..height).rev().find(|&y| row_alpha(y).any(|a| a != 0)).unwrap_or(top);
        let (mut left, mut right) = (width, 0);
        for y in top..=bottom {
            if let Some(x) = row_alpha(y).position(|a| a != 0) {
                left = left.min(x);
                right = right.max(width - row_alpha(y).rev().position(|a| a != 0).unwrap_or(0));
            }
        }
        Some((left as u32, top as u32, right as u32, bottom as u32 + 1))
    }

    /// `image.paste(other, (x, y), mask)` with an "L" mask (Paste.c paste_mask_L), or plain
    /// `image.paste(other, (x, y))` when `mask` is `None`.
    pub fn paste(&mut self, other: &Image, x: i64, y: i64, mask: Option<&Gray>) {
        for row in 0..i64::from(other.height) {
            let target_y = row + y;
            if target_y < 0 || target_y >= i64::from(self.height) {
                continue;
            }
            for column in 0..i64::from(other.width) {
                let target_x = column + x;
                if target_x < 0 || target_x >= i64::from(self.width) {
                    continue;
                }
                let source = other.pixel(column as u32, row as u32);
                let index = (target_y as usize * self.width as usize + target_x as usize) * 4;
                match mask {
                    None => self.data[index..index + 4].copy_from_slice(&source),
                    Some(mask) => {
                        let alpha = u32::from(mask.pixel(column as u32, row as u32));
                        for (target, value) in self.data[index..index + 4].iter_mut().zip(source) {
                            let tmp = u32::from(*target) * (255 - alpha) + u32::from(value) * alpha + 128;
                            *target = (((tmp >> 8) + tmp) >> 8) as u8;
                        }
                    }
                }
            }
        }
    }

    /// `Image.merge("RGB" / "RGBA", bands)`: colour from three greyscale bands, alpha from the
    /// fourth (255 when there are three).
    pub fn merge(bands: &[&Gray]) -> Image {
        let (width, height) = (bands[0].width, bands[0].height);
        let mut out = Image::new(width, height);
        for (index, pixel) in out.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            for (band, gray) in bands.iter().enumerate().take(4) {
                pixel[band] = gray.data[index];
            }
            if bands.len() == 3 {
                pixel[3] = 255;
            }
        }
        out
    }
}

impl Gray {
    pub fn filled(width: u32, height: u32, value: u8) -> Gray {
        Gray { width, height, data: vec![value; width as usize * height as usize] }
    }

    /// `image.point(table)`.
    pub fn point(&self, table: &[u8; 256]) -> Gray {
        Gray { width: self.width, height: self.height, data: self.data.iter().map(|v| table[*v as usize]).collect() }
    }

    /// `image.getbbox()`: (left, top, right, bottom) of non-zero pixels.
    pub fn bbox(&self) -> Option<(u32, u32, u32, u32)> {
        let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..self.height {
            for x in 0..self.width {
                if self.pixel(x, y) != 0 {
                    left = left.min(x);
                    top = top.min(y);
                    right = right.max(x + 1);
                    bottom = bottom.max(y + 1);
                }
            }
        }
        (left != u32::MAX).then_some((left, top, right, bottom))
    }

    /// `ImageChops.add(self, other, scale, offset)`.
    pub fn add(&self, other: &Gray, scale: f64, offset: i32) -> Gray {
        let scale = scale as f32;
        let data = self
            .data
            .iter()
            .zip(&other.data)
            .map(|(&a, &b)| {
                let temp = ((i32::from(a) + i32::from(b)) as f32 / scale + offset as f32) as i32;
                temp.clamp(0, 255) as u8
            })
            .collect();
        Gray { width: self.width, height: self.height, data }
    }

    /// `Image.effect_noise(size, sigma)`: Gaussian noise around 128. Pillow draws it from the C
    /// library's rand(), which differs between systems; this uses the Windows (MSVC) rand()
    /// sequence from its default seed, i.e. what a fresh studio process on Windows produced.
    pub fn effect_noise(width: u32, height: u32, sigma: f64) -> Gray {
        let mut state: u32 = 1;
        let mut rand = || {
            state = state.wrapping_mul(214_013).wrapping_add(2_531_011);
            f64::from((state >> 16) & 0x7fff)
        };
        let rand_max = 32767.0;
        let mut out = Gray::new(width, height);
        let mut next = 0.0;
        let mut next_ok = false;
        for value in out.data.iter_mut() {
            let this = if next_ok {
                next_ok = false;
                next
            } else {
                let (v1, v2, radius) = loop {
                    let v1 = rand() * (2.0 / rand_max) - 1.0;
                    let v2 = rand() * (2.0 / rand_max) - 1.0;
                    let radius = v1 * v1 + v2 * v2;
                    if radius < 1.0 {
                        break (v1, v2, radius);
                    }
                };
                let factor = (-2.0 * radius.ln() / radius).sqrt();
                next = factor * v2;
                next_ok = true;
                factor * v1
            };
            *value = (128.0 + sigma * this).clamp(0.0, 255.0) as u8;
        }
        out
    }
}

// ---------------------------------------------------------------- rotate (Geometry.c) ----

/// Python `round(value, 15)` (correctly rounded through the decimal text).
fn round15(value: f64) -> f64 {
    format!("{value:.15}").parse().unwrap_or(value)
}

fn floor_int(value: f64) -> i64 {
    if value < 0.0 {
        value.floor() as i64
    } else {
        value as i64
    }
}

/// One BICUBIC sample of a band (BICUBIC_HEAD / BICUBIC_BODY); `None` outside the image.
fn bicubic(image: &Image, band: usize, xin: f64, yin: f64) -> Option<u8> {
    let (width, height) = (i64::from(image.width), i64::from(image.height));
    if xin < 0.0 || xin >= width as f64 || yin < 0.0 || yin >= height as f64 {
        return None;
    }
    let (xin, yin) = (xin - 0.5, yin - 0.5);
    let (x, y) = (floor_int(xin), floor_int(yin));
    let (dx, dy) = (xin - x as f64, yin - y as f64);
    let (x, y) = (x - 1, y - 1);
    let clip_x = |value: i64| value.clamp(0, width - 1);
    let sample = |row: i64, column: i64| f64::from(image.data[((row * width + column) * 4) as usize + band]);
    let cubic = |v1: f64, v2: f64, v3: f64, v4: f64, d: f64| {
        let p1 = v2;
        let p2 = -v1 + v3;
        let p3 = 2.0 * (v1 - v2) + v3 - v4;
        let p4 = -v1 + v2 - v3 + v4;
        p1 + d * (p2 + d * (p3 + d * p4))
    };
    let xs = [clip_x(x), clip_x(x + 1), clip_x(x + 2), clip_x(x + 3)];
    let row = |r: i64| cubic(sample(r, xs[0]), sample(r, xs[1]), sample(r, xs[2]), sample(r, xs[3]), dx);
    let v1 = row(y.clamp(0, height - 1));
    let v2 = if y + 1 >= 0 && y + 1 < height { row(y + 1) } else { v1 };
    let v3 = if y + 2 >= 0 && y + 2 < height { row(y + 2) } else { v2 };
    let v4 = if y + 3 >= 0 && y + 3 < height { row(y + 3) } else { v3 };
    let value = cubic(v1, v2, v3, v4, dy);
    Some(if value <= 0.0 {
        0
    } else if value >= 255.0 {
        255
    } else {
        value as u8
    })
}

impl Image {
    /// `image.rotate(angle, resample=BICUBIC, expand=expand)` for RGBA (premultiplied while
    /// transforming, like Pillow).
    pub fn rotate_bicubic(&self, angle: f64, expand: bool) -> Image {
        let angle = angle.rem_euclid(360.0);
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        if angle == 0.0 {
            return self.clone();
        }
        // Exact quarter turns are plain transposes in Pillow (no resampling).
        if angle == 180.0 {
            let mut out = self.clone();
            let pixels = out.data.as_chunks_mut::<4>().0;
            pixels.reverse();
            return out;
        }
        if (angle == 90.0 || angle == 270.0) && (expand || self.width == self.height) {
            let mut out = Image::new(self.height, self.width);
            for y in 0..self.height {
                for x in 0..self.width {
                    // ROTATE_90 is counter-clockwise: (x, y) -> (y, width - 1 - x).
                    let (nx, ny) = if angle == 90.0 { (y, self.width - 1 - x) } else { (self.height - 1 - y, x) };
                    out.put_pixel(nx, ny, self.pixel(x, y));
                }
            }
            return out;
        }
        let center = (w / 2.0, h / 2.0);
        let radians = -angle.to_radians();
        let mut matrix =
            [round15(radians.cos()), round15(radians.sin()), 0.0, round15(-radians.sin()), round15(radians.cos()), 0.0];
        let transform = |x: f64, y: f64, m: &[f64; 6]| (m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5]);
        let (tx, ty) = transform(-center.0, -center.1, &matrix);
        matrix[2] = tx + center.0;
        matrix[5] = ty + center.1;
        let (mut out_w, mut out_h) = (self.width, self.height);
        if expand {
            let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| transform(x, y, &matrix));
            let max_x = corners.iter().map(|c| c.0).fold(f64::MIN, f64::max);
            let min_x = corners.iter().map(|c| c.0).fold(f64::MAX, f64::min);
            let max_y = corners.iter().map(|c| c.1).fold(f64::MIN, f64::max);
            let min_y = corners.iter().map(|c| c.1).fold(f64::MAX, f64::min);
            let nw = max_x.ceil() as i64 - min_x.floor() as i64;
            let nh = max_y.ceil() as i64 - min_y.floor() as i64;
            let (tx, ty) = transform(-(nw as f64 - w) / 2.0, -(nh as f64 - h) / 2.0, &matrix);
            matrix[2] = tx;
            matrix[5] = ty;
            out_w = nw as u32;
            out_h = nh as u32;
        }
        let source = self.premultiplied_copy();
        let mut out = Image::new(out_w, out_h);
        for y in 0..out_h as usize {
            for x in 0..out_w as usize {
                let (xin, yin) = (x as f64 + 0.5, y as f64 + 0.5);
                let sx = matrix[0] * xin + matrix[1] * yin + matrix[2];
                let sy = matrix[3] * xin + matrix[4] * yin + matrix[5];
                let index = (y * out_w as usize + x) * 4;
                for band in 0..4 {
                    // Outside the source the C code fills zeros (fill = 1).
                    out.data[index + band] = bicubic(&source, band, sx, sy).unwrap_or(0);
                }
            }
        }
        out.unpremultiplied_copy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_blur_matches_the_whole_picture() {
        let mut seed = 12345u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            seed >> 8
        };
        for case in 0..24 {
            let (width, height, bands) = (120 + case * 7, 90 + case * 3, if case % 2 == 0 { 4 } else { 1 });
            let mut data = vec![0u8; width * height * bands];
            // A small blob, sometimes against an edge.
            let (bx, by) = (next() as usize % width, next() as usize % height);
            for y in by..(by + 12).min(height) {
                for x in bx..(bx + 9).min(width) {
                    for band in 0..bands {
                        data[(y * width + x) * bands + band] = (next() % 256) as u8;
                    }
                }
            }
            for radius in [0.7f32, 2.3, 4.0, 11.6] {
                let mut whole = data.clone();
                box_blur(&mut whole, width, height, bands, radius, 3);
                let mut sparse = data.clone();
                sparse_box_blur(&mut sparse, width, height, bands, radius, 3);
                assert!(whole == sparse, "case {case} radius {radius}");
            }
        }
    }
}

#[cfg(test)]
mod bbox_tests {
    use crate::image::Image;

    #[test]
    fn alpha_bbox_matches_the_alpha_channel() {
        let mut image = Image::new(40, 30);
        assert_eq!(image.alpha_bbox(), None);
        for (x, y) in [(5u32, 7u32), (33, 12), (20, 29), (0, 3)] {
            image.put_pixel(x, y, [0, 0, 0, 9]);
            assert_eq!(image.alpha_bbox(), image.channel(3).bbox());
        }
    }
}
