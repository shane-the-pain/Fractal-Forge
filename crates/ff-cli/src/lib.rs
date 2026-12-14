// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Headless rendering for tests, benchmarks and batch use.
//!
//! [`HeadlessRenderer`] drives the same iterate and color passes as the GUI on a
//! device without a window. [`compare`] scores two images for golden-image tests,
//! [`cpu`] renders the same images on the CPU as an oracle, and [`movie`]
//! renders zoom and color cycling movies. [`learn`] checks the learning content
//! and renders the Field guide's "Try it" views.

pub mod compare;
pub mod cpu;
pub mod demo;
mod headless;
pub mod learn;
pub mod movie;

pub use headless::{
    BenchResult, CycleBenchResult, DeepBenchResult, DeepPlan, Fractal, HeadlessRenderer, ParOrigin,
    ProgressiveBenchResult, RenderRequest, Stats, DRAWN_BATCH_UNITS, FRAME_BUDGET_MS,
    MAX_CORRECTIONS,
};

/// Writes `img` as a PNG at `path`. With `par` (the `.par` text and the
/// palette), the parameters go into text chunks (see [`ff_formats::png_meta`]).
pub fn write_png(
    img: &image::RgbaImage,
    path: &std::path::Path,
    par: Option<(&str, &ff_color::Palette)>,
) -> Result<(), String> {
    let chunks = match par {
        Some((text, palette)) => {
            ff_formats::png_meta::par_chunks(text, palette.resized(256).colors())
        }
        None => vec![("Software", ff_formats::png_meta::software())],
    };
    let texts: Vec<(&str, &str)> = chunks.iter().map(|(k, t)| (*k, t.as_str())).collect();
    let bytes = ff_formats::png_meta::encode_png(img.width(), img.height(), img.as_raw(), &texts)?;
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Parses `center-mag` like [`parse_center_mag`], and also returns the
/// centre as written when it has more digits than an `f64` holds.
pub fn parse_center_mag_text(s: &str) -> Result<(ff_core::Location, Option<[String; 2]>), String> {
    let location = parse_center_mag(s)?;
    let parts: Vec<&str> = s.split('/').map(str::trim).collect();
    let digits = ff_formats::par::significant_digits;
    let deep = digits(parts[0]) > 17 || digits(parts[1]) > 17;
    Ok((
        location,
        deep.then(|| [parts[0].to_string(), parts[1].to_string()]),
    ))
}

/// Parses Fractint's `center-mag` value `x/y/mag[/xmag[/rotation[/skew]]]`.
pub fn parse_center_mag(s: &str) -> Result<ff_core::Location, String> {
    let parts: Vec<&str> = s.split('/').map(str::trim).collect();
    if !(3..=6).contains(&parts.len()) {
        return Err(format!(
            "expected x/y/mag[/xmag[/rotation[/skew]]], got `{s}`"
        ));
    }
    let num = |v: &str| {
        v.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("`{v}` is not a number"))
    };
    let values = parts
        .iter()
        .map(|p| num(p))
        .collect::<Result<Vec<f64>, String>>()?;
    let mag = values[2];
    if mag <= 0.0 {
        return Err(format!("magnification must be positive, got {mag}"));
    }
    let get = |i: usize, d: f64| values.get(i).copied().unwrap_or(d);
    Ok(ff_core::Location::CenterMag {
        center: ff_core::Complex::new(values[0], values[1]),
        mag,
        xmag: get(3, 1.0),
        rotation: get(4, 0.0),
        skew: get(5, 0.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::Location;

    #[test]
    fn parses_center_mag() {
        let Location::CenterMag { center, mag, .. } = parse_center_mag("-0.5/0/0.6666667").unwrap()
        else {
            panic!("center-mag expected")
        };
        assert_eq!(center, ff_core::Complex::new(-0.5, 0.0));
        assert!((mag - 0.6666667).abs() < 1e-12);
        assert!(parse_center_mag("1/2").is_err());
        assert!(parse_center_mag("a/0/1").is_err());
        assert!(parse_center_mag("0/0/0").is_err());
        assert!(parse_center_mag("0/0/inf").is_err());
        let Location::CenterMag {
            xmag,
            rotation,
            skew,
            ..
        } = parse_center_mag("0/0/1/2/30/5").unwrap()
        else {
            panic!("center-mag expected")
        };
        assert_eq!((xmag, rotation, skew), (2.0, 30.0, 5.0));
    }
}
