// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Headless rendering for tests, benchmarks and batch use.
//!
//! [`HeadlessRenderer`] drives the same iterate and color passes as the GUI on a
//! device without a window. [`compare`] scores two images for golden-image tests,
//! and [`cpu`] renders the same images on the CPU as an oracle.

pub mod compare;
pub mod cpu;
mod headless;

pub use headless::{BenchResult, HeadlessRenderer, RenderRequest, Stats};

/// Parses Fractint's `center-mag` value `x/y/mag` (extra fields such as
/// xmagfactor/rotation/skew are not supported yet and are rejected).
pub fn parse_center_mag(s: &str) -> Result<ff_core::View, String> {
    let parts: Vec<&str> = s.split('/').map(str::trim).collect();
    let [x, y, mag] = parts.as_slice() else {
        return Err(format!("expected x/y/mag, got `{s}`"));
    };
    let num = |v: &str| {
        v.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("`{v}` is not a number"))
    };
    let mag = num(mag)?;
    if mag <= 0.0 {
        return Err(format!("magnification must be positive, got {mag}"));
    }
    Ok(ff_core::View {
        center: ff_core::Complex::new(num(x)?, num(y)?),
        mag,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_center_mag() {
        let v = parse_center_mag("-0.5/0/0.6666667").unwrap();
        assert_eq!(v.center, ff_core::Complex::new(-0.5, 0.0));
        assert!((v.mag - 0.6666667).abs() < 1e-12);
        assert!(parse_center_mag("1/2").is_err());
        assert!(parse_center_mag("a/0/1").is_err());
        assert!(parse_center_mag("0/0/0").is_err());
        assert!(parse_center_mag("0/0/inf").is_err());
    }
}
