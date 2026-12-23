//! `r_embossshiny`: treats the image as a raised surface and lights it.
//!
//! The height of a pixel is its luma times its alpha, so bright areas stand up and the edge of
//! the layer gets a bevel. `Bumps Smooth` box-blurs that height map (three passes, close to a
//! Gaussian). A Sobel filter gives the slopes, and so a normal per pixel, which is lit by one
//! distant light:
//!
//! * `Light Angle` is where the light comes from, clockwise from the top; `Elevation` is how high
//!   it stands above the surface (90 is straight on).
//! * `Ambient` is the share of the colour that shows without the light; the rest follows the
//!   diffuse (Lambert) term.
//! * The Phong highlight is white. `Shininess` is its strength and `Highlight Size` its spread.
//!
//! `Ambient` 1 with `Shininess` 0 leaves the image as it was. Colour work is done on straight
//! RGB; alpha is kept.

use aero_ruby_common::{EdgeMode, Frame, Params, Pixel, box_blur_plane, declare_effect, luma, premultiply, unpremultiply};

const FLAT_PARAMS: i32 = 6;

/// Box passes over the height map.
const SMOOTH_PASSES: usize = 3;

/// How tall the relief is, in layer pixels, per pixel of smoothing plus one.
const BUMP_DEPTH: f32 = 2.0;

/// A Sobel kernel adds up to this many pixel differences.
const SOBEL_WEIGHT: f32 = 8.0;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_emboss_shiny",
  "name": "r_embossshiny",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Raises the bright parts of the image into a lit relief with a glossy highlight.",
  "params": [
    {"id": "bumps_smooth", "name": "Bumps Smooth", "type": "slider", "default": 3, "min": 0, "max": 50, "sliderMax": 20, "decimals": 1},
    {"id": "highlight_size", "name": "Highlight Size", "type": "slider", "default": 0.35, "min": 0, "max": 1, "decimals": 2},
    {"id": "light_angle", "name": "Light Angle", "type": "angle", "default": -45},
    {"id": "elevation", "name": "Elevation", "type": "slider", "default": 45, "min": 0, "max": 90, "decimals": 1},
    {"id": "shininess", "name": "Shininess", "type": "slider", "default": 1, "min": 0, "max": 4, "decimals": 2},
    {"id": "ambient", "name": "Ambient", "type": "slider", "default": 0.5, "min": 0, "max": 1, "decimals": 2}
  ]
}"#;

fn surface_height(pixel: Pixel) -> f32 {
    unpremultiply(pixel).map_or(0.0, |rgb| luma(rgb).clamp(0.0, 1.0) * pixel[3])
}

struct Lighting {
    /// Unit vector toward the light: x right, y down, z out of the screen.
    light: [f32; 3],
    exponent: f32,
    shininess: f32,
    ambient: f32,
}

impl Lighting {
    /// The colour gain and the added highlight for a surface with these slopes.
    fn shade(&self, slope_x: f32, slope_y: f32) -> (f32, f32) {
        let inverse = 1.0 / (slope_x * slope_x + slope_y * slope_y + 1.0).sqrt();
        let normal = [-slope_x * inverse, -slope_y * inverse, inverse];
        let diffuse = (normal[0] * self.light[0] + normal[1] * self.light[1] + normal[2] * self.light[2]).max(0.0);
        // Phong: the light mirrored about the normal, seen by a viewer straight ahead.
        let highlight = if diffuse > 0.0 {
            let mirrored = (2.0 * diffuse * normal[2] - self.light[2]).max(0.0);
            self.shininess * mirrored.powf(self.exponent)
        } else {
            0.0
        };
        (self.ambient + (1.0 - self.ambient) * diffuse, highlight)
    }
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let smooth = params.slider_f32().clamp(0.0, 50.0);
    let highlight_size = params.slider_f32().clamp(0.0, 1.0);
    let light_angle = params.angle() as f32;
    let elevation = params.slider_f32().clamp(0.0, 90.0);
    let shininess = params.slider_f32().clamp(0.0, 4.0);
    let ambient = params.slider_f32().clamp(0.0, 1.0);

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 {
        return Ok(());
    }
    let scale = frame.scale as f32;
    let mut relief: Vec<f32> = frame.pixels.iter().map(|&pixel| surface_height(pixel)).collect();
    let radius = (smooth * scale).round() as usize;
    box_blur_plane(&mut relief, width, height, radius, radius, SMOOTH_PASSES, EdgeMode::Clamp);

    let (sin_angle, cos_angle) = light_angle.to_radians().sin_cos();
    let (sin_elevation, cos_elevation) = elevation.to_radians().sin_cos();
    let lighting = Lighting {
        light: [sin_angle * cos_elevation, -cos_angle * cos_elevation, sin_elevation],
        // From 200 (a pin point) at size 0 down to 2 (a broad sheen) at size 1.
        exponent: 2.0 * 100.0_f32.powf(1.0 - highlight_size),
        shininess,
        ambient,
    };
    // Slopes are per layer pixel. Smoothing spreads an edge wider, so the relief deepens with it.
    let depth = BUMP_DEPTH * (1.0 + smooth) * scale / SOBEL_WEIGHT;

    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        let rows = [y.saturating_sub(1), y, (y + 1).min(height - 1)];
        for (x, pixel) in row.iter_mut().enumerate() {
            let Some(rgb) = unpremultiply(*pixel) else {
                continue;
            };
            let cols = [x.saturating_sub(1), x, (x + 1).min(width - 1)];
            let at = |col: usize, line: usize| relief[rows[line] * width + cols[col]];
            let sobel_x = (at(2, 0) + 2.0 * at(2, 1) + at(2, 2)) - (at(0, 0) + 2.0 * at(0, 1) + at(0, 2));
            let sobel_y = (at(0, 2) + 2.0 * at(1, 2) + at(2, 2)) - (at(0, 0) + 2.0 * at(1, 0) + at(2, 0));
            let (gain, highlight) = lighting.shade(sobel_x * depth, sobel_y * depth);
            let alpha = pixel[3];
            *pixel = premultiply(rgb.map(|c| c * gain + highlight), alpha);
        }
    }
    Ok(())
}

declare_effect! { manifest: MANIFEST, params: FLAT_PARAMS, render: render }

#[cfg(test)]
mod tests {
    use super::*;
    use aero_ruby_common::testing::{assert_finite, bits, check_manifest, flat_defaults, flat_index, gradient, max_abs_diff, run, solid};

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

    /// A light grey square on a darker grey ground.
    fn square() -> Vec<Pixel> {
        let mut pixels = solid(W, H, [0.2, 0.2, 0.2, 1.0]);
        for row in pixels.chunks_exact_mut(W).take(24).skip(8) {
            row[16..32].fill([0.6, 0.6, 0.6, 1.0]);
        }
        pixels
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_emboss_shiny", "r_embossshiny", FLAT_PARAMS as usize);
    }

    #[test]
    fn full_ambient_without_shine_changes_nothing() {
        let input = gradient(W, H);
        let out = rendered(input.clone(), &[("ambient", 1.0), ("shininess", 0.0)]);
        assert!(max_abs_diff(&input, &out) < 1e-6);
    }

    #[test]
    fn a_flat_surface_gets_one_light_level() {
        let out = rendered(solid(W, H, [0.25, 0.25, 0.25, 0.5]), &[("ambient", 0.2), ("shininess", 0.0), ("elevation", 30.0)]);
        // Straight 0.5, lit at 0.2 + 0.8 * sin 30, premultiplied by 0.5.
        assert!(out.iter().all(|p| (p[0] - 0.15).abs() < 1e-5 && p[3] == 0.5));
    }

    #[test]
    fn the_light_angle_picks_the_lit_edge() {
        let edges = |angle: f64| {
            let out = rendered(square(), &[("light_angle", angle), ("bumps_smooth", 2.0), ("shininess", 0.0), ("ambient", 0.2), ("elevation", 30.0)]);
            (out[16 * W + 16][0], out[16 * W + 31][0])
        };
        let (left, right) = edges(-90.0);
        assert!(left > right + 0.1, "lit from the left: {left} vs {right}");
        let (left, right) = edges(90.0);
        assert!(right > left + 0.1, "lit from the right: {left} vs {right}");
    }

    #[test]
    fn highlight_size_sets_how_far_the_shine_spreads() {
        // A flat surface mirrors a light 60 degrees up at cos 30, so the shine is 0.866^exponent.
        let shine = |size: f64| {
            let out = rendered(solid(W, H, [0.5, 0.5, 0.5, 1.0]), &[("highlight_size", size), ("elevation", 60.0), ("ambient", 1.0)]);
            out[0][0] - 0.5
        };
        assert!(shine(0.0) < 1e-3);
        assert!((shine(1.0) - 0.75).abs() < 1e-3);
    }

    #[test]
    fn smoothing_widens_the_bevel() {
        let inside = |smooth: f64| rendered(square(), &[("bumps_smooth", smooth), ("light_angle", -90.0), ("shininess", 0.0)])[16 * W + 20][0];
        assert!((inside(4.0) - inside(0.0)).abs() > 0.01);
    }

    #[test]
    fn alpha_is_kept_and_rendering_is_deterministic() {
        let input = gradient(W, H);
        let out = rendered(input.clone(), &[]);
        assert!(input.iter().zip(&out).all(|(a, b)| a[3] == b[3]));
        assert_eq!(bits(&out), bits(&rendered(input, &[])));
    }
}
