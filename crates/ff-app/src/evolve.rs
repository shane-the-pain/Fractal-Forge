// SPDX-License-Identifier: GPL-3.0-or-later

//! The evolver: a grid of variations on the image. Pick the one you like
//! and the next generation grows from it, which explores parameter space
//! faster than nudging numbers one at a time. The image the generation came
//! from stays in the first cell, so it can always be kept.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use eframe::egui::{self, RichText};
use eframe::egui_wgpu::wgpu;
use ff_color::{Palette, RandomStyle};
use ff_core::drawn::Drawn;
use ff_core::ir::Predef;
use ff_core::{Complex, FeComplex, Func, View};

use crate::document::{Document, Source};
use crate::export::Renderer;

/// What the evolver may change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Genes {
    /// The type's parameters (`p1`..`p5`, attractor coefficients).
    pub params: bool,
    /// `fn1`..`fn4`.
    pub functions: bool,
    /// Centre and magnification.
    pub location: bool,
    /// Density, offset and now and then a new palette.
    pub colors: bool,
}

impl Default for Genes {
    fn default() -> Self {
        Self {
            params: true,
            functions: true,
            location: false,
            colors: true,
        }
    }
}

/// SplitMix64: small, fast and good enough to pick variations.
#[derive(Clone, Debug)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Standard normal (Box-Muller).
    fn normal(&mut self) -> f64 {
        let u = self.unit().max(1e-12);
        let v = self.unit();
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Attractor parameters worth varying: the coefficients, not step sizes
/// or point counts, which change cost rather than shape.
fn varies(label: &str) -> bool {
    label.len() == 1 || label == "Angle" || label == "Constant"
}

/// Moves `v` by a random step that grows with `strength` and with `v`.
fn nudge(v: f64, strength: f64, rng: &mut Rng, scale: f64) -> f64 {
    let out = v + rng.normal() * strength * scale * (v.abs() + 0.2);
    if out.is_finite() {
        out
    } else {
        v
    }
}

fn mutate_params(d: &mut Document, s: f64, rng: &mut Rng) {
    match &d.source {
        Source::Builtin(t) => {
            for i in (0..6).filter(|&i| !t.params[i].is_empty()) {
                let c = &mut d.params.p[i / 2];
                let v = if i % 2 == 0 { &mut c.re } else { &mut c.im };
                *v = nudge(*v, s, rng, 0.6);
            }
        }
        Source::Formula { program, .. } => {
            let used: Vec<usize> = [Predef::P1, Predef::P2, Predef::P3, Predef::P4, Predef::P5]
                .iter()
                .enumerate()
                .filter(|(_, p)| program.predef(**p).is_some())
                .map(|(k, _)| k)
                .collect();
            for k in used {
                let c = d.params.p[k];
                d.params.p[k] = Complex::new(nudge(c.re, s, rng, 0.6), nudge(c.im, s, rng, 0.6));
            }
        }
        Source::Drawn(Drawn::Attractor(t)) => {
            let t = *t;
            let mut p = d.drawn_params();
            for (i, label) in t.params.iter().enumerate() {
                if varies(label) {
                    p[i] = nudge(p[i], s, rng, 0.08);
                }
            }
            d.set_drawn_params(p);
        }
        // An L-system's order and an IFS's coloring are choices, not
        // shapes to vary.
        Source::Drawn(_) => {}
    }
}

/// A variation on `doc`. `strength` (0 to 1) scales every change; `seed`
/// picks them, so the same seed gives the same variation.
pub fn mutate(doc: &Document, genes: Genes, strength: f64, seed: u64) -> Document {
    let mut rng = Rng(seed);
    let s = if strength.is_finite() {
        strength.clamp(0.01, 1.0)
    } else {
        0.3
    };
    let mut d = doc.clone();
    if genes.params {
        mutate_params(&mut d, s, &mut rng);
    }
    if genes.functions {
        for slot in 0..d.fn_count().min(4) {
            if rng.unit() < 0.1 + 0.5 * s {
                d.params.fns[slot] = Func::FN_CHOICES[rng.below(Func::FN_CHOICES.len())];
            }
        }
    }
    if genes.location {
        d.sync_precise_center();
        let h = d.view.frame_height();
        let shift = Complex::new(rng.normal(), rng.normal()).scale(0.2 * s * h);
        let mag = (d.view.mag * 2f64.powf(rng.normal() * 1.5 * s))
            .clamp(ff_core::view::MIN_MAG, ff_core::MAX_MAG);
        d.precise_center = d.precise_center.offset(FeComplex::from_complex(shift));
        d.view = View {
            center: d.precise_center.to_complex(),
            mag,
        };
        d.sync_precise_center();
    }
    if genes.colors {
        d.colors.density =
            (d.colors.density * 2f32.powf((rng.normal() * 0.7 * s) as f32)).clamp(0.01, 100.0);
        d.colors.offset = (d.colors.offset + (rng.normal() * 0.3 * s) as f32).rem_euclid(1.0);
        if rng.unit() < 0.05 + 0.35 * s {
            let len = d.palette.len().max(2);
            let style = if rng.unit() < 0.75 {
                RandomStyle::Smooth
            } else {
                RandomStyle::Banded
            };
            d.set_palette("random", Palette::random(rng.next(), style, len));
        }
    }
    d
}

/// One generation: the parent first, then `count - 1` variations of it.
pub fn generation(
    parent: &Document,
    count: usize,
    genes: Genes,
    strength: f64,
    seed: u64,
) -> Vec<Document> {
    let mut rng = Rng(seed);
    let mut out = Vec::with_capacity(count);
    out.push(parent.clone());
    while out.len() < count {
        out.push(mutate(parent, genes, strength, rng.next()));
    }
    out
}

/// Thumbnail size in pixels.
const THUMB: [u32; 2] = [192, 144];

/// Renders `docs` as thumbnails, one at a time, sending each as it is done.
fn render_thumbnails(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    docs: &[Document],
    cancel: &AtomicBool,
    send: &mpsc::Sender<(usize, Result<egui::ColorImage, String>)>,
) {
    let Some(first) = docs.first() else { return };
    let mut renderer = Renderer::new(device, queue, &first.palette);
    let rows = std::sync::atomic::AtomicU32::new(0);
    for (i, doc) in docs.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let mut rgba: Vec<u8> = Vec::with_capacity((THUMB[0] * THUMB[1] * 4) as usize);
        let result = renderer
            .render(
                device,
                queue,
                doc,
                THUMB,
                (&rows, cancel),
                u64::MAX,
                &mut |pixels| {
                    rgba.extend(
                        pixels
                            .iter()
                            .flat_map(|p| [p[0], p[1], p[2], 1.0].map(ff_color::to_u8)),
                    );
                    Ok(())
                },
            )
            .map(|()| {
                egui::ColorImage::from_rgba_unmultiplied(
                    [THUMB[0] as usize, THUMB[1] as usize],
                    &rgba,
                )
            });
        if send.send((i, result)).is_err() {
            return;
        }
    }
}

struct Cell {
    doc: Document,
    texture: Option<egui::TextureHandle>,
    error: Option<String>,
}

/// The Evolver window.
pub struct Evolver {
    /// The window is open.
    pub open: bool,
    side: usize,
    strength: f64,
    genes: Genes,
    seed: u64,
    cells: Vec<Cell>,
    /// Stops the thumbnails of an old generation.
    cancel: Arc<AtomicBool>,
    results: Option<mpsc::Receiver<(usize, Result<egui::ColorImage, String>)>>,
}

impl Default for Evolver {
    fn default() -> Self {
        Self {
            open: false,
            side: 3,
            strength: 0.35,
            genes: Genes::default(),
            seed: 0x00C0_FFEE,
            cells: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            results: None,
        }
    }
}

impl std::fmt::Debug for Evolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Evolver")
            .field("open", &self.open)
            .field("side", &self.side)
            .field("cells", &self.cells.len())
            .finish_non_exhaustive()
    }
}

impl Evolver {
    /// Opens or closes the window; opening grows a generation from `doc`.
    pub fn toggle(&mut self, doc: &Document, rs: Option<&eframe::egui_wgpu::RenderState>) {
        self.open = !self.open;
        if self.open {
            self.breed(doc, rs);
        } else {
            self.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// A new generation from `parent`.
    fn breed(&mut self, parent: &Document, rs: Option<&eframe::egui_wgpu::RenderState>) {
        self.cancel.store(true, Ordering::Relaxed);
        self.seed = Rng(self.seed).next();
        let docs = generation(
            parent,
            self.side * self.side,
            self.genes,
            self.strength,
            self.seed,
        );
        self.cells = docs
            .iter()
            .map(|d| Cell {
                doc: d.clone(),
                texture: None,
                error: None,
            })
            .collect();
        self.results = None;
        let Some(rs) = rs else { return };
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        let (device, queue) = (rs.device.clone(), rs.queue.clone());
        let spawned = std::thread::Builder::new()
            .name("evolver".into())
            .spawn(move || render_thumbnails(&device, &queue, &docs, &cancel, &tx));
        if spawned.is_ok() {
            self.results = Some(rx);
        }
    }

    /// The window. Returns the image picked to replace the current one.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        doc: &Document,
        rs: Option<&eframe::egui_wgpu::RenderState>,
    ) -> Option<Document> {
        if !self.open {
            return None;
        }
        self.collect(ctx);
        let mut open = self.open;
        let mut picked = None;
        let mut rebreed = None;
        egui::Window::new("Evolver")
            .open(&mut open)
            .default_pos(ctx.content_rect().center())
            .pivot(egui::Align2::CENTER_CENTER)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("Click an image to take it; the next generation grows from it. The first image is the one they came from.");
                ui.horizontal(|ui| {
                    ui.label("Grid");
                    for side in 3..=5 {
                        if ui.selectable_label(self.side == side, format!("{side}×{side}")).clicked() && self.side != side {
                            self.side = side;
                            rebreed = Some(self.parent(doc));
                        }
                    }
                    ui.separator();
                    ui.label("Change");
                    ui.add(egui::Slider::new(&mut self.strength, 0.05..=1.0).show_value(false))
                        .on_hover_text("How far the variations stray from the first image");
                });
                ui.horizontal(|ui| {
                    ui.label("Vary");
                    ui.checkbox(&mut self.genes.params, "Parameters");
                    ui.checkbox(&mut self.genes.functions, "Functions");
                    ui.checkbox(&mut self.genes.location, "Location");
                    ui.checkbox(&mut self.genes.colors, "Colors");
                });
                ui.horizontal(|ui| {
                    if ui.button("New variations").clicked() {
                        rebreed = Some(self.parent(doc));
                    }
                    if ui
                        .button("From the current image")
                        .on_hover_text("Start again from the image in the window")
                        .clicked()
                    {
                        rebreed = Some(doc.clone());
                    }
                });
                ui.add_space(4.0);
                let size = egui::vec2(THUMB[0] as f32, THUMB[1] as f32) * 0.75;
                egui::Grid::new("evolver-grid")
                    .spacing([6.0, 6.0])
                    .show(ui, |ui| {
                        for (i, cell) in self.cells.iter().enumerate() {
                            let response = match (&cell.texture, &cell.error) {
                                (Some(t), _) => ui.add(
                                    egui::Image::new((t.id(), size))
                                        .sense(egui::Sense::click())
                                        .corner_radius(4.0),
                                ),
                                (None, Some(e)) => ui
                                    .add_sized(size, egui::Label::new(RichText::new("Could not render").weak().small()))
                                    .on_hover_text(e.as_str()),
                                (None, None) => ui.add_sized(size, egui::Spinner::new()),
                            };
                            let response = if i == 0 {
                                response.on_hover_text("The image these came from")
                            } else {
                                response.on_hover_text("Take this one")
                            };
                            if response.clicked() && cell.texture.is_some() {
                                picked = Some(cell.doc.clone());
                            }
                            if (i + 1) % self.side == 0 {
                                ui.end_row();
                            }
                        }
                    });
            });
        self.open = open;
        if !self.open {
            self.cancel.store(true, Ordering::Relaxed);
        }
        if let Some(p) = &picked {
            self.breed(p, rs);
        } else if let Some(p) = rebreed {
            self.breed(&p, rs);
        }
        picked
    }

    /// The image the current generation came from.
    fn parent(&self, doc: &Document) -> Document {
        self.cells
            .first()
            .map_or_else(|| doc.clone(), |c| c.doc.clone())
    }

    /// Takes in finished thumbnails.
    fn collect(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.results else { return };
        let mut pending = true;
        loop {
            match rx.try_recv() {
                Ok((i, result)) => {
                    if let Some(cell) = self.cells.get_mut(i) {
                        match result {
                            Ok(img) => {
                                cell.texture = Some(ctx.load_texture(
                                    format!("evolver-{i}"),
                                    img,
                                    egui::TextureOptions::LINEAR,
                                ))
                            }
                            Err(e) => cell.error = Some(e),
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    pending = false;
                    break;
                }
            }
        }
        if pending {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        } else {
            self.results = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_gpu::gpu;
    use ff_formula::builtins;

    fn julia() -> Document {
        let mut d = Document::default();
        let t = builtins::find("julia").unwrap();
        d.source = Source::Builtin(t);
        d.params = t.default_params();
        d
    }

    #[test]
    fn variations_are_repeatable_and_differ() {
        let doc = julia();
        let genes = Genes::default();
        let a = mutate(&doc, genes, 0.5, 7);
        assert_eq!(a, mutate(&doc, genes, 0.5, 7), "same seed, same variation");
        assert_ne!(a, mutate(&doc, genes, 0.5, 8));
        assert_ne!(a.params.p[0], doc.params.p[0], "the Julia parameter moves");
        assert_eq!(a.view, doc.view, "location is off by default");
        let g = generation(&doc, 9, genes, 0.5, 1);
        assert_eq!(g.len(), 9);
        assert_eq!(g[0], doc, "the parent comes first");
        for (i, d) in g.iter().enumerate().skip(1) {
            assert_ne!(*d, doc, "variation {i}");
        }
    }

    #[test]
    fn only_the_chosen_genes_change() {
        let doc = julia();
        let none = Genes {
            params: false,
            functions: false,
            location: false,
            colors: false,
        };
        assert_eq!(mutate(&doc, none, 1.0, 3), doc);
        let place = mutate(
            &doc,
            Genes {
                location: true,
                ..none
            },
            1.0,
            3,
        );
        assert_ne!(place.view, doc.view);
        assert_eq!(place.params, doc.params);
        assert_eq!(place.colors, doc.colors);
        assert_eq!(place.precise_center.to_complex(), place.view.center);
        let colors = mutate(
            &doc,
            Genes {
                colors: true,
                ..none
            },
            1.0,
            3,
        );
        assert_ne!(colors.colors, doc.colors);
        assert_eq!(colors.params, doc.params);
    }

    #[test]
    fn small_changes_stay_close() {
        let doc = julia();
        let genes = Genes {
            params: true,
            functions: false,
            location: false,
            colors: false,
        };
        for seed in 0..50 {
            let d = mutate(&doc, genes, 0.05, seed);
            let moved = (d.params.p[0] - doc.params.p[0]).norm();
            assert!(moved < 0.2, "seed {seed}: {moved}");
        }
    }

    #[test]
    fn functions_and_attractor_coefficients_vary() {
        let mut doc = Document::default();
        let t = builtins::find("fn*fn").unwrap();
        doc.source = Source::Builtin(t);
        doc.params = t.default_params();
        let changed = (0..20)
            .any(|seed| mutate(&doc, Genes::default(), 0.8, seed).params.fns != doc.params.fns);
        assert!(changed, "functions change sometimes");

        let lorenz = ff_core::attractor::find("lorenz").unwrap();
        let mut doc = Document::default();
        doc.set_drawn(Drawn::Attractor(lorenz));
        let d = mutate(&doc, Genes::default(), 0.8, 11);
        let (before, after) = (doc.drawn_params(), d.drawn_params());
        assert_eq!(before[0], after[0], "the time step stays");
        assert!(before[1..] != after[1..], "the coefficients move");
    }

    #[test]
    fn a_generation_renders_as_thumbnails() {
        let Some(ctx) = gpu() else { return };
        let docs = generation(&julia(), 4, Genes::default(), 0.4, 5);
        let (tx, rx) = mpsc::channel();
        render_thumbnails(&ctx.device, &ctx.queue, &docs, &AtomicBool::new(false), &tx);
        drop(tx);
        let got: Vec<(usize, Result<egui::ColorImage, String>)> = rx.iter().collect();
        assert_eq!(got.len(), 4);
        for (i, r) in got {
            let img = r.unwrap_or_else(|e| panic!("thumbnail {i}: {e}"));
            assert_eq!(img.width() * img.height(), (THUMB[0] * THUMB[1]) as usize);
            let first = img.pixels()[0];
            assert!(
                img.pixels().iter().any(|p| *p != first),
                "thumbnail {i} is blank"
            );
        }
    }
}
