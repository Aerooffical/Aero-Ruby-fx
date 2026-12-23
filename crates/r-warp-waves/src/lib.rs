//! `R_WarpWaves`: a travelling sine wave. Each pixel's sampling position is displaced
//! perpendicular to `Angle` by `Amplitude * sin(2π · (proj * Frequency + Phase))`, where `proj`
//! is the pixel's position along `Angle` measured in frame lengths (the longer buffer side), so
//! `Frequency` is the number of wave crests across the frame. `RGB Dispersion` offsets the phase
//! of the red and blue waves in opposite directions, splitting the channels along the wave.
//!
//! The wave depends only on the position along `Angle`, so its phase is one multiply-add per
//! pixel and the sine comes from a lookup table: there is no trigonometry in the pixel loop.

use aero_ruby_common::{EdgeMode, Frame, Params, Pixel, SinTable, declare_effect, sample_bilinear_rgba};

const FLAT_PARAMS: i32 = 6;

/// The phase shift (in cycles) of the red and blue waves at full `RGB Dispersion`.
const DISPERSION_CYCLES: f32 = 0.05;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_warp_waves",
  "name": "r_warpwaves",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Displaces the image with a travelling sine wave, optionally splitting the red, green and blue waves apart.",
  "params": [
    {"id": "amplitude", "name": "Amplitude", "type": "slider", "default": 20, "min": 0, "max": 200, "sliderMax": 100, "decimals": 1},
    {"id": "frequency", "name": "Frequency", "type": "slider", "default": 4, "min": 0.1, "max": 50, "sliderMax": 20, "decimals": 2},
    {"id": "angle", "name": "Angle", "type": "angle", "default": 0},
    {"id": "phase", "name": "Phase", "type": "slider", "default": 0, "min": -1000, "max": 1000, "sliderMin": 0, "sliderMax": 4, "decimals": 3},
    {"id": "rgb_dispersion", "name": "RGB Dispersion", "type": "slider", "default": 0.25, "min": 0, "max": 1, "decimals": 2},
    {"id": "edge_mode", "name": "Edge Mode", "type": "popup", "options": ["Clamp", "Reflect", "Wrap"], "default": 0}
  ]
}"#;

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let amplitude = params.slider_f32();
    let frequency = params.slider_f32();
    let angle = params.angle() as f32;
    let phase = params.slider_f32();
    let dispersion = params.slider_f32().clamp(0.0, 1.0);
    let mode = EdgeMode::from_index(params.popup());

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 || amplitude == 0.0 {
        return Ok(());
    }

    let length = width.max(height) as f32;
    let (sin_angle, cos_angle) = angle.to_radians().sin_cos();
    // The wave travels along (cos, sin); pixels move along its perpendicular (-sin, cos).
    let (perp_x, perp_y) = (-sin_angle, cos_angle);
    let (turns_per_x, turns_per_y) = (cos_angle / length * frequency, sin_angle / length * frequency);
    let (center_x, center_y) = frame.center();
    let amplitude_px = amplitude * frame.scale as f32;
    let offsets = [-dispersion * DISPERSION_CYCLES, 0.0, dispersion * DISPERSION_CYCLES];
    let table = SinTable::new();

    let source = frame.pixels.to_vec();
    let sample = |x: f32, y: f32, displacement: f32| -> Pixel {
        sample_bilinear_rgba(&source, width, height, x + perp_x * displacement, y + perp_y * displacement, mode)
    };

    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        let row_turns = phase + (y as f32 - center_y) * turns_per_y - center_x * turns_per_x;
        for (x, out) in row.iter_mut().enumerate() {
            let turns = row_turns + x as f32 * turns_per_x;
            let (fx, fy) = (x as f32, y as f32);
            if dispersion > 0.0 {
                let mut result = [0.0; 4];
                for (channel, offset) in offsets.iter().enumerate() {
                    let found = sample(fx, fy, amplitude_px * table.sin_turns(turns + offset));
                    result[channel] = found[channel];
                    result[3] = result[3].max(found[3]);
                }
                *out = result;
            } else {
                *out = sample(fx, fy, amplitude_px * table.sin_turns(turns));
            }
        }
    }
    Ok(())
}

declare_effect! { manifest: MANIFEST, params: FLAT_PARAMS, render: render }

#[cfg(test)]
mod tests {
    use super::*;
    use aero_ruby_common::testing::{assert_finite, bits, check_manifest, flat_defaults, flat_index, gradient, max_abs_diff, ramp_x, ramp_y, run, solid};

    const W: usize = 48;
    const H: usize = 32;

    fn values_with(overrides: &[(&str, f64)]) -> Vec<f64> {
        let mut values = flat_defaults(MANIFEST, W, H);
        for (id, value) in overrides {
            values[flat_index(MANIFEST, id)] = *value;
        }
        values
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_warp_waves", "r_warpwaves", FLAT_PARAMS as usize);
    }

    #[test]
    fn zero_amplitude_is_the_identity() {
        let input = gradient(W, H);
        let mut output = input.clone();
        run(render, &mut output, W, H, 0.0, &values_with(&[("amplitude", 0.0)]));
        assert_eq!(bits(&input), bits(&output));
    }

    #[test]
    fn pixels_move_perpendicular_to_the_angle() {
        // A ramp that only changes along x cannot show a displacement along y, and vice versa.
        let flat = values_with(&[("rgb_dispersion", 0.0), ("amplitude", 6.0)]);

        let mut along_x = ramp_x(W, H);
        let before = along_x.clone();
        run(render, &mut along_x, W, H, 0.0, &flat);
        assert!(max_abs_diff(&before, &along_x) < 1e-6, "angle 0 displaces along y only");

        let mut turned = ramp_x(W, H);
        let mut values = flat.clone();
        values[flat_index(MANIFEST, "angle")] = 90.0;
        run(render, &mut turned, W, H, 0.0, &values);
        assert!(max_abs_diff(&before, &turned) > 1e-2, "angle 90 displaces along x");
    }

    #[test]
    fn dispersion_splits_the_channels_only_when_asked() {
        let mut together = ramp_y(W, H);
        run(render, &mut together, W, H, 0.0, &values_with(&[("rgb_dispersion", 0.0)]));
        assert!(together.iter().all(|p| p[0] == p[1] && p[1] == p[2]));

        let mut split = ramp_y(W, H);
        run(render, &mut split, W, H, 0.0, &values_with(&[("rgb_dispersion", 1.0)]));
        assert_finite(&split);
        assert!(split.iter().any(|p| (p[0] - p[2]).abs() > 1e-3));
    }

    #[test]
    fn phase_moves_the_wave_and_rendering_is_deterministic() {
        let run_with = |phase: f64| {
            let mut pixels = gradient(W, H);
            run(render, &mut pixels, W, H, 0.0, &values_with(&[("phase", phase)]));
            pixels
        };
        assert_eq!(bits(&run_with(0.3)), bits(&run_with(0.3)));
        assert!(max_abs_diff(&run_with(0.0), &run_with(0.3)) > 1e-3);
        // A whole cycle of phase is the same wave again (up to the lookup table's precision).
        assert!(max_abs_diff(&run_with(0.0), &run_with(1.0)) < 1e-3);
    }

    #[test]
    fn transparent_input_stays_transparent() {
        let mut empty = solid(W, H, [0.0; 4]);
        run(render, &mut empty, W, H, 0.0, &flat_defaults(MANIFEST, W, H));
        assert!(empty.iter().all(|p| *p == [0.0; 4]));
    }
}
