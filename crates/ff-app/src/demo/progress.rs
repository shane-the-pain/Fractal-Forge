// SPDX-License-Identifier: GPL-3.0-or-later

//! What a Tour step waits for (its `until`), measured from the step's start.
//!
//! Two kinds of facts meet a condition:
//!
//! - **Events** the app reports where it already does things ([`Event`]): a
//!   command ran, a zoom box was applied, History was used, a bookmark was
//!   saved. They come from the command table and the canvas, never from raw
//!   keys, so a menu, a toolbar button, a modern shortcut, a Fractint key
//!   and Show me all count the same.
//! - **Changes** the player sees by watching the document from frame to
//!   frame: the magnification against the step's start, how far the view
//!   has panned, the palette, the type, the parameters.
//!
//! Conditions that describe a state (cycling is on, the image is a Julia
//! set) hold as soon as the state does, so a step the user did early passes
//! when it is reached. Conditions that describe a change count only what
//! happens after the step began.

use std::collections::HashSet;
use std::path::PathBuf;

use ff_color::Palette;
use ff_core::{BigComplex, Complex};
use ff_formats::demo::Condition;

use crate::actions::{self, Action};
use crate::document::{Document, Source};

/// Something the app did that a Tour step may wait for.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A command ran: from the menu, the toolbar, a key, or Show me.
    Action(Action),
    /// A zoom box was applied (dragged, or Fractint's keyboard box).
    ZoomBoxApplied,
    /// Undo, Redo, or a click in History.
    HistoryUsed,
    /// A bookmark was saved, to this file.
    Bookmarked(PathBuf),
}

/// What the player compares from one frame to the next.
#[derive(Clone, Debug)]
struct Frame {
    mag: f64,
    center: BigComplex,
    family: String,
    julia: bool,
    palette: Palette,
    palette_name: String,
    params: Vec<(&'static str, String)>,
}

impl Frame {
    fn of(doc: &Document) -> Self {
        Self {
            mag: doc.view.mag,
            center: doc.precise_center.clone(),
            family: family(doc),
            julia: is_julia(doc),
            palette: doc.palette.clone(),
            palette_name: doc.palette_name.clone(),
            params: ff_formats::demo::PARAM_NAMES
                .iter()
                .map(|&n| (n, param_text(doc, n)))
                .collect(),
        }
    }
}

/// The fractal type, with a Julia set and its Mandelbrot form counted as
/// one: the Julia toggle is not a type change.
fn family(doc: &Document) -> String {
    match &doc.source {
        Source::Builtin(t) => match (t.mandel_form, t.mandel) {
            (false, Some(m)) => m.to_string(),
            _ => t.name.to_string(),
        },
        Source::Formula { program, file, .. } => format!("{file}:{}", program.name),
        Source::Drawn(d) => d.title(),
    }
}

/// Whether the image is a Julia set (a built-in type with a Mandelbrot
/// form to toggle back to).
pub fn is_julia(doc: &Document) -> bool {
    doc.builtin()
        .is_some_and(|t| !t.mandel_form && t.mandel.is_some())
}

/// A parameter's value as text, for comparing (`PARAM_NAMES`).
fn param_text(doc: &Document, name: &str) -> String {
    let p = &doc.params;
    match name {
        "max_iter" => doc.base_max_iter.to_string(),
        "bailout" => format!("{:?}", p.bailout),
        _ => {
            if let Some(k) = slot(name, "p").filter(|&k| k < p.p.len()) {
                let c = p.p[k];
                format!("{:?},{:?}", c.re, c.im)
            } else if let Some(k) = slot(name, "fn").filter(|&k| k < p.fns.len()) {
                format!("{:?}", p.fns[k])
            } else {
                String::new()
            }
        }
    }
}

/// `p3` with prefix `p` is slot 2.
fn slot(name: &str, prefix: &str) -> Option<usize> {
    let n: usize = name.strip_prefix(prefix)?.parse().ok()?;
    n.checked_sub(1)
}

/// How far `a` is from `b`, in the plane.
fn distance(a: &BigComplex, b: &BigComplex) -> f64 {
    let limbs = a.frac_limbs().max(b.frac_limbs()).max(1);
    let d: Complex = a.with_frac(limbs).sub(&b.with_frac(limbs)).to_complex();
    d.norm()
}

/// A step's progress towards its `until`.
#[derive(Clone, Debug)]
pub struct Progress {
    start_mag: f64,
    last: Frame,
    /// View widths panned since the step began (moves without a zoom).
    panned: f64,
    actions: HashSet<Action>,
    zoom_box: bool,
    history: bool,
    bookmarked: bool,
    type_changed: bool,
    palette_changed: bool,
    params: HashSet<&'static str>,
}

impl Progress {
    /// Starts counting from `doc` as the step begins.
    pub fn new(doc: &Document) -> Self {
        Self {
            start_mag: doc.view.mag,
            last: Frame::of(doc),
            panned: 0.0,
            actions: HashSet::new(),
            zoom_box: false,
            history: false,
            bookmarked: false,
            type_changed: false,
            palette_changed: false,
            params: HashSet::new(),
        }
    }

    /// Notes an event.
    pub fn note(&mut self, event: &Event) {
        match event {
            Event::Action(a) => {
                self.actions.insert(*a);
            }
            Event::ZoomBoxApplied => self.zoom_box = true,
            Event::HistoryUsed => self.history = true,
            Event::Bookmarked(_) => self.bookmarked = true,
        }
    }

    /// Compares the document with the last frame. `canvas` is the canvas
    /// size in pixels (zero when unknown), for measuring pans in view
    /// widths.
    pub fn watch(&mut self, doc: &Document, canvas: [u32; 2]) {
        let now = Frame::of(doc);
        let last = &self.last;
        // A pan moves the view without zooming; a zoom about the pointer
        // moves the centre too, but is not a pan.
        let zoomed = (now.mag / last.mag - 1.0).abs() > 1e-9;
        if !zoomed {
            let moved = distance(&now.center, &last.center);
            let [w, h] = canvas;
            let width = if w > 0 && h > 0 {
                doc.view.frame_height() * f64::from(w) / f64::from(h)
            } else {
                doc.view.frame_height() * 4.0 / 3.0
            };
            if moved.is_finite() && width > 0.0 {
                self.panned += moved / width;
            }
        }
        if now.family != last.family {
            self.type_changed = true;
        }
        if now.palette != last.palette || now.palette_name != last.palette_name {
            self.palette_changed = true;
        }
        for ((name, a), (_, b)) in now.params.iter().zip(&last.params) {
            if a != b {
                self.params.insert(name);
            }
        }
        self.last = now;
    }

    /// Whether `c` holds. `cycling` says whether color cycling is on.
    /// [`Condition::Next`] never holds: only the Next button meets it.
    pub fn met(&self, c: &Condition, cycling: bool) -> bool {
        match c {
            Condition::Next => false,
            Condition::Action(name) => {
                actions::by_name(name).is_some_and(|a| self.actions.contains(&a))
            }
            Condition::Zoomed(factor) => {
                let ratio = self.last.mag / self.start_mag;
                if *factor >= 1.0 {
                    ratio >= *factor
                } else {
                    ratio <= *factor
                }
            }
            Condition::Panned(fraction) => self.panned >= *fraction,
            Condition::ZoomBoxApplied => self.zoom_box,
            Condition::JuliaToggled(Some(julia)) => self.last.julia == *julia,
            Condition::JuliaToggled(None) => self.actions.contains(&Action::JuliaToggle),
            Condition::TypeChanged => self.type_changed,
            Condition::PaletteChanged => self.palette_changed,
            Condition::Cycling(on) => cycling == *on,
            Condition::ParamChanged(name) => self.params.contains(name.as_str()),
            Condition::HistoryUsed => self.history,
            Condition::Bookmarked => self.bookmarked,
            Condition::All(list) => !list.is_empty() && list.iter().all(|c| self.met(c, cycling)),
            Condition::Any(list) => list.iter().any(|c| self.met(c, cycling)),
        }
    }

    /// View widths panned since the step began.
    #[cfg(test)]
    pub fn panned(&self) -> f64 {
        self.panned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Document {
        let mut d = Document::default();
        d.sync_precise_center();
        d
    }

    #[test]
    fn zooms_and_pans_count_from_the_steps_start() {
        let mut d = doc();
        let mut p = Progress::new(&d);
        let canvas = [1600, 1000];
        assert!(!p.met(&Condition::Zoomed(4.0), false));
        // A zoom about an off-centre point moves the centre but is no pan.
        let c = d.view.center;
        d.view.zoom_about(Complex::new(c.re + 0.5, c.im + 0.3), 5.0);
        d.sync_precise_center();
        p.watch(&d, canvas);
        assert!(p.met(&Condition::Zoomed(4.0), false));
        assert!(!p.met(&Condition::Zoomed(0.5), false));
        assert_eq!(p.panned(), 0.0);
        // Two pans of an eighth of the view's width each.
        for _ in 0..2 {
            let width = d.view.frame_height() * 1.6;
            d.view.center.re += width / 8.0;
            d.sync_precise_center();
            p.watch(&d, canvas);
        }
        assert!((p.panned() - 0.25).abs() < 1e-9, "{}", p.panned());
        assert!(p.met(&Condition::Panned(0.2), false));
        assert!(!p.met(&Condition::Panned(0.3), false));
        // Zooming out meets a factor below 1.
        let mut q = Progress::new(&d);
        d.view.mag /= 3.0;
        q.watch(&d, canvas);
        assert!(q.met(&Condition::Zoomed(0.5), false));
    }

    #[test]
    fn deep_pans_are_measured_at_full_precision() {
        let mut d = doc();
        d.view.mag = 1e30;
        d.sync_precise_center();
        let mut p = Progress::new(&d);
        // Move the full-precision centre by a third of the view's width,
        // far below what an f64 centre near -0.5 can tell apart.
        let width = d.view.frame_height() * 4.0 / 3.0;
        let limbs = d.precise_center.frac_limbs();
        let step = BigComplex::from_complex(Complex::new(width / 3.0, 0.0), limbs);
        d.precise_center = d.precise_center.add(&step);
        p.watch(&d, [0, 0]);
        assert!((p.panned() - 1.0 / 3.0).abs() < 1e-6, "{}", p.panned());
    }

    #[test]
    fn julia_toggles_are_states_and_not_type_changes() {
        let mut d = doc();
        let mut p = Progress::new(&d);
        let to_julia = Condition::JuliaToggled(Some(true));
        let to_mandel = Condition::JuliaToggled(Some(false));
        assert!(p.met(&to_mandel, false));
        assert!(!p.met(&to_julia, false));
        d.toggle_julia(Some(Complex::new(-0.75, 0.11)));
        p.watch(&d, [0, 0]);
        assert!(p.met(&to_julia, false));
        assert!(!p.met(&Condition::TypeChanged, false));
        // A different type is a type change.
        d.set_builtin(ff_formula::builtins::find("newtbasin").unwrap());
        p.watch(&d, [0, 0]);
        assert!(p.met(&Condition::TypeChanged, false));
        assert!(
            p.met(&to_mandel, false),
            "Newton basins are not a Julia set"
        );
    }

    #[test]
    fn colors_parameters_and_events() {
        let mut d = doc();
        let mut p = Progress::new(&d);
        // Cycling moves only the cycling position: not a palette change.
        d.colors.cycle += 40.0;
        p.watch(&d, [0, 0]);
        assert!(!p.met(&Condition::PaletteChanged, true));
        assert!(p.met(&Condition::Cycling(true), true));
        assert!(!p.met(&Condition::Cycling(true), false));
        super::super::scene::use_preset(&mut d, "Ice");
        d.base_max_iter = 900;
        d.params.p[0] = Complex::new(0.25, 0.0);
        p.watch(&d, [0, 0]);
        assert!(p.met(&Condition::PaletteChanged, false));
        assert!(p.met(&Condition::ParamChanged("max_iter".into()), false));
        assert!(p.met(&Condition::ParamChanged("p1".into()), false));
        assert!(!p.met(&Condition::ParamChanged("p2".into()), false));
        assert!(!p.met(&Condition::Bookmarked, false));
        for e in [
            Event::Action(Action::Undo),
            Event::ZoomBoxApplied,
            Event::HistoryUsed,
            Event::Bookmarked(PathBuf::from("b.png")),
        ] {
            p.note(&e);
        }
        assert!(p.met(&Condition::Action("Undo".into()), false));
        assert!(!p.met(&Condition::Action("Redo".into()), false));
        assert!(p.met(&Condition::ZoomBoxApplied, false));
        assert!(p.met(&Condition::HistoryUsed, false));
        assert!(p.met(&Condition::Bookmarked, false));
        let both = Condition::All(vec![Condition::PaletteChanged, Condition::Cycling(true)]);
        assert!(!p.met(&both, false));
        assert!(p.met(&both, true));
        assert!(p.met(
            &Condition::Any(vec![Condition::Next, Condition::HistoryUsed]),
            false
        ));
        assert!(!p.met(&Condition::Next, true));
        assert!(!p.met(&Condition::All(Vec::new()), true));
    }
}
