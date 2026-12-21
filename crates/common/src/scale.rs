//! Half-resolution scratch buffers. Wide effects (rays, glints, bokeh) run on a buffer with a
//! quarter of the pixels and are upsampled afterwards, which keeps them inside the host's
//! per-frame instruction budget.

use crate::{
    Pixel,
    sample::{EdgeMode, sample_bilinear_rgba},
};

/// The size of a half-resolution buffer for `n` pixels; odd sizes round up so the last line is kept.
pub fn half(n: usize) -> usize {
    n.div_ceil(2)
}

/// Box-downsamples premultiplied pixels to half resolution, passing every source pixel through
/// `map` first. A 2x2 block at the edge of an odd-sized buffer averages the pixels that exist.
pub fn downsample_half(pixels: &[Pixel], width: usize, height: usize, map: impl Fn(Pixel) -> Pixel) -> Vec<Pixel> {
    let (half_width, half_height) = (half(width), half(height));
    let mut out = Vec::with_capacity(half_width * half_height);
    for hy in 0..half_height {
        let (y0, y1) = (hy * 2, (hy * 2 + 2).min(height));
        for hx in 0..half_width {
            let (x0, x1) = (hx * 2, (hx * 2 + 2).min(width));
            let mut sum = [0.0f32; 4];
            for y in y0..y1 {
                for x in x0..x1 {
                    for (total, value) in sum.iter_mut().zip(map(pixels[y * width + x])) {
                        *total += value;
                    }
                }
            }
            let inverse = 1.0 / ((x1 - x0) * (y1 - y0)) as f32;
            out.push(sum.map(|total| total * inverse));
        }
    }
    out
}

/// Bilinearly samples a half-resolution buffer (`small_width` x `small_height`) at the centre of
/// pixel (`x`, `y`) of the full-resolution buffer it came from.
pub fn sample_half(small: &[Pixel], small_width: usize, small_height: usize, x: usize, y: usize) -> Pixel {
    sample_bilinear_rgba(small, small_width, small_height, (x as f32 + 0.5) * 0.5 - 0.5, (y as f32 + 0.5) * 0.5 - 0.5, EdgeMode::Clamp)
}
