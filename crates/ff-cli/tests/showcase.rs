// SPDX-License-Identifier: GPL-3.0-or-later

//! M7c: the Showcase without a window.
//!
//! - A golden still near the start of every scene (the stills
//!   `ff-cli demo showcase --scenes` writes), compared perceptually (SSIM)
//!   with `tests/golden/showcase/`. A scene that builds up (a typed
//!   formula, an L-system growing order by order) opens nearly blank, so
//!   it also gets a still 60% of the way through (`NN-name-later.png`).
//!   Escape-time scenes use the bar of the other golden tests, 0.9; the
//!   L-system, IFS and attractor scenes use the drawn types' bars from
//!   `tests/drawn.rs` (0.9, 0.8 and 0.5), since chaotic orbits land on
//!   other pixels on another GPU. Regenerate with
//!   `UPDATE_GOLDEN=1 cargo test -p ff-cli --test showcase`.
//! - Two runs give the same frame at the same time, whatever order the
//!   frames are made in: the evolver is seeded, every track is scheduled
//!   and a drawing's reveal is drawn from scratch.
//!
//! Without a GPU adapter the tests print a note and pass, unless
//! `FF_REQUIRE_GPU` is set, as in CI.

use std::path::PathBuf;

use ff_app::demo::frames::FrameOptions;
use ff_cli::compare::compare;
use ff_cli::demo::DemoFrames;
use ff_core::drawn::Drawn;
use ff_render::{BackendChoice, GpuContext};
use image::RgbaImage;

/// Small, like the other goldens; the overlays scale with the height.
const SIZE: [u32; 2] = [320, 180];

fn gpu() -> Option<GpuContext> {
    match GpuContext::new_headless(BackendChoice::Auto) {
        Ok(gpu) => Some(gpu),
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping a Showcase test: {e}");
            None
        }
    }
}

fn showcase() -> Option<DemoFrames> {
    let options = FrameOptions {
        size: SIZE,
        quality: 1.0,
        frame_seconds: 1.0 / 30.0,
        notes: false,
        calmer: false,
    };
    Some(DemoFrames::new(gpu()?, "showcase", options).expect("the Showcase"))
}

fn image(rgba: Vec<u8>) -> RgbaImage {
    RgbaImage::from_raw(SIZE[0], SIZE[1], rgba).expect("a frame of the right size")
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/showcase")
}

/// A scene's golden file: its number, name and `suffix`, such as
/// `02-into-the-valley.png`.
fn golden_name(i: usize, scene: &str, suffix: &str) -> String {
    let mut slug = String::new();
    for c in scene.to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    format!("{:02}-{}{suffix}.png", i + 1, slug.trim_end_matches('-'))
}

/// The stills to compare: each scene's opening still, and for a scene
/// that builds up (typing, or a track that steps), one 60% of the way
/// through. Each comes with its golden file's name.
fn stills(frames: &DemoFrames) -> Vec<(String, String, f64)> {
    let player = frames.maker.player();
    let timeline = player.timeline();
    let mut out = Vec::new();
    for (i, (scene, t)) in frames.maker.scene_stills().into_iter().enumerate() {
        out.push((golden_name(i, &scene, ""), scene.clone(), t));
        let step = &player.demo.steps[i];
        if step.typewriter.is_some() || step.animate.iter().any(|a| a.steps()) {
            let later = timeline.start_of(i) + 0.6 * timeline.plans[i].duration;
            out.push((
                golden_name(i, &scene, "-later"),
                scene,
                later / timeline.speed(),
            ));
        }
    }
    out
}

#[test]
fn golden_stills_open_every_scene() {
    let Some(mut frames) = showcase() else { return };
    let stills = stills(&frames);
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    if update {
        std::fs::create_dir_all(golden_dir()).expect("golden folder");
    }
    let mut failures = Vec::new();
    for (name, scene, t) in &stills {
        let (min_ssim, kind) = match frames.maker.picture_at(*t).main_doc().map(|d| d.drawn()) {
            Some(Some(Drawn::LSystem { .. })) => (0.9, "L-system"),
            Some(Some(Drawn::Ifs { .. })) => (0.8, "IFS"),
            Some(Some(Drawn::Attractor(_))) => (0.5, "attractor"),
            _ => (0.9, "escape time"),
        };
        let img = image(frames.frame(*t).expect("renders"));
        let path = golden_dir().join(name);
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
            "{scene} ({kind}) at {t:.2} s on {}: vs golden {c:?}",
            frames.adapter()
        );
        if c.ssim < min_ssim {
            let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("showcase-{name}"));
            img.save(&out).expect("write the actual image");
            failures.push(format!(
                "{name} ({scene} at {t:.2} s): SSIM {:.4} (min {min_ssim}); actual image saved to {}",
                c.ssim,
                out.display()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    // No golden is left over from a scene that is gone.
    let mut on_disk: Vec<String> = std::fs::read_dir(golden_dir())
        .expect("golden folder")
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    on_disk.sort();
    let mut expected: Vec<String> = stills.iter().map(|(name, ..)| name.clone()).collect();
    expected.sort();
    assert_eq!(on_disk, expected);
}

#[test]
fn two_runs_give_the_same_frame_at_the_same_time() {
    let Some(mut first) = showcase() else { return };
    let mut second = showcase().expect("a second GPU context");
    // Each scene's still, a moment after it (inside the moving parts: the
    // glide, cycling and palette blends, the split screen's swing, the
    // reveals, the typing, the evolver's generations) and the first moment
    // of each crossfade.
    let timeline = first.maker.player().timeline().clone();
    let speed = timeline.speed();
    let mut times = Vec::new();
    for (i, (_, t)) in first.maker.scene_stills().into_iter().enumerate() {
        times.push(t);
        times.push(t + 3.3);
        if i > 0 {
            times.push(timeline.start_of(i) / speed + 0.4);
        }
    }
    times.push(first.maker.total() - 0.5);
    let made: Vec<Vec<u8>> = times
        .iter()
        .map(|&t| first.frame(t).expect("renders"))
        .collect();
    // The second run makes them backwards.
    for (t, frame) in times.iter().zip(&made).rev() {
        let again = second.frame(*t).expect("renders");
        if again != *frame {
            let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
            let (a, b) = (out.join("showcase-run1.png"), out.join("showcase-run2.png"));
            image(frame.clone()).save(&a).expect("write run 1");
            image(again).save(&b).expect("write run 2");
            panic!(
                "the frame at {t:.2} s ({}) differs between runs: {} and {}",
                second.maker.player().current().name,
                a.display(),
                b.display()
            );
        }
    }
}
