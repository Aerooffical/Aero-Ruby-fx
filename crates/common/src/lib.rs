//! Shared plumbing for the Aero Ruby EffectCraft plug-ins (WebAssembly ABI 1, see EffectCraft's
//! `docs/plugins.md`).
//!
//! An effect crate is a `cdylib` that writes its manifest, a render function and one
//! [`declare_effect!`] call:
//!
//! ```ignore
//! use aero_ruby_common::{Frame, Params, declare_effect};
//!
//! const MANIFEST: &str = r#"{ "api": 1, ... }"#;
//!
//! fn render(frame: &mut Frame<'_>, params: &mut Params<'_>) -> Result<(), i32> {
//!     let amount = params.slider();
//!     // ...
//!     Ok(())
//! }
//!
//! declare_effect! { manifest: MANIFEST, params: 1, render: render }
//! ```
//!
//! Pixels are premultiplied RGBA `f32`, processed in place. Parameters arrive flattened to `f64`
//! in the order the manifest declares them: slider, angle, checkbox and popup take one value, a
//! point two (already in buffer pixels) and a colour four (RGBA 0-1).
//!
//! Sandbox rules every effect follows: no host imports, bit-identical output for identical
//! inputs (all randomness is a hash of the frame key, position and a seed), no trigonometry in
//! per-pixel loops, and separable or tap-limited kernels instead of naive 2D convolutions.

use std::cell::RefCell;

pub mod blur;
pub mod color;
pub mod grid;
pub mod hash;
pub mod math;
pub mod noise;
pub mod sample;
pub mod scale;
#[cfg(test)]
mod tests;
#[cfg(feature = "test-support")]
pub mod testing;
pub mod wave;

pub use blur::{box_blur_pixels, box_blur_plane};
pub use color::{ALPHA_EPSILON, blend_add, blend_screen, highlight_gain, highlight_light, hsv_to_rgb, luma, premultiply, rgb_to_hsv, screen_light, unpremultiply};
pub use grid::DisplacementGrid;
pub use hash::{frame_key, hash_combine, hash_coords, hash_f32, hash_u32};
pub use math::{fract, lerp, lerp_pixel, smoothstep};
pub use noise::{fbm2, fbm2_animated, value_noise2};
pub use sample::{EdgeMode, sample_bilinear_rgba, sample_bilinear_zero};
pub use scale::{downsample_half, half, sample_half};
pub use wave::SinTable;

/// The vendor written into every manifest's `author`.
pub const AUTHOR: &str = "Aero";

/// The Effects & Presets category every Aero Ruby effect is listed under.
pub const CATEGORY: &str = "Ruby";

/// One premultiplied RGBA pixel.
pub type Pixel = [f32; 4];

/// The layer's pixels for one render call, processed in place.
pub struct Frame<'a> {
    /// Row-major, `width * height` pixels.
    pub pixels: &'a mut [Pixel],
    pub width: usize,
    pub height: usize,
    /// Layer time in seconds.
    pub time: f64,
    /// Buffer pixels per layer pixel (below 1 in a reduced-resolution preview).
    pub scale: f64,
}

impl Frame<'_> {
    /// The index of pixel (`x`, `y`) in [`Frame::pixels`].
    pub fn index(&self, x: usize, y: usize) -> usize {
        y * self.width + x
    }

    /// The centre of the buffer, in the coordinates the samplers use (whole numbers are pixel centres).
    pub fn center(&self) -> (f32, f32) {
        ((self.width as f32 - 1.0) * 0.5, (self.height as f32 - 1.0) * 0.5)
    }
}

/// A cursor over the flattened parameter values; read them in manifest order.
pub struct Params<'a> {
    values: &'a [f64],
    next: usize,
}

impl<'a> Params<'a> {
    pub fn new(values: &'a [f64]) -> Self {
        Self { values, next: 0 }
    }

    fn take(&mut self) -> f64 {
        let value = self.values.get(self.next).copied().unwrap_or(0.0);
        self.next += 1;
        value
    }

    /// A `slider`.
    pub fn slider(&mut self) -> f64 {
        self.take()
    }

    /// A `slider`, as `f32`.
    pub fn slider_f32(&mut self) -> f32 {
        self.take() as f32
    }

    /// An `angle`, in degrees.
    pub fn angle(&mut self) -> f64 {
        self.take()
    }

    /// A `checkbox`.
    pub fn checkbox(&mut self) -> bool {
        self.take() != 0.0
    }

    /// A `popup`: the 0-based index of the chosen option.
    pub fn popup(&mut self) -> usize {
        self.take().round().max(0.0) as usize
    }

    /// A `point`, in buffer pixels.
    pub fn point(&mut self) -> [f64; 2] {
        [self.take(), self.take()]
    }

    /// A `color`, straight RGBA 0-1.
    pub fn color(&mut self) -> [f32; 4] {
        [self.take() as f32, self.take() as f32, self.take() as f32, self.take() as f32]
    }
}

thread_local! {
    static BUF: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// `ec_alloc`: one reusable, 8-byte-aligned buffer for the parameters and the pixels.
pub fn alloc(bytes: i32) -> i32 {
    BUF.with(|buf| {
        let mut buf = buf.borrow_mut();
        let words = (bytes.max(0) as usize).div_ceil(8);
        if buf.len() < words {
            buf.resize(words, 0);
        }
        buf.as_mut_ptr() as i32
    })
}

/// The pixels the host put at `pixels`, as a [`Frame`].
///
/// # Safety
/// `pixels` must be the address of `width * height` initialised, 4-byte-aligned RGBA `f32`
/// pixels inside the buffer [`alloc`] returned, and nothing else may use them while the frame
/// lives. The host guarantees this for the arguments of `ec_render`.
pub unsafe fn frame_from_raw<'a>(pixels: i32, width: i32, height: i32, time: f64, scale: f64) -> Frame<'a> {
    let (width, height) = (width.max(0) as usize, height.max(0) as usize);
    // SAFETY: the caller promises `pixels` addresses `width * height` valid pixels.
    let pixels = unsafe { std::slice::from_raw_parts_mut(pixels as u32 as usize as *mut Pixel, width * height) };
    Frame { pixels, width, height, time, scale }
}

/// The `count` parameter values the host put at `params`.
///
/// # Safety
/// `params` must be the address of `count` initialised, 8-byte-aligned `f64`s inside the buffer
/// [`alloc`] returned. The host guarantees this for the arguments of `ec_render`.
pub unsafe fn params_from_raw<'a>(params: i32, count: i32) -> &'a [f64] {
    // SAFETY: the caller promises `params` addresses `count` valid `f64`s.
    unsafe { std::slice::from_raw_parts(params as u32 as usize as *const f64, count.max(0) as usize) }
}

/// Exports the `ec_*` functions of EffectCraft's WebAssembly ABI 1 for one effect.
///
/// * `manifest`: a `&'static str` holding the JSON manifest.
/// * `params`: how many flattened `f64` values the manifest's parameters make (slider, angle,
///   checkbox and popup 1, point 2, colour 4). A call with fewer fails and leaves the frame
///   unchanged.
/// * `render`: `fn(&mut Frame<'_>, &mut Params<'_>) -> Result<(), i32>`; an `Err` code is
///   returned to the host as a failed render (a code of 0 is reported as 1).
#[macro_export]
macro_rules! declare_effect {
    (manifest: $manifest:expr, params: $count:expr, render: $render:path $(,)?) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn ec_api_version() -> i32 {
            1
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn ec_manifest_ptr() -> i32 {
            let manifest: &'static str = $manifest;
            manifest.as_ptr() as i32
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn ec_manifest_len() -> i32 {
            let manifest: &'static str = $manifest;
            manifest.len() as i32
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn ec_alloc(bytes: i32) -> i32 {
            $crate::alloc(bytes)
        }

        /// # Safety
        /// The host passes pointers into the buffer `ec_alloc` returned.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn ec_render(pixels: i32, width: i32, height: i32, params: i32, nparams: i32, time: f64, scale: f64) -> i32 {
            if nparams < $count {
                return 1;
            }
            // SAFETY: the host passes pointers into the buffer `ec_alloc` returned.
            let (mut frame, values) = unsafe { ($crate::frame_from_raw(pixels, width, height, time, scale), $crate::params_from_raw(params, nparams)) };
            let mut params = $crate::Params::new(values);
            match $render(&mut frame, &mut params) {
                Ok(()) => 0,
                Err(code) => code.max(1),
            }
        }
    };
}
