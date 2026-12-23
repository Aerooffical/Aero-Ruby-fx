//! `R_WarpChroma`: chromatic warp. The red, green and blue channels are zoomed, shifted and rotated
//! independently around the frame centre, and a radial falloff weights the warp toward the edges.
//!
//! `Z Dist` is the zoom of the whole image and `Shift X/Y` and `Rotate` its offset and turn; the
//! `Red`, `Green` and `Blue` multipliers scale all three per channel (zoom is `1 + (Z Dist - 1) *
//! multiplier`), so the channels drift apart where the multipliers differ.

use aero_ruby_common::{EdgeMode, Frame, Params, Pixel, declare_effect, sample_bilinear_rgba};

const FLAT_PARAMS: i32 = 9;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_warp_chroma",
  "name": "r_warpchroma",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Zooms, shifts and rotates the red, green and blue channels independently around the frame centre, with a radial falloff.",
  "params": [
    {"id": "z_dist", "name": "Z Dist", "type": "slider", "default": 1.03, "min": 0.5, "max": 2.0, "sliderMin": 0.9, "sliderMax": 1.2, "decimals": 3},
    {"id": "shift_x", "name": "Shift X", "type": "slider", "default": 0, "min": -2000, "max": 2000, "sliderMin": -100, "sliderMax": 100, "decimals": 1},
    {"id": "shift_y", "name": "Shift Y", "type": "slider", "default": 0, "min": -2000, "max": 2000, "sliderMin": -100, "sliderMax": 100, "decimals": 1},
    {"id": "rotate", "name": "Rotate", "type": "angle", "default": 0},
    {"id": "red", "name": "Red", "type": "slider", "default": 1.05, "min": -4, "max": 4, "sliderMin": 0, "sliderMax": 2, "decimals": 3},
    {"id": "green", "name": "Green", "type": "slider", "default": 1.0, "min": -4, "max": 4, "sliderMin": 0, "sliderMax": 2, "decimals": 3},
    {"id": "blue", "name": "Blue", "type": "slider", "default": 0.95, "min": -4, "max": 4, "sliderMin": 0, "sliderMax": 2, "decimals": 3},
    {"id": "falloff", "name": "Falloff", "type": "slider", "default": 0.5, "min": 0, "max": 1, "decimals": 2},
    {"id": "edge_mode", "name": "Edge Mode", "type": "popup", "options": ["Clamp", "Reflect", "Wrap"], "default": 0}
  ]
}"#;

/// Where a channel looks: `source = center + matrix * (pixel - center) + offset`.
struct ChannelTransform {
    matrix: [f32; 4],
    offset: [f32; 2],
}

fn channel_transform(z_dist: f32, shift: [f32; 2], rotate: f32, strength: f32, scale: f32) -> ChannelTransform {
    let zoom = (1.0 + (z_dist - 1.0) * strength).max(0.01);
    let (sin, cos) = (rotate * strength).to_radians().sin_cos();
    let inverse = 1.0 / zoom;
    ChannelTransform {
        matrix: [cos * inverse, sin * inverse, -sin * inverse, cos * inverse],
        offset: [-shift[0] * scale * strength, -shift[1] * scale * strength],
    }
}

struct Warp<'a> {
    source: &'a [Pixel],
    width: usize,
    height: usize,
    mode: EdgeMode,
    center: (f32, f32),
    transforms: [ChannelTransform; 3],
    falloff: f32,
    inverse_radius: f32,
}

impl Warp<'_> {
    /// 1 everywhere with no falloff; with falloff the warp fades toward the centre.
    fn weight(&self, dx: f32, dy: f32) -> f32 {
        if self.falloff <= 0.0 {
            return 1.0;
        }
        let radius = (dx * dx + dy * dy).sqrt() * self.inverse_radius;
        1.0 - self.falloff + self.falloff * radius.min(1.0)
    }

    fn pixel(&self, x: f32, y: f32) -> Pixel {
        let (dx, dy) = (x - self.center.0, y - self.center.1);
        let weight = self.weight(dx, dy);
        let mut out = [0.0; 4];
        for (channel, transform) in self.transforms.iter().enumerate() {
            let source_x = self.center.0 + transform.matrix[0] * dx + transform.matrix[1] * dy + transform.offset[0];
            let source_y = self.center.1 + transform.matrix[2] * dx + transform.matrix[3] * dy + transform.offset[1];
            let sample = sample_bilinear_rgba(
                self.source,
                self.width,
                self.height,
                x + (source_x - x) * weight,
                y + (source_y - y) * weight,
                self.mode,
            );
            out[channel] = sample[channel];
            out[3] = out[3].max(sample[3]);
        }
        out
    }
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let z_dist = params.slider_f32();
    let shift = [params.slider_f32(), params.slider_f32()];
    let rotate = params.angle() as f32;
    let strength = [params.slider_f32(), params.slider_f32(), params.slider_f32()];
    let falloff = params.slider_f32().clamp(0.0, 1.0);
    let mode = EdgeMode::from_index(params.popup());

    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 {
        return Ok(());
    }
    let scale = frame.scale as f32;
    let center = frame.center();
    let source = frame.pixels.to_vec();
    let warp = Warp {
        source: &source,
        width,
        height,
        mode,
        center,
        transforms: std::array::from_fn(|channel| channel_transform(z_dist, shift, rotate, strength[channel], scale)),
        falloff,
        inverse_radius: 1.0 / (center.0 * center.0 + center.1 * center.1).sqrt().max(1.0),
    };
    for (y, row) in frame.pixels.chunks_exact_mut(width).enumerate() {
        for (x, out) in row.iter_mut().enumerate() {
            *out = warp.pixel(x as f32, y as f32);
        }
    }
    Ok(())
}

declare_effect! { manifest: MANIFEST, params: FLAT_PARAMS, render: render }

#[cfg(test)]
mod tests {
    use super::*;
    use aero_ruby_common::testing::{assert_finite, bits, check_manifest, flat_defaults, flat_index, gradient, max_abs_diff, ramp_x, run, solid};

    const W: usize = 48;
    const H: usize = 32;

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_warp_chroma", "r_warpchroma", FLAT_PARAMS as usize);
    }

    #[test]
    fn no_zoom_shift_or_rotation_is_the_identity() {
        let input = gradient(W, H);
        let mut output = input.clone();
        let mut values = flat_defaults(MANIFEST, W, H);
        values[flat_index(MANIFEST, "z_dist")] = 1.0;
        run(render, &mut output, W, H, 0.0, &values);
        assert!(max_abs_diff(&input, &output) < 1e-6);
    }

    #[test]
    fn channels_drift_apart_toward_the_edges_but_not_at_the_centre() {
        // On a grey ramp the red/blue difference after the warp measures the channel drift.
        let mut image = ramp_x(W, H);
        let mut values = flat_defaults(MANIFEST, W, H);
        values[flat_index(MANIFEST, "z_dist")] = 1.2;
        run(render, &mut image, W, H, 0.0, &values);
        assert_finite(&image);
        let spread = |x: usize| {
            let p = image[(H / 2) * W + x];
            (p[0] - p[2]).abs()
        };
        assert!(spread(2) > 1e-3, "edge spread {}", spread(2));
        assert!(spread(W / 2) < spread(2) / 5.0);
    }

    #[test]
    fn rendering_is_deterministic_and_transparent_stays_transparent() {
        let values = flat_defaults(MANIFEST, W, H);
        let (mut a, mut b) = (gradient(W, H), gradient(W, H));
        run(render, &mut a, W, H, 0.5, &values);
        run(render, &mut b, W, H, 0.5, &values);
        assert_eq!(bits(&a), bits(&b));

        let mut empty = solid(W, H, [0.0; 4]);
        run(render, &mut empty, W, H, 0.0, &values);
        assert!(empty.iter().all(|p| *p == [0.0; 4]));
    }
}
