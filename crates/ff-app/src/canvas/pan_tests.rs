// SPDX-License-Identifier: GPL-3.0-or-later

//! The canvas renderer when the view pans and zooms
//! (docs/specs/smooth-navigation.md): pans move the image already there and
//! compute only the exposed strips, the result matches a fresh render, and
//! zooms show the last image scaled until the new one covers it.

use std::sync::Arc;

use super::*;

/// A canvas renderer on a headless GPU, or `None` (see `test_gpu`).
fn renderer() -> Option<CanvasRenderer> {
    let gpu = crate::test_gpu::gpu()?;
    Some(CanvasRenderer::new(&bench::render_state_for(&gpu)))
}

const SIZE: [u32; 2] = [160, 112];

fn overscan(margin: u32) -> Overscan {
    Overscan { margin, deep: true }
}

/// Frames until all the work (margin included) is done.
fn settle(r: &mut CanvasRenderer, doc: &Document, os: Overscan, ctx: &egui::Context) -> Frame {
    for _ in 0..100_000 {
        let frame = r.prepare(doc, SIZE, os, ctx);
        if !r.working() {
            return frame;
        }
        let _ = r
            .render_state
            .device
            .poll(wgpu::PollType::wait_indefinitely());
    }
    panic!("the image never finished");
}

/// Pans `doc` by whole pixels as the canvas does: the image moves right by
/// `dx` and down by `dy`.
fn pan(doc: &mut Document, dx: f64, dy: f64) {
    let mut frame = LocalFrame::new(SIZE, doc.view.mag, doc.frame_terms);
    frame.pan(dx, dy);
    doc.move_view(frame.offset, frame.mag);
}

/// The image a fresh renderer makes of `doc`.
fn fresh(doc: &Document, os: Overscan) -> Vec<u8> {
    let mut r = renderer().expect("GPU");
    let ctx = egui::Context::default();
    settle(&mut r, doc, os, &ctx);
    r.read_image().expect("image").2
}

/// Pixels whose colors differ by more than a little.
fn differing(a: &[u8], b: &[u8]) -> usize {
    a.chunks(4)
        .zip(b.chunks(4))
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 2))
        .count()
}

fn assert_close(reused: &[u8], fresh: &[u8], what: &str) {
    let n = reused.len() / 4;
    let d = differing(reused, fresh);
    // Moving the centre rounds it to f32 differently, which may change a
    // few chaotic pixels at the set's edge.
    assert!(
        d * 100 <= n,
        "{what}: {d} of {n} pixels differ from a fresh render"
    );
}

#[test]
fn pans_inside_the_margin_need_no_visible_pixels() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let mut doc = Document::default();
    settle(&mut r, &doc, os, &ctx);
    let before = r.pixels_iterated;
    // A whole image with its margin: every pixel once.
    assert_eq!(before, u64::from((SIZE[0] + 32) * (SIZE[1] + 32)));

    pan(&mut doc, 10.0, -6.0);
    r.prepare(&doc, SIZE, os, &ctx);
    assert_eq!(r.shifts, 1);
    // The canvas's part was all there: the image is shown at once.
    assert!(!r.busy(), "a pan within the margin shows a whole image");
    settle(&mut r, &doc, os, &ctx);
    // Only the strips the move exposed in the margin were computed.
    let target = [SIZE[0] + 32, SIZE[1] + 32];
    let strips: u64 = work::exposed([10, -6], target)
        .iter()
        .map(PixRect::area)
        .sum();
    assert_eq!(r.pixels_iterated - before, strips);
    let reused = r.read_image().expect("image").2;
    assert_close(&reused, &fresh(&doc, os), "within the margin");

    // The default margin: a 128-pixel drag right after the image is whole.
    let os = Overscan::default();
    assert_eq!(os.margin, 128);
    let mut doc = Document::default();
    settle(&mut r, &doc, os, &ctx);
    for (dx, dy) in [(40.0, 0.0), (48.0, -60.0), (40.0, -68.0)] {
        pan(&mut doc, dx, dy);
        r.prepare(&doc, SIZE, os, &ctx);
        assert!(
            !r.busy(),
            "after ({dx}, {dy}) the canvas's part is all there"
        );
    }
}

#[test]
fn pans_beyond_the_margin_and_mid_render_match_fresh_renders() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    for margin in [0, 16] {
        let os = overscan(margin);
        let mut doc = Document::default();
        doc.view.mag *= 3.0;
        settle(&mut r, &doc, os, &ctx);
        let shifts = r.shifts;
        // Far past the margin, both ways.
        pan(&mut doc, -45.0, 30.0);
        r.prepare(&doc, SIZE, os, &ctx);
        assert_eq!(r.shifts, shifts + 1);
        settle(&mut r, &doc, os, &ctx);
        let reused = r.read_image().expect("image").2;
        assert_close(&reused, &fresh(&doc, os), &format!("margin {margin}"));

        // A new image part way in (past its preview), then several pans.
        doc.view.mag *= 1.5;
        doc.sync_precise_center();
        for _ in 0..4 {
            r.prepare(&doc, SIZE, os, &ctx);
            let _ = r
                .render_state
                .device
                .poll(wgpu::PollType::wait_indefinitely());
        }
        for (dx, dy) in [(7.0, 0.0), (0.0, -12.0), (-3.0, 5.0)] {
            pan(&mut doc, dx, dy);
            r.prepare(&doc, SIZE, os, &ctx);
            let _ = r
                .render_state
                .device
                .poll(wgpu::PollType::wait_indefinitely());
        }
        settle(&mut r, &doc, os, &ctx);
        let reused = r.read_image().expect("image").2;
        assert_close(
            &reused,
            &fresh(&doc, os),
            &format!("mid-render, margin {margin}"),
        );
    }
}

#[test]
fn deep_pans_move_the_image_and_match_a_fresh_render() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let mut doc = Document::default();
    doc.view.mag = 1e18;
    doc.view.center = Complex::new(-0.743_643_887_037_151, 0.131_825_904_205_33);
    doc.params.max_iter = 2000;
    doc.sync_precise_center();
    settle(&mut r, &doc, os, &ctx);
    assert!(is_deep(r.precision), "{:?}", r.precision);
    pan(&mut doc, 23.0, 9.0);
    r.prepare(&doc, SIZE, os, &ctx);
    assert_eq!(r.shifts, 1);
    settle(&mut r, &doc, os, &ctx);
    let reused = r.read_image().expect("image").2;
    assert_close(&reused, &fresh(&doc, os), "deep");
}

#[test]
fn zooms_show_the_last_image_scaled_until_the_new_one_lands() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let mut doc = Document::default();
    let shown = settle(&mut r, &doc, os, &ctx);
    // A finished image is one layer, reaching past the canvas by the margin.
    assert_eq!(shown.layers.len(), 1);
    let [x0, y0, x1, y1] = shown.layers[0].2;
    let want = [
        -16.0,
        -16.0,
        f64::from(SIZE[0] + 16),
        f64::from(SIZE[1] + 16),
    ];
    assert!(
        [x0, y0, x1, y1]
            .iter()
            .zip(want)
            .all(|(a, b)| (a - b).abs() < 1e-6),
        "{:?}",
        shown.layers[0].2
    );

    // Zoom in 2× about the centre.
    let frame = LocalFrame::new(SIZE, doc.view.mag, doc.frame_terms);
    doc.move_view(frame.offset, doc.view.mag * 2.0);
    let first = r.prepare(&doc, SIZE, os, &ctx);
    let stand = first.layers.first().expect("a stand-in").2;
    let [w, h] = SIZE.map(|v| f64::from(v + 32));
    let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
    assert!(close(stand[2] - stand[0], 2.0 * w) && close(stand[3] - stand[1], 2.0 * h));
    let cx = (stand[0] + stand[2]) * 0.5;
    assert!(close(cx, f64::from(SIZE[0]) * 0.5), "centred: {stand:?}");
    // Once the new image is in, the stand-in goes.
    let done = settle(&mut r, &doc, os, &ctx);
    assert_eq!(done.layers.len(), 1);
}

#[test]
fn formulas_that_depend_on_the_pixel_start_over() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let text = "Placed { z = pixel + 0.0005 * scrnpix:\n z = sqr(z) + pixel\n |z| <= 4 }\n";
    let file = ff_formula::FrmFile::parse(Some("placed.frm"), text);
    let program = file.compile(&file.entries[0]).expect("compiles");
    assert!(program.uses_pixel_position());
    let mut doc = Document {
        source: Source::Formula {
            program: Arc::new(program),
            file: "placed.frm".into(),
            definition: text.into(),
        },
        ..Document::default()
    };
    let shown = settle(&mut r, &doc, os, &ctx);
    // No margin either: it would move every pixel's `scrnpix`.
    let [x0, ..] = shown.layers.last().unwrap().2;
    assert!(x0.abs() < 1e-6, "no margin: {x0}");
    pan(&mut doc, 5.0, 0.0);
    settle(&mut r, &doc, os, &ctx);
    assert_eq!(r.shifts, 0);
}

#[test]
fn distance_shading_has_no_seams_where_strips_join() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let mut doc = Document::default();
    doc.colors.mode = ff_color::ColorMode::Distance;
    doc.colors.edge_shading = true;
    settle(&mut r, &doc, os, &ctx);
    for (dx, dy) in [(30.0, 0.0), (0.0, -25.0), (-12.0, 9.0)] {
        pan(&mut doc, dx, dy);
        r.prepare(&doc, SIZE, os, &ctx);
        settle(&mut r, &doc, os, &ctx);
    }
    let reused = r.read_image().expect("image").2;
    assert_close(&reused, &fresh(&doc, os), "distance shading");
}

/// The canvas's part of the full layer, as 8-bit RGBA; pixels not computed
/// yet are transparent.
fn on_screen(r: &CanvasRenderer) -> Vec<[u8; 4]> {
    let (key, _, _) = r.image.as_ref().expect("an image");
    let v = key.view();
    ff_render::read_output_rgba_at(
        &r.render_state.device,
        &r.render_state.queue,
        r.full.target.as_ref().expect("a target"),
        [v.x0, v.y0],
        v.x1 - v.x0,
        v.y1 - v.y0,
    )
    .into_iter()
    .map(|p| p.map(ff_color::to_u8))
    .collect()
}

#[test]
fn a_pan_before_the_margin_is_rendered_shows_nothing_of_the_image_before() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let wait = |r: &CanvasRenderer| {
        let _ = r
            .render_state
            .device
            .poll(wgpu::PollType::wait_indefinitely());
    };
    // A pan part way into the visible image, and one once all of it is
    // computed but before the frame that shows it.
    for visible_done in [false, true] {
        let mut doc = Document::default();
        settle(&mut r, &doc, os, &ctx);
        // A new image somewhere else: its margin still holds the old one.
        doc.view.center = Complex::new(-0.75, 0.1);
        doc.view.mag *= 6.0;
        doc.sync_precise_center();
        loop {
            r.prepare(&doc, SIZE, os, &ctx);
            wait(&r);
            let job = r.f32_job.as_ref().expect("an f32 image");
            let started = matches!(job.stage, F32Stage::Full)
                && job.work.visible_left() < job.key.view().area();
            if (visible_done && job.work.visible_done()) || (!visible_done && started) {
                break;
            }
        }
        assert!(r.margin_stale, "the margin is still to be cleared");
        let shifts = r.shifts;
        pan(&mut doc, 12.0, -9.0);
        r.prepare(&doc, SIZE, os, &ctx);
        wait(&r);
        assert_eq!(r.shifts, shifts + 1);
        // Every pixel on screen is either not computed yet (transparent,
        // so what is under it shows) or the new image's.
        let shown = on_screen(&r);
        let want = fresh(&doc, os);
        let wrong = shown
            .iter()
            .zip(want.chunks(4))
            .filter(|(p, q)| p[3] > 0 && p.iter().zip(q.iter()).any(|(a, b)| a.abs_diff(*b) > 2))
            .count();
        assert!(
            wrong * 100 <= shown.len(),
            "visible done {visible_done}: {wrong} of {} pixels show something else",
            shown.len()
        );
        let transparent = shown.iter().filter(|p| p[3] == 0).count();
        assert!(transparent > 0, "the exposed strips are still to come");
    }
}

/// The whole target's colors, margin included, as 8-bit RGBA.
fn whole_target(r: &CanvasRenderer) -> Vec<[u8; 4]> {
    let (key, _, _) = r.image.as_ref().expect("an image");
    let [w, h] = key.target_map().size;
    ff_render::read_output_rgba_at(
        &r.render_state.device,
        &r.render_state.queue,
        r.full.target.as_ref().expect("a target"),
        [0, 0],
        w,
        h,
    )
    .into_iter()
    .map(|p| p.map(ff_color::to_u8))
    .collect()
}

#[test]
fn the_frame_that_shows_an_image_clears_its_margin() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let mut doc = Document::default();
    settle(&mut r, &doc, os, &ctx);
    // A new image somewhere else, up to the frame that shows it.
    doc.view.center = Complex::new(-0.75, 0.1);
    doc.view.mag *= 6.0;
    doc.sync_precise_center();
    while {
        r.prepare(&doc, SIZE, os, &ctx);
        let _ = r
            .render_state
            .device
            .poll(wgpu::PollType::wait_indefinitely());
        r.busy()
    } {}
    assert!(!r.margin_stale);
    // A zoom from here would copy the margin too: none of it may show the
    // image before (each pixel is not computed yet, or the new image's).
    let shown = whole_target(&r);
    let mut want = renderer().expect("GPU");
    settle(&mut want, &doc, os, &ctx);
    let want = whole_target(&want);
    let wrong = shown
        .iter()
        .zip(&want)
        .filter(|(p, q)| p[3] > 0 && p.iter().zip(q.iter()).any(|(a, b)| a.abs_diff(*b) > 2))
        .count();
    assert!(
        wrong * 100 <= shown.len(),
        "{wrong} of {} pixels show something else",
        shown.len()
    );
}

#[test]
fn random_pans_in_rotated_and_skewed_frames_match_fresh_renders() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    // A small linear congruential generator: the same pans every run.
    let mut seed = 0x2545_f491_u64;
    let mut next = move |n: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % n
    };
    let setups = [
        (
            "plain",
            crate::document::PLAIN_TERMS,
            ff_color::ColorMode::default(),
        ),
        (
            "rotated and skewed",
            [1.2, 30.0, 10.0],
            ff_color::ColorMode::default(),
        ),
        (
            "rotated, distance shading",
            [1.0, -55.0, 0.0],
            ff_color::ColorMode::Distance,
        ),
    ];
    for (what, terms, mode) in setups {
        let mut doc = Document::default();
        doc.view.center = Complex::new(-0.6, 0.2);
        doc.view.mag = 2.0;
        doc.frame_terms = terms;
        doc.colors.mode = mode;
        doc.sync_precise_center();
        settle(&mut r, &doc, os, &ctx);
        let shifts = r.shifts;
        for _ in 0..12 {
            let dx = next(81) as f64 - 40.0;
            let dy = next(81) as f64 - 40.0;
            pan(&mut doc, dx, dy);
            r.prepare(&doc, SIZE, os, &ctx);
            // Some pans wait for a few batches, some land mid-render.
            for _ in 0..next(4) {
                let _ = r
                    .render_state
                    .device
                    .poll(wgpu::PollType::wait_indefinitely());
                r.prepare(&doc, SIZE, os, &ctx);
            }
        }
        assert_eq!(r.shifts, shifts + 12, "{what}: every pan moved the image");
        settle(&mut r, &doc, os, &ctx);
        let reused = r.read_image().expect("image").2;
        assert_close(&reused, &fresh(&doc, os), what);
    }
}
