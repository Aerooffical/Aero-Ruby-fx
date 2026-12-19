//! Separable box blur: a running sum per line, so the cost does not grow with the radius.

use crate::{Pixel, sample::EdgeMode};

fn blur_line(line: &mut [f32], radius: usize, mode: EdgeMode, padded: &mut Vec<f32>) {
    let len = line.len();
    if radius == 0 || len == 0 {
        return;
    }
    let (r, n) = (radius as i32, len as i32);
    padded.clear();
    padded.extend((-r..n + r).map(|i| line[mode.resolve(i, n)]));
    let window = 2 * radius + 1;
    let inverse = 1.0 / window as f64;
    // An f64 running sum keeps the drift of the add/subtract updates far below f32 precision.
    let mut sum: f64 = padded[..window].iter().map(|&v| f64::from(v)).sum();
    for (i, out) in line.iter_mut().enumerate() {
        *out = (sum * inverse) as f32;
        if i + 1 < len {
            sum += f64::from(padded[i + window]) - f64::from(padded[i]);
        }
    }
}

/// Blurs one `width * height` plane in place: `passes` box passes of half-width `rx` across and
/// `ry` down (0 skips an axis). Two or three passes approximate a Gaussian.
pub fn box_blur_plane(plane: &mut [f32], width: usize, height: usize, rx: usize, ry: usize, passes: usize, mode: EdgeMode) {
    if width == 0 || height == 0 || plane.len() != width * height {
        return;
    }
    let mut scratch = Vec::new();
    if rx > 0 {
        for row in plane.chunks_exact_mut(width) {
            for _ in 0..passes {
                blur_line(row, rx, mode, &mut scratch);
            }
        }
    }
    if ry > 0 {
        let mut column = vec![0.0; height];
        for x in 0..width {
            for (y, value) in column.iter_mut().enumerate() {
                *value = plane[y * width + x];
            }
            for _ in 0..passes {
                blur_line(&mut column, ry, mode, &mut scratch);
            }
            for (y, value) in column.iter().enumerate() {
                plane[y * width + x] = *value;
            }
        }
    }
}

/// Blurs premultiplied RGBA pixels in place, every channel with the same radii.
pub fn box_blur_pixels(pixels: &mut [Pixel], width: usize, height: usize, rx: usize, ry: usize, passes: usize, mode: EdgeMode) {
    if rx == 0 && ry == 0 {
        return;
    }
    let mut planes: [Vec<f32>; 4] = std::array::from_fn(|channel| pixels.iter().map(|p| p[channel]).collect());
    for plane in &mut planes {
        box_blur_plane(plane, width, height, rx, ry, passes, mode);
    }
    for (i, pixel) in pixels.iter_mut().enumerate() {
        *pixel = [planes[0][i], planes[1][i], planes[2][i], planes[3][i]];
    }
}
