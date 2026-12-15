// SPDX-License-Identifier: GPL-3.0-or-later

//! M10a, the formula editor: the formulas it starts from and the copies it
//! makes render as they should.
//!
//! * Each starter template renders on the GPU, compared (SSIM) with a
//!   golden PNG in `tests/golden/` and with the f64 CPU reference, as in
//!   `golden.rs`. Regenerate with `UPDATE_GOLDEN=1`.
//! * "Edit a copy" of every built-in type gives a classic formula that
//!   renders the same picture as the type itself (CPU, both in f64).

use std::path::PathBuf;
use std::sync::Arc;

use ff_cli::compare::compare;
use ff_cli::cpu::{render_cpu, CpuPrecision};
use ff_cli::{Fractal, HeadlessRenderer, RenderRequest};
use ff_core::ir::ProgramParams;
use ff_core::Location;
use ff_formats::resolve::FORMULA_CORNERS;
use ff_formula::builtins::BUILTIN_TYPES;
use ff_formula::templates::TEMPLATES;
use ff_formula::FrmFile;
use ff_render::BackendChoice;

/// Where Fractint opens a formula, at 160×120, as the editor's first
/// preview shows it.
fn template_request(text: &str) -> RenderRequest {
    let file = FrmFile::parse(Some("template.frm"), text);
    let entry = &file.entries[0];
    let program = Arc::new(file.compile(entry).expect("template compiles"));
    let mut req = RenderRequest::default_view(160, 120);
    req.fractal = Fractal {
        title: entry.name.clone(),
        program,
        params: ProgramParams::default(),
        builtin: None,
        formula: Some(("template.frm".into(), file.definition(entry).to_string())),
    };
    req.location = Location::Corners {
        corners: FORMULA_CORNERS,
        third: None,
    };
    req.max_iter = Some(150);
    req
}

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.png"))
}

fn template_golden_name(i: usize) -> String {
    format!("template_{}", TEMPLATES[i].name.to_ascii_lowercase())
}

/// Every template, on the GPU, against its golden PNG and the f64 CPU
/// reference.
#[test]
fn templates_render() {
    let mut renderer = match HeadlessRenderer::new(BackendChoice::Auto) {
        Ok(r) => r,
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping template golden test: {e}");
            return;
        }
    };
    for (i, t) in TEMPLATES.iter().enumerate() {
        let name = template_golden_name(i);
        let req = template_request(t.text);
        let gpu = renderer.render(&req).expect("shader compiles");
        let path = golden_path(&name);
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            gpu.save(&path).expect("write golden");
            eprintln!("updated {}", path.display());
        }
        let golden = image::open(&path)
            .unwrap_or_else(|e| panic!("{}: {e} (UPDATE_GOLDEN=1 creates it)", path.display()))
            .to_rgba8();
        let vs_golden = compare(&gpu, &golden).expect("same size");
        let reference = render_cpu(&req, CpuPrecision::F64);
        let vs_reference = compare(&gpu, &reference).expect("same size");
        eprintln!("{name}: vs golden {vs_golden:?}, vs f64 reference {vs_reference:?}");
        if vs_golden.ssim < 0.95 || vs_reference.ssim < 0.95 {
            let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-actual.png"));
            gpu.save(&out).expect("write actual");
            panic!(
                "{name}: SSIM vs golden {:.4}, vs reference {:.4} (min 0.95); actual in {}",
                vs_golden.ssim,
                vs_reference.ssim,
                out.display()
            );
        }
    }
}

#[test]
fn every_template_has_a_golden() {
    for i in 0..TEMPLATES.len() {
        let path = golden_path(&template_golden_name(i));
        assert!(path.exists(), "{} is missing", path.display());
    }
}

/// "Edit a copy" of every built-in type renders the same image as the
/// type, at its default view and parameters.
#[test]
fn copies_of_builtins_render_the_same() {
    let mut worst = (1.0_f64, "");
    for t in BUILTIN_TYPES {
        let params = t.default_params();
        let mut original = RenderRequest::default_view(96, 72);
        original.fractal = Fractal::builtin_with(t, &params);
        original.location = Location::Corners {
            corners: t.corners,
            third: None,
        };
        original.max_iter = Some(100);
        let copy = ff_formula::classic::builtin_copy(t, &params, "Copy");
        let file = FrmFile::parse(Some("copy.frm"), &copy.text);
        let program = file
            .compile(&file.entries[0])
            .unwrap_or_else(|e| panic!("{}: {e}", t.name));
        let mut copied = original.clone();
        // What the app gives the copy: the type's parameters with its rules
        // applied (the cardioid shortcut aside), as plain parameters.
        let mut p = t.effective_params(&params);
        p.interior_shortcut = false;
        copied.fractal = Fractal {
            title: copy.name.clone(),
            program: Arc::new(program),
            params: p,
            builtin: None,
            formula: Some(("copy.frm".into(), copy.text.clone())),
        };
        let a = render_cpu(&original, CpuPrecision::F64);
        let b = render_cpu(&copied, CpuPrecision::F64);
        let ssim = compare(&a, &b).unwrap().ssim;
        if ssim < worst.0 {
            worst = (ssim, t.name);
        }
        // Basin types color by basin as built-ins and by steps as copies
        // (the copy says so); every other type must match.
        let bar = if copy.notes.is_empty() { 0.999 } else { 0.0 };
        assert!(ssim >= bar, "{}: SSIM {ssim:.4}\n{}", t.name, copy.text);
    }
    eprintln!("lowest SSIM of a copy: {:.4} ({})", worst.0, worst.1);
}

/// "Edit a copy" of a `.frm` entry (here `frm:LumpyJulia`, embedded in
/// `tests/fixtures/m1.par`) gives a formula, under a new name, that renders
/// the same image as the entry with the entry's view and parameters.
#[test]
fn a_copy_of_a_frm_entry_renders_the_same() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/m1.par");
    let r = ff_formats::disk::load_par_entry(&path, "LumpyJulia", &[]).unwrap();
    let mut original = RenderRequest::default_view(96, 72);
    original.max_iter = Some(r.params.max_iter);
    original.fractal = Fractal {
        title: r.title,
        program: r.program,
        params: r.params.clone(),
        builtin: r.builtin,
        formula: None,
    };
    original.location = r.location;

    let par =
        ff_formats::par::ParFile::parse(Some("m1.par"), &std::fs::read_to_string(&path).unwrap());
    let embedded = par
        .find_embedded(ff_formats::par::EmbeddedKind::Formula, "LumpyJulia")
        .expect("m1.par embeds LumpyJulia");
    let mut editor = ff_app::formula::FormulaEditor::default();
    // A name already in My formulas makes the copy take another.
    let taken = std::env::temp_dir().join(format!("ff-frm-copy-{}", std::process::id()));
    std::fs::create_dir_all(&taken).unwrap();
    std::fs::write(
        taken.join("Mine.frm"),
        "LumpyJulia { z = pixel: z = z*z, |z| < 4 }\n",
    )
    .unwrap();
    editor.copy_formula("LumpyJulia", &embedded.text, true, Some(&taken));
    let preview = editor
        .update(std::time::Instant::now(), Some(&taken))
        .expect("the copy compiles and previews");
    std::fs::remove_dir_all(&taken).ok();
    assert!(preview.keep_view, "a copy keeps the canvas's view");
    assert!(
        preview.definition.starts_with("LumpyJulia2 {"),
        "{}",
        preview.definition
    );
    let mut copied = original.clone();
    copied.fractal.program = preview.program;
    copied.fractal.title = "LumpyJulia2".into();
    let a = render_cpu(&original, CpuPrecision::F64);
    let b = render_cpu(&copied, CpuPrecision::F64);
    let ssim = compare(&a, &b).unwrap().ssim;
    assert!(ssim >= 0.9999, "SSIM {ssim:.5}");
}

/// How long the canvas takes to show an edited template, from the last
/// keystroke: the editor's pause, then the parse, compile, shader build and
/// a 1280×800 render (median of 5 edits, each a new shader). Printed for the
/// CI summary; with `FF_PREVIEW_WARN_MS` set (the macOS runner), a slower
/// median is reported as a GitHub warning, since that runner's GPU is
/// shared and its timings are no gate.
#[test]
fn preview_time_after_typing() {
    const PAUSE_MS: f64 = 300.0;
    let Ok(mut renderer) = HeadlessRenderer::new(BackendChoice::Auto) else {
        eprintln!("skipping preview timing: no GPU");
        return;
    };
    let warn_ms: Option<f64> = std::env::var("FF_PREVIEW_WARN_MS")
        .ok()
        .and_then(|v| v.parse().ok());
    println!("| Template | Median compile + render (ms) | From last keystroke (ms) |");
    println!("| --- | --- | --- |");
    for t in TEMPLATES {
        let mut times = Vec::new();
        for k in 0..5 {
            // A new statement each time, so each edit builds a new shader.
            let text = t.text.replacen(":\n", &format!(", edit{k} = {k}:\n"), 1);
            let start = std::time::Instant::now();
            let mut req = template_request(&text);
            req.width = 1280;
            req.height = 800;
            renderer.render(&req).expect("renders");
            times.push(start.elapsed().as_secs_f64() * 1e3);
        }
        times.sort_by(f64::total_cmp);
        let median = times[2];
        let total = PAUSE_MS + median;
        println!("| {} | {median:.0} | {total:.0} |", t.title);
        if let Some(limit) = warn_ms {
            if total > limit {
                println!(
                    "::warning::{}: the preview took {total:.0} ms after the last keystroke \
                     (target {limit:.0} ms) on {}",
                    t.title,
                    renderer.adapter_summary()
                );
            }
        }
    }
}
