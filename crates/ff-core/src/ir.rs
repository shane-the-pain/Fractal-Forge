// SPDX-License-Identifier: GPL-3.0-or-later

//! The fractal IR (SPEC.md, "Formula compilation").
//!
//! Every fractal type, whether built in, read from a `.frm` file or named by a `.par`
//! entry, becomes one [`Program`]. The GPU code generator (`ff-render`) and the CPU
//! interpreter (`ff-formula`) are the only two things that execute programs, which
//! keeps the per-type math in one place and lets the interpreter act as the oracle.
//!
//! A program is two blocks of statements over complex values: `init` runs once per
//! pixel and `body` runs once per iteration. Inside a block, values are SSA (each
//! [`Val`] is defined once by a [`Stmt::Def`]); variables ([`Var`]) are mutable
//! slots read with [`Op::Load`] and written with [`Stmt::Store`]. Control flow is
//! structured: [`Stmt::If`] with a then and an else block.
//!
//! Iteration semantics follow Fractint's formula parser: after each run of `body`
//! the program continues while the real part of the *last statement value* is
//! non-zero. [`Stmt::SetLast`] records that value.
//!
//! Before running a program, executors call [`Program::bind_fns`] to replace the
//! `fn1`..`fn4` slots by the functions the user chose, so they only ever see
//! [`Op::Call`].

use std::fmt;
use std::hash::{Hash, Hasher};

use crate::Complex;

/// A variable slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Var(pub u16);

/// An SSA value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Val(pub u32);

/// Variables every program can read without assigning them first.
///
/// All but the last two are Fractint's predefined formula variables. `Bailout` and
/// `Root` exist only in the built-in dialect used to define the classic types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Predef {
    /// The pixel's complex coordinate.
    Pixel,
    /// The orbit value; colouring reads it after the last iteration.
    Z,
    /// Parameter 1 (`params=` values 1 and 2).
    P1,
    /// Parameter 2 (values 3 and 4).
    P2,
    /// Parameter 3 (values 5 and 6).
    P3,
    /// Parameter 4 (values 7 and 8).
    P4,
    /// Parameter 5 (values 9 and 10).
    P5,
    /// `|x|²` of the argument of the most recent `sqr()` call.
    LastSqr,
    /// `(π, 0)`.
    Pi,
    /// `(e, 0)`.
    E,
    /// A random number in `[0, 1)²`, renewed every iteration.
    Rand,
    /// `((col + row) mod 2, 0)`.
    WhiteSq,
    /// `(col, row)` screen coordinates.
    ScrnPix,
    /// `(width, height)` of the image.
    ScrnMax,
    /// `(max iterations, 0)`.
    MaxIt,
    /// `(1, 0)` for the Mandelbrot form of a type, `(0, 0)` for the Julia form.
    IsMand,
    /// The view centre.
    Center,
    /// `(magnification, x magnification factor)`.
    MagXMag,
    /// `(rotation, skew)` in degrees.
    RotSkew,
    /// Built-in dialect: the bailout limit (`bailout=` or the type's default).
    Bailout,
    /// Built-in dialect: root index written to the record for basin colouring.
    Root,
}

impl Predef {
    /// Every predefined variable, in slot order.
    pub const ALL: [Predef; 21] = [
        Predef::Pixel,
        Predef::Z,
        Predef::P1,
        Predef::P2,
        Predef::P3,
        Predef::P4,
        Predef::P5,
        Predef::LastSqr,
        Predef::Pi,
        Predef::E,
        Predef::Rand,
        Predef::WhiteSq,
        Predef::ScrnPix,
        Predef::ScrnMax,
        Predef::MaxIt,
        Predef::IsMand,
        Predef::Center,
        Predef::MagXMag,
        Predef::RotSkew,
        Predef::Bailout,
        Predef::Root,
    ];

    /// Lower-case name as written in formulas.
    pub fn name(self) -> &'static str {
        match self {
            Predef::Pixel => "pixel",
            Predef::Z => "z",
            Predef::P1 => "p1",
            Predef::P2 => "p2",
            Predef::P3 => "p3",
            Predef::P4 => "p4",
            Predef::P5 => "p5",
            Predef::LastSqr => "lastsqr",
            Predef::Pi => "pi",
            Predef::E => "e",
            Predef::Rand => "rand",
            Predef::WhiteSq => "whitesq",
            Predef::ScrnPix => "scrnpix",
            Predef::ScrnMax => "scrnmax",
            Predef::MaxIt => "maxit",
            Predef::IsMand => "ismand",
            Predef::Center => "center",
            Predef::MagXMag => "magxmag",
            Predef::RotSkew => "rotskew",
            Predef::Bailout => "bailout",
            Predef::Root => "root",
        }
    }

    /// Looks up a lower-case name. The built-in-only names need `builtin_dialect`.
    pub fn from_name(name: &str, builtin_dialect: bool) -> Option<Predef> {
        let p = Predef::ALL.into_iter().find(|p| p.name() == name)?;
        if p.builtin_only() && !builtin_dialect {
            return None;
        }
        Some(p)
    }

    /// Whether the name exists only in the built-in dialect.
    pub fn builtin_only(self) -> bool {
        matches!(self, Predef::Bailout | Predef::Root)
    }

    /// The parameter index (0 for `p1`) if this is a parameter.
    pub fn param_index(self) -> Option<usize> {
        match self {
            Predef::P1 => Some(0),
            Predef::P2 => Some(1),
            Predef::P3 => Some(2),
            Predef::P4 => Some(3),
            Predef::P5 => Some(4),
            _ => None,
        }
    }
}

/// What a variable slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VarKind {
    /// A predefined variable, initialised before `init` runs.
    Predef(Predef),
    /// A user variable, `(0, 0)` until assigned.
    User,
}

/// One entry of [`Program::vars`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VarInfo {
    /// Lower-case name.
    pub name: String,
    /// Predefined or user.
    pub kind: VarKind,
}

/// Complex functions. Fractint's formula functions plus the extra choices for
/// `fn1`..`fn4` (`recip`, `ident`, `zero`, `one`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Func {
    /// `sin(z)`.
    Sin,
    /// `conj(cos(z))`, which reproduces a bug in Fractint 16's `cos`.
    Cosxx,
    /// `sinh(z)`.
    Sinh,
    /// `cosh(z)`.
    Cosh,
    /// `exp(z)`.
    Exp,
    /// Principal `log(z)`; `log(0) = 0`.
    Log,
    /// `z * z`.
    Sqr,
    /// `1 / z`.
    Recip,
    /// `z`.
    Ident,
    /// `cos(z)`.
    Cos,
    /// `tan(z)`.
    Tan,
    /// `tanh(z)`.
    Tanh,
    /// `cotan(z)`.
    Cotan,
    /// `cotanh(z)`.
    Cotanh,
    /// Swaps the real and imaginary parts.
    Flip,
    /// Complex conjugate.
    Conj,
    /// `0`.
    Zero,
    /// `asin(z)`.
    Asin,
    /// `asinh(z)`.
    Asinh,
    /// `acos(z)`.
    Acos,
    /// `acosh(z)`.
    Acosh,
    /// `atan(z)`.
    Atan,
    /// `atanh(z)`.
    Atanh,
    /// The modulus as a real number.
    Cabs,
    /// `|re| + i|im|`.
    Abs,
    /// Principal square root.
    Sqrt,
    /// Component-wise floor.
    Floor,
    /// Component-wise ceiling.
    Ceil,
    /// Component-wise truncation toward zero.
    Trunc,
    /// Component-wise `floor(x + 0.5)`.
    Round,
    /// `1`.
    One,
    /// The real part, as a real number.
    Real,
    /// The imaginary part, as a real number.
    Imag,
}

impl Func {
    /// The functions a user can pick for `fn1`..`fn4`, in Fractint's menu order
    /// (which is also the order `.par` files and GIF headers index them by).
    pub const FN_CHOICES: [Func; 31] = [
        Func::Sin,
        Func::Cosxx,
        Func::Sinh,
        Func::Cosh,
        Func::Exp,
        Func::Log,
        Func::Sqr,
        Func::Recip,
        Func::Ident,
        Func::Cos,
        Func::Tan,
        Func::Tanh,
        Func::Cotan,
        Func::Cotanh,
        Func::Flip,
        Func::Conj,
        Func::Zero,
        Func::Asin,
        Func::Asinh,
        Func::Acos,
        Func::Acosh,
        Func::Atan,
        Func::Atanh,
        Func::Cabs,
        Func::Abs,
        Func::Sqrt,
        Func::Floor,
        Func::Ceil,
        Func::Trunc,
        Func::Round,
        Func::One,
    ];

    /// Fractint's default `fn1`..`fn4`: sin, sqr, sinh, cosh.
    pub const DEFAULT_FNS: [Func; 4] = [Func::Sin, Func::Sqr, Func::Sinh, Func::Cosh];

    /// Lower-case name.
    pub fn name(self) -> &'static str {
        match self {
            Func::Sin => "sin",
            Func::Cosxx => "cosxx",
            Func::Sinh => "sinh",
            Func::Cosh => "cosh",
            Func::Exp => "exp",
            Func::Log => "log",
            Func::Sqr => "sqr",
            Func::Recip => "recip",
            Func::Ident => "ident",
            Func::Cos => "cos",
            Func::Tan => "tan",
            Func::Tanh => "tanh",
            Func::Cotan => "cotan",
            Func::Cotanh => "cotanh",
            Func::Flip => "flip",
            Func::Conj => "conj",
            Func::Zero => "zero",
            Func::Asin => "asin",
            Func::Asinh => "asinh",
            Func::Acos => "acos",
            Func::Acosh => "acosh",
            Func::Atan => "atan",
            Func::Atanh => "atanh",
            Func::Cabs => "cabs",
            Func::Abs => "abs",
            Func::Sqrt => "sqrt",
            Func::Floor => "floor",
            Func::Ceil => "ceil",
            Func::Trunc => "trunc",
            Func::Round => "round",
            Func::One => "one",
            Func::Real => "real",
            Func::Imag => "imag",
        }
    }

    /// Looks up a function a formula may call by name (lower case). `ident`,
    /// `recip`, `zero` and `one` are only `fn` choices in Fractint, so formulas
    /// cannot call them directly unless `builtin_dialect` is set.
    pub fn callable(name: &str, builtin_dialect: bool) -> Option<Func> {
        let f = Self::FN_CHOICES
            .into_iter()
            .chain([Func::Real, Func::Imag])
            .find(|f| f.name() == name)?;
        if !builtin_dialect && matches!(f, Func::Ident | Func::Recip | Func::Zero | Func::One) {
            return None;
        }
        Some(f)
    }

    /// Looks up an `fn1`..`fn4` choice by name (lower case), as in `function=sin/sqr`.
    pub fn fn_choice(name: &str) -> Option<Func> {
        Self::FN_CHOICES.into_iter().find(|f| f.name() == name)
    }

    /// Whether the result always has a zero imaginary part.
    pub fn is_real_valued(self) -> bool {
        matches!(
            self,
            Func::Cabs | Func::Real | Func::Imag | Func::Zero | Func::One
        )
    }
}

/// Binary operators. Comparisons and logic look only at real parts and return
/// `(1, 0)` or `(0, 0)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    /// `a + b`.
    Add,
    /// `a - b`.
    Sub,
    /// `a * b`.
    Mul,
    /// `a / b`.
    Div,
    /// `a ^ b`, Fractint's complex power (`0 ^ b = 0`).
    Pow,
    /// `re a < re b`.
    Lt,
    /// `re a <= re b`.
    Le,
    /// `re a > re b`.
    Gt,
    /// `re a >= re b`.
    Ge,
    /// `re a == re b`.
    Eq,
    /// `re a != re b`.
    Ne,
    /// `re a != 0 && re b != 0`.
    And,
    /// `re a != 0 || re b != 0`.
    Or,
}

impl BinOp {
    /// The operator as written in formulas.
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Pow => "^",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::And => "&&",
            BinOp::Or => "||",
        }
    }

    /// Whether the result is `(0, 0)` or `(1, 0)`.
    pub fn is_boolean(self) -> bool {
        !matches!(
            self,
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Pow
        )
    }

    fn ir_name(self) -> &'static str {
        match self {
            BinOp::Add => "add",
            BinOp::Sub => "sub",
            BinOp::Mul => "mul",
            BinOp::Div => "div",
            BinOp::Pow => "pow",
            BinOp::Lt => "lt",
            BinOp::Le => "le",
            BinOp::Gt => "gt",
            BinOp::Ge => "ge",
            BinOp::Eq => "eq",
            BinOp::Ne => "ne",
            BinOp::And => "and",
            BinOp::Or => "or",
        }
    }
}

/// The right-hand side of a [`Stmt::Def`].
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// A constant.
    Const(Complex),
    /// The current value of a variable.
    Load(Var),
    /// `-a`.
    Neg(Val),
    /// Fractint's `|a|`: `(re² + im², 0)`.
    Mod(Val),
    /// A fixed function.
    Call(Func, Val),
    /// `fn1`..`fn4` (index 0..3), bound to a [`Func`] when the program is compiled.
    FnSlot(u8, Val),
    /// A binary operator.
    Bin(BinOp, Val, Val),
    /// `srand(a)`: reseeds `rand` from `a` and returns the first new random number.
    Srand(Val),
    /// Built-in dialect, `bailtest(a)`: `(1, 0)` while `a` is inside the bailout
    /// limit under the current bailout test (`bailoutest=`), so iteration goes on,
    /// and `(0, 0)` once it is past it. Like a formula's own bailout test, it is true
    /// while the orbit continues.
    BailTest(Val),
}

/// A statement.
#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    /// Defines an SSA value.
    Def(Val, Op),
    /// Writes a variable.
    Store(Var, Val),
    /// Records the statement value that decides whether iteration continues.
    SetLast(Val),
    /// Runs `then_body` if `re cond != 0`, else `else_body`.
    If {
        /// The condition.
        cond: Val,
        /// Taken when the condition is true.
        then_body: Block,
        /// Taken otherwise; `elseif` chains nest here.
        else_body: Block,
    },
}

/// A sequence of statements.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block(pub Vec<Stmt>);

impl Block {
    /// Visits every statement, depth first.
    pub fn walk<'a>(&'a self, f: &mut impl FnMut(&'a Stmt)) {
        for s in &self.0 {
            f(s);
            if let Stmt::If {
                then_body,
                else_body,
                ..
            } = s
            {
                then_body.walk(f);
                else_body.walk(f);
            }
        }
    }
}

/// Fractint's symmetry tags. Symmetry is only a rendering shortcut there; Fractal
/// Forge keeps the tag for saving files but computes every pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Symmetry {
    /// No symmetry.
    #[default]
    None,
    /// Mirror across the real axis.
    XAxis,
    /// X axis when all parameters are zero.
    XAxisNoParm,
    /// X axis when every parameter's real part is zero.
    XAxisNoReal,
    /// X axis when every parameter's imaginary part is zero.
    XAxisNoImag,
    /// Mirror across the imaginary axis.
    YAxis,
    /// Y axis when all parameters are zero.
    YAxisNoParm,
    /// Both axes.
    XYAxis,
    /// Both axes when all parameters are zero.
    XYAxisNoParm,
    /// Point symmetry about the origin.
    Origin,
    /// Origin when all parameters are zero.
    OriginNoParm,
    /// Periodic in x with period π.
    PiSym,
    /// Pi symmetry when all parameters are zero.
    PiSymNoParm,
    /// Fractint's internal "don't plot" marker.
    NoPlot,
}

impl Symmetry {
    /// Parses a symmetry tag (any case). Unknown tags give `None`.
    pub fn from_tag(tag: &str) -> Option<Symmetry> {
        let t = tag.to_ascii_uppercase();
        Some(match t.as_str() {
            "NOSYM" => Symmetry::None,
            "XAXIS" => Symmetry::XAxis,
            "XAXIS_NOPARM" => Symmetry::XAxisNoParm,
            "XAXIS_NOREAL" => Symmetry::XAxisNoReal,
            "XAXIS_NOIMAG" => Symmetry::XAxisNoImag,
            "YAXIS" => Symmetry::YAxis,
            "YAXIS_NOPARM" => Symmetry::YAxisNoParm,
            "XYAXIS" => Symmetry::XYAxis,
            "XYAXIS_NOPARM" => Symmetry::XYAxisNoParm,
            "ORIGIN" => Symmetry::Origin,
            "ORIGIN_NOPARM" => Symmetry::OriginNoParm,
            "PI_SYM" => Symmetry::PiSym,
            "PI_SYM_NOPARM" => Symmetry::PiSymNoParm,
            "NOPLOT" => Symmetry::NoPlot,
            _ => return None,
        })
    }

    /// The tag as written in formula files.
    pub fn tag(self) -> &'static str {
        match self {
            Symmetry::None => "NOSYM",
            Symmetry::XAxis => "XAXIS",
            Symmetry::XAxisNoParm => "XAXIS_NOPARM",
            Symmetry::XAxisNoReal => "XAXIS_NOREAL",
            Symmetry::XAxisNoImag => "XAXIS_NOIMAG",
            Symmetry::YAxis => "YAXIS",
            Symmetry::YAxisNoParm => "YAXIS_NOPARM",
            Symmetry::XYAxis => "XYAXIS",
            Symmetry::XYAxisNoParm => "XYAXIS_NOPARM",
            Symmetry::Origin => "ORIGIN",
            Symmetry::OriginNoParm => "ORIGIN_NOPARM",
            Symmetry::PiSym => "PI_SYM",
            Symmetry::PiSymNoParm => "PI_SYM_NOPARM",
            Symmetry::NoPlot => "NOPLOT",
        }
    }
}

/// How built-in types test for escape (`bailoutest=`). `Mod` is the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BailoutTest {
    /// `re² + im² >= limit`.
    #[default]
    Mod,
    /// `re² >= limit`.
    Real,
    /// `im² >= limit`.
    Imag,
    /// `re² >= limit || im² >= limit`.
    Or,
    /// `re² >= limit && im² >= limit`.
    And,
    /// `(|re| + |im|)² >= limit`.
    Manh,
    /// `(re + im)² >= limit`.
    Manr,
}

impl BailoutTest {
    /// Every test, in Fractint's order.
    pub const ALL: [BailoutTest; 7] = [
        BailoutTest::Mod,
        BailoutTest::Real,
        BailoutTest::Imag,
        BailoutTest::Or,
        BailoutTest::And,
        BailoutTest::Manh,
        BailoutTest::Manr,
    ];

    /// The keyword used by `bailoutest=`.
    pub fn name(self) -> &'static str {
        match self {
            BailoutTest::Mod => "mod",
            BailoutTest::Real => "real",
            BailoutTest::Imag => "imag",
            BailoutTest::Or => "or",
            BailoutTest::And => "and",
            BailoutTest::Manh => "manh",
            BailoutTest::Manr => "manr",
        }
    }

    /// Parses a `bailoutest=` keyword (any case).
    pub fn from_name(name: &str) -> Option<BailoutTest> {
        let n = name.to_ascii_lowercase();
        Self::ALL.into_iter().find(|t| t.name() == n)
    }
}

/// A compiled fractal type: what the GPU code generator and the CPU interpreter run.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// The formula or type name.
    pub name: String,
    /// Variable slots; [`Var`] indexes this.
    pub vars: Vec<VarInfo>,
    /// Number of SSA values; [`Val`] indexes `0..num_vals`.
    pub num_vals: u32,
    /// Runs once per pixel.
    pub init: Block,
    /// Runs once per iteration.
    pub body: Block,
    /// The symmetry tag from the formula header.
    pub symmetry: Symmetry,
    /// How many `fn` slots the program uses (`fn3` used means 3).
    pub fn_slots: u8,
}

impl Program {
    /// The slot of a predefined variable, if the program uses it.
    pub fn predef(&self, p: Predef) -> Option<Var> {
        self.vars
            .iter()
            .position(|v| v.kind == VarKind::Predef(p))
            .map(|i| Var(i as u16))
    }

    /// Replaces every `fn1`..`fn4` slot by the function bound to it.
    ///
    /// Calling `sqr` also sets `lastsqr` to `|x|²` of its argument in Fractint,
    /// whether it is called by name or through a slot. Formulas that read `lastsqr`
    /// get that store already from the parser for named calls; this adds it for
    /// slots bound to `sqr`.
    pub fn bind_fns(&self, fns: &[Func; 4]) -> Program {
        let lastsqr = self.predef(Predef::LastSqr);
        let mut next = self.num_vals;
        let mut bind = |block: &Block| bind_block(block, fns, lastsqr, &mut next);
        let init = bind(&self.init);
        let body = bind(&self.body);
        Program {
            name: self.name.clone(),
            vars: self.vars.clone(),
            num_vals: next,
            init,
            body,
            symmetry: self.symmetry,
            fn_slots: 0,
        }
    }

    /// Whether a pixel's result depends on more than its point: on where it
    /// sits in the picture (`scrnpix`, `whitesq` or random numbers) or on
    /// where the view is (`center`, the view's centre, which every pan
    /// moves). Such pixels cannot be reused when the view moves.
    pub fn uses_pixel_position(&self) -> bool {
        self.uses_random()
            || self.predef(Predef::ScrnPix).is_some()
            || self.predef(Predef::WhiteSq).is_some()
            || self.predef(Predef::Center).is_some()
    }

    /// Whether the program reads `rand` or calls `srand`.
    pub fn uses_random(&self) -> bool {
        if self.predef(Predef::Rand).is_some() {
            return true;
        }
        let mut found = false;
        let mut check = |s: &Stmt| {
            if matches!(s, Stmt::Def(_, Op::Srand(_))) {
                found = true;
            }
        };
        self.init.walk(&mut check);
        self.body.walk(&mut check);
        found
    }

    /// Whether the program applies the selectable bailout test (`bailtest`), so
    /// [`ProgramParams::bailout`] and [`ProgramParams::bailout_test`] matter.
    pub fn uses_bailtest(&self) -> bool {
        let mut found = false;
        let mut check = |s: &Stmt| {
            if matches!(s, Stmt::Def(_, Op::BailTest(_))) {
                found = true;
            }
        };
        self.init.walk(&mut check);
        self.body.walk(&mut check);
        found
    }

    /// A stable 64-bit fingerprint of the program text, for caching compiled shaders.
    pub fn fingerprint(&self) -> u64 {
        let mut h = Fnv1a::default();
        self.to_string().hash(&mut h);
        h.finish()
    }

    fn fmt_block(&self, f: &mut fmt::Formatter<'_>, block: &Block, depth: usize) -> fmt::Result {
        let pad = "  ".repeat(depth);
        for s in &block.0 {
            match s {
                Stmt::Def(v, op) => {
                    write!(f, "{pad}%{} = ", v.0)?;
                    match op {
                        Op::Const(c) => write!(f, "const ({:?}, {:?})", c.re, c.im)?,
                        Op::Load(var) => write!(f, "load {}", self.var_name(*var))?,
                        Op::Neg(a) => write!(f, "neg %{}", a.0)?,
                        Op::Mod(a) => write!(f, "mod %{}", a.0)?,
                        Op::Call(func, a) => write!(f, "call {} %{}", func.name(), a.0)?,
                        Op::FnSlot(i, a) => write!(f, "call fn{} %{}", i + 1, a.0)?,
                        Op::Bin(op, a, b) => write!(f, "{} %{}, %{}", op.ir_name(), a.0, b.0)?,
                        Op::Srand(a) => write!(f, "srand %{}", a.0)?,
                        Op::BailTest(a) => write!(f, "bailtest %{}", a.0)?,
                    }
                    writeln!(f)?;
                }
                Stmt::Store(var, v) => writeln!(f, "{pad}store {}, %{}", self.var_name(*var), v.0)?,
                Stmt::SetLast(v) => writeln!(f, "{pad}last %{}", v.0)?,
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                } => {
                    writeln!(f, "{pad}if %{} {{", cond.0)?;
                    self.fmt_block(f, then_body, depth + 1)?;
                    if !else_body.0.is_empty() {
                        writeln!(f, "{pad}}} else {{")?;
                        self.fmt_block(f, else_body, depth + 1)?;
                    }
                    writeln!(f, "{pad}}}")?;
                }
            }
        }
        Ok(())
    }

    /// The name of a variable slot.
    pub fn var_name(&self, v: Var) -> &str {
        self.vars
            .get(v.0 as usize)
            .map(|i| i.name.as_str())
            .unwrap_or("?")
    }
}

fn bind_block(block: &Block, fns: &[Func; 4], lastsqr: Option<Var>, next: &mut u32) -> Block {
    let mut out = Vec::with_capacity(block.0.len());
    for s in &block.0 {
        match s {
            Stmt::Def(v, Op::FnSlot(i, a)) => {
                let func = fns[usize::from(*i).min(3)];
                out.push(Stmt::Def(*v, Op::Call(func, *a)));
                if let (Func::Sqr, Some(var)) = (func, lastsqr) {
                    let m = Val(*next);
                    *next += 1;
                    out.push(Stmt::Def(m, Op::Mod(*a)));
                    out.push(Stmt::Store(var, m));
                }
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
            } => out.push(Stmt::If {
                cond: *cond,
                then_body: bind_block(then_body, fns, lastsqr, next),
                else_body: bind_block(else_body, fns, lastsqr, next),
            }),
            other => out.push(other.clone()),
        }
    }
    Block(out)
}

/// The textual IR, used by snapshot tests and debugging output.
impl fmt::Display for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "program {} ({})", self.name, self.symmetry.tag())?;
        let vars: Vec<&str> = self.vars.iter().map(|v| v.name.as_str()).collect();
        writeln!(f, "vars: {}", vars.join(" "))?;
        if self.fn_slots > 0 {
            writeln!(f, "fn slots: {}", self.fn_slots)?;
        }
        writeln!(f, "init:")?;
        self.fmt_block(f, &self.init, 1)?;
        writeln!(f, "body:")?;
        self.fmt_block(f, &self.body, 1)
    }
}

/// FNV-1a, so fingerprints do not change between Rust releases (unlike
/// `DefaultHasher`).
#[derive(Debug)]
struct Fnv1a(u64);

impl Default for Fnv1a {
    fn default() -> Self {
        Fnv1a(0xcbf2_9ce4_8422_2325)
    }
}

impl Hasher for Fnv1a {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Run-time inputs a program needs besides the pixel: the values a user edits in
/// the parameters panel or a `.par` file sets.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgramParams {
    /// `p1`..`p5`.
    pub p: [Complex; 5],
    /// The functions bound to `fn1`..`fn4`.
    pub fns: [Func; 4],
    /// The bailout limit (Fractint's `rqlim`): `bailout=` or the type's default.
    pub bailout: f64,
    /// The test [`Op::BailTest`] applies.
    pub bailout_test: BailoutTest,
    /// Maximum iterations (`maxiter=`). The body runs at most `max_iter - 1` times,
    /// as in Fractint; a pixel that has not escaped by then is inside and its
    /// count is `max_iter`.
    pub max_iter: u32,
    /// `ismand`: true for the Mandelbrot form.
    pub ismand: bool,
    /// Seed for `rand` when the formula never calls `srand`.
    pub rand_seed: u32,
    /// For smooth colouring: the degree of the iteration in `z` (2 for
    /// `z² + c`) when it is known and the escape test is a modulus test against
    /// [`ProgramParams::bailout`]. `None` stores whole iteration counts.
    pub smooth_degree: Option<f64>,
    /// Mandelbrot only: pixels in the main cardioid or the period-2 bulb are
    /// inside without iterating.
    pub interior_shortcut: bool,
    /// What to record about orbits that stay inside, for the inside coloring mode.
    pub inside_track: crate::InsideTrack,
    /// What to record about orbits that escape, for the outside coloring mode.
    pub outside_track: crate::OutsideTrack,
    /// Fractint's `proximity=` (`closeprox`), used by `epscross` and `fmod`.
    pub proximity: f64,
}

impl ProgramParams {
    /// Sets what the iterate pass records for these coloring modes. The
    /// Mandelbrot interior shortcut is turned off when inside pixels need
    /// their orbit.
    pub fn track_for(&mut self, inside: crate::InsideMode, outside: crate::OutsideMode) {
        self.inside_track = inside.track();
        self.outside_track = outside.track();
        if inside.needs_orbit() {
            self.interior_shortcut = false;
        }
    }

    /// The iteration limit actually used: star trails run 16 iterations, as in
    /// Fractint.
    pub fn effective_max_iter(&self) -> u32 {
        if self.inside_track == crate::InsideTrack::StarTrail {
            self.max_iter.min(16)
        } else {
            self.max_iter
        }
    }
}

impl Default for ProgramParams {
    fn default() -> Self {
        Self {
            p: [Complex::ZERO; 5],
            fns: Func::DEFAULT_FNS,
            bailout: 4.0,
            bailout_test: BailoutTest::Mod,
            max_iter: 150,
            ismand: true,
            rand_seed: 0x2545_f491,
            smooth_degree: None,
            interior_shortcut: false,
            inside_track: crate::InsideTrack::FinalZ,
            outside_track: crate::OutsideTrack::FinalZ,
            proximity: crate::coloring::DEFAULT_PROXIMITY,
        }
    }
}

/// Per-image values behind the predefined variables `scrnmax`, `center`,
/// `magxmag` and `rotskew`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameConsts {
    /// Image size in pixels (`scrnmax`).
    pub size: [u32; 2],
    /// View centre (`center`).
    pub center: Complex,
    /// Magnification and x magnification factor (`magxmag`).
    pub magxmag: [f64; 2],
    /// Rotation and skew in degrees (`rotskew`).
    pub rotskew: [f64; 2],
    /// The smaller pixel spacing, for the periodicity check's tolerance.
    pub pixel_step: f64,
}

impl FrameConsts {
    /// Fractint's periodicity tolerance (`closenuff` with `periodicity=1`):
    /// half a pixel.
    pub fn period_tolerance(&self) -> f64 {
        self.pixel_step * 0.5
    }
}

impl Default for FrameConsts {
    fn default() -> Self {
        Self {
            size: [640, 480],
            center: Complex::ZERO,
            magxmag: [1.0, 1.0],
            rotskew: [0.0, 0.0],
            pixel_step: 3.0 / 480.0,
        }
    }
}

/// The record flags' low 5 bits hold [`crate::RecordFlags`], the next 5 a basin
/// root index ([`ROOT_SHIFT`]), and the iteration count is stored above them.
pub const COUNT_SHIFT: u32 = 10;

/// Where the basin root index (1 to 31, 0 for none) sits in the record flags.
pub const ROOT_SHIFT: u32 = 5;

/// Mask for the root index after shifting by [`ROOT_SHIFT`].
pub const ROOT_MASK: u32 = 31;

/// Largest iteration count the record can hold.
pub const MAX_COUNT: u32 = (1 << (32 - COUNT_SHIFT)) - 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predef_names_round_trip() {
        for p in Predef::ALL {
            assert_eq!(Predef::from_name(p.name(), true), Some(p));
        }
        assert_eq!(Predef::from_name("bailout", false), None);
        assert_eq!(Predef::from_name("pixel", false), Some(Predef::Pixel));
    }

    #[test]
    fn fn_choices_follow_fractint_menu_order() {
        assert_eq!(Func::FN_CHOICES[0], Func::Sin);
        assert_eq!(Func::FN_CHOICES[6], Func::Sqr);
        assert_eq!(Func::FN_CHOICES[9], Func::Cos);
        assert_eq!(Func::FN_CHOICES[14], Func::Flip);
        assert_eq!(Func::FN_CHOICES[30], Func::One);
        for f in Func::FN_CHOICES {
            assert_eq!(Func::fn_choice(f.name()), Some(f));
        }
    }

    #[test]
    fn only_formula_functions_are_callable() {
        assert_eq!(Func::callable("sin", false), Some(Func::Sin));
        assert_eq!(Func::callable("real", false), Some(Func::Real));
        assert_eq!(Func::callable("ident", false), None);
        assert_eq!(Func::callable("ident", true), Some(Func::Ident));
        assert_eq!(Func::callable("fn1", false), None);
    }

    #[test]
    fn symmetry_and_bailout_names_parse() {
        assert_eq!(
            Symmetry::from_tag("xaxis_noparm"),
            Some(Symmetry::XAxisNoParm)
        );
        assert_eq!(Symmetry::from_tag("bogus"), None);
        for s in [Symmetry::None, Symmetry::PiSym, Symmetry::Origin] {
            assert_eq!(Symmetry::from_tag(s.tag()), Some(s));
        }
        assert_eq!(BailoutTest::from_name("MANH"), Some(BailoutTest::Manh));
        assert_eq!(BailoutTest::from_name("x"), None);
    }

    #[test]
    fn display_and_fingerprint_are_stable() {
        let p = Program {
            name: "t".into(),
            vars: vec![VarInfo {
                name: "z".into(),
                kind: VarKind::Predef(Predef::Z),
            }],
            num_vals: 2,
            init: Block(vec![]),
            body: Block(vec![
                Stmt::Def(Val(0), Op::Load(Var(0))),
                Stmt::Def(Val(1), Op::Call(Func::Sqr, Val(0))),
                Stmt::Store(Var(0), Val(1)),
                Stmt::SetLast(Val(1)),
            ]),
            symmetry: Symmetry::None,
            fn_slots: 0,
        };
        let text = p.to_string();
        assert!(text.contains("%1 = call sqr %0"), "{text}");
        assert!(text.contains("store z, %1"), "{text}");
        assert_eq!(p.fingerprint(), p.clone().fingerprint());
    }
}
