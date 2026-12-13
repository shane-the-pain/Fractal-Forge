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
    Ok(decode_text(std::fs::read(path)?))
}

/// UTF-8 text, or Latin-1 when the bytes are not UTF-8.
pub fn decode_text(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|&b| char::from(b)).collect(),
    }
}

/// The 256 colors of a palette.
pub type Colors = Vec<[u8; 3]>;

/// Reads a `.par` file, or the parameters inside a PNG image saved by
/// Fractal Forge (with the palette stored next to them, if any).
pub fn read_par(path: &Path) -> Result<(ParFile, Option<Colors>), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let (text, map) = if crate::png_meta::is_png(&bytes) {
        let text = crate::png_meta::png_par_text(&bytes)
            .ok_or_else(|| format!("{} has no Fractal Forge parameters", path.display()))?;
        (text, crate::png_meta::png_map(&bytes))
    } else {
        (decode_text(bytes), None)
    };
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    Ok((ParFile::parse(file_name.as_deref(), &text), map))
}

/// An entry loaded from a file: what to render, and the entry as written.
#[derive(Clone, Debug)]
pub struct LoadedEntry {
    /// Ready to render.
    pub resolved: Resolved,
    /// The entry itself, for saving it back.
    pub entry: crate::ParEntry,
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
    load_entry(path, Some(entry), formula_dirs).map(|l| l.resolved)
}

/// Loads entry `entry` (or the first entry) of the `.par` file or PNG image
/// at `path`. Formula and map files are looked up in the file's directory,
/// then in `formula_dirs`.
pub fn load_entry(
    path: &Path,
    entry: Option<&str>,
    formula_dirs: &[PathBuf],
) -> Result<LoadedEntry, String> {
    let (par, stored_map) = read_par(path)?;
    let found = match entry {
        Some(name) => par.find(name),
        None => par.entries.first(),
    };
    let Some(e) = found else {
        let names: Vec<&str> = par.entries.iter().map(|e| e.name.as_str()).collect();
        return Err(format!(
            "{} has no entry `{}`; it has: {}",
            path.display(),
            entry.unwrap_or_default(),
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
    let mut open_text = |name: &str| -> Result<(String, String), String> {
        let found = find_file(name, &dirs).ok_or_else(|| {
            format!("`{name}` not found (looked next to the .par file and in the formula folders)")
        })?;
        let text = read_text(&found).map_err(|e| format!("reading {}: {e}", found.display()))?;
        let file_name = found
            .file_name()
            .map_or_else(|| name.to_string(), |n| n.to_string_lossy().into_owned());
        Ok((file_name, text))
    };
    let resolved = match crate::resolve_drawn(&view, &par.embedded, &mut open_text) {
        Some(r) => r,
        None => resolve(&view, &par.formulas, &mut open),
    };
    let mut resolved = resolved.map_err(|e| e.to_string())?;
    warnings.append(&mut resolved.warnings);
    if let Some(name) = resolved.coloring.map_name.clone() {
        match stored_map {
            // A PNG keeps the palette of the map it names.
            Some(colors) => resolved.coloring.palette = Some(colors),
            None => match load_map(&name, &dirs) {
                Ok((colors, mut w)) => {
                    resolved.coloring.palette = Some(colors);
                    warnings.append(&mut w);
                }
                Err(e) => warnings.push(e),
            },
        }
    }
    resolved.warnings = warnings;
    Ok(LoadedEntry {
        resolved,
        entry: e.clone(),
    })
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

/// Reads entry `entry` (or the first one) of the `.l` or `.ifs` file at
/// `path`: the fractal with its default parameters, and the file's warnings
/// about that entry.
pub fn load_drawn(
    path: &Path,
    entry: Option<&str>,
) -> Result<(crate::DrawnFractal, Vec<String>), String> {
    use std::sync::Arc;

    use ff_core::drawn::Drawn;

    let kind = FileKind::of(path);
    let text = read_text(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let file = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let pick = |names: Vec<String>| -> Result<String, String> {
        match entry {
            Some(want) => names
                .iter()
                .find(|n| n.eq_ignore_ascii_case(want))
                .cloned()
                .ok_or_else(|| {
                    format!(
                        "{} has no entry `{want}`; it has: {}",
                        path.display(),
                        if names.is_empty() {
                            "none".to_string()
                        } else {
                            names.join(", ")
                        }
                    )
                }),
            None => names
                .first()
                .cloned()
                .ok_or_else(|| format!("{} has no entries", path.display())),
        }
    };
    let (drawn, warnings) = match kind {
        Some(FileKind::LSystem) => {
            let name = pick(entry_names(FileKind::LSystem, &text))?;
            let e = crate::lsys::find(&text, &name)
                .ok_or_else(|| format!("{}: no entry `{name}`", path.display()))?;
            let system = e.system.map_err(|err| format!("{name}: {err}"))?;
            (
                Drawn::LSystem {
                    system: Arc::new(system),
                    file,
                },
                e.warnings,
            )
        }
        Some(FileKind::Ifs) => {
            let name = pick(entry_names(FileKind::Ifs, &text))?;
            let e = crate::ifs::find(&text, &name)
                .ok_or_else(|| format!("{}: no entry `{name}`", path.display()))?;
            let system = e.system.map_err(|err| format!("{name}: {err}"))?;
            (
                Drawn::Ifs {
                    system: Arc::new(system),
                    file,
                },
                e.warnings,
            )
        }
        _ => return Err(format!("{} is not a .l or .ifs file", path.display())),
    };
    let params = drawn.default_params();
    Ok((crate::DrawnFractal { drawn, params }, warnings))
}

/// The kinds of file the library lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FileKind {
    /// `.par`: saved images, with embedded definitions.
    Par,
    /// `.frm`: formulas.
    Frm,
    /// `.map`: palettes.
    Map,
    /// `.l`: L-systems.
    LSystem,
    /// `.ifs`: iterated function systems.
    Ifs,
}

impl FileKind {
    /// The kind of `path`, from its extension (any case).
    pub fn of(path: &Path) -> Option<FileKind> {
        let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
        Some(match ext.as_str() {
            "par" => FileKind::Par,
            "frm" => FileKind::Frm,
            "map" => FileKind::Map,
            "l" => FileKind::LSystem,
            "ifs" => FileKind::Ifs,
            _ => return None,
        })
    }
}

/// A classic file found by [`index_folder`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedFile {
    /// Where it is.
    pub path: PathBuf,
    /// Its path below the indexed folder, for display.
    pub relative: String,
    /// What it holds.
    pub kind: FileKind,
    /// Its entry names in file order; embedded definitions keep their
    /// `frm:`, `lsys:` or `ifs:` prefix. Empty for `.map` files.
    pub entries: Vec<String>,
}

/// Most files [`index_folder`] lists, so a mistaken pick (a whole disk) stays quick.
pub const INDEX_LIMIT: usize = 20_000;

/// Lists the entries of a classic file's text.
pub fn entry_names(kind: FileKind, text: &str) -> Vec<String> {
    match kind {
        FileKind::Map => Vec::new(),
        FileKind::Par => {
            let par = ParFile::parse(None, text);
            par.entries
                .iter()
                .map(|e| e.name.clone())
                .chain(par.embedded.iter().map(|e| e.to_text_name()))
                .collect()
        }
        _ => ff_formula::source::scan_entries(text)
            .into_iter()
            .map(|e| e.name)
            .collect(),
    }
}

/// Finds every `.par`, `.frm`, `.map`, `.l` and `.ifs` file under `root`,
/// sub-folders included (hidden folders and symbolic links are skipped), and
/// lists the entries of each. Sorted by path; at most [`INDEX_LIMIT`] files.
pub fn index_folder(root: &Path) -> Vec<IndexedFile> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            let path = entry.path();
            let hidden = entry.file_name().to_string_lossy().starts_with('.');
            if ft.is_dir() && !hidden {
                stack.push(path);
            } else if ft.is_file() {
                if let Some(kind) = FileKind::of(&path) {
                    let entries = read_text(&path)
                        .map(|t| entry_names(kind, &t))
                        .unwrap_or_default();
                    let relative = path
                        .strip_prefix(root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.push(IndexedFile {
                        path,
                        relative,
                        kind,
                        entries,
                    });
                    if out.len() >= INDEX_LIMIT {
                        stack.clear();
                        break;
                    }
                }
            }
        }
    }
    out.sort_by_key(|f| f.relative.to_lowercase());
    out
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
