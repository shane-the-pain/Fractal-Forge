// SPDX-License-Identifier: GPL-3.0-or-later

//! Reusing pixels when the view pans (SPEC.md, "Scheduling and progressive
//! refinement"; docs/specs/smooth-navigation.md): [`ShiftPass::shift`] moves
//! an image by whole pixels, so only the strips the pan exposes are
//! computed, and [`ShiftPass::clear`] marks records as not computed yet
//! ([`ff_core::RecordFlags::EMPTY`]), which the color pass leaves
//! transparent.
//!
//! The records do not move: they wrap around from the target's ring origin
//! ([`RenderTarget::ring`]), which a pan moves. Only the colors are copied,
//! into the target's second output texture.

use bytemuck::{Pod, Zeroable};

use crate::{workgroups_for, RenderTarget};

const CLEAR_WGSL: &str = include_str!("shaders/clear.wgsl");

/// Matches `struct ClearParams` in `clear.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ParamsUniform {
    size: [u32; 2],
    ring: [u32; 2],
    lo: [u32; 2],
    hi: [u32; 2],
}

/// The pan's shift, and the clear compute pass.
#[derive(Debug)]
pub struct ShiftPass {
    clear_layout: wgpu::BindGroupLayout,
    clear: wgpu::ComputePipeline,
    uniform: wgpu::Buffer,
}

/// Where a pan of `d` pixels (right and down) moves a `size` image's ring
/// origin `ring` (see [`RenderTarget::ring`]): pixel `(x, y)` afterwards is
/// pixel `(x − dx, y − dy)` before.
pub fn ring_after_shift(ring: [u32; 2], size: [u32; 2], d: [i32; 2]) -> [u32; 2] {
    [0, 1].map(|i| {
        let n = i64::from(size[i].max(1));
        (i64::from(ring[i]) - i64::from(d[i])).rem_euclid(n) as u32
    })
}

/// The strips of a `size` image that a pan of `d` pixels exposes, as
/// `[x0, y0, x1, y1]` (up to two: a column band and a row band).
pub fn exposed_by_shift(size: [u32; 2], d: [i32; 2]) -> Vec<[u32; 4]> {
    let [w, h] = size;
    let mut out = Vec::new();
    let dx = d[0].unsigned_abs().min(w);
    let dy = d[1].unsigned_abs().min(h);
    if dx > 0 {
        out.push(if d[0] > 0 {
            [0, 0, dx, h]
        } else {
            [w - dx, 0, w, h]
        });
    }
    if dy > 0 {
        out.push(if d[1] > 0 {
            [0, 0, w, dy]
        } else {
            [0, h - dy, w, h]
        });
    }
    out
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
            clear: pipeline(device, &clear_layout, CLEAR_WGSL, "clear"),
            clear_layout,
            uniform,
        }
    }

    /// Moves the `size` image in `target` by `d` pixels (right and down):
    /// the ring origin moves, and the colors that stay in the image are
    /// copied across into the target's second output texture, which becomes
    /// its output (so [`RenderTarget::generation`] changes). Returns the
    /// strips the move exposed: they still hold what left the image on the
    /// other side, so they must be cleared ([`Self::clear`]) and colored
    /// before they are shown.
    pub fn shift(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &mut RenderTarget,
        size: [u32; 2],
        d: [i32; 2],
    ) -> Vec<[u32; 4]> {
        let [w, h] = size;
        let (dx, dy) = (d[0].unsigned_abs(), d[1].unsigned_abs());
        let spare = target.take_spare_output(device);
        if dx < w && dy < h {
            // The part that stays: it starts `d` further on, or `-d` further
            // back, in the picture it came from.
            let from = [if d[0] < 0 { dx } else { 0 }, if d[1] < 0 { dy } else { 0 }];
            let to = [if d[0] > 0 { dx } else { 0 }, if d[1] > 0 { dy } else { 0 }];
            let copy = |texture, [x, y]: [u32; 2]| wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            };
            encoder.copy_texture_to_texture(
                copy(target.output_texture(), from),
                copy(&spare.0, to),
                wgpu::Extent3d {
                    width: w - dx,
                    height: h - dy,
                    depth_or_array_layers: 1,
                },
            );
        }
        target.swap_output(spare);
        target.set_ring(ring_after_shift(target.ring(), size, d));
        exposed_by_shift(size, d)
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
            ring: target.ring(),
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
        assert_eq!(std::mem::offset_of!(ParamsUniform, ring), 8);
        assert_eq!(std::mem::offset_of!(ParamsUniform, hi), 24);
    }

    #[test]
    fn shaders_are_valid_wgsl() {
        crate::validate(CLEAR_WGSL).expect("valid WGSL");
    }

    #[test]
    fn a_pan_moves_the_ring_origin_the_other_way() {
        let size = [10, 6];
        // The image moves right by 3: pixel 3 is what pixel 0 was.
        assert_eq!(ring_after_shift([0, 0], size, [3, 0]), [7, 0]);
        assert_eq!(ring_after_shift([7, 0], size, [-3, 0]), [0, 0]);
        assert_eq!(ring_after_shift([2, 5], size, [-9, 4]), [1, 1]);
        // A move of the whole image or more still lands inside it.
        assert_eq!(ring_after_shift([0, 0], size, [25, -13]), [5, 1]);
    }

    #[test]
    fn a_pan_exposes_a_column_band_and_a_row_band() {
        let size = [10, 6];
        assert_eq!(exposed_by_shift(size, [0, 0]), Vec::<[u32; 4]>::new());
        assert_eq!(exposed_by_shift(size, [3, 0]), vec![[0, 0, 3, 6]]);
        assert_eq!(
            exposed_by_shift(size, [-3, -2]),
            vec![[7, 0, 10, 6], [0, 4, 10, 6]]
        );
        assert_eq!(exposed_by_shift(size, [0, 2]), vec![[0, 0, 10, 2]]);
        assert_eq!(exposed_by_shift(size, [40, 0]), vec![[0, 0, 10, 6]]);
    }
}
