//! `r_halftone`: print-style dot screens.
//!
//! The frame is covered by a rotated grid of cells `Dot Size` pixels wide. Each cell draws a round
//! dot whose area follows the image around the cell centre (read from a box-blurred copy, so fine
//! detail does not alias). Dots grow past the cell edge toward full coverage, so every pixel looks
//! at its four nearest cells.
//!
//! * `Monochrome`: black dots on white, sized by darkness (`1 - luma`), at `Angle`.
//! * `CMYK`: cyan, magenta, yellow and black inks on white, at `Angle + 15`, `+ 30`, `+ 45` and
//!   `+ 0` degrees.
//! * `RGB`: red, green and blue light dots on black, at `Angle + 0`, `+ 30` and `+ 60` degrees.
//!
//! The work is done on straight colour; the result keeps each pixel's own alpha.

use aero_ruby_common::{
    EdgeMode, Frame, Params, Pixel, box_blur_pixels, declare_effect, luma, premultiply, sample_bilinear_rgba, smoothstep, unpremultiply,
};

const FLAT_PARAMS: i32 = 4;

/// The radius, in cells, of a full-coverage dot: just over half a cell's diagonal.
const FULL_RADIUS: f32 = 0.7075;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_halftone",
  "name": "r_halftone",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Turns the image into monochrome, CMYK or RGB halftone dot screens.",
  "params": [
    {"id": "dot_size", "name": "Dot Size", "type": "slider", "default": 8, "min": 2, "max": 64, "decimals": 1},
    {"id": "angle", "name": "Angle", "type": "angle", "default": 45},
    {"id": "color_mode", "name": "Color Mode", "type": "popup", "options": ["Monochrome", "CMYK", "RGB"], "default": 0},
    {"id": "softness", "name": "Softness", "type": "slider", "default": 0.2, "min": 0, "max": 1, "decimals": 2}
  ]
}"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColorMode {
    Monochrome,
    Cmyk,
    Rgb,
}

impl ColorMode {
    fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Cmyk,
            2 => Self::Rgb,
            _ => Self::Monochrome,
        }
    }
}

/// The dot radius (in cells) that covers `coverage` of the cell: exact until neighbouring dots
/// touch (`pi / 4`), then ramping up to a solid fill.
fn dot_radius(coverage: f32) -> f32 {
    const TOUCHING: f32 = std::f32::consts::FRAC_PI_4;
    if coverage <= TOUCHING {
        (coverage.max(0.0) / std::f32::consts::PI).sqrt()
    } else {
        0.5 + (coverage.min(1.0) - TOUCHING) / (1.0 - TOUCHING) * (FULL_RADIUS - 0.5)
    }
}

/// How inked a point `distance` cells from the centre of a dot is, with an edge `edge` cells wide.
fn dot_ink(coverage: f32, distance: f32, edge: f32) -> f32 {
    if coverage <= 1e-4 {
        return 0.0;
    }
    let radius = dot_radius(coverage);
    // The soft edge closes up for empty and solid cells, so those stay exactly empty and solid.
    let half_edge = (edge * 0.5).min(radius).min(FULL_RADIUS - radius).max(0.0);
    smoothstep(-half_edge, half_edge, radius - distance)
}

struct Screens<'a> {
    source: &'a [Pixel],
    width: usize,
    height: usize,
    center: (f32, f32),
    cell: f32,
    edge: f32,
}

impl Screens<'_> {
    /// The ink at pixel (`x`, `y`) of one screen. `rotation` is the screen's (sin, cos) and
    /// `coverage` turns the straight colour under a cell into how full its dot is.
    fn ink(&self, x: f32, y: f32, rotation: (f32, f32), coverage: impl Fn([f32; 3]) -> f32) -> f32 {
        let (sin, cos) = rotation;
        let (dx, dy) = (x - self.center.0, y - self.center.1);
        let u = (dx * cos + dy * sin) / self.cell;
        let v = (dy * cos - dx * sin) / self.cell;
        // The first of the two cell centres that straddle this point on each axis.
        let (first_u, first_v) = ((u - 0.5).floor() + 0.5, (v - 0.5).floor() + 0.5);

        let mut ink: f32 = 0.0;
        for cell_v in [first_v, first_v + 1.0] {
            for cell_u in [first_u, first_u + 1.0] {
                let distance = ((u - cell_u) * (u - cell_u) + (v - cell_v) * (v - cell_v)).sqrt();
                if distance > FULL_RADIUS + self.edge * 0.5 {
                    continue;
                }
                let sample_x = self.center.0 + (cell_u * cos - cell_v * sin) * self.cell;
                let sample_y = self.center.1 + (cell_u * sin + cell_v * cos) * self.cell;
                let sample = sample_bilinear_rgba(self.source, self.width, self.height, sample_x, sample_y, EdgeMode::Clamp);
                let fill = unpremultiply(sample).map_or(0.0, |rgb| coverage(rgb.map(|c| c.clamp(0.0, 1.0))));
                ink = ink.max(dot_ink(fill, distance, self.edge));
            }
        }
        ink
    }
}

/// How much black ink a straight colour needs.
fn black(rgb: [f32; 3]) -> f32 {
    1.0 - rgb[0].max(rgb[1]).max(rgb[2])
}

/// How much of the ink that absorbs `channel` is needed once black has been taken out.
fn process_ink(rgb: [f32; 3], channel: usize) -> f32 {
    let key = black(rgb);
    let remaining = 1.0 - key;
    if remaining <= 1e-4 {
        return 0.0;
    }
    ((remaining - rgb[channel]) / remaining).clamp(0.0, 1.0)
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let dot_size = params.slider_f32().clamp(2.0, 64.0);
    let angle = params.angle() as f32;
    let mode = ColorMode::from_index(params.popup());
    let softness = params.slider_f32().clamp(0.0, 1.0);

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 {
        return Ok(());
    }
    let cell = (dot_size * frame.scale as f32).max(1.0);
    let radius = (cell * 0.35).round() as usize;
    let mut source = frame.pixels.to_vec();
    box_blur_pixels(&mut source, width, height, radius, radius, 1, EdgeMode::Clamp);

    let screens = Screens {
        source: &source,
        width,
        height,
        center: frame.center(),
        cell,
        edge: 1.0 / cell + softness * 0.5,
    };
    let rotation = |offset: f32| (angle + offset).to_radians().sin_cos();
    let (base, plus15, plus30) = (rotation(0.0), rotation(15.0), rotation(30.0));
    let (plus45, plus60) = (rotation(45.0), rotation(60.0));

    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        let fy = y as f32;
        for (x, pixel) in row.iter_mut().enumerate() {
            let fx = x as f32;
            let alpha = pixel[3];
            if alpha <= 0.0 {
                continue;
            }
            let rgb = match mode {
                ColorMode::Monochrome => {
                    let paper = 1.0 - screens.ink(fx, fy, base, |c| 1.0 - luma(c));
                    [paper; 3]
                }
                ColorMode::Cmyk => {
                    let key = screens.ink(fx, fy, base, black);
                    let cyan = screens.ink(fx, fy, plus15, |c| process_ink(c, 0));
                    let magenta = screens.ink(fx, fy, plus30, |c| process_ink(c, 1));
                    let yellow = screens.ink(fx, fy, plus45, |c| process_ink(c, 2));
                    [(1.0 - cyan) * (1.0 - key), (1.0 - magenta) * (1.0 - key), (1.0 - yellow) * (1.0 - key)]
                }
                ColorMode::Rgb => [
                    screens.ink(fx, fy, base, |c| c[0]),
                    screens.ink(fx, fy, plus30, |c| c[1]),
                    screens.ink(fx, fy, plus60, |c| c[2]),
                ],
            };
            *pixel = premultiply(rgb, alpha);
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
        check_manifest(MANIFEST, "r_halftone", "r_halftone", FLAT_PARAMS as usize);
    }

    #[test]
    fn black_and_white_stay_solid_in_every_mode() {
        for mode in [0.0, 1.0, 2.0] {
            for level in [0.0, 1.0] {
                let input = solid(W, H, [level, level, level, 1.0]);
                let out = rendered(input.clone(), &[("color_mode", mode)]);
                assert!(max_abs_diff(&input, &out) < 1e-4, "mode {mode}, level {level}");
            }
        }
    }

    #[test]
    fn primaries_survive_the_colour_screens() {
        for mode in [1.0, 2.0] {
            let input = solid(W, H, [1.0, 0.0, 0.0, 1.0]);
            let out = rendered(input.clone(), &[("color_mode", mode)]);
            assert!(max_abs_diff(&input, &out) < 1e-4, "mode {mode}");
        }
    }

    #[test]
    fn monochrome_makes_dots_that_keep_the_overall_tone() {
        let out = rendered(solid(W, H, [0.5, 0.5, 0.5, 1.0]), &[("softness", 0.0)]);
        assert!(out.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
        assert!(out.iter().any(|p| p[0] < 0.05) && out.iter().any(|p| p[0] > 0.95), "ink and paper");
        let mean = out.iter().map(|p| p[0]).sum::<f32>() / out.len() as f32;
        assert!((mean - 0.5).abs() < 0.08, "mean {mean}");
    }

    #[test]
    fn alpha_is_kept_and_size_angle_and_softness_matter() {
        let input = gradient(W, H);
        let base = rendered(input.clone(), &[]);
        assert!(input.iter().zip(&base).all(|(a, b)| a[3] == b[3]));
        for change in [("dot_size", 16.0), ("angle", 10.0), ("softness", 1.0)] {
            assert!(max_abs_diff(&base, &rendered(input.clone(), &[change])) > 1e-2, "{}", change.0);
        }
    }

    #[test]
    fn rendering_is_deterministic() {
        let once = || rendered(gradient(W, H), &[("color_mode", 1.0)]);
        assert_eq!(bits(&once()), bits(&once()));
    }
}
