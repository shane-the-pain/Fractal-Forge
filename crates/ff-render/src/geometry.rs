// SPDX-License-Identifier: GPL-3.0-or-later

//! Drawn fractals on the GPU: IFS by the chaos game, strange attractors,
//! popcorn and the KAM torus as point densities, and L-system lines
//! (SPEC.md, "Feature set"). Each kernel plots into a buffer of one `u32`
//! per pixel; [`GeometryJob::encode_batch`] then turns that buffer into
//! the target's pixel records, so the ordinary color pass (palettes,
//! cycling, classic or smooth modes) colors these types too.
//!
//! Work comes in batches sized by a [`BatchSizer`], so the canvas can show
//! a density building up while the interface keeps its frame rate.

use bytemuck::{Pod, Zeroable};
use ff_core::attractor::{self, AttractorKind};
use ff_core::drawn::{Drawn, MAX_SEGMENTS};
use ff_core::lsystem::Segment;
use ff_core::PixelMap;

use crate::{BatchSizer, RenderTarget};

const SHADER: &str = include_str!("shaders/geometry.wgsl");

/// Threads that run orbits side by side (chaos game and attractors).
pub const ORBIT_THREADS: u32 = 32_768;

/// Points per pixel a density image collects before it is finished.
pub const POINTS_PER_PIXEL: u64 = 48;

/// Squared modulus at which a popcorn orbit stops (Fractint's bailout 4).
pub const POPCORN_LIMIT: f32 = 4.0;

/// What to draw.
#[derive(Clone, Debug, PartialEq)]
pub enum Scene {
    /// An IFS: its maps (3D, row-major with the translation last), each
    /// map's cumulative share, and where each thread's point starts.
    Ifs {
        /// `[m00, m01, m02, t0, m10, .., t2]` per map.
        maps: Vec<[f32; 12]>,
        /// Cumulative shares, the last 1.
        cumulative: Vec<f32>,
        /// Color each point by the map that placed it (Fractint's
        /// `params=1`) instead of by density.
        by_map: bool,
        /// Starting points, one per thread (on the attractor already).
        starts: Vec<[f32; 3]>,
    },
    /// A flow or map whose orbits settle on an attractor.
    Attractor {
        /// Which one.
        kind: AttractorKind,
        /// Its parameters.
        params: [f32; 4],
        /// Starting points, one per thread (on the attractor already).
        starts: Vec<[f32; 3]>,
    },
    /// KAM torus orbits.
    Kam {
        /// Angle, step, stop and points per orbit.
        params: [f32; 4],
        /// Orbits to draw.
        orbits: u32,
        /// Points per orbit.
        points: u32,
    },
    /// Pickover's popcorn: the orbit of every pixel.
    Popcorn {
        /// Step size, unused, constant, unused.
        params: [f32; 4],
        /// Points per orbit at most.
        max_iter: u32,
    },
    /// L-system lines.
    Lines(Vec<Segment>),
}

impl Scene {
    /// The scene for a drawn fractal with these parameters (`max_iter` is
    /// popcorn's orbit length), and whether an L-system was cut short at
    /// [`MAX_SEGMENTS`] lines.
    pub fn for_drawn(drawn: &Drawn, params: [f64; 4], max_iter: u32) -> (Scene, bool) {
        let f32s = |v: [f64; 3]| v.map(|c| c as f32);
        match drawn {
            Drawn::LSystem { system, .. } => {
                let d = system.draw(Drawn::order(params), MAX_SEGMENTS);
                (Scene::Lines(d.segments), d.truncated)
            }
            Drawn::Ifs { system, .. } => {
                let maps = system
                    .maps
                    .iter()
                    .map(|m| {
                        let r = |i: usize| [m.m[i][0], m.m[i][1], m.m[i][2], m.t[i]];
                        let rows = [r(0), r(1), r(2)].concat();
                        std::array::from_fn(|k| rows[k] as f32)
                    })
                    .collect();
                let starts = system
                    .orbit(ORBIT_THREADS as usize, 5)
                    .into_iter()
                    .map(f32s)
                    .collect();
                let scene = Scene::Ifs {
                    maps,
                    cumulative: system.cumulative(),
                    by_map: params[0] == 1.0,
                    starts,
                };
                (scene, false)
            }
            Drawn::Attractor(t) => {
                let p32 = params.map(|v| v as f32);
                let scene = match t.kind {
                    AttractorKind::KamTorus => Scene::Kam {
                        params: p32,
                        orbits: attractor::kam_orbits(params),
                        points: attractor::kam_points(params),
                    },
                    AttractorKind::Popcorn => Scene::Popcorn {
                        params: p32,
                        max_iter: max_iter.max(1),
                    },
                    kind => Scene::Attractor {
                        kind,
                        params: p32,
                        starts: attractor::orbit_points(kind, params, ORBIT_THREADS as usize, 7, 1)
                            .into_iter()
                            .map(f32s)
                            .collect(),
                    },
                };
                (scene, false)
            }
        }
    }

    fn kind_code(&self) -> u32 {
        match self {
            Scene::Ifs { .. } => 0,
            Scene::Attractor { kind, .. } => match kind {
                AttractorKind::Lorenz => 1,
                AttractorKind::Rossler => 2,
                AttractorKind::Henon => 3,
                _ => 4,
            },
            Scene::Kam { .. } => 5,
            Scene::Popcorn { .. } => 6,
            Scene::Lines(_) => 7,
        }
    }

    /// Whether pixels count points (else they hold a color index).
    pub fn is_density(&self) -> bool {
        match self {
            Scene::Ifs { by_map, .. } => !by_map,
            Scene::Attractor { .. } | Scene::Popcorn { .. } => true,
            Scene::Kam { .. } | Scene::Lines(_) => false,
        }
    }
}

/// Matches `struct GeoParams` in `geometry.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct GeoParams {
    to_px: [f32; 4],
    from_px: [f32; 4],
    params: [f32; 4],
    center: [f32; 2],
    size: [u32; 2],
    mode: u32,
    kind: u32,
    steps: u32,
    seed: u32,
    count: u32,
    warm: u32,
    first: u32,
    limit: f32,
}

/// Matches `struct Map` in `geometry.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct MapGpu {
    r0: [f32; 4],
    r1: [f32; 4],
    r2: [f32; 4],
    cum: [f32; 4],
}

/// The pipelines (built once).
#[derive(Debug)]
pub struct GeometryPass {
    layout: wgpu::BindGroupLayout,
    clear: wgpu::ComputePipeline,
    ifs: wgpu::ComputePipeline,
    attractor: wgpu::ComputePipeline,
    kam: wgpu::ComputePipeline,
    popcorn: wgpu::ComputePipeline,
    lines: wgpu::ComputePipeline,
    reduce: wgpu::ComputePipeline,
    resolve: wgpu::ComputePipeline,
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

impl GeometryPass {
    /// Builds the pipelines.
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("geometry layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage(1, false),
                storage(2, false),
                storage(3, true),
                storage(4, true),
                storage(5, false),
                storage(6, false),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("geometry pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("geometry"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let make = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            clear: make("clear_hits"),
            ifs: make("ifs"),
            attractor: make("attractor"),
            kam: make("kam"),
            popcorn: make("popcorn"),
            lines: make("lines"),
            reduce: make("reduce"),
            resolve: make("resolve"),
            layout,
        }
    }

    /// Starts drawing `scene` into `target` as seen through `map` (whose
    /// size is the image size). Encode its batches with
    /// [`GeometryJob::encode_batch`] until it says it is done.
    pub fn start(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &RenderTarget,
        map: &PixelMap,
        scene: &Scene,
    ) -> GeometryJob {
        let [w, h] = [map.size[0].max(1), map.size[1].max(1)];
        let pixels = u64::from(w) * u64::from(h);
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.max(16),
                usage,
                mapped_at_creation: false,
            })
        };
        let storage_dst = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let hits = buffer("geometry hits", pixels * 4, wgpu::BufferUsages::STORAGE);
        let stats = buffer("geometry stats", 16, wgpu::BufferUsages::STORAGE);
        let uniform = buffer(
            "geometry params",
            std::mem::size_of::<GeoParams>() as u64,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );

        let maps: Vec<MapGpu> = match scene {
            Scene::Ifs {
                maps, cumulative, ..
            } => maps
                .iter()
                .zip(cumulative)
                .map(|(m, &c)| MapGpu {
                    r0: [m[0], m[1], m[2], m[3]],
                    r1: [m[4], m[5], m[6], m[7]],
                    r2: [m[8], m[9], m[10], m[11]],
                    cum: [c, 0.0, 0.0, 0.0],
                })
                .collect(),
            _ => vec![MapGpu::default()],
        };
        let maps_buf = buffer(
            "geometry maps",
            (maps.len() * std::mem::size_of::<MapGpu>()) as u64,
            storage_dst,
        );
        queue.write_buffer(&maps_buf, 0, bytemuck::cast_slice(&maps));

        let segments: &[Segment] = match scene {
            Scene::Lines(s) => s,
            _ => &[],
        };
        let seg_buf = buffer(
            "geometry segments",
            std::mem::size_of_val(segments) as u64,
            storage_dst,
        );
        if !segments.is_empty() {
            queue.write_buffer(&seg_buf, 0, bytemuck::cast_slice(segments));
        }

        let starts: Vec<[f32; 4]> = match scene {
            Scene::Ifs { starts, .. } | Scene::Attractor { starts, .. } => {
                starts.iter().map(|s| [s[0], s[1], s[2], 0.0]).collect()
            }
            _ => Vec::new(),
        };
        let states = buffer("geometry states", (starts.len() * 16) as u64, storage_dst);
        if !starts.is_empty() {
            queue.write_buffer(&states, 0, bytemuck::cast_slice(&starts));
        }

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("geometry bind group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: hits.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: stats.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: maps_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: seg_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: states.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: target.records().as_entire_binding(),
                },
            ],
        });

        let base = base_params(map, scene);
        let total = match scene {
            Scene::Ifs { starts, .. } | Scene::Attractor { starts, .. } => {
                if starts.is_empty() {
                    0
                } else {
                    pixels * POINTS_PER_PIXEL
                }
            }
            Scene::Kam { orbits, .. } => u64::from(*orbits),
            Scene::Popcorn { .. } => u64::from(h),
            Scene::Lines(s) => s.len() as u64,
        };
        let sizer = match scene {
            Scene::Ifs { .. } | Scene::Attractor { .. } => {
                BatchSizer::starting_at(1 << 21, crate::FRAME_BUDGET_MS)
            }
            Scene::Popcorn { max_iter, .. } => {
                // Work in pixel orbits: rows of start pixels.
                BatchSizer::starting_at(
                    (1u64 << 22) / u64::from((*max_iter).max(1)),
                    crate::FRAME_BUDGET_MS,
                )
            }
            _ => BatchSizer::starting_at(1 << 20, crate::FRAME_BUDGET_MS),
        };
        GeometryJob {
            bind_group,
            uniform,
            base,
            scene_kind: scene.kind_code(),
            density: scene.is_density(),
            threads: starts.len() as u32,
            kam_points: match scene {
                Scene::Kam { points, .. } => *points,
                _ => 0,
            },
            popcorn_iter: match scene {
                Scene::Popcorn { max_iter, .. } => *max_iter,
                _ => 0,
            },
            size: [w, h],
            done: 0,
            total,
            batches: 0,
            cleared: false,
            sizer,
        }
    }

    fn pipeline(&self, kind: u32) -> &wgpu::ComputePipeline {
        match kind {
            0 => &self.ifs,
            1..=4 => &self.attractor,
            5 => &self.kam,
            6 => &self.popcorn,
            _ => &self.lines,
        }
    }
}

/// The view terms every dispatch shares.
fn base_params(map: &PixelMap, scene: &Scene) -> GeoParams {
    let (sx, sy) = (map.step_x, map.step_y);
    // [dx; dy] = [sx sy] [px; py]; invert the 2×2 matrix.
    let det = sx.re * sy.im - sy.re * sx.im;
    let inv = if det.abs() > 0.0 && det.is_finite() {
        [sy.im / det, -sy.re / det, -sx.im / det, sx.re / det]
    } else {
        [0.0; 4]
    };
    let params = match scene {
        Scene::Attractor { params, .. }
        | Scene::Kam { params, .. }
        | Scene::Popcorn { params, .. } => *params,
        _ => [0.0; 4],
    };
    GeoParams {
        to_px: inv.map(|v| v as f32),
        from_px: [sx.re as f32, sx.im as f32, sy.re as f32, sy.im as f32],
        params,
        center: [map.center.re as f32, map.center.im as f32],
        size: map.size,
        mode: u32::from(!scene.is_density()),
        kind: scene.kind_code(),
        limit: POPCORN_LIMIT,
        ..GeoParams::default()
    }
}

/// A drawing in progress.
#[derive(Debug)]
pub struct GeometryJob {
    bind_group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    base: GeoParams,
    scene_kind: u32,
    density: bool,
    threads: u32,
    kam_points: u32,
    popcorn_iter: u32,
    size: [u32; 2],
    /// Work done so far: points, orbits, rows of popcorn or segments.
    done: u64,
    total: u64,
    batches: u32,
    cleared: bool,
    sizer: BatchSizer,
}

/// Workgroup counts for `threads` threads of 64, in two dimensions when
/// one would pass the 65 535 limit.
fn groups(threads: u64) -> (u32, u32) {
    let wg = threads.div_ceil(64).max(1);
    if wg <= 65_535 {
        (wg as u32, 1)
    } else {
        (65_535, wg.div_ceil(65_535) as u32)
    }
}

impl GeometryJob {
    /// Whether every batch has been encoded.
    pub fn is_done(&self) -> bool {
        self.cleared && self.done >= self.total
    }

    /// How far the drawing is, from 0 to 1.
    pub fn progress(&self) -> f32 {
        if self.total == 0 {
            1.0
        } else {
            (self.done as f64 / self.total as f64).min(1.0) as f32
        }
    }

    /// The work in the whole drawing: points, orbits, popcorn rows or
    /// segments (the units of [`GeometryJob::encode_batch`]).
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Batches encoded so far.
    pub fn batches(&self) -> u32 {
        self.batches
    }

    /// Learns how long the last batch took (see [`BatchSizer::record`]).
    pub fn record(&mut self, units: u64, ms: f64) {
        self.sizer.record(units, ms);
    }

    /// The last batch finished within its frame (see [`BatchSizer::grow`]).
    pub fn grow(&mut self) {
        self.sizer.grow();
    }

    /// Encodes the next batch, then turns everything drawn so far into
    /// the target's records (color them afterwards with the color pass).
    /// `units` overrides the batch size (in points, orbits, popcorn rows or
    /// segments) for a fixed schedule; returns the units encoded.
    pub fn encode_batch(
        &mut self,
        pass: &GeometryPass,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        units: Option<u64>,
    ) -> u64 {
        let pixels = u64::from(self.size[0]) * u64::from(self.size[1]);
        let mut params = self.base;
        // The first batch clears the buffer in the same pass.
        let mut work = 0;
        let mut dispatch: Option<(u32, (u32, u32))> = None;
        if self.done < self.total {
            let want = units.unwrap_or_else(|| self.sizer.pixels()).max(1);
            match self.scene_kind {
                0..=4 => {
                    let threads = u64::from(self.threads.max(1));
                    let steps = (want / threads).clamp(1, 4096);
                    let steps = steps.min((self.total - self.done).div_ceil(threads));
                    params.steps = steps as u32;
                    params.count = self.threads;
                    params.seed = self.batches.wrapping_mul(0x9e37_79b9) ^ 0x1234_5678;
                    work = steps * threads;
                    dispatch = Some((self.scene_kind, groups(threads)));
                }
                5 => {
                    params.steps = self.kam_points;
                    params.count = self.total as u32;
                    work = self.total;
                    dispatch = Some((5, groups(self.total)));
                }
                6 => {
                    let w = u64::from(self.size[0]);
                    let rows = (want / w.max(1)).clamp(1, self.total - self.done);
                    params.first = self.done as u32;
                    params.count = (rows * w) as u32;
                    params.steps = self.popcorn_iter;
                    work = rows;
                    dispatch = Some((6, groups(rows * w)));
                }
                _ => {
                    let n = want.min(self.total - self.done);
                    params.first = self.done as u32;
                    params.count = (self.done + n) as u32;
                    work = n;
                    dispatch = Some((7, groups(n)));
                }
            }
        }
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&params));
        let pixel_groups = groups(pixels);
        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("geometry batch"),
            timestamp_writes: None,
        });
        cpass.set_bind_group(0, &self.bind_group, &[]);
        if !self.cleared {
            cpass.set_pipeline(&pass.clear);
            cpass.dispatch_workgroups(pixel_groups.0, pixel_groups.1, 1);
            self.cleared = true;
        }
        if let Some((kind, (gx, gy))) = dispatch {
            cpass.set_pipeline(pass.pipeline(kind));
            cpass.dispatch_workgroups(gx, gy, 1);
        }
        if self.density {
            cpass.set_pipeline(&pass.reduce);
            cpass.dispatch_workgroups(pixel_groups.0, pixel_groups.1, 1);
        }
        cpass.set_pipeline(&pass.resolve);
        cpass.dispatch_workgroups(pixel_groups.0, pixel_groups.1, 1);
        drop(cpass);
        self.done += work;
        self.batches += 1;
        work
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_match_the_shader_layout() {
        assert_eq!(std::mem::size_of::<GeoParams>(), 96);
        assert_eq!(std::mem::size_of::<MapGpu>(), 64);
        assert_eq!(std::mem::size_of::<Segment>(), 24);
    }

    #[test]
    fn dispatches_stay_within_limits() {
        assert_eq!(groups(64), (1, 1));
        assert_eq!(groups(65), (2, 1));
        let (x, y) = groups(64 * 70_000);
        assert!(x <= 65_535 && u64::from(x) * u64::from(y) >= 70_000);
    }

    #[test]
    fn the_inverse_view_maps_back_to_pixels() {
        let map = PixelMap::from_corners([200, 100], [-2.0, 2.0, -1.0, 1.0], None);
        let p = base_params(&map, &Scene::Lines(Vec::new()));
        // The world point at pixel offset (30, 20) from the centre maps back.
        let w = map.to_complex(100.0 + 30.0, 50.0 - 20.0);
        let (dx, dy) = ((w.re - map.center.re) as f32, (w.im - map.center.im) as f32);
        let x = p.to_px[0] * dx + p.to_px[1] * dy;
        let y = p.to_px[2] * dx + p.to_px[3] * dy;
        assert!(
            (x - 30.0).abs() < 1e-3 && (y - 20.0).abs() < 1e-3,
            "{x} {y}"
        );
    }
}
