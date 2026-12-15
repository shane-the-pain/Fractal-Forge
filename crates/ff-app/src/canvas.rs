// SPDX-License-Identifier: GPL-3.0-or-later

//! The fractal canvas: GPU rendering into an egui texture, and mouse/trackpad input.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, PointerButton, Pos2, Rect, Sense, Stroke, Vec2};
use eframe::egui_wgpu::{self, wgpu};
use ff_color::{ColorFrame, ColorPass, ColorSettings, ColorTarget, Palette};
use ff_core::ir::ProgramParams;
use ff_core::{BigComplex, Complex, FeComplex, PixelMap, PrecisionMode};
use ff_render::{
    preview_size, Band, BatchSizer, FormulaParams, FormulaPass, FormulaShader, GeometryJob,
    GeometryPass, GpuTimer, PerturbParams, PerturbPass, RenderTarget, Scene, ShiftPass,
    ThumbnailJob, Thumbnailer,
};

use crate::document::{scroll_action, Document, ScrollAction, ScrollSource, ScrollUnit, Source};
use crate::library::Pick;
use crate::navigate::{to_pixel, LocalFrame, Tool, ZoomBox};
use crate::step::{StepScene, StepState};

pub mod bench;
mod deep;
mod place;
mod work;

#[cfg(test)]
mod pan_tests;

pub use deep::{references_computed, DeepStatus};
use deep::{DeepJob, DeepKit};
use place::{pixel_shift, place, Place};
use work::{PixRect, Work};

/// Render-target capacities are rounded up to this many pixels so that dragging a
/// window edge does not reallocate GPU memory every frame.
const CAPACITY_STEP: u32 = 256;

/// Zoom factor for keyboard zoom and double-click.
const STEP_ZOOM: f64 = 2.0;

/// Most rectangles of an f32 image sent to the GPU in one frame.
const MAX_RECTS_PER_BATCH: usize = 16;

/// What an image is made from.
#[derive(Clone, Debug, PartialEq)]
struct IterateKey {
    /// The canvas's pixels (the margin is added around them).
    map: PixelMap,
    /// The centre at full precision: deep pans move only this.
    center: BigComplex,
    source: Source,
    params: ProgramParams,
    /// The precision mode the user forced, if any.
    precision: Option<PrecisionMode>,
    /// Pixels rendered beyond each edge of the canvas, ahead of a pan.
    margin: u32,
    /// Step mode's scene, by its id (0 for none).
    scene: u64,
}

impl IterateKey {
    /// The whole image's pixels, margin included.
    fn target_map(&self) -> PixelMap {
        self.map.expanded(self.margin)
    }

    /// The part of the image the canvas shows.
    fn view(&self) -> PixRect {
        let m = self.margin;
        PixRect::new(m, m, m + self.map.size[0], m + self.map.size[1])
    }

    /// Where the whole image is.
    fn place(&self) -> Place {
        Place {
            center: self.center.clone(),
            map: self.target_map(),
        }
    }

    /// Where the canvas is.
    fn canvas_place(&self) -> Place {
        Place {
            center: self.center.clone(),
            map: self.map,
        }
    }

    /// Whether `other` is this view moved, with nothing else changed.
    fn same_but_center(&self, other: &Self) -> bool {
        let strip = |k: &Self| {
            let mut k = k.clone();
            k.center = BigComplex::zero(1);
            k.map.center = Complex::ZERO;
            k
        };
        strip(self) == strip(other)
    }
}

/// The precision `doc` renders `map` with.
fn mode_for(doc: &Document, map: &PixelMap) -> PrecisionMode {
    let auto = PrecisionMode::for_map(map);
    match doc.precision {
        Some(PrecisionMode::CpuBignum) | None => auto,
        Some(forced) => forced,
    }
}

/// Whether `mode` is a deep-zoom (perturbation) mode.
fn is_deep(mode: PrecisionMode) -> bool {
    matches!(
        mode,
        PrecisionMode::PerturbationF32 | PrecisionMode::PerturbationFloatExp
    )
}

/// Deep-zoom settings for `doc` over `map`, or why there are none.
fn deep_params(
    doc: &Document,
    mode: PrecisionMode,
    map: PixelMap,
) -> Result<PerturbParams, String> {
    let name = doc.builtin().map_or("formula", |t| t.name);
    let floatexp = mode == PrecisionMode::PerturbationFloatExp;
    PerturbParams::for_type(name, &doc.effective_params(), map, floatexp)
}

/// What a batch seen finished says about the size of the next one.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Learned {
    /// The GPU kept up: the next batch may grow.
    Grow,
    /// It took about this many milliseconds.
    Took(f64),
}

/// Learns from a batch seen finished `frames` frames after it was sent at
/// `sent`. The canvas looks once a frame, so every batch seems to take a
/// frame or more (at 60 Hz, sizing from that shrank batches to the
/// smallest): seen at the very next frame, the GPU kept up; seen later, it
/// took longer than a frame, and the time since it was sent says how long.
fn learned(frames: u64, sent: Instant) -> Learned {
    if frames <= 1 {
        Learned::Grow
    } else {
        Learned::Took(sent.elapsed().as_secs_f64() * 1e3)
    }
}

impl Learned {
    /// Sizes the batch after one of `pixels` from what it says.
    fn apply(self, sizer: &mut BatchSizer, pixels: u64) {
        match self {
            Learned::Grow => sizer.grow(),
            Learned::Took(ms) => sizer.record(pixels, ms),
        }
    }
}

/// Sizes the next batch from one of `pixels` that the GPU timer measured:
/// from its GPU time `ms`, or, where the timer gave none worth having (some
/// GPUs read zero, and a reading can be lost), from what the frames saw.
fn size_from_timer(sizer: &mut BatchSizer, pixels: u64, ms: Option<f64>, frames: Learned) {
    match ms.filter(|ms| ms.is_finite() && *ms > 0.0) {
        Some(ms) => sizer.record(pixels, ms),
        None => frames.apply(sizer, pixels),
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

/// An f32 image in the making: a quarter-size preview first (unless it
/// continues an image moved by a pan), then the full image, one batch per
/// frame (see [`BatchSizer`]), what the canvas shows before the margin.
struct F32Job {
    key: IterateKey,
    /// Over the whole image, margin included.
    params: FormulaParams,
    /// The preview's parameters and where it is.
    preview: Option<(FormulaParams, Place)>,
    shader: FormulaShader,
    stage: F32Stage,
    work: Work,
    /// Set once the GPU has finished the last batch.
    idle: Arc<AtomicBool>,
    /// When the batch in flight was submitted, its size in pixels, and the
    /// frame that sent it.
    batch: Option<(Instant, u64, u64)>,
    started: Instant,
    /// The part the canvas shows is complete (only the margin is left).
    shown: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum F32Stage {
    /// Rows of the preview from this one on are still to compute.
    Preview(u32),
    /// The full image's work.
    Full,
}

/// A drawn image (L-system, IFS or attractor) in the making: one batch of
/// points, orbits, rows or lines per frame, the whole image recolored after
/// each (densities are scaled to the densest pixel so far).
struct DrawnJob {
    key: IterateKey,
    job: GeometryJob,
    /// Set once the GPU has finished the last batch.
    idle: Arc<AtomicBool>,
    /// When the batch in flight was submitted, its size in units, and the
    /// frame that sent it.
    batch: Option<(Instant, u64, u64)>,
    started: Instant,
    /// Step mode's Trace: lines a frame, and lines to add to the first
    /// batch (the ghost).
    pace: Option<(u64, u64)>,
}

/// A render target with its egui texture.
#[derive(Default)]
struct Layer {
    target: Option<RenderTarget>,
    texture: Option<egui::TextureId>,
    /// How egui samples the texture.
    filter: wgpu::FilterMode,
    /// The generation of the target whose output the egui texture shows.
    bound: Option<u64>,
}

/// What the color pass reads and writes in `target`: its records, wrapping
/// around from its ring origin, and its output texture.
fn color_target(target: &RenderTarget) -> ColorTarget<'_> {
    ColorTarget {
        records: target.records(),
        output: target.output_view(),
        key: target.generation(),
        ring: target.ring(),
    }
}

/// The column and row a pan of `d` pixels (right and down) moves an image
/// of `size` towards: its new far edges, which distance shading colored
/// from the pixels beyond them that the pan took away.
fn far_edges([w, h]: [u32; 2], d: [i32; 2]) -> Vec<PixRect> {
    let mut out = Vec::new();
    if w == 0 || h == 0 {
        return out;
    }
    match d[0].signum() {
        1 => out.push(PixRect::new(w - 1, 0, w, h)),
        -1 => out.push(PixRect::new(0, 0, 1, h)),
        _ => {}
    }
    match d[1].signum() {
        1 => out.push(PixRect::new(0, h - 1, w, h)),
        -1 => out.push(PixRect::new(0, 0, w, 1)),
        _ => {}
    }
    out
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
        self.filter = filter;
        if self.texture.is_none() {
            let mut renderer = render_state.renderer.write();
            self.texture =
                Some(renderer.register_native_texture(device, target.output_view(), filter));
        }
        self.target = Some(target);
        self.rebind(render_state);
        true
    }

    /// Points the egui texture at the target's output texture, after the
    /// target is made or a pan swapped its output for the spare one.
    fn rebind(&mut self, render_state: &egui_wgpu::RenderState) {
        let (Some(target), Some(id)) = (&self.target, self.texture) else {
            return;
        };
        render_state
            .renderer
            .write()
            .update_egui_texture_from_wgpu_texture(
                &render_state.device,
                target.output_view(),
                self.filter,
                id,
            );
        self.bound = Some(target.generation());
    }

    /// Whether the egui texture shows the target's output texture.
    fn is_bound(&self) -> bool {
        self.target.as_ref().map(RenderTarget::generation) == self.bound
    }

    /// The part of the texture holding a `size` image.
    fn uv(&self, size: [u32; 2]) -> Rect {
        let (cw, ch) = self.target.as_ref().map_or((1, 1), |t| t.capacity());
        uv_of(size, [cw, ch])
    }
}

/// The part of a `capacity` texture holding a `size` image.
fn uv_of(size: [u32; 2], capacity: [u32; 2]) -> Rect {
    Rect::from_min_max(
        Pos2::ZERO,
        Pos2::new(
            size[0] as f32 / capacity[0].max(1) as f32,
            size[1] as f32 / capacity[1].max(1) as f32,
        ),
    )
}

/// A copy of the image a new one replaces, shown scaled and moved while a
/// zoom renders (docs/specs/smooth-navigation.md).
#[derive(Default)]
struct Stand {
    texture: Option<(wgpu::Texture, egui::TextureId, [u32; 2])>,
    /// Where the copy is (and its size), and the fractal it shows; `None`
    /// while there is none to show.
    held: Option<(Place, Source)>,
}

impl Stand {
    /// Copies the image of `source` at `origin` in `target`'s output, as
    /// big as `place` says.
    fn capture(
        &mut self,
        render_state: &egui_wgpu::RenderState,
        target: &RenderTarget,
        origin: [u32; 2],
        place: Place,
        source: Source,
    ) {
        let size = place.map.size;
        let device = &render_state.device;
        let fits = self
            .texture
            .as_ref()
            .is_some_and(|(_, _, cap)| cap[0] >= size[0] && cap[1] >= size[1]);
        if !fits {
            let cap = size.map(|v| v.div_ceil(CAPACITY_STEP) * CAPACITY_STEP);
            let (tc, th) = target.capacity();
            let cap = [cap[0].min(tc).max(size[0]), cap[1].min(th).max(size[1])];
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("stand-in"),
                size: wgpu::Extent3d {
                    width: cap[0],
                    height: cap[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: ff_render::OUTPUT_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let mut renderer = render_state.renderer.write();
            let id = match self.texture.take() {
                Some((_, id, _)) => {
                    renderer.update_egui_texture_from_wgpu_texture(
                        device,
                        &view,
                        wgpu::FilterMode::Linear,
                        id,
                    );
                    id
                }
                None => renderer.register_native_texture(device, &view, wgpu::FilterMode::Linear),
            };
            self.texture = Some((texture, id, cap));
        }
        let Some((texture, _, _)) = &self.texture else {
            return;
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("stand-in copy"),
        });
        let mut from = target.output_texture().as_image_copy();
        from.origin = wgpu::Origin3d {
            x: origin[0],
            y: origin[1],
            z: 0,
        };
        encoder.copy_texture_to_texture(
            from,
            texture.as_image_copy(),
            wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
        );
        render_state.queue.submit([encoder.finish()]);
        self.held = Some((place, source));
    }
}

/// One image to paint on the canvas: its texture, the part of it holding
/// the image, and where that lands in the canvas's pixels (`[x0, y0, x1,
/// y1]`; may reach past the canvas, which clips it).
pub type Painted = (egui::TextureId, Rect, [f64; 4]);

/// What to paint on the canvas this frame, back to front.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub layers: Vec<Painted>,
}

/// Pixels rendered beyond each edge of the canvas, so the start of a pan
/// shows pixels already there (docs/specs/smooth-navigation.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overscan {
    /// Margin in physical screen pixels (0 is off).
    pub margin: u32,
    /// Whether deep-zoom images get the margin too.
    pub deep: bool,
}

/// The margin rendered around the canvas unless the settings say otherwise.
pub const DEFAULT_OVERSCAN: u32 = 128;

/// The margins the settings offer.
pub const OVERSCAN_CHOICES: [u32; 4] = [0, 64, 128, 256];

/// The largest margin, as loaded from a settings file.
pub const MAX_OVERSCAN: u32 = 256;

impl Default for Overscan {
    fn default() -> Self {
        Self {
            margin: DEFAULT_OVERSCAN,
            deep: true,
        }
    }
}

/// GPU state behind the canvas.
pub struct CanvasRenderer {
    render_state: egui_wgpu::RenderState,
    iterate: FormulaPass,
    perturb: PerturbPass,
    shift: ShiftPass,
    deep: Option<DeepJob>,
    /// What deep images keep from one to the next.
    deep_kit: DeepKit,
    f32_job: Option<F32Job>,
    geometry: Option<GeometryPass>,
    drawn_job: Option<DrawnJob>,
    /// Step mode's scene for an L-system, drawn instead of the document's.
    step_scene: Option<StepScene>,
    sizer: BatchSizer,
    /// Frames prepared so far (to tell whether a batch kept up).
    frame_no: u64,
    /// The batch whose GPU time the timer is measuring, if it is measuring
    /// a batch: when it was sent, its pixels, and the frame that sent it.
    timed_batch: Option<(Instant, u64, u64)>,
    color: ColorPass,
    preview_color: ColorPass,
    timer: Option<GpuTimer>,
    full: Layer,
    small: Layer,
    stand: Stand,
    thumbnailer: Thumbnailer,
    thumbnail: Option<(u64, ThumbnailJob)>,
    last_iterate: Option<IterateKey>,
    last_colors: Option<(ColorSettings, ColorFrame)>,
    palette: Palette,
    max_pixels: u64,
    /// What the full target holds (or is being filled with), in which mode,
    /// and whether the part the canvas shows is complete.
    image: Option<(IterateKey, PrecisionMode, bool)>,
    /// The view whose image could not start (its shader did not build) or
    /// stopped on an error. It is not tried again until the view changes;
    /// and if the target holds its image, that image has holes, so a pan
    /// starts over instead of moving them into view.
    failed: Option<IterateKey>,
    /// The margin of `image` still holds whatever was there before: an
    /// `f32` image clears it only once it is needed (before the margin is
    /// rendered or shifted into view, so by the frame that shows the image),
    /// so that the margin costs the visible image nothing.
    margin_stale: bool,
    /// GPU time of the most recent timed batch or recolor, in milliseconds.
    pub last_gpu_ms: Option<f64>,
    /// Wall time of the last finished image, in seconds.
    pub last_render_s: Option<f64>,
    /// Why the last shader could not be built, if it could not.
    pub error: Option<String>,
    /// Size actually rendered last (the canvas, without the margin), in pixels.
    pub rendered_size: [u32; 2],
    /// The arithmetic of the image on screen.
    pub precision: PrecisionMode,
    /// The deep-zoom image on screen, while perturbation is in use.
    pub deep_status: Option<DeepStatus>,
    /// Progress of the f32 image coming in (0 to 1), while it is.
    pub progress: Option<f32>,
    /// Why the view is not rendered as deep as it needs, if it is not.
    pub notice: Option<String>,
    /// Pans that reused the image on screen instead of starting over.
    pub shifts: u64,
    /// Times the whole full-size image was colored again (a pan colors only
    /// what it changed).
    pub full_recolors: u64,
    /// Pixels of full-size images iterated so far (previews not counted).
    pub pixels_iterated: u64,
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

impl Drop for CanvasRenderer {
    /// Frees the canvas's textures in egui's renderer, which would otherwise
    /// keep them, and their GPU memory, for as long as it lives (the app has
    /// one canvas, but benchmarks and tests make many on one renderer).
    fn drop(&mut self) {
        let mut renderer = self.render_state.renderer.write();
        for id in [self.full.texture.take(), self.small.texture.take()]
            .into_iter()
            .flatten()
        {
            renderer.free_texture(&id);
        }
        if let Some((_, id, _)) = self.stand.texture.take() {
            renderer.free_texture(&id);
        }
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
            shift: ShiftPass::new(device),
            deep: None,
            deep_kit: DeepKit::new(device, queue),
            f32_job: None,
            geometry: None,
            drawn_job: None,
            step_scene: None,
            sizer: BatchSizer::default(),
            frame_no: 0,
            timed_batch: None,
            color: ColorPass::new(device, queue, &Palette::default()),
            preview_color: ColorPass::new(device, queue, &Palette::default()),
            palette: Palette::default(),
            timer: GpuTimer::new(device, queue),
            full: Layer::default(),
            small: Layer::default(),
            stand: Stand::default(),
            thumbnailer: Thumbnailer::new(device),
            thumbnail: None,
            last_iterate: None,
            last_colors: None,
            max_pixels: RenderTarget::max_pixels(&device.limits()),
            image: None,
            failed: None,
            margin_stale: false,
            last_gpu_ms: None,
            last_render_s: None,
            error: None,
            rendered_size: [0, 0],
            precision: PrecisionMode::F32,
            deep_status: None,
            progress: None,
            notice: None,
            shifts: 0,
            full_recolors: 0,
            pixels_iterated: 0,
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

    /// Whether the image the canvas shows is still coming in (the margin
    /// around it may still be).
    pub fn busy(&self) -> bool {
        self.deep.as_ref().is_some_and(|j| !j.shown)
            || self.f32_job.as_ref().is_some_and(|j| !j.shown)
            || self.drawn_job.is_some()
    }

    /// Whether any rendering is going on, the margin included.
    fn working(&self) -> bool {
        self.deep.is_some() || self.f32_job.is_some() || self.drawn_job.is_some()
    }

    /// The margin around the canvas for `doc` in `mode`, given the setting.
    fn margin_for(
        &self,
        doc: &Document,
        mode: PrecisionMode,
        size: [u32; 2],
        overscan: Overscan,
    ) -> u32 {
        let m = overscan.margin;
        if m == 0 || doc.drawn().is_some() || (is_deep(mode) && !overscan.deep) {
            return 0;
        }
        if doc.program().uses_pixel_position() {
            return 0;
        }
        // In u64: a margin from a settings file edited by hand may be huge.
        let side = |v: u32| u64::from(v) + 2 * u64::from(m);
        if side(size[0]).saturating_mul(side(size[1])) > self.max_pixels {
            return 0;
        }
        m
    }

    /// The canvas has shown the whole of `key`.
    fn mark_shown(&mut self, key: &IterateKey) {
        self.last_iterate = Some(key.clone());
        self.rendered_size = key.map.size;
        if let Some((k, _, shown)) = &mut self.image {
            if k == key {
                *shown = true;
            }
        }
        self.stand.held = None;
    }

    /// Renders `doc` for a canvas of `size` pixels if anything changed, a
    /// batch at a time, and returns what to paint. `ctx` is asked to
    /// repaint until the image is complete.
    fn prepare(
        &mut self,
        doc: &Document,
        size: [u32; 2],
        overscan: Overscan,
        ctx: &egui::Context,
    ) -> Frame {
        self.prepare_with(doc, size, overscan, ctx, None)
    }

    /// [`Self::prepare`], drawing Step mode's scene for an L-system.
    fn prepare_with(
        &mut self,
        doc: &Document,
        size: [u32; 2],
        overscan: Overscan,
        ctx: &egui::Context,
        step: Option<&StepScene>,
    ) -> Frame {
        self.step_scene = step.filter(|_| doc.drawn().is_some()).cloned();
        self.frame_no += 1;
        let render_size = self.fit_size(size);
        let params = doc.formula_params(render_size);
        let mode = mode_for(doc, &params.map);
        let margin = if render_size == size {
            self.margin_for(doc, mode, render_size, overscan)
        } else {
            0
        };
        let key = IterateKey {
            map: params.map,
            center: doc.precise_center.clone(),
            source: doc.source.clone(),
            params: params.program.clone(),
            precision: doc.precision,
            margin,
            scene: self.step_scene.as_ref().map_or(0, |s| s.id),
        };
        let target_size = key.target_map().size;
        if self.full.ensure(
            &self.render_state,
            target_size,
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
            self.image = None;
        }
        self.small.ensure(
            &self.render_state,
            preview_size(params.map.size),
            self.max_pixels,
            wgpu::FilterMode::Linear,
        );
        if self.full.texture.is_none() || self.full.target.is_none() {
            return Frame::default();
        }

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

        // Shown only if the target still holds it: after a zoom undone
        // before it lands, the target holds the zoomed image, still coming in.
        let shown = self.last_iterate.as_ref() == Some(&key)
            && self.image.as_ref().is_some_and(|(k, _, _)| *k == key);
        let in_progress = self.deep.as_ref().is_some_and(|j| j.key == key)
            || self.f32_job.as_ref().is_some_and(|j| j.key == key)
            || self.drawn_job.as_ref().is_some_and(|j| j.key == key);
        let failed = self.failed.as_ref() == Some(&key);
        // A pan colors only what it changed (`try_shift`).
        if !shown && !in_progress && !failed && !self.try_shift(doc, &key, &params, mode, &frame) {
            self.start(doc, &key, &params, mode, &frame);
        }
        // An error is about the view that made it: once the canvas is on
        // another view, it goes, and that view may be tried again.
        if self.failed.as_ref().is_some_and(|f| *f != key) {
            self.failed = None;
            self.error = None;
        }

        let device = self.render_state.device.clone();
        let queue = self.render_state.queue.clone();
        // Hears of batches the GPU has finished since the last frame.
        let _ = device.poll(wgpu::PollType::Poll);

        // Deep work for this frame; its batches color what they compute.
        let deep_drew = self.deep_frame(&device, &queue, doc, &frame);

        // Drawn work for this frame: each batch recolors the whole image.
        let mut drawn_drew = false;
        if self.drawn_job.is_some() {
            match self.advance_drawn(&device, &queue, doc, &frame, target_size) {
                F32Step::Waiting => {}
                F32Step::Drew(_) => drawn_drew = true,
                F32Step::Finished => {
                    if let Some(job) = self.drawn_job.take() {
                        self.last_render_s = Some(job.started.elapsed().as_secs_f64());
                        self.mark_shown(&job.key);
                    }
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
                        if !job.shown {
                            self.last_render_s = Some(job.started.elapsed().as_secs_f64());
                            self.mark_shown(&job.key);
                        }
                    }
                    self.progress = None;
                }
            }
        }
        if self.working() {
            ctx.request_repaint_after(Duration::from_millis(8));
            // Lets `on_submitted_work_done` fire.
            let _ = device.poll(wgpu::PollType::Poll);
        }

        // Recolor (palette edits, cycling) without iterating. f32 and deep
        // batches color only the pixels they wrote, so a color change
        // recolors the whole image and its preview.
        let have_image = self.last_iterate.is_some() || self.working();
        if recolor && have_image && !drawn_drew {
            let timed = recolor && !deep_drew;
            self.color_full(&device, &queue, doc, &frame, target_size, timed);
        }
        if recolor && (self.f32_job.is_some() || self.deep.is_some()) {
            self.color_preview(&device, &queue, doc, &frame);
        }
        if recolor || deep_drew || drawn_drew || f32_drew.is_some() {
            self.last_colors = Some((doc.colors, frame));
        }

        if let Some(timer) = self.timer.as_mut() {
            if timer.is_pending() {
                // Fires map callbacks without blocking.
                let _ = device.poll(wgpu::PollType::Poll);
                let ms = timer.try_take_ms();
                if let Some(ms) = ms {
                    self.last_gpu_ms = Some(ms);
                }
                // Once the reading is in (or lost), a batch's own GPU time
                // sizes the next ones.
                if ms.is_some() || !timer.is_pending() {
                    if let Some((sent, pixels, frame_no)) = self.timed_batch.take() {
                        let frames = learned(self.frame_no - frame_no, sent);
                        size_from_timer(&mut self.sizer, pixels, ms, frames);
                    }
                }
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }

        self.layers(&key, size)
    }

    /// What to paint on a canvas of `size` pixels showing `key`, back to
    /// front: the stand-in from before a zoom, the preview of the image
    /// coming in, and the image (transparent where it is not computed yet).
    /// The image may be rendered smaller than the canvas (`fit_size`), so
    /// its pixels are scaled to the canvas's.
    fn layers(&self, key: &IterateKey, size: [u32; 2]) -> Frame {
        debug_assert!(
            self.full.is_bound(),
            "the canvas shows the target's output texture"
        );
        let canvas = key.canvas_place();
        let identity = |p: &Place| {
            let [w, h] = p.map.size.map(f64::from);
            let [cw, ch] = canvas.map.size.map(f64::from);
            let (x0, y0) = ((cw - w) * 0.5, (ch - h) * 0.5);
            [x0, y0, x0 + w, y0 + h]
        };
        let mut layers = Vec::new();
        if let (Some((_, id, cap)), Some((p, _))) = (&self.stand.texture, &self.stand.held) {
            if let Some(r) = place(p, &canvas) {
                layers.push((*id, uv_of(p.map.size, *cap), r));
            }
        }
        if let (Some(job), Some(texture)) = (&self.f32_job, self.small.texture) {
            if let (F32Stage::Full, Some((preview, p))) = (job.stage, &job.preview) {
                let r = place(p, &canvas).unwrap_or_else(|| identity(p));
                layers.push((texture, self.small.uv(preview.map.size), r));
            }
        }
        if let (Some(p), Some(texture)) = (
            self.deep.as_ref().and_then(DeepJob::preview_place),
            self.small.texture,
        ) {
            let r = place(p, &canvas).unwrap_or_else(|| identity(p));
            layers.push((texture, self.small.uv(p.map.size), r));
        }
        if let (Some(texture), Some((image, _, _))) = (self.full.texture, &self.image) {
            let p = image.place();
            let r = place(&p, &canvas).unwrap_or_else(|| identity(&p));
            layers.push((texture, self.full.uv(p.map.size), r));
        }
        let [sx, sy] = [0, 1].map(|i| f64::from(size[i]) / f64::from(canvas.map.size[i].max(1)));
        for (_, _, [x0, y0, x1, y1]) in &mut layers {
            *x0 *= sx;
            *x1 *= sx;
            *y0 *= sy;
            *y1 *= sy;
        }
        Frame { layers }
    }

    /// Marks `rects` of the image in the full target as not computed and
    /// paints them transparent, one submission per pass (each writes its
    /// uniforms). With `around`, the pixels next to them are colored again
    /// too, once all are clear: distance shading colored them from what was
    /// there.
    fn clear_rects(&mut self, doc: &Document, frame: &ColorFrame, rects: &[PixRect], around: bool) {
        let (Some(target), Some((key, _, _))) = (self.full.target.as_ref(), &self.image) else {
            return;
        };
        let size = key.target_map().size;
        let device = &self.render_state.device;
        let queue = &self.render_state.queue;
        let rects: Vec<PixRect> = rects.iter().copied().filter(|r| !r.is_empty()).collect();
        for r in &rects {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("canvas clear"),
            });
            self.shift.clear(
                device,
                queue,
                &mut encoder,
                target,
                size,
                [r.x0, r.y0, r.x1, r.y1],
            );
            queue.submit([encoder.finish()]);
        }
        let rects: Vec<PixRect> = if around {
            rects.iter().map(|r| r.grown(size)).collect()
        } else {
            rects
        };
        self.recolor_rects(doc, frame, &rects);
    }

    /// Colors `rects` of the image in the full target again, one submission
    /// each (each writes the color pass's uniforms).
    fn recolor_rects(&mut self, doc: &Document, frame: &ColorFrame, rects: &[PixRect]) {
        let (Some(target), Some((key, _, _))) = (self.full.target.as_ref(), &self.image) else {
            return;
        };
        let size = key.target_map().size;
        let device = &self.render_state.device;
        let queue = &self.render_state.queue;
        for r in rects.iter().filter(|r| !r.is_empty()) {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("canvas recolor rect"),
            });
            self.color.encode_rect(
                device,
                queue,
                &mut encoder,
                color_target(target),
                size,
                [r.rows(), r.cols()],
                &doc.colors,
                frame,
                None,
            );
            queue.submit([encoder.finish()]);
        }
    }

    /// Clears the image's margin if it still holds an older image: before
    /// the margin is rendered or shifted into view. The canvas's edge, next
    /// to it, is colored again.
    fn clear_stale_margin(&mut self, doc: &Document, frame: &ColorFrame) {
        if !std::mem::take(&mut self.margin_stale) {
            return;
        }
        let Some((key, _, _)) = &self.image else {
            return;
        };
        let [w, h] = key.target_map().size;
        let v = key.view();
        let rects = [
            PixRect::new(0, 0, w, v.y0),
            PixRect::new(0, v.y1, w, h),
            PixRect::new(0, v.y0, v.x0, v.y1),
            PixRect::new(v.x1, v.y0, w, v.y1),
        ];
        self.clear_rects(doc, frame, &rects, true);
    }

    /// Moves the image already there when `key` is it moved by whole
    /// pixels, and queues only the strips the move exposes. False if the
    /// image must start over.
    fn try_shift(
        &mut self,
        doc: &Document,
        key: &IterateKey,
        params: &FormulaParams,
        mode: PrecisionMode,
        frame: &ColorFrame,
    ) -> bool {
        let Some((old, old_mode, _)) = &self.image else {
            return false;
        };
        if doc.drawn().is_some() || *old_mode != mode || !old.same_but_center(key) {
            return false;
        }
        // `scrnpix`, `whitesq` and random numbers follow the pixel, not the
        // point: moved pixels would be wrong.
        if doc.program().uses_pixel_position() {
            return false;
        }
        let Some(d) = pixel_shift(&old.place(), &key.place()) else {
            return false;
        };
        // A preview still coming in is quicker to redo than to move.
        if self
            .f32_job
            .as_ref()
            .is_some_and(|j| matches!(j.stage, F32Stage::Preview(_)))
        {
            return false;
        }
        // An image that stopped on an error has holes nothing will fill.
        if self.failed.as_ref() == Some(old) {
            return false;
        }
        let deep = if is_deep(mode) {
            match deep_params(doc, mode, key.target_map()) {
                Ok(pp) => Some(pp),
                Err(_) => return false,
            }
        } else {
            None
        };
        let target_params = FormulaParams {
            map: key.target_map(),
            ..params.clone()
        };
        let shader = match (&deep, &self.f32_job) {
            (Some(_), _) => None,
            (None, Some(job)) => Some(job.shader.clone()),
            (None, None) => {
                let device = self.render_state.device.clone();
                match self
                    .iterate
                    .shader(&device, &doc.program(), &params.program)
                {
                    Ok(s) => Some(s),
                    Err(_) => return false,
                }
            }
        };
        // The margin moves into view: it must not show an older image.
        self.clear_stale_margin(doc, frame);
        let size = key.target_map().size;
        let Some(target) = self.full.target.as_mut() else {
            return false;
        };
        if d != [0, 0] {
            let device = &self.render_state.device;
            let queue = &self.render_state.queue;
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("canvas pan"),
            });
            let exposed = self.shift.shift(device, &mut encoder, target, size, d);
            queue.submit([encoder.finish()]);
            self.full.rebind(&self.render_state);
            // The strips the move exposed still hold what left the image on
            // the other side; distance shading colored the pixels next to
            // them, and the new far edges, from pixels that are gone.
            let exposed: Vec<PixRect> = exposed
                .into_iter()
                .map(|[x0, y0, x1, y1]| PixRect::new(x0, y0, x1, y1))
                .collect();
            self.clear_rects(doc, frame, &exposed, true);
            self.recolor_rects(doc, frame, &far_edges(size, d));
        }
        self.thumbnail = None;
        self.shifts += 1;
        let view = key.view();
        match (deep, shader) {
            (Some(pp), _) => {
                let center = doc.precise_center.clone();
                match &mut self.deep {
                    Some(job) => job.shift(d, key.clone(), pp, center, &self.deep_kit),
                    None => {
                        let mut work = Work::none(size, view);
                        work.shift(d);
                        let job = DeepJob::resume(key.clone(), pp, center, work, &self.deep_kit);
                        self.deep = Some(job);
                    }
                }
            }
            (None, Some(shader)) => match &mut self.f32_job {
                Some(job) => {
                    job.work.shift(d);
                    job.key = key.clone();
                    job.params = target_params;
                    job.shown = false;
                }
                None => {
                    let mut work = Work::none(size, view);
                    work.shift(d);
                    self.f32_job = Some(F32Job {
                        key: key.clone(),
                        params: target_params,
                        preview: None,
                        shader,
                        stage: F32Stage::Full,
                        work,
                        idle: Arc::new(AtomicBool::new(true)),
                        batch: None,
                        started: Instant::now(),
                        shown: false,
                    });
                }
            },
            (None, None) => return false,
        }
        if self.f32_job.is_some() {
            self.progress = Some(0.0);
        }
        self.image = Some((key.clone(), mode, false));
        true
    }

    /// Starts rendering `key` from scratch: perturbation when the view is
    /// too deep for `f32` (or the user forced it), plain `f32` otherwise.
    /// What the canvas showed stays on screen, scaled and moved, until the
    /// new image covers it. If the new image cannot start (its shader does
    /// not build), nothing changes but the error on screen.
    fn start(
        &mut self,
        doc: &Document,
        key: &IterateKey,
        params: &FormulaParams,
        mode: PrecisionMode,
        frame: &ColorFrame,
    ) {
        /// How the new image is made.
        enum Plan {
            Drawn,
            Deep(PerturbParams),
            F32 {
                shader: FormulaShader,
                notice: Option<String>,
            },
        }
        // What can fail comes first, before anything is cleared.
        let plan = if doc.drawn().is_some() {
            Plan::Drawn
        } else {
            let deep = if is_deep(mode) {
                deep_params(doc, mode, key.target_map()).map(Some)
            } else {
                Ok(None)
            };
            match deep {
                Ok(Some(pp)) => Plan::Deep(pp),
                deep => {
                    let device = self.render_state.device.clone();
                    let shader = match self
                        .iterate
                        .shader(&device, &doc.program(), &params.program)
                    {
                        Ok(shader) => shader,
                        Err(e) => {
                            // The last image stays (and its work goes on);
                            // the error goes on screen over it.
                            self.error = Some(e.to_string());
                            self.failed = Some(key.clone());
                            return;
                        }
                    };
                    let auto = PrecisionMode::for_map(&params.map);
                    let notice = match (&deep, auto) {
                        (Err(reason), _) => Some(format!(
                            "{reason}; showing f32, which turns blocky at this depth"
                        )),
                        (
                            _,
                            PrecisionMode::PerturbationF32 | PrecisionMode::PerturbationFloatExp,
                        ) => Some("f32 is forced; it turns blocky at this depth".into()),
                        _ => None,
                    };
                    Plan::F32 { shader, notice }
                }
            }
        };
        self.failed = None;
        self.drawn_job = None;
        self.thumbnail = None;
        self.keep_stand_in(key);
        let size = key.target_map().size;
        // Only the visible part is cleared now when the margin comes after
        // it (`f32`); deep images and drawings clear everything.
        let defer = key.margin > 0 && !is_deep(mode) && doc.drawn().is_none();
        let clear = if defer {
            key.view()
        } else {
            PixRect::whole(size)
        };
        self.image = Some((key.clone(), mode, false));
        self.margin_stale = false;
        // A new image is kept in plain row order.
        if let Some(target) = self.full.target.as_mut() {
            target.set_ring([0, 0]);
        }
        self.clear_rects(doc, frame, &[clear], false);
        self.margin_stale = defer;

        let work = Work::whole(size, key.view());
        match plan {
            Plan::Drawn => {
                if let Some(drawn) = doc.drawn() {
                    self.start_drawn(doc, drawn, key, params);
                }
            }
            Plan::Deep(pp) => {
                self.notice = None;
                self.precision = mode;
                self.f32_job = None;
                self.progress = None;
                let center = doc.precise_center.clone();
                match &mut self.deep {
                    Some(job) => job.retarget(key.clone(), pp, center, work, &self.deep_kit),
                    None => {
                        let job = DeepJob::start(key.clone(), pp, center, work, &self.deep_kit);
                        self.deep = Some(job);
                    }
                }
            }
            Plan::F32 { shader, notice } => {
                self.notice = notice;
                self.precision = PrecisionMode::F32;
                // A pan's shift is only for images in the same mode.
                self.image = Some((key.clone(), PrecisionMode::F32, false));
                self.deep = None;
                self.deep_status = None;
                self.error = None;
                let target_params = FormulaParams {
                    map: key.target_map(),
                    ..params.clone()
                };
                // The preview covers the visible image only: the margin
                // must not delay the first sharp picture.
                let preview = FormulaParams {
                    map: params.map.resized(preview_size(params.map.size)),
                    ..params.clone()
                };
                let preview_place = Place {
                    center: key.center.clone(),
                    map: preview.map,
                };
                self.f32_job = Some(F32Job {
                    key: key.clone(),
                    params: target_params,
                    preview: Some((preview, preview_place)),
                    shader,
                    stage: F32Stage::Preview(0),
                    work,
                    idle: Arc::new(AtomicBool::new(true)),
                    batch: None,
                    started: Instant::now(),
                    shown: false,
                });
                self.progress = Some(0.0);
            }
        }
    }

    /// Before a new image clears the target: keeps a copy of what the
    /// canvas shows as the stand-in, drawn scaled and moved until the new
    /// image covers it.
    fn keep_stand_in(&mut self, key: &IterateKey) {
        // A stand-in of another fractal would be wrong.
        if self
            .stand
            .held
            .as_ref()
            .is_some_and(|(_, source)| *source != key.source)
        {
            self.stand.held = None;
        }
        let (Some((old, _, shown)), Some(target)) = (&self.image, self.full.target.as_ref()) else {
            return;
        };
        // A deep image is complete once its margin and glitch correction
        // are, but its visible part is whole before that.
        let whole = *shown
            || self
                .deep
                .as_ref()
                .is_some_and(|j| j.key == *old && j.work.visible_done());
        // A whole image, or one part done when there is no stand-in (a zoom
        // soon after a pan): its pixels not computed yet are transparent. A
        // stand-in held from an earlier zoom stays through a chain of zooms,
        // as the images after it never finished.
        if old.source != key.source || !(whole || self.stand.held.is_none()) {
            return;
        }
        // The frame that shows an image clears its margin.
        debug_assert!(
            !(*shown && self.margin_stale),
            "a shown image's margin is cleared"
        );
        let (origin, place) = if self.margin_stale {
            // The margin still holds an older image: the canvas's part only.
            let v = old.view();
            ([v.x0, v.y0], old.canvas_place())
        } else {
            ([0, 0], old.place())
        };
        self.stand.capture(
            &self.render_state,
            target,
            origin,
            place,
            key.source.clone(),
        );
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
        let mut pace = None;
        let job = match &self.step_scene {
            // Step mode draws its own lines (its notes are on its bar).
            Some(step) => {
                self.notice = None;
                pace = step.pace.map(|p| (p, step.ghost_lines));
                geometry.start(device, queue, target, &params.map, &step.scene)
            }
            None => {
                let (scene, truncated) =
                    Scene::for_drawn(drawn, doc.drawn_params(), doc.max_iter());
                self.notice = truncated.then(|| {
                    format!(
                        "The drawing stops at {} lines; lower the order to see all of it",
                        ff_core::drawn::MAX_SEGMENTS
                    )
                });
                geometry.start(device, queue, target, &params.map, &scene)
            }
        };
        self.drawn_job = Some(DrawnJob {
            key: key.clone(),
            job,
            idle: Arc::new(AtomicBool::new(true)),
            batch: None,
            started: Instant::now(),
            pace,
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
        if let Some((t, units, sent)) = dj.batch.take() {
            match learned(self.frame_no - sent, t) {
                Learned::Grow => dj.job.grow(),
                Learned::Took(ms) => dj.job.record(units, ms),
            }
        }
        if dj.job.is_done() {
            return F32Step::Finished;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("canvas drawn batch"),
        });
        // A trace draws a few lines a frame (the ghost all in the first).
        let pace = dj.pace.map(|(per, ghost)| {
            if dj.job.batches() == 0 {
                per + ghost
            } else {
                per
            }
        });
        let units = dj.job.encode_batch(geometry, queue, &mut encoder, pace);
        self.color.encode_rows(
            device,
            queue,
            &mut encoder,
            color_target(target),
            size,
            0..size[1],
            &doc.colors,
            frame,
            None,
        );
        queue.submit([encoder.finish()]);
        dj.idle.store(false, Ordering::Release);
        let flag = Arc::clone(&dj.idle);
        queue.on_submitted_work_done(move || flag.store(true, Ordering::Release));
        dj.batch = Some((Instant::now(), units, self.frame_no));
        self.progress = Some(dj.job.progress());
        F32Step::Drew(false)
    }

    /// Does this frame's share of an f32 image: a batch of preview rows, or
    /// up to a batch's worth of rectangles of the image (a pan can expose
    /// several small strips at once).
    fn advance_f32(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        frame: &ColorFrame,
    ) -> F32Step {
        // Once the GPU has finished the visible image, it is shown, and the
        // margin goes on in the same frame: a drag shifts the image every
        // frame, and a frame spent only saying so would starve the margin.
        let visible_finished = self.f32_job.as_ref().is_some_and(|j| {
            matches!(j.stage, F32Stage::Full)
                && !j.shown
                && j.work.visible_done()
                && j.idle.load(Ordering::Acquire)
        });
        if visible_finished {
            if let Some(job) = self.f32_job.as_mut() {
                job.shown = true;
                let (key, seconds) = (job.key.clone(), job.started.elapsed().as_secs_f64());
                self.last_render_s = Some(seconds);
                self.mark_shown(&key);
                self.progress = None;
            }
        }
        // The margin comes next: clear what an older image left there.
        if self.margin_stale
            && self
                .f32_job
                .as_ref()
                .is_some_and(|j| j.shown && j.idle.load(Ordering::Acquire))
        {
            self.clear_stale_margin(doc, frame);
        }
        let Some(job) = self.f32_job.as_mut() else {
            return F32Step::Waiting;
        };
        if !job.idle.load(Ordering::Acquire) {
            return F32Step::Waiting;
        }
        if let Some((t, pixels, sent)) = job.batch.take() {
            // With GPU timestamps the timer sizes batches (in `prepare`).
            if self.timer.is_none() {
                learned(self.frame_no - sent, t).apply(&mut self.sizer, pixels);
            }
        }
        // Once the preview's rows are all done, the image's own rows start
        // in this same frame: a frame that only moved on to them would be
        // lost.
        if let F32Stage::Preview(next) = job.stage {
            if job
                .preview
                .as_ref()
                .is_none_or(|(preview, _)| next >= preview.map.size[1])
            {
                job.stage = F32Stage::Full;
            }
        }
        // The batch: rows of the preview, or rectangles of the image.
        let (params, target, rects, preview) = match (job.stage, &job.preview) {
            (F32Stage::Preview(next), Some((preview, _))) => {
                let [w, h] = preview.map.size;
                let end = (next + self.sizer.rows(w)).min(h);
                job.stage = F32Stage::Preview(end);
                let rect = PixRect::new(0, next, w, end);
                (preview, self.small.target.as_ref(), vec![rect], true)
            }
            _ => {
                // At most a sixteenth of the visible image per batch (see
                // `BatchSizer::rows_capped`), counted in pixels: the strips
                // a pan exposes are narrow and tall. The margin does not
                // change how the visible image comes in.
                let cap = job.key.view().area() / u64::from(BatchSizer::MIN_BATCHES_PER_IMAGE);
                let budget = self.sizer.pixels().min(cap);
                // Until the image is shown, a batch ends with its last
                // pixels in view: the canvas shows it as soon as it can.
                let rects = job.work.next_rects(budget, MAX_RECTS_PER_BATCH, !job.shown);
                if rects.is_empty() {
                    return F32Step::Finished;
                }
                (&job.params, self.full.target.as_ref(), rects, false)
            }
        };
        let Some(target) = target else {
            return F32Step::Waiting;
        };
        let image_size = params.map.size;
        let count = rects.len();
        let mut area = 0;
        // The whole batch is timed, from its first rectangle's first pass to
        // its last one's last pass (timestamps carry across submissions):
        // during a drag the first is often a thin strip, mostly overhead.
        let writes = self.timer.as_mut().and_then(GpuTimer::frame_writes);
        let timed = writes.is_some();
        let mut last_encoder = None;
        for (i, rect) in rects.into_iter().enumerate() {
            let first = writes.as_ref().filter(|_| i == 0).map(|w| w.first.clone());
            let last = writes
                .as_ref()
                .filter(|_| i + 1 == count)
                .map(|w| w.last.clone());
            let band = Band {
                rows: rect.rows(),
                cols: Some(rect.cols()),
                origin: [0, 0],
            };
            // One rectangle per submission: each pass writes its uniforms.
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("canvas batch"),
            });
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
            // Only the new pixels, and the ones next to them for distance
            // shading's seam: the rest are colored already.
            let around = rect.grown(image_size);
            color.encode_rect(
                device,
                queue,
                &mut encoder,
                color_target(target),
                image_size,
                [around.rows(), around.cols()],
                &doc.colors,
                frame,
                last,
            );
            area += rect.area();
            if i + 1 == count {
                last_encoder = Some(encoder);
            } else {
                queue.submit([encoder.finish()]);
            }
        }
        // The last submission resolves the timestamps.
        if let Some(mut encoder) = last_encoder {
            if let Some(timer) = self.timer.as_mut().filter(|_| timed) {
                timer.resolve(&mut encoder);
            }
            queue.submit([encoder.finish()]);
        }
        let sent = Instant::now();
        if let Some(timer) = self.timer.as_mut().filter(|_| timed) {
            timer.after_submit();
            self.timed_batch = Some((sent, area, self.frame_no));
        }
        job.idle.store(false, Ordering::Release);
        let flag = Arc::clone(&job.idle);
        queue.on_submitted_work_done(move || flag.store(true, Ordering::Release));
        job.batch = Some((sent, area, self.frame_no));
        if !preview {
            self.pixels_iterated += area;
        }
        if !job.shown {
            let visible = job.key.view().area().max(1);
            self.progress = Some(if preview {
                0.0
            } else {
                1.0 - job.work.visible_left() as f32 / visible as f32
            });
        }
        F32Step::Drew(preview)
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
        if only.is_some() {
            self.timed_batch = None;
        }
        self.full_recolors += 1;
        self.color.encode_rows(
            device,
            queue,
            &mut encoder,
            color_target(target),
            size,
            0..size[1],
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
        let size = match (&self.f32_job, &self.deep) {
            (Some(job), _) => job.preview.as_ref().map(|(p, _)| p.map.size),
            (None, Some(job)) => job.preview_size(),
            (None, None) => None,
        };
        let (Some(size), Some(target)) = (size, self.small.target.as_ref()) else {
            return;
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("preview recolor"),
        });
        self.preview_color.encode_rows(
            device,
            queue,
            &mut encoder,
            color_target(target),
            size,
            0..size[1],
            &doc.colors,
            frame,
            None,
        );
        queue.submit([encoder.finish()]);
    }

    /// Where the image the canvas last showed whole sits in the target.
    fn shown_origin(&self) -> [u32; 2] {
        let m = self.last_iterate.as_ref().map_or(0, |k| k.margin);
        [m, m]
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
        let pixels = ff_render::read_output_rgba_at(
            &self.render_state.device,
            &self.render_state.queue,
            target,
            self.shown_origin(),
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
        let job = self.thumbnailer.request_at(
            &self.render_state.device,
            &self.render_state.queue,
            target,
            self.shown_origin(),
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
        self.iterate.dispatch_count() + self.perturb.dispatch_count()
    }

    /// Pixels the canvas shows that are not computed yet, not counting
    /// batches already sent to the GPU.
    pub fn visible_pixels_left(&self) -> u64 {
        let f32_left = self.f32_job.as_ref().map_or(0, |j| match j.stage {
            F32Stage::Preview(_) => j.key.view().area(),
            F32Stage::Full => j.work.visible_left(),
        });
        // Deep images keep their correction rounds apart from the pixels
        // never computed.
        let deep_left = self.deep.as_ref().map_or(0, |j| j.work.visible_left());
        f32_left + deep_left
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
    /// Step mode: a rule shown one iteration at a time.
    pub step: StepState,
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
    /// The margin rendered around the canvas.
    pub overscan: Overscan,
    /// Where a zoom-box drag started.
    drag_start: Option<Pos2>,
    /// The part of a pixel panned but not applied yet: pans move the view by
    /// whole pixels, so the image on screen can be moved instead of redone.
    pan_carry: [f64; 2],
    /// The Rules panel edits the IFS on the canvas: the map whose copy has
    /// handles (in Step mode's copies view).
    pub rule_handles: Option<usize>,
    /// A handle being dragged.
    handle_drag: Option<HandleDrag>,
}

/// What a handle on an IFS map's copy does when dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    /// Inside the copy: move it.
    Move,
    /// A corner (its position at the start): turn and resize the copy.
    Corner([f64; 2]),
    /// A side's middle: stretch the copy across it.
    Side(ff_core::ifs::Side),
}

/// A handle drag under way.
#[derive(Clone, Copy, Debug)]
struct HandleDrag {
    map: usize,
    grip: Grip,
    /// The map as it was when the drag started.
    start: ff_core::ifs::IfsMap,
    /// Where the drag started, in the plane.
    from: [f64; 2],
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
    /// A handle changed an IFS map: which, its new numbers, and whether
    /// the drag ended.
    pub handle_edit: Option<(usize, ff_core::ifs::IfsMap, bool)>,
    /// A click picked this IFS map for the handles.
    pub select_map: Option<usize>,
}

/// Most orbit points traced.
const ORBIT_POINTS: usize = 2000;

/// Pans `frame` by `(dx, dy)` pixels plus what `carry` held over, in
/// whole pixels; the rest is held over for the next pan.
fn pan_whole(frame: &mut LocalFrame, carry: &mut [f64; 2], dx: f64, dy: f64) {
    let total = [carry[0] + dx, carry[1] + dy];
    let whole = total.map(f64::round);
    *carry = [total[0] - whole[0], total[1] - whole[1]];
    if whole != [0.0, 0.0] {
        frame.pan(whole[0], whole[1]);
    }
}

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
    let mut step_click = None;

    let input = !state.locked;
    // The Rules panel's handles on an IFS's copies come before the tool.
    let (handle_edit, select_map) = if input {
        rule_handles(ui, &response, doc, &frame, state, &to_px, &from_px)
    } else {
        (None, None)
    };
    let handling = state.handle_drag.is_some() || handle_edit.is_some();

    // Right and middle drags always pan; a left drag does what the tool says
    // (the Probe tool's clicks pin the probe, and its drags pan).
    let left_pans = matches!(state.tool, Tool::Pan | Tool::Probe) && !handling;
    let pan_drag = input
        && (response.dragged_by(PointerButton::Secondary)
            || response.dragged_by(PointerButton::Middle)
            || (left_pans && response.dragged_by(PointerButton::Primary)));
    if pan_drag {
        let d = response.drag_delta() * ppp;
        pan_whole(
            &mut frame,
            &mut state.pan_carry,
            f64::from(d.x),
            f64::from(d.y),
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if input && state.tool == Tool::Box && !handling {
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
                        let (dx, dy) = (f64::from(dx * ppp), f64::from(dy * ppp));
                        pan_whole(&mut frame, &mut state.pan_carry, dx, dy);
                    }
                    ScrollAction::Ignore => {}
                }
            }
        }
        if pinch != 1.0 {
            frame.zoom_at(px, py, f64::from(pinch));
        }
        if select_map.is_some() {
            // The click picked a map for the handles.
        } else if state.step.takes_clicks() && response.clicked_by(PointerButton::Primary) {
            // Step mode's points view: a new start point for the chaos game.
            step_click = Some((px, py));
        } else if state.tool == Tool::Probe && response.clicked_by(PointerButton::Primary) {
            probe_click = Some((px, py));
        }
        // Step mode's clicks are its own: no zoom on a click or double click.
        let own = state.step.takes_clicks() || select_map.is_some();
        if state.tool == Tool::Click && !own && response.clicked_by(PointerButton::Primary) {
            let out = modifiers.alt || modifiers.ctrl;
            frame.zoom_at(px, py, if out { 1.0 / STEP_ZOOM } else { STEP_ZOOM });
        } else if !own && response.double_clicked_by(PointerButton::Primary) {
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
                // Whole pixels, so the image on screen moves instead of
                // starting over.
                let step = (0.1 * w.min(h)).round();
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
            // The margin is in physical pixels; the canvas may render fewer.
            let overscan = Overscan {
                margin: (state.overscan.margin as f32 * state.quality.scale()).round() as u32,
                ..state.overscan
            };
            let shown = step_prepare(ui, doc, renderer, size_px, overscan, state);
            for (texture, uv, [x0, y0, x1, y1]) in shown.layers {
                let r = Rect::from_min_max(from_px(x0, y0), from_px(x1, y1));
                painter.image(texture, r, uv, Color32::WHITE);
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
    step_points(&painter, doc, &frame, state, step_click, &from_px);
    paint_rule_handles(&painter, doc, &frame, state, &from_px);
    step_bar(ui, doc, rect, state);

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
        handle_edit,
        select_map,
    }
}

/// Grabbing distance of a handle, in points.
const HANDLE_REACH: f32 = 9.0;

/// The Rules panel's handles on the copies of an IFS's maps, in Step
/// mode's copies view: the selected map's copy gets a handle at each
/// corner (turn and resize) and each side's middle (stretch), and can be
/// dragged from inside (move); a click inside another copy selects it.
/// Returns an edit to a map, and a map picked by a click.
fn rule_handles(
    ui: &egui::Ui,
    response: &egui::Response,
    doc: &Document,
    frame: &LocalFrame,
    state: &mut CanvasState,
    to_px: &impl Fn(Pos2) -> (f64, f64),
    from_px: &impl Fn(f64, f64) -> Pos2,
) -> (Option<(usize, ff_core::ifs::IfsMap, bool)>, Option<usize>) {
    use ff_core::ifs::Side;
    let (Some(selected), Some((system, start))) = (state.rule_handles, state.step.copies_box())
    else {
        state.handle_drag = None;
        return (None, None);
    };
    let map = frame.map();
    let world = |p: Pos2| {
        let (x, y) = to_px(p);
        let z = doc.view.center + frame.point(x, y);
        [z.re, z.im]
    };
    let screen = |p: [f64; 2]| {
        crate::navigate::to_pixel(&map, Complex::new(p[0], p[1]) - doc.view.center)
            .map(|(x, y)| from_px(x, y))
    };
    let copies: Vec<_> = system.maps.iter().map(|m| m.apply_box(&start)).collect();
    let sides = [Side::Left, Side::Right, Side::Bottom, Side::Top];
    let mut edit = None;
    let mut select = None;
    // Start a drag on a handle, or inside a copy.
    if response.drag_started_by(egui::PointerButton::Primary) {
        if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
            let near = |q: Option<Pos2>| q.is_some_and(|q| q.distance(p) <= HANDLE_REACH);
            let grip = copies.get(selected).and_then(|c| {
                c.corners()
                    .into_iter()
                    .find(|k| near(screen(*k)))
                    .map(Grip::Corner)
                    .or_else(|| {
                        sides
                            .into_iter()
                            .find(|s| near(screen(c.side_middle(*s))))
                            .map(Grip::Side)
                    })
            });
            let at = world(p);
            let target = match grip {
                Some(g) => Some((selected, g)),
                None => {
                    // Inside: the selected copy first, then the last drawn.
                    let inside = |i: usize| copies[i].contains(at, 0.0);
                    (selected < copies.len() && inside(selected))
                        .then_some(selected)
                        .or_else(|| (0..copies.len()).rev().find(|&i| inside(i)))
                        .map(|i| (i, Grip::Move))
                }
            };
            if let Some((i, grip)) = target {
                state.handle_drag = Some(HandleDrag {
                    map: i,
                    grip,
                    start: system.maps[i],
                    from: at,
                });
                if i != selected {
                    select = Some(i);
                }
            }
        }
    }
    if let Some(d) = state.handle_drag {
        let done = !response.dragged_by(egui::PointerButton::Primary);
        if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
            let to = world(p);
            let new = match d.grip {
                Grip::Move => d.start.moved([to[0] - d.from[0], to[1] - d.from[1]]),
                Grip::Corner(corner) => d.start.turned(&start, corner, to),
                Grip::Side(side) => d.start.stretched(&start, side, to),
            };
            edit = Some((d.map, new, done));
        }
        if done {
            state.handle_drag = None;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if response.clicked_by(egui::PointerButton::Primary) {
        if let Some(p) = response.interact_pointer_pos() {
            let at = world(p);
            select = (0..copies.len())
                .rev()
                .find(|&i| copies[i].contains(at, 0.0));
        }
    }
    // The cursor over the selected copy's handles (drawn after the picture,
    // by `paint_rule_handles`).
    if let Some(c) = copies.get(selected) {
        if let Some(h) = response.hover_pos() {
            let near = |q: Option<Pos2>| q.is_some_and(|q| q.distance(h) <= HANDLE_REACH);
            let at = world(h);
            if c.corners().into_iter().any(|k| near(screen(k))) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Alias);
            } else if sides.into_iter().any(|s| near(screen(c.side_middle(s)))) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            } else if c.contains(at, 0.0) && state.handle_drag.is_none() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            }
        }
    }
    (edit, select)
}

/// The selected copy's outline and handles, over the picture.
fn paint_rule_handles(
    painter: &egui::Painter,
    doc: &Document,
    frame: &LocalFrame,
    state: &CanvasState,
    from_px: &impl Fn(f64, f64) -> Pos2,
) {
    use ff_core::ifs::Side;
    let (Some(selected), Some((system, start))) = (state.rule_handles, state.step.copies_box())
    else {
        return;
    };
    let Some(c) = system.maps.get(selected).map(|m| m.apply_box(&start)) else {
        return;
    };
    let map = frame.map();
    let screen = |p: [f64; 2]| {
        crate::navigate::to_pixel(&map, Complex::new(p[0], p[1]) - doc.view.center)
            .map(|(x, y)| from_px(x, y))
    };
    // White on a dark edge stands out on any palette's colors.
    let accent = Color32::WHITE;
    let pts: Vec<Pos2> = c.corners().iter().filter_map(|k| screen(*k)).collect();
    if pts.len() != 4 {
        return;
    }
    let shadow = Color32::from_black_alpha(160);
    painter.add(egui::Shape::closed_line(
        pts.clone(),
        Stroke::new(4.0, shadow),
    ));
    painter.add(egui::Shape::closed_line(
        pts.clone(),
        Stroke::new(2.0, accent),
    ));
    for q in &pts {
        let r = Rect::from_center_size(*q, egui::vec2(9.0, 9.0));
        painter.rect_filled(r.expand(1.0), 2.0, shadow);
        painter.rect_filled(r, 1.0, accent);
    }
    for side in [Side::Left, Side::Right, Side::Bottom, Side::Top] {
        if let Some(q) = screen(c.side_middle(side)) {
            painter.circle_filled(q, 6.0, shadow);
            painter.circle_filled(q, 4.5, accent);
        }
    }
}

/// Step mode's part of a frame: it plays on once the step shown is drawn,
/// puts its step into `doc` and its scene into the renderer, and hears
/// when a trace has finished.
fn step_prepare(
    ui: &egui::Ui,
    doc: &mut Document,
    renderer: &mut CanvasRenderer,
    size_px: [u32; 2],
    overscan: Overscan,
    state: &mut CanvasState,
) -> Frame {
    let now = state.now.unwrap_or_else(Instant::now);
    let dt = ui.input(|i| i.stable_dt);
    let step = &mut state.step;
    let animating = !state.locked && step.update(doc, dt, !renderer.busy(), now);
    let shown = renderer.prepare_with(doc, size_px, overscan, ui.ctx(), step.scene());
    if step.tracing() && !renderer.busy() {
        step.drawn();
    }
    if animating {
        ui.ctx().request_repaint();
    }
    shown
}

/// Step mode's points view on the canvas: a click drops a new start
/// point, and the newest move is marked with an arrow from where it was
/// (the points themselves are in the step's scene).
fn step_points(
    painter: &egui::Painter,
    doc: &Document,
    frame: &LocalFrame,
    state: &mut CanvasState,
    click: Option<(f64, f64)>,
    from_px: &impl Fn(f64, f64) -> Pos2,
) {
    if let Some((x, y)) = click {
        let at = doc.view.center + frame.point(x, y);
        let now = state.now.unwrap_or_else(Instant::now);
        state.step.set_start([at.re, at.im], now);
    }
    let Some(crate::step::Move { before, at, start }) = state.step.newest_move() else {
        return;
    };
    let map = frame.map();
    let screen = |p: [f64; 2]| {
        crate::navigate::to_pixel(&map, Complex::new(p[0], p[1]) - doc.view.center)
            .map(|(x, y)| from_px(x, y))
    };
    let white = Color32::from_white_alpha(220);
    if let Some(s) = screen(start) {
        painter.circle_stroke(s, 5.0, Stroke::new(1.5, white));
    }
    if let (Some(a), Some(b)) = (before.and_then(screen), screen(at)) {
        let d = b - a;
        if d.length() > 6.0 {
            // Stop short of the point so it stays visible.
            let tip = b - d.normalized() * 4.0;
            painter.arrow(a, tip - a, Stroke::new(1.5, white));
        }
    }
    if let Some(b) = screen(at) {
        painter.circle_stroke(b, 3.0, Stroke::new(1.0, white));
    }
}

/// The Step bar over the canvas, while Step mode is open.
fn step_bar(ui: &egui::Ui, doc: &mut Document, rect: Rect, state: &mut CanvasState) {
    use crate::actions::{info, keys_text, Action};
    if !state.step.is_open() || state.locked {
        return;
    }
    let now = state.now.unwrap_or_else(Instant::now);
    let ctx = ui.ctx().clone();
    let keys = [
        Action::ProbeBack,
        Action::ProbePlay,
        Action::ProbeForward,
        Action::StepMode,
    ]
    .map(|a| keys_text(&ctx, info(a)));
    if state.step.bar_ui(
        &ctx,
        rect,
        doc,
        [&keys[0], &keys[1], &keys[2], &keys[3]],
        now,
    ) {
        state.step.close(doc);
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
                    cols: None,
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
    fn a_timer_reading_of_no_use_falls_back_to_the_frames() {
        let start = BatchSizer::default().pixels();
        let sized = |ms: Option<f64>, frames: Learned| {
            let mut sizer = BatchSizer::default();
            size_from_timer(&mut sizer, start, ms, frames);
            sizer.pixels()
        };
        // A usable reading sizes the batch: 1 ms is well within the budget.
        assert!(sized(Some(1.0), Learned::Took(40.0)) > start);
        // Zero, not a number, or lost: the frames say what they saw. Seen
        // finished 40 ms after it was sent, the batch was too big.
        for ms in [Some(0.0), Some(f64::NAN), Some(f64::INFINITY), None] {
            assert!(sized(ms, Learned::Took(40.0)) < start, "{ms:?}");
            // Seen finished at the very next frame, it kept up.
            assert_eq!(sized(ms, Learned::Grow), start + start / 2, "{ms:?}");
        }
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
