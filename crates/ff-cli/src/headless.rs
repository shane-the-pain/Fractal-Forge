// SPDX-License-Identifier: GPL-3.0-or-later

//! Rendering without a window.

use std::sync::Arc;
use std::time::Instant;

use ff_color::{ColorFrame, ColorPass, ColorSettings, Palette};
use ff_core::bigfix::{self, frac_limbs_for, BigComplex};
use ff_core::deep::{DeepSettings, PerturbOptions};
use ff_core::ir::{FrameConsts, Program, ProgramParams};
use ff_core::{FeComplex, Location, PixelMap, PixelRecord, PrecisionMode, View, DEFAULT_MAX_ITER};
use ff_formats::save::{self, SaveState};
use ff_formats::DrawnFractal;
use ff_formula::builtins::{self, BuiltinType};
use ff_render::{
    preview_size, read_output_rgba, read_records, BackendChoice, Band, BatchSizer, CodegenError,
    DeepOutcome, FormulaParams, FormulaPass, GeometryPass, GpuContext, GpuError, GpuTimer,
    PerturbParams, PerturbPass, RenderTarget, Scene,
};
use image::RgbaImage;

/// What to iterate: a program and its parameters.
#[derive(Clone, Debug)]
pub struct Fractal {
    /// Type or formula name, for messages.
    pub title: String,
    /// The program; `fn1`..`fn4` are bound from `params.fns`.
    pub program: Arc<Program>,
    /// Parameters with the type's rules applied. `max_iter` is replaced by
    /// [`RenderRequest::max_iter`].
    pub params: ProgramParams,
    /// The built-in type, unless this is a formula.
    pub builtin: Option<&'static BuiltinType>,
    /// For a formula: the file it came from and its definition as written.
    pub formula: Option<(String, String)>,
}

/// The `.par` entry an image was rendered from, for writing it back.
#[derive(Clone, Debug)]
pub struct ParOrigin {
    /// The entry as written.
    pub entry: ff_formats::ParEntry,
    /// The image the entry gives before any command-line changes.
    pub loaded: SaveState,
}

impl Fractal {
    /// A built-in type with `params` (the type's rules are applied here).
    pub fn builtin_with(t: &'static BuiltinType, params: &ProgramParams) -> Self {
        let params = t.effective_params(params);
        Self {
            title: t.name.to_string(),
            program: t.program(&params.fns),
            params,
            builtin: Some(t),
            formula: None,
        }
    }

    /// A built-in type with its default parameters.
    pub fn builtin(name: &str) -> Option<Self> {
        let t = builtins::find(name)?;
        Some(Self::builtin_with(t, &t.default_params()))
    }

    /// The Mandelbrot set.
    pub fn mandel() -> Self {
        Self::builtin("mandel").expect("mandel is built in")
    }
}

/// One image to render.
#[derive(Clone, Debug)]
pub struct RenderRequest {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// What to iterate.
    pub fractal: Fractal,
    /// Where to look.
    pub location: Location,
    /// The centre as decimal text when it has more digits than `location`
    /// holds (deep zooms from `.par` files or the command line).
    pub center_text: Option<[String; 2]>,
    /// Arithmetic to iterate with; `None` picks it from the depth.
    pub precision: Option<PrecisionMode>,
    /// Iteration limit; `None` scales [`DEFAULT_MAX_ITER`] with depth like the GUI.
    pub max_iter: Option<u32>,
    /// Color pass settings.
    pub colors: ColorSettings,
    /// The palette.
    pub palette: Palette,
    /// For L-systems, IFS and attractors: what to draw (`fractal` is then
    /// unused).
    pub drawn: Option<DrawnFractal>,
}

impl RenderRequest {
    /// The Mandelbrot set at Fractint's default view, `width × height`.
    pub fn default_view(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            fractal: Fractal::mandel(),
            location: Location::from_view(View::MANDELBROT_DEFAULT),
            center_text: None,
            precision: None,
            max_iter: None,
            colors: ColorSettings::default(),
            palette: Palette::default(),
            drawn: None,
        }
    }

    /// A drawn fractal with Fractal Forge's defaults: framed to fit, density
    /// on the default gradient, or Fractint's palette for lines and per-map
    /// colors.
    pub fn drawn(drawn: DrawnFractal, width: u32, height: u32) -> Self {
        let indexed = drawn.drawn.indexed(drawn.params);
        let mut fractal = Fractal::mandel();
        fractal.title = drawn.drawn.title();
        Self {
            width,
            height,
            fractal,
            location: ff_core::drawn::location_for(drawn.drawn.frame(drawn.params)),
            center_text: None,
            precision: None,
            max_iter: Some(ff_formats::resolve::FRACTINT_MAX_ITER),
            colors: ColorSettings::drawn(indexed),
            palette: if indexed {
                Palette::vga()
            } else {
                Palette::default()
            },
            drawn: Some(drawn),
        }
    }

    /// A `.par` entry as Fractint shows it: classic coloring with the entry's
    /// `inside=`, `outside=`, `proximity=` and `cyclerange=`, and its palette
    /// (Fractint's VGA palette when it names none).
    pub fn from_resolved(r: ff_formats::Resolved, width: u32, height: u32) -> Self {
        let c = &r.coloring;
        let mut colors =
            ColorSettings::classic(c.inside.unwrap_or_default(), c.outside.unwrap_or_default());
        if let Some(p) = c.proximity {
            colors.proximity = p as f32;
        }
        if let Some(range) = c.cycle_range {
            colors.cycle_range = range;
        }
        if let Some(d) = &r.drawn {
            // Drawn types have no inside or outside; the background is
            // color 0, as in Fractint.
            let mut req = Self::drawn(d.clone(), width, height);
            req.location = r.location;
            req.center_text = r.center_text.clone();
            req.max_iter = Some(r.params.max_iter);
            req.fractal.title = r.title.clone();
            if let Some(p) = c.palette.clone() {
                req.palette = Palette::new(p);
            }
            if let Some(range) = c.cycle_range {
                req.colors.cycle_range = range;
            }
            return req;
        }
        let palette = c.palette.clone().map_or_else(Palette::vga, Palette::new);
        Self {
            width,
            height,
            max_iter: Some(r.params.max_iter),
            location: r.location,
            center_text: r.center_text,
            precision: None,
            fractal: Fractal {
                title: r.title,
                program: r.program,
                params: r.params,
                builtin: r.builtin,
                formula: r.builtin.is_none().then(|| {
                    (
                        r.formula_file.unwrap_or_default(),
                        r.formula_source.unwrap_or_default(),
                    )
                }),
            },
            colors,
            palette,
            drawn: None,
        }
    }

    /// The image in the terms a `.par` entry can say.
    pub fn save_state(&self) -> SaveState {
        if let Some(d) = &self.drawn {
            let mut params = [0.0; 10];
            params[..4].copy_from_slice(&d.params);
            return SaveState {
                fractal_type: d.drawn.type_name().to_string(),
                formula_name: None,
                formula_file: None,
                functions: Vec::new(),
                params,
                location: self.location,
                center_text: self.center_text.clone(),
                max_iter: self.max_iter(),
                bailout: self.fractal.params.bailout,
                bailout_test: self.fractal.params.bailout_test,
                inside: self.colors.inside,
                outside: self.colors.outside,
                proximity: self
                    .colors
                    .proximity
                    .to_string()
                    .parse()
                    .unwrap_or(save::DEFAULT_PROXIMITY),
                cycle_range: self.colors.cycle_range,
                colors: Some(ff_formats::colors::encode_inline(
                    self.palette.resized(256).colors(),
                )),
                file_args: d.file_args(),
            };
        }
        let f = &self.fractal;
        let (fractal_type, formula_name, formula_file) = match f.builtin {
            Some(t) => (t.name.to_string(), None, None),
            None => (
                "formula".to_string(),
                Some(f.program.name.clone()),
                f.formula
                    .as_ref()
                    .map(|(file, _)| file.clone())
                    .filter(|file| file.to_ascii_lowercase().ends_with(".frm")),
            ),
        };
        let fn_count = f.builtin.map_or(usize::from(f.program.fn_slots), |t| t.fns);
        SaveState {
            fractal_type,
            formula_name,
            formula_file,
            functions: save::function_names(&f.params, fn_count),
            params: save::params_array(&f.params),
            location: self.location,
            center_text: self.center_text.clone(),
            max_iter: self.max_iter(),
            bailout: f.params.bailout,
            bailout_test: f.params.bailout_test,
            inside: self.colors.inside,
            outside: self.colors.outside,
            proximity: self
                .colors
                .proximity
                .to_string()
                .parse()
                .unwrap_or(save::DEFAULT_PROXIMITY),
            cycle_range: self.colors.cycle_range,
            colors: Some(ff_formats::colors::encode_inline(
                self.palette.resized(256).colors(),
            )),
            file_args: Vec::new(),
        }
    }

    /// The `.par` text for this image, as PNG files carry it: the entry it
    /// came from with any changes applied (or a new entry named `name`),
    /// followed by the formula it uses as an `frm:` definition.
    pub fn par_text(&self, origin: Option<&ParOrigin>, name: &str) -> String {
        let now = self.save_state();
        let entry = match origin {
            Some(o) => {
                let view = o.entry.view().updated(&o.loaded, &now);
                save::entry_for(&o.entry.name, &o.entry.comments, &view)
            }
            None => save::entry_for(name, &[], &now.to_view()),
        };
        let definition = match &self.drawn {
            Some(d) => save::Definition::for_drawn(&d.drawn),
            None => self
                .fractal
                .formula
                .as_ref()
                .filter(|(_, d)| !d.trim().is_empty())
                .map(|(_, d)| save::Definition::formula(&self.fractal.program.name, d)),
        };
        save::entry_text(&entry, definition.as_ref())
    }

    /// The effective iteration limit.
    pub fn max_iter(&self) -> u32 {
        self.max_iter
            .unwrap_or_else(|| self.location.view().auto_max_iter(DEFAULT_MAX_ITER))
    }

    /// Iterate pass parameters.
    pub fn formula_params(&self) -> FormulaParams {
        let size = [self.width, self.height];
        let mut program = self.fractal.params.clone();
        program.max_iter = self.max_iter();
        self.colors.apply_tracks(&mut program);
        let (magxmag, rotskew) = self.location.mag_terms();
        let map = self.location.pixel_map(size);
        FormulaParams {
            program,
            frame: FrameConsts {
                size,
                center: self.location.view().center,
                magxmag,
                rotskew,
                pixel_step: map.pixel_step(),
            },
            map,
        }
    }
}

/// What a deep-zoom render needs (see [`RenderRequest::deep_plan`]).
#[derive(Clone, Debug)]
pub struct DeepPlan {
    /// The formula and its settings.
    pub settings: DeepSettings,
    /// The image centre at full precision.
    pub center: BigComplex,
    /// Pixel steps.
    pub map: PixelMap,
    /// Delta arithmetic.
    pub mode: PrecisionMode,
    /// Smooth colouring degree, if smooth.
    pub smooth_degree: Option<f64>,
}

impl DeepPlan {
    /// The perturbation pass parameters (reference at the centre).
    pub fn params(&self, options: PerturbOptions) -> PerturbParams {
        PerturbParams {
            settings: self.settings,
            map: self.map,
            offset: FeComplex::ZERO,
            smooth_degree: self.smooth_degree,
            options,
            floatexp: self.mode == PrecisionMode::PerturbationFloatExp,
        }
    }
}

impl RenderRequest {
    /// The arithmetic this image is iterated with.
    pub fn precision(&self) -> PrecisionMode {
        self.precision.unwrap_or_else(|| {
            PrecisionMode::for_map(&self.location.pixel_map([self.width, self.height]))
        })
    }

    /// The centre at full precision, with enough fraction limbs for the
    /// pixel size and for every digit of the centre as written.
    pub fn deep_center(&self) -> Result<BigComplex, String> {
        let map = self.location.pixel_map([self.width, self.height]);
        let mut frac = frac_limbs_for(map.pixel_step());
        if let Some([x, y]) = &self.center_text {
            frac = frac
                .max(bigfix::frac_limbs_for_text(x))
                .max(bigfix::frac_limbs_for_text(y));
            BigComplex::parse(x, y, frac).ok_or_else(|| format!("`{x}/{y}` is not a centre"))
        } else {
            Ok(BigComplex::from_complex(map.center, frac))
        }
    }

    /// How to render this image by perturbation, or `None` when `f32` is
    /// enough. An error says why a view that needs perturbation cannot have
    /// it (the image is then rendered in `f32`, losing detail).
    pub fn deep_plan(&self) -> Result<Option<DeepPlan>, String> {
        let mode = self.precision();
        if matches!(mode, PrecisionMode::F32 | PrecisionMode::CpuBignum) {
            return Ok(None);
        }
        let name = self.fractal.builtin.map_or("formula", |t| t.name);
        let params = self.formula_params();
        let pp = PerturbParams::for_type(
            name,
            &params.program,
            params.map,
            mode == PrecisionMode::PerturbationFloatExp,
        )?;
        Ok(Some(DeepPlan {
            settings: pp.settings,
            center: self.deep_center()?,
            map: pp.map,
            mode,
            smooth_degree: pp.smooth_degree,
        }))
    }
}

/// Glitch-correction rounds allowed per deep image by default.
pub const MAX_CORRECTIONS: u32 = 16;

/// Summary statistics in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    /// Fastest sample.
    pub min: f64,
    /// Median sample.
    pub median: f64,
    /// 95th percentile (nearest rank).
    pub p95: f64,
    /// Mean.
    pub mean: f64,
}

impl Stats {
    /// Statistics of `samples`; `None` if empty.
    pub fn of(samples: &[f64]) -> Option<Self> {
        if samples.is_empty() {
            return None;
        }
        let mut s = samples.to_vec();
        s.sort_by(f64::total_cmp);
        let rank = |q: f64| s[((q * s.len() as f64).ceil() as usize).clamp(1, s.len()) - 1];
        Some(Self {
            min: s[0],
            median: if s.len() % 2 == 1 {
                s[s.len() / 2]
            } else {
                (s[s.len() / 2 - 1] + s[s.len() / 2]) / 2.0
            },
            p95: rank(0.95),
            mean: s.iter().sum::<f64>() / s.len() as f64,
        })
    }
}

/// Benchmark outcome.
#[derive(Clone, Debug, PartialEq)]
pub struct BenchResult {
    /// "Adapter · Backend".
    pub adapter: String,
    /// Image size.
    pub size: [u32; 2],
    /// Iteration limit used.
    pub max_iter: u32,
    /// Timed frames (after warm-up).
    pub frames: usize,
    /// Submit-to-completion wall time per frame: iterate and color passes, no readback.
    pub wall_ms: Stats,
    /// GPU time from timestamp queries, when the adapter supports them.
    pub gpu_ms: Option<Stats>,
}

/// Color-cycling benchmark outcome: the color pass alone, re-run per frame.
#[derive(Clone, Debug, PartialEq)]
pub struct CycleBenchResult {
    /// "Adapter · Backend".
    pub adapter: String,
    /// Image size.
    pub size: [u32; 2],
    /// Timed frames.
    pub frames: usize,
    /// Iterate-pass dispatches while cycling (must be 0).
    pub iterate_dispatches: u64,
    /// Submit-to-completion wall time per cycled frame.
    pub wall_ms: Stats,
    /// GPU time of the color pass, when the adapter supports timestamps.
    pub gpu_ms: Option<Stats>,
}

/// The UI's frame budget (60 frames per second), in milliseconds.
pub const FRAME_BUDGET_MS: f64 = 16.0;

/// Progressive-render benchmark outcome (M5 target: UI frames stay under
/// 16 ms while rendering). The canvas gives the GPU one batch per frame: a
/// band of rows, sized by [`BatchSizer`] to about 8 ms, plus the color pass
/// over the image so far. This replays that loop headless, quarter-size
/// preview first, and times each batch from submit to done.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgressiveBenchResult {
    /// "Adapter · Backend".
    pub adapter: String,
    /// Image size.
    pub size: [u32; 2],
    /// Iteration limit.
    pub max_iter: u32,
    /// Timed renders after the first (the canvas keeps its batch sizes from
    /// one image to the next, so these are what zooming around feels like).
    pub runs: usize,
    /// Batches per render, preview included (the last run).
    pub frames: usize,
    /// Of them, preview batches.
    pub preview_frames: usize,
    /// Batch times over the timed runs.
    pub frame_ms: Stats,
    /// The slowest batch of the timed runs.
    pub max_ms: f64,
    /// Batches of the timed runs over [`FRAME_BUDGET_MS`].
    pub over_budget: usize,
    /// The slowest batch of the first render, which starts from a guess.
    pub first_render_max_ms: f64,
    /// Median time until the preview covers the canvas.
    pub preview_ms: f64,
    /// Median time until the full image is done.
    pub total_ms: f64,
}

/// Deep-zoom benchmark outcome (M4 target: 1e-100 at 1920×1080 with
/// 100,000 iterations in under 10 s).
#[derive(Clone, Debug, PartialEq)]
pub struct DeepBenchResult {
    /// "Adapter · Backend".
    pub adapter: String,
    /// Image size.
    pub size: [u32; 2],
    /// Iteration limit used.
    pub max_iter: u32,
    /// `log10` of the magnification.
    pub depth: f64,
    /// Delta arithmetic.
    pub mode: PrecisionMode,
    /// Timed runs.
    pub runs: usize,
    /// Whole image (reference orbits, iteration, colors), per run.
    pub total_ms: Stats,
    /// Reference orbits and approximation tables, per run.
    pub reference_ms: Stats,
    /// The last run's details.
    pub last: DeepOutcome,
}

/// The iterate and color passes on a headless device.
#[derive(Debug)]
pub struct HeadlessRenderer {
    ctx: GpuContext,
    iterate: FormulaPass,
    perturb: PerturbPass,
    color: ColorPass,
    geometry: Option<GeometryPass>,
    palette: Option<Palette>,
    timer: Option<GpuTimer>,
    /// How the last deep-zoom image went.
    pub last_deep: Option<DeepOutcome>,
    /// Refinements for deep zoom (tests switch them off).
    pub perturb_options: PerturbOptions,
    /// Glitch-correction rounds allowed per deep image.
    pub max_corrections: u32,
    /// Points, orbits, rows or segments per batch for drawn fractals: small
    /// enough that no single dispatch runs long enough to trip a GPU
    /// watchdog. Point sampling depends on it (each batch reseeds).
    pub drawn_batch_units: u64,
    /// The target movie frames render into, kept between frames.
    frame_target: Option<([u32; 2], RenderTarget)>,
}

/// [`HeadlessRenderer::drawn_batch_units`] by default.
pub const DRAWN_BATCH_UNITS: u64 = 1 << 22;

impl HeadlessRenderer {
    /// Creates a device on `backend` and the passes.
    pub fn new(backend: BackendChoice) -> Result<Self, GpuError> {
        let ctx = GpuContext::new_headless(backend)?;
        let iterate = FormulaPass::new(&ctx.device);
        let perturb = PerturbPass::new(&ctx.device);
        let palette = Palette::default();
        let color = ColorPass::new(&ctx.device, &ctx.queue, &palette);
        let timer = GpuTimer::new(&ctx.device, &ctx.queue);
        Ok(Self {
            ctx,
            iterate,
            perturb,
            color,
            geometry: None,
            palette: Some(palette),
            timer,
            last_deep: None,
            perturb_options: PerturbOptions::default(),
            max_corrections: MAX_CORRECTIONS,
            drawn_batch_units: DRAWN_BATCH_UNITS,
            frame_target: None,
        })
    }

    fn use_palette(&mut self, palette: &Palette) {
        if self.palette.as_ref() != Some(palette) {
            self.color.set_palette(&self.ctx.queue, palette);
            self.palette = Some(palette.clone());
        }
    }

    /// The device context.
    pub fn context(&self) -> &GpuContext {
        &self.ctx
    }

    /// "Adapter · Backend".
    pub fn adapter_summary(&self) -> String {
        self.ctx.summary()
    }

    /// Draws an L-system, IFS or attractor into `target` and colors it.
    fn draw(&mut self, target: &RenderTarget, req: &RenderRequest, d: &DrawnFractal) {
        let (scene, truncated) = Scene::for_drawn(&d.drawn, d.params, req.max_iter());
        if truncated {
            log::warn!(
                "{}: the drawing was cut short at {} segments",
                d.drawn.title(),
                ff_core::drawn::MAX_SEGMENTS
            );
        }
        self.draw_scene(target, req, &scene);
    }

    /// Draws `scene` (lines, points) where `req` looks, and colors it.
    fn draw_scene(&mut self, target: &RenderTarget, req: &RenderRequest, scene: &Scene) {
        self.use_palette(&req.palette);
        let units = self.drawn_batch_units.max(1);
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let geometry = self
            .geometry
            .get_or_insert_with(|| GeometryPass::new(device));
        let map = req.location.pixel_map([req.width, req.height]);
        let mut job = geometry.start(device, queue, target, &map, scene);
        loop {
            let mut encoder = device.create_command_encoder(&wgpu_encoder_desc());
            job.encode_batch(geometry, queue, &mut encoder, Some(units));
            let done = job.is_done();
            if done {
                self.color.encode(
                    device,
                    queue,
                    &mut encoder,
                    target.records(),
                    target.output_view(),
                    target.generation(),
                    map.size,
                    &req.colors,
                    &ColorFrame::DRAWN,
                    None,
                );
            }
            // Each batch has its own parameters, so each is its own submit.
            queue.submit([encoder.finish()]);
            if done {
                break;
            }
        }
    }

    fn encode_and_submit(
        &mut self,
        target: &RenderTarget,
        req: &RenderRequest,
        timed: bool,
    ) -> Result<(), CodegenError> {
        if let Some(d) = &req.drawn {
            self.draw(target, req, d);
            return Ok(());
        }
        self.use_palette(&req.palette);
        let params = req.formula_params();
        let deep = match req.deep_plan() {
            Ok(plan) => plan,
            Err(reason) => {
                log::warn!("{reason}; iterating in f32, which loses detail at this depth");
                None
            }
        };
        if let Some(plan) = &deep {
            let outcome = self.perturb.render(
                &self.ctx.device,
                &self.ctx.queue,
                target,
                &plan.center,
                &plan.params(self.perturb_options),
                self.max_corrections,
            )?;
            if outcome.glitched_left > 0 {
                log::warn!("{} pixels still glitched", outcome.glitched_left);
            }
            self.last_deep = Some(outcome);
        }
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let mut encoder = device.create_command_encoder(&wgpu_encoder_desc());
        let writes = if timed {
            self.timer.as_mut().and_then(GpuTimer::frame_writes)
        } else {
            None
        };
        let (first, last) = match writes {
            Some(w) if deep.is_some() => (None, Some(w.only)),
            Some(w) => (Some(w.first), Some(w.last)),
            None => (None, None),
        };
        if deep.is_none() {
            let shader = self
                .iterate
                .shader(device, &req.fractal.program, &params.program)?;
            self.iterate
                .encode(device, queue, &mut encoder, target, &shader, &params, first);
        }
        self.color.encode(
            device,
            queue,
            &mut encoder,
            target.records(),
            target.output_view(),
            target.generation(),
            params.map.size,
            &req.colors,
            &ColorFrame::for_params(&params.program),
            last,
        );
        if let Some(timer) = self.timer.as_mut() {
            timer.resolve(&mut encoder);
        }
        queue.submit([encoder.finish()]);
        if let Some(timer) = self.timer.as_mut() {
            timer.after_submit();
        }
        Ok(())
    }

    /// Renders Step mode's `scene` (an L-system generation with its ghost
    /// and age colors) where `req` looks, with its colors, and returns the
    /// image.
    pub fn render_scene(&mut self, req: &RenderRequest, scene: &Scene) -> RgbaImage {
        let target = RenderTarget::new(&self.ctx.device, req.width, req.height);
        self.draw_scene(&target, req, scene);
        self.read_image(&target, req)
    }

    /// Renders `req` and returns the image.
    pub fn render(&mut self, req: &RenderRequest) -> Result<RgbaImage, CodegenError> {
        let target = RenderTarget::new(&self.ctx.device, req.width, req.height);
        self.encode_and_submit(&target, req, false)?;
        Ok(self.read_image(&target, req))
    }

    fn read_image(&self, target: &RenderTarget, req: &RenderRequest) -> RgbaImage {
        let pixels = read_output_rgba(
            &self.ctx.device,
            &self.ctx.queue,
            target,
            req.width,
            req.height,
        );
        let mut img = RgbaImage::new(req.width, req.height);
        for (dst, src) in img.pixels_mut().zip(pixels) {
            *dst = image::Rgba(src.map(ff_color::to_u8));
        }
        img
    }

    /// Renders one frame of a movie into a target kept from frame to frame.
    /// With `recolor`, only the color pass runs, on the records the last
    /// frame left: color cycling at a location that has not moved.
    pub fn render_frame(
        &mut self,
        req: &RenderRequest,
        recolor: bool,
    ) -> Result<RgbaImage, CodegenError> {
        let size = [req.width, req.height];
        let (target, kept) = match self.frame_target.take() {
            Some((s, t)) if s == size => (t, true),
            _ => (
                RenderTarget::new(&self.ctx.device, req.width, req.height),
                false,
            ),
        };
        let drawn = if recolor && kept {
            self.recolor(&target, req);
            Ok(())
        } else {
            self.encode_and_submit(&target, req, false)
        };
        let result = drawn.map(|()| self.read_image(&target, req));
        self.frame_target = Some((size, target));
        result
    }

    /// Runs only the color pass over `target`'s records.
    fn recolor(&mut self, target: &RenderTarget, req: &RenderRequest) {
        self.use_palette(&req.palette);
        let frame = if req.drawn.is_some() {
            ColorFrame::DRAWN
        } else {
            ColorFrame::for_params(&req.formula_params().program)
        };
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let mut encoder = device.create_command_encoder(&wgpu_encoder_desc());
        self.color.encode(
            device,
            queue,
            &mut encoder,
            target.records(),
            target.output_view(),
            target.generation(),
            [req.width, req.height],
            &req.colors,
            &frame,
            None,
        );
        queue.submit([encoder.finish()]);
    }

    /// Runs the passes and returns the per-pixel records.
    pub fn render_records(
        &mut self,
        req: &RenderRequest,
    ) -> Result<Vec<PixelRecord>, CodegenError> {
        let target = RenderTarget::new(&self.ctx.device, req.width, req.height);
        self.encode_and_submit(&target, req, false)?;
        Ok(read_records(
            &self.ctx.device,
            &self.ctx.queue,
            &target,
            req.width,
            req.height,
        ))
    }

    /// Renders `req` `warmup + frames` times, timing the last `frames`.
    pub fn bench(
        &mut self,
        req: &RenderRequest,
        warmup: usize,
        frames: usize,
    ) -> Result<BenchResult, CodegenError> {
        let target = RenderTarget::new(&self.ctx.device, req.width, req.height);
        let mut wall = Vec::with_capacity(frames);
        let mut gpu = Vec::with_capacity(frames);
        for i in 0..warmup + frames {
            let start = Instant::now();
            self.encode_and_submit(&target, req, true)?;
            self.ctx.wait_idle();
            let elapsed = start.elapsed().as_secs_f64() * 1e3;
            let gpu_ms = self.timer.as_mut().and_then(GpuTimer::try_take_ms);
            if i >= warmup {
                wall.push(elapsed);
                gpu.extend(gpu_ms);
            }
        }
        Ok(BenchResult {
            adapter: self.adapter_summary(),
            size: [req.width, req.height],
            max_iter: req.max_iter(),
            frames,
            wall_ms: Stats::of(&wall).expect("at least one frame"),
            gpu_ms: Stats::of(&gpu),
        })
    }
}

impl HeadlessRenderer {
    /// Renders the deep image `req` `runs` times (the first run also compiles
    /// the shader, so it is left out when there are more), timing each whole
    /// image from reference orbit to colors.
    pub fn bench_deep(
        &mut self,
        req: &RenderRequest,
        runs: usize,
    ) -> Result<DeepBenchResult, String> {
        let plan = req
            .deep_plan()?
            .ok_or("this view is shallow enough for f32; zoom in or pass --precision")?;
        let target = RenderTarget::new(&self.ctx.device, req.width, req.height);
        let mut total = Vec::new();
        let mut reference = Vec::new();
        for i in 0..runs.max(1) + usize::from(runs > 1) {
            let start = Instant::now();
            self.encode_and_submit(&target, req, false)
                .map_err(|e| e.to_string())?;
            self.ctx.wait_idle();
            let ms = start.elapsed().as_secs_f64() * 1e3;
            if runs > 1 && i == 0 {
                continue;
            }
            total.push(ms);
            reference.extend(self.last_deep.as_ref().map(|d| d.reference_ms));
        }
        Ok(DeepBenchResult {
            adapter: self.adapter_summary(),
            size: [req.width, req.height],
            max_iter: plan.settings.max_iter,
            depth: req.location.view().mag.log10(),
            mode: plan.mode,
            runs: total.len(),
            total_ms: Stats::of(&total).expect("at least one run"),
            reference_ms: Stats::of(&reference).unwrap_or(Stats {
                min: 0.0,
                median: 0.0,
                p95: 0.0,
                mean: 0.0,
            }),
            last: self.last_deep.clone().unwrap_or_default(),
        })
    }

    /// Iterates `req` once, then re-runs only the color pass `warmup +
    /// frames` times while advancing the cycling position by `step` palette
    /// entries per frame, timing the last `frames`. This is what color cycling
    /// costs: the iterate pass must not run at all.
    pub fn bench_cycle(
        &mut self,
        req: &RenderRequest,
        warmup: usize,
        frames: usize,
        step: f32,
    ) -> Result<CycleBenchResult, CodegenError> {
        let target = RenderTarget::new(&self.ctx.device, req.width, req.height);
        self.encode_and_submit(&target, req, false)?;
        self.ctx.wait_idle();
        let dispatches_before = self.iterate.dispatch_count();
        let frame = ColorFrame::for_params(&req.formula_params().program);
        let mut colors = req.colors;
        let mut wall = Vec::with_capacity(frames);
        let mut gpu = Vec::with_capacity(frames);
        for i in 0..warmup + frames {
            colors.cycle += step;
            let start = Instant::now();
            let device = &self.ctx.device;
            let queue = &self.ctx.queue;
            let mut encoder = device.create_command_encoder(&wgpu_encoder_desc());
            let only = self
                .timer
                .as_mut()
                .and_then(GpuTimer::frame_writes)
                .map(|w| w.only);
            self.color.encode(
                device,
                queue,
                &mut encoder,
                target.records(),
                target.output_view(),
                target.generation(),
                [req.width, req.height],
                &colors,
                &frame,
                only,
            );
            if let Some(timer) = self.timer.as_mut() {
                timer.resolve(&mut encoder);
            }
            queue.submit([encoder.finish()]);
            if let Some(timer) = self.timer.as_mut() {
                timer.after_submit();
            }
            self.ctx.wait_idle();
            let elapsed = start.elapsed().as_secs_f64() * 1e3;
            let gpu_ms = self.timer.as_mut().and_then(GpuTimer::try_take_ms);
            if i >= warmup {
                wall.push(elapsed);
                gpu.extend(gpu_ms);
            }
        }
        Ok(CycleBenchResult {
            adapter: self.adapter_summary(),
            size: [req.width, req.height],
            frames,
            iterate_dispatches: self.iterate.dispatch_count() - dispatches_before,
            wall_ms: Stats::of(&wall).expect("at least one frame"),
            gpu_ms: Stats::of(&gpu),
        })
    }
}

impl HeadlessRenderer {
    /// Replays the canvas's progressive rendering of `req` `runs + 1` times
    /// (see [`ProgressiveBenchResult`]). f32 images only.
    pub fn bench_progressive(
        &mut self,
        req: &RenderRequest,
        runs: usize,
    ) -> Result<ProgressiveBenchResult, CodegenError> {
        self.use_palette(&req.palette);
        let full = req.formula_params();
        let [w, h] = full.map.size;
        let preview = FormulaParams {
            map: full.map.resized(preview_size([w, h])),
            ..full.clone()
        };
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let shader = self
            .iterate
            .shader(device, &req.fractal.program, &full.program)?;
        let full_target = RenderTarget::new(device, w, h);
        let small_target = RenderTarget::new(device, preview.map.size[0], preview.map.size[1]);
        let frame = ColorFrame::for_params(&full.program);
        let mut sizer = BatchSizer::default();
        let mut timed = Vec::new();
        let mut first_render_max_ms = 0.0f64;
        let (mut previews, mut totals) = (Vec::new(), Vec::new());
        let (mut frames, mut preview_frames) = (0, 0);
        for run in 0..=runs {
            let start = Instant::now();
            frames = 0;
            preview_frames = 0;
            for (params, target, is_preview) in [
                (&preview, &small_target, true),
                (&full, &full_target, false),
            ] {
                let [w, h] = params.map.size;
                let mut next = 0;
                while next < h {
                    // As the canvas does: the full image in at least 16 batches.
                    let rows = if is_preview {
                        sizer.rows(w)
                    } else {
                        sizer.rows_capped(w, h)
                    };
                    let end = (next + rows).min(h);
                    let band = Band {
                        rows: next..end,
                        cols: None,
                        origin: [0, 0],
                    };
                    let t = Instant::now();
                    let mut encoder = device.create_command_encoder(&wgpu_encoder_desc());
                    self.iterate.encode_band(
                        device,
                        queue,
                        &mut encoder,
                        target,
                        &shader,
                        params,
                        &band,
                        None,
                    );
                    self.color.encode_rows(
                        device,
                        queue,
                        &mut encoder,
                        (target.records(), target.output_view(), target.generation()),
                        [w, h],
                        next.saturating_sub(1)..end,
                        &req.colors,
                        &frame,
                        None,
                    );
                    queue.submit([encoder.finish()]);
                    self.ctx.wait_idle();
                    let ms = t.elapsed().as_secs_f64() * 1e3;
                    sizer.record(u64::from(w) * u64::from(end - next), ms);
                    if run == 0 {
                        first_render_max_ms = first_render_max_ms.max(ms);
                    } else {
                        timed.push(ms);
                    }
                    frames += 1;
                    if is_preview {
                        preview_frames += 1;
                    }
                    next = end;
                }
                if is_preview && run > 0 {
                    previews.push(start.elapsed().as_secs_f64() * 1e3);
                }
            }
            if run > 0 {
                totals.push(start.elapsed().as_secs_f64() * 1e3);
            }
        }
        let (frame_ms, max_ms) = match Stats::of(&timed) {
            Some(s) => (s, timed.iter().copied().fold(0.0, f64::max)),
            None => (
                Stats::of(&[first_render_max_ms]).expect("one sample"),
                first_render_max_ms,
            ),
        };
        Ok(ProgressiveBenchResult {
            adapter: self.adapter_summary(),
            size: [w, h],
            max_iter: full.program.max_iter,
            runs,
            frames,
            preview_frames,
            frame_ms,
            max_ms,
            over_budget: timed.iter().filter(|&&t| t > FRAME_BUDGET_MS).count(),
            first_render_max_ms,
            preview_ms: Stats::of(&previews).map_or(0.0, |s| s.median),
            total_ms: Stats::of(&totals).map_or(0.0, |s| s.median),
        })
    }
}

fn wgpu_encoder_desc() -> ff_render::wgpu::CommandEncoderDescriptor<'static> {
    ff_render::wgpu::CommandEncoderDescriptor {
        label: Some("headless frame"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_of_samples() {
        let s = Stats::of(&[5.0, 1.0, 3.0, 2.0, 4.0]).unwrap();
        assert_eq!((s.min, s.median, s.p95, s.mean), (1.0, 3.0, 5.0, 3.0));
        let even = Stats::of(&[1.0, 2.0, 3.0, 4.0]).unwrap();
        assert_eq!(even.median, 2.5);
        assert!(Stats::of(&[]).is_none());
    }

    #[test]
    fn request_defaults() {
        let r = RenderRequest::default_view(1920, 1080);
        assert_eq!(r.max_iter(), DEFAULT_MAX_ITER);
        let p = r.formula_params();
        assert_eq!(p.map.size, [1920, 1080]);
        assert_eq!(p.program.max_iter, DEFAULT_MAX_ITER);
        assert!(p.program.interior_shortcut);
        assert_eq!(p.frame.size, [1920, 1080]);
    }
}
