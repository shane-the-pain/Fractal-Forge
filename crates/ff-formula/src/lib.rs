// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Fractint formula language (`.frm`): lexer, recursive-descent parser, semantic
//! checks, IR emitter and the CPU interpreter that serves as the correctness oracle.
//!
//! **Status: placeholder.** This crate is part of the M0 workspace skeleton; the
//! formula core is milestone M1 (see SPEC.md, "Milestones"). Until then the only CPU
//! oracle is [`ff_core::reference`].

/// The milestone that fills in this crate.
pub const PLANNED_MILESTONE: &str = "M1";

#[cfg(test)]
mod tests {
    #[test]
    fn links_against_core() {
        // The interpreter will build on ff-core's complex math; make sure the
        // dependency edge in the crate graph is real.
        let z = ff_core::Complex::new(1.0, 1.0);
        assert_eq!(z.sqr(), ff_core::Complex::new(0.0, 2.0));
        assert_eq!(super::PLANNED_MILESTONE, "M1");
    }
}
