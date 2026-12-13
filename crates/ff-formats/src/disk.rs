// SPDX-License-Identifier: GPL-3.0-or-later

//! Loading `.par` entries and `.frm` formulas from disk.
//!
//! Fractint-era files are often Latin-1 and name formula files with DOS paths;
//! both are handled here.

use std::path::{Path, PathBuf};

use ff_formula::FrmFile;

use crate::{resolve, ParFile, Resolved};

/// Reads a text file the way Fractint-era files need: bytes that are not UTF-8
/// are taken as Latin-1, so old files with accented comments still load.
pub fn read_text(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|&b| char::from(b)).collect(),
    })
}

/// Finds `name` (as a `.par` file gives it, possibly with a DOS path) in the
/// search directories: the bare file name is tried in each, ignoring case.
pub fn find_file(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let given = Path::new(name);
    if given.is_absolute() && given.is_file() {
        return Some(given.to_path_buf());
    }
    // `formulafile=c:\fractint\fractint.frm` → `fractint.frm`.
    let bare = name.rsplit(['/', '\\']).next().unwrap_or(name);
    for dir in dirs {
        let direct = dir.join(bare);
        if direct.is_file() {
            return Some(direct);
        }
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(bare)
                    && entry.path().is_file()
                {
                    return Some(entry.path());
                }
            }
        }
    }
    None
}

/// Loads entry `entry` of the `.par` file at `path`. Formula files are looked
/// up in the `.par` file's directory, then in `formula_dirs`.
pub fn load_par_entry(
    path: &Path,
    entry: &str,
    formula_dirs: &[PathBuf],
) -> Result<Resolved, String> {
    let text = read_text(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let par = ParFile::parse(file_name.as_deref(), &text);
    let Some(e) = par.find(entry) else {
        let names: Vec<&str> = par.entries.iter().map(|e| e.name.as_str()).collect();
        return Err(format!(
            "{} has no entry `{entry}`; it has: {}",
            path.display(),
            if names.is_empty() {
                "none".to_string()
            } else {
                names.join(", ")
            }
        ));
    };
    let view = e.view();
    let mut warnings: Vec<String> = view.warnings.iter().map(|w| w.to_string()).collect();
    let mut dirs = Vec::new();
    if let Some(parent) = path.parent() {
        dirs.push(if parent.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            parent.to_path_buf()
        });
    }
    dirs.extend_from_slice(formula_dirs);
    let mut open = |name: &str| -> Result<FrmFile, String> {
        let found = find_file(name, &dirs).ok_or_else(|| {
            format!("formula file `{name}` not found (looked next to the .par file and in the formula folders)")
        })?;
        let text = read_text(&found).map_err(|e| format!("reading {}: {e}", found.display()))?;
        let file_name = found.file_name().map(|n| n.to_string_lossy().into_owned());
        Ok(FrmFile::parse(file_name.as_deref(), &text))
    };
    let mut resolved = resolve(&view, &par.formulas, &mut open).map_err(|e| e.to_string())?;
    warnings.append(&mut resolved.warnings);
    if let Some(name) = resolved.coloring.map_name.clone() {
        match load_map(&name, &dirs) {
            Ok((colors, mut w)) => {
                resolved.coloring.palette = Some(colors);
                warnings.append(&mut w);
            }
            Err(e) => warnings.push(e),
        }
    }
    resolved.warnings = warnings;
    Ok(resolved)
}

/// Finds and reads the `.map` file `name` in `dirs`: 256 colors (short files
/// stretched) and the file's warnings.
pub fn load_map(name: &str, dirs: &[PathBuf]) -> Result<(Vec<[u8; 3]>, Vec<String>), String> {
    let found = find_file(name, dirs).ok_or_else(|| {
        format!("map file `{name}` not found (looked next to the .par file and in the formula folders); using the default colors")
    })?;
    read_map(&found)
}

/// Reads a `.map` file from disk: 256 colors (short files stretched) and
/// warnings naming the file.
pub fn read_map(path: &Path) -> Result<(Vec<[u8; 3]>, Vec<String>), String> {
    let text = read_text(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let map = crate::MapFile::parse(&text);
    let file = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let warnings = map
        .warnings
        .iter()
        .map(|w| format!("{file}: {w}"))
        .collect();
    Ok((map.to_256(crate::MapFill::Stretch), warnings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dos_paths_reduce_to_the_file_name() {
        let dir = std::env::temp_dir().join(format!("ff-formats-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Mine.FRM"), "x { z = pixel: z = z * z, |z| < 4 }").unwrap();
        let found = find_file("c:\\fractint\\mine.frm", std::slice::from_ref(&dir)).expect("found");
        // On a case-insensitive file system (macOS, Windows) the path may keep
        // the case it was asked for; either way it is the same file.
        assert_eq!(found.parent(), Some(dir.as_path()));
        assert!(found.file_name().unwrap().eq_ignore_ascii_case("Mine.FRM"));
        assert!(read_text(&found).unwrap().starts_with("x {"));
        assert!(find_file("other.frm", std::slice::from_ref(&dir)).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn map_files_load_next_to_the_par_file() {
        let dir = std::env::temp_dir().join(format!("ff-formats-map-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Two.MAP"), "0 0 0\n255 0 0\n").unwrap();
        let path = dir.join("m.par");
        std::fs::write(
            &path,
            "A { type=mandel colors=@two.map }\nB { type=mandel colors=@none.map }",
        )
        .unwrap();
        let a = load_par_entry(&path, "A", &[]).unwrap();
        let pal = a.coloring.palette.expect("palette");
        assert_eq!((pal[0], pal[255]), ([0, 0, 0], [255, 0, 0]));
        let b = load_par_entry(&path, "B", &[]).unwrap();
        assert!(b.coloring.palette.is_none());
        assert!(b.warnings.iter().any(|w| w.contains("none.map")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn latin1_files_load() {
        let dir = std::env::temp_dir().join(format!("ff-formats-latin1-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.par");
        std::fs::write(&path, b"Old { ; caf\xe9\n type=julia }").unwrap();
        let r = load_par_entry(&path, "old", &[]).unwrap();
        assert_eq!(r.title, "julia");
        assert!(load_par_entry(&path, "nope", &[])
            .unwrap_err()
            .contains("has: Old"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
