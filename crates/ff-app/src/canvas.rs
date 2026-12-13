// SPDX-License-Identifier: GPL-3.0-or-later

//! The fractal canvas: GPU rendering into an egui texture, and mouse/trackpad input.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, PointerButton, Pos2, Rect, Sense, Vec2};
use eframe::egui_wgpu::{self, wgpu};
use ff_color::{ColorFrame, ColorPass, ColorSettings, Palette};
use ff_core::deep::{self, BlaTable, Reference, BLA_EPSILON};
use ff_core::ir::ProgramParams;
use ff_core::{BigComplex, Complex, FeComplex, PrecisionMode, View, Viewport};
use ff_render::{
    glitch_pick, read_records, FormulaPass, GpuTimer, PerturbParams, PerturbPass, RenderTarget,
    BAND_ROWS,
};

use crate::document::{scroll_action, Document, ScrollAction, ScrollSource, ScrollUnit, Source};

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
    viewport: Viewport,
    /// The centre at full precision: deep pans move only this.
    center: BigComplex,
    source: Source,
    params: ProgramParams,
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

/// GPU state behind the canvas.
pub struct CanvasRenderer {
    render_state: egui_wgpu::RenderState,
    iterate: FormulaPass,
    perturb: PerturbPass,
    deep: Option<DeepJob>,
    color: ColorPass,
    timer: Option<GpuTimer>,
    target: Option<RenderTarget>,
    texture: Option<egui::TextureId>,
    last_iterate: Option<IterateKey>,
    last_colors: Option<(ColorSettings, ColorFrame)>,
    palette: Palette,
    max_pixels: u64,
    /// GPU time of the most recent timed frame, in milliseconds.
    pub last_gpu_ms: Option<f64>,
    /// Why the last shader could not be built, if it could not.
    pub error: Option<String>,
    /// Size actually rendered last, in pixels (smaller than the canvas only if the
    /// GPU cannot hold that many records).
    pub rendered_size: [u32; 2],
    /// The arithmetic of the image on screen.
    pub precision: PrecisionMode,
    /// The deep-zoom image on screen, while perturbation is in use.
    pub deep_status: Option<DeepStatus>,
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

impl CanvasRenderer {
    /// Creates the passes on eframe's device.
    pub fn new(render_state: &egui_wgpu::RenderState) -> Self {
        let device = &render_state.device;
        let queue = &render_state.queue;
        Self {
            iterate: FormulaPass::new(device),
            perturb: PerturbPass::new(device),
            deep: None,
            color: ColorPass::new(device, queue, &Palette::default()),
            palette: Palette::default(),
            timer: GpuTimer::new(device, queue),
            target: None,
            texture: None,
            last_iterate: None,
            last_colors: None,
            max_pixels: RenderTarget::max_pixels(&device.limits()),
            last_gpu_ms: None,
            error: None,
            rendered_size: [0, 0],
            precision: PrecisionMode::F32,
            deep_status: None,
            notice: None,
            render_state: render_state.clone(),
        }
    }

    /// "Adapter · Backend".
    pub fn adapter_summary(&self) -> String {
        ff_render::adapter_summary(&self.render_state.adapter.get_info())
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

    /// Makes sure the target can hold `size`, (re)registering the egui texture.
    fn ensure_target(&mut self, size: [u32; 2]) {
        let [w, h] = size;
        let fits = self.target.as_ref().is_some_and(|t| {
            let (cw, ch) = t.capacity();
            // Reuse unless too small, or more than four times too big.
            t.fits(w, h) && u64::from(cw) * u64::from(ch) <= 4 * u64::from(w) * u64::from(h)
        });
        if fits {
            return;
        }
        let round = |v: u32| v.div_ceil(CAPACITY_STEP) * CAPACITY_STEP;
        let mut cap = [round(w), round(h)];
        // Rounding up must not break the device limit.
        if u64::from(cap[0]) * u64::from(cap[1]) > self.max_pixels {
            cap = [w, h];
        }
        let device = &self.render_state.device;
        let target = RenderTarget::new(device, cap[0], cap[1]);
        let mut renderer = self.render_state.renderer.write();
        match self.texture {
            Some(id) => renderer.update_egui_texture_from_wgpu_texture(
                device,
                target.output_view(),
                wgpu::FilterMode::Nearest,
                id,
            ),
            None => {
                self.texture = Some(renderer.register_native_texture(
                    device,
                    target.output_view(),
                    wgpu::FilterMode::Nearest,
                ));
            }
        }
        self.target = Some(target);
        self.last_iterate = None;
        self.last_colors = None;
        // Bands already submitted wrote to the old records.
        self.deep = None;
    }

    /// Renders `doc` for a canvas of `size` pixels if anything changed, and returns
    /// the texture plus the UV rectangle holding the image. Deep images take
    /// several frames; `ctx` is asked to repaint until they are done.
    fn prepare(
        &mut self,
        doc: &Document,
        size: [u32; 2],
        ctx: &egui::Context,
    ) -> Option<(egui::TextureId, Rect)> {
        let render_size = self.fit_size(size);
        self.ensure_target(render_size);
        self.target.as_ref()?;
        let texture = self.texture?;

        let params = doc.formula_params(render_size);
        let key = IterateKey {
            viewport: Viewport::new(doc.view, render_size[0], render_size[1]),
            center: doc.precise_center.clone(),
            source: doc.source.clone(),
            params: params.program.clone(),
        };
        let frame = ColorFrame::for_params(&params.program);
        let mut recolor = self.last_colors != Some((doc.colors, frame));
        if self.palette != doc.palette {
            self.color
                .set_palette(&self.render_state.queue, &doc.palette);
            self.palette = doc.palette.clone();
            recolor = true;
        }

        let shown = self.last_iterate.as_ref() == Some(&key);
        let in_progress = self.deep.as_ref().is_some_and(|j| j.key == key);
        let mut iterate_f32 = false;
        if !shown && !in_progress {
            let mode = PrecisionMode::for_map(&params.map);
            let deep = match mode {
                PrecisionMode::F32 | PrecisionMode::CpuBignum => Ok(None),
                PrecisionMode::PerturbationF32 | PrecisionMode::PerturbationFloatExp => {
                    let name = doc.builtin().map_or("formula", |t| t.name);
                    let floatexp = mode == PrecisionMode::PerturbationFloatExp;
                    PerturbParams::for_type(name, &params.program, params.map, floatexp).map(Some)
                }
            };
            match deep {
                Ok(Some(pp)) => {
                    self.notice = None;
                    self.precision = mode;
                    let center = doc.precise_center.clone();
                    match &mut self.deep {
                        Some(job) => job.retarget(key.clone(), pp, center),
                        None => self.deep = Some(DeepJob::start(key.clone(), pp, center)),
                    }
                }
                Ok(None) => {
                    self.notice = None;
                    self.precision = PrecisionMode::F32;
                    iterate_f32 = true;
                }
                Err(reason) => {
                    self.notice = Some(format!(
                        "{reason}; showing f32, which turns blocky at this depth"
                    ));
                    self.precision = PrecisionMode::F32;
                    iterate_f32 = true;
                }
            }
            if iterate_f32 {
                self.deep = None;
                self.deep_status = None;
            }
        }

        let device = &self.render_state.device;
        let queue = &self.render_state.queue;
        let target = self.target.as_ref()?;

        // Deep work for this frame.
        let mut deep_drew = false;
        if let Some(job) = &mut self.deep {
            match job.advance(&mut self.perturb, device, queue, target) {
                Ok(DeepStep::Waiting) => self.deep_status = Some(job.status(false)),
                Ok(DeepStep::Drew) => {
                    deep_drew = true;
                    self.deep_status = Some(job.status(false));
                }
                Ok(DeepStep::Finished) => {
                    self.deep_status = Some(job.status(true));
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
            if self.deep.is_some() {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        }

        let shader = if iterate_f32 {
            match self.iterate.shader(device, &doc.program(), &params.program) {
                Ok(shader) => {
                    self.error = None;
                    Some(shader)
                }
                Err(e) => {
                    // Keep showing the last image; the error goes on screen.
                    self.error = Some(e.to_string());
                    self.last_iterate = Some(key.clone());
                    None
                }
            }
        } else {
            None
        };
        let iterate = shader.is_some();
        let draw = iterate || deep_drew || (recolor && self.last_iterate.is_some());
        if draw {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("canvas frame"),
            });
            // Deep images are timed by the clock instead (see `deep_status`).
            let writes = if deep_drew {
                None
            } else {
                self.timer.as_mut().and_then(GpuTimer::frame_writes)
            };
            let (first, last, only) = match writes {
                Some(w) => (Some(w.first), Some(w.last), Some(w.only)),
                None => (None, None, None),
            };
            if let Some(shader) = &shader {
                self.iterate
                    .encode(device, queue, &mut encoder, target, shader, &params, first);
            }
            self.color.encode(
                device,
                queue,
                &mut encoder,
                target.records(),
                target.output_view(),
                target.generation(),
                render_size,
                &doc.colors,
                &frame,
                if iterate { last } else { only },
            );
            if let Some(timer) = self.timer.as_mut() {
                timer.resolve(&mut encoder);
            }
            queue.submit([encoder.finish()]);
            if let Some(timer) = self.timer.as_mut() {
                timer.after_submit();
            }
            if iterate {
                self.last_iterate = Some(key);
                self.deep_status = None;
            }
            self.last_colors = Some((doc.colors, frame));
            self.rendered_size = render_size;
        }

        if let Some(timer) = self.timer.as_mut() {
            if timer.is_pending() {
                // Fires map callbacks without blocking.
                let _ = device.poll(wgpu::PollType::Poll);
                if let Some(ms) = timer.try_take_ms() {
                    self.last_gpu_ms = Some(ms);
                }
            }
        }
        if self.deep.is_some() {
            // Lets `on_submitted_work_done` fire.
            let _ = device.poll(wgpu::PollType::Poll);
        }

        let (cw, ch) = target.capacity();
        let uv = Rect::from_min_max(
            Pos2::ZERO,
            Pos2::new(
                render_size[0] as f32 / cw as f32,
                render_size[1] as f32 / ch as f32,
            ),
        );
        Some((texture, uv))
    }

    /// The image last rendered, as 8-bit sRGB RGBA: width, height and pixels.
    /// Blocks until the GPU has finished it.
    /// `None` while a deep image is still coming in.
    pub fn read_image(&self) -> Option<(u32, u32, Vec<u8>)> {
        let target = self.target.as_ref()?;
        self.last_iterate.as_ref()?;
        if self.deep.is_some() {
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

    /// How many iterate passes have run (color-only changes must not add any).
    pub fn iterate_dispatches(&self) -> u64 {
        self.iterate.dispatch_count()
    }

    /// Whether a timing readback is still outstanding.
    pub fn timer_pending(&self) -> bool {
        self.timer.as_ref().is_some_and(GpuTimer::is_pending)
    }
}

/// Per-frame facts about the canvas, for the status bar.
#[derive(Clone, Copy, Debug, Default)]
pub struct CanvasInfo {
    /// Complex coordinate under the pointer.
    pub cursor: Option<Complex>,
}

/// Shows the canvas and applies pan/zoom input to `doc`.
pub fn canvas_ui(
    ui: &mut egui::Ui,
    doc: &mut Document,
    renderer: Option<&mut CanvasRenderer>,
    gpu_error: Option<&str>,
) -> CanvasInfo {
    let rect = ui.available_rect_before_wrap();
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let ppp = ui.ctx().pixels_per_point();
    let size_px = physical_size(rect.size(), ppp);
    let to_px = |p: Pos2| ((p.x - rect.min.x) * ppp, (p.y - rect.min.y) * ppp);
    // Input moves a view centred on 0, so that even a pan of 1e-300 is a
    // plain f64; the document then adds the move to its full-precision centre.
    doc.sync_precise_center();
    let local = View {
        center: Complex::ZERO,
        mag: doc.view.mag,
    };
    let mut viewport = Viewport::new(local, size_px[0], size_px[1]);

    // Drag with any button pans (left-drag becomes the zoom box in M5).
    let dragging = [
        PointerButton::Primary,
        PointerButton::Secondary,
        PointerButton::Middle,
    ]
    .into_iter()
    .any(|b| response.dragged_by(b));
    if dragging {
        let d = response.drag_delta() * ppp;
        viewport.pan_pixels(f64::from(d.x), f64::from(d.y));
    }
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }

    if let Some(pointer) = response.hover_pos() {
        let (px, py) = to_px(pointer);
        let (px, py) = (f64::from(px), f64::from(py));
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
                    ScrollAction::Zoom(f) => viewport.zoom_at_pixel(px, py, f),
                    ScrollAction::Pan(dx, dy) => {
                        viewport.pan_pixels(f64::from(dx * ppp), f64::from(dy * ppp));
                    }
                    ScrollAction::Ignore => {}
                }
            }
        }
        if pinch != 1.0 {
            viewport.zoom_at_pixel(px, py, f64::from(pinch));
        }
        if response.double_clicked_by(PointerButton::Primary) {
            viewport.zoom_at_pixel(px, py, STEP_ZOOM);
        } else if response.double_clicked_by(PointerButton::Secondary) {
            viewport.zoom_at_pixel(px, py, 1.0 / STEP_ZOOM);
        }
    }

    // Keyboard, unless a text field has focus.
    if !ui.ctx().egui_wants_keyboard_input() {
        let (w, h) = (f64::from(size_px[0]), f64::from(size_px[1]));
        ui.input(|i| {
            use egui::Key;
            if i.key_pressed(Key::PageUp) {
                viewport.zoom_at_pixel(w / 2.0, h / 2.0, STEP_ZOOM);
            }
            if i.key_pressed(Key::PageDown) {
                viewport.zoom_at_pixel(w / 2.0, h / 2.0, 1.0 / STEP_ZOOM);
            }
            let step = 0.1 * w.min(h);
            if i.key_pressed(Key::ArrowLeft) {
                viewport.pan_pixels(step, 0.0);
            }
            if i.key_pressed(Key::ArrowRight) {
                viewport.pan_pixels(-step, 0.0);
            }
            if i.key_pressed(Key::ArrowUp) {
                viewport.pan_pixels(0.0, step);
            }
            if i.key_pressed(Key::ArrowDown) {
                viewport.pan_pixels(0.0, -step);
            }
        });
    }
    if viewport.view != local {
        doc.move_view(viewport.view.center, viewport.view.mag);
    }
    let viewport = Viewport::new(
        View {
            center: Complex::ZERO,
            mag: doc.view.mag,
        },
        size_px[0],
        size_px[1],
    );

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, Color32::BLACK);
    match renderer {
        Some(renderer) => {
            if let Some((texture, uv)) = renderer.prepare(doc, size_px, ui.ctx()) {
                painter.image(texture, rect, uv, Color32::WHITE);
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
            if renderer.timer_pending() {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(30));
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

    CanvasInfo {
        cursor: response.hover_pos().map(|p| {
            let (x, y) = to_px(p);
            doc.view.center + viewport.pixel_to_complex(f64::from(x), f64::from(y))
        }),
    }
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

    #[test]
    fn physical_size_rounds_and_never_hits_zero() {
        assert_eq!(physical_size(Vec2::new(800.0, 600.0), 2.0), [1600, 1200]);
        assert_eq!(physical_size(Vec2::new(0.2, 0.0), 1.0), [1, 1]);
        assert_eq!(physical_size(Vec2::new(100.3, 50.6), 1.5), [150, 76]);
    }
}
