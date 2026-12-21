# Project: Aero Ruby — EffectCraft Wasm Plug-in Suite

## Identity & Naming Conventions
- **Vendor / Author:** `Aero`
- **Suite Name:** `Aero Ruby`
- **Effect Category:** `Ruby`
- **Effect Display Names:** `R_<EffectName>` in PascalCase (e.g., `R_WarpChroma`, `R_Flicker`, `R_Rays`).
- **Crate & Binary Names:** `r-<kebab-name>` for Cargo crates, outputting `r_<snake_name>.wasm` binaries (Cargo turns the hyphens of the crate name into underscores, so a spec line that shows a hyphen in a `.wasm` name still means the snake_case name).
- **Manifest IDs:** `com.aero.ruby.<effect_name>` in snake_case with the `r_` prefix, e.g. `com.aero.ruby.r_warp_chroma`.
- **Explicit Exclusions:** Do NOT implement Shake, Glow, or Motion Blur (`BlurMoCurves`)—those are already covered by existing plug-ins.

## Layout & Workflow
- Root `Cargo.toml` is a workspace (`members = ["crates/*"]`). `crates/common` (`aero-ruby-common`) holds the shared ABI plumbing and helpers; every effect is its own `cdylib` crate that ends in one `declare_effect!` call (EffectCraft WebAssembly ABI 1: `ec_api_version`, `ec_manifest_ptr`, `ec_manifest_len`, `ec_alloc`, `ec_render`).
- `package.py` runs `cargo build --release --target wasm32-unknown-unknown --workspace` and copies every `target/wasm32-unknown-unknown/release/r_*.wasm` into `dist/Aero-Ruby/` (install that folder with `effect.plugins.install {"folder": ...}`).
- `_reference/effectcraft` is a local, gitignored clone of `storytold/effectcraft` (see its `docs/plugins.md`, `crates/plugin/` and `examples/plugins/posterize-bands/`); never commit it.
- **Verification in the sandbox** (the `wasm32-unknown-unknown` target is not installed there): `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`. The final `.wasm` binaries are compiled locally with `python package.py`.
- Each effect crate's unit tests validate its manifest against these conventions (`aero_ruby_common::testing::check_manifest`) and check determinism plus effect-specific behaviour.

## Hard Sandbox Constraints & CPU Performance Rules
- **Zero Host Imports:** Pure Rust math/collections only; no `std::fs`, `std::net`, `std::time`, or OS RNG.
- **Strict Determinism:** Identical inputs + frame index + parameters must produce bit-identical outputs using a pure deterministic hash/PRNG (e.g., PCG32 or xxHash32) seeded by `(frame_index, x, y, seed_param)`.
- **Premultiplied Alpha:** EffectCraft hands plug-ins premultiplied RGBA `f32` pixels. Unpremultiply RGB by alpha (`alpha > 1e-6`) before color/luma/HSV operations and re-premultiply on output.
- **No inner-loop trig:** Precompute `sin`/`cos` tables or step vectors incrementally per scanline.
- **Separable / Multi-pass Kernels:** Never write naive O(N^2) 2D convolution loops. Use separable horizontal/vertical passes, half-res scratch buffers for wide rays/blooms, or golden-angle Vogel disk sampling (32–48 taps) for bokeh.
- **Shared Helpers (`crates/common`):** Include `sample_bilinear_rgba` (supporting `Clamp`, `Wrap`, `Reflect` edge modes), `rgb_to_hsv` / `hsv_to_rgb`, `luma`, deterministic `hash_u32` / `hash_f32`, and `blend_screen` / `blend_add`.

## Full Effect Roadmap & Parameter Specs

### Batch 1: Warps & Temporal
1. **`R_WarpChroma` (`crates/r-warp-chroma` -> `r_warp_chroma.wasm`)**
   - **Params:** `Z Dist` (zoom scale per channel, default `1.03`), `Shift X`/`Shift Y` (px offset), `Rotate` (deg), `Red`/`Green`/`Blue` multipliers (default `1.05`, `1.0`, `0.95`), `Falloff` (radial edge weighting `0.0..=1.0`), `Edge Mode` (`Clamp`/`Reflect`/`Wrap`).
   - **Math:** Transform UV coordinates independently for R, G, and B channels around frame center, blended by radial falloff from center, sampled via `sample_bilinear_rgba`.
2. **`R_WarpWaves` (`crates/r-warp-waves` -> `r_warp_waves.wasm`)**
   - **Params:** `Amplitude` (`0.0..=200.0` px), `Frequency` (`0.1..=50.0`), `Angle` (deg), `Phase` (cycles), `RGB Dispersion` (`0.0..=1.0`), `Edge Mode`.
   - **Math:** Displace UVs perpendicular to `Angle` using `sin(proj * freq + phase)`, offsetting phase slightly per RGB channel when `RGB Dispersion > 0`.
3. **`R_WarpBubble` (`crates/r-warp-bubble` -> `r_warp_bubble.wasm`)**
   - **Params:** `Amplitude` (`-2.0..=2.0`), `Frequency` (`1.0..=30.0`), `Phase`, `Center` (2D point), `Edge Mode`.
   - **Math:** Multi-octave deterministic value/simplex noise displacement field radiating from `Center`.
4. **`R_Flicker` (`crates/r-flicker` -> `r_flicker.wasm`)**
   - **Params:** `Amplitude` (`0.0..=1.0`, default `0.25`), `Frequency` (`0.1..=30.0` Hz), `Mode` (`Random`, `Sine`, `Square`, `Sawtooth`), `Color Flicker` (`0.0..=1.0` per-channel variance), `Seed` (int).
   - **Math:** Compute frame-level exposure multiplier from `frame_index` and `Seed` (using deterministic hash for `Random`), scaling RGB luminance uniformly or per-channel.

### Batch 2: Lighting & Lens
5. **`R_Rays` (`crates/r-rays` -> `r_rays.wasm`)**
   - **Params:** `Threshold` (`0.0..=1.0`, default `0.75`), `Ray Length` (`0.0..=1.0`, default `0.45`), `Brightness` (`0.0..=5.0`, default `1.5`), `Source Center` (2D point `(0.5, 0.5)`), `Ray Color` (RGBA), `Decay` (`0.85..=0.999`, default `0.95`).
   - **Math:** Downsample pixels above `Threshold` to a half-resolution buffer, trace 28 radial taps toward `Source Center` with exponential `Decay`, bilinear-upsample, and `Screen`-composite over input.
6. **`R_Glint` (`crates/r-glint` -> `r_glint.wasm`)**
   - **Params:** `Threshold` (`0.0..=1.0`, default `0.85`), `Brightness` (`0.0..=5.0`, default `1.2`), `Size` (`1.0..=200.0` px, default `45.0`), `Points` (`4`, `6`, `8`, default `6`), `Rotation` (deg), `Chroma Shift` (`0.0..=1.0`).
   - **Math:** Extract highlights above `Threshold`; step along `Points` symmetrical direction vectors using DDA line traversal with exponential falloff and spectral RGB tinting along spike distance; `Screen`-composite over input.
7. **`R_RackDefocus` (`crates/r-rack-defocus` -> `r_rack_defocus.wasm`)**
   - **Params:** `Defocus Width` (`0.0..=100.0` px, default `15.0`), `Iris Shape` (`Circle`, `Hexagon`, `Octagon`), `Highlight Boost` (`0.0..=5.0`, default `1.5`), `Highlight Threshold` (`0.5..=1.0`, default `0.8`), `Edge Mode`.
   - **Math:** Boost pixels above `Highlight Threshold`, then sample with a 36-tap golden-angle Vogel disk shaped by polygonal radius modulation (`Circle`/`Hexagon`/`Octagon`).
8. **`R_BlurChroma` (`crates/r-blur-chroma` -> `r_blur_chroma.wasm`)**
   - **Params:** `Red Blur` (`0.0..=100.0` px), `Green Blur` (`0.0..=100.0` px), `Blue Blur` (`0.0..=100.0` px), `Edge Mode`.
   - **Math:** Run fast 2-pass separable box/Gaussian blur independently on each color channel with its own radius.

### Batch 3: Stylize & Glitch
9. **`R_ScanLines` (`crates/r-scanlines` -> `r_scanlines.wasm`)**
   - **Params:** `Frequency` (`1.0..=200.0` lines), `Sharpness` (`0.0..=1.0`), `Contrast` (`0.0..=1.0`), `Angle` (deg), `Phase` (offset), `RGB Subpixel` (`0.0..=1.0`).
   - **Math:** Modulate pixel rows (or rotated scanline coordinate) with a periodic wave and optional R/G/B horizontal subpixel mask.
10. **`R_HalfTone` (`crates/r-halftone` -> `r_halftone.wasm`)**
    - **Params:** `Dot Size` (`2.0..=64.0` px, default `8.0`), `Angle` (deg, default `45.0`), `Color Mode` (`Monochrome`, `CMYK`, `RGB`), `Softness` (`0.0..=1.0`).
    - **Math:** Project pixels onto rotated dot grid(s) (offsetting angles by 15°/30°/45° for CMYK), compare local luma/channel intensity against radial distance from cell center.
11. **`R_DigitalDamage` (`crates/r-digital-damage` -> `r_digital_damage.wasm`)**
    - **Params:** `Amount` (`0.0..=1.0`), `Block Size` (`4.0..=128.0` px), `Shift Amount` (`0.0..=200.0` px), `Color Dropout` (`0.0..=1.0`), `Seed` (int).
    - **Math:** Partition frame into variable macroblocks using deterministic hash; shift random blocks horizontally, swap/drop RGB channels, and inject deterministic scanline tearing based on `Amount`.
12. **`R_PixelSort` (`crates/r-pixel-sort` -> `r_pixel_sort.wasm`)**
    - **Params:** `Threshold Low` (`0.0..=1.0`, default `0.25`), `Threshold High` (`0.0..=1.0`, default `0.85`), `Direction` (`Horizontal`, `Vertical`), `Sort By` (`Luminance`, `Hue`, `Saturation`), `Reverse` (bool).
    - **Math:** Scan each row/column, identify contiguous spans where `Sort By` metric falls between `Threshold Low` and `Threshold High`, and sort pixels within each span in-place.

### Batch 4: Transitions
13. **`R_DissolveDistort` (`crates/r-dissolve-distort` -> `r_dissolve_distort.wasm`)**
    - **Params:** `Dissolve` (`0.0..=1.0`, default `0.0`), `Distort Amount` (`0.0..=200.0` px), `Frequency` (`1.0..=40.0`), `Chroma Split` (`0.0..=1.0`).
    - **Math:** Drive wave/noise UV displacement and RGB split using a bell curve `sin(pi * Dissolve)` peaking at `0.5` while fading alpha/opacity smoothly from `0.0` to `1.0`.
14. **`R_FilmRoll` (`crates/r-film-roll` -> `r_film_roll.wasm`)**
    - **Params:** `Roll Progress` (`0.0..=1.0`), `Direction` (`Vertical`, `Horizontal`), `Exposure Flash` (`0.0..=2.0`), `Sprocket Blur` (`0.0..=50.0` px).
    - **Math:** Wrap-scroll UV coordinates along `Direction` with directional blur and an overexposed highlight flash peaking at mid-roll (`0.5`).

## Implementation Notes (where the spec left a choice)
- **Frame index:** ABI 1 passes layer time in seconds and no frame index, so the "frame index" of the determinism rule is `frame_key(time)`: the time rounded to a microsecond, hashed. The same time always renders the same frame.
- **Pixel-valued sliders** (px offsets, blur radii, sizes) are layer pixels and are multiplied by `Frame::scale`, so a reduced-resolution preview matches the full render. Points arrive in buffer pixels already.
- **Edge Mode popup order** is `Clamp`, `Reflect`, `Wrap` (index 0, 1, 2).
- **Host budget:** EffectCraft runs plug-ins in the wasmi interpreter with a fuel limit of 50 000 000 plus 20 000 per pixel per frame (`crates/plugin/src/wasm.rs`); a render that runs out leaves the frame unchanged. Wide effects therefore work on half-resolution scratch buffers (`downsample_half` / `sample_half`) and avoid per-pixel work that grows with a radius: box blurs use running sums, `R_Glint` carries each spike with a recursive DDA sweep (one multiply-add per pixel per direction, not one per step), `R_Rays` and `R_RackDefocus` use fixed tap counts (28 and 36).
- **Premultiplied light:** `screen_light` screens a layer of light over a premultiplied pixel. It equals the W3C Screen composite of a layer whose alpha is its strongest channel, so it needs no unpremultiply. Effects that take colour, luma or HSV decisions (highlight extraction, HSV sorting) unpremultiply first; pure gains and linear blurs act on the premultiplied channels, which is the same result.
- **`FLAT_PARAMS`** in each effect is the number of flattened `f64` values (slider/angle/checkbox/popup 1, point 2, colour 4). A host call with fewer fails the render, so each crate's manifest test checks the constant against the manifest.
