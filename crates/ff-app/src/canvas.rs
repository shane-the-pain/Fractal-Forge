// SPDX-License-Identifier: GPL-3.0-or-later

//! The fractal canvas: GPU rendering into an egui texture, and mouse/trackpad input.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, PointerButton, Pos2, Rect, Sense, Stroke, Vec2};
use eframe::egui_wgpu::{self, wgpu};
use ff_color::{ColorFrame, ColorPass, ColorSettings, Palette};
use ff_core::deep::{self, BlaTable, Reference, BLA_EPSILON};
use ff_core::ir::ProgramParams;
use ff_core::{BigComplex, Complex, FeComplex, PixelMap, PrecisionMode};
use ff_render::{
    glitch_pick, preview_size, read_records, Band, BatchSizer, FormulaParams, FormulaPass,
    FormulaShader, GeometryJob, GeometryPass, GpuTimer, PerturbParams, PerturbPass, RenderTarget,
    Scene, ThumbnailJob, Thumbnailer, BAND_ROWS,
};

use crate::document::{scroll_action, Document, ScrollAction, ScrollSource, ScrollUnit, Source};
use crate::library::Pick;
use crate::navigate::{to_pixel, LocalFrame, Tool, ZoomBox};

/// Render-target capacities are rounded up to this many pixels so that dragging a
/// window edge does not reallocate GPU memory every frame.
const CAPACITY_STEP: u32 = 256;

/// Zoom factor for keyboard zoom and double-click.
const STEP_ZOOM: f64 = 2.0;

/// Glitch-correction rounds allowed per deep image.
const MAX_CORRECTIONS: u32 = 16;

/// What the last render was made from.
#[derive(Clone, Debug, PartialEq)]
struct IterateKey {
    map: PixelMap,
    /// The centre at full precision: deep pans move only this.
    center: BigComplex,
    source: Source,
    params: ProgramParams,
    /// The precision mode the user forced, if any.
    precision: Option<PrecisionMode>,
}

/// A deep-zoom image in the making. Its reference orbit is computed on a
/// worker thread and its rows are dispatched a few bands per frame, so the
/// canvas stays responsive however long the image takes.
struct DeepJob {
    key: IterateKey,
    params: PerturbParams,
    center: BigComplex,
    stage: DeepStage,
    /// References used so far (one more per glitch-correction round).
    references: u32,
    /// The reference being computed belongs to an older view: compute the
    /// current one when it arrives (one worker at a time).
    stale: bool,
    /// Bands submitted per batch, adapted to how quickly batches finish.
    bands_per_batch: u32,
    glitched_left: u32,
    started: Instant,
}

enum DeepStage {
    /// The reference orbit and approximation table, on a worker thread.
    Reference {
        rx: mpsc::Receiver<(Reference, BlaTable)>,
        only_glitched: bool,
    },
    /// Rows from `next` on are still to dispatch; `idle` is set once the
    /// GPU has finished the last batch.
    Bands {
        next: u32,
        only_glitched: bool,
        idle: Arc<AtomicBool>,
        batch_started: Instant,
    },
}

/// What a frame of deep work did.
enum DeepStep {
    /// Nothing new on screen yet.
    Waiting,
    /// More rows were dispatched: recolor.
    Drew,
    /// The image is complete.
    Finished,
}

/// How the deep image on screen is coming along, for the status bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeepStatus {
    /// Fraction of rows dispatched in the current round.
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

/// Computes a reference orbit at `point` and its approximation table on a
/// worker thread.
fn spawn_reference(
    params: &PerturbParams,
    point: BigComplex,
) -> mpsc::Receiver<(Reference, BlaTable)> {
    let (tx, rx) = mpsc::channel();
    let (settings, offset, map) = (params.settings, params.offset, params.map);
    std::thread::Builder::new()
        .name("deep-zoom reference".into())
        .spawn(move || {
            let reference = deep::reference_orbit(&settings, &point);
            let max_dc = deep::max_dc(offset, &map);
            let table = deep::build_bla(&reference, &settings.formula, max_dc, BLA_EPSILON);
            // The canvas may have moved on and dropped the receiver.
            let _ = tx.send((reference, table));
        })
        .expect("cannot start the reference-orbit thread");
    rx
}

impl DeepJob {
    fn start(key: IterateKey, params: PerturbParams, center: BigComplex) -> Self {
        Self {
            stage: DeepStage::Reference {
                rx: spawn_reference(&params, center.clone()),
                only_glitched: false,
            },
            key,
            params,
            center,
            references: 1,
            stale: false,
            bands_per_batch: 2,
            glitched_left: 0,
            started: Instant::now(),
        }
    }

    /// Switches to a new view. A reference already being computed finishes
    /// first, so at most one worker runs.
    fn retarget(&mut self, key: IterateKey, params: PerturbParams, center: BigComplex) {
        if let DeepStage::Reference { only_glitched, .. } = &mut self.stage {
            *only_glitched = false;
            self.stale = true;
            self.key = key;
            self.params = params;
            self.center = center;
            self.references = 1;
            self.glitched_left = 0;
            self.started = Instant::now();
        } else {
            let bands = self.bands_per_batch;
            *self = Self::start(key, params, center);
            self.bands_per_batch = bands;
        }
    }

    fn status(&self, finished: bool) -> DeepStatus {
        let progress = match &self.stage {
            DeepStage::Reference { .. } => 0.0,
            DeepStage::Bands { next, .. } => *next as f32 / self.params.map.size[1].max(1) as f32,
        };
        DeepStatus {
            progress: if finished { 1.0 } else { progress },
            references: self.references,
            seconds: self.started.elapsed().as_secs_f64(),
            finished,
            glitched_left: self.glitched_left,
        }
    }

    /// Does this frame's share of the work.
    fn advance(
        &mut self,
        perturb: &mut PerturbPass,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &RenderTarget,
    ) -> Result<DeepStep, String> {
        loop {
            match &mut self.stage {
                DeepStage::Reference { rx, only_glitched } => {
                    let (reference, table) = match rx.try_recv() {
                        Ok(r) => r,
                        Err(mpsc::TryRecvError::Empty) => return Ok(DeepStep::Waiting),
                        Err(mpsc::TryRecvError::Disconnected) => {
                            return Err("the reference-orbit thread stopped".into())
                        }
                    };
                    if self.stale {
                        self.stale = false;
                        self.stage = DeepStage::Reference {
                            rx: spawn_reference(&self.params, self.center.clone()),
                            only_glitched: false,
                        };
                        return Ok(DeepStep::Waiting);
                    }
                    perturb.upload(device, queue, &reference, &table);
                    perturb.reset_glitch_count(queue);
                    self.stage = DeepStage::Bands {
                        next: 0,
                        only_glitched: *only_glitched,
                        idle: Arc::new(AtomicBool::new(true)),
                        batch_started: Instant::now(),
                    };
                }
                DeepStage::Bands {
                    next,
                    only_glitched,
                    idle,
                    batch_started,
                } => {
                    if !idle.load(Ordering::Acquire) {
                        return Ok(DeepStep::Waiting);
                    }
                    let [w, h] = self.params.map.size;
                    if *next > 0 {
                        // Aim for batches of a frame or two.
                        let ms = batch_started.elapsed().as_secs_f64() * 1e3;
                        if ms < 10.0 {
                            self.bands_per_batch = (self.bands_per_batch * 2).min(64);
                        } else if ms > 40.0 {
                            self.bands_per_batch = (self.bands_per_batch / 2).max(1);
                        }
                    }
                    if *next >= h {
                        self.glitched_left = perturb.glitch_count(device, queue);
                        if self.glitched_left > 0 && self.references <= MAX_CORRECTIONS {
                            // A new reference at the glitched pixel nearest the
                            // glitches' centre; only glitched pixels are redone.
                            let records = read_records(device, queue, target, w, h);
                            if let Some((col, row)) = glitch_pick(&records, w) {
                                let dc =
                                    deep::pixel_dc(FeComplex::ZERO, &self.params.map, col, row);
                                self.params.offset = dc.neg();
                                self.references += 1;
                                self.stage = DeepStage::Reference {
                                    rx: spawn_reference(&self.params, self.center.offset(dc)),
                                    only_glitched: true,
                                };
                                return Ok(DeepStep::Waiting);
                            }
                        }
                        return Ok(DeepStep::Finished);
                    }
                    let mut row = *next;
                    for _ in 0..self.bands_per_batch {
                        if row >= h {
                            break;
                        }
                        let end = (row + BAND_ROWS).min(h);
                        let mut encoder =
                            device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                label: Some("deep-zoom band"),
                            });
                        perturb
                            .encode(
                                device,
                                queue,
                                &mut encoder,
                                target,
                                &self.params,
                                row..end,
                                *only_glitched,
                                None,
                            )
                            .map_err(|e| e.to_string())?;
                        // One band per submission: each writes the uniform.
                        queue.submit([encoder.finish()]);
                        row = end;
                    }
                    *next = row;
                    idle.store(false, Ordering::Release);
                    let flag = Arc::clone(idle);
                    queue.on_submitted_work_done(move || flag.store(true, Ordering::Release));
                    *batch_started = Instant::now();
                    return Ok(DeepStep::Drew);
                }
            }
        }
    }
}

/// How finely the canvas renders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Quality {
    /// One pixel per physical screen pixel.
    #[default]
    Full,
    /// Half the pixels each way, four times faster.
    Half,
}

impl Quality {
    /// Pixels per physical screen pixel, each way.
    pub fn scale(self) -> f32 {
        match self {
            Quality::Full => 1.0,
            Quality::Half => 0.5,
        }
    }

    /// Name for menus and tooltips.
    pub fn label(self) -> &'static str {
        match self {
            Quality::Full => "Full resolution",
            Quality::Half => "Half resolution (faster)",
        }
    }

    /// The other setting.
    pub fn toggled(self) -> Self {
        match self {
            Quality::Full => Quality::Half,
            Quality::Half => Quality::Full,
        }
    }
}

/// An f32 image in the making: a quarter-size preview first, then the full
/// image, one batch of rows per frame (see [`BatchSizer`]).
struct F32Job {
    key: IterateKey,
    params: FormulaParams,
    preview: FormulaParams,
    shader: FormulaShader,
    stage: F32Stage,
    /// Set once the GPU has finished the last batch.
    idle: Arc<AtomicBool>,
    /// When the batch in flight was submitted, and its size in pixels.
    batch: Option<(Instant, u64)>,
    started: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum F32Stage {
    /// Rows of the preview from this one on are still to compute.
    Preview(u32),
    /// Rows of the full image from this one on are still to compute.
    Full(u32),
}

/// A drawn image (L-system, IFS or attractor) in the making: one batch of
/// points, orbits, rows or lines per frame, the whole image recolored after
/// each (densities are scaled to the densest pixel so far).
struct DrawnJob {
    key: IterateKey,
    job: GeometryJob,
    /// Set once the GPU has finished the last batch.
    idle: Arc<AtomicBool>,
    /// When the batch in flight was submitted, and its size in units.
    batch: Option<(Instant, u64)>,
    started: Instant,
}

/// A render target with its egui texture.
#[derive(Default)]
struct Layer {
    target: Option<RenderTarget>,
    texture: Option<egui::TextureId>,
}

impl Layer {
    /// Makes sure the target can hold `size`; returns true if it was
    /// (re)allocated, which loses its contents.
    fn ensure(
        &mut self,
        render_state: &egui_wgpu::RenderState,
        size: [u32; 2],
        max_pixels: u64,
        filter: wgpu::FilterMode,
    ) -> bool {
        let [w, h] = size;
        let fits = self.target.as_ref().is_some_and(|t| {
            let (cw, ch) = t.capacity();
            // Reuse unless too small, or more than four times too big.
            t.fits(w, h) && u64::from(cw) * u64::from(ch) <= 4 * u64::from(w) * u64::from(h)
        });
        if fits {
            return false;
        }
        let round = |v: u32| v.div_ceil(CAPACITY_STEP) * CAPACITY_STEP;
        let mut cap = [round(w), round(h)];
        // Rounding up must not break the device limit.
        if u64::from(cap[0]) * u64::from(cap[1]) > max_pixels {
            cap = [w, h];
        }
        let device = &render_state.device;
        let target = RenderTarget::new(device, cap[0], cap[1]);
        let mut renderer = render_state.renderer.write();
        match self.texture {
            Some(id) => renderer.update_egui_texture_from_wgpu_texture(
                device,
                target.output_view(),
                filter,
                id,
            ),
            None => {
                self.texture =
                    Some(renderer.register_native_texture(device, target.output_view(), filter));
            }
        }
        self.target = Some(target);
        true
    }

    /// The part of the texture holding a `size` image.
    fn uv(&self, size: [u32; 2]) -> Rect {
        let (cw, ch) = self.target.as_ref().map_or((1, 1), |t| t.capacity());
        Rect::from_min_max(
            Pos2::ZERO,
            Pos2::new(size[0] as f32 / cw as f32, size[1] as f32 / ch as f32),
        )
    }
}

/// What to paint on the canvas this frame.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// The full-size texture and the part of it holding the image.
    pub full: Option<(egui::TextureId, Rect)>,
    /// While an image is coming in: the quarter-size preview behind it, and
    /// how many of the full image's rows (as a fraction) are done.
    pub preview: Option<(egui::TextureId, Rect, f32)>,
}

/// GPU state behind the canvas.
pub struct CanvasRenderer {
    render_state: egui_wgpu::RenderState,
    iterate: FormulaPass,
    perturb: PerturbPass,
    deep: Option<DeepJob>,
    f32_job: Option<F32Job>,
    geometry: Option<GeometryPass>,
    drawn_job: Option<DrawnJob>,
    sizer: BatchSizer,
    color: ColorPass,
    preview_color: ColorPass,
    timer: Option<GpuTimer>,
    full: Layer,
    small: Layer,
    thumbnailer: Thumbnailer,
    thumbnail: Option<(u64, ThumbnailJob)>,
    last_iterate: Option<IterateKey>,
    last_colors: Option<(ColorSettings, ColorFrame)>,
    palette: Palette,
    max_pixels: u64,
    /// GPU time of the most recent timed batch or recolor, in milliseconds.
    pub last_gpu_ms: Option<f64>,
    /// Wall time of the last finished image, in seconds.
    pub last_render_s: Option<f64>,
    /// Why the last shader could not be built, if it could not.
    pub error: Option<String>,
    /// Size actually rendered last, in pixels.
    pub rendered_size: [u32; 2],
    /// The arithmetic of the image on screen.
    pub precision: PrecisionMode,
    /// The deep-zoom image on screen, while perturbation is in use.
    pub deep_status: Option<DeepStatus>,
    /// Progress of the f32 image coming in (0 to 1), while it is.
    pub progress: Option<f32>,
    /// Why the view is not rendered as deep as it needs, if it is not.
    pub notice: Option<String>,
}

impl std::fmt::Debug for CanvasRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CanvasRenderer")
            .field("rendered_size", &self.rendered_size)
            .field("last_gpu_ms", &self.last_gpu_ms)
            .finish_non_exhaustive()
    }
}

/// What a frame of f32 work did.
enum F32Step {
    Waiting,
    /// A batch was dispatched and colored: into the preview (`true`) or
    /// the full image.
    Drew(bool),
    Finished,
}

impl CanvasRenderer {
    /// Creates the passes on eframe's device.
    pub fn new(render_state: &egui_wgpu::RenderState) -> Self {
        let device = &render_state.device;
        let queue = &render_state.queue;
        Self {
            iterate: FormulaPass::new(device),
            perturb: PerturbPass::new(device),
            deep: None,
            f32_job: None,
            geometry: None,
            drawn_job: None,
            sizer: BatchSizer::default(),
            color: ColorPass::new(device, queue, &Palette::default()),
            preview_color: ColorPass::new(device, queue, &Palette::default()),
            palette: Palette::default(),
            timer: GpuTimer::new(device, queue),
            full: Layer::default(),
            small: Layer::default(),
            thumbnailer: Thumbnailer::new(device),
            thumbnail: None,
            last_iterate: None,
            last_colors: None,
            max_pixels: RenderTarget::max_pixels(&device.limits()),
            last_gpu_ms: None,
            last_render_s: None,
            error: None,
            rendered_size: [0, 0],
            precision: PrecisionMode::F32,
            deep_status: None,
            progress: None,
            notice: None,
            render_state: render_state.clone(),
        }
    }

    /// "Adapter · Backend".
    pub fn adapter_summary(&self) -> String {
        ff_render::adapter_summary(&self.render_state.adapter.get_info())
    }

    /// eframe's wgpu state (device, queue, egui renderer).
    pub fn render_state(&self) -> &egui_wgpu::RenderState {
        &self.render_state
    }

    /// The size to render for a canvas of `size` pixels, within GPU limits.
    fn fit_size(&self, size: [u32; 2]) -> [u32; 2] {
        let [w, h] = [size[0].max(1), size[1].max(1)];
        let pixels = u64::from(w) * u64::from(h);
        if pixels <= self.max_pixels {
            return [w, h];
        }
        let s = (self.max_pixels as f64 / pixels as f64).sqrt();
        [
            ((f64::from(w) * s) as u32).max(1),
            ((f64::from(h) * s) as u32).max(1),
        ]
    }

    /// Whether an image is still coming in.
    pub fn busy(&self) -> bool {
        self.deep.is_some() || self.f32_job.is_some() || self.drawn_job.is_some()
    }

    /// Renders `doc` for a canvas of `size` pixels if anything changed, a
    /// batch at a time, and returns what to paint. `ctx` is asked to
    /// repaint until the image is complete.
    fn prepare(&mut self, doc: &Document, size: [u32; 2], ctx: &egui::Context) -> Frame {
        let render_size = self.fit_size(size);
        if self.full.ensure(
            &self.render_state,
            render_size,
            self.max_pixels,
            wgpu::FilterMode::Nearest,
        ) {
            self.last_iterate = None;
            self.last_colors = None;
            // Batches already submitted wrote to the old records.
            self.deep = None;
            self.f32_job = None;
            self.drawn_job = None;
            self.thumbnail = None;
        }
        let small_size = preview_size(render_size);
        self.small.ensure(
            &self.render_state,
            small_size,
            self.max_pixels,
            wgpu::FilterMode::Linear,
        );
        let empty = Frame {
            full: None,
            preview: None,
        };
        let (Some(full_texture), Some(_)) = (self.full.texture, self.full.target.as_ref()) else {
            return empty;
        };

        let params = doc.formula_params(render_size);
        let key = IterateKey {
            map: params.map,
            center: doc.precise_center.clone(),
            source: doc.source.clone(),
            params: params.program.clone(),
            precision: doc.precision,
        };
        let frame = if doc.drawn().is_some() {
            ColorFrame::DRAWN
        } else {
            ColorFrame::for_params(&params.program)
        };
        let mut recolor = self.last_colors != Some((doc.colors, frame));
        if self.palette != doc.palette {
            let queue = &self.render_state.queue;
            self.color.set_palette(queue, &doc.palette);
            self.preview_color.set_palette(queue, &doc.palette);
            self.palette = doc.palette.clone();
            recolor = true;
        }

        let shown = self.last_iterate.as_ref() == Some(&key);
        let in_progress = self.deep.as_ref().is_some_and(|j| j.key == key)
            || self.f32_job.as_ref().is_some_and(|j| j.key == key)
            || self.drawn_job.as_ref().is_some_and(|j| j.key == key);
        if !shown && !in_progress {
            self.start(doc, &key, &params);
        }

        let device = self.render_state.device.clone();
        let queue = self.render_state.queue.clone();

        // Deep work for this frame.
        let mut deep_drew = false;
        if let (Some(job), Some(target)) = (&mut self.deep, self.full.target.as_ref()) {
            match job.advance(&mut self.perturb, &device, &queue, target) {
                Ok(DeepStep::Waiting) => self.deep_status = Some(job.status(false)),
                Ok(DeepStep::Drew) => {
                    deep_drew = true;
                    self.deep_status = Some(job.status(false));
                }
                Ok(DeepStep::Finished) => {
                    let status = job.status(true);
                    self.last_render_s = Some(status.seconds);
                    self.deep_status = Some(status);
                    self.last_iterate = Some(job.key.clone());
                    self.rendered_size = render_size;
                    self.error = None;
                    self.deep = None;
                    recolor = true;
                }
                Err(e) => {
                    self.error = Some(e);
                    self.last_iterate = Some(job.key.clone());
                    self.deep = None;
                }
            }
        }

        // Drawn work for this frame: each batch recolors the whole image.
        let mut drawn_drew = false;
        if self.drawn_job.is_some() {
            match self.advance_drawn(&device, &queue, doc, &frame, render_size) {
                F32Step::Waiting => {}
                F32Step::Drew(_) => drawn_drew = true,
                F32Step::Finished => {
                    if let Some(job) = self.drawn_job.take() {
                        self.last_render_s = Some(job.started.elapsed().as_secs_f64());
                        self.last_iterate = Some(job.key);
                    }
                    self.rendered_size = render_size;
                    self.progress = None;
                }
            }
        }

        // f32 work for this frame.
        let mut f32_drew = None;
        if self.f32_job.is_some() {
            match self.advance_f32(&device, &queue, doc, &frame) {
                F32Step::Waiting => {}
                F32Step::Drew(preview) => f32_drew = Some(preview),
                F32Step::Finished => {
                    if let Some(job) = self.f32_job.take() {
                        self.last_render_s = Some(job.started.elapsed().as_secs_f64());
                        self.last_iterate = Some(job.key);
                    }
                    self.rendered_size = render_size;
                    self.progress = None;
                }
            }
        }
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(8));
            // Lets `on_submitted_work_done` fire.
            let _ = device.poll(wgpu::PollType::Poll);
        }

        // Recolor (palette edits, cycling) without iterating. f32 batches
        // color only the rows they wrote, so a color change recolors the
        // whole image and its preview; deep bands are colored here.
        let have_image = self.last_iterate.is_some() || self.busy();
        if (recolor && have_image && !drawn_drew) || deep_drew {
            let timed = recolor && !deep_drew;
            self.color_full(&device, &queue, doc, &frame, render_size, timed);
        }
        if recolor && self.f32_job.is_some() {
            self.color_preview(&device, &queue, doc, &frame);
        }
        if recolor || deep_drew || drawn_drew || f32_drew.is_some() {
            self.last_colors = Some((doc.colors, frame));
        }

        if let Some(timer) = self.timer.as_mut() {
            if timer.is_pending() {
                // Fires map callbacks without blocking.
                let _ = device.poll(wgpu::PollType::Poll);
                if let Some(ms) = timer.try_take_ms() {
                    self.last_gpu_ms = Some(ms);
                }
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }

        let full = Some((full_texture, self.full.uv(render_size)));
        let preview = match (&self.f32_job, self.small.texture) {
            (Some(job), Some(texture)) => {
                let done = match job.stage {
                    F32Stage::Preview(_) => None,
                    F32Stage::Full(next) => Some(next as f32 / render_size[1].max(1) as f32),
                };
                done.map(|d| (texture, self.small.uv(job.preview.map.size), d))
            }
            _ => None,
        };
        Frame { full, preview }
    }

    /// Starts rendering `key`: perturbation when the view is too deep for
    /// `f32` (or the user forced it), plain `f32` otherwise.
    fn start(&mut self, doc: &Document, key: &IterateKey, params: &FormulaParams) {
        self.drawn_job = None;
        if let Some(drawn) = doc.drawn() {
            self.start_drawn(doc, drawn, key, params);
            return;
        }
        let auto = PrecisionMode::for_map(&params.map);
        let mode = match doc.precision {
            Some(PrecisionMode::CpuBignum) | None => auto,
            Some(forced) => forced,
        };
        let deep = match mode {
            PrecisionMode::F32 | PrecisionMode::CpuBignum => Ok(None),
            PrecisionMode::PerturbationF32 | PrecisionMode::PerturbationFloatExp => {
                let name = doc.builtin().map_or("formula", |t| t.name);
                let floatexp = mode == PrecisionMode::PerturbationFloatExp;
                PerturbParams::for_type(name, &params.program, params.map, floatexp).map(Some)
            }
        };
        self.thumbnail = None;
        match deep {
            Ok(Some(pp)) => {
                self.notice = None;
                self.precision = mode;
                self.f32_job = None;
                self.progress = None;
                let center = doc.precise_center.clone();
                match &mut self.deep {
                    Some(job) => job.retarget(key.clone(), pp, center),
                    None => self.deep = Some(DeepJob::start(key.clone(), pp, center)),
                }
            }
            Ok(None) | Err(_) => {
                self.notice = match (&deep, auto) {
                    (Err(reason), _) => Some(format!(
                        "{reason}; showing f32, which turns blocky at this depth"
                    )),
                    (_, PrecisionMode::PerturbationF32 | PrecisionMode::PerturbationFloatExp) => {
                        Some("f32 is forced; it turns blocky at this depth".into())
                    }
                    _ => None,
                };
                self.precision = PrecisionMode::F32;
                self.deep = None;
                self.deep_status = None;
                let device = self.render_state.device.clone();
                match self
                    .iterate
                    .shader(&device, &doc.program(), &params.program)
                {
                    Ok(shader) => {
                        self.error = None;
                        let preview_map = params.map.resized(preview_size(params.map.size));
                        let preview = FormulaParams {
                            map: preview_map,
                            ..params.clone()
                        };
                        self.f32_job = Some(F32Job {
                            key: key.clone(),
                            params: params.clone(),
                            preview,
                            shader,
                            stage: F32Stage::Preview(0),
                            idle: Arc::new(AtomicBool::new(true)),
                            batch: None,
                            started: Instant::now(),
                        });
                        self.progress = Some(0.0);
                    }
                    Err(e) => {
                        // Keep showing the last image; the error goes on screen.
                        self.error = Some(e.to_string());
                        self.f32_job = None;
                        self.last_iterate = Some(key.clone());
                    }
                }
            }
        }
    }

    /// Starts drawing an L-system, IFS or attractor into the full layer.
    fn start_drawn(
        &mut self,
        doc: &Document,
        drawn: &ff_core::drawn::Drawn,
        key: &IterateKey,
        params: &FormulaParams,
    ) {
        self.thumbnail = None;
        self.deep = None;
        self.deep_status = None;
        self.f32_job = None;
        self.precision = PrecisionMode::F32;
        self.error = None;
        let Some(target) = self.full.target.as_ref() else {
            return;
        };
        let device = &self.render_state.device;
        let queue = &self.render_state.queue;
        let geometry = self
            .geometry
            .get_or_insert_with(|| GeometryPass::new(device));
        let (scene, truncated) = Scene::for_drawn(drawn, doc.drawn_params(), doc.max_iter());
        self.notice = truncated.then(|| {
            format!(
                "The drawing stops at {} lines; lower the order to see all of it",
                ff_core::drawn::MAX_SEGMENTS
            )
        });
        let job = geometry.start(device, queue, target, &params.map, &scene);
        self.drawn_job = Some(DrawnJob {
            key: key.clone(),
            job,
            idle: Arc::new(AtomicBool::new(true)),
            batch: None,
            started: Instant::now(),
        });
        self.progress = Some(0.0);
    }

    /// Does this frame's share of a drawn image: one batch, then colors.
    fn advance_drawn(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        frame: &ColorFrame,
        size: [u32; 2],
    ) -> F32Step {
        let (Some(dj), Some(target), Some(geometry)) = (
            self.drawn_job.as_mut(),
            self.full.target.as_ref(),
            self.geometry.as_ref(),
        ) else {
            return F32Step::Waiting;
        };
        if !dj.idle.load(Ordering::Acquire) {
            return F32Step::Waiting;
        }
        if let Some((t, units)) = dj.batch.take() {
            dj.job.record(units, t.elapsed().as_secs_f64() * 1e3);
        }
        if dj.job.is_done() {
            return F32Step::Finished;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("canvas drawn batch"),
        });
        let units = dj.job.encode_batch(geometry, queue, &mut encoder, None);
        self.color.encode(
            device,
            queue,
            &mut encoder,
            target.records(),
            target.output_view(),
            target.generation(),
            size,
            &doc.colors,
            frame,
            None,
        );
        queue.submit([encoder.finish()]);
        dj.idle.store(false, Ordering::Release);
        let flag = Arc::clone(&dj.idle);
        queue.on_submitted_work_done(move || flag.store(true, Ordering::Release));
        dj.batch = Some((Instant::now(), units));
        self.progress = Some(dj.job.progress());
        F32Step::Drew(false)
    }

    /// Does this frame's share of an f32 image.
    fn advance_f32(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        frame: &ColorFrame,
    ) -> F32Step {
        let Some(job) = self.f32_job.as_mut() else {
            return F32Step::Waiting;
        };
        if !job.idle.load(Ordering::Acquire) {
            return F32Step::Waiting;
        }
        if let Some((t, pixels)) = job.batch.take() {
            self.sizer.record(pixels, t.elapsed().as_secs_f64() * 1e3);
        }
        loop {
            let (params, target, next, preview) = match job.stage {
                F32Stage::Preview(next) => (&job.preview, self.small.target.as_ref(), next, true),
                F32Stage::Full(next) => (&job.params, self.full.target.as_ref(), next, false),
            };
            let Some(target) = target else {
                return F32Step::Waiting;
            };
            let [w, h] = params.map.size;
            if next >= h {
                match job.stage {
                    F32Stage::Preview(_) => {
                        job.stage = F32Stage::Full(0);
                        continue;
                    }
                    F32Stage::Full(_) => return F32Step::Finished,
                }
            }
            let rows = if preview {
                self.sizer.rows(w)
            } else {
                self.sizer.rows_capped(w, h)
            };
            let end = (next + rows).min(h);
            let band = Band {
                rows: next..end,
                origin: [0, 0],
            };
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("canvas batch"),
            });
            let writes = self.timer.as_mut().and_then(GpuTimer::frame_writes);
            let (first, last) = match writes {
                Some(w) => (Some(w.first), Some(w.last)),
                None => (None, None),
            };
            self.iterate.encode_band(
                device,
                queue,
                &mut encoder,
                target,
                &job.shader,
                params,
                &band,
                first,
            );
            let color = if preview {
                &mut self.preview_color
            } else {
                &mut self.color
            };
            // Only the new rows, and the one above them for distance
            // shading's seam: the rows before are colored already.
            color.encode_rows(
                device,
                queue,
                &mut encoder,
                (target.records(), target.output_view(), target.generation()),
                [w, h],
                next.saturating_sub(1)..end,
                &doc.colors,
                frame,
                last,
            );
            if let Some(timer) = self.timer.as_mut() {
                timer.resolve(&mut encoder);
            }
            queue.submit([encoder.finish()]);
            if let Some(timer) = self.timer.as_mut() {
                timer.after_submit();
            }
            job.idle.store(false, Ordering::Release);
            let flag = Arc::clone(&job.idle);
            queue.on_submitted_work_done(move || flag.store(true, Ordering::Release));
            job.batch = Some((Instant::now(), u64::from(w) * u64::from(end - next)));
            job.stage = if preview {
                F32Stage::Preview(end)
            } else {
                F32Stage::Full(end)
            };
            let full_rows = job.params.map.size[1].max(1);
            self.progress = Some(match job.stage {
                F32Stage::Preview(_) => 0.0,
                F32Stage::Full(r) => r as f32 / full_rows as f32,
            });
            return F32Step::Drew(preview);
        }
    }

    /// Recolors the full image; `timed` measures the color pass alone.
    fn color_full(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        frame: &ColorFrame,
        size: [u32; 2],
        timed: bool,
    ) {
        let Some(target) = self.full.target.as_ref() else {
            return;
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("canvas recolor"),
        });
        let only = if timed {
            self.timer
                .as_mut()
                .and_then(GpuTimer::frame_writes)
                .map(|w| w.only)
        } else {
            None
        };
        self.color.encode(
            device,
            queue,
            &mut encoder,
            target.records(),
            target.output_view(),
            target.generation(),
            size,
            &doc.colors,
            frame,
            only,
        );
        if let Some(timer) = self.timer.as_mut() {
            timer.resolve(&mut encoder);
        }
        queue.submit([encoder.finish()]);
        if let Some(timer) = self.timer.as_mut() {
            timer.after_submit();
        }
    }

    /// Recolors the preview of the image coming in.
    fn color_preview(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        frame: &ColorFrame,
    ) {
        let (Some(job), Some(target)) = (&self.f32_job, self.small.target.as_ref()) else {
            return;
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("preview recolor"),
        });
        self.preview_color.encode(
            device,
            queue,
            &mut encoder,
            target.records(),
            target.output_view(),
            target.generation(),
            job.preview.map.size,
            &doc.colors,
            frame,
            None,
        );
        queue.submit([encoder.finish()]);
    }

    /// The image last rendered, as 8-bit sRGB RGBA: width, height and pixels.
    /// Blocks until the GPU has finished it.
    /// `None` while an image is still coming in.
    pub fn read_image(&self) -> Option<(u32, u32, Vec<u8>)> {
        let target = self.full.target.as_ref()?;
        self.last_iterate.as_ref()?;
        if self.busy() {
            return None;
        }
        let [w, h] = self.rendered_size;
        if w == 0 || h == 0 {
            return None;
        }
        let pixels = ff_render::read_output_rgba(
            &self.render_state.device,
            &self.render_state.queue,
            target,
            w,
            h,
        );
        let rgba = pixels
            .into_iter()
            .flat_map(|p| p.map(ff_color::to_u8))
            .collect();
        Some((w, h, rgba))
    }

    /// Starts taking a thumbnail of the finished image, tagged `id`. Returns
    /// false while the image is still coming in or another is on its way.
    pub fn request_thumbnail(&mut self, id: u64, max_dim: u32) -> bool {
        if self.busy() || self.thumbnail.is_some() || self.last_iterate.is_none() {
            return false;
        }
        let Some(target) = self.full.target.as_ref() else {
            return false;
        };
        let job = self.thumbnailer.request(
            &self.render_state.device,
            &self.render_state.queue,
            target,
            self.rendered_size,
            max_dim,
        );
        self.thumbnail = Some((id, job));
        true
    }

    /// A thumbnail that has arrived: its tag and image.
    pub fn poll_thumbnail(&mut self) -> Option<(u64, egui::ColorImage)> {
        let (id, job) = self.thumbnail.as_ref()?;
        let result = job.try_take(&self.render_state.device)?;
        let id = *id;
        self.thumbnail = None;
        match result {
            Ok((w, h, rgba)) => Some((
                id,
                egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba),
            )),
            Err(e) => {
                log::warn!("{e}");
                None
            }
        }
    }

    /// Whether a thumbnail is on its way.
    pub fn thumbnail_pending(&self) -> bool {
        self.thumbnail.is_some()
    }

    /// How many iterate passes have run (color-only changes must not add any).
    pub fn iterate_dispatches(&self) -> u64 {
        self.iterate.dispatch_count()
    }
}

/// Canvas settings and state the app keeps between frames.
#[derive(Debug, Default)]
pub struct CanvasState {
    /// What a left-drag or click does.
    pub tool: Tool,
    /// Full or half resolution.
    pub quality: Quality,
    /// Trace the orbit of the point under the cursor.
    pub orbits: bool,
    /// Lines through the centre.
    pub crosshair: bool,
    /// Outlines and labels for the parts of the Mandelbrot set.
    pub part_labels: bool,
    /// The point probe and its stepper.
    pub probe: crate::learn::probe_view::ProbeState,
    /// Less motion (the system's or the app's setting).
    pub calm: bool,
    /// The app's clock this frame (tests stop it); `None` reads the
    /// system's.
    pub now: Option<Instant>,
    /// Fractint's keyboard zoom box, while it is up.
    pub zoom_box: Option<ZoomBox>,
    /// The canvas size in render pixels, as of the last frame.
    pub size: [u32; 2],
    /// The canvas is a demo's stage: the mouse, trackpad and keys do not
    /// move the view.
    pub locked: bool,
    /// Where a zoom-box drag started.
    drag_start: Option<Pos2>,
}

impl CanvasState {
    /// A canvas with these settings.
    pub fn new(tool: Tool, quality: Quality, crosshair: bool) -> Self {
        Self {
            tool,
            quality,
            crosshair,
            ..Self::default()
        }
    }

    /// PgUp: shows the zoom box, or shrinks it.
    pub fn zoom_box_smaller(&mut self) {
        match &mut self.zoom_box {
            Some(b) => b.shrink(),
            None => self.zoom_box = Some(ZoomBox::new(self.size)),
        }
    }

    /// PgDn: grows the zoom box; at full size it goes away. Without a box,
    /// zooms out like Fractint.
    pub fn zoom_box_larger(&mut self, doc: &mut Document) {
        match &mut self.zoom_box {
            Some(b) => {
                if !b.grow() {
                    self.zoom_box = None;
                }
            }
            None => {
                let center = doc.view.center;
                doc.view.zoom_about(center, 1.0 / STEP_ZOOM);
            }
        }
    }
}

/// Per-frame facts about the canvas.
#[derive(Clone, Debug, Default)]
pub struct CanvasInfo {
    /// Complex coordinate under the pointer.
    pub cursor: Option<Complex>,
    /// A Library entry dropped on the canvas.
    pub dropped: Option<Pick>,
    /// Where the canvas is, in points.
    pub rect: Option<Rect>,
    /// A zoom box (dragged, or Fractint's keyboard box) was applied this
    /// frame.
    pub box_applied: bool,
    /// The Probe tool clicked here.
    pub probe_at: Option<BigComplex>,
}

/// Most orbit points traced.
const ORBIT_POINTS: usize = 2000;

/// Shows the canvas and applies pan/zoom input to `doc`.
pub fn canvas_ui(
    ui: &mut egui::Ui,
    doc: &mut Document,
    renderer: Option<&mut CanvasRenderer>,
    gpu_error: Option<&str>,
    state: &mut CanvasState,
) -> CanvasInfo {
    let rect = ui.available_rect_before_wrap();
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let ppp = ui.ctx().pixels_per_point() * state.quality.scale();
    let size_px = physical_size(rect.size(), ppp);
    state.size = size_px;
    let to_px = |p: Pos2| {
        (
            f64::from((p.x - rect.min.x) * ppp),
            f64::from((p.y - rect.min.y) * ppp),
        )
    };
    let from_px = |x: f64, y: f64| {
        Pos2::new(
            rect.min.x + (x / f64::from(ppp)) as f32,
            rect.min.y + (y / f64::from(ppp)) as f32,
        )
    };
    doc.sync_precise_center();
    let mut frame = LocalFrame::new(size_px, doc.view.mag, doc.frame_terms);
    let modifiers = ui.input(|i| i.modifiers);
    let mut box_applied = false;
    let mut probe_click = None;

    // Right and middle drags always pan; a left drag does what the tool says
    // (the Probe tool's clicks pin the probe, and its drags pan).
    let input = !state.locked;
    let left_pans = matches!(state.tool, Tool::Pan | Tool::Probe);
    let pan_drag = input
        && (response.dragged_by(PointerButton::Secondary)
            || response.dragged_by(PointerButton::Middle)
            || (left_pans && response.dragged_by(PointerButton::Primary)));
    if pan_drag {
        let d = response.drag_delta() * ppp;
        frame.pan(f64::from(d.x), f64::from(d.y));
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if input && state.tool == Tool::Box {
        if response.drag_started_by(PointerButton::Primary) {
            state.drag_start = ui.input(|i| i.pointer.press_origin());
        }
        if response.drag_stopped_by(PointerButton::Primary) {
            let end = ui.input(|i| i.pointer.interact_pos());
            if let (Some(a), Some(b)) = (state.drag_start.take(), end) {
                let (ax, ay) = to_px(a);
                let (bx, by) = to_px(b);
                if (ax - bx).abs() > 4.0 && (ay - by).abs() > 4.0 {
                    let zoom_in = !(modifiers.alt || modifiers.ctrl);
                    frame.zoom_to_box([ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)], zoom_in);
                    box_applied = true;
                }
            }
        }
        if response.dragged_by(PointerButton::Primary) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
    }

    if let Some(pointer) = response.hover_pos().filter(|_| input) {
        let (px, py) = to_px(pointer);
        let (events, pinch) = ui.input(|i| (i.events.clone(), i.zoom_delta()));
        for event in events {
            if let egui::Event::MouseWheel {
                unit,
                delta,
                source,
                modifiers,
                ..
            } = event
            {
                let source = match source {
                    egui::MouseWheelSource::Trackpad | egui::MouseWheelSource::Momentum => {
                        ScrollSource::Trackpad
                    }
                    _ => ScrollSource::WheelOrUnknown,
                };
                let unit = match unit {
                    egui::MouseWheelUnit::Point => ScrollUnit::Point,
                    egui::MouseWheelUnit::Line => ScrollUnit::Line,
                    egui::MouseWheelUnit::Page => ScrollUnit::Page,
                };
                let zoom_modifier = modifiers.ctrl || modifiers.command;
                match scroll_action(source, unit, [delta.x, delta.y], zoom_modifier) {
                    ScrollAction::Zoom(f) => frame.zoom_at(px, py, f),
                    ScrollAction::Pan(dx, dy) => {
                        frame.pan(f64::from(dx * ppp), f64::from(dy * ppp));
                    }
                    ScrollAction::Ignore => {}
                }
            }
        }
        if pinch != 1.0 {
            frame.zoom_at(px, py, f64::from(pinch));
        }
        if state.tool == Tool::Probe && response.clicked_by(PointerButton::Primary) {
            probe_click = Some((px, py));
        }
        if state.tool == Tool::Click && response.clicked_by(PointerButton::Primary) {
            let out = modifiers.alt || modifiers.ctrl;
            frame.zoom_at(px, py, if out { 1.0 / STEP_ZOOM } else { STEP_ZOOM });
        } else if response.double_clicked_by(PointerButton::Primary) {
            frame.zoom_at(px, py, STEP_ZOOM);
        } else if response.double_clicked_by(PointerButton::Secondary) {
            frame.zoom_at(px, py, 1.0 / STEP_ZOOM);
        }
    }

    // Keyboard, unless a text field has focus: the zoom box while it is up,
    // otherwise the arrows pan.
    if input && !ui.ctx().egui_wants_keyboard_input() {
        let (w, h) = (f64::from(size_px[0]), f64::from(size_px[1]));
        ui.input_mut(|i| {
            use egui::{Key, Modifiers};
            if let Some(zb) = &mut state.zoom_box {
                for (key, dx, dy) in [
                    (Key::ArrowLeft, -1.0, 0.0),
                    (Key::ArrowRight, 1.0, 0.0),
                    (Key::ArrowUp, 0.0, -1.0),
                    (Key::ArrowDown, 0.0, 1.0),
                ] {
                    if i.key_pressed(key) {
                        zb.nudge(size_px, dx, dy);
                    }
                }
                let out = i.consume_key(Modifiers::COMMAND, Key::Enter)
                    || i.consume_key(Modifiers::CTRL, Key::Enter);
                if out || i.consume_key(Modifiers::NONE, Key::Enter) {
                    frame.zoom_to_box(zb.rect(size_px), !out);
                    state.zoom_box = None;
                    box_applied = true;
                } else if i.consume_key(Modifiers::NONE, Key::Escape) {
                    state.zoom_box = None;
                }
            } else {
                let step = 0.1 * w.min(h);
                if i.key_pressed(Key::ArrowLeft) {
                    frame.pan(step, 0.0);
                }
                if i.key_pressed(Key::ArrowRight) {
                    frame.pan(-step, 0.0);
                }
                if i.key_pressed(Key::ArrowUp) {
                    frame.pan(0.0, step);
                }
                if i.key_pressed(Key::ArrowDown) {
                    frame.pan(0.0, -step);
                }
            }
        });
    }
    if frame.offset != Complex::ZERO || frame.mag != doc.view.mag {
        doc.move_view(frame.offset, frame.mag);
    }
    let frame = LocalFrame::new(size_px, doc.view.mag, doc.frame_terms);

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, Color32::BLACK);
    match renderer {
        Some(renderer) => {
            let shown = renderer.prepare(doc, size_px, ui.ctx());
            match (shown.preview, shown.full) {
                (Some((small, small_uv, done)), Some((full, full_uv))) => {
                    painter.image(small, rect, small_uv, Color32::WHITE);
                    if done > 0.0 {
                        let mut part = rect;
                        part.max.y = rect.min.y + rect.height() * done;
                        let mut uv = full_uv;
                        uv.max.y = full_uv.min.y + full_uv.height() * done;
                        painter.image(full, part, uv, Color32::WHITE);
                    }
                }
                (_, Some((full, uv))) => {
                    painter.image(full, rect, uv, Color32::WHITE);
                }
                _ => {}
            }
            let message = match (&renderer.error, &renderer.notice) {
                (Some(error), _) => Some((error, Color32::from_rgb(255, 120, 100))),
                (None, Some(notice)) => Some((notice, Color32::from_rgb(255, 196, 92))),
                (None, None) => None,
            };
            if let Some((text, color)) = message {
                painter.text(
                    rect.left_top() + Vec2::new(12.0, 12.0),
                    egui::Align2::LEFT_TOP,
                    text,
                    egui::FontId::monospace(13.0),
                    color,
                );
            }
        }
        None => {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                gpu_error.unwrap_or("No GPU renderer available"),
                egui::FontId::proportional(16.0),
                Color32::LIGHT_GRAY,
            );
        }
    }

    // Overlays.
    let outline = |r: Rect| {
        painter.rect_stroke(
            r,
            0.0,
            Stroke::new(2.0, Color32::from_black_alpha(160)),
            egui::StrokeKind::Outside,
        );
        painter.rect_stroke(
            r,
            0.0,
            Stroke::new(1.0, Color32::WHITE),
            egui::StrokeKind::Middle,
        );
    };
    if let (Some(start), Some(now)) = (state.drag_start, ui.input(|i| i.pointer.interact_pos())) {
        if state.tool == Tool::Box && response.dragged_by(PointerButton::Primary) {
            outline(Rect::from_two_pos(start, now));
        }
    }
    if let Some(zb) = &state.zoom_box {
        let [x0, y0, x1, y1] = zb.rect(size_px);
        outline(Rect::from_min_max(from_px(x0, y0), from_px(x1, y1)));
    }
    if state.crosshair {
        let c = rect.center();
        let stroke = Stroke::new(1.0, Color32::from_white_alpha(140));
        painter.line_segment(
            [Pos2::new(rect.left(), c.y), Pos2::new(rect.right(), c.y)],
            stroke,
        );
        painter.line_segment(
            [Pos2::new(c.x, rect.top()), Pos2::new(c.x, rect.bottom())],
            stroke,
        );
    }
    if state.part_labels && crate::learn::parts::applies(doc) {
        crate::learn::parts::draw(&painter, doc, &frame, rect, from_px);
    }
    let cursor = response.hover_pos().map(|p| {
        let (x, y) = to_px(p);
        doc.view.center + frame.point(x, y)
    });
    if state.orbits && doc.drawn().is_none() {
        if let (Some(c), Some(p)) = (cursor, response.hover_pos()) {
            let (x, y) = to_px(p);
            draw_orbit(&painter, doc, &frame, c, [x as u32, y as u32], from_px);
        }
    }
    let probe_at = probe_ui(ui, doc, &frame, rect, state, probe_click, from_px);

    // A Library entry dragged onto the canvas.
    let mut dropped = None;
    if response.dnd_hover_payload::<Pick>().is_some() {
        painter.rect_stroke(
            rect.shrink(2.0),
            4.0,
            Stroke::new(3.0, crate::theme::colors::ACCENT),
            egui::StrokeKind::Inside,
        );
    }
    if let Some(pick) = response.dnd_release_payload::<Pick>().filter(|_| input) {
        dropped = Some((*pick).clone());
    }
    crate::demo::anchors::record(ui.ctx(), "canvas", rect);

    CanvasInfo {
        cursor,
        dropped,
        rect: Some(rect),
        box_applied,
        probe_at,
    }
}

/// The point probe on the canvas: where the Probe tool clicked (at full
/// precision), the probe brought up to date with the picture, its orbit
/// drawn, and the stepper.
fn probe_ui(
    ui: &mut egui::Ui,
    doc: &Document,
    frame: &LocalFrame,
    rect: Rect,
    state: &mut CanvasState,
    click: Option<(f64, f64)>,
    from_px: impl Fn(f64, f64) -> Pos2,
) -> Option<BigComplex> {
    use crate::actions::{info, keys_text, Action};
    let at = click.filter(|_| doc.drawn().is_none()).map(|(x, y)| {
        doc.precise_center
            .offset(FeComplex::from_complex(frame.point(x, y)))
    });
    let probe = &mut state.probe;
    if !probe.pinned() || state.locked {
        return at;
    }
    let now = state.now.unwrap_or_else(Instant::now);
    let dt = ui.input(|i| i.stable_dt);
    let working = probe.update(doc, frame);
    let animating = probe.tick(dt, now, state.calm);
    probe.draw(&ui.painter_at(rect), doc, frame, from_px, now, state.calm);
    if working || animating {
        ui.ctx().request_repaint();
    }
    let ctx = ui.ctx().clone();
    let keys = [
        Action::ProbeBack,
        Action::ProbePlay,
        Action::ProbeForward,
        Action::ProbeJulia,
        Action::ProbeClear,
    ]
    .map(|a| keys_text(&ctx, info(a)));
    probe.stepper_ui(
        &ctx,
        rect,
        &doc.colors,
        doc.palette.len(),
        crate::learn::probe_view::julia_offered(doc),
        [&keys[0], &keys[1], &keys[2], &keys[3], &keys[4]],
        now,
    );
    at
}

/// Traces the orbit of `c` (computed on the CPU in `f64`) over the canvas.
fn draw_orbit(
    painter: &egui::Painter,
    doc: &Document,
    frame: &LocalFrame,
    c: Complex,
    pixel: [u32; 2],
    from_px: impl Fn(f64, f64) -> Pos2,
) {
    let fp = doc.formula_params(frame.size);
    let program = doc.program();
    let mut interp = ff_formula::Interpreter::<f64>::new(&program, &fp.program, &fp.frame);
    let orbit = interp.orbit(
        &ff_formula::PixelInput {
            pixel: [c.re, c.im],
            col: pixel[0],
            row: pixel[1],
        },
        ORBIT_POINTS,
    );
    let map = frame.map();
    let points: Vec<Pos2> = orbit
        .iter()
        .filter_map(|z| to_pixel(&map, Complex::new(z[0], z[1]) - doc.view.center))
        .filter(|(x, y)| x.abs() < 1e7 && y.abs() < 1e7)
        .map(|(x, y)| from_px(x, y))
        .collect();
    if points.len() < 2 {
        return;
    }
    painter.add(egui::Shape::line(
        points.clone(),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 150)),
    ));
    for p in points.iter().take(200) {
        painter.circle_filled(*p, 1.8, Color32::from_rgb(255, 214, 120));
    }
    painter.circle_stroke(points[0], 4.0, Stroke::new(1.5, Color32::WHITE));
}

/// Canvas size in physical pixels: the canvas renders at native resolution.
pub fn physical_size(size_points: Vec2, pixels_per_point: f32) -> [u32; 2] {
    [
        (size_points.x * pixels_per_point).round().max(1.0) as u32,
        (size_points.y * pixels_per_point).round().max(1.0) as u32,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The canvas colors each band of rows as it comes in, from the row
    /// above it; the finished image must match one color pass over it all,
    /// distance shading included, whatever the target held before.
    #[test]
    fn banded_coloring_matches_one_pass() {
        use ff_color::ColorMode;
        use ff_render::{read_output_rgba, FormulaPass, RenderTarget};
        let Some(ctx) = crate::test_gpu::gpu() else {
            return;
        };
        let (device, queue) = (&ctx.device, &ctx.queue);
        let mut doc = Document::default();
        doc.colors.mode = ColorMode::Distance;
        doc.colors.edge_shading = true;
        let size = [97, 61];
        let params = doc.formula_params(size);
        let target = RenderTarget::new(device, size[0], size[1]);
        let mut iterate = FormulaPass::new(device);
        let shader = iterate
            .shader(device, &doc.program(), &params.program)
            .unwrap();
        let frame = ColorFrame::for_params(&params.program);
        let mut color = ColorPass::new(device, queue, &doc.palette);
        let run = |encode: &mut dyn FnMut(&mut wgpu::CommandEncoder)| {
            let mut encoder = device.create_command_encoder(&Default::default());
            encode(&mut encoder);
            queue.submit([encoder.finish()]);
            ctx.wait_idle();
        };
        let mut iterate_rows = |rows: std::ops::Range<u32>, params: &FormulaParams| {
            run(&mut |e| {
                let band = Band {
                    rows: rows.clone(),
                    origin: [0, 0],
                };
                iterate.encode_band(device, queue, e, &target, &shader, params, &band, None);
            });
        };
        // One pass.
        iterate_rows(0..size[1], &params);
        run(&mut |e| {
            color.encode_rows(
                device,
                queue,
                e,
                (target.records(), target.output_view(), target.generation()),
                size,
                0..size[1],
                &doc.colors,
                &frame,
                None,
            );
        });
        let whole = read_output_rgba(device, queue, &target, size[0], size[1]);
        // Something else in the target first, then bands as the canvas does.
        let mut other = params.clone();
        other.map = Document::default()
            .formula_params([size[0] * 3, size[1] * 3])
            .map;
        other.map.size = size;
        iterate_rows(0..size[1], &other);
        let mut next = 0;
        for end in [10, 11, 25, 60, 61] {
            iterate_rows(next..end, &params);
            run(&mut |e| {
                color.encode_rows(
                    device,
                    queue,
                    e,
                    (target.records(), target.output_view(), target.generation()),
                    size,
                    next.saturating_sub(1)..end,
                    &doc.colors,
                    &frame,
                    None,
                );
            });
            next = end;
        }
        let banded = read_output_rgba(device, queue, &target, size[0], size[1]);
        assert_eq!(whole, banded);
    }

    #[test]
    fn physical_size_rounds_and_never_hits_zero() {
        assert_eq!(physical_size(Vec2::new(800.0, 600.0), 2.0), [1600, 1200]);
        assert_eq!(physical_size(Vec2::new(0.2, 0.0), 1.0), [1, 1]);
        assert_eq!(physical_size(Vec2::new(100.3, 50.6), 1.5), [150, 76]);
    }

    #[test]
    fn quality_toggles() {
        assert_eq!(Quality::Full.toggled(), Quality::Half);
        assert_eq!(Quality::Half.scale(), 0.5);
    }
}
