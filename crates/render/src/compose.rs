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

/// 流光播放器's ambient light from the half-size blurred video frame: `eq=saturation` (in YUV a
/// linear blend towards BT.601 luma) and a bilinear scale to `width` x `height` (pixel centres
/// aligned, like swscale), done in fixed point.
pub fn ambient(small: &Frame, width: usize, height: usize, saturation: f64) -> Frame {
    let (sw, sh) = (small.width, small.height);
    // Desaturate the small frame first (linear, so the order doesn't matter).
    let s = (saturation * 4096.0).round() as i32;
    let mut desaturated = vec![0i32; sw * sh * 3];
    for (out, px) in desaturated.as_chunks_mut::<3>().0.iter_mut().zip(small.data.as_chunks::<3>().0) {
        let (r, g, b) = (i32::from(px[0]), i32::from(px[1]), i32::from(px[2]));
        let luma = (r * 1225 + g * 2404 + b * 467 + 2048) >> 12; // 0.299, 0.587, 0.114
        for c in 0..3 {
            out[c] = (luma << 12) + s * (i32::from(px[c]) - luma); // scaled by 4096
        }
    }
    // Source positions and weights (scaled by 256) for one axis.
    let taps = |from: usize, to: usize| -> Vec<(usize, usize, i32)> {
        (0..to)
            .map(|i| {
                let position = ((i as f64 + 0.5) * from as f64 / to as f64 - 0.5).clamp(0.0, (from - 1) as f64);
                let left = position.floor() as usize;
                let right = (left + 1).min(from - 1);
                let weight = ((position - left as f64) * 256.0).round() as i32;
                (left, right, weight)
            })
            .collect()
    };
    let columns = taps(sw, width);
    let rows = taps(sh, height);
    let mut frame = Frame::new(width, height);
    // Horizontal pass per source row is reused by the two output rows that need it.
    let horizontal = |row: usize| -> Vec<i32> {
        let line = &desaturated[row * sw * 3..(row + 1) * sw * 3];
        let mut out = vec![0i32; width * 3];
        for (x, &(left, right, weight)) in columns.iter().enumerate() {
            for c in 0..3 {
                let a = i64::from(line[left * 3 + c]);
                let b = i64::from(line[right * 3 + c]);
                out[x * 3 + c] = ((a * i64::from(256 - weight) + b * i64::from(weight)) >> 8) as i32;
            }
        }
        out
    };
    let mut cache: Option<(usize, Vec<i32>, usize, Vec<i32>)> = None;
    for (y, &(top, bottom, weight)) in rows.iter().enumerate() {
        let (upper, lower) = match &cache {
            Some((t, upper, b, lower)) if *t == top && *b == bottom => (upper.clone(), lower.clone()),
            _ => (horizontal(top), horizontal(bottom)),
        };
        let out = &mut frame.data[y * width * 3..(y + 1) * width * 3];
        for i in 0..width * 3 {
            let value = (i64::from(upper[i]) * i64::from(256 - weight) + i64::from(lower[i]) * i64::from(weight)) >> 8;
            out[i] = ((value + 2048) >> 12).clamp(0, 255) as u8;
        }
        cache = Some((top, upper, bottom, lower));
    }
    frame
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
