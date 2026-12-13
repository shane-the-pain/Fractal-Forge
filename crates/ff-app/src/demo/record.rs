// SPDX-License-Identifier: GPL-3.0-or-later

//! Recording a demo (M7d): what the user does becomes a `.ffdemo` file and
//! its `.par` scene library.
//!
//! The [`Recorder`] watches the document the way History does: a change that
//! stays put for [`SETTLE`] becomes a [`Key`], with the time the change
//! began and the time it settled. It never sees the mouse or the keys, only
//! the views and settings they lead to, so a recording plays back the same
//! on any screen. Color cycling starting, stopping or changing speed is a
//! change too, and Mark adds a key where nothing changed: a step boundary.
//!
//! When recording stops, the keys become steps ([`Recording::steps`]), which
//! the editor lets the user rename, caption, time, reorder and delete, and
//! [`write`] turns the edited steps into the demo and its scene library:
//!
//! - every view a step shows is a scene in the library, written from the
//!   document with its formula, L-system or IFS embedded and its palette
//!   inline, so the files name nothing on the user's disk;
//! - in a Showcase, a step that only moves the view flies there (`camera`,
//!   with the time the user took, eased, and capped); one that changes the
//!   type or the parameters loads its scene with a crossfade; color changes
//!   are a `look`, or `animate` tracks when they took time or blend one
//!   preset into another; cycling is `cycle`;
//! - in a Tour, each step loads its scene and waits for Next.
//!
//! Each step says what turns the step before it into its own view, so a
//! recording that is not edited ends every step on the document that was
//! recorded, at any window size.

use std::time::Instant;

use ff_core::drawn::Drawn;
use ff_formats::demo::{
    Camera, Caption, Condition, Cycle, Demo, DemoKind, Look, Named, Step, Target, Track,
    TrackValue, Transition, TransitionKind, FORMAT, MAX_DEMO_CYCLE_SPEED,
};
use ff_formats::save;

use super::progress::is_julia;
use super::scene;
use crate::colors::Cycling;
use crate::document::{same_value, Document, Source};
use crate::history::SETTLE;

/// Shortest a recorded move plays, in seconds (a click zoom is instant).
pub const MIN_MOVE: f64 = 0.8;
/// Extra seconds a move gets for each doubling of the magnification.
pub const MOVE_PER_DOUBLING: f64 = 0.25;
/// Longest a recorded move plays.
pub const MAX_MOVE: f64 = 10.0;
/// Shortest and longest a Showcase step holds its view after a change.
pub const MIN_HOLD: f64 = 1.5;
/// See [`MIN_HOLD`].
pub const MAX_HOLD: f64 = 8.0;
/// Seconds a loaded scene crossfades in.
pub const LOAD_CROSSFADE: f64 = 0.8;
/// Seconds one palette preset blends into the next.
pub const PALETTE_BLEND: f64 = 1.0;
/// A change of density or offset that took longer than this is a track.
const GRADUAL: f64 = 0.25;

/// Whether and how colors cycle, as a demo says it (never how far they
/// have turned).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CycleState {
    /// Cycling runs.
    pub on: bool,
    /// Palette entries per second.
    pub speed: f32,
    /// +1 forward, -1 backward.
    pub direction: f32,
}

impl CycleState {
    /// The app's cycling, as a demo would play it.
    pub fn of(c: &Cycling) -> Self {
        Self {
            on: c.playing,
            speed: c.speed,
            direction: if c.direction < 0.0 { -1.0 } else { 1.0 },
        }
    }

    /// Whether two states play the same (speeds do not matter when off).
    fn same(&self, other: &Self) -> bool {
        self.on == other.on
            && (!self.on || (self.speed == other.speed && self.direction == other.direction))
    }

    /// The demo's `cycle` for this state.
    fn cycle(&self) -> Cycle {
        Cycle {
            on: self.on,
            speed: self.speed.clamp(0.0, MAX_DEMO_CYCLE_SPEED),
            direction: self.direction,
        }
    }
}

/// A settled change: what the app showed, and when.
#[derive(Clone, Debug)]
pub struct Key {
    /// The document once the change settled.
    pub doc: Document,
    /// Cycling from then on.
    pub cycle: CycleState,
    /// Seconds into the recording the change began.
    pub began: f64,
    /// Seconds into the recording it last changed (the end of the move).
    pub settled: f64,
    /// Made by Mark rather than by a change.
    pub mark: bool,
}

/// A change still going on.
#[derive(Clone, Debug)]
struct Pending {
    doc: Document,
    cycle: CycleState,
    began: f64,
    changed: f64,
}

/// Records while the user explores (see the module notes).
#[derive(Clone, Debug)]
pub struct Recorder {
    started: Instant,
    first: Key,
    keys: Vec<Key>,
    pending: Option<Pending>,
}

/// `doc` as a scene plays it back: its precise centre in line with its view,
/// as the canvas sees it (the Julia toggle and a new type move the view in
/// `f64` and leave the centre's extra digits to be brought in line later),
/// and an L-system framed to fit, as a `.par` entry always opens one.
fn canonical(doc: &Document) -> Document {
    let mut d = doc.clone();
    if matches!(d.drawn(), Some(Drawn::LSystem { .. })) {
        d.refit_drawn();
    }
    d.sync_precise_center();
    d
}

impl Recorder {
    /// Starts recording at `now`, from `doc` and `cycling` as they are.
    pub fn start(doc: &Document, cycling: &Cycling, now: Instant) -> Self {
        Self {
            started: now,
            first: Key {
                doc: canonical(doc),
                cycle: CycleState::of(cycling),
                began: 0.0,
                settled: 0.0,
                mark: false,
            },
            keys: Vec::new(),
            pending: None,
        }
    }

    /// Seconds recorded by `now`.
    pub fn seconds(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.started).as_secs_f64()
    }

    /// Steps so far: the start, every settled change and every mark.
    pub fn steps_so_far(&self) -> usize {
        1 + self.keys.len()
    }

    /// Whether a change is waiting to settle (the app asks for a frame
    /// then, so it settles even when nothing else happens).
    pub fn unsettled(&self) -> bool {
        self.pending.is_some()
    }

    fn last(&self) -> &Key {
        self.keys.last().unwrap_or(&self.first)
    }

    /// Looks at the app at `now`: a change that has stayed for [`SETTLE`]
    /// becomes a key.
    pub fn observe(&mut self, doc: &Document, cycling: &Cycling, now: Instant) {
        let doc = &canonical(doc);
        let t = self.seconds(now);
        let cycle = CycleState::of(cycling);
        let last = self.last();
        if !changed(&last.doc, doc) && last.cycle.same(&cycle) {
            // Back where it was (an Undo, say): nothing to record.
            self.pending = None;
            return;
        }
        let settled = match &mut self.pending {
            Some(p) if !changed(&p.doc, doc) && p.cycle.same(&cycle) => {
                t - p.changed >= SETTLE.as_secs_f64()
            }
            Some(p) => {
                p.doc = doc.clone();
                p.cycle = cycle;
                p.changed = t;
                false
            }
            None => {
                self.pending = Some(Pending {
                    doc: doc.clone(),
                    cycle,
                    began: t,
                    changed: t,
                });
                false
            }
        };
        if settled {
            self.commit();
        }
    }

    /// The pending change becomes a key, as it is.
    fn commit(&mut self) {
        if let Some(p) = self.pending.take() {
            self.keys.push(Key {
                doc: p.doc,
                cycle: p.cycle,
                began: p.began,
                settled: p.changed,
                mark: false,
            });
        }
    }

    /// Mark: a step boundary at `now`, whether or not anything changed.
    pub fn mark(&mut self, doc: &Document, cycling: &Cycling, now: Instant) {
        let t = self.seconds(now);
        self.observe(doc, cycling, now);
        self.commit();
        self.keys.push(Key {
            doc: canonical(doc),
            cycle: CycleState::of(cycling),
            began: t,
            settled: t,
            mark: true,
        });
    }

    /// Stops at `now`. A change still going on counts as settled.
    pub fn stop(mut self, doc: &Document, cycling: &Cycling, now: Instant) -> Recording {
        self.observe(doc, cycling, now);
        self.commit();
        let end = self.seconds(now);
        Recording {
            first: self.first,
            keys: self.keys,
            end,
        }
    }
}

/// A finished recording.
#[derive(Clone, Debug)]
pub struct Recording {
    /// How it started.
    pub first: Key,
    /// Every settled change and mark, in order.
    pub keys: Vec<Key>,
    /// Seconds recorded.
    pub end: f64,
}

/// One step of a recording, as the editor shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedStep {
    /// Its name (control bar, step list).
    pub name: String,
    /// The view it ends on.
    pub doc: Document,
    /// Cycling during the step.
    pub cycle: CycleState,
    /// Seconds the change that leads to it took.
    pub took: f64,
    /// Seconds it lasts in a Showcase.
    pub duration: f64,
    /// A caption (Showcase) or the coach card's text (Tour).
    pub caption: String,
    /// Notes panel text.
    pub notes: String,
}

impl Recording {
    /// The steps: the start, then one per key, each lasting as long as the
    /// user took for the change and then stayed (within limits).
    pub fn steps(&self) -> Vec<RecordedStep> {
        let all: Vec<&Key> = std::iter::once(&self.first).chain(&self.keys).collect();
        let mut out = Vec::with_capacity(all.len());
        for (i, key) in all.iter().enumerate() {
            let next = all.get(i + 1).map_or(self.end, |k| k.began);
            let hold = (next - key.settled).max(0.0);
            let took = (key.settled - key.began).max(0.0);
            let prev = i.checked_sub(1).map(|p| all[p]);
            let name = match prev {
                None => "Start".to_string(),
                Some(p) => describe(p, key, i),
            };
            let moves = prev.map_or(0.0, |p| change_seconds(took, &p.doc, &key.doc));
            let duration = if prev.is_none() {
                tidy(hold.clamp(MIN_HOLD + 1.0, MAX_HOLD))
            } else {
                tidy(moves + hold.clamp(MIN_HOLD, MAX_HOLD))
            };
            out.push(RecordedStep {
                name,
                doc: key.doc.clone(),
                cycle: key.cycle,
                took,
                duration,
                caption: String::new(),
                notes: String::new(),
            });
        }
        out
    }
}

/// Rounds seconds to a tenth, for tidy files.
fn tidy(s: f64) -> f64 {
    (s * 10.0).round() / 10.0
}

/// Seconds a move from `a` to `b` plays in: the time the user took, but
/// at least long enough to follow (longer for deeper zooms) and at most
/// [`MAX_MOVE`]. No move, no time.
pub fn move_seconds(took: f64, a: &Document, b: &Document) -> f64 {
    if !Change::between(a, b).view {
        return 0.0;
    }
    let doublings = (b.view.mag / a.view.mag).log2().abs();
    let least = MIN_MOVE
        + MOVE_PER_DOUBLING
            * if doublings.is_finite() {
                doublings
            } else {
                0.0
            };
    tidy(took.max(least).min(MAX_MOVE))
}

/// Seconds the change from `a` to `b` plays in before the step holds: a
/// move ([`move_seconds`]), a color glide as long as the user took over
/// it, or a palette blend. A loaded scene comes in at once (crossfading).
pub fn change_seconds(took: f64, a: &Document, b: &Document) -> f64 {
    let change = Change::between(a, b);
    if change.load {
        return 0.0;
    }
    let mut seconds = move_seconds(took, a, b);
    if change.colors {
        if took > GRADUAL {
            seconds = seconds.max(tidy(took.min(MAX_MOVE)));
        }
        if a.palette != b.palette && preset_name(a).is_some() {
            seconds = seconds.max(PALETTE_BLEND);
        }
    }
    seconds
}

/// Whether `b` shows a different image from `a`: [`Document::differs_from`],
/// except that one formula, L-system or IFS loaded twice (from the user's
/// file and from a demo's library) is the same, and so are parameters that
/// differ only in what the type fills in (a `.par` entry stores them filled
/// in, a type picked from the list does not).
pub fn changed(a: &Document, b: &Document) -> bool {
    if !a.differs_from(b) {
        return false;
    }
    let mut b = b.clone();
    if same_source(&a.source, &b.source) {
        b.source = a.source.clone();
    }
    if same_params(a, &b) {
        b.params = a.params.clone();
    }
    a.differs_from(&b)
}

/// Whether `a` and `b` render with the same parameters, iterations aside
/// (those follow the depth, and a look sets them).
pub fn same_params(a: &Document, b: &Document) -> bool {
    let (mut pa, mut pb) = (a.effective_params(), b.effective_params());
    pa.max_iter = 0;
    pb.max_iter = 0;
    pa == pb
}

/// Whether two sources are the same type, formula or drawing, wherever
/// they were loaded from.
pub fn same_source(a: &Source, b: &Source) -> bool {
    match (a, b) {
        (
            Source::Formula {
                program: pa,
                definition: da,
                ..
            },
            Source::Formula {
                program: pb,
                definition: db,
                ..
            },
        ) => pa.name.eq_ignore_ascii_case(&pb.name) && da.trim() == db.trim(),
        (Source::Drawn(Drawn::Attractor(x)), Source::Drawn(Drawn::Attractor(y))) => {
            x.name == y.name
        }
        (Source::Drawn(x), Source::Drawn(y)) => {
            match (
                save::Definition::for_drawn(x),
                save::Definition::for_drawn(y),
            ) {
                (Some(dx), Some(dy)) => dx == dy,
                _ => false,
            }
        }
        _ => a == b,
    }
}

/// What a step changes, coarsely.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// Something a camera move or a look cannot say: the type, the
    /// parameters, Fractint's coloring settings, a palette that is not a
    /// preset. The step loads its scene.
    pub load: bool,
    /// The location: centre, magnification, rotation.
    pub view: bool,
    /// Fractal Forge's coloring, the palette or the iterations.
    pub colors: bool,
}

impl Change {
    /// What turns `a` into `b`.
    pub fn between(a: &Document, b: &Document) -> Self {
        let (ca, cb) = (&a.colors, &b.colors);
        let fractint_colors = ca.inside != cb.inside
            || ca.outside != cb.outside
            || ca.proximity != cb.proximity
            || ca.cycle_range != cb.cycle_range;
        let custom_palette = a.palette != b.palette && preset_name(b).is_none();
        let load = !same_source(&a.source, &b.source)
            || !same_params(a, b)
            || a.frame_terms[0] != b.frame_terms[0]
            || a.frame_terms[2] != b.frame_terms[2]
            || fractint_colors
            || custom_palette;
        let view = a.view != b.view
            || !same_value(&a.precise_center, &b.precise_center)
            || a.frame_terms[1] != b.frame_terms[1];
        let colors = ca.mode != cb.mode
            || ca.density != cb.density
            || ca.offset != cb.offset
            || ca.inside_color != cb.inside_color
            || ca.edge_shading != cb.edge_shading
            || a.palette != b.palette
            || a.base_max_iter != b.base_max_iter
            || a.auto_max_iter != b.auto_max_iter;
        Self { load, view, colors }
    }
}

/// The preset `doc`'s palette is, if it is one exactly.
pub fn preset_name(doc: &Document) -> Option<String> {
    let (palette, _) = scene::preset(&doc.palette_name)?;
    (palette == doc.palette).then(|| doc.palette_name.clone())
}

/// A short name for the type, formula or drawing (never a file).
fn type_name(doc: &Document) -> String {
    match &doc.source {
        Source::Builtin(t) => t.title.to_string(),
        Source::Formula { program, .. } => program.name.clone(),
        Source::Drawn(Drawn::LSystem { system, .. }) => system.name.clone(),
        Source::Drawn(Drawn::Ifs { system, .. }) => system.name.clone(),
        Source::Drawn(Drawn::Attractor(t)) => t.title.to_string(),
    }
}

/// A palette's name without the folder or `.map` it may have come from.
fn palette_label(name: &str) -> &str {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    file.strip_suffix(".map")
        .or_else(|| file.strip_suffix(".MAP"))
        .unwrap_or(file)
}

/// A name for the step that `key` starts after `prev`: what changed.
fn describe(prev: &Key, key: &Key, index: usize) -> String {
    let (a, b) = (&prev.doc, &key.doc);
    let change = Change::between(a, b);
    if key.mark && !change.load && !change.view && !change.colors && prev.cycle.same(&key.cycle) {
        return format!("Step {}", index + 1);
    }
    if !same_source(&a.source, &b.source) {
        let toggled = a
            .counterpart()
            .zip(b.builtin())
            .is_some_and(|(t, bt)| t.name == bt.name);
        return match (toggled, is_julia(b)) {
            (true, true) => "Julia set".to_string(),
            (true, false) => format!("Back to {}", type_name(b)),
            _ => type_name(b),
        };
    }
    if change.load && a.palette == b.palette {
        return "Parameters".to_string();
    }
    if change.view {
        let ratio = b.view.mag / a.view.mag;
        return if ratio > 1.01 {
            "Zoom in"
        } else if ratio < 0.99 {
            "Zoom out"
        } else if a.frame_terms[1] != b.frame_terms[1] {
            "Rotate"
        } else {
            "Pan"
        }
        .to_string();
    }
    if a.palette != b.palette {
        return format!("Palette {}", palette_label(&b.palette_name));
    }
    if a.colors.mode != b.colors.mode {
        return format!("{} coloring", b.colors.mode.label());
    }
    if change.colors {
        return if a.base_max_iter != b.base_max_iter || a.auto_max_iter != b.auto_max_iter {
            "Iterations"
        } else {
            "Colors"
        }
        .to_string();
    }
    if !prev.cycle.same(&key.cycle) {
        return match (prev.cycle.on, key.cycle.on) {
            (false, true) => "Color cycling",
            (true, false) => "Cycling stops",
            _ => "Cycling speed",
        }
        .to_string();
    }
    format!("Step {}", index + 1)
}

/// The demo's details the editor sets.
#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    /// Short identifier (from the file name).
    pub id: String,
    /// Title for the picker.
    pub title: String,
    /// Tour (each step waits for Next) or Showcase (timed).
    pub kind: DemoKind,
    /// The scene library's file name, beside the demo.
    pub par_file: String,
}

/// A demo and its scene library, ready to save.
#[derive(Clone, Debug)]
pub struct Written {
    /// The demo file's text.
    pub demo_text: String,
    /// The scene library's text.
    pub par_text: String,
}

/// How a recording's scene library begins (the title follows), so saving
/// again replaces it but no other `.par` file.
pub const PAR_HEADER: &str = "; The scenes of \"";

/// The scene name of step `i` (counting from 0).
pub fn scene_name(i: usize) -> String {
    format!("View{}", i + 1)
}

/// The full look of `doc`: everything Fractal Forge's coloring adds to a
/// scene's `.par` entry.
pub fn full_look(doc: &Document) -> Look {
    let c = &doc.colors;
    Look {
        mode: Some(c.mode.key().to_string()),
        density: (c.density > 0.0).then_some(c.density),
        offset: Some(c.offset),
        inside_color: Some(c.inside_color),
        edge_shading: Some(c.edge_shading),
        palette: preset_name(doc),
        max_iter: Some(doc.base_max_iter),
        auto_max_iter: Some(doc.auto_max_iter),
    }
}

/// The look that turns `a`'s coloring into `b`'s (palette aside).
fn look_between(a: &Document, b: &Document) -> Look {
    let (ca, cb) = (&a.colors, &b.colors);
    let mut look = Look::default();
    if ca.mode != cb.mode {
        look.mode = Some(cb.mode.key().to_string());
    }
    if ca.density != cb.density && cb.density > 0.0 {
        look.density = Some(cb.density);
    }
    if ca.offset != cb.offset {
        look.offset = Some(cb.offset);
    }
    if ca.inside_color != cb.inside_color {
        look.inside_color = Some(cb.inside_color);
    }
    if ca.edge_shading != cb.edge_shading {
        look.edge_shading = Some(cb.edge_shading);
    }
    if a.base_max_iter != b.base_max_iter {
        look.max_iter = Some(b.base_max_iter);
    }
    if a.auto_max_iter != b.auto_max_iter {
        look.auto_max_iter = Some(b.auto_max_iter);
    }
    look
}

/// A copy of `doc` that names no file but `library`: no entry it came from,
/// no `.map` file, and its formula, L-system or IFS defined in the library.
pub fn portable(doc: &Document, library: &str) -> Document {
    let mut d = doc.clone();
    d.origin = None;
    d.palette_map = None;
    match &mut d.source {
        Source::Formula { file, .. }
        | Source::Drawn(Drawn::LSystem { file, .. })
        | Source::Drawn(Drawn::Ifs { file, .. }) => *file = library.to_string(),
        Source::Builtin(_) | Source::Drawn(Drawn::Attractor(_)) => {}
    }
    d
}

/// Writes the demo and its scene library for `steps` (see the module
/// notes), and checks them as `ff-cli demo --check` would.
pub fn write(meta: &Meta, steps: &[RecordedStep]) -> Result<Written, String> {
    if steps.is_empty() {
        return Err("the recording has no steps".into());
    }
    let showcase = meta.kind == DemoKind::Showcase;
    let mut par = format!(
        "{PAR_HEADER}{}\", a demo recorded in Fractal Forge.\n",
        meta.title.replace(['\n', '\r'], " ")
    );
    let mut demo = Demo {
        id: meta.id.clone(),
        title: meta.title.clone(),
        kind: meta.kind,
        summary: format!(
            "Recorded in Fractal Forge: {} step{}.",
            steps.len(),
            if steps.len() == 1 { "" } else { "s" }
        ),
        seed: 0,
        par: Some(meta.par_file.clone()),
        format: FORMAT,
        minutes: None,
        warning: None,
        steps: Vec::with_capacity(steps.len()),
    };
    let mut current: Option<(&Document, CycleState)> = None;
    for (i, s) in steps.iter().enumerate() {
        let scene = scene_name(i);
        let mut step = Step {
            name: s.name.clone(),
            ..Step::default()
        };
        let mut needs_scene = false;
        let change = current.map(|(doc, _)| Change::between(doc, &s.doc));
        match (showcase, change) {
            (true, Some(change)) if !change.load => {
                let prev = current.expect("a change has a step before it").0;
                let duration = s.duration.max(0.1);
                if change.view {
                    needs_scene = true;
                    let seconds = move_seconds(s.took, prev, &s.doc).min(duration);
                    step.camera = Some(Camera {
                        to: Some(Named::new(&scene)),
                        ease: Some(0.25),
                        seconds: Some(seconds),
                        ladder: dives(prev, &s.doc),
                        ..Camera::default()
                    });
                }
                if change.colors {
                    let (look, tracks) = color_steps(prev, &s.doc, s.took, duration);
                    if !look.is_empty() {
                        step.look = Some(look);
                    }
                    step.animate = tracks;
                }
            }
            (true, change) => {
                needs_scene = true;
                step.load = Some(Named::new(&scene));
                step.look = Some(full_look(&s.doc));
                step.transition = Some(Transition {
                    kind: if change.is_none() {
                        TransitionKind::FadeFromBlack
                    } else {
                        TransitionKind::Crossfade
                    },
                    seconds: if change.is_none() {
                        1.0
                    } else {
                        LOAD_CROSSFADE
                    },
                });
            }
            (false, _) => {
                needs_scene = true;
                step.load = Some(Named::new(&scene));
                step.look = Some(full_look(&s.doc));
                step.until = Some(Condition::Next);
                step.title = Some(s.name.clone());
                let text = s.caption.trim();
                step.text = Some(if text.is_empty() {
                    s.name.clone()
                } else {
                    text.to_string()
                });
            }
        }
        if current.is_none_or(|(_, c)| !c.same(&s.cycle)) && (current.is_some() || s.cycle.on) {
            step.cycle = Some(s.cycle.cycle());
        }
        if showcase {
            step.duration = Some(tidy(s.duration.max(0.1)));
            let text = s.caption.trim();
            if !text.is_empty() {
                step.captions.push(Caption {
                    text: text.to_string(),
                    sub: None,
                    at: Some(0.3_f64.min(s.duration / 2.0)),
                    at_mag: None,
                    hold: None,
                });
            }
        }
        let notes = s.notes.trim();
        if !notes.is_empty() {
            step.notes = Some(notes.to_string());
        }
        if needs_scene {
            let doc = portable(&s.doc, &meta.par_file);
            let (entry, definition) = doc.par_entry(&scene, &[]);
            par = save::save_into(&par, &entry, definition.as_ref());
        }
        demo.steps.push(step);
        current = Some((&s.doc, s.cycle));
    }
    if !showcase {
        let seconds: f64 = steps.iter().map(|s| s.duration).sum();
        demo.minutes = Some((seconds / 60.0).ceil().max(1.0));
    }
    let demo_text = demo.to_toml();
    let file = format!("{}.{}", meta.id, ff_formats::demo::EXTENSION);
    ff_formats::demo::load(Some(&file), &demo_text, Some(&meta.par_file), Some(&par)).map_err(
        |errors| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        },
    )?;
    Ok(Written {
        demo_text,
        par_text: par,
    })
}

/// Whether a move from `a` to `b` dives deep enough to need the zoom
/// ladder: in by at least four times, to a view past `f32`.
fn dives(a: &Document, b: &Document) -> bool {
    b.view.mag >= a.view.mag * 4.0 && super::ladder::is_deep(b, [1920, 1080])
}

/// The look and tracks that turn `a`'s colors into `b`'s over a step of
/// `duration` seconds: density and offset glide when the user took a
/// while over them, and one preset blends into another over a second.
fn color_steps(a: &Document, b: &Document, took: f64, duration: f64) -> (Look, Vec<Track>) {
    let mut look = look_between(a, b);
    let mut tracks = Vec::new();
    let glide = (took > GRADUAL).then(|| took.min(MAX_MOVE).min(duration));
    let track = |target: Target, from: f32, to: f32, end: f64| Track {
        target,
        from: Some(TrackValue::Number(f64::from(from))),
        to: Some(TrackValue::Number(f64::from(to))),
        path: Vec::new(),
        curve: ff_formats::demo::Curve::Ease,
        period: None,
        every: None,
        blend: None,
        start: 0.0,
        end: Some(end),
    };
    if let (Some(end), Some(_)) = (glide, look.density) {
        tracks.push(track(
            Target::Density,
            a.colors.density,
            b.colors.density,
            end,
        ));
        look.density = None;
    }
    if let (Some(end), Some(_)) = (glide, look.offset) {
        tracks.push(track(Target::Offset, a.colors.offset, b.colors.offset, end));
        look.offset = None;
    }
    if a.palette != b.palette {
        let to = preset_name(b);
        match (preset_name(a), to) {
            (Some(from), Some(to)) => {
                let blend = PALETTE_BLEND.min(duration / 2.0);
                tracks.push(Track {
                    target: Target::Palette,
                    from: None,
                    to: Some(TrackValue::Names(vec![from, to])),
                    path: Vec::new(),
                    curve: ff_formats::demo::Curve::Linear,
                    period: None,
                    every: Some(blend),
                    blend: Some(blend),
                    start: 0.0,
                    end: None,
                });
            }
            (_, to) => look.palette = to,
        }
    }
    (look, tracks)
}

/// Whether a document played back is the one recorded (tests).
#[cfg(test)]
pub(crate) mod check {
    use super::{changed, same_params, same_source};
    use crate::document::{same_value, Document};

    /// How far apart the centres of `a` and `b` are, in heights of `a`'s view.
    pub(crate) fn centre_gap(a: &Document, b: &Document) -> f64 {
        let frac = a
            .precise_center
            .frac_limbs()
            .max(b.precise_center.frac_limbs());
        let d = a
            .precise_center
            .with_frac(frac)
            .sub(&b.precise_center.with_frac(frac));
        d.re.to_f64().abs().max(d.im.to_f64().abs()) * a.view.mag / 2.0
    }

    /// Whether `b` is the document `a`, its centre to within a millionth of the
    /// view: a `.par` keeps the digits the magnification needs, not every bit.
    pub(crate) fn same_doc(a: &Document, b: &Document) -> bool {
        let mut b = b.clone();
        if centre_gap(a, &b) < 1e-6 {
            b.precise_center = a.precise_center.clone();
            b.view.center = a.view.center;
        }
        !changed(a, &b)
    }

    /// Which parts of two documents differ, for messages.
    pub(crate) fn differences(a: &Document, b: &Document) -> Vec<String> {
        let mut out = Vec::new();
        if a.view != b.view {
            out.push(format!("view {:?} vs {:?}", a.view, b.view));
        }
        if !same_value(&a.precise_center, &b.precise_center) {
            out.push(format!(
                "centre {:?} vs {:?}",
                (
                    a.precise_center.re.to_decimal(40),
                    a.precise_center.im.to_decimal(40)
                ),
                (
                    b.precise_center.re.to_decimal(40),
                    b.precise_center.im.to_decimal(40)
                )
            ));
        }
        if a.frame_terms != b.frame_terms {
            out.push(format!("frame {:?} vs {:?}", a.frame_terms, b.frame_terms));
        }
        if !same_source(&a.source, &b.source) {
            out.push("source".into());
        }
        if !same_params(a, b) {
            out.push(format!(
                "params {:?} vs {:?}",
                a.effective_params(),
                b.effective_params()
            ));
        }
        if (a.base_max_iter, a.auto_max_iter) != (b.base_max_iter, b.auto_max_iter) {
            out.push(format!(
                "iterations {:?} vs {:?}",
                (a.base_max_iter, a.auto_max_iter),
                (b.base_max_iter, b.auto_max_iter)
            ));
        }
        let (mut ca, mut cb) = (a.colors, b.colors);
        ca.cycle = 0.0;
        cb.cycle = 0.0;
        if ca != cb {
            out.push(format!("colors {ca:?} vs {cb:?}"));
        }
        if a.palette != b.palette {
            out.push(format!("palette {} vs {}", a.palette_name, b.palette_name));
        }
        out
    }
}

#[cfg(test)]
mod tests;
