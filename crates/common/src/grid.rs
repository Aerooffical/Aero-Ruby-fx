//! A coarse grid of 2D vectors, bilinearly interpolated per pixel: smooth displacement fields
//! (noise, waves) are evaluated once per grid node instead of once per pixel.

/// Vectors at every `step`-th pixel of a `width` x `height` buffer.
pub struct DisplacementGrid {
    values: Vec<[f32; 2]>,
    cols: usize,
    rows: usize,
    step: f32,
}

impl DisplacementGrid {
    /// Evaluates `field(x, y)` (buffer pixel coordinates) at every node of a grid that covers the buffer.
    pub fn build(width: usize, height: usize, step: usize, mut field: impl FnMut(f32, f32) -> [f32; 2]) -> Self {
        let step = step.max(1);
        let cols = width.saturating_sub(1) / step + 2;
        let rows = height.saturating_sub(1) / step + 2;
        let mut values = Vec::with_capacity(cols * rows);
        for gy in 0..rows {
            for gx in 0..cols {
                values.push(field((gx * step) as f32, (gy * step) as f32));
            }
        }
        Self { values, cols, rows, step: step as f32 }
    }

    /// The interpolated vector at buffer pixel (`x`, `y`); outside the buffer it extrapolates the border cell.
    pub fn at(&self, x: f32, y: f32) -> [f32; 2] {
        let (gx, gy) = (x / self.step, y / self.step);
        let gx0 = (gx.floor().max(0.0) as usize).min(self.cols - 2);
        let gy0 = (gy.floor().max(0.0) as usize).min(self.rows - 2);
        let tx = (gx - gx0 as f32).clamp(0.0, 1.0);
        let ty = (gy - gy0 as f32).clamp(0.0, 1.0);
        let node = |ix: usize, iy: usize| self.values[iy * self.cols + ix];
        let (a, b, c, d) = (node(gx0, gy0), node(gx0 + 1, gy0), node(gx0, gy0 + 1), node(gx0 + 1, gy0 + 1));
        let mix = |i: usize| {
            let top = a[i] + (b[i] - a[i]) * tx;
            let bottom = c[i] + (d[i] - c[i]) * tx;
            top + (bottom - top) * ty
        };
        [mix(0), mix(1)]
    }
}
