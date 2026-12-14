// SPDX-License-Identifier: GPL-3.0-or-later

//! The floating Julia preview: the Julia set for the point under the cursor,
//! for Mandelbrot-family types, rendered at 256×256 whenever the point moves.
//! The same small renderer draws the Explain panel's "Where c lives" map.

use eframe::egui;
use eframe::egui_wgpu::{self, wgpu};
use ff_color::{ColorFrame, ColorPass, ColorSettings, Palette};
use ff_core::ir::ProgramParams;
use ff_core::Complex;
use ff_render::{FormulaPass, RenderTarget};

use crate::document::Document;

/// Preview size in pixels.
pub const PREVIEW_SIZE: u32 = 256;

/// Iteration cap for the preview, so it keeps up with the cursor.
const PREVIEW_MAX_ITER: u32 = 1000;

/// GPU state of the preview.
pub struct JuliaPreview {
    render_state: egui_wgpu::RenderState,
    size: u32,
    iterate: FormulaPass,
    color: ColorPass,
    palette: Palette,
    target: RenderTarget,
    texture: egui::TextureId,
    last: Option<(ProgramParams, ColorSettings)>,
}

impl std::fmt::Debug for JuliaPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JuliaPreview").finish_non_exhaustive()
    }
}

/// The Julia document for `doc` at `point`, if `doc`'s type has a Julia form.
pub fn julia_doc(doc: &Document, point: Complex) -> Option<Document> {
    let t = doc.builtin()?;
    if !t.mandel_form || doc.counterpart().is_none() {
        return None;
    }
    let mut j = doc.clone();
    j.origin = None;
    j.toggle_julia(Some(point));
    j.auto_max_iter = false;
    j.base_max_iter = doc.max_iter().min(PREVIEW_MAX_ITER);
    Some(j)
}

impl JuliaPreview {
    /// Creates the preview's passes and texture.
    pub fn new(render_state: &egui_wgpu::RenderState) -> Self {
        Self::with_size(render_state, PREVIEW_SIZE)
    }

    /// A square renderer of `size` pixels.
    pub fn with_size(render_state: &egui_wgpu::RenderState, size: u32) -> Self {
        let device = &render_state.device;
        let target = RenderTarget::new(device, size, size);
        let texture = render_state.renderer.write().register_native_texture(
            device,
            target.output_view(),
            wgpu::FilterMode::Linear,
        );
        Self {
            size,
            iterate: FormulaPass::new(device),
            color: ColorPass::new(device, &render_state.queue, &Palette::default()),
            palette: Palette::default(),
            target,
            texture,
            last: None,
            render_state: render_state.clone(),
        }
    }

    /// Renders the Julia set of `julia` (see [`julia_doc`]) if it changed,
    /// and returns the texture.
    pub fn update(&mut self, julia: &Document) -> egui::TextureId {
        let size = [self.size, self.size];
        let params = julia.formula_params(size);
        let key = (params.program.clone(), julia.colors);
        let device = &self.render_state.device;
        let queue = &self.render_state.queue;
        if self.palette != julia.palette {
            self.color.set_palette(queue, &julia.palette);
            self.palette = julia.palette.clone();
            self.last = None;
        }
        if self.last.as_ref() == Some(&key) {
            return self.texture;
        }
        let Ok(shader) = self
            .iterate
            .shader(device, &julia.program(), &params.program)
        else {
            return self.texture;
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("julia preview"),
        });
        self.iterate.encode(
            device,
            queue,
            &mut encoder,
            &self.target,
            &shader,
            &params,
            None,
        );
        self.color.encode(
            device,
            queue,
            &mut encoder,
            self.target.records(),
            self.target.output_view(),
            self.target.generation(),
            size,
            &julia.colors,
            &ColorFrame::for_params(&params.program),
            None,
        );
        queue.submit([encoder.finish()]);
        self.last = Some(key);
        self.texture
    }

    /// Its size in pixels (it is square).
    pub fn size(&self) -> u32 {
        self.size
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn julia_docs_exist_for_mandelbrot_types_only() {
        let doc = Document::default();
        let j = julia_doc(&doc, Complex::new(-0.8, 0.156)).expect("mandel has a Julia form");
        assert_eq!(j.builtin().unwrap().name, "julia");
        assert_eq!(j.params.p[0], Complex::new(-0.8, 0.156));
        assert!(j.max_iter() <= PREVIEW_MAX_ITER);
        assert!(julia_doc(&j, Complex::ZERO).is_none());
    }
}
