// SPDX-License-Identifier: GPL-3.0-or-later

//! The glossary window (Help > Glossary, or a click on a linked term):
//! every term with its one-line and longer definitions and outside links,
//! searchable by name and alias.

use eframe::egui::{self, RichText};
use ff_formats::learn::{glossary, GlossaryEntry};

use crate::demo::anchors;
use crate::demo::rich::{self, LiveValues, Style};

/// The glossary window's state.
#[derive(Debug, Default)]
pub struct GlossaryWindow {
    /// Whether it is open.
    pub open: bool,
    /// The entry shown, by name.
    pub selected: Option<String>,
    /// What the list is filtered by.
    pub search: String,
}

impl GlossaryWindow {
    /// Opens the window at `term` (its name or an alias), or as it was.
    pub fn show_term(&mut self, term: Option<&str>) {
        self.open = true;
        if let Some(entry) = term.and_then(|t| glossary().find(t)) {
            self.selected = Some(entry.name.clone());
            self.search.clear();
        }
    }

    /// Opens or closes the window.
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// The entries the search finds, by name.
    pub fn matches(&self) -> Vec<&'static GlossaryEntry> {
        let needle = self.search.trim().to_lowercase();
        glossary()
            .sorted()
            .into_iter()
            .filter(|e| {
                needle.is_empty()
                    || e.name.to_lowercase().contains(&needle)
                    || e.aliases.iter().any(|a| a.to_lowercase().contains(&needle))
            })
            .collect()
    }

    /// The window, when open.
    pub fn ui(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let mut open = true;
        let values = LiveValues::default();
        egui::Window::new("Glossary")
            .open(&mut open)
            .default_size([600.0, 420.0])
            .min_width(420.0)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                anchors::record(ui.ctx(), "window:Glossary", ui.max_rect());
                ui.horizontal(|ui| {
                    ui.label("🔍");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text("Find a word")
                            .desired_width(160.0),
                    );
                });
                ui.separator();
                let found = self.matches();
                if self.selected.is_none() || !self.search.trim().is_empty() {
                    // Show the first match while searching.
                    let current = self.selected.as_deref();
                    if !found.iter().any(|e| Some(e.name.as_str()) == current) {
                        self.selected = found.first().map(|e| e.name.clone());
                    }
                }
                let height = ui.available_height().max(200.0);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(170.0);
                        egui::ScrollArea::vertical()
                            .id_salt("glossary-list")
                            .max_height(height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if found.is_empty() {
                                    ui.label(RichText::new("No match").weak());
                                }
                                for e in &found {
                                    let on = self.selected.as_deref() == Some(e.name.as_str());
                                    if ui.selectable_label(on, &e.name).clicked() {
                                        self.selected = Some(e.name.clone());
                                    }
                                }
                            });
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("glossary-entry")
                            .max_height(height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let entry = self
                                    .selected
                                    .as_deref()
                                    .and_then(|name| glossary().find(name));
                                if let Some(entry) = entry {
                                    if let Some(next) = entry_ui(ui, entry, &values) {
                                        self.selected =
                                            glossary().find(&next).map(|e| e.name.clone());
                                    }
                                }
                            });
                    });
                });
            });
        self.open = open;
    }
}

/// One entry: name, definitions, other names and links. Returns a linked
/// term that was clicked.
fn entry_ui(ui: &mut egui::Ui, e: &GlossaryEntry, values: &LiveValues) -> Option<String> {
    let mut clicked = None;
    ui.label(RichText::new(&e.name).size(19.0).strong());
    ui.add_space(4.0);
    let style = Style::panel(ui, 14.0);
    let short_style = Style {
        color: style.strong,
        ..style
    };
    if let Some(t) = rich::show(ui, &e.short, values, &short_style) {
        clicked = Some(t);
    }
    ui.add_space(8.0);
    if let Some(t) = rich::show(ui, &e.long, values, &style) {
        clicked = Some(t);
    }
    if !e.aliases.is_empty() {
        ui.add_space(8.0);
        ui.label(
            RichText::new(format!("Also: {}", e.aliases.join(", ")))
                .small()
                .weak(),
        );
    }
    if !e.links.is_empty() {
        ui.add_space(8.0);
        ui.label(RichText::new("READ MORE").size(11.0).strong().weak());
        for link in &e.links {
            ui.hyperlink_to(format!("{} ↗", link.title), &link.url)
                .on_hover_text(format!("Opens in your browser: {}", link.url));
        }
    }
    clicked
}
