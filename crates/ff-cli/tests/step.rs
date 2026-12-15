// SPDX-License-Identifier: GPL-3.0-or-later

//! M11a: Step mode's pictures, as golden images compared perceptually
//! (SSIM) with `tests/golden/`: an L-system generation with its ghost and
//! age colors, a curve that rewrites every line, and the Mandelbrot set
//! after its first few iterations. Regenerate with
//! `UPDATE_GOLDEN=1 cargo test -p ff-cli --test step`.
//!
//! Without a GPU adapter the tests print a note and pass, unless
//! `FF_REQUIRE_GPU` is set, as in CI.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use ff_app::document::Document;
use ff_app::step::StepState;
use ff_app::stepper::Pressed;
use ff_cli::compare::compare;
use ff_cli::{HeadlessRenderer, RenderRequest};
use ff_core::drawn::Drawn;
use ff_core::lsystem::LSystem;
use ff_core::Location;
use ff_formats::DrawnFractal;
use ff_render::BackendChoice;
use image::RgbaImage;

const SIZE: [u32; 2] = [240, 180];

fn renderer() -> Option<HeadlessRenderer> {
    match HeadlessRenderer::new(BackendChoice::Auto) {
        Ok(r) => Some(r),
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping Step mode test: {e}");
            None
        }
    }
}

/// The Field guide's Sapling (an original plant).
fn sapling() -> LSystem {
    LSystem::new(
        "Sapling",
        18,
        "++++C190X",
        &[
            ('X', "F[+>16X]F[-->16X][+++>16X]F>16X".to_string()),
            ('F', "FF".to_string()),
        ],
    )
}

/// The Heighway dragon, as in the Field guide.
fn dragon() -> LSystem {
    LSystem::new(
        "Dragon",
        4,
        "C112FX",
        &[('X', "X+YF+".to_string()), ('Y', "-FX-Y".to_string())],
    )
}

/// Step mode on `system` opened at order `opened` and stepped to
/// `generation`, framed as Step mode frames it (`fit_each` frames the
/// generation itself): the request and the scene.
fn stepped(
    system: LSystem,
    opened: f64,
    generation: usize,
    fit_each: bool,
) -> (RenderRequest, ff_render::Scene) {
    let t = Instant::now();
    let drawn = Drawn::LSystem {
        system: Arc::new(system),
        file: "step.l".into(),
    };
    let mut doc = Document::default();
    doc.set_drawn(drawn.clone());
    doc.set_drawn_params([opened, 0.0, 0.0, 0.0]);
    let mut step = StepState::default();
    step.fit_each = fit_each;
    assert!(step.open(&mut doc, true, t));
    step.press(&mut doc, Pressed::Start, t);
    for _ in 0..generation {
        step.press(&mut doc, Pressed::Forward, t);
    }
    step.update(&mut doc, 0.0, true, t);
    let scene = (*step.scene().expect("a scene").scene).clone();
    let mut req = RenderRequest::drawn(
        DrawnFractal {
            drawn,
            params: doc.drawn_params(),
        },
        SIZE[0],
        SIZE[1],
    );
    req.location = Location::from_view(doc.view);
    req.colors = doc.colors;
    req.palette = doc.palette.clone();
    (req, scene)
}

fn golden(name: &str, img: &RgbaImage, min_ssim: f64) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.png"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        img.save(&path).expect("write golden");
        eprintln!("updated {}", path.display());
    }
    let want = image::open(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (UPDATE_GOLDEN=1 creates it)", path.display()))
        .to_rgba8();
    let c = compare(img, &want).expect("same size as golden");
    eprintln!("{name}: vs golden {c:?}");
    if c.ssim < min_ssim {
        let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-actual.png"));
        img.save(&out).expect("write actual image");
        panic!(
            "{name}: SSIM {:.4} (min {min_ssim}); actual image in {}",
            c.ssim,
            out.display()
        );
    }
}

/// Distinct colors in an image.
fn colors(img: &RgbaImage) -> usize {
    let mut seen: Vec<[u8; 4]> = img.pixels().map(|p| p.0).collect();
    seen.sort_unstable();
    seen.dedup();
    seen.len()
}

/// M11a: Sapling at generation 3 with age colors and the ghost of
/// generation 2, in the frame of generation 5 (the Field guide's order),
/// where Step mode was opened.
#[test]
fn sapling_generation_3_with_ghost_and_ages() {
    let Some(mut r) = renderer() else { return };
    let (req, scene) = stepped(sapling(), 5.0, 3, false);
    let img = r.render_scene(&req, &scene);
    // Background, the ghost and the ages.
    let n = colors(&img);
    assert!(n >= 4, "{n} colors");
    golden("step_sapling_g3_240x180", &img, 0.9);
}

/// M11a: the dragon curve at generation 6, framed on its own.
#[test]
fn dragon_generation_6() {
    let Some(mut r) = renderer() else { return };
    let (req, scene) = stepped(dragon(), 12.0, 6, true);
    let img = r.render_scene(&req, &scene);
    golden("step_dragon_g6_240x180", &img, 0.9);
}

/// M11a: the Mandelbrot set after 1, 2, 3 and 10 iterations: a disk, then
/// shapes closing in on the set.
#[test]
fn mandelbrot_after_a_few_iterations() {
    let Some(mut r) = renderer() else { return };
    let mut inside = Vec::new();
    for n in [1u32, 2, 3, 10] {
        let mut req = RenderRequest::default_view(SIZE[0], SIZE[1]);
        req.max_iter = Some(n);
        let img = r.render(&req).expect("renders");
        // Inside pixels have the inside color, as the centre (-0.5) has.
        let centre = *img.get_pixel(SIZE[0] / 2, SIZE[1] / 2);
        inside.push(img.pixels().filter(|p| **p == centre).count());
        golden(&format!("step_mandel_i{n}_240x180"), &img, 0.95);
    }
    // Each iteration carves more away.
    assert!(inside.windows(2).all(|w| w[0] > w[1]), "{inside:?}");
}
