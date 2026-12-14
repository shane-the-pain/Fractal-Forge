// SPDX-License-Identifier: GPL-3.0-or-later

//! Deep-zoom (perturbation) images on the canvas (SPEC.md, "Deep-zoom
//! details"): a reference orbit computed on a worker thread, the image sent
//! to the GPU a batch of rectangles a frame, then glitch correction.
//!
//! A pan keeps the reference (docs/specs/smooth-navigation.md, section 4):
//! only the image centre's offset from it moves, at full precision. The
//! approximation table is rebuilt from the same orbit on a worker thread
//! when pixels leave its radius, and a new reference is computed at the
//! view's centre once the view is far from the old one, or a little way
//! from it and still. A new image shows an eighth-size preview first, made
//! with the last image's reference where that one can, so it comes before
//! the new reference does.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eframe::egui_wgpu::wgpu;
use ff_color::{ColorFrame, ColorPass};
use ff_core::deep::{self, DeepSettings, PerturbOptions, Reference, BLA_EPSILON};
use ff_core::{BigComplex, FeComplex, FloatExp, PixelMap, PixelRecord, RecordFlags};
use ff_render::{
    glitch_pick, preview_size, read_records, BatchSizer, GpuOrbit, GpuTable, GpuTimer,
    PerturbParams, PerturbPass, RenderTarget, FRAME_BUDGET_MS,
};

use super::place::Place;
use super::work::{PixRect, Work};
use super::{color_target, CanvasRenderer, IterateKey, MAX_RECTS_PER_BATCH};
use crate::document::Document;

#[cfg(test)]
mod pan_tests;

/// Glitch-correction rounds allowed per deep image, and again after a pan
/// whose strips bring new glitches.
const MAX_CORRECTIONS: u32 = 16;

/// Unusable timer readings in a row after which deep batches give the GPU
/// timer up, and are waited for and timed instead.
const UNUSABLE_READINGS: u32 = 3;

/// How far from a borrowed reference a preview may be, in preview pixels:
/// further, its pixels' offsets from that reference would swamp the steps
/// between them.
const PREVIEW_REACH: f64 = 65536.0;

/// Pixels in the first deep batch, before the GPU's pace is known: a
/// perturbation pixel can cost thousands of times an `f32` one.
const FIRST_BATCH: u64 = 1 << 13;

/// Reference orbits computed for the canvas in this process.
static REFERENCES: AtomicU64 = AtomicU64::new(0);

/// How many reference orbits the canvas has computed in this process.
pub fn references_computed() -> u64 {
    REFERENCES.load(Ordering::Relaxed)
}

/// How the deep-zoom image on screen is coming along, for the status bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeepStatus {
    /// Fraction of the canvas's pixels done in the current round.
    pub progress: f32,
    /// References used.
    pub references: u32,
    /// Seconds since the image was started (the total once finished).
    pub seconds: f64,
    /// Whether the image is complete.
    pub finished: bool,
    /// Pixels still glitched at the end.
    pub glitched_left: u32,
}

/// When a panned deep image takes a new reference at the view's centre
/// (docs/specs/smooth-navigation.md, 4.3). Distances are in canvas
/// diagonals between the view's centre and the reference.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recentre {
    /// At once, even while the view moves, beyond this distance.
    pub far: f64,
    /// Once the view has been still this long...
    pub still: Duration,
    /// ...beyond this distance.
    pub near: f64,
}

impl Default for Recentre {
    fn default() -> Self {
        Self {
            far: 1.0,
            still: Duration::from_millis(400),
            near: 0.5,
        }
    }
}

/// A reference orbit and its approximation table, kept so that pans go on
/// using them and they can go back on the GPU after a glitch correction
/// used it for another reference. The worker threads convert both to the
/// GPU's layout, so that the frame that sends them only copies them.
struct Kept {
    /// Tells references apart: a rebuilt table must be for this orbit.
    id: u64,
    settings: DeepSettings,
    /// The orbit itself, which a wider table is built from.
    orbit: Arc<Reference>,
    gpu_orbit: GpuOrbit,
    gpu_table: GpuTable,
    /// The largest `|δc|` the table holds for.
    radius: FloatExp,
    /// The pass's upload generation once the GPU holds this reference.
    uploaded: Option<u64>,
    /// A wider table came after the GPU got the orbit: only it goes up.
    table_changed: bool,
}

impl Kept {
    fn new(
        id: u64,
        settings: DeepSettings,
        orbit: Reference,
        (gpu_orbit, gpu_table): (GpuOrbit, GpuTable),
        radius: FloatExp,
    ) -> Self {
        Self {
            id,
            settings,
            orbit: Arc::new(orbit),
            gpu_orbit,
            gpu_table,
            radius,
            uploaded: None,
            table_changed: false,
        }
    }

    fn point(&self) -> &BigComplex {
        &self.orbit.point
    }

    /// Makes sure the GPU holds this reference and its newest table: the
    /// table alone if the GPU holds the orbit already.
    fn upload(&mut self, perturb: &mut PerturbPass, device: &wgpu::Device, queue: &wgpu::Queue) {
        let holds_orbit = self.uploaded == Some(perturb.upload_generation());
        if holds_orbit && !self.table_changed {
            return;
        }
        let orbit = (!holds_orbit).then_some(&self.gpu_orbit);
        perturb.upload_gpu(device, queue, orbit, &self.gpu_table);
        self.uploaded = Some(perturb.upload_generation());
        self.table_changed = false;
    }
}

/// What deep images keep from one to the next: the reference a pan goes on
/// using, and how big a batch the GPU gets through in a frame.
pub struct DeepKit {
    /// The newest reference of the deep image on screen, or of the last one.
    main: Option<Kept>,
    next_id: u64,
    /// Batch sizes: a deep pixel costs far more than an `f32` one, so deep
    /// images have a sizer of their own.
    pub(super) sizer: BatchSizer,
    /// The GPU's timestamps, where it has them, size the batches; without
    /// them each batch is waited for and timed from when it was sent.
    pub(super) timer: Option<GpuTimer>,
    /// Pixels of the batch being timed.
    timed: Option<u64>,
    /// Unusable timer readings in a row.
    unusable: u32,
    /// When a panned image takes a new reference.
    pub(super) recentre: Recentre,
    /// The perturbation loop's refinements (tests turn rebasing off to get
    /// glitches).
    pub(super) options: PerturbOptions,
    /// Reference orbits computed for this canvas.
    pub(super) references: u64,
}

impl DeepKit {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self {
            main: None,
            next_id: 0,
            sizer: BatchSizer::starting_at(FIRST_BATCH, FRAME_BUDGET_MS),
            timer: GpuTimer::new(device, queue),
            timed: None,
            unusable: 0,
            recentre: Recentre::default(),
            options: PerturbOptions::default(),
            references: 0,
        }
    }

    /// Forgets the last reference, so that the next image starts from
    /// nothing.
    pub(super) fn forget(&mut self) {
        self.main = None;
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// The GPU time of the last timed batch once it is known, which sizes
    /// the next batches. A timer whose readings keep coming out unusable is
    /// given up.
    fn read_timer(&mut self) -> Option<f64> {
        let timer = self.timer.as_mut()?;
        if !timer.is_pending() {
            return None;
        }
        let ms = timer.try_take_ms();
        if timer.is_pending() {
            return None;
        }
        let pixels = self.timed.take();
        match learn_from_reading(ms, &mut self.unusable) {
            Reading::Took(ms) => {
                if let Some(pixels) = pixels {
                    self.sizer.record(pixels, ms);
                }
                Some(ms)
            }
            Reading::Unusable => None,
            Reading::GiveUp => {
                // Each batch is waited for and timed from now on.
                self.timer = None;
                None
            }
        }
    }
}

/// What a timer reading says about a deep batch.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reading {
    /// The batch took this many milliseconds on the GPU.
    Took(f64),
    /// Nothing worth having: some GPUs read zero, and a reading can be lost.
    /// The next batch is the same size.
    Unusable,
    /// Too many unusable readings in a row: the timer is no use.
    GiveUp,
}

/// Judges a timer reading `ms`, counting unusable ones in a row in
/// `unusable`.
fn learn_from_reading(ms: Option<f64>, unusable: &mut u32) -> Reading {
    match ms.filter(|ms| ms.is_finite() && *ms > 0.0) {
        Some(ms) => {
            *unusable = 0;
            Reading::Took(ms)
        }
        None => {
            *unusable += 1;
            if *unusable >= UNUSABLE_READINGS {
                Reading::GiveUp
            } else {
                Reading::Unusable
            }
        }
    }
}

/// `center − point` at full precision, as floatexp: where an image's centre
/// sits from a reference.
fn offset_from(center: &BigComplex, point: &BigComplex) -> FeComplex {
    let frac = center.frac_limbs().max(point.frac_limbs());
    center.with_frac(frac).sub(&point.with_frac(frac)).to_fe()
}

/// The length of `map`'s diagonal in the plane.
fn diagonal(map: &PixelMap) -> FloatExp {
    let [w, h] = map.size.map(f64::from);
    FloatExp::from_f64((map.step_x.norm() * w).hypot(map.step_y.norm() * h))
}

/// The largest `|δc|` in `rect` of an image over `map` whose centre sits
/// `offset` from the reference: at one of its corners.
fn rect_dc(offset: FeComplex, map: &PixelMap, rect: &PixRect) -> FloatExp {
    let x1 = rect.x1.saturating_sub(1).max(rect.x0);
    let y1 = rect.y1.saturating_sub(1).max(rect.y0);
    [(rect.x0, rect.y0), (x1, rect.y0), (rect.x0, y1), (x1, y1)]
        .into_iter()
        .map(|(x, y)| deep::pixel_dc(offset, map, x, y).norm())
        .fold(FloatExp::ZERO, FloatExp::max)
}

/// Whether a record is a computed pixel flagged as glitched.
fn is_glitched(r: &PixelRecord) -> bool {
    !r.is_empty() && r.flags().contains(RecordFlags::GLITCH)
}

/// Takes up to `budget` pixels of `work` (at least one row), in up to
/// [`MAX_RECTS_PER_BATCH`] rectangles of whole rows, as long as `ok` holds
/// for the next one: narrow strips are as cheap as wide bands per pixel.
/// (See [`Work::next_rects`]: a deep image is shown once its margin and
/// glitch correction are done too, so a batch need not end at the view.)
fn take_rects(work: &mut Work, budget: u64, ok: impl Fn(&PixRect) -> bool) -> Vec<PixRect> {
    work.next_rects_where(budget, MAX_RECTS_PER_BATCH, false, ok)
}

/// Why a reference orbit is computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    /// The image's first reference, at its centre.
    Main,
    /// A new reference at the centre of a view panned away from the old one.
    Recentre,
    /// A reference at a glitched pixel, for a correction round.
    Correction,
}

/// A reference orbit, its table, and both in the GPU's layout.
type Orbit = (Reference, (GpuOrbit, GpuTable));

/// A reference orbit and its table on a worker thread. Dropping it stops
/// the thread: an orbit for a view the canvas has left would hold up the
/// one for the view it is on.
struct OrbitWorker {
    purpose: Purpose,
    /// The image it is for (see `DeepJob::generation`).
    generation: u64,
    settings: DeepSettings,
    radius: FloatExp,
    rx: mpsc::Receiver<Orbit>,
    stop: Arc<AtomicBool>,
}

impl OrbitWorker {
    /// Computes the orbit at `point` with `settings`, and its table for
    /// `|δc|` up to `radius`.
    fn spawn(
        purpose: Purpose,
        generation: u64,
        settings: DeepSettings,
        point: BigComplex,
        radius: FloatExp,
        kit: &mut DeepKit,
    ) -> Self {
        REFERENCES.fetch_add(1, Ordering::Relaxed);
        kit.references += 1;
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("deep-zoom reference".into())
            .spawn(move || {
                // Once stopped, nobody is listening: the thread just ends.
                let go_on = || !stopped.load(Ordering::Relaxed);
                let Some(reference) = deep::reference_orbit_unless(&settings, &point, &stopped)
                else {
                    return;
                };
                if !go_on() {
                    return;
                }
                let table = deep::build_bla(&reference, &settings.formula, radius, BLA_EPSILON);
                if !go_on() {
                    return;
                }
                let gpu = (GpuOrbit::new(&reference), GpuTable::new(&table));
                let _ = tx.send((reference, gpu));
            })
            .expect("cannot start the reference-orbit thread");
        Self {
            purpose,
            generation,
            settings,
            radius,
            rx,
            stop,
        }
    }
}

impl Drop for OrbitWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A table for a wider radius, built from a reference's own orbit on a
/// worker thread, in the GPU's layout.
struct TableWorker {
    /// The reference it is for.
    id: u64,
    radius: FloatExp,
    rx: mpsc::Receiver<GpuTable>,
}

impl TableWorker {
    fn spawn(kept: &Kept, radius: FloatExp) -> Self {
        let (tx, rx) = mpsc::channel();
        let orbit = Arc::clone(&kept.orbit);
        let formula = kept.settings.formula;
        std::thread::Builder::new()
            .name("deep-zoom table".into())
            .spawn(move || {
                let table = deep::build_bla(&orbit, &formula, radius, BLA_EPSILON);
                let _ = tx.send(GpuTable::new(&table));
            })
            .expect("cannot start the approximation-table thread");
        Self {
            id: kept.id,
            radius,
            rx,
        }
    }
}

/// A quarter-size image of a new view, shown over the stand-in until the
/// image covers it.
struct Preview {
    /// The canvas's view at a quarter of the size each way.
    map: PixelMap,
    /// Where it is (it stays there if the view pans).
    place: Place,
    /// Rows from this one on are still to compute.
    next: u32,
    /// All of it is computed.
    done: bool,
}

/// The size of a deep preview: an eighth of the canvas each way, a quarter
/// of an `f32` preview's pixels. A deep pixel can cost thousands of times an
/// `f32` one, and zooming in fills the view with the dearest ones: after
/// `bench-pan`'s zoom into MinibrotE100 at 1920×1080, a quarter-size preview
/// takes about 800 ms on lavapipe, an eighth-size one 140 ms.
fn deep_preview_size(size: [u32; 2]) -> [u32; 2] {
    let [w, h] = preview_size(size);
    [w.div_ceil(2), h.div_ceil(2)]
}

impl Preview {
    fn of(key: &IterateKey) -> Self {
        let map = key.map.resized(deep_preview_size(key.map.size));
        Self {
            map,
            place: Place {
                center: key.center.clone(),
                map,
            },
            next: 0,
            done: false,
        }
    }
}

/// A round of glitch correction: a reference at a glitched pixel, and every
/// glitched pixel of the image computed again against it.
struct Correction {
    /// Over the whole image, the offset from the round's reference.
    params: PerturbParams,
    reference: Option<Kept>,
    work: Work,
    /// Pixels of the image for each glitched one: only those cost anything,
    /// so the round's batches are this much bigger.
    sparseness: u64,
}

/// What to do this frame.
enum Choice {
    Wait,
    /// Rows of the preview, against the kit's reference.
    Preview(PerturbParams, PixRect),
    /// Pixels of the image never computed.
    Image(Vec<PixRect>),
    /// Glitched pixels, against the correction round's reference.
    Correction(Vec<PixRect>),
    /// The image is complete.
    Shown,
    /// Nothing is left to do.
    Finished,
}

/// What a frame of deep work did.
pub(super) enum DeepStep {
    /// Nothing new on screen.
    Waiting,
    /// A batch was sent, and colored.
    Drew,
    /// The image is complete; the job may stay to re-centre.
    Shown,
    /// The job is done.
    Finished,
}

/// A deep-zoom image in the making. Its references are computed on worker
/// threads and its pixels sent a batch a frame, so the canvas stays
/// responsive however long the image takes.
pub(super) struct DeepJob {
    pub(super) key: IterateKey,
    /// Over the whole image, margin included; `offset` is the image's
    /// centre minus the point of the kit's reference.
    params: PerturbParams,
    center: BigComplex,
    /// Counts new images: orbits started for an older one are dropped.
    generation: u64,
    /// The kit's reference is this image's (once its first has arrived).
    main: Option<u64>,
    /// One reference orbit at a time; one the image no longer needs is
    /// dropped, which stops it.
    orbit: Option<OrbitWorker>,
    table: Option<TableWorker>,
    preview: Option<Preview>,
    /// Pixels never computed yet.
    pub(super) work: Work,
    correction: Option<Correction>,
    /// The GPU's glitch counter has counted pixels that may still be
    /// glitched.
    glitches: bool,
    /// Pixels may be glitched that the counter has not counted: a
    /// correction round (which clears the counter) was cut short by a pan.
    unsure: bool,
    /// Batches were sent since the counter was last read.
    uncounted: bool,
    /// Clear the counter before the next batch (a new image).
    clear_count: bool,
    /// Set once the GPU has finished the last batch.
    idle: Arc<AtomicBool>,
    /// When the view last moved.
    moved: Option<Instant>,
    /// Pixels the canvas shows.
    visible_pixels: u64,
    /// References this image used: its own, then one per re-centre and per
    /// correction round.
    references: u32,
    /// Correction rounds since the image started, or since a pan's strips
    /// brought new glitches.
    corrections: u32,
    /// Pixels still glitched when last counted.
    glitched_left: u32,
    /// The view moved since the glitches were last counted.
    panned: bool,
    started: Instant,
    /// Seconds the image took, once complete.
    took: Option<f64>,
    /// The image is complete (the job may stay to re-centre).
    pub(super) shown: bool,
}

impl DeepJob {
    fn blank(
        key: IterateKey,
        mut params: PerturbParams,
        center: BigComplex,
        work: Work,
        kit: &DeepKit,
    ) -> Self {
        params.options = kit.options;
        Self {
            visible_pixels: key.view().area(),
            key,
            params,
            center,
            generation: 0,
            main: None,
            orbit: None,
            table: None,
            preview: None,
            work,
            correction: None,
            glitches: false,
            unsure: false,
            uncounted: false,
            clear_count: false,
            idle: Arc::new(AtomicBool::new(true)),
            moved: None,
            references: 0,
            corrections: 0,
            glitched_left: 0,
            panned: false,
            started: Instant::now(),
            took: None,
            shown: false,
        }
    }

    /// A new image of `key` centred on `center`: a reference there, a
    /// preview, then `work`.
    pub(super) fn start(
        key: IterateKey,
        params: PerturbParams,
        center: BigComplex,
        work: Work,
        kit: &DeepKit,
    ) -> Self {
        let mut job = Self::blank(key, params, center, work, kit);
        job.new_image();
        job
    }

    /// Switches to a new image. A reference orbit being computed for the
    /// old one is stopped, so the new image's starts at once.
    pub(super) fn retarget(
        &mut self,
        key: IterateKey,
        mut params: PerturbParams,
        center: BigComplex,
        work: Work,
        kit: &DeepKit,
    ) {
        params.options = kit.options;
        self.visible_pixels = key.view().area();
        self.key = key;
        self.params = params;
        self.center = center;
        self.work = work;
        self.new_image();
    }

    fn new_image(&mut self) {
        self.generation += 1;
        self.main = None;
        self.orbit = None;
        self.table = None;
        self.preview = Some(Preview::of(&self.key));
        self.correction = None;
        self.glitches = false;
        self.unsure = false;
        self.uncounted = false;
        self.clear_count = true;
        self.moved = None;
        self.references = 0;
        self.corrections = 0;
        self.glitched_left = 0;
        self.panned = false;
        self.started = Instant::now();
        self.took = None;
        self.shown = false;
    }

    /// Goes on with an image a pan moved after its job ended: against the
    /// kit's reference if it is for the same settings, else a new one.
    pub(super) fn resume(
        key: IterateKey,
        params: PerturbParams,
        center: BigComplex,
        work: Work,
        kit: &DeepKit,
    ) -> Self {
        let mut job = Self::blank(key, params, center, work, kit);
        job.moved = Some(Instant::now());
        if let Some(m) = kit
            .main
            .as_ref()
            .filter(|m| m.settings == job.params.settings)
        {
            job.main = Some(m.id);
            job.params.offset = offset_from(&job.center, m.point());
        }
        job
    }

    /// The view moved by `d` whole pixels and the image with it: the work
    /// left moves too, the exposed strips are added, and the offset from the
    /// reference follows the centre. A correction round in progress is
    /// dropped, its reference too if still on its way, and does not count
    /// against the rounds allowed; the glitched pixels it had not reached
    /// are found again from the records.
    pub(super) fn shift(
        &mut self,
        d: [i32; 2],
        key: IterateKey,
        mut params: PerturbParams,
        center: BigComplex,
        kit: &DeepKit,
    ) {
        params.options = kit.options;
        if let Some(m) = self.main_ref(kit) {
            params.offset = offset_from(&center, m.point());
        }
        self.visible_pixels = key.view().area();
        self.key = key;
        self.params = params;
        self.center = center;
        self.work.shift(d);
        if self.correction.take().is_some() {
            self.unsure = true;
            self.corrections = self.corrections.saturating_sub(1);
        }
        if self
            .orbit
            .as_ref()
            .is_some_and(|o| o.purpose == Purpose::Correction)
        {
            self.orbit = None;
        }
        self.panned = true;
        self.moved = Some(Instant::now());
        self.took = None;
        self.shown = false;
    }

    /// The kit's reference, if it is this image's.
    fn main_ref<'k>(&self, kit: &'k DeepKit) -> Option<&'k Kept> {
        kit.main.as_ref().filter(|m| Some(m.id) == self.main)
    }

    /// How far the view's centre is from the reference, in canvas
    /// diagonals.
    fn distance(&self) -> f64 {
        self.params
            .offset
            .norm()
            .div(diagonal(&self.key.map))
            .to_f64()
    }

    /// Whether the view has been still for the re-centre's wait (or never
    /// moved).
    fn still(&self, kit: &DeepKit) -> bool {
        self.moved.is_none_or(|t| t.elapsed() >= kit.recentre.still)
    }

    /// Whether a new reference at the view's centre is due.
    fn recentre_due(&self, kit: &DeepKit, still: bool) -> bool {
        if self.main.is_none() {
            return false;
        }
        let d = self.distance();
        // Glitch correction goes first once the view is still: it finishes
        // the image (unless its rounds have run out).
        let correcting = self.correction.is_some()
            || ((self.glitches || self.unsure) && self.corrections < MAX_CORRECTIONS);
        d > kit.recentre.far || (still && d > kit.recentre.near && !correcting)
    }

    /// The canvas's preview, once it is all computed: where it is.
    pub(super) fn preview_place(&self) -> Option<&Place> {
        self.preview.as_ref().filter(|p| p.done).map(|p| &p.place)
    }

    /// The size of the preview, if the image has one.
    pub(super) fn preview_size(&self) -> Option<[u32; 2]> {
        self.preview.as_ref().map(|p| p.map.size)
    }

    pub(super) fn status(&self, finished: bool) -> DeepStatus {
        let visible = self.visible_pixels.max(1) as f32;
        let progress = match &self.correction {
            _ if finished => 1.0,
            Some(c) => 1.0 - c.work.visible_left() as f32 / visible,
            None if self.main.is_none() => 0.0,
            None => 1.0 - self.work.visible_left() as f32 / visible,
        };
        DeepStatus {
            progress,
            references: self.references,
            seconds: self
                .took
                .unwrap_or_else(|| self.started.elapsed().as_secs_f64()),
            finished,
            glitched_left: self.glitched_left,
        }
    }

    /// Takes what the worker threads have finished.
    fn receive(&mut self, kit: &mut DeepKit) -> Result<(), String> {
        if let Some(w) = &self.orbit {
            match w.rx.try_recv() {
                Ok((reference, gpu)) => {
                    if let Some(w) = self.orbit.take() {
                        if w.generation == self.generation {
                            self.take_orbit(&w, reference, gpu, kit);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("the reference-orbit thread stopped".into())
                }
            }
        }
        if let Some(w) = &self.table {
            match w.rx.try_recv() {
                Ok(table) => {
                    if let Some(w) = self.table.take() {
                        // Dropped if a new reference came in meanwhile.
                        if let Some(m) = kit.main.as_mut().filter(|m| m.id == w.id) {
                            m.gpu_table = table;
                            m.radius = w.radius;
                            m.table_changed = true;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("the approximation-table thread stopped".into())
                }
            }
        }
        Ok(())
    }

    fn take_orbit(
        &mut self,
        w: &OrbitWorker,
        reference: Reference,
        gpu: (GpuOrbit, GpuTable),
        kit: &mut DeepKit,
    ) {
        let kept = Kept::new(kit.new_id(), w.settings, reference, gpu, w.radius);
        match w.purpose {
            Purpose::Main | Purpose::Recentre => {
                // Pixels already computed stay as they are: against either
                // reference they come out the same within the tolerance, so
                // the switch shows nothing.
                self.references += 1;
                self.params.offset = offset_from(&self.center, kept.point());
                self.main = Some(kept.id);
                kit.main = Some(kept);
            }
            Purpose::Correction => {
                if let Some(c) = self.correction.as_mut().filter(|c| c.reference.is_none()) {
                    self.references += 1;
                    c.reference = Some(kept);
                }
            }
        }
    }

    /// Starts what is due on worker threads: the image's reference or a new
    /// one at the view's centre, and a table for a wider radius when a pan
    /// nears the edge of the one there is (a pan never waits for an orbit).
    fn plan(&mut self, kit: &mut DeepKit, still: bool) {
        let map = self.params.map;
        if self.orbit.is_none() {
            let purpose = if self.main.is_none() {
                Some(Purpose::Main)
            } else if self.recentre_due(kit, still) {
                Some(Purpose::Recentre)
            } else {
                None
            };
            if let Some(purpose) = purpose {
                // A new image's table fits it exactly; a re-centred one
                // leaves room for the pan to go on.
                let mut radius = deep::max_dc(FeComplex::ZERO, &map);
                if purpose == Purpose::Recentre {
                    radius = radius.add(diagonal(&self.key.map));
                }
                self.orbit = Some(OrbitWorker::spawn(
                    purpose,
                    self.generation,
                    self.params.settings,
                    self.center.clone(),
                    radius,
                    kit,
                ));
            }
        }
        if self.table.is_none() && !self.params.offset.is_zero() {
            if let Some(m) = self.main_ref(kit) {
                let need = deep::max_dc(self.params.offset, &map);
                let room = diagonal(&self.key.map);
                if need.add(room.scale(0.5)) > m.radius {
                    self.table = Some(TableWorker::spawn(m, need.add(room)));
                }
            }
        }
    }

    /// The preview's parameters against the kit's reference, if that
    /// reference can make it: the same formula, a table wide enough, and
    /// near enough for the preview's pixels to stay apart. A shorter orbit
    /// limits the preview's iterations.
    fn preview_params(&self, p: &Preview, kit: &DeepKit) -> Option<PerturbParams> {
        let m = kit.main.as_ref()?;
        let s = self.params.settings;
        let same = DeepSettings {
            max_iter: m.settings.max_iter,
            ..s
        };
        if same != m.settings {
            return None;
        }
        let offset = offset_from(&p.place.center, m.point());
        let reach = FloatExp::from_f64(p.map.pixel_step() * PREVIEW_REACH);
        if deep::max_dc(offset, &p.map) > m.radius || offset.norm() > reach {
            return None;
        }
        Some(PerturbParams {
            settings: DeepSettings {
                max_iter: s.max_iter.min(m.settings.max_iter),
                ..s
            },
            map: p.map,
            offset,
            ..self.params.clone()
        })
    }

    /// Pixels to send in a batch.
    fn budget(&self, kit: &DeepKit) -> u64 {
        // At most a sixteenth of the canvas: costs vary from row to row, so
        // a batch sized from cheap rows can land on dear ones.
        let cap = self.key.view().area() / u64::from(BatchSizer::MIN_BATCHES_PER_IMAGE);
        kit.sizer.pixels().min(cap).max(1)
    }

    /// What to send this frame, once the GPU has finished the last batch:
    /// the preview, then the image's pixels, then glitch correction.
    #[allow(clippy::too_many_arguments)]
    fn choose(
        &mut self,
        kit: &mut DeepKit,
        perturb: &mut PerturbPass,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        full: &RenderTarget,
        still: bool,
        iterated: &mut u64,
    ) -> Choice {
        let budget = self.budget(kit);
        let preview = self
            .preview
            .as_ref()
            .filter(|p| !p.done)
            .map(|p| (p.map.size, p.next, self.preview_params(p, kit)));
        if let Some(([w, h], next, params)) = preview {
            match params {
                Some(params) if next < h => {
                    let rows = ((budget / u64::from(w.max(1))).max(1)).min(u64::from(h)) as u32;
                    let rect = PixRect::new(0, next, w, (next + rows).min(h));
                    if let Some(p) = self.preview.as_mut() {
                        p.next = rect.y1;
                    }
                    return Choice::Preview(params, rect);
                }
                _ if next >= h => {
                    if let Some(p) = self.preview.as_mut() {
                        p.done = true;
                    }
                }
                // Until the image's own reference comes.
                None if self.main.is_none() => return Choice::Wait,
                // Not even the image's own reference can make it (the view
                // moved on before that reference was started): the image
                // comes without one.
                _ => self.preview = None,
            }
            // The preview's glitches are not the image's.
            perturb.reset_glitch_count(queue);
        }
        if let Some(c) = &mut self.correction {
            if c.reference.is_none() {
                return Choice::Wait;
            }
            let rects = take_rects(&mut c.work, budget.saturating_mul(c.sparseness), |_| true);
            if !rects.is_empty() {
                return Choice::Correction(rects);
            }
            // The round is over: the counter holds the pixels still glitched.
            self.correction = None;
            self.uncounted = true;
        }
        if !self.work.is_done() {
            let Some(m) = self.main_ref(kit) else {
                return Choice::Wait;
            };
            let (offset, map, radius) = (self.params.offset, self.params.map, m.radius);
            // Pixels beyond the table's radius wait for the wider table,
            // which a pan asks for before it is needed.
            let rects = take_rects(&mut self.work, budget, |r| {
                rect_dc(offset, &map, r) <= radius
            });
            return if rects.is_empty() {
                Choice::Wait
            } else {
                Choice::Image(rects)
            };
        }
        if std::mem::take(&mut self.uncounted) {
            let n = perturb.glitch_count(device, queue);
            // A pan whose strips brought new glitches gets rounds of its
            // own; one that brought none goes on with the rounds left.
            if std::mem::take(&mut self.panned) && n > self.glitched_left {
                self.corrections = 0;
            }
            self.glitched_left = n;
            self.glitches |= n > 0;
        }
        if (self.glitches || self.unsure) && self.corrections < MAX_CORRECTIONS {
            // Not while the view moves (a pan would drop the round), and
            // one orbit at a time.
            if !still || self.orbit.is_some() {
                return Choice::Wait;
            }
            self.start_correction(kit, perturb, device, queue, full, iterated);
            if self.correction.is_some() {
                return Choice::Wait;
            }
        }
        if !self.shown {
            self.shown = true;
            self.took = Some(self.started.elapsed().as_secs_f64());
            // The image covers it now.
            self.preview = None;
            return Choice::Shown;
        }
        // Stay while a new reference is on its way or will be once the
        // view is still.
        let recentring = self
            .orbit
            .as_ref()
            .is_some_and(|o| o.purpose == Purpose::Recentre);
        if recentring || (self.main.is_some() && self.distance() > kit.recentre.near) {
            Choice::Wait
        } else {
            Choice::Finished
        }
    }

    /// Looks for glitched pixels in the records and, if there are any, starts
    /// a correction round: a new reference at the glitched pixel nearest the
    /// glitches' centre, against which only glitched pixels are redone.
    #[allow(clippy::too_many_arguments)]
    fn start_correction(
        &mut self,
        kit: &mut DeepKit,
        perturb: &mut PerturbPass,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        full: &RenderTarget,
        iterated: &mut u64,
    ) {
        let [w, h] = self.params.map.size;
        let records = read_records(device, queue, full, w, h);
        let glitched = records.iter().filter(|r| is_glitched(r)).count() as u64;
        // The round counts what it leaves glitched from zero.
        perturb.reset_glitch_count(queue);
        self.glitches = false;
        self.unsure = false;
        let Some((col, row)) = glitch_pick(&records, w) else {
            // The glitched pixels counted have moved out of the image.
            self.glitched_left = 0;
            return;
        };
        self.corrections += 1;
        let dc = deep::pixel_dc(FeComplex::ZERO, &self.params.map, col, row);
        let mut params = self.params.clone();
        params.offset = dc.neg();
        let radius = deep::max_dc(params.offset, &params.map);
        self.orbit = Some(OrbitWorker::spawn(
            Purpose::Correction,
            self.generation,
            params.settings,
            self.center.offset(dc),
            radius,
            kit,
        ));
        self.correction = Some(Correction {
            params,
            reference: None,
            work: Work::whole([w, h], self.key.view()),
            sparseness: (u64::from(w) * u64::from(h) / glitched.max(1)).max(1),
        });
        // Only the glitched pixels are computed again.
        *iterated += glitched;
    }
}

#[cfg(test)]
impl DeepJob {
    /// As if the reference orbit's thread stopped without a result (a panic
    /// in it): the next frame stops the image on an error.
    pub(super) fn lose_orbit(&mut self) {
        let (tx, rx) = mpsc::channel();
        drop(tx);
        self.orbit.as_mut().expect("an orbit on its way").rx = rx;
    }
}

/// Sends `rects` over `params` to the GPU, one submission each (each pass
/// writes its uniforms), colored as they go together with the pixels next
/// to them (distance shading's seam). With `timed`, the GPU's timestamps
/// time the whole batch where it has them.
#[allow(clippy::too_many_arguments)]
fn send(
    perturb: &mut PerturbPass,
    color: &mut ColorPass,
    kit: &mut DeepKit,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &RenderTarget,
    params: &PerturbParams,
    rects: &[PixRect],
    only_glitched: bool,
    timed: bool,
    doc: &Document,
    frame: &ColorFrame,
) -> Result<u64, String> {
    let size = params.map.size;
    let writes = kit
        .timer
        .as_mut()
        .filter(|_| timed)
        .and_then(GpuTimer::frame_writes);
    let timing = writes.is_some();
    let last = rects.len().saturating_sub(1);
    let mut area = 0;
    for (i, rect) in rects.iter().enumerate() {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("deep-zoom batch"),
        });
        let begin = writes.as_ref().filter(|_| i == 0).map(|w| w.first.clone());
        let end = writes
            .as_ref()
            .filter(|_| i == last)
            .map(|w| w.last.clone());
        if let Err(e) = perturb.encode_rect(
            device,
            queue,
            &mut encoder,
            target,
            params,
            [rect.rows(), rect.cols()],
            only_glitched,
            begin,
        ) {
            if timing {
                // Its timestamps were taken and never resolved: the timer
                // would wait for them for ever.
                kit.timer = None;
            }
            return Err(e.to_string());
        }
        let around = rect.grown(size);
        color.encode_rect(
            device,
            queue,
            &mut encoder,
            color_target(target),
            size,
            [around.rows(), around.cols()],
            &doc.colors,
            frame,
            end,
        );
        queue.submit([encoder.finish()]);
        area += rect.area();
    }
    if writes.is_some() {
        if let Some(timer) = kit.timer.as_mut() {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("deep-zoom batch timing"),
            });
            timer.resolve(&mut encoder);
            queue.submit([encoder.finish()]);
            timer.after_submit();
            kit.timed = Some(area);
        }
    }
    Ok(area)
}

/// The moment a batch about to be sent is timed from. Without timestamps,
/// the GPU first finishes what it was given before (such as a pan's shift),
/// so that the time until it has finished the batch is the batch's own.
fn timing_from(timer: &Option<GpuTimer>, device: &wgpu::Device) -> Instant {
    if timer.is_none() {
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
    }
    Instant::now()
}

impl CanvasRenderer {
    /// Does this frame's share of the deep image and updates its status;
    /// whether a batch was sent.
    pub(super) fn deep_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        frame: &ColorFrame,
    ) -> bool {
        if self.deep.is_none() {
            return false;
        }
        let step = match self.advance_deep(device, queue, doc, frame) {
            Ok(step) => step,
            Err(e) => {
                let Some(job) = self.deep.take() else {
                    return false;
                };
                if job.shown {
                    // A complete image that only waited to re-centre stays
                    // as it is, and a pan goes on from it.
                    log::warn!("deep zoom: {e}");
                    return false;
                }
                // The image stays as far as it got (it can be saved as it
                // is), but it is not tried again, nor moved by a pan.
                self.error = Some(e);
                self.failed = Some(job.key.clone());
                self.last_iterate = Some(job.key);
                return false;
            }
        };
        let Some(job) = self.deep.as_ref() else {
            return false;
        };
        let status = job.status(job.shown);
        self.deep_status = Some(status);
        match step {
            DeepStep::Waiting => false,
            DeepStep::Drew => true,
            DeepStep::Shown => {
                let key = job.key.clone();
                self.last_render_s = Some(status.seconds);
                self.error = None;
                self.mark_shown(&key);
                false
            }
            DeepStep::Finished => {
                self.deep = None;
                false
            }
        }
    }

    /// Does this frame's share of the deep image: takes what the workers
    /// finished, starts what is due, and sends a batch once the GPU has
    /// finished the last one.
    fn advance_deep(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        frame: &ColorFrame,
    ) -> Result<DeepStep, String> {
        let Self {
            deep,
            deep_kit: kit,
            perturb,
            color,
            preview_color,
            full,
            small,
            pixels_iterated,
            last_gpu_ms,
            ..
        } = self;
        let (Some(job), Some(full)) = (deep.as_mut(), full.target.as_ref()) else {
            return Ok(DeepStep::Waiting);
        };
        job.receive(kit)?;
        if let Some(ms) = kit.read_timer() {
            *last_gpu_ms = Some(ms);
        }
        let still = job.still(kit);
        job.plan(kit, still);
        if !job.idle.load(Ordering::Acquire) {
            return Ok(DeepStep::Waiting);
        }
        if std::mem::take(&mut job.clear_count) {
            perturb.reset_glitch_count(queue);
        }
        let choice = job.choose(kit, perturb, device, queue, full, still, pixels_iterated);
        // A batch to learn the GPU's pace from, and when it was sent.
        let (area, learn) = match choice {
            Choice::Wait => return Ok(DeepStep::Waiting),
            Choice::Shown => return Ok(DeepStep::Shown),
            Choice::Finished => return Ok(DeepStep::Finished),
            Choice::Preview(params, rect) => {
                let (Some(main), Some(small)) = (kit.main.as_mut(), small.target.as_ref()) else {
                    return Ok(DeepStep::Waiting);
                };
                main.upload(perturb, device, queue);
                let sent = timing_from(&kit.timer, device);
                let area = send(
                    perturb,
                    preview_color,
                    kit,
                    device,
                    queue,
                    small,
                    &params,
                    &[rect],
                    false,
                    true,
                    doc,
                    frame,
                )?;
                (area, Some(sent))
            }
            Choice::Image(rects) => {
                if let Some(main) = kit.main.as_mut() {
                    debug_assert!(
                        rects
                            .iter()
                            .all(|r| rect_dc(job.params.offset, &job.params.map, r) <= main.radius),
                        "an image batch within its table's radius"
                    );
                    main.upload(perturb, device, queue);
                }
                let sent = timing_from(&kit.timer, device);
                let area = send(
                    perturb,
                    color,
                    kit,
                    device,
                    queue,
                    full,
                    &job.params,
                    &rects,
                    false,
                    true,
                    doc,
                    frame,
                )?;
                *pixels_iterated += area;
                job.uncounted = true;
                (area, Some(sent))
            }
            Choice::Correction(rects) => {
                let Some(c) = job.correction.as_mut() else {
                    return Ok(DeepStep::Waiting);
                };
                if let Some(r) = c.reference.as_mut() {
                    r.upload(perturb, device, queue);
                }
                // A correction pass skips most pixels: its pace says nothing
                // about the image's, so it is neither timed nor learned from.
                let area = send(
                    perturb, color, kit, device, queue, full, &c.params, &rects, true, false, doc,
                    frame,
                )?;
                job.uncounted = true;
                (area, None)
            }
        };
        job.idle.store(false, Ordering::Release);
        let flag = Arc::clone(&job.idle);
        queue.on_submitted_work_done(move || flag.store(true, Ordering::Release));
        if let (Some(sent), None) = (learn, &kit.timer) {
            // Without timestamps, the time from sending the batch until the
            // GPU has finished it. Looking once a frame cannot tell: at 60 Hz
            // every batch would seem a frame long, and with frames that wait
            // for the GPU every one would seem to fit.
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            let ms = sent.elapsed().as_secs_f64() * 1e3;
            kit.sizer.record(area, ms);
            *last_gpu_ms = Some(ms);
        }
        Ok(DeepStep::Drew)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::Complex;

    fn map(size: [u32; 2]) -> PixelMap {
        PixelMap::from_center_mag(size, Complex::ZERO, 1e30, 1.0, 0.0, 0.0)
    }

    #[test]
    fn offsets_are_taken_at_full_precision() {
        let limbs = 4;
        let point = BigComplex::parse("0.1", "-0.2", limbs).unwrap();
        let tiny = FeComplex::from_complex(Complex::new(3e-60, -1e-61));
        let center = point.offset(tiny);
        let d = offset_from(&center, &point).to_complex();
        assert!(
            (d.re - 3e-60).abs() < 1e-70 && (d.im + 1e-61).abs() < 1e-70,
            "{d:?}"
        );
        assert!(offset_from(&point, &point).is_zero());
    }

    #[test]
    fn a_rectangle_reaches_furthest_at_a_corner() {
        let m = map([40, 30]);
        let whole = PixRect::whole(m.size);
        assert_eq!(
            rect_dc(FeComplex::ZERO, &m, &whole),
            deep::max_dc(FeComplex::ZERO, &m)
        );
        // Off to one side, a strip on that side reaches further than one on
        // the other.
        let offset = deep::pixel_dc(FeComplex::ZERO, &m, 0, 15);
        let left = rect_dc(offset, &m, &PixRect::new(0, 0, 4, 30));
        let right = rect_dc(offset, &m, &PixRect::new(36, 0, 40, 30));
        assert!(left > right);
        // Every pixel lies within its rectangle's reach.
        let r = PixRect::new(5, 7, 13, 21);
        let reach = rect_dc(offset, &m, &r);
        for y in r.rows() {
            for x in r.cols() {
                assert!(deep::pixel_dc(offset, &m, x, y).norm() <= reach);
            }
        }
    }

    #[test]
    fn the_diagonal_is_the_canvas_corner_to_corner() {
        let m = map([300, 400]);
        let corner = deep::pixel_dc(FeComplex::ZERO, &m, 0, 0)
            .sub(deep::pixel_dc(FeComplex::ZERO, &m, 299, 399))
            .norm()
            .to_f64();
        let d = diagonal(&m).to_f64();
        // Pixel centres, half a pixel in from the corners.
        assert!(d > corner && d < corner * 1.01, "{d} {corner}");
    }

    #[test]
    fn a_timer_is_given_up_after_three_unusable_readings_in_a_row() {
        let mut n = 0;
        assert_eq!(learn_from_reading(Some(2.0), &mut n), Reading::Took(2.0));
        assert_eq!(learn_from_reading(Some(0.0), &mut n), Reading::Unusable);
        assert_eq!(learn_from_reading(None, &mut n), Reading::Unusable);
        // A usable reading between them starts the count again.
        assert_eq!(learn_from_reading(Some(1.5), &mut n), Reading::Took(1.5));
        assert_eq!(
            learn_from_reading(Some(f64::NAN), &mut n),
            Reading::Unusable
        );
        assert_eq!(learn_from_reading(Some(-1.0), &mut n), Reading::Unusable);
        assert_eq!(
            learn_from_reading(Some(f64::INFINITY), &mut n),
            Reading::GiveUp
        );
    }

    #[test]
    fn batches_take_narrow_strips_by_pixel_count_and_stop_where_told() {
        // A narrow strip in view: a batch takes many of its rows at once.
        let size = [200, 100];
        let mut work = Work::none(size, PixRect::whole(size));
        work.shift([10, 0]);
        let rects = take_rects(&mut work.clone(), 800, |_| true);
        assert_eq!(rects.len(), 1);
        assert_eq!((rects[0].width(), rects[0].height()), (10, 80));
        // A whole image: whole workgroups of rows of the front rectangle,
        // up to the budget (20 rows' worth), and the batch ends there.
        let mut whole = Work::whole(size, PixRect::whole(size));
        let rects = take_rects(&mut whole, 4000, |_| true);
        assert_eq!(rects, [PixRect::new(0, 0, 200, 16)]);
        // Rectangles refused stay in the work, in order.
        let before = work.clone();
        assert!(take_rects(&mut work, 800, |_| false).is_empty());
        assert_eq!(work, before);
        // Several small strips go in one batch.
        let mut strips = Work::none(size, PixRect::whole(size));
        strips.shift([3, 2]);
        let rects = take_rects(&mut strips, 100_000, |_| true);
        assert_eq!(rects.len(), 2);
        assert!(strips.is_done());
    }
}
