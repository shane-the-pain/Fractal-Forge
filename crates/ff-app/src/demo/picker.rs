// SPDX-License-Identifier: GPL-3.0-or-later

//! The Demo picker (Help > Demos…): one card per demo, the bundled ones
//! first, then any opened from disk. A demo is checked before its card
//! offers Start; a broken one lists its errors (file, line, column) instead.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui::{self, RichText};
use eframe::egui_wgpu;
use ff_formats::demo::{Demo, DemoError, DemoKind, BUNDLED};
use image::RgbaImage;

use super::thumbs::{self, FRAME_SECONDS, THUMB_SIZE};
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
    /// A hands-free show (it can be saved as a movie).
    showcase: bool,
    /// Its steps have notes (the Notes panel can show).
    notes: bool,
    /// Its length in seconds.
    seconds: f64,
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
            showcase: demo.kind == DemoKind::Showcase,
            notes: demo.steps.iter().any(|s| s.notes.is_some()),
            seconds: demo.seconds(),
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
#[derive(Clone, Debug, PartialEq)]
pub enum PickerAction {
    /// Nothing.
    None,
    /// Play this demo.
    Start(Source),
    /// Ask for a `.ffdemo` file to open.
    OpenFile,
    /// Save this Showcase as a movie: its source, title and length.
    SaveMovie(Source, String, f64),
}

/// A thumbnail being made or made.
enum Thumb {
    /// Rendering in the background.
    Pending,
    /// Its frames.
    Ready(Vec<egui::TextureHandle>),
    /// It could not be made (the card shows none).
    Failed,
}

/// Thumbnails rendered in the background, as they arrive.
type ThumbJob = mpsc::Receiver<(Source, Result<Vec<RgbaImage>, String>)>;

/// The Demo picker window.
#[derive(Default)]
pub struct DemoPicker {
    /// The window is open.
    pub open: bool,
    bundled: Vec<Card>,
    files: Vec<Card>,
    thumbs: Vec<(Source, Thumb)>,
    jobs: Vec<ThumbJob>,
}

impl std::fmt::Debug for DemoPicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DemoPicker")
            .field("open", &self.open)
            .field("bundled", &self.bundled)
            .field("files", &self.files)
            .field("thumbs", &self.thumbs.len())
            .finish_non_exhaustive()
    }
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

    /// Starts rendering thumbnails for cards that have none, on `gpu` in
    /// the background, and takes in those that are done.
    fn thumbnails(&mut self, ctx: &egui::Context, gpu: Option<&egui_wgpu::RenderState>) {
        self.jobs.retain(|job| loop {
            match job.try_recv() {
                Ok((source, result)) => {
                    let thumb = match result {
                        Ok(frames) => Thumb::Ready(
                            frames
                                .iter()
                                .enumerate()
                                .map(|(i, f)| {
                                    let size = [f.width() as usize, f.height() as usize];
                                    ctx.load_texture(
                                        format!("demo-thumb-{source:?}-{i}"),
                                        egui::ColorImage::from_rgba_unmultiplied(size, f.as_raw()),
                                        egui::TextureOptions::LINEAR,
                                    )
                                })
                                .collect(),
                        ),
                        Err(e) => {
                            log::warn!("demo thumbnail: {e}");
                            Thumb::Failed
                        }
                    };
                    match self.thumbs.iter_mut().find(|(s, _)| *s == source) {
                        Some((_, t)) => *t = thumb,
                        None => self.thumbs.push((source, thumb)),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break true,
                Err(mpsc::TryRecvError::Disconnected) => break false,
            }
        });
        let Some(gpu) = gpu else { return };
        let wanted: Vec<Source> = self
            .bundled
            .iter()
            .chain(&self.files)
            .filter(|c| c.checked.is_ok())
            .map(|c| c.source.clone())
            .filter(|s| self.thumbs.iter().all(|(t, _)| t != s))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let cache = crate::settings::config_dir().map(|d| d.join("thumbnails"));
        let sources = wanted.clone();
        let spawned = std::thread::Builder::new()
            .name("demo thumbnails".into())
            .spawn(move || {
                for source in sources {
                    let name = match &source {
                        Source::Bundled(id) => (*id).to_string(),
                        Source::File(path) => file_name(path),
                    };
                    let result = source
                        .load()
                        .map_err(|e| format!("{name}: {} errors", e.len()))
                        .and_then(|loaded| {
                            thumbs::thumbnail(&device, &queue, loaded, &name, cache.as_deref())
                        });
                    if tx.send((source, result)).is_err() {
                        return;
                    }
                }
            });
        if spawned.is_ok() {
            self.jobs.push(rx);
            self.thumbs
                .extend(wanted.into_iter().map(|s| (s, Thumb::Pending)));
        }
    }

    /// The window. `notes` is the Notes panel setting, which a Showcase's
    /// card can change; thumbnails are rendered on `gpu`.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        notes: &mut bool,
        gpu: Option<&egui_wgpu::RenderState>,
    ) -> PickerAction {
        if !self.open {
            return PickerAction::None;
        }
        self.check_bundled();
        self.thumbnails(ctx, gpu);
        let now = ctx.input(|i| i.time);
        // The frame each thumbnail shows, and when the next one is due.
        let tick = (now / FRAME_SECONDS).floor();
        let mut animated = !self.jobs.is_empty();
        let mut action = PickerAction::None;
        let mut open = true;
        let mut remove: Option<PathBuf> = None;
        egui::Window::new("Demos")
            .open(&mut open)
            .collapsible(false)
            .default_width(560.0)
            .default_height(500.0)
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
                    let frame = self
                        .thumbs
                        .iter()
                        .find(|(s, _)| *s == card.source)
                        .and_then(|(_, t)| match t {
                            Thumb::Ready(frames) if !frames.is_empty() => {
                                animated |= frames.len() > 1;
                                Some(frames[tick as usize % frames.len()].id())
                            }
                            _ => None,
                        });
                    if let Some(a) = card_ui(ui, card, frame, &mut remove, notes) {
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
        if animated {
            let next = (tick + 1.0) * FRAME_SECONDS - now;
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(next.clamp(0.05, 2.0)));
        }
        if let Some(path) = remove {
            self.files
                .retain(|c| c.source != Source::File(path.clone()));
            self.thumbs
                .retain(|(s, _)| *s != Source::File(path.clone()));
        }
        if !open || matches!(action, PickerAction::Start(_)) {
            self.open = false;
        }
        action
    }
}

/// A thumbnail's size on its card, in points.
const THUMB_POINTS: egui::Vec2 =
    egui::vec2(THUMB_SIZE[0] as f32 * 0.75, THUMB_SIZE[1] as f32 * 0.75);

fn card_ui(
    ui: &mut egui::Ui,
    card: &Card,
    thumb: Option<egui::TextureId>,
    remove: &mut Option<PathBuf>,
    notes: &mut bool,
) -> Option<PickerAction> {
    let mut action = None;
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match &card.checked {
                Ok(s) => {
                    ui.horizontal_top(|ui| {
                        match thumb {
                            Some(id) => {
                                ui.add(egui::Image::new((id, THUMB_POINTS)).corner_radius(4.0));
                            }
                            None => {
                                let (rect, _) =
                                    ui.allocate_exact_size(THUMB_POINTS, egui::Sense::hover());
                                ui.painter()
                                    .rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
                            }
                        }
                        ui.vertical(|ui| summary_ui(ui, card, s, notes, &mut action));
                    });
                }
                Err(errors) => errors_ui(ui, card, errors, remove),
            }
        });
    ui.add_space(6.0);
    action
}

/// A playable demo's title, description and buttons.
fn summary_ui(
    ui: &mut egui::Ui,
    card: &Card,
    s: &Summary,
    notes: &mut bool,
    action: &mut Option<PickerAction>,
) {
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
            *action = Some(PickerAction::Start(card.source.clone()));
        }
        if s.showcase
            && ui
                .button("Save as movie…")
                .on_hover_text("The whole show as an MP4, or PNG frames")
                .clicked()
        {
            *action = Some(PickerAction::SaveMovie(
                card.source.clone(),
                s.title.clone(),
                s.seconds,
            ));
        }
        if s.showcase && s.notes {
            ui.checkbox(notes, "Notes panel")
                .on_hover_text("What's happening, beside the show (N)");
        }
        if let Source::File(path) = &card.source {
            ui.label(RichText::new(file_name(path)).small().weak());
        }
    });
}

/// Why a demo cannot start.
fn errors_ui(ui: &mut egui::Ui, card: &Card, errors: &[DemoError], remove: &mut Option<PathBuf>) {
    let name = match &card.source {
        Source::Bundled(id) => (*id).to_string(),
        Source::File(path) => file_name(path),
    };
    ui.label(RichText::new(name).strong());
    ui.label(
        RichText::new("This demo has mistakes and cannot start:").color(ui.visuals().warn_fg_color),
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
