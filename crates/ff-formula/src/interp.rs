// SPDX-License-Identifier: GPL-3.0-or-later

//! The CPU interpreter: runs a [`Program`] for one pixel at a time.
//!
//! In `f32` it mirrors the GPU code that `ff-render` generates operation for
//! operation; in `f64` it is the accurate reference. Both are the oracle in the
//! GPU tests, and the `f64` version renders previews and orbit traces.
//!
//! Per pixel: every predefined variable gets its value (user variables and `z`
//! start at zero), the initialization block runs once, then the iteration block
//! runs until the value of its last statement has a zero real part or it has
//! run `max_iter - 1` times. The count is the number of runs when the pixel
//! escaped, and `max_iter` for a pixel that stayed inside.

use ff_core::ir::{
    BailoutTest, BinOp, Block, FrameConsts, Func, Op, Predef, Program, ProgramParams, Stmt,
    VarKind, COUNT_SHIFT, MAX_COUNT,
};
use ff_core::{random, PixelRecord, RecordFlags};

use crate::cmath::{self, Real, C};
use crate::fmath;

/// The pixel being computed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelInput {
    /// The pixel's complex coordinate (`pixel`).
    pub pixel: [f64; 2],
    /// Column and row (`scrnpix`, `whitesq` and the `rand` seed).
    pub col: u32,
    /// Row.
    pub row: u32,
}

/// What happened to one pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelOutcome {
    /// Runs of the iteration block when it escaped, or `max_iter` if inside.
    pub count: u32,
    /// Whether the orbit escaped.
    pub escaped: bool,
    /// Inside by the Mandelbrot cardioid and bulb test, without iterating.
    pub interior_shortcut: bool,
    /// Final `z`.
    pub z: [f64; 2],
    /// Final value of the built-in `root` variable (basin index), 0 if unused.
    pub root: f64,
    /// For smooth colouring of an escaped orbit: `z` after up to
    /// [`SMOOTH_EXTRA_STEPS`] more runs of the iteration block, and how many ran.
    pub smooth_z: [f64; 2],
    /// See [`PixelOutcome::smooth_z`].
    pub smooth_extra: u32,
}

/// After an orbit escapes, smooth colouring runs the iteration block up to this
/// many more times, until `|z|²` passes [`SMOOTH_TARGET`], so the fractional
/// part comes from a large `|z|` and gradients have no seams at small bailouts.
/// The stored count is unaffected.
pub const SMOOTH_EXTRA_STEPS: u32 = 6;

/// See [`SMOOTH_EXTRA_STEPS`].
pub const SMOOTH_TARGET: f32 = 1e10;

/// An extra smoothing step that takes `|z|²` to this or beyond (or to
/// infinity: one step of `z⁴` from `|z|² = 10¹⁰` overflows `f32`) is undone,
/// and smoothing uses the `z` before it.
pub const SMOOTH_LIMIT: f32 = 1e30;

/// Whether `c` is in the Mandelbrot set's main cardioid or period-2 bulb.
pub fn in_cardioid_or_bulb<R: Real>(c: C<R>) -> bool {
    let quarter = R::from_f64(0.25);
    let x = c.re - quarter;
    let y2 = c.im * c.im;
    let q = x * x + y2;
    let in_cardioid = q * (q + x) <= quarter * y2;
    let bx = c.re + R::ONE;
    in_cardioid || bx * bx + y2 <= R::from_f64(0.0625)
}

/// Runs a program on the CPU in precision `R`.
#[derive(Debug)]
pub struct Interpreter<R: Real> {
    program: Program,
    params: ProgramParams,
    frame: FrameConsts,
    vals: Vec<C<R>>,
    vars: Vec<C<R>>,
    rand_slot: Option<usize>,
    root_slot: Option<usize>,
    z_slot: Option<usize>,
    uses_random: bool,
    state: u32,
}

impl<R: Real> Interpreter<R> {
    /// Prepares `program` with `params`; `fn1`..`fn4` are bound here.
    pub fn new(program: &Program, params: &ProgramParams, frame: &FrameConsts) -> Self {
        let program = program.bind_fns(&params.fns);
        let slot = |p| program.predef(p).map(|v| usize::from(v.0));
        let rand_slot = slot(Predef::Rand);
        let root_slot = slot(Predef::Root);
        let z_slot = slot(Predef::Z);
        let uses_random = program.uses_random();
        Self {
            vals: vec![C::zero(); program.num_vals as usize],
            vars: vec![C::zero(); program.vars.len()],
            program,
            params: params.clone(),
            frame: *frame,
            rand_slot,
            root_slot,
            z_slot,
            uses_random,
            state: 0,
        }
    }

    /// The bound program being run.
    pub fn program(&self) -> &Program {
        &self.program
    }

    fn c(re: f64, im: f64) -> C<R> {
        C::from_f64(re, im)
    }

    fn predef_value(&self, p: Predef, input: &PixelInput) -> C<R> {
        let f = &self.frame;
        let pp = &self.params;
        match p {
            Predef::Pixel => Self::c(input.pixel[0], input.pixel[1]),
            Predef::P1 | Predef::P2 | Predef::P3 | Predef::P4 | Predef::P5 => {
                let v = pp.p[p.param_index().unwrap_or(0)];
                Self::c(v.re, v.im)
            }
            Predef::Pi => Self::c(std::f64::consts::PI, 0.0),
            Predef::E => Self::c(std::f64::consts::E, 0.0),
            Predef::WhiteSq => Self::c(f64::from((input.col + input.row) & 1), 0.0),
            Predef::ScrnPix => Self::c(f64::from(input.col), f64::from(input.row)),
            Predef::ScrnMax => Self::c(f64::from(f.size[0]), f64::from(f.size[1])),
            Predef::MaxIt => Self::c(f64::from(pp.max_iter), 0.0),
            Predef::IsMand => Self::c(if pp.ismand { 1.0 } else { 0.0 }, 0.0),
            Predef::Center => Self::c(f.center.re, f.center.im),
            Predef::MagXMag => Self::c(f.magxmag[0], f.magxmag[1]),
            Predef::RotSkew => Self::c(f.rotskew[0], f.rotskew[1]),
            Predef::Bailout => Self::c(pp.bailout, 0.0),
            Predef::Z | Predef::LastSqr | Predef::Rand | Predef::Root => C::zero(),
        }
    }

    fn next_rand(&mut self) -> C<R> {
        let (re, im) = random::next_pair(&mut self.state);
        Self::c(re, im)
    }

    fn bail_continue(&self, a: C<R>) -> bool {
        let b = R::from_f64(self.params.bailout);
        let x2 = a.re * a.re;
        let y2 = a.im * a.im;
        // Written as "not escaped" so NaN keeps iterating, as in Fractint.
        let escaped = match self.params.bailout_test {
            BailoutTest::Mod => x2 + y2 >= b,
            BailoutTest::Real => x2 >= b,
            BailoutTest::Imag => y2 >= b,
            BailoutTest::Or => x2 >= b || y2 >= b,
            BailoutTest::And => x2 >= b && y2 >= b,
            BailoutTest::Manh => {
                let m = a.re.abs() + a.im.abs();
                m * m >= b
            }
            BailoutTest::Manr => {
                let m = a.re + a.im;
                m * m >= b
            }
        };
        !escaped
    }

    fn call(f: Func, a: C<R>) -> C<R> {
        match f {
            Func::Sin => cmath::sin(a),
            Func::Cosxx => cmath::cosxx(a),
            Func::Sinh => cmath::sinh(a),
            Func::Cosh => cmath::cosh(a),
            Func::Exp => cmath::exp(a),
            Func::Log => cmath::log(a),
            Func::Sqr => cmath::sqr(a),
            Func::Recip => cmath::recip(a),
            Func::Ident => a,
            Func::Cos => cmath::cos(a),
            Func::Tan => cmath::tan(a),
            Func::Tanh => cmath::tanh(a),
            Func::Cotan => cmath::cotan(a),
            Func::Cotanh => cmath::cotanh(a),
            Func::Flip => C::new(a.im, a.re),
            Func::Conj => C::new(a.re, -a.im),
            Func::Zero => C::zero(),
            Func::Asin => cmath::asin(a),
            Func::Asinh => cmath::asinh(a),
            Func::Acos => cmath::acos(a),
            Func::Acosh => cmath::acosh(a),
            Func::Atan => cmath::atan(a),
            Func::Atanh => cmath::atanh(a),
            Func::Cabs => cmath::cabs(a),
            Func::Abs => cmath::abs(a),
            Func::Sqrt => cmath::sqrt(a),
            Func::Floor => C::new(a.re.floor(), a.im.floor()),
            Func::Ceil => C::new(a.re.ceil(), a.im.ceil()),
            Func::Trunc => C::new(a.re.trunc(), a.im.trunc()),
            Func::Round => cmath::round(a),
            Func::One => C::real(R::ONE),
            Func::Real => C::real(a.re),
            Func::Imag => C::real(a.im),
        }
    }

    fn bin(op: BinOp, a: C<R>, b: C<R>) -> C<R> {
        match op {
            BinOp::Add => cmath::add(a, b),
            BinOp::Sub => cmath::sub(a, b),
            BinOp::Mul => cmath::mul(a, b),
            BinOp::Div => cmath::div(a, b),
            BinOp::Pow => cmath::pow(a, b),
            BinOp::Lt => C::from_bool(a.re < b.re),
            BinOp::Le => C::from_bool(a.re <= b.re),
            BinOp::Gt => C::from_bool(a.re > b.re),
            BinOp::Ge => C::from_bool(a.re >= b.re),
            BinOp::Eq => C::from_bool(a.re == b.re),
            BinOp::Ne => C::from_bool(a.re != b.re),
            BinOp::And => C::from_bool(a.truthy() && b.truthy()),
            BinOp::Or => C::from_bool(a.truthy() || b.truthy()),
        }
    }

    fn eval(&mut self, op: &Op) -> C<R> {
        let v = |s: &Self, x: ff_core::ir::Val| s.vals[x.0 as usize];
        match op {
            Op::Const(c) => Self::c(c.re, c.im),
            Op::Load(var) => self.vars[usize::from(var.0)],
            Op::Neg(a) => cmath::neg(v(self, *a)),
            Op::Mod(a) => cmath::modulus(v(self, *a)),
            Op::Call(f, a) => Self::call(*f, v(self, *a)),
            Op::FnSlot(i, a) => Self::call(self.params.fns[usize::from(*i).min(3)], v(self, *a)),
            Op::Bin(op, a, b) => Self::bin(*op, v(self, *a), v(self, *b)),
            Op::Srand(a) => {
                let a = v(self, *a);
                self.state = random::srand_state(a.re.to_f64(), a.im.to_f64());
                let r = self.next_rand();
                if let Some(slot) = self.rand_slot {
                    self.vars[slot] = r;
                }
                r
            }
            Op::BailTest(a) => C::from_bool(self.bail_continue(v(self, *a))),
        }
    }

    fn exec(&mut self, block: &Block, last: &mut C<R>) {
        for stmt in &block.0 {
            match stmt {
                Stmt::Def(v, op) => {
                    let r = self.eval(op);
                    self.vals[v.0 as usize] = r;
                }
                Stmt::Store(var, v) => self.vars[usize::from(var.0)] = self.vals[v.0 as usize],
                Stmt::SetLast(v) => *last = self.vals[v.0 as usize],
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                } => {
                    if self.vals[cond.0 as usize].truthy() {
                        self.exec(then_body, last);
                    } else {
                        self.exec(else_body, last);
                    }
                }
            }
        }
    }

    /// Computes one pixel.
    pub fn run(&mut self, input: &PixelInput) -> PixelOutcome {
        for i in 0..self.program.vars.len() {
            self.vars[i] = match self.program.vars[i].kind {
                VarKind::Predef(p) => self.predef_value(p, input),
                VarKind::User => C::zero(),
            };
        }
        self.state = random::pixel_state(self.params.rand_seed, input.col, input.row);
        if self.uses_random {
            let r = self.next_rand();
            if let Some(slot) = self.rand_slot {
                self.vars[slot] = r;
            }
        }
        let max_iter = self.params.max_iter;
        if self.params.interior_shortcut
            && in_cardioid_or_bulb(Self::c(input.pixel[0], input.pixel[1]))
        {
            return PixelOutcome {
                count: max_iter,
                escaped: false,
                interior_shortcut: true,
                z: [0.0, 0.0],
                root: 0.0,
                smooth_z: [0.0, 0.0],
                smooth_extra: 0,
            };
        }
        let mut last = C::zero();
        let init = std::mem::take(&mut self.program.init);
        self.exec(&init, &mut last);
        self.program.init = init;
        let body = std::mem::take(&mut self.program.body);
        let mut n = 0u32;
        let mut escaped = false;
        while n + 1 < max_iter {
            n += 1;
            if self.uses_random {
                let r = self.next_rand();
                if let Some(slot) = self.rand_slot {
                    self.vars[slot] = r;
                }
            }
            last = C::zero();
            self.exec(&body, &mut last);
            if !last.truthy() {
                escaped = true;
                break;
            }
        }
        let z = self.z_slot.map_or(C::zero(), |s| self.vars[s]);
        let root = self.root_slot.map_or(0.0, |s| self.vars[s].re.to_f64());
        let (mut smooth_z, mut smooth_extra) = (z, 0);
        if escaped && self.params.smooth_degree.is_some() {
            if let Some(slot) = self.z_slot {
                let target = R::from_f64(f64::from(SMOOTH_TARGET));
                let limit = R::from_f64(f64::from(SMOOTH_LIMIT));
                while smooth_extra < SMOOTH_EXTRA_STEPS && smooth_z.norm_sqr() < target {
                    let mut ignored = C::zero();
                    self.exec(&body, &mut ignored);
                    let next = self.vars[slot];
                    // NaN compares false, so an infinite or NaN step stops too.
                    let below_limit = next.norm_sqr() < limit;
                    if !below_limit {
                        break;
                    }
                    smooth_z = next;
                    smooth_extra += 1;
                }
            }
        }
        self.program.body = body;
        PixelOutcome {
            count: if escaped { n } else { max_iter },
            escaped,
            interior_shortcut: false,
            z: [z.re.to_f64(), z.im.to_f64()],
            root,
            smooth_z: [smooth_z.re.to_f64(), smooth_z.im.to_f64()],
            smooth_extra,
        }
    }
}

/// Smooth iteration count for an escaped orbit (see
/// [`ProgramParams::smooth_degree`]); the plain count when smoothing does not
/// apply. Computed in `f32` exactly as the WGSL code does.
pub fn smooth_count(count: u32, z: [f32; 2], params: &ProgramParams) -> f32 {
    let n = count as f32;
    let Some(degree) = params.smooth_degree else {
        return n;
    };
    let m = z[0] * z[0] + z[1] * z[1];
    let b = params.bailout as f32;
    if !(m > 1.0 && b > 1.0 && degree > 1.0) {
        return n;
    }
    let ratio = fmath::ln(m) / fmath::ln(b);
    (n + 1.0 - fmath::ln(ratio) / fmath::ln(degree as f32)).max(0.0)
}

impl PixelOutcome {
    /// The record the GPU writes for this outcome.
    pub fn record(&self, params: &ProgramParams) -> PixelRecord {
        let z = [self.z[0] as f32, self.z[1] as f32];
        let count = self.count.min(MAX_COUNT) << COUNT_SHIFT;
        if self.escaped {
            PixelRecord::new(
                smooth_count(
                    self.count + self.smooth_extra,
                    [self.smooth_z[0] as f32, self.smooth_z[1] as f32],
                    params,
                ),
                fmath::atan2(z[1], z[0]),
                0.0,
                self.root as f32,
                0.0,
                RecordFlags::ESCAPED | count,
            )
        } else {
            let mut flags = RecordFlags::MAX_ITER | count;
            if self.interior_shortcut {
                flags |= RecordFlags::INTERIOR_SHORTCUT;
            }
            let zmag = (z[0] * z[0] + z[1] * z[1]).min(65504.0);
            let inside = if self.root != 0.0 {
                self.root as f32
            } else {
                zmag
            };
            PixelRecord::new(-1.0, 0.0, 0.0, inside, 0.0, flags)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FrmFile;

    fn program(src: &str) -> Program {
        let f = FrmFile::parse(None, src);
        f.compile(&f.entries[0]).unwrap_or_else(|e| panic!("{e}"))
    }

    fn run<R: Real>(prog: &Program, params: &ProgramParams, c: [f64; 2]) -> PixelOutcome {
        let mut it = Interpreter::<R>::new(prog, params, &FrameConsts::default());
        it.run(&PixelInput {
            pixel: c,
            col: 0,
            row: 0,
        })
    }

    const MANDEL: &str = "M { z = 0, c = pixel:\n z = z*z + c\n |z| <= 4 }";

    #[test]
    fn mandelbrot_counts_match_the_m0_reference() {
        // The formula counts the same way as M0's built-in loop with `|z|² > 4`.
        let prog = program(MANDEL);
        let params = ProgramParams {
            max_iter: 1000,
            ..ProgramParams::default()
        };
        let reference = ff_core::reference::EscapeParams {
            max_iter: 999,
            bailout_sq: 4.0,
            interior_check: false,
        };
        for &c in &[
            [1.0, 0.0],
            [0.3, 0.6],
            [-2.1, 0.0],
            [0.0, 0.0],
            [-0.75, 0.1],
            [0.26, 0.0],
        ] {
            let a = run::<f64>(&prog, &params, c);
            let (n, escaped) = ff_core::reference::mandelbrot_f64(c, &reference);
            assert_eq!(a.escaped, escaped, "{c:?}");
            if escaped {
                assert_eq!(a.count, n, "{c:?}");
            } else {
                assert_eq!(a.count, 1000);
            }
        }
        let e = run::<f64>(&prog, &params, [1.0, 0.0]);
        assert_eq!((e.count, e.z), (3, [5.0, 0.0]));
    }

    #[test]
    fn f32_and_f64_agree_on_easy_points() {
        let prog = program(MANDEL);
        let params = ProgramParams::default();
        for &c in &[[1.0, 0.0], [0.3, 0.6], [-1.5, 0.5], [0.0, 0.0]] {
            let a = run::<f32>(&prog, &params, c);
            let b = run::<f64>(&prog, &params, c);
            assert_eq!((a.count, a.escaped), (b.count, b.escaped), "{c:?}");
        }
    }

    #[test]
    fn max_iter_bounds_the_body() {
        // The body runs max_iter - 1 times at most.
        let prog = program("Count { n = 0:\n n = n + 1\n 1 }");
        let params = ProgramParams {
            max_iter: 10,
            ..ProgramParams::default()
        };
        let mut it = Interpreter::<f64>::new(&prog, &params, &FrameConsts::default());
        let out = it.run(&PixelInput {
            pixel: [0.0, 0.0],
            col: 0,
            row: 0,
        });
        assert_eq!((out.count, out.escaped), (10, false));
        let n = prog.vars.iter().position(|v| v.name == "n").unwrap();
        assert_eq!(it.vars[n].re, 9.0);
    }

    #[test]
    fn last_value_semantics() {
        // An if whose branch is skipped leaves its condition as the value.
        let prog = program("T { z = pixel:\n if (real(z) > 0)\n z = z + 1\n endif }");
        let params = ProgramParams {
            max_iter: 50,
            ..ProgramParams::default()
        };
        // Negative start: condition false on the first run, so it escapes at 1.
        assert_eq!(run::<f64>(&prog, &params, [-1.0, 0.0]).count, 1);
        // Positive start: the branch runs and its value (z) is truthy forever.
        assert!(!run::<f64>(&prog, &params, [1.0, 0.0]).escaped);
    }

    #[test]
    fn predefined_variables() {
        let prog = program(
            "P { z = 0:\n z = p1 + p2*(0,1) + pixel + scrnpix + scrnmax + maxit + whitesq + ismand\n 0 }",
        );
        let params = ProgramParams {
            p: [
                ff_core::Complex::new(1.0, 2.0),
                ff_core::Complex::new(3.0, 0.0),
                ff_core::Complex::ZERO,
                ff_core::Complex::ZERO,
                ff_core::Complex::ZERO,
            ],
            max_iter: 100,
            ..ProgramParams::default()
        };
        let frame = FrameConsts {
            size: [64, 48],
            ..FrameConsts::default()
        };
        let mut it = Interpreter::<f64>::new(&prog, &params, &frame);
        let out = it.run(&PixelInput {
            pixel: [0.5, -0.5],
            col: 3,
            row: 4,
        });
        // 1+2i + 3i + 0.5-0.5i + 3+4i + 64+48i + 100 + 1 + 1
        assert_eq!(out.z, [170.5, 56.5]);
        assert_eq!(out.count, 1);
    }

    #[test]
    fn fn_slots_and_lastsqr() {
        let prog = program("F { z = pixel:\n z = fn1(z) + pixel\n lastsqr < 100 }");
        let params = ProgramParams {
            fns: [Func::Sqr, Func::Sin, Func::Sin, Func::Sin],
            max_iter: 100,
            ..ProgramParams::default()
        };
        // With fn1 = sqr, lastsqr tracks |z|² before squaring: the same bailout
        // as `|z| < 100` one step later.
        let a = run::<f64>(&prog, &params, [0.5, 0.5]);
        let b = run::<f64>(
            &program("G { z = pixel:\n old = z, z = z*z + pixel\n |old| < 100 }"),
            &params,
            [0.5, 0.5],
        );
        assert_eq!(a.count, b.count);
    }

    #[test]
    fn random_numbers_are_per_pixel_and_reproducible() {
        let prog = program("R { z = 0:\n z = z + rand\n 0 }");
        let params = ProgramParams::default();
        let frame = FrameConsts::default();
        let mut it = Interpreter::<f64>::new(&prog, &params, &frame);
        let px = |col| PixelInput {
            pixel: [0.0, 0.0],
            col,
            row: 0,
        };
        let a = it.run(&px(0));
        let b = it.run(&px(1));
        let a2 = it.run(&px(0));
        assert_eq!(a, a2);
        assert_ne!(a.z, b.z);
        // srand gives every pixel the same sequence.
        let seeded = program("S { z = srand(7):\n z = rand\n 0 }");
        let mut it = Interpreter::<f64>::new(&seeded, &params, &frame);
        assert_eq!(it.run(&px(0)).z, it.run(&px(5)).z);
    }

    #[test]
    fn smoothing_never_overflows() {
        // |z1|² = 17⁸ ≈ 7·10⁹ escapes below the smoothing target, and one more
        // step of z⁴ would overflow f32 (17³² ≈ 2·10³⁹): it is undone.
        let prog = program("Q { z = pixel:\n z = z*z*z*z\n |z| <= 10000 }");
        let params = ProgramParams {
            bailout: 10000.0,
            smooth_degree: Some(4.0),
            ..ProgramParams::default()
        };
        let out = run::<f32>(&prog, &params, [17.0, 0.0]);
        assert_eq!((out.count, out.escaped, out.smooth_extra), (1, true, 0));
        let rec = out.record(&params);
        assert!(rec.iter.is_finite() && rec.iter > 0.5, "{rec:?}");
    }

    #[test]
    fn records_carry_the_count() {
        let prog = program(MANDEL);
        let params = ProgramParams {
            smooth_degree: Some(2.0),
            ..ProgramParams::default()
        };
        let out = run::<f64>(&prog, &params, [1.0, 0.0]);
        let rec = out.record(&params);
        assert_eq!(rec.flags >> COUNT_SHIFT, 3);
        assert!(rec.flags & RecordFlags::ESCAPED != 0);
        assert!(rec.iter > 2.0 && rec.iter <= 4.0, "{}", rec.iter);
        let inside = run::<f64>(&prog, &params, [0.0, 0.0]).record(&params);
        assert!(inside.iter < 0.0);
        assert_eq!(inside.flags >> COUNT_SHIFT, 150);
    }

    #[test]
    fn cardioid_test() {
        assert!(in_cardioid_or_bulb(C::new(-0.1f64, 0.1)));
        assert!(in_cardioid_or_bulb(C::new(-1.0f64, 0.0)));
        assert!(!in_cardioid_or_bulb(C::new(0.5f64, 0.5)));
    }
}
