// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Classic Fractint file formats: `.par` parameter files, `.map` palettes, `.l`
//! L-systems, `.ifs` IFS definitions, the Fractint GIF info block, and Fractal
//! Forge's PNG metadata. Readers are lenient (warn and continue), writers strict.
//!
//! **Status: placeholder.** This crate is part of the M0 workspace skeleton; `.map`
//! support lands in M2, `.par` in M3, `.l` and `.ifs` in M6 (see SPEC.md).

/// The milestones that fill in this crate.
pub const PLANNED_MILESTONES: &[&str] = &["M2", "M3", "M6"];

#[cfg(test)]
mod tests {
    #[test]
    fn links_against_core_and_formula() {
        // `.par` files will resolve to an ff-core view plus an ff-formula program.
        let view = ff_core::View::default();
        assert_eq!(view.center, ff_core::Complex::new(-0.5, 0.0));
        assert_eq!(ff_formula::PLANNED_MILESTONE, "M1");
        assert_eq!(super::PLANNED_MILESTONES.len(), 3);
    }
}
