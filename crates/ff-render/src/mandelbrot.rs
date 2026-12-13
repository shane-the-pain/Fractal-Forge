// SPDX-License-Identifier: GPL-3.0-or-later

//! The built-in f32 Mandelbrot iterate pass (M0).

use bytemuck::{Pod, Zeroable};
use ff_core::reference::EscapeParams;
use ff_core::Viewport;

use crate::{workgroups_for, RenderTarget};

const SHADER: &str = include_str!("shaders/mandelbrot.wgsl");

/// What to iterate: image size, location and escape settings, already in f32.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MandelbrotParams {
    /// Image size in pixels.
    pub size: [u32; 2],
    /// Complex point at the middle of the image.
    pub center: [f32; 2],
    /// Complex units per pixel.
    pub step: f32,
    /// Iteration limit.
    pub max_iter: u32,
    /// Escape when `|z|²` exceeds this.
    pub bailout_sq: f32,
    /// Skip pixels proven inside the main cardioid or period-2 bulb.
    pub interior_check: bool,
}

impl MandelbrotParams {
    /// Default `|z|²` bailout. Large, so smooth coloring has no visible banding.
    pub const DEFAULT_BAILOUT_SQ: f32 = 1e6;

    /// Parameters for `viewport` with the default bailout and interior check on.
    pub fn from_viewport(viewport: &Viewport, max_iter: u32) -> Self {
        let c = viewport.view.center;
        Self {
            size: [viewport.width, viewport.height],
            center: [c.re as f32, c.im as f32],
            step: viewport.pixel_step() as f32,
            max_iter,
            bailout_sq: Self::DEFAULT_BAILOUT_SQ,
            interior_check: true,
        }
    }

    /// The same settings for [`ff_core::reference::mandelbrot_f32`].
    pub fn escape_params(&self) -> EscapeParams {
        EscapeParams {
            max_iter: self.max_iter,
            bailout_sq: self.bailout_sq,
            interior_check: self.interior_check,
        }
    }

    fn uniform(&self) -> ParamsUniform {
        ParamsUniform {
            size: self.size,
            max_iter: self.max_iter,
            options: u32::from(self.interior_check),
            center: self.center,
            step: self.step,
            bailout_sq: self.bailout_sq,
        }
    }
}

/// Matches `struct Params` in `mandelbrot.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ParamsUniform {
    size: [u32; 2],
    max_iter: u32,
    options: u32,
    center: [f32; 2],
    step: f32,
    bailout_sq: f32,
}

/// Compute pipeline and buffers for the Mandelbrot iterate pass.
#[derive(Debug)]
pub struct MandelbrotPass {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    bind_group: Option<(u64, wgpu::BindGroup)>,
}

impl MandelbrotPass {
    /// Compiles the shader and creates the pipeline.
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mandelbrot.wgsl"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mandelbrot bind group layout"),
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
            label: Some("mandelbrot pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("mandelbrot iterate"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mandelbrot params"),
            size: std::mem::size_of::<ParamsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            layout,
            uniform,
            bind_group: None,
        }
    }

    /// Records the iterate pass into `encoder`.
    ///
    /// Uploads `params` with `queue.write_buffer`, so encode at most one iterate pass
    /// per queue submission.
    ///
    /// # Panics
    ///
    /// If the image size in `params` does not fit `target`.
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &RenderTarget,
        params: &MandelbrotParams,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let [w, h] = params.size;
        assert!(
            target.fits(w, h),
            "image {w}×{h} exceeds target capacity {:?}",
            target.capacity()
        );
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&params.uniform()));

        let generation = target.generation();
        if self.bind_group.as_ref().map(|(g, _)| *g) != Some(generation) {
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mandelbrot bind group"),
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
            label: Some("mandelbrot iterate"),
            timestamp_writes,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        let (gx, gy) = workgroups_for(w, h);
        pass.dispatch_workgroups(gx, gy, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::View;

    #[test]
    fn uniform_matches_wgsl_layout() {
        // vec2<u32>, u32, u32, vec2<f32>, f32, f32 => 32 bytes, no padding.
        assert_eq!(std::mem::size_of::<ParamsUniform>(), 32);
    }

    #[test]
    fn params_from_default_viewport() {
        let vp = Viewport::new(View::MANDELBROT_DEFAULT, 1920, 1080);
        let p = MandelbrotParams::from_viewport(&vp, 500);
        assert_eq!(p.size, [1920, 1080]);
        assert_eq!(p.center, [-0.5, 0.0]);
        assert!((p.step - 3.0 / 1080.0).abs() < 1e-9);
        assert_eq!(p.escape_params().max_iter, 500);
    }

    #[test]
    fn shader_parses_and_validates() {
        // Parse and validate with naga directly, so shader errors show up in plain
        // `cargo test` even on machines without a GPU. pack2x16float needs the
        // f16-in-f32 capability, which every backend Fractal Forge targets has.
        let module = wgpu::naga::front::wgsl::parse_str(SHADER).expect("WGSL parses");
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
        )
        .validate(&module)
        .expect("WGSL validates");
    }
}
