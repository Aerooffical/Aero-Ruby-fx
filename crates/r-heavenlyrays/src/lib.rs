//! `r_heavenlyrays`: cinematic god rays.
//!
//! 1. Highlights above `Threshold` are boxed down to a half-resolution buffer.
//! 2. Every half-resolution pixel gathers 32 taps with weight `Decay^tap`: toward
//!    `Source Center` (`Radial`, over the fraction `Ray Length` of the distance), or back against
//!    `Direction` (`Directional`, over `Ray Length` of the longest frame side). `Direction` is the
//!    way the shafts travel, clockwise from up, so 180 is light falling from above.
//! 3. `Shimmer` modulates the shafts with noise that is constant along each one and drifts with
//!    time. Red, green and blue read it slightly apart, which fringes the shafts with colour.
//! 4. `Warm / Cool` tints the light gold (positive) or blue (negative).
//! 5. A blurred copy of the highlights is screened with the rays as bloom, and the result is
//!    upsampled and screened over the input.
//!
//! Each half-resolution pixel does a fixed number of taps and the blurs use running sums, so the
//! cost does not grow with ray length or bloom size.

use aero_ruby_common::{
    EdgeMode, Frame, Params, Pixel, blend_screen, box_blur_pixels, declare_effect, downsample_half, half, highlight_light, lerp,
    sample_bilinear_zero, sample_half, screen_light, value_noise2,
};

const FLAT_PARAMS: i32 = 13;

/// Taps along each shaft.
const TAPS: usize = 32;

/// Lifts the weighted average of the taps, which is faint when the light source is small.
const RAY_GAIN: f32 = 3.0;

const WARM: [f32; 3] = [1.0, 0.78, 0.48];
const COOL: [f32; 3] = [0.55, 0.74, 1.0];

/// Noise cells the shimmer drifts per second.
const SHIMMER_SPEED: f64 = 2.0;
/// How far apart, in noise cells, the colour channels read the shimmer.
const CHROMA_OFFSET: f32 = 0.35;
/// Noise radius for radial shafts and cells across the frame for parallel ones.
const RADIAL_STREAKS: f32 = 14.0;
const PARALLEL_STREAKS: f32 = 40.0;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_heavenlyrays",
  "name": "r_heavenlyrays",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Radial or parallel god rays from the highlights, with a warm or cool tint, chromatic shimmer and a soft bloom.",
  "params": [
    {"id": "threshold", "name": "Threshold", "type": "slider", "default": 0.7, "min": 0, "max": 1, "decimals": 3},
    {"id": "ray_length", "name": "Ray Length", "type": "slider", "default": 0.6, "min": 0, "max": 1, "decimals": 3},
    {"id": "brightness", "name": "Brightness", "type": "slider", "default": 1.2, "min": 0, "max": 5, "decimals": 2},
    {"id": "mode", "name": "Mode", "type": "popup", "options": ["Radial", "Directional"], "default": 0},
    {"id": "source_center", "name": "Source Center", "type": "point", "default": [0.5, 0.25]},
    {"id": "direction", "name": "Direction", "type": "angle", "default": 180},
    {"id": "decay", "name": "Decay", "type": "slider", "default": 0.95, "min": 0.85, "max": 0.999, "decimals": 3},
    {"id": "warmth", "name": "Warm / Cool", "type": "slider", "default": 0.5, "min": -1, "max": 1, "decimals": 2},
    {"id": "shimmer", "name": "Shimmer", "type": "slider", "default": 0.35, "min": 0, "max": 1, "decimals": 2},
    {"id": "bloom", "name": "Bloom", "type": "slider", "default": 0.5, "min": 0, "max": 2, "decimals": 2},
    {"id": "bloom_size", "name": "Bloom Size", "type": "slider", "default": 24, "min": 0, "max": 100, "decimals": 1},
    {"id": "seed", "name": "Seed", "type": "slider", "default": 0, "min": 0, "max": 100000, "decimals": 0}
  ]
}"#;

/// The geometry of the shafts, in half-resolution sample coordinates.
#[derive(Clone, Copy)]
enum Shafts {
    Radial { source: [f32; 2], reach: f32 },
    Directional { travel: [f32; 2], stride: f32, across: f32 },
}

impl Shafts {
    /// The offset from one tap to the next for the pixel at (`x`, `y`).
    fn step(self, x: f32, y: f32) -> [f32; 2] {
        match self {
            Self::Radial { source, reach } => {
                let fraction = reach / TAPS as f32;
                [(source[0] - x) * fraction, (source[1] - y) * fraction]
            }
            Self::Directional { travel, stride, .. } => [-travel[0] * stride, -travel[1] * stride],
        }
    }

    /// A noise coordinate that is the same all along one shaft.
    fn streak(self, x: f32, y: f32) -> [f32; 2] {
        match self {
            Self::Radial { source, .. } => {
                let (dx, dy) = (x - source[0], y - source[1]);
                let scale = RADIAL_STREAKS / (dx * dx + dy * dy).sqrt().max(1e-3);
                [dx * scale, dy * scale]
            }
            Self::Directional { travel, across, .. } => [(y * travel[0] - x * travel[1]) * across, 0.5],
        }
    }
}

/// `decay^tap`, scaled to add up to 1.
fn tap_weights(decay: f32) -> [f32; TAPS] {
    let mut weights = [0.0; TAPS];
    let mut weight = 1.0;
    for slot in &mut weights {
        *slot = weight;
        weight *= decay;
    }
    let total: f32 = weights.iter().sum();
    weights.map(|w| w / total)
}

fn accumulate(light: &[Pixel], width: usize, height: usize, shafts: Shafts, weights: &[f32; TAPS]) -> Vec<Pixel> {
    let mut out = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let (fx, fy) = (x as f32, y as f32);
            let step = shafts.step(fx, fy);
            let mut sum = [0.0f32; 4];
            for (i, weight) in weights.iter().enumerate() {
                let tap = sample_bilinear_zero(light, width, height, fx + step[0] * i as f32, fy + step[1] * i as f32);
                for (total, value) in sum.iter_mut().zip(tap) {
                    *total += value * weight;
                }
            }
            out.push(sum);
        }
    }
    out
}

/// The gain of each colour channel at one noise coordinate, in `0..=2`.
fn shimmer_gains(streak: [f32; 2], drift: f32, amount: f32, seed: u32) -> [f32; 3] {
    std::array::from_fn(|channel| {
        let offset = channel as f32 * CHROMA_OFFSET;
        1.0 + amount * value_noise2(streak[0] + drift + offset, streak[1], seed)
    })
}

fn tint(warmth: f32) -> [f32; 3] {
    let target = if warmth >= 0.0 { WARM } else { COOL };
    target.map(|c| lerp(1.0, c, warmth.abs()))
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let threshold = params.slider_f32().clamp(0.0, 1.0);
    let ray_length = params.slider_f32().clamp(0.0, 1.0);
    let brightness = params.slider_f32().clamp(0.0, 5.0);
    let directional = params.popup() == 1;
    let source = params.point();
    let direction = params.angle() as f32;
    let decay = params.slider_f32().clamp(0.85, 0.999);
    let warmth = params.slider_f32().clamp(-1.0, 1.0);
    let shimmer = params.slider_f32().clamp(0.0, 1.0);
    let bloom = params.slider_f32().clamp(0.0, 2.0);
    let bloom_size = params.slider_f32().clamp(0.0, 100.0);
    let seed = params.slider().round() as i64 as u32;

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 || (brightness == 0.0 && bloom == 0.0) {
        return Ok(());
    }

    // Half-resolution highlight light. The fourth channel is unused.
    let highlights = downsample_half(frame.pixels, width, height, |pixel| {
        let [r, g, b] = highlight_light(pixel, threshold);
        [r, g, b, 0.0]
    });
    let (half_width, half_height) = (half(width), half(height));
    let longest = half_width.max(half_height) as f32;

    let shafts = if directional {
        let (sin, cos) = direction.to_radians().sin_cos();
        Shafts::Directional { travel: [sin, -cos], stride: ray_length * longest / TAPS as f32, across: PARALLEL_STREAKS / longest }
    } else {
        // A layer point is in continuous pixel coordinates, where whole numbers are pixel corners.
        Shafts::Radial { source: [source[0] as f32 * 0.5 - 0.5, source[1] as f32 * 0.5 - 0.5], reach: ray_length }
    };

    // Soften the light to about half a tap step first, so long shafts do not break into dots.
    let soften = (ray_length * longest / (4.0 * TAPS as f32)).round().min(6.0) as usize;
    let mut softened = highlights.clone();
    box_blur_pixels(&mut softened, half_width, half_height, soften, soften, 1, EdgeMode::Clamp);

    let mut bloomed = highlights;
    let bloom_radius = (bloom_size * frame.scale as f32 * 0.5).round() as usize;
    box_blur_pixels(&mut bloomed, half_width, half_height, bloom_radius, bloom_radius, 3, EdgeMode::Clamp);

    let colour = tint(warmth);
    let drift = (frame.time * SHIMMER_SPEED) as f32;
    let mut light = accumulate(&softened, half_width, half_height, shafts, &tap_weights(decay));
    for (i, (pixel, glow)) in light.iter_mut().zip(&bloomed).enumerate() {
        let (x, y) = ((i % half_width) as f32, (i / half_width) as f32);
        let gains = if shimmer > 0.0 { shimmer_gains(shafts.streak(x, y), drift, shimmer, seed) } else { [1.0; 3] };
        let rays: [f32; 3] = std::array::from_fn(|c| (pixel[c] * colour[c] * gains[c] * brightness * RAY_GAIN).min(1.0));
        let soft: [f32; 3] = std::array::from_fn(|c| glow[c] * colour[c] * bloom);
        let [r, g, b] = blend_screen(rays, soft);
        *pixel = [r, g, b, 0.0];
    }

    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let [r, g, b, _] = sample_half(&light, half_width, half_height, x, y);
            *pixel = screen_light(*pixel, [r, g, b]);
        }
    }
    Ok(())
}

declare_effect! { manifest: MANIFEST, params: FLAT_PARAMS, render: render }

#[cfg(test)]
mod tests {
    use super::*;
    use aero_ruby_common::testing::{assert_finite, bits, check_manifest, flat_defaults, flat_index, gradient, max_abs_diff, run, solid};

    const W: usize = 64;
    const H: usize = 48;

    /// Long rays alone: no bloom and no shimmer.
    const RAYS: [(&str, f64); 3] = [("ray_length", 1.0), ("bloom", 0.0), ("shimmer", 0.0)];

    fn rendered(time: f64, input: Vec<Pixel>, overrides: &[(&str, f64)]) -> Vec<Pixel> {
        let mut values = flat_defaults(MANIFEST, W, H);
        for (id, value) in overrides {
            values[flat_index(MANIFEST, id)] = *value;
        }
        let mut pixels = input;
        run(render, &mut pixels, W, H, time, &values);
        assert_finite(&pixels);
        pixels
    }

    /// Black with a white block high in the middle, around the default source.
    fn lamp() -> Vec<Pixel> {
        let mut pixels = solid(W, H, [0.0, 0.0, 0.0, 1.0]);
        for row in pixels.chunks_exact_mut(W).take(14).skip(8) {
            row[28..36].fill([1.0; 4]);
        }
        pixels
    }

    /// A pixel well below the lamp.
    fn below(pixels: &[Pixel]) -> Pixel {
        pixels[30 * W + 32]
    }

    fn with(extra: (&'static str, f64)) -> Vec<(&'static str, f64)> {
        let mut values = RAYS.to_vec();
        values.push(extra);
        values
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_heavenlyrays", "r_heavenlyrays", FLAT_PARAMS as usize);
    }

    #[test]
    fn no_highlights_or_no_light_changes_nothing() {
        let input = gradient(W, H);
        assert_eq!(bits(&input), bits(&rendered(0.0, input.clone(), &[("threshold", 1.0)])));
        assert_eq!(bits(&input), bits(&rendered(0.0, input.clone(), &[("brightness", 0.0), ("bloom", 0.0)])));
    }

    #[test]
    fn rays_reach_only_as_far_as_the_ray_length() {
        assert!(below(&rendered(0.0, lamp(), &RAYS))[0] > 0.05);
        assert_eq!(below(&rendered(0.0, lamp(), &with(("ray_length", 0.0))))[0], 0.0);
    }

    #[test]
    fn directional_shafts_only_travel_one_way() {
        let out = rendered(0.0, lamp(), &with(("mode", 1.0)));
        assert!(below(&out)[0] > 0.05, "light falls below the lamp");
        assert_eq!(out[2 * W + 32][0], 0.0, "and none rises above it");
    }

    #[test]
    fn warmth_tints_the_light() {
        let warm = below(&rendered(0.0, lamp(), &with(("warmth", 1.0))));
        let cool = below(&rendered(0.0, lamp(), &with(("warmth", -1.0))));
        assert!(warm[0] > warm[2]);
        assert!(cool[2] > cool[0]);
    }

    #[test]
    fn shimmer_fringes_the_shafts_and_moves_with_time() {
        let neutral = with(("warmth", 0.0));
        let mut moving = neutral.clone();
        moving.push(("shimmer", 1.0));
        let still = rendered(0.0, lamp(), &neutral);
        assert!(still.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
        let first = rendered(0.0, lamp(), &moving);
        assert!(max_abs_diff(&still, &first) > 0.01);
        assert!(first.iter().any(|p| (p[0] - p[2]).abs() > 1e-3));
        assert_ne!(bits(&first), bits(&rendered(0.5, lamp(), &moving)));
    }

    #[test]
    fn bloom_glows_around_the_light_only() {
        let out = rendered(0.0, lamp(), &[("brightness", 0.0), ("bloom", 1.0), ("bloom_size", 8.0)]);
        assert!(out[10 * W + 40][0] > 0.005, "just beside the lamp");
        assert!(out[47 * W][0] < 1e-6, "not in the far corner");
    }

    #[test]
    fn light_is_only_added_and_rendering_is_deterministic() {
        let input = gradient(W, H);
        let out = rendered(0.25, input.clone(), &[("threshold", 0.3)]);
        assert!(input.iter().zip(&out).all(|(a, b)| (0..4).all(|c| b[c] >= a[c])));
        assert_eq!(bits(&out), bits(&rendered(0.25, input, &[("threshold", 0.3)])));
    }
}
