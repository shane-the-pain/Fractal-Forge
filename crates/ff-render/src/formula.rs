// SPDX-License-Identifier: GPL-3.0-or-later

//! The iterate pass for any formula: one generated compute shader per program
//! (see [`crate::codegen`]), cached by the program's fingerprint and the options
//! compiled into it.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use ff_core::ir::{FrameConsts, Program, ProgramParams};
use ff_core::PixelMap;

use crate::codegen::{self, CodegenError, ShaderOptions};
use crate::{workgroups_for, RenderTarget};

/// Everything one dispatch needs besides the shader.
#[derive(Clone, Debug, PartialEq)]
pub struct FormulaParams {
    /// Image size and where its pixels are in the complex plane.
    pub map: PixelMap,
    /// Parameters, functions, bailout and iteration limit; for a built-in type
    /// these are the type's effective parameters.
    pub program: ProgramParams,
    /// Values behind `scrnmax`, `center`, `magxmag` and `rotskew`.
    pub frame: FrameConsts,
}

impl FormulaParams {
    /// The options a shader for these parameters must be compiled with.
    pub fn shader_options(&self) -> ShaderOptions {
        shader_options(&self.program)
    }

    fn uniform(
        &self,
        rows: std::ops::Range<u32>,
        cols: std::ops::Range<u32>,
        origin: [u32; 2],
        ring: [u32; 2],
    ) -> ParamsUniform {
        let p = &self.program;
        let c = |v: ff_core::Complex| [v.re as f32, v.im as f32];
        let [center, step_x, step_y] = self.map.f32_terms();
        ParamsUniform {
            size: self.map.size,
            max_iter: p.effective_max_iter(),
            options: if p.interior_shortcut {
                OPT_INTERIOR_SHORTCUT
            } else {
                0
            },
            center,
            step_x,
            step_y,
            bailout: p.bailout as f32,
            smooth_degree: p.smooth_degree.unwrap_or(0.0) as f32,
            p: p.p.map(c),
            scrnmax: [self.frame.size[0] as f32, self.frame.size[1] as f32],
            frame_center: c(self.frame.center),
            magxmag: self.frame.magxmag.map(|v| v as f32),
            rotskew: self.frame.rotskew.map(|v| v as f32),
            rand_seed: p.rand_seed,
            ismand: if p.ismand { 1.0 } else { 0.0 },
            proximity: p.proximity as f32,
            closenuff: self.frame.period_tolerance() as f32,
            period_incr: ff_core::coloring::period_save_increment(p.effective_max_iter()),
            row_offset: rows.start,
            origin,
            row_end: rows.end,
            col_offset: cols.start,
            col_end: cols.end,
            _pad: 0,
            ring,
        }
    }
}

/// The options a shader running with `params` must be compiled with.
pub fn shader_options(params: &ProgramParams) -> ShaderOptions {
    ShaderOptions {
        bailout_test: params.bailout_test,
        smooth: params.smooth_degree.is_some(),
        inside_track: params.inside_track,
        outside_track: params.outside_track,
    }
}

const OPT_INTERIOR_SHORTCUT: u32 = 1;

/// Matches `struct Params` in `formula_params.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ParamsUniform {
    size: [u32; 2],
    max_iter: u32,
    options: u32,
    center: [f32; 2],
    step_x: [f32; 2],
    step_y: [f32; 2],
    bailout: f32,
    smooth_degree: f32,
    p: [[f32; 2]; 5],
    scrnmax: [f32; 2],
    frame_center: [f32; 2],
    magxmag: [f32; 2],
    rotskew: [f32; 2],
    rand_seed: u32,
    ismand: f32,
    proximity: f32,
    closenuff: f32,
    period_incr: u32,
    row_offset: u32,
    origin: [u32; 2],
    row_end: u32,
    col_offset: u32,
    col_end: u32,
    _pad: u32,
    ring: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ShaderKey {
    program: u64,
    options: ShaderOptions,
}

/// Part of an image for [`FormulaPass::encode_band`]: rows of the image, and
/// where the image sits in a larger picture rendered in tiles (for `scrnpix`,
/// `whitesq` and `rand`, which must not change from tile to tile).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Band {
    /// Rows to compute.
    pub rows: std::ops::Range<u32>,
    /// Columns to compute; `None` for every column.
    pub cols: Option<std::ops::Range<u32>>,
    /// Pixel position of the image's top-left corner in the whole picture.
    pub origin: [u32; 2],
}

/// A compiled formula, ready for [`FormulaPass::encode`].
#[derive(Clone, Debug)]
pub struct FormulaShader {
    key: ShaderKey,
    pipeline: wgpu::ComputePipeline,
}

impl FormulaShader {
    /// The options compiled into this shader.
    pub fn options(&self) -> ShaderOptions {
        self.key.options
    }
}

/// Compute pipelines and buffers for the formula iterate pass.
#[derive(Debug)]
pub struct FormulaPass {
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    uniform: wgpu::Buffer,
    bind_group: Option<(u64, wgpu::BindGroup)>,
    cache: HashMap<ShaderKey, wgpu::ComputePipeline>,
    dispatches: u64,
}

impl FormulaPass {
    /// Creates the bind group layout and the parameter buffer.
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("formula bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<ParamsUniform>() as u64,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("formula pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("formula params"),
            size: std::mem::size_of::<ParamsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            layout,
            pipeline_layout,
            uniform,
            bind_group: None,
            cache: HashMap::new(),
            dispatches: 0,
        }
    }

    /// The shader for `program` with the functions, bailout test and smoothing
    /// in `params`, compiled now or taken from the cache.
    ///
    /// `program` may still have `fn1`..`fn4` slots; they are bound to
    /// `params.fns` here.
    pub fn shader(
        &mut self,
        device: &wgpu::Device,
        program: &Program,
        params: &ProgramParams,
    ) -> Result<FormulaShader, CodegenError> {
        let bound = program.bind_fns(&params.fns);
        let key = ShaderKey {
            program: bound.fingerprint(),
            options: shader_options(params),
        };
        if let Some(pipeline) = self.cache.get(&key) {
            return Ok(FormulaShader {
                key,
                pipeline: pipeline.clone(),
            });
        }
        let wgsl = codegen::generate(&bound, key.options)?;
        // Check with naga first: wgpu turns invalid WGSL into a device error,
        // and the message here is the readable one.
        codegen::validate(&wgsl)?;
        let pipeline = self.compile(device, &bound.name, &wgsl)?;
        // Keep the cache from growing without bound while someone edits a
        // formula: old entries are cheap to rebuild.
        if self.cache.len() >= 64 {
            self.cache.clear();
        }
        self.cache.insert(key, pipeline.clone());
        Ok(FormulaShader { key, pipeline })
    }

    fn compile(
        &self,
        device: &wgpu::Device,
        name: &str,
        wgsl: &str,
    ) -> Result<wgpu::ComputePipeline, CodegenError> {
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let label = format!("formula `{name}`");
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(&label),
            source: wgpu::ShaderSource::Wgsl(wgsl.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(&label),
            layout: Some(&self.pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let validation = pollster::block_on(validation.pop());
        let internal = pollster::block_on(internal.pop());
        match validation.or(internal) {
            Some(e) => Err(CodegenError(format!(
                "the GPU driver rejected `{name}`: {e}"
            ))),
            None => Ok(pipeline),
        }
    }

    /// Number of compiled shaders in the cache.
    pub fn cached_shaders(&self) -> usize {
        self.cache.len()
    }

    /// Records the iterate pass for the whole image into `encoder`.
    ///
    /// Uploads `params` with `queue.write_buffer`, so encode at most one iterate
    /// pass per queue submission.
    ///
    /// # Panics
    ///
    /// If the image size in `params` does not fit `target`.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &RenderTarget,
        shader: &FormulaShader,
        params: &FormulaParams,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let rows = 0..params.map.size[1];
        let band = Band {
            rows,
            cols: None,
            origin: [0, 0],
        };
        self.encode_band(
            device,
            queue,
            encoder,
            target,
            shader,
            params,
            &band,
            timestamp_writes,
        );
    }

    /// Records the iterate pass for the rows `band.rows` of the image.
    /// Like [`Self::encode`], one band per queue submission.
    ///
    /// # Panics
    ///
    /// If the image size in `params` does not fit `target`.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_band(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &RenderTarget,
        shader: &FormulaShader,
        params: &FormulaParams,
        band: &Band,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let [w, h] = params.map.size;
        assert!(
            target.fits(w, h),
            "image {w}×{h} exceeds target capacity {:?}",
            target.capacity()
        );
        if shader.options() != params.shader_options() {
            log::warn!(
                "formula shader compiled for {:?} but run with {:?}",
                shader.options(),
                params.shader_options()
            );
        }
        let start = band.rows.start.min(h);
        let rows = band.rows.end.min(h).saturating_sub(start);
        let cols = band.cols.clone().unwrap_or(0..w);
        let col_start = cols.start.min(w);
        let cols = col_start..cols.end.min(w).max(col_start);
        let uniform = params.uniform(
            start..start + rows,
            cols.clone(),
            band.origin,
            target.ring(),
        );
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));

        let generation = target.generation();
        if self.bind_group.as_ref().map(|(g, _)| *g) != Some(generation) {
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("formula bind group"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: target.records().as_entire_binding(),
                    },
                ],
            });
            self.bind_group = Some((generation, bind_group));
        }
        let Some((_, bind_group)) = &self.bind_group else {
            unreachable!("bind group created above")
        };

        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("formula iterate"),
            timestamp_writes,
        });
        pass.set_pipeline(&shader.pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        let (gx, gy) = workgroups_for(cols.end - cols.start, rows);
        if gx > 0 && gy > 0 {
            pass.dispatch_workgroups(gx, gy, 1);
        }
        self.dispatches += 1;
    }

    /// How many iterate passes have been encoded so far. Color-only changes
    /// (cycling, palette edits) must not increase it.
    pub fn dispatch_count(&self) -> u64 {
        self.dispatches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_matches_wgsl_layout() {
        // See `struct Params` in formula_params.wgsl: 176 bytes.
        assert_eq!(std::mem::size_of::<ParamsUniform>(), 176);
        use std::mem::offset_of;
        assert_eq!(offset_of!(ParamsUniform, step_x), 24);
        assert_eq!(offset_of!(ParamsUniform, step_y), 32);
        assert_eq!(offset_of!(ParamsUniform, bailout), 40);
        assert_eq!(offset_of!(ParamsUniform, p), 48);
        assert_eq!(offset_of!(ParamsUniform, scrnmax), 88);
        assert_eq!(offset_of!(ParamsUniform, rand_seed), 120);
        assert_eq!(offset_of!(ParamsUniform, proximity), 128);
        assert_eq!(offset_of!(ParamsUniform, period_incr), 136);
        assert_eq!(offset_of!(ParamsUniform, row_offset), 140);
        // vec2<u32> aligns to 8 bytes.
        assert_eq!(offset_of!(ParamsUniform, origin), 144);
        assert_eq!(offset_of!(ParamsUniform, row_end), 152);
        assert_eq!(offset_of!(ParamsUniform, col_offset), 156);
        assert_eq!(offset_of!(ParamsUniform, col_end), 160);
        assert_eq!(offset_of!(ParamsUniform, ring), 168);
    }

    #[test]
    fn uniform_carries_the_parameters() {
        let map = ff_core::Viewport::new(ff_core::View::MANDELBROT_DEFAULT, 64, 48).pixel_map();
        let mut program = ProgramParams {
            smooth_degree: Some(2.0),
            interior_shortcut: true,
            ..ProgramParams::default()
        };
        program.p[4] = ff_core::Complex::new(1.5, -2.0);
        let params = FormulaParams {
            map,
            program,
            frame: FrameConsts::default(),
        };
        let u = params.uniform(16..40, 8..24, [64, 32], [5, 7]);
        assert_eq!((u.row_offset, u.row_end, u.origin), (16, 40, [64, 32]));
        assert_eq!((u.col_offset, u.col_end), (8, 24));
        assert_eq!(u.ring, [5, 7]);
        assert_eq!(u.size, [64, 48]);
        assert_eq!(u.options, OPT_INTERIOR_SHORTCUT);
        assert_eq!(u.p[4], [1.5, -2.0]);
        assert_eq!(u.smooth_degree, 2.0);
        assert_eq!(u.ismand, 1.0);
        assert!(params.shader_options().smooth);
    }
}
