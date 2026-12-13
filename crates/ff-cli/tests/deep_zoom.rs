// SPDX-License-Identifier: GPL-3.0-or-later

//! Deep-zoom acceptance tests (SPEC.md, M4): perturbation on the GPU against
//! full-precision iteration on the CPU, glitch detection and correction, and a
//! view 1e300 deep.
//!
//! Without a GPU adapter the tests print a note and pass, unless
//! `FF_REQUIRE_GPU` is set, as in CI.

use std::sync::atomic::{AtomicUsize, Ordering};

use ff_cli::{parse_center_mag_text, HeadlessRenderer, RenderRequest};
use ff_core::deep::{self, PerturbOptions};
use ff_core::{FeComplex, PixelRecord, PrecisionMode, RecordFlags};
use ff_render::BackendChoice;

fn renderer() -> Option<HeadlessRenderer> {
    match HeadlessRenderer::new(BackendChoice::Auto) {
        Ok(r) => Some(r),
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping deep-zoom test: {e}");
            None
        }
    }
}

/// The centre of a view magnified `10^depth` times next to the Misiurewicz
/// point `i`, which has detail at every depth: `i + (0.3 + 0.2i)·2/mag`.
fn near_i(depth: usize) -> String {
    let zeros = "0".repeat(depth);
    format!("0.{zeros}6/1.{zeros}4/1e{depth}")
}

fn request(
    center_mag: &str,
    size: u32,
    max_iter: u32,
    precision: Option<PrecisionMode>,
) -> RenderRequest {
    let (location, center_text) = parse_center_mag_text(center_mag).unwrap();
    let mut req = RenderRequest::default_view(size, size);
    req.location = location;
    req.center_text = center_text;
    req.max_iter = Some(max_iter);
    req.precision = precision;
    req
}

/// How many of the pixels on every `stride`th row and column have an
/// iteration count more than 1 away from Fractint's loop run on
/// full-precision numbers, and how many were compared.
fn differences(req: &RenderRequest, records: &[PixelRecord], stride: u32) -> (usize, usize) {
    let plan = req.deep_plan().unwrap().expect("a deep view");
    let (w, h) = (req.width, req.height);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()) as u32;
    let (differ, compared) = (AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|s| {
        for t in 0..threads {
            let (plan, differ, compared) = (&plan, &differ, &compared);
            s.spawn(move || {
                for row in (0..h)
                    .step_by(stride as usize)
                    .skip(t as usize)
                    .step_by(threads as usize)
                {
                    for col in (0..w).step_by(stride as usize) {
                        let dc = deep::pixel_dc(FeComplex::ZERO, &plan.map, col, row);
                        let pixel = plan.center.offset(dc);
                        let (count, _) = deep::bignum_pixel(&plan.settings, &pixel);
                        let gpu = records[(row * w + col) as usize].count();
                        if gpu.abs_diff(count) > 1 {
                            differ.fetch_add(1, Ordering::Relaxed);
                        }
                        compared.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    (differ.into_inner(), compared.into_inner())
}

fn glitched(records: &[PixelRecord]) -> usize {
    records
        .iter()
        .filter(|r| r.flags().contains(RecordFlags::GLITCH))
        .count()
}

fn distinct_counts(records: &[PixelRecord]) -> usize {
    let mut counts: Vec<u32> = records.iter().map(PixelRecord::count).collect();
    counts.sort_unstable();
    counts.dedup();
    counts.len()
}

/// SPEC.md M4: "Perturbation output matches CPU bignum output on a 256×256
/// crop within 1 iteration on 99.9% of pixels", in both delta formats.
fn matches_bignum(depth: usize, mode: PrecisionMode) {
    let Some(mut r) = renderer() else { return };
    let req = request(&near_i(depth), 256, 2000, None);
    assert_eq!(req.precision(), mode, "automatic precision at 1e{depth}");
    let records = r.render_records(&req).unwrap();
    let outcome = r.last_deep.clone().expect("rendered by perturbation");
    assert_eq!(outcome.glitched_left, 0);
    assert!(distinct_counts(&records) > 20, "the view has detail");
    let (differ, compared) = differences(&req, &records, 1);
    println!(
        "1e{depth} ({}): {differ} of {compared} pixels differ by more than 1 iteration; {} references",
        mode.label(),
        outcome.references
    );
    assert!(
        differ * 1000 <= compared,
        "{differ} of {compared} pixels differ by more than 1 iteration"
    );
}

#[test]
fn f32_perturbation_matches_full_precision() {
    matches_bignum(20, PrecisionMode::PerturbationF32);
}

#[test]
fn floatexp_perturbation_matches_full_precision() {
    matches_bignum(40, PrecisionMode::PerturbationFloatExp);
}

/// SPEC.md M4: "A 1e-300 location renders without glitches (glitch flag
/// count 0 after correction)". The CI benchmark renders a larger image.
#[test]
fn a_view_1e300_deep_renders_without_glitches() {
    let Some(mut r) = renderer() else { return };
    let req = request(&near_i(300), 128, 5000, None);
    assert_eq!(req.precision(), PrecisionMode::PerturbationFloatExp);
    let records = r.render_records(&req).unwrap();
    let outcome = r.last_deep.clone().unwrap();
    assert_eq!(outcome.glitched_left, 0);
    assert_eq!(glitched(&records), 0);
    assert!(distinct_counts(&records) > 20, "the view has detail");
    let (differ, compared) = differences(&req, &records, 4);
    println!("1e300: {differ} of {compared} sampled pixels differ by more than 1 iteration");
    assert!(differ * 100 <= compared, "{differ} of {compared} differ");
}

/// Indices of the pixels flagged as glitched.
fn glitched_pixels(records: &[PixelRecord]) -> Vec<usize> {
    (0..records.len())
        .filter(|&i| records[i].flags().contains(RecordFlags::GLITCH))
        .collect()
}

/// How many of the pixels at `indices` have a count more than 1 away from
/// full-precision iteration.
fn wrong_among(req: &RenderRequest, records: &[PixelRecord], indices: &[usize]) -> usize {
    let plan = req.deep_plan().unwrap().expect("a deep view");
    indices
        .iter()
        .filter(|&&i| {
            let (col, row) = (i as u32 % req.width, i as u32 / req.width);
            let dc = deep::pixel_dc(FeComplex::ZERO, &plan.map, col, row);
            let (count, _) = deep::bignum_pixel(&plan.settings, &plan.center.offset(dc));
            records[i].count().abs_diff(count) > 1
        })
        .count()
}

/// Rebasing keeps deltas small, so glitches only show with it off: pixels
/// whose orbit nears 0 when the reference's does not lose their precision.
/// They must be flagged, and extra references must then get them right.
#[test]
fn glitches_are_detected_and_corrected() {
    let Some(mut r) = renderer() else { return };
    let req = request(
        "-0.743643887037151/0.13182590420533/1e5",
        128,
        3000,
        Some(PrecisionMode::PerturbationF32),
    );
    let no_rebase = PerturbOptions {
        rebase: false,
        ..PerturbOptions::default()
    };
    r.perturb_options = no_rebase;
    r.max_corrections = 0;
    let flagged = glitched_pixels(&r.render_records(&req).unwrap());
    assert_eq!(
        r.last_deep.as_ref().unwrap().glitched_left as usize,
        flagged.len()
    );
    assert!(
        flagged.len() >= 20,
        "only {} pixels glitched",
        flagged.len()
    );

    r.max_corrections = ff_cli::MAX_CORRECTIONS;
    let corrected = r.render_records(&req).unwrap();
    let outcome = r.last_deep.clone().unwrap();
    assert_eq!(outcome.glitched_first as usize, flagged.len());
    assert_eq!(outcome.glitched_left, 0);
    assert!(outcome.references > 1);
    assert!(glitched_pixels(&corrected).is_empty());
    let wrong_corrected = wrong_among(&req, &corrected, &flagged);

    r.perturb_options = PerturbOptions {
        glitch_check: false,
        ..no_rebase
    };
    let unchecked = r.render_records(&req).unwrap();
    let wrong_unchecked = wrong_among(&req, &unchecked, &flagged);
    println!(
        "{} pixels glitched, {} references; wrong among them: {wrong_corrected} corrected, {wrong_unchecked} left alone",
        flagged.len(),
        outcome.references
    );
    assert!(wrong_corrected * 10 <= flagged.len());
    assert!(wrong_corrected <= wrong_unchecked);
}

/// Perturbation is also right where `f32` would do, so switching precision
/// while zooming does not cost accuracy: both delta formats, and plain `f32`
/// for comparison, against full precision in Seahorse Valley.
#[test]
fn perturbation_is_right_at_shallow_depths_too() {
    let Some(mut r) = renderer() else { return };
    let view = "-0.7454/0.1130/300";
    // Compare every mode against the same full-precision pixels.
    let oracle = request(view, 128, 200, Some(PrecisionMode::PerturbationFloatExp));
    let plain = request(view, 128, 200, Some(PrecisionMode::F32));
    let (plain_differ, compared) = differences(&oracle, &r.render_records(&plain).unwrap(), 1);
    println!("f32: {plain_differ} of {compared} pixels differ");
    for mode in [
        PrecisionMode::PerturbationF32,
        PrecisionMode::PerturbationFloatExp,
    ] {
        let req = request(view, 128, 200, Some(mode));
        let records = r.render_records(&req).unwrap();
        assert!(distinct_counts(&records) > 20, "the view has detail");
        let (differ, _) = differences(&oracle, &records, 1);
        println!("{}: {differ} of {compared} pixels differ", mode.label());
        assert!(
            differ * 200 <= compared,
            "{}: {differ} differ",
            mode.label()
        );
        assert!(
            differ <= plain_differ,
            "{}: {differ} differ, f32 {plain_differ}",
            mode.label()
        );
    }
}

fn fixture_entry(name: &str, w: u32, h: u32) -> RenderRequest {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/m4.par");
    let loaded = ff_formats::disk::load_entry(&path, Some(name), &[]).unwrap();
    RenderRequest::from_resolved(loaded.resolved, w, h)
}

/// The deep entries of `m4.par` load with their centres at full precision
/// and render by perturbation without glitches.
#[test]
fn deep_par_entries_render() {
    let Some(mut r) = renderer() else { return };
    for name in ["MinibrotE100", "MisiurewiczE300", "JuliaE30"] {
        let req = fixture_entry(name, 128, 72);
        assert!(req.center_text.is_some(), "{name}: centre kept as text");
        assert_eq!(
            req.precision(),
            PrecisionMode::PerturbationFloatExp,
            "{name}"
        );
        let records = r.render_records(&req).unwrap();
        let outcome = r.last_deep.clone().unwrap();
        assert_eq!(outcome.glitched_left, 0, "{name}");
        assert_eq!(glitched(&records), 0, "{name}");
        assert!(distinct_counts(&records) > 8, "{name}: the view has detail");
        let inside = records.iter().filter(|p| p.is_inside()).count();
        println!(
            "{name}: {} distinct counts, {inside} pixels inside",
            distinct_counts(&records)
        );
        if name == "MinibrotE100" {
            assert!(inside > 100, "the minibrot is in view");
        }
    }
}

/// Julia sets iterate from the pixel with a fixed `c`, so their deltas start
/// at `δc` and never add it again.
#[test]
fn deep_julia_matches_full_precision() {
    let Some(mut r) = renderer() else { return };
    let req = fixture_entry("JuliaE30", 128, 128);
    let records = r.render_records(&req).unwrap();
    let (differ, compared) = differences(&req, &records, 2);
    println!("JuliaE30: {differ} of {compared} pixels differ");
    assert!(differ * 100 <= compared, "{differ} of {compared} differ");
}
