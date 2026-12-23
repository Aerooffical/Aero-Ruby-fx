//! `R_Glint`: star-shaped spikes on the highlights.
//!
//! 1. The pixels brighter than `Threshold` are boxed down to a half-resolution buffer.
//! 2. For each of the `Points` evenly spaced directions (turned by `Rotation`, so the set is
//!    symmetrical) the highlight light is carried along the line with a DDA sweep: the buffer is
//!    visited one step at a time along the direction's major axis, and each pixel receives the
//!    light of the pixel one step back along the line, linearly interpolated on the minor axis and
//!    multiplied by the per-step falloff. That is a recursive exponential falloff, so a spike costs
//!    one multiply-add per pixel however long it is, instead of one per pixel per step.
//! 3. The falloff differs per channel: with `Chroma Shift` the blue light dies first and the red
//!    last, so a spike is white at the highlight and turns warm along its length.
//! 4. The spikes are upsampled and screened over the input.
//!
//! `Size` is the spike length in layer pixels (the light is down to about 5% there).

use std::f32::consts::TAU;

use aero_ruby_common::{Frame, Params, Pixel, declare_effect, downsample_half, half, highlight_light, sample_half, screen_light};

const FLAT_PARAMS: i32 = 6;

/// The spike length measured in e-foldings of the light.
const E_FOLDS_PER_SIZE: f32 = 3.0;

/// How far `Chroma Shift` 1 stretches the red falloff and shrinks the blue one (a fraction of it).
const CHROMA_SPREAD: f32 = 0.6;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_glint",
  "name": "r_glint",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Adds star-shaped light spikes to the bright parts of the image, shifting from white to warm along each spike.",
  "params": [
    {"id": "threshold", "name": "Threshold", "type": "slider", "default": 0.85, "min": 0, "max": 1, "decimals": 3},
    {"id": "brightness", "name": "Brightness", "type": "slider", "default": 1.2, "min": 0, "max": 5, "decimals": 2},
    {"id": "size", "name": "Size", "type": "slider", "default": 45, "min": 1, "max": 200, "sliderMax": 100, "decimals": 1},
    {"id": "points", "name": "Points", "type": "popup", "options": ["4", "6", "8"], "default": 1},
    {"id": "rotation", "name": "Rotation", "type": "angle", "default": 0},
    {"id": "chroma_shift", "name": "Chroma Shift", "type": "slider", "default": 0.35, "min": 0, "max": 1, "decimals": 2}
  ]
}"#;

/// The accumulator at fractional position `from` on a line of `previous`, zero outside it.
fn carried(previous: &[[f32; 3]], from: f32) -> [f32; 3] {
    let floor = from.floor();
    let t = from - floor;
    let index = floor as i32;
    let get = |i: i32| if i < 0 || i as usize >= previous.len() { [0.0; 3] } else { previous[i as usize] };
    let (a, b) = (get(index), get(index + 1));
    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t)
}

/// Adds to `light` the spike that every highlight in `source` casts along `direction`.
fn sweep(source: &[Pixel], light: &mut [Pixel], width: usize, height: usize, direction: (f32, f32), lengths: [f32; 3]) {
    // One step is one pixel along the axis the direction moves fastest along (the major axis).
    let horizontal = direction.0.abs() >= direction.1.abs();
    let (major_size, minor_size) = if horizontal { (width, height) } else { (height, width) };
    let (major, minor) = if horizontal { direction } else { (direction.1, direction.0) };
    let forward = major >= 0.0;
    // How far the line moves along the minor axis per step.
    let slope = minor / major.abs();
    let step_length = (1.0 + slope * slope).sqrt();
    let falloff: [f32; 3] = lengths.map(|length| (-step_length / length).exp());

    let mut previous = vec![[0.0f32; 3]; minor_size];
    let mut current = vec![[0.0f32; 3]; minor_size];
    for n in 0..major_size {
        let along = if forward { n } else { major_size - 1 - n };
        for (across, slot) in current.iter_mut().enumerate() {
            let index = if horizontal { across * width + along } else { along * width + across };
            let incoming = carried(&previous, across as f32 - slope);
            let inflow: [f32; 3] = std::array::from_fn(|c| incoming[c] * falloff[c]);
            for (total, add) in light[index].iter_mut().zip(inflow) {
                *total += add;
            }
            let own = source[index];
            *slot = std::array::from_fn(|c| own[c] + inflow[c]);
        }
        std::mem::swap(&mut previous, &mut current);
    }
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let threshold = params.slider_f32().clamp(0.0, 1.0);
    let brightness = params.slider_f32().max(0.0);
    let size = params.slider_f32().max(1.0);
    let points = 4 + 2 * params.popup().min(2);
    let rotation = (params.angle() as f32).to_radians();
    let chroma = params.slider_f32().clamp(0.0, 1.0);

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 || brightness == 0.0 {
        return Ok(());
    }

    let highlights = downsample_half(frame.pixels, width, height, |pixel| {
        let light = highlight_light(pixel, threshold);
        [light[0], light[1], light[2], 0.0]
    });
    let (half_width, half_height) = (half(width), half(height));

    // Spike length in half-resolution pixels, and the e-folding length of each channel's light.
    let length = (size * frame.scale as f32 * 0.5).max(0.5);
    let base = length / E_FOLDS_PER_SIZE;
    let spread = chroma * CHROMA_SPREAD;
    let lengths = [base * (1.0 + spread), base, base * (1.0 - spread)];

    let mut light: Vec<Pixel> = vec![[0.0; 4]; half_width * half_height];
    for k in 0..points {
        let angle = rotation + TAU * k as f32 / points as f32;
        let (sin, cos) = angle.sin_cos();
        sweep(&highlights, &mut light, half_width, half_height, (cos, sin), lengths);
    }

    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let spike = sample_half(&light, half_width, half_height, x, y);
            *pixel = screen_light(*pixel, [spike[0] * brightness, spike[1] * brightness, spike[2] * brightness]);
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

    /// Black and opaque with one white 2x2 highlight (a whole half-resolution cell).
    fn spark() -> Vec<Pixel> {
        let mut pixels = solid(W, H, [0.0, 0.0, 0.0, 1.0]);
        for (x, y) in [(32, 24), (33, 24), (32, 25), (33, 25)] {
            pixels[y * W + x] = [1.0, 1.0, 1.0, 1.0];
        }
        pixels
    }

    fn rendered(overrides: &[(&str, f64)]) -> Vec<Pixel> {
        let mut pixels = spark();
        run(render, &mut pixels, W, H, 0.0, &values_with(overrides));
        assert_finite(&pixels);
        pixels
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_glint", "r_glint", FLAT_PARAMS as usize);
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
    fn spikes_run_along_the_point_directions_and_are_symmetrical() {
        let out = rendered(&[("points", 0.0), ("rotation", 0.0)]);
        let at = |x: usize, y: usize| out[y * W + x][0];
        // Four points: along the axes through the highlight, not along the diagonals.
        assert!(at(45, 24) > 0.05, "right of the highlight");
        assert!(at(24, 24) > 0.05, "left of it");
        assert!(at(32, 12) > 0.05, "above it");
        assert!(at(45, 37) < 1e-4, "the diagonal is dark");
        assert!((at(20, 24) - at(45, 24)).abs() < 1e-4, "left and right spikes match");
    }

    #[test]
    fn more_points_and_rotation_move_the_spikes() {
        let diagonal = |out: &[Pixel]| out[37 * W + 45][0];
        assert!(diagonal(&rendered(&[("points", 0.0)])) < 1e-4);
        assert!(diagonal(&rendered(&[("points", 2.0)])) > 0.05, "eight points include the diagonals");

        let turned = rendered(&[("points", 0.0), ("rotation", 45.0)]);
        assert!(diagonal(&turned) > 0.05, "four points turned by 45 degrees do too");
        assert!(turned[24 * W + 45][0] < 1e-4, "and no longer run along the axis");
    }

    #[test]
    fn size_sets_how_far_the_spikes_reach() {
        let far = |size: f64| rendered(&[("points", 0.0), ("size", size)])[24 * W + 58][0];
        // 26 px from the highlight: a 10 px spike has all but died away, an 80 px one has not.
        assert!(far(10.0) < 0.01, "short spike: {}", far(10.0));
        assert!(far(80.0) > 0.1, "long spike: {}", far(80.0));
    }

    #[test]
    fn chroma_shift_turns_the_far_end_of_a_spike_warm() {
        let neutral = rendered(&[("points", 0.0), ("chroma_shift", 0.0)]);
        let p = neutral[24 * W + 52];
        assert!(p[0] > 0.0 && (p[0] - p[2]).abs() < 1e-6, "no shift keeps the light white");

        let shifted = rendered(&[("points", 0.0), ("chroma_shift", 1.0)]);
        let p = shifted[24 * W + 52];
        assert!(p[0] > p[1] && p[1] > p[2], "red outlasts green outlasts blue: {p:?}");
    }

    #[test]
    fn rendering_is_deterministic() {
        assert_eq!(bits(&rendered(&[])), bits(&rendered(&[])));
    }
}
