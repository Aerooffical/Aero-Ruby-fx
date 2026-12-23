//! `r_dissolvedistort`: a dissolve transition that warps the layer and splits its colours on the
//! way out.
//!
//! `Dissolve` 0 leaves the layer untouched and 1 removes it: the opacity follows an S curve from
//! full to nothing. The distortion and the RGB split follow the bell `sin(pi * Dissolve)`, so both
//! are zero at the ends and strongest half way.
//!
//! The displacement is fractal value noise with `Frequency` cells across the frame height, which
//! churns as the dissolve advances; it is evaluated on a coarse grid. `Distort Amount` is the
//! largest shift in layer pixels, and `Chroma Split` moves red further and blue less. Samples past
//! the edges are mirrored.

use std::f64::consts::PI;

use aero_ruby_common::{DisplacementGrid, EdgeMode, Frame, Params, declare_effect, fbm2_animated, sample_bilinear_rgba, smoothstep};

const FLAT_PARAMS: i32 = 4;

const NOISE_SEED_X: u32 = 0x4449_5358;
const NOISE_SEED_Y: u32 = 0x4449_5359;

/// How many times the noise pattern is replaced over a whole dissolve.
const CHURN: f32 = 3.0;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_dissolve_distort",
  "name": "r_dissolvedistort",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Dissolves the layer away while noise displacement and an RGB split swell and fall off.",
  "params": [
    {"id": "dissolve", "name": "Dissolve", "type": "slider", "default": 0, "min": 0, "max": 1, "decimals": 3},
    {"id": "distort_amount", "name": "Distort Amount", "type": "slider", "default": 40, "min": 0, "max": 200, "decimals": 1},
    {"id": "frequency", "name": "Frequency", "type": "slider", "default": 8, "min": 1, "max": 40, "decimals": 2},
    {"id": "chroma_split", "name": "Chroma Split", "type": "slider", "default": 0.5, "min": 0, "max": 1, "decimals": 2}
  ]
}"#;

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let dissolve = params.slider().clamp(0.0, 1.0);
    let amount = params.slider_f32().clamp(0.0, 200.0) * frame.scale as f32;
    let frequency = params.slider_f32().clamp(1.0, 40.0);
    let split = params.slider_f32().clamp(0.0, 1.0);

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 || dissolve <= 0.0 {
        return Ok(());
    }
    if dissolve >= 1.0 {
        frame.pixels.fill([0.0; 4]);
        return Ok(());
    }
    let opacity = 1.0 - smoothstep(0.0, 1.0, dissolve as f32);
    let reach = amount * (PI * dissolve).sin() as f32;
    if reach <= 0.0 {
        for pixel in frame.pixels.iter_mut() {
            *pixel = pixel.map(|value| value * opacity);
        }
        return Ok(());
    }

    let cell = height as f32 / frequency;
    let per_pixel = 1.0 / cell;
    let step = (cell / 16.0).round().clamp(1.0, 16.0) as usize;
    let time = dissolve as f32 * CHURN;
    let grid = DisplacementGrid::build(width, height, step, |x, y| {
        [NOISE_SEED_X, NOISE_SEED_Y].map(|seed| {
            // Fractal noise rarely gets near its limits, so double it and clip.
            (fbm2_animated(x * per_pixel, y * per_pixel, time, seed, 3) * 2.0).clamp(-1.0, 1.0) * reach
        })
    });

    // Premultiplied red, green and blue move different distances; alpha covers all three.
    let spread = [1.0 + 0.5 * split, 1.0, 1.0 - 0.5 * split];
    let source = frame.pixels.to_vec();
    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        for (x, out) in row.iter_mut().enumerate() {
            let (fx, fy) = (x as f32, y as f32);
            let [dx, dy] = grid.at(fx, fy);
            let mut pixel = [0.0f32; 4];
            for (channel, factor) in spread.iter().enumerate() {
                let sample = sample_bilinear_rgba(&source, width, height, fx + dx * factor, fy + dy * factor, EdgeMode::Reflect);
                pixel[channel] = sample[channel];
                pixel[3] = pixel[3].max(sample[3]);
            }
            *out = pixel.map(|value| value * opacity);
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

    const W: usize = 64;
    const H: usize = 48;

    fn rendered(input: Vec<Pixel>, overrides: &[(&str, f64)]) -> Vec<Pixel> {
        let mut values = flat_defaults(MANIFEST, W, H);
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
        check_manifest(MANIFEST, "r_dissolve_distort", "r_dissolvedistort", FLAT_PARAMS as usize);
    }

    #[test]
    fn the_ends_are_the_layer_and_nothing() {
        let input = gradient(W, H);
        assert_eq!(bits(&input), bits(&rendered(input.clone(), &[])));
        assert!(rendered(input, &[("dissolve", 1.0)]).iter().all(|p| *p == [0.0; 4]));
    }

    #[test]
    fn a_flat_layer_only_fades() {
        let mut previous = 1.0;
        for dissolve in [0.25, 0.5, 0.75] {
            let out = rendered(solid(W, H, [0.2, 0.4, 0.6, 1.0]), &[("dissolve", dissolve)]);
            assert!((out[0][3] - previous) < -0.1);
            assert!(out.iter().all(|p| (p[3] - out[0][3]).abs() < 1e-5 && (p[2] - 0.6 * p[3]).abs() < 1e-5));
            previous = out[0][3];
        }
        assert!((rendered(solid(W, H, [1.0; 4]), &[("dissolve", 0.5)])[0][3] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn distortion_is_strongest_half_way() {
        // How far the warp moves a grey ramp, after taking the fade out.
        let warp = |dissolve: f64| {
            let warped = rendered(ramp_x(W, H), &[("dissolve", dissolve), ("chroma_split", 0.0)]);
            let faded = rendered(ramp_x(W, H), &[("dissolve", dissolve), ("distort_amount", 0.0)]);
            let total: f32 = warped.iter().zip(&faded).map(|(a, b)| (a[0] - b[0]).abs() / b[3]).sum();
            total / (W * H) as f32
        };
        assert!(warp(0.5) > 3.0 * warp(0.02), "{} vs {}", warp(0.5), warp(0.02));
    }

    #[test]
    fn chroma_split_separates_the_channels() {
        let together = rendered(ramp_x(W, H), &[("dissolve", 0.5), ("chroma_split", 0.0)]);
        assert!(together.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
        let apart = rendered(ramp_x(W, H), &[("dissolve", 0.5), ("chroma_split", 1.0)]);
        assert!(max_abs_diff(&together, &apart) > 1e-2);
        assert!(apart.iter().any(|p| (p[0] - p[2]).abs() > 1e-2));
    }

    #[test]
    fn rendering_is_deterministic() {
        let once = || rendered(gradient(W, H), &[("dissolve", 0.4), ("frequency", 17.0)]);
        assert_eq!(bits(&once()), bits(&once()));
    }
}
