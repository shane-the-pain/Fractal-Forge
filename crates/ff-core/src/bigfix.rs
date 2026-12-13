// SPDX-License-Identifier: GPL-3.0-or-later

//! Arbitrary-precision fixed-point numbers for deep zoom (SPEC.md,
//! "Deep-zoom details").
//!
//! A [`BigFix`] is a signed number with one 64-bit integer limb and any number
//! of 64-bit fraction limbs, stored in two's complement. Fixed point fits the
//! job: reference orbits of `z^d + c` need the same *absolute* precision
//! everywhere (a few bits finer than a pixel), only add, subtract and multiply,
//! and never leave a small range. Precision grows with the zoom:
//! [`frac_limbs_for`] picks the number of fraction limbs.
//!
//! [`BigComplex`] pairs two of them.

use std::fmt;

use crate::floatexp::{FeComplex, FloatExp};
use crate::Complex;

/// Bits of precision kept beyond the pixel size.
const GUARD_BITS: f64 = 64.0;

/// Fraction limbs needed to address pixels of `pixel_step` (in complex units)
/// with [`GUARD_BITS`] to spare, at least one.
pub fn frac_limbs_for(pixel_step: f64) -> usize {
    if pixel_step > 0.0 && pixel_step.is_finite() {
        frac_limbs_for_log2(pixel_step.log2())
    } else {
        frac_limbs_for_log2(0.0)
    }
}

/// [`frac_limbs_for`] a step of `2^log2_step`, for steps below `f64`'s range.
pub fn frac_limbs_for_log2(log2_step: f64) -> usize {
    let bits = (-log2_step).max(0.0) + GUARD_BITS;
    ((bits / 64.0).ceil() as usize).max(1)
}

/// Fraction limbs that hold every digit of the decimal number `text` (such
/// as `-0.00125` or `1.5e-300`): its decimal places, with guard bits.
pub fn frac_limbs_for_text(text: &str) -> usize {
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.trim().parse::<i64>().unwrap_or(0)),
        None => (text, 0),
    };
    let places = mantissa.split_once('.').map_or(0, |(_, f)| f.len()) as i64 - exponent;
    frac_limbs_for_log2(-(places.max(0) as f64) * std::f64::consts::LOG2_10)
}

/// A signed fixed-point number: `limbs` read as one two's complement integer,
/// divided by `2^(64 × fraction limbs)`.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct BigFix {
    /// Little endian; the last limb is the integer part.
    limbs: Vec<u64>,
}

impl fmt::Debug for BigFix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BigFix({})", self.to_decimal(20))
    }
}

impl BigFix {
    /// Zero with `frac` fraction limbs.
    pub fn zero(frac: usize) -> Self {
        Self {
            limbs: vec![0; frac + 1],
        }
    }

    /// Number of 64-bit fraction limbs.
    pub fn frac_limbs(&self) -> usize {
        self.limbs.len() - 1
    }

    /// Whether the number is below zero.
    pub fn is_negative(&self) -> bool {
        (*self.limbs.last().expect("at least one limb") as i64) < 0
    }

    /// Whether the number is zero.
    pub fn is_zero(&self) -> bool {
        self.limbs.iter().all(|&l| l == 0)
    }

    /// `v` rounded toward zero to `frac` fraction limbs. NaN and values beyond
    /// ±2^63 give zero.
    pub fn from_f64(v: f64, frac: usize) -> Self {
        Self::from_floatexp(FloatExp::from_f64(v), frac)
    }

    /// `v` rounded toward zero to `frac` fraction limbs.
    pub fn from_floatexp(v: FloatExp, frac: usize) -> Self {
        let mut out = Self::zero(frac);
        if v.m == 0.0 || !v.m.is_finite() {
            return out;
        }
        // |m| in [0.5, 1): an integer of 53 bits times 2^-53.
        let mant = (v.m.abs() * (1u64 << 53) as f64) as u64;
        let shift = i64::from(v.e) - 53 + 64 * frac as i64;
        if shift + 53 > 64 * (frac as i64 + 1) - 1 {
            return out;
        }
        out.or_shifted(mant, shift);
        if v.m < 0.0 {
            out.negate();
        }
        out
    }

    /// The same number with `frac` fraction limbs (extra limbs are zero; dropped
    /// ones round toward minus infinity).
    pub fn with_frac(&self, frac: usize) -> Self {
        let old = self.frac_limbs();
        let mut limbs = Vec::with_capacity(frac + 1);
        if frac >= old {
            limbs.resize(frac - old, 0);
            limbs.extend_from_slice(&self.limbs);
        } else {
            limbs.extend_from_slice(&self.limbs[old - frac..]);
        }
        Self { limbs }
    }

    /// ORs `mant` in at bit position `shift` of the limb array (bits below 0 are
    /// dropped, bits above the top are lost).
    fn or_shifted(&mut self, mut mant: u64, mut shift: i64) {
        if shift < 0 {
            if shift <= -64 {
                return;
            }
            mant >>= -shift;
            shift = 0;
        }
        let i = (shift / 64) as usize;
        let bit = (shift % 64) as u32;
        if i < self.limbs.len() {
            self.limbs[i] |= mant << bit;
        }
        if bit > 0 && i + 1 < self.limbs.len() {
            self.limbs[i + 1] |= mant >> (64 - bit);
        }
    }

    fn negate(&mut self) {
        let mut carry = true;
        for l in &mut self.limbs {
            let (v, c) = (!*l).overflowing_add(u64::from(carry));
            *l = v;
            carry = c;
        }
    }

    /// `-self`.
    pub fn neg(&self) -> Self {
        let mut out = self.clone();
        out.negate();
        out
    }

    /// `|self|`.
    pub fn abs(&self) -> Self {
        if self.is_negative() {
            self.neg()
        } else {
            self.clone()
        }
    }

    fn check(&self, other: &Self) {
        assert_eq!(
            self.limbs.len(),
            other.limbs.len(),
            "BigFix operands must have the same precision"
        );
    }

    /// `self + other` (same precision; wraps past ±2^63).
    pub fn add(&self, other: &Self) -> Self {
        self.check(other);
        let mut limbs = Vec::with_capacity(self.limbs.len());
        let mut carry = false;
        for (a, b) in self.limbs.iter().zip(&other.limbs) {
            let (s1, c1) = a.overflowing_add(*b);
            let (s2, c2) = s1.overflowing_add(u64::from(carry));
            limbs.push(s2);
            carry = c1 || c2;
        }
        Self { limbs }
    }

    /// `self - other` (same precision; wraps past ±2^63).
    pub fn sub(&self, other: &Self) -> Self {
        self.check(other);
        let mut limbs = Vec::with_capacity(self.limbs.len());
        let mut borrow = false;
        for (a, b) in self.limbs.iter().zip(&other.limbs) {
            let (d1, b1) = a.overflowing_sub(*b);
            let (d2, b2) = d1.overflowing_sub(u64::from(borrow));
            limbs.push(d2);
            borrow = b1 || b2;
        }
        Self { limbs }
    }

    /// `self × other`, rounded toward zero (same precision; the integer part
    /// must stay within ±2^63).
    pub fn mul(&self, other: &Self) -> Self {
        self.check(other);
        let n = self.limbs.len();
        let frac = n - 1;
        let negative = self.is_negative() != other.is_negative();
        let a = self.abs();
        let b = other.abs();
        let mut prod = vec![0u64; 2 * n];
        for (i, &ai) in a.limbs.iter().enumerate() {
            if ai == 0 {
                continue;
            }
            let mut carry: u128 = 0;
            for (j, &bj) in b.limbs.iter().enumerate() {
                let t = u128::from(ai) * u128::from(bj) + u128::from(prod[i + j]) + carry;
                prod[i + j] = t as u64;
                carry = t >> 64;
            }
            prod[i + n] = carry as u64;
        }
        let mut out = Self {
            limbs: prod[frac..frac + n].to_vec(),
        };
        if negative {
            out.negate();
        }
        out
    }

    /// `self²`.
    pub fn sqr(&self) -> Self {
        self.mul(self)
    }

    /// `self × k` for a small integer `k` (wraps past ±2^63).
    pub fn mul_small(&self, k: i64) -> Self {
        let negative = self.is_negative() != (k < 0);
        let a = self.abs();
        let k = k.unsigned_abs();
        let mut carry: u128 = 0;
        let mut limbs = Vec::with_capacity(a.limbs.len());
        for l in &a.limbs {
            let t = u128::from(*l) * u128::from(k) + carry;
            limbs.push(t as u64);
            carry = t >> 64;
        }
        let mut out = Self { limbs };
        if negative {
            out.negate();
        }
        out
    }

    /// The value as mantissa and exponent, exact to 53 bits.
    pub fn to_floatexp(&self) -> FloatExp {
        let negative = self.is_negative();
        let a = self.abs();
        let Some(h) = a.limbs.iter().rposition(|&l| l != 0) else {
            return FloatExp::ZERO;
        };
        let hi = u128::from(a.limbs[h]) << 64;
        let lo = if h > 0 { u128::from(a.limbs[h - 1]) } else { 0 };
        let v = (hi | lo) as f64;
        let e = 64 * (h as i64 - 1 - a.frac_limbs() as i64);
        let fe = FloatExp::new(v, e as i32);
        if negative {
            fe.neg()
        } else {
            fe
        }
    }

    /// The nearest `f64` (0 below its range).
    pub fn to_f64(&self) -> f64 {
        self.to_floatexp().to_f64()
    }

    /// Reads a decimal number (`-1.25`, `3e-5`, `.5`) to `frac` fraction limbs,
    /// rounding toward zero. `None` for anything else or beyond ±2^63.
    pub fn parse(text: &str, frac: usize) -> Option<Self> {
        let s = text.trim();
        let (negative, s) = match s.as_bytes().first()? {
            b'-' => (true, &s[1..]),
            b'+' => (false, &s[1..]),
            _ => (false, s),
        };
        let (mantissa, exp10) = match s.find(['e', 'E']) {
            Some(i) => (&s[..i], s[i + 1..].parse::<i64>().ok()?),
            None => (s, 0),
        };
        let (int_part, frac_part) = match mantissa.find('.') {
            Some(i) => (&mantissa[..i], &mantissa[i + 1..]),
            None => (mantissa, ""),
        };
        if int_part.is_empty() && frac_part.is_empty() {
            return None;
        }
        let digits: Vec<u8> = int_part
            .bytes()
            .chain(frac_part.bytes())
            .map(|b| b.is_ascii_digit().then(|| b - b'0'))
            .collect::<Option<_>>()?;
        // Position of the decimal point within `digits`.
        let point = int_part.len() as i64 + exp10;
        if point > 19 + digits.len() as i64 {
            return None;
        }
        // Below the last fraction bit: zero.
        if point < -(frac as i64 * 20 + 2) {
            return Some(Self::zero(frac));
        }
        let mut int: u64 = 0;
        for k in 0..point.max(0) {
            let d = digits.get(k as usize).copied().unwrap_or(0);
            int = int.checked_mul(10)?.checked_add(u64::from(d))?;
        }
        if int >= 1 << 63 {
            return None;
        }
        // Fraction digits beyond what the limbs can hold do not matter.
        let useful = (frac as f64 * 64.0 * std::f64::consts::LOG10_2) as i64 + 4;
        let mut fraction = vec![0u64; frac];
        let first = point;
        let last = (digits.len() as i64).min(first.max(0) + useful);
        // Horner from the last digit: f = (d + f) / 10.
        let mut k = last - 1;
        while k >= first.min(last) {
            let d = if k >= 0 {
                digits.get(k as usize).copied().unwrap_or(0)
            } else {
                0
            };
            let mut rem = u128::from(d);
            for limb in fraction.iter_mut().rev() {
                let cur = (rem << 64) | u128::from(*limb);
                *limb = (cur / 10) as u64;
                rem = cur % 10;
            }
            k -= 1;
        }
        fraction.push(int);
        let mut out = Self { limbs: fraction };
        if negative {
            out.negate();
        }
        Some(out)
    }

    /// Decimal text with at most `digits` fraction digits (rounded to nearest,
    /// trailing zeros dropped).
    pub fn to_decimal(&self, digits: usize) -> String {
        let negative = self.is_negative();
        let a = self.abs();
        let frac = a.frac_limbs();
        let mut int = u128::from(a.limbs[frac]);
        let mut fraction: Vec<u64> = a.limbs[..frac].to_vec();
        let mut next_digit = || {
            let mut carry: u128 = 0;
            for limb in &mut fraction {
                let t = u128::from(*limb) * 10 + carry;
                *limb = t as u64;
                carry = t >> 64;
            }
            carry as u8
        };
        let mut text: Vec<u8> = (0..digits).map(|_| next_digit()).collect();
        // Round half up on the first dropped digit.
        if next_digit() >= 5 {
            let mut i = text.len();
            loop {
                if i == 0 {
                    int += 1;
                    break;
                }
                i -= 1;
                if text[i] == 9 {
                    text[i] = 0;
                } else {
                    text[i] += 1;
                    break;
                }
            }
        }
        while text.last() == Some(&0) {
            text.pop();
        }
        let mut out = String::new();
        if negative && (int != 0 || !text.is_empty()) {
            out.push('-');
        }
        out.push_str(&int.to_string());
        if !text.is_empty() {
            out.push('.');
            out.extend(text.iter().map(|&d| char::from(b'0' + d)));
        }
        out
    }
}

/// A complex number of two [`BigFix`] parts with the same precision.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct BigComplex {
    /// Real part.
    pub re: BigFix,
    /// Imaginary part.
    pub im: BigFix,
}

impl fmt::Debug for BigComplex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "BigComplex({} + {}i)",
            self.re.to_decimal(20),
            self.im.to_decimal(20)
        )
    }
}

impl BigComplex {
    /// Zero with `frac` fraction limbs.
    pub fn zero(frac: usize) -> Self {
        Self {
            re: BigFix::zero(frac),
            im: BigFix::zero(frac),
        }
    }

    /// `c` with `frac` fraction limbs.
    pub fn from_complex(c: Complex, frac: usize) -> Self {
        Self {
            re: BigFix::from_f64(c.re, frac),
            im: BigFix::from_f64(c.im, frac),
        }
    }

    /// `c` with `frac` fraction limbs.
    pub fn from_fe(c: FeComplex, frac: usize) -> Self {
        let (re, im) = c.parts();
        Self {
            re: BigFix::from_floatexp(re, frac),
            im: BigFix::from_floatexp(im, frac),
        }
    }

    /// Number of fraction limbs.
    pub fn frac_limbs(&self) -> usize {
        self.re.frac_limbs()
    }

    /// The same number with `frac` fraction limbs.
    pub fn with_frac(&self, frac: usize) -> Self {
        Self {
            re: self.re.with_frac(frac),
            im: self.im.with_frac(frac),
        }
    }

    /// `self + other`.
    pub fn add(&self, other: &Self) -> Self {
        Self {
            re: self.re.add(&other.re),
            im: self.im.add(&other.im),
        }
    }

    /// `self - other`.
    pub fn sub(&self, other: &Self) -> Self {
        Self {
            re: self.re.sub(&other.re),
            im: self.im.sub(&other.im),
        }
    }

    /// `self × other`.
    pub fn mul(&self, other: &Self) -> Self {
        let ac = self.re.mul(&other.re);
        let bd = self.im.mul(&other.im);
        let ad = self.re.mul(&other.im);
        let bc = self.im.mul(&other.re);
        Self {
            re: ac.sub(&bd),
            im: ad.add(&bc),
        }
    }

    /// `self²` with two real multiplications.
    pub fn sqr(&self) -> Self {
        let sum = self.re.add(&self.im);
        let diff = self.re.sub(&self.im);
        Self {
            re: sum.mul(&diff),
            im: self.re.mul(&self.im).mul_small(2),
        }
    }

    /// `self^d` for `d >= 1`.
    pub fn powi(&self, d: u32) -> Self {
        match d {
            0 => {
                let mut one = Self::zero(self.frac_limbs());
                one.re = BigFix::from_f64(1.0, self.frac_limbs());
                one
            }
            1 => self.clone(),
            2 => self.sqr(),
            _ if d.is_multiple_of(2) => self.powi(d / 2).sqr(),
            _ => self.powi(d - 1).mul(self),
        }
    }

    /// The nearest `f64` complex number.
    pub fn to_complex(&self) -> Complex {
        Complex::new(self.re.to_f64(), self.im.to_f64())
    }

    /// The value as a floatexp complex number.
    pub fn to_fe(&self) -> FeComplex {
        FeComplex::from_parts(self.re.to_floatexp(), self.im.to_floatexp())
    }

    /// Reads `re` and `im` as decimal text.
    pub fn parse(re: &str, im: &str, frac: usize) -> Option<Self> {
        Some(Self {
            re: BigFix::parse(re, frac)?,
            im: BigFix::parse(im, frac)?,
        })
    }

    /// Moves by a small offset given in floatexp.
    pub fn offset(&self, d: FeComplex) -> Self {
        self.add(&Self::from_fe(d, self.frac_limbs()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_text_is_rounded() {
        let x = BigFix::parse(&format!("0.{}6", "0".repeat(300)), 17).unwrap();
        assert_eq!(x.to_decimal(301), format!("0.{}6", "0".repeat(300)));
        assert_eq!(BigFix::parse("0.96", 2).unwrap().to_decimal(1), "1");
        assert_eq!(BigFix::parse("-1.25", 2).unwrap().to_decimal(1), "-1.3");
        assert_eq!(BigFix::parse("-0.004", 2).unwrap().to_decimal(2), "0");
        assert_eq!(BigFix::parse("2.5", 1).unwrap().to_decimal(3), "2.5");
    }

    #[test]
    fn limbs_hold_every_decimal_place() {
        assert_eq!(frac_limbs_for_text("0.5"), 2);
        let deep = format!("0.{}6", "0".repeat(300));
        let limbs = frac_limbs_for_text(&deep);
        assert_eq!(
            limbs,
            ((301.0 * std::f64::consts::LOG2_10 + 64.0) / 64.0_f64).ceil() as usize
        );
        assert_eq!(frac_limbs_for_text("6e-301"), limbs);
        assert_eq!(frac_limbs_for_text("1.5e3"), 1);
        let x = BigFix::parse(&deep, limbs).unwrap();
        assert!((x.to_floatexp().log2() - 6e-301_f64.log2()).abs() < 1e-9);
    }

    #[test]
    fn f64_values_round_trip() {
        for v in [
            0.0,
            1.0,
            -1.0,
            0.5,
            -0.743643887037151,
            1.25e-20,
            -3.0e-100,
            12345.678,
        ] {
            for frac in [1, 2, 6] {
                let b = BigFix::from_f64(v, frac);
                let back = b.to_f64();
                let tol = (v.abs() * 1e-15).max(2f64.powi(-64 * frac as i32 + 1));
                assert!((back - v).abs() <= tol, "{v} frac {frac}: {back}");
            }
        }
        assert!(BigFix::from_f64(-2.5, 2).is_negative());
        assert!(BigFix::from_f64(0.0, 2).is_zero());
    }

    #[test]
    fn arithmetic_matches_f64() {
        let vals = [0.75, -1.5, 0.3, -0.000123, 2.0];
        for &a in &vals {
            for &b in &vals {
                let (x, y) = (BigFix::from_f64(a, 3), BigFix::from_f64(b, 3));
                assert!((x.add(&y).to_f64() - (a + b)).abs() < 1e-15);
                assert!((x.sub(&y).to_f64() - (a - b)).abs() < 1e-15);
                assert!((x.mul(&y).to_f64() - a * b).abs() < 1e-15, "{a} * {b}");
            }
            let x = BigFix::from_f64(a, 3);
            assert!((x.mul_small(-3).to_f64() + 3.0 * a).abs() < 1e-15);
            assert_eq!(x.neg().neg(), x);
        }
    }

    #[test]
    fn precision_beyond_f64() {
        // 1 + 2^-100 survives with two fraction limbs, and squares correctly.
        let frac = 3;
        let tiny = BigFix::from_floatexp(FloatExp::new(1.0, -100), frac);
        let one = BigFix::from_f64(1.0, frac);
        let x = one.add(&tiny);
        assert_eq!(x.sub(&one), tiny);
        // (1 + t)² - 1 - 2t = t²: 2^-200 is below 3 limbs, so exactly 0.
        let sq = x.sqr().sub(&one).sub(&tiny.mul_small(2));
        assert!(sq.is_zero(), "{sq:?}");
        let fe = tiny.to_floatexp();
        assert_eq!((fe.m, fe.e), (0.5, -99));
    }

    #[test]
    fn decimal_text_round_trips() {
        let text = "-1.74995768370609350360221450607069970727110579726252077930242837820286008082972804887218672784431700831100544507655659531379747541999999995";
        let b = BigFix::parse(text, 8).unwrap();
        let back = b.to_decimal(150);
        // 8 limbs hold about 154 digits; everything printed matches.
        let n = back.len().min(text.len());
        assert_eq!(&back[..n - 2], &text[..n - 2]);
        assert_eq!(BigFix::parse("1e-3", 2).unwrap().to_f64(), 1e-3);
        assert_eq!(BigFix::parse(".5", 1).unwrap().to_decimal(10), "0.5");
        assert_eq!(BigFix::parse("-2.5E1", 1).unwrap().to_decimal(5), "-25");
        assert_eq!(BigFix::parse("0", 1).unwrap().to_decimal(5), "0");
        assert!(BigFix::parse("1.2.3", 1).is_none());
        assert!(BigFix::parse("", 1).is_none());
        assert!(BigFix::parse("1e30", 1).is_none());
        assert!(BigFix::parse("abc", 1).is_none());
    }

    #[test]
    fn precision_changes_keep_the_value() {
        let b = BigFix::parse("0.123456789012345678901234567890123456789", 3).unwrap();
        let wide = b.with_frac(5);
        assert_eq!(wide.to_decimal(38), b.to_decimal(38));
        assert_eq!(wide.with_frac(3), b);
        assert!(frac_limbs_for(1e-3) == 2 && frac_limbs_for(1e-300) == 17);
    }

    #[test]
    fn complex_powers() {
        let c = BigComplex::from_complex(Complex::new(0.3, -0.7), 3);
        let z2 = c.sqr().to_complex();
        let want = Complex::new(0.3 * 0.3 - 0.49, 2.0 * 0.3 * -0.7);
        assert!((z2 - want).norm_sqr() < 1e-28);
        let z4 = c.powi(4).to_complex();
        let w4 = want * want;
        assert!((z4 - w4).norm_sqr() < 1e-28);
        let z3 = c.powi(3).to_complex();
        let w3 = want * Complex::new(0.3, -0.7);
        assert!((z3 - w3).norm_sqr() < 1e-28);
    }
}
