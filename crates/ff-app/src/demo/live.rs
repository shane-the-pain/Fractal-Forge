// SPDX-License-Identifier: GPL-3.0-or-later

//! The Showcase on screen: each frame the player's [`Picture`] is rendered
//! through the [`StageRenderer`], the same way a saved movie's frames are,
//! and shown in place of the canvas. Deep dives come from the zoom
//! [`Ladder`], which starts rendering when the Showcase does.
//!
//! The show's clock waits at the start until starting costs no frames
//! ([`WarmUp`]): the first frame compiles every step's shaders and the
//! ladder's worker compiles its own, which can hold frames back for a third
//! of a second on a slow GPU, a stutter the viewer would see in the
//! fade-in. The stage shows the show's first frame meanwhile (the
//! Showcase's is black: it fades in).
//!
//! With `FF_DEMO_LOG=path` set, every presented frame is written to a CSV
//! frame log (wall time, show time, step, magnification, stage time, the
//! ladder's and the next step's share of it, whether the ladder held the
//! show, and its state: `warming`, `playing` or `finished`), from which CI
//! checks the Showcase's length and that no frame took too long.

use std::io::Write as _;
use std::time::{Duration, Instant};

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
    warm_up: WarmUp,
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

/// Holds the show's clock at its start until starting costs no frames (see
/// the module notes): until the zoom ladder's worker is ready and two
/// frames in a row came within [`WarmUp::CALM`] of the one before, and at
/// most for [`WarmUp::LIMIT`].
#[derive(Debug, Default)]
struct WarmUp {
    began: Option<Instant>,
    last: Option<Instant>,
    calm: u32,
    done: bool,
}

impl WarmUp {
    /// A frame this soon after the last one is calm.
    const CALM: Duration = Duration::from_millis(100);
    /// Calm frames in a row the show waits for.
    const CALM_FRAMES: u32 = 2;
    /// Longest the show waits.
    const LIMIT: Duration = Duration::from_secs(5);

    /// A frame beginning at `now`, with the ladder `ready` (or none):
    /// whether the show's clock may run.
    fn frame(&mut self, now: Instant, ready: bool) -> bool {
        if self.done {
            return true;
        }
        let began = *self.began.get_or_insert(now);
        let calm = self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) <= Self::CALM);
        self.last = Some(now);
        self.calm = if calm { self.calm + 1 } else { 0 };
        self.done = (ready && self.calm >= Self::CALM_FRAMES)
            || now.saturating_duration_since(began) >= Self::LIMIT;
        self.done
    }
}

/// Milliseconds since `t`.
fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

impl LiveStage {
    /// A stage on eframe's device.
    pub fn new(render_state: &egui_wgpu::RenderState) -> Self {
        let log = std::env::var_os(LOG_VAR).and_then(|path| {
            let file = std::fs::File::create(&path)
                .map_err(|e| log::warn!("{LOG_VAR}: {e}"))
                .ok()?;
            let mut out = std::io::BufWriter::new(file);
            let _ = writeln!(
                out,
                "wall_s,show_s,step,mag,stage_ms,ladder_ms,warm_ms,held,state"
            );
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
            warm_up: WarmUp::default(),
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
        let mut limit = None;
        if let Some(ladder) = self.ladder.as_mut() {
            ladder.pump(step, t);
            limit = ladder.limit(step);
            held = limit.is_some_and(|l| t >= l - 1.0);
        }
        let ladder_ms = ms_since(started);
        let ready = self.ladder.as_ref().is_none_or(Ladder::ready);
        let playing = self.warm_up.frame(started, ready);
        player.set_limit(if playing { limit } else { Some(0.0) });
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
        // Compile every step's shaders while the show waits at its start,
        // and the next step's again as each step starts (a no-op unless
        // they were dropped since), rather than as a step needs them.
        let warm_began = Instant::now();
        if self.warmed != Some(step) {
            let steps = if self.warmed.is_none() {
                0..player.demo.steps.len()
            } else {
                step + 1..(step + 2).min(player.demo.steps.len())
            };
            self.warmed = Some(step);
            for i in steps {
                let picture = Picture::at(player.timeline(), &player.demo, i, 0.0);
                self.stage.warm(device, &picture, size, quality);
            }
        }
        let warm_ms = ms_since(warm_began);
        self.picture = picture;
        self.size = size;
        self.quality = quality;
        self.stage_ms = ms_since(started);
        if let Some(log) = self.log.as_mut() {
            let show = player.timeline().start_of(step) + t;
            let mag = self.picture.main_doc().map_or(0.0, |d| d.view.mag);
            let state = if !playing {
                "warming"
            } else if player.is_finished() {
                "finished"
            } else {
                "playing"
            };
            let _ = writeln!(
                log.out,
                "{:.4},{show:.4},{step},{mag:e},{:.2},{ladder_ms:.2},{warm_ms:.2},{},{state}",
                log.started.elapsed().as_secs_f64(),
                self.stage_ms,
                u8::from(held),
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

    #[test]
    fn the_show_starts_once_frames_are_calm_and_the_ladder_is_ready() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // A slow first frame (compiling), then two calm ones.
        let mut w = WarmUp::default();
        assert!(!w.frame(at(0), true));
        assert!(!w.frame(at(365), true), "after a slow frame");
        assert!(!w.frame(at(381), true), "one calm frame");
        assert!(w.frame(at(397), true), "two calm frames in a row");
        assert!(w.frame(at(2000), true), "and once going it does not stop");
        // Calm frames, but the ladder's worker is not ready yet.
        let mut w = WarmUp::default();
        for i in 0..10 {
            assert!(!w.frame(at(i * 16), false));
        }
        assert!(w.frame(at(160), true), "ready, after calm frames");
        // Never calm: it starts after the limit anyway.
        let mut w = WarmUp::default();
        let mut ms = 0;
        while ms < 5000 {
            assert!(!w.frame(at(ms), true), "{ms} ms");
            ms += 200;
        }
        assert!(w.frame(at(5000), false), "at the limit, ready or not");
    }
}
