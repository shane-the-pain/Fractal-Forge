// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The color system (SPEC.md, "Color system and palette cycling").
//!
//! Color is its own GPU pass over the per-pixel records, so changing colors,
//! editing the palette or cycling never re-iterates the fractal.
//!
//! * [`Palette`]: up to 4096 colors; Fractint's VGA default; editing tools.
//! * [`Gradient`]: stops on a looping axis, blended in OKLab or sRGB, baked
//!   into a palette.
//! * [`ColorSettings`] and [`ColorMode`]: classic Fractint coloring with the
//!   `inside=`/`outside=` modes, smooth and log-smooth iteration, distance
//!   estimate and angle mappings, and the cycling position.
//! * [`ColorPass`]: the GPU pass, with [`ColorSettings::shade_pixel`] as its
//!   CPU mirror.
//! * [`oklab`]: color space conversions.

mod gradient;
pub mod oklab;
mod palette;
mod pass;

pub use gradient::{Gradient, GradientError, Stop};
pub use palette::{eight_to_six, six_to_eight, Blend, Palette, RandomStyle};
pub use pass::{ColorFrame, ColorMode, ColorPass, ColorSettings, ColorTarget, PALETTE_LEN};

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
