//! Colour helpers. EffectCraft hands plug-ins **premultiplied** RGBA `f32`: unpremultiply before any
//! colour, luma or HSV math and premultiply again before writing a pixel back.

use crate::Pixel;

/// Alpha at or below this counts as fully transparent when unpremultiplying.
pub const ALPHA_EPSILON: f32 = 1e-6;

/// Rec. 709 luminance of straight (not premultiplied) RGB.
pub fn luma(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// The straight RGB of a premultiplied pixel, or `None` when it is (nearly) fully transparent.
pub fn unpremultiply(pixel: Pixel) -> Option<[f32; 3]> {
    let alpha = pixel[3];
    if alpha <= ALPHA_EPSILON {
        return None;
    }
    Some([pixel[0] / alpha, pixel[1] / alpha, pixel[2] / alpha])
}

/// A premultiplied pixel from straight RGB and an alpha.
pub fn premultiply(rgb: [f32; 3], alpha: f32) -> Pixel {
    [rgb[0] * alpha, rgb[1] * alpha, rgb[2] * alpha, alpha]
}

/// Straight RGB to hue, saturation and value. Hue is in `[0, 1)`; value keeps values above 1 (32 bpc).
pub fn rgb_to_hsv(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if delta <= 1e-8 || max <= 1e-8 {
        return [0.0, 0.0, max];
    }
    let mut hue = if max == r {
        (g - b) / delta
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    if hue < 0.0 {
        hue += 6.0;
    }
    [hue / 6.0, delta / max, max]
}

/// Hue (any value, it wraps), saturation and value to straight RGB.
pub fn hsv_to_rgb(hsv: [f32; 3]) -> [f32; 3] {
    let [hue, saturation, value] = hsv;
    let sector = (hue - hue.floor()) * 6.0;
    let index = sector.floor();
    let fraction = sector - index;
    let p = value * (1.0 - saturation);
    let q = value * (1.0 - saturation * fraction);
    let t = value * (1.0 - saturation * (1.0 - fraction));
    match index as u32 {
        0 => [value, t, p],
        1 => [q, value, p],
        2 => [p, value, t],
        3 => [p, q, value],
        4 => [t, p, value],
        _ => [value, p, q],
    }
}

fn screen_channel(dst: f32, src: f32) -> f32 {
    // `dst + src * (1 - dst)`: the same as `1 - (1 - dst)(1 - src)`, but adding a non-negative
    // term means rounding can never leave the result below `dst`. A destination above 1 (32 bpc)
    // is treated as 1 inside the product, so it is never darkened either.
    dst + src * (1.0 - dst.clamp(0.0, 1.0))
}

/// Screen blend of straight RGB: `1 - (1 - dst)(1 - src)`, with `src` limited to `0..=1`.
pub fn blend_screen(dst: [f32; 3], src: [f32; 3]) -> [f32; 3] {
    let src = src.map(|c| c.clamp(0.0, 1.0));
    [screen_channel(dst[0], src[0]), screen_channel(dst[1], src[1]), screen_channel(dst[2], src[2])]
}

/// Additive blend of straight RGB.
pub fn blend_add(dst: [f32; 3], src: [f32; 3]) -> [f32; 3] {
    [dst[0] + src[0], dst[1] + src[1], dst[2] + src[2]]
}

/// How strongly a pixel counts as a highlight, from 0 (luma at or below `threshold`) to 1 (white).
pub fn highlight_gain(pixel: Pixel, threshold: f32) -> f32 {
    let Some(rgb) = unpremultiply(pixel) else {
        return 0.0;
    };
    ((luma(rgb) - threshold) / (1.0 - threshold).max(1e-3)).clamp(0.0, 1.0)
}

/// The light a highlight emits: its straight colour scaled by [`highlight_gain`] and by its alpha
/// (a half-transparent highlight emits half as much).
pub fn highlight_light(pixel: Pixel, threshold: f32) -> [f32; 3] {
    let gain = highlight_gain(pixel, threshold);
    if gain <= 0.0 {
        return [0.0; 3];
    }
    let Some(rgb) = unpremultiply(pixel) else {
        return [0.0; 3];
    };
    let weight = gain * pixel[3];
    [rgb[0] * weight, rgb[1] * weight, rgb[2] * weight]
}

/// Screens a layer of light (premultiplied RGB, `0..=1`) over a premultiplied pixel.
///
/// The light layer has alpha equal to its strongest channel, so its straight colour is the light
/// divided by that alpha. Working the W3C compositing formula for the Screen blend through with
/// that layer gives `dst + light - dst * light` for the premultiplied result, so no per-pixel
/// unpremultiply is needed. The light also brightens the alpha, so glows reach past the edge of
/// the layer.
pub fn screen_light(dst: Pixel, light: [f32; 3]) -> Pixel {
    let light = light.map(|c| c.clamp(0.0, 1.0));
    let light_alpha = light[0].max(light[1]).max(light[2]);
    [
        screen_channel(dst[0], light[0]),
        screen_channel(dst[1], light[1]),
        screen_channel(dst[2], light[2]),
        dst[3] + light_alpha * (1.0 - dst[3]).max(0.0),
    ]
}
