//! Per-frame compositing for the export (phase 2), with FFmpeg's arithmetic where phase 1
//! used an FFmpeg filter, so frames match the phase 1 export:
//!
//! - [`overlay`]: `overlay=format=auto` of a straight-alpha RGBA layer on the opaque frame
//!   (vf_overlay.c `blend_slice_packed_rgb`, FAST_DIV255 rounding);
//! - [`rotate`]: the `rotate` filter on packed RGB (vf_rotate.c: fixed-point Taylor sine,
//!   bilinear sampling, black fill);
//! - [`adapt`]: `lutrgb=negval` + `maskedmerge` with a constant mask (the contrast-adaptive
//!   light / dark blend).

/// An opaque RGB frame, as the encoder receives it: rgb24, or rgb48le when `deep` (10-bit
/// exports keep 16 bits per channel so gradients don't band).
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
    pub deep: bool,
}

impl Frame {
    pub fn new(width: usize, height: usize) -> Frame {
        Frame { width, height, data: vec![0; width * height * 3], deep: false }
    }

    /// The same picture with 16 bits per channel (v * 257).
    pub fn to_deep(&self) -> Frame {
        if self.deep {
            return self.clone();
        }
        let mut data = Vec::with_capacity(self.data.len() * 2);
        for &value in &self.data {
            data.extend_from_slice(&(u16::from(value) * 257).to_le_bytes());
        }
        Frame { width: self.width, height: self.height, data, deep: true }
    }

    /// From straight-alpha RGBA, dropping alpha (an opaque background).
    pub fn from_rgba(width: usize, height: usize, rgba: &[u8]) -> Frame {
        let mut data = Vec::with_capacity(width * height * 3);
        for px in rgba.as_chunks::<4>().0.iter() {
            data.extend_from_slice(&px[..3]);
        }
        Frame { width, height, data, deep: false }
    }
}

#[inline]
fn fast_div255(x: u32) -> u8 {
    (((x + 128) * 257) >> 16) as u8
}

/// Blend a straight-alpha RGBA layer (`width` x `height`) onto the frame at (x, y).
pub fn overlay(frame: &mut Frame, layer: &[u8], width: usize, height: usize, x: i64, y: i64) {
    overlay_rows(frame, layer, width, height, x, y, 0, height);
}

/// [`overlay`] restricted to layer rows `first..last` (an overlay's drawn part).
#[allow(clippy::too_many_arguments)]
pub fn overlay_rows(
    frame: &mut Frame,
    layer: &[u8],
    width: usize,
    height: usize,
    x: i64,
    y: i64,
    first: usize,
    last: usize,
) {
    let (fw, fh) = (frame.width as i64, frame.height as i64);
    let row_start = (first as i64).max(-y).max(0);
    let row_end = (last.min(height) as i64).min(fh - y);
    let col_start = (-x).max(0);
    let col_end = (width as i64).min(fw - x);
    if row_start >= row_end || col_start >= col_end {
        return;
    }
    if frame.deep {
        for row in row_start..row_end {
            let src = &layer[(row as usize * width) * 4..];
            let dst = &mut frame.data[((row + y) as usize * frame.width) * 6..];
            for col in col_start..col_end {
                let s = &src[col as usize * 4..col as usize * 4 + 4];
                let alpha = u32::from(s[3]);
                if alpha == 0 {
                    continue;
                }
                let at = (col + x) as usize * 6;
                for c in 0..3 {
                    let d = u32::from(u16::from_le_bytes([dst[at + 2 * c], dst[at + 2 * c + 1]]));
                    let value = (d * (255 - alpha) + u32::from(s[c]) * 257 * alpha + 127) / 255;
                    dst[at + 2 * c..at + 2 * c + 2].copy_from_slice(&(value as u16).to_le_bytes());
                }
            }
        }
        return;
    }
    for row in row_start..row_end {
        let src = &layer[(row as usize * width) * 4..];
        let dst = &mut frame.data[((row + y) as usize * frame.width) * 3..];
        for col in col_start..col_end {
            let s = &src[col as usize * 4..col as usize * 4 + 4];
            let alpha = u32::from(s[3]);
            if alpha == 0 {
                continue;
            }
            let d = &mut dst[(col + x) as usize * 3..(col + x) as usize * 3 + 3];
            if alpha == 255 {
                d.copy_from_slice(&s[..3]);
                continue;
            }
            let inverse = 255 - alpha;
            for c in 0..3 {
                d[c] = fast_div255(u32::from(d[c]) * inverse + u32::from(s[c]) * alpha);
            }
        }
    }
}

/// Interpolation for [`resample`] (centre-aligned like swscale, edges clamped).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kernel {
    Bilinear,
    /// swscale's default bicubic (B = 0, C = 0.6: Keys with a = -0.6).
    Bicubic,
}

fn kernel_weight(kernel: Kernel, x: f64) -> f64 {
    let x = x.abs();
    match kernel {
        Kernel::Bilinear => (1.0 - x).max(0.0),
        Kernel::Bicubic => {
            let a = -0.6;
            if x < 1.0 {
                ((a + 2.0) * x - (a + 3.0)) * x * x + 1.0
            } else if x < 2.0 {
                (((x - 5.0) * x + 8.0) * x - 4.0) * a
            } else {
                0.0
            }
        }
    }
}

/// Source indices and weights of every output position along one axis.
fn taps(kernel: Kernel, from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
    let support: i64 = if kernel == Kernel::Bilinear { 1 } else { 2 };
    (0..to)
        .map(|i| {
            let centre = (i as f64 + 0.5) * from as f64 / to as f64 - 0.5;
            let base = centre.floor() as i64;
            let mut found: Vec<(usize, f32)> = Vec::new();
            let mut total = 0.0;
            for k in (base - support + 1)..=(base + support) {
                let weight = kernel_weight(kernel, centre - k as f64);
                if weight == 0.0 {
                    continue;
                }
                total += weight;
                let index = k.clamp(0, from as i64 - 1) as usize;
                match found.iter_mut().find(|(at, _)| *at == index) {
                    Some(entry) => entry.1 += weight as f32,
                    None => found.push((index, weight as f32)),
                }
            }
            for entry in &mut found {
                entry.1 /= total as f32;
            }
            found
        })
        .collect()
}

/// Separable resize of 3-channel pixels (any range) to `width` x `height`.
pub fn resample(src: &[f32], sw: usize, sh: usize, width: usize, height: usize, kernel: Kernel) -> Vec<f32> {
    let columns = taps(kernel, sw, width);
    let rows = taps(kernel, sh, height);
    let mut horizontal = vec![0f32; width * sh * 3];
    for y in 0..sh {
        let line = &src[y * sw * 3..(y + 1) * sw * 3];
        let out = &mut horizontal[y * width * 3..(y + 1) * width * 3];
        for (x, column) in columns.iter().enumerate() {
            let mut sum = [0f32; 3];
            for &(index, weight) in column {
                for c in 0..3 {
                    sum[c] += line[index * 3 + c] * weight;
                }
            }
            out[x * 3..x * 3 + 3].copy_from_slice(&sum);
        }
    }
    let mut out = vec![0f32; width * height * 3];
    let row_len = width * 3;
    for (y, row) in rows.iter().enumerate() {
        let target = &mut out[y * row_len..(y + 1) * row_len];
        for &(index, weight) in row {
            let line = &horizontal[index * row_len..(index + 1) * row_len];
            for (t, v) in target.iter_mut().zip(line.iter()) {
                *t += v * weight;
            }
        }
    }
    out
}

/// A frame's pixels as floats (0-255 for rgb24, 0-65535 for rgb48le).
pub fn to_floats(frame: &Frame) -> Vec<f32> {
    if frame.deep {
        frame.data.as_chunks::<2>().0.iter().map(|v| f32::from(u16::from_le_bytes(*v))).collect()
    } else {
        frame.data.iter().map(|&v| f32::from(v)).collect()
    }
}

/// Floats in 0-65535 → a frame, 16-bit when `deep`, else rounded to 8 bits.
pub fn from_floats16(width: usize, height: usize, values: &[f32], deep: bool) -> Frame {
    if deep {
        let mut data = Vec::with_capacity(values.len() * 2);
        for &v in values {
            data.extend_from_slice(&(v.round().clamp(0.0, 65535.0) as u16).to_le_bytes());
        }
        Frame { width, height, data, deep: true }
    } else {
        let data = values.iter().map(|&v| (v / 257.0).round().clamp(0.0, 255.0) as u8).collect();
        Frame { width, height, data, deep: false }
    }
}

/// 流光播放器's ambient light from the half-size blurred video frame: `eq=saturation` (in YUV a
/// linear blend towards BT.601 luma) and a bilinear scale to `width` x `height`.
pub fn ambient(small: &Frame, width: usize, height: usize, saturation: f64) -> Frame {
    let s = (saturation * 4096.0).round() as i32;
    let pixels: Vec<u8> = if small.deep {
        small.data.as_chunks::<2>().0.iter().map(|v| ((u32::from(u16::from_le_bytes(*v)) + 128) / 257) as u8).collect()
    } else {
        small.data.clone()
    };
    let mut desaturated = vec![0u8; pixels.len()];
    for (out, px) in desaturated.as_chunks_mut::<3>().0.iter_mut().zip(pixels.as_chunks::<3>().0) {
        let (r, g, b) = (i64::from(px[0]), i64::from(px[1]), i64::from(px[2]));
        let luma = r * 1225 + g * 2404 + b * 467; // 0.299, 0.587, 0.114 (x4096)
        for c in 0..3 {
            let value = (luma * 4096 + i64::from(s) * (i64::from(px[c]) * 4096 - luma) + (1 << 23)) >> 24;
            out[c] = value.clamp(0, 255) as u8;
        }
    }
    if small.width * 2 == width && small.height * 2 == height {
        let mut frame = Frame::new(width, height);
        upscale2x_into(&mut frame, &desaturated, small.width, small.height);
        return frame;
    }
    let values: Vec<f32> = desaturated.iter().map(|&v| f32::from(v)).collect();
    let scaled = resample(&values, small.width, small.height, width, height, Kernel::Bilinear);
    let data = scaled.iter().map(|&v| (v + 0.5) as u8).collect(); // saturating; see upscale_field
    Frame { width, height, data, deep: false }
}

/// Rows of 8-bit RGB upscaled 2x horizontally (values x4, weights 3/4, 1/4, edges clamped).
fn widen2x(small: &[u8], sw: usize, sh: usize) -> Vec<Vec<u16>> {
    (0..sh)
        .map(|row| {
            let line = &small[row * sw * 3..(row + 1) * sw * 3];
            let mut out = vec![0u16; sw * 2 * 3];
            for x in 0..sw {
                let left = x.saturating_sub(1);
                let right = (x + 1).min(sw - 1);
                for c in 0..3 {
                    let centre = u16::from(line[x * 3 + c]) * 3;
                    out[(2 * x) * 3 + c] = centre + u16::from(line[left * 3 + c]);
                    out[(2 * x + 1) * 3 + c] = centre + u16::from(line[right * 3 + c]);
                }
            }
            out
        })
        .collect()
}

/// Exact 2x bilinear upscale of 8-bit RGB into an 8-bit frame of twice the size.
fn upscale2x_into(frame: &mut Frame, small: &[u8], sw: usize, sh: usize) {
    let rows = widen2x(small, sw, sh);
    let stride = frame.width * 3;
    for y in 0..frame.height.min(sh * 2) {
        let near = &rows[y / 2];
        let far = &rows[if y % 2 == 0 { (y / 2).saturating_sub(1) } else { (y / 2 + 1).min(sh - 1) }];
        let out = &mut frame.data[y * stride..(y + 1) * stride];
        for ((d, &n), &f) in out.iter_mut().zip(near.iter()).zip(far.iter()) {
            *d = ((u32::from(n) * 3 + u32::from(f) + 8) >> 4) as u8;
        }
    }
}

/// Exact 2x bilinear upscale of 8-bit RGB (weights 3/4, 1/4 per axis, edges clamped), each
/// result rounded then multiplied by `shade` and rounded again (colorchannelmixer), and blended
/// over the frame at `alpha`: 沉浸歌词's video backdrop in one pass.
pub fn upscale2x_shade_blend(frame: &mut Frame, small: &[u8], sw: usize, sh: usize, shade: f64, alpha: u8) {
    let shade_lut: Vec<u32> = (0..256).map(|v| (f64::from(v) * shade).round().clamp(0.0, 255.0) as u32).collect();
    let a = u32::from(alpha);
    let inverse = 255 - a;
    let width = frame.width.min(sw * 2);
    let height = frame.height.min(sh * 2);
    let rows = widen2x(small, sw, sh);
    let deep = frame.deep;
    let stride = frame.width * if deep { 6 } else { 3 };
    let mut sources = vec![0u32; width * 3];
    for y in 0..height {
        let near = &rows[y / 2];
        let far = &rows[if y % 2 == 0 { (y / 2).saturating_sub(1) } else { (y / 2 + 1).min(sh - 1) }];
        for ((source, &n), &f) in sources.iter_mut().zip(near.iter()).zip(far.iter()) {
            *source = shade_lut[((u32::from(n) * 3 + u32::from(f) + 8) >> 4) as usize] * a;
        }
        let out = &mut frame.data[y * stride..(y + 1) * stride];
        if deep {
            for (d, &source) in out.as_chunks_mut::<2>().0.iter_mut().zip(sources.iter()) {
                let mixed = (u32::from(u16::from_le_bytes(*d)) * inverse + source * 257 + 127) / 255;
                *d = (mixed as u16).to_le_bytes();
            }
        } else {
            for (d, &source) in out.iter_mut().zip(sources.iter()) {
                *d = fast_div255(u32::from(*d) * inverse + source);
            }
        }
    }
}

/// Bicubic upscale of a small 16-bit RGB field (0-65535 floats) straight into a frame
/// (16-bit when `deep`, else rounded to 8 bits), without a full-size float buffer.
pub fn upscale_field(small: &[f32], sw: usize, sh: usize, width: usize, height: usize, deep: bool) -> Frame {
    let columns = taps(Kernel::Bicubic, sw, width);
    let rows = taps(Kernel::Bicubic, sh, height);
    let row_len = width * 3;
    let mut horizontal = vec![0f32; row_len * sh];
    for y in 0..sh {
        let line = &small[y * sw * 3..(y + 1) * sw * 3];
        let out = &mut horizontal[y * row_len..(y + 1) * row_len];
        for (x, column) in columns.iter().enumerate() {
            for &(index, weight) in column {
                for c in 0..3 {
                    out[x * 3 + c] += line[index * 3 + c] * weight;
                }
            }
        }
    }
    let bytes = if deep { 6 } else { 3 };
    let mut frame = Frame { width, height, data: vec![0; width * height * bytes], deep };
    let mut sum = vec![0f32; row_len];
    for (y, row) in rows.iter().enumerate() {
        sum.fill(0.0);
        for &(index, weight) in row {
            let line = &horizontal[index * row_len..(index + 1) * row_len];
            for (t, v) in sum.iter_mut().zip(line.iter()) {
                *t += v * weight;
            }
        }
        let out = &mut frame.data[y * row_len * bytes / 3..(y + 1) * row_len * bytes / 3];
        // `as` saturates, and + 0.5 rounds the non-negative values (f32::round is a libm call
        // without SSE4.1).
        if deep {
            for (d, v) in out.as_chunks_mut::<2>().0.iter_mut().zip(sum.iter()) {
                *d = ((v + 0.5) as u16).to_le_bytes();
            }
        } else {
            for (d, v) in out.iter_mut().zip(sum.iter()) {
                *d = (v * (1.0 / 257.0) + 0.5) as u8;
            }
        }
    }
    frame
}

/// Blend opaque 8-bit RGB (`frame`-sized) over the frame with one alpha for every pixel.
pub fn blend_uniform(frame: &mut Frame, rgb: &[u8], alpha: u8) {
    let a = u32::from(alpha);
    let inverse = 255 - a;
    if frame.deep {
        for (d, &s) in frame.data.as_chunks_mut::<2>().0.iter_mut().zip(rgb) {
            let value = (u32::from(u16::from_le_bytes(*d)) * inverse + u32::from(s) * 257 * a + 127) / 255;
            *d = (value as u16).to_le_bytes();
        }
    } else {
        for (d, &s) in frame.data.iter_mut().zip(rgb) {
            *d = fast_div255(u32::from(*d) * inverse + u32::from(s) * a);
        }
    }
}

/// The light layer blended towards its negative by `mask` (0 = light, 255 = dark), in place.
pub fn adapt(layer: &mut [u8], mask: u8) {
    if mask == 0 {
        return;
    }
    let m = u32::from(mask);
    let inverse = 255 - m;
    for px in layer.as_chunks_mut::<4>().0.iter_mut() {
        if px[3] == 0 {
            continue;
        }
        for c in px.iter_mut().take(3) {
            let light = u32::from(*c);
            let dark = 255 - light;
            *c = ((light * inverse + m * dark + 127) / 255) as u8;
        }
    }
}

const FIXP: i64 = 1 << 16;
const FIXP2: i64 = 1 << 20;
const INT_PI: i64 = 3_294_199;

/// vf_rotate.c int_sin: input scaled by 2^20, output by 2^16.
fn int_sin(mut a: i64) -> i64 {
    if a < 0 {
        a = INT_PI - a;
    }
    a %= 2 * INT_PI;
    if a >= INT_PI * 3 / 2 {
        a -= 2 * INT_PI;
    }
    if a >= INT_PI / 2 {
        a = INT_PI - a;
    }
    let a2 = (a * a) / FIXP2;
    let mut res = 0;
    let mut i = 2;
    while i < 11 {
        res += a;
        a = -a * a2 / (FIXP2 * i * (i + 1));
        i += 2;
    }
    (res + 8) >> 4
}

/// Rotate packed RGB pixels by `angle` radians (clockwise on screen) about the centre, into a
/// frame of the same size filled with black: FFmpeg's `rotate=angle:ow=iw:oh=ih:fillcolor=black`.
///
/// The angle is reduced to one turn first; FFmpeg converts `angle * 2^20` to a 32-bit int, which
/// overflows after about 2048 radians (326 turns: hours of video at the default 40 s a turn).
pub fn rotate(src: &[u8], width: usize, height: usize, angle: f64) -> Vec<u8> {
    let turn = std::f64::consts::TAU;
    let angle = angle.rem_euclid(turn);
    let angle_int = (angle * FIXP as f64 * 16.0) as i32 as i64;
    let s = int_sin(angle_int);
    let c = int_sin(angle_int + INT_PI / 2);
    let (inw, inh) = (width as i64, height as i64);
    let (outw, outh) = (inw, inh);
    let mut out = vec![0u8; width * height * 3];
    // The exact quarter turns copy pixels (simple_rotate); 0 is the only one that matters here.
    if angle.abs() < f64::from(f32::EPSILON) {
        out.copy_from_slice(src);
        return out;
    }
    // C int arithmetic (truncating division, 32-bit wrap) as in vf_rotate.c.
    let xi = (-(outw - 1) * c / 2) as i32;
    let yi = ((outw - 1) * s / 2) as i32;
    let mut xprime = (-(outh - 1) * s / 2) as i32;
    let mut yprime = (-(outh - 1) * c / 2) as i32;
    let (s, c) = (s as i32, c as i32);
    let half_w = (FIXP * (inw - 1) / 2) as i32;
    let half_h = (FIXP * (inh - 1) / 2) as i32;
    let (max_x, max_y) = (inw - 1, inh - 1);
    for j in 0..outh {
        let mut x = xprime.wrapping_add(xi).wrapping_add(half_w);
        let mut y = yprime.wrapping_add(yi).wrapping_add(half_h);
        let row = &mut out[(j as usize * width) * 3..];
        for i in 0..outw as usize {
            let x1 = i64::from(x >> 16);
            let y1 = i64::from(y >> 16);
            if x1 >= -1 && x1 <= inw && y1 >= -1 && y1 <= inh {
                let int_x = x1.clamp(0, max_x);
                let int_y = y1.clamp(0, max_y);
                let frac_x = i64::from(x & 0xFFFF);
                let frac_y = i64::from(y & 0xFFFF);
                let int_x1 = (int_x + 1).min(max_x);
                let int_y1 = (int_y + 1).min(max_y);
                for k in 0..3 {
                    let at = |px: i64, py: i64| i64::from(src[((py * inw + px) * 3) as usize + k]);
                    let s0 = (FIXP - frac_x) * at(int_x, int_y) + frac_x * at(int_x1, int_y);
                    let s1 = (FIXP - frac_x) * at(int_x, int_y1) + frac_x * at(int_x1, int_y1);
                    // The C code keeps s0 / s1 in int (they fit: at most 2^16 * 255).
                    row[i * 3 + k] = (((FIXP - frac_y) * s0 + frac_y * s1) >> 32) as u8;
                }
            }
            x = x.wrapping_add(c);
            y = y.wrapping_sub(s);
        }
        xprime = xprime.wrapping_add(s);
        yprime = yprime.wrapping_add(c);
    }
    out
}

/// Packed RGB + a gray mask → straight RGBA (`alphamerge`).
pub fn alphamerge(rgb: &[u8], mask: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(mask.len() * 4);
    for (px, &a) in rgb.as_chunks::<3>().0.iter().zip(mask) {
        out.extend_from_slice(&[px[0], px[1], px[2], a]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_rounds_like_ffmpeg() {
        let mut frame = Frame { width: 2, height: 1, data: vec![10, 20, 30, 200, 100, 0], deep: false };
        overlay(&mut frame, &[255, 255, 255, 128, 0, 0, 0, 255], 2, 1, 0, 0);
        // FAST_DIV255(10*127 + 255*128) = 133
        assert_eq!(frame.data, vec![133, 138, 143, 0, 0, 0]);
        // Off-canvas parts are skipped.
        overlay(&mut frame, &[1, 2, 3, 255, 4, 5, 6, 255], 2, 1, 1, 0);
        assert_eq!(&frame.data[3..], &[1, 2, 3]);
    }

    #[test]
    fn deep_frames_blend_in_16_bits() {
        let mut frame = Frame { width: 1, height: 1, data: vec![10, 20, 30], deep: false }.to_deep();
        assert_eq!(frame.data[..2], (10u16 * 257).to_le_bytes());
        overlay(&mut frame, &[255, 255, 255, 128], 1, 1, 0, 0);
        let red = u16::from_le_bytes([frame.data[0], frame.data[1]]);
        assert_eq!(u32::from(red), (2570 * 127 + 65535 * 128 + 127) / 255);
    }

    #[test]
    fn resampling_keeps_flat_colours_and_centres() {
        let flat = vec![100f32; 4 * 3 * 3];
        for kernel in [Kernel::Bilinear, Kernel::Bicubic] {
            let out = resample(&flat, 4, 3, 9, 7, kernel);
            assert!(out.iter().all(|v| (v - 100.0).abs() < 1e-3), "{kernel:?}");
        }
        // 2x bilinear upscale of [0, 255]: 0, 63.75, 191.25, 255
        let out = resample(&[0.0, 0.0, 0.0, 255.0, 255.0, 255.0], 2, 1, 4, 1, Kernel::Bilinear);
        let reds: Vec<f32> = out.iter().step_by(3).copied().collect();
        assert_eq!(reds, vec![0.0, 63.75, 191.25, 255.0]);
    }

    #[test]
    fn ambient_desaturates_and_doubles() {
        let small = Frame { width: 1, height: 1, data: vec![255, 0, 0], deep: false };
        let big = ambient(&small, 2, 2, 0.75);
        // luma 76.245; 76.245 + 0.75 * (255 - 76.245) = 210.3, 76.245 * 0.25 = 19.06
        assert_eq!(&big.data[..3], &[210, 19, 19]);
        assert!(big.data.as_chunks::<3>().0.iter().all(|px| *px == [210, 19, 19]));
    }

    #[test]
    fn adapt_blends_towards_the_negative() {
        let mut layer = vec![200, 100, 0, 255, 9, 9, 9, 0];
        adapt(&mut layer, 255);
        assert_eq!(layer, vec![55, 155, 255, 255, 9, 9, 9, 0]);
        let mut half = vec![200, 100, 0, 255];
        adapt(&mut half, 128);
        // (200*127 + 128*55 + 127) / 255 = 127, (100*127 + 128*155 + 127) / 255 = 128
        assert_eq!(half, vec![127, 128, 128, 255]);
    }

    #[test]
    fn integer_sine_matches_the_float_one() {
        for step in 0..64 {
            let angle = f64::from(step) * 0.1 - 3.2;
            let fixed = int_sin((angle * FIXP as f64 * 16.0) as i64) as f64 / FIXP as f64;
            assert!((fixed - angle.sin()).abs() < 2e-3, "{angle}");
        }
    }

    #[test]
    fn rotation_by_a_quarter_turn_moves_the_corner() {
        // 3x3, red top-left pixel; a quarter turn clockwise puts it top-right.
        let mut src = vec![0u8; 27];
        src[0] = 255;
        let out = rotate(&src, 3, 3, std::f64::consts::FRAC_PI_2);
        assert!(out[2 * 3] > 200, "{out:?}");
        assert_eq!(out[0], 0);
    }
}
