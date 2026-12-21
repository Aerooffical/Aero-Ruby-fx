//! `R_WarpBubble`: a wobbling, bubble-like warp. A multi-octave value-noise field, sampled around
//! `Center`, pushes every pixel toward or away from `Center`; a negative `Amplitude` reverses the
//! push. `Frequency` is the noise scale (cells across the longer buffer side) and `Phase` moves
//! the field through the noise, so animating it makes the bubble breathe.
//!
//! The push fades to nothing at `Center` (where the radial direction is undefined), and the field
//! is evaluated on a coarse grid and interpolated, so the noise is not computed per pixel.

use aero_ruby_common::{DisplacementGrid, EdgeMode, Frame, Params, declare_effect, fbm2_animated, sample_bilinear_rgba, smoothstep};

const FLAT_PARAMS: i32 = 6;

/// Noise layers; each doubles the frequency and halves the weight of the one before.
const OCTAVES: u32 = 3;

/// Pixels between the nodes of the displacement grid.
const GRID_STEP: usize = 4;

/// Fixed noise seed: the field is the same for every layer, and only `Phase` changes it.
const NOISE_SEED: u32 = 0x5242_424c;

/// A full `Amplitude` of 1 pushes pixels by this fraction of the longer buffer side.
const PUSH_PER_AMPLITUDE: f32 = 0.1;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_warp_bubble",
  "name": "R_WarpBubble",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Pushes pixels toward or away from a centre point with an animated multi-octave noise field, like a wobbling bubble.",
  "params": [
    {"id": "amplitude", "name": "Amplitude", "type": "slider", "default": 0.5, "min": -2, "max": 2, "decimals": 3},
    {"id": "frequency", "name": "Frequency", "type": "slider", "default": 4, "min": 1, "max": 30, "decimals": 2},
    {"id": "phase", "name": "Phase", "type": "slider", "default": 0, "min": -1000, "max": 1000, "sliderMin": 0, "sliderMax": 10, "decimals": 3},
    {"id": "center", "name": "Center", "type": "point", "default": [0.5, 0.5]},
    {"id": "edge_mode", "name": "Edge Mode", "type": "popup", "options": ["Clamp", "Reflect", "Wrap"], "default": 0}
  ]
}"#;

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let amplitude = params.slider_f32();
    let frequency = params.slider_f32();
    let phase = params.slider_f32();
    let center = params.point();
    let mode = EdgeMode::from_index(params.popup());

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 || amplitude == 0.0 {
        return Ok(());
    }

    let length = width.max(height) as f32;
    let strength = amplitude * PUSH_PER_AMPLITUDE * length;
    let (center_x, center_y) = (center[0] as f32, center[1] as f32);
    let farthest_x = center_x.max(width as f32 - center_x);
    let farthest_y = center_y.max(height as f32 - center_y);
    let inverse_radius = 1.0 / (farthest_x * farthest_x + farthest_y * farthest_y).sqrt().max(1.0);

    let grid = DisplacementGrid::build(width, height, GRID_STEP, |x, y| {
        let (dx, dy) = (x - center_x, y - center_y);
        let distance = (dx * dx + dy * dy).sqrt();
        if distance < 1e-3 {
            return [0.0, 0.0];
        }
        let envelope = smoothstep(0.0, 0.35, distance * inverse_radius);
        let noise = fbm2_animated(dx / length * frequency, dy / length * frequency, phase, NOISE_SEED, OCTAVES);
        let push = noise * strength * envelope / distance;
        [dx * push, dy * push]
    });

    let source = frame.pixels.to_vec();
    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        for (x, out) in row.iter_mut().enumerate() {
            let (fx, fy) = (x as f32, y as f32);
            let [shift_x, shift_y] = grid.at(fx, fy);
            *out = sample_bilinear_rgba(&source, width, height, fx + shift_x, fy + shift_y, mode);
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

    fn values_with(overrides: &[(&str, f64)]) -> Vec<f64> {
        let mut values = flat_defaults(MANIFEST, W, H);
        for (id, value) in overrides {
            values[flat_index(MANIFEST, id)] = *value;
        }
        values
    }

    fn rendered(overrides: &[(&str, f64)]) -> Vec<[f32; 4]> {
        let mut pixels = gradient(W, H);
        run(render, &mut pixels, W, H, 0.0, &values_with(overrides));
        assert_finite(&pixels);
        pixels
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_warp_bubble", "R_WarpBubble", FLAT_PARAMS as usize);
    }

    #[test]
    fn zero_amplitude_is_the_identity() {
        assert_eq!(bits(&rendered(&[("amplitude", 0.0)])), bits(&gradient(W, H)));
    }

    #[test]
    fn the_warp_is_calmer_at_the_centre_than_elsewhere() {
        let input = gradient(W, H);
        let output = rendered(&[("amplitude", 1.0)]);
        let diff = |x: usize, y: usize| (0..4).map(|c| (input[y * W + x][c] - output[y * W + x][c]).abs()).sum::<f32>();
        let overall: f32 = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).map(|(x, y)| diff(x, y)).sum::<f32>() / (W * H) as f32;
        let near_center: f32 = (H / 2 - 2..=H / 2 + 2).flat_map(|y| (W / 2 - 2..=W / 2 + 2).map(move |x| (x, y))).map(|(x, y)| diff(x, y)).sum::<f32>() / 25.0;
        assert!(overall > 1e-3, "the warp changes the image");
        assert!(near_center < overall, "centre {near_center} vs overall {overall}");
    }

    #[test]
    fn negative_amplitude_pushes_the_other_way() {
        let out = rendered(&[("amplitude", 1.0)]);
        let reversed = rendered(&[("amplitude", -1.0)]);
        assert!(max_abs_diff(&out, &reversed) > 1e-3);
    }

    #[test]
    fn phase_and_centre_change_the_field_and_rendering_is_deterministic() {
        let base = rendered(&[("amplitude", 1.0)]);
        assert_eq!(bits(&base), bits(&rendered(&[("amplitude", 1.0)])));
        assert!(max_abs_diff(&base, &rendered(&[("amplitude", 1.0), ("phase", 0.5)])) > 1e-3);
        assert!(max_abs_diff(&base, &rendered(&[("amplitude", 1.0), ("center", 0.0)])) > 1e-3);
    }

    #[test]
    fn transparent_input_stays_transparent() {
        let mut empty = solid(W, H, [0.0; 4]);
        run(render, &mut empty, W, H, 0.0, &values_with(&[("amplitude", 1.0)]));
        assert!(empty.iter().all(|p| *p == [0.0; 4]));
    }
}
