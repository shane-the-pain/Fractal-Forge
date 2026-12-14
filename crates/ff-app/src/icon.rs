// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The app icon: the whole Mandelbrot set on a midnight-blue tile.
//!
//! It is drawn on the CPU from the formula, so no image file is committed and
//! every size is sharp. The app sets it as the window and Dock icon at start,
//! and `ff-cli icon --full-bleed` writes the square, unmasked version for the
//! macOS `.icns` (`packaging/macos/build-dmg.sh`).
//!
//! The layout follows the macOS icon grid: on a 1024 px canvas the tile is a
//! rounded square (a superellipse, close to Apple's continuous corners)
//! 824 px wide, centered, with a soft shadow below it in the margin.

use eframe::egui;

/// The tile's width as a share of the canvas (824 of 1024 on Apple's grid).
const TILE: f64 = 824.0 / 1024.0;
/// The superellipse exponent: 5 is close to the macOS squircle.
const ROUNDNESS: f64 = 5.0;
/// The view: center and width in the complex plane, across the whole canvas.
const CENTER: (f64, f64) = (-0.68, 0.0);
const WIDTH: f64 = 3.45;
const MAX_ITER: u32 = 300;
/// Color of the set itself.
const INSIDE: [f64; 3] = [4.0, 4.0, 14.0];
/// Outside colors, by log of the smooth escape count: deep blue far away,
/// bright blue, then gold and white right at the boundary.
const RAMP: [(f64, [f64; 3]); 6] = [
    (0.00, [8.0, 14.0, 48.0]),
    (0.35, [20.0, 60.0, 150.0]),
    (0.55, [90.0, 170.0, 240.0]),
    (0.70, [255.0, 230.0, 160.0]),
    (0.85, [255.0, 140.0, 40.0]),
    (1.00, [255.0, 255.0, 255.0]),
];

/// Renders the icon as straight (not premultiplied) RGBA, `size` × `size`.
pub fn render_rgba(size: u32) -> Vec<u8> {
    // 3 × 3 samples per pixel keep the thin filaments and the tile edge smooth.
    const SS: u32 = 3;
    let n = f64::from(size);
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let mut rgb = [0.0; 3];
            let mut cover = 0.0;
            for sy in 0..SS {
                for sx in 0..SS {
                    // Canvas coordinates from -1 to 1, y pointing down.
                    let u =
                        ((f64::from(px) + (f64::from(sx) + 0.5) / f64::from(SS)) / n) * 2.0 - 1.0;
                    let v =
                        ((f64::from(py) + (f64::from(sy) + 0.5) / f64::from(SS)) / n) * 2.0 - 1.0;
                    if superellipse(u, v) <= 1.0 {
                        let c = shade(CENTER.0 + u * WIDTH / 2.0, CENTER.1 - v * WIDTH / 2.0);
                        for (acc, ch) in rgb.iter_mut().zip(c) {
                            *acc += ch;
                        }
                        cover += 1.0;
                    }
                }
            }
            let samples = f64::from(SS * SS);
            let tile = cover / samples;
            // The shadow: a soft copy of the tile, shifted down, under it.
            let (u, v) = (
                (f64::from(px) + 0.5) / n * 2.0 - 1.0,
                (f64::from(py) + 0.5) / n * 2.0 - 1.0,
            );
            let d = superellipse(u, v - 0.025);
            let shadow = 0.4 * smoothstep(1.12, 0.92, d);
            let alpha = tile + shadow * (1.0 - tile);
            let color = if cover > 0.0 {
                // Straight alpha: the tile's color, with the dark shadow
                // only mixed in at its antialiased edge.
                rgb.map(|c| c / cover * tile / alpha.max(1e-9))
            } else {
                [0.0; 3]
            };
            out.extend(color.map(|c| c.round().clamp(0.0, 255.0) as u8));
            out.push((alpha * 255.0).round().clamp(0.0, 255.0) as u8);
        }
    }
    out
}

/// Renders only the tile's artwork as an opaque square, edge to edge, with
/// no rounded corners, margin or shadow: what a macOS bundle's `.icns`
/// needs. macOS 26 masks a full-bleed square to its own icon shape itself,
/// but shrinks anything with a transparent margin into a grey frame.
pub fn render_full_bleed_rgba(size: u32) -> Vec<u8> {
    const SS: u32 = 3;
    let n = f64::from(size);
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let mut rgb = [0.0; 3];
            for sy in 0..SS {
                for sx in 0..SS {
                    // The square spans the tile's width, so the set sits
                    // in it exactly as it does on the rounded tile.
                    let u = (((f64::from(px) + (f64::from(sx) + 0.5) / f64::from(SS)) / n) * 2.0
                        - 1.0)
                        * TILE;
                    let v = (((f64::from(py) + (f64::from(sy) + 0.5) / f64::from(SS)) / n) * 2.0
                        - 1.0)
                        * TILE;
                    let c = shade(CENTER.0 + u * WIDTH / 2.0, CENTER.1 - v * WIDTH / 2.0);
                    for (acc, ch) in rgb.iter_mut().zip(c) {
                        *acc += ch;
                    }
                }
            }
            let samples = f64::from(SS * SS);
            out.extend(rgb.map(|c| (c / samples).round().clamp(0.0, 255.0) as u8));
            out.push(255);
        }
    }
    out
}

/// The icon as egui window icon data, for `ViewportBuilder::with_icon`.
pub fn icon_data(size: u32) -> egui::IconData {
    egui::IconData {
        rgba: render_rgba(size),
        width: size,
        height: size,
    }
}

/// Below 1 inside the tile, 1 on its edge.
fn superellipse(u: f64, v: f64) -> f64 {
    (u.abs() / TILE).powf(ROUNDNESS) + (v.abs() / TILE).powf(ROUNDNESS)
}

/// 0 at `edge0`, 1 at `edge1`, smooth in between (either order).
fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The color of the point `cr + ci·i`.
fn shade(cr: f64, ci: f64) -> [f64; 3] {
    match escape(cr, ci) {
        None => INSIDE,
        Some(mu) => ramp((1.0 + mu.max(0.0)).ln() / f64::from(MAX_ITER).ln()),
    }
}

/// The smooth escape count, or `None` inside the set.
fn escape(cr: f64, ci: f64) -> Option<f64> {
    // Skip the main cardioid and the period-2 bulb, where most of the
    // interior is: they never escape.
    let q = (cr - 0.25).powi(2) + ci * ci;
    if q * (q + (cr - 0.25)) <= 0.25 * ci * ci || (cr + 1.0).powi(2) + ci * ci <= 0.0625 {
        return None;
    }
    let (mut zr, mut zi) = (0.0_f64, 0.0_f64);
    for i in 0..MAX_ITER {
        let (zr2, zi2) = (zr * zr, zi * zi);
        if zr2 + zi2 > 256.0 {
            let modulus = (zr2 + zi2).sqrt();
            return Some(f64::from(i) + 1.0 - modulus.ln().log2());
        }
        zi = 2.0 * zr * zi + ci;
        zr = zr2 - zi2 + cr;
    }
    None
}

/// Looks `t` (0 to 1) up in [`RAMP`].
fn ramp(t: f64) -> [f64; 3] {
    let t = t.clamp(0.0, 1.0);
    for pair in RAMP.windows(2) {
        let ((p0, c0), (p1, c1)) = (pair[0], pair[1]);
        if t <= p1 {
            let f = (t - p0) / (p1 - p0);
            return [0, 1, 2].map(|k| c0[k] + (c1[k] - c0[k]) * f);
        }
    }
    RAMP[RAMP.len() - 1].1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(rgba: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    }

    #[test]
    fn has_the_requested_size() {
        for size in [16, 32, 64] {
            assert_eq!(render_rgba(size).len(), (size * size * 4) as usize);
        }
    }

    #[test]
    fn corners_are_transparent_and_the_tile_is_opaque() {
        let size = 64;
        let rgba = render_rgba(size);
        assert_eq!(pixel(&rgba, size, 0, 0)[3], 0);
        assert_eq!(pixel(&rgba, size, size - 1, 0)[3], 0);
        // The top middle of the tile: opaque deep blue background.
        let top = pixel(&rgba, size, size / 2, size / 8);
        assert_eq!(top[3], 255);
        assert!(top[2] > top[0] && top[2] > top[1], "{top:?} is not blue");
    }

    #[test]
    fn the_main_cardioid_is_dark() {
        let size = 64;
        let rgba = render_rgba(size);
        // c = 0 sits right of center: x = (0 - CENTER.0) / WIDTH · size + size / 2.
        let x = ((0.0 - CENTER.0) / WIDTH * f64::from(size) + f64::from(size) / 2.0) as u32;
        let p = pixel(&rgba, size, x, size / 2);
        assert_eq!(p, [4, 4, 14, 255]);
    }

    #[test]
    fn full_bleed_is_opaque_to_the_corners() {
        let size = 32;
        let rgba = render_full_bleed_rgba(size);
        assert_eq!(rgba.len(), (size * size * 4) as usize);
        assert!(rgba.chunks(4).all(|p| p[3] == 255));
        let corner = pixel(&rgba, size, 0, 0);
        assert!(
            corner[2] > corner[0],
            "{corner:?} is not the blue background"
        );
    }

    #[test]
    fn the_shadow_is_below_the_tile_not_above() {
        let size = 128;
        let rgba = render_rgba(size);
        // The tile spans rows 12.5 to 115.5: look one pixel past each edge.
        let above = pixel(&rgba, size, size / 2, 11)[3];
        let below = pixel(&rgba, size, size / 2, size - 12)[3];
        assert!(below > above, "shadow alpha below {below}, above {above}");
    }
}
