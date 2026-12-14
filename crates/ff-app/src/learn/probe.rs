// SPDX-License-Identifier: GPL-3.0-or-later

//! The point probe (SPEC.md M9b): one pixel's orbit, step by step, worked
//! out the way the picture worked out that pixel, so that what the probe
//! says about the pixel's color is true of it.
//!
//! - Views drawn in `f32` are probed with the CPU interpreter in `f32`,
//!   which mirrors the GPU code operation for operation, at the pixel's
//!   centre as the GPU computes it. The pixel is also run in `f64`: where
//!   the two disagree about its fate the point is on a knife edge, and the
//!   probe says so.
//! - Deep views are probed at full precision: the pixel's centre is iterated
//!   as `ff_core::deep` makes its reference orbits.
//! - An orbit that stays is followed past the iteration limit, if need be,
//!   to find the cycle it settles into.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ff_color::{ColorMode, ColorSettings};
use ff_core::coloring::classic_index;
use ff_core::deep::{self, DeepSettings};
use ff_core::explain::{short_number, Form};
use ff_core::ir::VarKind;
use ff_core::{
    BailoutTest, BigComplex, Complex, FeComplex, FloatExp, InsideMode, InsideTrack, OutsideMode,
    PixelRecord, PrecisionMode, Program, RecordFlags,
};
use ff_formula::{Interpreter, PixelInput, PixelOutcome, Walk};
use ff_render::{FormulaParams, PerturbParams};

use super::subject;
use crate::document::{Document, Source};

/// Most values of an orbit the probe keeps.
pub const ORBIT_CAP: usize = 100_000;

/// Most rows of the formula variable table.
pub const TABLE_CAP: usize = 10_000;

/// The longest cycle the probe looks for.
pub const MAX_PERIOD: usize = 4096;

/// An orbit that stays is followed for at least this many values in all
/// (past the iteration limit if need be) to find its cycle.
const SEARCH_LEN: usize = 50_000;

/// The cycle search looks this far first: most orbits have settled by
/// then, and only the rest are followed to [`SEARCH_LEN`].
const FIRST_SEARCH_LEN: usize = 2_000;

/// Two values of an orbit are the same point of a cycle when they are this
/// close, relative to the size of the orbit.
const CYCLE_TOLERANCE: f64 = 1e-9;

/// A cycle whose multiplier is within this of 1 (on a log scale) is neither
/// clearly attracting nor clearly repelling: its point is on or very near an
/// edge.
const NEUTRAL: f64 = 1e-3;

/// Everything a probe needs, owned, so that it can run on a worker thread.
#[derive(Clone, Debug)]
pub struct ProbeJob {
    /// The type's program (`fn` slots unbound).
    pub program: Arc<Program>,
    /// The picture's parameters, pixel map and frame, as the canvas renders it.
    pub params: FormulaParams,
    /// The pixel, in canvas pixels.
    pub pixel: [u32; 2],
    /// For a deep view: its settings and the pixel's centre at full precision.
    pub deep: Option<(DeepSettings, BigComplex)>,
    /// The view's centre at full precision: the probe's points are kept as
    /// differences from it, so that they can be placed on any view.
    pub origin: BigComplex,
    /// The kind of picture.
    pub form: Form,
    /// `d` for `z^d + c` from the critical point, without a start offset.
    pub unicritical: Option<u32>,
    /// The built-in type's name.
    pub builtin: Option<&'static str>,
    /// Record every formula variable (user formulas).
    pub with_table: bool,
}

/// What happened to a pixel's orbit, as the picture computed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// Escaped after this many steps: the pixel's count.
    Escaped(u32),
    /// Stayed for the whole iteration limit.
    Stayed {
        /// The picture skipped the iterations: the point passed the quick
        /// test for the main cardioid and the period-2 disk.
        shortcut: bool,
        /// It escapes after this many steps, past the limit.
        later: Option<u32>,
    },
}

impl Fate {
    /// Whether the orbit escaped within the limit.
    pub fn escaped(self) -> bool {
        matches!(self, Fate::Escaped(_))
    }

    /// The escape step, or `max_iter` for an orbit that stayed.
    pub fn count(self, max_iter: u32) -> u32 {
        match self {
            Fate::Escaped(n) => n,
            Fate::Stayed { .. } => max_iter,
        }
    }
}

/// How the picture decides that an orbit is done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stop {
    /// The bailout test (`bailtest`).
    Bailout {
        /// The test.
        test: BailoutTest,
        /// The limit it compares with.
        limit: f64,
    },
    /// Newton's method: `z` comes close enough to a root.
    Root,
    /// The formula's own test.
    Formula,
}

/// Why the picture stopped following a pixel's orbit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ending {
    /// It passed the bailout test.
    Escaped,
    /// Newton's method came close enough to a root.
    Root,
    /// Newton's method can't take a step: `z` is at (or extremely near) 0,
    /// where the slope is flat.
    Flat,
    /// It came close enough to 1, where the magnet types stop.
    One,
    /// The formula's own test stopped it.
    Formula,
    /// `inside=epscross`: it came near an axis.
    Axis {
        /// The real axis (`|im z|` under the proximity), else the imaginary
        /// axis.
        real: bool,
        /// The step, when the probe followed the orbit that far.
        step: Option<u32>,
        /// The proximity setting.
        within: f64,
    },
    /// It went on for the whole limit.
    Limit,
    /// The picture skipped it: it passed the quick test for the main
    /// cardioid and the period-2 disk.
    Shortcut,
    /// `inside=startrail`: every orbit goes on for the whole limit, with no
    /// escape test.
    Unchecked,
}

/// How a cycle treats the orbits near it, from its multiplier: the product
/// of the map's derivative around the cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pull {
    /// It pulls them in: nearby orbits fall into it.
    Attracting,
    /// It barely pulls them in or pushes them away: the point is on or very
    /// near an edge.
    Neutral,
    /// It pushes them away: an orbit stays on it only by landing on it
    /// exactly.
    Repelling,
}

/// How the cycle `points` of `z^d + c` treats the orbits near it.
pub fn pull(points: &[Complex], d: u32) -> Pull {
    let log: f64 = points
        .iter()
        .map(|z| f64::from(d).ln() + f64::from(d.saturating_sub(1)) * z.norm().ln())
        .sum();
    if log < -NEUTRAL {
        Pull::Attracting
    } else if log > NEUTRAL {
        Pull::Repelling
    } else {
        Pull::Neutral
    }
}

/// The cycle an orbit settles into.
#[derive(Clone, Debug, PartialEq)]
pub struct Cycle {
    /// How many points it has.
    pub period: u32,
    /// The step from which the orbit stays on it.
    pub from: usize,
    /// Its points, in the order the orbit visits them.
    pub points: Vec<Complex>,
    /// The same points minus the probe's origin (see [`Probe::deltas`]).
    pub deltas: Vec<FeComplex>,
    /// How it treats the orbits near it, for `z^d + c` (other maps: not
    /// known).
    pub pull: Option<Pull>,
}

/// A user formula's variables at each step.
#[derive(Clone, Debug, PartialEq)]
pub struct VarTable {
    /// Their names: `z` first, then the formula's own variables.
    pub names: Vec<String>,
    /// Their values after the initialization and after each step.
    pub rows: Vec<Vec<[f64; 2]>>,
}

/// What the probe found out about one pixel.
#[derive(Clone, Debug)]
pub struct Probe {
    /// The pixel, in canvas pixels.
    pub pixel: [u32; 2],
    /// The point iterated: the pixel's centre as the picture computed it.
    pub point: Complex,
    /// The point was iterated at full precision (a deep view).
    pub full_precision: bool,
    /// The kind of picture.
    pub form: Form,
    /// `z` at the start and after each step as the picture computed them, up
    /// to the iteration limit (and [`ORBIT_CAP`]), ending with the value
    /// that escaped if one did.
    pub orbit: Vec<FeComplex>,
    /// The orbit's values minus `origin`, at full precision in a deep view,
    /// to place them on the canvas.
    pub deltas: Vec<FeComplex>,
    /// The view's centre when the probe ran.
    pub origin: BigComplex,
    /// What happened to the pixel.
    pub fate: Fate,
    /// The iteration limit.
    pub max_iter: u32,
    /// The cycle the orbit settles into, if it stays and one was found.
    pub cycle: Option<Cycle>,
    /// For `z^d + c`: what the cycle says about the picture.
    pub unicritical: Option<u32>,
    /// The built-in type's name.
    pub builtin: Option<&'static str>,
    /// How the picture decides that an orbit is done.
    pub stop: Stop,
    /// Why the picture stopped following this orbit.
    pub ending: Ending,
    /// The orbit starts at the point itself (not one step on, as `julia`
    /// does, or at a start value, as the Mandelbrot form does).
    pub starts_at_point: bool,
    /// For an orbit that stops past the limit ([`Fate::Stayed`]'s `later`):
    /// why it stops there.
    pub later_ending: Option<Ending>,
    /// The formula's variables at each step (user formulas).
    pub table: Option<VarTable>,
    /// The pixel's record, as the picture's iterate pass writes it: the
    /// color pass colors the pixel from it.
    pub record: PixelRecord,
    /// Computed in `f64`, the pixel's fate is different: a knife edge
    /// (views drawn in `f32` only).
    pub precise_fate: Option<Fate>,
    /// How long the probe took.
    pub took: Duration,
}

/// The probe of pixel `pixel` of `doc` drawn on a canvas of `size` pixels,
/// as the canvas renders it; `None` for drawn types and pixels off the
/// canvas.
pub fn job(doc: &Document, size: [u32; 2], pixel: [u32; 2]) -> Option<ProbeJob> {
    if doc.drawn().is_some() || pixel[0] >= size[0] || pixel[1] >= size[1] {
        return None;
    }
    let params = doc.formula_params(size);
    // The canvas's choice of arithmetic (`Canvas::start`).
    let auto = PrecisionMode::for_map(&params.map);
    let mode = match doc.precision {
        Some(PrecisionMode::CpuBignum) | None => auto,
        Some(forced) => forced,
    };
    let deep = match mode {
        PrecisionMode::PerturbationF32 | PrecisionMode::PerturbationFloatExp => {
            let name = doc.builtin().map_or("formula", |t| t.name);
            PerturbParams::for_type(name, &params.program, params.map, false)
                .ok()
                .map(|pp| {
                    let dc = deep::pixel_dc(FeComplex::ZERO, &params.map, pixel[0], pixel[1]);
                    (pp.settings, doc.precise_center.offset(dc))
                })
        }
        PrecisionMode::F32 | PrecisionMode::CpuBignum => None,
    };
    let (form, unicritical) = match doc.builtin() {
        Some(t) => {
            let form = subject::form(t);
            let offset = form == Form::Mandelbrot && doc.params.p[0] != Complex::ZERO;
            let d = subject::unicritical(t, &doc.params.p).filter(|_| !offset);
            (form, d)
        }
        None => (Form::Formula, None),
    };
    Some(ProbeJob {
        program: doc.program(),
        params,
        pixel,
        deep,
        origin: doc.precise_center.clone(),
        form,
        unicritical,
        builtin: doc.builtin().map(|t| t.name),
        with_table: matches!(doc.source, Source::Formula { .. }),
    })
}

/// Runs a probe.
pub fn run(job: &ProbeJob) -> Probe {
    let start = Instant::now();
    let fp = &job.params;
    let max_iter = fp.program.effective_max_iter().max(1);
    let limit_len = (max_iter as usize).min(ORBIT_CAP);
    let search_len = limit_len.clamp(SEARCH_LEN, ORBIT_CAP);
    let worked = match &job.deep {
        None => run_f32(job, max_iter, limit_len, search_len),
        Some((settings, point)) => run_full(job, settings, point, max_iter, search_len),
    };
    let origin = job.origin.to_complex();
    let cycle = match worked.fate {
        Fate::Stayed { later: None, .. } if !worked.search_escaped => {
            find_cycle(&worked.search, MAX_PERIOD, CYCLE_TOLERANCE).map(|mut c| {
                let p = c.points.len();
                c.deltas = match &worked.search_deltas {
                    Some(d) => d[d.len() - p..].to_vec(),
                    None => c.points.iter().map(|&z| delta(z, origin)).collect(),
                };
                c.pull = job.unicritical.map(|d| pull(&c.points, d));
                c
            })
        }
        _ => None,
    };
    let stop = if job.program.uses_bailtest() {
        Stop::Bailout {
            test: fp.program.bailout_test,
            limit: fp.program.bailout,
        }
    } else if job.form == Form::Newton {
        Stop::Root
    } else {
        Stop::Formula
    };
    let ending = ending(job, stop, &worked);
    let later_ending = match worked.fate {
        Fate::Stayed { later: Some(_), .. } => {
            worked.search.last().map(|&z| stopped(job, stop, z, false))
        }
        _ => None,
    };
    let starts_at_point = worked.orbit.first().is_some_and(|z| {
        (z.to_complex() - worked.point).norm() <= 1e-12 * (1.0 + worked.point.norm())
    });
    let deltas = match worked.search_deltas {
        Some(d) => d[..worked.orbit.len()].to_vec(),
        None => worked
            .orbit
            .iter()
            .map(|z| delta(z.to_complex(), origin))
            .collect(),
    };
    Probe {
        pixel: job.pixel,
        point: worked.point,
        full_precision: job.deep.is_some(),
        form: job.form,
        orbit: worked.orbit,
        deltas,
        origin: job.origin.clone(),
        fate: worked.fate,
        max_iter,
        cycle,
        unicritical: job.unicritical,
        builtin: job.builtin,
        stop,
        ending,
        starts_at_point,
        later_ending,
        table: worked.table,
        record: worked.record,
        precise_fate: worked.precise_fate,
        took: start.elapsed(),
    }
}

/// What one arithmetic worked out.
struct Worked {
    point: Complex,
    orbit: Vec<FeComplex>,
    fate: Fate,
    /// `z` where the picture stopped.
    end: Complex,
    /// `inside=epscross` stopped the orbit: near the real axis (else the
    /// imaginary one), at this step when the probe followed it that far.
    axis: Option<(bool, Option<u32>)>,
    record: PixelRecord,
    precise_fate: Option<Fate>,
    table: Option<VarTable>,
    /// The orbit as far as the cycle search follows it.
    search: Vec<Complex>,
    /// Whether that longer orbit escaped.
    search_escaped: bool,
    /// Its values minus the origin at full precision (deep views).
    search_deltas: Option<Vec<FeComplex>>,
}

/// Why the picture stopped following the orbit `worked`.
fn ending(job: &ProbeJob, stop: Stop, worked: &Worked) -> Ending {
    match worked.fate {
        Fate::Stayed { shortcut: true, .. } => Ending::Shortcut,
        Fate::Stayed { .. } => match worked.axis {
            Some((real, step)) => Ending::Axis {
                real,
                step,
                within: job.params.program.proximity,
            },
            None if job.params.program.inside_track == InsideTrack::StarTrail => Ending::Unchecked,
            None => Ending::Limit,
        },
        Fate::Escaped(_) => stopped(job, stop, worked.end, job.deep.is_none()),
    }
}

/// Why the picture stopped an orbit at `end`, worked out in `f32`
/// (`in_f32`) or `f64`.
fn stopped(job: &ProbeJob, stop: Stop, end: Complex, in_f32: bool) -> Ending {
    match stop {
        Stop::Bailout { test, limit } if bailout_passed(test, limit, end, in_f32) => {
            Ending::Escaped
        }
        Stop::Bailout { .. }
            if job.builtin.is_some_and(|n| n.starts_with("magnet"))
                && (end - Complex::new(1.0, 0.0)).norm() < 0.01 =>
        {
            Ending::One
        }
        // The Newton types stop where `z^(n-1)` is too small to divide by.
        Stop::Root if end.norm() < 1e-3 => Ending::Flat,
        Stop::Root => Ending::Root,
        _ => Ending::Formula,
    }
}

/// Whether `z` passes the bailout test, worked out as the picture works it
/// out: in `f32`, or in `f64` for deep views.
fn bailout_passed(test: BailoutTest, limit: f64, z: Complex, in_f32: bool) -> bool {
    macro_rules! passed {
        ($t:ty) => {{
            let b = limit as $t;
            let (re, im) = (z.re as $t, z.im as $t);
            let (x2, y2) = (re * re, im * im);
            match test {
                BailoutTest::Mod => x2 + y2 >= b,
                BailoutTest::Real => x2 >= b,
                BailoutTest::Imag => y2 >= b,
                BailoutTest::Or => x2 >= b || y2 >= b,
                BailoutTest::And => x2 >= b && y2 >= b,
                BailoutTest::Manh => {
                    let m = re.abs() + im.abs();
                    m * m >= b
                }
                BailoutTest::Manr => {
                    let m = re + im;
                    m * m >= b
                }
            }
        }};
    }
    if in_f32 {
        passed!(f32)
    } else {
        passed!(f64)
    }
}

/// `z - origin` as a floatexp number.
fn delta(z: Complex, origin: Complex) -> FeComplex {
    FeComplex::from_complex(z - origin)
}

fn fe(z: [f64; 2]) -> FeComplex {
    FeComplex::from_complex(Complex::new(z[0], z[1]))
}

/// The fate a walk shows, with the limit `max_iter`.
fn walk_fate(walk: &Walk, max_iter: u32) -> Option<u32> {
    let steps = walk.z.len().saturating_sub(1) as u32;
    (walk.stopped && steps > max_iter.saturating_sub(1)).then_some(steps)
}

fn run_f32(job: &ProbeJob, max_iter: u32, limit_len: usize, search_len: usize) -> Worked {
    let fp = &job.params;
    let [col, row] = job.pixel;
    let c = fp.map.pixel_f32(col, row);
    let input = PixelInput {
        pixel: [f64::from(c[0]), f64::from(c[1])],
        col,
        row,
    };
    let mut it32 = Interpreter::<f32>::new(&job.program, &fp.program, &fp.frame);
    let outcome = it32.run(&input);
    let orbit = it32.walk(&input, limit_len - 1, false);
    let axis = (fp.program.inside_track == InsideTrack::AxisCross
        && !outcome.escaped
        && !outcome.interior_shortcut
        && outcome.data[0] >= 1.0)
        .then(|| {
            let step = (orbit.axis != 0).then(|| (orbit.z.len() - 1) as u32);
            (outcome.data[0] >= 2.0, step)
        });
    let table = job.with_table.then(|| {
        let walk = it32.walk(&input, limit_len.min(TABLE_CAP) - 1, true);
        var_table(it32.program(), walk)
    });
    let mut it64 = Interpreter::<f64>::new(&job.program, &fp.program, &fp.frame);
    let precise = it64.run(&input);
    let first = limit_len.max(FIRST_SEARCH_LEN).min(search_len);
    let mut search = it64.walk(&input, first - 1, false);
    let settled = |w: &Walk| {
        let z: Vec<Complex> = w.z.iter().map(|z| Complex::new(z[0], z[1])).collect();
        find_cycle(&z, MAX_PERIOD, CYCLE_TOLERANCE).is_some()
    };
    if first < search_len && !search.stopped && !settled(&search) {
        search = it64.walk(&input, search_len - 1, false);
    }
    let fate = if outcome.escaped {
        Fate::Escaped(outcome.count)
    } else {
        Fate::Stayed {
            shortcut: outcome.interior_shortcut,
            later: walk_fate(&search, max_iter),
        }
    };
    let precise_fate = if precise.escaped {
        Fate::Escaped(precise.count)
    } else {
        Fate::Stayed {
            shortcut: precise.interior_shortcut,
            later: None,
        }
    };
    let differs = precise.escaped != outcome.escaped
        || (outcome.escaped && precise.count.abs_diff(outcome.count) > 1);
    Worked {
        point: Complex::new(input.pixel[0], input.pixel[1]),
        orbit: orbit.z.into_iter().map(fe).collect(),
        fate,
        end: Complex::new(outcome.z[0], outcome.z[1]),
        axis,
        record: outcome.record(&fp.program),
        precise_fate: differs.then_some(precise_fate),
        table,
        search_deltas: None,
        search_escaped: search.stopped,
        search: search
            .z
            .into_iter()
            .map(|z| Complex::new(z[0], z[1]))
            .collect(),
    }
}

fn run_full(
    job: &ProbeJob,
    settings: &DeepSettings,
    point: &BigComplex,
    max_iter: u32,
    search_len: usize,
) -> Worked {
    let fp = &job.params;
    let deep::PointOrbit {
        values,
        deltas,
        escaped,
    } = deep::point_orbit(settings, point, search_len, Some(&job.origin));
    let steps = values.len() - 1;
    let fate = if escaped && steps < max_iter as usize {
        Fate::Escaped(steps as u32)
    } else if escaped {
        Fate::Stayed {
            shortcut: false,
            later: Some(steps as u32),
        }
    } else if values.len() >= max_iter as usize {
        Fate::Stayed {
            shortcut: false,
            later: None,
        }
    } else {
        // Stopped before the limit (a value too large to hold, or a limit
        // past the cap): full-precision iteration decides.
        match deep::bignum_pixel(settings, point) {
            (n, true) => Fate::Escaped(n),
            _ => Fate::Stayed {
                shortcut: false,
                later: None,
            },
        }
    };
    let orbit: Vec<FeComplex> = values[..values.len().min(max_iter as usize)].to_vec();
    let end = match fate {
        Fate::Escaped(n) => values[(n as usize).min(steps)],
        Fate::Stayed { .. } => *orbit.last().unwrap_or(&FeComplex::ZERO),
    };
    let z_end = end.to_complex();
    let c = if settings.formula.julia {
        settings.p1
    } else {
        point.to_complex()
    };
    // The record the perturbation shader writes (`perturb_main.wgsl`).
    let (smooth_z, smooth_extra) = smooth_tail(z_end, c, settings.formula.degree);
    let outcome = PixelOutcome {
        count: fate.count(max_iter),
        escaped: fate.escaped(),
        interior_shortcut: false,
        z: [z_end.re, z_end.im],
        root: 0.0,
        smooth_z,
        smooth_extra,
        data: [z_end.re, z_end.im],
        period_found: false,
    };
    Worked {
        point: point.to_complex(),
        orbit,
        fate,
        end: z_end,
        axis: None,
        record: outcome.record(&fp.program),
        precise_fate: None,
        table: None,
        search: values.iter().map(|v| v.to_complex()).collect(),
        search_deltas: Some(deltas),
        search_escaped: escaped,
    }
}

/// The perturbation shader's extra steps for smooth coloring, in `f32`.
fn smooth_tail(z: Complex, c: Complex, degree: u32) -> ([f64; 2], u32) {
    use ff_formula::interp::{SMOOTH_EXTRA_STEPS, SMOOTH_LIMIT, SMOOTH_TARGET};
    let (cr, ci) = (c.re as f32, c.im as f32);
    let (mut wr, mut wi) = (z.re as f32, z.im as f32);
    let mut extra = 0;
    while extra < SMOOTH_EXTRA_STEPS && wr * wr + wi * wi < SMOOTH_TARGET {
        let before = (wr, wi);
        let (mut pr, mut pi) = (wr, wi);
        for _ in 1..degree {
            (pr, pi) = (pr * wr - pi * wi, pr * wi + pi * wr);
        }
        (wr, wi) = (pr + cr, pi + ci);
        // NaN compares false, so it stops too.
        let below_limit = wr * wr + wi * wi < SMOOTH_LIMIT;
        if !below_limit {
            (wr, wi) = before;
            break;
        }
        extra += 1;
    }
    ([f64::from(wr), f64::from(wi)], extra)
}

/// `z` and the formula's own variables, from a walk that recorded them all.
fn var_table(program: &Program, walk: Walk) -> VarTable {
    let mut columns: Vec<usize> = Vec::new();
    columns.extend(program.vars.iter().position(|v| v.name == "z"));
    columns.extend(
        program
            .vars
            .iter()
            .enumerate()
            .filter(|(_, v)| v.kind == VarKind::User)
            .map(|(i, _)| i),
    );
    VarTable {
        names: columns
            .iter()
            .map(|&i| program.vars[i].name.clone())
            .collect(),
        rows: walk
            .vars
            .into_iter()
            .map(|row| columns.iter().map(|&i| row[i]).collect())
            .collect(),
    }
}

/// The cycle at the end of `orbit`: the smallest period `p` up to
/// `max_period` for which the last `2p` values are two copies of one cycle,
/// within `tolerance` of the orbit's size, and the step from which the orbit
/// stays on it.
pub fn find_cycle(orbit: &[Complex], max_period: usize, tolerance: f64) -> Option<Cycle> {
    let n = orbit.len();
    if n < 3
        || orbit
            .iter()
            .any(|z| !(z.re.is_finite() && z.im.is_finite()))
    {
        return None;
    }
    let tail = &orbit[n.saturating_sub(2 * max_period + 1)..];
    let size = tail
        .iter()
        .map(|z| z.norm())
        .fold(0.0, f64::max)
        .max(1e-300);
    let close = |a: Complex, b: Complex| (a - b).norm() <= tolerance * size;
    let last = n - 1;
    for p in 1..=max_period.min((n - 1) / 2) {
        if !close(orbit[last], orbit[last - p]) {
            continue;
        }
        if !(1..p).all(|k| close(orbit[last - k], orbit[last - k - p])) {
            continue;
        }
        let mut from = n - 2 * p;
        while from > 0 && close(orbit[from - 1], orbit[from - 1 + p]) {
            from -= 1;
        }
        return Some(Cycle {
            period: p as u32,
            from,
            points: orbit[n - p..].to_vec(),
            deltas: Vec::new(),
            pull: None,
        });
    }
    None
}

/// `n` steps, `1` step.
fn steps(n: u32) -> String {
    if n == 1 {
        "1 step".into()
    } else {
        format!("{} steps", group(n))
    }
}

/// `12345` as `12,345`.
fn group(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Why the pixel has its color, and the palette entry that colors it (when
/// one entry does), following the coloring mode as the color pass does.
/// The sentence follows one that tells what happened to the orbit, and
/// does not repeat it.
pub fn why_color(
    colors: &ColorSettings,
    rec: &PixelRecord,
    max_iter: u32,
    palette_len: usize,
) -> (String, Option<usize>) {
    let escaped = rec.flags().contains(RecordFlags::ESCAPED);
    let data = rec.data();
    let classic = |inside: Option<InsideMode>| {
        classic_index(
            inside,
            colors.outside,
            rec.count(),
            data,
            max_iter,
            colors.proximity,
        )
    };
    let entry_of = |i: u32| Some(colors.classic_entry_index(i, palette_len));
    if escaped {
        let n = rec.count();
        if colors.mode == ColorMode::Classic {
            let i = classic(None);
            let text = match colors.outside {
                OutsideMode::Iter if n.max(1) < 256 => format!(
                    "So this pixel gets color {i} of the palette, the color numbered by its step \
                     count."
                ),
                OutsideMode::Iter => format!(
                    "Past 255 the step count wraps around the palette (skipping color 0), so \
                     this pixel gets color {i}."
                ),
                OutsideMode::Real => format!(
                    "outside=real adds the real part of where it ended, plus 7, to its step \
                     count, giving color {i}."
                ),
                OutsideMode::Imag => format!(
                    "outside=imag adds the imaginary part of where it ended, plus 7, to its step \
                     count, giving color {i}."
                ),
                OutsideMode::Mult => format!(
                    "outside=mult multiplies its step count by the real part over the imaginary \
                     part of where it ended, giving color {i}."
                ),
                OutsideMode::Summ => format!(
                    "outside=summ adds both parts of where it ended to its step count, giving \
                     color {i}."
                ),
                OutsideMode::Atan => {
                    format!("outside=atan colors it by the angle of where it ended: color {i}.")
                }
                OutsideMode::Fmod => format!(
                    "outside=fmod colors it by how near 0 its orbit was the last time it came \
                     within the proximity setting: color {i}."
                ),
                OutsideMode::Tdis => format!(
                    "outside=tdis colors it by how far its orbit traveled in all: color {i}."
                ),
                OutsideMode::Color(k) => {
                    format!("outside=color gives every point like this one color {k}.")
                }
            };
            return (text, entry_of(i));
        }
        let s = rec.iter;
        let smooth = short_number(f64::from(s));
        let (v, text) = match colors.mode {
            ColorMode::Smooth => (
                Some(s),
                format!("Its smooth count, {smooth}, sets its place in the palette."),
            ),
            ColorMode::LogSmooth => (
                Some(s.max(1e-3).ln()),
                format!(
                    "The logarithm of its smooth count ({smooth}) sets its place in the palette, \
                     so colors change more slowly as counts grow."
                ),
            ),
            ColorMode::Distance => (
                None,
                "Its color shows how far it is from the set, estimated from how quickly the \
                 count changes between neighboring pixels."
                    .to_string(),
            ),
            ColorMode::Angle | ColorMode::Classic => {
                let turn = data[1].atan2(data[0]) / (2.0 * std::f32::consts::PI) + 0.5;
                let degrees =
                    (f64::from(data[1]).atan2(f64::from(data[0])).to_degrees() + 360.0) % 360.0;
                (
                    Some(turn),
                    format!(
                        "Its color shows which direction from 0 its orbit ended up in: \
                         {degrees:.0}°."
                    ),
                )
            }
        };
        let entry = v.map(|v| {
            let n = palette_len.max(1);
            let t = v * colors.density + colors.offset + colors.cycle / n as f32;
            (((t - t.floor()) * n as f32) as usize).min(n - 1)
        });
        return (text, entry);
    }
    if colors.mode != ColorMode::Classic && matches!(colors.inside, InsideMode::Color(_)) {
        return ("So it gets the inside color.".into(), None);
    }
    let i = classic(Some(colors.inside));
    let prox = short_number(f64::from(colors.proximity));
    let text = match colors.inside {
        InsideMode::Color(k) => format!("So it gets the inside color, {k}."),
        InsideMode::MaxIter => format!("So it gets the iteration limit's color, {i}."),
        InsideMode::Zmag => {
            format!("inside=zmag colors it by how far from 0 its orbit ended: color {i}.")
        }
        InsideMode::Bof60 => {
            format!("inside=bof60 colors it by its orbit's closest approach to 0: color {i}.")
        }
        // The picture records the step after the closest one, as Fractint.
        InsideMode::Bof61 => format!(
            "inside=bof61 colors it by the step at which its orbit came closest to 0 (step {}): \
             color {i}.",
            (data[1] as i64 - 1).max(0)
        ),
        InsideMode::EpsCross => match data[0] as i64 {
            1 => {
                format!("inside=epscross gives orbits that came near the imaginary axis color {i}.")
            }
            2 => format!("inside=epscross gives orbits that came near the real axis color {i}."),
            _ => format!(
                "Its orbit never came within {prox} of an axis, so inside=epscross gives it the \
                 limit's color, {i}."
            ),
        },
        InsideMode::StarTrail if data[0] >= 1.0 => format!(
            "inside=startrail colors it by how soon z comes back to nearly the same line through \
             0 as at step 1: color {i}."
        ),
        InsideMode::StarTrail => format!(
            "Within 16 steps z never came back to nearly the same line through 0 as at step 1, \
             so inside=startrail gives it color {i}."
        ),
        InsideMode::Period if data[0] >= 1.0 => format!(
            "inside=period colors it by the length of the cycle the picture found ({}): color \
             {i}.",
            data[0] as i64
        ),
        InsideMode::Period => format!(
            "inside=period found no cycle within the limit, so it gets the limit's color, {i}."
        ),
        InsideMode::Fmod => format!(
            "inside=fmod colors it by how near 0 its orbit was the last time it came within the \
             proximity setting: color {i}."
        ),
        InsideMode::Atan => {
            format!("inside=atan colors it by the angle of where its orbit ended: color {i}.")
        }
    };
    let entry = if colors.mode == ColorMode::Classic {
        entry_of(i)
    } else {
        // The smooth modes take the inside straight from the palette, not
        // cycled (`color.wgsl`).
        let n = palette_len.max(1);
        Some((i as usize * n / 256).min(n - 1))
    };
    (text, entry)
}

/// What passing the bailout test means, after "Its orbit escaped after
/// n steps:".
fn passed_phrase(test: BailoutTest, limit: f64) -> String {
    let r = short_number(limit.max(0.0).sqrt());
    match test {
        BailoutTest::Mod => format!("z's distance from 0 passed {r}, the escape radius"),
        BailoutTest::Real => format!("z's real part passed {r} in size"),
        BailoutTest::Imag => format!("z's imaginary part passed {r} in size"),
        BailoutTest::Or => format!("z's real or imaginary part passed {r} in size"),
        BailoutTest::And => format!("both parts of z passed {r} in size"),
        BailoutTest::Manh => format!("the sizes of z's two parts, added up, passed {r}"),
        BailoutTest::Manr => format!("z's two parts, added up, passed {r} in size"),
    }
}

/// A floatexp number to about three significant figures, past `f64`'s range
/// too (`1.2 × 10^-400`).
pub fn fe_number(x: FloatExp) -> String {
    let v = x.to_f64();
    if x.is_zero() || (v != 0.0 && v.is_finite()) {
        return short_number(v);
    }
    let l = (x.m.abs().log2() + f64::from(x.e)) * std::f64::consts::LOG10_2;
    let e = l.floor();
    let m = 10f64.powf(l - e) * x.m.signum();
    format!("{m:.1} × 10^{e:.0}")
}

/// A floatexp complex number, `0.31 − 1.02i`.
pub fn fe_complex(z: FeComplex) -> String {
    let (re, im) = z.parts();
    let minus = |s: String| match s.strip_prefix('-') {
        Some(rest) => format!("−{rest}"),
        None => s,
    };
    let sign = if im.m < 0.0 { '−' } else { '+' };
    format!("{} {sign} {}i", minus(fe_number(re)), fe_number(im.abs()))
}

/// `₀₁₂...`: `n` in subscript digits.
pub fn subscript(n: usize) -> String {
    const DIGITS: [char; 10] = ['₀', '₁', '₂', '₃', '₄', '₅', '₆', '₇', '₈', '₉'];
    n.to_string()
        .chars()
        .map(|c| DIGITS[c.to_digit(10).unwrap_or(0) as usize])
        .collect()
}

impl Probe {
    /// Why the pixel has its color with `colors`, and the palette entry that
    /// colors it (see [`why_color`]).
    pub fn why(&self, colors: &ColorSettings, palette_len: usize) -> (String, Option<usize>) {
        why_color(colors, &self.record, self.max_iter, palette_len)
    }

    /// The steps the picture computes for an orbit that goes on: one fewer
    /// than the limit, as in Fractint.
    pub fn computed(&self) -> u32 {
        self.max_iter.saturating_sub(1)
    }

    /// The escape radius, when the bailout test is a circle around 0.
    pub fn escape_radius(&self) -> Option<f64> {
        match self.stop {
            Stop::Bailout {
                test: BailoutTest::Mod,
                limit,
            } if limit > 0.0 => Some(limit.sqrt()),
            _ => None,
        }
    }

    /// Which point this is.
    fn point_line(&self) -> String {
        let point = fe_complex(FeComplex::from_complex(self.point));
        let z0 = self
            .orbit
            .first()
            .map(|&z| fe_complex(z))
            .unwrap_or_default();
        match self.form {
            Form::Mandelbrot if self.builtin == Some("burningship") => format!(
                "This point is c = {}: the picture flips the imaginary axis so the ship sails \
                 upright.",
                fe_complex(FeComplex::from_complex(Complex::new(
                    self.point.re,
                    -self.point.im
                )))
            ),
            Form::Mandelbrot => format!("This point is c = {point}."),
            Form::Julia if self.starts_at_point => format!(
                "This point is the starting value z{} = {point}.",
                subscript(0)
            ),
            Form::Julia if self.unicritical == Some(2) => format!(
                "This point is z = {point}. The picture takes the first step, z² + c, before it \
                 starts counting, so its orbit starts at z{} = {z0}.",
                subscript(0)
            ),
            Form::Julia => format!(
                "This point is z = {point}; the picture's orbit for it starts at z{} = {z0}.",
                subscript(0)
            ),
            Form::Newton => format!(
                "This point is the first guess, z{} = {point}.",
                subscript(0)
            ),
            _ => format!("This point is {point}."),
        }
    }

    /// The stop step, for an orbit the picture stopped.
    fn stopped_after(&self) -> String {
        steps(self.fate.count(self.max_iter))
    }

    /// What happened to the orbit, in a sentence.
    pub fn fate_line(&self) -> String {
        let n = self.stopped_after();
        match self.ending {
            Ending::Escaped => match self.stop {
                Stop::Bailout { test, limit } => {
                    format!(
                        "Its orbit escaped after {n}: {}.",
                        passed_phrase(test, limit)
                    )
                }
                _ => format!("Its orbit escaped after {n}."),
            },
            Ending::Root => format!(
                "Newton's method found a root after {n}: z got close enough to a solution that \
                 the picture stops there."
            ),
            Ending::Flat => format!(
                "Newton's method stopped after {n}: z is at (or extremely near) 0, where the \
                 slope is flat, so the method can't take a step."
            ),
            Ending::One => format!(
                "Its orbit reached 1 after {n}: this formula stops when z gets very close to 1, \
                 a point that pulls many orbits in."
            ),
            Ending::Formula => format!("The formula's own test stopped its orbit after {n}."),
            Ending::Axis { real, step, within } => format!(
                "Its orbit came within {} of the {} axis{}, so the picture stopped following it \
                 there (inside=epscross).",
                short_number(within),
                if real { "real" } else { "imaginary" },
                step.map(|k| format!(" at step {}", group(k)))
                    .unwrap_or_default()
            ),
            Ending::Limit => {
                let all = steps(self.computed());
                let base = match self.stop {
                    Stop::Bailout {
                        test: BailoutTest::Mod,
                        limit,
                    } => format!(
                        "Its orbit stayed within {} of 0 for all {all} the picture computes",
                        short_number(limit.max(0.0).sqrt())
                    ),
                    Stop::Bailout { .. } => {
                        format!("Its orbit never escaped in the {all} the picture computes")
                    }
                    Stop::Root => format!(
                        "Newton's method didn't find a root in the {all} the picture computes"
                    ),
                    Stop::Formula => format!(
                        "The formula's own test didn't stop its orbit in the {all} the picture \
                         computes"
                    ),
                };
                match self.fate {
                    Fate::Stayed { later: Some(k), .. } => {
                        let verb = match self.later_ending {
                            Some(Ending::Escaped) => "it escapes",
                            Some(Ending::Root) => "it finds a root",
                            Some(Ending::One) => "it reaches 1",
                            _ => "it stops",
                        };
                        format!(
                            "{base}, but {verb} after {}: raising Max iterations above {} \
                             should show it.",
                            steps(k),
                            group(k)
                        )
                    }
                    _ => format!("{base}."),
                }
            }
            Ending::Shortcut => "The picture skips iterating points like this one: a quick test \
                                 shows that c lies in the main cardioid or the period-2 disk, \
                                 where the orbit never escapes. The orbit shown here is worked \
                                 out anyway."
                .into(),
            Ending::Unchecked => format!(
                "With inside=startrail the picture doesn't test whether an orbit escapes: it \
                 follows every orbit for its first {}, all that this coloring uses.",
                steps(self.computed())
            ),
        }
    }

    /// What happened to the orbit, briefly (for the stepper).
    pub fn fate_short(&self) -> String {
        let n = self.stopped_after();
        let all = steps(self.computed());
        match self.ending {
            Ending::Escaped => format!("It escaped after {n}."),
            Ending::Root => format!("Newton's method found a root after {n}."),
            Ending::Flat => format!("Newton's method stopped after {n}: the slope at z is flat."),
            Ending::One => format!("It reached 1 after {n}."),
            Ending::Formula => format!("The formula stopped it after {n}."),
            Ending::Axis { real, step, within } => format!(
                "It came within {} of the {} axis{}.",
                short_number(within),
                if real { "real" } else { "imaginary" },
                step.map(|k| format!(" at step {}", group(k)))
                    .unwrap_or_default()
            ),
            Ending::Limit => match self.stop {
                Stop::Bailout { .. } => format!("It never escaped in {all}."),
                Stop::Root => format!("Newton's method found no root in {all}."),
                Stop::Formula => format!("The formula didn't stop it in {all}."),
            },
            Ending::Shortcut => {
                "The picture skipped it: c lies in the main cardioid or the period-2 disk.".into()
            }
            Ending::Unchecked => {
                format!("The picture followed it for {all} without testing for escape.")
            }
        }
    }

    /// The cycle the orbit settles into, and what that says about the point.
    fn cycle_lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        let Some(c) = &self.cycle else {
            return out;
        };
        let p = c.period;
        let when = if c.from == 0 {
            "from the start".to_string()
        } else if c.from < self.orbit.len() {
            format!("from step {}", group(c.from as u32))
        } else {
            format!("from step {}, past the limit", group(c.from as u32))
        };
        if c.pull == Some(Pull::Repelling) {
            out.push(if p == 1 {
                format!(
                    "Its orbit lands exactly on a single point, {when}, and stays there, but that \
                     point pushes nearby orbits away."
                )
            } else {
                format!(
                    "Its orbit lands exactly on a cycle of {p} points, {when}, and stays there, \
                     but that cycle pushes nearby orbits away."
                )
            });
            match self.form {
                Form::Mandelbrot => out.push(
                    "So c lies on the edge of the set rather than inside one of its parts (a \
                     Misiurewicz point)."
                        .into(),
                ),
                Form::Julia => out.push("So this point lies on the Julia set itself.".into()),
                _ => {}
            }
            return out;
        }
        let settles = if p == 1 {
            format!("It settles on a single point, {when}")
        } else {
            format!("It settles into a cycle of {p} points, {when}")
        };
        out.push(if c.pull == Some(Pull::Neutral) {
            let that = if p == 1 { "the point" } else { "the cycle" };
            format!("{settles}, but only just: {that} barely holds on to orbits near it.")
        } else {
            format!("{settles}.")
        });
        let Some(d) = self.unicritical else {
            return out;
        };
        let part = match (p, d) {
            (1, 2) => "the main cardioid, the part with period 1".to_string(),
            (1, _) => "the set's main body, the part with period 1".to_string(),
            _ => format!("a part of the set with period {p}"),
        };
        match (self.form, c.pull) {
            (Form::Mandelbrot, Some(Pull::Attracting)) => out.push(format!("So c lies in {part}.")),
            (Form::Mandelbrot, Some(Pull::Neutral)) => {
                out.push(format!("So c lies on or very near the edge of {part}."))
            }
            (Form::Julia, Some(Pull::Attracting)) => out.push(if p == 1 {
                "Every point inside this Julia set settles on this same point.".into()
            } else {
                "Every point inside this Julia set falls into this same cycle.".into()
            }),
            (Form::Julia, Some(Pull::Neutral)) => out.push(format!(
                "Orbits inside this Julia set settle only slowly: its c is very near an edge of \
                 the {}Mandelbrot set.",
                if d == 2 { "" } else { "matching " }
            )),
            _ => {}
        }
        out
    }

    /// The line under the stepper at `step`.
    pub fn status(&self, step: usize, colors: &ColorSettings, palette_len: usize) -> String {
        let last = self.orbit.len().saturating_sub(1);
        let step = step.min(last);
        let lands = |c: &Cycle| c.pull == Some(Pull::Repelling);
        if let Some(c) = &self.cycle {
            if step >= c.from && step < last {
                return match (c.period, lands(c)) {
                    (1, false) => "On the point it settles on.".into(),
                    (1, true) => "On the point it lands on.".into(),
                    (p, false) => format!("On the cycle it settles into ({p} points)."),
                    (p, true) => format!("On the cycle it lands on ({p} points)."),
                };
            }
        }
        if step < last {
            let end = match (self.fate, self.ending) {
                (Fate::Escaped(n), Ending::Escaped) => format!("{}, where it escapes", group(n)),
                (Fate::Escaped(n), Ending::Root) => {
                    format!("{}, where it finds a root", group(n))
                }
                (Fate::Escaped(n), Ending::One) => format!("{}, where it reaches 1", group(n)),
                (Fate::Escaped(n), Ending::Flat) => format!("{}, where it stops", group(n)),
                (Fate::Escaped(n), _) => format!("{}, where it stops", group(n)),
                (_, Ending::Axis { .. }) => {
                    format!("{}, where it comes near an axis", group(last as u32))
                }
                _ => format!("{} shown", group(last as u32)),
            };
            return format!("Step {} of {end}.", group(step as u32));
        }
        let mut out = format!("{} {}", self.fate_short(), self.why(colors, palette_len).0);
        if let Some(c) = &self.cycle {
            out.push(' ');
            let just = if c.pull == Some(Pull::Neutral) {
                ", but only just"
            } else {
                ""
            };
            out.push_str(&match (c.period, lands(c)) {
                (1, false) => format!("Its orbit settles on a single point{just}."),
                (1, true) => {
                    "Its orbit lands exactly on a point that pushes nearby orbits away.".into()
                }
                (p, false) => format!("Its orbit settles into a cycle of {p} points{just}."),
                (p, true) => format!(
                    "Its orbit lands exactly on a cycle of {p} points that pushes nearby orbits \
                     away."
                ),
            });
        }
        out
    }

    /// What the probe found, sentence by sentence, for the Explain panel.
    pub fn summary(&self, colors: &ColorSettings, palette_len: usize) -> Vec<String> {
        let mut out = vec![self.point_line(), self.fate_line()];
        out.push(self.why(colors, palette_len).0);
        out.extend(self.cycle_lines());
        if let Some(precise) = self.precise_fate {
            let what = match precise {
                Fate::Escaped(n) => match self.stop {
                    Stop::Bailout { .. } => format!("escapes after {}", steps(n)),
                    Stop::Root => format!("finds a root after {}", steps(n)),
                    Stop::Formula => format!("stops after {}", steps(n)),
                },
                Fate::Stayed { .. } => format!(
                    "goes on for all {} the picture computes",
                    steps(self.computed())
                ),
            };
            out.push(format!(
                "A knife edge: worked out with about 16 digits instead of the picture's 7, its \
                 orbit {what}. Close to an edge, tiny rounding differences can change an orbit's \
                 fate."
            ));
        }
        if self.full_precision {
            out.push("Computed at full precision, as this deep view is drawn.".into());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use ff_core::{ProgramParams, View};
    use ff_formula::builtins::BUILTIN_TYPES;

    fn doc_at(view: View) -> Document {
        let mut doc = Document {
            view,
            ..Document::default()
        };
        doc.sync_precise_center();
        doc
    }

    /// The pixel nearest `c` on a `size` canvas of `doc`.
    fn pixel_at(doc: &Document, size: [u32; 2], c: Complex) -> [u32; 2] {
        let map = doc.formula_params(size).map;
        let step = map.pixel_step();
        let d = c - map.center;
        let x = f64::from(size[0]) * 0.5 + d.re / step;
        let y = f64::from(size[1]) * 0.5 - d.im / step;
        [x.floor() as u32, y.floor() as u32]
    }

    #[test]
    fn cycles_have_the_period_of_the_part_of_the_set() {
        let size = [64, 48];
        for (c, period) in [
            (Complex::new(-0.1, 0.05), 1),
            (Complex::new(-1.0, 0.0), 2),
            (Complex::new(-0.122_561, 0.744_862), 3),
            (Complex::new(-0.122_561, -0.744_862), 3),
            (Complex::new(-1.754_878, 0.0), 3),
            (Complex::new(0.282_271, 0.530_061), 4),
        ] {
            let doc = doc_at(View {
                center: c,
                mag: 1000.0,
            });
            let probe = run(&job(&doc, size, pixel_at(&doc, size, c)).unwrap());
            let cycle = probe
                .cycle
                .as_ref()
                .unwrap_or_else(|| panic!("no cycle at {c:?}: {:?}", probe.fate));
            assert_eq!(cycle.period, period, "{c:?}");
            assert_eq!(cycle.pull, Some(Pull::Attracting), "{c:?}");
            assert!(!probe.full_precision);
            assert!(matches!(probe.fate, Fate::Stayed { .. }));
        }
        // Outside: no cycle.
        let doc = doc_at(View::MANDELBROT_DEFAULT);
        let probe = run(&job(&doc, size, [63, 0]).unwrap());
        assert!(probe.fate.escaped() && probe.cycle.is_none());
    }

    /// The period-1 part is the main cardioid only for z² + c.
    #[test]
    fn the_period_one_part_is_named_for_its_power() {
        let size = [64, 48];
        for (name, part) in [("mandel", "main cardioid"), ("mandel4", "main body")] {
            let t = BUILTIN_TYPES.iter().find(|t| t.name == name).unwrap();
            let mut doc = Document::default();
            doc.set_builtin(t);
            doc.sync_precise_center();
            let pixel = pixel_at(&doc, size, Complex::new(0.05, 0.02));
            let probe = run(&job(&doc, size, pixel).unwrap());
            assert_eq!(probe.cycle.as_ref().map(|c| c.period), Some(1), "{name}");
            let text = probe.summary(&doc.colors, doc.palette.len()).join(" ");
            assert!(text.contains(part), "{name}: {text}");
        }
    }

    #[test]
    fn cycles_are_found_in_orbits() {
        let orbit: Vec<Complex> = (0..40)
            .map(|k| match k % 3 {
                0 => Complex::new(0.0, 0.0),
                1 => Complex::new(-0.12, 0.74),
                _ => Complex::new(-0.66, 0.56),
            })
            .collect();
        let c = find_cycle(&orbit, 100, 1e-9).unwrap();
        assert_eq!((c.period, c.from), (3, 0));
        // A transient first, and a fixed point.
        let mut settling = vec![Complex::new(5.0, 0.0), Complex::new(3.0, 1.0)];
        settling.extend(std::iter::repeat_n(Complex::new(0.5, 0.0), 10));
        let c = find_cycle(&settling, 100, 1e-9).unwrap();
        assert_eq!((c.period, c.from), (1, 2));
        // Not settled yet.
        let wandering: Vec<Complex> = (0..50).map(|k| Complex::new(f64::from(k), 0.0)).collect();
        assert!(find_cycle(&wandering, 10, 1e-9).is_none());
        assert!(find_cycle(&[], 10, 1e-9).is_none());
    }

    /// Every built-in escape-time type: the probe's orbit is the CPU
    /// interpreter's, step for step, at the pixel's centre as the GPU
    /// computes it, and its count is the interpreter's count.
    /// Whether `f64` at `c`, and at `c` moved two `f32` ulps along each
    /// axis and diagonal, all give `want`: if not, the pixel is on a knife
    /// edge and a disagreement there is excused (the M1 rule for the GPU
    /// and the CPU, DECISIONS 2026-12-12).
    fn robust_in_f64(
        it: &mut Interpreter<f64>,
        c: [f32; 2],
        pixel: [u32; 2],
        want: (u32, bool),
    ) -> bool {
        let ulp = |v: f32| f64::from(f32::EPSILON) * f64::from(v.abs().max(f32::MIN_POSITIVE));
        let (ur, ui) = (2.0 * ulp(c[0]), 2.0 * ulp(c[1]));
        let (cr, ci) = (f64::from(c[0]), f64::from(c[1]));
        [-1.0, 0.0, 1.0].iter().all(|&dr| {
            [-1.0, 0.0, 1.0].iter().all(|&di| {
                let o = it.run(&PixelInput {
                    pixel: [cr + dr * ur, ci + di * ui],
                    col: pixel[0],
                    row: pixel[1],
                });
                o.escaped == want.1 && o.count.abs_diff(want.0) <= 1
            })
        })
    }

    /// M9b: "match the rendered pixel's iteration count within 1 on 99.9%
    /// of a 64×64 grid". Every built-in type at its default view is
    /// rendered on the GPU at 64×64 and probed at every pixel; a pixel
    /// agrees when its fate (escaped or not) is the same and the counts are
    /// within 1. Knife-edge pixels are excused as in the M1 test.
    #[test]
    fn probes_match_the_rendered_pixels() {
        use ff_core::{PixelRecord, RecordFlags};
        use ff_render::{read_records, FormulaPass, RenderTarget};
        let Some(gpu) = crate::test_gpu::gpu() else {
            return;
        };
        let size = [64u32, 64];
        let mut pass = FormulaPass::new(&gpu.device);
        let (mut total, mut raw, mut unexcused) = (0usize, 0usize, 0usize);
        let mut worst: Option<(f64, String)> = None;
        let started = std::time::Instant::now();
        for t in BUILTIN_TYPES.iter() {
            let mut doc = Document::default();
            doc.set_builtin(t);
            let params = doc.formula_params(size);
            let program = doc.program();
            let shader = pass
                .shader(&gpu.device, &program, &params.program)
                .unwrap_or_else(|e| panic!("{}: {e}", t.name));
            let target = RenderTarget::new(&gpu.device, size[0], size[1]);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            pass.encode(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                &target,
                &shader,
                &params,
                None,
            );
            gpu.queue.submit([encoder.finish()]);
            let records: Vec<PixelRecord> =
                read_records(&gpu.device, &gpu.queue, &target, size[0], size[1]);
            // The probes, on all cores.
            let pixels: Vec<[u32; 2]> = (0..size[1])
                .flat_map(|y| (0..size[0]).map(move |x| [x, y]))
                .collect();
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
            let chunk = pixels.len().div_ceil(threads);
            let fates: Vec<(u32, bool)> = std::thread::scope(|scope| {
                let handles: Vec<_> = pixels
                    .chunks(chunk)
                    .map(|part| {
                        let doc = &doc;
                        scope.spawn(move || {
                            part.iter()
                                .map(|&px| {
                                    let probe = run(&job(doc, size, px).expect("a probe"));
                                    (probe.fate.count(probe.max_iter), probe.fate.escaped())
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .flat_map(|h| h.join().expect("a probe thread panicked"))
                    .collect()
            });
            let params64 = {
                let r = |v: f64| f64::from(v as f32);
                let mut q = params.program.clone();
                q.p = q.p.map(|c| Complex::new(r(c.re), r(c.im)));
                q.bailout = r(q.bailout);
                q
            };
            let mut it64 = Interpreter::<f64>::new(&program, &params64, &params.frame);
            let (mut type_raw, mut type_unexcused) = (0usize, 0usize);
            for (&px, (&(count, escaped), rec)) in pixels.iter().zip(fates.iter().zip(&records)) {
                let shown = (rec.count(), rec.flags().contains(RecordFlags::ESCAPED));
                if shown.1 == escaped && shown.0.abs_diff(count) <= 1 {
                    continue;
                }
                type_raw += 1;
                let c = params.map.pixel_f32(px[0], px[1]);
                if robust_in_f64(&mut it64, c, px, (count, escaped)) {
                    type_unexcused += 1;
                }
            }
            let n = pixels.len();
            let rate = type_unexcused as f64 / n as f64;
            if worst.as_ref().is_none_or(|(w, _)| rate > *w) {
                worst = Some((rate, t.name.to_string()));
            }
            eprintln!(
                "{:<14} raw {:>6.3}%  unexcused {:>6.3}%",
                t.name,
                100.0 * type_raw as f64 / n as f64,
                100.0 * rate
            );
            assert!(
                type_unexcused * 1000 <= n,
                "{}: {type_unexcused} of {n} pixels disagree with the render",
                t.name
            );
            total += n;
            raw += type_raw;
            unexcused += type_unexcused;
        }
        eprintln!(
            "{} types, {total} probes in {:.1} s: raw {:.3}%, unexcused {:.3}% (worst {:?})",
            BUILTIN_TYPES.len(),
            started.elapsed().as_secs_f64(),
            100.0 * raw as f64 / total as f64,
            100.0 * unexcused as f64 / total as f64,
            worst
        );
    }

    #[test]
    fn orbits_match_the_interpreter_for_every_built_in_type() {
        let size = [40, 30];
        for t in BUILTIN_TYPES.iter() {
            let mut doc = Document::default();
            doc.set_builtin(t);
            let params = doc.formula_params(size);
            let program = doc.program();
            for pixel in [[0, 0], [20, 15], [33, 7], [5, 26]] {
                let job = job(&doc, size, pixel).unwrap();
                assert!(job.deep.is_none(), "{}", t.name);
                let probe = run(&job);
                let c = params.map.pixel_f32(pixel[0], pixel[1]);
                let input = PixelInput {
                    pixel: [f64::from(c[0]), f64::from(c[1])],
                    col: pixel[0],
                    row: pixel[1],
                };
                let mut it = Interpreter::<f32>::new(&program, &params.program, &params.frame);
                let want = it.orbit(&input, ORBIT_CAP);
                let got: Vec<[f64; 2]> = probe
                    .orbit
                    .iter()
                    .map(|z| {
                        let c = z.to_complex();
                        [c.re, c.im]
                    })
                    .collect();
                // The overlay's orbit runs one step past the pixel's limit.
                let n = got.len();
                assert_eq!(got[..], want[..n], "{} at {pixel:?}", t.name);
                let outcome = it.run(&input);
                assert_eq!(
                    probe.fate.count(probe.max_iter),
                    outcome.count,
                    "{}",
                    t.name
                );
                assert_eq!(probe.fate.escaped(), outcome.escaped, "{}", t.name);
                if outcome.escaped {
                    // The orbit ends with the value that escaped (or just
                    // before it, when that value is not finite).
                    let count = outcome.count as usize;
                    assert!(n == count + 1 || n == count, "{} at {pixel:?}", t.name);
                }
                let (why, _) = probe.why(&doc.colors, doc.palette.len());
                assert!(!why.is_empty());
                assert!(probe.summary(&doc.colors, doc.palette.len()).len() >= 3);
            }
        }
    }

    /// At 10^30 the probe iterates at full precision, and its count is the
    /// full-precision pixel's.
    #[test]
    fn deep_views_are_probed_at_full_precision() {
        let size = [32, 24];
        // Next to the Misiurewicz point c = i, which has structure at
        // every depth.
        let mut doc = doc_at(View {
            center: Complex::new(0.0, 1.0),
            mag: 1e30,
        });
        doc.precise_center = doc.precise_center.offset(
            FeComplex::from_complex(Complex::new(0.3, 0.2)).scale_fe(FloatExp::from_f64(2e-30)),
        );
        doc.view.center = doc.precise_center.to_complex();
        let mut counts = std::collections::BTreeSet::new();
        for pixel in [[0, 0], [16, 12], [31, 23], [7, 19], [25, 3]] {
            let job = job(&doc, size, pixel).unwrap();
            let (settings, point) = job.deep.clone().expect("a deep view");
            let probe = run(&job);
            assert!(probe.full_precision);
            let (count, escaped) = deep::bignum_pixel(&settings, &point);
            assert_eq!(probe.fate.count(probe.max_iter), count, "{pixel:?}");
            assert_eq!(probe.fate.escaped(), escaped, "{pixel:?}");
            if escaped {
                assert_eq!(probe.orbit.len(), count as usize + 1);
            }
            counts.insert(count);
            // The orbit starts at the pixel, placed on the view at full
            // precision.
            let dc = deep::pixel_dc(FeComplex::ZERO, &job.params.map, pixel[0], pixel[1]);
            let off = probe.deltas[0].sub(dc).norm().to_f64();
            assert!(off <= 1e-9 * dc.norm().to_f64(), "{pixel:?}: {off}");
            assert_eq!(probe.deltas.len(), probe.orbit.len());
            // The stepper's numbers are readable at any depth.
            let text = fe_complex(probe.orbit[1]);
            assert!(!text.contains("NaN") && !text.contains("inf"), "{text}");
        }
        assert!(counts.len() > 2, "{counts:?}");
    }

    #[test]
    fn deep_orbits_find_cycles_too() {
        // Inside the period-3 minibrot on the real axis, viewed at 1e30.
        let c = Complex::new(-1.754_877_666_246_693, 0.0);
        let mut doc = doc_at(View {
            center: c,
            mag: 1e30,
        });
        doc.base_max_iter = 500;
        let probe = run(&job(&doc, [16, 12], [8, 6]).unwrap());
        assert!(probe.full_precision);
        assert_eq!(probe.cycle.as_ref().map(|c| c.period), Some(3));
    }

    /// The palette entry the probe names is the one the color pass uses:
    /// checked against `shade_pixel`, the CPU mirror of `color.wgsl`, for
    /// every mode, outside and inside, while cycling too. The smooth modes
    /// blend an entry with the next, so there the color lies between them.
    #[test]
    fn the_named_entry_is_the_one_the_color_pass_uses() {
        use ff_color::{ColorFrame, ColorSettings, Palette};
        let palette = Palette::default();
        let uploaded = |n: usize| -> Vec<[f32; 4]> {
            (0..n)
                .map(|i| {
                    let c = palette.get(i * palette.len() / n);
                    [
                        f32::from(c[0]) / 255.0,
                        f32::from(c[1]) / 255.0,
                        f32::from(c[2]) / 255.0,
                        1.0,
                    ]
                })
                .collect()
        };
        let params = ProgramParams::default();
        let max_iter = 150;
        let outcome = |count: u32, escaped: bool, data: [f64; 2]| {
            PixelOutcome {
                count,
                escaped,
                interior_shortcut: false,
                z: [3.0, 4.0],
                root: 0.0,
                smooth_z: [3.0, 4.0],
                smooth_extra: 0,
                data,
                period_found: false,
            }
            .record(&params)
        };
        let records = [
            outcome(23, true, [3.0, 4.0]),
            outcome(140, true, [-1.0, 0.5]),
            outcome(max_iter, false, [0.01, 7.0]),
        ];
        let frame = ColorFrame {
            max_iter,
            ..ColorFrame::default()
        };
        let mut checked = 0;
        for mode in [
            ColorMode::Classic,
            ColorMode::Smooth,
            ColorMode::LogSmooth,
            ColorMode::Angle,
        ] {
            for inside in [InsideMode::Color(0), InsideMode::Bof60, InsideMode::Zmag] {
                for cycle in [0.0, 37.0] {
                    let colors = ColorSettings {
                        mode,
                        inside,
                        cycle,
                        ..ColorSettings::default()
                    };
                    for n in [256, 1024] {
                        let pal = uploaded(n);
                        for (x, rec) in records.iter().enumerate() {
                            let (_, entry) = why_color(&colors, rec, max_iter, n);
                            let shown =
                                colors.shade_pixel(&pal, &frame, &records, [3, 1], x as u32, 0);
                            let Some(e) = entry else {
                                assert_eq!(shown, colors.inside_color, "{mode:?} {inside:?}");
                                continue;
                            };
                            let (a, b) = (pal[e], pal[(e + 1) % n]);
                            let between = (0..3).all(|k| {
                                let (lo, hi) = (a[k].min(b[k]), a[k].max(b[k]));
                                shown[k] >= lo - 1e-5 && shown[k] <= hi + 1e-5
                            });
                            let exact = (0..3).all(|k| (shown[k] - a[k]).abs() < 1e-6);
                            let blends = mode != ColorMode::Classic
                                && rec.flags().contains(RecordFlags::ESCAPED);
                            assert!(
                                exact || (blends && between),
                                "{mode:?} {inside:?} cycle {cycle} n {n} pixel {x}: entry {e} \
                                 {a:?}, shown {shown:?}"
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(checked > 40, "{checked}");
    }

    #[test]
    fn the_color_follows_the_coloring_mode() {
        let mut colors = ColorSettings {
            mode: ColorMode::Classic,
            ..ColorSettings::default()
        };
        let params = ProgramParams::default();
        let escaped = |n: u32| {
            PixelOutcome {
                count: n,
                escaped: true,
                interior_shortcut: false,
                z: [3.0, 4.0],
                root: 0.0,
                smooth_z: [3.0, 4.0],
                smooth_extra: 0,
                data: [3.0, 4.0],
                period_found: false,
            }
            .record(&params)
        };
        let mut texts = Vec::new();
        let (text, entry) = why_color(&colors, &escaped(23), 150, 256);
        assert_eq!(
            text,
            "So this pixel gets color 23 of the palette, the color numbered by its step count."
        );
        assert_eq!(entry, Some(23));
        let (text, _) = why_color(&colors, &escaped(300), 1000, 256);
        assert!(
            text.contains("wraps around") && text.ends_with("color 45."),
            "{text}"
        );
        texts.push(text);
        colors.mode = ColorMode::LogSmooth;
        let (text, entry) = why_color(&colors, &escaped(23), 150, 256);
        assert!(
            text.contains("logarithm of its smooth count")
                && text.contains("change more slowly as counts grow"),
            "{text}"
        );
        assert!(entry.is_some());
        texts.push(text);
        // Where it ended, 3 + 4i, is at 53° from the positive real axis.
        colors.mode = ColorMode::Angle;
        let (text, _) = why_color(&colors, &escaped(23), 150, 256);
        assert!(
            text.ends_with("which direction from 0 its orbit ended up in: 53°."),
            "{text}"
        );
        texts.push(text);
        colors.mode = ColorMode::Distance;
        let (text, entry) = why_color(&colors, &escaped(23), 150, 256);
        assert_eq!(entry, None);
        texts.push(text);
        let inside = PixelOutcome {
            count: 150,
            escaped: false,
            interior_shortcut: false,
            z: [0.1, 0.0],
            root: 0.0,
            smooth_z: [0.1, 0.0],
            smooth_extra: 0,
            data: [0.01, 7.0],
            period_found: false,
        }
        .record(&params);
        let (text, entry) = why_color(&colors, &inside, 150, 256);
        assert_eq!(text, "So it gets the inside color.");
        assert_eq!(entry, None);
        colors.inside = InsideMode::Bof60;
        let (text, entry) = why_color(&colors, &inside, 150, 256);
        assert!(
            text.contains("inside=bof60 colors it by its orbit's closest approach to 0"),
            "{text}"
        );
        assert!(entry.is_some());
        texts.push(text);
        // bof61 records the step after the closest one, as Fractint does.
        colors.inside = InsideMode::Bof61;
        let (text, _) = why_color(&colors, &inside, 150, 256);
        assert!(text.contains("came closest to 0 (step 6)"), "{text}");
        texts.push(text);
        // The sentence follows one that tells the fate, and does not repeat it.
        for text in texts {
            assert!(
                !text.contains("escaped after") && !text.contains("never escaped"),
                "{text}"
            );
        }
    }

    /// The probe tells what happened to the orbit the way the picture
    /// decides it: the escape radius only for the circle test, a root for
    /// Newton's method, the steps the picture computes (one fewer than the
    /// limit), and the inside modes that stop or change the iteration.
    #[test]
    fn the_fate_is_told_the_way_the_picture_decides_it() {
        let size = [32, 24];
        let text =
            |probe: &Probe, doc: &Document| probe.summary(&doc.colors, doc.palette.len()).join(" ");
        let typed = |name: &str| {
            let t = BUILTIN_TYPES.iter().find(|t| t.name == name).unwrap();
            let mut doc = Document::default();
            doc.set_builtin(t);
            doc.sync_precise_center();
            doc
        };
        // Past the escape radius; and within it for max_iter - 1 steps.
        let doc = doc_at(View::MANDELBROT_DEFAULT);
        let out = run(&job(&doc, size, [31, 0]).unwrap());
        assert_eq!(out.ending, Ending::Escaped);
        let t = text(&out, &doc);
        assert!(
            t.contains("z's distance from 0 passed 2, the escape radius"),
            "{t}"
        );
        // In the main cardioid the picture skips the iterations.
        let c = Complex::new(-0.1, 0.05);
        let out = run(&job(&doc, size, pixel_at(&doc, size, c)).unwrap());
        assert_eq!(out.ending, Ending::Shortcut);
        assert!(text(&out, &doc).contains("skips iterating points like this one"));
        // In the period-3 bulb it does not.
        let c = Complex::new(-0.122_561, 0.744_862);
        let doc = doc_at(View {
            center: c,
            mag: 1000.0,
        });
        let out = run(&job(&doc, size, pixel_at(&doc, size, c)).unwrap());
        assert_eq!(out.ending, Ending::Limit);
        let t = text(&out, &doc);
        let all = format!(
            "stayed within 2 of 0 for all {} the picture computes",
            steps(out.max_iter - 1)
        );
        assert!(t.contains(&all), "{t}");
        assert!(!t.contains(&steps(out.max_iter)), "{t}");
        // An orbit that escapes past the limit.
        let mut low = doc_at(View::MANDELBROT_DEFAULT);
        low.base_max_iter = 30;
        let (out, k) = (0..size[1])
            .flat_map(|y| (0..size[0]).map(move |x| [x, y]))
            .find_map(|px| {
                let out = run(&job(&low, size, px).unwrap());
                match out.fate {
                    Fate::Stayed { later: Some(k), .. } => Some((out, k)),
                    _ => None,
                }
            })
            .expect("a point that escapes past the limit");
        let t = text(&out, &low);
        let later = format!(
            "but it escapes after {}: raising Max iterations above {} should show it.",
            steps(k),
            group(k)
        );
        assert!(t.contains(&later), "{t}");
        // julia takes its first step before it counts; julia4 does not.
        let doc = typed("julia");
        let out = run(&job(&doc, size, [5, 5]).unwrap());
        assert!(!out.starts_at_point);
        let t = text(&out, &doc);
        assert!(
            t.contains("takes the first step, z² + c, before it starts counting"),
            "{t}"
        );
        let doc = typed("julia4");
        let out = run(&job(&doc, size, [5, 5]).unwrap());
        let t = text(&out, &doc);
        assert!(
            out.starts_at_point && t.contains("This point is the starting value z₀ ="),
            "{t}"
        );
        // Newton's method stops at a root, with no escape radius.
        let doc = typed("newton");
        let out = run(&job(&doc, size, [3, 4]).unwrap());
        assert_eq!((out.stop, out.ending), (Stop::Root, Ending::Root));
        assert_eq!(out.escape_radius(), None);
        let t = text(&out, &doc);
        assert!(
            t.contains("Newton's method found a root after") && !t.contains("escape radius"),
            "{t}"
        );
        // At z = 0 the slope is flat: Newton's method can't take a step.
        let odd = [33, 25];
        let out = run(&job(&doc, odd, [16, 12]).unwrap());
        assert_eq!((out.point, out.ending), (Complex::ZERO, Ending::Flat));
        assert!(
            text(&out, &doc).contains("the slope is flat")
                && !out
                    .summary(&doc.colors, 256)
                    .join(" ")
                    .contains("found a root")
        );
        // The magnet types stop at 1 too, and say so.
        let doc = typed("magnet1m");
        let endings: Vec<(Ending, String)> = (0..size[1])
            .step_by(2)
            .flat_map(|y| (0..size[0]).step_by(2).map(move |x| [x, y]))
            .map(|px| {
                let out = run(&job(&doc, size, px).unwrap());
                (out.ending, text(&out, &doc))
            })
            .collect();
        let (_, t) = endings
            .iter()
            .find(|(e, _)| *e == Ending::One)
            .expect("a point that reaches 1");
        assert!(
            t.contains("Its orbit reached 1 after") && !t.contains("escape radius"),
            "{t}"
        );
        assert!(endings.iter().any(|(e, _)| *e == Ending::Escaped));
        // At c = 0 the orbit creeps toward 1 and gets there past the limit.
        let out = run(&job(&doc, odd, [16, 12]).unwrap());
        assert_eq!(out.point, Complex::ZERO);
        assert!(matches!(out.fate, Fate::Stayed { later: Some(_), .. }));
        assert_eq!(out.later_ending, Some(Ending::One));
        let t = text(&out, &doc);
        assert!(t.contains("but it reaches 1 after"), "{t}");
        // inside=epscross stops the orbit near an axis: z₁ = c² + c is
        // within 0.01 of the real axis.
        let c = Complex::new(0.3, 0.001);
        let mut doc = doc_at(View {
            center: c,
            mag: 1000.0,
        });
        doc.colors.inside = InsideMode::EpsCross;
        doc.colors.proximity = 0.01;
        let out = run(&job(&doc, size, pixel_at(&doc, size, c)).unwrap());
        assert!(
            matches!(
                out.ending,
                Ending::Axis {
                    real: true,
                    step: Some(1),
                    ..
                }
            ),
            "{:?}",
            out.ending
        );
        assert_eq!(out.orbit.len(), 2);
        let t = text(&out, &doc);
        assert!(
            t.contains("came within 0.01 of the real axis at step 1")
                && t.contains("inside=epscross gives orbits that came near the real axis color"),
            "{t}"
        );
        // inside=startrail has no escape test.
        let mut doc = doc_at(View::MANDELBROT_DEFAULT);
        doc.colors.inside = InsideMode::StarTrail;
        let out = run(&job(&doc, size, [31, 0]).unwrap());
        assert_eq!(out.ending, Ending::Unchecked);
        assert!(!out.fate.escaped());
        let t = text(&out, &doc);
        assert!(t.contains("doesn't test whether an orbit escapes"), "{t}");
    }

    /// c = i lands exactly on a cycle of 2 points that pushes orbits away:
    /// a point on the edge of the set, not in a part with period 2.
    #[test]
    fn edge_points_land_on_cycles_that_push_orbits_away() {
        // An odd-sized canvas centred on c = i: the middle pixel is i itself.
        let size = [33, 25];
        let doc = doc_at(View {
            center: Complex::new(0.0, 1.0),
            mag: 1000.0,
        });
        let probe = run(&job(&doc, size, [16, 12]).unwrap());
        assert_eq!(probe.point, Complex::new(0.0, 1.0));
        let cycle = probe.cycle.as_ref().expect("a cycle");
        assert_eq!((cycle.period, cycle.pull), (2, Some(Pull::Repelling)));
        let text = probe.summary(&doc.colors, doc.palette.len()).join(" ");
        assert!(
            text.contains("lands exactly on a cycle of 2 points")
                && text.contains("edge of the set")
                && !text.contains("period 2"),
            "{text}"
        );
        let end = probe.status(probe.orbit.len(), &doc.colors, doc.palette.len());
        assert!(end.contains("pushes nearby orbits away"), "{end}");
        let on = probe.status(cycle.from, &doc.colors, doc.palette.len());
        assert_eq!(on, "On the cycle it lands on (2 points).");
        // The multiplier decides: 2z around the cycle.
        assert_eq!(pull(&[Complex::ZERO], 2), Pull::Attracting);
        assert_eq!(pull(&[Complex::new(0.3, 0.0)], 2), Pull::Attracting);
        // c = 1/4: the fixed point 1/2 has multiplier 1.
        assert_eq!(pull(&[Complex::new(0.5, 0.0)], 2), Pull::Neutral);
        assert_eq!(pull(&[Complex::new(0.4998, 0.0)], 2), Pull::Neutral);
        assert_eq!(pull(&[Complex::new(0.6, 0.0)], 2), Pull::Repelling);
        let c_is_i = [Complex::new(-1.0, 1.0), Complex::new(0.0, -1.0)];
        assert_eq!(pull(&c_is_i, 2), Pull::Repelling);
        // z^4 + c: 4z^3.
        assert_eq!(pull(&[Complex::new(0.6, 0.0)], 4), Pull::Attracting);
    }

    #[test]
    fn numbers_read_well_at_any_size() {
        assert_eq!(
            fe_complex(FeComplex::from_complex(Complex::new(0.31, -1.02))),
            "0.31 − 1.02i"
        );
        assert_eq!(
            fe_complex(FeComplex::from_complex(Complex::new(-0.5, 0.25))),
            "−0.5 + 0.25i"
        );
        let tiny = FloatExp::new(0.75, -1400);
        let text = fe_number(tiny);
        assert!(text.ends_with("× 10^-422"), "{text}");
        assert_eq!(fe_number(FloatExp::ZERO), "0");
        assert_eq!(subscript(17), "₁₇");
    }
}
