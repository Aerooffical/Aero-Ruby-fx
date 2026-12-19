//! Pure, deterministic hashing for noise and randomness. There is no OS RNG in the sandbox, and
//! identical inputs must give bit-identical frames, so every "random" value is a hash of the
//! frame key, the position and a seed parameter.

/// A PCG-style 32-bit mixing hash.
pub fn hash_u32(x: u32) -> u32 {
    let state = x.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

/// A hash mapped to `[0, 1)`.
pub fn hash_f32(x: u32) -> f32 {
    (hash_u32(x) >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// Mixes two values into one hash (order matters).
pub fn hash_combine(a: u32, b: u32) -> u32 {
    hash_u32(a ^ hash_u32(b).wrapping_add(0x9e37_79b9))
}

/// The hash of `(seed, frame, x, y)`: the one lookup every per-pixel random value goes through.
pub fn hash_coords(seed: u32, frame: u32, x: u32, y: u32) -> u32 {
    hash_combine(hash_combine(hash_combine(seed, frame), x), y)
}

/// A stable per-frame key from layer time. The ABI passes time in seconds and no frame index, so
/// the time is rounded to a microsecond: the same time always gives the same key.
pub fn frame_key(time: f64) -> u32 {
    let ticks = (time * 1_000_000.0 + 0.5).floor() as i64;
    hash_combine(ticks as u32, (ticks >> 32) as u32)
}
