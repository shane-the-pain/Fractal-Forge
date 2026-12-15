// SPDX-License-Identifier: GPL-3.0-or-later

//! My formulas: the folder `formulas/` in the settings folder, where the
//! formula editor saves. Files are plain `.frm`, one formula each when the
//! editor makes them, so they open in Fractint and Iterated Dynamics too.
//! The editor never writes anywhere else: a formula from another file is
//! copied in first.

use std::path::{Path, PathBuf};

use ff_formula::{FrmFile, FRACTINT_NAME_LEN};

use super::model::Buffer;

/// The folder's name inside the settings folder.
pub const FOLDER: &str = "formulas";

/// Where My formulas lives, if the OS tells us a settings folder.
pub fn dir() -> Option<PathBuf> {
    crate::settings::config_dir().map(|d| d.join(FOLDER))
}

/// The `.frm` files in `dir`, by name.
pub fn files(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = read
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("frm")))
        .collect();
    files.sort_by_key(|p| p.file_name().map(|n| n.to_ascii_lowercase()));
    files
}

/// Every formula name in My formulas, with its file name, leaving out
/// the file `except` (the one being edited).
pub fn names(dir: &Path, except: Option<&Path>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for path in files(dir) {
        if Some(path.as_path()) == except {
            continue;
        }
        let Ok(text) = ff_formats::disk::read_text(&path) else {
            continue;
        };
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        for e in FrmFile::parse(None, &text).entries {
            out.push((e.name, file_name.clone()));
        }
    }
    out
}

/// `base` made into a formula name (letters, digits and `_`, at most
/// Fractint's 18 characters) that no name in `taken` uses, comparing as
/// Fractint does: the first 18 characters, any case.
pub fn unique_name(base: &str, taken: &[String]) -> String {
    let mut clean: String = base
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(FRACTINT_NAME_LEN)
        .collect();
    if clean.is_empty() || clean.starts_with(|c: char| c.is_ascii_digit()) {
        clean.insert(0, 'F');
        clean.truncate(FRACTINT_NAME_LEN);
    }
    let used = |n: &str| {
        taken.iter().any(|t| {
            t.chars()
                .take(FRACTINT_NAME_LEN)
                .collect::<String>()
                .eq_ignore_ascii_case(n)
        })
    };
    if !used(&clean) {
        return clean;
    }
    for k in 2.. {
        let suffix = k.to_string();
        let keep = FRACTINT_NAME_LEN - suffix.len();
        let name = format!("{}{suffix}", clean.chars().take(keep).collect::<String>());
        if !used(&name) {
            return name;
        }
    }
    unreachable!("some number is free")
}

/// A path in `dir` for a new file named after formula `name`, not used yet.
fn new_file(dir: &Path, name: &str) -> PathBuf {
    let stem: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let stem = if stem.is_empty() {
        "formula".into()
    } else {
        stem
    };
    let mut path = dir.join(format!("{stem}.frm"));
    let mut k = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{k}.frm"));
        k += 1;
    }
    path
}

/// Whether `path` is a file in `dir` (where the editor may write).
pub fn inside(dir: &Path, path: &Path) -> bool {
    path.parent() == Some(dir)
}

/// Saves `buffer` in `dir`: in place when it is already a file of My
/// formulas, else as a new file named after its first formula. Returns
/// where it went; the buffer then points there and is no longer changed.
pub fn save(dir: &Path, buffer: &mut Buffer) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = match &buffer.path {
        Some(p) if inside(dir, p) => p.clone(),
        _ => {
            let file = FrmFile::parse(None, &buffer.text);
            let name = file
                .entries
                .first()
                .map_or("formula", |e| e.name.as_str())
                .to_string();
            new_file(dir, &name)
        }
    };
    let mut text = buffer.text.clone();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    buffer.path = Some(path.clone());
    buffer.saved = buffer.text.clone();
    Ok(path)
}

/// Opens a file of My formulas for editing, at formula `entry`.
pub fn open(path: &Path, entry: Option<&str>) -> Result<Buffer, String> {
    let text = ff_formats::disk::read_text(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Buffer {
        saved: text.clone(),
        text,
        path: Some(path.to_path_buf()),
        entry: entry.map(str::to_string),
        keep_view: false,
        notes: Vec::new(),
    })
}
