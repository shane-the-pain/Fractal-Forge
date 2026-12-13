// SPDX-License-Identifier: GPL-3.0-or-later

//! M3: a PNG carries its parameters. Rendering a `.par` entry to PNG, then
//! rendering the PNG's own parameters again, gives the same pixels. Covers a
//! rotated and skewed view with inline colors, a formula embedded in the
//! `.par` file, and a classic-colored entry with a `.map` palette (which the
//! PNG stores, so it does not need the file).

use std::path::PathBuf;

use ff_cli::{HeadlessRenderer, ParOrigin, RenderRequest};
use ff_formats::disk;
use ff_render::BackendChoice;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn renderer() -> Option<HeadlessRenderer> {
    match HeadlessRenderer::new(BackendChoice::Auto) {
        Ok(r) => Some(r),
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping PNG metadata test: {e}");
            None
        }
    }
}

fn load(path: &std::path::Path, entry: Option<&str>) -> (RenderRequest, ParOrigin) {
    let loaded = disk::load_entry(path, entry, &[]).unwrap();
    let req = RenderRequest::from_resolved(loaded.resolved, 96, 72);
    let origin = ParOrigin {
        entry: loaded.entry,
        loaded: req.save_state(),
    };
    (req, origin)
}

#[test]
fn pngs_render_again_from_their_own_parameters() {
    let Some(mut gpu) = renderer() else { return };
    let dir = std::env::temp_dir().join(format!("ff-cli-png-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (file, entry) in [
        ("m3.par", "RotatedJulia"),
        ("m3.par", "EmbeddedRing"),
        ("m2.par", "MappedJulia"),
        ("m1.par", "TiltedMandel"),
    ] {
        let (req, origin) = load(&fixture(file), Some(entry));
        let first = gpu.render(&req).unwrap();
        let par = req.par_text(Some(&origin), "unused");
        let png = dir.join(format!("{entry}.png"));
        ff_cli::write_png(&first, &png, Some((&par, &req.palette))).unwrap();

        // The PNG holds the entry, named as before, with its formula.
        let bytes = std::fs::read(&png).unwrap();
        let text = ff_formats::png_meta::png_par_text(&bytes).unwrap();
        assert_eq!(text, par);
        let file_back = ff_formats::ParFile::parse(None, &text);
        assert_eq!(file_back.entries[0].name, entry);
        if entry == "EmbeddedRing" {
            assert_eq!(file_back.embedded.len(), 1, "{text}");
        }

        // Its parameters give the same image, pixel for pixel.
        let (again, _) = load(&png, None);
        assert_eq!(again.save_state(), req.save_state(), "{entry}:\n{text}");
        let second = gpu.render(&again).unwrap();
        assert!(
            first == second,
            "{entry}: pixels differ after the round trip"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn command_line_changes_are_saved() {
    let (mut req, origin) = load(&fixture("m3.par"), Some("RotatedJulia"));
    req.max_iter = Some(1234);
    let text = req.par_text(Some(&origin), "unused");
    let f = ff_formats::ParFile::parse(None, &text);
    let v = f.entries[0].view();
    assert_eq!(v.max_iter, Some(1234));
    // Unchanged settings keep their original text, kept arguments included.
    let e = &f.entries[0];
    assert_eq!(e.get("type").unwrap().value, "julia*");
    assert!(e.get("float").is_some() && e.get("decomp").is_some());
    assert!(e
        .get("center-mag")
        .unwrap()
        .value
        .contains("-0.10000000000000000001"));
    // A new image names itself and writes everything out.
    let fresh = RenderRequest::default_view(8, 6);
    let text = fresh.par_text(None, "Fresh");
    let f = ff_formats::ParFile::parse(None, &text);
    assert_eq!(f.entries[0].name, "Fresh");
    assert_eq!(f.entries[0].view().fractal_type.as_deref(), Some("mandel"));
}
