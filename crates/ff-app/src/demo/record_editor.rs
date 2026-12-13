// SPDX-License-Identifier: GPL-3.0-or-later

//! The step editor a recording opens in when it stops: the user names,
//! captions, annotates and times each step, reorders or deletes steps,
//! picks Tour or Showcase, and saves the demo with its scene library.

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText};
use ff_formats::demo::DemoKind;

use super::record::{write, Meta, RecordedStep, Recording};

/// The title a recording starts with.
pub const DEFAULT_TITLE: &str = "My demo";

/// Shortest and longest step the editor offers, in seconds.
const DURATIONS: std::ops::RangeInclusive<f64> = 0.5..=600.0;

/// What the editor did this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorAction {
    /// Nothing yet.
    None,
    /// The demo was saved here (its scenes beside it).
    Saved(PathBuf),
    /// The user threw the recording away.
    Discarded,
}

/// A change to the list of steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    /// Step `i` swaps with the one before it.
    Earlier(usize),
    /// Step `i` swaps with the one after it.
    Later(usize),
    /// Step `i` goes.
    Delete(usize),
}

/// The steps of a finished recording, being edited.
#[derive(Clone, Debug)]
pub struct RecordEditor {
    /// The demo's title in the picker.
    pub title: String,
    /// Showcase (timed) or Tour (each step waits for Next).
    pub kind: DemoKind,
    /// The steps, in order.
    pub steps: Vec<RecordedStep>,
    /// Why the last save failed.
    pub message: Option<String>,
    /// Asking whether to throw the recording away.
    confirm_discard: bool,
}

impl RecordEditor {
    /// The editor for `recording`: a Showcase of its steps, as recorded.
    pub fn new(recording: &Recording) -> Self {
        Self::with_steps(recording.steps())
    }

    /// The editor for `steps`.
    pub fn with_steps(steps: Vec<RecordedStep>) -> Self {
        Self {
            title: DEFAULT_TITLE.to_string(),
            kind: DemoKind::Showcase,
            steps,
            message: None,
            confirm_discard: false,
        }
    }

    /// Changes the list of steps; one step always stays.
    pub fn edit(&mut self, edit: Edit) {
        let n = self.steps.len();
        match edit {
            Edit::Earlier(i) if i > 0 && i < n => self.steps.swap(i - 1, i),
            Edit::Later(i) if i + 1 < n => self.steps.swap(i, i + 1),
            Edit::Delete(i) if i < n && n > 1 => {
                self.steps.remove(i);
            }
            _ => {}
        }
    }

    /// Seconds the demo plays as a Showcase.
    pub fn seconds(&self) -> f64 {
        self.steps.iter().map(|s| s.duration).sum()
    }

    /// Writes the demo to `path` (with `.ffdemo` added when it has another
    /// extension) and its scenes beside it as `<name>.par`, and nothing
    /// else. Returns the demo's path. Refuses to replace a `.par` file that
    /// a recording did not write.
    pub fn save(&self, path: &Path) -> Result<PathBuf, String> {
        let ext = ff_formats::demo::EXTENSION;
        let path = if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        {
            path.to_path_buf()
        } else {
            let mut name = path.file_name().unwrap_or_default().to_os_string();
            name.push(format!(".{ext}"));
            path.with_file_name(name)
        };
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .ok_or("the demo needs a file name")?;
        let par_file = format!("{stem}.par");
        let par_path = path.with_file_name(&par_file);
        if let Ok(existing) = std::fs::read_to_string(&par_path) {
            if !existing.starts_with(super::record::PAR_HEADER) {
                return Err(format!(
                    "{par_file} is already beside it and is not a recording's; \
                     pick another name"
                ));
            }
        }
        let title = self.title.trim();
        let meta = Meta {
            id: demo_id(&stem),
            title: if title.is_empty() {
                DEFAULT_TITLE.to_string()
            } else {
                title.to_string()
            },
            kind: self.kind,
            par_file,
        };
        let written = write(&meta, &self.steps)?;
        std::fs::write(&path, written.demo_text)
            .map_err(|e| format!("could not write {}: {e}", path.display()))?;
        std::fs::write(&par_path, written.par_text)
            .map_err(|e| format!("could not write {}: {e}", par_path.display()))?;
        Ok(path)
    }

    /// Asks where to save, then saves.
    fn save_dialog(&mut self) -> EditorAction {
        let name = format!("{}.{}", demo_id(&self.title), ff_formats::demo::EXTENSION);
        let picked = rfd::FileDialog::new()
            .set_title("Save the demo")
            .add_filter("Fractal Forge demos", &[ff_formats::demo::EXTENSION])
            .set_file_name(name)
            .save_file();
        let Some(path) = picked else {
            return EditorAction::None;
        };
        match self.save(&path) {
            Ok(path) => EditorAction::Saved(path),
            Err(e) => {
                self.message = Some(e);
                EditorAction::None
            }
        }
    }

    /// The editor's window.
    pub fn ui(&mut self, ctx: &egui::Context) -> EditorAction {
        let mut action = EditorAction::None;
        let showcase = self.kind == DemoKind::Showcase;
        egui::Window::new("Your demo")
            .collapsible(false)
            .default_size([640.0, 560.0])
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                egui::Grid::new("record-editor-meta")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Title");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.title)
                                .desired_width(320.0)
                                .hint_text(DEFAULT_TITLE),
                        );
                        ui.end_row();
                        ui.label("Plays as");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.kind, DemoKind::Showcase, "Showcase")
                                .on_hover_text("Plays by itself, each step for its time");
                            ui.radio_value(&mut self.kind, DemoKind::Tour, "Tour")
                                .on_hover_text(
                                    "Each step waits for Next, with its caption on the card",
                                );
                        });
                        ui.end_row();
                    });
                let n = self.steps.len();
                let summary = if showcase {
                    let s = self.seconds().round() as u64;
                    format!(
                        "{n} step{} · {}:{:02}",
                        if n == 1 { "" } else { "s" },
                        s / 60,
                        s % 60
                    )
                } else {
                    format!("{n} step{}", if n == 1 { "" } else { "s" })
                };
                ui.label(RichText::new(summary).weak());
                ui.separator();
                let mut edit = None;
                egui::ScrollArea::vertical()
                    .max_height(ui.available_height() - 80.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (i, step) in self.steps.iter_mut().enumerate() {
                            ui.push_id(i, |ui| {
                                if let Some(e) = step_ui(ui, i, n, step, showcase) {
                                    edit = Some(e);
                                }
                            });
                            ui.separator();
                        }
                    });
                if let Some(e) = edit {
                    self.edit(e);
                }
                if let Some(m) = &self.message {
                    ui.colored_label(ui.visuals().error_fg_color, m);
                }
                ui.label(
                    RichText::new(
                        "Captions and notes may use **bold**, *italic*, key chips such as \
                         {key:JuliaToggle} and live values such as {mag}.",
                    )
                    .weak(),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let save = ui.button("Save…").on_hover_text(
                        "A .ffdemo file and its .par scenes beside it; it opens in the \
                         Demo picker",
                    );
                    super::anchors::record(ui.ctx(), "record:save", save.rect);
                    if save.clicked() {
                        action = self.save_dialog();
                    }
                    if self.confirm_discard {
                        ui.label("Throw the recording away?");
                        if ui.button("Discard").clicked() {
                            action = EditorAction::Discarded;
                        }
                        if ui.button("Keep it").clicked() {
                            self.confirm_discard = false;
                        }
                    } else if ui.button("Discard…").clicked() {
                        self.confirm_discard = true;
                    }
                });
            });
        action
    }
}

/// One step's row: number, name, time and the buttons, then its caption
/// and notes.
fn step_ui(
    ui: &mut egui::Ui,
    i: usize,
    n: usize,
    step: &mut RecordedStep,
    showcase: bool,
) -> Option<Edit> {
    let mut edit = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{:>2}", i + 1)).monospace().weak());
        ui.add(
            egui::TextEdit::singleline(&mut step.name)
                .desired_width(240.0)
                .hint_text("Step name"),
        );
        if showcase {
            ui.add(
                egui::DragValue::new(&mut step.duration)
                    .range(DURATIONS)
                    .speed(0.1)
                    .max_decimals(1)
                    .suffix(" s"),
            )
            .on_hover_text("How long the step lasts");
        }
        if ui
            .add_enabled(i > 0, egui::Button::new("↑"))
            .on_hover_text("Earlier")
            .clicked()
        {
            edit = Some(Edit::Earlier(i));
        }
        if ui
            .add_enabled(i + 1 < n, egui::Button::new("↓"))
            .on_hover_text("Later")
            .clicked()
        {
            edit = Some(Edit::Later(i));
        }
        if ui
            .add_enabled(n > 1, egui::Button::new("Delete"))
            .on_hover_text("Leave this step out")
            .clicked()
        {
            edit = Some(Edit::Delete(i));
        }
    });
    let hint = if showcase {
        "Caption (optional)"
    } else {
        "The card's text (the step's name if empty)"
    };
    ui.add(
        egui::TextEdit::singleline(&mut step.caption)
            .desired_width(f32::INFINITY)
            .hint_text(hint),
    );
    if showcase {
        ui.add(
            egui::TextEdit::multiline(&mut step.notes)
                .desired_rows(1)
                .desired_width(f32::INFINITY)
                .hint_text("Notes for the Notes panel (optional)"),
        );
    }
    edit
}

/// A demo id from a file or title: lowercase letters, digits and `-`.
pub fn demo_id(name: &str) -> String {
    let mut id = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c.to_ascii_lowercase());
        } else if !id.ends_with('-') {
            id.push('-');
        }
    }
    let id = id.trim_matches('-').to_string();
    if id.is_empty() {
        "my-demo".to_string()
    } else {
        id
    }
}

#[cfg(test)]
mod tests;
