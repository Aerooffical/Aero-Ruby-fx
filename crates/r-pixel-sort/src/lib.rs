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
