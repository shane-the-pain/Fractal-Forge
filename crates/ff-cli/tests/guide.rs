// SPDX-License-Identifier: GPL-3.0-or-later

//! M9c: every "Try it" view of the Field guide loads and renders.
//!
//! A golden still of every view (the stills `ff-cli learn --stills`
//! writes, smaller), compared perceptually (SSIM) with
//! `tests/golden/guide/`. Escape-time views use the bar of the other
//! golden tests, 0.9, deep ones included, as in the Showcase; the
//! L-system, IFS and attractor views use the drawn types' bars from
//! `tests/drawn.rs` (0.9, 0.8 and 0.5), since chaotic orbits land on other
//! pixels on another GPU. A view whose pixels are mostly chaos gets its own
//! bar in [`LOWER_BARS`], and `bars_survive_rounding_changes` checks, as
//! `tests/golden.rs` does for its cases, that rounding alone stays clear of
//! every escape-time bar. A view that loads the same scene in the same look
//! as an earlier one shares its golden. Regenerate with
//! `UPDATE_GOLDEN=1 cargo test -p ff-cli --test guide`.
//!
//! Without a GPU adapter the tests print a note and pass, unless
//! `FF_REQUIRE_GPU` is set, as in CI.

use std::path::PathBuf;

use ff_app::demo::ladder::is_deep;
use ff_app::document::Document;
use ff_app::learn::guide::try_doc;
use ff_cli::compare::compare;
use ff_cli::learn::{still_name, try_views, TryStills, TryView};
use ff_core::drawn::Drawn;
use ff_core::Complex;
use ff_render::{BackendChoice, GpuContext};
use image::RgbaImage;

/// Small, like the other goldens: 76 views add up.
const SIZE: [u32; 2] = [160, 100];

/// Escape-time scenes whose pixels are mostly chaos at [`SIZE`], with the
/// bar each needs instead of 0.9.
const LOWER_BARS: &[(&str, f64)] = &[
    // The flames over the little ship: the burning ship's abs() folds throw
    // neighbouring points far apart, so moving the centre by a few f32 ulps
    // alone gives SSIM 0.85 (lavapipe), and WARP drew it at 0.887. Same bar
    // as `classic_startrail` in `tests/golden.rs`.
    ("ShipInFlames", 0.65),
];

/// The bar a view's still must reach against its golden, and its kind.
fn bar(scene: &str, doc: &Document) -> (f64, &'static str) {
    match doc.drawn() {
        Some(Drawn::LSystem { .. }) => (0.9, "L-system"),
        Some(Drawn::Ifs { .. }) => (0.8, "IFS"),
        Some(Drawn::Attractor(_)) => (0.5, "attractor"),
        None => {
            let lower = LOWER_BARS.iter().find(|(s, _)| *s == scene);
            (lower.map_or(0.9, |(_, b)| *b), "escape time")
        }
    }
}

/// The views to check, without the ones that load the same scene in the
/// same look as an earlier view (they share its golden).
fn unique_views() -> Vec<TryView> {
    let views = try_views(None).expect("the Field guide");
    let mut unique: Vec<TryView> = Vec::new();
    for v in views {
        let same = unique
            .iter()
            .find(|w| w.view.scene == v.view.scene && w.view.look == v.view.look);
        if let Some(first) = same {
            eprintln!("{}: the same view as {}", still_name(&v), still_name(first));
        } else {
            unique.push(v);
        }
    }
    unique
}

fn gpu() -> Option<GpuContext> {
    match GpuContext::new_headless(BackendChoice::Auto) {
        Ok(gpu) => Some(gpu),
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping the Field guide stills: {e}");
            None
        }
    }
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/guide")
}

#[test]
fn every_try_it_view_renders_like_its_golden() {
    let Some(gpu) = gpu() else { return };
    let mut stills = TryStills::new(gpu);
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    if update {
        std::fs::create_dir_all(golden_dir()).expect("golden folder");
    }
    let mut expected = Vec::new();
    let mut failures = Vec::new();
    for v in &unique_views() {
        let name = still_name(v);
        let doc = try_doc(&v.view).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (min_ssim, kind) = bar(&v.view.scene, &doc);
        let rgba = stills
            .render(&v.view, SIZE)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let img = RgbaImage::from_raw(SIZE[0], SIZE[1], rgba).expect("a still of the right size");
        let path = golden_dir().join(&name);
        if update {
            img.save(&path).expect("write golden");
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
        let c = compare(&img, &golden).expect("same size as the golden");
        eprintln!(
            "{name} ({kind}, scene {}) on {}: vs golden {c:?}",
            v.view.scene,
            stills.adapter()
        );
        if c.ssim < min_ssim {
            let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("guide-{name}"));
            img.save(&out).expect("write the actual image");
            failures.push(format!(
                "{name} (scene {}): SSIM {:.4} (min {min_ssim}); actual image saved to {}",
                v.view.scene,
                c.ssim,
                out.display()
            ));
        }
        expected.push(name);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    // No golden is left over from a view that is gone.
    let mut on_disk: Vec<String> = std::fs::read_dir(golden_dir())
        .expect("golden folder")
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    on_disk.sort();
    expected.sort();
    assert_eq!(on_disk, expected);
}

/// Renders every escape-time view as it is and with its centre moved by a
/// few `f32` ulps (the nudge of `tests/golden.rs`), and requires the
/// difference to clear the view's bar with margin, so the bars hold on GPUs
/// that round differently. Deep views are skipped: they are not drawn in
/// `f32`, and a nudge that size moves them by many pixels.
#[test]
fn bars_survive_rounding_changes() {
    let Some(gpu) = gpu() else { return };
    let mut stills = TryStills::new(gpu);
    let mut render = |doc: Document| {
        let rgba = stills.render_doc(doc, SIZE).expect("a still");
        RgbaImage::from_raw(SIZE[0], SIZE[1], rgba).expect("a still of the right size")
    };
    let ulps = |v: f64| f64::from(f32::EPSILON) * v.abs().max(0.25);
    let mut too_tight = Vec::new();
    for v in &unique_views() {
        let name = still_name(v);
        let doc = try_doc(&v.view).unwrap_or_else(|e| panic!("{name}: {e}"));
        if doc.drawn().is_some() || is_deep(&doc, SIZE) {
            continue;
        }
        let (min_ssim, _) = bar(&v.view.scene, &doc);
        let plain = render(doc.clone());
        let (ux, uy) = (ulps(doc.view.center.re), ulps(doc.view.center.im));
        let mut worst = f64::INFINITY;
        for (dx, dy) in [(1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (-2.0, 1.0)] {
            let mut moved = doc.clone();
            moved.move_view(Complex::new(dx * ux, dy * uy), doc.view.mag);
            worst = worst.min(compare(&plain, &render(moved)).unwrap().ssim);
        }
        eprintln!("{name}: nudged {worst:.4} (bar {min_ssim})");
        let margin = (1.0 - min_ssim) * 0.5;
        if worst < min_ssim + margin {
            too_tight.push(format!(
                "{name} (scene {}): rounding alone gives SSIM {worst:.4}, too close to the {min_ssim} bar",
                v.view.scene
            ));
        }
    }
    assert!(too_tight.is_empty(), "{}", too_tight.join("\n"));
}
