// SPDX-License-Identifier: GPL-3.0-or-later

//! Files the user opened (dropped on the window or named on the command line)
//! and the Library panel that lists them next to the built-in types.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, RichText};
use ff_formats::{disk, resolve, ParFile};
use ff_formula::builtins::{BuiltinType, Group, BUILTIN_TYPES};
use ff_formula::{FormulaError, FrmFile};

use crate::document::{Document, Source};

/// A file's parsed contents.
#[derive(Debug)]
pub enum FileContent {
    /// Formulas.
    Frm(FrmFile),
    /// Saved images, with any embedded formulas.
    Par(ParFile),
}

/// An opened file.
#[derive(Debug)]
pub struct LoadedFile {
    /// Where it is.
    pub path: PathBuf,
    /// Its file name, for display.
    pub name: String,
    /// What is in it.
    pub content: FileContent,
}

/// Reads a `.frm` or `.par` file. Other extensions are read as `.par` when
/// they have entries with `type=`, else as formulas.
pub fn load(path: &Path) -> Result<LoadedFile, String> {
    let text = disk::read_text(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let content = match ext.as_str() {
        "frm" => FileContent::Frm(FrmFile::parse(Some(&name), &text)),
        "par" => FileContent::Par(ParFile::parse(Some(&name), &text)),
        _ => {
            let par = ParFile::parse(Some(&name), &text);
            if par.entries.iter().any(|e| e.get("type").is_some()) {
                FileContent::Par(par)
            } else {
                FileContent::Frm(FrmFile::parse(Some(&name), &text))
            }
        }
    };
    let count = match &content {
        FileContent::Frm(f) => f.entries.len(),
        FileContent::Par(p) => p.entries.len() + p.formulas.entries.len(),
    };
    if count == 0 {
        return Err(format!("{name}: no entries found"));
    }
    Ok(LoadedFile {
        path: path.to_path_buf(),
        name,
        content,
    })
}

/// Something to show in the inspector after an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// A formula did not compile: the error and the offending line.
    FormulaError {
        /// The error, with file, entry, line and column.
        text: String,
        /// The line it points at.
        line: String,
        /// The column it points at, from 1.
        col: u32,
    },
    /// Anything else that went wrong.
    Error(String),
    /// Something the user should know.
    Info(String),
}

impl Message {
    fn formula(e: &FormulaError, source: &str) -> Message {
        let line = source
            .lines()
            .nth(e.pos.line.saturating_sub(1) as usize)
            .unwrap_or("")
            .to_string();
        Message::FormulaError {
            text: e.to_string(),
            line,
            col: e.pos.col,
        }
    }
}

/// What the user picked in the Library.
#[derive(Clone, Copy, Debug)]
enum Pick {
    Builtin(&'static BuiltinType),
    Formula(usize, usize),
    Embedded(usize, usize),
    ParEntry(usize, usize),
}

/// Opened files and what was last picked.
#[derive(Debug, Default)]
pub struct Library {
    /// Opened files, newest last.
    pub files: Vec<LoadedFile>,
    /// The latest message for the inspector.
    pub message: Option<Message>,
}

impl Library {
    /// Opens `path`, replacing an already open copy. Returns the file's index.
    pub fn open(&mut self, path: &Path) -> Option<usize> {
        match load(path) {
            Ok(file) => {
                self.files.retain(|f| f.path != file.path);
                self.files.push(file);
                self.message = None;
                Some(self.files.len() - 1)
            }
            Err(e) => {
                self.message = Some(Message::Error(e));
                None
            }
        }
    }

    /// Opens `path` and, if `entry` is given, applies that entry to `doc`.
    pub fn open_and_apply(&mut self, path: &Path, entry: Option<&str>, doc: &mut Document) {
        let Some(i) = self.open(path) else { return };
        let Some(entry) = entry else { return };
        let pick = match &self.files[i].content {
            FileContent::Frm(f) => f
                .entries
                .iter()
                .position(|e| e.name.eq_ignore_ascii_case(entry))
                .map(|j| Pick::Formula(i, j)),
            FileContent::Par(p) => p
                .entries
                .iter()
                .position(|e| e.name.eq_ignore_ascii_case(entry))
                .map(|j| Pick::ParEntry(i, j))
                .or_else(|| {
                    p.formulas
                        .entries
                        .iter()
                        .position(|e| e.name.eq_ignore_ascii_case(entry))
                        .map(|j| Pick::Embedded(i, j))
                }),
        };
        match pick {
            Some(pick) => self.apply(pick, doc),
            None => {
                self.message = Some(Message::Error(format!(
                    "{} has no entry `{entry}`",
                    self.files[i].name
                )))
            }
        }
    }

    fn apply(&mut self, pick: Pick, doc: &mut Document) {
        self.message = None;
        match pick {
            Pick::Builtin(t) => doc.set_builtin(t),
            Pick::Formula(i, j) | Pick::Embedded(i, j) => {
                let file = &self.files[i];
                let (frm, text) = match &file.content {
                    FileContent::Frm(f) => (f, f.text.as_str()),
                    FileContent::Par(p) => (&p.formulas, p.formulas.text.as_str()),
                };
                let entry = &frm.entries[j];
                match frm.compile(entry) {
                    Ok(program) => doc.set_formula(Arc::new(program), file.name.clone()),
                    Err(e) => self.message = Some(Message::formula(&e, text)),
                }
            }
            Pick::ParEntry(i, j) => {
                let file = &self.files[i];
                let FileContent::Par(par) = &file.content else {
                    return;
                };
                let view = par.entries[j].view();
                let mut notes: Vec<String> = view.warnings.iter().map(|w| w.to_string()).collect();
                // Formula files: ones already open first, then the folders of
                // the .par file and of the open formula files.
                let mut dirs: Vec<PathBuf> = Vec::new();
                if let Some(d) = file.path.parent() {
                    dirs.push(d.to_path_buf());
                }
                for f in &self.files {
                    if let Some(d) = f.path.parent() {
                        if !dirs.iter().any(|x| x == d) {
                            dirs.push(d.to_path_buf());
                        }
                    }
                }
                let open_files = &self.files;
                let mut open = |name: &str| -> Result<FrmFile, String> {
                    let bare = name.rsplit(['/', '\\']).next().unwrap_or(name);
                    if let Some(f) = open_files
                        .iter()
                        .find(|f| f.name.eq_ignore_ascii_case(bare))
                    {
                        if let FileContent::Frm(frm) = &f.content {
                            return Ok(frm.clone());
                        }
                    }
                    let path = disk::find_file(name, &dirs).ok_or_else(|| {
                        format!("formula file `{name}` not found; drop it on the window too")
                    })?;
                    let text =
                        disk::read_text(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                    Ok(FrmFile::parse(file_name.as_deref(), &text))
                };
                match resolve(&view, &par.formulas, &mut open) {
                    Ok(mut r) => {
                        if let Some(name) = r.coloring.map_name.clone() {
                            match disk::load_map(&name, &dirs) {
                                Ok((colors, warnings)) => {
                                    r.coloring.palette = Some(colors);
                                    notes.extend(warnings);
                                }
                                Err(e) => notes.push(e),
                            }
                        }
                        doc.apply_resolved(&r);
                        notes.extend(r.warnings);
                        if !r.location.is_plain() {
                            notes.push(
                                "this view is stretched, rotated or skewed; the canvas shows it unrotated for now"
                                    .into(),
                            );
                        }
                        if !notes.is_empty() {
                            self.message = Some(Message::Info(notes.join("\n")));
                        }
                    }
                    Err(ff_formats::ResolveError::Formula(e)) => {
                        let text = match &e.file {
                            Some(f) if !f.eq_ignore_ascii_case(&file.name) => {
                                open(f).map(|f| f.text).unwrap_or_default()
                            }
                            _ => par.formulas.text.clone(),
                        };
                        self.message = Some(Message::formula(&e, &text));
                    }
                    Err(e) => self.message = Some(Message::Error(e.to_string())),
                }
            }
        }
    }

    /// The Library panel.
    pub fn ui(&mut self, ui: &mut egui::Ui, doc: &mut Document) {
        let mut pick = None;
        ui.add_space(4.0);
        let current = match &doc.source {
            Source::Builtin(t) => Some(t.name),
            Source::Formula { .. } => None,
        };
        // Opened files come first once there are any: they are what the user
        // came for.
        let files_first = !self.files.is_empty();
        if files_first {
            self.files_ui(ui, &mut pick);
        }
        for (group, title) in [
            (Group::Classic, "Classic types"),
            (Group::Functions, "Function types"),
            (Group::Newton, "Newton types"),
        ] {
            egui::CollapsingHeader::new(title)
                .default_open(group == Group::Classic && !files_first)
                .show(ui, |ui| {
                    for t in BUILTIN_TYPES.iter().filter(|t| t.group == group) {
                        if ui
                            .selectable_label(current == Some(t.name), t.name)
                            .on_hover_text(t.title)
                            .clicked()
                        {
                            pick = Some(Pick::Builtin(t));
                        }
                    }
                });
        }
        if self.files.is_empty() {
            self.files_ui(ui, &mut pick);
        }
        egui::CollapsingHeader::new("L-systems, IFS, attractors")
            .default_open(false)
            .show(ui, |ui| {
                ui.label(RichText::new("Arrive in M6").weak().italics());
            });
        if let Some(pick) = pick {
            self.apply(pick, doc);
        }
    }

    /// The opened files and their entries.
    fn files_ui(&self, ui: &mut egui::Ui, pick: &mut Option<Pick>) {
        egui::CollapsingHeader::new("Opened files")
            .default_open(true)
            .show(ui, |ui| {
                if self.files.is_empty() {
                    ui.label(
                        RichText::new("Drop .frm or .par files on the window to open them.")
                            .weak()
                            .italics(),
                    );
                }
                for (i, file) in self.files.iter().enumerate() {
                    egui::CollapsingHeader::new(&file.name)
                        .id_salt(("file", i))
                        .default_open(true)
                        .show(ui, |ui| match &file.content {
                            FileContent::Frm(f) => {
                                for (j, e) in f.entries.iter().enumerate() {
                                    if ui.selectable_label(false, &e.name).clicked() {
                                        *pick = Some(Pick::Formula(i, j));
                                    }
                                }
                            }
                            FileContent::Par(p) => {
                                for (j, e) in p.entries.iter().enumerate() {
                                    let hover = e.comments.first().cloned().unwrap_or_default();
                                    let r = ui.selectable_label(false, &e.name);
                                    let r = if hover.is_empty() {
                                        r
                                    } else {
                                        r.on_hover_text(hover)
                                    };
                                    if r.clicked() {
                                        *pick = Some(Pick::ParEntry(i, j));
                                    }
                                }
                                for (j, e) in p.formulas.entries.iter().enumerate() {
                                    if ui
                                        .selectable_label(false, format!("frm:{}", e.name))
                                        .clicked()
                                    {
                                        *pick = Some(Pick::Embedded(i, j));
                                    }
                                }
                            }
                        });
                }
            });
    }

    /// Shows the latest message, if any; returns false once dismissed.
    pub fn message_ui(&mut self, ui: &mut egui::Ui) {
        let Some(message) = &self.message else { return };
        let mut dismiss = false;
        let (fill, title) = match message {
            Message::Info(_) => (
                egui::Color32::from_rgba_unmultiplied(80, 140, 220, 40),
                "Note",
            ),
            _ => (
                egui::Color32::from_rgba_unmultiplied(220, 80, 60, 50),
                "Error",
            ),
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(4.0)
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("✕").on_hover_text("Dismiss").clicked() {
                            dismiss = true;
                        }
                    });
                });
                match message {
                    Message::FormulaError { text, line, col } => {
                        ui.label(text);
                        let caret = format!("{}^", " ".repeat(col.saturating_sub(1) as usize));
                        ui.label(RichText::new(format!("{line}\n{caret}")).monospace());
                    }
                    Message::Error(text) | Message::Info(text) => {
                        ui.label(text);
                    }
                }
            });
        if dismiss {
            self.message = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ff-app-lib-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn par_entries_find_formula_files_next_to_them() {
        let frm = temp("mine.frm", "Good { z = pixel: z = z * z + p1, |z| <= 4 }\nBad { z = pixel: z = z +* 2, |z| < 4 }\n");
        let par = temp(
            "views.par",
            "View { type=formula formulafile=mine.frm formulaname=Good params=0.3/0.5 maxiter=77 }\n\
             Broken { type=formula formulafile=mine.frm formulaname=Bad }\n",
        );
        let mut lib = Library::default();
        let mut doc = Document::default();
        lib.open_and_apply(&par, Some("view"), &mut doc);
        assert_eq!(lib.message, None);
        assert_eq!(doc.title(), "Good (mine.frm)");
        assert_eq!(doc.max_iter(), 77);
        lib.open_and_apply(&par, Some("broken"), &mut doc);
        match &lib.message {
            Some(Message::FormulaError { line, col, .. }) => {
                assert!(line.contains("z +* 2"), "{line}");
                assert_eq!(*col, 25);
            }
            other => panic!("{other:?}"),
        }
        lib.open_and_apply(&frm, Some("bad"), &mut doc);
        assert!(matches!(lib.message, Some(Message::FormulaError { .. })));
        assert_eq!(lib.files.len(), 2);
        std::fs::remove_dir_all(frm.parent().unwrap()).unwrap();
    }
}
