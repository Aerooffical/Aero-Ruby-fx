//! A sine lookup table, so a per-pixel wave costs a table read instead of a trig call.

use std::f64::consts::TAU;

const TABLE_SIZE: usize = 4096;

/// One period of sine, linearly interpolated. Deterministic and free of libm calls in the loop.
pub struct SinTable {
    values: Vec<f32>,
}

impl SinTable {
    pub fn new() -> Self {
        // One extra entry so the last interval interpolates to the first value again.
        let values = (0..=TABLE_SIZE).map(|i| (i as f64 / TABLE_SIZE as f64 * TAU).sin() as f32).collect();
        Self { values }
    }

    /// `sin(2π · turns)`: `turns` is in cycles, so 1.0 is a full period.
    pub fn sin_turns(&self, turns: f32) -> f32 {
        let wrapped = turns - turns.floor();
        let position = wrapped * TABLE_SIZE as f32;
        let index = (position as usize).min(TABLE_SIZE - 1);
        let fraction = position - index as f32;
        self.values[index] + (self.values[index + 1] - self.values[index]) * fraction
    }

    /// `cos(2π · turns)`.
    pub fn cos_turns(&self, turns: f32) -> f32 {
        self.sin_turns(turns + 0.25)
    }
}

impl Default for SinTable {
    fn default() -> Self {
        Self::new()
    }
}
