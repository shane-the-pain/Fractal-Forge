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
use ff_formats::{image_out, png_meta};
use ff_render::{
    read_output_rgba, Band, BatchSizer, FormulaParams, FormulaPass, GeometryJob, GeometryPass,
    PerturbParams, PerturbPass, RenderTarget, Scene,
};

use crate::document::Document;
use crate::settings::Settings;

/// Largest export side, in pixels.
pub const MAX_SIDE: u32 = 16_384;

/// Glitch-correction rounds per strip of a deep export.
const MAX_CORRECTIONS: u32 = 16;

/// Most pixels rendered at once (one strip).
const STRIP_PIXELS: u64 = 8 << 20;

/// Receives each finished strip of sRGB-encoded RGBA pixels (0 to 1), top
/// to bottom.
type StripSink<'a> = &'a mut dyn FnMut(&[[f32; 4]]) -> Result<(), String>;

/// Size presets.
pub const PRESETS: [(&str, [u32; 2]); 5] = [
    ("HD 1920×1080", [1920, 1080]),
    ("4K 3840×2160", [3840, 2160]),
    ("8K 7680×4320", [7680, 4320]),
    ("16K 15360×8640", [15360, 8640]),
    ("Square 4096×4096", [4096, 4096]),
];

/// File formats for exports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportFormat {
    /// 8-bit sRGB PNG with the parameters in text chunks.
    #[default]
    Png,
    /// 16-bit sRGB TIFF, parameters in `ImageDescription`.
    Tiff16,
    /// OpenEXR, linear light in half floats, parameters in `comments`.
    Exr,
}

impl ExportFormat {
    /// Every format, for the menu.
    pub const ALL: [Self; 3] = [Self::Png, Self::Tiff16, Self::Exr];

    /// Name in the menu.
    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG (8-bit)",
            Self::Tiff16 => "TIFF (16-bit)",
            Self::Exr => "OpenEXR (linear, half float)",
        }
    }

    /// File extension.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Tiff16 => "tif",
            Self::Exr => "exr",
        }
    }

    /// Largest image, in pixels. EXR is written from memory.
    pub fn max_pixels(self) -> u64 {
        match self {
            Self::Exr => MAX_EXR_PIXELS,
            _ => u64::from(MAX_SIDE) * u64::from(MAX_SIDE),
        }
    }
}

/// Largest EXR export (8192 × 8192), which is held in memory while written.
const MAX_EXR_PIXELS: u64 = 8192 * 8192;

/// Rows per strip for an image `width` wide.
pub fn strip_rows(width: u32, height: u32, max_pixels: u64) -> u32 {
    let budget = STRIP_PIXELS.min(max_pixels).max(u64::from(width));
    let rows = (budget / u64::from(width.max(1))).max(1) as u32;
    rows.min(height).max(1)
}

/// Renders `doc` at `size` into the file `path` as `format`, strip by
/// strip. `rows_done` counts finished rows; setting `cancel` stops early.
#[allow(clippy::too_many_arguments)]
pub fn export_image(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    doc: &Document,
    size: [u32; 2],
    format: ExportFormat,
    path: &std::path::Path,
    rows_done: &AtomicU32,
    cancel: &AtomicBool,
) -> Result<(), String> {
    render_export(
        device,
        queue,
        doc,
        size,
        (format, path),
        (rows_done, cancel),
        STRIP_PIXELS,
    )
}

/// `doc` rendered whole at `size` (small images: thumbnails, tests), as
/// 8-bit sRGB RGBA rows.
pub fn render_rgba(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    doc: &Document,
    size: [u32; 2],
) -> Result<Vec<u8>, String> {
    let mut renderer = Renderer::new(device, queue, &doc.palette);
    let mut out = Vec::with_capacity((size[0] * size[1] * 4) as usize);
    renderer.render(
        device,
        queue,
        doc,
        size,
        (&AtomicU32::new(0), &AtomicBool::new(false)),
        u64::MAX,
        &mut |strip: &[[f32; 4]]| {
            out.extend(
                strip
                    .iter()
                    .flat_map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)),
            );
            Ok(())
        },
    )?;
    Ok(out)
}

/// [`export_image`] with strips of at most `strip_pixels` pixels.
fn render_export(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    doc: &Document,
    size: [u32; 2],
    (format, path): (ExportFormat, &std::path::Path),
    progress: (&AtomicU32, &AtomicBool),
    strip_pixels: u64,
) -> Result<(), String> {
    let [w, h] = size;
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("{w}×{h} is outside 1 to {MAX_SIDE} pixels a side"));
    }
    if u64::from(w) * u64::from(h) > format.max_pixels() {
        return Err(format!(
            "{} exports stop at {:.0} megapixels",
            format.label(),
            format.max_pixels() as f64 / 1e6
        ));
    }
    let comments = doc
        .origin
        .as_ref()
        .map(|o| o.comments.clone())
        .unwrap_or_default();
    let par = doc.par_text(&doc.suggested_name(), &comments);
    let software = png_meta::software();
    let tmp = path.with_extension(format!("{}.part", format.extension()));
    let file = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let out = std::io::BufWriter::new(file);
    let strips = |emit: StripSink| {
        Renderer::new(device, queue, &doc.palette).render(
            device,
            queue,
            doc,
            size,
            progress,
            strip_pixels,
            emit,
        )
    };
    let result = match format {
        ExportFormat::Png => (|| {
            let mut chunks = png_meta::par_chunks(&par, doc.palette.resized(256).colors());
            chunks.push((png_meta::LOOK_KEYWORD, doc.look_text()));
            let texts: Vec<(&str, &str)> = chunks.iter().map(|(k, t)| (*k, t.as_str())).collect();
            let mut writer = png_meta::RowWriter::new(out, w, h, &texts)?;
            strips(&mut |pixels| {
                // Exports are opaque.
                let rgba: Vec<u8> = pixels
                    .iter()
                    .flat_map(|p| [p[0], p[1], p[2], 1.0].map(ff_color::to_u8))
                    .collect();
                writer.write_rows(&rgba)
            })?;
            writer.finish()
        })(),
        ExportFormat::Tiff16 => image_out::write_tiff16(out, w, h, &par, &software, |sink| {
            strips(&mut |pixels| {
                let rgb: Vec<[u16; 3]> = pixels
                    .iter()
                    .map(|p| [p[0], p[1], p[2]].map(to_u16))
                    .collect();
                sink(&rgb)
            })
        }),
        ExportFormat::Exr => (|| {
            let mut all = Vec::with_capacity((u64::from(w) * u64::from(h)) as usize);
            strips(&mut |pixels| {
                all.extend(
                    pixels
                        .iter()
                        .map(|p| [p[0], p[1], p[2]].map(ff_color::oklab::srgb_to_linear)),
                );
                Ok(())
            })?;
            image_out::write_exr(out, w, h, &all, &par, &software)
        })(),
    };
    match result {
        Ok(()) => std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// An sRGB-encoded channel in 0..1 as 16 bits.
fn to_u16(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0).round() as u16
}

/// The passes exports render with, kept from image to image so a movie
/// compiles its shader once, and can recolor its last frame without
/// iterating again.
pub struct Renderer {
    iterate: FormulaPass,
    perturb: PerturbPass,
    color: ColorPass,
    palette: ff_color::Palette,
    geometry: Option<GeometryPass>,
    sizer: BatchSizer,
    /// The image being made, which [`Renderer::swap_image`] trades for
    /// another so one set of passes serves several images.
    image: ImageState,
    /// Iterate passes (and drawings started) so far.
    passes: u64,
}

/// An image on the GPU and how it was made: what a [`Renderer`] needs to
/// recolor it or draw more of it later.
#[derive(Default)]
pub struct ImageState {
    /// The render target and its size in pixels.
    target: Option<([u32; 2], RenderTarget)>,
    /// The image size whose records the target holds whole, after an image
    /// rendered in one piece.
    whole: Option<[u32; 2]>,
    /// A drawing filled part way for the demo stage, to go on with.
    drawing: Option<Drawing>,
}

impl std::fmt::Debug for ImageState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageState")
            .field("size", &self.target.as_ref().map(|(s, _)| *s))
            .field("whole", &self.whole)
            .finish_non_exhaustive()
    }
}

impl ImageState {
    /// The image, once one was rendered.
    pub fn output(&self) -> Option<&RenderTarget> {
        self.target.as_ref().map(|(_, t)| t)
    }

    /// The size of a whole image it holds (rendered in one piece).
    pub fn whole(&self) -> Option<[u32; 2]> {
        self.whole
    }

    /// Copies a whole image's records to the CPU (blocking), to move the
    /// image to another device. `None` for a drawing (it keeps its points
    /// on the GPU) or an image that is not whole.
    pub fn to_records(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<ImageRecords> {
        let size = self.whole?;
        let (s, target) = self.target.as_ref()?;
        if *s != size || self.drawing.is_some() {
            return None;
        }
        let records = ff_render::read_records(device, queue, target, size[0], size[1]);
        Some(ImageRecords { size, records })
    }

    /// The image `records` holds, on `device`, ready to recolor (its colors
    /// are not drawn until then).
    pub fn from_records(device: &wgpu::Device, queue: &wgpu::Queue, image: &ImageRecords) -> Self {
        let [w, h] = image.size;
        let mut target = RenderTarget::new(device, w, h);
        ff_render::write_records(queue, &mut target, &image.records);
        Self {
            target: Some((image.size, target)),
            whole: Some(image.size),
            drawing: None,
        }
    }
}

/// A whole image's records on the CPU, on the way from one device to
/// another (see [`ImageState::to_records`]).
pub struct ImageRecords {
    size: [u32; 2],
    records: Vec<ff_core::PixelRecord>,
}

impl std::fmt::Debug for ImageRecords {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageRecords")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// An L-system, IFS or attractor being drawn on a fixed schedule.
struct Drawing {
    /// The document it draws, colors aside.
    key: Document,
    size: [u32; 2],
    job: GeometryJob,
    /// Units per batch.
    units: u64,
    /// How far it was before its last batch.
    before_last: f32,
}

/// Batches a demo stage's drawing is split into, the same every time, so a
/// fill gives the same image whether it is drawn at once or frame by frame.
const STAGE_BATCHES: u64 = 48;

/// `doc` without its colors: two documents with the same key make the same
/// image apart from coloring.
pub fn image_key(doc: &Document) -> Document {
    let mut d = doc.clone();
    let blank = Document::default();
    d.colors = blank.colors;
    d.palette = blank.palette;
    d.palette_name = blank.palette_name;
    d.gradient = blank.gradient;
    d.palette_map = blank.palette_map;
    d.origin = None;
    d
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer")
            .field("image", &self.image)
            .finish_non_exhaustive()
    }
}

impl Renderer {
    /// Creates the passes.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, palette: &ff_color::Palette) -> Self {
        Self {
            iterate: FormulaPass::new(device),
            perturb: PerturbPass::new(device),
            color: ColorPass::new(device, queue, palette),
            palette: palette.clone(),
            geometry: None,
            sizer: BatchSizer::default(),
            image: ImageState::default(),
            passes: 0,
        }
    }

    /// Splits renders into batches of about `target_ms` on the GPU, deep
    /// ones included, for a renderer working in the background on a GPU
    /// that also draws a window: one long dispatch would hold the window's
    /// frames back until it ended.
    pub fn share_gpu(&mut self, target_ms: f64) {
        self.sizer = BatchSizer::new(target_ms);
        self.perturb.share_gpu(target_ms);
    }

    /// Compiles the deep-zoom shaders now rather than on first use.
    pub fn prepare_deep(&mut self, device: &wgpu::Device) -> Result<(), String> {
        self.perturb.prepare(device).map_err(|e| e.to_string())
    }

    /// Iterate passes (and drawings started) so far: what a demo's
    /// "re-renders" readout counts.
    pub fn passes(&self) -> u64 {
        self.passes
    }

    /// The image of the last render, on the GPU.
    pub fn output(&self) -> Option<&RenderTarget> {
        self.image.output()
    }

    /// Trades the image this renderer works on for `other`, keeping the
    /// passes (and their compiled shaders and palette): several images can
    /// take turns with one renderer.
    pub fn swap_image(&mut self, other: &mut ImageState) {
        std::mem::swap(&mut self.image, other);
    }

    /// Compiles the shader `doc` renders with at `size` ahead of time, so
    /// its first image does not wait for it.
    pub fn warm(&mut self, device: &wgpu::Device, doc: &Document, size: [u32; 2]) {
        if doc.drawn().is_some() {
            self.geometry
                .get_or_insert_with(|| GeometryPass::new(device));
            return;
        }
        let full = doc.formula_params(size);
        let mode = doc
            .precision
            .filter(|m| *m != PrecisionMode::CpuBignum)
            .unwrap_or_else(|| PrecisionMode::for_map(&full.map));
        if mode == PrecisionMode::F32 {
            let _ = self.iterate.shader(device, &doc.program(), &full.program);
        }
    }

    /// Renders `doc` at `size` in one piece for the demo stage, leaving the
    /// image on the GPU ([`Renderer::output`]) rather than reading it back.
    /// An L-system, IFS or attractor is drawn up to `fill` (0 to 1) of its
    /// points on a fixed schedule; a later call for the same drawing with a
    /// larger fill only draws the rest, and one with a smaller fill (time
    /// went back) draws it again from the start.
    pub fn render_stage(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        size: [u32; 2],
        fill: f32,
    ) -> Result<(), String> {
        let size = [size[0].max(1), size[1].max(1)];
        let max_pixels = RenderTarget::max_pixels(&device.limits());
        if u64::from(size[0]) * u64::from(size[1]) > max_pixels {
            return Err(format!(
                "{}×{} is too large for one piece",
                size[0], size[1]
            ));
        }
        self.use_palette(queue, &doc.palette);
        let full = doc.formula_params(size);
        if let Some(drawn) = doc.drawn() {
            let key = image_key(doc);
            let fill = fill.clamp(0.0, 1.0);
            // Drawn past `fill` if it was there before its last batch.
            let same = matches!(&self.image.drawing, Some(d) if d.key == key
                && d.size == size
                && !(d.job.batches() > 1 && d.before_last >= fill));
            if !same {
                self.image.drawing = None;
                let target = self.take_target(device, size);
                let geometry = self
                    .geometry
                    .get_or_insert_with(|| GeometryPass::new(device));
                let (scene, _) = Scene::for_drawn(drawn, doc.drawn_params(), doc.max_iter());
                let job = geometry.start(device, queue, &target, &full.map, &scene);
                self.image.target = Some((size, target));
                self.passes += 1;
                self.image.drawing = Some(Drawing {
                    key,
                    size,
                    units: 0,
                    job,
                    before_last: 0.0,
                });
            }
            let geometry = self
                .geometry
                .get_or_insert_with(|| GeometryPass::new(device));
            let drawing = self.image.drawing.as_mut().expect("a drawing");
            if drawing.units == 0 {
                drawing.units = drawing.job.total().div_ceil(STAGE_BATCHES).max(1);
            }
            // At least one batch, which also clears the image.
            while drawing.job.batches() == 0
                || (!drawing.job.is_done() && drawing.job.progress() < fill)
            {
                drawing.before_last = drawing.job.progress();
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("stage drawn batch"),
                });
                drawing
                    .job
                    .encode_batch(geometry, queue, &mut encoder, Some(drawing.units));
                queue.submit([encoder.finish()]);
            }
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            let (_, target) = self.image.target.take().expect("a target");
            self.color_pass(device, queue, doc, &target, size, &ColorFrame::DRAWN);
            self.image.target = Some((size, target));
            self.image.whole = Some(size);
            return Ok(());
        }
        self.image.drawing = None;
        self.image.whole = None;
        let target = self.take_target(device, size);
        let none = (&AtomicU32::new(0), &AtomicBool::new(false));
        let result = self.iterate_strips(device, queue, doc, &full, (&target, size[1]), none, None);
        if result.is_ok() {
            self.image.whole = Some(size);
        }
        self.image.target = Some((size, target));
        self.passes += 1;
        result
    }

    /// Colors the last stage image again with `doc`'s colors, without
    /// iterating, when it was `size` (see [`Renderer::recolor`]). Returns
    /// false, doing nothing, otherwise.
    pub fn recolor_stage(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        size: [u32; 2],
    ) -> bool {
        if self.image.whole != Some(size) {
            return false;
        }
        let Some((_, target)) = self.image.target.take() else {
            return false;
        };
        self.use_palette(queue, &doc.palette);
        let frame = if doc.drawn().is_some() {
            ColorFrame::DRAWN
        } else {
            ColorFrame::for_params(&doc.formula_params(size).program)
        };
        self.color_pass(device, queue, doc, &target, size, &frame);
        self.image.target = Some((size, target));
        true
    }

    fn use_palette(&mut self, queue: &wgpu::Queue, palette: &ff_color::Palette) {
        if &self.palette != palette {
            self.color.set_palette(queue, palette);
            self.palette = palette.clone();
        }
    }

    /// A target of `size`, reusing the last one when it fits exactly.
    fn take_target(&mut self, device: &wgpu::Device, size: [u32; 2]) -> RenderTarget {
        match self.image.target.take() {
            Some((s, t)) if s == size => t,
            _ => RenderTarget::new(device, size[0], size[1]),
        }
    }

    /// Renders `doc` at `size` strip by strip and hands each strip's pixels
    /// (sRGB-encoded RGBA, rows top to bottom) to `emit` as it is finished.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        size: [u32; 2],
        progress: (&AtomicU32, &AtomicBool),
        strip_pixels: u64,
        emit: StripSink,
    ) -> Result<(), String> {
        self.image.whole = None;
        self.use_palette(queue, &doc.palette);
        let full = doc.formula_params(size);
        let [w, h] = size;
        let max_pixels = RenderTarget::max_pixels(&device.limits());
        let rows_per_strip = if doc.drawn().is_some() {
            // Densities are scaled to the densest pixel of the whole image,
            // so drawn types cannot come in strips.
            if u64::from(w) * u64::from(h) > max_pixels {
                return Err(format!(
                    "L-systems, IFS and attractors export in one piece, up to {} megapixels on this GPU; choose a smaller size",
                    max_pixels / 1_000_000
                ));
            }
            h
        } else {
            strip_rows(w, h, max_pixels.min(strip_pixels))
        };
        let target = self.take_target(device, [w, rows_per_strip]);
        let result = match doc.drawn() {
            Some(drawn) => self
                .draw(device, queue, doc, drawn, &full.map, &target, progress)
                .and_then(|()| emit(&read_output_rgba(device, queue, &target, w, h))),
            None => self.iterate_strips(
                device,
                queue,
                doc,
                &full,
                (&target, rows_per_strip),
                progress,
                Some(emit),
            ),
        };
        if result.is_ok() && rows_per_strip == h {
            self.image.whole = Some(size);
        }
        self.image.target = Some(([w, rows_per_strip], target));
        result
    }

    /// The iterate and color passes, strip by strip down `full`'s image.
    #[allow(clippy::too_many_arguments)]
    fn iterate_strips(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        full: &FormulaParams,
        (target, rows_per_strip): (&RenderTarget, u32),
        (rows_done, cancel): (&AtomicU32, &AtomicBool),
        mut emit: Option<StripSink>,
    ) -> Result<(), String> {
        let [w, h] = full.map.size;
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
                self.iterate
                    .shader(device, &doc.program(), &full.program)
                    .map_err(|e| e.to_string())?,
            )
        };
        let mut y0 = 0;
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
                self.perturb
                    .render(device, queue, target, &center, &pp, MAX_CORRECTIONS)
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
                    let end = (row + self.sizer.rows(w)).min(sh);
                    let band = Band {
                        rows: row..end,
                        cols: None,
                        origin: [0, y0],
                    };
                    let start = Instant::now();
                    let mut encoder =
                        device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("export band"),
                        });
                    self.iterate.encode_band(
                        device,
                        queue,
                        &mut encoder,
                        target,
                        shader,
                        &params,
                        &band,
                        None,
                    );
                    queue.submit([encoder.finish()]);
                    let _ = device.poll(wgpu::PollType::wait_indefinitely());
                    self.sizer.record(
                        u64::from(w) * u64::from(end - row),
                        start.elapsed().as_secs_f64() * 1e3,
                    );
                    rows_done.store(y0 + end, Ordering::Relaxed);
                    row = end;
                }
            }
            self.color_pass(device, queue, doc, target, [w, sh], &frame);
            if let Some(emit) = emit.as_mut() {
                emit(&read_output_rgba(device, queue, target, w, sh))?;
            }
            y0 += sh;
            rows_done.store(y0, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Colors the last image again with `doc`'s colors, without iterating,
    /// when it was `size` and rendered in one piece. Returns false (doing
    /// nothing) otherwise.
    pub fn recolor(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        size: [u32; 2],
        emit: StripSink,
    ) -> Result<bool, String> {
        if self.image.whole != Some(size) {
            return Ok(false);
        }
        let Some((_, target)) = self.image.target.take() else {
            return Ok(false);
        };
        self.use_palette(queue, &doc.palette);
        let frame = if doc.drawn().is_some() {
            ColorFrame::DRAWN
        } else {
            ColorFrame::for_params(&doc.formula_params(size).program)
        };
        self.color_pass(device, queue, doc, &target, size, &frame);
        let pixels = read_output_rgba(device, queue, &target, size[0], size[1]);
        self.image.target = Some((size, target));
        emit(&pixels)?;
        Ok(true)
    }

    fn color_pass(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        target: &RenderTarget,
        size: [u32; 2],
        frame: &ColorFrame,
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("export color"),
        });
        self.color.encode(
            device,
            queue,
            &mut encoder,
            target.records(),
            target.output_view(),
            target.generation(),
            size,
            &doc.colors,
            frame,
            None,
        );
        queue.submit([encoder.finish()]);
    }

    /// Draws an L-system, IFS or attractor into `target` (the whole image)
    /// and colors it.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        drawn: &ff_core::drawn::Drawn,
        map: &ff_core::PixelMap,
        target: &RenderTarget,
        (rows_done, cancel): (&AtomicU32, &AtomicBool),
    ) -> Result<(), String> {
        let h = map.size[1];
        let geometry = self
            .geometry
            .get_or_insert_with(|| GeometryPass::new(device));
        let (scene, _) = Scene::for_drawn(drawn, doc.drawn_params(), doc.max_iter());
        let mut job = geometry.start(device, queue, target, map, &scene);
        while !job.is_done() {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".to_string());
            }
            let start = Instant::now();
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("export drawn batch"),
            });
            let units = job.encode_batch(geometry, queue, &mut encoder, None);
            queue.submit([encoder.finish()]);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            job.record(units, start.elapsed().as_secs_f64() * 1e3);
            rows_done.store((job.progress() * h as f32) as u32, Ordering::Relaxed);
        }
        self.color_pass(device, queue, doc, target, map.size, &ColorFrame::DRAWN);
        rows_done.store(h, Ordering::Relaxed);
        Ok(())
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
    format: ExportFormat,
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
    /// Whether a job is running.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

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
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .show(ctx, |ui| {
                ui.label("Renders this view again at a new size and saves it with its parameters inside.");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Format");
                    egui::ComboBox::from_id_salt("export-format")
                        .selected_text(self.format.label())
                        .show_ui(ui, |ui| {
                            for f in ExportFormat::ALL {
                                ui.selectable_value(&mut self.format, f, f.label());
                            }
                        });
                });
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
                let pixels = u64::from(self.size[0]) * u64::from(self.size[1]);
                let mp = pixels as f64 / 1e6;
                ui.label(
                    RichText::new(format!(
                        "{mp:.1} megapixels. The frame keeps its height; a wider image shows more at the sides."
                    ))
                    .weak()
                    .small(),
                );
                let fits = pixels <= self.format.max_pixels();
                if !fits {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!(
                            "{} exports stop at {:.0} megapixels; choose PNG or TIFF for this size.",
                            self.format.label(),
                            self.format.max_pixels() as f64 / 1e6
                        ),
                    );
                }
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
                        let enabled = render_state.is_some() && fits;
                        if ui
                            .add_enabled(enabled, egui::Button::new("Export…"))
                            .clicked()
                        {
                            let ext = self.format.extension();
                            let mut dialog = rfd::FileDialog::new()
                                .set_title("Export the image")
                                .add_filter(self.format.label(), &[ext])
                                .set_file_name(format!(
                                    "{}_{}x{}.{ext}",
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
        let (device, queue) = crate::worker_gpu::of(rs);
        let doc = doc.clone();
        let (size, format) = (self.size, self.format);
        let (rd, c, p) = (Arc::clone(&rows_done), Arc::clone(&cancel), path.clone());
        let spawned = std::thread::Builder::new()
            .name("export".into())
            .spawn(move || {
                let r = export_image(&device, &queue, &doc, size, format, &p, &rd, &c);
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
    use crate::test_gpu::gpu;

    #[test]
    fn strips_fit_the_budget() {
        assert_eq!(strip_rows(16_384, 16_384, u64::MAX), 512);
        assert_eq!(strip_rows(1920, 100, u64::MAX), 100);
        assert_eq!(strip_rows(1920, 1080, 1920 * 10), 10);
        assert_eq!(strip_rows(100_000, 10, 10), 1);
    }

    /// Exports `doc` with strips of `strip_pixels` and reads the file back.
    fn export(
        ctx: &ff_render::GpuContext,
        doc: &Document,
        size: [u32; 2],
        strip_pixels: u64,
        name: &str,
    ) -> image::RgbaImage {
        let path =
            std::env::temp_dir().join(format!("ff-export-test-{}-{name}.png", std::process::id()));
        let rows = AtomicU32::new(0);
        let cancel = AtomicBool::new(false);
        render_export(
            &ctx.device,
            &ctx.queue,
            doc,
            size,
            (ExportFormat::Png, &path),
            (&rows, &cancel),
            strip_pixels,
        )
        .unwrap();
        assert_eq!(rows.load(Ordering::Relaxed), size[1]);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        // The parameters and the Forge coloring travel inside the file.
        assert!(png_meta::png_text(&bytes, png_meta::LOOK_KEYWORD).is_some());
        let img = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (size[0], size[1]));
        assert!(img.pixels().all(|p| p[3] == 255), "exports are opaque");
        img
    }

    /// Share of pixels that differ by more than a rounding step.
    fn differing(a: &image::RgbaImage, b: &image::RgbaImage) -> f64 {
        let n = a
            .pixels()
            .zip(b.pixels())
            .filter(|(p, q)| p.0.iter().zip(q.0).any(|(x, y)| x.abs_diff(y) > 2))
            .count();
        n as f64 / f64::from(a.width() * a.height())
    }

    #[test]
    fn drawn_types_export_in_one_piece() {
        let Some(ctx) = gpu() else { return };
        let mut doc = Document::default();
        let lorenz = ff_core::attractor::find("lorenz").unwrap();
        doc.set_drawn(ff_core::drawn::Drawn::Attractor(lorenz));
        // Strip budgets do not apply: the image is drawn whole.
        let img = export(&ctx, &doc, [120, 90], 120 * 10, "lorenz");
        let first = img.get_pixel(0, 0);
        let lit = img.pixels().filter(|p| *p != first).count();
        assert!(lit > 500, "only {lit} pixels drawn");
    }

    #[test]
    fn a_stage_drawing_at_a_fill_is_the_same_however_it_got_there() {
        let Some(ctx) = gpu() else { return };
        let mut doc = Document::default();
        let lorenz = ff_core::attractor::find("lorenz").unwrap();
        doc.set_drawn(ff_core::drawn::Drawn::Attractor(lorenz));
        let size = [96, 72];
        let drawn_to = |fills: &[f32]| {
            let mut r = Renderer::new(&ctx.device, &ctx.queue, &doc.palette);
            for &fill in fills {
                r.render_stage(&ctx.device, &ctx.queue, &doc, size, fill)
                    .unwrap();
            }
            let target = r.output().expect("an image");
            read_output_rgba(&ctx.device, &ctx.queue, target, size[0], size[1])
        };
        let at_once = drawn_to(&[0.5]);
        // Frame by frame, and back from further on (Prev during a reveal).
        assert!(drawn_to(&[0.1, 0.25, 0.5]) == at_once);
        assert!(drawn_to(&[0.3, 0.9, 0.5]) == at_once);
        assert!(
            drawn_to(&[1.0]) != at_once,
            "half the points is not all of them"
        );
    }

    #[test]
    fn a_whole_image_moved_to_another_device_recolors_the_same() {
        let Some(ctx) = gpu() else { return };
        // Background renders use a device of their own (`worker_gpu`).
        let (device, queue) =
            ff_render::request_worker_device(&ctx.adapter, &ctx.device).expect("a second device");
        let mut doc = Document::default();
        doc.view.mag = 3.0;
        let size = [96, 72];
        let mut worker = Renderer::new(&device, &queue, &doc.palette);
        worker
            .render_stage(&device, &queue, &doc, size, 1.0)
            .unwrap();
        let mut image = ImageState::default();
        worker.swap_image(&mut image);
        let records = image.to_records(&device, &queue).expect("a whole image");
        let mut moved = ImageState::from_records(&ctx.device, &ctx.queue, &records);

        let mut window = Renderer::new(&ctx.device, &ctx.queue, &doc.palette);
        window
            .render_stage(&ctx.device, &ctx.queue, &doc, size, 1.0)
            .unwrap();
        let read = |r: &Renderer| {
            let target = r.output().expect("an image");
            read_output_rgba(&ctx.device, &ctx.queue, target, size[0], size[1])
        };
        let direct = read(&window);
        // In another palette, so the colors are really drawn again.
        doc.palette = ff_color::Palette::vga();
        window.swap_image(&mut moved);
        assert!(window.recolor_stage(&ctx.device, &ctx.queue, &doc, size));
        let other = read(&window);
        assert!(other != direct, "the palette changed");
        doc.palette = Document::default().palette;
        assert!(window.recolor_stage(&ctx.device, &ctx.queue, &doc, size));
        assert!(read(&window) == direct);
        // Drawings keep their points on the GPU: they do not move.
        let lorenz = ff_core::attractor::find("lorenz").unwrap();
        doc.set_drawn(ff_core::drawn::Drawn::Attractor(lorenz));
        worker
            .render_stage(&device, &queue, &doc, size, 1.0)
            .unwrap();
        let mut drawing = ImageState::default();
        worker.swap_image(&mut drawing);
        assert!(drawing.to_records(&device, &queue).is_none());
    }

    #[test]
    fn strips_make_the_same_image_as_one_pass() {
        let Some(ctx) = gpu() else { return };
        let doc = Document::default();
        let size = [160, 120];
        let whole = export(&ctx, &doc, size, u64::MAX, "whole");
        // 50-row strips: 50 + 50 + 20.
        let strips = export(&ctx, &doc, size, 160 * 50, "strips");
        let d = differing(&whole, &strips);
        assert!(d < 0.005, "{:.2}% of pixels differ", d * 100.0);
        // Not a blank image.
        let first = whole.get_pixel(0, 0);
        assert!(whole.pixels().any(|p| p != first));
    }

    #[test]
    fn tiff_and_exr_hold_the_same_image_as_png() {
        let Some(ctx) = gpu() else { return };
        let doc = Document::default();
        let size = [64, 48];
        let png = export(&ctx, &doc, size, 64 * 20, "fmt-png");
        let dir = std::env::temp_dir();
        let rows = AtomicU32::new(0);
        let cancel = AtomicBool::new(false);
        let mut files = Vec::new();
        for format in [ExportFormat::Tiff16, ExportFormat::Exr] {
            let path = dir.join(format!(
                "ff-export-test-{}.{}",
                std::process::id(),
                format.extension()
            ));
            render_export(
                &ctx.device,
                &ctx.queue,
                &doc,
                size,
                (format, &path),
                (&rows, &cancel),
                64 * 20,
            )
            .unwrap();
            files.push(path);
        }
        // TIFF: 16 bits a channel, the parameters in ImageDescription.
        let bytes = std::fs::read(&files[0]).unwrap();
        let mut decoder = tiff::decoder::Decoder::new(std::io::Cursor::new(&bytes)).unwrap();
        assert_eq!(decoder.dimensions().unwrap(), (64, 48));
        let description = decoder
            .get_tag_ascii_string(tiff::tags::Tag::ImageDescription)
            .unwrap();
        assert!(description.contains("type=mandel"), "{description}");
        let tiff::decoder::DecodingResult::U16(tiff16) = decoder.read_image().unwrap() else {
            panic!("16-bit samples expected");
        };
        for (i, p) in png.pixels().enumerate() {
            for c in 0..3 {
                let wide = f32::from(tiff16[i * 3 + c]) / 257.0;
                assert!((wide - f32::from(p[c])).abs() <= 1.0, "pixel {i}");
            }
        }
        // EXR: linear light; back in sRGB it is the PNG's image.
        let image = exr::prelude::read_first_rgba_layer_from_file(
            &files[1],
            |size, _| vec![[0f32; 4]; size.0 * size.1],
            |buf, pos, (r, g, b, a): (f32, f32, f32, f32)| buf[pos.1 * 64 + pos.0] = [r, g, b, a],
        )
        .unwrap();
        let exr_pixels = &image.layer_data.channel_data.pixels;
        for (i, p) in png.pixels().enumerate() {
            for c in 0..3 {
                let srgb = ff_color::oklab::linear_to_srgb(exr_pixels[i][c]) * 255.0;
                assert!((srgb - f32::from(p[c])).abs() <= 2.0, "pixel {i}");
            }
        }
        for f in files {
            std::fs::remove_file(f).unwrap();
        }
    }

    #[test]
    fn exr_exports_have_a_size_limit() {
        assert!(ExportFormat::Exr.max_pixels() < 15360 * 8640);
        assert!(ExportFormat::Tiff16.max_pixels() >= 15360 * 8640);
        assert_eq!(
            ExportFormat::ALL.map(ExportFormat::extension),
            ["png", "tif", "exr"]
        );
    }

    #[test]
    fn deep_strips_each_get_a_reference() {
        let Some(ctx) = gpu() else { return };
        let mut doc = Document::default();
        doc.view.center = ff_core::Complex::new(-0.743_643_887_037_151, 0.131_825_904_205_33);
        doc.view.mag = 1e10;
        doc.sync_precise_center();
        let size = [96, 72];
        let whole = export(&ctx, &doc, size, u64::MAX, "deep-whole");
        let strips = export(&ctx, &doc, size, 96 * 24, "deep-strips");
        // Strips away from the centre have their own reference orbits, so
        // the most chaotic pixels round differently (about 4% here, single
        // scattered pixels). A strip in the wrong place would change most
        // pixels of this noisy view.
        let d = differing(&whole, &strips);
        assert!(d < 0.08, "{:.2}% of pixels differ", d * 100.0);
        let first = whole.get_pixel(0, 0);
        assert!(whole.pixels().any(|p| p != first));
    }

    #[test]
    fn a_shared_gpu_gets_the_same_deep_image_in_shorter_bands() {
        let Some(ctx) = gpu() else { return };
        let mut doc = Document::default();
        doc.view.center = ff_core::Complex::new(-0.743_643_887_037_151, 0.131_825_904_205_33);
        doc.view.mag = 1e10;
        doc.sync_precise_center();
        let size = [512, 96];
        let palette = ff_color::Palette::default();
        let records = |renderer: &mut Renderer| {
            renderer
                .render_stage(&ctx.device, &ctx.queue, &doc, size, 1.0)
                .unwrap();
            let target = renderer.output().expect("an image");
            ff_render::read_records(&ctx.device, &ctx.queue, target, size[0], size[1])
        };
        let mut own = Renderer::new(&ctx.device, &ctx.queue, &palette);
        let mut shared = Renderer::new(&ctx.device, &ctx.queue, &palette);
        shared.share_gpu(ff_render::FRAME_BUDGET_MS);
        shared.prepare_deep(&ctx.device).unwrap();
        let whole = records(&mut own);
        let banded = records(&mut shared);
        // Bands share the image's reference orbit, so every pixel is the
        // same however the rows are split.
        assert!(whole == banded, "short bands changed the image");
        assert!(whole.iter().any(|r| *r != whole[0]), "a flat image");
        let (a, b) = (
            own.perturb.dispatch_count(),
            shared.perturb.dispatch_count(),
        );
        assert!(b > a, "{b} shared bands, {a} whole ones");
    }
}
