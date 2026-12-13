// SPDX-License-Identifier: GPL-3.0-or-later

//! The application shell: toolbar, docked panels, status bar.

use std::path::PathBuf;

use eframe::egui::{self, RichText, Theme};
use egui_dock::{DockArea, DockState, NodeIndex, Style as DockStyle, TabViewer};
use ff_core::ir::{BailoutTest, Func};
use ff_core::{Location, PrecisionMode};

use crate::canvas::{canvas_ui, CanvasInfo, CanvasRenderer};
use crate::colors::ColorTools;
use crate::document::{Document, Source};
use crate::library::{Library, LibraryAction, Message};
use crate::saving::{save_image_dialog, SaveDialog};
use crate::settings::Settings;
use crate::theme;

/// The dockable panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    /// The fractal.
    Canvas,
    /// Fractal types, files, bookmarks and history.
    Library,
    /// Parameters, location and coloring.
    Inspector,
}

impl Tab {
    fn title(self) -> &'static str {
        match self {
            Self::Canvas => "Canvas",
            Self::Library => "Library",
            Self::Inspector => "Inspector",
        }
    }
}

/// The default layout: library left, canvas centre, inspector right.
pub fn default_dock() -> DockState<Tab> {
    let mut dock = DockState::new(vec![Tab::Canvas]);
    let surface = dock.main_surface_mut();
    // The fraction is the share of the left (or top) side of the split.
    let [canvas, _library] = surface.split_left(NodeIndex::root(), 0.16, vec![Tab::Library]);
    surface.split_right(canvas, 0.77, vec![Tab::Inspector]);
    dock
}

/// Fractal Forge's eframe application.
pub struct ForgeApp {
    dock: DockState<Tab>,
    doc: Document,
    library: Library,
    renderer: Option<CanvasRenderer>,
    gpu_error: Option<String>,
    canvas: CanvasInfo,
    colors: ColorTools,
    settings: Settings,
    save: SaveDialog,
    /// Show the first-run question about a Fractint folder.
    welcome: bool,
}

impl std::fmt::Debug for ForgeApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ForgeApp")
            .field("doc", &self.doc)
            .field("renderer", &self.renderer)
            .finish_non_exhaustive()
    }
}

impl ForgeApp {
    /// Builds the app on eframe's wgpu device, opening `file` (and its entry
    /// `entry`) if given.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        file: Option<PathBuf>,
        entry: Option<String>,
    ) -> Self {
        theme::install(&cc.egui_ctx);
        let (renderer, gpu_error) = match cc.wgpu_render_state.as_ref() {
            Some(rs) => {
                let compute = rs
                    .adapter
                    .get_downlevel_capabilities()
                    .flags
                    .contains(eframe::wgpu::DownlevelFlags::COMPUTE_SHADERS);
                if compute {
                    (Some(CanvasRenderer::new(rs)), None)
                } else {
                    let name = rs.adapter.get_info().name;
                    (None, Some(format!("GPU `{name}` lacks compute shaders")))
                }
            }
            None => (None, Some("eframe started without wgpu".to_owned())),
        };
        if let Some(r) = &renderer {
            log::info!("GPU: {}", r.adapter_summary());
        }
        let settings = Settings::load();
        let mut library = Library::default();
        for folder in &settings.library_folders {
            library.add_folder(folder.clone());
        }
        let mut app = Self {
            dock: default_dock(),
            doc: Document::default(),
            library,
            renderer,
            gpu_error,
            canvas: CanvasInfo::default(),
            colors: ColorTools::default(),
            welcome: !settings.asked_for_fractint_folder,
            settings,
            save: SaveDialog::default(),
        };
        if let Some(file) = file {
            match entry {
                Some(entry) => app
                    .library
                    .open_and_apply(&file, Some(&entry), &mut app.doc),
                None => app.library.open_file(&file, &mut app.doc),
            }
        }
        app
    }

    /// Asks for a folder and adds it to the Library and the settings.
    fn add_folder_dialog(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_title("Choose a folder of Fractint files")
            .pick_folder();
        if let Some(dir) = picked {
            self.add_folder(dir);
        }
    }

    fn add_folder(&mut self, dir: PathBuf) {
        self.library.add_folder(dir.clone());
        if !self.settings.library_folders.contains(&dir) {
            self.settings.library_folders.push(dir);
        }
        self.save_settings();
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save() {
            log::warn!("could not save settings: {e}");
        }
    }

    fn library_action(&mut self, action: LibraryAction) {
        match action {
            LibraryAction::None => {}
            LibraryAction::AddFolder => self.add_folder_dialog(),
            LibraryAction::Reindex(dir) => {
                self.library.folders.retain(|f| f.root != dir);
                self.library.add_folder(dir);
            }
            LibraryAction::RemoveFolder(dir) => {
                self.library.folders.retain(|f| f.root != dir);
                self.settings.library_folders.retain(|f| *f != dir);
                self.save_settings();
            }
        }
    }

    /// The first-run question: where is the user's Fractint folder?
    fn welcome_window(&mut self, ctx: &egui::Context) {
        if !self.welcome {
            return;
        }
        let mut answered = None;
        egui::Window::new("Welcome to Fractal Forge")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.label(
                    "Do you have a Fractint or Iterated Dynamics folder? Fractal Forge \
                     lists every .par, .frm, .map, .l and .ifs file in it in the Library, \
                     so your old images are a click away.",
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("📁 Choose my Fractint folder…").clicked() {
                        answered = Some(true);
                    }
                    if ui.button("Not now").clicked() {
                        answered = Some(false);
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("You can add folders later from the Library panel.")
                        .weak()
                        .small(),
                );
            });
        if let Some(choose) = answered {
            self.welcome = false;
            self.settings.asked_for_fractint_folder = true;
            self.save_settings();
            if choose {
                self.add_folder_dialog();
            }
        }
    }

    fn save_image(&mut self) {
        let message = save_image_dialog(&self.doc, self.renderer.as_ref(), &mut self.settings);
        if let Some(m) = message {
            self.library.message = Some(Message::Info(m));
        }
    }

    fn reset_view(&mut self) {
        let corners = match &self.doc.source {
            Source::Builtin(t) => t.corners,
            Source::Formula { .. } => ff_formats::resolve::FORMULA_CORNERS,
        };
        self.doc.view = Location::Corners {
            corners,
            third: None,
        }
        .view();
    }

    fn open_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            let path = file.path().to_path_buf();
            if path.as_os_str().is_empty() {
                continue;
            }
            if path.is_dir() {
                self.add_folder(path);
            } else {
                self.library.open_file(&path, &mut self.doc);
            }
        }
    }

    fn zoom_centre(&mut self, factor: f64) {
        let c = self.doc.view.center;
        self.doc.view.zoom_about(c, factor);
    }

    fn open_dialog(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_title("Open a Fractint file or a saved image")
            .add_filter(
                "Fractint files and images",
                &["par", "frm", "map", "png", "PAR", "FRM", "MAP", "PNG"],
            )
            .add_filter("All files", &["*"])
            .pick_file();
        if let Some(path) = picked {
            self.library.open_file(&path, &mut self.doc);
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.label(RichText::new("Fractal Forge").strong());
            ui.separator();
            if ui
                .button("📂 Open…")
                .on_hover_text(
                    "Open a .par or .frm file (Ctrl/Cmd+O); its entries appear in the Library",
                )
                .clicked()
            {
                self.open_dialog();
            }
            ui.menu_button("💾 Save", |ui| {
                if ui
                    .button("Parameters (.par)…")
                    .on_hover_text("Save this image as a .par entry (Ctrl/Cmd+S)")
                    .clicked()
                {
                    self.save.open_for(&self.doc, &self.settings);
                    ui.close();
                }
                if ui
                    .button("Image (PNG)…")
                    .on_hover_text(
                        "Save the canvas as a PNG with its parameters inside (Ctrl/Cmd+Shift+S)",
                    )
                    .clicked()
                {
                    ui.close();
                    self.save_image();
                }
            });
            if ui
                .button("⟲ Reset view")
                .on_hover_text("Back to the default view (Home)")
                .clicked()
            {
                self.reset_view();
            }
            if ui.button("＋").on_hover_text("Zoom in 2× (PgUp)").clicked() {
                self.zoom_centre(2.0);
            }
            if ui
                .button("－")
                .on_hover_text("Zoom out 2× (PgDn)")
                .clicked()
            {
                self.zoom_centre(0.5);
            }
            if let Some(other) = self.doc.counterpart() {
                if ui
                    .button(format!("⇄ {}", other.name))
                    .on_hover_text("Mandelbrot/Julia toggle, using the point at the centre (Space)")
                    .clicked()
                {
                    self.doc.toggle_julia();
                }
            }
            ui.separator();
            ui.label(
                RichText::new(
                    "Wheel or pinch: zoom   Drag or two fingers: pan   Double-click: zoom in",
                )
                .weak()
                .small(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let dark = ui.ctx().theme() == Theme::Dark;
                let label = if dark { "☀ Light" } else { "☾ Dark" };
                if ui.button(label).on_hover_text("Switch theme").clicked() {
                    ui.ctx()
                        .set_theme(if dark { Theme::Light } else { Theme::Dark });
                }
            });
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        let mono = |s: String| RichText::new(s).monospace();
        ui.horizontal_centered(|ui| {
            match self.canvas.cursor {
                Some(c) => ui.label(mono(format!("x {:+.10}  y {:+.10}", c.re, c.im))),
                None => ui.label(mono("x —  y —".to_owned())),
            };
            ui.separator();
            ui.label(mono(format!("mag 10^{:.2}", self.doc.view.mag_exponent())));
            ui.separator();
            ui.label(mono(format!("iter {}", self.doc.max_iter())));
            ui.separator();
            match &self.renderer {
                Some(r) => precision_label(ui, r),
                None => {
                    ui.label(mono("f32".to_owned()));
                }
            }
            ui.separator();
            if let Some(r) = &self.renderer {
                match r.last_gpu_ms {
                    Some(ms) => ui.label(mono(format!("frame {ms:.1} ms"))),
                    None => ui.label(mono("frame —".to_owned())),
                }
                .on_hover_text(format!(
                    "GPU time of the last render (iterate + color passes). \
                     Iterate passes so far: {}; recoloring and cycling add none.",
                    r.iterate_dispatches()
                ));
                ui.separator();
                let [w, h] = r.rendered_size;
                ui.label(mono(format!("{w}×{h}")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(mono(format!("GPU: {}", r.adapter_summary())));
                });
            }
        });
    }
}

impl eframe::App for ForgeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let dt = ui.input(|i| i.stable_dt);
        self.colors.frame(ui.ctx(), &mut self.doc, dt);
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O)) {
            self.open_dialog();
        }
        let shift_command = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        if ui.input_mut(|i| i.consume_key(shift_command, egui::Key::S)) {
            self.save_image();
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
            self.save.open_for(&self.doc, &self.settings);
        }
        if self.library.poll() {
            // Indexing runs in the background: look again soon.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        if !ui.ctx().egui_wants_keyboard_input() {
            if ui.input(|i| i.key_pressed(egui::Key::Home)) {
                self.reset_view();
            }
            if ui.input(|i| i.key_pressed(egui::Key::Space)) {
                self.doc.toggle_julia();
            }
        }
        self.open_dropped_files(ui.ctx());
        let bar = egui::Frame::new()
            .fill(theme::bar_fill(ui.ctx()))
            .inner_margin(egui::Margin::symmetric(10, 4));
        egui::Panel::top("toolbar")
            .frame(bar)
            .exact_size(34.0)
            .show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status")
            .frame(bar)
            .exact_size(26.0)
            .show(ui, |ui| self.status_bar(ui));

        self.colors.editor_window(ui.ctx(), &mut self.doc);
        if let Some(m) = self.save.ui(ui.ctx(), &mut self.doc, &mut self.settings) {
            self.library.message = Some(Message::Info(m));
        }
        self.welcome_window(ui.ctx());
        let mut library_action = LibraryAction::None;
        let mut viewer = Viewer {
            doc: &mut self.doc,
            library: &mut self.library,
            library_action: &mut library_action,
            renderer: self.renderer.as_mut(),
            gpu_error: self.gpu_error.as_deref(),
            canvas: &mut self.canvas,
            colors: &mut self.colors,
        };
        let style = DockStyle::from_egui(ui.style().as_ref());
        egui::CentralPanel::no_frame().show(ui, |ui| {
            DockArea::new(&mut self.dock)
                .style(style)
                .show_close_buttons(false)
                .show_leaf_close_all_buttons(false)
                .show_leaf_collapse_buttons(false)
                .show_inside(ui, &mut viewer);
        });
        self.library_action(library_action);
    }
}

struct Viewer<'a> {
    doc: &'a mut Document,
    library: &'a mut Library,
    library_action: &'a mut LibraryAction,
    renderer: Option<&'a mut CanvasRenderer>,
    gpu_error: Option<&'a str>,
    canvas: &'a mut CanvasInfo,
    colors: &'a mut ColorTools,
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::unique(("ff-dock-tab", *tab))
    }

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        match tab {
            Tab::Canvas => {
                *self.canvas =
                    canvas_ui(ui, self.doc, self.renderer.as_deref_mut(), self.gpu_error);
            }
            Tab::Library => {
                let action = self.library.ui(ui, self.doc);
                if action != LibraryAction::None {
                    *self.library_action = action;
                }
            }
            Tab::Inspector => {
                self.library.message_ui(ui);
                inspector_ui(ui, self.doc, self.colors);
            }
        }
    }

    fn is_closeable(&self, _tab: &Tab) -> bool {
        false
    }

    fn clear_background(&self, tab: &Tab) -> bool {
        *tab != Tab::Canvas
    }

    fn scroll_bars(&self, tab: &Tab) -> [bool; 2] {
        match tab {
            Tab::Canvas => [false, false],
            _ => [false, true],
        }
    }
}

/// Magnification from which the inspector shows the centre as full-precision
/// text instead of `f64` fields.
const DEEP_CENTER_MAG: f64 = 1e12;

fn inspector_ui(ui: &mut egui::Ui, doc: &mut Document, colors: &mut ColorTools) {
    ui.add_space(4.0);
    egui::CollapsingHeader::new("Parameters")
        .default_open(true)
        .show(ui, |ui| parameters_ui(ui, doc));
    egui::CollapsingHeader::new("Location")
        .default_open(true)
        .show(ui, |ui| {
            let step = 1e-3 / doc.view.mag;
            // f64 holds about 17 digits; deeper centres show at full precision.
            let decimals = ((doc.view.mag.log10().max(0.0) as usize) + 6).min(17);
            let deep = doc.view.mag >= DEEP_CENTER_MAG;
            egui::Grid::new("location").num_columns(2).show(ui, |ui| {
                if deep {
                    doc.sync_precise_center();
                    let digits = doc.view.mag.log10() as usize + 8;
                    let x = doc.precise_center.re.to_decimal(digits);
                    let y = doc.precise_center.im.to_decimal(digits);
                    for (name, value) in [("Center x", x), ("Center y", y)] {
                        ui.label(name);
                        let short = if value.len() > 28 {
                            format!("{}…{}", &value[..14], &value[value.len() - 10..])
                        } else {
                            value.clone()
                        };
                        ui.label(RichText::new(short).monospace())
                            .on_hover_text(format!("{value}\n\n{} digits", value.len()));
                        ui.end_row();
                    }
                } else {
                    ui.label("Center x");
                    ui.add(
                        egui::DragValue::new(&mut doc.view.center.re)
                            .speed(step)
                            .max_decimals(decimals),
                    );
                    ui.end_row();
                    ui.label("Center y");
                    ui.add(
                        egui::DragValue::new(&mut doc.view.center.im)
                            .speed(step)
                            .max_decimals(decimals),
                    );
                    ui.end_row();
                }
                ui.label("Magnification");
                let mut exponent = doc.view.mag.log10();
                let changed = ui
                    .add(
                        egui::DragValue::new(&mut exponent)
                            .speed(0.01)
                            .range(ff_core::view::MIN_MAG.log10()..=300.0)
                            .prefix("10^")
                            .fixed_decimals(2),
                    )
                    .changed();
                if changed {
                    doc.view.mag = 10f64.powf(exponent);
                }
                ui.end_row();
            });
            if ui
                .button("Copy as center-mag")
                .on_hover_text("Copies the location in Fractint .par syntax")
                .clicked()
            {
                ui.ctx().copy_text(doc.center_mag());
            }
        });
    egui::CollapsingHeader::new("Coloring")
        .default_open(true)
        .show(ui, |ui| colors.inspector_ui(ui, doc));
}

fn parameters_ui(ui: &mut egui::Ui, doc: &mut Document) {
    let builtin = doc.builtin();
    egui::Grid::new("params").num_columns(2).show(ui, |ui| {
        ui.label("Type");
        ui.label(RichText::new(doc.title()).strong());
        ui.end_row();

        // p1..p3 for built-in types (only those the type uses), p1..p5 for formulas.
        let labels: Vec<(usize, String)> = match builtin {
            Some(t) => (0..6)
                .filter(|&i| !t.params[i].is_empty())
                .map(|i| (i, t.params[i].to_string()))
                .collect(),
            None => (0..10)
                .map(|i| {
                    (
                        i,
                        format!("p{} ({})", i / 2 + 1, if i % 2 == 0 { "re" } else { "im" }),
                    )
                })
                .collect(),
        };
        for (i, label) in labels {
            ui.label(label);
            let c = &mut doc.params.p[i / 2];
            let v = if i % 2 == 0 { &mut c.re } else { &mut c.im };
            ui.add(egui::DragValue::new(v).speed(0.001).max_decimals(12));
            ui.end_row();
        }

        for slot in 0..doc.fn_count().min(4) {
            ui.label(format!("fn{}", slot + 1));
            let current = doc.params.fns[slot];
            egui::ComboBox::from_id_salt(("fn", slot))
                .selected_text(current.name())
                .show_ui(ui, |ui| {
                    for f in Func::FN_CHOICES {
                        ui.selectable_value(&mut doc.params.fns[slot], f, f.name());
                    }
                });
            ui.end_row();
        }

        // User formulas test for escape themselves unless they call `bailtest`.
        let uses_bailout = builtin.is_some() || doc.program().uses_bailtest();
        if uses_bailout {
            ui.label("Bailout");
            ui.add(
                egui::DragValue::new(&mut doc.params.bailout)
                    .speed(0.5)
                    .range(1.0..=1e12),
            );
            ui.end_row();
        }
        if uses_bailout && builtin.is_none_or(|t| t.bailout_tests) {
            ui.label("Bailout test");
            egui::ComboBox::from_id_salt("bailoutest")
                .selected_text(doc.params.bailout_test.name())
                .show_ui(ui, |ui| {
                    for t in BailoutTest::ALL {
                        ui.selectable_value(&mut doc.params.bailout_test, t, t.name());
                    }
                });
            ui.end_row();
        }

        ui.label("Max iterations")
            .on_hover_text("Drag to scrub, or type a value");
        ui.add(
            egui::DragValue::new(&mut doc.base_max_iter)
                .speed(5.0)
                .range(2..=10_000_000),
        );
        ui.end_row();
        ui.label("");
        ui.checkbox(&mut doc.auto_max_iter, "Scale with depth")
            .on_hover_text("Raise max iterations as you zoom in");
        ui.end_row();
        if doc.auto_max_iter {
            ui.label("In use");
            ui.label(doc.max_iter().to_string());
            ui.end_row();
        }
    });
    if let Some(t) = builtin {
        if ui
            .button("Reset parameters")
            .on_hover_text("Back to the type's defaults")
            .clicked()
        {
            let fns = doc.params.fns;
            doc.params = t.default_params();
            doc.params.fns = fns;
        }
    }
}

/// The status-bar label for the arithmetic of the image on screen.
fn precision_label(ui: &mut egui::Ui, r: &CanvasRenderer) {
    let mono = |s: String| RichText::new(s).monospace();
    if let Some(notice) = &r.notice {
        ui.label(mono("f32 · precision limit".to_owned()).color(theme::colors::ACCENT2))
            .on_hover_text(notice.as_str());
        return;
    }
    let name = match r.precision {
        PrecisionMode::F32 | PrecisionMode::CpuBignum => {
            ui.label(mono("f32".to_owned())).on_hover_text(
                "Plain f32 iteration. Deeper views switch to perturbation by themselves.",
            );
            return;
        }
        PrecisionMode::PerturbationF32 => "perturbation",
        PrecisionMode::PerturbationFloatExp => "floatexp",
    };
    let detail = match &r.deep_status {
        Some(d) if !d.finished => format!(" · {:.0}%", d.progress * 100.0),
        Some(d) => {
            let refs = if d.references > 1 {
                format!(" · {} refs", d.references)
            } else {
                String::new()
            };
            format!(" · {:.2} s{refs}", d.seconds)
        }
        None => String::new(),
    };
    ui.label(mono(format!("{name}{detail}")).color(theme::colors::ACCENT2))
        .on_hover_text(
            "Deep zoom by perturbation: one reference orbit at full precision on the CPU, \
             every pixel as a small difference from it on the GPU (f32 differences, or \
             floatexp ones past about 1e-25 per pixel). Glitched pixels get extra references.",
        );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_dock_has_three_tabs() {
        let dock = default_dock();
        let mut tabs: Vec<Tab> = dock.iter_all_tabs().map(|(_, t)| *t).collect();
        tabs.sort_by_key(|t| t.title());
        assert_eq!(tabs, vec![Tab::Canvas, Tab::Inspector, Tab::Library]);
    }
}
