# Writes Batch 3, Batch 4 and the two bonus effects (8 crates, 16 files) into crates/.
# Run it with the root of Aero-Ruby-fx as the current folder:
#   powershell -ExecutionPolicy Bypass -File .\write-aero-effects.ps1
# Existing Cargo.toml and src/lib.rs files in these eight crates are overwritten.

$ErrorActionPreference = 'Stop'
$root = (Get-Location).Path
if (-not (Test-Path (Join-Path $root 'crates/common'))) {
    throw 'Run this from the root of Aero-Ruby-fx: crates/common was not found here.'
}
$utf8 = New-Object System.Text.UTF8Encoding($false)

function Write-CrateFile([string]$Crate, [string]$File, [string]$Text) {
    $path = Join-Path $root "crates/$Crate/$File"
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $path) | Out-Null
    [System.IO.File]::WriteAllText($path, ($Text -replace "`r`n", "`n") + "`n", $utf8)
    Write-Host "wrote crates/$Crate/$File"
}

$manifestTemplate = @'
[package]
name = "__CRATE__"
description = "__DESCRIPTION__ (Aero Ruby EffectCraft plug-in)"
version.workspace = true
edition.workspace = true
license.workspace = true
authors.workspace = true
publish.workspace = true

[lib]
crate-type = ["cdylib"]

[dependencies]
aero-ruby-common.workspace = true

[dev-dependencies]
aero-ruby-common = { workspace = true, features = ["test-support"] }
'@

function Write-CargoToml([string]$Crate, [string]$Description) {
    Write-CrateFile $Crate 'Cargo.toml' $manifestTemplate.Replace('__CRATE__', $Crate).Replace('__DESCRIPTION__', $Description)
}

# ---------------------------------------------------------------- r-scanlines
Write-CargoToml 'r-scanlines' 'r_scanlines: rotatable scan lines with an optional RGB subpixel mask'
Write-CrateFile 'r-scanlines' 'src/lib.rs' @'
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
'@

# ---------------------------------------------------------------- r-halftone
Write-CargoToml 'r-halftone' 'r_halftone: monochrome, CMYK or RGB dot screens'
Write-CrateFile 'r-halftone' 'src/lib.rs' @'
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
'@

# ---------------------------------------------------------------- r-digital-damage
Write-CargoToml 'r-digital-damage' 'r_digitaldamage: shifted macroblocks, channel faults and line tearing'
Write-CrateFile 'r-digital-damage' 'src/lib.rs' @'
//! `r_digitaldamage`: the look of a corrupted video stream.
//!
//! The frame is cut into rows `Block Size` pixels tall, and each row into blocks one to four
//! `Block Size`s wide. `Amount` is the share of blocks that are damaged: a damaged block reads from
//! up to `Shift Amount` pixels to the side (wrapping around the frame), and with probability
//! `Color Dropout` also loses or swaps colour channels. Thin two-pixel tears shift whole lines,
//! more often as `Amount` rises.
//!
//! The pattern is a hash of `Seed`, the frame time and the block position, laid out in layer
//! pixels, so a reduced-resolution preview shows the same damage. Dropping or swapping channels
//! is the same on premultiplied and straight pixels, so no divide by alpha is needed.

use aero_ruby_common::{EdgeMode, Frame, Params, Pixel, declare_effect, frame_key, hash_coords, hash_f32, hash_u32};

const FLAT_PARAMS: i32 = 5;

/// Salts that keep the random decisions independent of each other.
const WIDTH_SALT: u32 = 0x5749_4454;
const DAMAGE_SALT: u32 = 0x444d_4721;
const SHIFT_SALT: u32 = 0x5348_4654;
const COLOR_SALT: u32 = 0x0043_4f4c;
const TEAR_SALT: u32 = 0x5445_4152;

/// Tears are this many layer pixels tall.
const TEAR_HEIGHT: u32 = 2;

/// The share of line pairs that tear when `Amount` is 1.
const TEAR_RATE: f32 = 0.08;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_digital_damage",
  "name": "r_digitaldamage",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Shifts random macroblocks, drops or swaps colour channels and tears scan lines like a corrupted video stream.",
  "params": [
    {"id": "amount", "name": "Amount", "type": "slider", "default": 0.35, "min": 0, "max": 1, "decimals": 3},
    {"id": "block_size", "name": "Block Size", "type": "slider", "default": 32, "min": 4, "max": 128, "decimals": 0},
    {"id": "shift_amount", "name": "Shift Amount", "type": "slider", "default": 40, "min": 0, "max": 200, "decimals": 1},
    {"id": "color_dropout", "name": "Color Dropout", "type": "slider", "default": 0.25, "min": 0, "max": 1, "decimals": 2},
    {"id": "seed", "name": "Seed", "type": "slider", "default": 0, "min": 0, "max": 100000, "decimals": 0}
  ]
}"#;

/// What happens to the channels of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    Drop(usize),
    Swap(usize, usize),
}

impl Fault {
    fn from_hash(hash: u32) -> Self {
        match hash % 6 {
            0 => Self::Drop(0),
            1 => Self::Drop(1),
            2 => Self::Drop(2),
            3 => Self::Swap(0, 1),
            4 => Self::Swap(1, 2),
            _ => Self::Swap(0, 2),
        }
    }

    fn apply(self, mut pixel: Pixel) -> Pixel {
        match self {
            Self::None => {}
            Self::Drop(channel) => pixel[channel] = 0.0,
            Self::Swap(a, b) => pixel.swap(a, b),
        }
        pixel
    }
}

#[derive(Clone, Copy)]
struct Block {
    /// The first layer column to the right of the block.
    end: u32,
    /// Sideways shift in layer pixels.
    shift: f32,
    fault: Fault,
}

struct Damage {
    seed: u32,
    key: u32,
    amount: f32,
    block_size: u32,
    max_shift: f32,
    dropout: f32,
}

impl Damage {
    fn random(&self, salt: u32, x: u32, y: u32) -> f32 {
        hash_f32(hash_coords(self.seed ^ salt, self.key, x, y))
    }

    /// The blocks of block row `row`, covering at least `layer_width` columns.
    fn row(&self, row: u32, layer_width: u32) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut end = 0;
        let mut index = 0;
        while end < layer_width {
            let units = 1 + hash_coords(self.seed ^ WIDTH_SALT, self.key, index, row) % 4;
            end += units * self.block_size;
            let mut block = Block { end, shift: 0.0, fault: Fault::None };
            if self.random(DAMAGE_SALT, index, row) < self.amount {
                block.shift = (self.random(SHIFT_SALT, index, row) * 2.0 - 1.0) * self.max_shift;
                if self.random(COLOR_SALT, index, row) < self.dropout {
                    block.fault = Fault::from_hash(hash_u32(hash_coords(self.seed ^ COLOR_SALT, self.key, index, row)));
                }
            }
            blocks.push(block);
            index += 1;
        }
        blocks
    }

    /// The extra sideways shift of the layer line `line`, in layer pixels.
    fn tear(&self, line: u32) -> f32 {
        let pair = line / TEAR_HEIGHT;
        if self.random(TEAR_SALT, 0, pair) >= self.amount * TEAR_RATE {
            return 0.0;
        }
        (self.random(TEAR_SALT, 1, pair) * 2.0 - 1.0) * self.max_shift * 1.5
    }
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let amount = params.slider_f32().clamp(0.0, 1.0);
    let block_size = params.slider().round().clamp(4.0, 128.0) as u32;
    let max_shift = params.slider_f32().clamp(0.0, 200.0);
    let dropout = params.slider_f32().clamp(0.0, 1.0);
    let seed = params.slider().round() as i64 as u32;

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 || amount <= 0.0 {
        return Ok(());
    }
    let damage = Damage { seed, key: frame_key(frame.time), amount, block_size, max_shift, dropout };
    let scale = frame.scale.max(1e-3);
    // The layer coordinate under the centre of buffer pixel `i`.
    let to_layer = |i: usize| ((i as f64 + 0.5) / scale) as u32;
    let layer_width = to_layer(width - 1) + 1;

    let source = frame.pixels.to_vec();
    let mut blocks = Vec::new();
    let mut current_row = None;
    for (y, (out_row, source_row)) in frame.pixels.chunks_exact_mut(width).zip(source.chunks_exact(width)).enumerate() {
        let line = to_layer(y);
        let row = line / block_size;
        if current_row != Some(row) {
            blocks = damage.row(row, layer_width);
            current_row = Some(row);
        }
        let tear = damage.tear(line);
        let mut index = 0;
        for (x, out) in out_row.iter_mut().enumerate() {
            let column = to_layer(x);
            while index + 1 < blocks.len() && column >= blocks[index].end {
                index += 1;
            }
            let block = blocks[index];
            let shift = (f64::from(block.shift + tear) * scale).round() as i32;
            *out = block.fault.apply(source_row[EdgeMode::Wrap.resolve(x as i32 - shift, width as i32)]);
        }
    }
    Ok(())
}

declare_effect! { manifest: MANIFEST, params: FLAT_PARAMS, render: render }

#[cfg(test)]
mod tests {
    use super::*;
    use aero_ruby_common::testing::{bits, check_manifest, flat_defaults, flat_index, gradient, run};

    const W: usize = 96;
    const H: usize = 64;

    fn rendered(time: f64, overrides: &[(&str, f64)]) -> Vec<Pixel> {
        let mut values = flat_defaults(MANIFEST, W, H);
        for (id, value) in overrides {
            values[flat_index(MANIFEST, id)] = *value;
        }
        let mut pixels = gradient(W, H);
        run(render, &mut pixels, W, H, time, &values);
        pixels
    }

    const HEAVY: [(&str, f64); 4] = [("amount", 1.0), ("block_size", 8.0), ("shift_amount", 30.0), ("color_dropout", 0.5)];

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_digital_damage", "r_digitaldamage", FLAT_PARAMS as usize);
    }

    #[test]
    fn zero_amount_is_the_identity() {
        assert_eq!(bits(&gradient(W, H)), bits(&rendered(0.5, &[("amount", 0.0)])));
    }

    #[test]
    fn shifts_only_move_pixels_along_their_own_row() {
        let input = gradient(W, H);
        let out = rendered(0.5, &[("amount", 1.0), ("block_size", 8.0), ("color_dropout", 0.0)]);
        assert_ne!(bits(&input), bits(&out));
        for (before, after) in input.chunks_exact(W).zip(out.chunks_exact(W)) {
            assert!(after.iter().all(|p| before.contains(p)));
        }
    }

    #[test]
    fn dropout_only_drops_or_swaps_channels() {
        let input = gradient(W, H);
        let out = rendered(0.5, &[("amount", 1.0), ("shift_amount", 0.0), ("color_dropout", 1.0)]);
        assert_ne!(bits(&input), bits(&out));
        for (before, after) in input.iter().zip(&out) {
            assert_eq!(before[3], after[3]);
            assert!(after.iter().take(3).all(|v| *v == 0.0 || before.iter().take(3).any(|b| b == v)));
        }
    }

    #[test]
    fn the_pattern_depends_on_seed_and_time_and_nothing_else() {
        let base = rendered(0.5, &HEAVY);
        assert_eq!(bits(&base), bits(&rendered(0.5, &HEAVY)));
        assert_ne!(bits(&base), bits(&rendered(0.75, &HEAVY)));
        let mut reseeded = HEAVY.to_vec();
        reseeded.push(("seed", 9.0));
        assert_ne!(bits(&base), bits(&rendered(0.5, &reseeded)));
    }
}
'@

# ---------------------------------------------------------------- r-pixel-sort
Write-CargoToml 'r-pixel-sort' 'r_pixelsort: sorts spans of pixels by luminance, hue or saturation'
Write-CrateFile 'r-pixel-sort' 'src/lib.rs' @'
//! `r_pixelsort`: the classic glitch-art pixel sort.
//!
//! Every row (or column) is scanned for runs of pixels whose `Sort By` value lies between
//! `Threshold Low` and `Threshold High`, and each run is sorted by that value: smallest first to
//! the right (or bottom), or largest first with `Reverse`. Pixels outside the range, and fully
//! transparent ones, stay where they are and end a run. A `Threshold Low` above `Threshold High`
//! selects nothing.
//!
//! The value is measured on straight colour, and whole premultiplied pixels are moved. The sort is
//! stable, so equal values keep their order and the output is deterministic.

use aero_ruby_common::{Frame, Params, Pixel, declare_effect, luma, rgb_to_hsv, unpremultiply};

const FLAT_PARAMS: i32 = 5;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_pixel_sort",
  "name": "r_pixelsort",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Sorts runs of pixels along rows or columns by luminance, hue or saturation.",
  "params": [
    {"id": "threshold_low", "name": "Threshold Low", "type": "slider", "default": 0.25, "min": 0, "max": 1, "decimals": 3},
    {"id": "threshold_high", "name": "Threshold High", "type": "slider", "default": 0.85, "min": 0, "max": 1, "decimals": 3},
    {"id": "direction", "name": "Direction", "type": "popup", "options": ["Horizontal", "Vertical"], "default": 0},
    {"id": "sort_by", "name": "Sort By", "type": "popup", "options": ["Luminance", "Hue", "Saturation"], "default": 0},
    {"id": "reverse", "name": "Reverse", "type": "checkbox", "default": false}
  ]
}"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SortBy {
    Luminance,
    Hue,
    Saturation,
}

impl SortBy {
    fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Hue,
            2 => Self::Saturation,
            _ => Self::Luminance,
        }
    }

    /// The value of a pixel, or `None` when it has no colour to measure.
    fn value(self, pixel: Pixel) -> Option<f32> {
        let rgb = unpremultiply(pixel)?;
        Some(match self {
            Self::Luminance => luma(rgb),
            Self::Hue => rgb_to_hsv(rgb)[0],
            Self::Saturation => rgb_to_hsv(rgb)[1],
        })
    }
}

struct Sorter {
    low: f32,
    high: f32,
    by: SortBy,
    reverse: bool,
}

impl Sorter {
    /// Sorts every run of selected pixels in `line`. `run` is scratch space.
    fn sort_line(&self, line: &mut [Pixel], run: &mut Vec<(f32, Pixel)>) {
        run.clear();
        let mut start = 0;
        for i in 0..line.len() {
            // Clamped for the range test only, so white still counts as at most 1.
            let selected = self.by.value(line[i]).filter(|v| (self.low..=self.high).contains(&v.clamp(0.0, 1.0)));
            match selected {
                Some(value) => {
                    if run.is_empty() {
                        start = i;
                    }
                    run.push((value, line[i]));
                }
                None => self.flush(&mut line[start..i], run),
            }
        }
        let end = line.len();
        self.flush(&mut line[start..end], run);
    }

    /// Writes the collected run back over `target` in order and empties it.
    fn flush(&self, target: &mut [Pixel], run: &mut Vec<(f32, Pixel)>) {
        if run.is_empty() {
            return;
        }
        if self.reverse {
            run.sort_by(|a, b| b.0.total_cmp(&a.0));
        } else {
            run.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        for (out, (_, pixel)) in target.iter_mut().zip(run.drain(..)) {
            *out = pixel;
        }
    }
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let low = params.slider_f32().clamp(0.0, 1.0);
    let high = params.slider_f32().clamp(0.0, 1.0);
    let vertical = params.popup() == 1;
    let by = SortBy::from_index(params.popup());
    let reverse = params.checkbox();

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 || low > high {
        return Ok(());
    }
    let sorter = Sorter { low, high, by, reverse };
    let mut run = Vec::new();
    if vertical {
        let mut column = vec![[0.0; 4]; height];
        for x in 0..width {
            for (y, value) in column.iter_mut().enumerate() {
                *value = frame.pixels[y * width + x];
            }
            sorter.sort_line(&mut column, &mut run);
            for (y, value) in column.iter().enumerate() {
                frame.pixels[y * width + x] = *value;
            }
        }
    } else {
        for row in frame.pixels.chunks_exact_mut(width) {
            sorter.sort_line(row, &mut run);
        }
    }
    Ok(())
}

declare_effect! { manifest: MANIFEST, params: FLAT_PARAMS, render: render }

#[cfg(test)]
mod tests {
    use super::*;
    use aero_ruby_common::testing::{bits, check_manifest, flat_defaults, flat_index, gradient, run};

    const W: usize = 16;
    const H: usize = 8;

    fn rendered(input: Vec<Pixel>, width: usize, height: usize, overrides: &[(&str, f64)]) -> Vec<Pixel> {
        let mut values = flat_defaults(MANIFEST, width, height);
        for (id, value) in overrides {
            values[flat_index(MANIFEST, id)] = *value;
        }
        let mut pixels = input;
        run(render, &mut pixels, width, height, 0.0, &values);
        pixels
    }

    fn greys(levels: &[f32]) -> Vec<Pixel> {
        levels.iter().map(|&v| [v, v, v, 1.0]).collect()
    }

    const ALL: [(&str, f64); 2] = [("threshold_low", 0.0), ("threshold_high", 1.0)];

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_pixel_sort", "r_pixelsort", FLAT_PARAMS as usize);
    }

    #[test]
    fn an_empty_range_is_the_identity() {
        let input = gradient(W, H);
        let out = rendered(input.clone(), W, H, &[("threshold_low", 0.9), ("threshold_high", 0.1)]);
        assert_eq!(bits(&input), bits(&out));
    }

    #[test]
    fn rows_sort_both_ways() {
        let input = greys(&[1.0, 0.2, 0.8, 0.0, 0.5]);
        assert_eq!(rendered(input.clone(), 5, 1, &ALL), greys(&[0.0, 0.2, 0.5, 0.8, 1.0]));
        let mut reversed = ALL.to_vec();
        reversed.push(("reverse", 1.0));
        assert_eq!(rendered(input, 5, 1, &reversed), greys(&[1.0, 0.8, 0.5, 0.2, 0.0]));
    }

    #[test]
    fn runs_stop_at_pixels_outside_the_range_or_transparent() {
        let input = greys(&[0.6, 0.4, 0.95, 0.7, 0.3, 0.5]);
        let out = rendered(input, 6, 1, &[]);
        assert_eq!(out, greys(&[0.4, 0.6, 0.95, 0.3, 0.5, 0.7]));

        let mut gap = greys(&[0.6, 0.4, 0.5, 0.3]);
        gap[2] = [0.0; 4];
        let out = rendered(gap, 4, 1, &ALL);
        assert_eq!(out[0][0], 0.4);
        assert_eq!(out[2], [0.0; 4]);
        assert_eq!(out[3][0], 0.3);
    }

    #[test]
    fn vertical_sorts_columns() {
        let input = greys(&[0.9, 0.1, 0.5]);
        let mut values = ALL.to_vec();
        values.push(("direction", 1.0));
        assert_eq!(rendered(input, 1, 3, &values), greys(&[0.1, 0.5, 0.9]));
    }

    #[test]
    fn hue_and_saturation_order_colours() {
        let red = [1.0, 0.0, 0.0, 1.0];
        let green = [0.0, 1.0, 0.0, 1.0];
        let pale = [1.0, 0.5, 0.5, 1.0];
        let by_hue = rendered(vec![green, red], 2, 1, &[("sort_by", 1.0), ("threshold_low", 0.0), ("threshold_high", 1.0)]);
        assert_eq!(by_hue, vec![red, green]);
        let by_saturation = rendered(vec![red, pale], 2, 1, &[("sort_by", 2.0), ("threshold_low", 0.0), ("threshold_high", 1.0)]);
        assert_eq!(by_saturation, vec![pale, red]);
    }

    #[test]
    fn sorting_is_deterministic_and_only_rearranges() {
        let input = gradient(W, H);
        let out = rendered(input.clone(), W, H, &ALL);
        assert_eq!(bits(&out), bits(&rendered(input.clone(), W, H, &ALL)));
        for (before, after) in input.chunks_exact(W).zip(out.chunks_exact(W)) {
            assert!(before.iter().all(|p| after.contains(p)));
        }
    }
}
'@

# ---------------------------------------------------------------- r-dissolve-distort
Write-CargoToml 'r-dissolve-distort' 'r_dissolvedistort: a dissolve transition with noise displacement and RGB split'
Write-CrateFile 'r-dissolve-distort' 'src/lib.rs' @'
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
'@

# ---------------------------------------------------------------- r-film-roll
Write-CargoToml 'r-film-roll' 'r_filmroll: a film roll transition with directional blur and an exposure flash'
Write-CrateFile 'r-film-roll' 'src/lib.rs' @'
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
'@

# ---------------------------------------------------------------- r-emboss-shiny (bonus 1)
Write-CargoToml 'r-emboss-shiny' 'r_embossshiny: a lit relief from the image with a Phong highlight'
Write-CrateFile 'r-emboss-shiny' 'src/lib.rs' @'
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
'@

# ---------------------------------------------------------------- r-heavenlyrays (bonus 2)
Write-CargoToml 'r-heavenlyrays' 'r_heavenlyrays: tinted, shimmering light shafts with a soft bloom'
Write-CrateFile 'r-heavenlyrays' 'src/lib.rs' @'
//! `r_heavenlyrays`: cinematic god rays.
//!
//! 1. Highlights above `Threshold` are boxed down to a half-resolution buffer.
//! 2. Every half-resolution pixel gathers 32 taps with weight `Decay^tap`: toward
//!    `Source Center` (`Radial`, over the fraction `Ray Length` of the distance), or back against
//!    `Direction` (`Directional`, over `Ray Length` of the longest frame side). `Direction` is the
//!    way the shafts travel, clockwise from up, so 180 is light falling from above.
//! 3. `Shimmer` modulates the shafts with noise that is constant along each one and drifts with
//!    time. Red, green and blue read it slightly apart, which fringes the shafts with colour.
//! 4. `Warm / Cool` tints the light gold (positive) or blue (negative).
//! 5. A blurred copy of the highlights is screened with the rays as bloom, and the result is
//!    upsampled and screened over the input.
//!
//! Each half-resolution pixel does a fixed number of taps and the blurs use running sums, so the
//! cost does not grow with ray length or bloom size.

use aero_ruby_common::{
    EdgeMode, Frame, Params, Pixel, blend_screen, box_blur_pixels, declare_effect, downsample_half, half, highlight_light, lerp,
    sample_bilinear_zero, sample_half, screen_light, value_noise2,
};

const FLAT_PARAMS: i32 = 13;

/// Taps along each shaft.
const TAPS: usize = 32;

/// Lifts the weighted average of the taps, which is faint when the light source is small.
const RAY_GAIN: f32 = 3.0;

const WARM: [f32; 3] = [1.0, 0.78, 0.48];
const COOL: [f32; 3] = [0.55, 0.74, 1.0];

/// Noise cells the shimmer drifts per second.
const SHIMMER_SPEED: f64 = 2.0;
/// How far apart, in noise cells, the colour channels read the shimmer.
const CHROMA_OFFSET: f32 = 0.35;
/// Noise radius for radial shafts and cells across the frame for parallel ones.
const RADIAL_STREAKS: f32 = 14.0;
const PARALLEL_STREAKS: f32 = 40.0;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_heavenlyrays",
  "name": "r_heavenlyrays",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Radial or parallel god rays from the highlights, with a warm or cool tint, chromatic shimmer and a soft bloom.",
  "params": [
    {"id": "threshold", "name": "Threshold", "type": "slider", "default": 0.7, "min": 0, "max": 1, "decimals": 3},
    {"id": "ray_length", "name": "Ray Length", "type": "slider", "default": 0.6, "min": 0, "max": 1, "decimals": 3},
    {"id": "brightness", "name": "Brightness", "type": "slider", "default": 1.2, "min": 0, "max": 5, "decimals": 2},
    {"id": "mode", "name": "Mode", "type": "popup", "options": ["Radial", "Directional"], "default": 0},
    {"id": "source_center", "name": "Source Center", "type": "point", "default": [0.5, 0.25]},
    {"id": "direction", "name": "Direction", "type": "angle", "default": 180},
    {"id": "decay", "name": "Decay", "type": "slider", "default": 0.95, "min": 0.85, "max": 0.999, "decimals": 3},
    {"id": "warmth", "name": "Warm / Cool", "type": "slider", "default": 0.5, "min": -1, "max": 1, "decimals": 2},
    {"id": "shimmer", "name": "Shimmer", "type": "slider", "default": 0.35, "min": 0, "max": 1, "decimals": 2},
    {"id": "bloom", "name": "Bloom", "type": "slider", "default": 0.5, "min": 0, "max": 2, "decimals": 2},
    {"id": "bloom_size", "name": "Bloom Size", "type": "slider", "default": 24, "min": 0, "max": 100, "decimals": 1},
    {"id": "seed", "name": "Seed", "type": "slider", "default": 0, "min": 0, "max": 100000, "decimals": 0}
  ]
}"#;

/// The geometry of the shafts, in half-resolution sample coordinates.
#[derive(Clone, Copy)]
enum Shafts {
    Radial { source: [f32; 2], reach: f32 },
    Directional { travel: [f32; 2], stride: f32, across: f32 },
}

impl Shafts {
    /// The offset from one tap to the next for the pixel at (`x`, `y`).
    fn step(self, x: f32, y: f32) -> [f32; 2] {
        match self {
            Self::Radial { source, reach } => {
                let fraction = reach / TAPS as f32;
                [(source[0] - x) * fraction, (source[1] - y) * fraction]
            }
            Self::Directional { travel, stride, .. } => [-travel[0] * stride, -travel[1] * stride],
        }
    }

    /// A noise coordinate that is the same all along one shaft.
    fn streak(self, x: f32, y: f32) -> [f32; 2] {
        match self {
            Self::Radial { source, .. } => {
                let (dx, dy) = (x - source[0], y - source[1]);
                let scale = RADIAL_STREAKS / (dx * dx + dy * dy).sqrt().max(1e-3);
                [dx * scale, dy * scale]
            }
            Self::Directional { travel, across, .. } => [(y * travel[0] - x * travel[1]) * across, 0.5],
        }
    }
}

/// `decay^tap`, scaled to add up to 1.
fn tap_weights(decay: f32) -> [f32; TAPS] {
    let mut weights = [0.0; TAPS];
    let mut weight = 1.0;
    for slot in &mut weights {
        *slot = weight;
        weight *= decay;
    }
    let total: f32 = weights.iter().sum();
    weights.map(|w| w / total)
}

fn accumulate(light: &[Pixel], width: usize, height: usize, shafts: Shafts, weights: &[f32; TAPS]) -> Vec<Pixel> {
    let mut out = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let (fx, fy) = (x as f32, y as f32);
            let step = shafts.step(fx, fy);
            let mut sum = [0.0f32; 4];
            for (i, weight) in weights.iter().enumerate() {
                let tap = sample_bilinear_zero(light, width, height, fx + step[0] * i as f32, fy + step[1] * i as f32);
                for (total, value) in sum.iter_mut().zip(tap) {
                    *total += value * weight;
                }
            }
            out.push(sum);
        }
    }
    out
}

/// The gain of each colour channel at one noise coordinate, in `0..=2`.
fn shimmer_gains(streak: [f32; 2], drift: f32, amount: f32, seed: u32) -> [f32; 3] {
    std::array::from_fn(|channel| {
        let offset = channel as f32 * CHROMA_OFFSET;
        1.0 + amount * value_noise2(streak[0] + drift + offset, streak[1], seed)
    })
}

fn tint(warmth: f32) -> [f32; 3] {
    let target = if warmth >= 0.0 { WARM } else { COOL };
    target.map(|c| lerp(1.0, c, warmth.abs()))
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let threshold = params.slider_f32().clamp(0.0, 1.0);
    let ray_length = params.slider_f32().clamp(0.0, 1.0);
    let brightness = params.slider_f32().clamp(0.0, 5.0);
    let directional = params.popup() == 1;
    let source = params.point();
    let direction = params.angle() as f32;
    let decay = params.slider_f32().clamp(0.85, 0.999);
    let warmth = params.slider_f32().clamp(-1.0, 1.0);
    let shimmer = params.slider_f32().clamp(0.0, 1.0);
    let bloom = params.slider_f32().clamp(0.0, 2.0);
    let bloom_size = params.slider_f32().clamp(0.0, 100.0);
    let seed = params.slider().round() as i64 as u32;

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 || (brightness == 0.0 && bloom == 0.0) {
        return Ok(());
    }

    // Half-resolution highlight light. The fourth channel is unused.
    let highlights = downsample_half(frame.pixels, width, height, |pixel| {
        let [r, g, b] = highlight_light(pixel, threshold);
        [r, g, b, 0.0]
    });
    let (half_width, half_height) = (half(width), half(height));
    let longest = half_width.max(half_height) as f32;

    let shafts = if directional {
        let (sin, cos) = direction.to_radians().sin_cos();
        Shafts::Directional { travel: [sin, -cos], stride: ray_length * longest / TAPS as f32, across: PARALLEL_STREAKS / longest }
    } else {
        // A layer point is in continuous pixel coordinates, where whole numbers are pixel corners.
        Shafts::Radial { source: [source[0] as f32 * 0.5 - 0.5, source[1] as f32 * 0.5 - 0.5], reach: ray_length }
    };

    // Soften the light to about half a tap step first, so long shafts do not break into dots.
    let soften = (ray_length * longest / (4.0 * TAPS as f32)).round().min(6.0) as usize;
    let mut softened = highlights.clone();
    box_blur_pixels(&mut softened, half_width, half_height, soften, soften, 1, EdgeMode::Clamp);

    let mut bloomed = highlights;
    let bloom_radius = (bloom_size * frame.scale as f32 * 0.5).round() as usize;
    box_blur_pixels(&mut bloomed, half_width, half_height, bloom_radius, bloom_radius, 3, EdgeMode::Clamp);

    let colour = tint(warmth);
    let drift = (frame.time * SHIMMER_SPEED) as f32;
    let mut light = accumulate(&softened, half_width, half_height, shafts, &tap_weights(decay));
    for (i, (pixel, glow)) in light.iter_mut().zip(&bloomed).enumerate() {
        let (x, y) = ((i % half_width) as f32, (i / half_width) as f32);
        let gains = if shimmer > 0.0 { shimmer_gains(shafts.streak(x, y), drift, shimmer, seed) } else { [1.0; 3] };
        let rays: [f32; 3] = std::array::from_fn(|c| (pixel[c] * colour[c] * gains[c] * brightness * RAY_GAIN).min(1.0));
        let soft: [f32; 3] = std::array::from_fn(|c| glow[c] * colour[c] * bloom);
        let [r, g, b] = blend_screen(rays, soft);
        *pixel = [r, g, b, 0.0];
    }

    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let [r, g, b, _] = sample_half(&light, half_width, half_height, x, y);
            *pixel = screen_light(*pixel, [r, g, b]);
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

    /// Long rays alone: no bloom and no shimmer.
    const RAYS: [(&str, f64); 3] = [("ray_length", 1.0), ("bloom", 0.0), ("shimmer", 0.0)];

    fn rendered(time: f64, input: Vec<Pixel>, overrides: &[(&str, f64)]) -> Vec<Pixel> {
        let mut values = flat_defaults(MANIFEST, W, H);
        for (id, value) in overrides {
            values[flat_index(MANIFEST, id)] = *value;
        }
        let mut pixels = input;
        run(render, &mut pixels, W, H, time, &values);
        assert_finite(&pixels);
        pixels
    }

    /// Black with a white block high in the middle, around the default source.
    fn lamp() -> Vec<Pixel> {
        let mut pixels = solid(W, H, [0.0, 0.0, 0.0, 1.0]);
        for row in pixels.chunks_exact_mut(W).take(14).skip(8) {
            row[28..36].fill([1.0; 4]);
        }
        pixels
    }

    /// A pixel well below the lamp.
    fn below(pixels: &[Pixel]) -> Pixel {
        pixels[30 * W + 32]
    }

    fn with(extra: (&'static str, f64)) -> Vec<(&'static str, f64)> {
        let mut values = RAYS.to_vec();
        values.push(extra);
        values
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_heavenlyrays", "r_heavenlyrays", FLAT_PARAMS as usize);
    }

    #[test]
    fn no_highlights_or_no_light_changes_nothing() {
        let input = gradient(W, H);
        assert_eq!(bits(&input), bits(&rendered(0.0, input.clone(), &[("threshold", 1.0)])));
        assert_eq!(bits(&input), bits(&rendered(0.0, input.clone(), &[("brightness", 0.0), ("bloom", 0.0)])));
    }

    #[test]
    fn rays_reach_only_as_far_as_the_ray_length() {
        assert!(below(&rendered(0.0, lamp(), &RAYS))[0] > 0.05);
        assert_eq!(below(&rendered(0.0, lamp(), &with(("ray_length", 0.0))))[0], 0.0);
    }

    #[test]
    fn directional_shafts_only_travel_one_way() {
        let out = rendered(0.0, lamp(), &with(("mode", 1.0)));
        assert!(below(&out)[0] > 0.05, "light falls below the lamp");
        assert_eq!(out[2 * W + 32][0], 0.0, "and none rises above it");
    }

    #[test]
    fn warmth_tints_the_light() {
        let warm = below(&rendered(0.0, lamp(), &with(("warmth", 1.0))));
        let cool = below(&rendered(0.0, lamp(), &with(("warmth", -1.0))));
        assert!(warm[0] > warm[2]);
        assert!(cool[2] > cool[0]);
    }

    #[test]
    fn shimmer_fringes_the_shafts_and_moves_with_time() {
        let neutral = with(("warmth", 0.0));
        let mut moving = neutral.clone();
        moving.push(("shimmer", 1.0));
        let still = rendered(0.0, lamp(), &neutral);
        assert!(still.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
        let first = rendered(0.0, lamp(), &moving);
        assert!(max_abs_diff(&still, &first) > 0.01);
        assert!(first.iter().any(|p| (p[0] - p[2]).abs() > 1e-3));
        assert_ne!(bits(&first), bits(&rendered(0.5, lamp(), &moving)));
    }

    #[test]
    fn bloom_glows_around_the_light_only() {
        let out = rendered(0.0, lamp(), &[("brightness", 0.0), ("bloom", 1.0), ("bloom_size", 8.0)]);
        assert!(out[10 * W + 40][0] > 0.005, "just beside the lamp");
        assert!(out[47 * W][0] < 1e-6, "not in the far corner");
    }

    #[test]
    fn light_is_only_added_and_rendering_is_deterministic() {
        let input = gradient(W, H);
        let out = rendered(0.25, input.clone(), &[("threshold", 0.3)]);
        assert!(input.iter().zip(&out).all(|(a, b)| (0..4).all(|c| b[c] >= a[c])));
        assert_eq!(bits(&out), bits(&rendered(0.25, input, &[("threshold", 0.3)])));
    }
}
'@

Write-Host ''
Write-Host 'Done: 8 crates. Next: cargo test --workspace, then python package.py'
