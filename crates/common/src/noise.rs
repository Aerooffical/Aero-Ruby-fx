//! Deterministic value noise built on the hash helpers; no state, no RNG.

use crate::{
    hash::{hash_combine, hash_f32},
    math::lerp,
};

fn lattice(seed: u32, x: i32, y: i32) -> f32 {
    hash_f32(hash_combine(hash_combine(seed, x as u32), y as u32)) * 2.0 - 1.0
}

fn fade(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Smooth 2D value noise in `[-1, 1]`.
pub fn value_noise2(x: f32, y: f32, seed: u32) -> f32 {
    let x = x.clamp(-1.0e6, 1.0e6);
    let y = y.clamp(-1.0e6, 1.0e6);
    let (floor_x, floor_y) = (x.floor(), y.floor());
    let (sx, sy) = (fade(x - floor_x), fade(y - floor_y));
    let (xi, yi) = (floor_x as i32, floor_y as i32);
    let top = lerp(lattice(seed, xi, yi), lattice(seed, xi + 1, yi), sx);
    let bottom = lerp(lattice(seed, xi, yi + 1), lattice(seed, xi + 1, yi + 1), sx);
    lerp(top, bottom, sy)
}

/// Fractal noise: `octaves` layers of [`value_noise2`], each at twice the frequency and half the
/// weight, normalised to `[-1, 1]`.
pub fn fbm2(x: f32, y: f32, seed: u32, octaves: u32) -> f32 {
    let (mut sum, mut amplitude, mut total, mut frequency) = (0.0, 0.5, 0.0, 1.0);
    for octave in 0..octaves {
        sum += amplitude * value_noise2(x * frequency, y * frequency, hash_combine(seed, octave));
        total += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    if total > 0.0 { sum / total } else { 0.0 }
}

/// [`fbm2`] that evolves with `t`: it cross-fades between the noise of consecutive whole values of `t`.
pub fn fbm2_animated(x: f32, y: f32, t: f32, seed: u32, octaves: u32) -> f32 {
    let t = t.clamp(-1.0e6, 1.0e6);
    let floor_t = t.floor();
    let step = floor_t as i32 as u32;
    let now = fbm2(x, y, hash_combine(seed, step), octaves);
    let next = fbm2(x, y, hash_combine(seed, step.wrapping_add(1)), octaves);
    lerp(now, next, fade(t - floor_t))
}
