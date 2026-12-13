// SPDX-License-Identifier: GPL-3.0-or-later

//! The fractal canvas: GPU rendering into an egui texture, and mouse/trackpad input.

use eframe::egui::{self, Color32, PointerButton, Pos2, Rect, Sense, Vec2};
use eframe::egui_wgpu::{self, wgpu};
use ff_color::{ColorFrame, ColorPass, ColorSettings, Palette};
use ff_core::ir::ProgramParams;
use ff_core::{Complex, Viewport};
use ff_render::{FormulaPass, GpuTimer, RenderTarget};

use crate::document::{scroll_action, Document, ScrollAction, ScrollSource, ScrollUnit, Source};

/// Render-target capacities are rounded up to this many pixels so that dragging a
/// window edge does not reallocate GPU memory every frame.
const CAPACITY_STEP: u32 = 256;

/// Zoom factor for keyboard zoom and double-click.
const STEP_ZOOM: f64 = 2.0;

/// What the last render was made from.
#[derive(Clone, Debug, PartialEq)]
struct IterateKey {
    viewport: Viewport,
    source: Source,
    params: ProgramParams,
}

/// GPU state behind the canvas.
pub struct CanvasRenderer {
    render_state: egui_wgpu::RenderState,
    iterate: FormulaPass,
    color: ColorPass,
    timer: Option<GpuTimer>,
    target: Option<RenderTarget>,
    texture: Option<egui::TextureId>,
    last_iterate: Option<IterateKey>,
    last_colors: Option<(ColorSettings, ColorFrame)>,
    palette: Palette,
    max_pixels: u64,
    /// GPU time of the most recent timed frame, in milliseconds.
    pub last_gpu_ms: Option<f64>,
    /// Why the last shader could not be built, if it could not.
    pub error: Option<String>,
    /// Size actually rendered last, in pixels (smaller than the canvas only if the
    /// GPU cannot hold that many records).
    pub rendered_size: [u32; 2],
}

impl std::fmt::Debug for CanvasRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CanvasRenderer")
            .field("rendered_size", &self.rendered_size)
            .field("last_gpu_ms", &self.last_gpu_ms)
            .finish_non_exhaustive()
    }
}

impl CanvasRenderer {
    /// Creates the passes on eframe's device.
    pub fn new(render_state: &egui_wgpu::RenderState) -> Self {
        let device = &render_state.device;
        let queue = &render_state.queue;
        Self {
            iterate: FormulaPass::new(device),
            color: ColorPass::new(device, queue, &Palette::default()),
            palette: Palette::default(),
            timer: GpuTimer::new(device, queue),
            target: None,
            texture: None,
            last_iterate: None,
            last_colors: None,
            max_pixels: RenderTarget::max_pixels(&device.limits()),
            last_gpu_ms: None,
            error: None,
            rendered_size: [0, 0],
            render_state: render_state.clone(),
        }
    }

    /// "Adapter · Backend".
    pub fn adapter_summary(&self) -> String {
        ff_render::adapter_summary(&self.render_state.adapter.get_info())
    }

    /// The size to render for a canvas of `size` pixels, within GPU limits.
    fn fit_size(&self, size: [u32; 2]) -> [u32; 2] {
        let [w, h] = [size[0].max(1), size[1].max(1)];
        let pixels = u64::from(w) * u64::from(h);
        if pixels <= self.max_pixels {
            return [w, h];
        }
        let s = (self.max_pixels as f64 / pixels as f64).sqrt();
        [
            ((f64::from(w) * s) as u32).max(1),
            ((f64::from(h) * s) as u32).max(1),
        ]
    }

    /// Makes sure the target can hold `size`, (re)registering the egui texture.
    fn ensure_target(&mut self, size: [u32; 2]) {
        let [w, h] = size;
        let fits = self.target.as_ref().is_some_and(|t| {
            let (cw, ch) = t.capacity();
            // Reuse unless too small, or more than four times too big.
            t.fits(w, h) && u64::from(cw) * u64::from(ch) <= 4 * u64::from(w) * u64::from(h)
        });
        if fits {
            return;
        }
        let round = |v: u32| v.div_ceil(CAPACITY_STEP) * CAPACITY_STEP;
        let mut cap = [round(w), round(h)];
        // Rounding up must not break the device limit.
        if u64::from(cap[0]) * u64::from(cap[1]) > self.max_pixels {
            cap = [w, h];
        }
        let device = &self.render_state.device;
        let target = RenderTarget::new(device, cap[0], cap[1]);
        let mut renderer = self.render_state.renderer.write();
        match self.texture {
            Some(id) => renderer.update_egui_texture_from_wgpu_texture(
                device,
                target.output_view(),
                wgpu::FilterMode::Nearest,
                id,
            ),
            None => {
                self.texture = Some(renderer.register_native_texture(
                    device,
                    target.output_view(),
                    wgpu::FilterMode::Nearest,
                ));
            }
        }
        self.target = Some(target);
        self.last_iterate = None;
        self.last_colors = None;
    }

    /// Renders `doc` for a canvas of `size` pixels if anything changed, and returns
    /// the texture plus the UV rectangle holding the image.
    fn prepare(&mut self, doc: &Document, size: [u32; 2]) -> Option<(egui::TextureId, Rect)> {
        let render_size = self.fit_size(size);
        self.ensure_target(render_size);
        let target = self.target.as_ref()?;
        let texture = self.texture?;

        let params = doc.formula_params(render_size);
        let key = IterateKey {
            viewport: Viewport::new(doc.view, render_size[0], render_size[1]),
            source: doc.source.clone(),
            params: params.program.clone(),
        };
        let mut iterate = self.last_iterate.as_ref() != Some(&key);
        let frame = ColorFrame::for_params(&params.program);
        let mut recolor = iterate || self.last_colors != Some((doc.colors, frame));
        if self.palette != doc.palette {
            self.color
                .set_palette(&self.render_state.queue, &doc.palette);
            self.palette = doc.palette.clone();
            recolor = true;
        }

        let device = &self.render_state.device;
        let queue = &self.render_state.queue;
        let shader = if iterate {
            match self.iterate.shader(device, &doc.program(), &params.program) {
                Ok(shader) => {
                    self.error = None;
                    Some(shader)
                }
                Err(e) => {
                    // Keep showing the last image; the error goes on screen.
                    self.error = Some(e.to_string());
                    self.last_iterate = Some(key.clone());
                    iterate = false;
                    None
                }
            }
        } else {
            None
        };
        if recolor && (iterate || self.last_iterate.is_some()) {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("canvas frame"),
            });
            let writes = self.timer.as_mut().and_then(GpuTimer::frame_writes);
            let (first, last, only) = match writes {
                Some(w) => (Some(w.first), Some(w.last), Some(w.only)),
                None => (None, None, None),
            };
            if let (true, Some(shader)) = (iterate, &shader) {
                self.iterate
                    .encode(device, queue, &mut encoder, target, shader, &params, first);
            }
            self.color.encode(
                device,
                queue,
                &mut encoder,
                target.records(),
                target.output_view(),
                target.generation(),
                render_size,
                &doc.colors,
                &frame,
                if iterate { last } else { only },
            );
            if let Some(timer) = self.timer.as_mut() {
                timer.resolve(&mut encoder);
            }
            queue.submit([encoder.finish()]);
            if let Some(timer) = self.timer.as_mut() {
                timer.after_submit();
            }
            self.last_iterate = Some(key);
            self.last_colors = Some((doc.colors, frame));
            self.rendered_size = render_size;
        }

        if let Some(timer) = self.timer.as_mut() {
            if timer.is_pending() {
                // Fires map callbacks without blocking.
                let _ = device.poll(wgpu::PollType::Poll);
                if let Some(ms) = timer.try_take_ms() {
                    self.last_gpu_ms = Some(ms);
                }
            }
        }

        let (cw, ch) = target.capacity();
        let uv = Rect::from_min_max(
            Pos2::ZERO,
            Pos2::new(
                render_size[0] as f32 / cw as f32,
                render_size[1] as f32 / ch as f32,
            ),
        );
        Some((texture, uv))
    }

    /// The image last rendered, as 8-bit sRGB RGBA: width, height and pixels.
    /// Blocks until the GPU has finished it.
    pub fn read_image(&self) -> Option<(u32, u32, Vec<u8>)> {
        let target = self.target.as_ref()?;
        self.last_iterate.as_ref()?;
        let [w, h] = self.rendered_size;
        if w == 0 || h == 0 {
            return None;
        }
        let pixels = ff_render::read_output_rgba(
            &self.render_state.device,
            &self.render_state.queue,
            target,
            w,
            h,
        );
        let rgba = pixels
            .into_iter()
            .flat_map(|p| p.map(ff_color::to_u8))
            .collect();
        Some((w, h, rgba))
    }

    /// How many iterate passes have run (color-only changes must not add any).
    pub fn iterate_dispatches(&self) -> u64 {
        self.iterate.dispatch_count()
    }

    /// Whether a timing readback is still outstanding.
    pub fn timer_pending(&self) -> bool {
        self.timer.as_ref().is_some_and(GpuTimer::is_pending)
    }
}

/// Per-frame facts about the canvas, for the status bar.
#[derive(Clone, Copy, Debug, Default)]
pub struct CanvasInfo {
    /// Complex coordinate under the pointer.
    pub cursor: Option<Complex>,
    /// Canvas size in physical pixels.
    pub size_px: [u32; 2],
}

/// Shows the canvas and applies pan/zoom input to `doc`.
pub fn canvas_ui(
    ui: &mut egui::Ui,
    doc: &mut Document,
    renderer: Option<&mut CanvasRenderer>,
    gpu_error: Option<&str>,
) -> CanvasInfo {
    let rect = ui.available_rect_before_wrap();
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let ppp = ui.ctx().pixels_per_point();
    let size_px = physical_size(rect.size(), ppp);
    let to_px = |p: Pos2| ((p.x - rect.min.x) * ppp, (p.y - rect.min.y) * ppp);
    let mut viewport = Viewport::new(doc.view, size_px[0], size_px[1]);

    // Drag with any button pans (left-drag becomes the zoom box in M5).
    let dragging = [
        PointerButton::Primary,
        PointerButton::Secondary,
        PointerButton::Middle,
    ]
    .into_iter()
    .any(|b| response.dragged_by(b));
    if dragging {
        let d = response.drag_delta() * ppp;
        viewport.pan_pixels(f64::from(d.x), f64::from(d.y));
    }
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }

    if let Some(pointer) = response.hover_pos() {
        let (px, py) = to_px(pointer);
        let (px, py) = (f64::from(px), f64::from(py));
        let (events, pinch) = ui.input(|i| (i.events.clone(), i.zoom_delta()));
        for event in events {
            if let egui::Event::MouseWheel {
                unit,
                delta,
                source,
                modifiers,
                ..
            } = event
            {
                let source = match source {
                    egui::MouseWheelSource::Trackpad | egui::MouseWheelSource::Momentum => {
                        ScrollSource::Trackpad
                    }
                    _ => ScrollSource::WheelOrUnknown,
                };
                let unit = match unit {
                    egui::MouseWheelUnit::Point => ScrollUnit::Point,
                    egui::MouseWheelUnit::Line => ScrollUnit::Line,
                    egui::MouseWheelUnit::Page => ScrollUnit::Page,
                };
                let zoom_modifier = modifiers.ctrl || modifiers.command;
                match scroll_action(source, unit, [delta.x, delta.y], zoom_modifier) {
                    ScrollAction::Zoom(f) => viewport.zoom_at_pixel(px, py, f),
                    ScrollAction::Pan(dx, dy) => {
                        viewport.pan_pixels(f64::from(dx * ppp), f64::from(dy * ppp));
                    }
                    ScrollAction::Ignore => {}
                }
            }
        }
        if pinch != 1.0 {
            viewport.zoom_at_pixel(px, py, f64::from(pinch));
        }
        if response.double_clicked_by(PointerButton::Primary) {
            viewport.zoom_at_pixel(px, py, STEP_ZOOM);
        } else if response.double_clicked_by(PointerButton::Secondary) {
            viewport.zoom_at_pixel(px, py, 1.0 / STEP_ZOOM);
        }
    }

    // Keyboard, unless a text field has focus.
    if !ui.ctx().egui_wants_keyboard_input() {
        let (w, h) = (f64::from(size_px[0]), f64::from(size_px[1]));
        ui.input(|i| {
            use egui::Key;
            if i.key_pressed(Key::PageUp) {
                viewport.zoom_at_pixel(w / 2.0, h / 2.0, STEP_ZOOM);
            }
            if i.key_pressed(Key::PageDown) {
                viewport.zoom_at_pixel(w / 2.0, h / 2.0, 1.0 / STEP_ZOOM);
            }
            let step = 0.1 * w.min(h);
            if i.key_pressed(Key::ArrowLeft) {
                viewport.pan_pixels(step, 0.0);
            }
            if i.key_pressed(Key::ArrowRight) {
                viewport.pan_pixels(-step, 0.0);
            }
            if i.key_pressed(Key::ArrowUp) {
                viewport.pan_pixels(0.0, step);
            }
            if i.key_pressed(Key::ArrowDown) {
                viewport.pan_pixels(0.0, -step);
            }
        });
    }
    doc.view = viewport.view;

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, Color32::BLACK);
    match renderer {
        Some(renderer) => {
            if let Some((texture, uv)) = renderer.prepare(doc, size_px) {
                painter.image(texture, rect, uv, Color32::WHITE);
            }
            if let Some(error) = &renderer.error {
                painter.text(
                    rect.left_top() + Vec2::new(12.0, 12.0),
                    egui::Align2::LEFT_TOP,
                    error,
                    egui::FontId::monospace(13.0),
                    Color32::from_rgb(255, 120, 100),
                );
            }
            if renderer.timer_pending() {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(30));
            }
        }
        None => {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                gpu_error.unwrap_or("No GPU renderer available"),
                egui::FontId::proportional(16.0),
                Color32::LIGHT_GRAY,
            );
        }
    }

    CanvasInfo {
        cursor: response.hover_pos().map(|p| {
            let (x, y) = to_px(p);
            viewport.pixel_to_complex(f64::from(x), f64::from(y))
        }),
        size_px,
    }
}

/// Canvas size in physical pixels: the canvas renders at native resolution.
pub fn physical_size(size_points: Vec2, pixels_per_point: f32) -> [u32; 2] {
    [
        (size_points.x * pixels_per_point).round().max(1.0) as u32,
        (size_points.y * pixels_per_point).round().max(1.0) as u32,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_size_rounds_and_never_hits_zero() {
        assert_eq!(physical_size(Vec2::new(800.0, 600.0), 2.0), [1600, 1200]);
        assert_eq!(physical_size(Vec2::new(0.2, 0.0), 1.0), [1, 1]);
        assert_eq!(physical_size(Vec2::new(100.3, 50.6), 1.5), [150, 76]);
    }
}
