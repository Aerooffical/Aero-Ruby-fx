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
