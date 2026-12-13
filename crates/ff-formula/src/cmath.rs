// SPDX-License-Identifier: GPL-3.0-or-later

//! Complex arithmetic with Fractint's formula semantics, generic over `f32` and
//! `f64`.
//!
//! This module defines what every IR operation computes. `ff-render`'s WGSL
//! prelude implements the same functions step for step in `f32`, so the CPU
//! interpreter in `f32` mirrors the GPU and the interpreter in `f64` is the
//! accurate reference. Where Fractint special-cases an input (division by zero,
//! `log(0)`, `atanh(±1)` and so on), the special case is noted on the function.
//!
//! The semantics were checked against Fractint 20.4's documentation and formula
//! evaluator; the code is written from scratch.

use std::fmt::Debug;

use crate::fmath;
use std::ops::{Add, Div, Mul, Neg, Sub};

/// The scalar type the interpreter runs in.
pub trait Real:
    Copy
    + Debug
    + PartialEq
    + PartialOrd
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + Neg<Output = Self>
    + 'static
{
    /// 0.
    const ZERO: Self;
    /// 1.
    const ONE: Self;
    /// Smallest positive normal value; divisors at or below it count as zero.
    const MIN_POSITIVE: Self;
    /// +∞.
    const INFINITY: Self;
    /// Converts from `f64` (rounding for `f32`).
    fn from_f64(v: f64) -> Self;
    /// Converts to `f64`.
    fn to_f64(self) -> f64;
    /// Square root.
    fn sqrt(self) -> Self;
    /// Natural logarithm.
    fn ln(self) -> Self;
    /// `eˣ`.
    fn exp(self) -> Self;
    /// `(sin x, cos x)`.
    fn sin_cos(self) -> (Self, Self);
    /// Hyperbolic sine.
    fn sinh(self) -> Self;
    /// Hyperbolic cosine.
    fn cosh(self) -> Self;
    /// Arctangent.
    fn atan(self) -> Self;
    /// Four-quadrant arctangent of `self / x`.
    fn atan2(self, x: Self) -> Self;
    /// Largest integer not above.
    fn floor(self) -> Self;
    /// Smallest integer not below.
    fn ceil(self) -> Self;
    /// Integer part (toward zero).
    fn trunc(self) -> Self;
    /// Absolute value.
    fn abs(self) -> Self;
}

impl Real for f64 {
    const ZERO: Self = 0.0;
    const ONE: Self = 1.0;
    const MIN_POSITIVE: Self = f64::MIN_POSITIVE;
    const INFINITY: Self = f64::INFINITY;
    fn from_f64(v: f64) -> Self {
        v
    }
    fn to_f64(self) -> f64 {
        self
    }
    fn sqrt(self) -> Self {
        f64::sqrt(self)
    }
    fn ln(self) -> Self {
        f64::ln(self)
    }
    fn exp(self) -> Self {
        f64::exp(self)
    }
    fn sin_cos(self) -> (Self, Self) {
        f64::sin_cos(self)
    }
    fn sinh(self) -> Self {
        f64::sinh(self)
    }
    fn cosh(self) -> Self {
        f64::cosh(self)
    }
    fn atan(self) -> Self {
        f64::atan(self)
    }
    fn atan2(self, x: Self) -> Self {
        f64::atan2(self, x)
    }
    fn floor(self) -> Self {
        f64::floor(self)
    }
    fn ceil(self) -> Self {
        f64::ceil(self)
    }
    fn trunc(self) -> Self {
        f64::trunc(self)
    }
    fn abs(self) -> Self {
        f64::abs(self)
    }
}

impl Real for f32 {
    const ZERO: Self = 0.0;
    const ONE: Self = 1.0;
    const MIN_POSITIVE: Self = f32::MIN_POSITIVE;
    const INFINITY: Self = f32::INFINITY;
    fn from_f64(v: f64) -> Self {
        v as f32
    }
    fn to_f64(self) -> f64 {
        f64::from(self)
    }
    fn sqrt(self) -> Self {
        f32::sqrt(self)
    }
    fn ln(self) -> Self {
        fmath::ln(self)
    }
    fn exp(self) -> Self {
        fmath::exp(self)
    }
    fn sin_cos(self) -> (Self, Self) {
        fmath::sin_cos(self)
    }
    fn sinh(self) -> Self {
        fmath::sinh(self)
    }
    fn cosh(self) -> Self {
        fmath::cosh(self)
    }
    fn atan(self) -> Self {
        fmath::atan(self)
    }
    fn atan2(self, x: Self) -> Self {
        fmath::atan2(self, x)
    }
    fn floor(self) -> Self {
        f32::floor(self)
    }
    fn ceil(self) -> Self {
        f32::ceil(self)
    }
    fn trunc(self) -> Self {
        f32::trunc(self)
    }
    fn abs(self) -> Self {
        f32::abs(self)
    }
}

/// A complex number over [`Real`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct C<R> {
    /// Real part.
    pub re: R,
    /// Imaginary part.
    pub im: R,
}

impl<R: Real> C<R> {
    /// `re + i·im`.
    pub const fn new(re: R, im: R) -> Self {
        Self { re, im }
    }

    /// A real number.
    pub fn real(re: R) -> Self {
        Self { re, im: R::ZERO }
    }

    /// `0`.
    pub fn zero() -> Self {
        Self::real(R::ZERO)
    }

    /// From an `f64` pair.
    pub fn from_f64(re: f64, im: f64) -> Self {
        Self::new(R::from_f64(re), R::from_f64(im))
    }

    /// `|z|²`, Fractint's modulus.
    pub fn norm_sqr(self) -> R {
        self.re * self.re + self.im * self.im
    }

    /// Whether the real part is non-zero, which is how Fractint reads a complex
    /// value as a boolean.
    pub fn truthy(self) -> bool {
        self.re != R::ZERO
    }

    /// `(1, 0)` for true, `(0, 0)` for false.
    pub fn from_bool(b: bool) -> Self {
        Self::real(if b { R::ONE } else { R::ZERO })
    }
}

/// `a + b`.
pub fn add<R: Real>(a: C<R>, b: C<R>) -> C<R> {
    C::new(a.re + b.re, a.im + b.im)
}

/// `a - b`.
pub fn sub<R: Real>(a: C<R>, b: C<R>) -> C<R> {
    C::new(a.re - b.re, a.im - b.im)
}

/// `a * b`.
pub fn mul<R: Real>(a: C<R>, b: C<R>) -> C<R> {
    C::new(a.re * b.re - a.im * b.im, a.re * b.im + a.im * b.re)
}

/// `a / b`. A divisor with `|b|² ≤` the smallest normal number gives `(∞, ∞)`
/// (Fractint also stops iterating the pixel there).
pub fn div<R: Real>(a: C<R>, b: C<R>) -> C<R> {
    let m = b.norm_sqr();
    if m <= R::MIN_POSITIVE {
        return C::new(R::INFINITY, R::INFINITY);
    }
    let br = b.re / m;
    let bi = -b.im / m;
    C::new(a.re * br - a.im * bi, a.re * bi + a.im * br)
}

/// `-a`.
pub fn neg<R: Real>(a: C<R>) -> C<R> {
    C::new(-a.re, -a.im)
}

/// Fractint's `|a|`: `(re² + im², 0)`, the squared modulus.
pub fn modulus<R: Real>(a: C<R>) -> C<R> {
    C::real(a.norm_sqr())
}

/// `z²`.
pub fn sqr<R: Real>(z: C<R>) -> C<R> {
    C::new(z.re * z.re - z.im * z.im, (z.re + z.re) * z.im)
}

/// `1 / z`; `(∞, ∞)` for zero.
pub fn recip<R: Real>(z: C<R>) -> C<R> {
    let m = z.norm_sqr();
    if m <= R::MIN_POSITIVE {
        return C::new(R::INFINITY, R::INFINITY);
    }
    C::new(z.re / m, -z.im / m)
}

/// `eᶻ`.
pub fn exp<R: Real>(z: C<R>) -> C<R> {
    let e = z.re.exp();
    let (s, c) = z.im.sin_cos();
    C::new(e * c, e * s)
}

/// Principal logarithm; `log(0) = 0` as in Fractint.
pub fn log<R: Real>(z: C<R>) -> C<R> {
    if z.re == R::ZERO && z.im == R::ZERO {
        return C::zero();
    }
    let half = R::from_f64(0.5);
    C::new(half * z.norm_sqr().ln(), z.im.atan2(z.re))
}

/// Principal square root in polar form, `sqrt(0) = 0`.
pub fn sqrt<R: Real>(z: C<R>) -> C<R> {
    if z.re == R::ZERO && z.im == R::ZERO {
        return C::zero();
    }
    let mag = z.norm_sqr().sqrt().sqrt();
    let theta = z.im.atan2(z.re) * R::from_f64(0.5);
    let (s, c) = theta.sin_cos();
    C::new(c * mag, s * mag)
}

/// `sin z = sin x cosh y + i cos x sinh y`.
pub fn sin<R: Real>(z: C<R>) -> C<R> {
    let (s, c) = z.re.sin_cos();
    C::new(s * z.im.cosh(), c * z.im.sinh())
}

/// `cos z = cos x cosh y - i sin x sinh y`.
pub fn cos<R: Real>(z: C<R>) -> C<R> {
    let (s, c) = z.re.sin_cos();
    C::new(c * z.im.cosh(), -(s * z.im.sinh()))
}

/// `conj(cos z)`, the "cosxx" function that reproduces a bug in Fractint 16's
/// cosine.
pub fn cosxx<R: Real>(z: C<R>) -> C<R> {
    let (s, c) = z.re.sin_cos();
    C::new(c * z.im.cosh(), s * z.im.sinh())
}

/// `sinh z = sinh x cos y + i cosh x sin y`.
pub fn sinh<R: Real>(z: C<R>) -> C<R> {
    let (s, c) = z.im.sin_cos();
    C::new(z.re.sinh() * c, z.re.cosh() * s)
}

/// `cosh z = cosh x cos y + i sinh x sin y`.
pub fn cosh<R: Real>(z: C<R>) -> C<R> {
    let (s, c) = z.im.sin_cos();
    C::new(z.re.cosh() * c, z.re.sinh() * s)
}

fn denom_or_inf<R: Real>(num: C<R>, denom: R) -> C<R> {
    if denom.abs() <= R::MIN_POSITIVE {
        return C::new(R::INFINITY, R::INFINITY);
    }
    C::new(num.re / denom, num.im / denom)
}

/// `tan z = (sin 2x + i sinh 2y) / (cos 2x + cosh 2y)`.
pub fn tan<R: Real>(z: C<R>) -> C<R> {
    let (x2, y2) = (z.re + z.re, z.im + z.im);
    let (s, c) = x2.sin_cos();
    denom_or_inf(C::new(s, y2.sinh()), c + y2.cosh())
}

/// `cotan z = (sin 2x - i sinh 2y) / (cosh 2y - cos 2x)`.
pub fn cotan<R: Real>(z: C<R>) -> C<R> {
    let (x2, y2) = (z.re + z.re, z.im + z.im);
    let (s, c) = x2.sin_cos();
    denom_or_inf(C::new(s, -y2.sinh()), y2.cosh() - c)
}

/// `tanh z = (sinh 2x + i sin 2y) / (cosh 2x + cos 2y)`.
pub fn tanh<R: Real>(z: C<R>) -> C<R> {
    let (x2, y2) = (z.re + z.re, z.im + z.im);
    let (s, c) = y2.sin_cos();
    denom_or_inf(C::new(x2.sinh(), s), x2.cosh() + c)
}

/// `cotanh z = (sinh 2x - i sin 2y) / (cosh 2x - cos 2y)`.
pub fn cotanh<R: Real>(z: C<R>) -> C<R> {
    let (x2, y2) = (z.re + z.re, z.im + z.im);
    let (s, c) = y2.sin_cos();
    denom_or_inf(C::new(x2.sinh(), -s), x2.cosh() - c)
}

/// `asin z = -i log(iz + sqrt(1 - z²))`.
pub fn asin<R: Real>(z: C<R>) -> C<R> {
    let z2 = mul(z, z);
    let root = sqrt(C::new(R::ONE - z2.re, -z2.im));
    let l = log(C::new(root.re - z.im, root.im + z.re));
    C::new(l.im, -l.re)
}

/// `acos z = -i log(z + sqrt(z² - 1))`.
pub fn acos<R: Real>(z: C<R>) -> C<R> {
    let z2 = mul(z, z);
    let root = sqrt(C::new(z2.re - R::ONE, z2.im));
    let l = log(add(z, root));
    C::new(l.im, -l.re)
}

/// `asinh z = log(z + sqrt(z² + 1))`.
pub fn asinh<R: Real>(z: C<R>) -> C<R> {
    let z2 = mul(z, z);
    let root = sqrt(C::new(z2.re + R::ONE, z2.im));
    log(add(z, root))
}

/// `acosh z = log(z + sqrt(z² - 1))`.
pub fn acosh<R: Real>(z: C<R>) -> C<R> {
    let z2 = mul(z, z);
    let root = sqrt(C::new(z2.re - R::ONE, z2.im));
    log(add(z, root))
}

/// `atanh z = ½ log((1 + z) / (1 - z))`, with Fractint's special cases: a purely
/// imaginary `z` gives `i atan(y)`, `±1` is returned unchanged, and a real `z`
/// inside `(-1, 1)` uses the real formula.
pub fn atanh<R: Real>(z: C<R>) -> C<R> {
    let half = R::from_f64(0.5);
    if z.re == R::ZERO {
        return C::new(R::ZERO, z.im.atan());
    }
    if z.im == R::ZERO {
        if z.re.abs() == R::ONE {
            return z;
        }
        if z.re.abs() < R::ONE {
            return C::real(((R::ONE + z.re) / (R::ONE - z.re)).ln() * half);
        }
    }
    let q = div(C::new(R::ONE + z.re, z.im), C::new(R::ONE - z.re, -z.im));
    let l = log(q);
    C::new(half * l.re, half * l.im)
}

/// `atan z = (i/2) log((1 - iz) / (1 + iz))`, with Fractint's special cases for
/// zero, real and imaginary arguments.
pub fn atan<R: Real>(z: C<R>) -> C<R> {
    let half = R::from_f64(0.5);
    if z.re == R::ZERO && z.im == R::ZERO {
        return C::zero();
    }
    if z.im == R::ZERO {
        return C::real(z.re.atan());
    }
    if z.re == R::ZERO {
        let t = atanh(C::real(z.im));
        return C::new(-t.im, t.re);
    }
    // iz = (-y, x)
    let q = div(C::new(R::ONE + z.im, -z.re), C::new(R::ONE - z.im, z.re));
    let l = log(q);
    C::new(-l.im * half, half * l.re)
}

/// `(sqrt(x² + y²), 0)`.
pub fn cabs<R: Real>(z: C<R>) -> C<R> {
    C::real(z.norm_sqr().sqrt())
}

/// Component-wise absolute value.
pub fn abs<R: Real>(z: C<R>) -> C<R> {
    C::new(z.re.abs(), z.im.abs())
}

/// Component-wise `floor(x + ½)`.
pub fn round<R: Real>(z: C<R>) -> C<R> {
    let half = R::from_f64(0.5);
    C::new((z.re + half).floor(), (z.im + half).floor())
}

/// The largest exponent [`pow`] evaluates by repeated multiplication.
pub const MAX_INT_POWER: i32 = 64;

/// `aᵇ`. A real integer exponent up to [`MAX_INT_POWER`] in size is evaluated by
/// repeated squaring, which is exact where Fractint's fast parser was (it turned
/// `z^2` into `sqr(z)`); other exponents use `exp(b log a)`, with `0ᵇ = 0` as in
/// Fractint.
pub fn pow<R: Real>(a: C<R>, b: C<R>) -> C<R> {
    let limit = R::from_f64(f64::from(MAX_INT_POWER));
    if b.im == R::ZERO && b.re == b.re.floor() && b.re.abs() <= limit {
        let n = b.re.to_f64() as i32;
        let mut result = C::real(R::ONE);
        let mut base = a;
        let mut k = n.unsigned_abs();
        while k > 0 {
            if k & 1 == 1 {
                result = mul(result, base);
            }
            k >>= 1;
            if k > 0 {
                base = sqr(base);
            }
        }
        return if n < 0 { recip(result) } else { result };
    }
    if a.re == R::ZERO && a.im == R::ZERO {
        return C::zero();
    }
    exp(mul(log(a), b))
}

#[cfg(test)]
mod tests {
    use super::*;

    type Z = C<f64>;

    fn close(a: Z, b: Z) -> bool {
        (a.re - b.re).abs() < 1e-12 * (1.0 + b.re.abs())
            && (a.im - b.im).abs() < 1e-12 * (1.0 + b.im.abs())
    }

    fn z(re: f64, im: f64) -> Z {
        C::new(re, im)
    }

    #[test]
    fn arithmetic_and_fractint_modulus() {
        assert_eq!(mul(z(1.0, 2.0), z(3.0, -1.0)), z(5.0, 5.0));
        assert!(close(div(z(5.0, 5.0), z(3.0, -1.0)), z(1.0, 2.0)));
        assert_eq!(modulus(z(3.0, 4.0)), z(25.0, 0.0));
        assert_eq!(sqr(z(1.0, 2.0)), mul(z(1.0, 2.0), z(1.0, 2.0)));
        let inf = div(z(1.0, 0.0), z(0.0, 0.0));
        assert!(inf.re.is_infinite() && inf.im.is_infinite());
    }

    #[test]
    fn elementary_functions_match_identities() {
        let a = z(0.3, -0.7);
        // exp(log a) = a, sqrt(a)² = a, sin² + cos² = 1.
        assert!(close(exp(log(a)), a));
        assert!(close(sqr(sqrt(a)), a));
        let s = sin(a);
        let c = cos(a);
        assert!(close(add(sqr(s), sqr(c)), z(1.0, 0.0)));
        // cosh² - sinh² = 1.
        assert!(close(sub(sqr(cosh(a)), sqr(sinh(a))), z(1.0, 0.0)));
        // tan = sin / cos, tanh = sinh / cosh, and the cotangents are reciprocals.
        assert!(close(tan(a), div(s, c)));
        assert!(close(cotan(a), div(c, s)));
        assert!(close(tanh(a), div(sinh(a), cosh(a))));
        assert!(close(cotanh(a), div(cosh(a), sinh(a))));
        assert_eq!(cosxx(a), C::new(c.re, -c.im));
    }

    #[test]
    fn inverse_functions_invert() {
        let a = z(0.3, -0.4);
        assert!(close(sin(asin(a)), a));
        assert!(close(cos(acos(a)), a));
        assert!(close(sinh(asinh(a)), a));
        assert!(close(cosh(acosh(a)), a));
        assert!(close(tan(atan(a)), a));
        assert!(close(tanh(atanh(a)), a));
    }

    #[test]
    fn fractint_special_cases() {
        assert_eq!(log(z(0.0, 0.0)), z(0.0, 0.0));
        assert_eq!(sqrt(z(0.0, 0.0)), z(0.0, 0.0));
        assert_eq!(atanh(z(1.0, 0.0)), z(1.0, 0.0));
        assert_eq!(atanh(z(-1.0, 0.0)), z(-1.0, 0.0));
        assert_eq!(atanh(z(0.0, 2.0)), z(0.0, 2f64.atan()));
        assert!(close(atanh(z(0.5, 0.0)), z(0.5f64.atanh(), 0.0)));
        assert_eq!(atan(z(0.0, 0.0)), z(0.0, 0.0));
        assert_eq!(atan(z(2.0, 0.0)), z(2f64.atan(), 0.0));
        assert_eq!(pow(z(0.0, 0.0), z(2.5, 1.0)), z(0.0, 0.0));
        assert_eq!(cabs(z(3.0, 4.0)), z(5.0, 0.0));
        assert_eq!(abs(z(-3.0, 4.0)), z(3.0, 4.0));
        assert_eq!(round(z(-2.5, 2.5)), z(-2.0, 3.0));
    }

    #[test]
    fn integer_powers_are_exact_products() {
        let a = z(0.7, -1.3);
        assert_eq!(pow(a, z(2.0, 0.0)), sqr(a));
        assert_eq!(pow(a, z(1.0, 0.0)), a);
        assert_eq!(pow(a, z(0.0, 0.0)), z(1.0, 0.0));
        assert!(close(pow(a, z(3.0, 0.0)), mul(sqr(a), a)));
        assert!(close(pow(a, z(-2.0, 0.0)), recip(sqr(a))));
        // A non-integer exponent goes through exp and log.
        let p = pow(a, z(2.5, 0.0));
        assert!(close(p, exp(mul(log(a), z(2.5, 0.0)))));
        assert!(close(pow(a, z(0.5, 0.0)), sqrt(a)));
    }

    #[test]
    fn f32_functions_track_f64() {
        for &x in &[0.1f32, 3.0, -7.5, 100.0, 1234.5, -20000.0] {
            let (s, c) = <f32 as Real>::sin_cos(x);
            let (s64, c64) = f64::from(x).sin_cos();
            assert!((f64::from(s) - s64).abs() < 1e-5, "sin {x}");
            assert!((f64::from(c) - c64).abs() < 1e-5, "cos {x}");
        }
        let a = C::new(0.7f32, -1.3f32);
        let b = C::new(0.7f64, -1.3f64);
        for (f32fn, f64fn) in [
            (
                sin::<f32> as fn(C<f32>) -> C<f32>,
                sin::<f64> as fn(C<f64>) -> C<f64>,
            ),
            (exp, exp),
            (log, log),
            (tanh, tanh),
            (atan, atan),
            (acosh, acosh),
        ] {
            let (x, y) = (f32fn(a), f64fn(b));
            assert!((f64::from(x.re) - y.re).abs() < 1e-5 && (f64::from(x.im) - y.im).abs() < 1e-5);
        }
    }
}
