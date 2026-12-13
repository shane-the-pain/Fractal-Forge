// SPDX-License-Identifier: GPL-3.0-or-later

//! Saving: parameters to a `.par` file (as an entry, added or replaced), and
//! images to PNG with their parameters inside.

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText};
use ff_formats::{disk, png_meta, save, ParFile};

use crate::canvas::CanvasRenderer;
use crate::document::Document;
use crate::settings::Settings;

/// The Save parameters window.
#[derive(Debug, Default)]
pub struct SaveDialog {
    open: bool,
    name: String,
    comments: String,
    path: Option<PathBuf>,
}

/// Writes `doc` as entry `name` into the `.par` file at `path` (created if
/// needed), replacing an entry of the same name. The formula the image uses
/// is saved next to it as an `frm:` entry. Returns the entry name written.
pub fn save_par(
    doc: &mut Document,
    path: &Path,
    name: &str,
    comments: &[String],
) -> Result<String, String> {
    let existing = if path.exists() {
        disk::read_text(path).map_err(|e| format!("{}: {e}", path.display()))?
    } else {
        String::new()
    };
    let (entry, definition) = doc.par_entry(name, comments);
    let text = save::save_into(&existing, &entry, definition.as_ref());
    std::fs::write(path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
    // Later saves update the entry as it now is in the file.
    let saved = ParFile::parse(None, &text);
    if let Some(e) = saved.find(&entry.name) {
        doc.loaded_from(e, &e.view(), Some(path.to_path_buf()));
    }
    Ok(entry.name)
}

/// The PNG bytes for the image on the canvas, with its parameters inside.
pub fn image_png(doc: &Document, renderer: &CanvasRenderer) -> Result<Vec<u8>, String> {
    let (w, h, rgba) = renderer
        .read_image()
        .ok_or("the image is not finished yet")?;
    let comments = doc
        .origin
        .as_ref()
        .map(|o| o.comments.clone())
        .unwrap_or_default();
    encode_image(doc, &doc.suggested_name(), &comments, w, h, &rgba)
}

/// A PNG of `rgba` carrying `doc`'s parameters (as entry `name`) and its
/// Fractal Forge coloring.
pub fn encode_image(
    doc: &Document,
    name: &str,
    comments: &[String],
    w: u32,
    h: u32,
    rgba: &[u8],
) -> Result<Vec<u8>, String> {
    let par = doc.par_text(name, comments);
    let mut chunks = png_meta::par_chunks(&par, doc.palette.resized(256).colors());
    chunks.push((png_meta::LOOK_KEYWORD, doc.look_text()));
    let texts: Vec<(&str, &str)> = chunks.iter().map(|(k, t)| (*k, t.as_str())).collect();
    png_meta::encode_png(w, h, rgba, &texts)
}

/// Asks where to save the image and saves it. Returns a message.
pub fn save_image_dialog(
    doc: &Document,
    renderer: Option<&CanvasRenderer>,
    settings: &mut Settings,
) -> Option<String> {
    let Some(renderer) = renderer else {
        return Some("No GPU renderer, so there is no image to save".into());
    };
    let mut dialog = rfd::FileDialog::new()
        .set_title("Save the image as PNG (with its parameters)")
        .add_filter("PNG image", &["png"])
        .set_file_name(format!("{}.png", doc.suggested_name()));
    if let Some(dir) = &settings.last_image_dir {
        dialog = dialog.set_directory(dir);
    }
    let path = dialog.save_file()?;
    let result = image_png(doc, renderer)
        .and_then(|png| std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display())));
    Some(match result {
        Ok(()) => {
            settings.last_image_dir = path.parent().map(Path::to_path_buf);
            let _ = settings.save();
            format!(
                "Saved {}. Open it in Fractal Forge to get this fractal back.",
                file_name(&path)
            )
        }
        Err(e) => format!("Could not save the image: {e}"),
    })
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

impl SaveDialog {
    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens the window for `doc`, suggesting the entry it came from.
    pub fn open_for(&mut self, doc: &Document, settings: &Settings) {
        self.open = true;
        self.name = doc.suggested_name();
        self.comments = doc
            .origin
            .as_ref()
            .map(|o| o.comments.join("\n"))
            .unwrap_or_default();
        self.path = doc
            .origin
            .as_ref()
            .and_then(|o| o.file.clone())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("par")))
            .or_else(|| settings.last_par_file.clone());
    }

    /// The window. Returns a message once something was saved (or failed).
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        doc: &mut Document,
        settings: &mut Settings,
    ) -> Option<String> {
        if !self.open {
            return None;
        }
        let mut open = true;
        let mut message = None;
        let mut close = false;
        egui::Window::new("Save parameters")
            .open(&mut open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .show(ctx, |ui| {
                egui::Grid::new("save-par").num_columns(2).show(ui, |ui| {
                    ui.label("Entry name");
                    ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(300.0));
                    ui.end_row();
                    ui.label("Comments");
                    ui.add(
                        egui::TextEdit::multiline(&mut self.comments)
                            .desired_rows(2)
                            .desired_width(300.0)
                            .hint_text("One comment per line"),
                    );
                    ui.end_row();
                    ui.label("File");
                    ui.horizontal(|ui| {
                        match &self.path {
                            Some(p) => ui
                                .label(RichText::new(file_name(p)).monospace())
                                .on_hover_text(p.display().to_string()),
                            None => ui.label(RichText::new("none chosen").weak().italics()),
                        };
                        if ui.button("Choose…").clicked() {
                            let mut dialog = rfd::FileDialog::new()
                                .set_title("Save parameters to a .par file")
                                .add_filter("Fractint parameter file", &["par"])
                                .set_file_name(
                                    self.path
                                        .as_deref()
                                        .map_or_else(|| "fractal-forge.par".into(), file_name),
                                );
                            if let Some(dir) = self.path.as_deref().and_then(Path::parent) {
                                dialog = dialog.set_directory(dir);
                            }
                            if let Some(p) = dialog.save_file() {
                                self.path = Some(p);
                            }
                        }
                    });
                    ui.end_row();
                });
                let name = ff_formats::par::clean_entry_name(&self.name);
                if name != self.name.trim() {
                    ui.label(
                        RichText::new(format!(
                            "Saved as “{name}”: names cannot hold spaces or ([{{;"
                        ))
                        .weak()
                        .small(),
                    );
                }
                if let Some(p) = &self.path {
                    if p.exists() && crate::library::Library::file_has_entry(p, &name) {
                        ui.label(
                            RichText::new(format!("Replaces the entry “{name}” in this file."))
                                .color(crate::theme::colors::ACCENT2)
                                .small(),
                        );
                    } else if p.exists() {
                        ui.label(RichText::new("Adds the entry to this file.").weak().small());
                    }
                }
                let comments = self.comment_lines();
                egui::CollapsingHeader::new("Preview")
                    .default_open(false)
                    .show(ui, |ui| {
                        let text = doc.par_text(&name, &comments);
                        egui::ScrollArea::vertical()
                            .max_height(220.0)
                            .show(ui, |ui| {
                                ui.label(RichText::new(text).monospace().small());
                            });
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let can_save = self.path.is_some();
                    let save = ui
                        .add_enabled(can_save, egui::Button::new("💾 Save"))
                        .on_disabled_hover_text("Choose a file first");
                    if save.clicked() {
                        if let Some(path) = self.path.clone() {
                            message = Some(match save_par(doc, &path, &name, &comments) {
                                Ok(written) => {
                                    settings.last_par_file = Some(path.clone());
                                    let _ = settings.save();
                                    close = true;
                                    format!("Saved “{written}” to {}", file_name(&path))
                                }
                                Err(e) => format!("Could not save: {e}"),
                            });
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        if !open || close {
            self.open = false;
        }
        message
    }

    fn comment_lines(&self) -> Vec<String> {
        self.comments
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::Complex;

    #[test]
    fn saving_adds_then_replaces_and_reloads_the_same_image() {
        let dir = std::env::temp_dir().join(format!("ff-app-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mine.par");
        std::fs::write(&path, "; my file\nKeep { type=mandel }\n").unwrap();
        let mut doc = Document::default();
        doc.view.center = Complex::new(-0.743_643_887_037_158_7, 0.131_825_904_205_311_97);
        doc.view.mag = 2.5e4;
        doc.colors.inside = ff_core::InsideMode::Bof60;
        let name = save_par(&mut doc, &path, "Spot one", &["first".into()]).unwrap();
        assert_eq!(name, "Spot_one");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.starts_with("; my file\nKeep { type=mandel }\n"),
            "{text}"
        );
        // Loading the saved entry gives the same image.
        let mut lib = crate::library::Library::default();
        let mut back = Document::default();
        lib.open_and_apply(&path, Some("spot_one"), &mut back);
        assert_eq!(lib.message, None);
        assert_eq!(back.view, doc.view);
        assert_eq!(back.max_iter(), doc.max_iter());
        assert_eq!(back.colors.inside, ff_core::InsideMode::Bof60);
        // Inline colors hold 6 bits per channel, as in Fractint.
        let six_bit: Vec<[u8; 3]> = doc
            .palette
            .resized(256)
            .colors()
            .iter()
            .map(|c| c.map(|v| ff_color::six_to_eight(ff_color::eight_to_six(v))))
            .collect();
        assert_eq!(back.palette.colors(), &six_bit[..]);
        // Saving again under the same name replaces the entry.
        doc.base_max_iter = 777;
        doc.auto_max_iter = false;
        save_par(&mut doc, &path, "Spot_one", &[]).unwrap();
        let file = ParFile::parse(None, &std::fs::read_to_string(&path).unwrap());
        assert_eq!(file.entries.len(), 2);
        assert_eq!(file.find("spot_one").unwrap().view().max_iter, Some(777));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
