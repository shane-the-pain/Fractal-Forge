// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Core types shared by every Fractal Forge crate.
//!
//! * [`Complex`]: a small `f64` complex number type.
//! * [`View`] and [`Viewport`]: where the camera is in the complex plane and how
//!   canvas pixels map onto it, using Fractint's `center-mag` conventions.
//! * [`PixelRecord`]: the 16-byte per-pixel record that the iterate pass writes and
//!   the color pass reads (SPEC.md, "Per-pixel record").
//! * [`PrecisionMode`]: which arithmetic a view needs.
//! * [`reference`]: CPU reference implementations used as test oracles.
//! * [`ir`]: the fractal IR that every fractal type compiles to (SPEC.md,
//!   "Formula compilation"), run by the GPU code generator and the CPU interpreter.
//! * [`random`]: the per-pixel random numbers behind the formula variable `rand`.
//! * [`coloring`]: Fractint's inside and outside coloring modes.
//! * [`movie`]: keyframed zoom paths for movie export.
//! * [`bigfix`], [`floatexp`] and [`deep`]: arbitrary precision, extended
//!   range numbers and the perturbation algorithm behind deep zoom.
//! * [`explain`]: facts about a view (is `c` in the Mandelbrot set, which
//!   bulb, how deep), for the Explain panel.

pub mod attractor;
pub mod bigfix;
pub mod coloring;
pub mod complex;
pub mod deep;
pub mod drawn;
pub mod explain;
pub mod floatexp;
pub mod ifs;
pub mod ir;
pub mod lsystem;
pub mod movie;
pub mod precision;
pub mod random;
pub mod record;
pub mod reference;
pub mod view;

pub use bigfix::{BigComplex, BigFix};
pub use coloring::{InsideMode, InsideTrack, OutsideMode, OutsideTrack};
pub use complex::Complex;
pub use floatexp::{FeComplex, FloatExp};
pub use ir::{BailoutTest, Func, Predef, Program, ProgramParams, Symmetry};
pub use precision::PrecisionMode;
pub use record::{PixelRecord, RecordFlags};
pub use view::{Location, PixelMap, View, Viewport, DEFAULT_MAX_ITER, MAX_MAG};
