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

/// Largest magnification a view may zoom in to: pixel steps are `f64`, so
/// they must stay well inside its range (centres keep any precision; see
/// [`crate::BigComplex`]).
pub const MAX_MAG: f64 = 1e300;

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
        let new_mag = (self.mag * factor).clamp(MIN_MAG, MAX_MAG);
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

    /// The pixel mapping the iterate passes use for this viewport.
    pub fn pixel_map(&self) -> PixelMap {
        let step = self.pixel_step();
        PixelMap {
            size: [self.width, self.height],
            center: self.view.center,
            step_x: Complex::new(step, 0.0),
            step_y: Complex::new(0.0, step),
        }
    }
}

/// A location as Fractint writes it: `center-mag` with its optional terms, or
/// `corners` with an optional third corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Location {
    /// `center-mag=x/y/mag[/xmag[/rotation[/skew]]]`.
    CenterMag {
        /// The image centre.
        center: Complex,
        /// `2 / height` of the reference frame.
        mag: f64,
        /// X magnification factor (1 for square pixels).
        xmag: f64,
        /// Rotation in degrees.
        rotation: f64,
        /// Skew in degrees.
        skew: f64,
    },
    /// `corners=xmin/xmax/ymin/ymax[/x3rd/y3rd]`.
    Corners {
        /// `[xmin, xmax, ymin, ymax]`.
        corners: [f64; 4],
        /// The bottom-left corner, when the frame is rotated or skewed.
        third: Option<[f64; 2]>,
    },
}

impl Location {
    /// A plain view: no stretch, rotation or skew.
    pub fn from_view(view: View) -> Self {
        Location::CenterMag {
            center: view.center,
            mag: view.mag,
            xmag: 1.0,
            rotation: 0.0,
            skew: 0.0,
        }
    }

    /// The pixel mapping for an image of `size` pixels.
    pub fn pixel_map(&self, size: [u32; 2]) -> PixelMap {
        match *self {
            Location::CenterMag {
                center,
                mag,
                xmag,
                rotation,
                skew,
            } => PixelMap::from_center_mag(size, center, mag, xmag, rotation, skew),
            Location::Corners { corners, third } => PixelMap::from_corners(size, corners, third),
        }
    }

    /// The nearest plain view (centre and magnification only), for code that
    /// does not handle stretch, rotation or skew yet.
    pub fn view(&self) -> View {
        match *self {
            Location::CenterMag { center, mag, .. } => View {
                center,
                mag: mag.abs().clamp(MIN_MAG, MAX_MAG),
            },
            Location::Corners { corners, .. } => {
                let [xmin, xmax, ymin, ymax] = corners;
                let h = (ymax - ymin).abs();
                View {
                    center: Complex::new((xmin + xmax) * 0.5, (ymin + ymax) * 0.5),
                    mag: if h > 0.0 {
                        (2.0 / h).clamp(MIN_MAG, MAX_MAG)
                    } else {
                        1.0
                    },
                }
            }
        }
    }

    /// Whether the frame is stretched, rotated or skewed, which [`Self::view`]
    /// drops.
    pub fn is_plain(&self) -> bool {
        match *self {
            Location::CenterMag {
                xmag,
                rotation,
                skew,
                ..
            } => (xmag == 1.0 || xmag == 0.0) && rotation == 0.0 && skew == 0.0,
            Location::Corners { corners, third } => {
                let [xmin, xmax, ymin, ymax] = corners;
                let square =
                    ((xmax - xmin) * 0.75 - (ymax - ymin)).abs() <= 1e-9 * (ymax - ymin).abs();
                square && third.is_none_or(|t| t == [xmin, ymin])
            }
        }
    }

    /// `(mag, xmag)` and `(rotation, skew)` for the predefined variables
    /// `magxmag` and `rotskew`.
    pub fn mag_terms(&self) -> ([f64; 2], [f64; 2]) {
        match *self {
            Location::CenterMag {
                mag,
                xmag,
                rotation,
                skew,
                ..
            } => (
                [mag, if xmag == 0.0 { 1.0 } else { xmag }],
                [rotation, skew],
            ),
            Location::Corners { .. } => ([self.view().mag, 1.0], [0.0, 0.0]),
        }
    }
}

/// Where pixel centres land in the complex plane: an affine map, so it also
/// covers Fractint's rotation, skew and x magnification factor.
///
/// Pixel `(col, row)` has its centre `px = col + 0.5 - width / 2` pixels right of
/// the image centre and `py = height / 2 - (row + 0.5)` pixels above it, and maps
/// to `center + px * step_x + py * step_y`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelMap {
    /// Image size in pixels.
    pub size: [u32; 2],
    /// Complex point at the middle of the image.
    pub center: Complex,
    /// Complex step for one pixel to the right.
    pub step_x: Complex,
    /// Complex step for one pixel up.
    pub step_y: Complex,
}

impl PixelMap {
    /// The smaller of the two pixel spacings (for tolerances in pixels).
    pub fn pixel_step(&self) -> f64 {
        let len = |c: Complex| c.re.hypot(c.im);
        len(self.step_x).min(len(self.step_y))
    }

    /// The complex point at continuous pixel position `(x, y)` (origin at the
    /// top-left corner, y down; pixel centres at `+0.5`).
    pub fn to_complex(&self, x: f64, y: f64) -> Complex {
        let px = x - f64::from(self.size[0]) * 0.5;
        let py = f64::from(self.size[1]) * 0.5 - y;
        self.center + self.step_x.scale(px) + self.step_y.scale(py)
    }

    /// The centre of pixel `(col, row)` computed in `f32` exactly as the GPU does.
    pub fn pixel_f32(&self, col: u32, row: u32) -> [f32; 2] {
        let [c, sx, sy] = self.f32_terms();
        let half = [self.size[0] as f32 * 0.5, self.size[1] as f32 * 0.5];
        let px = col as f32 + 0.5 - half[0];
        let py = half[1] - (row as f32 + 0.5);
        [
            c[0] + px * sx[0] + py * sy[0],
            c[1] + px * sx[1] + py * sy[1],
        ]
    }

    /// The map of the `width`×`height` part of this image whose top-left pixel
    /// is `(x0, y0)`: pixel `(c, r)` of the part is pixel `(x0 + c, y0 + r)` of
    /// the whole. Large exports render in such tiles.
    pub fn sub_map(&self, x0: u32, y0: u32, width: u32, height: u32) -> PixelMap {
        PixelMap {
            size: [width, height],
            center: self.to_complex(
                f64::from(x0) + f64::from(width) * 0.5,
                f64::from(y0) + f64::from(height) * 0.5,
            ),
            step_x: self.step_x,
            step_y: self.step_y,
        }
    }

    /// The same pixels with a margin of `margin` pixels added on every side:
    /// the same centre and steps, so pixel `(c, r)` of this map is pixel
    /// `(c + margin, r + margin)` of the larger one, computed in `f32` to the
    /// same value (the canvas renders ahead of a pan this way).
    pub fn expanded(&self, margin: u32) -> PixelMap {
        PixelMap {
            size: [self.size[0] + 2 * margin, self.size[1] + 2 * margin],
            ..*self
        }
    }

    /// The same view at a different image size: the same centre, scaled so the
    /// picture covers the same part of the plane (by height, as [`Viewport`]
    /// fits its frame).
    pub fn resized(&self, size: [u32; 2]) -> PixelMap {
        let scale = f64::from(self.size[1].max(1)) / f64::from(size[1].max(1));
        PixelMap {
            size,
            center: self.center,
            step_x: self.step_x.scale(scale),
            step_y: self.step_y.scale(scale),
        }
    }

    /// `center`, `step_x` and `step_y` rounded to `f32`, as uploaded to the GPU.
    pub fn f32_terms(&self) -> [[f32; 2]; 3] {
        let f = |c: Complex| [c.re as f32, c.im as f32];
        [f(self.center), f(self.step_x), f(self.step_y)]
    }

    /// The map for Fractint's `center-mag=x/y/mag/xmag/rotation/skew`: `mag` is
    /// `2 / height` of the reference frame, an `xmag` of 2 shows half the width
    /// (0 means 1), and `rotation` and `skew` are in degrees. The frame's corners
    /// follow Fractint's `cvtcorners`; the frame is then fitted into the image
    /// like [`Viewport`] fits its 4:3 frame.
    pub fn from_center_mag(
        size: [u32; 2],
        center: Complex,
        mag: f64,
        xmag: f64,
        rotation: f64,
        skew: f64,
    ) -> PixelMap {
        let xmag = if xmag == 0.0 { 1.0 } else { xmag };
        let h = 1.0 / mag;
        let w = h / (0.75 * xmag);
        let t = skew.to_radians().tan();
        let (sin, cos) = rotation.to_radians().sin_cos();
        let rot = |x: f64, y: f64| Complex::new(x * cos + y * sin, -x * sin + y * cos);
        let top_left = rot(-w + h * t, h);
        let bottom_right = rot(w - h * t, -h);
        let bottom_left = rot(-w - h * t, -h);
        Self::fit(
            size,
            center,
            bottom_right - bottom_left,
            top_left - bottom_left,
        )
    }

    /// The map for Fractint's `corners=xmin/xmax/ymin/ymax[/x3rd/y3rd]`, where
    /// `(x3rd, y3rd)` is the bottom-left corner (default `(xmin, ymin)`).
    pub fn from_corners(size: [u32; 2], corners: [f64; 4], third: Option<[f64; 2]>) -> PixelMap {
        let [xmin, xmax, ymin, ymax] = corners;
        let [x3, y3] = third.unwrap_or([xmin, ymin]);
        let center = Complex::new((xmin + xmax) * 0.5, (ymin + ymax) * 0.5);
        let bottom_left = Complex::new(x3, y3);
        Self::fit(
            size,
            center,
            Complex::new(xmax, ymin) - bottom_left,
            Complex::new(xmin, ymax) - bottom_left,
        )
    }

    /// Fits a frame, given by the vectors along its bottom edge (left to right)
    /// and its left edge (bottom to top), into the image so that the frame's 4:3
    /// reference rectangle is fully visible.
    fn fit(size: [u32; 2], center: Complex, across: Complex, up: Complex) -> PixelMap {
        let (w, h) = (f64::from(size[0].max(1)), f64::from(size[1].max(1)));
        let frame_px_h = if w / h >= REFERENCE_ASPECT {
            h
        } else {
            w / REFERENCE_ASPECT
        };
        PixelMap {
            size,
            center,
            step_x: across.scale(1.0 / (frame_px_h * REFERENCE_ASPECT)),
            step_y: up.scale(1.0 / frame_px_h),
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn expanded_maps_keep_every_pixel() {
        let map =
            PixelMap::from_center_mag([301, 200], Complex::new(-0.75, 0.1), 3.0, 1.0, 20.0, 0.0);
        let big = map.expanded(37);
        assert_eq!(big.size, [375, 274]);
        for (c, r) in [(0, 0), (300, 199), (150, 17)] {
            assert_eq!(map.pixel_f32(c, r), big.pixel_f32(c + 37, r + 37));
        }
    }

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
        view.zoom_about(Complex::ZERO, 1e200);
        view.zoom_about(Complex::ZERO, 1e200);
        assert_eq!(view.mag, MAX_MAG);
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
    fn pixel_map_matches_viewport() {
        let vp = Viewport::new(
            View {
                center: Complex::new(-0.75, 0.1),
                mag: 3.0,
            },
            1280,
            720,
        );
        let map = vp.pixel_map();
        let from_cm = PixelMap::from_center_mag([1280, 720], vp.view.center, 3.0, 1.0, 0.0, 0.0);
        for &(x, y) in &[(0.0, 0.0), (640.5, 100.25), (1280.0, 720.0)] {
            let a = vp.pixel_to_complex(x, y);
            for b in [map.to_complex(x, y), from_cm.to_complex(x, y)] {
                assert!(
                    close(a.re, b.re, 1e-12) && close(a.im, b.im, 1e-12),
                    "{a:?} {b:?}"
                );
            }
        }
        let tall = Viewport::new(View::MANDELBROT_DEFAULT, 300, 900);
        let tall_cm =
            PixelMap::from_center_mag([300, 900], tall.view.center, 2.0 / 3.0, 0.0, 0.0, 0.0);
        assert!(close(tall.pixel_step(), tall_cm.step_x.re, 1e-12));
        assert!(close(tall.pixel_step(), tall_cm.step_y.im, 1e-12));
    }

    #[test]
    fn pixel_map_f32_matches_the_m0_mapping() {
        let vp = Viewport::new(View::MANDELBROT_DEFAULT, 320, 240);
        let map = vp.pixel_map();
        let step = vp.pixel_step() as f32;
        for &(x, y) in &[(0, 0), (17, 200), (319, 239)] {
            let half = [160.0f32, 120.0f32];
            let px = x as f32 + 0.5 - half[0];
            let py = half[1] - (y as f32 + 0.5);
            let want = [-0.5f32 + px * step, py * step];
            assert_eq!(map.pixel_f32(x, y), want);
        }
    }

    #[test]
    fn corners_and_center_mag_agree() {
        // Fractint's default Mandelbrot corners, on a 4:3 image.
        let a = PixelMap::from_corners([640, 480], [-2.5, 1.5, -1.5, 1.5], None);
        let b = PixelMap::from_center_mag(
            [640, 480],
            Complex::new(-0.5, 0.0),
            2.0 / 3.0,
            1.0,
            0.0,
            0.0,
        );
        for (p, q) in [
            (a.step_x, b.step_x),
            (a.step_y, b.step_y),
            (a.center, b.center),
        ] {
            assert!(
                close(p.re, q.re, 1e-12) && close(p.im, q.im, 1e-12),
                "{p:?} {q:?}"
            );
        }
        let tl = a.to_complex(0.0, 0.0);
        assert!(close(tl.re, -2.5, 1e-12) && close(tl.im, 1.5, 1e-12));
    }

    #[test]
    fn sub_maps_and_resized_maps_cover_the_same_plane() {
        let map =
            PixelMap::from_center_mag([640, 480], Complex::new(-0.75, 0.1), 3.0, 1.0, 30.0, 10.0);
        let part = map.sub_map(130, 47, 200, 101);
        for (c, r) in [(0, 0), (199, 100), (57, 33)] {
            let a = part.to_complex(f64::from(c) + 0.5, f64::from(r) + 0.5);
            let b = map.to_complex(f64::from(130 + c) + 0.5, f64::from(47 + r) + 0.5);
            assert!((a - b).norm() < 1e-14, "{a:?} vs {b:?}");
        }
        let big = map.resized([1280, 960]);
        let a = big.to_complex(0.0, 0.0);
        let b = map.to_complex(0.0, 0.0);
        assert!((a - b).norm() < 1e-14);
        assert!((big.pixel_step() * 2.0 - map.pixel_step()).abs() < 1e-15);
    }

    #[test]
    fn rotation_skew_and_xmag() {
        let size = [400, 300];
        // Rotating by 90 degrees turns the image's x axis onto Fractint's -y.
        let r = PixelMap::from_center_mag(size, Complex::ZERO, 1.0, 1.0, 90.0, 0.0);
        assert!(close(r.step_x.re, 0.0, 1e-12) && r.step_x.im < 0.0, "{r:?}");
        assert!(close(r.step_y.re, r.step_x.im.abs(), 1e-12), "{r:?}");
        // xmag = 2 halves the visible width.
        let x2 = PixelMap::from_center_mag(size, Complex::ZERO, 1.0, 2.0, 0.0, 0.0);
        let x1 = PixelMap::from_center_mag(size, Complex::ZERO, 1.0, 1.0, 0.0, 0.0);
        assert!(close(x2.step_x.re * 2.0, x1.step_x.re, 1e-12));
        assert!(close(x2.step_y.im, x1.step_y.im, 1e-12));
        // A 45 degree skew tilts the y axis by one x step per y step; the
        // centre and the bottom row's middle stay put.
        let s = PixelMap::from_center_mag(size, Complex::ZERO, 1.0, 1.0, 0.0, 45.0);
        assert!(close(s.step_y.re, s.step_y.im, 1e-12), "{s:?}");
        assert_eq!(s.to_complex(200.0, 150.0), Complex::ZERO);
        // Same as corners with a third corner.
        let tl = s.to_complex(0.0, 0.0);
        let br = s.to_complex(400.0, 300.0);
        let bl = s.to_complex(0.0, 300.0);
        let c = PixelMap::from_corners(size, [tl.re, br.re, br.im, tl.im], Some([bl.re, bl.im]));
        for (p, q) in [
            (c.step_x, s.step_x),
            (c.step_y, s.step_y),
            (c.center, s.center),
        ] {
            assert!(
                close(p.re, q.re, 1e-9) && close(p.im, q.im, 1e-9),
                "{p:?} {q:?}"
            );
        }
    }

    #[test]
    fn locations_map_and_simplify() {
        let cm = Location::from_view(View::MANDELBROT_DEFAULT);
        assert!(cm.is_plain());
        assert_eq!(cm.view(), View::MANDELBROT_DEFAULT);
        let corners = Location::Corners {
            corners: [-2.5, 1.5, -1.5, 1.5],
            third: None,
        };
        assert!(corners.is_plain());
        let v = corners.view();
        assert!(close(v.mag, 2.0 / 3.0, 1e-12) && close(v.center.re, -0.5, 1e-12));
        let a = cm.pixel_map([640, 480]);
        let b = corners.pixel_map([640, 480]);
        assert!(close(a.step_x.re, b.step_x.re, 1e-12) && close(a.step_y.im, b.step_y.im, 1e-12));
        let rotated = Location::CenterMag {
            center: Complex::ZERO,
            mag: 1.0,
            xmag: 1.0,
            rotation: 30.0,
            skew: 0.0,
        };
        assert!(!rotated.is_plain());
        assert_eq!(rotated.mag_terms(), ([1.0, 1.0], [30.0, 0.0]));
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
