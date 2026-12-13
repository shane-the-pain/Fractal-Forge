// SPDX-License-Identifier: GPL-3.0-or-later

//! M3: real-world `.par` entries render. With `FF_PAR_CORPUS` naming a folder
//! of `.par` files (CI uses the ones in Ubuntu's xfractint package, which are
//! not ours to commit) and `FF_FRM_CORPUS` its formula folder, the first 50
//! entries Fractal Forge can render are rendered on the GPU and compared with
//! the f64 CPU reference renderer. With `FF_CORPUS_OUT` set, the GPU renders
//! are written there as PNGs (named `<file>-<entry>.png`, parameters inside),
//! ready to compare with Iterated Dynamics renders made by hand.
//!
//! Without the corpus the test passes with a note, unless
//! `FF_REQUIRE_CORPUS=1`.

use std::path::{Path, PathBuf};

use ff_cli::compare::compare;
use ff_cli::cpu::{render_cpu, CpuPrecision};
use ff_cli::{HeadlessRenderer, ParOrigin, RenderRequest};
use ff_render::BackendChoice;

/// How many entries to render.
const ENTRIES: usize = 50;

/// Size of each render: small, as the CPU reference renders it too.
const SIZE: [u32; 2] = [128, 96];

/// Lowest SSIM allowed between the GPU render and the f64 reference. The GPU
/// iterates in f32, which reshuffles chaotic pixels along filaments, so this
/// is a sanity bar (no garbage, no wrong formula), not a pixel match.
const MIN_SSIM: f64 = 0.5;

/// Lowest mean SSIM over all entries.
const MIN_MEAN_SSIM: f64 = 0.85;

fn corpus() -> Option<(PathBuf, Vec<PathBuf>)> {
    let Some(dir) = std::env::var_os("FF_PAR_CORPUS").map(PathBuf::from) else {
        assert!(
            std::env::var("FF_REQUIRE_CORPUS").as_deref() != Ok("1"),
            "FF_REQUIRE_CORPUS=1 but FF_PAR_CORPUS is not set"
        );
        eprintln!("FF_PAR_CORPUS not set: skipping the corpus render test");
        return None;
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("par")))
        .collect();
    files.sort();
    Some((dir, files))
}

fn safe(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[test]
fn fifty_corpus_entries_render() {
    let Some((_, files)) = corpus() else { return };
    let mut gpu = match HeadlessRenderer::new(BackendChoice::Auto) {
        Ok(r) => r,
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping the corpus render test: {e}");
            return;
        }
    };
    let formula_dirs: Vec<PathBuf> = std::env::var_os("FF_FRM_CORPUS")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    let out = std::env::var_os("FF_CORPUS_OUT").map(PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o).unwrap();
    }
    let (mut rendered, mut total_ssim) = (0, 0.0);
    // Entries passed over: types Fractal Forge does not draw (by reason),
    // drawn types (`tests/drawn.rs` covers those) and views too deep or too
    // long for an f32 check against the CPU.
    let mut not_loaded = std::collections::BTreeMap::<String, usize>::new();
    let (mut drawn, mut deep) = (0, 0);
    let mut low = Vec::new();
    'files: for path in &files {
        let text = ff_formats::disk::read_text(path).unwrap();
        let par = ff_formats::ParFile::parse(None, &text);
        for e in &par.entries {
            if rendered == ENTRIES {
                break 'files;
            }
            let loaded = match ff_formats::disk::load_entry(path, Some(&e.name), &formula_dirs) {
                Ok(l) => l,
                Err(err) => {
                    *not_loaded.entry(err).or_default() += 1;
                    continue;
                }
            };
            if loaded.resolved.drawn.is_some() {
                // Drawn types have no CPU reference; `tests/drawn.rs` covers them.
                drawn += 1;
                continue;
            }
            let req = RenderRequest::from_resolved(loaded.resolved, SIZE[0], SIZE[1]);
            // Deep views need M4's perturbation; keep to what f32 can show.
            if req.location.view().mag > 1e4 || req.max_iter() > 5000 {
                deep += 1;
                continue;
            }
            let img = gpu
                .render(&req)
                .unwrap_or_else(|err| panic!("{}/{}: {err}", file_name(path), e.name));
            let reference = render_cpu(&req, CpuPrecision::F64);
            let c = compare(&img, &reference).unwrap();
            total_ssim += c.ssim;
            rendered += 1;
            if c.ssim < MIN_SSIM {
                low.push(format!(
                    "{}/{}: SSIM {:.3}",
                    file_name(path),
                    e.name,
                    c.ssim
                ));
            }
            if let Some(o) = &out {
                let origin = ParOrigin {
                    entry: loaded.entry,
                    loaded: req.save_state(),
                };
                let text = req.par_text(Some(&origin), &e.name);
                let name = format!("{}-{}.png", safe(&file_name(path)), safe(&e.name));
                ff_cli::write_png(&img, &o.join(name), Some((&text, &req.palette))).unwrap();
            }
        }
    }
    let mean = total_ssim / rendered.max(1) as f64;
    let unloaded: usize = not_loaded.values().sum();
    println!(
        "corpus: {rendered} entries rendered (GPU vs f64 CPU reference: mean SSIM {mean:.3}), \
         {} skipped: {unloaded} that do not load, {drawn} drawn types (see drawn.rs), \
         {deep} too deep or too long for f32",
        unloaded + drawn + deep
    );
    for (reason, n) in &not_loaded {
        println!("  {n} × {reason}");
    }
    assert_eq!(
        rendered, ENTRIES,
        "too few renderable entries in the corpus"
    );
    assert!(low.is_empty(), "{}", low.join("\n"));
    assert!(mean >= MIN_MEAN_SSIM, "mean SSIM {mean:.3}");
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
