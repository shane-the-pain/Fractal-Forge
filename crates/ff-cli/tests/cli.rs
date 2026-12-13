// SPDX-License-Identifier: GPL-3.0-or-later

//! Runs the `ff-cli` binary the way a user would (M1 acceptance: "`ff-cli render
//! file.par entry -o out.png` works headless").

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn ff_cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ff-cli"))
        .args(args)
        .env("RUST_LOG", "error")
        .output()
        .expect("ff-cli runs")
}

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

fn text(out: &Output) -> String {
    format!(
        "status {}\nstdout:\n{}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// The image is the size asked for and not a single flat color.
fn check_image(path: &Path, width: u32, height: u32) {
    let img = image::open(path).expect("a PNG").to_rgba8();
    assert_eq!(img.dimensions(), (width, height));
    let first = img.get_pixel(0, 0);
    assert!(
        img.pixels().any(|p| p != first),
        "{} is one flat color",
        path.display()
    );
}

fn gpu_available() -> bool {
    match ff_cli::HeadlessRenderer::new(ff_render::BackendChoice::Auto) {
        Ok(_) => true,
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping GPU part: {e}");
            false
        }
    }
}

#[test]
fn renders_a_par_entry_headless() {
    if !gpu_available() {
        return;
    }
    let out = scratch("tilted.png");
    let run = ff_cli(&[
        "render",
        &fixture("m1.par"),
        "TiltedMandel",
        "--width",
        "160",
        "--height",
        "120",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert!(run.status.success(), "{}", text(&run));
    assert!(text(&run).contains("max_iter 200"), "{}", text(&run));
    check_image(&out, 160, 120);
}

#[test]
fn renders_an_embedded_formula_on_the_cpu() {
    let out = scratch("lumpy-cpu.png");
    let run = ff_cli(&[
        "render",
        &fixture("m1.par"),
        "lumpyjulia",
        "--width",
        "64",
        "--height",
        "48",
        "--cpu",
        "f64",
        "-o",
        out.to_str().unwrap(),
    ]);
    assert!(run.status.success(), "{}", text(&run));
    assert!(text(&run).contains("LumpyJulia (m1.par)"), "{}", text(&run));
    check_image(&out, 64, 48);
}

#[test]
fn a_missing_entry_lists_the_entries() {
    let run = ff_cli(&["render", &fixture("m1.par"), "NoSuchEntry", "--cpu", "f32"]);
    assert!(!run.status.success());
    let t = text(&run);
    assert!(
        t.contains("TiltedMandel") && t.contains("SineLambda"),
        "{t}"
    );
}

#[test]
fn check_frm_reports_lines_and_columns() {
    let frm = scratch("broken.frm");
    std::fs::write(
        &frm,
        "Good { z = pixel: z = z * z + pixel, |z| <= 4 }\n\
         Bad {\n  z = pixel:\n  z = z * * z,\n  |z| <= 4\n}\n",
    )
    .unwrap();
    let run = ff_cli(&["check-frm", "--verbose", frm.to_str().unwrap()]);
    assert!(run.status.success(), "{}", text(&run));
    let t = text(&run);
    assert!(
        t.contains("total: 2 formulas, 1 compiled, 1 with errors"),
        "{t}"
    );
    assert!(t.contains("broken.frm:4:"), "{t}");
}

#[test]
fn lists_types_and_prints_shaders() {
    let run = ff_cli(&["types"]);
    assert!(run.status.success(), "{}", text(&run));
    let t = String::from_utf8_lossy(&run.stdout).into_owned();
    assert!(t.lines().count() >= 50, "{t}");
    assert!(t.contains("newtbasin"), "{t}");

    let run = ff_cli(&["shader", "--type", "julia", "--params", "-0.75/0.1"]);
    assert!(run.status.success(), "{}", text(&run));
    assert!(String::from_utf8_lossy(&run.stdout).contains("@compute"));
}

/// M7a: "`ff-cli demo <file> --check` passes for bundled demos and fails
/// with a located message for a broken fixture".
#[test]
fn demo_check_passes_bundled_demos_and_locates_mistakes() {
    for b in ff_formats::demo::BUNDLED {
        let out = ff_cli(&["demo", b.id, "--check"]);
        assert!(out.status.success(), "{}", text(&out));
        assert!(String::from_utf8_lossy(&out.stdout).contains(": ok"));
    }
    let out = ff_cli(&["demo", &fixture("broken.ffdemo"), "--check"]);
    assert!(!out.status.success(), "{}", text(&out));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("broken.ffdemo:10:"), "{}", text(&out));
    assert!(err.contains("no command `Fly`"), "{}", text(&out));
    assert!(
        err.contains("broken.ffdemo:11:10: unknown anchor `tab:Colours`"),
        "{}",
        text(&out)
    );
    let out = ff_cli(&["demo", &fixture("no-such.ffdemo"), "--check"]);
    assert!(!out.status.success());
}
