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
//!
//! The `.l` and `.ifs` readers and the GIF info block follow in M6 (see SPEC.md).

pub mod colors;
pub mod disk;
pub mod image_out;
pub mod map;
pub mod par;
pub mod png_meta;
pub mod resolve;
pub mod save;

pub use map::{MapFile, MapFill, MapWarning};
pub use par::{Embedded, EmbeddedKind, ParArg, ParEntry, ParFile, ParView, ParWarning};
pub use resolve::{resolve, resolve_builtin, ParColoring, ResolveError, Resolved};
pub use save::SaveState;
