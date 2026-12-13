// SPDX-License-Identifier: GPL-3.0-or-later

//! Parses a corpus of public `.frm` files: every entry must either compile or
//! fail with a located error, and nothing may panic.
//!
//! The corpus is not in the repository (the files belong to their authors).
//! Point `FF_FRM_CORPUS` at a directory of `.frm` files; CI uses the formula
//! files from Debian's `xfractint` package. Without the variable the test is
//! skipped, unless `FF_REQUIRE_CORPUS=1`.

use std::path::{Path, PathBuf};

use ff_formula::FrmFile;

fn frm_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("frm")))
        .collect();
    files.sort();
    files
}

#[test]
fn corpus_parses_with_located_errors() {
    let Some(dir) = std::env::var_os("FF_FRM_CORPUS") else {
        assert!(
            std::env::var("FF_REQUIRE_CORPUS").as_deref() != Ok("1"),
            "FF_REQUIRE_CORPUS=1 but FF_FRM_CORPUS is not set"
        );
        eprintln!("FF_FRM_CORPUS not set; skipping the .frm corpus test");
        return;
    };
    let files = frm_files(Path::new(&dir));
    assert!(
        !files.is_empty(),
        "no .frm files in {}",
        Path::new(&dir).display()
    );
    let (mut entries, mut ok) = (0usize, 0usize);
    let mut failures = Vec::new();
    for path in &files {
        let bytes = std::fs::read(path).unwrap();
        // Old DOS files are not always UTF-8; Fractint read bytes.
        let text: String = bytes.iter().map(|&b| char::from(b)).collect();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let file = FrmFile::parse(Some(&name), &text);
        for entry in &file.entries {
            entries += 1;
            match file.compile(entry) {
                Ok(_) => ok += 1,
                Err(e) => {
                    assert!(e.pos.line >= 1 && e.pos.col >= 1, "{e}");
                    assert_eq!(e.entry.as_deref(), Some(entry.name.as_str()));
                    failures.push(e.to_string());
                }
            }
        }
    }
    eprintln!(
        "{} files, {entries} entries, {ok} compiled, {} failed",
        files.len(),
        failures.len()
    );
    for f in &failures {
        eprintln!("  {f}");
    }
    assert!(
        entries >= 500,
        "the corpus has only {entries} entries; the acceptance test needs 500"
    );
}
