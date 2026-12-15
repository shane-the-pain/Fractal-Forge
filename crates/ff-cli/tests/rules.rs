// SPDX-License-Identifier: GPL-3.0-or-later

//! M11c, the Rules panel: "Edit a copy" of every L-system and IFS that
//! the Field guide's Try-its draw renders the same picture as the
//! original, in the same view and colors.
//!
//! Without a GPU adapter the test prints a note and passes, unless
//! `FF_REQUIRE_GPU` is set, as in CI.

use ff_app::learn::guide::try_doc;
use ff_app::rules::RulesPanel;
use ff_cli::compare::compare;
use ff_cli::learn::{still_name, try_views, TryStills};
use ff_core::drawn::Drawn;
use ff_render::{BackendChoice, GpuContext};
use image::RgbaImage;

const SIZE: [u32; 2] = [160, 100];

fn gpu() -> Option<GpuContext> {
    match GpuContext::new_headless(BackendChoice::Auto) {
        Ok(gpu) => Some(gpu),
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping the Rules panel copies: {e}");
            None
        }
    }
}

#[test]
fn copies_of_the_field_guide_rules_render_the_same() {
    let Some(gpu) = gpu() else { return };
    let mut stills = TryStills::new(gpu);
    let mut seen = Vec::new();
    for v in try_views(None).expect("the Field guide") {
        let name = still_name(&v);
        let doc = try_doc(&v.view).unwrap_or_else(|e| panic!("{name}: {e}"));
        let Some(drawn @ (Drawn::LSystem { .. } | Drawn::Ifs { .. })) = doc.drawn().cloned() else {
            continue;
        };
        let rule = match &drawn {
            Drawn::LSystem { system, .. } => format!("lsys:{}", system.name),
            Drawn::Ifs { system, .. } => format!("ifs:{}", system.name),
            Drawn::Attractor(_) => unreachable!(),
        };
        if seen.contains(&rule) {
            continue;
        }
        seen.push(rule.clone());
        let mut panel = RulesPanel::default();
        let copy = panel.copy_of(&drawn, None).expect("a copy draws");
        let mut edited = doc.clone();
        edited.edit_drawn(copy);
        let original = stills.render_doc(doc, SIZE).expect("renders");
        let copied = stills.render_doc(edited, SIZE).expect("renders");
        let a = RgbaImage::from_raw(SIZE[0], SIZE[1], original).expect("a still");
        let b = RgbaImage::from_raw(SIZE[0], SIZE[1], copied).expect("a still");
        let c = compare(&a, &b).expect("same size");
        eprintln!("{rule} ({name}): copy vs original {c:?}");
        // The IFS fill is a random walk seeded per frame; the lines are
        // exact.
        assert!(c.ssim > 0.999, "{rule} ({name}): {c:?}");
    }
    assert!(
        seen.len() >= 6,
        "the Field guide draws {} L-systems and IFS: {seen:?}",
        seen.len()
    );
}
