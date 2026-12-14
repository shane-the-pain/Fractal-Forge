// SPDX-License-Identifier: GPL-3.0-or-later

//! Where an image made for one view lands in another, at any depth: the
//! centres are compared at full precision and everything else is in pixels.
//! Used to slide the image on screen as the view pans, to scale the last
//! image as a stand-in while a zoom renders, and to tell when a new view is
//! the old one moved by whole pixels (docs/specs/smooth-navigation.md).

use ff_core::bigfix::BigComplex;
use ff_core::{Complex, PixelMap};

/// An image's view: its centre at full precision, and its pixel grid (size
/// and steps; the map's own centre is not used).
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub center: BigComplex,
    pub map: PixelMap,
}

/// Steps per pixel in units of `unit`.
fn unit_steps(map: &PixelMap, unit: f64) -> (Complex, Complex) {
    (map.step_x.scale(1.0 / unit), map.step_y.scale(1.0 / unit))
}

/// The length of one pixel of `map` (its x step).
fn unit_of(map: &PixelMap) -> Option<f64> {
    let u = map.step_x.re.hypot(map.step_x.im);
    (u.is_finite() && u > 0.0).then_some(u)
}

/// `a - b` in units of `unit`, as an `f64` complex number.
fn delta(a: &BigComplex, b: &BigComplex, unit: f64) -> Complex {
    let frac = a.frac_limbs().max(b.frac_limbs());
    a.with_frac(frac)
        .sub(&b.with_frac(frac))
        .to_fe()
        .scale(1.0 / unit)
        .to_complex()
}

/// Solves `sx·x + sy·y = v` for real `x` and `y`.
fn solve(sx: Complex, sy: Complex, v: Complex) -> Option<(f64, f64)> {
    let det = sx.re * sy.im - sx.im * sy.re;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    Some((
        (v.re * sy.im - v.im * sy.re) / det,
        (sx.re * v.im - sx.im * v.re) / det,
    ))
}

/// Where `src`'s whole image lands in `dst`'s pixels, as
/// `[x0, y0, x1, y1]`, when both grids are the same way up (only scaled
/// and moved); `None` if `src` is rotated or skewed against `dst`.
pub fn place(src: &Place, dst: &Place) -> Option<[f64; 4]> {
    let unit = unit_of(&dst.map)?;
    let (dx, dy) = unit_steps(&dst.map, unit);
    let (sx, sy) = unit_steps(&src.map, unit);
    let offset = delta(&src.center, &dst.center, unit);
    let [sw, sh] = src.map.size.map(f64::from);
    let [dw, dh] = dst.map.size.map(f64::from);
    // Pixel (x, y) of src, in dst's pixels.
    let to_dst = |x: f64, y: f64| -> Option<(f64, f64)> {
        let v = offset + sx.scale(x - sw * 0.5) + sy.scale(sh * 0.5 - y);
        let (px, py) = solve(dx, dy, v)?;
        Some((px + dw * 0.5, dh * 0.5 - py))
    };
    let (x0, y0) = to_dst(0.0, 0.0)?;
    let (x1, y1) = to_dst(sw, sh)?;
    let (xr, yr) = to_dst(sw, 0.0)?;
    // The top edge must stay level and the corners in order.
    let tolerance = 1e-6 * (1.0 + (x1 - x0).abs() + (y1 - y0).abs());
    if (yr - y0).abs() > tolerance || (xr - x1).abs() > tolerance || x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some([x0, y0, x1, y1])
}

/// If `new` shows the same pixel grid as `old` moved by whole pixels,
/// the move `d`: pixel `(x, y)` of `new` is pixel `(x - d[0], y - d[1])` of
/// `old`. `None` for any other change, or a move too large to keep any
/// pixel.
pub fn pixel_shift(old: &Place, new: &Place) -> Option<[i32; 2]> {
    if old.map.size != new.map.size {
        return None;
    }
    let same = |a: Complex, b: Complex| (a - b).norm() <= 1e-9 * a.norm().max(b.norm());
    if !same(old.map.step_x, new.map.step_x) || !same(old.map.step_y, new.map.step_y) {
        return None;
    }
    let unit = unit_of(&new.map)?;
    let (sx, sy) = unit_steps(&new.map, unit);
    // new.center = old.center - step_x·dx + step_y·dy
    let v = delta(&new.center, &old.center, unit);
    let (x, y) = solve(sx.scale(-1.0), sy, v)?;
    let (rx, ry) = (x.round(), y.round());
    if (x - rx).abs() > 1e-3 || (y - ry).abs() > 1e-3 {
        return None;
    }
    let [w, h] = new.map.size;
    if rx.abs() >= f64::from(w) || ry.abs() >= f64::from(h) {
        return None;
    }
    Some([rx as i32, ry as i32])
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::FeComplex;

    fn place_at(center: BigComplex, size: [u32; 2], mag: f64, rotation: f64) -> Place {
        Place {
            map: PixelMap::from_center_mag(size, Complex::ZERO, mag, 1.0, rotation, 0.0),
            center,
        }
    }

    fn moved(p: &Place, dx: f64, dy: f64) -> Place {
        let m = p.map;
        let offset = m.step_y.scale(dy) - m.step_x.scale(dx);
        Place {
            center: p.center.offset(FeComplex::from_complex(offset)),
            map: m,
        }
    }

    #[test]
    fn whole_pixel_pans_are_found_at_any_depth() {
        for (mag, limbs) in [(1.0, 2), (1e40, 4), (1e200, 14)] {
            for rotation in [0.0, 30.0] {
                let c = BigComplex::from_complex(Complex::new(-0.75, 0.1), limbs);
                let a = place_at(c, [200, 150], mag, rotation);
                let b = moved(&a, 17.0, -5.0);
                assert_eq!(pixel_shift(&a, &b), Some([17, -5]), "{mag} {rotation}");
                assert_eq!(pixel_shift(&a, &a), Some([0, 0]));
                // Not whole pixels, too far, or a zoom: no shift.
                assert_eq!(pixel_shift(&a, &moved(&a, 3.5, 0.0)), None);
                assert_eq!(pixel_shift(&a, &moved(&a, 250.0, 0.0)), None);
                let zoomed = place_at(a.center.clone(), [200, 150], mag * 2.0, rotation);
                assert_eq!(pixel_shift(&a, &zoomed), None);
            }
        }
    }

    #[test]
    fn a_zoomed_image_lands_scaled_about_the_zoom_point() {
        let c = BigComplex::from_complex(Complex::new(0.3, -0.2), 4);
        let old = place_at(c.clone(), [100, 80], 1e30, 0.0);
        // Same centre, twice the magnification: the old image covers twice
        // the canvas, centred.
        let new = place_at(c, [100, 80], 2e30, 0.0);
        let [x0, y0, x1, y1] = place(&old, &new).unwrap();
        let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
        assert!(close(x0, -50.0) && close(x1, 150.0), "{x0} {x1}");
        assert!(close(y0, -40.0) && close(y1, 120.0), "{y0} {y1}");
        // A pan slides it by the same number of pixels.
        let panned = moved(&old, 7.0, 3.0);
        let [x0, y0, x1, y1] = place(&old, &panned).unwrap();
        assert!(close(x0, 7.0) && close(y0, 3.0) && close(x1, 107.0) && close(y1, 83.0));
        // A rotated view gets no placement.
        let turned = place_at(old.center.clone(), [100, 80], 1e30, 10.0);
        assert!(place(&old, &turned).is_none());
        // A rotated pair, the same way up as each other, does.
        let a = place_at(old.center.clone(), [100, 80], 1e30, 10.0);
        assert!(place(&a, &moved(&a, 4.0, 0.0)).is_some());
    }

    #[test]
    fn a_larger_image_with_a_margin_lands_around_the_canvas() {
        let c = BigComplex::from_complex(Complex::new(-1.0, 0.0), 2);
        let canvas = place_at(c, [100, 80], 3.0, 0.0);
        let target = Place {
            center: canvas.center.clone(),
            map: canvas.map.expanded(16),
        };
        let r = place(&target, &canvas).unwrap();
        let want = [-16.0, -16.0, 116.0, 96.0];
        assert!(
            r.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9),
            "{r:?}"
        );
    }
}
