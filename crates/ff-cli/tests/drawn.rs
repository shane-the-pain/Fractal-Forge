// SPDX-License-Identifier: GPL-3.0-or-later

//! M6: L-systems, IFS and attractors.
//!
//! - Golden images of the repository's own `.l` and `.ifs` fixtures and of
//!   each attractor, compared perceptually (SSIM) with `tests/golden/`.
//!   Regenerate with `UPDATE_GOLDEN=1 cargo test -p ff-cli --test drawn`.
//! - `.par` entries of drawn types load (definitions from files or embedded
//!   in the `.par` file) and save back to the same image.
//! - With `FF_L_CORPUS` and `FF_IFS_CORPUS` naming folders of `.l` and
//!   `.ifs` files (CI fetches Fractint's, which are not ours to commit), every
//!   entry in them renders: it parses and draws something. With
//!   `FF_CORPUS_OUT` set, the renders are written there.
//!
//! Without a GPU adapter the GPU tests print a note and pass, unless
//! `FF_REQUIRE_GPU` is set, as in CI.

use std::path::{Path, PathBuf};

use ff_cli::compare::compare;
use ff_cli::{HeadlessRenderer, ParOrigin, RenderRequest, DRAWN_BATCH_UNITS};
use ff_core::attractor;
use ff_core::drawn::Drawn;
use ff_formats::{DrawnFractal, ParFile};
use ff_render::BackendChoice;
use image::RgbaImage;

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
            eprintln!("skipping drawn-type test: {e}");
            None
        }
    }
}

/// An entry of a fixture `.l` or `.ifs` file with `params` (or its defaults).
fn from_file(file: &str, entry: &str, params: Option<[f64; 4]>) -> DrawnFractal {
    let (mut d, warnings) = ff_formats::disk::load_drawn(&fixture(file), Some(entry)).unwrap();
    assert!(warnings.is_empty(), "{file}/{entry}: {warnings:?}");
    if let Some(p) = params {
        d.params = p;
    }
    d
}

fn attractor(name: &str) -> DrawnFractal {
    let t = attractor::find(name).expect("attractor");
    DrawnFractal {
        drawn: Drawn::Attractor(t),
        params: t.defaults,
    }
}

/// A golden-image case.
struct Case {
    name: &'static str,
    drawn: DrawnFractal,
    size: [u32; 2],
    /// Minimum SSIM against the golden PNG. Lines land on the same pixels on
    /// every GPU. Points of contracting maps (IFS) barely move with rounding;
    /// chaotic orbits (attractors, popcorn) go elsewhere on another GPU but
    /// fill the same shape, so they get a lower bar.
    /// `bars_hold_for_a_different_sampling` checks the bars are not too tight.
    min_ssim: f64,
}

fn cases() -> Vec<Case> {
    let case = |name, drawn, size, min_ssim| Case {
        name,
        drawn,
        size,
        min_ssim,
    };
    vec![
        case(
            "lsys_snowflake_240x180",
            from_file("m6.l", "Snowflake", Some([3.0, 0.0, 0.0, 0.0])),
            [240, 180],
            0.95,
        ),
        case(
            "lsys_bush_240x180",
            from_file("m6.l", "Bush", Some([4.0, 0.0, 0.0, 0.0])),
            [240, 180],
            0.9,
        ),
        case(
            "lsys_odds_240x180",
            from_file("m6.l", "Odds", Some([4.0, 0.0, 0.0, 0.0])),
            [240, 180],
            0.9,
        ),
        case(
            "ifs_triangle_240x180",
            from_file("m6.ifs", "triangle", None),
            [240, 180],
            0.8,
        ),
        case(
            "ifs_spiral_by_map_240x180",
            from_file("m6.ifs", "spiral", Some([1.0, 0.0, 0.0, 0.0])),
            [240, 180],
            0.8,
        ),
        case(
            "ifs_corners_3d_240x180",
            from_file("m6.ifs", "corners", None),
            [240, 180],
            0.8,
        ),
        // Short streaks of many orbits: the most grain, so the lowest bar.
        case("lorenz_240x180", attractor("lorenz"), [240, 180], 0.5),
        case("rossler_240x180", attractor("rossler3d"), [240, 180], 0.6),
        case("henon_240x180", attractor("henon"), [240, 180], 0.6),
        case("pickover_240x180", attractor("pickover"), [240, 180], 0.6),
        case("kamtorus_240x180", attractor("kamtorus"), [240, 180], 0.6),
        case("popcorn_160x120", attractor("popcorn"), [160, 120], 0.6),
    ]
}

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.png"))
}

/// Pixels that differ from the corner pixel (the background).
fn lit_pixels(img: &RgbaImage) -> usize {
    let bg = *img.get_pixel(0, 0);
    img.pixels().filter(|p| **p != bg).count()
}

fn check(name: &str) {
    let case = cases()
        .into_iter()
        .find(|c| c.name == name)
        .expect("known case");
    let Some(mut r) = renderer() else { return };
    let req = RenderRequest::drawn(case.drawn, case.size[0], case.size[1]);
    let img = r.render(&req).expect("renders");
    let lit = lit_pixels(&img);
    assert!(lit > 100, "{name}: only {lit} pixels drawn");
    let path = golden_path(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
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
    let c = compare(&img, &golden).expect("same size as golden");
    eprintln!("{name} on {}: vs golden {c:?}", r.adapter_summary());
    if c.ssim < case.min_ssim {
        let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-actual.png"));
        img.save(&out).expect("write actual image");
        panic!(
            "{name}: SSIM vs golden {:.4} (min {}); actual image saved to {}",
            c.ssim,
            case.min_ssim,
            out.display()
        );
    }
}

#[test]
fn snowflake() {
    check("lsys_snowflake_240x180");
}

#[test]
fn bush_with_brackets_and_colors() {
    check("lsys_bush_240x180");
}

#[test]
fn rarer_turtle_commands() {
    check("lsys_odds_240x180");
}

#[test]
fn ifs_density() {
    check("ifs_triangle_240x180");
}

#[test]
fn ifs_colored_by_map() {
    check("ifs_spiral_by_map_240x180");
}

#[test]
fn ifs_in_3d() {
    check("ifs_corners_3d_240x180");
}

#[test]
fn lorenz() {
    check("lorenz_240x180");
}

#[test]
fn rossler() {
    check("rossler_240x180");
}

#[test]
fn henon() {
    check("henon_240x180");
}

#[test]
fn pickover() {
    check("pickover_240x180");
}

#[test]
fn kam_torus() {
    check("kamtorus_240x180");
}

#[test]
fn popcorn() {
    check("popcorn_160x120");
}

#[test]
fn every_case_has_a_test_and_a_golden() {
    let source = include_str!("drawn.rs");
    for case in cases() {
        assert!(
            source.contains(&format!("check(\"{}\")", case.name)),
            "{} has no #[test]",
            case.name
        );
        assert!(
            golden_path(case.name).exists(),
            "{} has no golden PNG",
            case.name
        );
    }
}

/// Another GPU's rounding, at its worst: IFS points are seeded afresh for
/// each batch, so batches of another size sample completely different points;
/// attractor parameters moved by a few parts in ten million send chaotic
/// orbits elsewhere. Every case must still clear its bar, with margin,
/// against its own default render.
#[test]
fn bars_hold_for_a_different_sampling() {
    let Some(mut r) = renderer() else { return };
    let mut too_tight = Vec::new();
    for case in cases() {
        let req = RenderRequest::drawn(case.drawn, case.size[0], case.size[1]);
        r.drawn_batch_units = DRAWN_BATCH_UNITS;
        let a = r.render(&req).unwrap();
        r.drawn_batch_units = DRAWN_BATCH_UNITS / 4 + 12_345;
        let mut moved = req.clone();
        if let Some(d) = moved.drawn.as_mut() {
            if matches!(d.drawn, Drawn::Attractor(_)) {
                for p in &mut d.params {
                    *p *= 1.0 + 4.0 * f64::from(f32::EPSILON);
                }
            }
        }
        let b = r.render(&moved).unwrap();
        let ssim = compare(&a, &b).unwrap().ssim;
        let margin = (1.0 - case.min_ssim) * 0.25;
        eprintln!(
            "{}: resampled SSIM {ssim:.4} (bar {})",
            case.name, case.min_ssim
        );
        if ssim < case.min_ssim + margin {
            too_tight.push(format!("{} ({ssim:.4})", case.name));
        }
    }
    r.drawn_batch_units = DRAWN_BATCH_UNITS;
    assert!(too_tight.is_empty(), "bars too tight: {too_tight:?}");
}

/// Every `.par` entry of the fixture loads, renders, and saves to text that
/// loads back as the same image.
#[test]
fn par_entries_load_render_and_save_back() {
    let path = fixture("m6.par");
    let text = std::fs::read_to_string(&path).unwrap();
    let par = ParFile::parse(Some("m6.par"), &text);
    assert_eq!(par.entries.len(), 4);
    let mut gpu = renderer();
    for e in &par.entries {
        let loaded = ff_formats::disk::load_entry(&path, Some(&e.name), &[])
            .unwrap_or_else(|err| panic!("{}: {err}", e.name));
        assert!(
            loaded.resolved.warnings.is_empty(),
            "{}: {:?}",
            e.name,
            loaded.resolved.warnings
        );
        let d = loaded.resolved.drawn.clone().expect("a drawn type");
        let req = RenderRequest::from_resolved(loaded.resolved, 160, 120);
        let origin = ParOrigin {
            entry: loaded.entry.clone(),
            loaded: req.save_state(),
        };
        // Saved without changes: the entry as it was, plus `reset=` only.
        let saved = req.par_text(Some(&origin), &e.name);
        let dir = tempdir(&e.name);
        let again_path = dir.join("again.par");
        std::fs::write(&again_path, &saved).unwrap();
        for f in ["m6.l", "m6.ifs"] {
            std::fs::copy(fixture(f), dir.join(f)).unwrap();
        }
        let again = ff_formats::disk::load_entry(&again_path, Some(&e.name), &[])
            .unwrap_or_else(|err| panic!("{} saved as\n{saved}\n: {err}", e.name));
        let req2 = RenderRequest::from_resolved(again.resolved, 160, 120);
        assert_eq!(req.save_state(), req2.save_state(), "{}: {saved}", e.name);
        assert_eq!(req2.drawn.as_ref().map(|x| x.params), Some(d.params));
        if let Some(r) = gpu.as_mut() {
            let img = r.render(&req).unwrap();
            assert!(lit_pixels(&img) > 50, "{}: blank", e.name);
        }
    }
    // The embedded definition wins and is named by the entry.
    let emb = ff_formats::disk::load_entry(&path, Some("Embedded"), &[]).unwrap();
    let d = emb.resolved.drawn.unwrap();
    assert_eq!(d.drawn.type_name(), "lsystem");
    assert!(d.drawn.title().starts_with("Cross"));
    // Attractors need no files and keep their parameters.
    let lz = ff_formats::disk::load_entry(&path, Some("Lorenz"), &[]).unwrap();
    assert_eq!(lz.resolved.drawn.unwrap().params, [0.02, 5.0, 15.0, 1.0]);
}

/// A new entry for a drawn fractal names its definition so it loads again.
#[test]
fn new_entries_name_their_definition() {
    let req = RenderRequest::drawn(
        from_file("m6.l", "Bush", Some([3.0, 0.0, 0.0, 0.0])),
        64,
        48,
    );
    let text = req.par_text(None, "my bush");
    assert!(text.contains("type=lsystem"), "{text}");
    assert!(text.contains("lfile=m6.l"), "{text}");
    assert!(text.contains("lname=Bush"), "{text}");
    assert!(text.contains("lsys:Bush {"), "{text}");
    assert!(text.contains("params=3"), "{text}");
    let dir = tempdir("new-entry");
    std::fs::write(dir.join("new.par"), &text).unwrap();
    std::fs::copy(fixture("m6.l"), dir.join("m6.l")).unwrap();
    let back = ff_formats::disk::load_entry(&dir.join("new.par"), None, &[]).unwrap();
    let d = back.resolved.drawn.unwrap();
    assert_eq!(d.params[0], 3.0);
    assert_eq!(d.drawn.type_name(), "lsystem");
}

fn tempdir(name: &str) -> PathBuf {
    let safe: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("drawn-{safe}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn corpus_files(var: &str, ext: &str) -> Option<Vec<PathBuf>> {
    let dir = PathBuf::from(std::env::var_os(var)?);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)))
        .collect();
    files.sort();
    Some(files)
}

fn file_name(p: &Path) -> String {
    p.file_name().unwrap().to_string_lossy().into_owned()
}

/// M6 acceptance: every `.l` and `.ifs` entry in the test corpus renders.
#[test]
fn every_corpus_entry_renders() {
    let l_files = corpus_files("FF_L_CORPUS", "l");
    let ifs_files = corpus_files("FF_IFS_CORPUS", "ifs");
    if l_files.is_none() && ifs_files.is_none() {
        assert!(
            std::env::var("FF_REQUIRE_CORPUS").as_deref() != Ok("1"),
            "FF_REQUIRE_CORPUS=1 but FF_L_CORPUS and FF_IFS_CORPUS are not set"
        );
        eprintln!("FF_L_CORPUS and FF_IFS_CORPUS not set: skipping the .l and .ifs corpus test");
        return;
    }
    let Some(mut r) = renderer() else { return };
    let out = std::env::var_os("FF_CORPUS_OUT").map(PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o).unwrap();
    }
    let mut failures = Vec::new();
    let mut counts = [0usize; 2];
    let mut warnings = 0;
    for (slot, files) in [l_files, ifs_files].into_iter().enumerate() {
        for path in files.unwrap_or_default() {
            let text = ff_formats::disk::read_text(&path).unwrap();
            let kind = if slot == 0 {
                ff_formats::disk::FileKind::LSystem
            } else {
                ff_formats::disk::FileKind::Ifs
            };
            for name in ff_formats::disk::entry_names(kind, &text) {
                let (d, w) = match ff_formats::disk::load_drawn(&path, Some(&name)) {
                    Ok(x) => x,
                    Err(e) => {
                        failures.push(format!("{}/{name}: {e}", file_name(&path)));
                        continue;
                    }
                };
                warnings += w.len();
                for w in &w {
                    eprintln!("warning: {}/{name}: {w}", file_name(&path));
                }
                let req = RenderRequest::drawn(d, 320, 240);
                let img = match r.render(&req) {
                    Ok(img) => img,
                    Err(e) => {
                        failures.push(format!("{}/{name}: {e}", file_name(&path)));
                        continue;
                    }
                };
                let lit = lit_pixels(&img);
                if lit < 20 {
                    failures.push(format!(
                        "{}/{name}: only {lit} pixels drawn",
                        file_name(&path)
                    ));
                    continue;
                }
                counts[slot] += 1;
                if let Some(o) = &out {
                    let safe: String = format!("{}-{name}", file_name(&path))
                        .chars()
                        .map(|c| {
                            if c.is_ascii_alphanumeric() || c == '-' {
                                c
                            } else {
                                '_'
                            }
                        })
                        .collect();
                    let text = req.par_text(None, &name);
                    ff_cli::write_png(
                        &img,
                        &o.join(format!("{safe}.png")),
                        Some((&text, &req.palette)),
                    )
                    .unwrap();
                }
            }
        }
    }
    println!(
        "drawn corpus: {} L-systems and {} IFS rendered, {} failed, {warnings} warnings",
        counts[0],
        counts[1],
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "entries that did not render:\n{}",
        failures.join("\n")
    );
    assert!(
        counts[0] + counts[1] > 0,
        "the corpus folders hold no entries"
    );
}
