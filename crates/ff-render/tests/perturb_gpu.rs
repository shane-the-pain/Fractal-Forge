// SPDX-License-Identifier: GPL-3.0-or-later

//! The perturbation pass's uploads: an orbit and its table made ready off
//! the GPU's thread, and a table sent on its own for the orbit the pass
//! already holds (as the canvas does when a pan widens the table).

use ff_core::bigfix::{frac_limbs_for, BigComplex};
use ff_core::deep::{self, BLA_EPSILON};
use ff_core::ir::ProgramParams;
use ff_core::{Complex, FeComplex, PixelRecord, View, Viewport};
use ff_render::{
    read_records, BackendChoice, GpuContext, GpuTable, PerturbParams, PerturbPass, RenderTarget,
};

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

/// Every pixel of `params`' image, sent against what the pass holds.
fn render(
    ctx: &GpuContext,
    pass: &mut PerturbPass,
    target: &RenderTarget,
    params: &PerturbParams,
) -> Vec<PixelRecord> {
    let [w, h] = params.map.size;
    let mut encoder = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    pass.encode(
        &ctx.device,
        &ctx.queue,
        &mut encoder,
        target,
        params,
        0..h,
        false,
        None,
    )
    .expect("the pass builds");
    ctx.queue.submit([encoder.finish()]);
    read_records(&ctx.device, &ctx.queue, target, w, h)
}

#[test]
fn a_table_sent_on_its_own_keeps_the_orbit_and_takes_effect() {
    let Some(ctx) = gpu() else { return };
    let (device, queue) = (&ctx.device, &ctx.queue);
    // Seahorse Valley, 1e-12 deep.
    let view = View {
        center: Complex::new(-0.743_643_887_037_151, 0.131_825_904_205_33),
        mag: 1e12,
    };
    let viewport = Viewport::new(view, 96, 64);
    let map = viewport.pixel_map();
    let program = ProgramParams {
        max_iter: 3000,
        ..ProgramParams::default()
    };
    let params = PerturbParams::for_type("mandel", &program, map, false).expect("deep mandel");
    let center = BigComplex::from_complex(view.center, frac_limbs_for(viewport.pixel_step()));
    let formula = params.settings.formula;
    let reference = deep::reference_orbit(&params.settings, &center);
    let radius = deep::max_dc(FeComplex::ZERO, &map);
    let fits = deep::build_bla(&reference, &formula, radius, BLA_EPSILON);
    let wider = deep::build_bla(&reference, &formula, radius.scale(16.0), BLA_EPSILON);
    // A table of another orbit, far from this one (the main antenna).
    let elsewhere = deep::reference_orbit(
        &params.settings,
        &BigComplex::from_complex(Complex::new(-1.75, 0.0), center.frac_limbs()),
    );
    let wrong = deep::build_bla(&elsewhere, &formula, radius.scale(1e6), BLA_EPSILON);
    let target = RenderTarget::new(device, 96, 64);
    let mut pass = PerturbPass::new(device);

    pass.upload(device, queue, &reference, &wider);
    let whole = render(&ctx, &mut pass, &target, &params);
    assert!(whole.iter().all(|r| !r.is_empty()));

    // The orbit with its first table, then a wider table on its own: as if
    // both had been sent together.
    pass.upload(device, queue, &reference, &fits);
    let generation = pass.upload_generation();
    pass.upload_gpu(device, queue, None, &GpuTable::new(&wider));
    assert_eq!(pass.upload_generation(), generation + 1);
    assert_eq!(render(&ctx, &mut pass, &target, &params), whole);

    // The table sent on its own is the one used: another orbit's changes
    // the image, and this orbit's own puts it back.
    pass.upload_gpu(device, queue, None, &GpuTable::new(&wrong));
    assert_ne!(render(&ctx, &mut pass, &target, &params), whole);
    pass.upload_gpu(device, queue, None, &GpuTable::new(&wider));
    assert_eq!(render(&ctx, &mut pass, &target, &params), whole);
}
