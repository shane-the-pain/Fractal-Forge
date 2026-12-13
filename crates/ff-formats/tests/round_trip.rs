// SPDX-License-Identifier: GPL-3.0-or-later

//! M3 acceptance: load, save and load again gives an identical parameter set
//! for every entry of the test `.par` corpus.
//!
//! The corpus is the repository's own fixtures plus, when `FF_PAR_CORPUS`
//! names a folder, every `.par` file in it (CI points it at the `.par` files
//! of Ubuntu's xfractint package, which are not ours to commit). With
//! `FF_REQUIRE_CORPUS=1` a missing folder fails the test. Formula files named
//! by entries are looked up in `FF_FRM_CORPUS` and next to the `.par` file.
//!
//! Three levels are checked for each file:
//! 1. Text: writing the file and reading it back gives the same entries,
//!    comments, arguments and embedded definitions.
//! 2. Settings: writing an entry's settings and reading them back gives the
//!    same settings (kept arguments included).
//! 3. Images: for entries Fractal Forge can render, saving the loaded image
//!    unchanged and loading the result gives the same image settings.

use std::path::{Path, PathBuf};

use ff_formats::save::SaveState;
use ff_formats::{disk, resolve, ParEntry, ParFile, ParView};
use ff_formula::FrmFile;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../ff-cli/tests/fixtures")
}

fn par_files() -> Vec<PathBuf> {
    let mut dirs = vec![fixtures()];
    match std::env::var_os("FF_PAR_CORPUS") {
        Some(d) => dirs.push(PathBuf::from(d)),
        None => assert!(
            std::env::var("FF_REQUIRE_CORPUS").as_deref() != Ok("1"),
            "FF_REQUIRE_CORPUS=1 but FF_PAR_CORPUS is not set"
        ),
    }
    let mut files = Vec::new();
    for dir in dirs {
        let mut found: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("par")))
            .collect();
        found.sort();
        files.extend(found);
    }
    files
}

fn definitions(f: &ParFile) -> Vec<(ff_formats::EmbeddedKind, &str, &str)> {
    f.embedded
        .iter()
        .map(|e| (e.kind, e.name.as_str(), e.text.as_str()))
        .collect()
}

fn same_args(a: &ParEntry, b: &ParEntry) -> bool {
    a.args.len() == b.args.len()
        && a.args
            .iter()
            .zip(&b.args)
            .all(|(x, y)| x.key == y.key && x.value == y.value)
}

/// Level 3: the settings of the image an entry shows.
fn image_state(view: &ParView, par: &ParFile, dirs: &[PathBuf]) -> Option<SaveState> {
    let mut open = |name: &str| -> Result<FrmFile, String> {
        let path = disk::find_file(name, dirs).ok_or_else(|| format!("no {name}"))?;
        let text = disk::read_text(&path).map_err(|e| e.to_string())?;
        Ok(FrmFile::parse(Some(name), &text))
    };
    resolve(view, &par.formulas, &mut open)
        .ok()
        .map(|r| SaveState::from_resolved(&r))
}

#[test]
fn par_files_round_trip() {
    let files = par_files();
    let mut frm_dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::var_os("FF_FRM_CORPUS") {
        frm_dirs.push(PathBuf::from(d));
    }
    let (mut entries, mut embedded, mut images) = (0, 0, 0);
    let mut failures = Vec::new();
    for path in &files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = disk::read_text(path).unwrap();
        let f1 = ParFile::parse(Some(&name), &text);
        let mut dirs = vec![path.parent().unwrap().to_path_buf()];
        dirs.extend(frm_dirs.iter().cloned());

        // 1. The whole file, as text.
        let f2 = ParFile::parse(Some(&name), &f1.to_text());
        if f1.entries.len() != f2.entries.len() || definitions(&f1) != definitions(&f2) {
            failures.push(format!(
                "{name}: {} entries and {} definitions became {} and {}",
                f1.entries.len(),
                f1.embedded.len(),
                f2.entries.len(),
                f2.embedded.len()
            ));
            continue;
        }
        embedded += f1.embedded.len();
        for (e1, e2) in f1.entries.iter().zip(&f2.entries) {
            entries += 1;
            if e1.name != e2.name || e1.comments != e2.comments || !same_args(e1, e2) {
                failures.push(format!(
                    "{name}/{}: text changed:\n{}",
                    e1.name,
                    e1.to_text()
                ));
                continue;
            }

            // 2. The entry's settings.
            let v1 = e1.view();
            let written = ParEntry {
                name: e1.name.clone(),
                pos: e1.pos,
                comments: e1.comments.clone(),
                args: v1.to_args(),
            };
            let back = ParFile::parse(None, &written.to_text());
            let v2 = back.entries[0].view();
            if v1.normalized() != v2.normalized() {
                failures.push(format!(
                    "{name}/{}: settings changed\n  before {:?}\n  after  {:?}",
                    e1.name,
                    v1.normalized(),
                    v2.normalized()
                ));
                continue;
            }

            // 3. The image, saved unchanged through the app's save path.
            let Some(then) = image_state(&v1, &f1, &dirs) else {
                continue;
            };
            images += 1;
            let saved = v1.updated(&then, &then);
            let text = ff_formats::save::entry_for(&e1.name, &e1.comments, &saved).to_text();
            let back = ParFile::parse(None, &text);
            let v3 = back.entries[0].view();
            let mut expected = v1.normalized();
            expected.reset = saved.reset.clone();
            if v3.normalized() != expected {
                failures.push(format!(
                    "{name}/{}: saved settings differ:\n{text}",
                    e1.name
                ));
                continue;
            }
            match image_state(&v3, &f1, &dirs) {
                Some(again) if again == then => {}
                other => failures.push(format!(
                    "{name}/{}: image changed\n  before {then:?}\n  after  {other:?}",
                    e1.name
                )),
            }
        }
    }
    println!(
        "{} .par files: {entries} entries and {embedded} embedded definitions round-trip, \
         {images} of the entries also as rendered images; {} failures",
        files.len(),
        failures.len()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    assert!(entries > 0);
}

#[test]
fn fixture_details_survive() {
    let text = std::fs::read_to_string(fixtures().join("m3.par")).unwrap();
    let f = ParFile::parse(Some("m3.par"), &text);
    assert_eq!(f.entries.len(), 5);
    assert_eq!(f.embedded.len(), 3);
    let out = f.to_text();
    // Long values are split with `\` and keep their exact digits.
    assert!(out.contains("center-mag=+0.00290330359295909/-0.10000000000000000001/1.75"));
    assert!(out
        .lines()
        .all(|l| l.chars().count() <= ff_formats::par::LINE_WIDTH));
    let r = f.find("RotatedJulia").unwrap();
    let v = r.view();
    let resolved = ff_formats::resolve(&v, &f.formulas, &mut |n| Err(n.to_string())).unwrap();
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    assert_eq!(v.kept.len(), 4, "{:?}", v.kept);
    assert_eq!(v.fractal_type.as_deref(), Some("julia"));
    let args = v.to_args();
    assert_eq!(args[1].value, "julia*");
    // Bad values are dropped on save; unknown keys stay.
    let l = f.find("Leftovers").unwrap().view();
    assert_eq!(l.warnings.len(), 3);
    let keys: Vec<String> = l.to_args().into_iter().map(|a| a.key).collect();
    assert_eq!(
        keys,
        [
            "type",
            "potential",
            "logmap",
            "biomorph",
            "symmetry",
            "distest"
        ]
    );
    // Arguments without a value stay that way.
    let n = f.find("NoValues").unwrap();
    let text = n.to_text();
    assert!(text.contains("symmetry float"), "{text}");
    assert!(ParFile::parse(None, &text).entries[0]
        .get("float")
        .is_some());
}
