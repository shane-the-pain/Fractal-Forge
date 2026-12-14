// SPDX-License-Identifier: GPL-3.0-or-later

//! The perturbation iterate pass for deep zoom (SPEC.md, "Deep-zoom details").
//!
//! [`ff_core::deep`] computes the reference orbit and the bilinear
//! approximation table on the CPU; [`PerturbPass`] uploads them and runs
//! `perturb_main.wgsl`, in `f32` or floatexp. Images are dispatched in bands of
//! rows, one submission each, so no single GPU command runs for long.
//! [`PerturbPass::render`] does a whole image: reference, bands, then glitch
//! correction with new references until no glitched pixel is left.

use std::ops::Range;
use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use ff_core::bigfix::BigComplex;
use ff_core::deep::{
    self, BlaTable, DeepFormula, DeepInit, DeepSettings, PerturbOptions, Reference, BLA_EPSILON,
    GLITCH_LOG2,
};
use ff_core::ir::{BailoutTest, ProgramParams};
use ff_core::{FeComplex, InsideTrack, OutsideTrack, PixelMap, PixelRecord, RecordFlags};

use crate::codegen::{validate, CodegenError, COMMON};
use crate::readback::map_and_copy;
use crate::{read_records, workgroups_for, BatchSizer, RenderTarget};

const PARAMS_WGSL: &str = include_str!("shaders/perturb_params.wgsl");
const F32_WGSL: &str = include_str!("shaders/perturb_f32.wgsl");
const FLOATEXP_WGSL: &str = include_str!("shaders/perturb_floatexp.wgsl");
const MAIN_WGSL: &str = include_str!("shaders/perturb_main.wgsl");

const OPT_BLA: u32 = 1;
const OPT_REBASE: u32 = 2;
const OPT_GLITCH_CHECK: u32 = 4;
const OPT_ONLY_GLITCHED: u32 = 8;
const OPT_SMOOTH: u32 = 16;
/// Levels per segment in the level index (`MAX_LEVELS` in the shader).
const MAX_LEVELS: usize = 32;

/// Rows per dispatch: small enough that one band stays well under a second
/// even at 100,000 iterations on a laptop GPU.
pub const BAND_ROWS: u32 = 64;

/// Pixels in the first band of a shared GPU's render (see
/// [`PerturbPass::share_gpu`]): a few rows, until the GPU's pace is known.
const SHARED_FIRST_BAND: u64 = 1 << 13;

/// The shader source: `floatexp` selects floatexp deltas instead of `f32`.
pub fn perturb_source(floatexp: bool) -> String {
    let numbers = if floatexp { FLOATEXP_WGSL } else { F32_WGSL };
    format!("{PARAMS_WGSL}\n{COMMON}\n{numbers}\n{MAIN_WGSL}")
}

/// Everything one deep-zoom dispatch needs besides the reference.
#[derive(Clone, Debug, PartialEq)]
pub struct PerturbParams {
    /// The formula and its settings.
    pub settings: DeepSettings,
    /// Where the pixels are: sizes and steps (the centre is ignored; see
    /// `offset`).
    pub map: PixelMap,
    /// Image centre minus reference point.
    pub offset: FeComplex,
    /// Degree for smooth colouring, if smooth.
    pub smooth_degree: Option<f64>,
    /// Refinements used.
    pub options: PerturbOptions,
    /// Floatexp deltas (needed once pixels are below about 1e-30).
    pub floatexp: bool,
}

impl PerturbParams {
    /// Settings for the built-in type `type_name` with `program` over `map`,
    /// the reference at the image centre, or why there are none: only the
    /// types [`DeepFormula::for_builtin`] knows have a deep mode, and only
    /// with coloring that needs nothing but the final `z`.
    pub fn for_type(
        type_name: &str,
        program: &ProgramParams,
        map: PixelMap,
        floatexp: bool,
    ) -> Result<Self, String> {
        let formula = DeepFormula::for_builtin(type_name).ok_or_else(|| {
            format!(
                "`{type_name}` has no deep-zoom mode yet (mandel, julia, mandel4 and julia4 do)"
            )
        })?;
        if program.inside_track != InsideTrack::FinalZ
            || program.outside_track != OutsideTrack::FinalZ
        {
            return Err(
                "this inside= or outside= mode follows the whole orbit, which deep zoom does not keep"
                    .into(),
            );
        }
        Ok(Self {
            settings: DeepSettings {
                formula,
                p1: program.p[0],
                max_iter: program.effective_max_iter(),
                bailout: program.bailout,
                bailout_test: program.bailout_test,
            },
            map,
            offset: FeComplex::ZERO,
            smooth_degree: program.smooth_degree,
            options: PerturbOptions::default(),
            floatexp,
        })
    }
}

/// Matches `struct Params` in `perturb_params.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ParamsUniform {
    size: [u32; 2],
    max_iter: u32,
    options: u32,
    row_offset: u32,
    row_count: u32,
    degree: u32,
    init_kind: u32,
    bailout_test: u32,
    bailout: f32,
    smooth_degree: f32,
    glitch_log2: f32,
    p1: [f32; 2],
    ref_c: [f32; 2],
    offset_m: [f32; 2],
    offset_e: i32,
    julia: u32,
    step_x_m: [f32; 2],
    step_x_e: i32,
    start_m: u32,
    step_y_m: [f32; 2],
    step_y_e: i32,
    start_base: u32,
    start_len: u32,
    start_first: u32,
    start_levels: u32,
    zero_base: u32,
    zero_len: u32,
    zero_first: u32,
    zero_levels: u32,
    col_offset: u32,
    col_count: u32,
    _pad: u32,
    ring: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct RefValue {
    m: [f32; 2],
    e: i32,
    _pad: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct BlaEntry {
    a: [f32; 2],
    a_e: i32,
    r_log2: f32,
    b: [f32; 2],
    b_e: i32,
    _pad: i32,
}

/// What the uploaded reference looks like, for the uniform.
#[derive(Clone, Copy, Debug)]
struct Uploaded {
    orbit: OrbitShape,
    start_levels: u32,
    zero_levels: u32,
}

/// Where an orbit's segments are, and its point.
#[derive(Clone, Copy, Debug)]
struct OrbitShape {
    reference: deep::Segment,
    start_m: u32,
    zero: deep::Segment,
    point: ff_core::Complex,
}

/// A reference orbit in the GPU's layout. Making one converts every value,
/// so a caller that must not stall makes it on another thread.
#[derive(Clone, Debug)]
pub struct GpuOrbit {
    values: Vec<RefValue>,
    shape: OrbitShape,
}

impl GpuOrbit {
    /// `reference` in the GPU's layout.
    pub fn new(reference: &Reference) -> Self {
        Self {
            values: reference
                .values
                .iter()
                .map(|v| {
                    let (m, e) = v.to_gpu();
                    RefValue { m, e, _pad: 0 }
                })
                .collect(),
            shape: OrbitShape {
                reference: reference.start,
                start_m: reference.start_m,
                zero: reference.zero,
                point: reference.point.to_complex(),
            },
        }
    }
}

/// An approximation table in the GPU's layout (see [`GpuOrbit`]).
#[derive(Clone, Debug)]
pub struct GpuTable {
    entries: Vec<BlaEntry>,
    levels: Vec<[u32; 2]>,
    start_levels: u32,
    zero_levels: u32,
}

impl GpuTable {
    /// `table` in the GPU's layout.
    pub fn new(table: &BlaTable) -> Self {
        let entries = table
            .entries
            .iter()
            .map(|b| {
                let (a, a_e) = b.a.to_gpu();
                let (bm, b_e) = b.b.to_gpu();
                let r = b.r.log2();
                BlaEntry {
                    a,
                    a_e,
                    r_log2: if r.is_finite() { r as f32 } else { -1e30 },
                    b: bm,
                    b_e,
                    _pad: 0,
                }
            })
            .collect();
        let mut levels = vec![[0u32; 2]; 2 * MAX_LEVELS];
        for (si, segment_levels) in table.levels.iter().enumerate() {
            for (k, &(offset, count)) in segment_levels.iter().take(MAX_LEVELS).enumerate() {
                levels[si * MAX_LEVELS + k] = [offset, count];
            }
        }
        Self {
            entries,
            levels,
            start_levels: table.levels[0].len().min(MAX_LEVELS) as u32,
            zero_levels: table.levels[1].len().min(MAX_LEVELS) as u32,
        }
    }
}

fn storage_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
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

/// How a deep render went.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeepOutcome {
    /// References used (1 plus one per glitch-correction round).
    pub references: u32,
    /// Glitched pixels after the first reference.
    pub glitched_first: u32,
    /// Glitched pixels left at the end.
    pub glitched_left: u32,
    /// CPU time for reference orbits and approximation tables, ms.
    pub reference_ms: f64,
    /// Wall time for the whole image, ms.
    pub total_ms: f64,
}

/// Compute pipelines and buffers for the perturbation pass.
#[derive(Debug)]
pub struct PerturbPass {
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    pipelines: [Option<wgpu::ComputePipeline>; 2],
    uniform: wgpu::Buffer,
    refs: wgpu::Buffer,
    blas: wgpu::Buffer,
    levels: wgpu::Buffer,
    counters: wgpu::Buffer,
    uploaded: Option<Uploaded>,
    upload_generation: u64,
    bind_group: Option<((u64, u64), wgpu::BindGroup)>,
    dispatches: u64,
    /// Bands sized to a time on a GPU shared with a window (see
    /// [`PerturbPass::share_gpu`]); `None` for bands of [`BAND_ROWS`].
    band_sizer: Option<BatchSizer>,
}

fn new_storage(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    extra: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(16),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | extra,
        mapped_at_creation: false,
    })
}

impl PerturbPass {
    /// Creates the layouts and buffers; shaders are compiled on first use.
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("perturb bind group layout"),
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
                storage_entry(1, false),
                storage_entry(2, true),
                storage_entry(3, true),
                storage_entry(4, true),
                storage_entry(5, false),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("perturb pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("perturb params"),
            size: std::mem::size_of::<ParamsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let none = wgpu::BufferUsages::empty();
        Self {
            refs: new_storage(device, "perturb reference", 16, none),
            blas: new_storage(device, "perturb approximations", 32, none),
            levels: new_storage(
                device,
                "perturb approximation levels",
                (2 * MAX_LEVELS * 8) as u64,
                none,
            ),
            counters: new_storage(device, "perturb counters", 16, wgpu::BufferUsages::COPY_SRC),
            layout,
            pipeline_layout,
            pipelines: [None, None],
            uniform,
            uploaded: None,
            upload_generation: 0,
            bind_group: None,
            dispatches: 0,
            band_sizer: None,
        }
    }

    /// Sizes [`PerturbPass::render`]'s bands to take about `target_ms` each
    /// instead of [`BAND_ROWS`] rows, for work in the background on a GPU
    /// that also draws a window: a long dispatch would hold the window's
    /// frames back until it ends.
    pub fn share_gpu(&mut self, target_ms: f64) {
        self.band_sizer = Some(BatchSizer::starting_at(SHARED_FIRST_BAND, target_ms));
    }

    /// Compiles both shaders now rather than on first use.
    pub fn prepare(&mut self, device: &wgpu::Device) -> Result<(), CodegenError> {
        self.pipeline(device, false)?;
        self.pipeline(device, true)?;
        Ok(())
    }

    fn pipeline(
        &mut self,
        device: &wgpu::Device,
        floatexp: bool,
    ) -> Result<wgpu::ComputePipeline, CodegenError> {
        let slot = usize::from(floatexp);
        if let Some(p) = &self.pipelines[slot] {
            return Ok(p.clone());
        }
        let source = perturb_source(floatexp);
        validate(&source)?;
        let label = if floatexp {
            "perturbation (floatexp)"
        } else {
            "perturbation (f32)"
        };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(label),
            layout: Some(&self.pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        self.pipelines[slot] = Some(pipeline.clone());
        Ok(pipeline)
    }

    /// Uploads a reference orbit and its approximation table.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        reference: &Reference,
        table: &BlaTable,
    ) {
        let orbit = GpuOrbit::new(reference);
        self.upload_gpu(device, queue, Some(&orbit), &GpuTable::new(table));
    }

    /// Uploads `table`, made ready on another thread, and `orbit` with it;
    /// with `orbit` `None` the table is for the orbit the pass holds, which
    /// stays. Writing them is all that is left to do here.
    ///
    /// # Panics
    /// If `orbit` is `None` and the pass holds no orbit.
    pub fn upload_gpu(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        orbit: Option<&GpuOrbit>,
        table: &GpuTable,
    ) {
        let grow = |buf: &mut wgpu::Buffer, label: &str, bytes: &[u8]| {
            if (bytes.len() as u64) > buf.size() {
                *buf = new_storage(
                    device,
                    label,
                    (bytes.len() as u64).next_power_of_two(),
                    wgpu::BufferUsages::empty(),
                );
                true
            } else {
                false
            }
        };
        let mut regrown = false;
        if let Some(orbit) = orbit {
            regrown |= grow(
                &mut self.refs,
                "perturb reference",
                bytemuck::cast_slice(&orbit.values),
            );
        }
        regrown |= grow(
            &mut self.blas,
            "perturb approximations",
            bytemuck::cast_slice(&table.entries),
        );
        if regrown {
            self.bind_group = None;
        }
        if let Some(orbit) = orbit.filter(|o| !o.values.is_empty()) {
            queue.write_buffer(&self.refs, 0, bytemuck::cast_slice(&orbit.values));
        }
        if !table.entries.is_empty() {
            queue.write_buffer(&self.blas, 0, bytemuck::cast_slice(&table.entries));
        }
        queue.write_buffer(&self.levels, 0, bytemuck::cast_slice(&table.levels));
        self.upload_generation += 1;
        let held = match orbit {
            Some(o) => o.shape,
            None => self.uploaded.expect("an orbit for the table").orbit,
        };
        self.uploaded = Some(Uploaded {
            orbit: held,
            start_levels: table.start_levels,
            zero_levels: table.zero_levels,
        });
    }

    fn uniform(
        &self,
        params: &PerturbParams,
        rows: &Range<u32>,
        only_glitched: bool,
    ) -> ParamsUniform {
        let up = self.uploaded.expect("upload a reference first");
        let s = &params.settings;
        let mut options = 0;
        if params.options.bla {
            options |= OPT_BLA;
        }
        if params.options.rebase {
            options |= OPT_REBASE;
        }
        if params.options.glitch_check {
            options |= OPT_GLITCH_CHECK;
        }
        if only_glitched {
            options |= OPT_ONLY_GLITCHED;
        }
        if params.smooth_degree.is_some() {
            options |= OPT_SMOOTH;
        }
        let (offset_m, offset_e) = params.offset.to_gpu();
        let (step_x_m, step_x_e) = FeComplex::from_complex(params.map.step_x).to_gpu();
        let (step_y_m, step_y_e) = FeComplex::from_complex(params.map.step_y).to_gpu();
        let test = BailoutTest::ALL
            .iter()
            .position(|t| *t == s.bailout_test)
            .unwrap_or(0) as u32;
        ParamsUniform {
            size: params.map.size,
            max_iter: s.max_iter,
            options,
            row_offset: rows.start,
            row_count: rows.end - rows.start,
            degree: s.formula.degree,
            init_kind: u32::from(s.formula.init == DeepInit::PixelPowerPlusP1),
            bailout_test: test,
            bailout: s.bailout as f32,
            smooth_degree: params.smooth_degree.unwrap_or(0.0) as f32,
            glitch_log2: GLITCH_LOG2 as f32,
            p1: [s.p1.re as f32, s.p1.im as f32],
            ref_c: [up.orbit.point.re as f32, up.orbit.point.im as f32],
            offset_m,
            offset_e,
            julia: u32::from(s.formula.julia),
            step_x_m,
            step_x_e,
            start_m: up.orbit.start_m,
            step_y_m,
            step_y_e,
            start_base: up.orbit.reference.base,
            start_len: up.orbit.reference.len,
            start_first: up.orbit.reference.bla_first,
            start_levels: up.start_levels,
            zero_base: up.orbit.zero.base,
            zero_len: up.orbit.zero.len,
            zero_first: up.orbit.zero.bla_first,
            zero_levels: up.zero_levels,
            col_offset: 0,
            col_count: params.map.size[0],
            _pad: 0,
            ring: [0, 0],
        }
    }

    /// Clears the glitch counter (before a pass whose glitches you will count).
    pub fn reset_glitch_count(&self, queue: &wgpu::Queue) {
        queue.write_buffer(&self.counters, 0, &[0u8; 16]);
    }

    /// Pixels flagged as glitched since the last reset (blocking).
    pub fn glitch_count(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> u32 {
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("perturb counters readback"),
            size: 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("perturb counters readback"),
        });
        encoder.copy_buffer_to_buffer(&self.counters, 0, &staging, 0, 16);
        queue.submit([encoder.finish()]);
        let bytes = map_and_copy(device, &staging);
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    }

    /// Records the pass for `rows` of the image into `encoder`. Writes the
    /// uniform buffer, so encode one band per queue submission.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &RenderTarget,
        params: &PerturbParams,
        rows: Range<u32>,
        only_glitched: bool,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) -> Result<(), CodegenError> {
        let cols = 0..params.map.size[0];
        self.encode_rect(
            device,
            queue,
            encoder,
            target,
            params,
            [rows, cols],
            only_glitched,
            timestamp_writes,
        )
    }

    /// [`Self::encode`] for part of the rows: `[rows, cols]` of the image
    /// (the strips a pan exposes).
    #[allow(clippy::too_many_arguments)]
    pub fn encode_rect(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &RenderTarget,
        params: &PerturbParams,
        [rows, cols]: [Range<u32>; 2],
        only_glitched: bool,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) -> Result<(), CodegenError> {
        let [w, h] = params.map.size;
        assert!(target.fits(w, h), "image {w}×{h} exceeds the target");
        let col_start = cols.start.min(w);
        let cols = col_start..cols.end.min(w).max(col_start);
        let pipeline = self.pipeline(device, params.floatexp)?;
        let mut uniform = self.uniform(params, &rows, only_glitched);
        uniform.col_offset = cols.start;
        uniform.col_count = cols.end - cols.start;
        uniform.ring = target.ring();
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let key = (target.generation(), self.upload_generation);
        if self.bind_group.as_ref().map(|(k, _)| *k) != Some(key) {
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("perturb bind group"),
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
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.refs.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.blas.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: self.levels.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: self.counters.as_entire_binding(),
                    },
                ],
            });
            self.bind_group = Some((key, bind_group));
        }
        let Some((_, bind_group)) = &self.bind_group else {
            unreachable!("bind group created above")
        };
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("perturbation iterate"),
            timestamp_writes,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        let (gx, gy) = workgroups_for(cols.end - cols.start, rows.end - rows.start);
        if gx > 0 && gy > 0 {
            pass.dispatch_workgroups(gx, gy, 1);
        }
        self.dispatches += 1;
        Ok(())
    }

    /// How many bands have been dispatched so far.
    pub fn dispatch_count(&self) -> u64 {
        self.dispatches
    }

    /// Counts uploads: a caller that notes it after uploading a reference
    /// can tell later whether the pass still holds that one.
    pub fn upload_generation(&self) -> u64 {
        self.upload_generation
    }

    /// Dispatches every band of the image, one submission each, and waits.
    fn run_bands(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &RenderTarget,
        params: &PerturbParams,
        only_glitched: bool,
    ) -> Result<(), CodegenError> {
        let [w, h] = params.map.size;
        let mut row = 0;
        while row < h {
            let rows = self
                .band_sizer
                .as_ref()
                .map_or(BAND_ROWS, |s| s.rows(w).clamp(1, BAND_ROWS));
            let end = (row + rows).min(h);
            let started = Instant::now();
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("perturbation band"),
            });
            self.encode(
                device,
                queue,
                &mut encoder,
                target,
                params,
                row..end,
                only_glitched,
                None,
            )?;
            queue.submit([encoder.finish()]);
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("device poll failed");
            // A correction pass skips most pixels: its pace says nothing
            // about the next image's, so its bands keep the size they had.
            if let Some(sizer) = self.band_sizer.as_mut().filter(|_| !only_glitched) {
                sizer.record(
                    u64::from(w) * u64::from(end - row),
                    started.elapsed().as_secs_f64() * 1e3,
                );
            }
            row = end;
        }
        Ok(())
    }

    /// Renders a whole image into `target`: a reference at `center` (the image
    /// centre at full precision), every band, then up to `max_corrections`
    /// rounds of glitch correction, each with a new reference at a glitched
    /// pixel. Blocks until done.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &RenderTarget,
        center: &BigComplex,
        params: &PerturbParams,
        max_corrections: u32,
    ) -> Result<DeepOutcome, CodegenError> {
        let start = Instant::now();
        let mut outcome = DeepOutcome::default();
        let mut params = params.clone();
        let mut reference_point = center.clone();
        params.offset = FeComplex::ZERO;
        let mut only_glitched = false;
        loop {
            let t = Instant::now();
            let reference = deep::reference_orbit(&params.settings, &reference_point);
            let table = deep::build_bla(
                &reference,
                &params.settings.formula,
                deep::max_dc(params.offset, &params.map),
                BLA_EPSILON,
            );
            outcome.reference_ms += t.elapsed().as_secs_f64() * 1e3;
            self.upload(device, queue, &reference, &table);
            self.reset_glitch_count(queue);
            self.run_bands(device, queue, target, &params, only_glitched)?;
            outcome.references += 1;
            let glitched = self.glitch_count(device, queue);
            if outcome.references == 1 {
                outcome.glitched_first = glitched;
            }
            outcome.glitched_left = glitched;
            if glitched == 0 || outcome.references > max_corrections {
                break;
            }
            // New reference at the glitched pixel nearest the glitches' centre.
            let [w, h] = params.map.size;
            let records = read_records(device, queue, target, w, h);
            let Some((col, row)) = glitch_pick(&records, w) else {
                break;
            };
            let dc = deep::pixel_dc(FeComplex::ZERO, &params.map, col, row);
            reference_point = center.offset(dc);
            params.offset = dc.neg();
            only_glitched = true;
        }
        outcome.total_ms = start.elapsed().as_secs_f64() * 1e3;
        Ok(outcome)
    }
}

/// The glitched pixel nearest the centroid of all glitched pixels, where
/// the next reference goes.
pub fn glitch_pick(records: &[PixelRecord], width: u32) -> Option<(u32, u32)> {
    let glitched: Vec<(u32, u32)> = records
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.is_empty() && r.flags().contains(RecordFlags::GLITCH))
        .map(|(i, _)| ((i as u32) % width, (i as u32) / width))
        .collect();
    if glitched.is_empty() {
        return None;
    }
    let n = glitched.len() as f64;
    let cx = glitched.iter().map(|p| f64::from(p.0)).sum::<f64>() / n;
    let cy = glitched.iter().map(|p| f64::from(p.1)).sum::<f64>() / n;
    glitched.into_iter().min_by(|a, b| {
        let da = (f64::from(a.0) - cx).powi(2) + (f64::from(a.1) - cy).powi(2);
        let db = (f64::from(b.0) - cx).powi(2) + (f64::from(b.1) - cy).powi(2);
        da.total_cmp(&db)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_matches_wgsl_layout() {
        assert_eq!(std::mem::size_of::<ParamsUniform>(), 160);
        use std::mem::offset_of;
        assert_eq!(offset_of!(ParamsUniform, bailout), 36);
        assert_eq!(offset_of!(ParamsUniform, p1), 48);
        assert_eq!(offset_of!(ParamsUniform, offset_m), 64);
        assert_eq!(offset_of!(ParamsUniform, step_x_m), 80);
        assert_eq!(offset_of!(ParamsUniform, step_y_m), 96);
        assert_eq!(offset_of!(ParamsUniform, start_len), 112);
        assert_eq!(offset_of!(ParamsUniform, zero_levels), 136);
        assert_eq!(offset_of!(ParamsUniform, col_offset), 140);
        assert_eq!(offset_of!(ParamsUniform, col_count), 144);
        assert_eq!(offset_of!(ParamsUniform, ring), 152);
        assert_eq!(std::mem::size_of::<RefValue>(), 16);
        assert_eq!(std::mem::size_of::<BlaEntry>(), 32);
    }

    #[test]
    fn both_shaders_validate() {
        for floatexp in [false, true] {
            if let Err(e) = validate(&perturb_source(floatexp)) {
                panic!("floatexp {floatexp}: {e}");
            }
        }
    }

    #[test]
    fn glitch_pick_finds_the_middle_of_the_blob() {
        let mut records = vec![PixelRecord::default(); 16];
        for i in [5, 6, 9, 10] {
            records[i].flags = RecordFlags::GLITCH;
        }
        let pick = glitch_pick(&records, 4).unwrap();
        assert!([(1, 1), (2, 1), (1, 2), (2, 2)].contains(&pick));
        assert!(glitch_pick(&[PixelRecord::default(); 4], 2).is_none());
        // Pixels not computed yet have every flag bit set but are not glitches.
        assert!(glitch_pick(&[PixelRecord::EMPTY; 4], 2).is_none());
    }
}
