// SPDX-License-Identifier: GPL-3.0-or-later

//! Numbers with a separate exponent ("floatexp"), for deep zoom (SPEC.md,
//! "Precision modes").
//!
//! Past a magnification of about 1e30 the differences between neighbouring
//! pixels underflow `f32`, and past about 1e300 they underflow `f64`.
//! [`FloatExp`] keeps a mantissa in `[0.5, 1)` and an `i32` exponent, so its
//! range never runs out. [`FeComplex`] is a complex number whose two parts
//! share one exponent: the larger part keeps full precision, which is what
//! perturbation needs. The GPU uses the same layout with an `f32` mantissa.

use std::cmp::Ordering;

use crate::Complex;

/// Splits `x` into a mantissa in `[0.5, 1)` and an exponent: `x = m × 2^e`.
/// Zero, infinities and NaN come back unchanged with exponent 0.
pub fn frexp(x: f64) -> (f64, i32) {
    if x == 0.0 || !x.is_finite() {
        return (x, 0);
    }
    let bits = x.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    if biased == 0 {
        // Subnormal: scale into the normal range first.
        let (m, e) = frexp(x * 2f64.powi(64));
        return (m, e - 64);
    }
    let m = f64::from_bits((bits & !(0x7ffu64 << 52)) | (1022u64 << 52));
    (m, biased - 1022)
}

/// `x × 2^e`, without intermediate overflow or underflow.
pub fn ldexp(x: f64, e: i32) -> f64 {
    let mut x = x;
    let mut e = e;
    while e > 1000 {
        x *= 2f64.powi(1000);
        e -= 1000;
        if !x.is_finite() {
            return x;
        }
    }
    while e < -1000 {
        x *= 2f64.powi(-1000);
        e += 1000;
        if x == 0.0 {
            return x;
        }
    }
    x * 2f64.powi(e)
}

/// A real number `m × 2^e` with `0.5 <= |m| < 1`, or zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloatExp {
    /// Mantissa.
    pub m: f64,
    /// Exponent.
    pub e: i32,
}

// Named methods rather than operator traits: they mirror the WGSL helpers
// (`d_add`, `d_mul`, ...) one for one, which keeps the CPU mirror easy to
// check against the shader.
#[allow(clippy::should_implement_trait)]
impl FloatExp {
    /// Zero.
    pub const ZERO: FloatExp = FloatExp { m: 0.0, e: 0 };

    /// `m × 2^e`, normalized.
    pub fn new(m: f64, e: i32) -> Self {
        if m == 0.0 || !m.is_finite() {
            return Self {
                m: if m.is_nan() { 0.0 } else { m },
                e: 0,
            };
        }
        let (mm, me) = frexp(m);
        Self {
            m: mm,
            e: e.saturating_add(me),
        }
    }

    /// `v` as a floatexp number.
    pub fn from_f64(v: f64) -> Self {
        Self::new(v, 0)
    }

    /// The nearest `f64` (infinite or zero outside its range).
    pub fn to_f64(self) -> f64 {
        ldexp(self.m, self.e)
    }

    /// Whether the value is zero.
    pub fn is_zero(self) -> bool {
        self.m == 0.0
    }

    /// `-self`.
    pub fn neg(self) -> Self {
        Self {
            m: -self.m,
            e: self.e,
        }
    }

    /// `|self|`.
    pub fn abs(self) -> Self {
        Self {
            m: self.m.abs(),
            e: self.e,
        }
    }

    /// `self × other`.
    pub fn mul(self, other: Self) -> Self {
        Self::new(self.m * other.m, self.e.saturating_add(other.e))
    }

    /// `self / other` (zero divided by anything is zero; anything else by
    /// zero is infinite).
    pub fn div(self, other: Self) -> Self {
        Self::new(self.m / other.m, self.e.saturating_sub(other.e))
    }

    /// `self + other`.
    pub fn add(self, other: Self) -> Self {
        if self.is_zero() {
            return other;
        }
        if other.is_zero() {
            return self;
        }
        let (big, small) = if self.e >= other.e {
            (self, other)
        } else {
            (other, self)
        };
        let shift = small.e.saturating_sub(big.e).max(-1100);
        Self::new(big.m + ldexp(small.m, shift), big.e)
    }

    /// `self - other`.
    pub fn sub(self, other: Self) -> Self {
        self.add(other.neg())
    }

    /// `self × k`.
    pub fn scale(self, k: f64) -> Self {
        Self::new(self.m * k, self.e)
    }

    /// `√self` for non-negative values.
    pub fn sqrt(self) -> Self {
        if self.m <= 0.0 {
            return Self::ZERO;
        }
        if self.e % 2 == 0 {
            Self::new(self.m.sqrt(), self.e / 2)
        } else {
            Self::new((self.m * 2.0).sqrt(), (self.e - 1) / 2)
        }
    }

    /// `log2 |self|` (`-inf` for zero).
    pub fn log2(self) -> f64 {
        if self.m == 0.0 {
            return f64::NEG_INFINITY;
        }
        self.m.abs().log2() + f64::from(self.e)
    }

    /// The larger of two values.
    pub fn max(self, other: Self) -> Self {
        if self.partial_cmp(&other) == Some(Ordering::Less) {
            other
        } else {
            self
        }
    }

    /// The smaller of two values.
    pub fn min(self, other: Self) -> Self {
        if other.partial_cmp(&self) == Some(Ordering::Less) {
            other
        } else {
            self
        }
    }
}

impl PartialOrd for FloatExp {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        // Same signs compare by exponent first, then mantissa.
        let sign = |v: &Self| {
            if v.m > 0.0 {
                1
            } else if v.m < 0.0 {
                -1
            } else {
                0
            }
        };
        let (sa, sb) = (sign(self), sign(other));
        if sa != sb || sa == 0 {
            return sa.partial_cmp(&sb);
        }
        let by_magnitude = self
            .e
            .cmp(&other.e)
            .then(self.m.abs().total_cmp(&other.m.abs()));
        Some(if sa > 0 {
            by_magnitude
        } else {
            by_magnitude.reverse()
        })
    }
}

/// A complex number `(re + i im) × 2^e` where the larger part has magnitude in
/// `[0.5, 1)`, or zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FeComplex {
    /// Real mantissa.
    pub re: f64,
    /// Imaginary mantissa.
    pub im: f64,
    /// Shared exponent.
    pub e: i32,
}

// Named methods rather than operator traits: they mirror the WGSL helpers
// (`d_add`, `d_mul`, ...) one for one, which keeps the CPU mirror easy to
// check against the shader.
#[allow(clippy::should_implement_trait)]
impl FeComplex {
    /// Zero.
    pub const ZERO: FeComplex = FeComplex {
        re: 0.0,
        im: 0.0,
        e: 0,
    };

    /// `(re + i im) × 2^e`, normalized.
    pub fn new(re: f64, im: f64, e: i32) -> Self {
        let big = re.abs().max(im.abs());
        if big == 0.0 || !big.is_finite() {
            return if big.is_finite() {
                Self::ZERO
            } else {
                Self { re, im, e }
            };
        }
        let (_, k) = frexp(big);
        Self {
            re: ldexp(re, -k),
            im: ldexp(im, -k),
            e: e.saturating_add(k),
        }
    }

    /// `c` as a floatexp complex number.
    pub fn from_complex(c: Complex) -> Self {
        Self::new(c.re, c.im, 0)
    }

    /// From two floatexp parts.
    pub fn from_parts(re: FloatExp, im: FloatExp) -> Self {
        if re.is_zero() {
            return Self::new(0.0, im.m, im.e);
        }
        if im.is_zero() {
            return Self::new(re.m, 0.0, re.e);
        }
        let e = re.e.max(im.e);
        Self::new(
            ldexp(re.m, (re.e - e).max(-1100)),
            ldexp(im.m, (im.e - e).max(-1100)),
            e,
        )
    }

    /// The parts as floatexp numbers.
    pub fn parts(self) -> (FloatExp, FloatExp) {
        (
            FloatExp::new(self.re, self.e),
            FloatExp::new(self.im, self.e),
        )
    }

    /// The nearest `f64` complex number.
    pub fn to_complex(self) -> Complex {
        Complex::new(ldexp(self.re, self.e), ldexp(self.im, self.e))
    }

    /// Whether the value is zero.
    pub fn is_zero(self) -> bool {
        self.re == 0.0 && self.im == 0.0
    }

    /// `self + other`.
    pub fn add(self, other: Self) -> Self {
        if self.is_zero() {
            return other;
        }
        if other.is_zero() {
            return self;
        }
        let (big, small) = if self.e >= other.e {
            (self, other)
        } else {
            (other, self)
        };
        let shift = small.e.saturating_sub(big.e).max(-1100);
        Self::new(
            big.re + ldexp(small.re, shift),
            big.im + ldexp(small.im, shift),
            big.e,
        )
    }

    /// `self - other`.
    pub fn sub(self, other: Self) -> Self {
        self.add(other.neg())
    }

    /// `-self`.
    pub fn neg(self) -> Self {
        Self {
            re: -self.re,
            im: -self.im,
            e: self.e,
        }
    }

    /// `self × other`.
    pub fn mul(self, other: Self) -> Self {
        Self::new(
            self.re * other.re - self.im * other.im,
            self.re * other.im + self.im * other.re,
            self.e.saturating_add(other.e),
        )
    }

    /// `self²`.
    pub fn sqr(self) -> Self {
        self.mul(self)
    }

    /// `self / other`.
    pub fn div(self, other: Self) -> Self {
        let d = other.re * other.re + other.im * other.im;
        Self::new(
            (self.re * other.re + self.im * other.im) / d,
            (self.im * other.re - self.re * other.im) / d,
            self.e.saturating_sub(other.e),
        )
    }

    /// `self × k`.
    pub fn scale(self, k: f64) -> Self {
        Self::new(self.re * k, self.im * k, self.e)
    }

    /// `self × k`.
    pub fn scale_fe(self, k: FloatExp) -> Self {
        Self::new(self.re * k.m, self.im * k.m, self.e.saturating_add(k.e))
    }

    /// `|self|`.
    pub fn norm(self) -> FloatExp {
        FloatExp::new(self.re.hypot(self.im), self.e)
    }

    /// The GPU layout: `f32` mantissas and the exponent.
    pub fn to_gpu(self) -> ([f32; 2], i32) {
        ([self.re as f32, self.im as f32], self.e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frexp_and_ldexp_invert_each_other() {
        for x in [1.0, 0.75, -3.0, 1e-310, 6.02e23, -1e300] {
            let (m, e) = frexp(x);
            assert!((0.5..1.0).contains(&m.abs()), "{x}: {m}");
            assert_eq!(ldexp(m, e), x);
        }
        assert_eq!(frexp(0.0), (0.0, 0));
        assert_eq!(ldexp(1.0, -1074), 5e-324);
        assert_eq!(ldexp(1.0, 2000), f64::INFINITY);
        assert_eq!(ldexp(1.0, -2000), 0.0);
    }

    #[test]
    fn floatexp_arithmetic_beyond_f64() {
        let tiny = FloatExp::new(1.0, -5000);
        let sq = tiny.mul(tiny);
        assert_eq!(sq.e, -9999);
        assert_eq!(sq.m, 0.5);
        assert_eq!(sq.div(tiny), tiny);
        let sum = tiny.add(tiny);
        assert_eq!(sum, FloatExp::new(1.0, -4999));
        assert_eq!(tiny.sub(tiny), FloatExp::ZERO);
        assert!((tiny.log2() + 5000.0).abs() < 1e-12);
        assert_eq!(FloatExp::new(4.0, -10000).sqrt(), FloatExp::new(1.0, -4999));
        assert_eq!(FloatExp::new(2.0, -10001).sqrt(), FloatExp::new(1.0, -5000));
        assert!(FloatExp::new(1.0, -5000) < FloatExp::new(1.0, -4000));
        assert!(FloatExp::new(-1.0, -5000) > FloatExp::new(-1.0, -4000));
        assert!(FloatExp::ZERO < tiny);
        assert_eq!(tiny.max(sq), tiny);
        assert_eq!(tiny.min(sq), sq);
        assert_eq!(FloatExp::from_f64(3.0).to_f64(), 3.0);
    }

    #[test]
    fn complex_arithmetic_matches_f64() {
        let a = Complex::new(0.3, -1.25);
        let b = Complex::new(-2.0, 0.125);
        let fa = FeComplex::from_complex(a);
        let fb = FeComplex::from_complex(b);
        let close = |x: FeComplex, y: Complex| (x.to_complex() - y).norm() < 1e-14;
        assert!(close(fa.add(fb), a + b));
        assert!(close(fa.sub(fb), a - b));
        assert!(close(fa.mul(fb), a * b));
        assert!(close(fa.sqr(), a * a));
        assert!(close(fa.div(fb).mul(fb), a));
        assert!(close(fa.scale(3.0), a.scale(3.0)));
        assert!((fa.norm().to_f64() - a.norm()).abs() < 1e-15);
        let (re, im) = fa.parts();
        assert_eq!(FeComplex::from_parts(re, im), fa);
    }

    #[test]
    fn complex_values_keep_their_size_far_below_f64() {
        let tiny = FeComplex::new(0.5, 0.25, -3000);
        let p = tiny.mul(tiny);
        assert_eq!((p.re, p.im, p.e), (0.375, 0.5, -6001));
        assert_eq!(p.to_complex(), Complex::new(0.0, 0.0));
        let back = p.div(tiny);
        assert!((back.re - tiny.re).abs() < 1e-15 && back.e == tiny.e);
        // Adding a much smaller number leaves the larger one.
        let one = FeComplex::from_complex(Complex::new(1.0, 0.0));
        assert_eq!(one.add(tiny), one);
        assert_eq!(tiny.add(FeComplex::ZERO), tiny);
        let (m, e) = tiny.to_gpu();
        assert_eq!((m, e), ([0.5, 0.25], -3000));
    }
}
