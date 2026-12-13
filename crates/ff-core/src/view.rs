// SPDX-License-Identifier: GPL-3.0-or-later

//! The view model: where the camera looks and how pixels map to the complex plane.
//!
//! Locations use Fractint's `center-mag` convention so `.par` files carry over
//! unchanged later: `mag` is `2 / height` of the reference frame, and the reference
//! frame has Fractint's default 4:3 shape. The default Mandelbrot view, corners
//! `-2.5..1.5 × -1.5..1.5`, is therefore `center-mag=-0.5/0/0.6666667`.
//!
//! The reference frame always stays fully visible: a canvas wider than 4:3 shows
//! extra width, and a taller one shows extra height.

use crate::Complex;

/// Width / height of Fractint's reference frame.
pub const REFERENCE_ASPECT: f64 = 4.0 / 3.0;

/// Smallest magnification a view may zoom out to.
pub const MIN_MAG: f64 = 1e-3;

/// Default base for [`View::auto_max_iter`]: max iterations at the default view.
pub const DEFAULT_MAX_ITER: u32 = 500;

/// A location in the complex plane, independent of canvas size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Point at the middle of the canvas.
    pub center: Complex,
    /// Fractint magnification: `2 / height` of the 4:3 reference frame.
    pub mag: f64,
}

impl View {
    /// Fractint's default Mandelbrot location, `center-mag=-0.5/0/0.6666667`.
    pub const MANDELBROT_DEFAULT: Self = Self {
        center: Complex::new(-0.5, 0.0),
        mag: 2.0 / 3.0,
    };

    /// Height of the reference frame in complex units.
    pub fn frame_height(&self) -> f64 {
        2.0 / self.mag
    }

    /// `log10(mag)`, for display as `10^n`.
    pub fn mag_exponent(&self) -> f64 {
        self.mag.log10()
    }

    /// Zooms by `factor` (above 1 zooms in) while keeping `anchor` fixed on screen.
    pub fn zoom_about(&mut self, anchor: Complex, factor: f64) {
        if !(factor.is_finite() && factor > 0.0) {
            return;
        }
        let new_mag = (self.mag * factor).max(MIN_MAG);
        let applied = new_mag / self.mag;
        self.center = anchor + (self.center - anchor).scale(1.0 / applied);
        self.mag = new_mag;
    }

    /// Max iterations scaled with depth: `base` at the default view, rising by half of
    /// `base` for every factor of ten of magnification beyond it.
    pub fn auto_max_iter(&self, base: u32) -> u32 {
        let depth = (self.mag / Self::MANDELBROT_DEFAULT.mag).log10().max(0.0);
        let scaled = f64::from(base) * (1.0 + 0.5 * depth);
        scaled.round().clamp(1.0, 10_000_000.0) as u32
    }
}

impl Default for View {
    fn default() -> Self {
        Self::MANDELBROT_DEFAULT
    }
}

/// A [`View`] on a canvas of a given pixel size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// The location shown.
    pub view: View,
    /// Canvas width in physical pixels.
    pub width: u32,
    /// Canvas height in physical pixels.
    pub height: u32,
}

impl Viewport {
    /// Creates a viewport. Zero sizes are bumped to one pixel.
    pub fn new(view: View, width: u32, height: u32) -> Self {
        Self {
            view,
            width: width.max(1),
            height: height.max(1),
        }
    }

    /// Size of one pixel in complex units (pixels are square).
    pub fn pixel_step(&self) -> f64 {
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        let frame_h = self.view.frame_height();
        if w / h >= REFERENCE_ASPECT {
            frame_h / h
        } else {
            frame_h * REFERENCE_ASPECT / w
        }
    }

    /// Maps a continuous pixel position (origin at the top-left corner, y down; the
    /// centre of pixel `(i, j)` is `(i + 0.5, j + 0.5)`) to the complex plane (y up).
    pub fn pixel_to_complex(&self, x: f64, y: f64) -> Complex {
        let step = self.pixel_step();
        let dx = x - f64::from(self.width) * 0.5;
        let dy = f64::from(self.height) * 0.5 - y;
        self.view.center + Complex::new(dx * step, dy * step)
    }

    /// Inverse of [`Self::pixel_to_complex`].
    pub fn complex_to_pixel(&self, c: Complex) -> (f64, f64) {
        let step = self.pixel_step();
        let d = c - self.view.center;
        (
            d.re / step + f64::from(self.width) * 0.5,
            f64::from(self.height) * 0.5 - d.im / step,
        )
    }

    /// Moves the image by `(dx, dy)` pixels, as when dragging it with the mouse.
    pub fn pan_pixels(&mut self, dx: f64, dy: f64) {
        let step = self.pixel_step();
        self.view.center = self.view.center + Complex::new(-dx * step, dy * step);
    }

    /// Zooms by `factor` keeping the point under pixel position `(x, y)` fixed.
    pub fn zoom_at_pixel(&mut self, x: f64, y: f64, factor: f64) {
        let anchor = self.pixel_to_complex(x, y);
        self.view.zoom_about(anchor, factor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol * a.abs().max(b.abs()).max(1.0)
    }

    #[test]
    fn default_view_shows_fractint_corners_on_4_3() {
        let vp = Viewport::new(View::MANDELBROT_DEFAULT, 640, 480);
        let tl = vp.pixel_to_complex(0.0, 0.0);
        let br = vp.pixel_to_complex(640.0, 480.0);
        assert!(
            close(tl.re, -2.5, 1e-12) && close(tl.im, 1.5, 1e-12),
            "{tl:?}"
        );
        assert!(
            close(br.re, 1.5, 1e-12) && close(br.im, -1.5, 1e-12),
            "{br:?}"
        );
    }

    #[test]
    fn wide_canvas_keeps_height_tall_canvas_keeps_width() {
        let wide = Viewport::new(View::MANDELBROT_DEFAULT, 1920, 1080);
        assert!(close(wide.pixel_step() * 1080.0, 3.0, 1e-12));
        let tall = Viewport::new(View::MANDELBROT_DEFAULT, 600, 1000);
        assert!(close(tall.pixel_step() * 600.0, 4.0, 1e-12));
    }

    #[test]
    fn pixel_mapping_round_trips() {
        let vp = Viewport::new(
            View {
                center: Complex::new(-0.743643, 0.131825),
                mag: 2500.0,
            },
            1280,
            720,
        );
        for &(x, y) in &[(0.0, 0.0), (17.5, 400.25), (1280.0, 720.0)] {
            let (x2, y2) = vp.complex_to_pixel(vp.pixel_to_complex(x, y));
            assert!(
                close(x, x2, 1e-9) && close(y, y2, 1e-9),
                "{x},{y} -> {x2},{y2}"
            );
        }
    }

    #[test]
    fn zoom_keeps_anchor_fixed() {
        let mut vp = Viewport::new(View::MANDELBROT_DEFAULT, 800, 600);
        let (x, y) = (123.0, 456.0);
        let before = vp.pixel_to_complex(x, y);
        vp.zoom_at_pixel(x, y, 3.7);
        let after = vp.pixel_to_complex(x, y);
        assert!(close(vp.view.mag, 2.0 / 3.0 * 3.7, 1e-12));
        assert!(close(before.re, after.re, 1e-12) && close(before.im, after.im, 1e-12));
    }

    #[test]
    fn zoom_out_is_clamped() {
        let mut view = View::MANDELBROT_DEFAULT;
        view.zoom_about(Complex::ZERO, 1e-9);
        assert_eq!(view.mag, MIN_MAG);
        view.zoom_about(Complex::ZERO, f64::NAN);
        assert_eq!(view.mag, MIN_MAG);
    }

    #[test]
    fn pan_moves_content_with_the_pointer() {
        let mut vp = Viewport::new(View::MANDELBROT_DEFAULT, 800, 600);
        let probe = Complex::new(0.25, 0.5);
        let (x0, y0) = vp.complex_to_pixel(probe);
        vp.pan_pixels(40.0, -25.0);
        let (x1, y1) = vp.complex_to_pixel(probe);
        assert!(close(x1 - x0, 40.0, 1e-9) && close(y1 - y0, -25.0, 1e-9));
    }

    #[test]
    fn auto_max_iter_scales_with_depth() {
        let mut view = View::MANDELBROT_DEFAULT;
        assert_eq!(view.auto_max_iter(500), 500);
        view.mag *= 1e4;
        assert_eq!(view.auto_max_iter(500), 1500);
        view.mag = 0.01;
        assert_eq!(view.auto_max_iter(500), 500);
    }
}
