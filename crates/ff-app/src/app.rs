// SPDX-License-Identifier: GPL-3.0-or-later

//! The application shell: toolbar, docked panels, status bar.

use eframe::egui::{self, RichText, Theme};
use egui_dock::{DockArea, DockState, NodeIndex, Style as DockStyle, TabViewer};
use ff_color::Mapping;
use ff_core::{PrecisionMode, View, Viewport};

use crate::canvas::{canvas_ui, CanvasInfo, CanvasRenderer};
use crate::document::Document;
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
    renderer: Option<CanvasRenderer>,
    gpu_error: Option<String>,
    canvas: CanvasInfo,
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
    /// Builds the app on eframe's wgpu device.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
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
        Self {
            dock: default_dock(),
            doc: Document::default(),
            renderer,
            gpu_error,
            canvas: CanvasInfo::default(),
        }
    }

    fn reset_view(&mut self) {
        self.doc.view = View::MANDELBROT_DEFAULT;
    }

    fn zoom_centre(&mut self, factor: f64) {
        let c = self.doc.view.center;
        self.doc.view.zoom_about(c, factor);
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.label(RichText::new("Fractal Forge").strong());
            ui.separator();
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
            let viewport = Viewport::new(
                self.doc.view,
                self.canvas.size_px[0],
                self.canvas.size_px[1],
            );
            if PrecisionMode::recommended(&viewport) == PrecisionMode::F32 {
                ui.label(mono("f32".to_owned()))
                    .on_hover_text("Precision mode. Perturbation for deep zoom arrives in M4.");
            } else {
                ui.label(mono("f32 · precision limit".to_owned()).color(theme::colors::ACCENT2))
                    .on_hover_text(
                        "f32 cannot resolve this depth: pixels will look blocky. \
                         Deep zoom with perturbation arrives in milestone M4.",
                    );
            }
            ui.separator();
            if let Some(r) = &self.renderer {
                match r.last_gpu_ms {
                    Some(ms) => ui.label(mono(format!("frame {ms:.1} ms"))),
                    None => ui.label(mono("frame —".to_owned())),
                }
                .on_hover_text("GPU time of the last render (iterate + color passes)");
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
        if !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Home)) {
            self.reset_view();
        }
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

        let mut viewer = Viewer {
            doc: &mut self.doc,
            renderer: self.renderer.as_mut(),
            gpu_error: self.gpu_error.as_deref(),
            canvas: &mut self.canvas,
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
    }
}

struct Viewer<'a> {
    doc: &'a mut Document,
    renderer: Option<&'a mut CanvasRenderer>,
    gpu_error: Option<&'a str>,
    canvas: &'a mut CanvasInfo,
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
            Tab::Library => library_ui(ui),
            Tab::Inspector => inspector_ui(ui, self.doc),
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

fn soon(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).weak().italics());
}

fn library_ui(ui: &mut egui::Ui) {
    ui.add_space(4.0);
    egui::CollapsingHeader::new("Classic types")
        .default_open(true)
        .show(ui, |ui| {
            let _ = ui
                .selectable_label(true, "mandel")
                .on_hover_text("The Mandelbrot set");
            soon(ui, "julia, burning ship, newton… in M1");
        });
    egui::CollapsingHeader::new("Formula files (.frm)")
        .default_open(true)
        .show(ui, |ui| soon(ui, "Arrive in M1"));
    egui::CollapsingHeader::new("Parameter files (.par)")
        .default_open(true)
        .show(ui, |ui| soon(ui, "Arrive in M3"));
    egui::CollapsingHeader::new("L-systems, IFS, attractors")
        .default_open(false)
        .show(ui, |ui| soon(ui, "Arrive in M6"));
    egui::CollapsingHeader::new("Bookmarks and history")
        .default_open(false)
        .show(ui, |ui| soon(ui, "Arrive in M5"));
}

fn inspector_ui(ui: &mut egui::Ui, doc: &mut Document) {
    ui.add_space(4.0);
    egui::CollapsingHeader::new("Parameters")
        .default_open(true)
        .show(ui, |ui| {
            egui::Grid::new("params").num_columns(2).show(ui, |ui| {
                ui.label("Type");
                ui.label("mandel");
                ui.end_row();
                ui.label("Max iterations")
                    .on_hover_text("Drag to scrub, or type a value");
                ui.add(
                    egui::DragValue::new(&mut doc.base_max_iter)
                        .speed(5.0)
                        .range(16..=1_000_000),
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
                ui.label("Bailout");
                ui.label("|z|² > 10⁶");
                ui.end_row();
            });
        });
    egui::CollapsingHeader::new("Location")
        .default_open(true)
        .show(ui, |ui| {
            let step = 1e-3 / doc.view.mag;
            let decimals = (doc.view.mag.log10().max(0.0) as usize) + 6;
            egui::Grid::new("location").num_columns(2).show(ui, |ui| {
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
        .show(ui, |ui| {
            egui::Grid::new("coloring").num_columns(2).show(ui, |ui| {
                ui.label("Mapping");
                egui::ComboBox::from_id_salt("mapping")
                    .selected_text(match doc.colors.mapping {
                        Mapping::LogSmooth => "Log smooth",
                        Mapping::Smooth => "Smooth",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut doc.colors.mapping, Mapping::LogSmooth, "Log smooth");
                        ui.selectable_value(&mut doc.colors.mapping, Mapping::Smooth, "Smooth");
                    });
                ui.end_row();
                ui.label("Density");
                ui.add(egui::Slider::new(&mut doc.colors.density, 0.01..=4.0).logarithmic(true));
                ui.end_row();
                ui.label("Offset");
                ui.add(egui::Slider::new(&mut doc.colors.offset, 0.0..=1.0));
                ui.end_row();
            });
            soon(ui, "Recoloring never re-iterates. Palettes, cycling and inside/outside modes arrive in M2.");
        });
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
