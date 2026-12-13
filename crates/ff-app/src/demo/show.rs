// SPDX-License-Identifier: GPL-3.0-or-later

//! Show me: a Tour step does its own task for the user, slowly enough to
//! follow. The items of a step's `show_me` run one after another, each over
//! its `seconds`: camera moves glide, a zoom box is drawn before it is
//! applied, a parameter is scrubbed, and commands go through the app's own
//! command table, so they count exactly as if the user had used them.
//!
//! Show me turns things on, never off: a command whose toggle is already on
//! is skipped (the app checks), so pressing Show me after doing half the
//! step still finishes it.

use ff_core::ir::Func;
use ff_core::movie::ZoomPath;
use ff_core::Complex;
use ff_formats::demo::{smoothstep, Camera, SceneLibrary, ShowMe};

use super::progress::{Event, Progress};
use super::scene::{scene_doc, use_preset};
use super::timeline::camera_path;
use super::Host;
use crate::actions::{self, Action};
use crate::document::Document;
use crate::navigate::LocalFrame;

/// A command Show me asks the app to run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    /// The command.
    pub action: Action,
    /// The point of the plane it acts at (the Julia toggle's cursor).
    pub at: Option<Complex>,
}

/// A Show me being played.
#[derive(Clone, Debug)]
pub struct ShowRun {
    items: Vec<ShowMe>,
    index: usize,
    /// Seconds into the current item.
    t: f64,
    /// Whether the current item has started.
    begun: bool,
    camera: Option<(ZoomPath, f64)>,
    set_from: f64,
    /// Where Show me "points", in the plane: the Julia preview and the
    /// Julia toggle use it instead of the mouse.
    pub pointer: Option<Complex>,
    /// An anchor to point at instead of the step's.
    pub highlight: Option<String>,
    /// The zoom box being drawn, in fractions of the canvas (left, top,
    /// right, bottom).
    pub zoom_box: Option<[f64; 4]>,
}

impl ShowRun {
    /// Plays `items` from the first.
    pub fn new(items: &[ShowMe]) -> Self {
        Self {
            items: items.to_vec(),
            index: 0,
            t: 0.0,
            begun: false,
            camera: None,
            set_from: 0.0,
            pointer: None,
            highlight: None,
            zoom_box: None,
        }
    }

    /// Whether every item has played.
    pub fn done(&self) -> bool {
        self.index >= self.items.len()
    }

    /// Plays on by `dt` seconds, changing `host` as the items say. Returns
    /// the commands for the app to run, in order.
    pub fn tick(
        &mut self,
        dt: f64,
        host: &mut Host,
        scenes: &SceneLibrary,
        progress: &mut Progress,
    ) -> Vec<Request> {
        let mut out = Vec::new();
        let mut left = dt.max(0.0);
        while let Some(item) = self.items.get(self.index).cloned() {
            if !self.begun {
                self.begin(&item, host, scenes, &mut out);
                self.begun = true;
            }
            let seconds = item.seconds().max(0.0);
            let take = (seconds - self.t).clamp(0.0, left);
            self.t += take;
            left -= take;
            let u = if seconds > 0.0 { self.t / seconds } else { 1.0 };
            self.during(&item, u.min(1.0), host);
            if self.t + 1e-9 < seconds {
                break;
            }
            self.end(&item, host, progress);
            self.index += 1;
            self.t = 0.0;
            self.begun = false;
        }
        if self.done() {
            self.pointer = None;
            self.highlight = None;
            self.zoom_box = None;
        }
        out
    }

    fn begin(
        &mut self,
        item: &ShowMe,
        host: &mut Host,
        scenes: &SceneLibrary,
        out: &mut Vec<Request>,
    ) {
        match item {
            ShowMe::Camera(c) => {
                let c = Camera {
                    ease: Some(c.ease.unwrap_or(0.25)),
                    ..c.clone()
                };
                self.camera = match camera_path(&c, host.doc, scenes, item.seconds()) {
                    Ok(path) => Some(path),
                    Err(e) => {
                        log::warn!("show me: {e}");
                        None
                    }
                };
            }
            ShowMe::Action { name, at } => {
                if let Some(action) = actions::by_name(&name.name) {
                    let at = at.map(|[x, y]| Complex::new(x, y));
                    if at.is_some() {
                        self.pointer = at;
                    }
                    out.push(Request {
                        action,
                        at: at.or(self.pointer),
                    });
                }
            }
            ShowMe::ZoomBox { rect, .. } => {
                let [l, t, ..] = *rect;
                self.zoom_box = Some([l, t, l, t]);
            }
            ShowMe::Set { target, from, .. } => {
                self.set_from = from.unwrap_or_else(|| param_value(host.doc, target));
            }
            ShowMe::Palette(name) => {
                use_preset(host.doc, name);
            }
            ShowMe::Load(scene) => match scene_doc(scenes, &scene.name) {
                Ok(mut doc) => {
                    keep_colors(&mut doc, host.doc);
                    *host.doc = doc;
                }
                Err(e) => log::warn!("show me: {e}"),
            },
            ShowMe::PreviewAt([x, y]) => {
                *host.julia_preview = true;
                self.pointer = Some(Complex::new(*x, *y));
            }
            ShowMe::Highlight(anchor) => self.highlight = Some(anchor.name.clone()),
            ShowMe::Wait(_) => {}
        }
    }

    fn during(&mut self, item: &ShowMe, u: f64, host: &mut Host) {
        match item {
            ShowMe::Camera(_) => {
                if let Some((path, _)) = &self.camera {
                    let shot = path.at(u);
                    host.doc.view = shot.view();
                    host.doc.precise_center = shot.center;
                    host.doc.frame_terms[1] = shot.rotation;
                }
            }
            ShowMe::ZoomBox { rect, .. } => {
                let [l, t, r, b] = *rect;
                let e = smoothstep(u);
                self.zoom_box = Some([l, t, l + (r - l) * e, t + (b - t) * e]);
            }
            ShowMe::Set { target, to, .. } => {
                let v = self.set_from + (to - self.set_from) * smoothstep(u);
                set_param(host.doc, target, v);
            }
            _ => {}
        }
    }

    fn end(&mut self, item: &ShowMe, host: &mut Host, progress: &mut Progress) {
        match item {
            ShowMe::Camera(_) => self.camera = None,
            ShowMe::ZoomBox { rect, .. } => {
                apply_zoom_box(host.doc, host.view.size, *rect);
                progress.note(&Event::ZoomBoxApplied);
                self.zoom_box = None;
            }
            ShowMe::Highlight(_) => self.highlight = None,
            _ => {}
        }
    }
}

/// Zooms `doc` so that `rect` (fractions of a canvas of `size` pixels)
/// fills the canvas, as a dragged zoom box does.
pub fn apply_zoom_box(doc: &mut Document, size: [u32; 2], rect: [f64; 4]) {
    let size = if size[0] > 0 && size[1] > 0 {
        size
    } else {
        [1200, 900]
    };
    let (w, h) = (f64::from(size[0]), f64::from(size[1]));
    let [l, t, r, b] = rect;
    doc.sync_precise_center();
    let mut frame = LocalFrame::new(size, doc.view.mag, doc.frame_terms);
    frame.zoom_to_box([l * w, t * h, r * w, b * h], true);
    doc.move_view(frame.offset, frame.mag);
}

/// Carries the user's colors over to `doc`. Show me's `load` changes where
/// the user is, not how it looks: the type you switch to yourself keeps your
/// colors, so the one Show me opens does too.
fn keep_colors(doc: &mut Document, from: &Document) {
    doc.colors = from.colors;
    doc.palette = from.palette.clone();
    doc.palette_name = from.palette_name.clone();
    doc.gradient = from.gradient.clone();
    doc.palette_map = from.palette_map.clone();
}

/// The value of parameter `name` (`PARAM_NAMES`) that Show me can scrub.
fn param_value(doc: &Document, name: &str) -> f64 {
    match name {
        "max_iter" => f64::from(doc.base_max_iter),
        "bailout" => doc.params.bailout,
        _ => {
            if let Some(k) = index(name, "p").filter(|&k| k < doc.params.p.len()) {
                doc.params.p[k].re
            } else if let Some(k) = index(name, "fn").filter(|&k| k < doc.params.fns.len()) {
                let f = doc.params.fns[k];
                Func::FN_CHOICES
                    .iter()
                    .position(|c| *c == f)
                    .map_or(0.0, |i| i as f64)
            } else {
                0.0
            }
        }
    }
}

/// Sets parameter `name` (`PARAM_NAMES`) to `v`: the iteration limit and
/// bailout as numbers, `p1`..`p5` on the real axis, `fn1`..`fn4` by their
/// place in the function list.
fn set_param(doc: &mut Document, name: &str, v: f64) {
    if !v.is_finite() {
        return;
    }
    match name {
        "max_iter" => {
            let n = v.round().clamp(1.0, 1e9) as u32;
            doc.base_max_iter = n;
            doc.params.max_iter = n;
        }
        "bailout" => doc.params.bailout = v.max(0.0),
        _ => {
            if let Some(k) = index(name, "p").filter(|&k| k < doc.params.p.len()) {
                doc.params.p[k].re = v;
            } else if let Some(k) = index(name, "fn").filter(|&k| k < doc.params.fns.len()) {
                let i = (v.round().max(0.0) as usize).min(Func::FN_CHOICES.len() - 1);
                doc.params.fns[k] = Func::FN_CHOICES[i];
            }
        }
    }
}

/// `p3` with prefix `p` is slot 2.
fn index(name: &str, prefix: &str) -> Option<usize> {
    let n: usize = name.strip_prefix(prefix)?.parse().ok()?;
    n.checked_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameters_scrub_by_name() {
        let mut d = Document::default();
        set_param(&mut d, "max_iter", 1999.6);
        assert_eq!((d.base_max_iter, d.params.max_iter), (2000, 2000));
        assert_eq!(param_value(&d, "max_iter"), 2000.0);
        set_param(&mut d, "p2", 0.5);
        assert_eq!(d.params.p[1].re, 0.5);
        set_param(&mut d, "fn1", 1.0);
        assert_eq!(d.params.fns[0], Func::FN_CHOICES[1]);
        assert_eq!(param_value(&d, "fn1"), 1.0);
        set_param(&mut d, "bailout", 16.0);
        assert_eq!(param_value(&d, "bailout"), 16.0);
        set_param(&mut d, "max_iter", f64::NAN);
        assert_eq!(d.base_max_iter, 2000);
    }

    #[test]
    fn a_zoom_box_zooms_into_its_part_of_the_canvas() {
        let mut d = Document::default();
        d.sync_precise_center();
        let before = d.view;
        // The right half's middle, a quarter of the width: 4x.
        apply_zoom_box(&mut d, [800, 600], [0.625, 0.375, 0.875, 0.625]);
        assert!((d.view.mag / before.mag - 4.0).abs() < 1e-9);
        assert!(d.view.center.re > before.center.re);
        assert!((d.view.center.im - before.center.im).abs() < 1e-12);
    }
}
