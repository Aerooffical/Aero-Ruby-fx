//! `R_Flicker`: exposure flicker. Every frame gets one exposure multiplier `1 + Amplitude * w`,
//! where `w` in `[-1, 1]` comes from the chosen waveform at `Frequency` Hz:
//!
//! * `Random` holds a deterministic random level (a hash of `Seed` and the step number) for
//!   `1 / Frequency` seconds, then jumps to the next one.
//! * `Sine`, `Square` and `Sawtooth` are the periodic waveforms.
//!
//! `Color Flicker` then gives each channel its own per-frame jitter of up to
//! `Color Flicker * Amplitude` around that multiplier, so `Amplitude 0` is always a no-op and
//! `Color Flicker 0` scales all channels together.
//!
//! A gain on premultiplied RGB equals the same gain on straight RGB (alpha is untouched), so the
//! multiplier is applied to the premultiplied channels directly; no divide by alpha is needed.

use std::f64::consts::TAU;

use aero_ruby_common::{Frame, Params, declare_effect, frame_key, hash_coords, hash_f32};

const FLAT_PARAMS: i32 = 5;

/// Keeps a time that is a hair below a step boundary (24 fps times like 0.125 s) on the right side of it.
const STEP_EPSILON: f64 = 1e-4;

/// Mixed into the hash of the per-channel jitter so it is unrelated to the waveform's hash.
const COLOR_SALT: u32 = 0x0043_4f4c;

const MANIFEST: &str = r#"{
  "api": 1,
  "id": "com.aero.ruby.r_flicker",
  "name": "r_flicker",
  "category": "Ruby",
  "version": "0.1.0",
  "author": "Aero",
  "description": "Flickers the exposure from frame to frame with a random, sine, square or sawtooth pattern, optionally per colour channel.",
  "params": [
    {"id": "amplitude", "name": "Amplitude", "type": "slider", "default": 0.25, "min": 0, "max": 1, "decimals": 3},
    {"id": "frequency", "name": "Frequency", "type": "slider", "default": 12, "min": 0.1, "max": 30, "decimals": 2},
    {"id": "mode", "name": "Mode", "type": "popup", "options": ["Random", "Sine", "Square", "Sawtooth"], "default": 0},
    {"id": "color_flicker", "name": "Color Flicker", "type": "slider", "default": 0, "min": 0, "max": 1, "decimals": 2},
    {"id": "seed", "name": "Seed", "type": "slider", "default": 0, "min": 0, "max": 100000, "decimals": 0}
  ]
}"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Random,
    Sine,
    Square,
    Sawtooth,
}

impl Mode {
    fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Sine,
            2 => Self::Square,
            3 => Self::Sawtooth,
            _ => Self::Random,
        }
    }
}

/// The waveform at layer `time`, in `[-1, 1]`. Computed once per frame, so the one `sin` is not
/// in a pixel loop.
fn waveform(mode: Mode, time: f64, frequency: f64, seed: u32) -> f32 {
    let cycles = time * frequency;
    let phase = cycles - cycles.floor();
    match mode {
        Mode::Random => {
            let step = (cycles + STEP_EPSILON).floor() as i64;
            hash_f32(hash_coords(seed, step as u32, (step >> 32) as u32, 0)) * 2.0 - 1.0
        }
        Mode::Sine => (TAU * cycles).sin() as f32,
        Mode::Square => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        Mode::Sawtooth => (2.0 * phase - 1.0) as f32,
    }
}

/// The exposure multiplier of each of the red, green and blue channels for this frame.
fn exposures(amplitude: f32, wave: f32, color_flicker: f32, seed: u32, time: f64) -> [f32; 3] {
    let key = frame_key(time);
    let base = 1.0 + amplitude * wave;
    std::array::from_fn(|channel| {
        let jitter = hash_f32(hash_coords(seed ^ COLOR_SALT, key, channel as u32, 0)) * 2.0 - 1.0;
        (base + color_flicker * amplitude * jitter).max(0.0)
    })
}

fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
    let amplitude = params.slider_f32().clamp(0.0, 1.0);
    let frequency = params.slider();
    let mode = Mode::from_index(params.popup());
    let color_flicker = params.slider_f32().clamp(0.0, 1.0);
    let seed = params.slider().round() as i64 as u32;

    if amplitude == 0.0 {
        return Ok(());
    }
    let wave = waveform(mode, frame.time, frequency, seed);
    let gain = exposures(amplitude, wave, color_flicker, seed, frame.time);
    for pixel in frame.pixels.iter_mut() {
        pixel[0] *= gain[0];
        pixel[1] *= gain[1];
        pixel[2] *= gain[2];
    }
    Ok(())
}

declare_effect! { manifest: MANIFEST, params: FLAT_PARAMS, render: render }

#[cfg(test)]
mod tests {
    use super::*;
    use aero_ruby_common::testing::{bits, check_manifest, flat_defaults, flat_index, gradient, run, solid};

    const W: usize = 16;
    const H: usize = 12;

    fn values_with(overrides: &[(&str, f64)]) -> Vec<f64> {
        let mut values = flat_defaults(MANIFEST, W, H);
        for (id, value) in overrides {
            values[flat_index(MANIFEST, id)] = *value;
        }
        values
    }

    /// The exposure the effect applied to a mid-grey opaque frame, per channel.
    fn exposure_at(time: f64, overrides: &[(&str, f64)]) -> [f32; 3] {
        let mut pixels = solid(W, H, [0.5, 0.5, 0.5, 1.0]);
        run(render, &mut pixels, W, H, time, &values_with(overrides));
        assert!(pixels.iter().all(|p| *p == pixels[0]), "a frame-level exposure is the same everywhere");
        [pixels[0][0] / 0.5, pixels[0][1] / 0.5, pixels[0][2] / 0.5]
    }

    #[test]
    fn manifest_follows_the_conventions() {
        check_manifest(MANIFEST, "r_flicker", "r_flicker", FLAT_PARAMS as usize);
    }

    #[test]
    fn zero_amplitude_is_the_identity() {
        let input = gradient(W, H);
        let mut output = input.clone();
        run(render, &mut output, W, H, 0.3, &values_with(&[("amplitude", 0.0), ("color_flicker", 1.0)]));
        assert_eq!(bits(&input), bits(&output));
    }

    #[test]
    fn gain_scales_colour_and_leaves_alpha_alone() {
        let input = gradient(W, H);
        let mut output = input.clone();
        // Square wave at 1 Hz: high for the first half second.
        run(render, &mut output, W, H, 0.25, &values_with(&[("mode", 2.0), ("frequency", 1.0), ("amplitude", 0.4)]));
        for (before, after) in input.iter().zip(&output) {
            assert_eq!(before[3], after[3]);
            for channel in 0..3 {
                assert!((after[channel] - before[channel] * 1.4).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn periodic_modes_follow_their_waveforms() {
        let square = [("mode", 2.0), ("frequency", 1.0), ("amplitude", 0.5)];
        assert!((exposure_at(0.25, &square)[0] - 1.5).abs() < 1e-6);
        assert!((exposure_at(0.75, &square)[0] - 0.5).abs() < 1e-6);

        let saw = [("mode", 3.0), ("frequency", 1.0), ("amplitude", 0.5)];
        assert!((exposure_at(0.0, &saw)[0] - 0.5).abs() < 1e-6);
        assert!((exposure_at(0.5, &saw)[0] - 1.0).abs() < 1e-6);

        let sine = [("mode", 1.0), ("frequency", 1.0), ("amplitude", 0.5)];
        assert!((exposure_at(0.25, &sine)[0] - 1.5).abs() < 1e-5);
        assert!((exposure_at(0.75, &sine)[0] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn random_mode_is_seeded_holds_for_a_step_and_stays_in_range() {
        let random = |seed: f64| [("mode", 0.0), ("frequency", 1.0), ("amplitude", 0.5), ("seed", seed)];
        // Same step, same level; the next step is a new draw.
        assert_eq!(exposure_at(0.2, &random(7.0)), exposure_at(0.7, &random(7.0)));
        let levels: Vec<f32> = (0..24).map(|step| exposure_at(step as f64 + 0.5, &random(7.0))[0]).collect();
        assert!(levels.iter().all(|v| (0.5..=1.5).contains(v)));
        assert!(levels.windows(2).any(|pair| pair[0] != pair[1]), "the level changes between steps");
        let other: Vec<f32> = (0..24).map(|step| exposure_at(step as f64 + 0.5, &random(8.0))[0]).collect();
        assert_ne!(levels, other, "another seed gives another sequence");
        assert_eq!(levels, (0..24).map(|step| exposure_at(step as f64 + 0.5, &random(7.0))[0]).collect::<Vec<_>>());
    }

    #[test]
    fn colour_flicker_splits_the_channels_only_when_asked() {
        let steady = exposure_at(0.4, &[("amplitude", 0.5), ("color_flicker", 0.0)]);
        assert_eq!(steady[0], steady[1]);
        assert_eq!(steady[1], steady[2]);
        let split = exposure_at(0.4, &[("amplitude", 0.5), ("color_flicker", 1.0)]);
        assert!(split[0] != split[1] || split[1] != split[2]);
        assert!(split.iter().all(|v| *v >= 0.0));
    }
}
