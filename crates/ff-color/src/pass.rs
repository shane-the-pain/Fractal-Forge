// SPDX-License-Identifier: GPL-3.0-or-later

//! The GPU color pass.

use bytemuck::{Pod, Zeroable};
use ff_core::coloring::{classic_index, InsideMode, OutsideMode, CLASSIC_COLORS};
use ff_core::{PixelRecord, ProgramParams, RecordFlags};

use crate::Palette;

const SHADER: &str = include_str!("shaders/color.wgsl");

/// Most palette entries the GPU buffer holds.
pub const PALETTE_LEN: usize = Palette::MAX_LEN;

/// How records become palette positions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ColorMode {
    /// Fractint's coloring: whole iteration counts and the `inside=` and
    /// `outside=` modes, as palette indices without blending.
    Classic,
    /// The smooth iteration count.
    Smooth,
    /// `ln(smooth iteration)`: bands stay a similar width at every depth.
    #[default]
    LogSmooth,
    /// Distance to the set, estimated in pixels from the smooth count.
    Distance,
    /// The angle of `z` at escape (decomposition).
    Angle,
}

impl ColorMode {
    /// Every mode, for menus.
    pub const ALL: [ColorMode; 5] = [
        ColorMode::Classic,
        ColorMode::Smooth,
        ColorMode::LogSmooth,
        ColorMode::Distance,
        ColorMode::Angle,
    ];

    /// Name for menus.
    pub fn label(self) -> &'static str {
        match self {
            ColorMode::Classic => "Classic (Fractint)",
            ColorMode::Smooth => "Smooth",
            ColorMode::LogSmooth => "Log smooth",
            ColorMode::Distance => "Distance estimate",
            ColorMode::Angle => "Angle (decomposition)",
        }
    }

    /// Short name, for the command line and settings.
    pub fn key(self) -> &'static str {
        match self {
            ColorMode::Classic => "classic",
            ColorMode::Smooth => "smooth",
            ColorMode::LogSmooth => "log",
            ColorMode::Distance => "distance",
            ColorMode::Angle => "angle",
        }
    }

    /// Reads [`ColorMode::key`].
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.key() == key)
    }

    fn code(self) -> u32 {
        match self {
            ColorMode::Classic => 0,
            ColorMode::Smooth => 1,
            ColorMode::LogSmooth => 2,
            ColorMode::Distance => 3,
            ColorMode::Angle => 4,
        }
    }
}

/// Settings for the color pass: everything the user picks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorSettings {
    /// How records become palette positions.
    pub mode: ColorMode,
    /// Palette cycles per unit of the mapped value (smooth modes).
    pub density: f32,
    /// Palette offset, in cycles (smooth modes).
    pub offset: f32,
    /// Color cycling position, in palette entries.
    pub cycle: f32,
    /// Color for inside points in smooth modes when `inside` is a fixed color,
    /// sRGB-encoded.
    pub inside_color: [f32; 3],
    /// Fractint's `inside=`.
    pub inside: InsideMode,
    /// Fractint's `outside=` (classic mode).
    pub outside: OutsideMode,
    /// Fractint's `proximity=`, for `epscross` and `fmod`.
    pub proximity: f32,
    /// Classic mode cycles only palette indices `lo..=hi` (`cyclerange=`).
    pub cycle_range: [u32; 2],
    /// Darken pixels near the set using the distance estimate.
    pub edge_shading: bool,
}

impl Default for ColorSettings {
    /// The look of the GUI mockup.
    fn default() -> Self {
        Self {
            mode: ColorMode::LogSmooth,
            density: 1.25,
            offset: 0.15,
            cycle: 0.0,
            inside_color: [4.0 / 255.0, 4.0 / 255.0, 10.0 / 255.0],
            inside: InsideMode::default(),
            outside: OutsideMode::default(),
            proximity: ff_core::coloring::DEFAULT_PROXIMITY as f32,
            cycle_range: [1, 255],
            edge_shading: false,
        }
    }
}

/// Facts about the rendered image that the color pass needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorFrame {
    /// The iteration limit used.
    pub max_iter: u32,
    /// Degree of the iteration in `z` (2 for `z² + c`), for the distance estimate.
    pub degree: f32,
}

impl Default for ColorFrame {
    fn default() -> Self {
        Self {
            max_iter: 150,
            degree: 2.0,
        }
    }
}

impl ColorFrame {
    /// The frame facts for drawn fractals, whose records hold palette
    /// indices up to 255 (see `ff_render::GeometryPass`).
    pub const DRAWN: ColorFrame = ColorFrame {
        max_iter: 256,
        degree: 2.0,
    };

    /// The frame facts for records iterated with `params`.
    pub fn for_params(params: &ProgramParams) -> Self {
        Self {
            max_iter: params.effective_max_iter(),
            degree: params.smooth_degree.map_or(2.0, |d| d as f32),
        }
    }

    fn de_scale(&self) -> f32 {
        let d = if self.degree > 1.0 { self.degree } else { 2.0 };
        1.0 / (2.0 * d.ln())
    }
}

impl ColorSettings {
    /// The look drawn fractals open with. `indexed`: lines and per-map
    /// colors in Fractint's palette indices on color 0. Otherwise point
    /// densities run along the first half of the gradient, from faint (dark
    /// blue in "Forge") to dense (white-hot), on the dark inside color.
    pub fn drawn(indexed: bool) -> Self {
        if indexed {
            Self::classic(InsideMode::Color(0), OutsideMode::Iter)
        } else {
            Self {
                mode: ColorMode::Smooth,
                density: 0.47,
                offset: 0.05,
                inside: InsideMode::Color(0),
                ..Self::default()
            }
        }
    }

    /// Fractint's classic look: classic mode with these `inside=` and
    /// `outside=` settings and everything else at the defaults.
    pub fn classic(inside: InsideMode, outside: OutsideMode) -> Self {
        Self {
            mode: ColorMode::Classic,
            inside,
            outside,
            ..Self::default()
        }
    }

    /// Sets what the iterate pass must record for these settings: changing
    /// a setting that changes this re-iterates, any other change only
    /// re-colors.
    pub fn apply_tracks(&self, params: &mut ProgramParams) {
        let outside = if self.mode == ColorMode::Classic {
            self.outside
        } else {
            OutsideMode::Iter
        };
        params.track_for(self.inside, outside);
        params.proximity = f64::from(self.proximity);
    }

    /// How far [`Self::cycle`] moves before the image looks the same again,
    /// in palette entries: the cycle range in classic mode, the whole
    /// palette (`palette_len` entries) in the smooth modes. Color cycling
    /// movies loop seamlessly over whole turns of it.
    pub fn cycle_period(&self, palette_len: usize) -> f32 {
        if self.mode == ColorMode::Classic {
            let [lo, hi] = self.cycle_range;
            if hi > lo {
                (hi - lo + 1) as f32
            } else {
                1.0
            }
        } else {
            palette_len.max(1) as f32
        }
    }

    /// The classic cycling shift, in entries, within the cycle range.
    fn cycle_shift(&self) -> u32 {
        let [lo, hi] = self.cycle_range;
        if hi <= lo {
            return 0;
        }
        let len = f64::from(hi - lo + 1);
        f64::from(self.cycle).floor().rem_euclid(len) as u32
    }

    /// The classic index shown for classic index `i` once color cycling has
    /// moved the cycle range.
    pub fn cycled_index(&self, i: u32) -> u32 {
        let [lo, hi] = self.cycle_range;
        if hi > lo && (lo..=hi).contains(&i) {
            lo + (i - lo + self.cycle_shift()) % (hi - lo + 1)
        } else {
            i
        }
    }

    /// Which of `palette_len` palette entries shows classic index `i`.
    pub fn classic_entry_index(&self, i: u32, palette_len: usize) -> usize {
        let n = palette_len.max(1) as u32;
        (self.cycled_index(i) * n / CLASSIC_COLORS).min(n - 1) as usize
    }

    /// The palette entry shown for classic index `i`.
    fn classic_entry(&self, palette: &[[f32; 4]], i: u32) -> [f32; 3] {
        let e = palette[self.classic_entry_index(i, palette.len())];
        [e[0], e[1], e[2]]
    }

    /// CPU mirror of `color.wgsl`: the color of pixel `(x, y)` of a `size`
    /// image whose records are `records` (row-major), with `palette` as
    /// uploaded by [`ColorPass::set_palette`]. Used as the color pass oracle.
    pub fn shade_pixel(
        &self,
        palette: &[[f32; 4]],
        frame: &ColorFrame,
        records: &[PixelRecord],
        size: [u32; 2],
        x: u32,
        y: u32,
    ) -> [f32; 3] {
        if palette.is_empty() {
            return self.inside_color;
        }
        let rec = records[(y * size[0] + x) as usize];
        let escaped = rec.flags().contains(RecordFlags::ESCAPED);
        let data = rec.data();
        let classic = |inside: Option<InsideMode>| {
            classic_index(
                inside,
                self.outside,
                rec.count(),
                data,
                frame.max_iter,
                self.proximity,
            )
        };
        if self.mode == ColorMode::Classic {
            let i = classic(if escaped { None } else { Some(self.inside) });
            return self.classic_entry(palette, i);
        }
        if !escaped {
            if let InsideMode::Color(_) = self.inside {
                return self.inside_color;
            }
            let n = palette.len() as u32;
            let i = classic(Some(self.inside));
            let e = palette[(i * n / CLASSIC_COLORS).min(n - 1) as usize];
            return [e[0], e[1], e[2]];
        }
        let distance = || distance_px(records, size, x, y, frame.de_scale());
        let v = match self.mode {
            ColorMode::Smooth => rec.iter,
            ColorMode::LogSmooth => rec.iter.max(1e-3).ln(),
            ColorMode::Distance => (1.0 + distance()).log2(),
            ColorMode::Angle | ColorMode::Classic => {
                data[1].atan2(data[0]) / (2.0 * std::f32::consts::PI) + 0.5
            }
        };
        let t = v * self.density + self.offset + self.cycle / palette.len() as f32;
        let mut color = gradient_color(palette, t);
        if self.edge_shading {
            let k = smoothstep(distance());
            color = color.map(|c| c * (0.15 + 0.85 * k));
        }
        color
    }
}

fn smoothstep(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn gradient_color(palette: &[[f32; 4]], t: f32) -> [f32; 3] {
    let n = palette.len();
    let pos = (t - t.floor()) * n as f32;
    let base = pos.floor();
    let i0 = (base as usize).min(n - 1);
    let i1 = (i0 + 1) % n;
    let f = pos - base;
    std::array::from_fn(|k| palette[i0][k] + (palette[i1][k] - palette[i0][k]) * f)
}

/// The smooth count at a pixel (clamped to the image), or -1 if it is inside.
fn iter_at(records: &[PixelRecord], size: [u32; 2], x: i64, y: i64) -> f32 {
    let xx = x.clamp(0, i64::from(size[0]) - 1) as usize;
    let yy = y.clamp(0, i64::from(size[1]) - 1) as usize;
    let r = records[yy * size[0] as usize + xx];
    if r.flags().contains(RecordFlags::ESCAPED) && !r.is_empty() {
        r.iter
    } else {
        -1.0
    }
}

/// Distance estimate in pixels (see `distance_px` in `color.wgsl`).
fn distance_px(records: &[PixelRecord], size: [u32; 2], x: u32, y: u32, scale: f32) -> f32 {
    let (x, y) = (i64::from(x), i64::from(y));
    let (w, h) = (i64::from(size[0]), i64::from(size[1]));
    let (x0, x1) = ((x - 1).max(0), (x + 1).min(w - 1));
    let (y0, y1) = ((y - 1).max(0), (y + 1).min(h - 1));
    let l = iter_at(records, size, x0, y);
    let r = iter_at(records, size, x1, y);
    let u = iter_at(records, size, x, y0);
    let d = iter_at(records, size, x, y1);
    if l < 0.0 || r < 0.0 || u < 0.0 || d < 0.0 {
        return 0.0;
    }
    let gx = if x1 > x0 {
        (r - l) / (x1 - x0) as f32
    } else {
        0.0
    };
    let gy = if y1 > y0 {
        (d - u) / (y1 - y0) as f32
    } else {
        0.0
    };
    let g = (gx * gx + gy * gy).sqrt();
    scale / g.max(1e-6)
}

/// Matches `struct ColorParams` in `color.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ParamsUniform {
    size: [u32; 2],
    palette_len: u32,
    mode: u32,
    density: f32,
    offset: f32,
    cycle_t: f32,
    de_scale: f32,
    inside_color: [f32; 4],
    inside_mode: u32,
    inside_index: u32,
    outside_mode: u32,
    outside_index: u32,
    max_iter: u32,
    proximity: f32,
    range_lo: u32,
    range_hi: u32,
    cycle_shift: u32,
    options: u32,
    row_offset: u32,
    row_end: u32,
    col_offset: u32,
    col_end: u32,
    ring: [u32; 2],
}

/// What the color pass reads and writes: a render target's records and its
/// output texture.
#[derive(Clone, Copy, Debug)]
pub struct ColorTarget<'a> {
    /// The records, kept from [`Self::ring`] on.
    pub records: &'a wgpu::Buffer,
    /// Where the colors go, the image's pixel `(0, 0)` at its top-left.
    pub output: &'a wgpu::TextureView,
    /// Must change whenever `records` or `output` is reallocated or replaced
    /// (use `RenderTarget::generation`): the pass keeps a bind group for it.
    pub key: u64,
    /// Where pixel `(0, 0)` is kept in `records`: pixel `(x, y)` of a `w × h`
    /// image is record `((y + ring[1]) mod h) · w + (x + ring[0]) mod w`
    /// (`RenderTarget::ring`; a pan moves it). `[0, 0]` is plain row order.
    pub ring: [u32; 2],
}

impl<'a> From<(&'a wgpu::Buffer, &'a wgpu::TextureView, u64)> for ColorTarget<'a> {
    /// Records in plain row order.
    fn from((records, output, key): (&'a wgpu::Buffer, &'a wgpu::TextureView, u64)) -> Self {
        Self {
            records,
            output,
            key,
            ring: [0, 0],
        }
    }
}

/// Compute pipeline, palette buffer and uniforms for the color pass.
#[derive(Debug)]
pub struct ColorPass {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    palette: wgpu::Buffer,
    palette_len: u32,
    bind_group: Option<(u64, wgpu::BindGroup)>,
}

impl ColorPass {
    /// Compiles the shader and uploads `palette`.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, palette: &Palette) -> Self {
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
        let palette_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("palette"),
            size: (PALETTE_LEN * std::mem::size_of::<[f32; 4]>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut pass = Self {
            pipeline,
            layout,
            uniform,
            palette: palette_buffer,
            palette_len: 1,
            bind_group: None,
        };
        pass.set_palette(queue, palette);
        pass
    }

    /// Replaces the palette. Cheap: no re-iteration, just a new color pass.
    pub fn set_palette(&mut self, queue: &wgpu::Queue, palette: &Palette) {
        let colors = palette.to_gpu();
        self.palette_len = colors.len() as u32;
        queue.write_buffer(&self.palette, 0, bytemuck::cast_slice(&colors));
    }

    fn uniform_for(
        &self,
        size: [u32; 2],
        settings: &ColorSettings,
        frame: &ColorFrame,
    ) -> ParamsUniform {
        let [r, g, b] = settings.inside_color;
        let index = |m: InsideMode| match m {
            InsideMode::Color(i) => u32::from(i),
            _ => 0,
        };
        let outside_index = match settings.outside {
            OutsideMode::Color(i) => u32::from(i),
            _ => 0,
        };
        ParamsUniform {
            size,
            palette_len: self.palette_len,
            mode: settings.mode.code(),
            density: settings.density,
            offset: settings.offset,
            cycle_t: settings.cycle / self.palette_len as f32,
            de_scale: frame.de_scale(),
            inside_color: [r, g, b, 1.0],
            inside_mode: settings.inside.code(),
            inside_index: index(settings.inside),
            outside_mode: settings.outside.code(),
            outside_index,
            max_iter: frame.max_iter,
            proximity: settings.proximity,
            range_lo: settings.cycle_range[0],
            range_hi: settings.cycle_range[1],
            cycle_shift: settings.cycle_shift(),
            options: u32::from(settings.edge_shading),
            row_offset: 0,
            row_end: size[1],
            col_offset: 0,
            col_end: size[0],
            ring: [0, 0],
        }
    }

    /// Records the color pass into `encoder`.
    ///
    /// `records` (in plain row order) and `output` come from the same render
    /// target; `target_key` must change whenever they are reallocated (use
    /// `RenderTarget::generation`). Uploads `settings` with
    /// `queue.write_buffer`, so encode at most one color pass per queue
    /// submission. [`Self::encode_rows`] takes a [`ColorTarget`] whose
    /// records wrap around.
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
        frame: &ColorFrame,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        self.encode_rows(
            device,
            queue,
            encoder,
            (records, output, target_key),
            size,
            0..size[1],
            settings,
            frame,
            timestamp_writes,
        );
    }

    /// [`Self::encode`] for the rows `rows` only; the rest of the output
    /// keeps what it had. A progressive render colors each band of rows as
    /// it is iterated rather than the whole image every time. Distance
    /// shading reads the rows on either side of a pixel, so after a band
    /// comes in, color from the row above it.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_rows<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: impl Into<ColorTarget<'a>>,
        size: [u32; 2],
        rows: std::ops::Range<u32>,
        settings: &ColorSettings,
        frame: &ColorFrame,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        self.encode_rect(
            device,
            queue,
            encoder,
            target,
            size,
            [rows, 0..size[0]],
            settings,
            frame,
            timestamp_writes,
        );
    }

    /// [`Self::encode_rows`] for a rectangle `[rows, cols]` of the image (the
    /// strips a pan exposes, and the pixels next to them).
    #[allow(clippy::too_many_arguments)]
    pub fn encode_rect<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: impl Into<ColorTarget<'a>>,
        size: [u32; 2],
        [rows, cols]: [std::ops::Range<u32>; 2],
        settings: &ColorSettings,
        frame: &ColorFrame,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let ColorTarget {
            records,
            output,
            key: target_key,
            ring,
        } = target.into();
        let rows = rows.start.min(size[1])..rows.end.min(size[1]).max(rows.start.min(size[1]));
        let cols = cols.start.min(size[0])..cols.end.min(size[0]).max(cols.start.min(size[0]));
        let mut uniform = self.uniform_for(size, settings, frame);
        uniform.row_offset = rows.start;
        uniform.row_end = rows.end;
        uniform.col_offset = cols.start;
        uniform.col_end = cols.end;
        uniform.ring = ring;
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

        // The pass is recorded even with no rows, so timestamps get written.
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("color pass"),
            timestamp_writes,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        let (width, height) = (cols.end - cols.start, rows.end - rows.start);
        if width > 0 && height > 0 {
            pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::ir::COUNT_SHIFT;

    #[test]
    fn uniform_matches_wgsl_layout() {
        assert_eq!(std::mem::size_of::<ParamsUniform>(), 112);
        assert_eq!(std::mem::offset_of!(ParamsUniform, inside_color), 32);
        assert_eq!(std::mem::offset_of!(ParamsUniform, inside_mode), 48);
        assert_eq!(std::mem::offset_of!(ParamsUniform, options), 84);
        assert_eq!(std::mem::offset_of!(ParamsUniform, row_offset), 88);
        assert_eq!(std::mem::offset_of!(ParamsUniform, row_end), 92);
        assert_eq!(std::mem::offset_of!(ParamsUniform, col_offset), 96);
        assert_eq!(std::mem::offset_of!(ParamsUniform, col_end), 100);
        // vec2<u32> aligns to 8 bytes.
        assert_eq!(std::mem::offset_of!(ParamsUniform, ring), 104);
    }

    #[test]
    fn shader_parses_and_validates() {
        let module = wgpu::naga::front::wgsl::parse_str(SHADER).expect("WGSL parses");
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("WGSL validates");
    }

    fn escaped(count: u32, iter: f32, z: [f32; 2]) -> PixelRecord {
        PixelRecord::new(iter, z, RecordFlags::ESCAPED | (count << COUNT_SHIFT))
    }

    fn inside(z: [f32; 2]) -> PixelRecord {
        PixelRecord::new(-1.0, z, RecordFlags::MAX_ITER | (150 << COUNT_SHIFT))
    }

    #[test]
    fn smooth_mode_follows_the_palette() {
        let palette = Palette::default().to_gpu();
        let s = ColorSettings {
            mode: ColorMode::Smooth,
            density: 1.0,
            offset: 0.0,
            ..ColorSettings::default()
        };
        let frame = ColorFrame::default();
        let n = palette.len() as f32;
        let recs = [inside([0.0, 0.0]), escaped(3, 10.5 / n, [3.0, 0.0])];
        assert_eq!(
            s.shade_pixel(&palette, &frame, &recs, [2, 1], 0, 0),
            s.inside_color
        );
        let mid = s.shade_pixel(&palette, &frame, &recs, [2, 1], 1, 0);
        for k in 0..3 {
            let want = (palette[10][k] + palette[11][k]) / 2.0;
            assert!((mid[k] - want).abs() < 1e-5);
        }
    }

    #[test]
    fn classic_mode_uses_fractint_indices_and_cycles_in_range() {
        let palette = Palette::vga().to_gpu();
        let rgb = |i: usize| [palette[i][0], palette[i][1], palette[i][2]];
        let mut s = ColorSettings {
            mode: ColorMode::Classic,
            ..ColorSettings::default()
        };
        let frame = ColorFrame::default();
        let recs = [inside([0.0, 0.0]), escaped(37, 37.4, [3.0, 0.0])];
        let shade = |s: &ColorSettings, x| s.shade_pixel(&palette, &frame, &recs, [2, 1], x, 0);
        // Default inside=1 is VGA blue; outside=iter uses the count.
        assert_eq!(shade(&s, 0), rgb(1));
        assert_eq!(shade(&s, 1), rgb(37));
        s.cycle = 3.0;
        assert_eq!(shade(&s, 1), rgb(40));
        s.cycle = 3.0 + 255.0;
        assert_eq!(shade(&s, 1), rgb(40));
        s.cycle_range = [100, 200];
        assert_eq!(shade(&s, 1), rgb(37));
        s.inside = InsideMode::Color(0);
        assert_eq!(shade(&s, 0), rgb(0));
    }

    #[test]
    fn a_cycle_period_brings_the_image_back() {
        let vga = Palette::vga();
        let palette = vga.to_gpu();
        let frame = ColorFrame::default();
        let recs = [escaped(37, 37.4, [3.0, 0.0]), escaped(9, 9.7, [2.5, 0.5])];
        for mode in ColorMode::ALL {
            let mut s = ColorSettings {
                mode,
                ..ColorSettings::default()
            };
            s.cycle_range = [10, 99];
            let period = s.cycle_period(vga.len());
            let expect = if mode == ColorMode::Classic {
                90.0
            } else {
                256.0
            };
            assert_eq!(period, expect, "{mode:?}");
            for x in 0..2 {
                s.cycle = 5.0;
                let before = s.shade_pixel(&palette, &frame, &recs, [2, 1], x, 0);
                s.cycle = 5.0 + 3.0 * period;
                let after = s.shade_pixel(&palette, &frame, &recs, [2, 1], x, 0);
                for k in 0..3 {
                    assert!((before[k] - after[k]).abs() < 1e-4, "{mode:?}");
                }
            }
        }
        let s = ColorSettings {
            mode: ColorMode::Classic,
            cycle_range: [5, 5],
            ..ColorSettings::default()
        };
        assert_eq!(s.cycle_period(256), 1.0);
    }

    #[test]
    fn distance_is_zero_next_to_the_set_and_grows_outward() {
        let size = [5, 1];
        let recs: Vec<PixelRecord> = [-1.0, 9.0, 8.0, 7.0, 6.0]
            .iter()
            .map(|&v| {
                if v < 0.0 {
                    inside([0.0, 0.0])
                } else {
                    escaped(v as u32, v, [2.0, 0.0])
                }
            })
            .collect();
        let scale = ColorFrame::default().de_scale();
        assert_eq!(distance_px(&recs, size, 1, 0, scale), 0.0);
        let far = distance_px(&recs, size, 3, 0, scale);
        assert!((far - scale).abs() < 1e-6, "{far}");
    }

    #[test]
    fn modes_have_keys() {
        for m in ColorMode::ALL {
            assert_eq!(ColorMode::from_key(m.key()), Some(m));
        }
        assert_eq!(ColorSettings::default().mode, ColorMode::LogSmooth);
    }
}
