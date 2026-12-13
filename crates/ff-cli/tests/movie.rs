// SPDX-License-Identifier: GPL-3.0-or-later

//! M6: zoom and color cycling movies.
//!
//! - A zoom's first and last frames are the still images of its first and
//!   last locations, including a last location deep enough for perturbation.
//! - A color cycling loop comes back to its first frame, and only its first
//!   frame runs the iterate pass.
//! - With `ffmpeg` installed, MP4 and GIF files hold every frame. Without it
//!   those checks are skipped, unless `FF_REQUIRE_FFMPEG=1` (as in CI).
//!
//! Without a GPU adapter the tests print a note and pass, unless
//! `FF_REQUIRE_GPU` is set, as in CI.

use std::path::PathBuf;

use ff_cli::compare::compare;
use ff_cli::movie::{export_movie, home_location, keyframe_of, MoviePlan};
use ff_cli::{parse_center_mag_text, HeadlessRenderer, RenderRequest};
use ff_color::{ColorMode, Palette};
use ff_core::Location;
use ff_formats::video::{self, VideoFormat, VideoSettings};
use ff_render::BackendChoice;
use image::RgbaImage;

fn renderer() -> Option<HeadlessRenderer> {
    match HeadlessRenderer::new(BackendChoice::Auto) {
        Ok(r) => Some(r),
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping movie test: {e}");
            None
        }
    }
}

fn ffmpeg() -> Option<PathBuf> {
    let found = video::find_ffmpeg();
    if found.is_none() && std::env::var("FF_REQUIRE_FFMPEG").as_deref() == Ok("1") {
        panic!("FF_REQUIRE_FFMPEG=1 but ffmpeg was not found");
    }
    found
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ff-movie-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn at(center_mag: &str, width: u32, height: u32) -> RenderRequest {
    let mut req = RenderRequest::default_view(width, height);
    let (location, text) = parse_center_mag_text(center_mag).unwrap();
    req.location = location;
    req.center_text = text;
    req
}

fn settings(req: &RenderRequest, fps: u32, ffmpeg: Option<PathBuf>) -> VideoSettings {
    VideoSettings {
        size: [req.width, req.height],
        fps,
        crf: 18,
        ffmpeg,
    }
}

fn frames_in(dir: &std::path::Path) -> Vec<RgbaImage> {
    let mut names: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    names.sort();
    names
        .iter()
        .map(|p| image::open(p).unwrap().to_rgba8())
        .collect()
}

fn same(a: &RgbaImage, b: &RgbaImage, what: &str) {
    let ssim = compare(a, b).unwrap().ssim;
    assert!(ssim > 0.9999, "{what}: SSIM {ssim}");
}

#[test]
fn a_zoom_starts_and_ends_on_its_still_images() {
    let Some(mut r) = renderer() else { return };
    let base = at("-0.7436439/0.1318259/2e4", 96, 64);
    let start = home_location(&base);
    let plan = MoviePlan::zoom(
        base.clone(),
        keyframe_of(&start, None),
        Vec::new(),
        1.0,
        6,
        0.1,
    )
    .unwrap();
    assert_eq!(plan.frames, 6);
    let dir = scratch("zoom").join("frames");
    let report = export_movie(
        &mut r,
        &plan,
        &dir,
        VideoFormat::PngFrames,
        &settings(&base, 6, None),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!((report.frames, report.iterated), (6, 6));
    let frames = frames_in(&dir);
    assert_eq!(frames.len(), 6);
    let mut first = base.clone();
    first.location = Location::from_view(start.view());
    same(&frames[0], &r.render(&first).unwrap(), "first frame");
    same(&frames[5], &r.render(&base).unwrap(), "last frame");
    for w in frames.windows(2) {
        assert!(compare(&w[0], &w[1]).unwrap().ssim < 0.99, "frames move");
    }
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn a_zoom_reaches_perturbation_depths() {
    let Some(mut r) = renderer() else { return };
    // The point i, a Misiurewicz point: detail at every depth.
    let mut base = at(&format!("0.{}6/1/1e30", "0".repeat(40)), 64, 48);
    base.max_iter = Some(3000);
    let plan = MoviePlan::zoom(
        base.clone(),
        keyframe_of(&home_location(&base), None),
        Vec::new(),
        1.0,
        8,
        0.0,
    )
    .unwrap();
    let deep = plan.frame(7);
    assert!(deep.center_text.is_some(), "deep frames carry every digit");
    assert!(
        deep.deep_plan().unwrap().is_some(),
        "the end needs perturbation"
    );
    assert!(
        plan.frame(0).deep_plan().unwrap().is_none(),
        "the start is f32"
    );
    let last = r.render_frame(&deep, false).unwrap();
    same(&last, &r.render(&base).unwrap(), "deep last frame");
    let colors = |img: &RgbaImage| {
        let mut c: Vec<[u8; 4]> = img.pixels().map(|p| p.0).collect();
        c.sort_unstable();
        c.dedup();
        c.len()
    };
    for i in 0..8 {
        let img = r.render_frame(&plan.frame(i), false).unwrap();
        assert!(colors(&img) > 50, "frame {i} shows detail");
    }
}

#[test]
fn a_cycle_loop_comes_back_to_its_first_frame() {
    let Some(mut r) = renderer() else { return };
    for classic in [true, false] {
        let mut base = at("-0.7436439/0.1318259/300", 96, 64);
        if classic {
            base.colors.mode = ColorMode::Classic;
            base.palette = Palette::vga();
        }
        let plan = MoviePlan::cycle_loop(base.clone(), 1, 1.0, 8);
        assert_eq!(plan.frames, 8);
        let first = r.render(&plan.frame(0)).unwrap();
        let again = r.render(&plan.frame(8)).unwrap();
        // Smooth colors can round differently a whole turn later.
        let c = compare(&first, &again).unwrap();
        assert!(
            c.ssim > 0.9999 && c.mean_abs_diff < 0.5,
            "classic {classic}: one turn later {c:?}"
        );
        let half = r.render(&plan.frame(4)).unwrap();
        assert!(
            compare(&first, &half).unwrap().ssim < 0.95,
            "the colors move"
        );
        let dir = scratch(&format!("loop-{classic}")).join("frames");
        let report = export_movie(
            &mut r,
            &plan,
            &dir,
            VideoFormat::PngFrames,
            &settings(&base, 8, None),
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(report.iterated, 1, "only the first frame iterates");
        let frames = frames_in(&dir);
        same(&frames[0], &first, "first frame");
        same(&frames[4], &half, "middle frame");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}

#[test]
fn drawn_fractals_make_movies_too() {
    let Some(mut r) = renderer() else { return };
    let t = ff_core::attractor::find("lorenz").unwrap();
    let drawn = ff_formats::DrawnFractal {
        drawn: ff_core::drawn::Drawn::Attractor(t),
        params: t.defaults,
    };
    let base = RenderRequest::drawn(drawn, 96, 64);
    let plan = MoviePlan::cycle_loop(base.clone(), 1, 0.5, 8);
    let dir = scratch("drawn").join("frames");
    let report = export_movie(
        &mut r,
        &plan,
        &dir,
        VideoFormat::PngFrames,
        &settings(&base, 8, None),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!((report.frames, report.iterated), (4, 1));
    let frames = frames_in(&dir);
    same(&frames[0], &r.render(&base).unwrap(), "first frame");
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn movies_encode_to_mp4_and_gif() {
    let Some(ffmpeg) = ffmpeg() else {
        eprintln!("skipping: ffmpeg not found");
        return;
    };
    let Some(mut r) = renderer() else { return };
    let base = at("-0.7436439/0.1318259/2e3", 80, 48);
    let plan = MoviePlan::zoom(
        base.clone(),
        keyframe_of(&home_location(&base), None),
        Vec::new(),
        1.0,
        12,
        0.1,
    )
    .unwrap();
    let dir = scratch("encode");
    for (name, format, codec) in [
        ("zoom.mp4", VideoFormat::Mp4, "h264"),
        ("zoom.gif", VideoFormat::Gif, "gif"),
    ] {
        let path = dir.join(name);
        let report = export_movie(
            &mut r,
            &plan,
            &path,
            format,
            &settings(&base, 12, Some(ffmpeg.clone())),
            &mut |_, _| {},
        )
        .unwrap();
        let info = video::probe(&report.path, &ffmpeg).unwrap();
        assert_eq!(info.frames, 12, "{name}: {info:?}");
        assert_eq!(info.size, [80, 48], "{name}");
        if report.encoder.as_deref() != Some("mpeg4") {
            assert_eq!(info.codec, codec, "{name}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
