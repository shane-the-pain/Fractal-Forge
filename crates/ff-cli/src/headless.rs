// SPDX-License-Identifier: GPL-3.0-or-later

//! Rendering without a window.

use std::sync::Arc;
use std::time::Instant;

use ff_color::{ColorPass, ColorSettings, Gradient};
use ff_core::ir::{FrameConsts, Program, ProgramParams};
use ff_core::{Location, PixelRecord, View, DEFAULT_MAX_ITER};
use ff_formula::builtins::{self, BuiltinType};
use ff_render::{
    read_output_rgba, read_records, BackendChoice, CodegenError, FormulaParams, FormulaPass,
    GpuContext, GpuError, GpuTimer, RenderTarget,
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
}

impl Fractal {
    /// A built-in type with `params` (the type's rules are applied here).
    pub fn builtin_with(t: &'static BuiltinType, params: &ProgramParams) -> Self {
        let params = t.effective_params(params);
        Self {
            title: t.name.to_string(),
            program: t.program(&params.fns),
            params,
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
    /// Iteration limit; `None` scales [`DEFAULT_MAX_ITER`] with depth like the GUI.
    pub max_iter: Option<u32>,
    /// Color pass settings.
    pub colors: ColorSettings,
}

impl RenderRequest {
    /// The Mandelbrot set at Fractint's default view, `width × height`.
    pub fn default_view(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            fractal: Fractal::mandel(),
            location: Location::from_view(View::MANDELBROT_DEFAULT),
            max_iter: None,
            colors: ColorSettings::default(),
        }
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
        let (magxmag, rotskew) = self.location.mag_terms();
        FormulaParams {
            map: self.location.pixel_map(size),
            program,
            frame: FrameConsts {
                size,
                center: self.location.view().center,
                magxmag,
                rotskew,
            },
        }
    }
}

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

/// The iterate and color passes on a headless device.
#[derive(Debug)]
pub struct HeadlessRenderer {
    ctx: GpuContext,
    iterate: FormulaPass,
    color: ColorPass,
    timer: Option<GpuTimer>,
}

impl HeadlessRenderer {
    /// Creates a device on `backend` and the passes.
    pub fn new(backend: BackendChoice) -> Result<Self, GpuError> {
        let ctx = GpuContext::new_headless(backend)?;
        let iterate = FormulaPass::new(&ctx.device);
        let color = ColorPass::new(&ctx.device, &ctx.queue, &Gradient::forge());
        let timer = GpuTimer::new(&ctx.device, &ctx.queue);
        Ok(Self {
            ctx,
            iterate,
            color,
            timer,
        })
    }

    /// The device context.
    pub fn context(&self) -> &GpuContext {
        &self.ctx
    }

    /// "Adapter · Backend".
    pub fn adapter_summary(&self) -> String {
        self.ctx.summary()
    }

    fn encode_and_submit(
        &mut self,
        target: &RenderTarget,
        req: &RenderRequest,
        timed: bool,
    ) -> Result<(), CodegenError> {
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let params = req.formula_params();
        let shader = self
            .iterate
            .shader(device, &req.fractal.program, &params.program)?;
        let mut encoder = device.create_command_encoder(&wgpu_encoder_desc());
        let writes = if timed {
            self.timer.as_mut().and_then(GpuTimer::frame_writes)
        } else {
            None
        };
        let (first, last) = match writes {
            Some(w) => (Some(w.first), Some(w.last)),
            None => (None, None),
        };
        self.iterate
            .encode(device, queue, &mut encoder, target, &shader, &params, first);
        self.color.encode(
            device,
            queue,
            &mut encoder,
            target.records(),
            target.output_view(),
            target.generation(),
            params.map.size,
            &req.colors,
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

    /// Renders `req` and returns the image.
    pub fn render(&mut self, req: &RenderRequest) -> Result<RgbaImage, CodegenError> {
        let target = RenderTarget::new(&self.ctx.device, req.width, req.height);
        self.encode_and_submit(&target, req, false)?;
        let pixels = read_output_rgba(
            &self.ctx.device,
            &self.ctx.queue,
            &target,
            req.width,
            req.height,
        );
        let mut img = RgbaImage::new(req.width, req.height);
        for (dst, src) in img.pixels_mut().zip(pixels) {
            *dst = image::Rgba(src.map(ff_color::to_u8));
        }
        Ok(img)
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
