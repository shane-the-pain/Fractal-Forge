// SPDX-License-Identifier: GPL-3.0-or-later

//! The random numbers behind the formula variable `rand` and `srand()`.
//!
//! Fractint draws `rand` from one global generator in drawing order, so an image
//! that uses it depends on how the screen was traversed. Fractal Forge instead
//! seeds a small generator per pixel from the image seed and the pixel position,
//! which makes every pixel reproducible on any GPU, at any tile order and on the
//! CPU. `ff-render`'s WGSL prelude implements the same functions with the same
//! 32-bit integer arithmetic, so both produce identical values.
//!
//! The generator is a 32-bit LCG whose state goes through the PCG "RXS-M-XS"
//! output permutation (as in Jarzynski and Olano, "Hash Functions for GPU
//! Rendering", 2020).

/// The PCG output permutation of one LCG step from `v`: a well-mixed bijection on
/// `u32`, used both as a hash and as the generator's output function.
pub fn pcg_hash(v: u32) -> u32 {
    let state = v.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

/// The generator state for pixel `(col, row)` of an image with seed `seed`.
pub fn pixel_state(seed: u32, col: u32, row: u32) -> u32 {
    pcg_hash(seed ^ pcg_hash(col ^ pcg_hash(row)))
}

/// Advances `state` and returns the next random 32-bit word.
pub fn next_u32(state: &mut u32) -> u32 {
    *state = state
        .wrapping_mul(747_796_405)
        .wrapping_add(2_891_336_453);
    let s = *state;
    let word = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

/// The next value of `rand`: two numbers in `[0, 1)`, each a multiple of `2⁻²⁴`,
/// so they are exact in both `f32` and `f64`.
pub fn next_pair(state: &mut u32) -> (f64, f64) {
    const SCALE: f64 = 1.0 / 16_777_216.0;
    let re = f64::from(next_u32(state) >> 8) * SCALE;
    let im = f64::from(next_u32(state) >> 8) * SCALE;
    (re, im)
}

/// A coordinate of an `srand()` argument as 16.16 fixed point, saturating, with
/// NaN as zero. `srand(1)` and `srand(1.0000001)` reseed identically in `f32`
/// and `f64`, which keeps the GPU and the CPU interpreter in step.
pub fn fixed_16_16(v: f64) -> u32 {
    const LIMIT: f64 = 2_147_483_520.0; // largest f32 below 2³¹, so WGSL can match
    if v.is_nan() {
        return 0;
    }
    ((v * 65_536.0).clamp(-LIMIT, LIMIT) as i32) as u32
}

/// The state `srand(x + iy)` starts from.
pub fn srand_state(re: f64, im: f64) -> u32 {
    pcg_hash(fixed_16_16(re) ^ pcg_hash(fixed_16_16(im)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_stable() {
        // Changing any of these changes every image that uses `rand`; the WGSL
        // prelude test in ff-render checks the GPU produces the same numbers.
        assert_eq!(pcg_hash(0), 129_708_002);
        let mut s = pixel_state(0x2545_f491, 3, 7);
        let a = next_pair(&mut s);
        let b = next_pair(&mut s);
        assert_ne!(a, b);
        assert!((0.0..1.0).contains(&a.0) && (0.0..1.0).contains(&a.1));
        assert_eq!(a.0 * 16_777_216.0, (a.0 * 16_777_216.0).floor());
    }

    #[test]
    fn values_look_uniform() {
        let mut s = pixel_state(1, 0, 0);
        let n = 20_000;
        let mut sum = 0.0;
        let mut buckets = [0u32; 10];
        for _ in 0..n {
            let (re, im) = next_pair(&mut s);
            sum += re + im;
            buckets[(re * 10.0) as usize] += 1;
        }
        let mean = sum / (2.0 * f64::from(n));
        assert!((mean - 0.5).abs() < 0.01, "{mean}");
        for b in buckets {
            assert!((1800..2200).contains(&b), "{buckets:?}");
        }
    }

    #[test]
    fn neighbouring_pixels_differ() {
        let a = pixel_state(5, 10, 10);
        assert_ne!(a, pixel_state(5, 11, 10));
        assert_ne!(a, pixel_state(5, 10, 11));
        assert_ne!(a, pixel_state(6, 10, 10));
    }

    #[test]
    fn srand_is_robust_to_float_width() {
        let x = 0.3f32;
        assert_eq!(
            srand_state(f64::from(x), 0.0),
            srand_state(0.3, 0.0),
            "f32 and f64 spellings of the same seed"
        );
        assert_eq!(fixed_16_16(f64::NAN), 0);
        assert_eq!(fixed_16_16(1e300), 2_147_483_520i32 as u32);
        assert_eq!(fixed_16_16(-1.0), (-65_536i32) as u32);
    }
}
