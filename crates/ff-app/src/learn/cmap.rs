// SPDX-License-Identifier: GPL-3.0-or-later

//! "Where c lives": beside a Julia set, a small picture of its Mandelbrot
//! set with `c` marked. Dragging the marker (or clicking the map) moves `c`,
//! and the Julia set follows: the most direct way to see that every point
//! of the Mandelbrot set has a Julia set of its own.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use eframe::egui_wgpu;
use ff_core::explain::complex_text;
#[cfg(test)]
use ff_core::Complex;
use ff_core::Location;

use crate::demo::anchors;
use crate::document::{Document, PLAIN_TERMS};
use crate::navigate::to_pixel;
use crate::preview::JuliaPreview;

/// The map's size in pixels (sharp at 192 points on a Retina display).
const MAP_PIXELS: u32 = 384;

/// Iterations for the map: enough for the set's shape, quick to draw.
const MAP_MAX_ITER: u32 = 250;

/// The Mandelbrot-form document for the map beside `doc`, if `doc` is a
/// Julia form whose partner is a Mandelbrot form: the partner's whole set,
/// framed square, with the same palette and the other parameters kept.
pub fn map_doc(doc: &Document) -> Option<Document> {
    let t = doc.builtin()?;
    let partner = doc.counterpart()?;
    if t.mandel_form || !partner.mandel_form {
        return None;
    }
    let mut m = doc.clone();
    m.origin = None;
    m.toggle_julia(None);
    let mut view = Location::Corners {
        corners: partner.corners,
        third: None,
    }
    .view();
    // The 4:3 frame's height becomes the square's width.
    view.mag *= 4.0 / 3.0;
    m.view = view;
    m.frame_terms = PLAIN_TERMS;
    m.auto_max_iter = false;
    m.base_max_iter = MAP_MAX_ITER;
    m.precision = None;
    m.sync_precise_center();
    Some(m)
}

/// The map's renderer.
pub struct CMap {
    preview: JuliaPreview,
}

impl std::fmt::Debug for CMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CMap").finish_non_exhaustive()
    }
}

impl CMap {
    /// The map's GPU passes and texture.
    pub fn new(render_state: &egui_wgpu::RenderState) -> Self {
        Self {
            preview: JuliaPreview::with_size(render_state, MAP_PIXELS),
        }
    }

    /// The map, `side` points square, with `c` (`doc.params.p[0]`) marked.
    /// Returns whether `c` was moved.
    pub fn ui(&mut self, ui: &mut egui::Ui, doc: &mut Document, side: f32) -> bool {
        let Some(m) = map_doc(doc) else {
            return false;
        };
        let texture = self.preview.update(&m);
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
        anchors::record(ui.ctx(), "explain:map", rect);
        let px = f64::from(self.preview.size());
        let map = m.location().pixel_map([self.preview.size(); 2]);
        let scale = f64::from(side) / px;
        let painter = ui.painter_at(rect);
        painter.image(
            texture,
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        let mut moved = false;
        if response.dragged() || response.clicked() {
            if let Some(p) = response.interact_pointer_pos() {
                let p = rect.clamp(p);
                let x = f64::from(p.x - rect.min.x) / scale;
                let y = f64::from(p.y - rect.min.y) / scale;
                let c = map.to_complex(x, y);
                if c != doc.params.p[0] {
                    doc.params.p[0] = c;
                    moved = true;
                }
            }
        }
        let c = doc.params.p[0];
        if let Some((x, y)) = to_pixel(&map, c) {
            let at = Pos2::new(
                rect.min.x + (x * scale) as f32,
                rect.min.y + (y * scale) as f32,
            );
            let inside = rect.shrink(1.0).contains(at);
            let at = rect.shrink(5.0).clamp(at);
            painter.circle_stroke(at, 6.0, Stroke::new(3.5, Color32::from_black_alpha(170)));
            painter.circle_stroke(at, 6.0, Stroke::new(1.8, Color32::WHITE));
            if inside {
                painter.circle_filled(at, 1.8, Color32::WHITE);
            }
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        ui.label(
            egui::RichText::new(format!("c = {}", complex_text(c)))
                .monospace()
                .small(),
        );
        ui.label(
            egui::RichText::new("Drag the ring to move c: the Julia set follows.")
                .small()
                .weak(),
        );
        moved
    }
}

/// `c` moved to the point of the map at fractions `(u, v)` of its side, as
/// a drag there would (tests).
#[cfg(test)]
pub fn point_on_map(doc: &Document, u: f64, v: f64) -> Option<Complex> {
    let m = map_doc(doc)?;
    let map = m.location().pixel_map([MAP_PIXELS; 2]);
    let px = f64::from(MAP_PIXELS);
    Some(map.to_complex(u * px, v * px))
}
