// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! GPU rendering for Fractal Forge.
//!
//! Rendering is two compute passes (SPEC.md, "Rendering engine"): an iterate pass
//! that writes one [`ff_core::PixelRecord`] per pixel into a [`RenderTarget`], and a
//! color pass (in `ff-color`) that turns records into the target's output texture.
//!
//! M0 ships the f32 Mandelbrot iterate pass ([`MandelbrotPass`]); M1 replaces it with
//! IR-to-WGSL codegen.
//!
//! The crate works with a device it creates itself ([`GpuContext`], headless) or
//! with one created by eframe; [`device_descriptor`] makes both ask for the same
//! features and limits.

mod codegen;
mod context;
mod formula;
mod mandelbrot;
mod readback;
mod target;
mod timer;

pub use codegen::{f32_literal, generate, validate, CodegenError, ShaderOptions, PRELUDE};
pub use context::{adapter_summary, device_descriptor, BackendChoice, GpuContext, GpuError};
pub use formula::{shader_options, FormulaParams, FormulaPass, FormulaShader};
pub use mandelbrot::{MandelbrotParams, MandelbrotPass};
pub use readback::{read_output_rgba, read_records};
pub use target::{RenderTarget, OUTPUT_FORMAT};
pub use timer::{GpuTimer, TimerWrites};

/// Re-exported so dependants use the exact same wgpu version.
pub use wgpu;

/// Workgroup edge length used by every 2D compute pass.
pub const WORKGROUP_SIZE: u32 = 8;

/// Number of workgroups needed to cover `width × height` pixels.
pub fn workgroups_for(width: u32, height: u32) -> (u32, u32) {
    (
        width.div_ceil(WORKGROUP_SIZE),
        height.div_ceil(WORKGROUP_SIZE),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workgroups_cover_the_image() {
        assert_eq!(workgroups_for(1920, 1080), (240, 135));
        assert_eq!(workgroups_for(1, 1), (1, 1));
        assert_eq!(workgroups_for(9, 17), (2, 3));
    }
}
