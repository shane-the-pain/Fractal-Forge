// SPDX-License-Identifier: GPL-3.0-or-later

//! Step mode (SPEC.md M11, `docs/specs/step.md`): a rule shown one
//! iteration at a time. An L-system grows a generation per step, in place,
//! with its newest lines brightest and the last generation as a faint
//! ghost; an IFS replaces every copy of its outline box by one smaller
//! copy per map (or, in the points view, plays the chaos game a move at a
//! time); a formula fractal allows one more iteration per step.
//!
//! While Step mode is open, the document holds the step shown (the
//! L-system's order, or the formula's iteration limit) and History waits,
//! so leaving makes one Undo step. The canvas draws an L-system's step
//! from [`StepState::scene`] rather than from the document, since the
//! ghost and the age colors are Step mode's own.

use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{self, Rect, RichText, Vec2};
use ff_color::oklab::{linear_srgb_to_oklab, srgb_to_linear};
use ff_color::{ColorFrame, ColorSettings, Palette};
use ff_core::drawn::{location_for, pad, Drawn, MAX_SEGMENTS};
use ff_core::ifs::{Ifs, Parallelogram, MAX_COPIES, MAX_MAPS};
use ff_core::lsystem::{Drawing, LSystem, Segment};
use ff_core::{PixelRecord, RecordFlags};
use ff_render::Scene;

use crate::document::{Document, Source};
use crate::stepper::{buttons, Labels, Pressed, Stepper};

/// Generations a second when an L-system plays.
pub const GENERATION_SPEED: f32 = 1.0;

/// Most generations of copies drawn while a handle is being dragged.
pub const DRAG_GENERATIONS: u32 = 6;

/// Chaos-game steps a second when an IFS's points play.
pub const POINT_SPEED: f32 = 2.0;

/// Chaos-game moves shown one at a time before the steps grow.
pub const SINGLE_POINTS: usize = 20;

/// Steps at each size of stride (10, 100, then 1,000 moves a step): three
/// seconds at [`POINT_SPEED`].
pub const STRIDE_STEPS: usize = 6;

/// Chaos-game moves before the full picture takes over.
pub const MAX_POINTS: usize = 10_000;

/// The seed of the points view's chaos game, so back steps are exact.
pub const POINT_SEED: u32 = 1;

/// An IFS's copies stop once all are smaller than a pixel of a picture
/// this many pixels across.
pub const PIXELS_ACROSS: f64 = 2000.0;

/// Iterations a second when a formula plays.
pub const ITERATION_SPEED: f32 = 4.0;

/// Steps of the iteration count that go up by one; past this the steps
/// grow by [`ITERATION_GROWTH`].
pub const SINGLE_ITERATIONS: u32 = 50;

/// How much each step past [`SINGLE_ITERATIONS`] raises the iteration count.
pub const ITERATION_GROWTH: f64 = 1.08;

/// Ages told apart by color; older lines share the last shade.
pub const AGE_SHADES: usize = 8;

/// Longest a Trace takes, in seconds.
pub const TRACE_SECONDS: f64 = 5.0;

/// Extra room under a Step mode frame, as a share of its height, so the
/// bar under the canvas does not cover the bottom of the drawing.
pub const BAR_ROOM: f64 = 0.18;

/// Slowest a Trace draws, in lines a second.
pub const TRACE_MIN_RATE: f64 = 20.0;

/// What is being stepped.
#[derive(Clone, Debug)]
enum Subject {
    /// An L-system, a generation per step.
    LSystem {
        system: Arc<LSystem>,
        /// The last generation (step).
        last: u32,
        /// The generation the picture showed when Step mode opened: its
        /// frame holds the drawing until the steps pass it.
        opened: u32,
        /// The generation the frame was last fitted to.
        framed: Option<u32>,
        /// The drawings of the generation shown and the one before.
        cache: Vec<(u32, Arc<Drawing>)>,
    },
    /// An IFS: generations of copies of its outline box, or the chaos
    /// game a move at a time.
    Ifs {
        system: Arc<Ifs>,
        /// The outline box copies start from.
        start: Parallelogram,
        /// The last generation of copies.
        last_copies: u32,
        /// Showing the chaos game's points instead of copies.
        points: bool,
        /// Where the chaos game starts.
        from: [f64; 3],
        /// The chaos game's moves from `from`: point and map.
        walk: Arc<Vec<([f64; 3], usize)>>,
        /// Changes with the start box or point, so the scene is rebuilt.
        version: u64,
        /// Drawings of generations of copies in use.
        cache: Vec<(u32, Arc<Drawing>)>,
    },
    /// A formula fractal: step `k` allows `schedule[k]` iterations.
    Formula {
        schedule: Vec<u32>,
        /// The iteration settings before Step mode: limit, scales with
        /// depth.
        before: (u32, bool),
    },
}

/// What the canvas draws for an L-system step.
#[derive(Clone, Debug)]
pub struct StepScene {
    /// Changes whenever the scene does, so the canvas starts over.
    pub id: u64,
    /// The lines: the ghost first, then the generation.
    pub scene: Arc<Scene>,
    /// While tracing: lines drawn per frame (the ghost comes in the
    /// first frame on top of these).
    pub pace: Option<u64>,
    /// Lines of the ghost at the start of the scene.
    pub ghost_lines: u64,
}

/// What a scene was built from.
#[derive(Clone, Debug, PartialEq)]
struct SceneKey {
    generation: u32,
    ghost: bool,
    by_age: bool,
    shades: Shades,
    trace: Option<u64>,
    /// IFS: the points view, and the start box and point's version.
    points: bool,
    version: u64,
    /// IFS points: the size of their plus signs.
    arm: f64,
}

/// Palette indices for drawing by age: brightest for the newest lines,
/// darker for older ones, and a dim one for the ghost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shades {
    /// The index for each age, newest first.
    pub by_age: [u32; AGE_SHADES],
    /// The index for the ghost of the last generation.
    pub ghost: u32,
    /// Bright indices of distinct colors, one for each map of an IFS.
    pub by_map: [u32; MAX_MAPS],
}

/// The points view's newest chaos-game move, seen from the front.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    /// Where it came from; none at the start point.
    pub before: Option<[f64; 2]>,
    /// Where it landed.
    pub at: [f64; 2],
    /// The start point.
    pub start: [f64; 2],
}

/// Step mode's state, kept with the canvas.
#[derive(Clone, Debug)]
pub struct StepState {
    subject: Option<Subject>,
    /// Which step is shown.
    pub stepper: Stepper,
    /// L-systems: frame every generation to fit, instead of fitting the
    /// last one and keeping that frame.
    pub fit_each: bool,
    /// L-systems: draw the last generation faintly under this one.
    pub ghost: bool,
    /// L-systems: color lines by age instead of by the rule's colors.
    pub by_age: bool,
    /// The Inspector's Step button was pressed: the app opens or closes
    /// Step mode.
    pub request: bool,
    /// Trace requested, at this many lines a frame.
    trace: Option<u64>,
    scene: Option<(SceneKey, StepScene)>,
    next_id: u64,
    /// The palette and colors the shades were picked for.
    shades: Option<(Palette, ColorSettings, Shades)>,
    /// A note about the step shown, such as why there is no further step.
    pub note: Option<String>,
    /// While a handle is dragged: the most generations drawn.
    cap: Option<u32>,
}

impl Default for StepState {
    fn default() -> Self {
        Self {
            subject: None,
            stepper: Stepper::new(GENERATION_SPEED),
            fit_each: false,
            ghost: true,
            by_age: true,
            request: false,
            trace: None,
            scene: None,
            next_id: 1,
            shades: None,
            note: None,
            cap: None,
        }
    }
}

/// Whether Step mode can step `doc`: an L-system, or a formula fractal.
pub fn offered(doc: &Document) -> bool {
    match doc.drawn() {
        Some(Drawn::LSystem { .. } | Drawn::Ifs { .. }) => true,
        Some(_) => false,
        None => true,
    }
}

/// The chaos-game moves shown at each step of the points view: one at a
/// time to [`SINGLE_POINTS`], then [`STRIDE_STEPS`] steps of 10 moves,
/// of 100, and then 1,000 at a time to [`MAX_POINTS`]. The step after the
/// last is the full picture.
pub fn points_schedule() -> Vec<usize> {
    let mut out: Vec<usize> = (0..=SINGLE_POINTS).collect();
    let mut stride = 10;
    while out.last().is_some_and(|&l| l < MAX_POINTS) {
        for _ in 0..STRIDE_STEPS {
            let next = (out[out.len() - 1] + stride).min(MAX_POINTS);
            out.push(next);
            if next == MAX_POINTS {
                break;
            }
        }
        stride = (stride * 10).min(1000);
    }
    out
}

/// The iteration counts a formula steps through up to `last`: one at a
/// time to [`SINGLE_ITERATIONS`], then growing by [`ITERATION_GROWTH`].
pub fn iteration_schedule(last: u32) -> Vec<u32> {
    let last = last.max(1);
    let mut out: Vec<u32> = (1..=last.min(SINGLE_ITERATIONS)).collect();
    let mut v = f64::from(SINGLE_ITERATIONS);
    while out.last().is_some_and(|&l| l < last) {
        v = (v * ITERATION_GROWTH).ceil();
        let next = (v as u32).min(last);
        if out.last().is_some_and(|&l| next > l) {
            out.push(next);
        }
    }
    out
}

/// Picks palette indices for [`Shades`] from what each index looks like
/// with `colors` and `palette`: the brightest for age 0, then steps down in
/// lightness (preferring the same hue), and a dim one for the ghost. Index
/// 0 is the background and is never picked.
pub fn pick_shades(colors: &ColorSettings, palette: &Palette) -> Shades {
    let gpu = palette.to_gpu();
    // What each index looks like, in OKLab.
    let lab: Vec<[f32; 3]> = (0..256u32)
        .map(|i| {
            let rec = PixelRecord::new(
                i as f32 / 256.0,
                [0.0, 0.0],
                RecordFlags::ESCAPED | (i << ff_core::ir::COUNT_SHIFT),
            );
            let c = colors.shade_pixel(&gpu, &ColorFrame::DRAWN, &[rec], [1, 1], 0, 0);
            linear_srgb_to_oklab(c.map(srgb_to_linear))
        })
        .collect();
    let brightest = (1..256usize)
        .max_by(|&a, &b| lab[a][0].total_cmp(&lab[b][0]).then(b.cmp(&a)))
        .unwrap_or(15);
    let top = lab[brightest];
    let nearest = |target: f32| -> u32 {
        (1..256usize)
            .min_by(|&a, &b| {
                let score = |i: usize| {
                    let l = &lab[i];
                    let hue = ((l[1] - top[1]).powi(2) + (l[2] - top[2]).powi(2)).sqrt();
                    (l[0] - target).abs() + 0.3 * hue
                };
                score(a).total_cmp(&score(b)).then(a.cmp(&b))
            })
            .unwrap_or(brightest) as u32
    };
    let mut by_age = [brightest as u32; AGE_SHADES];
    for (age, slot) in by_age.iter_mut().enumerate().skip(1) {
        let t = (0.86f32.powi(age as i32)).max(0.4);
        *slot = nearest(top[0] * t);
    }
    // Distinct colors for the maps: from the bright indices, each the
    // farthest from those already picked.
    let bright: Vec<usize> = (1..256usize)
        .filter(|&i| lab[i][0] >= top[0] * 0.55)
        .collect();
    let dist = |a: usize, b: usize| {
        let (x, y) = (&lab[a], &lab[b]);
        (x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2) + (x[2] - y[2]).powi(2)
    };
    let mut picked = vec![brightest];
    while picked.len() < MAX_MAPS {
        let far = bright.iter().copied().max_by(|&a, &b| {
            let m = |i: usize| picked.iter().map(|&p| dist(i, p)).fold(f32::MAX, f32::min);
            m(a).total_cmp(&m(b)).then(b.cmp(&a))
        });
        match far {
            Some(i) if !picked.contains(&i) => picked.push(i),
            // Fewer colors than maps: they repeat.
            _ => picked.push(picked[picked.len() % picked.len().max(1)]),
        }
    }
    Shades {
        by_age,
        ghost: nearest(top[0] * 0.3),
        by_map: std::array::from_fn(|i| picked[i] as u32),
    }
}

/// The four sides of each box, colored by the map that made it.
fn box_lines(boxes: &[(Parallelogram, usize)]) -> Vec<Segment> {
    let mut out = Vec::with_capacity(boxes.len() * 4);
    for (b, map) in boxes {
        let c = b.corners().map(|p| [p[0] as f32, p[1] as f32]);
        for i in 0..4 {
            out.push(Segment {
                from: c[i],
                to: c[(i + 1) % 4],
                color: *map as u32,
                age: 0,
            });
        }
    }
    out
}

/// A point, as a small plus sign `arm` across each way from it (two
/// lines; with `arm` 0 the line pass plots one pixel).
fn dot(p: [f64; 3], arm: f64, color: u32) -> [Segment; 2] {
    let line = |dx: f64, dy: f64| Segment {
        from: [(p[0] - dx) as f32, (p[1] - dy) as f32],
        to: [(p[0] + dx) as f32, (p[1] + dy) as f32],
        color,
        age: 0,
    };
    [line(arm, 0.0), line(0.0, arm)]
}

/// How far a point's plus sign reaches each way: about a pixel and a half
/// on a canvas 700 pixels high.
fn dot_arm(doc: &Document) -> f64 {
    doc.view.frame_height() / 480.0
}

/// The lines of an L-system step: `ghost` (the generation before, every
/// line in `shades.ghost`) under `current`, colored by age with `shades`
/// or by the rule's colors.
pub fn step_lines(
    current: &Drawing,
    ghost: Option<&Drawing>,
    shades: Option<&Shades>,
    ghost_index: u32,
) -> Vec<Segment> {
    let mut out =
        Vec::with_capacity(current.segments.len() + ghost.map_or(0, |g| g.segments.len()));
    if let Some(g) = ghost {
        out.extend(g.segments.iter().map(|s| Segment {
            color: ghost_index,
            ..*s
        }));
    }
    out.extend(current.segments.iter().map(|s| Segment {
        color: match shades {
            Some(sh) => sh.by_age[(s.age as usize).min(AGE_SHADES - 1)],
            None => s.color,
        },
        ..*s
    }));
    out
}

impl StepState {
    /// Takes the rule the document shows now, after the Rules panel
    /// changed it: the same step and frame, with the new rule (an IFS
    /// keeps its starting box). `dragging` draws at most
    /// [`DRAG_GENERATIONS`] of an IFS's copies, until the drag ends.
    pub fn adopt(&mut self, doc: &mut Document, dragging: bool) {
        let fit_each = self.fit_each;
        match (&mut self.subject, doc.drawn()) {
            (
                Some(Subject::LSystem {
                    system,
                    last,
                    cache,
                    framed,
                    ..
                }),
                Some(Drawn::LSystem { system: s, .. }),
            ) => {
                *system = Arc::clone(s);
                *last = s.last_order(MAX_SEGMENTS);
                cache.clear();
                if fit_each {
                    *framed = None;
                }
            }
            (
                Some(Subject::Ifs {
                    system,
                    start,
                    last_copies,
                    from,
                    walk,
                    version,
                    cache,
                    ..
                }),
                Some(Drawn::Ifs { system: s, .. }),
            ) => {
                *system = Arc::clone(s);
                let pixel = start.size() / std::f64::consts::SQRT_2 / PIXELS_ACROSS;
                *last_copies = s.last_copies(start, MAX_COPIES, pixel);
                *walk = Arc::new(s.walk(*from, MAX_POINTS, POINT_SEED));
                *version += 1;
                cache.clear();
            }
            _ => return,
        }
        self.cap = dragging.then_some(DRAG_GENERATIONS);
        self.scene = None;
        self.trace = None;
        let last = self.last();
        if self.stepper.step > last {
            self.stepper.step = last;
        }
        self.apply(doc);
    }

    /// The IFS's starting box and system while Step mode shows its copies:
    /// where the Rules panel's handles go.
    pub fn copies_box(&self) -> Option<(Arc<Ifs>, Parallelogram)> {
        match &self.subject {
            Some(Subject::Ifs {
                points: false,
                system,
                start,
                ..
            }) => Some((Arc::clone(system), *start)),
            _ => None,
        }
    }

    /// Whether Step mode is open.
    pub fn is_open(&self) -> bool {
        self.subject.is_some()
    }

    /// Whether it is stepping an L-system.
    pub fn is_lsystem(&self) -> bool {
        matches!(self.subject, Some(Subject::LSystem { .. }))
    }

    /// Whether it is stepping an IFS.
    pub fn is_ifs(&self) -> bool {
        matches!(self.subject, Some(Subject::Ifs { .. }))
    }

    /// Whether it shows an IFS's chaos game a move at a time.
    pub fn is_points(&self) -> bool {
        matches!(self.subject, Some(Subject::Ifs { points: true, .. }))
    }

    /// The last step.
    pub fn last(&self) -> usize {
        match &self.subject {
            Some(Subject::LSystem { last, .. }) => *last as usize,
            Some(Subject::Ifs {
                points: false,
                last_copies,
                ..
            }) => *last_copies as usize,
            // The step after the last point is the full picture.
            Some(Subject::Ifs { points: true, .. }) => points_schedule().len(),
            Some(Subject::Formula { schedule, .. }) => schedule.len().saturating_sub(1),
            None => 0,
        }
    }

    /// What the canvas draws instead of the document's own drawing.
    pub fn scene(&self) -> Option<&StepScene> {
        self.scene.as_ref().map(|(_, s)| s)
    }

    /// Opens Step mode on `doc`: an L-system from generation 0, framed to
    /// fit its last generation, or a formula from one iteration. It plays
    /// from the start, or with less motion shows the last step at once.
    pub fn open(&mut self, doc: &mut Document, calm: bool, now: Instant) -> bool {
        self.close(doc);
        let subject = match doc.drawn() {
            Some(Drawn::LSystem { system, .. }) => {
                let last = system.last_order(MAX_SEGMENTS);
                Subject::LSystem {
                    system: Arc::clone(system),
                    last,
                    opened: Drawn::order(doc.drawn_params()).min(last),
                    framed: None,
                    cache: Vec::new(),
                }
            }
            Some(Drawn::Ifs { system, .. }) => {
                let system = Arc::clone(system);
                let start = start_box(&system);
                let pixel = start.size() / std::f64::consts::SQRT_2 / PIXELS_ACROSS;
                let last_copies = system.last_copies(&start, MAX_COPIES, pixel);
                let from = [0.0; 3];
                let walk = Arc::new(system.walk(from, MAX_POINTS, POINT_SEED));
                set_frame(doc, outline(&start));
                Subject::Ifs {
                    system,
                    start,
                    last_copies,
                    points: false,
                    from,
                    walk,
                    version: 0,
                    cache: Vec::new(),
                }
            }
            Some(_) => return false,
            None => Subject::Formula {
                schedule: iteration_schedule(doc.max_iter()),
                before: (doc.base_max_iter, doc.auto_max_iter),
            },
        };
        self.stepper.speed = match subject {
            Subject::LSystem { .. } | Subject::Ifs { .. } => GENERATION_SPEED,
            Subject::Formula { .. } => ITERATION_SPEED,
        };
        self.subject = Some(subject);
        let last = self.last();
        self.stepper.reset(if calm { last } else { 0 }, now);
        if !calm {
            self.stepper.play(last, now);
        }
        self.trace = None;
        self.note = None;
        self.apply(doc);
        true
    }

    /// Leaves Step mode. The document keeps the step shown, except that a
    /// formula left at its last step gets back its iteration settings as
    /// they were (scaling with depth included).
    pub fn close(&mut self, doc: &mut Document) {
        if let Some(Subject::Formula { before, .. }) = &self.subject {
            if self.stepper.step >= self.last() {
                (doc.base_max_iter, doc.auto_max_iter) = *before;
            }
        }
        self.subject = None;
        self.scene = None;
        self.trace = None;
        self.note = None;
        self.stepper.playing = false;
    }

    /// Frames an L-system for the step shown: the generation the picture
    /// showed when Step mode opened, so earlier ones grow in place inside
    /// it, or the step itself once it is past that (or with "Fit each
    /// generation"). The view is left alone while the frame stays the same,
    /// so a zoom into the drawing survives stepping.
    fn frame(&mut self, doc: &mut Document, force: bool) {
        let step = self.stepper.step.min(self.last()) as u32;
        let fit_each = self.fit_each;
        let Some(Subject::LSystem { opened, framed, .. }) = &mut self.subject else {
            return;
        };
        let target = if fit_each { step } else { step.max(*opened) };
        if *framed == Some(target) && !force {
            return;
        }
        *framed = Some(target);
        let bounds = self.drawing(target).bounds;
        set_frame(doc, bounds);
    }

    /// The drawing of generation `g`, kept for the next frames (with the
    /// one before, for the ghost).
    fn drawing(&mut self, g: u32) -> Arc<Drawing> {
        let (cache, make): (_, Box<dyn Fn() -> Drawing>) = match &mut self.subject {
            Some(Subject::LSystem { system, cache, .. }) => {
                let system = Arc::clone(system);
                (cache, Box::new(move || system.draw(g, MAX_SEGMENTS)))
            }
            Some(Subject::Ifs {
                system,
                start,
                cache,
                ..
            }) => {
                let (system, start) = (Arc::clone(system), *start);
                (
                    cache,
                    Box::new(move || Drawing {
                        segments: box_lines(&system.copies(&start, g)),
                        bounds: outline(&start),
                        truncated: false,
                    }),
                )
            }
            _ => return Arc::new(Drawing::default()),
        };
        if let Some((_, d)) = cache.iter().find(|(k, _)| *k == g) {
            return Arc::clone(d);
        }
        let d = Arc::new(make());
        cache.push((g, Arc::clone(&d)));
        // Keep the generations in use: the one shown, the ghost and the
        // one framed.
        if cache.len() > 4 {
            cache.remove(0);
        }
        d
    }

    /// Puts the step shown into the document.
    fn apply(&mut self, doc: &mut Document) {
        let step = self.stepper.step.min(self.last());
        match &self.subject {
            Some(Subject::LSystem { .. }) => {
                let mut p = doc.drawn_params();
                p[0] = step as f64;
                doc.set_drawn_params(p);
                self.frame(doc, false);
            }
            Some(Subject::Formula { schedule, .. }) => {
                doc.auto_max_iter = false;
                doc.base_max_iter = schedule.get(step).copied().unwrap_or(1);
            }
            // An IFS's steps are Step mode's own drawing; the document
            // keeps its maps.
            Some(Subject::Ifs { .. }) | None => {}
        }
    }

    /// Follows the document and the clock: closes if the document no longer
    /// shows what is being stepped, plays on (`ready` when the canvas has
    /// finished the step shown), and builds the scene for an L-system.
    /// Returns whether it is animating.
    pub fn update(&mut self, doc: &mut Document, dt: f32, ready: bool, now: Instant) -> bool {
        let Some(subject) = &self.subject else {
            return false;
        };
        let same = match (subject, &doc.source) {
            (Subject::LSystem { system, .. }, Source::Drawn(Drawn::LSystem { system: s, .. })) => {
                Arc::ptr_eq(system, s)
            }
            (Subject::Ifs { system, .. }, Source::Drawn(Drawn::Ifs { system: s, .. })) => {
                Arc::ptr_eq(system, s)
            }
            (Subject::Formula { .. }, Source::Builtin(_) | Source::Formula { .. }) => true,
            _ => false,
        };
        if !same {
            // Another picture was opened: Step mode has nothing to step.
            self.subject = None;
            self.scene = None;
            self.trace = None;
            return false;
        }
        let last = self.last();
        let mut moved = false;
        if ready && self.trace.is_none() {
            // One step at a time, each shown before the next.
            moved = self.stepper.advance(dt, last, 1, now);
        }
        // The document can be changed under Step mode (the Order field):
        // follow it, or put the step back.
        if self.is_lsystem() {
            let order = Drawn::order(doc.drawn_params()) as usize;
            if order != self.stepper.step && !moved {
                if order <= last {
                    self.stepper.set(order, last, now);
                }
                moved = true;
            }
        }
        if moved {
            self.trace = None;
            self.apply(doc);
        }
        self.build(doc);
        self.stepper.playing || self.trace.is_some()
    }

    /// Builds the scene for the L-system or IFS step shown, if it changed.
    fn build(&mut self, doc: &Document) {
        if !self.is_lsystem() && !self.is_ifs() {
            self.scene = None;
            return;
        }
        let shades = match &self.shades {
            Some((p, c, s)) if *p == doc.palette && *c == doc.colors => *s,
            _ => {
                let s = pick_shades(&doc.colors, &doc.palette);
                self.shades = Some((doc.palette.clone(), doc.colors, s));
                s
            }
        };
        let mut g = self.stepper.step.min(self.last()) as u32;
        if let Some(cap) = self.cap {
            g = g.min(cap);
        }
        let (points, version) = match &self.subject {
            Some(Subject::Ifs {
                points, version, ..
            }) => (*points, *version),
            _ => (false, 0),
        };
        let arm = if points { dot_arm(doc) } else { 0.0 };
        let key = SceneKey {
            generation: g,
            ghost: self.ghost,
            by_age: self.by_age,
            shades,
            trace: self.trace,
            points,
            version,
            arm,
        };
        if self.scene.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        if self.is_ifs() {
            let built = if points {
                self.points_lines(g as usize, &shades, arm)
            } else {
                Some(self.copies_lines(g, &shades))
            };
            self.note = None;
            self.scene = built.map(|(lines, ghost_lines)| {
                let id = self.next_id;
                self.next_id += 1;
                (
                    key,
                    StepScene {
                        id,
                        scene: Arc::new(Scene::Lines(lines)),
                        pace: None,
                        ghost_lines,
                    },
                )
            });
            return;
        }
        let current = self.drawing(g);
        let before = (g > 0 && self.ghost).then(|| self.drawing(g - 1));
        // The ghost goes when the two together would not fit.
        let before = before.filter(|b| b.segments.len() + current.segments.len() <= MAX_SEGMENTS);
        let lines = step_lines(
            &current,
            before.as_deref(),
            self.by_age.then_some(&shades),
            shades.ghost,
        );
        self.note = current
            .truncated
            .then(|| format!("The drawing stops at {MAX_SEGMENTS} lines"));
        let id = self.next_id;
        self.next_id += 1;
        let ghost_lines = before.map_or(0, |b| b.segments.len() as u64);
        self.scene = Some((
            key,
            StepScene {
                id,
                scene: Arc::new(Scene::Lines(lines)),
                pace: self.trace,
                ghost_lines,
            },
        ));
    }

    /// An IFS's generation `g` of copies, colored by map, over the
    /// generation before as a ghost; and how many lines the ghost has.
    fn copies_lines(&mut self, g: u32, shades: &Shades) -> (Vec<Segment>, u64) {
        let current = self.drawing(g);
        let before = (g > 0 && self.ghost).then(|| self.drawing(g - 1));
        let before = before.filter(|b| b.segments.len() + current.segments.len() <= MAX_SEGMENTS);
        let mut lines = Vec::with_capacity(
            current.segments.len() + before.as_ref().map_or(0, |b| b.segments.len()),
        );
        if let Some(b) = &before {
            lines.extend(b.segments.iter().map(|s| Segment {
                color: shades.ghost,
                ..*s
            }));
        }
        lines.extend(current.segments.iter().map(|s| Segment {
            color: if g == 0 {
                shades.by_age[0]
            } else {
                shades.by_map[s.color as usize % MAX_MAPS]
            },
            ..*s
        }));
        (lines, before.map_or(0, |b| b.segments.len() as u64))
    }

    /// The chaos game after the moves of step `step`: each map's copy of
    /// the outline box faintly (the one just used in its color), the start
    /// point, and each point in the color of the map that put it there.
    /// `None` at the last step, where the full picture takes over.
    fn points_lines(
        &mut self,
        step: usize,
        shades: &Shades,
        arm: f64,
    ) -> Option<(Vec<Segment>, u64)> {
        let schedule = points_schedule();
        let count = *schedule.get(step)?;
        let outlines = self.drawing(1);
        let Some(Subject::Ifs { from, walk, .. }) = &self.subject else {
            return None;
        };
        let used = count.checked_sub(1).and_then(|i| walk.get(i)).map(|m| m.1);
        let mut lines: Vec<Segment> = outlines
            .segments
            .iter()
            .filter(|s| Some(s.color as usize) != used)
            .map(|s| Segment {
                color: shades.ghost,
                ..*s
            })
            .collect();
        lines.extend(
            outlines
                .segments
                .iter()
                .filter(|s| Some(s.color as usize) == used)
                .map(|s| Segment {
                    color: shades.by_map[s.color as usize % MAX_MAPS],
                    ..*s
                }),
        );
        let ghost_lines = lines.len() as u64;
        lines.extend(dot(*from, arm, shades.by_age[0]));
        lines.extend(
            walk.iter()
                .take(count)
                .flat_map(|(p, k)| dot(*p, arm, shades.by_map[k % MAX_MAPS])),
        );
        Some((lines, ghost_lines))
    }

    /// Whether a click on the canvas is Step mode's: in the points view it
    /// drops a new start point.
    pub fn takes_clicks(&self) -> bool {
        self.is_points()
    }

    /// Starts the chaos game again from `at` and plays it.
    pub fn set_start(&mut self, at: [f64; 2], now: Instant) {
        let Some(Subject::Ifs {
            system,
            from,
            walk,
            version,
            ..
        }) = &mut self.subject
        else {
            return;
        };
        *from = [at[0], at[1], 0.0];
        *walk = Arc::new(system.walk(*from, MAX_POINTS, POINT_SEED));
        *version += 1;
        let last = self.last();
        self.stepper.reset(0, now);
        self.stepper.play(last, now);
    }

    /// Switches an IFS between its copies and its points, from the start.
    pub fn show_points(&mut self, on: bool, now: Instant) {
        let Some(Subject::Ifs { points, .. }) = &mut self.subject else {
            return;
        };
        if *points == on {
            return;
        }
        *points = on;
        self.stepper.speed = if on { POINT_SPEED } else { GENERATION_SPEED };
        self.stepper.reset(0, now);
    }

    /// Works the outline box out again from the maps as they are now.
    pub fn refit_box(&mut self, doc: &mut Document) {
        let Some(Subject::Ifs {
            system,
            start,
            last_copies,
            version,
            cache,
            ..
        }) = &mut self.subject
        else {
            return;
        };
        *start = start_box(system);
        let pixel = start.size() / std::f64::consts::SQRT_2 / PIXELS_ACROSS;
        *last_copies = system.last_copies(start, MAX_COPIES, pixel);
        *version += 1;
        cache.clear();
        set_frame(doc, outline(start));
        let last = self.last();
        if self.stepper.step > last {
            self.stepper.step = last;
        }
    }

    /// The points view's newest move, to mark on the canvas: where it came
    /// from (none for the start point), where it landed, and the start.
    pub fn newest_move(&self) -> Option<Move> {
        let Some(Subject::Ifs {
            points: true,
            from,
            walk,
            ..
        }) = &self.subject
        else {
            return None;
        };
        let count = *points_schedule().get(self.stepper.step)?;
        let at = |i: usize| -> [f64; 2] {
            let p = if i == 0 { *from } else { walk[i - 1].0 };
            [p[0], p[1]]
        };
        let start = at(0);
        Some(Move {
            before: count.checked_sub(1).map(at),
            at: at(count),
            start,
        })
    }

    /// Draws the generation shown again, line by line in drawing order.
    pub fn trace(&mut self) {
        if !self.is_lsystem() {
            return;
        }
        self.stepper.playing = false;
        let g = self.stepper.step.min(self.last()) as u32;
        let n = self.drawing(g).segments.len() as f64;
        // Lines a second, so the whole trace takes at most TRACE_SECONDS;
        // the canvas draws a batch a frame, at about 60 frames a second.
        let rate = (n / TRACE_SECONDS).max(TRACE_MIN_RATE);
        let per_frame = (rate / 60.0).ceil().max(1.0) as u64;
        // A fresh scene, even when tracing again at the same pace.
        self.scene = None;
        self.trace = Some(per_frame);
    }

    /// The canvas finished drawing: a trace is over.
    pub fn drawn(&mut self) {
        if self.trace.take().is_some() {
            // The scene stays as it is: the next build sees a new key and
            // draws it whole again only when something else changes.
            if let Some((k, _)) = &mut self.scene {
                k.trace = None;
            }
        }
    }

    /// Whether a trace is going on.
    pub fn tracing(&self) -> bool {
        self.trace.is_some()
    }

    /// Runs a stepper control.
    pub fn press(&mut self, doc: &mut Document, pressed: Pressed, now: Instant) {
        let last = self.last();
        let moved = match pressed {
            Pressed::Start => self.stepper.to_start(last, now),
            Pressed::Back => self.stepper.back(last, now),
            Pressed::Forward => self.stepper.forward(last, now),
            Pressed::End => self.stepper.to_end(last, now),
            Pressed::Play => {
                self.stepper.play_pause(last, now);
                true
            }
        };
        if moved {
            self.trace = None;
            self.apply(doc);
        }
    }

    /// The counter: "Generation 4 of 9 · 1,365 lines" or "Iteration 3 of
    /// 250".
    pub fn counter(&mut self) -> String {
        let step = self.stepper.step.min(self.last());
        match &self.subject {
            Some(Subject::LSystem { last, .. }) => {
                let last = *last;
                let lines = self.drawing(step as u32).segments.len();
                format!(
                    "Generation {step} of {last} · {} line{}",
                    group(lines as u64),
                    if lines == 1 { "" } else { "s" }
                )
            }
            Some(Subject::Ifs {
                points: false,
                last_copies,
                system,
                ..
            }) => {
                let n = (system.maps.len() as u64).saturating_pow(step as u32);
                format!(
                    "Generation {step} of {last_copies} · {} cop{}",
                    group(n),
                    if n == 1 { "y" } else { "ies" }
                )
            }
            Some(Subject::Ifs {
                points: true,
                system,
                walk,
                ..
            }) => match points_schedule().get(step) {
                None => format!("{} points, then the full picture", group(MAX_POINTS as u64)),
                Some(0) => "The start point: click the canvas to move it".to_string(),
                Some(&n) if n <= SINGLE_POINTS => {
                    let k = walk.get(n - 1).map_or(0, |m| m.1);
                    let share = system.shares().get(k).copied().unwrap_or(0.0);
                    format!(
                        "Point {n} · map {} of {}, picked {} of the time",
                        k + 1,
                        system.maps.len(),
                        percent(share)
                    )
                }
                Some(&n) => format!("{} points", group(n as u64)),
            },
            Some(Subject::Formula { schedule, .. }) => format!(
                "Iteration {} of {}",
                group(u64::from(schedule.get(step).copied().unwrap_or(1))),
                group(u64::from(schedule.last().copied().unwrap_or(1)))
            ),
            None => String::new(),
        }
    }

    /// Why the forward button does nothing at the last step.
    fn end_reason(&self) -> &'static str {
        match &self.subject {
            Some(Subject::LSystem { last, .. }) if *last >= 30 => "Generation 30 is the last",
            Some(Subject::LSystem { .. }) => {
                "This is the last generation: the next one would pass the limit of \
                 1,048,576 lines, or would not change"
            }
            Some(Subject::Ifs { points: false, .. }) => {
                "This is the last generation: the next would pass 262,144 copies, or every \
                 copy is already smaller than a pixel"
            }
            Some(Subject::Ifs { points: true, .. }) => {
                "The full picture: the chaos game's points by the million"
            }
            _ => "This is the iteration limit set in the Parameters tab",
        }
    }

    /// The Step bar, over the canvas's bottom-left corner. `keys` are the
    /// shortcuts shown in the tooltips: back, play, forward, close.
    /// Returns whether the bar's close button was pressed.
    pub fn bar_ui(
        &mut self,
        ctx: &egui::Context,
        canvas: Rect,
        doc: &mut Document,
        keys: [&str; 4],
        now: Instant,
    ) -> bool {
        if !self.is_open() {
            return false;
        }
        let [back, play, forward, close] = keys;
        let mut closed = false;
        let width = 420.0f32.min(canvas.width() - 24.0).max(160.0);
        let counter = self.counter();
        let last = self.last();
        egui::Area::new(egui::Id::unique("step-bar"))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(canvas.left_bottom() + Vec2::new(12.0, -12.0))
            .order(egui::Order::Foreground)
            .constrain_to(canvas)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(width);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Step").strong());
                        let labels = Labels {
                            keys: [back, play, forward],
                            anchor: "step:play",
                            speeds: 0.25..=60.0,
                        };
                        if let Some(p) = buttons(ui, &mut self.stepper, &labels) {
                            self.press(doc, p, now);
                        }
                        if ui
                            .button("✕")
                            .on_hover_text(format!("Leave Step mode ({close})"))
                            .clicked()
                        {
                            closed = true;
                        }
                    });
                    let r = ui.label(RichText::new(&counter).monospace());
                    if self.stepper.step >= last {
                        r.on_hover_text(self.end_reason());
                    }
                    if self.is_lsystem() {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button("✎ Trace")
                                .on_hover_text(
                                    "Draw this generation again line by line, as the turtle \
                                     draws it",
                                )
                                .clicked()
                            {
                                self.trace();
                            }
                            ui.checkbox(&mut self.by_age, "Color by age").on_hover_text(
                                "Newest lines brightest, older ones darker, like tree rings; \
                                 off uses the rule's own colors",
                            );
                            ui.checkbox(&mut self.ghost, "Ghost")
                                .on_hover_text("The last generation, faintly, under this one");
                            if ui
                                .checkbox(&mut self.fit_each, "Fit each generation")
                                .on_hover_text(
                                    "Frame every generation to fit; off keeps the frame of \
                                     the last one, so the drawing grows in place",
                                )
                                .changed()
                            {
                                self.frame(doc, true);
                            }
                        });
                    }
                    if self.is_ifs() {
                        let points = self.is_points();
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .selectable_label(!points, "Copies")
                                .on_hover_text(
                                    "Each step replaces every box by one smaller copy per map",
                                )
                                .clicked()
                            {
                                self.show_points(false, now);
                                self.press(doc, Pressed::Play, now);
                            }
                            if ui
                                .selectable_label(points, "Points")
                                .on_hover_text(
                                    "The chaos game: each step moves a point by one map picked \
                                     at random",
                                )
                                .clicked()
                            {
                                self.show_points(true, now);
                                self.press(doc, Pressed::Play, now);
                            }
                            if points {
                                ui.label(
                                    RichText::new("Click the canvas for a new start point")
                                        .small()
                                        .weak(),
                                );
                            } else {
                                ui.checkbox(&mut self.ghost, "Ghost")
                                    .on_hover_text("The last generation, faintly, under this one");
                                if ui
                                    .button("Refit box")
                                    .on_hover_text("Fit the starting box to the shape again")
                                    .clicked()
                                {
                                    self.refit_box(doc);
                                }
                            }
                        });
                    }
                    if let Some(note) = &self.note {
                        ui.label(RichText::new(note).small());
                    }
                });
            });
        closed
    }
}

/// Frames `bounds` as drawn fractals are framed.
fn set_frame(doc: &mut Document, bounds: [f64; 4]) {
    doc.frame_terms = crate::document::PLAIN_TERMS;
    // Room at the bottom for the bar, where a plant's trunk usually is.
    let mut b = pad(bounds);
    b[2] -= (b[3] - b[2]) * BAR_ROOM;
    doc.view = location_for(b).view();
    doc.sync_precise_center();
}

/// The box an IFS's copies start from (see [`start_box`]); the Rules
/// panel's flips turn a copy about its centre in this box.
pub fn start_box_of(system: &Ifs) -> Parallelogram {
    start_box(system)
}

/// The box an IFS's copies start from: its attractor's outline, padded
/// as its frame is (a square around the origin if it has none).
fn start_box(system: &Ifs) -> Parallelogram {
    Parallelogram::from_bounds(pad(system.bounds().unwrap_or([-1.0, 1.0, -1.0, 1.0])))
}

/// The extent of a box seen from the front: x min, x max, y min, y max.
fn outline(b: &Parallelogram) -> [f64; 4] {
    let c = b.corners();
    let xs = c.iter().map(|p| p[0]);
    let ys = c.iter().map(|p| p[1]);
    [
        xs.clone().fold(f64::MAX, f64::min),
        xs.fold(f64::MIN, f64::max),
        ys.clone().fold(f64::MAX, f64::min),
        ys.fold(f64::MIN, f64::max),
    ]
}

/// A share as a percentage, without needless decimals: 85%, 1%, 0.5%.
fn percent(share: f64) -> String {
    let p = share * 100.0;
    if p >= 1.0 || p == 0.0 {
        format!("{}%", p.round())
    } else {
        format!("{:.1}%", p)
    }
}

/// `n` with thousands separators: 1,048,576.
fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests;
