// SPDX-License-Identifier: GPL-3.0-or-later

//! Golden-image tests for the headless renderer (SPEC.md, "Testing").
//!
//! Each case renders on the GPU and is compared perceptually (SSIM on luma) with
//!
//! 1. a committed PNG in `tests/golden/`, to catch any change in the output, and
//! 2. the CPU reference renderer in f64, to catch a golden file that was itself
//!    regenerated from a broken renderer.
//!
//! Regenerate the PNGs with `UPDATE_GOLDEN=1 cargo test -p ff-cli --test golden`
//! and review the diff before committing. Without a GPU adapter the tests print a
//! note and pass, unless `FF_REQUIRE_GPU` is set, as in CI.

use std::path::PathBuf;

use ff_cli::compare::compare;
use ff_cli::cpu::{render_cpu, CpuPrecision};
use ff_cli::{parse_center_mag, Fractal, HeadlessRenderer, RenderRequest};
use ff_color::ColorMode;
use ff_core::{Complex, Location};
use ff_render::BackendChoice;

/// A golden-image case.
struct Case {
    name: &'static str,
    request: RenderRequest,
    /// Minimum SSIM against the golden PNG and against the f64 CPU reference.
    /// Different GPUs round f32 differently, which reshuffles the chaotic pixels
    /// along filaments; views full of filaments get a lower bar.
    /// `thresholds_survive_rounding_changes` checks the bar is not too tight.
    min_ssim: f64,
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The Mandelbrot set at a Fractint center-mag location.
fn at(w: u32, h: u32, center_mag: &str) -> RenderRequest {
    let mut req = RenderRequest::default_view(w, h);
    req.location = parse_center_mag(center_mag).unwrap();
    req
}

/// A built-in type with its default parameters and corners, at Fractint's
/// default iteration limit.
fn builtin(name: &str, w: u32, h: u32) -> RenderRequest {
    let t = ff_formula::builtins::find(name).expect("built-in type");
    let mut req = RenderRequest::default_view(w, h);
    req.fractal = Fractal::builtin(name).unwrap();
    req.location = Location::Corners {
        corners: t.corners,
        third: None,
    };
    req.max_iter = Some(150);
    req
}

/// An entry of `tests/fixtures/m1.par`.
fn par(entry: &str, w: u32, h: u32) -> RenderRequest {
    let r = ff_formats::disk::load_par_entry(&fixture("m1.par"), entry, &[]).unwrap();
    assert!(r.warnings.is_empty(), "{entry}: {:?}", r.warnings);
    let mut req = RenderRequest::default_view(w, h);
    req.max_iter = Some(r.params.max_iter);
    req.fractal = Fractal {
        title: r.title,
        program: r.program,
        params: r.params,
        builtin: r.builtin,
        formula: None,
    };
    req.location = r.location;
    req
}

/// An entry of `tests/fixtures/m2.par`, colored as Fractint would (classic
/// mode, the entry's inside=, outside= and colors=).
fn classic(entry: &str, w: u32, h: u32) -> RenderRequest {
    let r = ff_formats::disk::load_par_entry(&fixture("m2.par"), entry, &[]).unwrap();
    assert!(r.warnings.is_empty(), "{entry}: {:?}", r.warnings);
    RenderRequest::from_resolved(r, w, h)
}

/// The default view in one of the smooth color modes.
fn smooth_mode(mode: ColorMode, edges: bool, w: u32, h: u32) -> RenderRequest {
    let mut req = RenderRequest::default_view(w, h);
    req.colors.mode = mode;
    req.colors.edge_shading = edges;
    req
}

/// M2's classic inside/outside test set (each entry of m2.par), with its bar.
const CLASSIC_SET: [(&str, &str, f64); 20] = [
    ("classic_mandel", "ClassicMandel", 0.9),
    ("classic_inside_zero", "InsideZero", 0.9),
    ("classic_inside_maxiter", "InsideMaxiter", 0.9),
    ("classic_zmag", "Zmag", 0.9),
    ("classic_bof60_summ", "Bof60Summ", 0.9),
    ("classic_bof61", "Bof61", 0.9),
    ("classic_epscross", "EpsCross", 0.9),
    ("classic_startrail", "StarTrail", 0.65),
    ("classic_period", "Period", 0.9),
    ("classic_fmod_inside", "FmodInside", 0.9),
    ("classic_atan_inside", "AtanInside", 0.9),
    ("classic_outside_real", "OutsideReal", 0.9),
    ("classic_outside_imag", "OutsideImag", 0.9),
    ("classic_outside_mult", "OutsideMult", 0.9),
    ("classic_outside_atan", "OutsideAtan", 0.9),
    ("classic_outside_fmod", "OutsideFmod", 0.9),
    ("classic_outside_tdis", "OutsideTdis", 0.9),
    ("classic_outside_fixed", "OutsideFixed", 0.9),
    ("classic_map_file", "MappedJulia", 0.9),
    ("classic_inline_colors", "InlineColors", 0.9),
];

fn cases() -> Vec<Case> {
    let mut cases = m1_cases();
    for (name, entry, min_ssim) in CLASSIC_SET {
        cases.push(Case {
            name,
            request: classic(entry, 160, 120),
            min_ssim,
        });
    }
    let mut cycled = classic("CycleRange", 160, 120);
    cycled.colors.cycle = 7.0;
    cases.push(Case {
        name: "classic_cycle_range_cycled",
        request: cycled,
        min_ssim: 0.9,
    });
    cases.push(Case {
        name: "distance_edges_160x120",
        request: smooth_mode(ColorMode::Distance, true, 160, 120),
        min_ssim: 0.9,
    });
    cases.push(Case {
        name: "angle_160x120",
        request: smooth_mode(ColorMode::Angle, false, 160, 120),
        min_ssim: 0.9,
    });
    cases
}

fn m1_cases() -> Vec<Case> {
    vec![
        Case {
            name: "mandel_default_320x240",
            request: RenderRequest::default_view(320, 240),
            min_ssim: 0.98,
        },
        Case {
            name: "mandel_elephants_384x216",
            request: at(384, 216, "0.2925/0.0151/60"),
            min_ssim: 0.94,
        },
        Case {
            name: "mandel_seahorse_320x200",
            request: at(320, 200, "-0.7436/0.1318/30"),
            min_ssim: 0.9,
        },
        Case {
            name: "julia_240x180",
            request: builtin("julia", 240, 180),
            min_ssim: 0.97,
        },
        Case {
            name: "newtbasin_240x180",
            request: builtin("newtbasin", 240, 180),
            min_ssim: 0.97,
        },
        Case {
            name: "magnet1m_240x180",
            request: builtin("magnet1m", 240, 180),
            min_ssim: 0.95,
        },
        Case {
            name: "phoenix_240x180",
            request: builtin("phoenix", 240, 180),
            min_ssim: 0.97,
        },
        Case {
            name: "barnsleym3_240x180",
            request: builtin("barnsleym3", 240, 180),
            min_ssim: 0.95,
        },
        Case {
            name: "par_tilted_mandel_240x180",
            request: par("TiltedMandel", 240, 180),
            min_ssim: 0.96,
        },
        Case {
            name: "par_lumpy_julia_240x180",
            request: par("LumpyJulia", 240, 180),
            min_ssim: 0.96,
        },
        Case {
            name: "par_sine_lambda_240x180",
            request: par("SineLambda", 240, 180),
            min_ssim: 0.9,
        },
    ]
}

fn renderer() -> Option<HeadlessRenderer> {
    match HeadlessRenderer::new(BackendChoice::Auto) {
        Ok(r) => Some(r),
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping golden test: {e}");
            None
        }
    }
}

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.png"))
}

fn check(name: &str) {
    let case = cases()
        .into_iter()
        .find(|c| c.name == name)
        .expect("known case");
    let req = case.request;
    let Some(mut r) = renderer() else { return };
    let gpu = r.render(&req).expect("shader compiles");
    let path = golden_path(name);

    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        gpu.save(&path).expect("write golden");
        eprintln!("updated {}", path.display());
    }
    let golden = image::open(&path)
        .unwrap_or_else(|e| {
            panic!(
                "{}: {e} (run with UPDATE_GOLDEN=1 to create it)",
                path.display()
            )
        })
        .to_rgba8();
    let vs_golden = compare(&gpu, &golden).expect("same size as golden");
    let reference = render_cpu(&req, CpuPrecision::F64);
    let vs_reference = compare(&gpu, &reference).expect("same size as reference");
    eprintln!(
        "{name} on {}: vs golden {vs_golden:?}, vs f64 reference {vs_reference:?}",
        r.adapter_summary()
    );

    if vs_golden.ssim < case.min_ssim || vs_reference.ssim < case.min_ssim {
        let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-actual.png"));
        gpu.save(&out).expect("write actual image");
        panic!(
            "{name}: SSIM vs golden {:.4}, vs f64 reference {:.4} (min {}); \
             actual image saved to {}",
            vs_golden.ssim,
            vs_reference.ssim,
            case.min_ssim,
            out.display()
        );
    }
}

#[test]
fn default_view() {
    check("mandel_default_320x240");
}

#[test]
fn elephant_valley_widescreen() {
    check("mandel_elephants_384x216");
}

#[test]
fn seahorse_valley() {
    check("mandel_seahorse_320x200");
}

#[test]
fn julia() {
    check("julia_240x180");
}

#[test]
fn newton_basins() {
    check("newtbasin_240x180");
}

#[test]
fn magnet() {
    check("magnet1m_240x180");
}

#[test]
fn phoenix() {
    check("phoenix_240x180");
}

#[test]
fn barnsley() {
    check("barnsleym3_240x180");
}

#[test]
fn par_rotated_skewed_stretched() {
    check("par_tilted_mandel_240x180");
}

#[test]
fn par_embedded_formula() {
    check("par_lumpy_julia_240x180");
}

#[test]
fn par_function_type_with_continuation_lines() {
    check("par_sine_lambda_240x180");
}

#[test]
fn classic_inside_outside_set() {
    for (name, _, _) in CLASSIC_SET {
        check(name);
    }
}

#[test]
fn classic_cycling_within_cyclerange() {
    check("classic_cycle_range_cycled");
}

#[test]
fn distance_estimate_with_edge_shading() {
    check("distance_edges_160x120");
}

#[test]
fn angle_decomposition() {
    check("angle_160x120");
}

#[test]
fn every_case_has_a_test_and_a_golden() {
    let source = include_str!("golden.rs");
    for case in cases() {
        let in_set = CLASSIC_SET.iter().any(|(n, _, _)| *n == case.name);
        assert!(
            in_set || source.contains(&format!("check(\"{}\")", case.name)),
            "{} has no #[test]",
            case.name
        );
        assert!(
            golden_path(case.name).exists(),
            "{} has no golden PNG",
            case.name
        );
    }
}

/// Moves a location by about one f32 ulp, which changes how every pixel's
/// coordinates round: a stand-in for a GPU that rounds differently.
fn nudged(location: &Location) -> Location {
    let ulps = |v: f64| f64::from(f32::EPSILON) * v.abs().max(0.25);
    match *location {
        Location::CenterMag {
            center,
            mag,
            xmag,
            rotation,
            skew,
        } => Location::CenterMag {
            center: Complex::new(center.re + ulps(center.re), center.im + ulps(center.im)),
            mag,
            xmag,
            rotation,
            skew,
        },
        Location::Corners { corners, third } => {
            let dx = ulps(corners[0].abs().max(corners[1].abs()));
            let dy = ulps(corners[2].abs().max(corners[3].abs()));
            Location::Corners {
                corners: [
                    corners[0] + dx,
                    corners[1] + dx,
                    corners[2] + dy,
                    corners[3] + dy,
                ],
                third: third.map(|t| [t[0] + dx, t[1] + dy]),
            }
        }
    }
}

/// CPU only: renders each case in f32, in f32 with every pixel's coordinates
/// rounded differently, and in f64, and requires the differences to clear the
/// case's bar with margin, so the thresholds hold on hardware this test suite
/// never ran on.
#[test]
fn thresholds_survive_rounding_changes() {
    let mut too_tight = Vec::new();
    for case in cases() {
        let plain = render_cpu(&case.request, CpuPrecision::F32);
        let mut moved = case.request.clone();
        moved.location = nudged(&case.request.location);
        let moved = render_cpu(&moved, CpuPrecision::F32);
        let wide = render_cpu(&case.request, CpuPrecision::F64);
        let ulp_ssim = compare(&plain, &moved).unwrap().ssim;
        let f64_ssim = compare(&plain, &wide).unwrap().ssim;
        eprintln!(
            "{}: f32 vs nudged f32 {ulp_ssim:.4}, f32 vs f64 {f64_ssim:.4} (bar {})",
            case.name, case.min_ssim
        );
        let margin = (1.0 - case.min_ssim) * 0.5;
        if ulp_ssim < case.min_ssim + margin || f64_ssim < case.min_ssim + margin {
            too_tight.push(format!(
                "{}: rounding alone gives SSIM {ulp_ssim:.4} / {f64_ssim:.4}, too close to the {} bar",
                case.name, case.min_ssim
            ));
        }
    }
    assert!(too_tight.is_empty(), "{}", too_tight.join("\n"));
}
