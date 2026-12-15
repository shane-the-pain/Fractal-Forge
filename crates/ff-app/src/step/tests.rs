// SPDX-License-Identifier: GPL-3.0-or-later

//! Step mode without a GPU: what each step puts into the document and the
//! scene, framing, the last step, and leaving.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ff_core::drawn::{Drawn, MAX_SEGMENTS};
use ff_core::lsystem::LSystem;
use ff_render::Scene;

use super::*;
use crate::document::Document;
use crate::stepper::Pressed;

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

fn doc_of(system: LSystem, order: f64) -> Document {
    let mut doc = Document::default();
    doc.set_drawn(Drawn::LSystem {
        system: Arc::new(system),
        file: "test.l".into(),
    });
    doc.set_drawn_params([order, 0.0, 0.0, 0.0]);
    doc.refit_drawn();
    doc
}

fn lines(step: &StepState) -> Vec<Segment> {
    match step.scene().map(|s| &*s.scene) {
        Some(Scene::Lines(l)) => l.clone(),
        other => panic!("no lines: {other:?}"),
    }
}

/// M11a: "Stepping Sapling from generation 0 to 5 matches `LSystem::draw`
/// at each order, and back steps match forward steps."
#[test]
fn each_generation_is_the_rules_drawing_at_that_order() {
    let t = Instant::now();
    let system = sapling();
    let mut doc = doc_of(system.clone(), 5.0);
    let mut step = StepState {
        ghost: false,
        by_age: false,
        ..StepState::default()
    };
    assert!(step.open(&mut doc, true, t));
    step.press(&mut doc, Pressed::Start, t);
    let mut forward = Vec::new();
    for g in 0..=5u32 {
        step.update(&mut doc, 0.0, true, t);
        assert_eq!(
            Drawn::order(doc.drawn_params()),
            g,
            "the document holds the step"
        );
        let want = system.draw(g, MAX_SEGMENTS).segments;
        let got = lines(&step);
        assert_eq!(got, want, "generation {g}");
        forward.push(got);
        step.press(&mut doc, Pressed::Forward, t);
    }
    step.press(&mut doc, Pressed::End, t);
    step.press(&mut doc, Pressed::Start, t);
    step.press(&mut doc, Pressed::Forward, t);
    step.press(&mut doc, Pressed::Forward, t);
    step.press(&mut doc, Pressed::Forward, t);
    for g in (0..=3usize).rev() {
        step.update(&mut doc, 0.0, true, t);
        assert_eq!(lines(&step), forward[g], "back to generation {g}");
        step.press(&mut doc, Pressed::Back, t);
    }
}

/// The ghost comes first, in one dim color; the generation follows,
/// colored by age.
#[test]
fn the_ghost_lies_under_the_generation_colored_by_age() {
    let t = Instant::now();
    let system = sapling();
    let mut doc = doc_of(system.clone(), 3.0);
    let mut step = StepState::default();
    step.open(&mut doc, true, t);
    step.press(&mut doc, Pressed::Start, t);
    step.press(&mut doc, Pressed::Forward, t);
    step.press(&mut doc, Pressed::Forward, t);
    step.update(&mut doc, 0.0, true, t);
    let shades = pick_shades(&doc.colors, &doc.palette);
    let l = lines(&step);
    let before = system.draw(1, MAX_SEGMENTS).segments;
    let now = system.draw(2, MAX_SEGMENTS).segments;
    assert_eq!(l.len(), before.len() + now.len());
    assert!(l[..before.len()].iter().all(|s| s.color == shades.ghost));
    for (s, n) in l[before.len()..].iter().zip(&now) {
        assert_eq!(s.color, shades.by_age[n.age as usize]);
        assert_eq!((s.from, s.to), (n.from, n.to));
    }
    assert_eq!(
        step.scene().map(|s| s.ghost_lines),
        Some(before.len() as u64)
    );
    // Generation 2 has new lines (age 0) and a generation-old stem.
    assert!(l.iter().any(|s| s.color == shades.by_age[0]));
    assert!(l.iter().any(|s| s.color == shades.by_age[1]));
}

/// The shades go from the brightest color down, and the ghost is dimmer
/// still; the background (index 0) is never used.
#[test]
fn shades_darken_with_age() {
    let doc = doc_of(sapling(), 3.0);
    let shades = pick_shades(&doc.colors, &doc.palette);
    let light = |i: u32| {
        let c =
            doc.palette.to_gpu()[(i as usize * doc.palette.len() / 256).min(doc.palette.len() - 1)];
        linear_srgb_to_oklab([c[0], c[1], c[2]].map(srgb_to_linear))[0]
    };
    assert!(shades.by_age.iter().all(|&i| i != 0) && shades.ghost != 0);
    for w in shades.by_age.windows(2) {
        assert!(light(w[0]) >= light(w[1]) - 0.02, "{shades:?}");
    }
    assert!(
        light(shades.ghost) < light(shades.by_age[0]) * 0.6,
        "{shades:?}"
    );
}

/// M11a: "With the default framing the frame does not change between
/// generations" up to the one the picture showed; past it the frame grows
/// with the drawing; "Fit each generation" frames each one.
#[test]
fn the_frame_stays_put_unless_each_generation_is_fitted() {
    let t = Instant::now();
    let system = sapling();
    let frame = |g: u32| {
        let mut b = pad(system.draw(g, MAX_SEGMENTS).bounds);
        b[2] -= (b[3] - b[2]) * BAR_ROOM;
        location_for(b).view()
    };
    let mut doc = doc_of(system.clone(), 4.0);
    let mut step = StepState::default();
    step.open(&mut doc, false, t);
    assert_eq!(step.stepper.step, 0);
    assert_eq!(doc.view, frame(4), "framed to the generation it showed");
    // A zoom into the drawing survives the steps inside that frame.
    doc.view.mag *= 2.0;
    let zoomed = doc.view;
    for _ in 0..4 {
        step.press(&mut doc, Pressed::Forward, t);
        step.update(&mut doc, 0.0, true, t);
        assert_eq!(doc.view, zoomed);
    }
    step.press(&mut doc, Pressed::Forward, t);
    assert_eq!(doc.view, frame(5), "past it, the frame grows");
    step.press(&mut doc, Pressed::Back, t);
    assert_eq!(doc.view, frame(4));
    step.fit_each = true;
    step.press(&mut doc, Pressed::Start, t);
    step.press(&mut doc, Pressed::Forward, t);
    assert_eq!(doc.view, frame(1));
}

/// M11a: "The last generation stops at `MAX_SEGMENTS`".
#[test]
fn the_last_generation_fits_the_line_limit() {
    let t = Instant::now();
    // Five lines for each: 5ⁿ lines, 5⁸ = 390,625 fits, 5⁹ does not.
    let bush = LSystem::new("Bush", 8, "F", &[('F', "F[+F]F[-F]F".to_string())]);
    let mut doc = doc_of(bush, 2.0);
    let mut step = StepState::default();
    step.open(&mut doc, true, t);
    assert_eq!(step.last(), 8);
    assert_eq!(
        step.stepper.step, 8,
        "with less motion, the last step at once"
    );
    assert!(!step.stepper.playing);
    step.press(&mut doc, Pressed::Forward, t);
    assert_eq!(Drawn::order(doc.drawn_params()), 8);
    assert!(!step.end_reason().is_empty());
}

/// Opening plays from the start; it waits for each step to be drawn.
#[test]
fn it_plays_one_drawn_step_at_a_time() {
    let t = Instant::now();
    let mut doc = doc_of(sapling(), 4.0);
    let mut step = StepState::default();
    step.open(&mut doc, false, t);
    assert!(step.stepper.playing);
    assert_eq!(step.stepper.step, 0);
    // Not drawn yet: no step however long.
    step.update(&mut doc, 5.0, false, t);
    assert_eq!(step.stepper.step, 0);
    // Drawn: a step a second, one at a time.
    step.update(&mut doc, 0.5, true, t);
    assert_eq!(step.stepper.step, 0);
    step.update(&mut doc, 3.0, true, t + Duration::from_secs(1));
    assert_eq!(step.stepper.step, 1);
    assert_eq!(Drawn::order(doc.drawn_params()), 1);
}

/// M11a: leaving keeps the generation as the Order (the Order field can
/// also move the step), and another picture closes Step mode.
#[test]
fn leaving_keeps_the_generation() {
    let t = Instant::now();
    let mut doc = doc_of(sapling(), 5.0);
    let mut step = StepState::default();
    step.open(&mut doc, true, t);
    step.press(&mut doc, Pressed::Start, t);
    step.press(&mut doc, Pressed::Forward, t);
    step.press(&mut doc, Pressed::Forward, t);
    // The Order field moves the step too.
    doc.set_drawn_params([3.0, 0.0, 0.0, 0.0]);
    step.update(&mut doc, 0.0, true, t);
    assert_eq!(step.stepper.step, 3);
    step.close(&mut doc);
    assert!(!step.is_open() && step.scene().is_none());
    assert_eq!(Drawn::order(doc.drawn_params()), 3);
    // Another picture under Step mode closes it.
    step.open(&mut doc, true, t);
    doc.set_drawn(Drawn::LSystem {
        system: Arc::new(sapling()),
        file: "other.l".into(),
    });
    step.update(&mut doc, 0.0, true, t);
    assert!(!step.is_open());
}

/// M11a: formulas step their iteration limit from 1; leaving keeps the
/// count, or at the last step puts the settings back as they were.
#[test]
fn formulas_step_the_iteration_limit() {
    let t = Instant::now();
    let mut doc = Document::default();
    assert!(doc.auto_max_iter);
    let limit = doc.max_iter();
    let mut step = StepState::default();
    assert!(step.open(&mut doc, false, t));
    assert_eq!((doc.base_max_iter, doc.auto_max_iter), (1, false));
    assert_eq!(
        step.counter(),
        format!("Iteration 1 of {}", group(u64::from(limit)))
    );
    step.press(&mut doc, Pressed::Forward, t);
    step.press(&mut doc, Pressed::Forward, t);
    assert_eq!(doc.base_max_iter, 3);
    step.close(&mut doc);
    assert_eq!((doc.base_max_iter, doc.auto_max_iter), (3, false));
    let mut doc = Document::default();
    step.open(&mut doc, false, t);
    step.press(&mut doc, Pressed::End, t);
    assert_eq!(doc.base_max_iter, limit);
    step.close(&mut doc);
    assert_eq!(doc, Document::default(), "back as it was");
}

#[test]
fn the_schedule_reaches_the_limit() {
    assert_eq!(iteration_schedule(1), vec![1]);
    assert_eq!(iteration_schedule(10), (1..=10).collect::<Vec<_>>());
    let s = iteration_schedule(1000);
    assert_eq!(&s[..50], (1..=50).collect::<Vec<_>>().as_slice());
    assert_eq!(s.last(), Some(&1000));
    assert!(s.windows(2).all(|w| w[0] < w[1]));
    assert!(s.len() < 100, "{}", s.len());
    assert_eq!(group(1_048_576), "1,048,576");
    assert_eq!(group(12), "12");
}

/// Trace draws the generation again a few lines a frame (the ghost at
/// once), then is over.
#[test]
fn trace_paces_the_drawing() {
    let t = Instant::now();
    let mut doc = doc_of(sapling(), 4.0);
    let mut step = StepState::default();
    step.open(&mut doc, true, t);
    step.update(&mut doc, 0.0, true, t);
    let id = step.scene().map(|s| s.id);
    assert!(step.scene().is_some_and(|s| s.pace.is_none()));
    step.trace();
    step.update(&mut doc, 0.0, true, t);
    let scene = step.scene().expect("a scene").clone();
    assert_ne!(Some(scene.id), id, "drawn again");
    let n = sapling()
        .draw(step.last() as u32, MAX_SEGMENTS)
        .segments
        .len() as f64;
    let per = scene.pace.expect("paced");
    assert!(
        (per as f64) * 60.0 * TRACE_SECONDS >= n,
        "done within the time"
    );
    assert!(step.tracing());
    step.drawn();
    assert!(!step.tracing());
    step.update(&mut doc, 0.0, true, t);
    assert_eq!(
        step.scene().map(|s| s.id),
        Some(scene.id),
        "not drawn a third time"
    );
}

/// With less motion, play still moves a whole generation at a time and
/// never traces.
#[test]
fn with_less_motion_play_jumps_whole_steps() {
    let t = Instant::now();
    let mut doc = doc_of(sapling(), 4.0);
    let mut step = StepState::default();
    step.open(&mut doc, true, t);
    step.press(&mut doc, Pressed::Start, t);
    step.press(&mut doc, Pressed::Play, t);
    step.update(&mut doc, 0.0, true, t);
    step.update(&mut doc, 1.5, true, t + Duration::from_secs(2));
    assert_eq!(step.stepper.step, 1);
    assert_eq!(Drawn::order(doc.drawn_params()), 1);
    assert!(step.scene().is_some_and(|s| s.pace.is_none()));
    assert!(!step.tracing());
}

/// M11a: "Trace draws the first k lines in drawing order (GPU test,
/// 64×64)". One paced batch of k lines gives the same pixels as a drawing
/// of only the ghost and the generation's first k lines.
#[test]
fn trace_draws_the_first_lines_in_order() {
    use ff_core::PixelRecord;
    use ff_render::{read_records, GeometryPass, RenderTarget};
    let Some(gpu) = crate::test_gpu::gpu() else {
        return;
    };
    let size = [64u32, 64];
    let t = Instant::now();
    let mut doc = doc_of(sapling(), 4.0);
    let mut step = StepState::default();
    step.open(&mut doc, true, t);
    step.press(&mut doc, Pressed::Back, t);
    step.update(&mut doc, 0.0, true, t);
    step.trace();
    step.update(&mut doc, 0.0, true, t);
    let traced = step.scene().expect("a scene").clone();
    let all = lines(&step);
    let ghost = traced.ghost_lines as usize;
    assert!(ghost > 0, "the ghost is drawn first");
    let map = doc.location().pixel_map(size);
    let geometry = GeometryPass::new(&gpu.device);
    let draw = |scene: &Scene, units: Option<u64>| -> Vec<PixelRecord> {
        let target = RenderTarget::new(&gpu.device, size[0], size[1]);
        let mut job = geometry.start(&gpu.device, &gpu.queue, &target, &map, scene);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        job.encode_batch(&geometry, &gpu.queue, &mut encoder, units);
        gpu.queue.submit([encoder.finish()]);
        while units.is_none() && !job.is_done() {
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            job.encode_batch(&geometry, &gpu.queue, &mut encoder, None);
            gpu.queue.submit([encoder.finish()]);
        }
        read_records(&gpu.device, &gpu.queue, &target, size[0], size[1])
    };
    let whole = draw(&traced.scene, None);
    let mut checked = 0;
    for k in [1usize, 7, 40] {
        let k = k.min(all.len() - ghost);
        let paced = draw(&traced.scene, Some((ghost + k) as u64));
        let first = draw(&Scene::Lines(all[..ghost + k].to_vec()), None);
        assert!(paced == first, "the first {k} lines");
        if ghost + k < all.len() && paced != whole {
            checked += 1;
        }
    }
    assert!(checked > 0, "a part differs from the whole drawing");
}

// M11b: IFS steps.

use ff_core::ifs::{Ifs, IfsMap};

fn fern() -> Ifs {
    let rows = [
        [0.0, 0.0, 0.0, 0.16, 0.0, 0.0, 0.01],
        [0.85, 0.04, -0.04, 0.85, 0.0, 1.6, 0.85],
        [0.2, -0.26, 0.23, 0.22, 0.0, 1.6, 0.07],
        [-0.15, 0.28, 0.26, 0.24, 0.0, 0.44, 0.07],
    ];
    Ifs {
        name: "fern".into(),
        three_d: false,
        maps: rows.iter().map(|r| IfsMap::from_2d(*r)).collect(),
    }
}

fn ifs_doc(system: Ifs) -> Document {
    let mut doc = Document::default();
    doc.set_drawn(Drawn::Ifs {
        system: Arc::new(system),
        file: "test.ifs".into(),
    });
    doc.refit_drawn();
    doc
}

/// Generation k of copies: 4ᵏ boxes of four lines over the generation
/// before, each box colored by its map; the document keeps its maps.
#[test]
fn ifs_copies_multiply_each_step() {
    let t = Instant::now();
    let mut doc = ifs_doc(fern());
    let drawn = doc.drawn().cloned();
    let mut step = StepState::default();
    assert!(step.open(&mut doc, false, t));
    assert!(step.is_ifs() && !step.is_points());
    // 4 maps: the box cap (262,144) allows 9 generations.
    assert_eq!(step.last(), 9);
    step.update(&mut doc, 0.0, true, t);
    assert_eq!(lines(&step).len(), 4);
    for g in 1..=3usize {
        step.press(&mut doc, Pressed::Forward, t);
        step.update(&mut doc, 0.0, true, t);
        let l = lines(&step);
        let ghost = step.scene().map_or(0, |s| s.ghost_lines) as usize;
        assert_eq!(ghost, 4 * 4usize.pow(g as u32 - 1));
        assert_eq!(l.len() - ghost, 4 * 4usize.pow(g as u32));
        let colors: std::collections::BTreeSet<u32> = l[ghost..].iter().map(|s| s.color).collect();
        assert_eq!(colors.len(), 4, "a color for each map");
    }
    assert_eq!(
        step.counter(),
        "Generation 3 of 9 · 64 copies",
        "{}",
        step.counter()
    );
    step.close(&mut doc);
    assert_eq!(doc.drawn().cloned(), drawn);
}

#[test]
fn the_points_schedule_speeds_up_to_the_full_picture() {
    let s = points_schedule();
    assert_eq!(&s[..21], (0..=20).collect::<Vec<_>>().as_slice());
    assert_eq!(s[21], 30);
    assert_eq!(s[20 + STRIDE_STEPS], 80);
    assert_eq!(s[21 + STRIDE_STEPS], 180);
    assert_eq!(s.last(), Some(&MAX_POINTS));
    assert!(s.windows(2).all(|w| w[0] < w[1] && w[1] - w[0] <= 1000));
}

/// The points of the points view: the middles of their plus signs.
fn dots(step: &StepState) -> Vec<[f32; 2]> {
    let ghost = step.scene().map_or(0, |s| s.ghost_lines) as usize;
    lines(step)[ghost..]
        .chunks(2)
        .map(|plus| {
            let s = plus[0];
            [(s.from[0] + s.to[0]) / 2.0, (s.from[1] + s.to[1]) / 2.0]
        })
        .collect()
}

fn close_to(a: [f32; 2], b: [f64; 3]) -> bool {
    (f64::from(a[0]) - b[0]).abs() < 1e-5 && (f64::from(a[1]) - b[1]).abs() < 1e-5
}

/// M11b: "steps 1 to 20 match `Ifs::orbit` with the same seed, back steps
/// are exact". The points are the chaos game's moves (the walk that
/// `Ifs::orbit` makes, see `ff-core`), and stepping back shows what
/// stepping forward did.
#[test]
fn points_are_the_chaos_game_and_step_back_exactly() {
    let t = Instant::now();
    let mut doc = ifs_doc(fern());
    let mut step = StepState::default();
    step.open(&mut doc, true, t);
    step.show_points(true, t);
    assert!(step.is_points());
    let walk = fern().walk([0.0; 3], 20, POINT_SEED);
    let mut forward = Vec::new();
    for n in 0..=20usize {
        if n > 0 {
            step.press(&mut doc, Pressed::Forward, t);
        }
        step.update(&mut doc, 0.0, true, t);
        let d = dots(&step);
        // The start point, then each move.
        assert_eq!(d.len(), n + 1);
        for (i, (p, _)) in walk.iter().take(n).enumerate() {
            assert!(
                close_to(d[i + 1], *p),
                "move {}: {:?} {p:?}",
                i + 1,
                d[i + 1]
            );
        }
        forward.push(lines(&step));
    }
    assert!(
        step.counter().starts_with("Point 20 · map "),
        "{}",
        step.counter()
    );
    for n in (0..20usize).rev() {
        step.press(&mut doc, Pressed::Back, t);
        step.update(&mut doc, 0.0, true, t);
        assert_eq!(lines(&step), forward[n], "back to {n}");
    }
    // The last step hands over to the full picture.
    step.press(&mut doc, Pressed::End, t);
    step.update(&mut doc, 0.0, true, t);
    assert!(step.scene().is_none());
    assert!(step.counter().contains("then the full picture"));
}

/// M11b: "a start point clicked far outside lands within one pixel of the
/// shape in under 30 steps for the fern".
#[test]
fn a_far_start_point_is_pulled_onto_the_fern() {
    let t = Instant::now();
    let f = fern();
    let mut doc = ifs_doc(f.clone());
    let mut step = StepState::default();
    step.open(&mut doc, true, t);
    step.show_points(true, t);
    let b = f.bounds().expect("bounded");
    let (w, h) = (b[1] - b[0], b[3] - b[2]);
    // A pixel of an 800-pixel-high picture of the fern.
    let pixel = h.max(w) / 800.0;
    let shape = f.sample(200_000, 99);
    let far = [b[1] + 2.0 * w, b[3] + h];
    step.set_start(far, t);
    assert!(step.stepper.playing && step.stepper.step == 0);
    let walk = f.walk([far[0], far[1], 0.0], 30, POINT_SEED);
    let near = |p: [f64; 3]| {
        shape
            .iter()
            .map(|q| (q[0] - p[0]).hypot(q[1] - p[1]))
            .fold(f64::MAX, f64::min)
    };
    let landed = walk.iter().position(|(p, _)| near(*p) < pixel);
    assert!(landed.is_some_and(|k| k < 30), "{landed:?}");
    // The scene starts from the new point.
    step.update(&mut doc, 0.0, true, t);
    let d = dots(&step);
    assert_eq!(d.len(), 1);
    assert!(close_to(d[0], [far[0], far[1], 0.0]));
}

/// M11b: "generation 8 of the fern covers the same pixels as the
/// chaos-game density within a small tolerance at 256×256". Each box of
/// generation 8 is filled (with its sides, for boxes thinner than a
/// pixel); every pixel the chaos game reaches is inside one, and the boxes
/// cover little else.
#[test]
fn fern_copies_cover_the_chaos_game() {
    let f = fern();
    let start = super::start_box(&f);
    let b = super::outline(&start);
    let n = 256usize;
    let px = |p: [f64; 2]| -> Option<usize> {
        let x = ((p[0] - b[0]) / (b[1] - b[0]) * n as f64).floor();
        let y = ((p[1] - b[2]) / (b[3] - b[2]) * n as f64).floor();
        (x >= 0.0 && y >= 0.0 && x < n as f64 && y < n as f64).then(|| y as usize * n + x as usize)
    };
    let mut density = vec![false; n * n];
    for p in f.sample(1_000_000, 5) {
        if let Some(i) = px(p) {
            density[i] = true;
        }
    }
    let mut boxes = vec![false; n * n];
    for (bx, _) in f.copies(&start, 8) {
        let o = super::outline(&bx);
        let c = bx.corners();
        let centre = [(c[0][0] + c[2][0]) / 2.0, (c[0][1] + c[2][1]) / 2.0];
        if let Some(i) = px(centre) {
            boxes[i] = true;
        }
        // The sides too: a box thinner than a pixel holds no pixel centre.
        let pixel = (b[1] - b[0]).max(b[3] - b[2]) / n as f64;
        for k in 0..4 {
            let (a, e) = (c[k], c[(k + 1) % 4]);
            let len = (e[0] - a[0]).hypot(e[1] - a[1]);
            let steps = (2.0 * len / pixel).ceil().max(1.0) as usize;
            for j in 0..=steps {
                let t = j as f64 / steps as f64;
                if let Some(i) = px([a[0] + (e[0] - a[0]) * t, a[1] + (e[1] - a[1]) * t]) {
                    boxes[i] = true;
                }
            }
        }
        let step_x = (b[1] - b[0]) / n as f64;
        let step_y = (b[3] - b[2]) / n as f64;
        let x0 = ((o[0] - b[0]) / step_x).floor().max(0.0) as usize;
        let x1 = (((o[1] - b[0]) / step_x).ceil() as usize).min(n);
        let y0 = ((o[2] - b[2]) / step_y).floor().max(0.0) as usize;
        let y1 = (((o[3] - b[2]) / step_y).ceil() as usize).min(n);
        for y in y0..y1 {
            for x in x0..x1 {
                let p = [
                    b[0] + (x as f64 + 0.5) * step_x,
                    b[2] + (y as f64 + 0.5) * step_y,
                ];
                if bx.contains(p, 0.0) {
                    boxes[y * n + x] = true;
                }
            }
        }
    }
    let count = |v: &[bool]| v.iter().filter(|&&x| x).count();
    let both = density
        .iter()
        .zip(&boxes)
        .filter(|(a, b)| **a && **b)
        .count();
    let (d, c) = (count(&density), count(&boxes));
    eprintln!("density {d} pixels, boxes {c}, both {both}");
    assert!(both as f64 >= 0.995 * d as f64, "the boxes miss the fern");
    assert!((c as f64) <= 1.4 * d as f64, "the boxes cover much more");
}
