// SPDX-License-Identifier: GPL-3.0-or-later

//! The Showcase on screen: each frame the player's [`Picture`] is rendered
//! through the [`StageRenderer`], the same way a saved movie's frames are,
//! and shown in place of the canvas. Deep dives come from the zoom
//! [`Ladder`], which starts rendering when the Showcase does.
//!
//! With `FF_DEMO_LOG=path` set, every presented frame is written to a CSV
//! frame log (wall time, show time, step, magnification, stage time), from
//! which CI checks the Showcase's length and that no frame took too long.

use std::io::Write as _;
use std::time::Instant;

use eframe::egui;
use eframe::egui_wgpu::{self, wgpu};

use super::frames::precision_text;
use super::ladder::Ladder;
use super::picture::Picture;
use super::rich::LiveValues;
use super::stage::{Provider, StageRenderer};
use super::Player;

/// Most pixels the stage renders live; a larger window shows the stage
/// scaled up (a 1080p stage is what the engine keeps at 60 frames a second).
pub const MAX_LIVE_PIXELS: f64 = 1920.0 * 1080.0;

/// The environment variable naming the frame log.
pub const LOG_VAR: &str = "FF_DEMO_LOG";

/// The live stage (see the module notes).
pub struct LiveStage {
    stage: StageRenderer,
    ladder: Option<Ladder>,
    ladder_started: bool,
    /// The stage image as an egui texture, and the size it was registered at.
    texture: Option<(egui::TextureId, [u32; 2])>,
    last_step: Option<usize>,
    warmed: Option<usize>,
    /// The picture last shown, for the overlays.
    picture: Picture,
    /// The stage's size and quality last frame.
    size: [u32; 2],
    quality: f32,
    /// Iterate passes when the step began, for "re-renders".
    step_passes: Option<(usize, u64)>,
    /// Milliseconds the last frame's stage took.
    pub stage_ms: f64,
    log: Option<FrameLog>,
    /// Why the stage could not render, if it could not.
    pub error: Option<String>,
}

impl std::fmt::Debug for LiveStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveStage")
            .field("size", &self.size)
            .field("quality", &self.quality)
            .field("ladder", &self.ladder)
            .finish_non_exhaustive()
    }
}

/// The CSV frame log.
struct FrameLog {
    out: std::io::BufWriter<std::fs::File>,
    started: Instant,
}

impl LiveStage {
    /// A stage on eframe's device.
    pub fn new(render_state: &egui_wgpu::RenderState) -> Self {
        let log = std::env::var_os(LOG_VAR).and_then(|path| {
            let file = std::fs::File::create(&path)
                .map_err(|e| log::warn!("{LOG_VAR}: {e}"))
                .ok()?;
            let mut out = std::io::BufWriter::new(file);
            let _ = writeln!(out, "wall_s,show_s,step,mag,stage_ms,held,state");
            Some(FrameLog {
                out,
                started: Instant::now(),
            })
        });
        Self {
            stage: StageRenderer::new(&render_state.device, &render_state.queue),
            ladder: None,
            ladder_started: false,
            texture: None,
            last_step: None,
            warmed: None,
            picture: Picture::default(),
            size: [0, 0],
            quality: 1.0,
            step_passes: None,
            stage_ms: 0.0,
            log,
            error: None,
        }
    }

    /// The stage size and quality for a canvas of `px` pixels at `quality`
    /// (the canvas's own setting), within [`MAX_LIVE_PIXELS`].
    pub fn fit(px: [u32; 2], quality: f32) -> ([u32; 2], f32) {
        let px = [px[0].max(1), px[1].max(1)];
        let pixels = f64::from(px[0]) * f64::from(px[1]);
        let cap = (MAX_LIVE_PIXELS / pixels).sqrt().min(1.0) as f32;
        (px, (quality * cap).clamp(0.05, 1.0))
    }

    /// Renders the player's picture for a stage of `px` pixels at
    /// `quality`, and returns the texture to show and the part of it the
    /// stage fills. Also hands the player the zoom ladder's limit for its
    /// next tick.
    pub fn frame(
        &mut self,
        render_state: &egui_wgpu::RenderState,
        player: &mut Player,
        px: [u32; 2],
        quality: f32,
    ) -> Option<egui::TextureId> {
        let started = Instant::now();
        let (device, queue) = (&render_state.device, &render_state.queue);
        let (size, quality) = Self::fit(px, quality);
        let (step, t) = player.position();
        if !self.ladder_started {
            self.ladder_started = true;
            // The deep layer fills the stage at its quality.
            let ladder_px = size.map(|v| ((v as f32 * quality).round() as u32).max(1));
            self.ladder = Ladder::start(
                (device, queue),
                crate::worker_gpu::of(render_state),
                &player.demo,
                player.timeline(),
                ladder_px,
            );
        }
        let mut held = false;
        if let Some(ladder) = self.ladder.as_mut() {
            ladder.pump(step, t);
            let limit = ladder.limit(step);
            held = limit.is_some_and(|l| t >= l - 1.0);
            player.set_limit(limit);
        }
        let picture = player.picture();
        if self.last_step.is_some_and(|s| s != step) && picture.previous > 0.0 {
            // What the screen showed as the step ended is what it fades from.
            self.stage.keep_as_previous(device, queue);
        }
        self.last_step = Some(step);
        let provider = self.ladder.as_mut().map(|l| l as &mut dyn Provider);
        match self
            .stage
            .render(device, queue, &picture, size, quality, provider)
        {
            Ok(_) => self.error = None,
            Err(e) => {
                if self.error.as_deref() != Some(e.as_str()) {
                    log::warn!("demo stage: {e}");
                }
                self.error = Some(e);
            }
        }
        if self.step_passes.is_none_or(|(s, _)| s != step) {
            self.step_passes = Some((step, self.stage.passes()));
        }
        // Compile the next step's shaders now, not as it starts.
        if self.warmed != Some(step) {
            self.warmed = Some(step);
            if step + 1 < player.demo.steps.len() {
                let next = Picture::at(player.timeline(), &player.demo, step + 1, 0.0);
                self.stage.warm(device, &next, size, quality);
            }
        }
        self.picture = picture;
        self.size = size;
        self.quality = quality;
        self.stage_ms = started.elapsed().as_secs_f64() * 1e3;
        if let Some(log) = self.log.as_mut() {
            let show = player.timeline().start_of(step) + t;
            let mag = self.picture.main_doc().map_or(0.0, |d| d.view.mag);
            let _ = writeln!(
                log.out,
                "{:.4},{show:.4},{step},{mag:e},{:.2},{},{}",
                log.started.elapsed().as_secs_f64(),
                self.stage_ms,
                u8::from(held),
                if player.is_finished() {
                    "finished"
                } else {
                    "playing"
                },
            );
        }
        let image = self.stage.image()?;
        let mut renderer = render_state.renderer.write();
        match self.texture {
            Some((id, s)) if s == image.size() => Some(id),
            Some((id, _)) => {
                renderer.update_egui_texture_from_wgpu_texture(
                    device,
                    image.view(),
                    wgpu::FilterMode::Linear,
                    id,
                );
                self.texture = Some((id, image.size()));
                Some(id)
            }
            None => {
                let id = renderer.register_native_texture(
                    device,
                    image.view(),
                    wgpu::FilterMode::Linear,
                );
                self.texture = Some((id, image.size()));
                Some(id)
            }
        }
    }

    /// The picture last shown.
    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    /// The stage's size in pixels and the quality its layers render at.
    pub fn size(&self) -> ([u32; 2], f32) {
        (self.size, self.quality)
    }

    /// The live values the overlays and notes show, for the picture last
    /// shown; `frame_ms` is the app's own frame time.
    pub fn values(&self, frame_ms: f64) -> LiveValues {
        let Some(doc) = self.picture.main_doc() else {
            return LiveValues::default();
        };
        let mut v = LiveValues::of(doc);
        v.precision = precision_text(doc, self.size);
        v.frame_ms = frame_ms;
        v.dispatches = self.stage.passes();
        v.rerenders = v
            .dispatches
            .saturating_sub(self.step_passes.map_or(0, |(_, p)| p));
        v
    }

    /// Writes the frame log out (the app calls this as the demo ends).
    pub fn flush_log(&mut self) {
        if let Some(log) = self.log.as_mut() {
            let _ = log.out.flush();
        }
    }

    /// Frees the stage texture (the demo is over).
    pub fn release(&mut self, render_state: &egui_wgpu::RenderState) {
        self.flush_log();
        if let Some((id, _)) = self.texture.take() {
            render_state.renderer.write().free_texture(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_big_window_renders_at_most_1080p_worth() {
        let (size, q) = LiveStage::fit([2880, 1800], 1.0);
        assert_eq!(size, [2880, 1800]);
        let pixels = 2880.0 * 1800.0 * f64::from(q * q);
        assert!((pixels - MAX_LIVE_PIXELS).abs() / MAX_LIVE_PIXELS < 0.01);
        assert_eq!(LiveStage::fit([1280, 720], 1.0).1, 1.0);
        assert_eq!(LiveStage::fit([1280, 720], 0.5).1, 0.5);
    }
}
