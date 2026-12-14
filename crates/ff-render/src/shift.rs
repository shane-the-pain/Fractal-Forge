// SPDX-License-Identifier: GPL-3.0-or-later

//! Reusing pixels when the view pans (SPEC.md, "Scheduling and progressive
//! refinement"; docs/specs/smooth-navigation.md): [`ShiftPass::shift`] moves
//! an image's records by whole pixels, so only the strips the pan exposes
//! are computed, and [`ShiftPass::clear`] marks records as not computed yet
//! ([`ff_core::RecordFlags::EMPTY`]), which the color pass leaves
//! transparent.

use bytemuck::{Pod, Zeroable};

use crate::{workgroups_for, RenderTarget};

const SHIFT_WGSL: &str = include_str!("shaders/shift.wgsl");
const CLEAR_WGSL: &str = include_str!("shaders/clear.wgsl");

/// Matches `struct ShiftParams` in `shift.wgsl` and `clear.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ParamsUniform {
    size: [u32; 2],
    d: [i32; 2],
    lo: [u32; 2],
    hi: [u32; 2],
}

/// The shift and clear compute passes.
#[derive(Debug)]
pub struct ShiftPass {
    shift_layout: wgpu::BindGroupLayout,
    clear_layout: wgpu::BindGroupLayout,
    shift: wgpu::ComputePipeline,
    clear: wgpu::ComputePipeline,
    uniform: wgpu::Buffer,
}

fn storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    source: &str,
    entry: &str,
) -> wgpu::ComputePipeline {
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(entry),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(entry),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: Some(&pipeline_layout),
        module: &module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

impl ShiftPass {
    /// Compiles both passes.
    pub fn new(device: &wgpu::Device) -> Self {
        let uniform_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let shift_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shift layout"),
            entries: &[uniform_entry, storage(1, false), storage(2, true)],
        });
        let clear_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("clear layout"),
            entries: &[uniform_entry, storage(1, false)],
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shift params"),
            size: std::mem::size_of::<ParamsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            shift: pipeline(device, &shift_layout, SHIFT_WGSL, "shift"),
            clear: pipeline(device, &clear_layout, CLEAR_WGSL, "clear"),
            shift_layout,
            clear_layout,
            uniform,
        }
    }

    /// Moves the `size` image in `target` by `d` pixels (right and down);
    /// pixels moved in from outside are marked not computed. The target's
    /// records are swapped for a second buffer, so its
    /// [`RenderTarget::generation`] changes. Writes the uniform buffer: one
    /// call per queue submission.
    pub fn shift(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &mut RenderTarget,
        size: [u32; 2],
        d: [i32; 2],
    ) {
        let params = ParamsUniform {
            size,
            d,
            lo: [0; 2],
            hi: size,
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&params));
        let spare = target.take_spare(device);
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shift bind group"),
            layout: &self.shift_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: spare.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: target.records().as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("shift"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.shift);
            pass.set_bind_group(0, &bind_group, &[]);
            let (gx, gy) = workgroups_for(size[0], size[1]);
            if gx > 0 && gy > 0 {
                pass.dispatch_workgroups(gx, gy, 1);
            }
        }
        target.swap_records(spare);
    }

    /// Marks the pixels `[x0, y0)`–`[x1, y1)` of the `size` image in `target`
    /// as not computed. Writes the uniform buffer: one call per submission.
    pub fn clear(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &RenderTarget,
        size: [u32; 2],
        [x0, y0, x1, y1]: [u32; 4],
    ) {
        let (x1, y1) = (x1.min(size[0]), y1.min(size[1]));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let params = ParamsUniform {
            size,
            d: [0; 2],
            lo: [x0, y0],
            hi: [x1, y1],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&params));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("clear bind group"),
            layout: &self.clear_layout,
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
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("clear"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.clear);
        pass.set_bind_group(0, &bind_group, &[]);
        let (gx, gy) = workgroups_for(x1 - x0, y1 - y0);
        pass.dispatch_workgroups(gx, gy, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_matches_wgsl_layout() {
        assert_eq!(std::mem::size_of::<ParamsUniform>(), 32);
        assert_eq!(std::mem::offset_of!(ParamsUniform, d), 8);
        assert_eq!(std::mem::offset_of!(ParamsUniform, hi), 24);
    }

    #[test]
    fn shaders_are_valid_wgsl() {
        for source in [SHIFT_WGSL, CLEAR_WGSL] {
            crate::validate(source).expect("valid WGSL");
        }
    }
}
