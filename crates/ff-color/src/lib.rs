// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The color system (SPEC.md, "Color system and palette cycling").
//!
//! Color is its own GPU pass over the per-pixel records, so changing colors never
//! re-iterates the fractal. M0 provides gradients ([`Gradient`]), the smooth and
//! log-smooth mappings ([`ColorSettings`]) and the pass itself ([`ColorPass`]).
//! Inside/outside modes, `.map` files, cycling and the palette editor arrive in M2.

mod gradient;
mod pass;

pub use gradient::{Gradient, GradientError, Stop};
pub use pass::{ColorPass, ColorSettings, Mapping, PALETTE_LEN};

/// Converts an sRGB-encoded channel value in `0.0..=1.0` to 8 bits.
pub fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_u8_rounds_and_clamps() {
        assert_eq!(to_u8(0.0), 0);
        assert_eq!(to_u8(1.0), 255);
        assert_eq!(to_u8(0.5), 128);
        assert_eq!(to_u8(-3.0), 0);
        assert_eq!(to_u8(7.0), 255);
        assert_eq!(to_u8(f32::NAN), 0);
    }
}
