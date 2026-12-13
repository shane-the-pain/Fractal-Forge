// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Classic Fractint file formats: `.par` parameter files, `.map` palettes, `.l`
//! L-systems, `.ifs` IFS definitions, the Fractint GIF info block, and Fractal
//! Forge's PNG metadata. Readers are lenient (warn and continue), writers strict.
//!
//! M1 brings the `.par` reader ([`par`]) and the step from a `.par` entry to
//! something the renderer can run ([`resolve`]), and loading both from disk
//! ([`disk`]). Writing, inline colours and
//! the other formats follow in later milestones (see SPEC.md).

pub mod disk;
pub mod par;
pub mod resolve;

pub use par::{ParArg, ParEntry, ParFile, ParView, ParWarning};
pub use resolve::{resolve, resolve_builtin, ResolveError, Resolved};
