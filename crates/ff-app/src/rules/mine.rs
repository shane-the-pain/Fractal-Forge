// SPDX-License-Identifier: GPL-3.0-or-later

//! My rules: the folder `rules/` in the settings folder, where the Rules
//! panel saves. One plain `.l` or `.ifs` file per rule, named after it, so
//! the files open in Fractint and Iterated Dynamics too. The panel never
//! writes anywhere else: a rule from another file is copied in first.

use std::path::{Path, PathBuf};

/// The folder's name inside the settings folder.
pub const FOLDER: &str = "rules";

/// Where My rules lives, if the OS tells us a settings folder.
pub fn dir() -> Option<PathBuf> {
    crate::settings::config_dir().map(|d| d.join(FOLDER))
}

/// Whether `path` names an `.l` or `.ifs` file.
pub fn is_rule_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("l") || e.eq_ignore_ascii_case("ifs"))
}

/// The `.l` and `.ifs` files in `dir`, by name.
pub fn files(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = read
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_rule_file(p))
        .collect();
    files.sort_by_key(|p| p.file_name().map(|n| n.to_ascii_lowercase()));
    files
}

/// Whether `path` is a file in `dir` (where the panel may write).
pub fn inside(dir: &Path, path: &Path) -> bool {
    path.parent() == Some(dir)
}

/// Every rule name in My rules (any kind), leaving out the file `except`.
pub fn names(dir: &Path, except: Option<&Path>) -> Vec<String> {
    let mut out = Vec::new();
    for path in files(dir) {
        if Some(path.as_path()) == except {
            continue;
        }
        let Ok(text) = ff_formats::disk::read_text(&path) else {
            continue;
        };
        out.extend(
            ff_formula::source::scan_entries(&text)
                .into_iter()
                .map(|e| e.name),
        );
    }
    out
}

/// `base` made into a rule name (letters, digits, `_` and `-`) that no
/// name in `taken` uses, any case: `Fern`, `Fern2`, ...
pub fn unique_name(base: &str, taken: &[String]) -> String {
    let mut clean: String = base
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(30)
        .collect();
    if clean.is_empty() {
        clean = "MyRule".into();
    }
    let used = |n: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(n));
    if !used(&clean) {
        return clean;
    }
    (2..)
        .map(|k| format!("{clean}{k}"))
        .find(|n| !used(n))
        .unwrap_or(clean)
}

/// A path in `dir` for a new file named after rule `name`, not used yet.
pub fn new_file(dir: &Path, name: &str, ext: &str) -> PathBuf {
    let stem: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let stem = if stem.is_empty() { "rule".into() } else { stem };
    let mut path = dir.join(format!("{stem}.{ext}"));
    let mut k = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{k}.{ext}"));
        k += 1;
    }
    path
}

/// Writes `text` to `path`, which must be in `dir`.
pub fn write(dir: &Path, path: &Path, text: &str) -> Result<(), String> {
    if !inside(dir, path) {
        return Err(format!(
            "{} is not in My rules; rules are only saved there",
            path.display()
        ));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut text = text.to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}
