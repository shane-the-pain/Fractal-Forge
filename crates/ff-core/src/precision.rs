// SPDX-License-Identifier: GPL-3.0-or-later

//! Precision modes (SPEC.md, "Precision modes").
//!
//! [`PrecisionMode::recommended`] picks the cheapest mode a view needs: direct
//! `f32` iteration, or perturbation (`ff_core::deep`) with `f32` or floatexp
//! deltas.

use crate::{PixelMap, Viewport};

/// Arithmetic used to iterate a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrecisionMode {
    /// Iterate `z` directly in `f32` on the GPU.
    F32,
    /// Perturbation around a high-precision reference orbit, `f32` deltas.
    PerturbationF32,
    /// Perturbation with deltas stored as `f32` mantissa plus `i32` exponent.
    PerturbationFloatExp,
    /// Arbitrary precision per pixel on the CPU.
    CpuBignum,
}

/// `f32` stays usable while one pixel spans at least this many units in the last
/// place of the coordinates being iterated.
const F32_MIN_ULPS_PER_PIXEL: f64 = 2.0;

/// Below this pixel size `f32` deltas get too close to underflow during
/// perturbation (products of small deltas and small reference values must
/// stay well above `f32`'s smallest normal number, about 1e-38).
const PERTURBATION_F32_MIN_STEP: f64 = 1e-25;

impl PrecisionMode {
    /// The cheapest mode that renders `viewport` without visible precision loss.
    pub fn recommended(viewport: &Viewport) -> Self {
        Self::for_map(&viewport.pixel_map())
    }

    /// The cheapest mode for an image with this pixel mapping.
    pub fn for_map(map: &PixelMap) -> Self {
        let step = map.pixel_step();
        let c = map.center;
        let coord_scale = c.re.abs().max(c.im.abs()).max(1.0);
        let f32_ulp = f64::from(f32::EPSILON) * coord_scale;
        if step >= F32_MIN_ULPS_PER_PIXEL * f32_ulp {
            Self::F32
        } else if step >= PERTURBATION_F32_MIN_STEP {
            Self::PerturbationF32
        } else {
            Self::PerturbationFloatExp
        }
    }

    /// Short label for the status bar.
    pub fn label(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::PerturbationF32 => "perturbation",
            Self::PerturbationFloatExp => "floatexp",
            Self::CpuBignum => "cpu bignum",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::View;

    fn at_mag(mag: f64) -> Viewport {
        let view = View {
            mag,
            ..View::MANDELBROT_DEFAULT
        };
        Viewport::new(view, 1920, 1080)
    }

    #[test]
    fn default_view_is_f32() {
        assert_eq!(
            PrecisionMode::recommended(&at_mag(2.0 / 3.0)),
            PrecisionMode::F32
        );
        assert_eq!(PrecisionMode::recommended(&at_mag(1e3)), PrecisionMode::F32);
    }

    #[test]
    fn deeper_views_need_perturbation() {
        assert_eq!(
            PrecisionMode::recommended(&at_mag(1e6)),
            PrecisionMode::PerturbationF32
        );
        assert_eq!(
            PrecisionMode::recommended(&at_mag(1e40)),
            PrecisionMode::PerturbationFloatExp
        );
    }

    #[test]
    fn labels_are_distinct() {
        let all = [
            PrecisionMode::F32,
            PrecisionMode::PerturbationF32,
            PrecisionMode::PerturbationFloatExp,
            PrecisionMode::CpuBignum,
        ];
        let labels: std::collections::HashSet<_> = all.iter().map(|m| m.label()).collect();
        assert_eq!(labels.len(), all.len());
    }
}
