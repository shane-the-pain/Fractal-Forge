// SPDX-License-Identifier: GPL-3.0-or-later

//! The Demo picker (Help > Demos…): one card per demo, the bundled ones
//! first, then any opened from disk. A demo is checked before its card
//! offers Start; a broken one lists its errors (file, line, column) instead.

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText};
use ff_formats::demo::{Demo, DemoError, BUNDLED};

use super::Source;

/// What a card knows about its demo.
#[derive(Clone, Debug)]
struct Card {
    source: Source,
    /// The demo, or why it cannot play.
    checked: Result<Summary, Vec<DemoError>>,
}

/// A checked demo's card text.
#[derive(Clone, Debug)]
struct Summary {
    title: String,
    kind: &'static str,
    length: String,
    summary: String,
    warning: Option<String>,
    /// Problems that do not stop it (unknown fields of a newer format).
    warnings: Vec<DemoError>,
}

impl Summary {
    fn of(demo: &Demo, warnings: Vec<DemoError>) -> Self {
        Self {
            title: demo.title.clone(),
            kind: demo.kind.label(),
            length: demo.length_label(),
            summary: demo.summary.clone(),
            warning: demo.warning.clone(),
            warnings,
        }
    }
}

fn check(source: Source) -> Card {
    let checked = source
        .load()
        .map(|(demo, _, warnings)| Summary::of(&demo, warnings));
    Card { source, checked }
}

/// What the picker asks the app to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerAction {
    /// Nothing.
    None,
    /// Play this demo.
    Start(Source),
    /// Ask for a `.ffdemo` file to open.
    OpenFile,
}

/// The Demo picker window.
#[derive(Debug, Default)]
pub struct DemoPicker {
    /// The window is open.
    pub open: bool,
    bundled: Vec<Card>,
    files: Vec<Card>,
}

impl DemoPicker {
    /// Opens or closes the window.
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// Adds (or checks again) a demo file and opens the window on it.
    pub fn add_file(&mut self, path: &Path) {
        let source = Source::File(path.to_path_buf());
        self.files.retain(|c| c.source != source);
        self.files.insert(0, check(source));
        self.open = true;
    }

    /// Shows why `source` could not start: its card, with the errors.
    pub fn show_errors(&mut self, source: &Source, errors: Vec<DemoError>) {
        let card = Card {
            source: source.clone(),
            checked: Err(errors),
        };
        match source {
            Source::Bundled(_) => {
                self.check_bundled();
                if let Some(c) = self.bundled.iter_mut().find(|c| c.source == *source) {
                    *c = card;
                }
            }
            Source::File(_) => {
                self.files.retain(|c| c.source != *source);
                self.files.insert(0, card);
            }
        }
        self.open = true;
    }

    fn check_bundled(&mut self) {
        if self.bundled.is_empty() {
            self.bundled = BUNDLED
                .iter()
                .map(|b| check(Source::Bundled(b.id)))
                .collect();
        }
    }

    /// The window.
    pub fn ui(&mut self, ctx: &egui::Context) -> PickerAction {
        if !self.open {
            return PickerAction::None;
        }
        self.check_bundled();
        let mut action = PickerAction::None;
        let mut open = true;
        let mut remove: Option<PathBuf> = None;
        egui::Window::new("Demos")
            .open(&mut open)
            .collapsible(false)
            .default_width(460.0)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        "Interactive demos teach the app on your own window; hands-free ones \
                         play by themselves. Esc leaves either and puts everything back.",
                    )
                    .weak(),
                );
                ui.add_space(6.0);
                for card in self.bundled.iter().chain(&self.files) {
                    if let Some(a) = card_ui(ui, card, &mut remove) {
                        action = a;
                    }
                }
                ui.add_space(4.0);
                if ui
                    .button("📂 Open a demo file…")
                    .on_hover_text("A .ffdemo file and the .par scene library next to it")
                    .clicked()
                {
                    action = PickerAction::OpenFile;
                }
            });
        if let Some(path) = remove {
            self.files
                .retain(|c| c.source != Source::File(path.clone()));
        }
        if !open || matches!(action, PickerAction::Start(_)) {
            self.open = false;
        }
        action
    }
}

fn card_ui(ui: &mut egui::Ui, card: &Card, remove: &mut Option<PathBuf>) -> Option<PickerAction> {
    let mut action = None;
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match &card.checked {
                Ok(s) => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&s.title).size(16.0).strong());
                        ui.label(RichText::new(format!("{} · {}", s.kind, s.length)).weak());
                    });
                    if !s.summary.is_empty() {
                        ui.label(&s.summary);
                    }
                    if let Some(w) = &s.warning {
                        ui.label(RichText::new(format!("⚠ {w}")).small());
                    }
                    for w in &s.warnings {
                        ui.label(RichText::new(w.to_string()).small().weak());
                    }
                    ui.horizontal(|ui| {
                        if ui.button(RichText::new("▶ Start").strong()).clicked() {
                            action = Some(PickerAction::Start(card.source.clone()));
                        }
                        if let Source::File(path) = &card.source {
                            ui.label(RichText::new(file_name(path)).small().weak());
                        }
                    });
                }
                Err(errors) => {
                    let name = match &card.source {
                        Source::Bundled(id) => (*id).to_string(),
                        Source::File(path) => file_name(path),
                    };
                    ui.label(RichText::new(name).strong());
                    ui.label(
                        RichText::new("This demo has mistakes and cannot start:")
                            .color(ui.visuals().warn_fg_color),
                    );
                    for e in errors.iter().take(12) {
                        ui.label(RichText::new(e.to_string()).monospace().small());
                    }
                    if errors.len() > 12 {
                        ui.label(
                            RichText::new(format!("…and {} more", errors.len() - 12))
                                .small()
                                .weak(),
                        );
                    }
                    if let Source::File(path) = &card.source {
                        if ui.small_button("Remove").clicked() {
                            *remove = Some(path.clone());
                        }
                    }
                }
            }
        });
    ui.add_space(6.0);
    action
}

/// A file's name, never its folders (which can hold the user's name).
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_demos_offer_start_and_broken_files_list_their_errors() {
        let mut picker = DemoPicker::default();
        picker.check_bundled();
        assert_eq!(picker.bundled.len(), BUNDLED.len());
        for card in &picker.bundled {
            assert!(card.checked.is_ok(), "{:?}", card.checked);
        }
        let broken =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../ff-cli/tests/fixtures/broken.ffdemo");
        picker.add_file(&broken);
        assert!(picker.open);
        assert_eq!(picker.files[0].source, Source::File(broken));
        let errors = picker.files[0].checked.as_ref().unwrap_err();
        let text: Vec<String> = errors.iter().map(ToString::to_string).collect();
        assert!(
            text.iter().any(|e| e.starts_with("broken.ffdemo:10:")),
            "{text:?}"
        );
    }
}
