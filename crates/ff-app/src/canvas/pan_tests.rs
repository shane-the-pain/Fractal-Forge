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

/// Waits until the GPU has done everything `r` sent it. Real GPUs work
/// asynchronously: until then, batches sent may still be running.
fn wait(r: &CanvasRenderer) {
    let _ = r
        .render_state
        .device
        .poll(wgpu::PollType::wait_indefinitely());
}

/// Frames until all the work (margin included) is done.
fn settle(r: &mut CanvasRenderer, doc: &Document, os: Overscan, ctx: &egui::Context) -> Frame {
    for _ in 0..100_000 {
        let frame = r.prepare(doc, SIZE, os, ctx);
        if !r.working() {
            return frame;
        }
        wait(r);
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

/// Zooms `doc` in by `factor` about the canvas's centre, as a key does.
fn zoom(doc: &mut Document, factor: f64) {
    let frame = LocalFrame::new(SIZE, doc.view.mag, doc.frame_terms);
    doc.move_view(frame.offset, doc.view.mag * factor);
}

/// The stand-in's texture, once the renderer has made one.
fn stand_texture(r: &CanvasRenderer) -> Option<egui::TextureId> {
    r.stand.texture.as_ref().map(|(_, id, _)| *id)
}

/// Where a layer lands on the canvas, `[x0, y0, x1, y1]`, to within a
/// millionth of a pixel.
fn assert_rect(rect: [f64; 4], want: [f64; 4], what: &str) {
    assert!(
        rect.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6),
        "{what}: {rect:?}, want {want:?}"
    );
}

/// `[x0, y0, x1, y1]` of the canvas, grown by `m` pixels on every side.
fn canvas_rect(m: f64) -> [f64; 4] {
    let [w, h] = SIZE.map(f64::from);
    [-m, -m, w + m, h + m]
}

/// The canvas's `[x0, y0, x1, y1]` grown by `m` pixels on every side and
/// scaled 2× about its centre: where an image lands after a 2× zoom.
fn zoomed_rect(m: f64) -> [f64; 4] {
    let [w, h] = SIZE.map(f64::from);
    [
        -w / 2.0 - 2.0 * m,
        -h / 2.0 - 2.0 * m,
        1.5 * w + 2.0 * m,
        1.5 * h + 2.0 * m,
    ]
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

/// A finished image has every pixel: a pixel not computed is transparent.
/// (The 1% that `assert_close` allows would hide a missing row or column.)
fn assert_whole(image: &[u8], what: &str) {
    let missing = image.chunks(4).filter(|p| p[3] != 255).count();
    assert_eq!(missing, 0, "{what}: {missing} pixels are not computed");
}

fn assert_close(reused: &[u8], fresh: &[u8], what: &str) {
    assert_whole(reused, what);
    assert_whole(fresh, &format!("{what} (fresh render)"));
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
        // The margin's batch from the frame before may still be on the GPU,
        // but no pixel the canvas shows is left to compute.
        assert_eq!(
            r.visible_pixels_left(),
            0,
            "after ({dx}, {dy}) the canvas's part is all there"
        );
        // Once the GPU has caught up, the image counts as whole.
        wait(&r);
        r.prepare(&doc, SIZE, os, &ctx);
        assert!(!r.busy(), "after ({dx}, {dy}) the image is whole");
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
            wait(&r);
        }
        for (dx, dy) in [(7.0, 0.0), (0.0, -12.0), (-3.0, 5.0)] {
            pan(&mut doc, dx, dy);
            r.prepare(&doc, SIZE, os, &ctx);
            wait(&r);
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
    let ctx = egui::Context::default();
    let os = overscan(16);
    // `scrnpix` follows the pixel's place in the picture and `center` the
    // view's centre: a pixel a pan moves would keep the old value.
    for (file, text) in [
        (
            "placed.frm",
            "Placed { z = pixel + 0.0005 * scrnpix:\n z = sqr(z) + pixel\n |z| <= 4 }\n",
        ),
        (
            "centred.frm",
            "Centred { z = pixel + 0.5 * center:\n z = sqr(z) + pixel\n |z| <= 4 }\n",
        ),
    ] {
        let Some(mut r) = renderer() else { return };
        let parsed = ff_formula::FrmFile::parse(Some(file), text);
        let program = parsed.compile(&parsed.entries[0]).expect("compiles");
        assert!(program.uses_pixel_position(), "{file}");
        let mut doc = Document {
            source: Source::Formula {
                program: Arc::new(program),
                file: file.into(),
                definition: text.into(),
            },
            ..Document::default()
        };
        let shown = settle(&mut r, &doc, os, &ctx);
        // No margin either: no pan could use it.
        let [x0, ..] = shown.layers.last().unwrap().2;
        assert!(x0.abs() < 1e-6, "{file}: no margin: {x0}");
        pan(&mut doc, 5.0, 0.0);
        settle(&mut r, &doc, os, &ctx);
        assert_eq!(r.shifts, 0, "{file}");
        let image = r.read_image().expect("image").2;
        assert_close(&image, &fresh(&doc, os), file);
    }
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

/// A pan colors only what it changed: the strips it exposed, the pixels
/// next to them, and the image's new far edges, which distance shading
/// colored from pixels the pan took away. With no margin, the far edges are
/// on screen.
#[test]
fn a_pan_colors_only_what_it_changed() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(0);
    let mut doc = Document::default();
    doc.colors.mode = ff_color::ColorMode::Distance;
    doc.colors.edge_shading = true;
    settle(&mut r, &doc, os, &ctx);
    let recolors = r.full_recolors;
    let [w, h] = SIZE.map(|v| v as usize);
    // The far edge each pan makes: a column (x) or a row (y).
    for ((dx, dy), (column, at)) in [
        ((30.0, 0.0), (true, w - 1)),
        ((-17.0, 0.0), (true, 0)),
        ((0.0, 25.0), (false, h - 1)),
        ((0.0, -9.0), (false, 0)),
    ] {
        pan(&mut doc, dx, dy);
        r.prepare(&doc, SIZE, os, &ctx);
        settle(&mut r, &doc, os, &ctx);
        let reused = r.read_image().expect("image").2;
        let want = fresh(&doc, os);
        let what = format!("after ({dx}, {dy})");
        assert_close(&reused, &want, &what);
        let edge: Vec<usize> = if column {
            (0..h).map(|y| y * w + at).collect()
        } else {
            (0..w).map(|x| at * w + x).collect()
        };
        let pixel = |image: &[u8], i: usize| image[i * 4..i * 4 + 4].to_vec();
        let differ = edge
            .iter()
            .filter(|&&i| differing(&pixel(&reused, i), &pixel(&want, i)) > 0)
            .count();
        assert!(
            differ * 50 <= edge.len(),
            "{what}: {differ} of the far edge's {} pixels differ",
            edge.len()
        );
    }
    assert_eq!(r.full_recolors, recolors, "a pan colored the whole image");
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
        assert_whole(&want, "the fresh render");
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
        wait(&r);
        r.busy()
    } {}
    assert!(!r.margin_stale);
    // A zoom from here would copy the margin too: none of it may show the
    // image before (each pixel is not computed yet, or the new image's).
    let shown = whole_target(&r);
    let mut want = renderer().expect("GPU");
    settle(&mut want, &doc, os, &ctx);
    let want = whole_target(&want);
    assert_whole(want.as_flattened(), "the fresh render");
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
                wait(&r);
                r.prepare(&doc, SIZE, os, &ctx);
            }
        }
        assert_eq!(r.shifts, shifts + 12, "{what}: every pan moved the image");
        settle(&mut r, &doc, os, &ctx);
        let reused = r.read_image().expect("image").2;
        assert_close(&reused, &fresh(&doc, os), what);
    }
}

#[test]
fn a_zoom_soon_after_a_pan_shows_the_panned_image_scaled() {
    let ctx = egui::Context::default();
    for margin in [0, 16] {
        let Some(mut r) = renderer() else { return };
        let os = overscan(margin);
        let mut doc = Document::default();
        settle(&mut r, &doc, os, &ctx);
        // A pan past the margin: strips of the canvas's part are still to
        // come, and the image the zoom replaces is not whole.
        pan(&mut doc, 40.0, 25.0);
        r.prepare(&doc, SIZE, os, &ctx);
        assert!(r.busy(), "margin {margin}: the strips are on their way");
        zoom(&mut doc, 2.0);
        let first = r.prepare(&doc, SIZE, os, &ctx);
        // The first frame after the zoom paints the panned image, margin
        // and all, at twice its size about the centre, under the new one.
        let stand = stand_texture(&r).expect("a stand-in");
        assert_eq!(first.layers[0].0, stand, "margin {margin}: a stand-in");
        let m = f64::from(margin);
        assert_rect(first.layers[0].2, zoomed_rect(m), "the stand-in");
        let done = settle(&mut r, &doc, os, &ctx);
        assert_eq!(done.layers.len(), 1, "margin {margin}: the stand-in goes");
    }
}

#[test]
fn a_zoom_soon_after_a_deep_pan_shows_the_panned_image_scaled() {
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
    assert!(r.busy(), "the deep image is coming in again");
    zoom(&mut doc, 2.0);
    let first = r.prepare(&doc, SIZE, os, &ctx);
    let stand = stand_texture(&r).expect("a stand-in");
    assert_eq!(first.layers[0].0, stand, "a stand-in");
    assert_rect(first.layers[0].2, zoomed_rect(16.0), "the stand-in");
    let done = settle(&mut r, &doc, os, &ctx);
    assert_eq!(done.layers.len(), 1, "the stand-in goes");
}

#[test]
fn a_zoom_undone_before_it_lands_shows_the_image_before() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let doc = Document::default();
    settle(&mut r, &doc, os, &ctx);
    let before = r.image.as_ref().expect("an image").0.clone();
    // A zoom, undone before the zoomed image is in.
    let mut zoomed = doc.clone();
    zoom(&mut zoomed, 2.0);
    r.prepare(&zoomed, SIZE, os, &ctx);
    wait(&r);
    assert!(r.busy(), "the zoomed image is still coming in");
    let stand = stand_texture(&r).expect("a stand-in");
    // From the undo on, every frame shows the image before whole: the
    // stand-in copied from it, then the image itself.
    for n in 0.. {
        let frame = r.prepare(&doc, SIZE, os, &ctx);
        let (texture, _, rect) = frame.layers[0];
        if texture == stand {
            assert_rect(rect, canvas_rect(16.0), &format!("frame {n}: the stand-in"));
        } else {
            // The image itself, whole, on top (its preview may lie under it
            // while the margin comes in).
            assert!(
                !r.busy(),
                "frame {n}: no stand-in, and the image is not whole"
            );
            let (texture, _, rect) = *frame.layers.last().expect("a layer");
            assert_eq!(Some(texture), r.full.texture, "frame {n}");
            assert_rect(rect, canvas_rect(16.0), &format!("frame {n}: the image"));
        }
        if !r.working() {
            break;
        }
        wait(&r);
    }
    assert_eq!(r.image.as_ref().expect("an image").0, before);
    let image = r.read_image().expect("image").2;
    assert_close(&image, &fresh(&doc, os), "after the undo");
}

#[test]
fn a_change_of_type_drops_the_stand_in() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let mut doc = Document::default();
    settle(&mut r, &doc, os, &ctx);
    zoom(&mut doc, 2.0);
    r.prepare(&doc, SIZE, os, &ctx);
    let stand = stand_texture(&r).expect("a stand-in");
    // Another type before the zoomed image is in: the Mandelbrot set
    // scaled under a Julia set would be wrong.
    doc.set_builtin(ff_formula::builtins::find("julia").expect("julia is built in"));
    doc.sync_precise_center();
    let frame = r.prepare(&doc, SIZE, os, &ctx);
    assert!(
        frame.layers.iter().all(|l| l.0 != stand),
        "no stand-in: {:?}",
        frame.layers
    );
    // A zoom during the new type's first image: its margin still holds the
    // image before, so the stand-in is the canvas's part of it only.
    loop {
        wait(&r);
        r.prepare(&doc, SIZE, os, &ctx);
        let job = r.f32_job.as_ref().expect("an f32 image");
        if matches!(job.stage, F32Stage::Full) && job.work.visible_left() < job.key.view().area() {
            break;
        }
    }
    assert!(r.margin_stale && r.busy());
    zoom(&mut doc, 2.0);
    let first = r.prepare(&doc, SIZE, os, &ctx);
    assert_eq!(first.layers[0].0, stand, "the Julia set's stand-in");
    assert_rect(
        first.layers[0].2,
        zoomed_rect(0.0),
        "no margin in the stand-in",
    );
}

#[test]
fn an_image_rendered_smaller_still_fills_the_canvas() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    // An adapter whose buffers hold a quarter of the canvas's pixels: the
    // image is rendered at half the size each way.
    r.max_pixels = u64::from(SIZE[0] * SIZE[1]) / 4;
    let mut doc = Document::default();
    let shown = settle(&mut r, &doc, os, &ctx);
    assert_eq!(r.rendered_size, SIZE.map(|v| v / 2));
    assert_eq!(shown.layers.len(), 1);
    assert_rect(shown.layers[0].2, canvas_rect(0.0), "the image");
    // A zoom's stand-in, scaled the same way.
    zoom(&mut doc, 2.0);
    let first = r.prepare(&doc, SIZE, os, &ctx);
    assert_eq!(Some(first.layers[0].0), stand_texture(&r));
    assert_rect(first.layers[0].2, zoomed_rect(0.0), "the stand-in");
    let done = settle(&mut r, &doc, os, &ctx);
    assert_rect(done.layers[0].2, canvas_rect(0.0), "the zoomed image");
}

/// A formula whose shader cannot be built: one value is defined twice.
fn broken_formula() -> Source {
    let text = "Broken { z = pixel:\n z = sqr(z) + pixel\n |z| <= 4 }\n";
    let file = ff_formula::FrmFile::parse(Some("broken.frm"), text);
    let mut program = file.compile(&file.entries[0]).expect("compiles");
    let def = program
        .body
        .0
        .iter()
        .find(|s| matches!(s, ff_core::ir::Stmt::Def(..)))
        .cloned()
        .expect("a definition");
    program.body.0.push(def);
    Source::Formula {
        program: Arc::new(program),
        file: "broken.frm".into(),
        definition: text.into(),
    }
}

#[test]
fn a_formula_that_does_not_build_leaves_the_last_image() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let doc = Document::default();
    settle(&mut r, &doc, os, &ctx);
    let before = r.read_image().expect("image").2;
    let broken = Document {
        source: broken_formula(),
        ..doc.clone()
    };
    for _ in 0..3 {
        let frame = r.prepare(&broken, SIZE, os, &ctx);
        wait(&r);
        assert!(r.error.is_some(), "the shader does not build");
        // The last image stays on screen, whole, with the error over it.
        assert_eq!(frame.layers.len(), 1);
        assert_rect(frame.layers[0].2, canvas_rect(16.0), "the last image");
        let still = r.read_image().expect("the last image").2;
        assert_whole(&still, "the last image");
        assert_eq!(still, before);
    }
    // Back to a formula that builds: the error goes.
    r.prepare(&doc, SIZE, os, &ctx);
    assert!(r.error.is_none());
}

#[test]
fn a_pan_after_an_error_starts_over() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let mut doc = Document::default();
    doc.view.mag = 1e18;
    doc.view.center = Complex::new(-0.743_643_887_037_151, 0.131_825_904_205_33);
    doc.params.max_iter = 2000;
    doc.sync_precise_center();
    r.prepare(&doc, SIZE, os, &ctx);
    // The reference orbit's thread stops without a result.
    r.deep.as_mut().expect("a deep image").lose_orbit();
    r.prepare(&doc, SIZE, os, &ctx);
    assert!(r.error.is_some(), "the image stopped on an error");
    assert!(!r.working());
    // The image in the target has holes: a pan starts over instead of
    // moving them into view.
    pan(&mut doc, 10.0, 4.0);
    r.prepare(&doc, SIZE, os, &ctx);
    assert_eq!(r.shifts, 0, "the holed image was moved");
    settle(&mut r, &doc, os, &ctx);
    assert!(r.error.is_none());
    let image = r.read_image().expect("image").2;
    assert_close(&image, &fresh(&doc, os), "after the error");
}

#[test]
fn the_frame_that_finishes_the_preview_starts_the_image() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let doc = Document::default();
    let mut previewing = false;
    loop {
        let before = r.pixels_iterated;
        r.prepare(&doc, SIZE, os, &ctx);
        let job = r.f32_job.as_ref().expect("an f32 image");
        if previewing && matches!(job.stage, F32Stage::Full) {
            // No frame is spent only saying the preview is done.
            assert!(r.pixels_iterated > before, "no batch of the image");
            break;
        }
        previewing = matches!(job.stage, F32Stage::Preview(_));
        wait(&r);
    }
}

#[test]
fn clearing_the_margin_recolors_the_pixels_next_to_it() {
    let ctx = egui::Context::default();
    let os = overscan(16);
    // Distance shading colors each pixel from its neighbours.
    let mut doc = Document::default();
    doc.colors.mode = ff_color::ColorMode::Distance;
    doc.colors.edge_shading = true;
    let (Some(mut r), Some(mut clean)) = (renderer(), renderer()) else {
        return;
    };
    // `r` had another image before; `clean` had none, so its margin never
    // held anything.
    settle(&mut r, &doc, os, &ctx);
    doc.view.center = Complex::new(-0.75, 0.1);
    doc.view.mag *= 6.0;
    doc.sync_precise_center();
    let frame = ColorFrame::for_params(&doc.formula_params(SIZE).program);
    let mut shown = Vec::new();
    for r in [&mut r, &mut clean] {
        // Up to the canvas's last batch, before the frame that shows it.
        loop {
            r.prepare(&doc, SIZE, os, &ctx);
            wait(r);
            let job = r.f32_job.as_ref().expect("an f32 image");
            if matches!(job.stage, F32Stage::Full) && job.work.visible_done() {
                break;
            }
        }
        assert!(r.margin_stale);
        r.clear_stale_margin(&doc, &frame);
        wait(r);
        let image = on_screen(r);
        assert_whole(image.as_flattened(), "the canvas's part");
        shown.push(image);
    }
    // The canvas's edge was colored against the image before; clearing the
    // margin colors it again.
    let wrong = shown[0]
        .iter()
        .zip(&shown[1])
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(a, b)| a.abs_diff(*b) > 2))
        .count();
    assert_eq!(wrong, 0, "pixels colored against the image before");
}

#[test]
fn a_margin_too_big_for_the_gpu_is_left_out() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let doc = Document::default();
    // A settings file edited by hand: no overflow, and no margin.
    for margin in [u32::MAX, 1 << 31, 1 << 20] {
        assert_eq!(
            r.margin_for(&doc, PrecisionMode::F32, SIZE, overscan(margin)),
            0
        );
    }
    let shown = settle(&mut r, &doc, overscan(u32::MAX), &ctx);
    assert_rect(shown.layers[0].2, canvas_rect(0.0), "the image");
}

#[test]
fn a_batch_of_several_rectangles_is_timed_whole() {
    let Some(mut r) = renderer() else { return };
    if r.timer.is_none() {
        eprintln!("no GPU timestamps here: nothing to time");
        return;
    }
    let ctx = egui::Context::default();
    let os = overscan(0);
    let mut doc = Document::default();
    // An image part way in.
    loop {
        r.prepare(&doc, SIZE, os, &ctx);
        wait(&r);
        if r.f32_job
            .as_ref()
            .is_some_and(|j| j.stage == F32Stage::Full)
        {
            break;
        }
    }
    // A pan while its last batch is still on the GPU: the work moves, and
    // the strips the pan exposes go first in the next batch.
    let idle = Arc::clone(&r.f32_job.as_ref().expect("an f32 image").idle);
    idle.store(false, Ordering::Release);
    pan(&mut doc, 6.0, 4.0);
    r.prepare(&doc, SIZE, os, &ctx);
    assert_eq!(r.shifts, 1);
    // The timer's last reading is in, so the next batch is timed.
    wait(&r);
    if let Some(timer) = r.timer.as_mut().filter(|t| t.is_pending()) {
        let _ = timer.try_take_ms();
    }
    assert!(!r.timer.as_ref().is_some_and(GpuTimer::is_pending));
    // The next frame's batch: a band and a strip.
    idle.store(true, Ordering::Release);
    let before = r.pixels_iterated;
    let frame = ColorFrame::for_params(&doc.formula_params(SIZE).program);
    let (device, queue) = (r.render_state.device.clone(), r.render_state.queue.clone());
    r.advance_f32(&device, &queue, &doc, &frame);
    let sent = r.pixels_iterated - before;
    let first = work::exposed([6, 4], SIZE)[0].area();
    assert!(
        sent > first,
        "one batch of several rectangles: {sent} pixels"
    );
    // The batch sizer learns from all of it.
    assert_eq!(r.timed_batch.map(|(_, pixels, _)| pixels), Some(sent));
}

#[test]
fn a_dropped_canvas_frees_its_textures_in_egui() {
    // egui's renderer would otherwise keep them, and their GPU memory, for
    // as long as it lives: benchmarks drag several canvases on one.
    let Some(gpu) = crate::test_gpu::gpu() else {
        return;
    };
    let rs = bench::render_state_for(&gpu);
    let mut r = CanvasRenderer::new(&rs);
    let ctx = egui::Context::default();
    let mut doc = Document::default();
    settle(&mut r, &doc, overscan(16), &ctx);
    // A zoom makes the stand-in's texture as well.
    zoom(&mut doc, 2.0);
    let _ = r.prepare(&doc, SIZE, overscan(16), &ctx);
    let ids: Vec<egui::TextureId> = [r.full.texture, r.small.texture, stand_texture(&r)]
        .into_iter()
        .flatten()
        .collect();
    assert_eq!(ids.len(), 3, "{ids:?}");
    for id in &ids {
        assert!(rs.renderer.read().texture(id).is_some(), "{id:?}");
    }
    drop(r);
    for id in &ids {
        assert!(
            rs.renderer.read().texture(id).is_none(),
            "{id:?} is still held"
        );
    }
}
