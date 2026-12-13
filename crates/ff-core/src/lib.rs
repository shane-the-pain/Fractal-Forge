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
//!
//! The fractal IR described in SPEC.md arrives with milestone M1.

pub mod complex;
pub mod precision;
pub mod record;
pub mod reference;
pub mod view;

pub use complex::Complex;
pub use precision::PrecisionMode;
pub use record::{PixelRecord, RecordFlags};
pub use view::{View, Viewport, DEFAULT_MAX_ITER};
