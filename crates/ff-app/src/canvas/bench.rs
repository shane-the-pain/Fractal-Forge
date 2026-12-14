// SPDX-License-Identifier: GPL-3.0-or-later

//! Timing the canvas while the view pans (docs/specs/smooth-navigation.md):
//! the real canvas renderer on a headless GPU, a scripted drag of whole-pixel
//! moves, and how long each frame's work takes and how long the canvas
//! shows anything less than a whole image; then a zoom, and how soon a
//! preview of the new image covers the stand-in. `ff-cli bench-pan` runs it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, mutex::RwLock};
use eframe::egui_wgpu::{self, wgpu};

use super::{CanvasRenderer, Overscan};
use crate::document::Document;
use crate::navigate::LocalFrame;

/// eframe's render state for a headless GPU, for the canvas renderer
/// outside a window.
pub fn render_state_for(gpu: &ff_render::GpuContext) -> egui_wgpu::RenderState {
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let renderer = egui_wgpu::Renderer::new(&gpu.device, format, Default::default());
    egui_wgpu::RenderState {
        adapter: gpu.adapter.clone(),
        available_adapters: vec![gpu.adapter.clone()],
        instance: gpu.instance.clone(),
        device: gpu.device.clone(),
        queue: gpu.queue.clone(),
        target_format: format,
        renderer: Arc::new(RwLock::new(renderer)),
    }
}

/// The scripted drag: frame `k`'s move in pixels, 1 to 40 sideways (the
/// direction turning every 20 frames) and up to 8 up or down.
pub fn drag_step(k: usize) -> (f64, f64) {
    let dx = 1 + (k * 7) % 40;
    let sign = if (k / 20).is_multiple_of(2) {
        1.0
    } else {
        -1.0
    };
    let dy = ((k * 3) % 17) as f64 - 8.0;
    (sign * dx as f64, dy)
}

/// What a scripted drag measured.
#[derive(Clone, Debug, Default)]
pub struct PanBench {
    /// Canvas size in pixels, and the margin around it.
    pub size: [u32; 2],
    pub margin: u32,
    /// Time to the first whole image (and its margin), in milliseconds.
    pub first_image_ms: f64,
    /// Each drag frame's work, CPU and GPU, in milliseconds.
    pub frame_ms: Vec<f64>,
    /// Each drag frame in parts (`frame_ms` is their sum).
    pub frames: Vec<DragFrame>,
    /// After each drag frame, how long the GPU took to answer a submission
    /// with no work in it, in milliseconds: what the device itself adds.
    pub idle_round_trip_ms: Vec<f64>,
    /// Drag frames after whose GPU work the canvas still lacked part of the
    /// image.
    pub frames_behind: usize,
    /// The longest time the canvas lacked part of the image, in milliseconds.
    pub longest_behind_ms: f64,
    /// Drag frames that moved the image instead of starting over.
    pub shifts: u64,
    /// Pixels iterated during the drag, and the canvas's size in pixels.
    pub pixels_iterated: u64,
    /// Reference orbits computed during the drag (deep zoom).
    pub references: u64,
    /// The arithmetic used.
    pub precision: String,
    /// After the drag, a zoom: milliseconds until the canvas showed a
    /// preview of the new image (`None` if the image came without one).
    pub preview_ms: Option<f64>,
    /// Frames until then.
    pub preview_frames: usize,
}

/// One drag frame in parts.
#[derive(Clone, Copy, Debug, Default)]
pub struct DragFrame {
    /// Milliseconds in `prepare` (the CPU's part, which sends the GPU its
    /// work) and moving the view.
    pub prepare_ms: f64,
    /// Milliseconds then spent waiting for the GPU to finish.
    pub wait_ms: f64,
    /// Pixels computed this frame.
    pub pixels: u64,
}

/// Times a submission with no work in it, from submit to done.
fn idle_round_trip(r: &CanvasRenderer) -> f64 {
    let rs = &r.render_state;
    let t = Instant::now();
    let encoder = rs
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("idle round trip"),
        });
    rs.queue.submit([encoder.finish()]);
    wait(r);
    ms_since(t)
}

/// Waits until the GPU has done everything `r` sent it.
fn wait(r: &CanvasRenderer) {
    let _ = r
        .render_state
        .device
        .poll(wgpu::PollType::wait_indefinitely());
}

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

/// Renders `doc` on a `size` canvas, then drags it for `frames` frames,
/// one move each, waiting for the GPU after each frame.
pub fn bench_pan(
    rs: &egui_wgpu::RenderState,
    doc: &mut Document,
    size: [u32; 2],
    overscan: Overscan,
    frames: usize,
) -> PanBench {
    let ctx = egui::Context::default();
    let mut r = CanvasRenderer::new(rs);
    doc.sync_precise_center();
    let start = Instant::now();
    loop {
        r.prepare(doc, size, overscan, &ctx);
        wait(&r);
        if !r.working() {
            break;
        }
    }
    let first_image_ms = ms_since(start);
    let mut out = PanBench {
        size,
        margin: overscan.margin,
        first_image_ms,
        precision: r.precision.label().to_owned(),
        ..PanBench::default()
    };
    let (shifts, pixels, references) = (r.shifts, r.pixels_iterated, r.deep_kit.references);
    let mut behind_since: Option<Instant> = None;
    for k in 0..frames {
        let t = Instant::now();
        let before = r.pixels_iterated;
        let (dx, dy) = drag_step(k);
        let mut frame = LocalFrame::new(size, doc.view.mag, doc.frame_terms);
        frame.pan(dx, dy);
        doc.move_view(frame.offset, frame.mag);
        r.prepare(doc, size, overscan, &ctx);
        let prepare_ms = ms_since(t);
        wait(&r);
        let total = ms_since(t);
        out.frame_ms.push(total);
        out.frames.push(DragFrame {
            prepare_ms,
            wait_ms: total - prepare_ms,
            pixels: r.pixels_iterated - before,
        });
        out.idle_round_trip_ms.push(idle_round_trip(&r));
        // Batches sent this frame are done (the GPU was waited for).
        if r.visible_pixels_left() > 0 {
            out.frames_behind += 1;
            behind_since.get_or_insert(t);
        } else if let Some(since) = behind_since.take() {
            out.longest_behind_ms = out.longest_behind_ms.max(ms_since(since));
        }
    }
    out.shifts = r.shifts - shifts;
    out.references = r.deep_kit.references - references;
    // Let the last strips come in, timing how long the canvas lacked them.
    while r.visible_pixels_left() > 0 {
        r.prepare(doc, size, overscan, &ctx);
        wait(&r);
    }
    if let Some(since) = behind_since {
        out.longest_behind_ms = out.longest_behind_ms.max(ms_since(since));
    }
    out.pixels_iterated = r.pixels_iterated - pixels;
    (out.preview_ms, out.preview_frames) = zoom_to_preview(&mut r, doc, size, overscan, &ctx);
    out
}

/// Zooms `doc` in by 2 about a point off the centre, as a wheel or a double
/// click does, and times how long `r` takes to show a preview of the new
/// image (waiting for the GPU after each frame): milliseconds and frames, or
/// `None` if the image came in without one.
fn zoom_to_preview(
    r: &mut CanvasRenderer,
    doc: &mut Document,
    size: [u32; 2],
    overscan: Overscan,
    ctx: &egui::Context,
) -> (Option<f64>, usize) {
    let t = Instant::now();
    let mut frame = LocalFrame::new(size, doc.view.mag, doc.frame_terms);
    frame.zoom_at(f64::from(size[0]) * 0.4, f64::from(size[1]) * 0.4, 2.0);
    doc.move_view(frame.offset, frame.mag);
    for frames in 1..100_000 {
        let shown = r.prepare(doc, size, overscan, ctx);
        wait(r);
        let preview = r.small.texture;
        if shown.layers.iter().any(|(id, ..)| Some(*id) == preview) {
            return (Some(ms_since(t)), frames);
        }
        if !r.busy() {
            return (None, frames);
        }
    }
    (None, 0)
}

/// How long new images took, from scratch, with one margin setting.
#[derive(Clone, Debug, Default)]
pub struct FirstImage {
    /// The margin the images had, in pixels.
    pub margin: u32,
    /// Milliseconds until every visible pixel was computed, one per run.
    pub visible_ms: Vec<f64>,
    /// Milliseconds until the image and its margin were done, one per run.
    pub whole_ms: Vec<f64>,
}

/// Makes `r` forget its image, so that its next frame starts a new one
/// from nothing.
fn forget(r: &mut CanvasRenderer) {
    r.last_iterate = None;
    r.image = None;
    r.f32_job = None;
    r.deep = None;
    r.deep_kit.forget();
    r.drawn_job = None;
}

/// Renders `doc` on a `size` canvas from scratch `runs` times with each of
/// `overscans`, taking turns (in the opposite order every other round) so
/// that each sees the same GPU and clocks, and times every image. One
/// untimed round first compiles the shaders.
pub fn bench_first_image(
    rs: &egui_wgpu::RenderState,
    doc: &mut Document,
    size: [u32; 2],
    overscans: &[Overscan],
    runs: usize,
) -> Vec<FirstImage> {
    let ctx = egui::Context::default();
    doc.sync_precise_center();
    let mut renderers: Vec<CanvasRenderer> =
        overscans.iter().map(|_| CanvasRenderer::new(rs)).collect();
    let mut out = vec![FirstImage::default(); overscans.len()];
    for round in 0..=runs {
        let mut order: Vec<usize> = (0..overscans.len()).collect();
        if round % 2 == 1 {
            order.reverse();
        }
        for i in order {
            let (r, overscan, result) = (&mut renderers[i], overscans[i], &mut out[i]);
            forget(r);
            let start = Instant::now();
            let mut visible = None;
            loop {
                r.prepare(doc, size, overscan, &ctx);
                wait(r);
                // Batches sent are done (the GPU was waited for).
                if visible.is_none() && r.visible_pixels_left() == 0 {
                    visible = Some(ms_since(start));
                }
                if !r.working() {
                    break;
                }
            }
            let whole = ms_since(start);
            result.margin = r.image.as_ref().map_or(0, |(key, _, _)| key.margin);
            if round > 0 {
                result.visible_ms.push(visible.unwrap_or(whole));
                result.whole_ms.push(whole);
            }
        }
    }
    out
}

/// Renders `doc` from scratch on `r` as the app does at `hz` frames a
/// second (each frame's work, then a wait until the next frame, never for
/// the GPU), and counts the frames until the image and its margin are whole.
pub fn paced_frames(
    r: &mut CanvasRenderer,
    doc: &Document,
    size: [u32; 2],
    overscan: Overscan,
    hz: f64,
) -> usize {
    let ctx = egui::Context::default();
    let period = Duration::from_secs_f64(1.0 / hz);
    forget(r);
    let mut frames = 0;
    loop {
        let t = Instant::now();
        r.prepare(doc, size, overscan, &ctx);
        frames += 1;
        if !r.working() || frames >= 10_000 {
            return frames;
        }
        if let Some(rest) = period.checked_sub(t.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drag_moves_every_frame_by_up_to_forty_pixels() {
        for k in 0..200 {
            let (dx, dy) = drag_step(k);
            assert!((1.0..=40.0).contains(&dx.abs()), "{k}: {dx}");
            assert!(dy.abs() <= 8.0);
            assert_eq!(dx.fract(), 0.0);
        }
    }

    #[test]
    fn new_images_are_timed_with_and_without_the_margin() {
        let Some(gpu) = crate::test_gpu::gpu() else {
            return;
        };
        let rs = render_state_for(&gpu);
        let mut doc = Document::default();
        let with = Overscan {
            margin: 16,
            deep: true,
        };
        let without = Overscan {
            margin: 0,
            deep: true,
        };
        let r = bench_first_image(&rs, &mut doc, [200, 120], &[with, without], 2);
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].margin, r[1].margin), (16, 0));
        for result in &r {
            assert_eq!(result.visible_ms.len(), 2);
            assert_eq!(result.whole_ms.len(), 2);
            for (v, w) in result.visible_ms.iter().zip(&result.whole_ms) {
                assert!(*v > 0.0 && v <= w, "{v} {w}");
            }
        }
    }

    #[test]
    fn at_sixty_frames_a_second_batches_stay_big() {
        // Its frame count is for a GPU of its own: on Windows' software
        // adapter, the deep tests running beside it doubled it.
        crate::test_gpu::alone();
        let Some(gpu) = crate::test_gpu::gpu() else {
            return;
        };
        let rs = render_state_for(&gpu);
        let size = [640, 400];
        let os = Overscan {
            margin: 0,
            deep: true,
        };
        // With the GPU's timestamps where it has them, and without.
        for timer in [true, false] {
            let mut r = CanvasRenderer::new(&rs);
            if !timer {
                r.timer = None;
            }
            let mut doc = Document::default();
            doc.sync_precise_center();
            // The first image teaches the sizer; the second is timed.
            paced_frames(&mut r, &doc, size, os, 60.0);
            doc.view.mag *= 1.5;
            doc.sync_precise_center();
            let frames = paced_frames(&mut r, &doc, size, os, 60.0);
            // A preview and sixteen batches, give or take: when each frame's
            // wait counted as GPU time, batches shrank to 4,096 pixels and
            // this image took about 65 frames.
            assert!(frames <= 40, "timer {timer}: {frames} frames");
            assert!(
                r.sizer.pixels() >= 4 * ff_render::BatchSizer::MIN_PIXELS,
                "timer {timer}: {} pixels a batch",
                r.sizer.pixels()
            );
        }
    }

    #[test]
    fn a_short_drag_shifts_every_frame() {
        let Some(gpu) = crate::test_gpu::gpu() else {
            return;
        };
        let rs = render_state_for(&gpu);
        let mut doc = Document::default();
        let b = bench_pan(&rs, &mut doc, [200, 120], Overscan::default(), 10);
        assert_eq!(b.frame_ms.len(), 10);
        assert_eq!(b.shifts, 10);
        // Each frame in parts: its pixels add up to the drag's.
        assert_eq!((b.frames.len(), b.idle_round_trip_ms.len()), (10, 10));
        let pixels: u64 = b.frames.iter().map(|f| f.pixels).sum();
        assert!(pixels <= b.pixels_iterated && pixels > 0, "{pixels}");
        for (f, ms) in b.frames.iter().zip(&b.frame_ms) {
            assert!((f.prepare_ms + f.wait_ms - ms).abs() < 1e-6);
        }
        assert_eq!(b.references, 0);
    }
}
