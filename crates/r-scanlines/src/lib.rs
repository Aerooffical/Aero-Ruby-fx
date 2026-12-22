//! `R_ScanLines`: CRT-style scan lines. The layer is modulated by a periodic wave measured across
//! the lines: `Frequency` lines per frame height, turned by `Angle` (0 is horizontal rows) and
//! moved by `Phase` (in lines). `Sharpness` squares the wave up from a soft sine-like swell to
//! hard-edged bars, and `Contrast` is how dark the gaps between lines get.
//!
//! `RGB Subpixel` adds a horizontal red/green/blue stripe mask: pixel `x` keeps only the channel
//! `x mod 3` at full strength and dims the other two by `RGB Subpixel`.
//!
//! Both are gains on the colour, so they act on the premultiplied channels directly and alpha is
//! untouched. The wave comes from a sine table indexed by a phase that advances by one
//! multiply-add per pixel, so there is no trigonometry in the pixel loop.

use aero_ruby_common::{Frame, Params, SinTable, declare_effect, smoothstep};

const FLAT_PARAMS: i32 = 6;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_scanlines",
  "name": "R_ScanLines",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Darkens the gaps between evenly spaced scan lines, optionally with a red, green and blue subpixel stripe mask.",
  "params": [
    {"id": "frequency", "name": "Frequency", "type": "slider", "default": 60, "min": 1, "max": 200, "decimals": 1},
    {"id": "sharpness", "name": "Sharpness", "type": "slider", "default": 0.5, "min": 0, "max": 1, "decimals": 2},
    {"id": "contrast", "name": "Contrast", "type": "slider", "default": 0.5, "min": 0, "max": 1, "decimals": 2},
    {"id": "angle", "name": "Angle", "type": "angle", "default": 0},
    {"id": "phase", "name": "Phase", "type": "slider", "default": 0, "min": -1000, "max": 1000, "sliderMin": 0, "sliderMax": 1, "decimals": 3},
    {"id": "rgb_subpixel", "name": "RGB Subpixel", "type": "slider", "default": 0, "min": 0, "max": 1, "decimals": 2}
  ]
}"#;

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let frequency = params.slider_f32().max(0.0);
    let sharpness = params.slider_f32().clamp(0.0, 1.0);
    let contrast = params.slider_f32().clamp(0.0, 1.0);
    let angle = params.angle() as f32;
    let phase = params.slider_f32();
    let subpixel = params.slider_f32().clamp(0.0, 1.0);

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 || (contrast == 0.0 && subpixel == 0.0) {
        return Ok(());
    }

    // Lines are counted across the frame height. The coordinate across the lines is
    // `(y cos - x sin) / height`; its phase is one multiply-add per pixel.
    let (sin, cos) = angle.to_radians().sin_cos();
    let height_f = height as f32;
    let (turns_per_x, turns_per_y) = (-sin / height_f * frequency, cos / height_f * frequency);
    let (center_x, center_y) = frame.center();
    // Half-width of the bright/dark transition, in cosine units: wide for a soft wave, narrow for hard bars.
    let softness = 1.0 - 0.98 * sharpness;
    let dim = 1.0 - subpixel;
    let table = SinTable::new();

    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        let row_turns = phase + (y as f32 - center_y) * turns_per_y - center_x * turns_per_x;
        let mut stripe = 0;
        for (x, pixel) in row.iter_mut().enumerate() {
            let wave = smoothstep(-softness, softness, table.cos_turns(row_turns + x as f32 * turns_per_x));
            let line = 1.0 - contrast * (1.0 - wave);
            for (channel, value) in pixel.iter_mut().take(3).enumerate() {
                *value *= if channel == stripe { line } else { line * dim };
            }
            stripe = (stripe + 1) % 3;
        }
    }
    Ok(())
}

declare_effect! { manifest: MANIFEST, params: FLAT_PARAMS, render: render }

#[cfg(test)]
mod tests {
    use super::*;
    use aero_ruby_common::Pixel;
    use aero_ruby_common::testing::{assert_finite, bits, check_manifest, flat_defaults, flat_index, gradient, max_abs_diff, run, solid};

    const W: usize = 48;
    const H: usize = 48;

    fn values_with(overrides: &[(&str, f64)]) -> Vec<f64> {
        let mut values = flat_defaults(MANIFEST, W, H);
        for (id, value) in overrides {
            values[flat_index(MANIFEST, id)] = *value;
        }
        values
    }

    fn white() -> Vec<Pixel> {
        solid(W, H, [1.0, 1.0, 1.0, 1.0])
    }

    fn rendered(input: Vec<Pixel>, overrides: &[(&str, f64)]) -> Vec<Pixel> {
        let mut pixels = input;
        run(render, &mut pixels, W, H, 0.0, &values_with(overrides));
        assert_finite(&pixels);
        pixels
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_scanlines", "R_ScanLines", FLAT_PARAMS as usize);
    }

    #[test]
    fn no_contrast_and_no_subpixel_mask_is_the_identity() {
        let input = gradient(W, H);
        let output = rendered(input.clone(), &[("contrast", 0.0), ("rgb_subpixel", 0.0)]);
        assert_eq!(bits(&input), bits(&output));
    }

    #[test]
    fn horizontal_lines_vary_down_the_frame_and_repeat_every_period() {
        // 4 lines over 48 rows: a period of 12 rows.
        let out = rendered(white(), &[("frequency", 4.0), ("sharpness", 1.0), ("contrast", 1.0), ("angle", 0.0)]);
        let at = |x: usize, y: usize| out[y * W + x][0];
        assert!(out.chunks_exact(W).all(|row| row.iter().all(|p| *p == row[0])), "angle 0: constant along a row");
        assert!(at(0, 24) > 0.99, "a line crest is fully bright");
        assert!(at(0, 18) < 0.01, "half a period away it is dark");
        for y in 0..H - 12 {
            assert!((at(0, y) - at(0, y + 12)).abs() < 1e-4, "row {y}");
        }
    }

    #[test]
    fn turning_the_angle_turns_the_lines() {
        let out = rendered(white(), &[("frequency", 4.0), ("sharpness", 1.0), ("contrast", 1.0), ("angle", 90.0)]);
        let first_row = &out[..W];
        assert!(out.chunks_exact(W).all(|row| row == first_row), "angle 90: constant down a column");
        assert!(first_row.iter().any(|p| p[0] > 0.99) && first_row.iter().any(|p| p[0] < 0.01));
    }

    #[test]
    fn sharpness_squares_the_wave_and_phase_moves_it() {
        let soft_steps = |sharpness: f64| {
            let out = rendered(white(), &[("frequency", 4.0), ("sharpness", sharpness), ("contrast", 1.0)]);
            out.chunks_exact(W).filter(|row| row[0][0] > 0.1 && row[0][0] < 0.9).count()
        };
        assert!(soft_steps(0.0) > soft_steps(1.0));

        let base = rendered(white(), &[("frequency", 4.0), ("contrast", 1.0)]);
        assert!(max_abs_diff(&base, &rendered(white(), &[("frequency", 4.0), ("contrast", 1.0), ("phase", 0.5)])) > 0.1);
        assert!(max_abs_diff(&base, &rendered(white(), &[("frequency", 4.0), ("contrast", 1.0), ("phase", 1.0)])) < 1e-3);
    }

    #[test]
    fn contrast_sets_how_dark_the_gaps_get() {
        let darkest = |contrast: f64| rendered(white(), &[("frequency", 4.0), ("sharpness", 1.0), ("contrast", contrast)]).iter().map(|p| p[0]).fold(1.0, f32::min);
        assert!((darkest(0.4) - 0.6).abs() < 1e-3);
        assert!(darkest(1.0) < 0.01);
    }

    #[test]
    fn subpixel_mask_keeps_one_channel_per_pixel_and_alpha_is_untouched() {
        let out = rendered(white(), &[("contrast", 0.0), ("rgb_subpixel", 1.0)]);
        assert_eq!(out[0], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(out[1], [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(out[2], [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(out[3], [1.0, 0.0, 0.0, 1.0], "the pattern repeats every three pixels");

        let input = gradient(W, H);
        let darkened = rendered(input.clone(), &[("contrast", 1.0)]);
        assert!(input.iter().zip(&darkened).all(|(a, b)| a[3] == b[3]));
    }
}
