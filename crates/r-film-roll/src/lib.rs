//! `r_filmroll`: a film slipping through the gate, for use as a transition.
//!
//! As `Roll Progress` goes from 0 to 1 the frame scrolls once around along `Direction` (up, or
//! left), wrapping, so it starts and ends exactly where it was. A directional blur of up to
//! `Sprocket Blur` pixels and an overexposure of `Exposure Flash` both follow the bell
//! `sin(pi * Roll Progress)`, peaking at mid-roll and vanishing at the ends. The flash lifts
//! highlights more than shadows.
//!
//! The scroll and the blur are linear, so they work on the premultiplied pixels directly, and the
//! flash is a pure colour gain. Its values may go above 1, which 32 bpc keeps.

use std::f64::consts::PI;

use aero_ruby_common::{EdgeMode, Frame, Params, box_blur_pixels, declare_effect, highlight_gain, lerp_pixel};

const FLAT_PARAMS: i32 = 4;

/// Box passes in the directional blur; two give a soft, triangular falloff.
const BLUR_PASSES: usize = 2;

/// Pixels brighter than this get extra flash.
const FLASH_THRESHOLD: f32 = 0.5;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_film_roll",
  "name": "r_filmroll",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Rolls the frame once around like slipping film, with directional blur and an exposure flash at mid-roll.",
  "params": [
    {"id": "roll_progress", "name": "Roll Progress", "type": "slider", "default": 0, "min": 0, "max": 1, "decimals": 3},
    {"id": "direction", "name": "Direction", "type": "popup", "options": ["Vertical", "Horizontal"], "default": 0},
    {"id": "exposure_flash", "name": "Exposure Flash", "type": "slider", "default": 1, "min": 0, "max": 2, "decimals": 2},
    {"id": "sprocket_blur", "name": "Sprocket Blur", "type": "slider", "default": 12, "min": 0, "max": 50, "decimals": 1}
  ]
}"#;

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let progress = params.slider().clamp(0.0, 1.0);
    let horizontal = params.popup() == 1;
    let flash = params.slider_f32().clamp(0.0, 2.0);
    let blur = params.slider_f32().clamp(0.0, 50.0) * frame.scale as f32;

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 || progress <= 0.0 || progress >= 1.0 {
        return Ok(());
    }
    let bell = (PI * progress).sin() as f32;

    // Every pixel reads the same distance ahead: a whole number of lines plus a fraction.
    let length = if horizontal { width } else { height };
    let offset = progress * length as f64;
    let whole = offset.floor() as usize;
    let fraction = (offset - offset.floor()) as f32;
    let source = frame.pixels.to_vec();
    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let (near, far) = if horizontal {
                (y * width + (x + whole) % width, y * width + (x + whole + 1) % width)
            } else {
                (((y + whole) % height) * width + x, ((y + whole + 1) % height) * width + x)
            };
            *pixel = lerp_pixel(source[near], source[far], fraction);
        }
    }

    let radius = (blur * bell).round() as usize;
    let (radius_x, radius_y) = if horizontal { (radius, 0) } else { (0, radius) };
    box_blur_pixels(frame.pixels, width, height, radius_x, radius_y, BLUR_PASSES, EdgeMode::Wrap);

    let light = flash * bell;
    if light > 0.0 {
        for pixel in frame.pixels.iter_mut() {
            let gain = 1.0 + light * (0.5 + highlight_gain(*pixel, FLASH_THRESHOLD));
            pixel[0] *= gain;
            pixel[1] *= gain;
            pixel[2] *= gain;
        }
    }
    Ok(())
}

declare_effect! { manifest: MANIFEST, params: FLAT_PARAMS, render: render }

#[cfg(test)]
mod tests {
    use super::*;
    use aero_ruby_common::Pixel;
    use aero_ruby_common::testing::{assert_finite, bits, check_manifest, flat_defaults, flat_index, gradient, max_abs_diff, ramp_x, run, solid};

    const W: usize = 48;
    const H: usize = 32;

    const PLAIN: [(&str, f64); 2] = [("exposure_flash", 0.0), ("sprocket_blur", 0.0)];

    fn rendered(input: Vec<Pixel>, progress: f64, overrides: &[(&str, f64)]) -> Vec<Pixel> {
        let mut values = flat_defaults(MANIFEST, W, H);
        values[flat_index(MANIFEST, "roll_progress")] = progress;
        for (id, value) in overrides {
            values[flat_index(MANIFEST, id)] = *value;
        }
        let mut pixels = input;
        run(render, &mut pixels, W, H, 0.0, &values);
        assert_finite(&pixels);
        pixels
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_film_roll", "r_filmroll", FLAT_PARAMS as usize);
    }

    #[test]
    fn both_ends_of_the_roll_are_the_identity() {
        let input = gradient(W, H);
        for progress in [0.0, 1.0] {
            assert_eq!(bits(&input), bits(&rendered(input.clone(), progress, &[])), "{progress}");
        }
    }

    #[test]
    fn half_way_is_half_a_frame_along() {
        let input = gradient(W, H);
        let up = rendered(input.clone(), 0.5, &PLAIN);
        let mut horizontal = PLAIN.to_vec();
        horizontal.push(("direction", 1.0));
        let left = rendered(input.clone(), 0.5, &horizontal);
        for y in 0..H {
            for x in 0..W {
                assert_eq!(up[y * W + x], input[((y + H / 2) % H) * W + x]);
                assert_eq!(left[y * W + x], input[y * W + (x + W / 2) % W]);
            }
        }
    }

    #[test]
    fn the_blur_runs_along_the_roll_only() {
        // A horizontal ramp is constant down each column, so a vertical roll cannot change it.
        let input = ramp_x(W, H);
        let vertical = rendered(input.clone(), 0.5, &[("exposure_flash", 0.0), ("sprocket_blur", 20.0)]);
        assert!(max_abs_diff(&input, &vertical) < 1e-5);
        let horizontal = rendered(input.clone(), 0.5, &[("exposure_flash", 0.0), ("sprocket_blur", 20.0), ("direction", 1.0)]);
        assert!(max_abs_diff(&input, &horizontal) > 0.2);
    }

    #[test]
    fn the_flash_peaks_at_mid_roll() {
        let level = |progress: f64| rendered(solid(W, H, [0.4, 0.4, 0.4, 1.0]), progress, &[])[0];
        assert!((level(0.5)[0] - 0.6).abs() < 1e-5);
        assert!(level(0.1)[0] > 0.4 && level(0.1)[0] < level(0.5)[0]);
        assert_eq!(level(0.5)[3], 1.0);
    }

    #[test]
    fn rendering_is_deterministic() {
        assert_eq!(bits(&rendered(gradient(W, H), 0.37, &[])), bits(&rendered(gradient(W, H), 0.37, &[])));
    }
}
