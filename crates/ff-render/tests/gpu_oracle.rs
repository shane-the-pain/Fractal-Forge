// SPDX-License-Identifier: GPL-3.0-or-later

//! GPU iterate pass vs. the CPU reference (`ff_core::reference`).
//!
//! Needs a GPU adapter (a software one such as lavapipe or WARP is fine). Without
//! one the tests print a note and pass, unless `FF_REQUIRE_GPU` is set, as in CI.
//!
//! Near the boundary of the set, escape time in f32 is chaotic: a one-ulp change
//! anywhere in the orbit changes the count, so GPUs (which may fuse multiply-adds)
//! and the CPU legitimately disagree there, and both disagree with f64. The test
//! therefore separates *stable* pixels and requires the GPU to match the reference
//! on 99.9% of those. A pixel is stable when the f32 mirror, an FMA variant and
//! f64 agree within one iteration, and f64 still agrees when `c` moves by a couple
//! of f32 ulps in any direction (rounding inside the orbit acts much like such a
//! nudge). The test also requires most pixels to be stable, so it cannot pass
//! vacuously.

use ff_core::reference::{mandelbrot_f32, mandelbrot_f64, pixel_c_f32, EscapeParams};
use ff_core::{Complex, PixelRecord, RecordFlags, View, Viewport};
use ff_render::{
    read_records, BackendChoice, GpuContext, MandelbrotParams, MandelbrotPass, RenderTarget,
};

fn gpu_or_skip() -> Option<GpuContext> {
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

fn gpu_records(ctx: &GpuContext, params: &MandelbrotParams) -> Vec<PixelRecord> {
    let [w, h] = params.size;
    let target = RenderTarget::new(&ctx.device, w, h);
    let mut pass = MandelbrotPass::new(&ctx.device);
    let mut encoder = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    pass.encode(&ctx.device, &ctx.queue, &mut encoder, &target, params, None);
    ctx.queue.submit([encoder.finish()]);
    read_records(&ctx.device, &ctx.queue, &target, w, h)
}

/// The f32 iteration with every multiply-add a GPU compiler might fuse, fused.
fn mandelbrot_f32_fused(c: [f32; 2], p: &EscapeParams) -> (u32, bool) {
    let mut z = [0.0f32, 0.0f32];
    let mut n = 0u32;
    while n < p.max_iter {
        let y2 = z[1] * z[1];
        if z[0].mul_add(z[0], y2) > p.bailout_sq {
            return (n, true);
        }
        z = [
            z[0].mul_add(z[0], -y2) + c[0],
            (2.0 * z[0]).mul_add(z[1], c[1]),
        ];
        n += 1;
    }
    (n, false)
}

fn same(a: (u32, bool), b: (u32, bool)) -> bool {
    a.1 == b.1 && (!a.1 || a.0.abs_diff(b.0) <= 1)
}

/// Whether f64 gives `expected` at `c` and at `c` nudged by two f32 ulps along
/// each axis and diagonal.
fn robust_in_f64(c: [f32; 2], expected: (u32, bool), p: &EscapeParams) -> bool {
    let ulp = |v: f32| f64::from(f32::EPSILON) * f64::from(v.abs().max(f32::MIN_POSITIVE));
    let (ur, ui) = (2.0 * ulp(c[0]), 2.0 * ulp(c[1]));
    let (cr, ci) = (f64::from(c[0]), f64::from(c[1]));
    [-1.0, 0.0, 1.0].iter().all(|&dr| {
        [-1.0, 0.0, 1.0]
            .iter()
            .all(|&di| same(expected, mandelbrot_f64([cr + dr * ur, ci + di * ui], p)))
    })
}

struct Agreement {
    stable: usize,
    stable_disagree: usize,
    total: usize,
}

fn agreement(
    view: View,
    width: u32,
    height: u32,
    max_iter: u32,
    interior_check: bool,
) -> Option<Agreement> {
    let ctx = gpu_or_skip()?;
    let mut params = MandelbrotParams::from_viewport(&Viewport::new(view, width, height), max_iter);
    params.interior_check = interior_check;
    let gpu = gpu_records(&ctx, &params);
    let escape = params.escape_params();

    let mut stable = 0;
    let mut stable_disagree = 0;
    let mut first_bad = None;
    for y in 0..height {
        for x in 0..width {
            let c = pixel_c_f32(params.center, params.step, params.size, x, y);
            let reference = mandelbrot_f32(c, &escape);
            let r = (reference.iterations, reference.escaped);
            let is_stable = reference.interior_shortcut
                || (same(r, mandelbrot_f32_fused(c, &escape)) && robust_in_f64(c, r, &escape));
            if !is_stable {
                continue;
            }
            stable += 1;
            let rec = gpu[(y * width + x) as usize];
            let ok = if reference.escaped {
                rec.flags().contains(RecordFlags::ESCAPED)
                    && (rec.iter - reference.smooth).abs() <= 1.0
            } else {
                rec.is_inside()
                    && rec.flags().contains(RecordFlags::INTERIOR_SHORTCUT)
                        == reference.interior_shortcut
            };
            if !ok {
                stable_disagree += 1;
                first_bad.get_or_insert((x, y, rec, reference));
            }
        }
    }
    let total = (width * height) as usize;
    eprintln!(
        "{stable} of {total} pixels stable, GPU disagrees on {stable_disagree}; first: {first_bad:?}"
    );
    Some(Agreement {
        stable,
        stable_disagree,
        total,
    })
}

fn assert_agrees(
    view: View,
    width: u32,
    height: u32,
    max_iter: u32,
    interior_check: bool,
    min_stable: f64,
) {
    let Some(a) = agreement(view, width, height, max_iter, interior_check) else {
        return;
    };
    assert!(
        a.stable as f64 >= min_stable * a.total as f64,
        "only {} of {} pixels are numerically stable; the test view is too chaotic",
        a.stable,
        a.total
    );
    assert!(
        a.stable_disagree * 1000 <= a.stable,
        "GPU disagrees with the CPU reference on {} of {} stable pixels (limit 0.1%)",
        a.stable_disagree,
        a.stable
    );
}

#[test]
fn default_view_matches_cpu() {
    assert_agrees(View::MANDELBROT_DEFAULT, 320, 240, 500, true, 0.99);
}

#[test]
fn default_view_without_interior_shortcut_matches_cpu() {
    assert_agrees(View::MANDELBROT_DEFAULT, 160, 120, 300, false, 0.99);
}

#[test]
fn seahorse_valley_matches_cpu() {
    let view = View {
        center: Complex::new(-0.743_643_887, 0.131_825_904),
        mag: 300.0,
    };
    assert_agrees(view, 256, 192, 1500, true, 0.75);
}

#[test]
fn inside_and_outside_flags_are_consistent() {
    let Some(ctx) = gpu_or_skip() else { return };
    let params = MandelbrotParams::from_viewport(&Viewport::new(View::default(), 64, 48), 200);
    for rec in gpu_records(&ctx, &params) {
        let f = rec.flags();
        assert_ne!(
            f.contains(RecordFlags::ESCAPED),
            f.contains(RecordFlags::MAX_ITER),
            "{rec:?}"
        );
        assert_eq!(
            rec.is_inside(),
            f.contains(RecordFlags::MAX_ITER),
            "{rec:?}"
        );
        if f.contains(RecordFlags::ESCAPED) {
            assert!(rec.final_angle().abs() <= std::f32::consts::PI + 1e-3);
        }
    }
}
