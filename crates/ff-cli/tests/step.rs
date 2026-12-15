// SPDX-License-Identifier: GPL-3.0-or-later

//! M11a and M11b: Step mode's pictures, as golden images compared
//! perceptually (SSIM) with `tests/golden/`: an L-system generation with
//! its ghost and age colors, a curve that rewrites every line, the
//! Mandelbrot set after its first few iterations, and an IFS's copies and
//! chaos-game points. Regenerate with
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
use ff_core::ifs::{Ifs, IfsMap};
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

/// Barnsley's fern (as in the Field guide).
fn fern() -> Ifs {
    let rows = [
        [0.0, 0.0, 0.0, 0.16, 0.0, 0.0, 0.01],
        [0.85, 0.04, -0.04, 0.85, 0.0, 1.6, 0.85],
        [0.2, -0.26, 0.23, 0.22, 0.0, 1.6, 0.07],
        [-0.15, 0.28, 0.26, 0.24, 0.0, 0.44, 0.07],
    ];
    Ifs {
        name: "Fern".into(),
        three_d: false,
        maps: rows.iter().map(|r| IfsMap::from_2d(*r)).collect(),
    }
}

/// The Sierpinski triangle as three half-size maps.
fn triangle() -> Ifs {
    let rows = [
        [0.5, 0.0, 0.0, 0.5, 0.0, 0.0, 0.33],
        [0.5, 0.0, 0.0, 0.5, 1.0, 0.0, 0.33],
        [0.5, 0.0, 0.0, 0.5, 0.5, 0.866, 0.34],
    ];
    Ifs {
        name: "Triangle".into(),
        three_d: false,
        maps: rows.iter().map(|r| IfsMap::from_2d(*r)).collect(),
    }
}

/// An IFS in Step mode at `step` of its copies or points: the request for
/// the document as Step mode left it, Step mode's scene (none once the
/// full picture takes over), and the document.
fn ifs_stepped(
    system: Ifs,
    points: bool,
    step: usize,
) -> (RenderRequest, Option<ff_render::Scene>, Document) {
    let t = Instant::now();
    let drawn = Drawn::Ifs {
        system: Arc::new(system),
        file: "step.ifs".into(),
    };
    let mut doc = Document::default();
    doc.set_drawn(drawn);
    doc.refit_drawn();
    let mut step_state = StepState::default();
    assert!(step_state.open(&mut doc, true, t));
    step_state.show_points(points, t);
    step_state.press(&mut doc, Pressed::Start, t);
    for _ in 0..step {
        step_state.press(&mut doc, Pressed::Forward, t);
    }
    step_state.update(&mut doc, 0.0, true, t);
    let scene = step_state.scene().map(|s| (*s.scene).clone());
    (request(&doc), scene, doc)
}

fn request(doc: &Document) -> RenderRequest {
    let mut req = RenderRequest::drawn(
        DrawnFractal {
            drawn: doc.drawn().cloned().expect("a drawn fractal"),
            params: doc.drawn_params(),
        },
        SIZE[0],
        SIZE[1],
    );
    req.location = Location::from_view(doc.view);
    req.colors = doc.colors;
    req.palette = doc.palette.clone();
    req
}

/// M11b: the fern's copies at generations 2, 4 and 8, each map in its
/// own color over the generation before; and the Sierpinski triangle's at
/// generation 5.
#[test]
fn ifs_copies() {
    let Some(mut r) = renderer() else { return };
    for g in [2usize, 4, 8] {
        let (req, scene, _) = ifs_stepped(fern(), false, g);
        let img = r.render_scene(&req, &scene.expect("a scene"));
        let n = colors(&img);
        assert!(n >= 5, "background, ghost and four maps: {n} colors");
        golden(&format!("step_fern_copies_g{g}_240x180"), &img, 0.9);
    }
    let (req, scene, _) = ifs_stepped(triangle(), false, 5);
    let img = r.render_scene(&req, &scene.expect("a scene"));
    golden("step_triangle_copies_g5_240x180", &img, 0.9);
}

/// M11b: the fern's chaos game after 20 moves: the start point, each move
/// in its map's color, and the copy of the map used last.
#[test]
fn fern_points_after_20_moves() {
    let Some(mut r) = renderer() else { return };
    let (req, scene, _) = ifs_stepped(fern(), true, 20);
    let img = r.render_scene(&req, &scene.expect("a scene"));
    golden("step_fern_points_20_240x180", &img, 0.9);
}

/// M11b: "Hand-over to the GPU fill gives the same picture as opening the
/// IFS normally". At the last step Step mode has no scene of its own, and
/// the document it leaves draws as the IFS opened afresh does in the same
/// view.
#[test]
fn points_hand_over_to_the_full_picture() {
    let Some(mut r) = renderer() else { return };
    let last = ff_app::step::points_schedule().len();
    let (req, scene, doc) = ifs_stepped(fern(), true, last);
    assert!(scene.is_none());
    let handed = r.render(&req).expect("renders");
    let mut fresh = Document::default();
    fresh.set_drawn(Drawn::Ifs {
        system: Arc::new(fern()),
        file: "step.ifs".into(),
    });
    fresh.refit_drawn();
    assert_eq!(fresh.drawn_params(), doc.drawn_params());
    fresh.view = doc.view;
    let normal = r.render(&request(&fresh)).expect("renders");
    let c = compare(&handed, &normal).expect("same size");
    assert!(c.ssim > 0.99, "{c:?}");
}
