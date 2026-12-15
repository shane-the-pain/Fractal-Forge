// SPDX-License-Identifier: GPL-3.0-or-later

//! The formula editor (M10a, `docs/specs/formula-editor.md`): a dock tab
//! where a `.frm` formula is written with line numbers, coloring and
//! autocomplete (`egui_code_editor`), previewed live on the canvas, checked
//! as you type (errors underlined where they are, hover help, "did you
//! mean"), and saved to My formulas.

pub mod mine;
pub mod model;
pub(crate) mod syntax;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText};
use egui_code_editor::{CodeEditor, Completer, Syntax};
use ff_core::ir::Program;
use ff_formula::builtins::BuiltinType;
use ff_formula::templates::{Template, TEMPLATES};
use ff_formula::vocab::{self, WordKind, FN_ONLY, WORDS};

use self::model::{analyse, Analysis, Buffer, Issue, Severity};

/// How long typing must pause before the text is checked and previewed.
pub const PREVIEW_DELAY: Duration = Duration::from_millis(300);

/// A formula for the canvas.
#[derive(Clone, Debug)]
pub struct Preview {
    /// The compiled formula.
    pub program: Arc<Program>,
    /// The file name to show and save with it.
    pub file: String,
    /// Its definition as written.
    pub definition: String,
    /// Keep the canvas's view and parameters (editing what is on it), or
    /// go to the formula's default view (a formula just opened).
    pub keep_view: bool,
}

/// What the editor asks of the app after a frame.
#[derive(Debug, Default)]
pub struct EditorOut {
    /// Show this formula on the canvas.
    pub preview: Option<Preview>,
    /// A file in My formulas was written: list it again.
    pub saved: bool,
    /// The Close button was pressed: hide the editor (its file stays open).
    pub close: bool,
}

/// The editor's Close button, which hides it as Cmd/Ctrl+Shift+U does.
fn close_button(ui: &mut egui::Ui) -> bool {
    let r = ui
        .button("✕ Close")
        .on_hover_text("Hide the formula editor; your formula stays open (Cmd/Ctrl+Shift+U)");
    crate::demo::anchors::record(ui.ctx(), "formula:close", r.rect);
    r.clicked()
}

/// What the editor needs to know about the app.
#[derive(Clone, Copy, Debug)]
pub struct EditorEnv<'a> {
    /// The canvas renders on the GPU (else on the CPU).
    pub gpu: bool,
    /// My formulas, where Save writes.
    pub dir: Option<&'a std::path::Path>,
    /// The time now.
    pub now: Instant,
}

/// The answer in the "save changes?" window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirmed {
    /// Still asking.
    Waiting,
    /// Go ahead (the changes were saved or discarded).
    Proceed,
    /// Do not.
    Cancel,
}

/// Formula names in the other files of My formulas (name, file name),
/// and the file being edited when they were read.
type OtherNames = (Option<PathBuf>, Vec<(String, String)>);

/// The editor tab's state.
pub struct FormulaEditor {
    /// The file being edited, if any.
    pub buffer: Option<Buffer>,
    analysis: Option<Analysis>,
    /// What [`FormulaEditor::analysis`] was made from: text and the
    /// formula the cursor was in.
    analysed: Option<(String, Option<usize>)>,
    edited_at: Option<Instant>,
    /// The definition the canvas shows.
    previewed: Option<String>,
    /// Stop recompiling while typing (for slow, deep views).
    pub paused: bool,
    syntax: Syntax,
    completer: Completer,
    cursor: Option<usize>,
    /// Put the cursor here once the text field exists.
    pending_cursor: Option<usize>,
    text_id: Option<egui::Id>,
    /// The text field has the keyboard (the app leaves Cmd+Z, Cmd+S to it).
    pub focused: bool,
    /// A file to switch to once the user says what to do with changes.
    pending: Option<Buffer>,
    /// The app wants to quit once the user says what to do with changes.
    pub quitting: bool,
    /// Names in the other files of My formulas, and the file they were
    /// read for.
    others: Option<OtherNames>,
    show_reference: bool,
    status: Option<(String, bool)>,
}

impl std::fmt::Debug for FormulaEditor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FormulaEditor")
            .field("buffer", &self.buffer)
            .field("paused", &self.paused)
            .finish_non_exhaustive()
    }
}

impl Default for FormulaEditor {
    fn default() -> Self {
        Self {
            buffer: None,
            analysis: None,
            analysed: None,
            edited_at: None,
            previewed: None,
            paused: false,
            syntax: syntax::highlighting(),
            completer: syntax::completer(),
            cursor: None,
            pending_cursor: None,
            text_id: None,
            focused: false,
            pending: None,
            quitting: false,
            others: None,
            show_reference: false,
            status: None,
        }
    }
}

/// The text of `template` renamed to `name`.
pub fn template_text(template: &Template, name: &str) -> String {
    let rest = template.text.get(template.name.len()..).unwrap_or_default();
    format!("{name}{rest}")
}

impl FormulaEditor {
    /// Whether there are changes that were not saved.
    pub fn dirty(&self) -> bool {
        self.buffer.as_ref().is_some_and(Buffer::dirty)
    }

    /// Edits `buffer`, asking first what to do with unsaved changes.
    pub fn open(&mut self, buffer: Buffer) {
        if self.dirty() {
            self.pending = Some(buffer);
        } else {
            self.switch_to(buffer);
        }
    }

    fn switch_to(&mut self, buffer: Buffer) {
        self.pending_cursor = buffer
            .entry
            .as_deref()
            .and_then(|e| model::entry_start(&buffer.text, e));
        self.cursor = None;
        self.buffer = Some(buffer);
        self.analysis = None;
        self.analysed = None;
        self.previewed = None;
        self.others = None;
        self.edited_at = None;
        self.status = None;
    }

    /// A new formula from template `index`, named so no formula in My
    /// formulas has the name.
    pub fn new_from_template(&mut self, index: usize, dir: Option<&std::path::Path>) {
        let Some(t) = TEMPLATES.get(index) else {
            return;
        };
        let taken = taken_names(dir);
        let name = mine::unique_name(t.name, &taken);
        let text = template_text(t, &name);
        self.open(Buffer::new(text, Some(name)));
    }

    /// A copy of a built-in type, with the canvas's functions, bailout and
    /// bailout test, as a new formula that keeps the canvas's view.
    pub fn copy_builtin(
        &mut self,
        t: &BuiltinType,
        params: &ff_core::ir::ProgramParams,
        dir: Option<&std::path::Path>,
    ) {
        let base: String = format!("My{}{}", t.name[..1].to_ascii_uppercase(), &t.name[1..]);
        let name = mine::unique_name(&base, &taken_names(dir));
        let copy = ff_formula::classic::builtin_copy(t, params, &name);
        let mut b = Buffer::new(format!("{}\n", copy.text.trim_end()), Some(name));
        b.keep_view = true;
        b.notes = copy.notes;
        self.open(b);
    }

    /// A copy of formula `definition` (from any file) as a new formula.
    pub fn copy_formula(
        &mut self,
        name: &str,
        definition: &str,
        keep_view: bool,
        dir: Option<&std::path::Path>,
    ) {
        let new_name = mine::unique_name(name, &taken_names(dir));
        let rest = definition
            .get(
                definition
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(definition.len())..,
            )
            .unwrap_or_default();
        let mut b = Buffer::new(format!("{new_name}{}\n", rest.trim_end()), Some(new_name));
        b.keep_view = keep_view;
        self.open(b);
    }

    fn label(&self) -> String {
        self.buffer
            .as_ref()
            .and_then(|b| b.path.as_ref())
            .and_then(|p| p.file_name())
            .map_or_else(
                || "not saved".to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
    }

    /// The tab's title: the file, with a dot while it has changes.
    pub fn title(&self) -> String {
        match &self.buffer {
            Some(b) if b.dirty() => format!("Formula • {}", b.title()),
            Some(b) => format!("Formula: {}", b.title()),
            None => "Formula".to_string(),
        }
    }

    /// Checks the text when typing has paused (or at once, when the
    /// cursor moved to another formula), and returns the formula to
    /// preview if it changed.
    pub fn update(&mut self, now: Instant, dir: Option<&std::path::Path>) -> Option<Preview> {
        let buffer = self.buffer.as_ref()?;
        let entry_key = self.cursor.and_then(|c| {
            let byte = buffer
                .text
                .char_indices()
                .nth(c)
                .map_or(buffer.text.len(), |(b, _)| b);
            self.analysis.as_ref().and_then(|a| {
                a.file
                    .entries
                    .iter()
                    .position(|e| e.source.span.contains(&byte))
            })
        });
        let typing = self
            .edited_at
            .is_some_and(|t| now.saturating_duration_since(t) < PREVIEW_DELAY);
        let stale = self
            .analysed
            .as_ref()
            .is_none_or(|(text, key)| *text != buffer.text || *key != entry_key);
        let text_same = self
            .analysed
            .as_ref()
            .is_some_and(|(text, _)| *text == buffer.text);
        if stale && (!typing || text_same) {
            let path = buffer.path.clone();
            if self.others.as_ref().is_none_or(|(p, _)| *p != path) {
                let names = dir.map_or_else(Vec::new, |d| mine::names(d, path.as_deref()));
                self.others = Some((path, names));
            }
            let others = self.others.as_ref().map_or(&[][..], |(_, n)| n.as_slice());
            self.analysis = Some(analyse(
                &buffer.text,
                self.cursor,
                buffer.entry.as_deref(),
                others,
            ));
            self.analysed = Some((buffer.text.clone(), entry_key));
        }
        if self.paused {
            return None;
        }
        let analysis = self.analysis.as_ref()?;
        let Some(Ok(program)) = &analysis.program else {
            return None;
        };
        let (_, definition) = analysis.current_definition()?;
        if self.previewed.as_deref() == Some(definition) {
            return None;
        }
        let keep_view = buffer.keep_view || self.previewed.is_some();
        self.previewed = Some(definition.to_string());
        Some(Preview {
            program: Arc::clone(program),
            file: self.label(),
            definition: definition.to_string(),
            keep_view,
        })
    }

    /// Records an edit made at `now` (the preview waits for a pause).
    pub fn edited(&mut self, now: Instant) {
        self.edited_at = Some(now);
        self.status = None;
    }

    /// The current check of the text.
    pub fn analysis(&self) -> Option<&Analysis> {
        self.analysis.as_ref()
    }

    /// Saves to My formulas; returns whether a file was written.
    pub fn save(&mut self, dir: Option<&std::path::Path>) -> bool {
        let Some(buffer) = self.buffer.as_mut() else {
            return false;
        };
        let Some(dir) = dir else {
            self.status = Some((
                "There is no settings folder to save My formulas in.".into(),
                true,
            ));
            return false;
        };
        let dup = analyse(&buffer.text, None, None, &[])
            .issues
            .into_iter()
            .find(|i| i.message.contains("also called"));
        if let Some(i) = dup {
            self.status = Some((format!("Not saved: {}", i.message), true));
            return false;
        }
        match mine::save(dir, buffer) {
            Ok(path) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.status = Some((format!("Saved {name} in My formulas."), false));
                self.others = None;
                // The canvas's formula now has a file name.
                self.previewed = None;
                if let Some(b) = self.buffer.as_mut() {
                    b.keep_view = true;
                }
                true
            }
            Err(e) => {
                self.status = Some((format!("Not saved: {e}"), true));
                false
            }
        }
    }

    /// The "save changes?" window, while a switch or quitting waits on it.
    pub fn confirm_ui(
        &mut self,
        ctx: &egui::Context,
        dir: Option<&std::path::Path>,
    ) -> (Confirmed, bool) {
        if self.pending.is_none() && !self.quitting {
            return (Confirmed::Proceed, false);
        }
        let mut answer = Confirmed::Waiting;
        let mut saved = false;
        let name = self.buffer.as_ref().map(Buffer::title).unwrap_or_default();
        egui::Modal::new(egui::Id::unique("formula-save-changes")).show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.heading(format!("Save changes to {name}?"));
            ui.label("Your changes to this formula are lost if you don't save them.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    saved = self.save(dir);
                    if saved {
                        answer = Confirmed::Proceed;
                    }
                }
                if ui.button("Don't save").clicked() {
                    answer = Confirmed::Proceed;
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    answer = Confirmed::Cancel;
                }
            });
            if let Some((text, true)) = &self.status {
                ui.colored_label(Color32::from_rgb(230, 90, 70), text);
            }
        });
        match answer {
            Confirmed::Proceed => {
                if let Some(b) = self.pending.take() {
                    self.switch_to(b);
                }
            }
            Confirmed::Cancel => {
                self.pending = None;
                self.quitting = false;
            }
            Confirmed::Waiting => {}
        }
        (answer, saved)
    }

    /// The tab.
    pub fn ui(&mut self, ui: &mut egui::Ui, env: EditorEnv<'_>) -> EditorOut {
        let mut out = EditorOut::default();
        if self.buffer.is_none() {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    out.close = close_button(ui);
                });
            });
            self.start_ui(ui, env.dir);
            return out;
        }
        if self.focused
            && ui.input_mut(|i| {
                i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND,
                    egui::Key::S,
                ))
            })
        {
            out.saved |= self.save(env.dir);
        }
        let (saved, close) = self.toolbar_ui(ui, env.dir);
        out.saved |= saved;
        out.close |= close;
        egui::Panel::bottom("formula-status")
            .resizable(false)
            .show(ui, |ui| self.status_ui(ui, env));
        if self.show_reference {
            egui::Panel::right("formula-reference")
                .resizable(true)
                .default_size(220.0)
                .show(ui, |ui| self.reference_ui(ui));
        }
        self.code_ui(ui, env.now);
        out.preview = self.update(env.now, env.dir);
        if self
            .edited_at
            .is_some_and(|t| env.now.saturating_duration_since(t) < PREVIEW_DELAY * 2)
        {
            ui.ctx().request_repaint_after(PREVIEW_DELAY / 3);
        }
        out
    }

    /// No file open: the templates.
    fn start_ui(&mut self, ui: &mut egui::Ui, dir: Option<&std::path::Path>) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(6.0);
            ui.heading("Write your own fractal");
            ui.label(
                "A formula says where each pixel's orbit starts, what one step does, and when \
                 to stop. The canvas shows it as you type. Pick a starting point:",
            );
            ui.add_space(6.0);
            for (k, t) in TEMPLATES.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.button(t.title).clicked() {
                        self.new_from_template(k, dir);
                    }
                    ui.label(RichText::new(t.about).weak());
                });
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "Or right-click any type or formula in the Library and choose Edit a copy. \
                     Saved formulas are listed under My formulas.",
                )
                .weak(),
            );
        });
    }

    /// Returns whether a file was saved, and whether Close was pressed.
    fn toolbar_ui(&mut self, ui: &mut egui::Ui, dir: Option<&std::path::Path>) -> (bool, bool) {
        let mut saved = false;
        let mut close = false;
        ui.horizontal(|ui| {
            let dirty = self.dirty();
            let title = self.buffer.as_ref().map(Buffer::title).unwrap_or_default();
            ui.label(RichText::new(if dirty { format!("{title} •") } else { title }).strong())
                .on_hover_text(if dirty {
                    "Changes not saved yet"
                } else {
                    "Saved"
                });
            let save = ui
                .add_enabled(
                    dirty || self.buffer.as_ref().is_some_and(|b| b.path.is_none()),
                    egui::Button::new("💾 Save"),
                )
                .on_hover_text("Save in My formulas (Cmd/Ctrl+S while typing)");
            if save.clicked() {
                saved = self.save(dir);
            }
            ui.menu_button("➕ New", |ui| {
                for (k, t) in TEMPLATES.iter().enumerate() {
                    if ui.button(t.title).on_hover_text(t.about).clicked() {
                        self.new_from_template(k, dir);
                        ui.close();
                    }
                }
            });
            ui.toggle_value(&mut self.paused, "⏸ Pause preview")
                .on_hover_text("Stop redrawing the canvas while you type (for slow, deep views)");
            ui.toggle_value(&mut self.show_reference, "📖 Reference")
                .on_hover_text("The formula language at a glance; click a word to insert it");
            close = close_button(ui);
        });
        if let Some(a) = &self.analysis {
            if a.file.entries.len() > 1 {
                if let Some((name, _)) = a.current_definition() {
                    ui.label(
                        RichText::new(format!(
                            "Previewing {name}: the canvas shows the formula the cursor is in."
                        ))
                        .weak()
                        .small(),
                    );
                }
            }
        }
        (saved, close)
    }

    fn status_ui(&mut self, ui: &mut egui::Ui, env: EditorEnv<'_>) {
        ui.add_space(2.0);
        let text = self
            .buffer
            .as_ref()
            .map(|b| b.text.clone())
            .unwrap_or_default();
        let issues: Vec<Issue> = self
            .analysis
            .as_ref()
            .map(|a| a.issues.clone())
            .unwrap_or_default();
        let fresh = self.analysed.as_ref().is_some_and(|(t, _)| *t == text);
        if issues.is_empty() && fresh {
            ui.label(RichText::new("✔ No problems found.").color(ok_color(ui)));
        }
        for issue in issues.iter().take(3) {
            let (icon, color) = match issue.severity {
                Severity::Error => ("⛔", error_color(ui)),
                Severity::Warning => ("⚠", warning_color(ui)),
            };
            ui.horizontal_wrapped(|ui| {
                let r = ui
                    .add(
                        egui::Label::new(
                            RichText::new(format!(
                                "{icon} Line {}, column {}: {}",
                                issue.pos.line, issue.pos.col, issue.message
                            ))
                            .color(color),
                        )
                        .sense(egui::Sense::click()),
                    )
                    .on_hover_text("Click to go there");
                if r.clicked() {
                    self.pending_cursor = Some(issue.span.start);
                }
                if let Some(fix) = &issue.fix {
                    if ui
                        .small_button(format!("Change to {fix}"))
                        .on_hover_text("Put this word in place of the underlined one")
                        .clicked()
                    {
                        if let Some(b) = self.buffer.as_mut() {
                            if issue.span.end <= b.text.chars().count() {
                                b.text = model::replace_span(&b.text, issue.span.clone(), fix);
                                self.pending_cursor = Some(issue.span.start + fix.chars().count());
                                self.edited_at = Some(env.now - PREVIEW_DELAY);
                            }
                        }
                    }
                }
            });
        }
        if issues.len() > 3 {
            ui.label(
                RichText::new(format!("and {} more", issues.len() - 3))
                    .weak()
                    .small(),
            );
        }
        if let Some(b) = &self.buffer {
            for note in &b.notes {
                ui.label(RichText::new(format!("ℹ {note}")).weak());
            }
        }
        if let Some((text, error)) = &self.status {
            let color = if *error {
                error_color(ui)
            } else {
                ok_color(ui)
            };
            ui.label(RichText::new(text).color(color));
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let engine = if env.gpu {
                "Drawn on the GPU"
            } else {
                "Drawn on the CPU (no GPU)"
            };
            ui.label(RichText::new(engine).small());
            ui.label(RichText::new("·").small().weak());
            ui.label(
                RichText::new("single precision: blurs past about 10⁶× zoom")
                    .small()
                    .weak(),
            )
            .on_hover_text(
                "Formulas render in 32-bit floating point, so they stop sharpening at about \
                 a million times magnification. Deep zoom covers the built-in mandel, julia, \
                 mandel4 and julia4 types.",
            );
            if self.paused {
                ui.label(
                    RichText::new("· preview paused")
                        .small()
                        .color(warning_color(ui)),
                );
            }
        });
        ui.add_space(2.0);
    }

    fn reference_ui(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.label(RichText::new("How a formula is built").strong());
            ui.label(
                RichText::new(
                    "Name { start : step  stop }\n\
                     • Before the colon: runs once per pixel.\n\
                     • After it: runs every step.\n\
                     • The last line decides: keep going while it is true (not 0).\n\
                     • ; starts a comment. |x| is re² + im².\n\
                     • Operators: + - * / ^, < <= > >= == !=, && ||",
                )
                .small(),
            );
            for (kind, title) in [
                (WordKind::Variable, "Variables"),
                (WordKind::Function, "Functions"),
                (WordKind::Keyword, "Keywords"),
            ] {
                egui::CollapsingHeader::new(title)
                    .default_open(kind == WordKind::Variable)
                    .show(ui, |ui| {
                        for w in WORDS
                            .iter()
                            .filter(|w| w.kind == kind && !FN_ONLY.contains(&w.name))
                        {
                            let r = ui
                                .add(
                                    egui::Label::new(RichText::new(w.usage).monospace())
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_text(w.help);
                            if r.clicked() {
                                self.insert(w.usage);
                            }
                        }
                    });
            }
        });
    }

    /// Inserts `text` at the cursor (or the end).
    fn insert(&mut self, text: &str) {
        let Some(b) = self.buffer.as_mut() else {
            return;
        };
        let at = self.cursor.unwrap_or_else(|| b.text.chars().count());
        b.text = model::replace_span(&b.text, at..at, text);
        self.pending_cursor = Some(at + text.chars().count());
        self.edited_at = Some(Instant::now());
    }

    fn code_ui(&mut self, ui: &mut egui::Ui, now: Instant) {
        let ctx = ui.ctx().clone();
        // A click elsewhere (a fix button, the issue strip, the reference)
        // takes focus away on the frame of the press and the release, so move
        // the cursor and focus back once the pointer is still.
        let clicking = ctx.input(|i| i.pointer.any_pressed() || i.pointer.any_released());
        if clicking && self.pending_cursor.is_some() {
            ctx.request_repaint();
        } else if let (Some(at), Some(id)) = (self.pending_cursor, self.text_id) {
            let mut state = egui::text_edit::TextEditState::load(&ctx, id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(at),
                )));
            state.store(&ctx, id);
            ctx.memory_mut(|m| m.request_focus(id));
            self.pending_cursor = None;
            // Forget the word list and popup from the typing before the jump.
            self.completer = syntax::completer();
        }
        let Some(buffer) = self.buffer.as_mut() else {
            return;
        };
        let font = 13.0;
        let row = ui.fonts_mut(|f| f.row_height(&egui::FontId::monospace(font)));
        let rows = ((ui.available_height() - 8.0) / row).max(4.0) as usize;
        let dark = ui.visuals().dark_mode;
        let before = buffer.text.clone();
        let (output, _) = CodeEditor::default()
            .id_source("formula-editor")
            .with_rows(rows)
            .with_fontsize(font)
            .with_theme(syntax::theme(dark))
            .with_numlines(true)
            .with_clickable_links(false)
            .vscroll(true)
            .show_with_completer(ui, &mut buffer.text, &self.syntax, &mut self.completer);
        if buffer.text != before {
            self.edited_at = Some(now);
            self.status = None;
        }
        let response = &output.response.response;
        self.text_id = Some(response.id);
        self.focused = response.has_focus();
        if let Some(r) = output.cursor_range {
            self.cursor = Some(r.primary.index.0);
        }
        // Underlines, from the latest check (it may lag the text by a
        // moment while typing, so spans are clamped).
        let len = buffer.text.chars().count();
        let issues: Vec<Issue> = self
            .analysis
            .as_ref()
            .map(|a| a.issues.clone())
            .unwrap_or_default();
        let painter = ui.painter().with_clip_rect(output.text_clip_rect);
        let to_screen = |i: usize| {
            output
                .galley
                .pos_from_cursor(egui::text::CCursor::new(i.min(len)))
                .translate(output.galley_pos.to_vec2())
        };
        for issue in &issues {
            let color = match issue.severity {
                Severity::Error => error_color(ui),
                Severity::Warning => warning_color(ui),
            };
            let (a, b) = (issue.span.start.min(len), issue.span.end.min(len));
            let start = to_screen(a);
            let mut end = to_screen(b.max(a));
            if b <= a || (end.min.y - start.min.y).abs() > 1.0 {
                // Nothing to underline (the end of the text) or a span
                // across lines: mark a character's width.
                end = start.translate(egui::vec2(font * 0.6, 0.0));
            }
            squiggle(&painter, start.left_bottom(), end.min.x, color);
        }
        // Hover: an underlined problem, else help on the word.
        if let Some(p) = response.hover_pos() {
            // Tooltips wait for the pointer to rest; wake up to show them
            // even if nothing else moves.
            let delay = ui.style().interaction.tooltip_delay;
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f32(delay + 0.05));
            let at = output.galley.cursor_from_pos(p - output.galley_pos).index.0;
            let issue = issues
                .iter()
                .find(|i| i.span.start <= at && at < i.span.end.max(i.span.start + 1));
            if let Some(issue) = issue {
                let message = issue.message.clone();
                response.clone().on_hover_ui_at_pointer(|ui| {
                    ui.label(message);
                });
            } else if let Some((word, _)) = model::word_at(&buffer.text, at) {
                if let Some(w) = vocab::find(&word) {
                    let kind = match w.kind {
                        WordKind::Function => "function",
                        WordKind::Variable => "variable",
                        WordKind::Keyword => "keyword",
                    };
                    response.clone().on_hover_ui_at_pointer(|ui| {
                        ui.set_max_width(320.0);
                        ui.label(
                            RichText::new(format!("{}  ({kind})", w.usage))
                                .monospace()
                                .strong(),
                        );
                        ui.label(w.help);
                    });
                }
            }
        }
    }
}

/// Names already used in My formulas.
fn taken_names(dir: Option<&std::path::Path>) -> Vec<String> {
    dir.map(|d| mine::names(d, None).into_iter().map(|(n, _)| n).collect())
        .unwrap_or_default()
}

/// A wavy underline from `start` to x = `end_x`.
pub(crate) fn squiggle(painter: &egui::Painter, start: egui::Pos2, end_x: f32, color: Color32) {
    let step = 3.0;
    let mut points = Vec::new();
    let mut x = start.x;
    let mut up = false;
    while x <= end_x.max(start.x + step) {
        points.push(egui::pos2(x, start.y + if up { -1.5 } else { 0.5 }));
        up = !up;
        x += step;
    }
    painter.add(egui::Shape::line(points, egui::Stroke::new(1.2, color)));
}

fn error_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(255, 110, 100)
    } else {
        Color32::from_rgb(200, 40, 30)
    }
}

fn warning_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(240, 190, 80)
    } else {
        Color32::from_rgb(160, 110, 0)
    }
}

fn ok_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(120, 200, 130)
    } else {
        Color32::from_rgb(30, 130, 50)
    }
}
