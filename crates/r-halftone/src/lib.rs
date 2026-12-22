//! `R_HalfTone`: printed halftone dots.
//!
//! Each ink layer is a screen: a square grid of cells `Dot Size` wide, rotated by the layer's
//! angle. A pixel belongs to one cell of each screen. The ink amount of that cell is read from a
//! box-blurred copy of the image (so a cell reacts to its average, not one pixel) at the cell's
//! centre, and sets the radius of a dot centred in the cell: the pixel is covered when it is
//! inside that radius. Dots grow with the ink amount until they touch and then fill the cell.
//!
//! * `Monochrome`: one screen at `Angle`; the ink is `1 - luma`, printed black on white.
//! * `CMYK`: four screens with the classic angles, relative to `Angle` for black (K):
//!   cyan at `Angle - 30`, magenta at `Angle + 30`, yellow at `Angle - 45`; inks multiply on white.
//! * `RGB`: three screens at `Angle`, `+30` and `+60`; each channel's brightness sets its dot size,
//!   and the light dots add up on black.
//!
//! Colour decisions use straight RGB (the blurred premultiplied copy is divided by its alpha),
//! the output is premultiplied again with the pixel's own alpha, and the screens' sines and
//! cosines are computed once per frame.

use std::f32::consts::{FRAC_1_SQRT_2, PI};

use aero_ruby_common::{EdgeMode, Frame, Params, Pixel, box_blur_pixels, declare_effect, lerp, luma, sample_bilinear_rgba, unpremultiply};

const FLAT_PARAMS: i32 = 4;

/// The ink amount at which round dots grow to touch their neighbours (`π/4`, the area of the largest circle in a cell).
const TOUCHING_INK: f32 = PI / 4.0;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_halftone",
  "name": "R_HalfTone",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Turns the image into printed halftone dots in black and white, CMYK or RGB.",
  "params": [
    {"id": "dot_size", "name": "Dot Size", "type": "slider", "default": 8, "min": 2, "max": 64, "sliderMax": 32, "decimals": 1},
    {"id": "angle", "name": "Angle", "type": "angle", "default": 45},
    {"id": "color_mode", "name": "Color Mode", "type": "popup", "options": ["Monochrome", "CMYK", "RGB"], "default": 0},
    {"id": "softness", "name": "Softness", "type": "slider", "default": 0, "min": 0, "max": 1, "decimals": 2}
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

/// One rotated dot grid.
struct Screen {
    cos: f32,
    sin: f32,
}

impl Screen {
    fn new(degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Self { cos, sin }
    }

    /// For the pixel at (`x`, `y`): its distance from the centre of its cell (in cells), and that
    /// centre's position in the image (in pixels).
    fn cell(&self, x: f32, y: f32, cell_size: f32) -> (f32, [f32; 2]) {
        let inverse = 1.0 / cell_size;
        let u = (x * self.cos + y * self.sin) * inverse;
        let v = (y * self.cos - x * self.sin) * inverse;
        let (cell_u, cell_v) = (u.floor(), v.floor());
        let (du, dv) = (u - cell_u - 0.5, v - cell_v - 0.5);
        let (center_u, center_v) = ((cell_u + 0.5) * cell_size, (cell_v + 0.5) * cell_size);
        let center = [center_u * self.cos - center_v * self.sin, center_u * self.sin + center_v * self.cos];
        ((du * du + dv * dv).sqrt(), center)
    }
}

/// The dot radius, in cells, for an ink amount in `0..=1`: area-preserving while the dots are
/// separate, then growing until the dot (and its soft edge) covers the whole cell.
fn dot_radius(ink: f32, edge: f32) -> f32 {
    if ink <= TOUCHING_INK {
        (ink / PI).sqrt()
    } else {
        lerp(0.5, FRAC_1_SQRT_2 + edge, (ink - TOUCHING_INK) / (1.0 - TOUCHING_INK))
    }
}

/// How much of the pixel a dot of the given ink amount covers, `distance` cells from its centre.
/// `edge` is the width of the dot's soft edge in cells.
fn coverage(ink: f32, distance: f32, edge: f32) -> f32 {
    if ink <= 1e-4 {
        return 0.0;
    }
    let radius = dot_radius(ink, edge);
    // A dot smaller than its own edge fades out instead of staying half covered.
    let fade = (radius / edge).min(1.0);
    ((radius + 0.5 * edge - distance) / edge).clamp(0.0, 1.0) * fade
}

/// Straight RGB of a blurred premultiplied sample; transparent areas read as white paper.
fn straight(sample: Pixel) -> [f32; 3] {
    unpremultiply(sample).unwrap_or([1.0; 3]).map(|c| c.clamp(0.0, 1.0))
}

/// The four ink amounts (cyan, magenta, yellow, black) that print the given colour.
fn cmyk(rgb: [f32; 3]) -> [f32; 4] {
    let key = 1.0 - rgb[0].max(rgb[1]).max(rgb[2]);
    if key >= 1.0 - 1e-6 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let scale = 1.0 / (1.0 - key);
    [(1.0 - rgb[0] - key) * scale, (1.0 - rgb[1] - key) * scale, (1.0 - rgb[2] - key) * scale, key]
}

struct Printer<'a> {
    blurred: &'a [Pixel],
    width: usize,
    height: usize,
    cell_size: f32,
    edge: f32,
}

impl Printer<'_> {
    /// The coverage of the pixel at (`x`, `y`) by `screen`'s dot, with the ink amount `ink` picks out of the cell's colour.
    fn dot(&self, screen: &Screen, x: f32, y: f32, ink: impl Fn([f32; 3]) -> f32) -> f32 {
        let (distance, center) = screen.cell(x, y, self.cell_size);
        let sample = sample_bilinear_rgba(self.blurred, self.width, self.height, center[0], center[1], EdgeMode::Clamp);
        coverage(ink(straight(sample)).clamp(0.0, 1.0), distance, self.edge)
    }
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let dot_size = params.slider_f32().max(2.0);
    let angle = params.angle() as f32;
    let mode = ColorMode::from_index(params.popup());
    let softness = params.slider_f32().clamp(0.0, 1.0);

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 {
        return Ok(());
    }

    let cell_size = (dot_size * frame.scale as f32).max(2.0);
    // The soft edge: a fraction of a pixel to anti-alias, plus the requested softness.
    let edge = 0.7 / cell_size + softness * 0.3;

    let mut blurred = frame.pixels.to_vec();
    let radius = (cell_size * 0.5).round() as usize;
    box_blur_pixels(&mut blurred, width, height, radius, radius, 1, EdgeMode::Clamp);
    let printer = Printer { blurred: &blurred, width, height, cell_size, edge };

    let screens: Vec<Screen> = match mode {
        ColorMode::Monochrome => vec![Screen::new(angle)],
        // Cyan, magenta, yellow, black.
        ColorMode::Cmyk => vec![Screen::new(angle - 30.0), Screen::new(angle + 30.0), Screen::new(angle - 45.0), Screen::new(angle)],
        ColorMode::Rgb => vec![Screen::new(angle), Screen::new(angle + 30.0), Screen::new(angle + 60.0)],
    };

    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let alpha = pixel[3];
            if alpha <= 0.0 {
                continue;
            }
            let (fx, fy) = (x as f32, y as f32);
            let out = match mode {
                ColorMode::Monochrome => {
                    let paper = 1.0 - printer.dot(&screens[0], fx, fy, |rgb| 1.0 - luma(rgb));
                    [paper; 3]
                }
                ColorMode::Cmyk => {
                    let ink = |index: usize, screen: &Screen| printer.dot(screen, fx, fy, |rgb| cmyk(rgb)[index]);
                    let (cyan, magenta, yellow, black) = (ink(0, &screens[0]), ink(1, &screens[1]), ink(2, &screens[2]), ink(3, &screens[3]));
                    [(1.0 - cyan) * (1.0 - black), (1.0 - magenta) * (1.0 - black), (1.0 - yellow) * (1.0 - black)]
                }
                ColorMode::Rgb => {
                    let light = |channel: usize, screen: &Screen| printer.dot(screen, fx, fy, |rgb| rgb[channel]);
                    [light(0, &screens[0]), light(1, &screens[1]), light(2, &screens[2])]
                }
            };
            *pixel = [out[0] * alpha, out[1] * alpha, out[2] * alpha, alpha];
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

    fn values_with(overrides: &[(&str, f64)]) -> Vec<f64> {
        let mut values = flat_defaults(MANIFEST, W, H);
        for (id, value) in overrides {
            values[flat_index(MANIFEST, id)] = *value;
        }
        values
    }

    fn rendered(input: Vec<Pixel>, overrides: &[(&str, f64)]) -> Vec<Pixel> {
        let mut pixels = input;
        run(render, &mut pixels, W, H, 0.0, &values_with(overrides));
        assert_finite(&pixels);
        pixels
    }

    fn grey(value: f32) -> Vec<Pixel> {
        solid(W, H, [value, value, value, 1.0])
    }

    fn mean_ink(pixels: &[Pixel]) -> f32 {
        pixels.iter().map(|p| 1.0 - p[0]).sum::<f32>() / pixels.len() as f32
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_halftone", "R_HalfTone", FLAT_PARAMS as usize);
    }

    #[test]
    fn white_prints_nothing_and_black_prints_solid_in_every_mode() {
        for mode in [0.0, 1.0, 2.0] {
            let white = rendered(grey(1.0), &[("color_mode", mode)]);
            assert!(white.iter().all(|p| p.iter().all(|&c| (c - 1.0).abs() < 1e-5)), "white, mode {mode}");
            let black = rendered(grey(0.0), &[("color_mode", mode)]);
            assert!(black.iter().all(|p| p[..3].iter().all(|&c| c.abs() < 1e-5) && p[3] == 1.0), "black, mode {mode}");
        }
    }

    #[test]
    fn dot_coverage_follows_the_tone() {
        let ink = |tone: f32| mean_ink(&rendered(grey(tone), &[]));
        assert!((ink(0.5) - 0.5).abs() < 0.1, "mid grey prints about half ink: {}", ink(0.5));
        assert!(ink(0.25) > ink(0.5) && ink(0.5) > ink(0.75), "darker tones print more ink");
    }

    #[test]
    fn dots_repeat_every_dot_size_and_scale_with_it() {
        let flat = &[("angle", 0.0), ("dot_size", 8.0)];
        let out = rendered(grey(0.5), flat);
        for y in 0..H {
            for x in 0..W - 8 {
                assert!((out[y * W + x][0] - out[y * W + x + 8][0]).abs() < 1e-5, "({x}, {y})");
            }
        }
        let bigger = rendered(grey(0.5), &[("angle", 0.0), ("dot_size", 16.0)]);
        assert!(max_abs_diff(&out, &bigger) > 0.1, "a larger dot size is a different pattern");
        assert!((0..H).all(|y| (0..W - 16).all(|x| (bigger[y * W + x][0] - bigger[y * W + x + 16][0]).abs() < 1e-5)));
    }

    #[test]
    fn softness_widens_the_dot_edges_and_angle_turns_the_screen() {
        let soft_pixels = |softness: f64| rendered(grey(0.5), &[("angle", 0.0), ("softness", softness)]).iter().filter(|p| p[0] > 0.05 && p[0] < 0.95).count();
        assert!(soft_pixels(1.0) > soft_pixels(0.0));
        assert!(max_abs_diff(&rendered(grey(0.5), &[("angle", 0.0)]), &rendered(grey(0.5), &[("angle", 30.0)])) > 0.1);
    }

    #[test]
    fn cmyk_prints_a_pure_colour_with_its_inks_and_rgb_adds_light() {
        let red = || solid(W, H, [1.0, 0.0, 0.0, 1.0]);
        let printed = rendered(red(), &[("color_mode", 1.0)]);
        assert!(printed.iter().all(|p| (p[0] - 1.0).abs() < 1e-4 && p[1].abs() < 1e-4 && p[2].abs() < 1e-4), "magenta + yellow ink make red");
        let lit = rendered(red(), &[("color_mode", 2.0)]);
        assert!(lit.iter().all(|p| (p[0] - 1.0).abs() < 1e-4 && p[1].abs() < 1e-4 && p[2].abs() < 1e-4), "only the red dots light up");
    }

    #[test]
    fn alpha_is_kept_and_transparent_stays_transparent() {
        let input = gradient(W, H);
        for mode in [0.0, 1.0, 2.0] {
            let out = rendered(input.clone(), &[("color_mode", mode)]);
            assert!(input.iter().zip(&out).all(|(a, b)| a[3] == b[3]), "mode {mode}");
            assert!(out.iter().all(|p| p[..3].iter().all(|&c| c <= p[3] + 1e-5)));
        }
        assert!(rendered(solid(W, H, [0.0; 4]), &[]).iter().all(|p| *p == [0.0; 4]));
    }

    #[test]
    fn rendering_is_deterministic() {
        let once = || rendered(gradient(W, H), &[("color_mode", 1.0)]);
        assert_eq!(bits(&once()), bits(&once()));
    }
}
