//! `R_RackDefocus`: a rack-focus defocus with a shaped iris.
//!
//! 1. Highlights above `Highlight Threshold` are boosted by up to `Highlight Boost` (a white
//!    pixel is multiplied by `1 + Boost`), so out-of-focus lights bloom into bright bokeh.
//! 2. Every pixel then averages 36 taps laid out as a golden-angle Vogel disk. The disk is
//!    reshaped to the iris: each tap's radius is scaled by the polygon's radius at the tap's
//!    angle (`Circle` leaves it, `Hexagon` and `Octagon` pull the disk out to straight edges).
//!    The tap offsets are the same for every pixel, so they are worked out once per frame.
//! 3. A wide defocus runs on a half-resolution copy and is upsampled, which costs a quarter as
//!    much and cannot be told apart at that size; a narrow one runs at full resolution.
//!
//! Boosting scales the premultiplied colour (a gain on straight and premultiplied colour is the
//! same thing); the blur is linear, so it also works on the premultiplied pixels directly.

use std::f32::consts::{PI, TAU};

use aero_ruby_common::{EdgeMode, Frame, Params, Pixel, declare_effect, downsample_half, half, highlight_gain, sample_bilinear_rgba, sample_half};

const FLAT_PARAMS: i32 = 5;

/// Taps in the Vogel disk.
const TAPS: usize = 36;

/// The golden angle in radians, `π (3 - √5)`.
const GOLDEN_ANGLE: f32 = 2.399_963_2;

/// From this defocus radius, in buffer pixels, the blur runs at half resolution.
const HALF_RES_RADIUS: f32 = 8.0;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_rack_defocus",
  "name": "R_RackDefocus",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Defocuses the image through a circular, hexagonal or octagonal iris and boosts the highlights into bokeh.",
  "params": [
    {"id": "defocus_width", "name": "Defocus Width", "type": "slider", "default": 15, "min": 0, "max": 100, "sliderMax": 50, "decimals": 1},
    {"id": "iris_shape", "name": "Iris Shape", "type": "popup", "options": ["Circle", "Hexagon", "Octagon"], "default": 0},
    {"id": "highlight_boost", "name": "Highlight Boost", "type": "slider", "default": 1.5, "min": 0, "max": 5, "decimals": 2},
    {"id": "highlight_threshold", "name": "Highlight Threshold", "type": "slider", "default": 0.8, "min": 0.5, "max": 1, "decimals": 3},
    {"id": "edge_mode", "name": "Edge Mode", "type": "popup", "options": ["Clamp", "Reflect", "Wrap"], "default": 0}
  ]
}"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Iris {
    Circle,
    Hexagon,
    Octagon,
}

impl Iris {
    fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Hexagon,
            2 => Self::Octagon,
            _ => Self::Circle,
        }
    }

    fn sides(self) -> Option<f32> {
        match self {
            Self::Circle => None,
            Self::Hexagon => Some(6.0),
            Self::Octagon => Some(8.0),
        }
    }

    /// The distance from the centre to the iris edge at `angle`, for an iris of circumradius 1
    /// with a corner at angle 0.
    fn radius_at(self, angle: f32) -> f32 {
        let Some(sides) = self.sides() else {
            return 1.0;
        };
        let sector = TAU / sides;
        // The angle from the middle of the nearest straight edge.
        let from_edge_middle = angle.rem_euclid(sector) - sector * 0.5;
        (PI / sides).cos() / from_edge_middle.cos()
    }
}

/// The tap offsets of a unit iris: a Vogel disk (even in area, golden-angle spiral), pulled out
/// to the iris shape.
fn iris_offsets(iris: Iris) -> [[f32; 2]; TAPS] {
    std::array::from_fn(|i| {
        let angle = i as f32 * GOLDEN_ANGLE;
        let radius = ((i as f32 + 0.5) / TAPS as f32).sqrt() * iris.radius_at(angle);
        [radius * angle.cos(), radius * angle.sin()]
    })
}

fn boost_pixel(pixel: Pixel, threshold: f32, boost: f32) -> Pixel {
    let gain = 1.0 + boost * highlight_gain(pixel, threshold);
    [pixel[0] * gain, pixel[1] * gain, pixel[2] * gain, pixel[3]]
}

/// Averages the `TAPS` offsets (scaled by `radius`) around every pixel of `source`.
fn defocus(source: &[Pixel], width: usize, height: usize, radius: f32, offsets: &[[f32; 2]; TAPS], mode: EdgeMode) -> Vec<Pixel> {
    let inverse = 1.0 / TAPS as f32;
    let mut out = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0.0f32; 4];
            for offset in offsets {
                let tap = sample_bilinear_rgba(source, width, height, x as f32 + offset[0] * radius, y as f32 + offset[1] * radius, mode);
                for (total, value) in sum.iter_mut().zip(tap) {
                    *total += value;
                }
            }
            out.push(sum.map(|total| total * inverse));
        }
    }
    out
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let radius = params.slider_f32().max(0.0) * frame.scale as f32;
    let iris = Iris::from_index(params.popup());
    let boost = params.slider_f32().max(0.0);
    let threshold = params.slider_f32().clamp(0.0, 1.0);
    let mode = EdgeMode::from_index(params.popup());

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 || radius <= 0.0 {
        return Ok(());
    }

    let offsets = iris_offsets(iris);
    let boosted: Vec<Pixel> = frame.pixels.iter().map(|&pixel| boost_pixel(pixel, threshold, boost)).collect();

    if radius >= HALF_RES_RADIUS {
        let small = downsample_half(&boosted, width, height, |pixel| pixel);
        let (half_width, half_height) = (half(width), half(height));
        let blurred = defocus(&small, half_width, half_height, radius * 0.5, &offsets, mode);
        for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
            for (x, pixel) in row.iter_mut().enumerate() {
                *pixel = sample_half(&blurred, half_width, half_height, x, y);
            }
        }
    } else {
        frame.pixels.copy_from_slice(&defocus(&boosted, width, height, radius, &offsets, mode));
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

    /// Black and opaque with a white 10x10 square in the middle.
    fn square() -> Vec<Pixel> {
        let mut pixels = solid(W, H, [0.0, 0.0, 0.0, 1.0]);
        for y in H / 2 - 5..H / 2 + 5 {
            for x in W / 2 - 5..W / 2 + 5 {
                pixels[y * W + x] = [1.0, 1.0, 1.0, 1.0];
            }
        }
        pixels
    }

    fn rendered(input: Vec<Pixel>, overrides: &[(&str, f64)]) -> Vec<Pixel> {
        let mut pixels = input;
        run(render, &mut pixels, W, H, 0.0, &values_with(overrides));
        assert_finite(&pixels);
        pixels
    }

    fn peak(pixels: &[Pixel]) -> f32 {
        pixels.iter().map(|p| p[0]).fold(0.0, f32::max)
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_rack_defocus", "R_RackDefocus", FLAT_PARAMS as usize);
    }

    #[test]
    fn zero_width_is_the_identity() {
        let input = gradient(W, H);
        assert_eq!(bits(&input), bits(&rendered(input.clone(), &[("defocus_width", 0.0)])));
    }

    #[test]
    fn iris_taps_stay_inside_the_unit_circle_and_keep_the_polygon_corners() {
        for iris in [Iris::Circle, Iris::Hexagon, Iris::Octagon] {
            assert!(iris_offsets(iris).iter().all(|o| (o[0] * o[0] + o[1] * o[1]).sqrt() <= 1.0 + 1e-5), "{iris:?}");
        }
        // A hexagon is wider at a corner than the middle of an edge, and a circle is not.
        let hex = Iris::Hexagon;
        assert!(hex.radius_at(0.0) > hex.radius_at(PI / 6.0 + 1e-4) + 0.1);
        assert_eq!(Iris::Circle.radius_at(1.234), 1.0);
    }

    #[test]
    fn flat_colour_stays_flat_in_both_blur_paths_and_every_edge_mode() {
        for width in [4.0, 30.0] {
            for edge_mode in [0.0, 1.0, 2.0] {
                let pixels = rendered(solid(W, H, [0.3, 0.4, 0.5, 0.8]), &[("defocus_width", width), ("edge_mode", edge_mode)]);
                let flat = pixels.iter().all(|p| p.iter().zip([0.3, 0.4, 0.5, 0.8]).all(|(a, b)| (a - b).abs() < 1e-5));
                assert!(flat, "width {width}, edge mode {edge_mode}");
            }
        }
    }

    #[test]
    fn defocus_spreads_a_highlight_out_to_the_iris_and_no_further() {
        let out = rendered(square(), &[("defocus_width", 6.0), ("highlight_boost", 0.0)]);
        let row = (H / 2) * W;
        assert!(out[row + W / 2 + 7][0] > 1e-3, "light spills just past the square (5 px) within the radius");
        assert_eq!(out[row + W / 2 + 20][0], 0.0, "and not beyond edge + radius");
        assert!(peak(&out) < 1.0, "the peak is lower than the original white");
    }

    #[test]
    fn highlight_boost_brightens_only_the_highlights() {
        let plain = peak(&rendered(square(), &[("defocus_width", 6.0), ("highlight_boost", 0.0)]));
        let boosted = peak(&rendered(square(), &[("defocus_width", 6.0), ("highlight_boost", 3.0)]));
        assert!(boosted > plain * 2.0, "{boosted} vs {plain}");

        // Nothing here passes the threshold, so the boost changes nothing.
        let dim = |boost: f64| rendered(solid(W, H, [0.4, 0.4, 0.4, 1.0]), &[("defocus_width", 6.0), ("highlight_boost", boost)]);
        assert_eq!(bits(&dim(0.0)), bits(&dim(4.0)));
    }

    #[test]
    fn the_iris_shape_changes_the_bokeh() {
        let shaped = |iris: f64| rendered(square(), &[("defocus_width", 12.0), ("iris_shape", iris)]);
        let (circle, hexagon, octagon) = (shaped(0.0), shaped(1.0), shaped(2.0));
        assert!(max_abs_diff(&circle, &hexagon) > 1e-3);
        assert!(max_abs_diff(&hexagon, &octagon) > 1e-3);
    }

    #[test]
    fn rendering_is_deterministic() {
        let render_once = || rendered(gradient(W, H), &[("defocus_width", 20.0), ("iris_shape", 1.0)]);
        assert_eq!(bits(&render_once()), bits(&render_once()));
    }
}
