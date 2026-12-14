// SPDX-License-Identifier: GPL-3.0-or-later

//! Deep zoom by perturbation (SPEC.md, "Deep-zoom details").
//!
//! One *reference orbit* is computed at high precision ([`BigComplex`]) on the
//! CPU. Every pixel then iterates only its small difference `δz` from that
//! orbit, in `f32` or floatexp on the GPU:
//!
//! ```text
//! δz' = (Z + δz)^d - Z^d + δc
//! ```
//!
//! Three refinements make this fast and correct:
//!
//! * **Bilinear approximation** ([`BlaTable`]): while `δz` is small,
//!   `δz' ≈ A δz + B δc`, and steps compose, so a pixel can skip `l`
//!   iterations at once with one table entry `(A, B, l)` valid while
//!   `|δz| < R`.
//! * **Rebasing** (Zhuoran's method): when the full value `z = Z + δz` gets
//!   smaller than `δz`, the pixel switches to the reference orbit that starts
//!   at 0, with `δz = z`. This removes most glitches before they happen.
//! * **Glitch detection** (Pauldelbrot's criterion `|z| ≪ |Z|`), for the
//!   cases rebasing is switched off or cannot help; glitched pixels are
//!   rendered again with a reference of their own.
//!
//! [`perturb_pixel`] runs the per-pixel loop on the CPU exactly as the GPU
//! shader does (in `f64` floatexp), and [`bignum_pixel`] iterates one pixel
//! at full precision; both serve as test oracles. [`ball_period`],
//! [`find_nucleus`] and [`nucleus_size`] locate minibrots, which is how the
//! deep test locations were found.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::bigfix::BigComplex;
use crate::floatexp::{FeComplex, FloatExp};
use crate::ir::BailoutTest;
use crate::{Complex, PixelMap};

/// How a deep-zoom formula starts each pixel's orbit (`p1` is the first
/// parameter).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeepInit {
    /// `z = pixel + p1` (Fractint's Mandelbrot types, `p1` offsets the start).
    PixelPlusP1,
    /// `z = pixel^d + p1` (Fractint's `julia`, which starts one step in).
    PixelPowerPlusP1,
    /// `z = pixel`.
    Pixel,
}

/// A formula `z → z^d + c` that perturbation can render.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeepFormula {
    /// The power `d`, 2 to 8.
    pub degree: u32,
    /// Julia form: `c` is `p1` for every pixel. Otherwise `c` is the pixel.
    pub julia: bool,
    /// How the orbit starts.
    pub init: DeepInit,
}

impl DeepFormula {
    /// The deep-zoom form of a built-in type, if it has one.
    pub fn for_builtin(name: &str) -> Option<Self> {
        let (degree, julia, init) = match name {
            "mandel" => (2, false, DeepInit::PixelPlusP1),
            "julia" => (2, true, DeepInit::PixelPowerPlusP1),
            "mandel4" => (4, false, DeepInit::PixelPlusP1),
            "julia4" => (4, true, DeepInit::Pixel),
            _ => return None,
        };
        Some(Self {
            degree,
            julia,
            init,
        })
    }
}

/// Everything that decides a deep-zoom orbit besides the point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeepSettings {
    /// The formula.
    pub formula: DeepFormula,
    /// The first parameter: the start offset, or Julia's `c`.
    pub p1: Complex,
    /// Fractint's iteration limit (at most `max_iter - 1` steps are taken).
    pub max_iter: u32,
    /// Bailout limit.
    pub bailout: f64,
    /// Bailout test.
    pub bailout_test: BailoutTest,
}

impl DeepSettings {
    /// Whether `z` is past the bailout (the GPU's `bail_continue`, negated).
    pub fn escaped(&self, z: Complex) -> bool {
        let b = self.bailout;
        let (x2, y2) = (z.re * z.re, z.im * z.im);
        match self.bailout_test {
            BailoutTest::Mod => x2 + y2 >= b,
            BailoutTest::Real => x2 >= b,
            BailoutTest::Imag => y2 >= b,
            BailoutTest::Or => x2 >= b || y2 >= b,
            BailoutTest::And => x2 >= b && y2 >= b,
            BailoutTest::Manh => (z.re.abs() + z.im.abs()).powi(2) >= b,
            BailoutTest::Manr => (z.re + z.im).powi(2) >= b,
        }
    }

    /// Whether a reference orbit has to stop at `z` (escaped, or too large to
    /// hold).
    fn reference_stops(&self, z: Complex) -> bool {
        let m = z.norm_sqr();
        !m.is_finite() || m > 1e20 || self.escaped(z)
    }
}

/// One stretch of [`Reference::values`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    /// Index of the first value.
    pub base: u32,
    /// Number of values.
    pub len: u32,
    /// First index (within the segment) that bilinear approximations start
    /// from.
    pub bla_first: u32,
}

/// A high-precision orbit, stored as floatexp values for the GPU.
#[derive(Clone, Debug)]
pub struct Reference {
    /// The pixel point the orbit belongs to.
    pub point: BigComplex,
    /// Every segment's values.
    pub values: Vec<FeComplex>,
    /// Where pixels start.
    pub start: Segment,
    /// Index in `start` where pixels begin.
    pub start_m: u32,
    /// The orbit from `z = 0`, which rebasing switches to.
    pub zero: Segment,
}

impl Reference {
    /// Whether pixels start on the orbit from zero (no separate start orbit).
    pub fn shared(&self) -> bool {
        self.start == self.zero
    }

    /// The values of `seg`.
    pub fn segment(&self, seg: Segment) -> &[FeComplex] {
        &self.values[seg.base as usize..(seg.base + seg.len) as usize]
    }
}

/// `z^d + c` at full precision.
fn step_big(z: &BigComplex, c: &BigComplex, d: u32) -> BigComplex {
    z.powi(d).add(c)
}

/// Iterates from `z0` until the orbit stops or holds `max_len` values.
fn orbit_values(
    settings: &DeepSettings,
    z0: BigComplex,
    c: &BigComplex,
    max_len: usize,
    out: &mut Vec<FeComplex>,
    stop: &AtomicBool,
) -> Option<u32> {
    let d = settings.formula.degree;
    let start = out.len();
    let mut z = z0;
    loop {
        let fe = z.to_fe();
        out.push(fe);
        if settings.reference_stops(fe.to_complex()) || out.len() - start >= max_len {
            break;
        }
        if (out.len() - start).is_multiple_of(STOP_CHECK) && stop.load(Ordering::Relaxed) {
            return None;
        }
        z = step_big(&z, c, d);
    }
    Some((out.len() - start) as u32)
}

/// Steps of a reference orbit between looks at whether to stop (well under
/// a millisecond at 1e-100).
const STOP_CHECK: usize = 1024;

/// The reference orbit for pixels around `point`, at `point`'s precision.
pub fn reference_orbit(settings: &DeepSettings, point: &BigComplex) -> Reference {
    reference_orbit_unless(settings, point, &AtomicBool::new(false)).expect("an orbit nobody stops")
}

/// [`reference_orbit`], or `None` once `stop` is set: an orbit on a worker
/// thread that no one needs any more stops within a few hundred steps.
pub fn reference_orbit_unless(
    settings: &DeepSettings,
    point: &BigComplex,
    stop: &AtomicBool,
) -> Option<Reference> {
    let frac = point.frac_limbs();
    let f = settings.formula;
    let d = f.degree;
    let p1 = BigComplex::from_complex(settings.p1, frac);
    let c = if f.julia { p1.clone() } else { point.clone() };
    let max_iter = settings.max_iter.max(1) as usize;
    let mut values = Vec::new();
    // Values 0..=max_iter: a pixel at step n of a shared orbit reads index n + 1.
    let zero_len = orbit_values(
        settings,
        BigComplex::zero(frac),
        &c,
        max_iter + 1,
        &mut values,
        stop,
    )?;
    let zero = Segment {
        base: 0,
        len: zero_len,
        // Z = 0 at index 0: no approximation starts there.
        bla_first: 1,
    };
    let p1_zero = settings.p1 == Complex::new(0.0, 0.0);
    let start_z0 = match f.init {
        DeepInit::PixelPlusP1 if !f.julia && p1_zero => None,
        DeepInit::PixelPlusP1 => Some(point.add(&p1)),
        DeepInit::PixelPowerPlusP1 => Some(point.powi(d).add(&p1)),
        DeepInit::Pixel => Some(point.clone()),
    };
    let (start, start_m) = match start_z0 {
        None => (zero, 1),
        Some(z0) => {
            let base = values.len() as u32;
            let len = orbit_values(settings, z0, &c, max_iter, &mut values, stop)?;
            (
                Segment {
                    base,
                    len,
                    bla_first: 0,
                },
                0,
            )
        }
    };
    Some(Reference {
        point: point.clone(),
        values,
        start,
        start_m,
        zero,
    })
}

/// `(Z + δz)^d - Z^d + δc` without cancellation (Horner on the binomial
/// expansion), as the GPU computes it.
pub fn perturb_step(z: FeComplex, dz: FeComplex, dc: FeComplex, degree: u32) -> FeComplex {
    let d = degree;
    let mut p = dz.add(z.scale(f64::from(d)));
    let mut zpow = z;
    let mut coef = f64::from(d);
    let mut k = d - 1;
    while k > 1 {
        coef = coef * f64::from(k) / f64::from(d - k + 1);
        zpow = zpow.mul(z);
        p = p.mul(dz).add(zpow.scale(coef));
        k -= 1;
    }
    p.mul(dz).add(dc)
}

/// The tolerance of the bilinear approximation: the dropped terms stay below
/// this fraction of the kept ones (the precision of an `f32` delta).
pub const BLA_EPSILON: f64 = 1.0 / (1u64 << 24) as f64;

/// One bilinear approximation: `δz_{m+l} = a δz_m + b δc`, valid while
/// `|δz_m| < r`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bla {
    /// Coefficient of `δz`.
    pub a: FeComplex,
    /// Coefficient of `δc`.
    pub b: FeComplex,
    /// Validity radius.
    pub r: FloatExp,
}

/// Bilinear approximations for every aligned stretch of a reference orbit:
/// level `k` holds the approximations for `2^k` steps that start at
/// `bla_first + j 2^k`.
#[derive(Clone, Debug, Default)]
pub struct BlaTable {
    /// Every level of every segment.
    pub entries: Vec<Bla>,
    /// For the start segment (0) and the orbit from zero (1): `(offset,
    /// count)` of each level in `entries`.
    pub levels: [Vec<(u32, u32)>; 2],
}

/// The single-step approximation at reference value `z`.
fn single_bla(z: FeComplex, formula: &DeepFormula, epsilon: f64) -> Bla {
    let d = formula.degree;
    let mut a = FeComplex::from_complex(Complex::new(f64::from(d), 0.0));
    for _ in 1..d {
        a = a.mul(z);
    }
    let b = if formula.julia {
        FeComplex::ZERO
    } else {
        FeComplex::from_complex(Complex::new(1.0, 0.0))
    };
    // |C(d,2) Z^(d-2) δz²| < ε |d Z^(d-1) δz|  ⇔  |δz| < ε 2|Z| / (d - 1).
    let r = z.norm().scale(epsilon * 2.0 / f64::from(d - 1));
    Bla { a, b, r }
}

/// `y` after `x`.
fn merge_bla(x: &Bla, y: &Bla, max_dc: FloatExp) -> Bla {
    let a = y.a.mul(x.a);
    let b = y.a.mul(x.b).add(y.b);
    let after_x = x.b.norm().mul(max_dc);
    let r = if x.a.is_zero() {
        if after_x < y.r {
            x.r
        } else {
            FloatExp::ZERO
        }
    } else {
        let room = y.r.sub(after_x);
        if room > FloatExp::ZERO {
            x.r.min(room.div(x.a.norm()))
        } else {
            FloatExp::ZERO
        }
    };
    Bla { a, b, r }
}

/// Builds the approximation table for `reference`; `max_dc` is the largest
/// `|δc|` of any pixel that will use it.
pub fn build_bla(
    reference: &Reference,
    formula: &DeepFormula,
    max_dc: FloatExp,
    epsilon: f64,
) -> BlaTable {
    let mut table = BlaTable::default();
    let segments = [reference.start, reference.zero];
    for (si, seg) in segments.iter().enumerate() {
        if si == 1 && reference.shared() {
            table.levels[1] = table.levels[0].clone();
            break;
        }
        let vals = reference.segment(*seg);
        let first = seg.bla_first as usize;
        if vals.len() < first + 2 {
            continue;
        }
        let mut level: Vec<Bla> = vals[first..vals.len() - 1]
            .iter()
            .map(|z| single_bla(*z, formula, epsilon))
            .collect();
        loop {
            table.levels[si].push((table.entries.len() as u32, level.len() as u32));
            table.entries.extend_from_slice(&level);
            if level.len() < 2 || table.levels[si].len() >= 31 {
                break;
            }
            level = level
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[x, y]| merge_bla(x, y, max_dc))
                .collect();
        }
    }
    table
}

/// `δc` of pixel `(col, row)` when the reference sits `offset` away from the
/// image centre (`offset = centre - reference point`).
pub fn pixel_dc(offset: FeComplex, map: &PixelMap, col: u32, row: u32) -> FeComplex {
    let px = f64::from(col) + 0.5 - f64::from(map.size[0]) * 0.5;
    let py = f64::from(map.size[1]) * 0.5 - (f64::from(row) + 0.5);
    let sx = FeComplex::from_complex(map.step_x).scale(px);
    let sy = FeComplex::from_complex(map.step_y).scale(py);
    offset.add(sx.add(sy))
}

/// The largest `|δc|` in an image (at one of its corners).
pub fn max_dc(offset: FeComplex, map: &PixelMap) -> FloatExp {
    let [w, h] = map.size;
    [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)]
        .into_iter()
        .map(|(x, y)| pixel_dc(offset, map, x, y).norm())
        .fold(FloatExp::ZERO, FloatExp::max)
}

/// Which refinements the per-pixel loop uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerturbOptions {
    /// Skip iterations with the approximation table.
    pub bla: bool,
    /// Switch to the orbit from zero when `|z| < |δz|`.
    pub rebase: bool,
    /// Flag pixels where `|z| < 2^-10 |Z|`.
    pub glitch_check: bool,
}

impl Default for PerturbOptions {
    fn default() -> Self {
        Self {
            bla: true,
            rebase: true,
            glitch_check: true,
        }
    }
}

/// `log2` of Pauldelbrot's glitch tolerance: a pixel whose `|z|` falls below
/// `2^GLITCH_LOG2 |Z|` has lost its precision.
pub const GLITCH_LOG2: f64 = -10.0;

/// What one pixel's loop found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelResult {
    /// Iterations done (Fractint's count; `max_iter` when inside).
    pub count: u32,
    /// Whether the orbit escaped.
    pub escaped: bool,
    /// Whether a glitch was detected (the result is then not trustworthy).
    pub glitched: bool,
    /// The final `z`.
    pub z: Complex,
    /// Loop rounds taken (regular steps plus approximation steps).
    pub rounds: u32,
}

/// The starting `δz` for a pixel `δc` away from the reference point.
pub fn initial_dz(reference: &Reference, settings: &DeepSettings, dc: FeComplex) -> FeComplex {
    match settings.formula.init {
        DeepInit::PixelPlusP1 | DeepInit::Pixel => dc,
        DeepInit::PixelPowerPlusP1 => perturb_step(
            reference.point.to_fe(),
            dc,
            FeComplex::ZERO,
            settings.formula.degree,
        ),
    }
}

/// One pixel's perturbation loop, exactly as the GPU runs it.
pub fn perturb_pixel(
    reference: &Reference,
    bla: Option<&BlaTable>,
    settings: &DeepSettings,
    dc: FeComplex,
    options: PerturbOptions,
) -> PixelResult {
    let d = settings.formula.degree;
    let max_iter = settings.max_iter;
    let dc_iter = if settings.formula.julia {
        FeComplex::ZERO
    } else {
        dc
    };
    let mut dz = initial_dz(reference, settings, dc);
    let mut seg = reference.start;
    let mut si = 0usize;
    let mut m = reference.start_m;
    let at = |seg: Segment, m: u32| reference.values[(seg.base + m) as usize];
    let mut z = at(seg, m).add(dz);
    let mut n = 0u32;
    let mut rounds = 0u32;
    let mut escaped = false;
    let mut glitched = false;
    loop {
        if n + 1 >= max_iter {
            break;
        }
        let mut stepped = false;
        if let (true, Some(t)) = (options.bla, bla) {
            let levels = &t.levels[si];
            if m >= seg.bla_first && !levels.is_empty() {
                let rel = m - seg.bla_first;
                let top = levels.len() as u32 - 1;
                let mut k = if rel == 0 {
                    top
                } else {
                    rel.trailing_zeros().min(top)
                };
                let lz = dz.norm();
                loop {
                    let (offset, count) = levels[k as usize];
                    let j = rel >> k;
                    let l = 1u32 << k;
                    if j < count && n + l < max_iter {
                        let b = t.entries[(offset + j) as usize];
                        if lz < b.r {
                            dz = b.a.mul(dz).add(b.b.mul(dc_iter));
                            m += l;
                            n += l;
                            stepped = true;
                            break;
                        }
                    }
                    if k == 0 {
                        break;
                    }
                    k -= 1;
                }
            }
        }
        if !stepped {
            dz = perturb_step(at(seg, m), dz, dc_iter, d);
            m += 1;
            n += 1;
        }
        rounds += 1;
        let zr = at(seg, m);
        z = zr.add(dz);
        if settings.escaped(z.to_complex()) {
            escaped = true;
            break;
        }
        if m + 1 >= seg.len || (options.rebase && z.norm() < dz.norm()) {
            dz = z;
            seg = reference.zero;
            si = 1;
            m = 0;
        } else if options.glitch_check && z.norm().log2() < zr.norm().log2() + GLITCH_LOG2 {
            glitched = true;
            break;
        }
    }
    PixelResult {
        count: if escaped || glitched { n } else { max_iter },
        escaped,
        glitched,
        z: z.to_complex(),
        rounds,
    }
}

/// One pixel at full precision: Fractint's loop on [`BigComplex`] numbers.
/// Returns the count (`max_iter` inside) and whether it escaped.
pub fn bignum_pixel(settings: &DeepSettings, pixel: &BigComplex) -> (u32, bool) {
    let frac = pixel.frac_limbs();
    let f = settings.formula;
    let d = f.degree;
    let p1 = BigComplex::from_complex(settings.p1, frac);
    let c = if f.julia { p1.clone() } else { pixel.clone() };
    let mut z = match f.init {
        DeepInit::PixelPlusP1 => pixel.add(&p1),
        DeepInit::PixelPowerPlusP1 => pixel.powi(d).add(&p1),
        DeepInit::Pixel => pixel.clone(),
    };
    let mut n = 0;
    loop {
        if n + 1 >= settings.max_iter {
            return (settings.max_iter, false);
        }
        n += 1;
        z = step_big(&z, &c, d);
        if settings.escaped(z.to_complex()) {
            return (n, true);
        }
    }
}

/// One point's orbit at full precision (see [`point_orbit`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PointOrbit {
    /// `z` at the start and after each step.
    pub values: Vec<FeComplex>,
    /// Each value minus the origin asked for, at full precision, so that
    /// values next to a deep view can be placed on it.
    pub deltas: Vec<FeComplex>,
    /// Whether the last value escaped.
    pub escaped: bool,
}

/// One point's orbit at full precision, for the point probe: `z` at the start
/// and after each step, iterated exactly as [`bignum_pixel`] iterates, up to
/// `max_len` values whatever the iteration limit. It ends with the value that
/// escaped, if one did, or before a value too large to hold (which a bailout
/// test other than `mod` can allow). With an `origin` (at `point`'s
/// precision), each value's difference from it is kept too.
pub fn point_orbit(
    settings: &DeepSettings,
    point: &BigComplex,
    max_len: usize,
    origin: Option<&BigComplex>,
) -> PointOrbit {
    let frac = point.frac_limbs();
    let f = settings.formula;
    let d = f.degree;
    let p1 = BigComplex::from_complex(settings.p1, frac);
    let c = if f.julia { p1.clone() } else { point.clone() };
    let mut z = match f.init {
        DeepInit::PixelPlusP1 => point.add(&p1),
        DeepInit::PixelPowerPlusP1 => point.powi(d).add(&p1),
        DeepInit::Pixel => point.clone(),
    };
    let origin = origin.map(|o| o.with_frac(frac));
    let mut out = PointOrbit {
        values: vec![z.to_fe()],
        deltas: Vec::new(),
        escaped: false,
    };
    let delta = |z: &BigComplex, out: &mut PointOrbit| {
        if let Some(o) = &origin {
            out.deltas.push(z.sub(o).to_fe());
        }
    };
    delta(&z, &mut out);
    while out.values.len() < max_len {
        z = step_big(&z, &c, d);
        let fe = z.to_fe();
        let zc = fe.to_complex();
        let m = zc.norm_sqr();
        if settings.escaped(zc) {
            out.values.push(fe);
            delta(&z, &mut out);
            out.escaped = true;
            break;
        }
        if !m.is_finite() || m > 1e20 {
            break;
        }
        out.values.push(fe);
        delta(&z, &mut out);
    }
    out
}

/// The period of the lowest-period minibrot whose atom domain holds the disc
/// `|c - center| < radius`, up to `max_period` (`z² + c`).
pub fn ball_period(center: &BigComplex, radius: FloatExp, max_period: u32) -> Option<u32> {
    let frac = center.frac_limbs();
    let one = FeComplex::from_complex(Complex::new(1.0, 0.0));
    let mut z = BigComplex::zero(frac);
    let mut dz = FeComplex::ZERO;
    for n in 1..=max_period {
        dz = z.to_fe().mul(dz).scale(2.0).add(one);
        z = z.sqr().add(center);
        let zf = z.to_fe();
        if zf.norm() < dz.norm().mul(radius) {
            return Some(n);
        }
        if zf.to_complex().norm_sqr() > 4.0 {
            return None;
        }
    }
    None
}

/// Newton's method for the nucleus of a period-`period` minibrot near
/// `guess` (`z² + c`), at `guess`'s precision. `None` if it does not settle
/// within `max_steps`.
pub fn find_nucleus(guess: &BigComplex, period: u32, max_steps: u32) -> Option<BigComplex> {
    let frac = guess.frac_limbs();
    let one = FeComplex::from_complex(Complex::new(1.0, 0.0));
    let done = -(64.0 * frac as f64) + 24.0;
    let mut c = guess.clone();
    for _ in 0..max_steps {
        let mut z = BigComplex::zero(frac);
        let mut dz = FeComplex::ZERO;
        for _ in 0..period {
            dz = z.to_fe().mul(dz).scale(2.0).add(one);
            z = z.sqr().add(&c);
        }
        let step = z.to_fe().div(dz);
        if !step.re.is_finite() || !step.im.is_finite() {
            return None;
        }
        c = c.sub(&BigComplex::from_fe(step, frac));
        if step.is_zero() || step.norm().log2() < done {
            return Some(c);
        }
    }
    None
}

/// Estimated size (and orientation) of the minibrot with nucleus `c` and
/// period `period`: its radius is about `|size|`.
pub fn nucleus_size(c: &BigComplex, period: u32) -> FeComplex {
    let frac = c.frac_limbs();
    let one = FeComplex::from_complex(Complex::new(1.0, 0.0));
    let mut z = BigComplex::zero(frac);
    let mut l = one;
    let mut b = one;
    for _ in 1..period {
        z = z.sqr().add(c);
        l = z.to_fe().mul(l).scale(2.0);
        b = b.add(one.div(l));
    }
    one.div(b.mul(l).mul(l))
}

/// A minibrot found by [`find_minibrot`].
#[derive(Clone, Debug)]
pub struct Minibrot {
    /// Its period.
    pub period: u32,
    /// Its nucleus, at enough precision to zoom into it.
    pub nucleus: BigComplex,
    /// Its size and orientation (see [`nucleus_size`]).
    pub size: FeComplex,
}

/// The lowest-period minibrot whose atom domain holds the disc
/// `|c - near| < radius` (`z² + c`): its period by [`ball_period`], then
/// Newton's method for its nucleus, raising the precision until it resolves
/// the minibrot (minibrots can be far smaller than the disc).
pub fn find_minibrot(near: &BigComplex, radius: FloatExp, max_period: u32) -> Option<Minibrot> {
    let period = ball_period(near, radius, max_period)?;
    let mut nucleus = find_nucleus(near, period, 64)?;
    loop {
        let size = nucleus_size(&nucleus, period);
        let frac = crate::bigfix::frac_limbs_for_log2(size.norm().log2() - 16.0);
        if frac <= nucleus.frac_limbs() {
            return Some(Minibrot {
                period,
                nucleus,
                size,
            });
        }
        nucleus = find_nucleus(&nucleus.with_frac(frac), period, 64)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bigfix::frac_limbs_for;
    use crate::View;

    fn mandel(max_iter: u32) -> DeepSettings {
        DeepSettings {
            formula: DeepFormula::for_builtin("mandel").unwrap(),
            p1: Complex::new(0.0, 0.0),
            max_iter,
            bailout: 4.0,
            bailout_test: BailoutTest::Mod,
        }
    }

    #[test]
    fn steps_match_the_direct_formula() {
        let z = FeComplex::from_complex(Complex::new(0.3, -0.4));
        let dz = FeComplex::from_complex(Complex::new(1e-3, 2e-3));
        let dc = FeComplex::from_complex(Complex::new(-1e-4, 0.0));
        for d in [2u32, 3, 4, 5] {
            let zc = Complex::new(0.3, -0.4);
            let dzc = Complex::new(1e-3, 2e-3);
            let pow = |v: Complex| (1..d).fold(v, |acc, _| acc * v);
            let want = pow(zc + dzc) - pow(zc) + Complex::new(-1e-4, 0.0);
            let got = perturb_step(z, dz, dc, d).to_complex();
            assert!(
                (got - want).norm() < 1e-15,
                "degree {d}: {got:?} vs {want:?}"
            );
        }
    }

    #[test]
    fn reference_orbits_share_the_orbit_from_zero() {
        let s = mandel(100);
        let point = BigComplex::from_complex(Complex::new(-0.5, 0.1), 2);
        let r = reference_orbit(&s, &point);
        assert!(r.shared());
        assert_eq!(r.start_m, 1);
        assert_eq!(r.values[0], FeComplex::ZERO);
        assert_eq!(r.values[1].to_complex(), Complex::new(-0.5, 0.1));
        // Inside the set: the orbit runs to the limit.
        assert_eq!(r.zero.len, 101);
        // A Julia set needs its own start orbit.
        let julia = DeepSettings {
            formula: DeepFormula::for_builtin("julia").unwrap(),
            p1: Complex::new(-0.75, 0.1),
            ..s
        };
        let j = reference_orbit(&julia, &BigComplex::from_complex(Complex::new(0.1, 0.2), 2));
        assert!(!j.shared());
        let s0 = j.segment(j.start)[0].to_complex();
        let want = Complex::new(0.1, 0.2).sqr() + Complex::new(-0.75, 0.1);
        assert!((s0 - want).norm() < 1e-15);
        // An escaping point stops when it escapes.
        let out = reference_orbit(&s, &BigComplex::from_complex(Complex::new(1.0, 0.0), 2));
        assert_eq!(out.zero.len, 3); // 0, 1, 2 (|2|² reaches the limit)
    }

    #[test]
    fn an_orbit_told_to_stop_stops() {
        // Inside the set, so the orbit runs to the limit unless stopped.
        let s = mandel(10 * STOP_CHECK as u32);
        let point = BigComplex::from_complex(Complex::new(-0.5, 0.1), 2);
        let go_on = AtomicBool::new(false);
        let whole = reference_orbit_unless(&s, &point, &go_on).expect("not stopped");
        assert_eq!(whole.values, reference_orbit(&s, &point).values);
        assert!(reference_orbit_unless(&s, &point, &AtomicBool::new(true)).is_none());
        // An orbit shorter than the steps between looks is done before it
        // looks.
        let short = mandel(STOP_CHECK as u32 / 2);
        assert!(reference_orbit_unless(&short, &point, &AtomicBool::new(true)).is_some());
    }

    /// A view `mag` deep next to the Misiurewicz point `c = i`, which has
    /// structure at every depth.
    fn near_i(mag: f64, size: [u32; 2]) -> (PixelMap, BigComplex) {
        let view = View {
            center: Complex::new(0.0, 1.0),
            mag,
        };
        let map = crate::Viewport::new(view, size[0], size[1]).pixel_map();
        let frac = frac_limbs_for(map.pixel_step());
        // Off the point itself by a third of the frame.
        let shift =
            FeComplex::from_complex(Complex::new(0.3, 0.2)).scale_fe(FloatExp::from_f64(2.0 / mag));
        (
            map,
            BigComplex::from_complex(view.center, frac).offset(shift),
        )
    }

    /// Perturbation (with and without the table) against full-precision
    /// iteration, 1e40 deep.
    #[test]
    fn perturbation_matches_bignum_iteration() {
        let s = mandel(3000);
        let (map, center) = near_i(1e40, [24, 18]);
        let r = reference_orbit(&s, &center);
        let table = build_bla(&r, &s.formula, max_dc(FeComplex::ZERO, &map), BLA_EPSILON);
        let mut differing = 0;
        let mut total = 0;
        let mut counts = std::collections::HashSet::new();
        for row in 0..18 {
            for col in 0..24 {
                let dc = pixel_dc(FeComplex::ZERO, &map, col, row);
                let (count, escaped) = bignum_pixel(&s, &center.offset(dc));
                counts.insert(count);
                for options in [
                    PerturbOptions::default(),
                    PerturbOptions {
                        bla: false,
                        ..PerturbOptions::default()
                    },
                ] {
                    let p = perturb_pixel(&r, Some(&table), &s, dc, options);
                    assert!(!p.glitched);
                    total += 1;
                    if p.escaped != escaped || p.count.abs_diff(count) > 1 {
                        differing += 1;
                    }
                }
            }
        }
        assert!(counts.len() > 5, "a flat image tests nothing: {counts:?}");
        assert!(differing * 100 <= total, "{differing} of {total} differ");
    }

    /// The probe's orbits end where full-precision iteration says the pixel
    /// escapes, follow the reference orbit value for value, and place each
    /// value against an origin at full precision, 1e30 deep and for every
    /// deep formula.
    #[test]
    fn point_orbits_match_bignum_iteration() {
        let s = mandel(2000);
        let (map, center) = near_i(1e30, [12, 9]);
        let mut escaped_seen = 0;
        for (col, row) in [(0, 0), (5, 4), (11, 8), (3, 7), (9, 2)] {
            let dc = pixel_dc(FeComplex::ZERO, &map, col, row);
            let point = center.offset(dc);
            let orbit = point_orbit(&s, &point, 10_000, Some(&center));
            let (count, bignum_escaped) = bignum_pixel(&s, &point);
            assert_eq!(orbit.escaped, bignum_escaped);
            if orbit.escaped {
                escaped_seen += 1;
                assert_eq!(orbit.values.len() - 1, count as usize);
            }
            let r = reference_orbit(&s, &point);
            let reference = &r.segment(r.start)[r.start_m as usize..];
            let n = orbit.values.len().min(reference.len());
            assert!(n > 20, "{n}");
            assert_eq!(&orbit.values[..n], &reference[..n]);
            // The start is the pixel itself: its offset from the centre.
            assert_eq!(orbit.deltas.len(), orbit.values.len());
            let start = orbit.deltas[0].sub(dc).norm().to_f64();
            assert!(start <= 1e-12 * dc.norm().to_f64(), "{start}");
        }
        assert!(escaped_seen > 0);
        for name in ["julia", "mandel4", "julia4"] {
            let s = DeepSettings {
                formula: DeepFormula::for_builtin(name).unwrap(),
                p1: Complex::new(-0.4, 0.6),
                ..mandel(500)
            };
            for c in [Complex::new(0.11, 0.37), Complex::new(0.6, -0.3)] {
                let point = BigComplex::from_complex(c, 2);
                let orbit = point_orbit(&s, &point, 10_000, None);
                let (count, bignum_escaped) = bignum_pixel(&s, &point);
                assert_eq!(orbit.escaped, bignum_escaped, "{name} {c:?}");
                if orbit.escaped {
                    assert_eq!(orbit.values.len() - 1, count as usize, "{name} {c:?}");
                }
                assert!(orbit.deltas.is_empty());
            }
        }
        // Past the iteration limit when asked: c = i is preperiodic and
        // never escapes; c = 1 starts at 1 and escapes at step 1 (|2|² = 4).
        let i = BigComplex::from_complex(Complex::new(0.0, 1.0), 2);
        let orbit = point_orbit(&mandel(10), &i, 50, None);
        assert_eq!(orbit, point_orbit(&s, &i, 50, None));
        assert_eq!(orbit.values.len(), 50);
        assert!(!orbit.escaped);
        let one = BigComplex::from_complex(Complex::new(1.0, 0.0), 2);
        let orbit = point_orbit(&mandel(10), &one, 50, None);
        assert!(orbit.escaped);
        assert_eq!(orbit.values.len(), 2);
    }

    #[test]
    fn approximations_skip_most_iterations() {
        let s = mandel(20_000);
        let (map, center) = near_i(1e100, [8, 8]);
        let r = reference_orbit(&s, &center);
        let table = build_bla(&r, &s.formula, max_dc(FeComplex::ZERO, &map), BLA_EPSILON);
        let dc = pixel_dc(FeComplex::ZERO, &map, 3, 5);
        let with = perturb_pixel(&r, Some(&table), &s, dc, PerturbOptions::default());
        let without = perturb_pixel(
            &r,
            Some(&table),
            &s,
            dc,
            PerturbOptions {
                bla: false,
                ..PerturbOptions::default()
            },
        );
        let exact = bignum_pixel(&s, &center.offset(dc));
        assert!(exact.1 && exact.0 > 200, "{exact:?}");
        assert_eq!((with.count, with.escaped), exact);
        assert_eq!((without.count, without.escaped), exact);
        assert!(
            with.rounds * 5 < without.rounds,
            "{} vs {} rounds",
            with.rounds,
            without.rounds
        );
    }

    #[test]
    fn nucleus_and_period_of_known_minibrots() {
        // The period-3 minibrot on the real axis: c ≈ -1.7548776662.
        let guess = BigComplex::from_complex(Complex::new(-1.75, 0.0), 2);
        assert_eq!(ball_period(&guess, FloatExp::from_f64(0.01), 100), Some(3));
        let n = find_nucleus(&guess, 3, 50).unwrap();
        assert!((n.re.to_f64() + 1.754_877_666_246_693).abs() < 1e-15);
        let size = nucleus_size(&n, 3).norm().to_f64();
        assert!(size > 0.01 && size < 0.05, "{size}");
        // The main cardioid has period 1.
        let zero = BigComplex::from_complex(Complex::new(0.0, 0.0), 1);
        assert_eq!(ball_period(&zero, FloatExp::from_f64(0.1), 10), Some(1));
    }

    #[test]
    fn julia_and_degree_four_follow_their_formulas() {
        for name in ["julia", "mandel4", "julia4"] {
            let s = DeepSettings {
                formula: DeepFormula::for_builtin(name).unwrap(),
                p1: Complex::new(-0.4, 0.6),
                ..mandel(500)
            };
            let view = View {
                center: Complex::new(0.11, 0.37),
                mag: 1e7,
            };
            let map = crate::Viewport::new(view, 12, 9).pixel_map();
            let frac = frac_limbs_for(map.pixel_step());
            let center = BigComplex::from_complex(view.center, frac);
            let r = reference_orbit(&s, &center);
            let table = build_bla(&r, &s.formula, max_dc(FeComplex::ZERO, &map), BLA_EPSILON);
            let mut differing = 0;
            for row in 0..9 {
                for col in 0..12 {
                    let dc = pixel_dc(FeComplex::ZERO, &map, col, row);
                    let want = bignum_pixel(&s, &center.offset(dc));
                    let got = perturb_pixel(&r, Some(&table), &s, dc, PerturbOptions::default());
                    if got.escaped != want.1 || got.count.abs_diff(want.0) > 1 {
                        differing += 1;
                    }
                }
            }
            assert!(differing <= 1, "{name}: {differing} of 108 differ");
        }
    }
}
