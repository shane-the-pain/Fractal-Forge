// SPDX-License-Identifier: GPL-3.0-or-later

//! `f32` elementary functions, written out so the GPU computes the same thing.
//!
//! GPU sine, exponent and friends differ by platform, and Metal compiles with
//! fast math, where `sin` is only accurate to about 2⁻¹³. One step of a fractal
//! orbit amplifies such differences, so the formula shaders do not use the
//! built-in functions: `ff-render`'s WGSL prelude implements these same
//! algorithms (range reduction plus short polynomials, coefficients from the
//! Cephes library's single-precision routines), and the `f32` interpreter uses
//! this module. The two then differ by at most the rounding of fused
//! multiply-adds. Accuracy is within a few ulps over the useful range; the
//! tests check it against `f64`.
//!
//! The constants are public so `ff-render` can check its copies.

/// `π/2` split for Cody–Waite reduction: `PIO2_1 + PIO2_2 + PIO2_3`. The first
/// two have few significant bits, so `k · PIO2_1` and `k · PIO2_2` are exact for
/// moderate `k`.
pub const PIO2_1: f32 = 1.5703125;
/// See [`PIO2_1`].
pub const PIO2_2: f32 = 0.0004837513;
/// See [`PIO2_1`].
pub const PIO2_3: f32 = 7.54979e-8;
/// `2/π`.
pub const TWO_OVER_PI: f32 = 0.63661975;
/// `ln 2` split as `LN2_HI + LN2_LO`, `LN2_HI` exact in few bits.
pub const LN2_HI: f32 = 0.6933594;
/// See [`LN2_HI`].
pub const LN2_LO: f32 = -0.00021219444;
/// `log₂ e`.
pub const LOG2E: f32 = std::f32::consts::LOG2_E;
/// `√½`.
pub const SQRT_HALF: f32 = 0.70710677;
/// `tan(3π/8)`.
pub const TAN_3PI_8: f32 = 2.4142137;
/// `tan(π/8)`.
pub const TAN_PI_8: f32 = 0.41421357;
/// `π`.
pub const PI: f32 = std::f32::consts::PI;
/// `π/2`.
pub const FRAC_PI_2: f32 = std::f32::consts::FRAC_PI_2;
/// `π/4`.
pub const FRAC_PI_4: f32 = std::f32::consts::FRAC_PI_4;
/// Above this, `exp` returns +∞.
pub const EXP_MAX: f32 = 88.0;
/// Below this, `exp` returns 0.
pub const EXP_MIN: f32 = -87.0;

/// Sine polynomial on `[-π/4, π/4]`: `r + r·z·(S0 + z·(S1 + z·S2))`, `z = r²`.
pub const SIN_COEF: [f32; 3] = [-0.16666655, 0.008332161, -0.00019515296];
/// Cosine polynomial: `1 - z/2 + z²·(C0 + z·(C1 + z·C2))`.
pub const COS_COEF: [f32; 3] = [0.041666646, -0.0013887316, 2.4433157e-5];
/// `exp` polynomial on `[-ln2/2, ln2/2]`: `1 + r + r²·(E0 + r·(E1 + ...))`.
pub const EXP_COEF: [f32; 6] = [
    0.5,
    0.16666666,
    0.041665796,
    0.008333452,
    0.0013981999,
    0.00019875691,
];
/// `log(1+x)` polynomial: `x - x²/2 + x³·(L0 + x·(L1 + ...))`.
pub const LOG_COEF: [f32; 9] = [
    0.3333333,
    -0.24999994,
    0.20000714,
    -0.16668057,
    0.14249323,
    -0.12420141,
    0.116769984,
    -0.1151461,
    0.070376836,
];
/// `atan` polynomial on `[-tan(π/8), tan(π/8)]`: `x + x·z·(A0 + z·(A1 + ...))`.
pub const ATAN_COEF: [f32; 4] = [-0.3333295, 0.19977711, -0.13877685, 0.080537446];
/// `sinh` polynomial for `|x| ≤ 1`: `x + x·z·(H0 + z·(H1 + z·H2))`.
pub const SINH_COEF: [f32; 3] = [0.16666716, 0.008330284, 0.00020372191];

/// Horner evaluation, highest coefficient last: `c[0] + x·(c[1] + x·(...))`.
fn horner(x: f32, c: &[f32]) -> f32 {
    let (last, rest) = c.split_last().expect("at least one coefficient");
    let mut acc = *last;
    for &k in rest.iter().rev() {
        acc = acc * x + k;
    }
    acc
}

/// `(sin x, cos x)`.
pub fn sin_cos(x: f32) -> (f32, f32) {
    let k = (x * TWO_OVER_PI).round_ties_even();
    let r = ((x - k * PIO2_1) - k * PIO2_2) - k * PIO2_3;
    let z = r * r;
    let s = r + r * z * horner(z, &SIN_COEF);
    let c = 1.0 - 0.5 * z + z * z * horner(z, &COS_COEF);
    match (k as i32) & 3 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

/// `2ᵏ` for `-126 ≤ k ≤ 127`.
fn pow2i(k: i32) -> f32 {
    f32::from_bits(((k + 127) as u32) << 23)
}

/// `eˣ`; +∞ above [`EXP_MAX`], 0 below [`EXP_MIN`].
pub fn exp(x: f32) -> f32 {
    if x > EXP_MAX {
        return f32::INFINITY;
    }
    if x < EXP_MIN {
        return 0.0;
    }
    let k = (x * LOG2E).round_ties_even();
    let r = (x - k * LN2_HI) - k * LN2_LO;
    let p = 1.0 + r + r * r * horner(r, &EXP_COEF);
    p * pow2i(k as i32)
}

/// Natural logarithm of a positive normal `x`. Zero and subnormal inputs give
/// −∞ (the GPU flushes subnormals to zero), +∞ gives +∞.
pub fn ln(x: f32) -> f32 {
    let bits = x.to_bits();
    let biased = ((bits >> 23) & 0xff) as i32;
    if biased == 0 {
        return f32::NEG_INFINITY;
    }
    if biased == 0xff {
        return x;
    }
    // x = m · 2^e with m in [0.5, 1).
    let mut e = biased - 126;
    let mut m = f32::from_bits((bits & 0x807f_ffff) | 0x3f00_0000);
    if m < SQRT_HALF {
        e -= 1;
        m = m + m - 1.0;
    } else {
        m -= 1.0;
    }
    let ef = e as f32;
    let z = m * m;
    let mut y = m * z * horner(m, &LOG_COEF);
    y += ef * LN2_LO;
    y -= 0.5 * z;
    m + y + ef * LN2_HI
}

/// Arctangent.
pub fn atan(x: f32) -> f32 {
    let a = x.abs();
    let (base, t) = if a > TAN_3PI_8 {
        (FRAC_PI_2, -1.0 / a)
    } else if a > TAN_PI_8 {
        (FRAC_PI_4, (a - 1.0) / (a + 1.0))
    } else {
        (0.0, a)
    };
    let z = t * t;
    let y = base + (t + t * z * horner(z, &ATAN_COEF));
    if x < 0.0 {
        -y
    } else {
        y
    }
}

/// Four-quadrant arctangent of `y / x` in `[-π, π]`.
pub fn atan2(y: f32, x: f32) -> f32 {
    if x == 0.0 {
        return if y > 0.0 {
            FRAC_PI_2
        } else if y < 0.0 {
            -FRAC_PI_2
        } else {
            0.0
        };
    }
    let a = atan(y / x);
    if x > 0.0 {
        a
    } else if y >= 0.0 {
        a + PI
    } else {
        a - PI
    }
}

/// Hyperbolic sine.
pub fn sinh(x: f32) -> f32 {
    let a = x.abs();
    if a > 1.0 {
        let e = exp(a);
        let s = 0.5 * e - 0.5 / e;
        return if x < 0.0 { -s } else { s };
    }
    let z = x * x;
    x + x * z * horner(z, &SINH_COEF)
}

/// Hyperbolic cosine.
pub fn cosh(x: f32) -> f32 {
    let e = exp(x.abs());
    0.5 * e + 0.5 / e
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Largest error over `samples` points in `[lo, hi]`, in units of the f32
    /// spacing at the true value (with a floor for values near zero).
    fn max_err(
        lo: f64,
        hi: f64,
        samples: u32,
        f: impl Fn(f32) -> f32,
        g: impl Fn(f64) -> f64,
    ) -> f64 {
        let mut worst: f64 = 0.0;
        for i in 0..=samples {
            let x = (lo + (hi - lo) * f64::from(i) / f64::from(samples)) as f32;
            let want = g(f64::from(x));
            let got = f64::from(f(x));
            let ulp =
                (want.abs().max(1e-6) * f64::from(f32::EPSILON)).max(f64::from(f32::MIN_POSITIVE));
            worst = worst.max((got - want).abs() / ulp);
        }
        worst
    }

    #[test]
    fn sin_and_cos_are_accurate() {
        assert!(max_err(-10.0, 10.0, 20_001, |x| sin_cos(x).0, f64::sin) < 4.0);
        assert!(max_err(-10.0, 10.0, 20_001, |x| sin_cos(x).1, f64::cos) < 4.0);
        assert!(max_err(-1e4, 1e4, 20_001, |x| sin_cos(x).0, f64::sin) < 8.0);
        assert_eq!(sin_cos(0.0), (0.0, 1.0));
    }

    #[test]
    fn exp_and_ln_are_accurate() {
        assert!(max_err(-80.0, 80.0, 20_001, exp, f64::exp) < 3.0);
        assert!(max_err(1e-30, 1e30, 20_001, ln, f64::ln) < 3.0);
        assert!(max_err(0.01, 10.0, 20_001, ln, f64::ln) < 3.0);
        assert_eq!(exp(0.0), 1.0);
        assert_eq!(ln(1.0), 0.0);
        assert_eq!(exp(100.0), f32::INFINITY);
        assert_eq!(exp(-100.0), 0.0);
        assert_eq!(ln(0.0), f32::NEG_INFINITY);
        assert_eq!(ln(f32::INFINITY), f32::INFINITY);
    }

    #[test]
    fn atan_family_is_accurate() {
        assert!(max_err(-100.0, 100.0, 20_001, atan, f64::atan) < 4.0);
        for (y, x) in [
            (1.0f32, 1.0f32),
            (1.0, -1.0),
            (-1.0, -1.0),
            (-1.0, 1.0),
            (0.3, -2.0),
            (5.0, 0.1),
        ] {
            let want = f64::from(y).atan2(f64::from(x));
            assert!((f64::from(atan2(y, x)) - want).abs() < 1e-6, "{y} {x}");
        }
        assert_eq!(atan2(0.0, 0.0), 0.0);
        assert_eq!(atan2(1.0, 0.0), FRAC_PI_2);
    }

    #[test]
    fn hyperbolics_are_accurate() {
        assert!(max_err(-80.0, 80.0, 20_001, sinh, f64::sinh) < 4.0);
        assert!(max_err(-80.0, 80.0, 20_001, cosh, f64::cosh) < 4.0);
        assert!(max_err(-1.0, 1.0, 20_001, sinh, f64::sinh) < 4.0);
    }
}
