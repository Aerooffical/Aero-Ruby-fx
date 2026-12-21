//! `R_BlurChroma`: a blur whose radius differs per colour channel. Each of red, green and blue is
//! blurred on its own with a separable box blur (two passes along each axis, which makes a
//! triangular kernel), so a bright edge grows coloured fringes where the radii differ.
//!
//! Blurring is linear, so it works on the premultiplied channels directly. Each channel's
//! coverage is blurred with that channel's radius too, and the output alpha is the largest of the
//! three, which keeps every premultiplied channel at or below alpha: a translucent edge never
//! turns brighter than it is opaque.

use aero_ruby_common::{EdgeMode, Frame, Params, box_blur_plane, declare_effect};

const FLAT_PARAMS: i32 = 4;

/// Box passes per axis: two make a triangular kernel, a cheap stand-in for a Gaussian.
const PASSES: usize = 2;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_blur_chroma",
  "name": "R_BlurChroma",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Blurs the red, green and blue channels by different amounts, leaving coloured fringes on edges.",
  "params": [
    {"id": "red_blur", "name": "Red Blur", "type": "slider", "default": 12, "min": 0, "max": 100, "sliderMax": 50, "decimals": 1},
    {"id": "green_blur", "name": "Green Blur", "type": "slider", "default": 6, "min": 0, "max": 100, "sliderMax": 50, "decimals": 1},
    {"id": "blue_blur", "name": "Blue Blur", "type": "slider", "default": 0, "min": 0, "max": 100, "sliderMax": 50, "decimals": 1},
    {"id": "edge_mode", "name": "Edge Mode", "type": "popup", "options": ["Clamp", "Reflect", "Wrap"], "default": 0}
  ]
}"#;

/// The box half-width, in buffer pixels, for a blur given in layer pixels.
fn radius(blur: f32, scale: f32) -> usize {
    (blur.max(0.0) * scale).round() as usize
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let blurs = [params.slider_f32(), params.slider_f32(), params.slider_f32()];
    let mode = EdgeMode::from_index(params.popup());

    let (width, height) = (frame.width, frame.height);
    let scale = frame.scale as f32;
    let radii = blurs.map(|blur| radius(blur, scale));
    if width == 0 || height == 0 || radii.iter().all(|&r| r == 0) {
        return Ok(());
    }

    let opaque = frame.pixels.iter().all(|p| p[3] >= 1.0);
    let alpha: Vec<f32> = frame.pixels.iter().map(|p| p[3]).collect();
    // The coverage each channel sees; the output alpha is the widest of them.
    let mut coverage = alpha.clone();
    let mut planes: [Vec<f32>; 3] = std::array::from_fn(|channel| frame.pixels.iter().map(|p| p[channel]).collect());

    for (plane, &r) in planes.iter_mut().zip(&radii) {
        box_blur_plane(plane, width, height, r, r, PASSES, mode);
        if !opaque {
            let mut blurred = alpha.clone();
            box_blur_plane(&mut blurred, width, height, r, r, PASSES, mode);
            for (widest, value) in coverage.iter_mut().zip(blurred) {
                *widest = widest.max(value);
            }
        }
    }
    // With a zero radius a channel keeps its own coverage, which the maximum above already includes.
    for (i, pixel) in frame.pixels.iter_mut().enumerate() {
        *pixel = [planes[0][i], planes[1][i], planes[2][i], if opaque { 1.0 } else { coverage[i] }];
    }
    Ok(())
}

declare_effect! { manifest: MANIFEST, params: FLAT_PARAMS, render: render }

#[cfg(test)]
mod tests {
    use super::*;
    use aero_ruby_common::Pixel;
    use aero_ruby_common::testing::{assert_finite, bits, check_manifest, flat_defaults, flat_index, gradient, run, solid};

    const W: usize = 40;
    const H: usize = 30;

    fn values_with(overrides: &[(&str, f64)]) -> Vec<f64> {
        let mut values = flat_defaults(MANIFEST, W, H);
        for (id, value) in overrides {
            values[flat_index(MANIFEST, id)] = *value;
        }
        values
    }

    /// Black, opaque, with one white pixel in the middle.
    fn impulse() -> Vec<Pixel> {
        let mut pixels = solid(W, H, [0.0, 0.0, 0.0, 1.0]);
        pixels[(H / 2) * W + W / 2] = [1.0, 1.0, 1.0, 1.0];
        pixels
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_blur_chroma", "R_BlurChroma", FLAT_PARAMS as usize);
    }

    #[test]
    fn zero_radii_are_the_identity() {
        let input = gradient(W, H);
        let mut output = input.clone();
        run(render, &mut output, W, H, 0.0, &values_with(&[("red_blur", 0.0), ("green_blur", 0.0), ("blue_blur", 0.0)]));
        assert_eq!(bits(&input), bits(&output));
    }

    #[test]
    fn each_channel_is_blurred_on_its_own() {
        let input = impulse();
        let mut output = input.clone();
        run(render, &mut output, W, H, 0.0, &values_with(&[("red_blur", 3.0), ("green_blur", 0.0), ("blue_blur", 0.0)]));
        let beside = (H / 2) * W + W / 2 + 2;
        assert!(output[beside][0] > 0.0, "red spreads to the neighbours");
        assert_eq!(output[beside][1], 0.0);
        assert_eq!(output[beside][2], 0.0);
        let green_and_blue_untouched = input.iter().zip(&output).all(|(a, b)| a[1] == b[1] && a[2] == b[2] && a[3] == b[3]);
        assert!(green_and_blue_untouched);
    }

    #[test]
    fn a_wider_radius_spreads_the_same_light_thinner() {
        let peak = |blur: f64| {
            let mut pixels = impulse();
            run(render, &mut pixels, W, H, 0.0, &values_with(&[("red_blur", blur), ("green_blur", 0.0), ("blue_blur", 0.0)]));
            pixels.iter().map(|p| p[0]).fold(0.0, f32::max)
        };
        assert!(peak(2.0) > peak(5.0));
        assert!(peak(5.0) < 1.0);
    }

    #[test]
    fn wrapping_blur_conserves_the_light() {
        let total = |pixels: &[Pixel]| pixels.iter().map(|p| f64::from(p[0])).sum::<f64>();
        let mut pixels = impulse();
        let before = total(&pixels);
        run(render, &mut pixels, W, H, 0.0, &values_with(&[("red_blur", 4.0), ("edge_mode", 2.0)]));
        assert!((total(&pixels) - before).abs() < 1e-3, "{} vs {before}", total(&pixels));
    }

    #[test]
    fn translucent_edges_never_exceed_their_alpha() {
        let mut pixels = gradient(W, H);
        run(render, &mut pixels, W, H, 0.0, &values_with(&[("red_blur", 9.0), ("green_blur", 3.0), ("blue_blur", 0.0)]));
        assert_finite(&pixels);
        assert!(pixels.iter().all(|p| p[..3].iter().all(|&c| c <= p[3] + 1e-5)), "premultiplied colour stays within alpha");
    }

    #[test]
    fn flat_images_stay_flat_in_every_edge_mode() {
        for edge_mode in [0.0, 1.0, 2.0] {
            let mut pixels = solid(W, H, [0.3, 0.4, 0.5, 0.8]);
            run(render, &mut pixels, W, H, 0.0, &values_with(&[("edge_mode", edge_mode)]));
            assert!(pixels.iter().all(|p| p.iter().zip([0.3, 0.4, 0.5, 0.8]).all(|(a, b)| (a - b).abs() < 1e-5)));
        }
    }
}
