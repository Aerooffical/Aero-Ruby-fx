//! Helpers for the effect crates' unit tests (enabled by the `test-support` feature).

use crate::{Frame, Params, Pixel, premultiply};
use serde_json::Value;

/// A render function as `declare_effect!` takes it.
pub type RenderFn = fn(&mut Frame<'_>, &mut Params<'_>) -> Result<(), i32>;

fn parse(manifest: &str) -> Value {
    serde_json::from_str(manifest).expect("the manifest is valid JSON")
}

fn number(param: &Value, key: &str) -> f64 {
    param[key].as_f64().unwrap_or_else(|| panic!("parameter {} needs a numeric `{key}`", param["id"]))
}

/// Asserts the manifest follows the Aero Ruby conventions and EffectCraft's rules: API 1, id
/// `com.aero.ruby.<id_suffix>`, name `display_name`, category `Ruby`, author `Aero`, unique
/// parameter ids, slider defaults inside their range, popup defaults inside their options, and
/// `flat_params` flattened values.
pub fn check_manifest(manifest: &str, id_suffix: &str, display_name: &str, flat_params: usize) {
    let json = parse(manifest);
    assert_eq!(json["api"], 1);
    assert_eq!(json["id"], format!("com.aero.ruby.{id_suffix}"));
    assert_eq!(json["name"], display_name);
    assert_eq!(json["category"], crate::CATEGORY);
    assert_eq!(json["author"], crate::AUTHOR);
    assert!(json["version"].as_str().is_some(), "manifest needs a version");
    assert!(json["description"].as_str().is_some_and(|d| !d.is_empty()), "manifest needs a description");

    let params = json["params"].as_array().expect("manifest needs a params array");
    assert!(params.len() <= 256, "API 1 allows at most 256 parameters");
    let mut seen: Vec<&str> = Vec::new();
    let mut flat = 0;
    for param in params {
        let id = param["id"].as_str().expect("parameter needs an id");
        assert!(!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'), "bad parameter id {id}");
        assert!(!seen.contains(&id), "duplicate parameter id {id}");
        seen.push(id);
        assert!(param["name"].as_str().is_some_and(|n| !n.is_empty()), "parameter {id} needs a name");
        match param["type"].as_str().expect("parameter needs a type") {
            "slider" => {
                let (min, max, default) = (number(param, "min"), number(param, "max"), number(param, "default"));
                assert!(min <= default && default <= max, "slider {id}: default outside min..=max");
                if let (Some(lo), Some(hi)) = (param["sliderMin"].as_f64(), param["sliderMax"].as_f64()) {
                    assert!(lo <= hi, "slider {id}: sliderMin above sliderMax");
                }
                flat += 1;
            }
            "angle" => {
                number(param, "default");
                flat += 1;
            }
            "checkbox" => {
                assert!(param["default"].is_boolean(), "checkbox {id} needs a boolean default");
                flat += 1;
            }
            "popup" => {
                let options = param["options"].as_array().expect("popup needs options");
                let default = param["default"].as_u64().expect("popup needs an index default");
                assert!((default as usize) < options.len(), "popup {id}: default outside the options");
                flat += 1;
            }
            "point" => {
                assert_eq!(param["default"].as_array().map(Vec::len), Some(2), "point {id} needs a 2-value default");
                flat += 2;
            }
            "color" => {
                assert_eq!(param["default"].as_array().map(Vec::len), Some(4), "color {id} needs a 4-value default");
                flat += 4;
            }
            other => panic!("unsupported parameter type {other}"),
        }
    }
    assert_eq!(flat, flat_params, "flattened parameter count");
}

/// The manifest's default values, flattened as the host passes them. A point's default is a
/// fraction of the layer, so it becomes buffer pixels for a `width` x `height` buffer.
pub fn flat_defaults(manifest: &str, width: usize, height: usize) -> Vec<f64> {
    let json = parse(manifest);
    let mut values = Vec::new();
    for param in json["params"].as_array().expect("params array") {
        let default = &param["default"];
        match param["type"].as_str().expect("type") {
            "checkbox" => values.push(if default.as_bool().expect("bool default") { 1.0 } else { 0.0 }),
            "point" => {
                values.push(default[0].as_f64().expect("point x") * width as f64);
                values.push(default[1].as_f64().expect("point y") * height as f64);
            }
            "color" => values.extend((0..4).map(|i| default[i].as_f64().expect("color channel"))),
            _ => values.push(default.as_f64().expect("numeric default")),
        }
    }
    values
}

/// Where the parameter `id` starts in the flattened values.
pub fn flat_index(manifest: &str, id: &str) -> usize {
    let json = parse(manifest);
    let mut index = 0;
    for param in json["params"].as_array().expect("params array") {
        if param["id"] == id {
            return index;
        }
        index += match param["type"].as_str().expect("type") {
            "point" => 2,
            "color" => 4,
            _ => 1,
        };
    }
    panic!("no parameter {id}");
}

/// Premultiplied test pixels with colour varying in both directions, a fully transparent corner
/// and a semi-transparent band, so alpha handling is exercised. Needs `width` and `height` of 8 or more.
pub fn gradient(width: usize, height: usize) -> Vec<Pixel> {
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (x as f32 / (width - 1) as f32, y as f32 / (height - 1) as f32);
            let alpha = if x < width / 8 && y < height / 8 {
                0.0
            } else if (x / 4 + y / 4) % 5 == 0 {
                0.6
            } else {
                1.0
            };
            pixels.push(premultiply([u, v, 1.0 - 0.5 * u * v], alpha));
        }
    }
    pixels
}

/// An opaque grey ramp from black on the left to white on the right (constant down each column).
pub fn ramp_x(width: usize, height: usize) -> Vec<Pixel> {
    let mut pixels = Vec::with_capacity(width * height);
    for _ in 0..height {
        for x in 0..width {
            let v = x as f32 / (width - 1) as f32;
            pixels.push([v, v, v, 1.0]);
        }
    }
    pixels
}

/// An opaque grey ramp from black at the top to white at the bottom (constant along each row).
pub fn ramp_y(width: usize, height: usize) -> Vec<Pixel> {
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        let v = y as f32 / (height - 1) as f32;
        pixels.extend(std::iter::repeat_n([v, v, v, 1.0], width));
    }
    pixels
}

/// A `width` x `height` buffer of one pixel.
pub fn solid(width: usize, height: usize, pixel: Pixel) -> Vec<Pixel> {
    vec![pixel; width * height]
}

/// Runs `render` on `pixels` at layer time `time` with the flattened `values`, scale 1.
pub fn run(render: RenderFn, pixels: &mut [Pixel], width: usize, height: usize, time: f64, values: &[f64]) {
    let mut frame = Frame { pixels, width, height, time, scale: 1.0 };
    let mut params = Params::new(values);
    render(&mut frame, &mut params).expect("render succeeds");
}

/// The bit patterns of every channel, for exact-equality checks.
pub fn bits(pixels: &[Pixel]) -> Vec<u32> {
    pixels.iter().flatten().map(|v| v.to_bits()).collect()
}

/// The largest absolute channel difference between two buffers.
pub fn max_abs_diff(a: &[Pixel], b: &[Pixel]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().flatten().zip(b.iter().flatten()).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

/// Asserts every channel is finite.
pub fn assert_finite(pixels: &[Pixel]) {
    assert!(pixels.iter().flatten().all(|v| v.is_finite()), "a channel is NaN or infinite");
}
