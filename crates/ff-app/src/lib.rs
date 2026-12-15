// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Fractal Forge desktop application, as a library: the `fractal-forge`
//! binary runs [`app::ForgeApp`] in a window, and `ff-cli` uses the demo
//! player's frame renderer to render demos without one.

pub mod actions;
pub mod app;
pub mod bookmarks;
pub mod canvas;
pub mod colors;
pub mod demo;
pub mod document;
pub mod evolve;
pub mod export;
pub mod formula;
pub mod history;
pub mod icon;
pub mod learn;
pub mod library;
pub mod movie;
pub mod navigate;
pub mod preview;
pub mod rules;
pub mod saving;
pub mod scrub;
pub mod settings;
pub mod step;
pub mod stepper;
pub mod system;
#[cfg(test)]
mod test_gpu;
pub mod theme;
pub mod worker_gpu;
