// SPDX-License-Identifier: GPL-3.0-or-later

//! M9c: every "Try it" view of the Field guide loads and renders.
//!
//! A golden still of every view (the stills `ff-cli learn --stills`
//! writes, smaller), compared perceptually (SSIM) with
//! `tests/golden/guide/`. Escape-time views use the bar of the other
//! golden tests, 0.9, deep ones included, as in the Showcase; the
//! L-system, IFS and attractor views use the drawn types' bars from
//! `tests/drawn.rs` (0.9, 0.8 and 0.5), since chaotic orbits land on other
//! pixels on another GPU. A view that loads the same scene in the same look
//! as an earlier one shares its golden. Regenerate with
//! `UPDATE_GOLDEN=1 cargo test -p ff-cli --test guide`.
//!
//! Without a GPU adapter the test prints a note and passes, unless
//! `FF_REQUIRE_GPU` is set, as in CI.

use std::path::PathBuf;

use ff_app::learn::guide::try_doc;
use ff_cli::compare::compare;
use ff_cli::learn::{still_name, try_views, TryStills};
use ff_core::drawn::Drawn;
use ff_render::{BackendChoice, GpuContext};
use image::RgbaImage;

/// Small, like the other goldens: 76 views add up.
const SIZE: [u32; 2] = [160, 100];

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
    let views = try_views(None).expect("the Field guide");
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    if update {
        std::fs::create_dir_all(golden_dir()).expect("golden folder");
    }
    let mut expected = Vec::new();
    let mut failures = Vec::new();
    for (i, v) in views.iter().enumerate() {
        let name = still_name(v);
        let same = views[..i]
            .iter()
            .find(|w| w.view.scene == v.view.scene && w.view.look == v.view.look);
        if let Some(first) = same {
            eprintln!("{name}: the same view as {}", still_name(first));
            continue;
        }
        let doc = try_doc(&v.view).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (min_ssim, kind) = match doc.drawn() {
            Some(Drawn::LSystem { .. }) => (0.9, "L-system"),
            Some(Drawn::Ifs { .. }) => (0.8, "IFS"),
            Some(Drawn::Attractor(_)) => (0.5, "attractor"),
            None => (0.9, "escape time"),
        };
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
