// SPDX-License-Identifier: GPL-3.0-or-later

//! The GPU color pass.

use bytemuck::{Pod, Zeroable};

use crate::Gradient;

const SHADER: &str = include_str!("shaders/color.wgsl");

/// Number of palette entries uploaded to the GPU (a classic `.map` has 256).
pub const PALETTE_LEN: usize = 256;

/// How a record's smooth iteration count becomes a palette position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mapping {
    /// `ln(smooth iteration)`: bands stay a similar width at every depth.
    #[default]
    LogSmooth,
    /// The smooth iteration count itself.
    Smooth,
}

/// Settings for the color pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorSettings {
    /// Iteration-to-palette mapping.
    pub mapping: Mapping,
    /// Palette cycles per unit of the mapped value.
    pub density: f32,
    /// Palette offset, in cycles.
    pub offset: f32,
    /// Cycling phase, in cycles (animated in M2).
    pub phase: f32,
    /// Color for points inside the set, sRGB-encoded.
    pub inside_color: [f32; 3],
}

impl Default for ColorSettings {
    /// The look of the GUI mockup.
    fn default() -> Self {
        Self {
            mapping: Mapping::LogSmooth,
            density: 1.25,
            offset: 0.15,
            phase: 0.0,
            inside_color: [4.0 / 255.0, 4.0 / 255.0, 10.0 / 255.0],
        }
    }
}

impl ColorSettings {
    /// CPU mirror of `color.wgsl` for one record value: the color of a pixel whose
    /// smooth iteration count is `iter` (negative = inside), given the palette as
    /// uploaded by [`ColorPass::set_gradient`]. Used as the color pass oracle.
    pub fn shade(&self, palette: &[[f32; 4]], iter: f32) -> [f32; 3] {
        if iter < 0.0 || palette.is_empty() {
            return self.inside_color;
        }
        let v = match self.mapping {
            Mapping::LogSmooth => iter.max(1e-3).ln(),
            Mapping::Smooth => iter,
        };
        let t = v * self.density + self.offset + self.phase;
        let pos = (t - t.floor()) * palette.len() as f32;
        let base = pos.floor();
        let i0 = (base as usize) % palette.len();
        let i1 = (i0 + 1) % palette.len();
        let f = pos - base;
        let mut out = [0.0; 3];
        for (k, channel) in out.iter_mut().enumerate() {
            *channel = palette[i0][k] + (palette[i1][k] - palette[i0][k]) * f;
        }
        out
    }
}

/// Matches `struct ColorParams` in `color.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ParamsUniform {
    size: [u32; 2],
    palette_len: u32,
    mapping: u32,
    density: f32,
    offset: f32,
    phase: f32,
    _pad: f32,
    inside_color: [f32; 4],
}

/// Compute pipeline, palette buffer and uniforms for the color pass.
#[derive(Debug)]
pub struct ColorPass {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    palette: wgpu::Buffer,
    bind_group: Option<(u64, wgpu::BindGroup)>,
}

impl ColorPass {
    /// Compiles the shader and uploads `gradient`.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, gradient: &Gradient) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("color.wgsl"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let storage = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("color bind group layout"),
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
                storage(1, true),
                storage(2, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("color pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("color pass"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("color params"),
            size: std::mem::size_of::<ParamsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let palette = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("palette"),
            size: (PALETTE_LEN * std::mem::size_of::<[f32; 4]>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pass = Self {
            pipeline,
            layout,
            uniform,
            palette,
            bind_group: None,
        };
        pass.set_gradient(queue, gradient);
        pass
    }

    /// Replaces the palette. Cheap: no re-iteration, just a new color pass.
    pub fn set_gradient(&self, queue: &wgpu::Queue, gradient: &Gradient) {
        let baked = gradient.bake(PALETTE_LEN);
        queue.write_buffer(&self.palette, 0, bytemuck::cast_slice(&baked));
    }

    /// Records the color pass into `encoder`.
    ///
    /// `records` and `output` come from the same render target; `target_key` must
    /// change whenever they are reallocated (use `RenderTarget::generation`). Uploads
    /// `settings` with `queue.write_buffer`, so encode at most one color pass per
    /// queue submission.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        records: &wgpu::Buffer,
        output: &wgpu::TextureView,
        target_key: u64,
        size: [u32; 2],
        settings: &ColorSettings,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let [r, g, b] = settings.inside_color;
        let uniform = ParamsUniform {
            size,
            palette_len: PALETTE_LEN as u32,
            mapping: match settings.mapping {
                Mapping::LogSmooth => 0,
                Mapping::Smooth => 1,
            },
            density: settings.density,
            offset: settings.offset,
            phase: settings.phase,
            _pad: 0.0,
            inside_color: [r, g, b, 1.0],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));

        if self.bind_group.as_ref().map(|(k, _)| *k) != Some(target_key) {
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("color bind group"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: records.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.palette.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(output),
                    },
                ],
            });
            self.bind_group = Some((target_key, bind_group));
        }
        let Some((_, bind_group)) = &self.bind_group else {
            unreachable!("bind group created above")
        };

        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("color pass"),
            timestamp_writes,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_matches_wgsl_layout() {
        // vec2<u32>, u32, u32, f32 x4, then vec4<f32> at offset 32 => 48 bytes.
        assert_eq!(std::mem::size_of::<ParamsUniform>(), 48);
        assert_eq!(std::mem::offset_of!(ParamsUniform, inside_color), 32);
    }

    #[test]
    fn shader_parses_and_validates() {
        let module = wgpu::naga::front::wgsl::parse_str(SHADER).expect("WGSL parses");
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
        )
        .validate(&module)
        .expect("WGSL validates");
    }

    #[test]
    fn shade_follows_the_gradient() {
        let palette = Gradient::forge().bake(PALETTE_LEN);
        let s = ColorSettings {
            mapping: Mapping::Smooth,
            density: 1.0,
            offset: 0.0,
            ..ColorSettings::default()
        };
        assert_eq!(s.shade(&palette, -1.0), s.inside_color);
        let at_zero = s.shade(&palette, 0.0);
        assert_eq!(at_zero, [palette[0][0], palette[0][1], palette[0][2]]);
        // Halfway between entries 10 and 11.
        let t = 10.5 / PALETTE_LEN as f32;
        let mid = s.shade(&palette, t);
        for k in 0..3 {
            let want = (palette[10][k] + palette[11][k]) / 2.0;
            assert!((mid[k] - want).abs() < 1e-5);
        }
    }

    #[test]
    fn default_settings_match_mockup() {
        let s = ColorSettings::default();
        assert_eq!(s.mapping, Mapping::LogSmooth);
        assert_eq!((s.density, s.offset), (1.25, 0.15));
    }
}
