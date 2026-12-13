// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Classic Fractint file formats: `.par` parameter files, `.map` palettes, `.l`
//! L-systems, `.ifs` IFS definitions, the Fractint GIF info block, and Fractal
//! Forge's PNG metadata. Readers are lenient (warn and continue), writers strict.
//!
//! * [`par`]: the `.par` reader, and [`resolve`]: from a `.par` entry to
//!   something the renderer can run; [`disk`] loads both from disk.
//! * [`map`]: `.map` palettes, read and written.
//! * [`colors`]: Fractint's inline `colors=` encoding.
//!
//! `.par` writing and the other formats follow in later milestones (see SPEC.md).

pub mod colors;
pub mod disk;
pub mod map;
pub mod par;
pub mod resolve;

pub use map::{MapFile, MapFill, MapWarning};
pub use par::{ParArg, ParEntry, ParFile, ParView, ParWarning};
pub use resolve::{resolve, resolve_builtin, ParColoring, ResolveError, Resolved};
