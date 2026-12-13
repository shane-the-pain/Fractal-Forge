// SPDX-License-Identifier: GPL-3.0-or-later

//! Demo frames without a window: the stage image with the demo's overlays
//! (captions, readouts, the typed formula) drawn into it by egui, as the
//! app shows them. "Save as movie", `ff-cli demo` and the tests render
//! through here, so a frame at a given time is the same everywhere.

use eframe::egui::{self, Pos2, RawInput, Rect, Vec2, ViewportId};
use eframe::egui_wgpu::{self, wgpu};
use ff_core::PrecisionMode;
use ff_formats::demo::Loaded;
use ff_render::OUTPUT_FORMAT;

use super::notes::{self, NOTES_WIDTH};
use super::overlay::{self, Stage};
use super::picture::Picture;
use super::rich::LiveValues;
use super::stage::{StageImage, StageRenderer};
use super::Player;
use crate::document::Document;

/// The window height, in points, a demo's overlays are laid out for: a
/// frame of any size scales them to keep their place (1080 pixels draw
/// them at 1.2 pixels per point).
pub const REFERENCE_HEIGHT: f32 = 900.0;

/// How to render frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameOptions {
    /// Frame size in pixels.
    pub size: [u32; 2],
    /// Fraction of full resolution the fractals render at.
    pub quality: f32,
    /// Seconds between frames (the frame time live values show).
    pub frame_seconds: f64,
    /// The Notes panel beside the stage, as in the app (the stage is
    /// narrower by the panel's width).
    pub notes: bool,
    /// Calmer demos (half speed, crossfades for cuts).
    pub calmer: bool,
}

impl Default for FrameOptions {
    fn default() -> Self {
        Self {
            size: [1920, 1080],
            quality: 1.0,
            frame_seconds: 1.0 / 60.0,
            notes: false,
            calmer: false,
        }
    }
}

/// The arithmetic `doc` renders with at `size`, as a readout names it.
pub fn precision_text(doc: &Document, size: [u32; 2]) -> String {
    if doc.drawn().is_some() {
        return "f32".into();
    }
    let mode = doc
        .precision
        .filter(|m| *m != PrecisionMode::CpuBignum)
        .unwrap_or_else(|| PrecisionMode::for_map(&doc.formula_params(size).map));
    match mode {
        PrecisionMode::F32 | PrecisionMode::CpuBignum => "f32",
        PrecisionMode::PerturbationF32 => "perturbation",
        PrecisionMode::PerturbationFloatExp => "floatexp",
    }
    .into()
}

/// Draws egui into a texture without a window.
struct Painter {
    ctx: egui::Context,
    renderer: egui_wgpu::Renderer,
}

impl std::fmt::Debug for Painter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Painter").finish_non_exhaustive()
    }
}

impl Painter {
    fn new(device: &wgpu::Device) -> Self {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        Self {
            ctx,
            renderer: egui_wgpu::Renderer::new(
                device,
                OUTPUT_FORMAT,
                egui_wgpu::RendererOptions::PREDICTABLE,
            ),
        }
    }

    /// Runs `ui` for a frame of `size` pixels at time `t` and draws it over
    /// `target`.
    fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        size: [u32; 2],
        t: f64,
        ui: impl FnMut(&mut egui::Ui),
    ) {
        let ppp = size[1] as f32 / REFERENCE_HEIGHT;
        let points = Vec2::new(size[0] as f32 / ppp, size[1] as f32 / ppp);
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, points)),
            time: Some(t),
            predicted_dt: 1.0 / 60.0,
            ..RawInput::default()
        };
        raw.viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        let mut ui = ui;
        let mut output = self.ctx.run_ui(raw, |root| ui(root));
        let shapes = std::mem::take(&mut output.shapes);
        let primitives = self.ctx.tessellate(shapes, output.pixels_per_point);
        let mut textures = std::mem::take(&mut output.textures_delta);
        for (id, deltas) in textures.set.drain() {
            for delta in &deltas {
                self.renderer.update_texture(device, queue, id, delta);
            }
        }
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point: output.pixels_per_point,
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("demo overlay"),
        });
        let extra = self
            .renderer
            .update_buffers(device, queue, &mut encoder, &primitives, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("demo overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            self.renderer.render(&mut pass, &primitives, &screen);
        }
        queue.submit(extra.into_iter().chain([encoder.finish()]));
        for id in textures.free.drain() {
            self.renderer.free_texture(&id);
        }
    }
}

/// Renders a demo's frames (see the module notes).
#[derive(Debug)]
pub struct FrameMaker {
    player: Player,
    stage: StageRenderer,
    painter: Painter,
    options: FrameOptions,
    /// The step whose crossfade-from frame the stage holds.
    kept: Option<usize>,
    /// The step and the iterate passes when it began, for "re-renders".
    step_passes: Option<(usize, u64)>,
    /// The whole frame, when the Notes panel is beside the stage.
    framed: Option<StageImage>,
}

impl FrameMaker {
    /// A frame maker for `loaded`, a Showcase.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        loaded: Loaded,
        options: FrameOptions,
    ) -> Result<Self, String> {
        let mut player = Player::offline(loaded)?;
        player.set_calmer(options.calmer);
        if !player.is_showcase() {
            return Err(format!(
                "{} is a tour: only a showcase plays by itself",
                player.demo.title
            ));
        }
        Ok(Self {
            player,
            stage: StageRenderer::new(device, queue),
            painter: Painter::new(device),
            options,
            kept: None,
            step_passes: None,
            framed: None,
        })
    }

    /// The demo's length in seconds (on the clock: longer when calmer).
    pub fn total(&self) -> f64 {
        self.player.clock_total()
    }

    /// The player, set to the last frame's time.
    pub fn player(&self) -> &Player {
        &self.player
    }

    /// One time per step for a still that shows it: once its transition
    /// (and a reveal's first pass) is over, and before half of it has
    /// played. Each comes with the step's name.
    pub fn scene_stills(&self) -> Vec<(String, f64)> {
        let timeline = self.player.timeline();
        self.player
            .demo
            .steps
            .iter()
            .enumerate()
            .map(|(i, step)| {
                let duration = timeline.plans[i].duration;
                let settle = step.transition.as_ref().map_or(0.0, |t| t.seconds);
                let reveal = step.reveal.map_or(0.0, |r| r * 0.7);
                let into = (settle.max(reveal) + 0.5).min(duration * 0.5);
                (
                    step.name.clone(),
                    (timeline.start_of(i) + into) / timeline.speed(),
                )
            })
            .collect()
    }

    /// The options.
    pub fn options(&self) -> FrameOptions {
        self.options
    }

    /// The picture at `t` seconds.
    pub fn picture_at(&mut self, t: f64) -> Picture {
        self.player.set_time(t);
        self.player.picture()
    }

    /// Renders the frame `t` seconds into the demo, as 8-bit sRGB RGBA rows.
    pub fn frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        t: f64,
    ) -> Result<Vec<u8>, String> {
        let FrameOptions { size, quality, .. } = self.options;
        let ppp = size[1] as f32 / REFERENCE_HEIGHT;
        let notes_px = self.notes_px();
        // The stage, beside the Notes panel if it shows.
        let stage_px = [size[0].saturating_sub(notes_px).max(1), size[1]];
        let picture = self.picture_at(t);
        let (step, _) = self.player.position();
        let mut restaged = false;
        if picture.previous > 0.0 && step > 0 && self.kept != Some(step) {
            // The frame this step crossfades from: the last step's end.
            let end = self.player.timeline().plans[step - 1].duration;
            let last = Picture::at(self.player.timeline(), &self.player.demo, step - 1, end);
            self.stage
                .render(device, queue, &last, stage_px, quality, None)?;
            self.stage.keep_as_previous(device, queue);
            self.kept = Some(step);
            restaged = true;
        }
        self.stage
            .render(device, queue, &picture, stage_px, quality, None)?;
        if restaged || self.step_passes.is_none_or(|(s, _)| s != step) {
            // The passes that brought the stage to this step (its first
            // frame here, wherever in the step that is, or the last step's
            // final frame for a crossfade and then this step's image again)
            // are the step's own, so a still shows what playing would.
            self.step_passes = Some((step, self.stage.passes()));
        }
        let values = self.values(&picture, stage_px);
        let canvas = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(stage_px[0] as f32 / ppp, size[1] as f32 / ppp),
        );
        let doc = picture.main_doc().cloned().unwrap_or_default();
        let stage = Stage {
            canvas: Some(canvas),
            canvas_px: stage_px,
            doc: &doc,
            values: values.clone(),
            picture: Some(&picture),
            quality,
            notes: None,
        };
        if notes_px > 0 {
            if self.framed.as_ref().is_none_or(|f| f.size() != size) {
                self.framed = Some(StageImage::new(device, size, "demo frame"));
            }
            let framed = self.framed.as_ref().expect("frame image");
            self.stage.copy_into(device, queue, framed);
        }
        let player = &self.player;
        let target = match &self.framed {
            Some(f) if notes_px > 0 => f,
            _ => self.stage.image().ok_or("nothing rendered")?,
        };
        self.painter
            .paint(device, queue, target.view(), size, t, |root| {
                if notes_px > 0 {
                    egui::Panel::right("demo-notes")
                        .resizable(false)
                        .show_separator_line(false)
                        .exact_size(NOTES_WIDTH)
                        .frame(notes::frame())
                        .show(root, |ui| notes::contents(ui, player, &values));
                }
                overlay::draw_offline(player, root.ctx(), &stage, &values);
            });
        Ok(target.read(device, queue))
    }

    /// The Notes panel's width in pixels (0 without it).
    fn notes_px(&self) -> u32 {
        if !self.options.notes || !self.player.has_notes() {
            return 0;
        }
        let ppp = self.options.size[1] as f32 / REFERENCE_HEIGHT;
        ((NOTES_WIDTH * ppp).round() as u32).min(self.options.size[0] / 2)
    }

    /// The live values the overlays show for `picture` on a stage of
    /// `stage_px`.
    fn values(&self, picture: &Picture, stage_px: [u32; 2]) -> LiveValues {
        let Some(doc) = picture.main_doc() else {
            return LiveValues::default();
        };
        let mut v = LiveValues::of(doc);
        v.precision = precision_text(doc, stage_px);
        v.frame_ms = self.options.frame_seconds * 1e3;
        v.dispatches = self.stage.passes();
        v.rerenders = v
            .dispatches
            .saturating_sub(self.step_passes.map_or(0, |(_, p)| p));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_gpu::gpu;

    const SIZE: [u32; 2] = [320, 180];

    fn sample_maker(gpu: &ff_render::GpuContext) -> FrameMaker {
        let loaded = ff_formats::demo::open("sample").expect("the sample demo");
        let options = FrameOptions {
            size: SIZE,
            quality: 1.0,
            frame_seconds: 1.0 / 30.0,
            notes: false,
            calmer: false,
        };
        FrameMaker::new(&gpu.device, &gpu.queue, loaded, options).expect("a frame maker")
    }

    /// Mean brightness, 0 to 255.
    fn mean(rgba: &[u8]) -> f64 {
        let sum: f64 = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2]))
            .sum();
        sum / (rgba.len() / 4 * 3) as f64
    }

    #[test]
    fn frames_fade_in_play_and_repeat_exactly() {
        let Some(gpu) = gpu() else { return };
        let mut maker = sample_maker(&gpu);
        assert!((maker.total() - 23.0).abs() < 1e-9);
        let first = maker.frame(&gpu.device, &gpu.queue, 0.0).unwrap();
        assert_eq!(first.len(), (SIZE[0] * SIZE[1] * 4) as usize);
        assert!(mean(&first) < 0.5, "it fades in from black");
        let whole = maker.frame(&gpu.device, &gpu.queue, 3.0).unwrap();
        assert!(mean(&whole) > 8.0, "the whole set shows");
        let glide = maker.frame(&gpu.device, &gpu.queue, 12.0).unwrap();
        assert_ne!(glide, whole, "the camera moved");
        // Played again, out of order, a time gives the same frame.
        let again = maker.frame(&gpu.device, &gpu.queue, 3.0).unwrap();
        assert_eq!(again, whole);
        let mut other = sample_maker(&gpu);
        assert_eq!(other.frame(&gpu.device, &gpu.queue, 12.0).unwrap(), glide);
    }

    #[test]
    fn the_notes_panel_sits_beside_the_stage() {
        let Some(gpu) = gpu() else { return };
        let size = [640, 360];
        let options = |notes| FrameOptions {
            size,
            quality: 1.0,
            frame_seconds: 1.0 / 30.0,
            notes,
            calmer: false,
        };
        let showcase = || ff_formats::demo::open("showcase").unwrap();
        let mut with = FrameMaker::new(&gpu.device, &gpu.queue, showcase(), options(true)).unwrap();
        let mut without =
            FrameMaker::new(&gpu.device, &gpu.queue, showcase(), options(false)).unwrap();
        let t = 20.0;
        let (a, b) = (
            with.frame(&gpu.device, &gpu.queue, t).unwrap(),
            without.frame(&gpu.device, &gpu.queue, t).unwrap(),
        );
        // The panel's share of the width, as in the app at 900 points high.
        let panel = (NOTES_WIDTH * size[1] as f32 / REFERENCE_HEIGHT).round() as u32;
        let is_panel = |rgba: &[u8], x: u32, y: u32| {
            let i = ((y * size[0] + x) * 4) as usize;
            let [r, g, b] = [rgba[i], rgba[i + 1], rgba[i + 2]];
            r.abs_diff(18) <= 3 && g.abs_diff(20) <= 3 && b.abs_diff(28) <= 3
        };
        let share = |rgba: &[u8], xs: std::ops::Range<u32>| {
            let n = xs.len() as u32 * size[1];
            let hits = xs
                .flat_map(|x| (0..size[1]).map(move |y| (x, y)))
                .filter(|&(x, y)| is_panel(rgba, x, y))
                .count();
            hits as f64 / f64::from(n)
        };
        let right = size[0] - panel + 4..size[0] - 4;
        assert!(share(&a, right.clone()) > 0.6, "the panel is on the right");
        assert!(share(&b, right) < 0.1, "without it the stage is there");
        assert!(
            share(&a, 0..size[0] - panel - 4) < 0.1,
            "the stage is beside it"
        );
    }

    #[test]
    fn a_tour_has_no_frames() {
        let Some(gpu) = gpu() else { return };
        let tour = ff_formats::demo::open("tour").unwrap();
        let err =
            FrameMaker::new(&gpu.device, &gpu.queue, tour, FrameOptions::default()).unwrap_err();
        assert!(err.contains("tour"), "{err}");
    }

    #[test]
    fn precision_names_the_arithmetic() {
        let mut doc = Document::default();
        assert_eq!(precision_text(&doc, [1920, 1080]), "f32");
        doc.view.mag = 1e12;
        assert_eq!(precision_text(&doc, [1920, 1080]), "perturbation");
        doc.view.mag = 1e60;
        assert_eq!(precision_text(&doc, [1920, 1080]), "floatexp");
    }
}
