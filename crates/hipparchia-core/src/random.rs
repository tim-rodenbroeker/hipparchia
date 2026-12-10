//! Processing-style random numbers as free functions (re-exported at the
//! crate root and in [`crate::prelude`]). Uses a small xorshift64 PRNG seeded
//! from the system clock — no external crate needed.
//!
//! Mapping from Processing's overloaded `random`:
//! `random()` -> [`random_unit`], `random(high)` -> [`random_max`],
//! `random(low, high)` -> [`random_range`].

use std::cell::Cell;

thread_local! {
    static STATE: Cell<u64> = Cell::new(seed());
}

/// Non-zero seed from the system clock (or browser clock on wasm32).
fn seed() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    let raw = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);

    #[cfg(target_arch = "wasm32")]
    let raw = {
        let ms = js_sys::Date::now();
        let bits = ms.to_bits();
        bits ^ (ms as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
    };

    let s = raw ^ 0x9E37_79B9_7F4A_7C15;
    if s == 0 { 1 } else { s }
}

/// Explicitly seed the thread-local PRNG (zero is remapped to 1).
pub fn seed_random(seed: u64) {
    STATE.with(|s| {
        s.set(if seed == 0 { 1 } else { seed });
    });
}

/// Generate a fresh non-zero 64-bit seed suitable for initializing guest PRNGs.
pub fn next_seed() -> u64 {
    let v = next_u64();
    if v == 0 { 1 } else { v }
}

/// Next xorshift64* step.
fn next_u64() -> u64 {
    STATE.with(|s| {
        let mut x = s.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.set(x);
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    })
}

/// Random value in `[0, 1)`.
pub fn random_unit() -> f32 {
    // top 24 bits -> [0, 1)
    (next_u64() >> 40) as f32 / (1u64 << 24) as f32
}

/// Random value in `[0, high)` — Processing's `random(high)`.
pub fn random(high: f32) -> f32 {
    random_max(high)
}

/// Random value in `[0, high)` — Processing's `random(high)`.
pub fn random_max(high: f32) -> f32 {
    random_unit() * high
}

/// Random value in `[low, high)` — Processing's `random(low, high)`.
pub fn random_range(low: f32, high: f32) -> f32 {
    low + random_unit() * (high - low)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_unit_in_0_1() {
        for _ in 0..1000 {
            let v = random_unit();
            assert!((0.0..1.0).contains(&v));
        }
    }

    #[test]
    fn random_in_0_high() {
        for _ in 0..1000 {
            let v = random(10.0);
            assert!((0.0..10.0).contains(&v));
        }
    }

    #[test]
    fn random_max_in_0_high() {
        for _ in 0..1000 {
            let v = random_max(10.0);
            assert!((0.0..10.0).contains(&v));
        }
    }

    #[test]
    fn random_range_in_low_high() {
        for _ in 0..1000 {
            let v = random_range(50.0, 300.0);
            assert!((50.0..300.0).contains(&v));
        }
    }
}
