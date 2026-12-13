// SPDX-License-Identifier: GPL-3.0-or-later

//! The render-ahead zoom ladder of a live Showcase.
//!
//! A deep view takes a second or more to render, far too long for a frame,
//! so a camera move marked `ladder = true` is rendered ahead on a worker
//! thread as a ladder of images: one per doubling of the magnification,
//! each framing 1.5 times the view at a fraction of the stage's resolution.
//! Playback shows the rung below the current magnification scaled up, and
//! cross-fades into the next rung as soon as that one covers the view, the
//! way zoom videos and XaoS do. The view a ladder move ends on is also
//! rendered whole, at full resolution, so the step that holds it (cycling
//! the colors of the deep view) gets a sharp image it can recolor.
//!
//! The worker starts as the Showcase does, so the scenes before a dive are
//! its head start. If it falls behind anyway, [`Ladder::limit`] tells the
//! player how far the camera may go, and the player eases to a stop there
//! rather than showing a view it does not have.
//!
//! Only the live app uses a ladder: a saved movie renders every frame
//! whole, since it has all the time it needs.
//!
//! The worker renders on a device of its own (see [`crate::worker_gpu`]), so
//! rungs come back as 8-bit pixels and whole views as their records, and
//! [`Ladder::pump`] puts them on the window's device.

use std::sync::mpsc::{self, Receiver, Sender};

use eframe::egui_wgpu::wgpu;
use ff_core::{BigComplex, Complex, PixelMap, PrecisionMode};

use super::stage::{read_rgba8, upload_rgba8, Provider, StandIn};
use super::timeline::Timeline;
use crate::document::Document;
use crate::export::{image_key, ImageRecords, ImageState, Renderer};
use ff_formats::demo::{smoothstep, Demo};

/// A rung frames this many times the view it is first shown for.
pub const RUNG_FIELD: f64 = 1.5;

/// Magnification from one rung to the next.
pub const RUNG_STEP: f64 = 2.0;

/// A rung's resolution, as a fraction of the stage's (the spec's "preview
/// quality": rungs are shown scaled, and there are a hundred of them).
pub const RUNG_QUALITY: f32 = 0.5;

/// Rungs rendered ahead of the one showing, at most (their memory).
const RUNG_BUDGET_BYTES: u64 = 256 << 20;

/// Jobs handed to the worker at a time: one rendering, one waiting.
const IN_FLIGHT: usize = 2;

/// GPU time the worker's batches aim for, in milliseconds: the longest it
/// holds the window's frames back, about a frame and a half at 60 Hz.
/// Shorter batches would let the window in sooner but cost the ladder
/// speed (it renders a hundred rungs in under a minute), since every
/// batch waits for its slowest pixels.
const BATCH_MS: f64 = 25.0;

/// Whether `doc` at `px` needs more than `f32` arithmetic: an image the
/// stage cannot render within a frame.
pub fn is_deep(doc: &Document, px: [u32; 2]) -> bool {
    if doc.drawn().is_some() {
        return false;
    }
    let mode = doc
        .precision
        .filter(|m| *m != PrecisionMode::CpuBignum)
        .unwrap_or_else(|| PrecisionMode::for_map(&doc.formula_params(px).map));
    mode != PrecisionMode::F32
}

/// One rung: what it shows and, once rendered, its image.
#[derive(Debug)]
struct Rung {
    /// The magnification it is first shown at.
    mag: f64,
    /// Seconds into the step the camera reaches `mag`.
    at: f64,
    /// Its document: the camera's view at `mag`, framed wider.
    doc: Document,
    /// Its size in pixels.
    px: [u32; 2],
    /// Whether any view it serves is deep (the stage renders the rest).
    needed: bool,
    /// Its pixel map, for placing it under a view.
    map: PixelMap,
    state: RungState,
}

#[derive(Debug)]
enum RungState {
    Missing,
    Queued,
    Ready {
        _texture: wgpu::Texture,
        view: wgpu::TextureView,
    },
    /// Rendered, passed by the camera and given back; rendered again if
    /// the camera comes back to it.
    Released,
    Failed,
}

/// A ladder move: the rungs of one step's camera.
#[derive(Debug)]
struct Dive {
    step: usize,
    rungs: Vec<Rung>,
}

/// A view rendered whole: where a ladder move ends.
#[derive(Debug)]
struct Hold {
    /// The document, colors aside.
    key: Document,
    /// The document as asked for.
    doc: Document,
    px: [u32; 2],
    state: HoldState,
}

#[derive(Debug)]
enum HoldState {
    Missing,
    Queued,
    Ready(Box<ImageState>),
    Taken,
    Failed,
}

/// Work for the worker.
enum Job {
    Rung {
        dive: usize,
        index: usize,
        doc: Box<Document>,
        px: [u32; 2],
    },
    Hold {
        index: usize,
        doc: Box<Document>,
        px: [u32; 2],
    },
}

/// Work done, on the CPU (the worker's device is not the window's).
enum Done {
    /// The worker has its passes and shaders and is taking jobs (an
    /// error if its deep-zoom shaders would not compile).
    Ready(Option<String>),
    Rung {
        dive: usize,
        index: usize,
        /// 8-bit RGBA, rows top to bottom.
        image: Result<Vec<u8>, String>,
    },
    Hold {
        index: usize,
        image: Result<ImageRecords, String>,
    },
}

/// The zoom ladders of a Showcase and the worker rendering them (see the
/// module notes).
pub struct Ladder {
    /// The window's device and queue, which the finished images go to.
    device: wgpu::Device,
    queue: wgpu::Queue,
    dives: Vec<Dive>,
    holds: Vec<Hold>,
    jobs: Sender<Job>,
    done: Receiver<Done>,
    in_flight: usize,
    /// The step playing.
    step: usize,
    /// The rung showing in that step's dive (0 before its dive).
    showing: usize,
    /// Rungs ahead of the one showing that may be kept.
    ahead: usize,
    /// The worker has compiled its shaders (see [`Ladder::ready`]).
    ready: bool,
    /// The first error, for the log.
    pub error: Option<String>,
    /// Rungs and whole views rendered so far.
    pub rendered: usize,
}

impl std::fmt::Debug for Ladder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ladder")
            .field("dives", &self.dives.len())
            .field("holds", &self.holds.len())
            .field("rendered", &self.rendered)
            .finish_non_exhaustive()
    }
}

impl Ladder {
    /// Plans the ladder of every `ladder = true` camera move in `demo` for
    /// a stage of `stage` pixels and starts the worker on `worker`'s device
    /// (images go to `window`'s). `None` when the demo has no such move.
    pub fn start(
        window: (&wgpu::Device, &wgpu::Queue),
        worker: (wgpu::Device, wgpu::Queue),
        demo: &Demo,
        timeline: &Timeline,
        stage: [u32; 2],
    ) -> Option<Self> {
        let px = [
            ((f64::from(stage[0]) * RUNG_FIELD * f64::from(RUNG_QUALITY)).round() as u32).max(1),
            ((f64::from(stage[1]) * RUNG_FIELD * f64::from(RUNG_QUALITY)).round() as u32).max(1),
        ];
        let mut dives = Vec::new();
        let mut holds = Vec::new();
        for (i, step) in demo.steps.iter().enumerate() {
            let ladder = step.camera.as_ref().is_some_and(|c| c.ladder);
            let plan = &timeline.plans[i];
            let Some((path, seconds)) = plan.camera.as_ref().filter(|_| ladder) else {
                continue;
            };
            let first = path.at(0.0).mag;
            let last = path.at(1.0).mag;
            if !(first > 0.0 && last > first) {
                continue;
            }
            let mut rungs = Vec::new();
            let mut mag = first;
            while mag <= last * RUNG_STEP {
                let at = plan.time_of_mag(mag).min(*seconds);
                let mut doc = plan.doc_at(step, at);
                // The display's iteration limit, though the frame is wider.
                doc.base_max_iter = doc.max_iter();
                doc.auto_max_iter = false;
                let shown_until = {
                    let mut d = doc.clone();
                    d.view.mag = (mag * RUNG_STEP).min(last);
                    d
                };
                doc.view.mag = mag / RUNG_FIELD;
                let map = doc.formula_params(px).map;
                rungs.push(Rung {
                    mag,
                    at,
                    needed: is_deep(&shown_until, stage),
                    doc,
                    px,
                    map,
                    state: RungState::Missing,
                });
                mag *= RUNG_STEP;
            }
            dives.push(Dive { step: i, rungs });
            let end = plan.doc_at(step, plan.duration);
            if is_deep(&end, stage) {
                holds.push(Hold {
                    key: image_key(&end),
                    doc: end,
                    px: stage,
                    state: HoldState::Missing,
                });
            }
        }
        if dives.is_empty() {
            return None;
        }
        let rung_bytes = u64::from(px[0]) * u64::from(px[1]) * 4;
        let ahead = (RUNG_BUDGET_BYTES / rung_bytes.max(1)).clamp(4, 512) as usize;
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (done_tx, done) = mpsc::channel::<Done>();
        let (device, queue) = worker;
        let spawned = std::thread::Builder::new()
            .name("zoom ladder".into())
            .spawn(move || work(&device, &queue, &job_rx, &done_tx));
        if let Err(e) = spawned {
            log::warn!("the zoom ladder could not start: {e}");
            return None;
        }
        let mut ladder = Self {
            device: window.0.clone(),
            queue: window.1.clone(),
            dives,
            holds,
            jobs,
            done,
            in_flight: 0,
            step: 0,
            showing: 0,
            ahead,
            ready: false,
            error: None,
            rendered: 0,
        };
        ladder.pump(0, 0.0);
        Some(ladder)
    }

    /// Takes in finished work and hands the worker more, for step `step`
    /// playing `t` seconds in. Call once a frame.
    pub fn pump(&mut self, step: usize, t: f64) {
        self.step = step;
        while let Ok(done) = self.done.try_recv() {
            if let Done::Ready(error) = done {
                self.ready = true;
                if let Some(e) = error {
                    self.error.get_or_insert(e);
                }
                continue;
            }
            self.in_flight = self.in_flight.saturating_sub(1);
            self.rendered += 1;
            match done {
                Done::Ready(_) => {}
                Done::Rung { dive, index, image } => {
                    let rung = &mut self.dives[dive].rungs[index];
                    rung.state = match image {
                        Ok(rgba) => {
                            let (texture, view) =
                                upload_rgba8(&self.device, &self.queue, rung.px, &rgba);
                            RungState::Ready {
                                _texture: texture,
                                view,
                            }
                        }
                        Err(e) => {
                            self.error.get_or_insert(e);
                            RungState::Failed
                        }
                    };
                }
                Done::Hold { index, image } => {
                    self.holds[index].state = match image {
                        Ok(records) => HoldState::Ready(Box::new(ImageState::from_records(
                            &self.device,
                            &self.queue,
                            &records,
                        ))),
                        Err(e) => {
                            self.error.get_or_insert(e);
                            HoldState::Failed
                        }
                    };
                }
            }
        }
        // The dive playing, or the next one, and the rung showing in it,
        // which [`Ladder::limit`] counts from.
        let dive = self
            .dives
            .iter()
            .position(|d| d.step == step)
            .or_else(|| self.dives.iter().position(|d| d.step > step));
        let showing = match dive {
            Some(d) if self.dives[d].step == step => self.dives[d]
                .rungs
                .iter()
                .rposition(|r| r.at <= t)
                .unwrap_or(0),
            _ => 0,
        };
        self.showing = showing;
        // Whole views first: one render each, needed when a dive ends.
        for index in 0..self.holds.len() {
            if self.in_flight >= IN_FLIGHT {
                return;
            }
            if matches!(self.holds[index].state, HoldState::Missing) {
                let h = &self.holds[index];
                let job = Job::Hold {
                    index,
                    doc: Box::new(h.doc.clone()),
                    px: h.px,
                };
                if self.jobs.send(job).is_ok() {
                    self.in_flight += 1;
                    self.holds[index].state = HoldState::Queued;
                }
            }
        }
        // That dive's rungs, from the one showing on.
        let Some(d) = dive else {
            return;
        };
        let dive = &mut self.dives[d];
        // Rungs passed long ago give their memory back (seeking back asks
        // for them again).
        for rung in dive.rungs.iter_mut().take(showing.saturating_sub(1)) {
            if matches!(rung.state, RungState::Ready { .. }) {
                rung.state = RungState::Released;
            }
        }
        for index in showing..dive.rungs.len().min(showing + self.ahead) {
            if self.in_flight >= IN_FLIGHT {
                break;
            }
            let rung = &mut dive.rungs[index];
            if !rung.needed || !matches!(rung.state, RungState::Missing | RungState::Released) {
                continue;
            }
            let job = Job::Rung {
                dive: d,
                index,
                doc: Box::new(rung.doc.clone()),
                px: rung.px,
            };
            if self.jobs.send(job).is_err() {
                self.error.get_or_insert("the zoom ladder stopped".into());
                break;
            }
            rung.state = RungState::Queued;
            self.in_flight += 1;
        }
    }

    /// How far into step `step` the camera may go with the rungs ready:
    /// `None` when it may go to the end. Rungs the camera has passed do not
    /// count, whether or not they still hold their image.
    pub fn limit(&self, step: usize) -> Option<f64> {
        let dive = self.dives.iter().find(|d| d.step == step)?;
        let from = if step == self.step { self.showing } else { 0 };
        let covered =
            |r: &Rung| !r.needed || matches!(r.state, RungState::Ready { .. } | RungState::Failed);
        let gap = dive.rungs.iter().skip(from).position(|r| !covered(r))?;
        Some(dive.rungs[from + gap].at)
    }

    /// Whether the worker has compiled its shaders and taken its share of
    /// the GPU: until then, starting the show could cost it frames (the
    /// live stage waits for this, see [`super::live`]).
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// Whether every rung and whole view is rendered (for tests and logs).
    pub fn finished(&self) -> bool {
        self.dives.iter().all(|d| {
            d.rungs
                .iter()
                .all(|r| !r.needed || !matches!(r.state, RungState::Missing | RungState::Queued))
        }) && self
            .holds
            .iter()
            .all(|h| !matches!(h.state, HoldState::Missing | HoldState::Queued))
    }

    /// The rungs of the dive that covers `doc`, if any: the rung below
    /// its magnification and the one above while it fades in.
    fn covering(&self, doc: &Document) -> Option<(&Dive, usize)> {
        let m = doc.view.mag;
        self.dives.iter().find_map(|dive| {
            let first = dive.rungs.first()?;
            let last = dive.rungs.last()?;
            if m < first.mag * 0.999 || m > last.mag * RUNG_STEP {
                return None;
            }
            let k = dive.rungs.iter().rposition(|r| r.mag <= m * 1.000_001)?;
            Some((dive, k))
        })
    }
}

impl Provider for Ladder {
    fn handles(&self, doc: &Document, px: [u32; 2]) -> bool {
        if !is_deep(doc, px) {
            return false;
        }
        let key = image_key(doc);
        self.dives.iter().any(|d| d.step == self.step) || self.holds.iter().any(|h| h.key == key)
    }

    fn take_exact(&mut self, doc: &Document, px: [u32; 2]) -> Option<ImageState> {
        let key = image_key(doc);
        let hold = self.holds.iter_mut().find(|h| h.key == key)?;
        if hold.px != px {
            // The stage changed size: render the view again at the new one.
            hold.px = px;
            hold.state = HoldState::Missing;
            return None;
        }
        match std::mem::replace(&mut hold.state, HoldState::Taken) {
            HoldState::Ready(image) => Some(*image),
            HoldState::Taken | HoldState::Failed => {
                // Asked again (a replay): render it again.
                hold.state = HoldState::Missing;
                None
            }
            other => {
                hold.state = other;
                None
            }
        }
    }

    fn stand_ins(&self, doc: &Document, px: [u32; 2]) -> Vec<StandIn<'_>> {
        let Some((dive, k)) = self.covering(doc) else {
            return Vec::new();
        };
        let display = doc.formula_params(px).map;
        let mut out = Vec::new();
        let below = &dive.rungs[k];
        let above = dive.rungs.get(k + 1);
        // The rung above covers the view from 1/RUNG_FIELD of its
        // magnification, and fades in from there.
        let fade = above.map_or(0.0, |a| {
            let from = (a.mag / RUNG_FIELD).log2();
            let to = a.mag.log2();
            smoothstep(((doc.view.mag.log2() - from) / (to - from)).clamp(0.0, 1.0)) as f32
        });
        match (
            view_of(below),
            above.and_then(|a| view_of(a).map(|v| (a, v))),
        ) {
            (Some(v), Some((a, va))) if fade > 0.0 => {
                out.push(stand_in(below, v, doc, &display, 1.0));
                out.push(stand_in(a, va, doc, &display, fade));
            }
            (Some(v), _) => out.push(stand_in(below, v, doc, &display, 1.0)),
            (None, Some((a, va))) if fade > 0.0 => {
                out.push(stand_in(a, va, doc, &display, 1.0));
            }
            _ => {
                // Nothing at this depth yet: the nearest rung below that is.
                if let Some(r) = dive.rungs[..k].iter().rev().find(|r| view_of(r).is_some()) {
                    let v = view_of(r).expect("found above");
                    out.push(stand_in(r, v, doc, &display, 1.0));
                }
            }
        }
        out
    }
}

/// A rung's image, once rendered.
fn view_of(r: &Rung) -> Option<&wgpu::TextureView> {
    match &r.state {
        RungState::Ready { view, .. } => Some(view),
        _ => None,
    }
}

/// `rung` placed under the view `doc` (whose pixel map is `display`).
fn stand_in<'a>(
    rung: &Rung,
    view: &'a wgpu::TextureView,
    doc: &Document,
    display: &PixelMap,
    alpha: f32,
) -> StandIn<'a> {
    let uv = rung_uv(
        &rung.map,
        &rung.doc.precise_center,
        display,
        &doc.precise_center,
    );
    StandIn { view, uv, alpha }
}

/// Where the view of `display` (centred on `center`) lies in a rung's
/// image of `rung` (centred on `rung_center`): left, top, right, bottom as
/// fractions of the rung.
pub fn rung_uv(
    rung: &PixelMap,
    rung_center: &BigComplex,
    display: &PixelMap,
    center: &BigComplex,
) -> [f32; 4] {
    // Work in units of the rung's pixel, so deep steps stay well in range.
    let unit = rung.step_x.re.hypot(rung.step_x.im).max(f64::MIN_POSITIVE);
    let scale = |c: Complex| Complex::new(c.re / unit, c.im / unit);
    let offset = center.sub(rung_center).to_complex();
    let d = scale(offset);
    let (sx, sy) = (scale(rung.step_x), scale(rung.step_y));
    let (dx, dy) = (scale(display.step_x), scale(display.step_y));
    let [w, h] = [f64::from(display.size[0]), f64::from(display.size[1])];
    let [rw, rh] = [f64::from(rung.size[0]), f64::from(rung.size[1])];
    // A point `q` from the rung's centre is at rung pixel (rw/2 + a,
    // rh/2 + b), where q = a·sx - b·sy.
    let det = -sx.re * sy.im + sy.re * sx.im;
    let to_rung = |x: f64, y: f64| {
        let q = Complex::new(
            d.re + (x - w / 2.0) * dx.re - (y - h / 2.0) * dy.re,
            d.im + (x - w / 2.0) * dx.im - (y - h / 2.0) * dy.im,
        );
        if det.abs() < 1e-300 {
            return (0.5, 0.5);
        }
        let a = (-q.re * sy.im + sy.re * q.im) / det;
        let b = (sx.re * q.im - sx.im * q.re) / det;
        ((rw / 2.0 + a) / rw, (rh / 2.0 + b) / rh)
    };
    let (u0, v0) = to_rung(0.0, 0.0);
    let (u1, v1) = to_rung(w, h);
    [u0 as f32, v0 as f32, u1 as f32, v1 as f32]
}

/// The worker: compiles its shaders, says it is ready, then renders each
/// job it is given, in order, until the ladder is dropped. Its GPU also
/// draws the window, so it renders in short batches (see
/// [`Renderer::share_gpu`]).
fn work(device: &wgpu::Device, queue: &wgpu::Queue, jobs: &Receiver<Job>, done: &Sender<Done>) {
    let mut renderer = Renderer::new(device, queue, &ff_color::Palette::default());
    renderer.share_gpu(BATCH_MS);
    let prepared = renderer.prepare_deep(device).err();
    if done.send(Done::Ready(prepared)).is_err() {
        return;
    }
    while let Ok(job) = jobs.recv() {
        let result = match job {
            Job::Rung {
                dive,
                index,
                doc,
                px,
            } => {
                let image = renderer
                    .render_stage(device, queue, &doc, px, 1.0)
                    .and_then(|()| {
                        let target = renderer.output().ok_or("nothing rendered")?;
                        Ok(read_rgba8(device, queue, target.output_texture(), px))
                    });
                Done::Rung { dive, index, image }
            }
            Job::Hold { index, doc, px } => {
                let mut image = ImageState::default();
                renderer.swap_image(&mut image);
                let result = renderer.render_stage(device, queue, &doc, px, 1.0);
                renderer.swap_image(&mut image);
                Done::Hold {
                    index,
                    image: result.and_then(|()| {
                        image
                            .to_records(device, queue)
                            .ok_or_else(|| "the whole view was not whole".to_string())
                    }),
                }
            }
        };
        if done.send(result).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::View;

    fn map(center: Complex, mag: f64, size: [u32; 2]) -> PixelMap {
        let mut d = Document {
            view: View { center, mag },
            ..Document::default()
        };
        d.sync_precise_center();
        d.formula_params(size).map
    }

    #[test]
    fn a_rung_frames_the_view_it_serves() {
        let c = Complex::new(-0.75, 0.1);
        let limbs = 2;
        let center = BigComplex::from_complex(c, limbs);
        // A rung framing 1.5 times the view, at the view's own centre.
        let rung = map(c, 100.0 / RUNG_FIELD, [300, 200]);
        let view = map(c, 100.0, [400, 266]);
        let [u0, v0, u1, v1] = rung_uv(&rung, &center, &view, &center);
        let third = 1.0 / 6.0;
        assert!((u0 - third as f32).abs() < 0.01, "{u0}");
        assert!((v0 - third as f32).abs() < 0.01, "{v0}");
        assert!((u1 - (1.0 - third) as f32).abs() < 0.01, "{u1}");
        assert!((v1 - (1.0 - third) as f32).abs() < 0.01, "{v1}");
        // Twice the magnification: half the part, still centred.
        let deeper = map(c, 200.0, [400, 266]);
        let [u0, _, u1, _] = rung_uv(&rung, &center, &deeper, &center);
        assert!(((u1 - u0) - 1.0 / 3.0).abs() < 0.01);
        assert!(((u0 + u1) / 2.0 - 0.5).abs() < 1e-4);
        // A view to the right of the rung's centre: its part moves right.
        let right = BigComplex::from_complex(c + Complex::new(0.002, 0.0), limbs);
        let [u0, v0, u1, v1] = rung_uv(&rung, &center, &deeper, &right);
        let expected = 0.5 + 0.002 / (300.0 * rung.step_x.re);
        assert!(
            (f64::from(u0 + u1) / 2.0 - expected).abs() < 1e-3,
            "{u0} {u1}"
        );
        assert!(((v0 + v1) / 2.0 - 0.5).abs() < 1e-4);
        // And up is up: a view above it lies nearer the top.
        let up = BigComplex::from_complex(c + Complex::new(0.0, 0.002), limbs);
        let [_, v0, _, v1] = rung_uv(&rung, &center, &deeper, &up);
        assert!((v0 + v1) / 2.0 < 0.45);
    }

    const DIVE: &str = "\
[demo]
id = \"dive\"
title = \"Dive\"
kind = \"showcase\"
par = \"dive.par\"

[[step]]
name = \"Start\"
load = \"Top\"
duration = 2.0

[[step]]
name = \"Down\"
duration = 6.0
camera = { to = \"Bottom\", ladder = true }

[[step]]
name = \"Hold\"
duration = 3.0
cycle = { speed = 8.0 }
";

    const DIVE_PAR: &str = "\
Top {
  reset type=mandel center-mag=-0.7485/0.1155/300 maxiter=400
}
Bottom {
  reset type=mandel maxiter=900
  center-mag=-0.74837600678337473192155928745301/0.11646706163946063188082072390346/1e12
}
";

    #[test]
    fn the_ladder_renders_ahead_and_lets_the_camera_through() {
        let Some(gpu) = crate::test_gpu::gpu() else {
            return;
        };
        let loaded =
            ff_formats::demo::load(Some("dive.ffdemo"), DIVE, Some("dive.par"), Some(DIVE_PAR))
                .expect("the dive demo");
        let player = super::super::Player::offline(loaded).unwrap();
        let stage = [96, 54];
        // The worker on a device of its own, as in the app.
        let worker =
            ff_render::request_worker_device(&gpu.adapter, &gpu.device).expect("a second device");
        let mut ladder = Ladder::start(
            (&gpu.device, &gpu.queue),
            worker,
            &player.demo,
            player.timeline(),
            stage,
        )
        .expect("a ladder");
        // Nothing rendered yet: the camera may not pass the first deep rung.
        let first_limit = ladder.limit(1).expect("a limit before any rung");
        assert!(first_limit < 6.0);
        let started = std::time::Instant::now();
        while !ladder.finished() {
            ladder.pump(1, 0.0);
            assert!(
                started.elapsed().as_secs() < 120,
                "the ladder took too long"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(ladder.error.is_none(), "{:?}", ladder.error);
        assert!(ladder.ready(), "the worker said it was ready first");
        assert_eq!(ladder.limit(1), None, "every rung is ready");
        assert!(ladder.rendered >= 10, "{} rendered", ladder.rendered);
        // Half way down the dive is deep, and the rungs stand in for it.
        let timeline = player.timeline();
        let mid = timeline.doc_at(&player.demo, 1, 4.0);
        assert!(is_deep(&mid, stage));
        assert!(ladder.handles(&mid, stage));
        let stand = ladder.stand_ins(&mid, stage);
        assert!(!stand.is_empty() && stand.len() <= 2);
        for s in &stand {
            let [u0, v0, u1, v1] = s.uv;
            assert!(
                u0 >= -0.01 && v0 >= -0.01 && u1 <= 1.01 && v1 <= 1.01,
                "{:?}",
                s.uv
            );
            assert!(u1 > u0 && v1 > v0);
        }
        // The held view at the end is rendered whole, once, for the stage.
        let end = timeline.doc_at(&player.demo, 2, 1.0);
        assert!(ladder.handles(&end, stage));
        let image = ladder.take_exact(&end, stage).expect("the held view");
        assert_eq!(image.whole(), Some(stage));
        assert!(ladder.take_exact(&end, stage).is_none(), "taken");
    }

    /// Plays step 1 of the dive as the live player does: the clock goes as
    /// far as the ladder's limit lets it, a frame at a time.
    fn play_the_dive(ladder: &mut Ladder) {
        let started = std::time::Instant::now();
        let mut t = 0.0;
        while t < 6.0 {
            ladder.pump(1, t);
            match ladder.limit(1) {
                Some(limit) if limit <= t => {
                    assert!(
                        started.elapsed().as_secs() < 120,
                        "held at {t:.2} s by the rung at {limit:.2} s"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                _ => t += 0.05,
            }
        }
    }

    #[test]
    fn passed_rungs_give_their_memory_back_without_holding_the_camera() {
        let Some(gpu) = crate::test_gpu::gpu() else {
            return;
        };
        let loaded =
            ff_formats::demo::load(Some("dive.ffdemo"), DIVE, Some("dive.par"), Some(DIVE_PAR))
                .expect("the dive demo");
        let player = super::super::Player::offline(loaded).unwrap();
        let worker =
            ff_render::request_worker_device(&gpu.adapter, &gpu.device).expect("a second device");
        let mut ladder = Ladder::start(
            (&gpu.device, &gpu.queue),
            worker,
            &player.demo,
            player.timeline(),
            [96, 54],
        )
        .expect("a ladder");
        // Once two deep rungs had gone by, the first of them held the
        // camera for ever (the Showcase's dive stopped at 10^4.5).
        play_the_dive(&mut ladder);
        let released = |l: &Ladder| {
            l.dives[0]
                .rungs
                .iter()
                .filter(|r| matches!(r.state, RungState::Released))
                .count()
        };
        assert!(released(&ladder) > 5, "passed rungs gave their memory back");
        assert!(ladder.error.is_none(), "{:?}", ladder.error);
        // Back to the start (a replay, or ← to the scene): the rungs given
        // back are rendered again, and hold the camera until they are.
        ladder.pump(1, 0.0);
        assert!(ladder.limit(1).is_some_and(|l| l < 6.0));
        play_the_dive(&mut ladder);
        assert!(ladder.error.is_none(), "{:?}", ladder.error);
    }

    #[test]
    fn deep_views_are_told_apart() {
        let mut d = Document::default();
        assert!(!is_deep(&d, [1920, 1080]));
        d.view.mag = 1e12;
        d.sync_precise_center();
        assert!(is_deep(&d, [1920, 1080]));
    }
}
