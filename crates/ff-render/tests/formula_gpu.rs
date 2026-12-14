// SPDX-License-Identifier: GPL-3.0-or-later

//! Generated formula shaders vs. the CPU interpreter (SPEC.md, M1: "GPU and CPU
//! paths agree within 1 iteration on 99.9% of pixels for every built-in type").
//!
//! Needs a GPU adapter (a software one such as lavapipe or WARP is fine). Without
//! one the tests print a note and pass, unless `FF_REQUIRE_GPU` is set, as in CI.
//!
//! The CPU side is `ff_formula::Interpreter<f32>`, which mirrors the generated
//! WGSL operation for operation, including the elementary functions. What can
//! still differ is rounding where a GPU compiler fuses a multiply and an add, and
//! near a fractal's boundary one rounding step changes the escape count. So each
//! disagreement is also checked in `f64` at the pixel and at points two `f32`
//! ulps away: if those do not all give the CPU's answer, the pixel is chaotic and
//! the disagreement is excused. The test requires that at most 0.1% of all
//! pixels disagree without that excuse, and reports the raw rate as well.

use ff_core::ir::{FrameConsts, Func, Program, ProgramParams};
use ff_core::{Complex, InsideTrack, OutsideTrack, PixelMap, PixelRecord, RecordFlags};
use ff_formula::builtins::{BuiltinType, BUILTIN_TYPES};
use ff_formula::testgen::{random_formula, Rng};
use ff_formula::{FrmFile, Interpreter, PixelInput, PixelOutcome};
use ff_render::{
    read_records, BackendChoice, Band, FormulaParams, FormulaPass, GpuContext, RenderTarget,
};

struct Gpu {
    ctx: GpuContext,
    pass: FormulaPass,
}

fn gpu_or_skip() -> Option<Gpu> {
    match GpuContext::new_headless(BackendChoice::Auto) {
        Ok(ctx) => {
            let pass = FormulaPass::new(&ctx.device);
            Some(Gpu { ctx, pass })
        }
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

impl Gpu {
    fn records(&mut self, program: &Program, params: &FormulaParams) -> Vec<PixelRecord> {
        let shader = self
            .pass
            .shader(&self.ctx.device, program, &params.program)
            .unwrap_or_else(|e| panic!("`{}`: {e}", program.name));
        let [w, h] = params.map.size;
        let target = RenderTarget::new(&self.ctx.device, w, h);
        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        self.pass.encode(
            &self.ctx.device,
            &self.ctx.queue,
            &mut encoder,
            &target,
            &shader,
            params,
            None,
        );
        self.ctx.queue.submit([encoder.finish()]);
        read_records(&self.ctx.device, &self.ctx.queue, &target, w, h)
    }
}

/// CPU `f32` outcomes for every pixel, computed on all cores.
fn cpu_outcomes(program: &Program, params: &FormulaParams) -> Vec<PixelOutcome> {
    let [w, h] = params.map.size;
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let rows_per = h.div_ceil(threads as u32).max(1);
    let mut out = Vec::with_capacity((w * h) as usize);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..h)
            .step_by(rows_per as usize)
            .map(|y0| {
                scope.spawn(move || {
                    let mut it = Interpreter::<f32>::new(program, &params.program, &params.frame);
                    let mut part = Vec::new();
                    for y in y0..(y0 + rows_per).min(h) {
                        for x in 0..w {
                            let c = params.map.pixel_f32(x, y);
                            part.push(it.run(&PixelInput {
                                pixel: [f64::from(c[0]), f64::from(c[1])],
                                col: x,
                                row: y,
                            }));
                        }
                    }
                    part
                })
            })
            .collect();
        for h in handles {
            out.extend(h.join().expect("CPU worker panicked"));
        }
    });
    out
}

fn same(a: (u32, bool), b: (u32, bool)) -> bool {
    a.1 == b.1 && a.0.abs_diff(b.0) <= 1
}

/// Parameters as the `f32` paths see them, in `f64`, so an `f64` run differs
/// from the `f32` one only by arithmetic precision.
fn rounded_to_f32(p: &ProgramParams) -> ProgramParams {
    let r = |v: f64| f64::from(v as f32);
    let mut q = p.clone();
    q.p = p.p.map(|c| Complex::new(r(c.re), r(c.im)));
    q.bailout = r(p.bailout);
    q
}

/// Whether `f64` gives `expected` at `c` and at `c` moved by two `f32` ulps
/// along each axis and diagonal.
fn robust_in_f64(
    it: &mut Interpreter<f64>,
    c: [f32; 2],
    col: u32,
    row: u32,
    expected: (u32, bool),
) -> bool {
    let ulp = |v: f32| f64::from(f32::EPSILON) * f64::from(v.abs().max(f32::MIN_POSITIVE));
    let (ur, ui) = (2.0 * ulp(c[0]), 2.0 * ulp(c[1]));
    let (cr, ci) = (f64::from(c[0]), f64::from(c[1]));
    [-1.0, 0.0, 1.0].iter().all(|&dr| {
        [-1.0, 0.0, 1.0].iter().all(|&di| {
            let o = it.run(&PixelInput {
                pixel: [cr + dr * ur, ci + di * ui],
                col,
                row,
            });
            same(expected, (o.count, o.escaped))
        })
    })
}

#[derive(Debug, Default)]
struct Agreement {
    total: usize,
    raw_disagree: usize,
    unexcused: usize,
    first_unexcused: Option<String>,
}

fn compare(program: &Program, params: &FormulaParams, gpu: &[PixelRecord]) -> Agreement {
    let cpu = cpu_outcomes(program, params);
    let params64 = rounded_to_f32(&params.program);
    let mut it64 = Interpreter::<f64>::new(program, &params64, &params.frame);
    let [w, _] = params.map.size;
    let mut a = Agreement {
        total: cpu.len(),
        ..Agreement::default()
    };
    for (i, (o, rec)) in cpu.iter().zip(gpu).enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let want = o.record(&params.program);
        let g = (rec.count(), rec.flags().contains(RecordFlags::ESCAPED));
        let mut ok = same((o.count, o.escaped), g)
            && rec.flags().contains(RecordFlags::MAX_ITER) != g.1
            && rec.flags().contains(RecordFlags::INTERIOR_SHORTCUT) == o.interior_shortcut;
        if ok && o.count == g.0 && o.escaped {
            // Same orbit length: the smooth value and the root must match too.
            ok = (rec.iter - want.iter).abs() <= 1.0 && rec.root() == want.root();
        }
        if ok {
            continue;
        }
        a.raw_disagree += 1;
        let c = params.map.pixel_f32(x, y);
        if !robust_in_f64(&mut it64, c, x, y, (o.count, o.escaped)) {
            continue;
        }
        a.unexcused += 1;
        a.first_unexcused.get_or_insert_with(|| {
            format!("pixel ({x}, {y}) c={c:?}: CPU {o:?} → {want:?}, GPU {rec:?}")
        });
    }
    a
}

/// One built-in type at its default view, with `fn1` set to pick `entry`.
fn builtin_case(
    t: &BuiltinType,
    entry: &str,
    size: [u32; 2],
    max_iter: u32,
) -> (Program, FormulaParams) {
    let mut fns = Func::DEFAULT_FNS;
    if let Some(f) = Func::FN_CHOICES.iter().find(|f| {
        let mut probe = fns;
        probe[0] = **f;
        t.entry(&probe) == entry
    }) {
        fns[0] = *f;
    }
    let mut params = t.default_params();
    params.fns = fns;
    params.max_iter = max_iter;
    let params = t.effective_params(&params);
    let [xmin, xmax, ymin, ymax] = t.corners;
    let map = PixelMap::from_corners(size, [xmin, xmax, ymin, ymax], None);
    let frame = FrameConsts {
        size,
        center: map.center,
        pixel_step: map.pixel_step(),
        ..FrameConsts::default()
    };
    let program = (*t.program(&fns)).clone();
    (
        program,
        FormulaParams {
            map,
            program: params,
            frame,
        },
    )
}

#[test]
fn every_builtin_type_matches_the_cpu() {
    let Some(mut gpu) = gpu_or_skip() else { return };
    let size = [128, 96];
    let mut failures = Vec::new();
    let mut worst_raw = 0.0f64;
    eprintln!(
        "{:<24} {:>8} {:>10} {:>10}",
        "type / entry", "pixels", "raw diff", "unexcused"
    );
    for t in BUILTIN_TYPES {
        for entry in t.entries() {
            let (program, params) = builtin_case(t, entry, size, 150);
            let records = gpu.records(&program, &params);
            let a = compare(&program, &params, &records);
            let label = format!("{} / {entry}", t.name);
            let raw = a.raw_disagree as f64 / a.total as f64;
            worst_raw = worst_raw.max(raw);
            eprintln!(
                "{label:<24} {:>8} {:>9.3}% {:>9.3}%",
                a.total,
                100.0 * raw,
                100.0 * a.unexcused as f64 / a.total as f64
            );
            if a.unexcused * 1000 > a.total {
                failures.push(format!(
                    "{label}: {} of {} pixels disagree (first: {})",
                    a.unexcused,
                    a.total,
                    a.first_unexcused.unwrap_or_default()
                ));
            }
        }
    }
    eprintln!("worst raw disagreement: {:.3}%", 100.0 * worst_raw);
    assert!(
        failures.is_empty(),
        "GPU and CPU disagree:\n{}",
        failures.join("\n")
    );
    // Rounding-sensitive pixels exist, but a type where many pixels differ has
    // a real bug even when f64 cannot tell which side is right.
    assert!(
        worst_raw <= 0.05,
        "raw disagreement {:.3}% is above 5%",
        100.0 * worst_raw
    );
}

/// The differential test from SPEC.md "Testing": random formulas from a
/// grammar (`ff_formula::testgen`) run on the GPU and the CPU and must agree
/// by the same rule as the built-in types.
#[test]
fn random_formulas_match_the_cpu() {
    let Some(mut gpu) = gpu_or_skip() else { return };
    let size = [64, 48];
    let mut rng = Rng::new(0xd1ff);
    let mut failures = Vec::new();
    let (mut total, mut raw, mut unexcused) = (0usize, 0usize, 0usize);
    for i in 0..60 {
        let text = random_formula(&format!("R{i}"), &mut rng);
        let file = FrmFile::parse(Some("random.frm"), &text);
        let program = file
            .compile(&file.entries[0])
            .unwrap_or_else(|e| panic!("{e}\n{text}"));
        let mut params = ProgramParams {
            max_iter: 64,
            ..ProgramParams::default()
        };
        params.p[0] = Complex::new(0.3, -0.2);
        params.fns[0] = *rng.pick(&Func::FN_CHOICES);
        params.fns[1] = *rng.pick(&Func::FN_CHOICES);
        let map = PixelMap::from_corners(size, [-2.0, 2.0, -1.5, 1.5], None);
        let frame = FrameConsts {
            size,
            center: map.center,
            pixel_step: map.pixel_step(),
            ..FrameConsts::default()
        };
        let fp = FormulaParams {
            map,
            program: params,
            frame,
        };
        let records = gpu.records(&program, &fp);
        let a = compare(&program, &fp, &records);
        total += a.total;
        raw += a.raw_disagree;
        unexcused += a.unexcused;
        if a.unexcused * 1000 > a.total {
            failures.push(format!(
                "{} of {} pixels disagree (first: {}) for fn1={} fn2={}:\n{text}",
                a.unexcused,
                a.total,
                a.first_unexcused.unwrap_or_default(),
                fp.program.fns[0].name(),
                fp.program.fns[1].name()
            ));
        }
    }
    eprintln!(
        "random formulas: {total} pixels, raw diff {:.3}%, unexcused {:.3}%",
        100.0 * raw as f64 / total as f64,
        100.0 * unexcused as f64 / total as f64
    );
    assert!(
        failures.is_empty(),
        "GPU and CPU disagree:\n{}",
        failures.join("\n\n")
    );
}

#[test]
fn records_are_consistent() {
    let Some(mut gpu) = gpu_or_skip() else { return };
    let t = ff_formula::builtins::find("mandel").expect("mandel");
    let (program, params) = builtin_case(t, "mandel", [64, 48], 200);
    for rec in gpu.records(&program, &params) {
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
            assert!(rec.count() < 200, "{rec:?}");
            assert!(
                rec.final_angle().abs() <= std::f32::consts::PI + 1e-3,
                "{rec:?}"
            );
        } else {
            assert_eq!(rec.count(), 200, "{rec:?}");
        }
    }
}

#[test]
fn shaders_are_cached() {
    let Some(mut gpu) = gpu_or_skip() else { return };
    let t = ff_formula::builtins::find("fn*fn").expect("fn*fn");
    let (program, params) = builtin_case(t, "fn_mul_fn", [8, 8], 10);
    let device = gpu.ctx.device.clone();
    let before = gpu.pass.cached_shaders();
    gpu.pass
        .shader(&device, &program, &params.program)
        .expect("compiles");
    gpu.pass
        .shader(&device, &program, &params.program)
        .expect("compiles");
    assert_eq!(gpu.pass.cached_shaders(), before + 1);
    let mut other = params.program.clone();
    other.fns[1] = Func::Cos;
    gpu.pass
        .shader(&device, &program, &other)
        .expect("compiles");
    assert_eq!(gpu.pass.cached_shaders(), before + 2);
}

/// Every orbit track (the data behind Fractint's inside and outside modes)
/// records the same values on the GPU as on the CPU, wherever the two agree on
/// the orbit itself. Chaotic orbits can end at the same count with different
/// values (as the smooth count can), so up to 2% may differ; a bug in a track
/// shows up on most pixels.
#[test]
fn orbit_tracks_match_the_cpu() {
    let Some(mut gpu) = gpu_or_skip() else { return };
    let t = ff_formula::builtins::find("mandel").expect("mandel");
    let tracks = [
        (InsideTrack::FinalZ, OutsideTrack::FinalZ),
        (InsideTrack::MinOrbit, OutsideTrack::Distance),
        (InsideTrack::AxisCross, OutsideTrack::Proximity),
        (InsideTrack::StarTrail, OutsideTrack::FinalZ),
        (InsideTrack::Period, OutsideTrack::FinalZ),
        (InsideTrack::Proximity, OutsideTrack::Proximity),
    ];
    let mut failures = Vec::new();
    for (inside, outside) in tracks {
        let (program, mut params) = builtin_case(t, "mandel", [96, 72], 400);
        params.program.inside_track = inside;
        params.program.outside_track = outside;
        params.program.interior_shortcut = false;
        let gpu_records = gpu.records(&program, &params);
        let cpu = cpu_outcomes(&program, &params);
        let (mut compared, mut differ) = (0usize, 0usize);
        let mut first = None;
        for (i, (o, rec)) in cpu.iter().zip(&gpu_records).enumerate() {
            let want = o.record(&params.program);
            // Only pixels whose orbits agree can be compared value by value.
            if rec.flags != want.flags {
                continue;
            }
            compared += 1;
            let close = |a: f32, b: f32| (a - b).abs() <= 1e-3 * a.abs().max(b.abs()).max(1e-2);
            if !(close(rec.data[0], want.data[0]) && close(rec.data[1], want.data[1])) {
                differ += 1;
                first.get_or_insert(format!("pixel {i}: CPU {want:?}, GPU {rec:?}"));
            }
        }
        eprintln!(
            "{inside:?} / {outside:?}: {compared} pixels compared, {differ} differ ({:.3}%)",
            100.0 * differ as f64 / compared.max(1) as f64
        );
        assert!(
            compared * 10 >= cpu.len() * 9,
            "{inside:?}: orbits disagree too often"
        );
        if differ * 50 > compared {
            failures.push(format!(
                "{inside:?} / {outside:?}: {differ} of {compared} differ; first: {}",
                first.unwrap_or_default()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Rendering in row bands (as the canvas does, a few per frame), or as tiles
/// of a larger picture (as big exports do), gives exactly the records of one
/// whole-image dispatch, also for formulas that use `rand`, `scrnpix` and
/// `whitesq`, which depend on the pixel's place in the whole picture.
#[test]
fn bands_and_tiles_match_the_whole_image() {
    let Some(mut gpu) = gpu_or_skip() else { return };
    let text = "Placed { z = pixel + 0.02 * rand + 0.0005 * scrnpix + 0.01 * whitesq:\n\
                z = sqr(z) + pixel\n\
                |z| <= 4 }\n";
    let file = FrmFile::parse(Some("placed.frm"), text);
    let program = file.compile(&file.entries[0]).expect("compiles");
    let size = [96, 70];
    let map = PixelMap::from_corners(size, [-2.0, 1.0, -1.2, 1.2], None);
    let params = FormulaParams {
        map,
        program: ProgramParams {
            max_iter: 80,
            rand_seed: 1234,
            ..ProgramParams::default()
        },
        frame: FrameConsts {
            size,
            center: map.center,
            pixel_step: map.pixel_step(),
            ..FrameConsts::default()
        },
    };
    let whole = gpu.records(&program, &params);
    let device = gpu.ctx.device.clone();
    let queue = gpu.ctx.queue.clone();
    let shader = gpu
        .pass
        .shader(&device, &program, &params.program)
        .expect("shader");
    let [w, h] = size;

    // Bands of 9 rows, one submission each.
    let target = RenderTarget::new(&device, w, h);
    let mut row = 0;
    while row < h {
        let band = Band {
            rows: row..(row + 9).min(h),
            cols: None,
            origin: [0, 0],
        };
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        gpu.pass.encode_band(
            &device,
            &queue,
            &mut encoder,
            &target,
            &shader,
            &params,
            &band,
            None,
        );
        queue.submit([encoder.finish()]);
        row += 9;
    }
    let banded = read_records(&device, &queue, &target, w, h);
    assert!(
        banded == whole,
        "banded render differs from the whole image"
    );

    // Tiles of 40×30 (smaller at the right and bottom edges).
    let (tw, th) = (40, 30);
    let mut tiled = vec![PixelRecord::default(); (w * h) as usize];
    for y0 in (0..h).step_by(th as usize) {
        for x0 in (0..w).step_by(tw as usize) {
            let (cw, ch) = ((w - x0).min(tw), (h - y0).min(th));
            let part = FormulaParams {
                map: params.map.sub_map(x0, y0, cw, ch),
                ..params.clone()
            };
            let target = RenderTarget::new(&device, cw, ch);
            let band = Band {
                rows: 0..ch,
                cols: None,
                origin: [x0, y0],
            };
            let mut encoder =
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            gpu.pass.encode_band(
                &device,
                &queue,
                &mut encoder,
                &target,
                &shader,
                &part,
                &band,
                None,
            );
            queue.submit([encoder.finish()]);
            let records = read_records(&device, &queue, &target, cw, ch);
            for r in 0..ch {
                for c in 0..cw {
                    tiled[((y0 + r) * w + x0 + c) as usize] = records[(r * cw + c) as usize];
                }
            }
        }
    }
    // The tile centres are rounded to f32 separately, so a pixel may move by
    // an ulp; escape counts then differ only at chaotic boundary points.
    let differ = tiled
        .iter()
        .zip(&whole)
        .filter(|(a, b)| a.count() != b.count())
        .count();
    assert!(
        differ * 200 <= whole.len(),
        "{differ} of {} tiled pixels differ",
        whole.len()
    );
}

/// A pan reuses pixels (docs/specs/smooth-navigation.md): shifting an image
/// by whole pixels and computing only the strips the move exposes (column
/// bands) gives the image a fresh render of the moved view gives, except
/// where the moved centre's rounding to `f32` changes a chaotic pixel.
/// Clearing marks pixels as not computed.
#[test]
fn shifted_images_match_fresh_renders() {
    let Some(mut gpu) = gpu_or_skip() else { return };
    let t = BUILTIN_TYPES
        .iter()
        .find(|t| t.name == "mandel")
        .expect("mandel");
    let (program, params) = builtin_case(t, "mandel", [96, 70], 200);
    let device = gpu.ctx.device.clone();
    let queue = gpu.ctx.queue.clone();
    let shader = gpu
        .pass
        .shader(&device, &program, &params.program)
        .expect("shader");
    let shift = ff_render::ShiftPass::new(&device);
    let [w, h] = params.map.size;
    let mut target = RenderTarget::new(&device, w, h);
    let run = |gpu: &mut Gpu, target: &RenderTarget, params: &FormulaParams, band: Band| {
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        gpu.pass.encode_band(
            &device,
            &queue,
            &mut encoder,
            target,
            &shader,
            params,
            &band,
            None,
        );
        queue.submit([encoder.finish()]);
    };
    let all = Band {
        rows: 0..h,
        cols: None,
        origin: [0, 0],
    };
    run(&mut gpu, &target, &params, all.clone());

    for (dx, dy) in [(13i32, -7i32), (-30, 11), (0, 5), (4, 0)] {
        let m = params.map;
        let moved = FormulaParams {
            map: PixelMap {
                center: m.center - m.step_x.scale(f64::from(dx)) + m.step_y.scale(f64::from(dy)),
                ..m
            },
            ..params.clone()
        };
        let fresh = gpu.records(&program, &moved);

        // Shift the image already there (twice over, so the second shift
        // starts from a ring origin that is not [0, 0]), clear the strips it
        // exposes, then compute them: whole columns on the side it moved
        // away from, then the rows left.
        let mut target2 = RenderTarget::new(&device, w, h);
        let back = [-dx / 2 - 3, dy / 3 + 2];
        let before_params = FormulaParams {
            map: PixelMap {
                center: m.center + m.step_x.scale(f64::from(back[0]))
                    - m.step_y.scale(f64::from(back[1])),
                ..m
            },
            ..params.clone()
        };
        run(&mut gpu, &target2, &before_params, all.clone());
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        let exposed = shift.shift(&device, &mut encoder, &mut target2, [w, h], back);
        queue.submit([encoder.finish()]);
        for rect in exposed {
            let mut encoder =
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            shift.clear(&device, &queue, &mut encoder, &target2, [w, h], rect);
            queue.submit([encoder.finish()]);
            let [x0, y0, x1, y1] = rect;
            let band = Band {
                rows: y0..y1,
                cols: Some(x0..x1),
                origin: [0, 0],
            };
            run(&mut gpu, &target2, &params, band);
        }
        assert_ne!(target2.ring(), [0, 0], "a shift moves the ring origin");
        let original = read_records(&device, &queue, &target2, w, h);

        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        let exposed = shift.shift(&device, &mut encoder, &mut target2, [w, h], [dx, dy]);
        queue.submit([encoder.finish()]);
        for &rect in &exposed {
            let mut encoder =
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            shift.clear(&device, &queue, &mut encoder, &target2, [w, h], rect);
            queue.submit([encoder.finish()]);
        }
        let shifted = read_records(&device, &queue, &target2, w, h);
        let (cx0, cx1) = if dx >= 0 {
            (0, dx as u32)
        } else {
            (w - (-dx) as u32, w)
        };
        let (ry0, ry1) = if dy >= 0 {
            (0, dy as u32)
        } else {
            (h - (-dy) as u32, h)
        };
        for r in 0..h {
            for c in 0..w {
                let is_exposed = (cx0..cx1).contains(&c) || (ry0..ry1).contains(&r);
                let rec = shifted[(r * w + c) as usize];
                assert_eq!(rec.is_empty(), is_exposed, "({c}, {r}) after ({dx}, {dy})");
                if !is_exposed {
                    // A pixel that stays is the one `d` back, unchanged.
                    let (oc, or) = (c as i32 - dx, r as i32 - dy);
                    let was = original[(or as u32 * w + oc as u32) as usize];
                    let bits =
                        |r: PixelRecord| (r.iter.to_bits(), r.data.map(f32::to_bits), r.flags);
                    assert_eq!(bits(rec), bits(was), "({c}, {r}) after ({dx}, {dy})");
                }
            }
        }
        if cx1 > cx0 {
            let band = Band {
                rows: 0..h,
                cols: Some(cx0..cx1),
                origin: [0, 0],
            };
            run(&mut gpu, &target2, &moved, band);
        }
        if ry1 > ry0 {
            let band = Band {
                rows: ry0..ry1,
                cols: Some(0..w),
                origin: [0, 0],
            };
            run(&mut gpu, &target2, &moved, band);
        }
        let reused = read_records(&device, &queue, &target2, w, h);
        assert!(reused.iter().all(|r| !r.is_empty()), "pixels left out");
        let differ = reused
            .iter()
            .zip(&fresh)
            .filter(|(a, b)| a.count() != b.count())
            .count();
        assert!(
            differ * 200 <= fresh.len(),
            "({dx}, {dy}): {differ} of {} pixels differ from a fresh render",
            fresh.len()
        );
    }

    // Clearing a rectangle marks exactly its pixels.
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    shift.clear(
        &device,
        &queue,
        &mut encoder,
        &target,
        [w, h],
        [10, 20, 30, 25],
    );
    queue.submit([encoder.finish()]);
    let cleared = read_records(&device, &queue, &target, w, h);
    for r in 0..h {
        for c in 0..w {
            let inside = (10..30).contains(&c) && (20..25).contains(&r);
            assert_eq!(
                cleared[(r * w + c) as usize].is_empty(),
                inside,
                "({c}, {r})"
            );
        }
    }
    // A shift swaps the output texture, so the target's generation moves
    // on, and the records stay where they are.
    let before = target.generation();
    let records = target.records().clone();
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    shift.shift(&device, &mut encoder, &mut target, [w, h], [1, 1]);
    queue.submit([encoder.finish()]);
    assert_ne!(target.generation(), before);
    assert_eq!(target.records(), &records);
    assert_eq!(target.ring(), [w - 1, h - 1]);
}
