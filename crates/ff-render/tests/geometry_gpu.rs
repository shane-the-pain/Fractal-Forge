// SPDX-License-Identifier: GPL-3.0-or-later

//! The geometry kernels against what the CPU says they should draw.

use ff_core::attractor::{self, AttractorKind};
use ff_core::ifs::{Ifs, IfsMap};
use ff_core::lsystem::LSystem;
use ff_core::{PixelMap, PixelRecord, RecordFlags};
use ff_render::{read_records, BackendChoice, GeometryPass, GpuContext, RenderTarget, Scene};

fn gpu() -> Option<GpuContext> {
    match GpuContext::new_headless(BackendChoice::Auto) {
        Ok(ctx) => Some(ctx),
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

/// Draws `scene` to completion with a fixed schedule; returns the records.
fn draw(ctx: &GpuContext, map: &PixelMap, scene: &Scene) -> Vec<PixelRecord> {
    let pass = GeometryPass::new(&ctx.device);
    let [w, h] = map.size;
    let target = RenderTarget::new(&ctx.device, w, h);
    let mut job = pass.start(&ctx.device, &ctx.queue, &target, map, scene);
    let mut guard = 0;
    while !job.is_done() {
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        job.encode_batch(&pass, &ctx.queue, &mut encoder, Some(1 << 20));
        ctx.queue.submit([encoder.finish()]);
        guard += 1;
        assert!(guard < 10_000, "never finished");
    }
    read_records(&ctx.device, &ctx.queue, &target, w, h)
}

fn lit(records: &[PixelRecord]) -> Vec<bool> {
    records
        .iter()
        .map(|r| r.flags().contains(RecordFlags::ESCAPED))
        .collect()
}

fn sierpinski() -> Ifs {
    Ifs {
        name: "triangle".into(),
        three_d: false,
        maps: vec![
            IfsMap::from_2d([0.5, 0.0, 0.0, 0.5, 0.0, 0.0, 0.33]),
            IfsMap::from_2d([0.5, 0.0, 0.0, 0.5, 0.0, 1.0, 0.33]),
            IfsMap::from_2d([0.5, 0.0, 0.0, 0.5, 1.0, 1.0, 0.34]),
        ],
    }
}

fn ifs_scene(ifs: &Ifs, by_map: bool) -> Scene {
    let starts = ifs
        .orbit(ff_render::ORBIT_THREADS as usize, 5)
        .into_iter()
        .map(|v| v.map(|c| c as f32))
        .collect();
    Scene::Ifs {
        maps: ifs
            .maps
            .iter()
            .map(|m| {
                [
                    m.m[0][0] as f32,
                    m.m[0][1] as f32,
                    m.m[0][2] as f32,
                    m.t[0] as f32,
                    m.m[1][0] as f32,
                    m.m[1][1] as f32,
                    m.m[1][2] as f32,
                    m.t[1] as f32,
                    m.m[2][0] as f32,
                    m.m[2][1] as f32,
                    m.m[2][2] as f32,
                    m.t[2] as f32,
                ]
            })
            .collect(),
        cumulative: ifs.cumulative(),
        by_map,
        starts,
    }
}

#[test]
fn the_chaos_game_draws_the_sierpinski_triangle() {
    let Some(ctx) = gpu() else { return };
    // The triangle (0,0), (0,2), (2,2), framed with a margin.
    let map = PixelMap::from_corners([96, 96], [-0.2, 2.2, -0.2, 2.2], None);
    let recs = draw(&ctx, &map, &ifs_scene(&sierpinski(), false));
    let on = lit(&recs);
    let (w, h) = (96usize, 96usize);
    let mut inside = 0;
    let mut below = 0;
    for y in 0..h {
        for x in 0..w {
            if !on[y * w + x] {
                continue;
            }
            let c = map.to_complex(x as f64 + 0.5, y as f64 + 0.5);
            // Every lit pixel is on or above the diagonal y = x (a pixel of slack).
            if c.im + 0.05 >= c.re {
                inside += 1;
            } else {
                below += 1;
            }
        }
    }
    assert_eq!(below, 0, "points below the diagonal");
    // About a quarter of the triangle's 80²/2 pixels are lit at this size.
    assert!(inside > 500, "only {inside} pixels lit");
    // Densities are normalised: some pixel reaches the top.
    let top = recs.iter().map(|r| r.iter).fold(0.0f32, f32::max);
    assert!((top - 1.0).abs() < 1e-4, "{top}");
    // The big hole in the middle (around (0.75, 1.25)) stays empty.
    let (hx, hy) = {
        let w = 96.0 / 2.4;
        (((0.75 + 0.2) * w) as usize, ((2.2 - 1.25) * w) as usize)
    };
    assert!(!on[hy * w + hx]);
}

#[test]
fn color_by_map_and_attractors() {
    let Some(ctx) = gpu() else { return };
    let map = PixelMap::from_corners([64, 64], [-0.2, 2.2, -0.2, 2.2], None);
    let recs = draw(&ctx, &map, &ifs_scene(&sierpinski(), true));
    // Index mode: lit pixels hold map numbers 1 to 3.
    let counts: Vec<u32> = recs
        .iter()
        .filter(|r| r.flags().contains(RecordFlags::ESCAPED))
        .map(|r| r.count())
        .collect();
    assert!(!counts.is_empty());
    assert!(counts.iter().all(|c| (1..=3).contains(c)));
    assert!((1..=3).all(|k| counts.contains(&k)));

    // The Hénon attractor in Fractint's window lights a thin curve.
    let t = attractor::find("henon").unwrap();
    let starts =
        attractor::orbit_points(t.kind, t.defaults, ff_render::ORBIT_THREADS as usize, 7, 1)
            .into_iter()
            .map(|v| v.map(|c| c as f32))
            .collect();
    let map = PixelMap::from_corners([128, 64], t.corners, None);
    let scene = Scene::Attractor {
        kind: AttractorKind::Henon,
        params: t.defaults.map(|v| v as f32),
        starts,
    };
    let on = lit(&draw(&ctx, &map, &scene));
    let n = on.iter().filter(|&&b| b).count();
    assert!(n > 150 && n < 128 * 64 / 3, "{n} pixels lit");
}

#[test]
fn lines_land_where_the_turtle_went() {
    let Some(ctx) = gpu() else { return };
    // A square of side 1 from the origin, with colors 3, 4, 5, 6.
    let sq = LSystem::new("Sq", 4, "C3F<1+F<1+F<1+F", &[]);
    let d = sq.draw(0, usize::MAX);
    let map = PixelMap::from_corners([40, 40], [-0.5, 1.5, -0.5, 1.5], None);
    let recs = draw(&ctx, &map, &Scene::Lines(d.segments.clone()));
    let at = |x: f64, y: f64| {
        // Pixel of world point (x, y) (the map has no rotation).
        let px = (x - map.center.re) / map.step_x.re + 20.0;
        let py = 20.0 - (y - map.center.im) / map.step_y.im;
        recs[(py as usize).min(39) * 40 + (px as usize).min(39)]
    };
    assert_eq!(at(0.5, 0.0).count(), 3, "bottom edge");
    assert_eq!(at(1.0, 0.5).count(), 4, "right edge");
    assert_eq!(at(0.5, 1.0).count(), 5, "top edge");
    assert_eq!(at(0.0, 0.5).count(), 6, "left edge");
    assert!(
        !at(0.5, 0.5).flags().contains(RecordFlags::ESCAPED),
        "the middle is empty"
    );
    // The corner shared by the first and last lines takes the last one's color.
    assert_eq!(at(0.0, 0.0).count(), 6);
    // Lines that leave the image are clipped, not wrapped.
    let off = LSystem::new("Off", 4, "@100F", &[]).draw(0, usize::MAX);
    let recs = draw(&ctx, &map, &Scene::Lines(off.segments));
    let lit_px = lit(&recs).iter().filter(|&&b| b).count();
    assert!((25..=31).contains(&lit_px), "{lit_px}");
}
