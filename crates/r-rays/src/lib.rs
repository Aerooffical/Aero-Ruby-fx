//! `R_Rays`: light rays streaming away from `Source Center`.
//!
//! 1. The pixels brighter than `Threshold` are boxed down to a half-resolution buffer (the
//!    highlight light, already weighted by alpha).
//! 2. Every half-resolution pixel marches 28 taps along the line toward `Source Center`, over
//!    the fraction `Ray Length` of that distance, summing the highlight light it meets with
//!    weight `Decay^tap`. A pixel therefore collects light from the bright areas that lie between
//!    it and the source, which is what makes rays fan out from the source.
//! 3. The result is bilinearly upsampled, tinted by `Ray Color` and `Brightness`, and screened
//!    over the input.
//!
//! The march steps by a precomputed vector, so there is no trigonometry in the loops, and taps
//! past the edge of the frame see no light.

use aero_ruby_common::{Frame, Params, Pixel, declare_effect, downsample_half, half, highlight_light, sample_bilinear_zero, sample_half, screen_light};

/// Threshold, length, brightness, source (2), colour (4) and decay.
const FLAT_PARAMS: i32 = 10;

/// Taps along each ray.
const TAPS: usize = 28;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_rays",
  "name": "r_rays",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Streaks light from the bright parts of the image outward from a source point, like sunbeams.",
  "params": [
    {"id": "threshold", "name": "Threshold", "type": "slider", "default": 0.75, "min": 0, "max": 1, "decimals": 3},
    {"id": "ray_length", "name": "Ray Length", "type": "slider", "default": 0.45, "min": 0, "max": 1, "decimals": 3},
    {"id": "brightness", "name": "Brightness", "type": "slider", "default": 1.5, "min": 0, "max": 5, "decimals": 2},
    {"id": "source_center", "name": "Source Center", "type": "point", "default": [0.5, 0.5]},
    {"id": "ray_color", "name": "Ray Color", "type": "color", "default": [1.0, 0.92, 0.75, 1.0]},
    {"id": "decay", "name": "Decay", "type": "slider", "default": 0.95, "min": 0.85, "max": 0.999, "decimals": 3}
  ]
}"#;

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let threshold = params.slider_f32().clamp(0.0, 1.0);
    let ray_length = params.slider_f32().clamp(0.0, 1.0);
    let brightness = params.slider_f32().max(0.0);
    let source = params.point();
    let tint = params.color();
    let decay = params.slider_f32().clamp(0.0, 1.0);

    let (width, height) = (frame.width, frame.height);
    let strength = brightness * tint[3].clamp(0.0, 1.0);
    if width == 0 || height == 0 || strength == 0.0 {
        return Ok(());
    }

    // Half-resolution highlight light. The fourth channel is unused.
    let highlights = downsample_half(frame.pixels, width, height, |pixel| {
        let light = highlight_light(pixel, threshold);
        [light[0], light[1], light[2], 0.0]
    });
    let (half_width, half_height) = (half(width), half(height));

    // The source in half-resolution sample coordinates (a layer point is in continuous pixel
    // coordinates, where whole numbers are pixel corners).
    let (source_x, source_y) = (source[0] as f32 * 0.5 - 0.5, source[1] as f32 * 0.5 - 0.5);
    let weights: [f32; TAPS] = {
        let mut weight = 1.0;
        std::array::from_fn(|_| {
            let current = weight;
            weight *= decay;
            current
        })
    };
    let step_fraction = ray_length / TAPS as f32;
    let normalize = 1.0 / TAPS as f32;

    let mut rays: Vec<Pixel> = Vec::with_capacity(half_width * half_height);
    for y in 0..half_height {
        for x in 0..half_width {
            let (x, y) = (x as f32, y as f32);
            let (step_x, step_y) = ((source_x - x) * step_fraction, (source_y - y) * step_fraction);
            let (mut tap_x, mut tap_y) = (x, y);
            let mut sum = [0.0f32; 3];
            for weight in weights {
                let sample = sample_bilinear_zero(&highlights, half_width, half_height, tap_x, tap_y);
                sum[0] += sample[0] * weight;
                sum[1] += sample[1] * weight;
                sum[2] += sample[2] * weight;
                tap_x += step_x;
                tap_y += step_y;
            }
            rays.push([sum[0] * normalize, sum[1] * normalize, sum[2] * normalize, 0.0]);
        }
    }

    let gain = [tint[0] * strength, tint[1] * strength, tint[2] * strength];
    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let ray = sample_half(&rays, half_width, half_height, x, y);
            *pixel = screen_light(*pixel, [ray[0] * gain[0], ray[1] * gain[1], ray[2] * gain[2]]);
        }
    }
    Ok(())
}

declare_effect! { manifest: MANIFEST, params: FLAT_PARAMS, render: render }

#[cfg(test)]
mod tests {
    use super::*;
    use aero_ruby_common::testing::{assert_finite, bits, check_manifest, flat_defaults, flat_index, gradient, run, solid};

    const W: usize = 64;
    const H: usize = 48;

    fn values_with(overrides: &[(&str, f64)]) -> Vec<f64> {
        let mut values = flat_defaults(MANIFEST, W, H);
        for (id, value) in overrides {
            values[flat_index(MANIFEST, id)] = *value;
        }
        values
    }

    /// Black and opaque, with a white 6x6 square on the default source (the middle of the frame).
    fn lamp() -> Vec<Pixel> {
        let mut pixels = solid(W, H, [0.0, 0.0, 0.0, 1.0]);
        for y in H / 2 - 3..H / 2 + 3 {
            for x in W / 2 - 3..W / 2 + 3 {
                pixels[y * W + x] = [1.0, 1.0, 1.0, 1.0];
            }
        }
        pixels
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_rays", "r_rays", FLAT_PARAMS as usize);
    }

    #[test]
    fn nothing_above_the_threshold_or_no_brightness_changes_nothing() {
        for overrides in [vec![("threshold", 1.0)], vec![("brightness", 0.0)]] {
            let input = gradient(W, H);
            let mut output = input.clone();
            run(render, &mut output, W, H, 0.0, &values_with(&overrides));
            assert_eq!(bits(&input), bits(&output), "{overrides:?}");
        }
    }

    #[test]
    fn rays_reach_out_from_the_light_but_not_across_the_frame() {
        let mut pixels = lamp();
        run(render, &mut pixels, W, H, 0.0, &values_with(&[("ray_length", 0.3), ("brightness", 2.0)]));
        assert_finite(&pixels);
        let row = (H / 2) * W;
        assert!(pixels[row + W / 2 + 4][0] > 0.02, "light just past the square's edge");
        assert!(pixels[row + W - 2][0] < 1e-6, "no light far beyond the ray length");
        assert_eq!(pixels[2], [0.0, 0.0, 0.0, 1.0], "a far corner stays black");
    }

    #[test]
    fn light_is_only_ever_added() {
        let input = gradient(W, H);
        let mut output = input.clone();
        run(render, &mut output, W, H, 0.0, &values_with(&[("threshold", 0.3)]));
        assert!(input.iter().zip(&output).all(|(a, b)| (0..4).all(|c| b[c] >= a[c])));
        assert!(input.iter().zip(&output).any(|(a, b)| b[0] > a[0] + 1e-3), "and it does add some");
    }

    #[test]
    fn the_source_point_steers_the_rays() {
        let centred = {
            let mut pixels = lamp();
            run(render, &mut pixels, W, H, 0.0, &values_with(&[("ray_length", 0.3)]));
            pixels
        };
        let moved = {
            let mut pixels = lamp();
            // Source moved to the left edge: the rays no longer fan out from the square.
            run(render, &mut pixels, W, H, 0.0, &values_with(&[("ray_length", 0.3), ("source_center", 0.0)]));
            pixels
        };
        assert_ne!(bits(&centred), bits(&moved));
    }

    #[test]
    fn rendering_is_deterministic() {
        let render_once = || {
            let mut pixels = gradient(W, H);
            run(render, &mut pixels, W, H, 0.0, &values_with(&[("threshold", 0.3)]));
            pixels
        };
        assert_eq!(bits(&render_once()), bits(&render_once()));
    }
}
