// SPDX-License-Identifier: GPL-3.0-or-later

//! Small copies of the image for the History list, bookmarks and the Julia
//! preview: a compute pass box-filters the output texture into a few
//! thousand pixels on the GPU, and only those are read back, without
//! blocking, so taking a thumbnail never stalls the interface.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use crate::{workgroups_for, RenderTarget};

const SHADER: &str = r#"
struct Params {
    src_size: vec2<u32>,
    dst_size: vec2<u32>,
    src_origin: vec2<u32>,
    _pad: vec2<u32>,
}

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<u32>;
@group(0) @binding(2) var<uniform> params: Params;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.dst_size.x || gid.y >= params.dst_size.y) {
        return;
    }
    let s = params.src_size;
    let d = params.dst_size;
    let x0 = gid.x * s.x / d.x;
    let x1 = max(x0 + 1u, (gid.x + 1u) * s.x / d.x);
    let y0 = gid.y * s.y / d.y;
    let y1 = max(y0 + 1u, (gid.y + 1u) * s.y / d.y);
    // At most 8×8 samples per thumbnail pixel.
    let sx = max(1u, (x1 - x0) / 8u);
    let sy = max(1u, (y1 - y0) / 8u);
    var sum = vec4<f32>(0.0);
    var n = 0.0;
    for (var y = y0; y < y1; y += sy) {
        for (var x = x0; x < x1; x += sx) {
            sum += textureLoad(src, vec2<u32>(x, y) + params.src_origin, 0);
            n += 1.0;
        }
    }
    let c = clamp(sum / n, vec4<f32>(0.0), vec4<f32>(1.0));
    dst[gid.y * d.x + gid.x] = pack4x8unorm(vec4<f32>(c.rgb, 1.0));
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Params {
    src_size: [u32; 2],
    dst_size: [u32; 2],
    src_origin: [u32; 2],
    _pad: [u32; 2],
}

/// The thumbnail size for an image of `size` that fits in `max_dim` pixels
/// both ways, keeping the aspect ratio.
pub fn thumbnail_size(size: [u32; 2], max_dim: u32) -> [u32; 2] {
    let [w, h] = [size[0].max(1), size[1].max(1)];
    let scale = (f64::from(max_dim) / f64::from(w.max(h))).min(1.0);
    [
        ((f64::from(w) * scale).round() as u32).max(1),
        ((f64::from(h) * scale).round() as u32).max(1),
    ]
}

/// A thumbnail: width, height and 8-bit sRGB RGBA pixels.
pub type Thumbnail = (u32, u32, Vec<u8>);

/// The downscaling pass.
#[derive(Debug)]
pub struct Thumbnailer {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

/// A thumbnail on its way back from the GPU.
#[derive(Debug)]
pub struct ThumbnailJob {
    staging: wgpu::Buffer,
    size: [u32; 2],
    mapped: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
}

impl Thumbnailer {
    /// Builds the pipeline.
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("thumbnail layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("thumbnail pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("thumbnail"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("thumbnail"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { layout, pipeline }
    }

    /// Starts copying the top-left `size` pixels of `target`'s output,
    /// shrunk to fit `max_dim`. Poll the job with [`ThumbnailJob::try_take`].
    pub fn request(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &RenderTarget,
        size: [u32; 2],
        max_dim: u32,
    ) -> ThumbnailJob {
        self.request_at(device, queue, target, [0, 0], size, max_dim)
    }

    /// [`Self::request`] for the `size` pixels from `origin` on (the canvas
    /// renders a margin around what it shows).
    pub fn request_at(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &RenderTarget,
        origin: [u32; 2],
        size: [u32; 2],
        max_dim: u32,
    ) -> ThumbnailJob {
        let dst_size = thumbnail_size(size, max_dim);
        let bytes = u64::from(dst_size[0]) * u64::from(dst_size[1]) * 4;
        let storage = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("thumbnail pixels"),
            size: bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("thumbnail readback"),
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let params = Params {
            src_size: size,
            dst_size,
            src_origin: origin,
            _pad: [0; 2],
        };
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("thumbnail params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&uniform, 0, bytemuck::bytes_of(&params));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("thumbnail bind group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(target.output_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: storage.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("thumbnail"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("thumbnail"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            let (gx, gy) = workgroups_for(dst_size[0], dst_size[1]);
            pass.dispatch_workgroups(gx, gy, 1);
        }
        encoder.copy_buffer_to_buffer(&storage, 0, &staging, 0, bytes);
        queue.submit([encoder.finish()]);
        let mapped = Arc::new(AtomicBool::new(false));
        let failed = Arc::new(AtomicBool::new(false));
        let (m, f) = (Arc::clone(&mapped), Arc::clone(&failed));
        staging.map_async(wgpu::MapMode::Read, .., move |result| match result {
            Ok(()) => m.store(true, Ordering::Release),
            Err(_) => f.store(true, Ordering::Release),
        });
        ThumbnailJob {
            staging,
            size: dst_size,
            mapped,
            failed,
        }
    }
}

impl ThumbnailJob {
    /// The thumbnail as width, height and 8-bit sRGB RGBA pixels once it has
    /// arrived; `None` while it is still on its way. Polls the device without
    /// blocking. `Some(Err)` if the copy failed.
    pub fn try_take(&self, device: &wgpu::Device) -> Option<Result<Thumbnail, String>> {
        if !self.mapped.load(Ordering::Acquire) && !self.failed.load(Ordering::Acquire) {
            let _ = device.poll(wgpu::PollType::Poll);
        }
        if self.failed.load(Ordering::Acquire) {
            return Some(Err("the thumbnail copy failed".into()));
        }
        if !self.mapped.load(Ordering::Acquire) {
            return None;
        }
        let range = self.staging.get_mapped_range(..).ok()?;
        let rgba = range.to_vec();
        drop(range);
        self.staging.unmap();
        Some(Ok((self.size[0], self.size[1], rgba)))
    }

    /// Waits for the thumbnail (tests and batch use).
    pub fn wait(&self, device: &wgpu::Device) -> Result<Thumbnail, String> {
        loop {
            if let Some(r) = self.try_take(device) {
                return r;
            }
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_keep_the_aspect_ratio() {
        assert_eq!(thumbnail_size([1920, 1080], 160), [160, 90]);
        assert_eq!(thumbnail_size([1080, 1920], 160), [90, 160]);
        assert_eq!(thumbnail_size([100, 50], 160), [100, 50]);
        assert_eq!(thumbnail_size([5000, 1], 160), [160, 1]);
    }
}
