// SPDX-License-Identifier: GPL-3.0-or-later

//! Deep-zoom images while the view pans and zooms
//! (docs/specs/smooth-navigation.md, section 4): a drag keeps its reference
//! and computes only the strips it exposes, a new reference is taken at the
//! view's centre once the view is far from the old one or a little way off
//! and still, the result matches a fresh render, new images show a preview
//! first, and glitches found before a pan are still corrected after it.

use eframe::egui;
use ff_core::{Complex, PrecisionMode};

use super::*;
use crate::canvas::{bench, is_deep, work, Frame, Overscan};
use crate::document::Source;
use crate::navigate::LocalFrame;

/// A canvas renderer on a headless GPU, or `None` (see `test_gpu`).
fn renderer() -> Option<CanvasRenderer> {
    let gpu = crate::test_gpu::gpu()?;
    Some(CanvasRenderer::new(&bench::render_state_for(&gpu)))
}

const SIZE: [u32; 2] = [160, 112];

fn overscan(margin: u32) -> Overscan {
    Overscan { margin, deep: true }
}

/// Waits until the GPU has done everything `r` sent it.
fn wait(r: &CanvasRenderer) {
    let _ = r
        .render_state
        .device
        .poll(wgpu::PollType::wait_indefinitely());
}

/// One frame, then a wait for the GPU.
fn frame(r: &mut CanvasRenderer, doc: &Document, os: Overscan, ctx: &egui::Context) -> Frame {
    let shown = r.prepare(doc, SIZE, os, ctx);
    wait(r);
    shown
}

/// Frames until all the work is done: the margin, glitch correction and a
/// new reference at the view's centre included.
fn settle(r: &mut CanvasRenderer, doc: &Document, os: Overscan, ctx: &egui::Context) -> Frame {
    let start = Instant::now();
    loop {
        let shown = frame(r, doc, os, ctx);
        if !r.working() {
            return shown;
        }
        assert!(
            start.elapsed() < Duration::from_secs(300),
            "the image never finished"
        );
        // Worker threads and the wait for a still view take time.
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Pans `doc` by whole pixels as the canvas does: the image moves right by
/// `dx` and down by `dy`.
fn pan(doc: &mut Document, dx: f64, dy: f64) {
    let mut frame = LocalFrame::new(SIZE, doc.view.mag, doc.frame_terms);
    frame.pan(dx, dy);
    doc.move_view(frame.offset, frame.mag);
}

/// Zooms in by `factor` about a point up and left of the centre, as the
/// mouse wheel does.
fn zoom(doc: &mut Document, factor: f64) {
    let mut frame = LocalFrame::new(SIZE, doc.view.mag, doc.frame_terms);
    let [w, h] = SIZE.map(f64::from);
    frame.zoom_at(w * 0.4, h * 0.4, factor);
    doc.move_view(frame.offset, frame.mag);
}

/// MinibrotE100 from the M4 benchmark: 1e-100 deep, 100,000 iterations.
fn minibrot() -> Document {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../ff-cli/tests/fixtures/m4.par"
    );
    let text = std::fs::read_to_string(file).expect("m4.par");
    let par = ff_formats::ParFile::parse(Some("m4.par"), &text);
    let entry = par.find("MinibrotE100").expect("the entry");
    let resolved = ff_formats::resolve(&entry.view(), &par.formulas, &mut |name| {
        Err(format!("no formula file {name} here"))
    })
    .expect("the entry resolves");
    let mut doc = Document::default();
    doc.apply_resolved(&resolved);
    doc
}

/// Seahorse Valley 1e-18 deep with 2,000 iterations: quick to render.
fn seahorse() -> Document {
    let mut doc = Document::default();
    doc.view.center = Complex::new(-0.743_643_887_037_151, 0.131_825_904_205_33);
    doc.view.mag = 1e18;
    doc.base_max_iter = 2000;
    doc.auto_max_iter = false;
    doc.sync_precise_center();
    doc
}

/// Seahorse Valley 1e-5 deep in perturbation, as ff-cli's glitch test has
/// it: with rebasing off (see `glitch_options`), dozens of pixels glitch.
fn glitchy() -> Document {
    let mut doc = seahorse();
    doc.view.mag = 1e5;
    doc.base_max_iter = 3000;
    doc.precision = Some(PrecisionMode::PerturbationF32);
    doc.sync_precise_center();
    doc
}

fn glitch_options() -> PerturbOptions {
    PerturbOptions {
        rebase: false,
        ..PerturbOptions::default()
    }
}

/// The records of the whole target, margin included.
fn records(r: &CanvasRenderer) -> Vec<PixelRecord> {
    let (key, _, _) = r.image.as_ref().expect("an image");
    let [w, h] = key.target_map().size;
    let target = r.full.target.as_ref().expect("a target");
    read_records(&r.render_state.device, &r.render_state.queue, target, w, h)
}

/// The colors of the whole target, margin included, as 8-bit RGBA.
fn colors(r: &CanvasRenderer) -> Vec<[u8; 4]> {
    let (key, _, _) = r.image.as_ref().expect("an image");
    let [w, h] = key.target_map().size;
    let target = r.full.target.as_ref().expect("a target");
    ff_render::read_output_rgba_at(
        &r.render_state.device,
        &r.render_state.queue,
        target,
        [0, 0],
        w,
        h,
    )
    .into_iter()
    .map(|p| p.map(ff_color::to_u8))
    .collect()
}

fn glitched(records: &[PixelRecord]) -> usize {
    records.iter().filter(|p| is_glitched(p)).count()
}

/// Checks that `r`'s image of `doc`, margin included, is whole, has no
/// glitched pixels, and has the iteration counts of a fresh render (with
/// the same perturbation options) within one on all but `per_mille`
/// thousandths of its pixels.
fn assert_matches_fresh(
    r: &CanvasRenderer,
    doc: &Document,
    os: Overscan,
    per_mille: usize,
    what: &str,
) {
    let got = records(r);
    let empty = got.iter().filter(|p| p.is_empty()).count();
    assert_eq!(
        (empty, glitched(&got)),
        (0, 0),
        "{what}: pixels not computed, and glitched"
    );
    let mut f = renderer().expect("GPU");
    f.deep_kit.options = r.deep_kit.options;
    settle(&mut f, doc, os, &egui::Context::default());
    let want = records(&f);
    assert_eq!(got.len(), want.len(), "{what}");
    let differ = got
        .iter()
        .zip(&want)
        .filter(|(a, b)| a.count().abs_diff(b.count()) > 1)
        .count();
    assert!(
        differ * 1000 <= got.len() * per_mille,
        "{what}: {differ} of {} pixels differ from a fresh render by more than an iteration",
        got.len()
    );
}

/// The place of the preview layer among `shown`'s layers, if it is there.
fn preview_layer(r: &CanvasRenderer, shown: &Frame) -> Option<[f64; 4]> {
    let preview = r.small.texture?;
    shown
        .layers
        .iter()
        .find(|(id, ..)| *id == preview)
        .map(|l| l.2)
}

#[test]
fn a_deep_drag_keeps_its_reference_and_ends_like_a_fresh_render() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    // Deep overscan on, then off.
    let settings = [
        overscan(16),
        Overscan {
            margin: 16,
            deep: false,
        },
    ];
    for os in settings {
        let mut doc = minibrot();
        settle(&mut r, &doc, os, &ctx);
        assert!(is_deep(r.precision), "{:?}", r.precision);
        let (references, shifts) = (r.deep_kit.references, r.shifts);
        // Sixteen moves of 7 to 11 pixels: about three quarters of the
        // canvas's diagonal, far past the margin, but short of the distance
        // that takes a new reference at once. Every other move comes before
        // the GPU has finished the strips of the one before.
        for k in 0..16 {
            let dy = if k % 3 == 0 { -4.0 } else { 3.0 };
            pan(&mut doc, 7.0 + f64::from(k % 5), dy);
            r.prepare(&doc, SIZE, os, &ctx);
            if k % 2 == 1 {
                wait(&r);
            }
            assert_eq!(r.deep_kit.references, references, "{os:?}: move {k}");
        }
        assert_eq!(r.shifts, shifts + 16, "{os:?}: every move moved the image");
        settle(&mut r, &doc, os, &ctx);
        // Once the view was still, one new reference, at its centre.
        assert_eq!(r.deep_kit.references, references + 1, "{os:?}");
        let main = r.deep_kit.main.as_ref().expect("a reference");
        assert_eq!(main.point(), &doc.precise_center, "{os:?}");
        assert_matches_fresh(&r, &doc, os, 1, &format!("{os:?}"));
    }
}

#[test]
fn a_drag_past_a_diagonal_takes_a_new_reference_at_once() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let mut doc = seahorse();
    settle(&mut r, &doc, os, &ctx);
    let references = r.deep_kit.references;
    let diagonal = f64::from(SIZE[0]).hypot(f64::from(SIZE[1]));
    let step = 30f64.hypot(9.0);
    for k in 1..=12 {
        pan(&mut doc, 30.0, 9.0);
        frame(&mut r, &doc, os, &ctx);
        // The first move past a diagonal from the reference takes a new one
        // while the view moves; it lands at that move's centre, which the
        // view does not get a diagonal away from again.
        let far = f64::from(k) * step > diagonal;
        assert_eq!(
            r.deep_kit.references - references,
            u64::from(far),
            "move {k}, {:.2} diagonals out",
            f64::from(k) * step / diagonal
        );
    }
    settle(&mut r, &doc, os, &ctx);
    let main = r.deep_kit.main.as_ref().expect("a reference");
    assert_eq!(main.point(), &doc.precise_center);
    assert_matches_fresh(&r, &doc, os, 1, "past a diagonal");
}

#[test]
fn a_still_view_takes_a_new_reference_after_the_wait() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let still = Duration::from_millis(150);
    r.deep_kit.recentre.still = still;
    let mut doc = seahorse();
    settle(&mut r, &doc, os, &ctx);
    let references = r.deep_kit.references;
    // Eight moves of 13 pixels: just over half the canvas's diagonal.
    for _ in 0..8 {
        pan(&mut doc, 12.0, 5.0);
        r.prepare(&doc, SIZE, os, &ctx);
        assert_eq!(r.deep_kit.references, references);
    }
    let moved = r
        .deep
        .as_ref()
        .and_then(|j| j.moved)
        .expect("a moved deep image");
    // The strips come in (however long they take, the view is not still
    // for long enough meanwhile)...
    r.deep_kit.recentre.still = Duration::from_secs(3600);
    while r.busy() {
        frame(&mut r, &doc, os, &ctx);
    }
    let shown = colors(&r);
    assert_eq!(
        r.deep_kit.references, references,
        "a new reference too soon"
    );
    // ...then, only once the view has been still for the wait, a new
    // reference at its centre, which changes nothing on screen.
    r.deep_kit.recentre.still = still;
    let start = Instant::now();
    while r.deep_kit.references == references {
        frame(&mut r, &doc, os, &ctx);
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "no new reference"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let waited = moved.elapsed();
    assert!(waited >= still, "a new reference after {waited:?}");
    settle(&mut r, &doc, os, &ctx);
    assert_eq!(r.deep_kit.references, references + 1);
    let main = r.deep_kit.main.as_ref().expect("a reference");
    assert_eq!(main.point(), &doc.precise_center);
    assert!(colors(&r) == shown, "the image changed with the reference");
    assert_matches_fresh(&r, &doc, os, 1, "still");

    // Near the new reference, a pan ends without another.
    pan(&mut doc, 40.0, 0.0);
    settle(&mut r, &doc, os, &ctx);
    assert_eq!(r.deep_kit.references, references + 1);
}

#[test]
fn a_deep_pan_computes_only_the_strips_it_exposes() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let mut doc = seahorse();
    settle(&mut r, &doc, os, &ctx);
    let (pixels, references) = (r.pixels_iterated, r.deep_kit.references);
    let radius = r.deep_kit.main.as_ref().expect("a reference").radius;
    pan(&mut doc, 10.0, -6.0);
    r.prepare(&doc, SIZE, os, &ctx);
    assert_eq!(r.shifts, 1);
    // Within the margin: the canvas's part is all there.
    assert_eq!(r.visible_pixels_left(), 0);
    settle(&mut r, &doc, os, &ctx);
    let target = [SIZE[0] + 32, SIZE[1] + 32];
    let strips: u64 = work::exposed([10, -6], target)
        .iter()
        .map(PixRect::area)
        .sum();
    assert_eq!(r.pixels_iterated - pixels, strips);
    // The same reference, with a table for a wider radius built from its
    // orbit.
    assert_eq!(r.deep_kit.references, references);
    let main = r.deep_kit.main.as_ref().expect("a reference");
    assert!(main.radius > radius);
    assert_matches_fresh(&r, &doc, os, 1, "strips");
}

#[test]
fn a_deep_zoom_shows_a_preview_before_the_image() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let mut doc = minibrot();
    settle(&mut r, &doc, os, &ctx);
    let canvas = [0.0, 0.0, f64::from(SIZE[0]), f64::from(SIZE[1])];

    // A zoom: the last image's reference makes the preview while the new
    // image's own is computed.
    zoom(&mut doc, 2.0);
    frame(&mut r, &doc, os, &ctx);
    let job = r.deep.as_ref().expect("a deep image");
    assert!(job.main.is_none(), "the new reference is still on its way");
    assert!(job.preview.as_ref().is_some_and(|p| p.next > 0));
    let mut frames = 1;
    let place = loop {
        let shown = frame(&mut r, &doc, os, &ctx);
        frames += 1;
        if let Some(place) = preview_layer(&r, &shown) {
            break place;
        }
        assert!(frames < 50 && r.busy(), "no preview");
    };
    assert!(r.visible_pixels_left() > 0, "the preview came first");
    for (a, b) in place.iter().zip(canvas) {
        assert!(
            (a - b).abs() < 1e-6,
            "the preview covers the canvas: {place:?}"
        );
    }
    // Once the image is whole, it alone is shown.
    let shown = settle(&mut r, &doc, os, &ctx);
    assert_eq!(preview_layer(&r, &shown), None);

    // Another type at the same depth: no reference to borrow, so the
    // preview waits for the image's own, and still comes first.
    let references = r.deep_kit.references;
    doc.source = Source::Builtin(ff_formula::builtins::find("mandel4").expect("mandel4"));
    let mut frames = 0;
    loop {
        let shown = frame(&mut r, &doc, os, &ctx);
        frames += 1;
        if preview_layer(&r, &shown).is_some() {
            break;
        }
        assert!(frames < 100_000 && r.busy(), "no preview");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(r.deep_kit.references, references + 1);
    assert!(r.visible_pixels_left() > 0, "the preview came first");
    settle(&mut r, &doc, os, &ctx);
}

#[test]
fn deep_batches_at_sixty_frames_a_second_stay_big() {
    // It times the GPU and its batches, so it takes the GPU to itself, as
    // the f32 test does: on CI's M1 runner, with the other deep tests
    // beside it, its batches shrank to the smallest.
    crate::test_gpu::alone();
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let size = [640, 400];
    let os = overscan(0);
    let doc = seahorse();
    // How fast the GPU goes: the image with frames back to back, each
    // waiting for the GPU.
    let start = Instant::now();
    let mut unpaced = 0;
    loop {
        r.prepare(&doc, size, os, &ctx);
        wait(&r);
        unpaced += 1;
        if !r.working() {
            break;
        }
    }
    let per_ms = f64::from(size[0] * size[1]) / (start.elapsed().as_secs_f64() * 1e3);
    // With the GPU's timestamps where it has them, and without.
    for timer in [true, false] {
        let mut r = renderer().expect("GPU");
        if !timer {
            r.deep_kit.timer = None;
        }
        let paced = bench::paced_frames(&mut r, &doc, size, os, 60.0);
        // Batches of about the frame budget at the pace just seen: sized
        // from the time between frames, they would shrink to the smallest.
        let pixels = r.deep_kit.sizer.pixels();
        assert!(
            pixels as f64 >= per_ms * FRAME_BUDGET_MS / 4.0,
            "timer {timer}: {pixels} pixels a batch at {per_ms:.0} pixels a millisecond"
        );
        assert!(
            paced <= 4 * unpaced + 20,
            "timer {timer}: {paced} frames at 60 Hz, {unpaced} back to back"
        );
    }
}

#[test]
fn glitches_found_before_a_pan_are_corrected_after_it() {
    let os = overscan(16);
    let ctx = egui::Context::default();
    // A whole image: correction rounds redo only the glitched pixels.
    let Some(mut r) = renderer() else { return };
    r.deep_kit.options = glitch_options();
    let doc = glitchy();
    settle(&mut r, &doc, os, &ctx);
    let area = u64::from((SIZE[0] + 32) * (SIZE[1] + 32));
    let status = r.deep_status.expect("a deep image");
    assert!(status.references > 1, "glitches were corrected");
    assert_eq!(status.glitched_left, 0);
    assert!(
        r.pixels_iterated > area && r.pixels_iterated < area + area / 10,
        "{} pixels iterated for {area}",
        r.pixels_iterated
    );

    // A pan once every pixel is computed and its glitches counted but not
    // yet looked for; one just after a correction round started (which
    // clears the count), before its reference came; and one halfway through
    // a round, a row a batch.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum When {
        Counted,
        RoundStarted,
        RoundUnderWay,
    }
    for when in [When::Counted, When::RoundStarted, When::RoundUnderWay] {
        let mut r = renderer().expect("GPU");
        r.deep_kit.options = glitch_options();
        r.deep_kit.recentre.still = Duration::from_millis(100);
        let mut doc = glitchy();
        let start = Instant::now();
        loop {
            frame(&mut r, &doc, os, &ctx);
            let job = r.deep.as_ref().expect("a deep image");
            let ready = match when {
                When::Counted => job.work.is_done(),
                When::RoundStarted => job.correction.is_some(),
                When::RoundUnderWay => job.correction.as_ref().is_some_and(|c| {
                    c.reference.is_some() && c.work.visible_left() < job.visible_pixels / 2
                }),
            };
            if ready {
                break;
            }
            if when == When::RoundUnderWay && job.work.is_done() {
                // Correction batches are not learned from: a row each.
                r.deep_kit.sizer = BatchSizer::starting_at(1, FRAME_BUDGET_MS);
            }
            assert!(start.elapsed() < Duration::from_secs(120), "{when:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
        let job = r.deep.as_ref().expect("a deep image");
        assert_eq!(job.corrections, u32::from(when != When::Counted));
        let before = glitched(&records(&r));
        assert!(before >= 20, "{before} pixels glitched");
        pan(&mut doc, 10.0, -6.0);
        r.prepare(&doc, SIZE, os, &ctx);
        let job = r.deep.as_ref().expect("a deep image");
        // A round cut short does not count, and its reference is dropped.
        assert_eq!(job.corrections, 0, "{when:?}");
        assert!(job.correction.is_none(), "{when:?}");
        assert!(
            job.orbit
                .as_ref()
                .is_none_or(|o| o.purpose != Purpose::Correction),
            "{when:?}"
        );
        settle(&mut r, &doc, os, &ctx);
        let what = format!("{when:?}");
        assert_eq!(r.deep_status.map(|s| s.glitched_left), Some(0), "{what}");
        let after = records(&r);
        let empty = after.iter().filter(|p| p.is_empty()).count();
        assert_eq!((empty, glitched(&after)), (0, 0), "{what}");
        // (This view is chaotic enough that any two references give
        // different counts on several percent of its pixels, so it is not
        // compared with a fresh render.)
    }
}

#[test]
fn a_preview_nothing_can_make_gives_way_to_the_image() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let doc = seahorse();
    // No earlier reference to borrow: the preview waits for the image's own.
    frame(&mut r, &doc, os, &ctx);
    let job = r.deep.as_mut().expect("a deep image");
    assert!(job.main.is_none());
    // The preview stands 300 pixels from the image's centre, as if the view
    // had moved on before the image's reference was started: not even that
    // reference can make it.
    let [w, h] = job.key.map.size;
    let dc = deep::pixel_dc(FeComplex::ZERO, &job.key.map, w / 2 + 300, h / 2);
    let p = job.preview.as_mut().expect("a preview");
    p.place.center = p.place.center.offset(dc);
    let start = Instant::now();
    while r.visible_pixels_left() > 0 || r.deep.as_ref().is_some_and(|j| j.main.is_none()) {
        frame(&mut r, &doc, os, &ctx);
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "the image waited for its preview"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    settle(&mut r, &doc, os, &ctx);
    assert_matches_fresh(&r, &doc, os, 1, "without a preview");
}

#[test]
fn a_new_image_stops_the_reference_of_the_one_before() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let mut doc = minibrot();
    // The first image's reference (100,000 iterations) is on its way...
    frame(&mut r, &doc, os, &ctx);
    let job = r.deep.as_ref().expect("a deep image");
    let first = job.orbit.as_ref().expect("a reference on its way");
    assert_eq!(first.generation, job.generation);
    let (generation, stop) = (first.generation, Arc::clone(&first.stop));
    // ...when a zoom starts another image: its reference starts at once, and
    // the first one's is told to stop.
    zoom(&mut doc, 2.0);
    frame(&mut r, &doc, os, &ctx);
    let job = r.deep.as_ref().expect("a deep image");
    assert!(job.generation > generation);
    assert_eq!(
        job.orbit.as_ref().map(|o| o.generation),
        Some(job.generation)
    );
    assert!(
        stop.load(Ordering::Relaxed),
        "the old reference was stopped"
    );
    settle(&mut r, &doc, os, &ctx);
}

#[test]
fn an_error_once_the_image_is_complete_keeps_it() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    let mut doc = seahorse();
    settle(&mut r, &doc, os, &ctx);
    // A pan past half the canvas's diagonal, and a view that is not still
    // for long enough to re-centre: the image completes and its job stays.
    r.deep_kit.recentre.still = Duration::from_secs(3600);
    pan(&mut doc, 100.0, 50.0);
    let start = Instant::now();
    while !r.deep.as_ref().is_some_and(|j| j.shown) {
        frame(&mut r, &doc, os, &ctx);
        assert!(start.elapsed() < Duration::from_secs(60), "never complete");
    }
    // Then a new reference at the view's centre, whose thread fails.
    r.deep_kit.recentre.still = Duration::ZERO;
    frame(&mut r, &doc, os, &ctx);
    let job = r.deep.as_mut().expect("the job waits to re-centre");
    assert_eq!(
        job.orbit.as_ref().map(|o| o.purpose),
        Some(Purpose::Recentre)
    );
    job.lose_orbit();
    frame(&mut r, &doc, os, &ctx);
    assert!(r.deep.is_none(), "the job ended");
    assert_eq!((r.error.as_deref(), r.failed.as_ref()), (None, None));
    assert!(r.image.as_ref().is_some_and(|(_, _, shown)| *shown));
    // A pan goes on from it.
    pan(&mut doc, 6.0, 0.0);
    settle(&mut r, &doc, os, &ctx);
    assert_eq!(r.error, None);
    assert_matches_fresh(&r, &doc, os, 1, "after the error");
}

#[test]
fn a_deep_image_seen_whole_stands_in_before_its_glitches_are_corrected() {
    let Some(mut r) = renderer() else { return };
    let ctx = egui::Context::default();
    let os = overscan(16);
    r.deep_kit.options = glitch_options();
    let mut doc = glitchy();
    settle(&mut r, &doc, os, &ctx);
    // A zoom: the image stands in for the next one...
    zoom(&mut doc, 1.5);
    let start = Instant::now();
    loop {
        frame(&mut r, &doc, os, &ctx);
        let job = r.deep.as_ref().expect("a deep image");
        if job.work.visible_done() {
            // ...which has its visible pixels, but not yet its margin and
            // glitch correction.
            assert!(!job.shown);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "never whole");
        std::thread::sleep(Duration::from_millis(1));
    }
    let seen = doc.precise_center.clone();
    // Another zoom: the image seen whole stands in, not the one before it.
    zoom(&mut doc, 1.5);
    frame(&mut r, &doc, os, &ctx);
    let held = r.stand.held.as_ref().map(|(place, _)| place.center.clone());
    assert_eq!(held, Some(seen));
    settle(&mut r, &doc, os, &ctx);
}
