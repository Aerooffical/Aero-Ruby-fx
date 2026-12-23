//! `r_scanlines`: periodic dark lines, like a CRT or a video monitor.
//!
//! `Frequency` is the number of lines across the frame height, so the look does not depend on the
//! resolution. The lines run horizontally at `Angle` 0 and turn clockwise with it; `Phase` slides
//! them by that many line periods. `Sharpness` goes from a soft cosine to a near square wave and
//! `Contrast` is how dark the gaps get. `RGB Subpixel` adds a mask of one-pixel-wide vertical
//! red, green and blue stripes.
//!
//! Every gain is at most 1 and applies to colour only, which is the same on premultiplied and
//! straight pixels, so no divide by alpha is needed.

use aero_ruby_common::{Frame, Params, SinTable, declare_effect};

const FLAT_PARAMS: i32 = 6;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_scanlines",
  "name": "r_scanlines",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Draws soft or hard scan lines at any angle, with an optional RGB subpixel mask.",
  "params": [
    {"id": "frequency", "name": "Frequency", "type": "slider", "default": 80, "min": 1, "max": 200, "decimals": 1},
    {"id": "sharpness", "name": "Sharpness", "type": "slider", "default": 0.5, "min": 0, "max": 1, "decimals": 2},
    {"id": "contrast", "name": "Contrast", "type": "slider", "default": 0.5, "min": 0, "max": 1, "decimals": 2},
    {"id": "angle", "name": "Angle", "type": "angle", "default": 0},
    {"id": "phase", "name": "Phase", "type": "slider", "default": 0, "min": -10000, "max": 10000, "sliderMin": -1, "sliderMax": 1, "decimals": 3},
    {"id": "rgb_subpixel", "name": "RGB Subpixel", "type": "slider", "default": 0, "min": 0, "max": 1, "decimals": 2}
  ]
}"#;

/// The line profile: 1 on a line, `1 - contrast` in a gap. `wave` is a cosine in `[-1, 1]` and
/// `steepness` (1 or more) squares it off.
fn line_gain(wave: f32, steepness: f32, contrast: f32) -> f32 {
    let lit = (0.5 + 0.5 * wave * steepness).clamp(0.0, 1.0);
    1.0 - contrast * (1.0 - lit)
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let frequency = params.slider_f32().clamp(1.0, 200.0);
    let sharpness = params.slider_f32().clamp(0.0, 1.0);
    let contrast = params.slider_f32().clamp(0.0, 1.0);
    let angle = params.angle() as f32;
    let phase = params.slider();
    let subpixel = params.slider_f32().clamp(0.0, 1.0);

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 || (contrast == 0.0 && subpixel == 0.0) {
        return Ok(());
    }

    let table = SinTable::new();
    let (sin, cos) = angle.to_radians().sin_cos();
    let cycles_per_pixel = frequency / height as f32;
    let steepness = 1.0 / (1.0 - 0.98 * sharpness);
    // Only the fraction of the phase matters; taking it in f64 keeps large values exact.
    let phase = (phase - phase.floor()) as f32;
    let (center_x, center_y) = frame.center();
    let inverse_scale = 1.0 / frame.scale.max(1e-3);

    // The stripe each column belongs to, counted in layer pixels.
    let stripes: Vec<usize> = (0..width).map(|x| ((x as f64 + 0.5) * inverse_scale) as usize % 3).collect();

    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        // Distance across the lines; at angle 0 this is `y + 0.5`, the centre of the pixel row.
        let row_distance = (y as f32 - center_y) * cos + height as f32 * 0.5;
        for (x, (pixel, &stripe)) in row.iter_mut().zip(&stripes).enumerate() {
            let distance = row_distance - (x as f32 - center_x) * sin;
            let wave = table.cos_turns(distance * cycles_per_pixel + phase);
            let gain = line_gain(wave, steepness, contrast);
            for (channel, value) in pixel.iter_mut().take(3).enumerate() {
                let mask = if channel == stripe { 1.0 } else { 1.0 - subpixel };
                *value *= gain * mask;
            }
        }
    }
    Ok(())
}

declare_effect! { manifest: MANIFEST, params: FLAT_PARAMS, render: render }

#[cfg(test)]
mod tests {
    use super::*;
    use aero_ruby_common::Pixel;
    use aero_ruby_common::testing::{assert_finite, bits, check_manifest, flat_defaults, flat_index, gradient, run, solid};

    const W: usize = 48;
    const H: usize = 32;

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

    fn white() -> Vec<Pixel> {
        solid(W, H, [1.0; 4])
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_scanlines", "r_scanlines", FLAT_PARAMS as usize);
    }

    #[test]
    fn no_contrast_and_no_mask_is_the_identity() {
        let input = gradient(W, H);
        assert_eq!(bits(&input), bits(&rendered(input.clone(), &[("contrast", 0.0)])));
    }

    #[test]
    fn lines_follow_the_angle() {
        let level = rendered(white(), &[("frequency", 4.0)]);
        assert!(level.chunks_exact(W).all(|row| row.iter().all(|p| (p[0] - row[0][0]).abs() < 1e-4)));
        assert!((level[0][0] - level[4 * W][0]).abs() > 0.2);

        let upright = rendered(white(), &[("frequency", 4.0), ("angle", 90.0)]);
        for x in 0..W {
            assert!((upright[x][0] - upright[(H - 1) * W + x][0]).abs() < 1e-3);
        }
    }

    #[test]
    fn frequency_sets_the_period_and_contrast_the_depth() {
        // 4 lines over 32 rows: a period of 8 rows.
        let out = rendered(white(), &[("frequency", 4.0), ("contrast", 0.6), ("sharpness", 1.0)]);
        for y in 0..H - 8 {
            assert!((out[y * W][0] - out[(y + 8) * W][0]).abs() < 1e-3);
        }
        let darkest = out.iter().map(|p| p[0]).fold(1.0, f32::min);
        assert!((darkest - 0.4).abs() < 1e-3, "{darkest}");
        assert!(out.iter().all(|p| p[3] == 1.0));
    }

    #[test]
    fn the_subpixel_mask_keeps_one_channel_per_column() {
        let out = rendered(white(), &[("contrast", 0.0), ("rgb_subpixel", 1.0)]);
        for (x, pixel) in out.iter().take(6).enumerate() {
            for (channel, &value) in pixel.iter().take(3).enumerate() {
                assert_eq!(value, if channel == x % 3 { 1.0 } else { 0.0 });
            }
        }
    }

    #[test]
    fn rendering_is_deterministic() {
        let once = || rendered(gradient(W, H), &[("angle", 33.0), ("rgb_subpixel", 0.5), ("phase", 0.3)]);
        assert_eq!(bits(&once()), bits(&once()));
    }
}
