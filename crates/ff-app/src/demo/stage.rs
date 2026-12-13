// SPDX-License-Identifier: GPL-3.0-or-later

//! The demo stage: renders a [`Picture`] on the GPU and composites it into
//! one image. Each layer has a renderer of its own that keeps its image
//! between frames, so a layer that did not change is reused, one whose
//! colors changed is only recolored, and a drawing that fills in only draws
//! the points it has not drawn yet. The layers, a crossfade from the last
//! step's final frame and a fade from black are then drawn into the stage
//! image, which the app shows and a saved movie reads back.

use std::collections::HashMap;

use eframe::egui_wgpu::wgpu;
use ff_core::Complex;
use ff_render::OUTPUT_FORMAT;

use super::picture::{Layer, Picture};
use crate::document::Document;
use crate::export::{image_key, ImageState, Renderer};

/// Most quads drawn into the stage in one frame.
const MAX_QUADS: usize = 64;

/// Bytes between quads' uniforms (WebGPU's largest required alignment).
const QUAD_STRIDE: u64 = 256;

const BLIT_WGSL: &str = r"
struct Quad {
    rect: vec4<f32>,
    uv: vec4<f32>,
    tint: vec4<f32>,
};
@group(0) @binding(0) var<uniform> quad: Quad;
@group(0) @binding(1) var image: texture_2d<f32>;
@group(0) @binding(2) var image_sampler: sampler;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Out {
    let corner = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    let x = mix(quad.rect.x, quad.rect.z, corner.x);
    let y = mix(quad.rect.y, quad.rect.w, corner.y);
    var out: Out;
    out.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(mix(quad.uv.x, quad.uv.z, corner.x), mix(quad.uv.y, quad.uv.w, corner.y));
    return out;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    let c = textureSample(image, image_sampler, in.uv);
    return vec4<f32>(c.rgb * quad.tint.rgb, quad.tint.a);
}
";

/// An image the stage draws into or keeps.
#[derive(Debug)]
pub struct StageImage {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: [u32; 2],
}

impl StageImage {
    /// A black image of `size` pixels.
    pub(super) fn new(device: &wgpu::Device, size: [u32; 2], label: &str) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size[0].max(1),
                height: size[1].max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OUTPUT_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            size,
        }
    }

    /// The image, for egui or a render pass.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Its size in pixels.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Reads it back as 8-bit sRGB RGBA, row by row.
    pub fn read(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<u8> {
        read_rgba8(device, queue, &self.texture, self.size)
    }
}

/// The quad-drawing pipeline that composites the stage.
#[derive(Debug)]
pub(super) struct Blit {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniforms: wgpu::Buffer,
    linear: wgpu::Sampler,
    nearest: wgpu::Sampler,
    white: wgpu::TextureView,
}

impl Blit {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self::with_format(device, queue, OUTPUT_FORMAT)
    }

    /// A blit drawing into images of `format`.
    pub(super) fn with_format(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
    ) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("stage blit"),
            source: wgpu::ShaderSource::Wgsl(BLIT_WGSL.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stage blit"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(48),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("stage blit"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("stage blit"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("stage quads"),
            size: QUAD_STRIDE * MAX_QUADS as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = |filter: wgpu::FilterMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("stage sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        let white = StageImage::new(device, [1, 1], "stage white");
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &white.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            // 1.0 as four half floats.
            &[0x00, 0x3c, 0x00, 0x3c, 0x00, 0x3c, 0x00, 0x3c],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        Self {
            pipeline,
            layout,
            uniforms,
            linear: sampler(wgpu::FilterMode::Linear),
            nearest: sampler(wgpu::FilterMode::Nearest),
            white: white.view,
        }
    }
}

/// One quad to draw: where (stage fractions), which part of the image,
/// and its tint and opacity.
struct Quad<'a> {
    image: &'a wgpu::TextureView,
    rect: [f32; 4],
    uv: [f32; 4],
    tint: [f32; 4],
    nearest: bool,
}

impl Quad<'_> {
    fn bytes(&self) -> Vec<u8> {
        self.rect
            .iter()
            .chain(&self.uv)
            .chain(&self.tint)
            .flat_map(|v| v.to_le_bytes())
            .collect()
    }
}

/// One layer's image and what it shows.
#[derive(Debug, Default)]
struct Slot {
    image: ImageState,
    shown: Option<(Document, [u32; 2], f32)>,
    used: bool,
}

/// An image made elsewhere that stands in for a layer: a texture, the part
/// of it to show (left, top, right, bottom as fractions) and its opacity.
#[derive(Clone, Copy, Debug)]
pub struct StandIn<'a> {
    /// The texture.
    pub view: &'a wgpu::TextureView,
    /// The part of it that fills the layer.
    pub uv: [f32; 4],
    /// Opacity, multiplied by the layer's.
    pub alpha: f32,
}

/// Renders some layers on behalf of the stage, off the frame: the live
/// Showcase's zoom ladder for deep views, which take seconds each.
pub trait Provider {
    /// Whether the provider renders `doc` at `px` instead of the stage.
    fn handles(&self, doc: &Document, px: [u32; 2]) -> bool;
    /// The finished image of exactly `doc` (colors aside) at `px`, if it
    /// has one; the stage keeps it and recolors it from then on.
    fn take_exact(&mut self, doc: &Document, px: [u32; 2]) -> Option<ImageState>;
    /// Images to show for `doc` at `px` until then (none: the layer stays
    /// empty).
    fn stand_ins(&self, doc: &Document, px: [u32; 2]) -> Vec<StandIn<'_>>;
}

/// Renders [`Picture`]s into one image (see the module notes).
#[derive(Debug)]
pub struct StageRenderer {
    /// The passes every layer renders with in turn (one set, so a shader
    /// compiles once however many layers use it).
    renderer: Renderer,
    slots: HashMap<u64, Slot>,
    blit: Blit,
    stage: Option<StageImage>,
    previous: Option<StageImage>,
}

/// What rendering a picture took.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StageStats {
    /// Layers rendered again (rather than reused or recolored).
    pub rendered: u32,
    /// Layers only recolored.
    pub recolored: u32,
}

/// `doc` moved so that its centre appears at `center_at` (fractions) of an
/// image of `size` pixels instead of in the middle.
pub fn positioned(doc: &Document, center_at: [f64; 2], size: [u32; 2]) -> Document {
    if center_at == [0.5, 0.5] || doc.drawn().is_some() {
        return doc.clone();
    }
    let [w, h] = [f64::from(size[0].max(1)), f64::from(size[1].max(1))];
    let step = doc.view.frame_height() / h;
    let offset = Complex::new(
        (0.5 - center_at[0]) * w * step,
        (center_at[1] - 0.5) * h * step,
    );
    let mut d = doc.clone();
    d.move_view(offset, d.view.mag);
    d
}

/// A layer's size in pixels on a stage of `size` at `quality`.
pub fn layer_size(layer: &Layer, size: [u32; 2], quality: f32) -> [u32; 2] {
    let [x0, y0, x1, y1] = layer.rect;
    let scale = (quality * layer.resolution).clamp(0.01, 1.0);
    let w = ((x1 - x0).max(0.0) * size[0] as f32 * scale)
        .round()
        .max(1.0);
    let h = ((y1 - y0).max(0.0) * size[1] as f32 * scale)
        .round()
        .max(1.0);
    [w as u32, h as u32]
}

impl StageRenderer {
    /// Creates the passes and the compositing pipeline.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self {
            renderer: Renderer::new(device, queue, &ff_color::Palette::default()),
            slots: HashMap::new(),
            blit: Blit::new(device, queue),
            stage: None,
            previous: None,
        }
    }

    /// Compiles the shaders `picture` needs, so its first frame does not
    /// wait for them (the player calls this a step ahead).
    pub fn warm(&mut self, device: &wgpu::Device, picture: &Picture, size: [u32; 2], quality: f32) {
        for layer in &picture.layers {
            let px = layer_size(layer, size, quality);
            self.renderer.warm(device, &layer.doc, px);
        }
    }

    /// The stage image, once something was rendered.
    pub fn image(&self) -> Option<&StageImage> {
        self.stage.as_ref()
    }

    /// Iterate passes so far, over every layer: what a "re-renders"
    /// readout counts.
    pub fn passes(&self) -> u64 {
        self.renderer.passes()
    }

    /// Keeps the stage image as it is now, as the frame the next step
    /// crossfades from.
    pub fn keep_as_previous(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let Some(stage) = &self.stage else {
            return;
        };
        let size = stage.size;
        if self.previous.as_ref().is_none_or(|p| p.size != size) {
            self.previous = Some(StageImage::new(device, size, "stage previous"));
        }
        let previous = self.previous.as_ref().expect("previous image");
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("stage keep"),
        });
        encoder.copy_texture_to_texture(
            stage.texture.as_image_copy(),
            previous.texture.as_image_copy(),
            wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
    }

    /// Renders `picture` into the stage image of `size` pixels, its layers
    /// at `quality` (a fraction of full resolution). Layers `provider`
    /// handles come from it rather than being rendered here.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        picture: &Picture,
        size: [u32; 2],
        quality: f32,
        mut provider: Option<&mut dyn Provider>,
    ) -> Result<StageStats, String> {
        let size = [size[0].max(1), size[1].max(1)];
        if self.stage.as_ref().is_none_or(|s| s.size != size) {
            self.stage = Some(StageImage::new(device, size, "stage"));
        }
        let mut stats = StageStats::default();
        for slot in self.slots.values_mut() {
            slot.used = false;
        }
        // Per layer: its size, its document as rendered, and whether it
        // waits for the provider.
        let mut plans = Vec::with_capacity(picture.layers.len());
        for layer in &picture.layers {
            let px = layer_size(layer, size, quality);
            let doc = positioned(&layer.doc, layer.center_at, px);
            let slot = self.slots.entry(layer.key).or_default();
            slot.used = true;
            let fill = if doc.drawn().is_some() {
                layer.fill
            } else {
                1.0
            };
            let same_image = |slot: &Slot| {
                slot.shown.as_ref().is_some_and(|(d, s, f)| {
                    *s == px && *f == fill && image_key(d) == image_key(&doc)
                })
            };
            let mut waiting = false;
            if !same_image(slot) {
                if let Some(p) = provider.as_deref_mut().filter(|p| p.handles(&doc, px)) {
                    match p.take_exact(&doc, px) {
                        Some(image) => {
                            slot.image = image;
                            // Colors aside it is the image: recolor below.
                            slot.shown = Some((image_key(&doc), px, fill));
                        }
                        None => {
                            slot.shown = None;
                            waiting = true;
                        }
                    }
                }
            }
            if !waiting {
                let unchanged = slot.shown.as_ref() == Some(&(doc.clone(), px, fill));
                if !unchanged {
                    self.renderer.swap_image(&mut slot.image);
                    let result = if same_image(slot)
                        && self.renderer.recolor_stage(device, queue, &doc, px)
                    {
                        stats.recolored += 1;
                        Ok(())
                    } else {
                        stats.rendered += 1;
                        self.renderer.render_stage(device, queue, &doc, px, fill)
                    };
                    self.renderer.swap_image(&mut slot.image);
                    result?;
                    slot.shown = Some((doc.clone(), px, fill));
                }
            }
            plans.push((px, doc, waiting));
        }
        self.slots.retain(|_, s| s.used);
        let mut quads = Vec::new();
        for (layer, (px, doc, waiting)) in picture.layers.iter().zip(&plans) {
            let alpha = layer.alpha.clamp(0.0, 1.0);
            if *waiting {
                if let Some(p) = provider.as_deref() {
                    for s in p.stand_ins(doc, *px) {
                        quads.push(Quad {
                            image: s.view,
                            rect: layer.rect,
                            uv: s.uv,
                            tint: [1.0, 1.0, 1.0, alpha * s.alpha.clamp(0.0, 1.0)],
                            nearest: false,
                        });
                    }
                }
                continue;
            }
            let Some(target) = self.slots.get(&layer.key).and_then(|s| s.image.output()) else {
                continue;
            };
            let (cw, ch) = target.capacity();
            quads.push(Quad {
                image: target.output_view(),
                rect: layer.rect,
                uv: [0.0, 0.0, px[0] as f32 / cw as f32, px[1] as f32 / ch as f32],
                tint: [1.0, 1.0, 1.0, alpha],
                nearest: layer.resolution < 1.0,
            });
        }
        if picture.previous > 0.0 {
            if let Some(prev) = &self.previous {
                quads.push(Quad {
                    image: &prev.view,
                    rect: [0.0, 0.0, 1.0, 1.0],
                    uv: [0.0, 0.0, 1.0, 1.0],
                    tint: [1.0, 1.0, 1.0, picture.previous.clamp(0.0, 1.0)],
                    nearest: false,
                });
            }
        }
        if picture.black > 0.0 {
            quads.push(Quad {
                image: &self.blit.white,
                rect: [0.0, 0.0, 1.0, 1.0],
                uv: [0.0, 0.0, 1.0, 1.0],
                tint: [0.0, 0.0, 0.0, picture.black.clamp(0.0, 1.0)],
                nearest: true,
            });
        }
        let stage = self.stage.as_ref().expect("stage image");
        draw_quads(device, queue, &self.blit, &stage.view, &quads);
        Ok(stats)
    }

    /// Reads the stage image back as 8-bit sRGB RGBA, row by row.
    pub fn read_rgba8(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Vec<u8>> {
        let stage = self.stage.as_ref()?;
        Some(read_rgba8(device, queue, &stage.texture, stage.size))
    }

    /// Copies the stage image into the top left of `frame` (a frame with
    /// the Notes panel beside the stage).
    pub fn copy_into(&self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &StageImage) {
        let Some(stage) = &self.stage else {
            return;
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("stage into frame"),
        });
        encoder.copy_texture_to_texture(
            stage.texture.as_image_copy(),
            frame.texture.as_image_copy(),
            wgpu::Extent3d {
                width: stage.size[0].min(frame.size[0]),
                height: stage.size[1].min(frame.size[1]),
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
    }
}

/// Copies the `uv` part of `image` into a new 8-bit texture of `size`
/// pixels (the zoom ladder keeps its rungs this way, at half the memory).
pub(super) fn to_rgba8(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    blit: &Blit,
    image: &wgpu::TextureView,
    uv: [f32; 4],
    size: [u32; 2],
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ladder rung"),
        size: wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let quad = Quad {
        image,
        rect: [0.0, 0.0, 1.0, 1.0],
        uv,
        tint: [1.0; 4],
        nearest: true,
    };
    draw_quads(device, queue, blit, &view, &[quad]);
    (texture, view)
}

/// Draws `quads` over a black `target`.
fn draw_quads(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    blit: &Blit,
    target: &wgpu::TextureView,
    quads: &[Quad],
) {
    let quads = &quads[..quads.len().min(MAX_QUADS)];
    for (i, q) in quads.iter().enumerate() {
        queue.write_buffer(&blit.uniforms, i as u64 * QUAD_STRIDE, &q.bytes());
    }
    let groups: Vec<wgpu::BindGroup> = quads
        .iter()
        .map(|q| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("stage quad"),
                layout: &blit.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &blit.uniforms,
                            offset: 0,
                            size: wgpu::BufferSize::new(48),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(q.image),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(if q.nearest {
                            &blit.nearest
                        } else {
                            &blit.linear
                        }),
                    },
                ],
            })
        })
        .collect();
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("stage composite"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("stage composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&blit.pipeline);
        for (i, group) in groups.iter().enumerate() {
            pass.set_bind_group(0, group, &[(i as u64 * QUAD_STRIDE) as u32]);
            pass.draw(0..4, 0..1);
        }
    }
    queue.submit([encoder.finish()]);
}

/// Reads a stage-format texture back as 8-bit RGBA (its values are already
/// sRGB-encoded).
pub fn read_rgba8(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    size: [u32; 2],
) -> Vec<u8> {
    const BYTES_PER_PIXEL: u32 = 8;
    let [w, h] = size;
    let unpadded = w * BYTES_PER_PIXEL;
    let padded =
        unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("stage readback"),
        size: u64::from(padded) * u64::from(h),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("stage readback"),
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    staging.map_async(wgpu::MapMode::Read, .., move |result| {
        let _ = tx.send(result);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let mapped = rx.recv().map(|r| r.is_ok()).unwrap_or(false);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    if !mapped {
        out.resize((w * h * 4) as usize, 0);
        return out;
    }
    if let Ok(data) = staging.get_mapped_range(..) {
        for row in 0..h as usize {
            let start = row * padded as usize;
            for px in data[start..start + unpadded as usize].chunks_exact(2) {
                let v = half::f16::from_le_bytes([px[0], px[1]]).to_f32();
                out.push((v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            }
        }
    }
    staging.unmap();
    out.resize((w * h * 4) as usize, 0);
    out
}
