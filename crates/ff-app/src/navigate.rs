// SPDX-License-Identifier: GPL-3.0-or-later

//! Moving around the plane: pan and zoom in screen pixels for any frame
//! (rotated, skewed or stretched), the mouse tools, and Fractint's
//! keyboard zoom box.

use ff_core::view::{MAX_MAG, MIN_MAG};
use ff_core::{Complex, Location, PixelMap};

/// What a left-drag or left-click on the canvas does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tool {
    /// Drag a box to zoom into it.
    #[default]
    Box,
    /// Click to zoom in 2×, Option/Alt-click to zoom out.
    Click,
    /// Drag to move the image.
    Pan,
    /// Click to pin the point probe: the point's orbit, step by step.
    Probe,
}

impl Tool {
    /// Name for menus and the status bar.
    pub fn label(self) -> &'static str {
        match self {
            Tool::Box => "Zoom box",
            Tool::Click => "Click zoom",
            Tool::Pan => "Pan",
            Tool::Probe => "Probe",
        }
    }
}

/// The view around the document's centre in `f64`: input moves the
/// `offset` from that centre and the magnification, and the document then
/// adds the offset to its full-precision centre, so even a pan of 1e-300
/// is a plain `f64` here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalFrame {
    /// Canvas size in physical pixels.
    pub size: [u32; 2],
    /// Magnification.
    pub mag: f64,
    /// x magnification factor, rotation and skew (degrees), as in `center-mag`.
    pub terms: [f64; 3],
    /// Where the view's centre has moved, relative to the document's centre.
    pub offset: Complex,
}

impl LocalFrame {
    /// A frame centred on the document's centre.
    pub fn new(size: [u32; 2], mag: f64, terms: [f64; 3]) -> Self {
        Self {
            size: [size[0].max(1), size[1].max(1)],
            mag,
            terms,
            offset: Complex::ZERO,
        }
    }

    /// The pixel map of the frame now (relative to the document's centre).
    pub fn map(&self) -> PixelMap {
        let [xmag, rotation, skew] = self.terms;
        Location::CenterMag {
            center: self.offset,
            mag: self.mag,
            xmag,
            rotation,
            skew,
        }
        .pixel_map(self.size)
    }

    /// The point at continuous pixel position `(x, y)`, relative to the
    /// document's centre.
    pub fn point(&self, x: f64, y: f64) -> Complex {
        self.map().to_complex(x, y)
    }

    /// Moves the image by `(dx, dy)` pixels, as when dragging it.
    pub fn pan(&mut self, dx: f64, dy: f64) {
        let m = self.map();
        self.offset = self.offset - m.step_x.scale(dx) + m.step_y.scale(dy);
    }

    /// Zooms by `factor` (above 1 zooms in), keeping the point under pixel
    /// position `(x, y)` where it is.
    pub fn zoom_at(&mut self, x: f64, y: f64, factor: f64) {
        if !(factor.is_finite() && factor > 0.0) {
            return;
        }
        let new_mag = (self.mag * factor).clamp(MIN_MAG, MAX_MAG);
        let applied = new_mag / self.mag;
        let p = self.point(x, y);
        self.offset = p + (self.offset - p).scale(1.0 / applied);
        self.mag = new_mag;
    }

    /// Zooms so that the pixel rectangle `rect` (`[x0, y0, x1, y1]`) fills the
    /// canvas (`zoom_in`), or so that the whole canvas shrinks into it.
    pub fn zoom_to_box(&mut self, rect: [f64; 4], zoom_in: bool) {
        let [x0, y0, x1, y1] = rect;
        let (bw, bh) = ((x1 - x0).abs().max(1.0), (y1 - y0).abs().max(1.0));
        let (w, h) = (f64::from(self.size[0]), f64::from(self.size[1]));
        let k = (w / bw).min(h / bh);
        if !(k.is_finite() && k > 0.0) {
            return;
        }
        let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        if zoom_in {
            self.offset = self.point(cx, cy);
            self.mag = (self.mag * k).clamp(MIN_MAG, MAX_MAG);
        } else {
            // The old centre lands at the box's centre.
            let m = self.map();
            let shift = m.step_x.scale(cx - w * 0.5) + m.step_y.scale(h * 0.5 - cy);
            self.offset = self.offset - shift.scale(k);
            self.mag = (self.mag / k).clamp(MIN_MAG, MAX_MAG);
        }
    }
}

/// The pixel position of `z` in `map` (inverse of [`PixelMap::to_complex`]).
pub fn to_pixel(map: &PixelMap, z: Complex) -> Option<(f64, f64)> {
    let (sx, sy) = (map.step_x, map.step_y);
    let det = sx.re * sy.im - sx.im * sy.re;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let d = z - map.center;
    let px = (d.re * sy.im - d.im * sy.re) / det;
    let py = (sx.re * d.im - sx.im * d.re) / det;
    Some((
        px + f64::from(map.size[0]) * 0.5,
        f64::from(map.size[1]) * 0.5 - py,
    ))
}

/// Fractint's keyboard zoom box: PgUp shows it and shrinks it, PgDn grows
/// it (away at full size), arrows move it, Enter zooms in, Ctrl+Enter zooms
/// out, Esc cancels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomBox {
    /// Centre in pixels.
    pub center: (f64, f64),
    /// Size as a fraction of the canvas (both ways).
    pub scale: f64,
}

/// Each PgUp/PgDn changes the box by this factor.
pub const ZOOM_BOX_STEP: f64 = 0.8;

impl ZoomBox {
    /// A box at the middle of a canvas of `size`, one step smaller than it.
    pub fn new(size: [u32; 2]) -> Self {
        Self {
            center: (f64::from(size[0]) * 0.5, f64::from(size[1]) * 0.5),
            scale: ZOOM_BOX_STEP,
        }
    }

    /// The box as `[x0, y0, x1, y1]` in pixels.
    pub fn rect(&self, size: [u32; 2]) -> [f64; 4] {
        let (w, h) = (
            f64::from(size[0]) * self.scale,
            f64::from(size[1]) * self.scale,
        );
        let (cx, cy) = self.center;
        [cx - w * 0.5, cy - h * 0.5, cx + w * 0.5, cy + h * 0.5]
    }

    /// Smaller (PgUp).
    pub fn shrink(&mut self) {
        self.scale = (self.scale * ZOOM_BOX_STEP).max(0.002);
    }

    /// Larger (PgDn); `false` once it is the whole canvas, when it goes away.
    pub fn grow(&mut self) -> bool {
        self.scale /= ZOOM_BOX_STEP;
        self.scale < 0.999
    }

    /// Moves the box by a tenth of its size per step.
    pub fn nudge(&mut self, size: [u32; 2], dx: f64, dy: f64) {
        let step = f64::from(size[0].min(size[1])) * self.scale * 0.1;
        self.center.0 = (self.center.0 + dx * step).clamp(0.0, f64::from(size[0]));
        self.center.1 = (self.center.1 + dy * step).clamp(0.0, f64::from(size[1]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Complex, b: Complex) -> bool {
        (a - b).norm() <= 1e-12 * (1.0 + a.norm().max(b.norm()))
    }

    #[test]
    fn panning_moves_the_point_under_the_pointer_with_it() {
        for terms in [[1.0, 0.0, 0.0], [1.0, 30.0, 0.0], [2.0, -45.0, 20.0]] {
            let mut f = LocalFrame::new([800, 600], 4.0, terms);
            let before = f.point(100.0, 200.0);
            f.pan(37.0, -12.0);
            let after = f.point(137.0, 188.0);
            assert!(close(before, after), "{terms:?}: {before:?} vs {after:?}");
        }
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        for terms in [[1.0, 0.0, 0.0], [1.0, 60.0, 10.0]] {
            let mut f = LocalFrame::new([640, 480], 1.0, terms);
            let before = f.point(500.0, 100.0);
            f.zoom_at(500.0, 100.0, 3.0);
            assert!((f.mag - 3.0).abs() < 1e-12);
            assert!(close(before, f.point(500.0, 100.0)));
            f.zoom_at(500.0, 100.0, 1.0 / 3.0);
            assert!(close(f.offset, Complex::ZERO));
        }
    }

    #[test]
    fn a_plain_frame_matches_the_viewport() {
        let f = LocalFrame::new([800, 500], 2.0, [1.0, 0.0, 0.0]);
        let vp = ff_core::Viewport::new(
            ff_core::View {
                center: Complex::ZERO,
                mag: 2.0,
            },
            800,
            500,
        );
        assert!(close(
            f.point(13.0, 470.0),
            vp.pixel_to_complex(13.0, 470.0)
        ));
    }

    #[test]
    fn boxes_zoom_in_and_out() {
        let mut f = LocalFrame::new([800, 600], 1.0, [1.0, 20.0, 0.0]);
        let target = f.point(300.0, 200.0);
        f.zoom_to_box([200.0, 125.0, 400.0, 275.0], true);
        assert!((f.mag - 4.0).abs() < 1e-12);
        assert!(close(f.offset, target));
        // Zooming out with the same box puts the old view back.
        let mut g = f;
        g.zoom_to_box([200.0, 125.0, 400.0, 275.0], false);
        assert!((g.mag - 1.0).abs() < 1e-12);
        // The old centre is now at the box's centre.
        assert!(close(g.point(300.0, 200.0), f.offset));
    }

    #[test]
    fn pixels_map_back_and_forth() {
        let f = LocalFrame::new([640, 480], 5.0, [1.5, 33.0, 12.0]);
        let m = f.map();
        let z = m.to_complex(123.25, 400.5);
        let (x, y) = to_pixel(&m, z).unwrap();
        assert!((x - 123.25).abs() < 1e-9 && (y - 400.5).abs() < 1e-9);
    }

    #[test]
    fn the_keyboard_box_shrinks_grows_and_goes_away() {
        let size = [800, 600];
        let mut b = ZoomBox::new(size);
        b.shrink();
        assert!((b.scale - 0.64).abs() < 1e-12);
        assert!(b.grow());
        assert!(!b.grow());
        let mut b = ZoomBox::new(size);
        b.nudge(size, 1.0, 0.0);
        assert!(b.center.0 > 400.0);
        let r = b.rect(size);
        assert!((r[2] - r[0] - 640.0 * 1.0).abs() < 1e-9);
    }
}
