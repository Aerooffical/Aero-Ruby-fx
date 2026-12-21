//! Bilinear sampling of premultiplied RGBA pixels with selectable edge handling.

use crate::{Pixel, math::lerp_pixel};

/// What a sample outside the buffer sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeMode {
    /// The nearest edge pixel.
    Clamp,
    /// The image mirrored at its edges (the edge pixel repeats once).
    Reflect,
    /// The image tiled.
    Wrap,
}

impl EdgeMode {
    /// The mode for a manifest popup index: 0 Clamp, 1 Reflect, 2 Wrap (anything else is Clamp).
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Reflect,
            2 => Self::Wrap,
            _ => Self::Clamp,
        }
    }

    /// Maps a pixel index, which may lie outside `0..len`, to one inside it. `len` must be above 0.
    pub fn resolve(self, index: i32, len: i32) -> usize {
        let resolved = match self {
            Self::Clamp => index.clamp(0, len - 1),
            Self::Wrap => index.rem_euclid(len),
            Self::Reflect => {
                let folded = index.rem_euclid(2 * len);
                if folded < len { folded } else { 2 * len - 1 - folded }
            }
        };
        resolved as usize
    }
}

/// Like [`sample_bilinear_rgba`], but everything outside the buffer is transparent black: for
/// light that must not be smeared in from beyond the frame.
pub fn sample_bilinear_zero(pixels: &[Pixel], width: usize, height: usize, x: f32, y: f32) -> Pixel {
    if width == 0 || height == 0 || pixels.len() < width * height {
        return [0.0; 4];
    }
    let x = x.clamp(-1.0e6, 1.0e6);
    let y = y.clamp(-1.0e6, 1.0e6);
    let (floor_x, floor_y) = (x.floor(), y.floor());
    let (tx, ty) = (x - floor_x, y - floor_y);
    let (x0, y0) = (floor_x as i32, floor_y as i32);
    let tap = |ix: i32, iy: i32| -> Pixel {
        if ix < 0 || iy < 0 || ix >= width as i32 || iy >= height as i32 { [0.0; 4] } else { pixels[iy as usize * width + ix as usize] }
    };
    let top = lerp_pixel(tap(x0, y0), tap(x0 + 1, y0), tx);
    let bottom = lerp_pixel(tap(x0, y0 + 1), tap(x0 + 1, y0 + 1), tx);
    lerp_pixel(top, bottom, ty)
}

/// Bilinearly samples `pixels` (`width * height`, row-major) at (`x`, `y`), where whole numbers
/// are pixel centres. Premultiplied values interpolate correctly as they are.
pub fn sample_bilinear_rgba(pixels: &[Pixel], width: usize, height: usize, x: f32, y: f32, mode: EdgeMode) -> Pixel {
    if width == 0 || height == 0 || pixels.len() < width * height {
        return [0.0; 4];
    }
    let x = x.clamp(-1.0e6, 1.0e6);
    let y = y.clamp(-1.0e6, 1.0e6);
    let (floor_x, floor_y) = (x.floor(), y.floor());
    let (tx, ty) = (x - floor_x, y - floor_y);
    let (x0, y0) = (floor_x as i32, floor_y as i32);
    let (w, h) = (width as i32, height as i32);

    let (cols, rows) = if x0 >= 0 && y0 >= 0 && x0 + 1 < w && y0 + 1 < h {
        ([x0 as usize, x0 as usize + 1], [y0 as usize, y0 as usize + 1])
    } else {
        ([mode.resolve(x0, w), mode.resolve(x0 + 1, w)], [mode.resolve(y0, h), mode.resolve(y0 + 1, h)])
    };
    let top = lerp_pixel(pixels[rows[0] * width + cols[0]], pixels[rows[0] * width + cols[1]], tx);
    let bottom = lerp_pixel(pixels[rows[1] * width + cols[0]], pixels[rows[1] * width + cols[1]], tx);
    lerp_pixel(top, bottom, ty)
}
