// SPDX-License-Identifier: GPL-3.0-or-later

//! Step mode (SPEC.md M11, `docs/specs/step.md`): a rule shown one
//! iteration at a time. An L-system grows a generation per step, in place,
//! with its newest lines brightest and the last generation as a faint
//! ghost; a formula fractal allows one more iteration per step.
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
use ff_core::lsystem::{Drawing, LSystem, Segment};
use ff_core::{PixelRecord, RecordFlags};
use ff_render::Scene;

use crate::document::{Document, Source};
use crate::stepper::{buttons, Labels, Pressed, Stepper};

/// Generations a second when an L-system plays.
pub const GENERATION_SPEED: f32 = 1.0;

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
}

/// Palette indices for drawing by age: brightest for the newest lines,
/// darker for older ones, and a dim one for the ghost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shades {
    /// The index for each age, newest first.
    pub by_age: [u32; AGE_SHADES],
    /// The index for the ghost of the last generation.
    pub ghost: u32,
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
        }
    }
}

/// Whether Step mode can step `doc`: an L-system, or a formula fractal.
pub fn offered(doc: &Document) -> bool {
    match doc.drawn() {
        Some(Drawn::LSystem { .. }) => true,
        Some(_) => false,
        None => true,
    }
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
    Shades {
        by_age,
        ghost: nearest(top[0] * 0.3),
    }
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
    /// Whether Step mode is open.
    pub fn is_open(&self) -> bool {
        self.subject.is_some()
    }

    /// Whether it is stepping an L-system.
    pub fn is_lsystem(&self) -> bool {
        matches!(self.subject, Some(Subject::LSystem { .. }))
    }

    /// The last step.
    pub fn last(&self) -> usize {
        match &self.subject {
            Some(Subject::LSystem { last, .. }) => *last as usize,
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
            Some(_) => return false,
            None => Subject::Formula {
                schedule: iteration_schedule(doc.max_iter()),
                before: (doc.base_max_iter, doc.auto_max_iter),
            },
        };
        self.stepper.speed = match subject {
            Subject::LSystem { .. } => GENERATION_SPEED,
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
        let Some(Subject::LSystem { system, cache, .. }) = &mut self.subject else {
            return Arc::new(Drawing::default());
        };
        if let Some((_, d)) = cache.iter().find(|(k, _)| *k == g) {
            return Arc::clone(d);
        }
        let d = Arc::new(system.draw(g, MAX_SEGMENTS));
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
            None => {}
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

    /// Builds the scene for the L-system step shown, if it changed.
    fn build(&mut self, doc: &Document) {
        if !self.is_lsystem() {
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
        let g = self.stepper.step.min(self.last()) as u32;
        let key = SceneKey {
            generation: g,
            ghost: self.ghost,
            by_age: self.by_age,
            shades,
            trace: self.trace,
        };
        if self.scene.as_ref().is_some_and(|(k, _)| *k == key) {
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
