// SPDX-License-Identifier: GPL-3.0-or-later

//! Exporting large images: the view is rendered again at the chosen size,
//! up to 16K, in strips of rows that fit in GPU memory, each streamed to
//! the PNG file as it is finished. The work runs on a thread of its own in
//! batches sized like the canvas's, so the window stays responsive.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Instant;

use eframe::egui::{self, RichText};
use eframe::egui_wgpu::wgpu;
use ff_color::{ColorFrame, ColorPass};
use ff_core::{FeComplex, PrecisionMode};
use ff_formats::png_meta;
use ff_render::{
    read_output_rgba, Band, BatchSizer, FormulaParams, FormulaPass, PerturbParams, PerturbPass,
    RenderTarget,
};

use crate::document::Document;
use crate::settings::Settings;

/// Largest export side, in pixels.
pub const MAX_SIDE: u32 = 16_384;

/// Glitch-correction rounds per strip of a deep export.
const MAX_CORRECTIONS: u32 = 16;

/// Most pixels rendered at once (one strip).
const STRIP_PIXELS: u64 = 8 << 20;

/// Size presets.
pub const PRESETS: [(&str, [u32; 2]); 5] = [
    ("HD 1920×1080", [1920, 1080]),
    ("4K 3840×2160", [3840, 2160]),
    ("8K 7680×4320", [7680, 4320]),
    ("16K 15360×8640", [15360, 8640]),
    ("Square 4096×4096", [4096, 4096]),
];

/// Rows per strip for an image `width` wide.
pub fn strip_rows(width: u32, height: u32, max_pixels: u64) -> u32 {
    let budget = STRIP_PIXELS.min(max_pixels).max(u64::from(width));
    let rows = (budget / u64::from(width.max(1))).max(1) as u32;
    rows.min(height).max(1)
}

/// Renders `doc` at `size` into the PNG file `path`, strip by strip.
/// `rows_done` counts finished rows; setting `cancel` stops early.
#[allow(clippy::too_many_arguments)]
pub fn export_png(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    doc: &Document,
    size: [u32; 2],
    path: &std::path::Path,
    rows_done: &AtomicU32,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let [w, h] = size;
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("{w}×{h} is outside 1 to {MAX_SIDE} pixels a side"));
    }
    let full = doc.formula_params(size);
    let max_pixels = RenderTarget::max_pixels(&device.limits());
    let rows_per_strip = strip_rows(w, h, max_pixels);
    let target = RenderTarget::new(device, w, rows_per_strip);
    let mut iterate = FormulaPass::new(device);
    let mut perturb = PerturbPass::new(device);
    let mut color = ColorPass::new(device, queue, &doc.palette);
    let frame = ColorFrame::for_params(&full.program);

    let mode = doc
        .precision
        .filter(|m| *m != PrecisionMode::CpuBignum)
        .unwrap_or_else(|| PrecisionMode::for_map(&full.map));
    let deep = matches!(
        mode,
        PrecisionMode::PerturbationF32 | PrecisionMode::PerturbationFloatExp
    );
    let type_name = doc.builtin().map_or("formula", |t| t.name);
    let shader = if deep {
        None
    } else {
        Some(
            iterate
                .shader(device, &doc.program(), &full.program)
                .map_err(|e| e.to_string())?,
        )
    };

    let comments = doc
        .origin
        .as_ref()
        .map(|o| o.comments.clone())
        .unwrap_or_default();
    let par = doc.par_text(&doc.suggested_name(), &comments);
    let mut chunks = png_meta::par_chunks(&par, doc.palette.resized(256).colors());
    chunks.push((png_meta::LOOK_KEYWORD, doc.look_text()));
    let texts: Vec<(&str, &str)> = chunks.iter().map(|(k, t)| (*k, t.as_str())).collect();
    let tmp = path.with_extension("png.part");
    let file = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let mut writer = png_meta::RowWriter::new(std::io::BufWriter::new(file), w, h, &texts)?;

    let mut sizer = BatchSizer::default();
    let mut y0 = 0;
    let result = (|| {
        while y0 < h {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".to_string());
            }
            let sh = rows_per_strip.min(h - y0);
            let map = full.map.sub_map(0, y0, w, sh);
            if deep {
                // Each strip gets its own reference orbit at its centre.
                let py = f64::from(h) * 0.5 - (f64::from(y0) + f64::from(sh) * 0.5);
                let shift = FeComplex::from_complex(full.map.step_y).scale(py);
                let center = doc.precise_center.offset(shift);
                let pp = PerturbParams::for_type(
                    type_name,
                    &full.program,
                    map,
                    mode == PrecisionMode::PerturbationFloatExp,
                )?;
                perturb
                    .render(device, queue, &target, &center, &pp, MAX_CORRECTIONS)
                    .map_err(|e| e.to_string())?;
            } else if let Some(shader) = &shader {
                let params = FormulaParams {
                    map,
                    ..full.clone()
                };
                let mut row = 0;
                while row < sh {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("cancelled".to_string());
                    }
                    let end = (row + sizer.rows(w)).min(sh);
                    let band = Band {
                        rows: row..end,
                        origin: [0, y0],
                    };
                    let start = Instant::now();
                    let mut encoder =
                        device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("export band"),
                        });
                    iterate.encode_band(
                        device,
                        queue,
                        &mut encoder,
                        &target,
                        shader,
                        &params,
                        &band,
                        None,
                    );
                    queue.submit([encoder.finish()]);
                    let _ = device.poll(wgpu::PollType::wait_indefinitely());
                    sizer.record(
                        u64::from(w) * u64::from(end - row),
                        start.elapsed().as_secs_f64() * 1e3,
                    );
                    rows_done.store(y0 + end, Ordering::Relaxed);
                    row = end;
                }
            }
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("export color"),
            });
            color.encode(
                device,
                queue,
                &mut encoder,
                target.records(),
                target.output_view(),
                target.generation(),
                [w, sh],
                &doc.colors,
                &frame,
                None,
            );
            queue.submit([encoder.finish()]);
            let pixels = read_output_rgba(device, queue, &target, w, sh);
            // Exports are opaque.
            let rgba: Vec<u8> = pixels
                .into_iter()
                .flat_map(|p| [p[0], p[1], p[2], 1.0].map(ff_color::to_u8))
                .collect();
            writer.write_rows(&rgba)?;
            y0 += sh;
            rows_done.store(y0, Ordering::Relaxed);
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            writer.finish()?;
            std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
        }
        Err(e) => {
            drop(writer);
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

struct Job {
    rows_done: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    done: mpsc::Receiver<Result<(), String>>,
    size: [u32; 2],
    path: PathBuf,
    started: Instant,
}

/// The Export window.
#[derive(Default)]
pub struct ExportDialog {
    /// The window is open.
    pub open: bool,
    size: [u32; 2],
    job: Option<Job>,
    message: Option<String>,
}

impl std::fmt::Debug for ExportDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExportDialog")
            .field("open", &self.open)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl ExportDialog {
    /// Opens the window.
    pub fn show(&mut self) {
        self.open = true;
        if self.size == [0, 0] {
            self.size = [3840, 2160];
        }
    }

    /// The window. `canvas` is the canvas size in pixels (a size choice).
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        doc: &Document,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
        settings: &mut Settings,
        canvas: [u32; 2],
    ) {
        if let Some(job) = &self.job {
            match job.done.try_recv() {
                Ok(result) => {
                    let secs = job.started.elapsed().as_secs_f64();
                    let name = job
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    self.message = Some(match result {
                        Ok(()) => format!(
                            "Saved {name} ({}×{}) in {secs:.1} s.",
                            job.size[0], job.size[1]
                        ),
                        Err(e) => format!("Export stopped: {e}"),
                    });
                    self.job = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100))
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.message = Some("The export stopped unexpectedly".into());
                    self.job = None;
                }
            }
        }
        if !self.open {
            return;
        }
        let mut open = self.open;
        let mut start = None;
        egui::Window::new("Export image")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .show(ctx, |ui| {
                ui.label("Renders this view again at a new size and saves it as a PNG with its parameters inside.");
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(self.size == canvas, format!("Canvas {}×{}", canvas[0], canvas[1]))
                        .clicked()
                    {
                        self.size = canvas;
                    }
                    for (name, size) in PRESETS {
                        if ui.selectable_label(self.size == size, name).clicked() {
                            self.size = size;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Size");
                    ui.add(egui::DragValue::new(&mut self.size[0]).range(16..=MAX_SIDE).suffix(" px"));
                    ui.label("×");
                    ui.add(egui::DragValue::new(&mut self.size[1]).range(16..=MAX_SIDE).suffix(" px"));
                });
                let mp = f64::from(self.size[0]) * f64::from(self.size[1]) / 1e6;
                ui.label(
                    RichText::new(format!(
                        "{mp:.1} megapixels. The frame keeps its height; a wider image shows more at the sides."
                    ))
                    .weak()
                    .small(),
                );
                ui.add_space(6.0);
                match &self.job {
                    Some(job) => {
                        let done = job.rows_done.load(Ordering::Relaxed);
                        let fraction = done as f32 / job.size[1].max(1) as f32;
                        ui.add(egui::ProgressBar::new(fraction).show_percentage());
                        if ui.button("Cancel").clicked() {
                            job.cancel.store(true, Ordering::Relaxed);
                        }
                    }
                    None => {
                        let enabled = render_state.is_some();
                        if ui
                            .add_enabled(enabled, egui::Button::new("Export…"))
                            .clicked()
                        {
                            let mut dialog = rfd::FileDialog::new()
                                .set_title("Export the image as PNG")
                                .add_filter("PNG image", &["png"])
                                .set_file_name(format!(
                                    "{}_{}x{}.png",
                                    doc.suggested_name(),
                                    self.size[0],
                                    self.size[1]
                                ));
                            if let Some(dir) = &settings.last_image_dir {
                                dialog = dialog.set_directory(dir);
                            }
                            start = dialog.save_file();
                        }
                    }
                }
                if let Some(m) = &self.message {
                    ui.label(m);
                }
            });
        self.open = open;
        if let (Some(path), Some(rs)) = (start, render_state) {
            settings.last_image_dir = path.parent().map(std::path::Path::to_path_buf);
            let _ = settings.save();
            self.start(rs, doc, path);
        }
    }

    fn start(&mut self, rs: &eframe::egui_wgpu::RenderState, doc: &Document, path: PathBuf) {
        let rows_done = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (device, queue) = (rs.device.clone(), rs.queue.clone());
        let doc = doc.clone();
        let size = self.size;
        let (rd, c, p) = (Arc::clone(&rows_done), Arc::clone(&cancel), path.clone());
        let spawned = std::thread::Builder::new()
            .name("export".into())
            .spawn(move || {
                let r = export_png(&device, &queue, &doc, size, &p, &rd, &c);
                let _ = tx.send(r);
            });
        match spawned {
            Ok(_) => {
                self.message = None;
                self.job = Some(Job {
                    rows_done,
                    cancel,
                    done: rx,
                    size,
                    path,
                    started: Instant::now(),
                });
            }
            Err(e) => self.message = Some(format!("Could not start the export: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_fit_the_budget() {
        assert_eq!(strip_rows(16_384, 16_384, u64::MAX), 512);
        assert_eq!(strip_rows(1920, 100, u64::MAX), 100);
        assert_eq!(strip_rows(1920, 1080, 1920 * 10), 10);
        assert_eq!(strip_rows(100_000, 10, 10), 1);
    }
}
