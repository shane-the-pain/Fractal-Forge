// SPDX-License-Identifier: GPL-3.0-or-later

//! The built-in fractal types.
//!
//! Every type is a formula in `builtins.frm`, compiled to the same IR as user
//! formulas, so one GPU path and one CPU interpreter serve all of them. This
//! table adds what a formula cannot say: the type's Fractint name, parameter
//! labels and defaults, default corners and bailout, which entry to run for the
//! chosen functions, and hints for smooth colouring.
//!
//! Names, defaults, corners and bailouts follow Fractint so `.par` files that
//! name these types render as they did there.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use ff_core::ir::{BailoutTest, Func, Program, ProgramParams, Symmetry};
use ff_core::Complex;

/// The built-in formulas, in the built-in dialect (see the file's header).
pub const BUILTINS_FRM: &str = include_str!("builtins.frm");

/// Where a type appears in the type list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// Escape-time polynomials and their relatives.
    Classic,
    /// Types built from the selectable functions `fn1`..`fn4`.
    Functions,
    /// Root finders, coloured by convergence.
    Newton,
}

/// Which formula entry a type runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variants {
    /// Always the same entry.
    One(&'static str),
    /// Fractint's `lambdafn` and `mandelfn`: the escape test made before each
    /// step depends on `fn1`.
    TrigCheck {
        /// Entry for `fn1` values not listed below: tests both parts.
        other: &'static str,
        /// Entry for `sin` and `cos` (and `cosxx` if `cosxx_is_trig`): tests `|imag|`.
        trig: &'static str,
        /// Entry for `sinh` and `cosh`: tests `|real|`.
        hyp: &'static str,
        /// Entry for `exp`.
        exp: &'static str,
        /// Whether `cosxx` counts as a trig function here (it does for
        /// `lambdafn` and not for `mandelfn`).
        cosxx_is_trig: bool,
    },
}

/// How to find the degree used for smooth colouring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Smooth {
    /// Not a polynomial-like escape: store whole iteration counts.
    None,
    /// A fixed degree.
    Degree(f64),
    /// The real part of `p2`, when it is real and above 1 (`manzpower`).
    ExponentP2,
}

/// One built-in fractal type.
#[derive(Clone, Copy, Debug)]
pub struct BuiltinType {
    /// Fractint's type name, as in `type=` (lower case).
    pub name: &'static str,
    /// Name shown in the type list.
    pub title: &'static str,
    /// Group in the type list.
    pub group: Group,
    /// Formula entry or entries in [`BUILTINS_FRM`].
    pub variants: Variants,
    /// Labels for `p1.re`, `p1.im`, `p2.re`, `p2.im`, `p3.re` and `p3.im`
    /// (Fractint's `params=` values in order); empty when unused.
    pub params: [&'static str; 6],
    /// Default values for the same.
    pub defaults: [f64; 6],
    /// How many of `fn1`..`fn4` the type uses.
    pub fns: usize,
    /// Default corners: x min, x max, y min, y max.
    pub corners: [f64; 4],
    /// Default bailout limit.
    pub bailout: f64,
    /// Whether the bailout test may be changed (Fractint's `bailoutest=`);
    /// otherwise it is always the modulus test.
    pub bailout_tests: bool,
    /// Symmetry of the default image.
    pub symmetry: Symmetry,
    /// Smooth colouring degree.
    pub smooth: Smooth,
    /// Whether the Mandelbrot cardioid and bulb test applies (when `p1` is 0
    /// and the bailout test is the modulus test with a limit of at least 4).
    pub cardioid: bool,
    /// Mandelbrot form: the pixel is the parameter (`ismand`).
    pub mandel_form: bool,
    /// The Julia counterpart, for the Mandelbrot/Julia toggle.
    pub julia: Option<&'static str>,
    /// The Mandelbrot counterpart.
    pub mandel: Option<&'static str>,
}

const NONE: [&str; 6] = ["", "", "", "", "", ""];
const Z0: [&str; 6] = ["Start offset (re)", "Start offset (im)", "", "", "", ""];
const PARM: [&str; 6] = ["Parameter (re)", "Parameter (im)", "", "", "", ""];
const STD: [f64; 4] = [-2.0, 2.0, -1.5, 1.5];
const MANDEL_CORNERS: [f64; 4] = [-2.5, 1.5, -1.5, 1.5];
const FN_CORNERS: [f64; 4] = [-4.0, 4.0, -3.0, 3.0];
/// Fractint's default limit for most types.
const STD_BAILOUT: f64 = 4.0;
/// Fractint's default limit for the function types.
const TRIG_BAILOUT: f64 = 64.0;

const fn base(name: &'static str, title: &'static str, entry: &'static str) -> BuiltinType {
    BuiltinType {
        name,
        title,
        group: Group::Classic,
        variants: Variants::One(entry),
        params: NONE,
        defaults: [0.0; 6],
        fns: 0,
        corners: STD,
        bailout: STD_BAILOUT,
        bailout_tests: true,
        symmetry: Symmetry::None,
        smooth: Smooth::None,
        cardioid: false,
        mandel_form: false,
        julia: None,
        mandel: None,
    }
}

/// A Mandelbrot-form type: `p1` offsets the starting point.
const fn mandel_form(
    name: &'static str,
    title: &'static str,
    entry: &'static str,
    julia: Option<&'static str>,
) -> BuiltinType {
    BuiltinType {
        params: Z0,
        mandel_form: true,
        julia,
        ..base(name, title, entry)
    }
}

/// A Julia-form type: `p1` is the parameter.
const fn julia_form(
    name: &'static str,
    title: &'static str,
    entry: &'static str,
    c: [f64; 2],
    mandel: Option<&'static str>,
) -> BuiltinType {
    BuiltinType {
        params: PARM,
        defaults: [c[0], c[1], 0.0, 0.0, 0.0, 0.0],
        symmetry: Symmetry::Origin,
        mandel,
        ..base(name, title, entry)
    }
}

const fn fn_type(
    name: &'static str,
    title: &'static str,
    entry: &'static str,
    fns: usize,
) -> BuiltinType {
    BuiltinType {
        group: Group::Functions,
        fns,
        corners: FN_CORNERS,
        bailout: TRIG_BAILOUT,
        symmetry: Symmetry::XAxis,
        ..base(name, title, entry)
    }
}

const fn newton_type(name: &'static str, title: &'static str, entry: &'static str) -> BuiltinType {
    BuiltinType {
        group: Group::Newton,
        bailout_tests: false,
        ..base(name, title, entry)
    }
}

/// Every built-in type, in type-list order.
pub const BUILTIN_TYPES: &[BuiltinType] = &[
    // ---- Classic escape-time types ----
    BuiltinType {
        corners: MANDEL_CORNERS,
        symmetry: Symmetry::XAxisNoParm,
        smooth: Smooth::Degree(2.0),
        cardioid: true,
        ..mandel_form("mandel", "Mandelbrot", "mandel", Some("julia"))
    },
    BuiltinType {
        smooth: Smooth::Degree(2.0),
        ..julia_form("julia", "Julia", "julia", [0.3, 0.6], Some("mandel"))
    },
    BuiltinType {
        symmetry: Symmetry::XAxisNoParm,
        smooth: Smooth::Degree(4.0),
        ..mandel_form("mandel4", "Mandelbrot z^4", "mandel4", Some("julia4"))
    },
    BuiltinType {
        smooth: Smooth::Degree(4.0),
        ..julia_form(
            "julia4",
            "Julia z^4",
            "julia4",
            [0.6, 0.55],
            Some("mandel4"),
        )
    },
    BuiltinType {
        corners: [-2.2, 1.4, -0.95, 1.75],
        smooth: Smooth::Degree(2.0),
        ..mandel_form("burningship", "Burning Ship", "burningship", None)
    },
    BuiltinType {
        corners: MANDEL_CORNERS,
        symmetry: Symmetry::XAxisNoParm,
        smooth: Smooth::Degree(2.0),
        ..mandel_form("manowar", "Man-o'-War", "manowar", Some("manowarj"))
    },
    BuiltinType {
        corners: MANDEL_CORNERS,
        symmetry: Symmetry::None,
        smooth: Smooth::Degree(2.0),
        ..julia_form(
            "manowarj",
            "Man-o'-War Julia",
            "manowarj",
            [0.0, 0.0],
            Some("manowar"),
        )
    },
    BuiltinType {
        symmetry: Symmetry::XYAxisNoParm,
        ..mandel_form(
            "barnsleym1",
            "Barnsley M1",
            "barnsleym1",
            Some("barnsleyj1"),
        )
    },
    julia_form(
        "barnsleyj1",
        "Barnsley J1",
        "barnsleyj1",
        [0.6, 1.1],
        Some("barnsleym1"),
    ),
    BuiltinType {
        symmetry: Symmetry::YAxisNoParm,
        ..mandel_form(
            "barnsleym2",
            "Barnsley M2",
            "barnsleym2",
            Some("barnsleyj2"),
        )
    },
    julia_form(
        "barnsleyj2",
        "Barnsley J2",
        "barnsleyj2",
        [0.6, 1.1],
        Some("barnsleym2"),
    ),
    BuiltinType {
        symmetry: Symmetry::XAxisNoParm,
        ..mandel_form(
            "barnsleym3",
            "Barnsley M3",
            "barnsleym3",
            Some("barnsleyj3"),
        )
    },
    BuiltinType {
        symmetry: Symmetry::None,
        ..julia_form(
            "barnsleyj3",
            "Barnsley J3",
            "barnsleyj3",
            [0.1, 0.36],
            Some("barnsleym3"),
        )
    },
    BuiltinType {
        corners: [-1.5, 2.5, -1.5, 1.5],
        symmetry: Symmetry::None,
        smooth: Smooth::Degree(2.0),
        ..julia_form(
            "lambda",
            "Lambda",
            "lambda",
            [0.85, 0.6],
            Some("mandellambda"),
        )
    },
    BuiltinType {
        corners: [-3.0, 5.0, -3.0, 3.0],
        symmetry: Symmetry::XAxisNoParm,
        smooth: Smooth::Degree(2.0),
        ..mandel_form(
            "mandellambda",
            "Mandel-Lambda",
            "mandellambda",
            Some("lambda"),
        )
    },
    BuiltinType {
        corners: [-4.0, 4.0, -3.0, 3.0],
        bailout: 100.0,
        bailout_tests: false,
        symmetry: Symmetry::XAxisNoParm,
        ..mandel_form(
            "magnet1m",
            "Magnet 1 (Mandelbrot)",
            "magnet1m",
            Some("magnet1j"),
        )
    },
    BuiltinType {
        corners: [-8.0, 8.0, -6.0, 6.0],
        bailout: 100.0,
        bailout_tests: false,
        symmetry: Symmetry::XAxisNoImag,
        ..julia_form(
            "magnet1j",
            "Magnet 1 (Julia)",
            "magnet1j",
            [0.0, 0.0],
            Some("magnet1m"),
        )
    },
    BuiltinType {
        corners: [-1.5, 3.7, -1.95, 1.95],
        bailout: 100.0,
        bailout_tests: false,
        symmetry: Symmetry::XAxisNoParm,
        ..mandel_form(
            "magnet2m",
            "Magnet 2 (Mandelbrot)",
            "magnet2m",
            Some("magnet2j"),
        )
    },
    BuiltinType {
        corners: [-8.0, 8.0, -6.0, 6.0],
        bailout: 100.0,
        bailout_tests: false,
        symmetry: Symmetry::XAxisNoImag,
        ..julia_form(
            "magnet2j",
            "Magnet 2 (Julia)",
            "magnet2j",
            [0.0, 0.0],
            Some("magnet2m"),
        )
    },
    BuiltinType {
        corners: MANDEL_CORNERS,
        symmetry: Symmetry::XAxisNoParm,
        smooth: Smooth::Degree(2.0),
        ..mandel_form("spider", "Spider", "spider", None)
    },
    BuiltinType {
        symmetry: Symmetry::XAxisNoImag,
        ..mandel_form("tetrate", "Tetrate", "tetrate", None)
    },
    BuiltinType {
        params: ["p (real)", "q (real)", "Degree", "", "", ""],
        defaults: [0.56667, -0.5, 0.0, 0.0, 0.0, 0.0],
        symmetry: Symmetry::XAxis,
        mandel: Some("mandphoenix"),
        ..base("phoenix", "Phoenix", "phoenix")
    },
    BuiltinType {
        params: [
            "Start offset (re)",
            "Start offset (im)",
            "Degree",
            "",
            "",
            "",
        ],
        corners: MANDEL_CORNERS,
        ..mandel_form(
            "mandphoenix",
            "Mandel-Phoenix",
            "mandphoenix",
            Some("phoenix"),
        )
    },
    BuiltinType {
        params: ["p (re)", "p (im)", "q (re)", "q (im)", "Degree", ""],
        defaults: [0.2, 0.0, 0.3, 0.0, 0.0, 0.0],
        symmetry: Symmetry::Origin,
        mandel: Some("mandphoenixclx"),
        ..base("phoenixcplx", "Complex Phoenix", "phoenixcplx")
    },
    BuiltinType {
        params: [
            "Start offset (re)",
            "Start offset (im)",
            "q (re)",
            "q (im)",
            "Degree",
            "",
        ],
        defaults: [0.0, 0.0, 0.5, 0.0, 0.0, 0.0],
        corners: MANDEL_CORNERS,
        symmetry: Symmetry::XAxis,
        ..mandel_form(
            "mandphoenixclx",
            "Complex Mandel-Phoenix",
            "mandphoenixclx",
            Some("phoenixcplx"),
        )
    },
    BuiltinType {
        params: [
            "Start offset (re)",
            "Start offset (im)",
            "Exponent (re)",
            "Exponent (im)",
            "",
            "",
        ],
        defaults: [0.0, 0.0, 2.0, 0.0, 0.0, 0.0],
        symmetry: Symmetry::XAxisNoImag,
        smooth: Smooth::ExponentP2,
        ..mandel_form(
            "manzpower",
            "Mandelbrot z^p",
            "manzpower",
            Some("julzpower"),
        )
    },
    BuiltinType {
        params: [
            "Parameter (re)",
            "Parameter (im)",
            "Exponent (re)",
            "Exponent (im)",
            "",
            "",
        ],
        smooth: Smooth::ExponentP2,
        defaults: [0.3, 0.6, 2.0, 0.0, 0.0, 0.0],
        ..julia_form(
            "julzpower",
            "Julia z^p",
            "julzpower",
            [0.3, 0.6],
            Some("manzpower"),
        )
    },
    BuiltinType {
        params: [
            "Start offset (re)",
            "Start offset (im)",
            "Exponent",
            "",
            "",
            "",
        ],
        defaults: [0.0, 0.0, 2.0, 0.0, 0.0, 0.0],
        corners: MANDEL_CORNERS,
        symmetry: Symmetry::XAxisNoParm,
        ..mandel_form(
            "manzzpwr",
            "Mandelbrot z^z + z^n",
            "manzzpwr",
            Some("julzzpwr"),
        )
    },
    BuiltinType {
        params: ["Parameter (re)", "Parameter (im)", "Exponent", "", "", ""],
        defaults: [-0.3, 0.3, 2.0, 0.0, 0.0, 0.0],
        symmetry: Symmetry::None,
        ..julia_form(
            "julzzpwr",
            "Julia z^z + z^n",
            "julzzpwr",
            [-0.3, 0.3],
            Some("manzzpwr"),
        )
    },
    BuiltinType {
        params: [
            "Start offset (re)",
            "Start offset (im)",
            "Exponent",
            "",
            "",
            "",
        ],
        defaults: [0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
        smooth: Smooth::Degree(2.0),
        ..mandel_form(
            "marksmandel",
            "Marks Mandelbrot",
            "marksmandel",
            Some("marksjulia"),
        )
    },
    BuiltinType {
        params: ["Parameter (re)", "Parameter (im)", "Exponent", "", "", ""],
        defaults: [0.1, 0.9, 1.0, 0.0, 0.0, 0.0],
        smooth: Smooth::Degree(2.0),
        ..julia_form(
            "marksjulia",
            "Marks Julia",
            "marksjulia",
            [0.1, 0.9],
            Some("marksmandel"),
        )
    },
    BuiltinType {
        params: [
            "Start offset (re)",
            "Start offset (im)",
            "Exponent (re)",
            "Exponent (im)",
            "",
            "",
        ],
        defaults: [0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
        smooth: Smooth::Degree(2.0),
        ..mandel_form(
            "cmplxmarksmand",
            "Complex Marks Mandelbrot",
            "cmplxmarksmand",
            Some("cmplxmarksjul"),
        )
    },
    BuiltinType {
        params: [
            "Parameter (re)",
            "Parameter (im)",
            "Exponent (re)",
            "Exponent (im)",
            "",
            "",
        ],
        defaults: [0.3, 0.6, 1.0, 0.0, 0.0, 0.0],
        symmetry: Symmetry::None,
        smooth: Smooth::Degree(2.0),
        ..julia_form(
            "cmplxmarksjul",
            "Complex Marks Julia",
            "cmplxmarksjul",
            [0.3, 0.6],
            Some("cmplxmarksmand"),
        )
    },
    BuiltinType {
        corners: [-4.0 / 3.0, 96.0 / 45.0, -0.9, 1.7],
        bailout: 127.0,
        bailout_tests: false,
        ..base("sierpinski", "Sierpinski", "sierpinski")
    },
    // ---- Function types ----
    fn_type("fn*fn", "fn*fn", "fn_mul_fn", 2),
    BuiltinType {
        params: [
            "fn1 factor (re)",
            "fn1 factor (im)",
            "fn2 factor (re)",
            "fn2 factor (im)",
            "",
            "",
        ],
        defaults: [1.0, 0.0, 1.0, 0.0, 0.0, 0.0],
        ..fn_type("fn+fn", "fn+fn", "fn_plus_fn", 2)
    },
    BuiltinType {
        params: [
            "fn1 factor (re)",
            "fn1 factor (im)",
            "z factor (re)",
            "z factor (im)",
            "",
            "",
        ],
        defaults: [1.0, 0.0, 1.0, 0.0, 0.0, 0.0],
        ..fn_type("fn*z+z", "fn*z+z", "fn_z_plus_z", 1)
    },
    fn_type("sqr(fn)", "sqr(fn)", "sqr_fn", 1),
    BuiltinType {
        symmetry: Symmetry::None,
        ..fn_type("sqr(1/fn)", "sqr(1/fn)", "sqr_recip_fn", 1)
    },
    BuiltinType {
        bailout: STD_BAILOUT,
        symmetry: Symmetry::XYAxis,
        ..fn_type("fn(z*z)", "fn(z*z)", "fn_zsqr", 1)
    },
    BuiltinType {
        params: [
            "Start offset (re)",
            "Start offset (im)",
            "fn2 factor (re)",
            "fn2 factor (im)",
            "",
            "",
        ],
        defaults: [0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
        corners: [-3.6, 3.6, -2.7, 2.7],
        symmetry: Symmetry::None,
        mandel_form: true,
        ..fn_type("fn(z)+fn(pix)", "fn(z)+fn(pixel)", "fn_plus_fn_pix", 2)
    },
    BuiltinType {
        params: PARM,
        defaults: [1.0, 0.4, 0.0, 0.0, 0.0, 0.0],
        variants: Variants::TrigCheck {
            other: "lambdafn",
            trig: "lambdafn_trig",
            hyp: "lambdafn_hyp",
            exp: "lambdafn_exp",
            cosxx_is_trig: true,
        },
        bailout_tests: false,
        symmetry: Symmetry::PiSym,
        mandel: Some("mandelfn"),
        ..fn_type("lambdafn", "Lambda fn", "lambdafn", 1)
    },
    BuiltinType {
        params: Z0,
        variants: Variants::TrigCheck {
            other: "mandelfn",
            trig: "mandelfn_trig",
            hyp: "mandelfn_hyp",
            exp: "mandelfn_exp",
            cosxx_is_trig: false,
        },
        corners: [-8.0, 8.0, -6.0, 6.0],
        bailout_tests: false,
        symmetry: Symmetry::XYAxisNoParm,
        mandel_form: true,
        julia: Some("lambdafn"),
        ..fn_type("mandelfn", "Mandelbrot fn", "mandelfn", 1)
    },
    BuiltinType {
        params: Z0,
        corners: MANDEL_CORNERS,
        bailout: STD_BAILOUT,
        symmetry: Symmetry::XAxisNoParm,
        mandel_form: true,
        julia: Some("julfn+zsqrd"),
        ..fn_type("manfn+zsqrd", "Mandelbrot fn+z^2", "manfn_zsqrd", 1)
    },
    BuiltinType {
        params: PARM,
        defaults: [-0.5, 0.5, 0.0, 0.0, 0.0, 0.0],
        corners: STD,
        bailout: STD_BAILOUT,
        symmetry: Symmetry::None,
        mandel: Some("manfn+zsqrd"),
        ..fn_type("julfn+zsqrd", "Julia fn+z^2", "julfn_zsqrd", 1)
    },
    BuiltinType {
        params: Z0,
        corners: [-8.0, 8.0, -6.0, 6.0],
        bailout: STD_BAILOUT,
        symmetry: Symmetry::XAxisNoParm,
        mandel_form: true,
        julia: Some("julfn+exp"),
        ..fn_type("manfn+exp", "Mandelbrot fn+exp", "manfn_exp", 1)
    },
    BuiltinType {
        params: PARM,
        bailout: STD_BAILOUT,
        symmetry: Symmetry::None,
        mandel: Some("manfn+exp"),
        ..fn_type("julfn+exp", "Julia fn+exp", "julfn_exp", 1)
    },
    BuiltinType {
        params: [
            "Parameter (re)",
            "Parameter (im)",
            "Shift value",
            "",
            "",
            "",
        ],
        defaults: [1.0, 0.1, 1.0, 0.0, 0.0, 0.0],
        symmetry: Symmetry::Origin,
        mandel: Some("manlam(fn||fn)"),
        ..fn_type("lambda(fn||fn)", "Lambda (fn||fn)", "lambda_fnorfn", 2)
    },
    BuiltinType {
        params: [
            "Start offset (re)",
            "Start offset (im)",
            "Shift value",
            "",
            "",
            "",
        ],
        defaults: [0.0, 0.0, 10.0, 0.0, 0.0, 0.0],
        symmetry: Symmetry::XAxisNoParm,
        mandel_form: true,
        julia: Some("lambda(fn||fn)"),
        ..fn_type(
            "manlam(fn||fn)",
            "Mandel-Lambda (fn||fn)",
            "manlam_fnorfn",
            2,
        )
    },
    BuiltinType {
        params: [
            "Parameter (re)",
            "Parameter (im)",
            "Shift value",
            "",
            "",
            "",
        ],
        defaults: [0.0, 0.0, 8.0, 0.0, 0.0, 0.0],
        mandel: Some("mandel(fn||fn)"),
        ..fn_type("julia(fn||fn)", "Julia (fn||fn)", "julia_fnorfn", 2)
    },
    BuiltinType {
        params: [
            "Start offset (re)",
            "Start offset (im)",
            "Shift value",
            "",
            "",
            "",
        ],
        defaults: [0.0, 0.0, 0.5, 0.0, 0.0, 0.0],
        symmetry: Symmetry::XAxisNoParm,
        mandel_form: true,
        julia: Some("julia(fn||fn)"),
        ..fn_type("mandel(fn||fn)", "Mandelbrot (fn||fn)", "mandel_fnorfn", 2)
    },
    // ---- Newton types ----
    BuiltinType {
        params: ["Degree", "", "", "", "", ""],
        defaults: [3.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        symmetry: Symmetry::XAxis,
        ..newton_type("newton", "Newton", "newton")
    },
    BuiltinType {
        params: ["Degree", "Stripes (0 or 1)", "", "", "", ""],
        defaults: [3.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        ..newton_type("newtbasin", "Newton basins", "newtbasin")
    },
    BuiltinType {
        params: [
            "Degree (re)",
            "Degree (im)",
            "Root (re)",
            "Root (im)",
            "",
            "",
        ],
        defaults: [3.0, 0.0, 1.0, 0.0, 0.0, 0.0],
        ..newton_type("complexnewton", "Complex Newton", "complexnewton")
    },
    BuiltinType {
        params: [
            "Degree (re)",
            "Degree (im)",
            "Root (re)",
            "Root (im)",
            "",
            "",
        ],
        defaults: [3.0, 0.0, 1.0, 0.0, 0.0, 0.0],
        ..newton_type("complexbasin", "Complex Newton basins", "complexbasin")
    },
];

/// Looks up a built-in type by its Fractint name, ignoring case.
pub fn find(name: &str) -> Option<&'static BuiltinType> {
    let name = name.trim();
    BUILTIN_TYPES
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(name))
}

/// The compiled built-in formulas, by entry name.
fn programs() -> &'static HashMap<String, Arc<Program>> {
    static PROGRAMS: OnceLock<HashMap<String, Arc<Program>>> = OnceLock::new();
    PROGRAMS.get_or_init(|| {
        crate::compile_builtin_file(BUILTINS_FRM)
            .into_iter()
            .map(|(name, result)| match result {
                Ok(program) => (name.to_ascii_lowercase(), Arc::new(program)),
                // `every_builtin_compiles` keeps this from happening.
                Err(e) => panic!("built-in formula `{name}` does not compile: {e}"),
            })
            .collect()
    })
}

impl BuiltinType {
    /// The formula entry this type runs with the given functions.
    pub fn entry(&self, fns: &[Func; 4]) -> &'static str {
        match self.variants {
            Variants::One(entry) => entry,
            Variants::TrigCheck {
                other,
                trig,
                hyp,
                exp,
                cosxx_is_trig,
            } => match fns[0] {
                Func::Sin | Func::Cos => trig,
                Func::Cosxx if cosxx_is_trig => trig,
                Func::Sinh | Func::Cosh => hyp,
                Func::Exp => exp,
                _ => other,
            },
        }
    }

    /// The program for the given functions, with `fn1`..`fn4` still unbound.
    pub fn program(&self, fns: &[Func; 4]) -> Arc<Program> {
        let entry = self.entry(fns);
        match programs().get(entry) {
            Some(p) => Arc::clone(p),
            // `every_type_has_its_entries` keeps this from happening.
            None => panic!(
                "built-in type `{}` names a missing entry `{entry}`",
                self.name
            ),
        }
    }

    /// Parameters as Fractint sets them up for this type.
    pub fn default_params(&self) -> ProgramParams {
        let d = &self.defaults;
        let mut p = [Complex::ZERO; 5];
        p[0] = Complex::new(d[0], d[1]);
        p[1] = Complex::new(d[2], d[3]);
        p[2] = Complex::new(d[4], d[5]);
        ProgramParams {
            p,
            bailout: self.bailout,
            ismand: self.mandel_form,
            ..ProgramParams::default()
        }
    }

    /// `params` with the type's rules applied: the bailout test where the type
    /// does not allow others, `ismand`, the smoothing degree and the cardioid test.
    pub fn effective_params(&self, params: &ProgramParams) -> ProgramParams {
        let mut p = params.clone();
        if !self.bailout_tests {
            p.bailout_test = BailoutTest::Mod;
        }
        p.ismand = self.mandel_form;
        let modulus = p.bailout_test == BailoutTest::Mod;
        p.smooth_degree = match self.smooth {
            _ if !modulus => None,
            Smooth::None => None,
            Smooth::Degree(d) => Some(d),
            Smooth::ExponentP2 => {
                let e = p.p[1];
                (e.im == 0.0 && e.re > 1.0).then_some(e.re)
            }
        };
        p.interior_shortcut =
            self.cardioid && modulus && p.bailout >= 4.0 && p.p[0] == Complex::ZERO;
        p
    }

    /// Every formula entry the type can run.
    pub fn entries(&self) -> Vec<&'static str> {
        match self.variants {
            Variants::One(e) => vec![e],
            Variants::TrigCheck {
                other,
                trig,
                hyp,
                exp,
                ..
            } => vec![other, trig, hyp, exp],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Interpreter, PixelInput};
    use ff_core::ir::FrameConsts;

    #[test]
    fn every_builtin_compiles() {
        for (name, result) in crate::compile_builtin_file(BUILTINS_FRM) {
            if let Err(e) = result {
                panic!("`{name}`: {e}");
            }
        }
    }

    #[test]
    fn every_type_has_its_entries_and_unique_names() {
        let mut names = std::collections::HashSet::new();
        for t in BUILTIN_TYPES {
            assert!(names.insert(t.name), "duplicate type {}", t.name);
            assert_eq!(t.name, t.name.to_ascii_lowercase());
            for e in t.entries() {
                assert!(programs().contains_key(e), "{}: no entry {e}", t.name);
            }
            for other in [t.julia, t.mandel].into_iter().flatten() {
                let o = find(other).unwrap_or_else(|| panic!("{}: no type {other}", t.name));
                assert!(
                    o.julia == Some(t.name) || o.mandel == Some(t.name),
                    "{} <-> {other}",
                    t.name
                );
            }
            assert!(t.corners[0] < t.corners[1] && t.corners[2] < t.corners[3]);
            let program = t.program(&Func::DEFAULT_FNS);
            assert!(usize::from(program.fn_slots) <= t.fns.max(1), "{}", t.name);
        }
        // Every entry is used by some type.
        let used: std::collections::HashSet<_> =
            BUILTIN_TYPES.iter().flat_map(|t| t.entries()).collect();
        for name in programs().keys() {
            assert!(used.contains(name.as_str()), "unused entry {name}");
        }
    }

    #[test]
    fn find_ignores_case() {
        assert_eq!(find("MANDEL").map(|t| t.name), Some("mandel"));
        assert_eq!(find("Fn*Fn").map(|t| t.name), Some("fn*fn"));
        assert!(find("nosuchtype").is_none());
    }

    #[test]
    fn trig_check_variants_follow_fn1() {
        let lambdafn = find("lambdafn").unwrap();
        let mandelfn = find("mandelfn").unwrap();
        let with = |f| [f, Func::Sqr, Func::Sinh, Func::Cosh];
        assert_eq!(lambdafn.entry(&with(Func::Sin)), "lambdafn_trig");
        assert_eq!(lambdafn.entry(&with(Func::Cosxx)), "lambdafn_trig");
        assert_eq!(mandelfn.entry(&with(Func::Cosxx)), "mandelfn");
        assert_eq!(mandelfn.entry(&with(Func::Cosh)), "mandelfn_hyp");
        assert_eq!(mandelfn.entry(&with(Func::Exp)), "mandelfn_exp");
        assert_eq!(lambdafn.entry(&with(Func::Tan)), "lambdafn");
    }

    #[test]
    fn effective_params_apply_the_type_rules() {
        let mandel = find("mandel").unwrap();
        let p = mandel.effective_params(&mandel.default_params());
        assert!(p.interior_shortcut && p.ismand);
        assert_eq!(p.smooth_degree, Some(2.0));
        let mut q = mandel.default_params();
        q.p[0] = Complex::new(0.1, 0.0);
        assert!(!mandel.effective_params(&q).interior_shortcut);
        q.bailout_test = BailoutTest::Real;
        assert_eq!(mandel.effective_params(&q).smooth_degree, None);

        let magnet = find("magnet1m").unwrap();
        let mut m = magnet.default_params();
        m.bailout_test = BailoutTest::Manh;
        assert_eq!(magnet.effective_params(&m).bailout_test, BailoutTest::Mod);
        assert_eq!(m.bailout, 100.0);

        let zp = find("manzpower").unwrap();
        let mut z = zp.default_params();
        assert_eq!(zp.effective_params(&z).smooth_degree, Some(2.0));
        z.p[1] = Complex::new(2.5, 0.5);
        assert_eq!(zp.effective_params(&z).smooth_degree, None);
    }

    fn count(name: &str, pixel: [f64; 2], max_iter: u32) -> (u32, f64) {
        let t = find(name).unwrap();
        let mut params = t.effective_params(&t.default_params());
        params.max_iter = max_iter;
        params.interior_shortcut = false;
        let program = t.program(&params.fns);
        let mut it = Interpreter::<f64>::new(&program, &params, &FrameConsts::default());
        let out = it.run(&PixelInput {
            pixel,
            col: 0,
            row: 0,
        });
        (out.count, out.root)
    }

    #[test]
    fn mandel_counts_follow_fractint() {
        // c = 1: z1 = 1, z2 = 2 (|z|² = 4 escapes): Fractint counts 1.
        assert_eq!(count("mandel", [1.0, 0.0], 100).0, 1);
        // c = 0.5: 0.5, 0.75, 1.0625, 1.6289, 3.153: escapes at z5, count 4.
        assert_eq!(count("mandel", [0.5, 0.0], 100).0, 4);
        // Inside points reach max_iter.
        assert_eq!(count("mandel", [-1.0, 0.0], 100).0, 100);
    }

    #[test]
    fn julia_applies_the_first_step_before_counting() {
        // z0 = 1, c = (0.3, 0.6): z1 = (1.3, 0.6), z2 = (1.63, 2.16) escapes,
        // and the fast loop reports 1 because z1 was applied up front.
        assert_eq!(count("julia", [1.0, 0.0], 100).0, 1);
    }

    #[test]
    fn newton_types_find_roots() {
        // Near the root 1 Newton converges at once.
        let (n, _) = count("newton", [1.01, 0.0], 100);
        assert!((1..5).contains(&n), "{n}");
        // Basin indices: 1 for the root at 1, 2 and 3 for the others.
        assert_eq!(count("newtbasin", [1.2, 0.1], 100).1, 1.0);
        assert_eq!(count("newtbasin", [-0.6, 0.9], 100).1, 2.0);
        assert_eq!(count("newtbasin", [-0.6, -0.9], 100).1, 3.0);
        let (_, r) = count("complexbasin", [-0.6, 0.9], 100);
        assert!(r > 0.0);
    }

    #[test]
    fn magnet_stops_at_its_attractor() {
        // Near z = 1 the orbit is captured by the attractor, not by the bailout.
        let (n, _) = count("magnet1j", [1.0001, 0.0], 1000);
        assert!(n < 1000, "{n}");
    }

    #[test]
    fn bailout_settings_matter_only_where_bailtest_is_used() {
        let t = find("mandel").unwrap();
        assert!(t.program(&Func::DEFAULT_FNS).uses_bailtest());
        let f = crate::FrmFile::parse(None, "Own { z = pixel: z = z * z + pixel, |z| <= 4 }");
        assert!(!f.compile(&f.entries[0]).unwrap().uses_bailtest());
    }
}
