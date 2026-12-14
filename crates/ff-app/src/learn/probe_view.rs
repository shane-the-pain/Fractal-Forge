// SPDX-License-Identifier: GPL-3.0-or-later

//! The probe in the app (SPEC.md M9b): the Probe tool pins a point; the
//! probe runs again on a worker thread whenever the picture or the point
//! changes; the canvas draws the orbit step by step, with the stepper under
//! it; the Explain panel's "This point" section says what happened and why
//! the pixel has its color; the Julia preview can follow the probe's `c`.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Vec2};
use ff_color::ColorSettings;
use ff_core::explain::{short_number, Form};
use ff_core::{BigComplex, Complex, FeComplex, PixelMap};

use super::probe::{self, fe_complex, fe_number, subscript, Probe, ProbeJob};
use crate::document::Document;
use crate::navigate::LocalFrame;

/// Steps a second when the stepper plays.
pub const DEFAULT_SPEED: f32 = 8.0;

/// Seconds the arrow to a new point takes to grow.
const ARROW_SECONDS: f32 = 0.18;

/// Seconds the palette entry's highlight takes to fade.
const FLASH_SECONDS: f32 = 1.5;

/// Most orbit points drawn.
const DRAWN_POINTS: usize = 20_000;

/// Rows of the formula variable table shown around the current step.
const TABLE_ROWS: usize = 9;

/// Widest the stepper gets, in points.
const STEPPER_WIDTH: f32 = 360.0;

/// The orbit's line and points.
const LINE: Color32 = Color32::from_rgba_premultiplied(150, 150, 150, 150);
const POINT: Color32 = Color32::from_rgb(255, 214, 120);
/// The cycle an orbit settles into.
const CYCLE: Color32 = Color32::from_rgb(110, 220, 255);
/// The value that escaped.
const ESCAPE: Color32 = Color32::from_rgb(255, 120, 100);

/// A probe running on a worker thread.
#[derive(Debug)]
struct Task {
    job: ProbeJob,
    rx: Receiver<Probe>,
}

/// The stepper under the orbit: which step is shown, and playing.
#[derive(Clone, Debug)]
pub struct Stepper {
    /// The step shown: the orbit's values up to this one are drawn.
    pub step: usize,
    /// Playing forward.
    pub playing: bool,
    /// Steps a second.
    pub speed: f32,
    /// Part of a step played but not shown yet.
    carry: f32,
    /// When `step` last changed (the newest arrow grows from then).
    changed: Option<Instant>,
}

impl Default for Stepper {
    fn default() -> Self {
        Self {
            step: 0,
            playing: false,
            speed: DEFAULT_SPEED,
            carry: 0.0,
            changed: None,
        }
    }
}

/// The pinned probe and its stepper.
#[derive(Debug, Default)]
pub struct ProbeState {
    /// Where the probe is pinned, at full precision.
    pub at: Option<BigComplex>,
    /// The latest result.
    pub probe: Option<Probe>,
    /// What `probe` was worked out for.
    job: Option<ProbeJob>,
    task: Option<Task>,
    /// The stepper.
    pub stepper: Stepper,
    /// The Julia preview follows the probe's `c`.
    pub julia: bool,
    /// The probe's point is off the canvas (it keeps its last result).
    pub off_canvas: bool,
    /// When the stepper last reached the escape: the palette entry's
    /// highlight fades from then.
    flash_at: Option<Instant>,
}

impl ProbeState {
    /// Whether a probe is pinned.
    pub fn pinned(&self) -> bool {
        self.at.is_some()
    }

    /// Pins the probe at `at`. The stepper starts over and plays, or with
    /// less motion shows the whole orbit at once.
    pub fn pin(&mut self, at: BigComplex, calm: bool, now: Instant) {
        self.at = Some(at);
        self.probe = None;
        self.job = None;
        // A run for the old point is not wanted any more.
        self.task = None;
        self.stepper.step = if calm { usize::MAX } else { 0 };
        self.stepper.playing = !calm;
        self.stepper.carry = 0.0;
        self.stepper.changed = Some(now);
        self.flash_at = None;
        self.off_canvas = false;
    }

    /// Takes the probe away (the stepper keeps its speed).
    pub fn clear(&mut self) {
        let speed = self.stepper.speed;
        *self = Self::default();
        self.stepper.speed = speed;
    }

    /// Whether a probe is being worked out.
    pub fn working(&self) -> bool {
        self.task.is_some()
    }

    /// The probe's continuous pixel position on the canvas of `frame`.
    pub fn position(&self, doc: &Document, frame: &LocalFrame) -> Option<(f64, f64)> {
        let at = self.at.as_ref()?;
        pixel_of(&frame.map(), relative(at, &doc.precise_center))
    }

    /// Follows the picture: takes a finished run, and starts one when what
    /// the probe would work out has changed (one at a time). Returns whether
    /// one is running.
    pub fn update(&mut self, doc: &Document, frame: &LocalFrame) -> bool {
        if let Some(task) = &self.task {
            match task.rx.try_recv() {
                Ok(p) => {
                    if let Some(task) = self.task.take() {
                        self.accept(task.job, p);
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.task = None,
            }
        }
        if doc.drawn().is_some() {
            self.clear();
            return false;
        }
        let Some((x, y)) = self.position(doc, frame) else {
            return self.working();
        };
        let [w, h] = frame.size;
        self.off_canvas = !(x >= 0.0 && y >= 0.0 && x < f64::from(w) && y < f64::from(h));
        if self.off_canvas || self.task.is_some() {
            return self.working();
        }
        let Some(job) = probe::job(doc, frame.size, [x as u32, y as u32]) else {
            return false;
        };
        if self.job.as_ref().is_some_and(|j| same_job(j, &job)) {
            return false;
        }
        let (tx, rx) = mpsc::channel();
        let work = job.clone();
        let spawned = std::thread::Builder::new()
            .name("probe".into())
            .spawn(move || {
                // The receiver may be gone by the time it finishes.
                let _ = tx.send(probe::run(&work));
            });
        if spawned.is_ok() {
            self.task = Some(Task { job, rx });
        }
        self.working()
    }

    /// Waits for the running probe, if any (tests and screenshots).
    pub fn finish(&mut self) {
        if let Some(task) = self.task.take() {
            if let Ok(p) = task.rx.recv() {
                self.accept(task.job, p);
            }
        }
    }

    fn accept(&mut self, job: ProbeJob, p: Probe) {
        let last = p.orbit.len().saturating_sub(1);
        // A pin that shows the whole orbit at once (less motion), or a
        // stepper at the end of the orbit before the picture changed: the
        // new orbit shows to its end too.
        let at_end = match &self.probe {
            Some(old) => self.stepper.step >= old.orbit.len().saturating_sub(1),
            None => self.stepper.step == usize::MAX,
        };
        if at_end || self.stepper.step >= last {
            self.stepper.step = last;
            self.stepper.playing = false;
        }
        self.probe = Some(p);
        self.job = Some(job);
    }

    /// The last step of the orbit.
    fn last(&self) -> usize {
        self.probe
            .as_ref()
            .map_or(0, |p| p.orbit.len().saturating_sub(1))
    }

    fn set_step(&mut self, step: usize, now: Instant) {
        let last = self.last();
        let step = step.min(last);
        if step != self.stepper.step {
            self.stepper.changed = Some(now);
            if step == last && self.probe.as_ref().is_some_and(|p| p.fate.escaped()) {
                self.flash_at = Some(now);
            }
        }
        self.stepper.step = step;
    }

    /// One step back.
    pub fn back(&mut self, now: Instant) {
        self.stepper.playing = false;
        self.set_step(self.stepper.step.saturating_sub(1), now);
    }

    /// One step forward.
    pub fn forward(&mut self, now: Instant) {
        self.stepper.playing = false;
        self.set_step(self.stepper.step.saturating_add(1), now);
    }

    /// Back to the start.
    pub fn to_start(&mut self, now: Instant) {
        self.stepper.playing = false;
        self.set_step(0, now);
    }

    /// To the last step.
    pub fn to_end(&mut self, now: Instant) {
        self.stepper.playing = false;
        self.set_step(usize::MAX, now);
    }

    /// Plays or pauses; at the end, plays again from the start.
    pub fn play_pause(&mut self, now: Instant) {
        if self.stepper.playing {
            self.stepper.playing = false;
            return;
        }
        if self.stepper.step >= self.last() {
            self.set_step(0, now);
        }
        self.stepper.carry = 0.0;
        self.stepper.playing = true;
    }

    /// Plays `dt` seconds on. Returns whether it is animating.
    pub fn tick(&mut self, dt: f32, now: Instant, calm: bool) -> bool {
        if self.stepper.playing && self.probe.is_some() {
            self.stepper.carry += dt.max(0.0) * self.stepper.speed;
            let n = self.stepper.carry.floor();
            if n >= 1.0 {
                self.stepper.carry -= n;
                let next = self.stepper.step.saturating_add(n as usize);
                self.set_step(next, now);
                if self.stepper.step >= self.last() {
                    self.stepper.playing = false;
                }
            }
        }
        let arrow = !calm
            && self
                .stepper
                .changed
                .is_some_and(|t| now.duration_since(t).as_secs_f32() < ARROW_SECONDS);
        self.stepper.playing || arrow || self.flash(now, calm) > 0.0
    }

    /// How strongly the palette entry is lit: it lights up when the stepper
    /// reaches the escape and fades (with less motion it does not light up).
    pub fn flash(&self, now: Instant, calm: bool) -> f32 {
        match self.flash_at {
            Some(at) if !calm => {
                let t = now.duration_since(at).as_secs_f32() / FLASH_SECONDS;
                (1.0 - t).clamp(0.0, 1.0)
            }
            _ => 0.0,
        }
    }

    /// For the Palette tab, once the stepper is at the last step: the
    /// palette entry that gives the pixel its color with `colors`, and how
    /// strongly it is lit ([`Self::flash`]).
    pub fn palette_marker(
        &self,
        colors: &ColorSettings,
        palette_len: usize,
        now: Instant,
        calm: bool,
    ) -> Option<(usize, f32)> {
        let p = self.probe.as_ref()?;
        if self.stepper.step < p.orbit.len().saturating_sub(1) {
            return None;
        }
        let (_, entry) = p.why(colors, palette_len);
        entry.map(|e| (e, self.flash(now, calm)))
    }

    /// The probe on the canvas: the escape circle, the orbit up to the
    /// stepper's step with an arrow growing to the newest point, the cycle,
    /// and the pin.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        painter: &egui::Painter,
        doc: &Document,
        frame: &LocalFrame,
        from_px: impl Fn(f64, f64) -> Pos2,
        now: Instant,
        calm: bool,
    ) {
        let Some(at) = &self.at else {
            return;
        };
        let map = frame.map();
        let on_screen = |(x, y): (f64, f64)| x.abs() < 1e7 && y.abs() < 1e7;
        if let Some(p) = &self.probe {
            let shift = relative(&p.origin, &doc.precise_center);
            let place = |d: FeComplex| {
                pixel_of(&map, d.add(shift))
                    .filter(|&xy| on_screen(xy))
                    .map(|(x, y)| from_px(x, y))
            };
            // The escape radius, around 0.
            if let (Some(r), Some(zero)) = (
                p.escape_radius(),
                place(FeComplex::from_complex(Complex::ZERO).sub(origin_fe(&p.origin))),
            ) {
                let px = r / map.pixel_step();
                let edge = from_px(0.0, 0.0).distance(from_px(px, 0.0));
                if edge.is_finite() && (3.0..50_000.0).contains(&edge) {
                    painter.circle_stroke(
                        zero,
                        edge,
                        Stroke::new(1.0, Color32::from_white_alpha(70)),
                    );
                }
            }
            let last = p.deltas.len().saturating_sub(1);
            let step = self.stepper.step.min(last);
            let shown = step.min(DRAWN_POINTS);
            let points: Vec<Option<Pos2>> =
                p.deltas.iter().take(shown + 1).map(|&d| place(d)).collect();
            // A Julia type that takes its first step before it counts: a
            // dashed line from the pin to where the orbit starts.
            let pin = pixel_of(&map, relative(at, &doc.precise_center))
                .filter(|&xy| on_screen(xy))
                .map(|(x, y)| from_px(x, y));
            if let (false, Form::Julia, Some(Some(z0)), Some(pin)) =
                (p.starts_at_point, p.form, points.first(), pin)
            {
                painter.extend(egui::Shape::dashed_line(
                    &[pin, *z0],
                    Stroke::new(1.0, LINE),
                    4.0,
                    3.0,
                ));
            }
            let grow = if calm {
                1.0
            } else {
                self.stepper.changed.map_or(1.0, |t| {
                    (now.duration_since(t).as_secs_f32() / ARROW_SECONDS).clamp(0.0, 1.0)
                })
            };
            for (i, pair) in points.windows(2).enumerate() {
                let (Some(a), Some(b)) = (pair[0], pair[1]) else {
                    continue;
                };
                let newest = i + 1 == points.len() - 1;
                if newest {
                    let tip = a + (b - a) * grow;
                    arrow(painter, a, tip, Stroke::new(1.6, Color32::WHITE));
                } else {
                    painter.line_segment([a, b], Stroke::new(1.0, LINE));
                }
            }
            for (i, q) in points.iter().enumerate() {
                let Some(q) = q else {
                    continue;
                };
                if i + 1 == points.len() && grow < 1.0 {
                    continue;
                }
                let escaped = p.fate.escaped() && i == last;
                let color = if escaped { ESCAPE } else { POINT };
                painter.circle_filled(*q, if i == step { 3.2 } else { 1.8 }, color);
            }
            if let Some(c) = &p.cycle {
                // Once the stepper reaches it (at the end, for a cycle found
                // past the iteration limit).
                let reached = if c.from <= last {
                    step >= c.from
                } else {
                    step == last
                };
                if reached {
                    let ring: Vec<Pos2> = c.deltas.iter().filter_map(|&d| place(d)).collect();
                    if ring.len() > 1 {
                        let mut closed = ring.clone();
                        closed.push(ring[0]);
                        painter.add(egui::Shape::line(
                            closed,
                            Stroke::new(1.2, CYCLE.gamma_multiply(0.7)),
                        ));
                    }
                    for q in &ring {
                        painter.circle_stroke(*q, 4.5, Stroke::new(1.5, CYCLE));
                    }
                }
            }
        }
        // The pin itself, over the orbit.
        if let Some((x, y)) = pixel_of(&map, relative(at, &doc.precise_center)) {
            if on_screen((x, y)) {
                let q = from_px(x, y);
                painter.circle_stroke(q, 6.0, Stroke::new(3.0, Color32::from_black_alpha(160)));
                painter.circle_stroke(q, 6.0, Stroke::new(1.5, Color32::WHITE));
            }
        }
    }

    /// The stepper, over the canvas's bottom-left corner (the Julia
    /// preview has the right). `keys` are the shortcuts shown in the
    /// tooltips: back, play, forward, Julia, clear.
    #[allow(clippy::too_many_arguments)]
    pub fn stepper_ui(
        &mut self,
        ctx: &egui::Context,
        canvas: Rect,
        colors: &ColorSettings,
        palette_len: usize,
        julia_offer: bool,
        keys: [&str; 5],
        now: Instant,
    ) {
        if !self.pinned() {
            return;
        }
        let [back, play, forward, julia, clear] = keys;
        let mut take_away = false;
        let width = STEPPER_WIDTH.min(canvas.width() - 24.0).max(160.0);
        egui::Area::new(egui::Id::unique("probe-stepper"))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(canvas.left_bottom() + Vec2::new(12.0, -12.0))
            .order(egui::Order::Foreground)
            .constrain_to(canvas)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(width);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if ui.button("⏮").on_hover_text("Back to the start").clicked() {
                            self.to_start(now);
                        }
                        if ui
                            .button("⏴")
                            .on_hover_text(format!("One step back ({back})"))
                            .clicked()
                        {
                            self.back(now);
                        }
                        let label = if self.stepper.playing { "⏸" } else { "▶" };
                        let r = ui
                            .button(label)
                            .on_hover_text(format!("Play or pause ({play})"));
                        crate::demo::anchors::record(ui.ctx(), "probe:play", r.rect);
                        if r.clicked() {
                            self.play_pause(now);
                        }
                        if ui
                            .button("⏵")
                            .on_hover_text(format!("One step forward ({forward})"))
                            .clicked()
                        {
                            self.forward(now);
                        }
                        if ui.button("⏭").on_hover_text("To the last step").clicked() {
                            self.to_end(now);
                        }
                        ui.spacing_mut().slider_width = 70.0;
                        ui.add(
                            egui::Slider::new(&mut self.stepper.speed, 1.0..=120.0)
                                .logarithmic(true)
                                .max_decimals(0)
                                .suffix("/s"),
                        )
                        .on_hover_text("Steps a second while playing");
                        if julia_offer
                            && ui
                                .selectable_label(self.julia, "Julia")
                                .on_hover_text(format!(
                                    "Show this point's Julia set in the preview, with the same \
                                     orbit drawn in it ({julia})"
                                ))
                                .clicked()
                        {
                            self.julia = !self.julia;
                        }
                        if ui
                            .button("✕")
                            .on_hover_text(format!("Take the probe away ({clear})"))
                            .clicked()
                        {
                            take_away = true;
                        }
                    });
                    ui.label(RichText::new(self.counter()).monospace());
                    let status = self.status(colors, palette_len);
                    if !status.is_empty() {
                        ui.label(RichText::new(status).small());
                    }
                });
            });
        if take_away {
            self.clear();
        }
    }

    /// The step counter: `z₇ = 0.31 − 1.02i, |z| = 1.07`.
    pub fn counter(&self) -> String {
        let Some(p) = &self.probe else {
            return "Working it out…".into();
        };
        let k = self.stepper.step.min(p.orbit.len().saturating_sub(1));
        let Some(&z) = p.orbit.get(k) else {
            return "No orbit".into();
        };
        format!(
            "z{} = {}, |z| = {}",
            subscript(k),
            fe_complex(z),
            fe_number(z.norm())
        )
    }

    /// The line under the stepper's controls.
    pub fn status(&self, colors: &ColorSettings, palette_len: usize) -> String {
        let Some(p) = &self.probe else {
            return String::new();
        };
        if self.off_canvas {
            return "The probe is off the canvas: this is what it found when it was last on it."
                .into();
        }
        p.status(self.stepper.step, colors, palette_len)
    }

    /// The Explain panel's "This point" section.
    pub fn section_ui(
        &mut self,
        ui: &mut egui::Ui,
        colors: &ColorSettings,
        palette_len: usize,
        julia_offer: bool,
        text_size: f32,
    ) {
        if !self.pinned() {
            return;
        }
        let Some(p) = &self.probe else {
            ui.label(RichText::new("Working it out…").weak());
            return;
        };
        for (i, line) in p.summary(colors, palette_len).iter().enumerate() {
            if i > 0 {
                ui.add_space(text_size * 0.3);
            }
            ui.label(RichText::new(line).size(text_size));
        }
        if self.off_canvas {
            ui.label(
                RichText::new("The probe is off the canvas; it updates when it is back on it.")
                    .weak()
                    .small(),
            );
        }
        if let Some(table) = &p.table {
            ui.add_space(text_size * 0.5);
            var_table_ui(ui, table, self.stepper.step);
        }
        let took = format!(
            "Worked out in {} ms{}",
            short_number(p.took.as_secs_f64() * 1e3),
            if p.full_precision {
                ", at full precision"
            } else {
                ""
            }
        );
        let mut take_away = false;
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if julia_offer {
                let label = if self.julia {
                    "Hide its Julia set"
                } else {
                    "Show this point's Julia set"
                };
                if ui
                    .button(label)
                    .on_hover_text(
                        "The Julia preview follows the probe's c and draws the same orbit in the \
                         Julia set: the two pictures are linked by that orbit",
                    )
                    .clicked()
                {
                    self.julia = !self.julia;
                }
            }
            if ui.button("Take the probe away").clicked() {
                take_away = true;
            }
        });
        ui.label(RichText::new(took).weak().small());
        if take_away {
            self.clear();
        }
    }
}

/// The formula's variables at the steps around `step`.
fn var_table_ui(ui: &mut egui::Ui, table: &probe::VarTable, step: usize) {
    let last = table.rows.len().saturating_sub(1);
    let step = step.min(last);
    let first = step
        .saturating_sub(TABLE_ROWS / 2)
        .min(last.saturating_sub(TABLE_ROWS - 1));
    let rows = first..=(first + TABLE_ROWS - 1).min(last);
    egui::ScrollArea::horizontal()
        .id_salt("probe-vars")
        .show(ui, |ui| {
            egui::Grid::new("probe-vars-grid")
                .num_columns(table.names.len() + 1)
                .spacing([10.0, 2.0])
                .striped(true)
                .show(ui, |ui| {
                    ui.label(RichText::new("step").small().strong());
                    for name in &table.names {
                        ui.label(RichText::new(name).small().strong().monospace());
                    }
                    ui.end_row();
                    for r in rows {
                        let text = |s: String| {
                            let t = RichText::new(s).small().monospace();
                            if r == step {
                                t.strong().color(POINT)
                            } else {
                                t
                            }
                        };
                        ui.label(text(r.to_string()));
                        for v in &table.rows[r] {
                            let z = FeComplex::from_complex(Complex::new(v[0], v[1]));
                            ui.label(text(fe_complex(z)));
                        }
                        ui.end_row();
                    }
                });
        });
}

/// An arrow from `a` to `b`.
fn arrow(painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke) {
    let d = b - a;
    let len = d.length();
    painter.line_segment([a, b], stroke);
    if len < 3.0 {
        return;
    }
    let dir = d / len;
    let head = 6.0_f32.min(len * 0.5);
    let side = Vec2::new(-dir.y, dir.x) * head * 0.5;
    let base = b - dir * head;
    painter.add(egui::Shape::convex_polygon(
        vec![b, base + side, base - side],
        stroke.color,
        Stroke::NONE,
    ));
}

/// Whether the probe offers "Show this point's Julia set": on a view of a
/// Mandelbrot-form type that has a Julia counterpart.
pub fn julia_offered(doc: &Document) -> bool {
    doc.builtin().is_some_and(|t| t.mandel_form) && doc.counterpart().is_some()
}

/// `at - center` as a floatexp number, at the precision of the finer one.
pub fn relative(at: &BigComplex, center: &BigComplex) -> FeComplex {
    let frac = at.frac_limbs().max(center.frac_limbs());
    at.with_frac(frac).sub(&center.with_frac(frac)).to_fe()
}

fn origin_fe(origin: &BigComplex) -> FeComplex {
    origin.to_fe()
}

/// The continuous pixel position of `d` on `map` (`d` and `map` in the same
/// frame: both relative to the view's centre, or both absolute), however
/// small a pixel is.
pub fn pixel_of(map: &PixelMap, d: FeComplex) -> Option<(f64, f64)> {
    let s = map.pixel_step();
    let inv = 1.0 / s;
    if !(s > 0.0 && inv.is_finite()) {
        return None;
    }
    // In pixels: ordinary numbers for anything near the view.
    let d = d.scale(inv).to_complex() - map.center.scale(inv);
    let (sx, sy) = (map.step_x.scale(inv), map.step_y.scale(inv));
    let det = sx.re * sy.im - sy.re * sx.im;
    if det == 0.0 || !det.is_finite() || !(d.re.is_finite() && d.im.is_finite()) {
        return None;
    }
    let px = (d.re * sy.im - sy.re * d.im) / det;
    let py = (sx.re * d.im - d.re * sx.im) / det;
    Some((
        px + f64::from(map.size[0]) * 0.5,
        f64::from(map.size[1]) * 0.5 - py,
    ))
}

/// Whether two probes would work out the same thing.
fn same_job(a: &ProbeJob, b: &ProbeJob) -> bool {
    a.pixel == b.pixel
        && a.params == b.params
        && a.deep == b.deep
        && a.origin == b.origin
        && a.form == b.form
        && a.unicritical == b.unicritical
        && a.with_table == b.with_table
        && (std::sync::Arc::ptr_eq(&a.program, &b.program) || a.program == b.program)
}

/// Draws the probe's orbit into the Julia preview: the Mandelbrot orbit of
/// `c` is the orbit of the Julia set's critical point, 0.
pub fn draw_in_julia(
    painter: &egui::Painter,
    image: Rect,
    map: &PixelMap,
    probe: &Probe,
    step: usize,
) {
    let Some(first) = probe.orbit.first() else {
        return;
    };
    let last = probe.orbit.len() - 1;
    let step = step.min(last).min(DRAWN_POINTS);
    let mut values: Vec<FeComplex> = Vec::with_capacity(step + 2);
    if probe.form == Form::Mandelbrot && !first.is_zero() {
        values.push(FeComplex::ZERO);
    }
    values.extend_from_slice(&probe.orbit[..=step]);
    let [w, h] = map.size;
    let to_image = |z: FeComplex| {
        pixel_of(map, z).and_then(|(x, y)| {
            let (u, v) = (x / f64::from(w), y / f64::from(h));
            ((-1.0..2.0).contains(&u) && (-1.0..2.0).contains(&v)).then(|| {
                Pos2::new(
                    image.left() + image.width() * u as f32,
                    image.top() + image.height() * v as f32,
                )
            })
        })
    };
    let points: Vec<Option<Pos2>> = values.iter().map(|&z| to_image(z)).collect();
    let painter = painter.with_clip_rect(image);
    for pair in points.windows(2) {
        if let (Some(a), Some(b)) = (pair[0], pair[1]) {
            painter.line_segment([a, b], Stroke::new(1.0, LINE));
        }
    }
    for q in points.iter().flatten() {
        painter.circle_filled(*q, 1.6, POINT);
    }
    if let Some(Some(q)) = points.first() {
        painter.circle_stroke(*q, 3.5, Stroke::new(1.2, Color32::WHITE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::View;

    #[test]
    fn pixels_are_found_at_any_depth() {
        for mag in [0.6667, 1e5, 1e30, 1e200] {
            let frame = LocalFrame::new([200, 100], mag, [1.0, 0.0, 0.0]);
            let map = frame.map();
            for (x, y) in [(0.5, 0.5), (100.25, 50.75), (199.5, 99.5)] {
                let c = map.to_complex(x, y);
                let d = FeComplex::from_complex(c);
                let (px, py) = pixel_of(&map, d).unwrap();
                assert!(
                    (px - x).abs() < 1e-6 && (py - y).abs() < 1e-6,
                    "{mag}: {px} {py}"
                );
            }
        }
        // Rotated and skewed frames too.
        let frame = LocalFrame::new([64, 48], 3.0, [1.5, 30.0, 10.0]);
        let map = frame.map();
        let c = map.to_complex(10.5, 40.5);
        let (px, py) = pixel_of(&map, FeComplex::from_complex(c)).unwrap();
        assert!((px - 10.5).abs() < 1e-9 && (py - 40.5).abs() < 1e-9);
    }

    #[test]
    fn the_stepper_plays_and_stops_at_the_end() {
        let mut doc = Document {
            view: View {
                center: Complex::new(-0.25, 0.25),
                mag: 1.0,
            },
            ..Document::default()
        };
        doc.sync_precise_center();
        let frame = LocalFrame::new([80, 60], doc.view.mag, doc.frame_terms);
        let now = Instant::now();
        let mut s = ProbeState::default();
        // Outside the set: it escapes after a few steps.
        let at = BigComplex::from_complex(Complex::new(0.38, 0.3), 1);
        s.pin(at, false, now);
        assert!(s.update(&doc, &frame));
        s.finish();
        let p = s.probe.as_ref().unwrap();
        assert!(p.fate.escaped());
        let last = p.orbit.len() - 1;
        assert_eq!(s.stepper.step, 0);
        assert!(s.stepper.playing);
        // Nothing to do again for the same picture.
        assert!(!s.update(&doc, &frame));
        let mut t = now;
        for _ in 0..1000 {
            t += std::time::Duration::from_millis(50);
            s.tick(0.05, t, false);
        }
        assert_eq!(s.stepper.step, last);
        assert!(!s.stepper.playing);
        // Reaching the escape lit up the palette entry; it has faded since.
        let marker = s.palette_marker(&doc.colors, doc.palette.len(), t, false);
        assert_eq!(marker.map(|(_, k)| k), Some(0.0));
        s.back(t);
        assert_eq!(s.stepper.step, last - 1);
        s.forward(t);
        s.forward(t);
        assert_eq!(s.stepper.step, last);
        s.play_pause(t);
        assert!(s.stepper.playing && s.stepper.step == 0);
        assert!(s.counter().starts_with("z₀ = "));
        s.clear();
        assert!(!s.pinned());
    }

    #[test]
    fn with_less_motion_the_whole_orbit_shows_at_once() {
        let mut doc = Document::default();
        doc.sync_precise_center();
        let frame = LocalFrame::new([80, 60], doc.view.mag, doc.frame_terms);
        let now = Instant::now();
        let mut s = ProbeState::default();
        let at = doc
            .precise_center
            .offset(FeComplex::from_complex(frame.point(40.5, 30.5)));
        s.pin(at, true, now);
        s.update(&doc, &frame);
        s.finish();
        let last = s.probe.as_ref().unwrap().orbit.len() - 1;
        assert_eq!(s.stepper.step, last);
        assert!(!s.stepper.playing);
    }

    /// M9b: "The stepper works at a 10^30 view": the probe is worked out at
    /// full precision, its orbit starts at the pin on the canvas, and the
    /// stepper steps through it.
    #[test]
    fn the_stepper_works_at_a_deep_view() {
        let mut doc = Document {
            view: View {
                center: Complex::new(0.0, 1.0),
                mag: 1e30,
            },
            ..Document::default()
        };
        doc.sync_precise_center();
        doc.precise_center = doc.precise_center.offset(
            FeComplex::from_complex(Complex::new(0.3, 0.2))
                .scale_fe(ff_core::FloatExp::from_f64(2e-30)),
        );
        doc.view.center = doc.precise_center.to_complex();
        let frame = LocalFrame::new([64, 48], doc.view.mag, doc.frame_terms);
        let now = Instant::now();
        let at = doc
            .precise_center
            .offset(FeComplex::from_complex(frame.point(20.5, 30.5)));
        let mut s = ProbeState::default();
        s.pin(at, false, now);
        s.update(&doc, &frame);
        s.finish();
        let p = s.probe.as_ref().expect("worked out");
        assert!(p.full_precision);
        assert_eq!(p.pixel, [20, 30]);
        // The orbit's first value is the pixel itself, drawn at the pin.
        let shift = relative(&p.origin, &doc.precise_center);
        let (x, y) = pixel_of(&frame.map(), p.deltas[0].add(shift)).unwrap();
        assert!((x - 20.5).abs() < 0.6 && (y - 30.5).abs() < 0.6, "{x}, {y}");
        assert!(p.orbit.len() > 3);
        assert!(s.stepper.playing, "it plays from the start");
        s.forward(now);
        s.forward(now);
        assert_eq!(s.stepper.step, 2);
        assert!(s.counter().starts_with("z₂ = "), "{}", s.counter());
        s.back(now);
        assert_eq!(s.stepper.step, 1);
    }

    /// At the end of the orbit, the stepper stays at the end when the
    /// picture changes and the probe is worked out again for the pixel the
    /// point is in now (its orbit may be longer or shorter).
    #[test]
    fn at_the_end_the_stepper_stays_at_the_end() {
        let at = BigComplex::from_complex(Complex::new(-0.75, 0.1), 2);
        let near = View {
            center: Complex::new(-0.75, 0.1),
            mag: 20.0,
        };
        let mut lengths = Vec::new();
        for views in [[View::default(), near], [near, View::default()]] {
            let now = Instant::now();
            let mut s = ProbeState::default();
            s.pin(at.clone(), true, now);
            for view in views {
                let mut doc = Document {
                    view,
                    ..Document::default()
                };
                doc.sync_precise_center();
                let frame = LocalFrame::new([80, 60], doc.view.mag, doc.frame_terms);
                s.update(&doc, &frame);
                s.finish();
                let last = s.probe.as_ref().unwrap().orbit.len() - 1;
                assert_eq!(s.stepper.step, last);
                lengths.push(last);
            }
        }
        assert_ne!(lengths[0], lengths[1], "the two pixels' orbits differ");
    }
}
