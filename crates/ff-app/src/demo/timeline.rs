// SPDX-License-Identifier: GPL-3.0-or-later

//! A demo's timeline: the document at any time into any step.
//!
//! Every frame of a Showcase is computed from the step's starting document
//! and the time into the step, never accumulated frame by frame, so pausing,
//! seeking, replaying and a saved movie all show the same image at the same
//! time. Each step starts where the one before ended, with its own `load`
//! and `look` on top.
//!
//! Camera moves: `to` flies to a scene's location (only the location: the
//! type and colors stay); `at` is the point that ends in the middle, and
//! `zoom` multiplies the magnification on the way; `pan` moves by view
//! widths (x right, y up). The path is the movie exporter's
//! ([`ff_core::movie::ZoomPath`]): the zoom rate is steady and the target
//! glides into the middle as it arrives.

use ff_core::ir::Func;
use ff_core::movie::{Keyframe, ZoomPath};
use ff_core::{BigComplex, Complex};
use ff_formats::demo::{
    Camera, Demo, DemoKind, EvolverStep, SceneLibrary, Step, Target, Track, MAX_DEMO_CYCLE_SPEED,
};

use super::scene::{apply_look, blend_presets, scene_doc};
use crate::colors::wrap_cycle;
use crate::document::Document;
use crate::evolve::{self, Genes};
use crate::movie::keyframe_of;

/// Which parts of the app a step shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiState {
    /// The menu bar, toolbar and panels (a Showcase hides them).
    pub panels: bool,
    /// The status bar.
    pub status_bar: bool,
    /// Light (`Some(true)`) or dark theme while the demo plays; `None`
    /// keeps the user's.
    pub light_theme: Option<bool>,
}

/// Palette cycling during a step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CycleRun {
    /// Palette entries per second; negative runs backwards.
    pub speed: f32,
    /// The cycling position as the step starts.
    pub start: f32,
}

/// What a step shows besides one document filling the stage.
#[derive(Clone, Debug, Default)]
pub enum Special {
    /// One document fills the stage.
    #[default]
    None,
    /// Two scenes side by side: `left` stays still, and the plan's document
    /// (which the step's tracks move) is on the right.
    Split {
        /// The left scene.
        left: Box<Document>,
        /// Seconds before the step ends that the right side starts sliding
        /// over to fill the stage.
        expand: Option<f64>,
    },
    /// An evolver grid: generation `g` shows from `g × interval` seconds.
    Evolver {
        /// Cells per side.
        grid: u32,
        /// Seconds per generation.
        interval: f64,
        /// Each generation's cells: its parent first, then variations.
        generations: Vec<Vec<Document>>,
        /// The cell picked in each generation, the next one's parent.
        picks: Vec<usize>,
    },
    /// A formula typed in before its image appears.
    Typewriter {
        /// The formula's text.
        text: String,
        /// Seconds into the step typing starts.
        start: f64,
        /// Characters per second.
        chars_per_second: f64,
        /// Seconds into the step typing ends and the image appears.
        done_at: f64,
    },
}

/// Seconds at the end of each evolver generation that its pick is shown.
pub const PICK_SECONDS: f64 = 1.0;

impl Special {
    /// For an evolver: the generation showing `t` seconds into the step,
    /// and the cell picked from it once its pick is shown.
    pub fn evolver_at(&self, t: f64) -> Option<(usize, Option<usize>)> {
        let Special::Evolver {
            interval,
            generations,
            picks,
            ..
        } = self
        else {
            return None;
        };
        let n = generations.len().max(1);
        let k = (t.max(0.0) / interval.max(1e-3)).floor();
        let g = (k.min(1e9) as usize).min(n - 1);
        let end = (g as f64 + 1.0) * interval;
        let picking = t >= end - PICK_SECONDS.min(interval * 0.5) || k as usize >= n;
        Some((g, picking.then(|| picks[g])))
    }

    /// For a typewriter: the characters typed `t` seconds into the step.
    pub fn typed(&self, t: f64) -> Option<(&str, usize)> {
        let Special::Typewriter {
            text,
            start,
            chars_per_second,
            ..
        } = self
        else {
            return None;
        };
        let n = ((t - start).max(0.0) * chars_per_second).floor();
        Some((text, (n.min(1e9) as usize).min(text.chars().count())))
    }
}

/// One step, worked out ahead.
#[derive(Clone, Debug)]
pub struct Plan {
    /// The document as the step starts, after its `load` and `look`.
    pub start: Document,
    /// Seconds the step lasts (a Tour step's is 0: it waits for the user).
    pub duration: f64,
    /// The camera move and the seconds it takes.
    pub camera: Option<(ZoomPath, f64)>,
    /// Cycling while the step plays.
    pub cycle: Option<CycleRun>,
    /// When each caption appears, seconds into the step (a caption that
    /// waits for a magnification gets the time the camera reaches it).
    pub caption_at: Vec<f64>,
    /// What the step shows of the app.
    pub ui: UiState,
    /// A split screen, an evolver grid or a formula being typed.
    pub special: Special,
}

/// Every step of a demo, worked out ahead.
#[derive(Clone, Debug)]
pub struct Timeline {
    /// One plan per step.
    pub plans: Vec<Plan>,
    /// Calmer demos: the show plays at [`CALM_SPEED`] and cuts become
    /// crossfades of [`CALM_CROSSFADE`] seconds (show time).
    pub calmer: bool,
}

/// How fast a calmer show plays: every camera move, palette cycle and
/// morph at half speed.
pub const CALM_SPEED: f64 = 0.5;

/// Seconds of show time a calmer show crossfades where it would cut (twice
/// that on the clock).
pub const CALM_CROSSFADE: f64 = 1.0;

/// Fastest cycling a demo can ask for, by its sign.
fn capped(speed: f32, direction: f32) -> f32 {
    let s = if speed.is_finite() { speed.abs() } else { 0.0 };
    s.min(MAX_DEMO_CYCLE_SPEED) * if direction < 0.0 { -1.0 } else { 1.0 }
}

impl Timeline {
    /// Works out every step of `demo`. `first` is the document a demo
    /// whose first step loads nothing starts from.
    pub fn build(demo: &Demo, scenes: &SceneLibrary, first: &Document) -> Result<Self, String> {
        let showcase = demo.kind == DemoKind::Showcase;
        let mut doc = first.clone();
        let mut ui = UiState {
            panels: !showcase,
            status_bar: !showcase,
            light_theme: None,
        };
        let mut cycle: Option<CycleRun> = None;
        let mut plans = Vec::with_capacity(demo.steps.len());
        for step in &demo.steps {
            if let Some(load) = &step.load {
                let keep = doc.colors.cycle;
                doc = scene_doc(scenes, &load.name)?;
                doc.colors.cycle = keep;
            }
            if let Some(look) = &step.look {
                apply_look(&mut doc, look);
            }
            let mut special = Special::None;
            if let (Some(split), true) = (&step.split, showcase) {
                let scene = |name: &str| -> Result<Document, String> {
                    let mut d = scene_doc(scenes, name)?;
                    d.colors.cycle = doc.colors.cycle;
                    if let Some(look) = &step.look {
                        apply_look(&mut d, look);
                    }
                    Ok(d)
                };
                let left = scene(&split.left.name)?;
                doc = scene(&split.right.name)?;
                special = Special::Split {
                    left: Box::new(left),
                    expand: split.expand,
                };
            }
            if let (Some(e), true) = (&step.evolver, showcase) {
                special = evolver_plan(e, &doc, demo.seed, plans.len());
            }
            if let (Some(tw), true) = (&step.typewriter, showcase) {
                let text = scenes
                    .formula_text(&tw.formula.name)
                    .ok_or_else(|| format!("no formula `{}` to type", tw.formula.name))?;
                let text = text.trim().to_string();
                special = Special::Typewriter {
                    done_at: tw.done_at(&text),
                    start: tw.start,
                    chars_per_second: tw.chars_per_second,
                    text,
                };
            }
            if let Some(u) = &step.ui {
                if let Some(p) = u.panels {
                    ui.panels = p;
                }
                if let Some(s) = u.status_bar {
                    ui.status_bar = s;
                }
                if u.light_theme.is_some() {
                    ui.light_theme = u.light_theme;
                }
            }
            cycle = match &step.cycle {
                Some(c) if c.on => Some(CycleRun {
                    speed: capped(c.speed, c.direction),
                    start: doc.colors.cycle,
                }),
                Some(_) => None,
                None => cycle.map(|run| CycleRun {
                    start: doc.colors.cycle,
                    ..run
                }),
            };
            let duration = if showcase {
                step.duration.unwrap_or(0.0).max(0.0)
            } else {
                0.0
            };
            let camera = match &step.camera {
                Some(c) if showcase => Some(camera_path(c, &doc, scenes, duration)?),
                _ => None,
            };
            let mut plan = Plan {
                start: doc.clone(),
                duration,
                camera,
                cycle,
                caption_at: Vec::new(),
                ui,
                special,
            };
            plan.caption_at = step
                .captions
                .iter()
                .map(|c| match (c.at, c.at_mag) {
                    (Some(at), _) => at,
                    (None, Some(mag)) => plan.time_of_mag(mag),
                    (None, None) => 0.0,
                })
                .collect();
            // The next step starts where this one ends.
            doc = plan.doc_at(step, duration);
            plans.push(plan);
        }
        Ok(Self {
            plans,
            calmer: false,
        })
    }

    /// The document `t` seconds into step `i` of `demo`.
    pub fn doc_at(&self, demo: &Demo, i: usize, t: f64) -> Document {
        self.plans[i].doc_at(&demo.steps[i], t)
    }

    /// Show seconds per second on the clock (below 1 when calmer).
    pub fn speed(&self) -> f64 {
        if self.calmer {
            CALM_SPEED
        } else {
            1.0
        }
    }

    /// The whole demo's length in seconds of show time (a Tour's is 0); on
    /// the clock, divide by [`Timeline::speed`].
    pub fn total(&self) -> f64 {
        self.plans.iter().map(|p| p.duration).sum()
    }

    /// Seconds from the demo's start to step `i`'s start.
    pub fn start_of(&self, i: usize) -> f64 {
        self.plans[..i.min(self.plans.len())]
            .iter()
            .map(|p| p.duration)
            .sum()
    }

    /// The step and the time into it `t` seconds after the demo starts
    /// (the end of the last step after the end).
    pub fn locate(&self, t: f64) -> (usize, f64) {
        let mut left = if t.is_finite() { t.max(0.0) } else { 0.0 };
        let last = self.plans.len().saturating_sub(1);
        for (i, p) in self.plans.iter().enumerate() {
            if left < p.duration || i == last {
                return (i, left.min(p.duration));
            }
            left -= p.duration;
        }
        (0, 0.0)
    }
}

impl Plan {
    /// The document `t` seconds into the step.
    pub fn doc_at(&self, step: &Step, t: f64) -> Document {
        let t = if t.is_finite() {
            t.clamp(0.0, self.duration)
        } else {
            0.0
        };
        if let Some((g, pick)) = self.special.evolver_at(t) {
            if let Special::Evolver { generations, .. } = &self.special {
                let cell = pick.unwrap_or(0).min(generations[g].len() - 1);
                let mut d = generations[g][cell].clone();
                if let Some(run) = self.cycle {
                    d.colors.cycle = run.start + run.speed * t as f32;
                    wrap_cycle(&mut d.colors, d.palette.len());
                }
                return d;
            }
        }
        let mut d = self.start.clone();
        if let Some((path, seconds)) = &self.camera {
            let u = if *seconds > 0.0 { t / seconds } else { 1.0 };
            let shot = path.at(u.clamp(0.0, 1.0));
            d.view = shot.view();
            d.precise_center = shot.center;
            d.frame_terms[1] = shot.rotation;
        }
        for track in &step.animate {
            apply_track(&mut d, &self.start, track, t, self.duration);
        }
        if let Some(run) = self.cycle {
            d.colors.cycle = run.start + run.speed * t as f32;
            wrap_cycle(&mut d.colors, d.palette.len());
        }
        d
    }

    /// When the camera first reaches magnification `mag` (the step's end if
    /// it never does).
    pub fn time_of_mag(&self, mag: f64) -> f64 {
        let Some((path, seconds)) = &self.camera else {
            return 0.0;
        };
        let seconds = seconds.min(self.duration);
        const SAMPLES: u32 = 512;
        for k in 0..=SAMPLES {
            let t = seconds * f64::from(k) / f64::from(SAMPLES);
            if path.at(t / seconds.max(1e-9)).mag >= mag {
                return t;
            }
        }
        self.duration
    }
}

/// Sets an L-system's order (its first parameter) and fits the view to it.
pub fn set_order(d: &mut Document, order: f64) {
    let mut p = d.drawn_params();
    p[0] = order.round().clamp(0.0, 30.0);
    d.set_drawn_params(p);
    d.refit_drawn();
}

/// Breeds an evolver step's generations from `parent`. Every choice comes
/// from the demo's seed and the step's place, so it is the same every time.
fn evolver_plan(e: &EvolverStep, parent: &Document, seed: u64, index: usize) -> Special {
    let grid = e.grid.clamp(2, 6);
    let cells = (grid * grid) as usize;
    let mut rng = seed ^ (index as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut next = move || {
        // SplitMix64, as the evolver's own generator.
        rng = rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let mut parent = parent.clone();
    let mut generations = Vec::new();
    let mut picks = Vec::new();
    for _ in 0..e.generations.max(1) {
        let cells = evolve::generation(&parent, cells, Genes::default(), e.strength, next());
        // A variation, never the parent itself.
        let pick = 1 + (next() % (cells.len() as u64 - 1)) as usize;
        parent = cells[pick].clone();
        generations.push(cells);
        picks.push(pick);
    }
    Special::Evolver {
        grid,
        interval: e.interval,
        generations,
        picks,
    }
}

/// The camera move of a step that starts at `doc`.
pub(crate) fn camera_path(
    c: &Camera,
    doc: &Document,
    scenes: &SceneLibrary,
    duration: f64,
) -> Result<(ZoomPath, f64), String> {
    let from = keyframe_of(doc);
    let mut to = match &c.to {
        Some(scene) => keyframe_of(&scene_doc(scenes, &scene.name)?),
        None => from.clone(),
    };
    let limbs = to.center.frac_limbs().max(1);
    if let Some([x, y]) = c.at {
        to.center = BigComplex::from_complex(Complex::new(x, y), limbs);
    }
    if let Some([dx, dy]) = c.pan {
        // In view widths of the 4:3 reference frame.
        let width = doc.view.frame_height() * 4.0 / 3.0;
        let moved = to.center.to_complex() + Complex::new(dx * width, dy * width);
        to.center = BigComplex::from_complex(moved, limbs);
    }
    let mut mag = to.mag;
    if let Some(z) = c.zoom {
        mag *= z;
    }
    let to = Keyframe::new(to.center, mag, to.rotation);
    let path = ZoomPath::new(vec![from, to], c.ease.unwrap_or(0.0))?;
    let seconds = c.seconds.unwrap_or(duration).max(0.0);
    Ok((path, seconds))
}

/// Applies one track to `d`; `scene` holds the values a track without
/// `from` starts at.
fn apply_track(d: &mut Document, scene: &Document, track: &Track, t: f64, duration: f64) {
    let pair = |c: Complex| [c.re, c.im];
    match track.target {
        Target::Param(k) => {
            let [re, im] = track.pair_at(t, duration, pair(scene.params.p[k]));
            d.params.p[k] = Complex::new(re, im);
        }
        Target::JuliaC => {
            let [re, im] = track.pair_at(t, duration, pair(scene.params.p[0]));
            d.params.p[0] = Complex::new(re, im);
        }
        Target::Density => {
            d.colors.density = track.number_at(t, duration, f64::from(scene.colors.density)) as f32;
        }
        Target::Offset => {
            d.colors.offset = track.number_at(t, duration, f64::from(scene.colors.offset)) as f32;
        }
        Target::Palette => {
            let names = track.names();
            if let Some((i, j, u)) = track.list_at(t) {
                blend_presets(d, &names[i], &names[j], u);
            }
        }
        Target::Function(slot) => {
            let names = track.names();
            if let Some((i, j, u)) = track.list_at(t) {
                let name = if u < 0.5 { &names[i] } else { &names[j] };
                if let Some(f) = Func::FN_CHOICES.into_iter().find(|f| f.name() == name) {
                    d.params.fns[slot] = f;
                }
            }
        }
        Target::DrawnOrder => {
            let scene_order = scene.drawn_params()[0];
            let order = if track.steps() {
                track.steps_at(t, scene_order).0
            } else {
                track.number_at(t, duration, scene_order)
            }
            .round()
            .clamp(0.0, 30.0);
            let mut p = d.drawn_params();
            p[0] = order;
            d.set_drawn_params(p);
            d.refit_drawn();
        }
        Target::MaxIter => {
            let n = track.number_at(t, duration, f64::from(scene.base_max_iter));
            d.base_max_iter = n.round().clamp(2.0, 10_000_000.0) as u32;
            d.params.max_iter = d.base_max_iter;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_formats::demo;

    fn sample() -> (Demo, SceneLibrary) {
        let (d, s, warnings) = demo::open("sample").unwrap();
        assert!(warnings.is_empty());
        (d, s)
    }

    #[test]
    fn the_sample_flies_into_its_valley() {
        let (d, s) = sample();
        let tl = Timeline::build(&d, &s, &Document::default()).unwrap();
        assert_eq!(tl.plans.len(), 3);
        let start = tl.doc_at(&d, 0, 0.0);
        assert_eq!(start.palette_name, "Forge");
        assert_eq!(start.colors.mode, ff_color::ColorMode::LogSmooth);
        assert!((start.view.mag - 0.6666667).abs() < 1e-6);
        // The glide ends exactly on the Seahorse scene's location.
        let end = tl.doc_at(&d, 1, 9.0);
        assert!((end.view.mag - 160.0).abs() < 1e-9, "{}", end.view.mag);
        assert!((end.view.center.re - -0.7453).abs() < 1e-12);
        assert!((end.view.center.im - 0.1127).abs() < 1e-12);
        // ...and the next step starts there.
        let next = tl.doc_at(&d, 2, 0.0);
        assert!(!end.differs_from(&next));
        // Halfway, the magnification is between the two (a steady zoom).
        let mid = tl.doc_at(&d, 1, 4.5);
        assert!(
            mid.view.mag > 2.0 && mid.view.mag < 100.0,
            "{}",
            mid.view.mag
        );
        // The panels come back for the last step.
        assert!(!tl.plans[0].ui.panels && !tl.plans[1].ui.panels);
        assert!(tl.plans[2].ui.panels);
    }

    #[test]
    fn frames_are_computed_not_accumulated() {
        let (d, s) = sample();
        let tl = Timeline::build(&d, &s, &Document::default()).unwrap();
        let a = tl.doc_at(&d, 1, 3.25);
        let _ = tl.doc_at(&d, 1, 8.0);
        let b = tl.doc_at(&d, 1, 3.25);
        assert_eq!(a, b);
    }

    #[test]
    fn tracks_cycling_and_captions_follow_the_clock() {
        let text = r#"
[demo]
id = "t"
title = "Tracks"
kind = "showcase"
par = "t.par"

[[step]]
name = "One"
load = "Whole"
duration = 10.0
cycle = { on = true, speed = 200.0, direction = -1.0 }
camera = { zoom = 1000.0, at = [-0.75, 0.1] }
captions = [{ text = "Deep", at_mag = 10.0 }]
animate = [
  { target = "colors.density", from = 1.0, to = 3.0 },
  { target = "palette", to = ["Forge", "Ice"], every = 4.0, blend = 2.0 },
  { target = "params.p1", from = [0.0, 0.0], to = [1.0, -1.0], curve = "linear" },
]
"#;
        let par = "Whole {\n reset type=mandel center-mag=-0.5/0/0.6666667\n}\n";
        let (d, s, _) = demo::load(Some("t.ffdemo"), text, Some("t.par"), Some(par)).unwrap();
        let tl = Timeline::build(&d, &s, &Document::default()).unwrap();
        let plan = &tl.plans[0];
        // Cycling is capped for photosensitive viewers and runs backwards.
        assert_eq!(plan.cycle.unwrap().speed, -MAX_DEMO_CYCLE_SPEED);
        let half = tl.doc_at(&d, 0, 5.0);
        assert!((half.colors.density - 2.0).abs() < 1e-6);
        assert!((half.params.p[0].re - 0.5).abs() < 1e-9);
        // Forge blends into Ice over the last 2 s of its 4...
        assert_eq!(tl.doc_at(&d, 0, 3.0).palette_name, "Forge to Ice");
        // ...and from then on it is Ice.
        assert_eq!(tl.doc_at(&d, 0, 6.0).palette_name, "Ice");
        // The caption waits for the camera to pass 10× magnification.
        let at = plan.caption_at[0];
        assert!(at > 0.0 && at < 10.0, "{at}");
        assert!(tl.doc_at(&d, 0, at).view.mag >= 10.0);
        assert!(tl.doc_at(&d, 0, (at - 0.1).max(0.0)).view.mag < 10.0);
    }
}
