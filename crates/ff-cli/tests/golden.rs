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
use ff_cli::{parse_center_mag, HeadlessRenderer, RenderRequest};
use ff_render::BackendChoice;

/// A golden-image case.
struct Case {
    name: &'static str,
    request: RenderRequest,
    /// Minimum SSIM against the golden PNG and against the f64 CPU reference.
    /// Different GPUs round f32 differently, which reshuffles the chaotic pixels
    /// along filaments; views full of filaments get a lower bar.
    /// `thresholds_survive_fma_rounding` checks the bar is not too tight.
    min_ssim: f64,
}

fn cases() -> Vec<Case> {
    let at = |w, h, center_mag: &str| {
        let mut req = RenderRequest::default_view(w, h);
        req.view = parse_center_mag(center_mag).unwrap();
        req
    };
    vec![
        Case {
            name: "mandel_default_320x240",
            request: RenderRequest::default_view(320, 240),
            min_ssim: 0.98,
        },
        Case {
            name: "mandel_elephants_384x216",
            request: at(384, 216, "0.2925/0.0151/60"),
            min_ssim: 0.96,
        },
        Case {
            name: "mandel_seahorse_320x200",
            request: at(320, 200, "-0.7436/0.1318/30"),
            min_ssim: 0.95,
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
    let gpu = r.render(&req);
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

/// CPU only: renders each case with plain and with fused f32 arithmetic (standing
/// in for two different GPUs) and requires them to clear the case's bar with
/// margin, so the thresholds hold on hardware this test suite never ran on.
#[test]
fn thresholds_survive_fma_rounding() {
    for case in cases() {
        let plain = render_cpu(&case.request, CpuPrecision::F32);
        let fused = render_cpu(&case.request, CpuPrecision::F32Fused);
        let wide = render_cpu(&case.request, CpuPrecision::F64);
        let fma = compare(&plain, &fused).unwrap().ssim;
        let f64_ssim = compare(&plain, &wide).unwrap().ssim;
        eprintln!(
            "{}: plain vs fused {fma:.4}, plain vs f64 {f64_ssim:.4}",
            case.name
        );
        let margin = (1.0 - case.min_ssim) * 0.5;
        assert!(
            fma >= case.min_ssim + margin && f64_ssim >= case.min_ssim + margin,
            "{}: rounding alone gives SSIM {fma:.4} / {f64_ssim:.4}, too close to the {} bar",
            case.name,
            case.min_ssim
        );
    }
}
