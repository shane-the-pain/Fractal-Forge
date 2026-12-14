// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Classic Fractint file formats: `.par` parameter files, `.map` palettes, `.l`
//! L-systems, `.ifs` IFS definitions, the Fractint GIF info block, and Fractal
//! Forge's PNG metadata. Readers are lenient (warn and continue), writers strict.
//!
//! * [`par`]: `.par` files, read and written, with their embedded `frm:`,
//!   `lsys:` and `ifs:` definitions; [`resolve`]: from a `.par` entry to
//!   something the renderer can run; [`save`]: from an image back to a `.par`
//!   entry; [`disk`] loads files and indexes folders.
//! * [`map`]: `.map` palettes, read and written.
//! * [`colors`]: Fractint's inline `colors=` encoding.
//! * [`png_meta`]: parameters stored in PNG text chunks.
//! * [`lsys`]: `.l` L-systems; [`ifs`]: `.ifs` iterated function systems.
//! * [`video`]: movie files, encoded by the system's `ffmpeg`.
//! * [`demo`]: `.ffdemo` demo files (the Tour, the Showcase, recordings).
//! * [`learn`]: the Explain panel's text and the glossary.

pub mod colors;
pub mod demo;
pub mod disk;
pub mod ifs;
pub mod image_out;
pub mod learn;
pub mod lsys;
pub mod map;
pub mod par;
pub mod png_meta;
pub mod resolve;
pub mod save;
pub mod video;

pub use map::{MapFile, MapFill, MapWarning};
pub use par::{Embedded, EmbeddedKind, ParArg, ParEntry, ParFile, ParView, ParWarning};
pub use resolve::{
    is_drawn_type, resolve, resolve_builtin, resolve_drawn, DrawnFractal, ParColoring,
    ResolveError, Resolved,
};
pub use save::SaveState;
