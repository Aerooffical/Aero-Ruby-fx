//! Small scalar and pixel math helpers.

use crate::Pixel;

/// `a` at `t = 0`, `b` at `t = 1`.
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Component-wise [`lerp`] of two pixels.
pub fn lerp_pixel(a: Pixel, b: Pixel, t: f32) -> Pixel {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t), lerp(a[3], b[3], t)]
}

/// Hermite interpolation: 0 at or below `edge0`, 1 at or above `edge1`.
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 <= edge0 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The fractional part of `x`, in `[0, 1)` (also for negative `x`).
pub fn fract(x: f32) -> f32 {
    x - x.floor()
}
