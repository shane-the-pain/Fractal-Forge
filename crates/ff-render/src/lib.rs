// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! GPU rendering for Fractal Forge.
//!
//! Rendering is two compute passes (SPEC.md, "Rendering engine"): an iterate pass
//! that writes one [`ff_core::PixelRecord`] per pixel into a [`RenderTarget`], and a
//! color pass (in `ff-color`) that turns records into the target's output texture.
//!
//! The iterate pass runs any fractal type or formula: [`generate`] turns a
//! program's IR into a WGSL compute shader, and [`FormulaPass`] compiles,
//! caches and dispatches it. Deep zooms of the `z^d + c` types use
//! [`PerturbPass`] instead, which iterates each pixel's difference from a
//! high-precision reference orbit.
//!
//! The crate works with a device it creates itself ([`GpuContext`], headless) or
//! with one created by eframe; [`device_descriptor`] makes both ask for the same
//! features and limits.

mod codegen;
mod context;
mod formula;
mod geometry;
mod perturb;
mod progressive;
mod readback;
mod shift;
mod target;
mod thumb;
mod timer;

pub use codegen::{f32_literal, generate, validate, CodegenError, ShaderOptions, PRELUDE};
pub use context::{
    adapter_summary, device_descriptor, request_worker_device, BackendChoice, GpuContext, GpuError,
};
pub use formula::{shader_options, Band, FormulaParams, FormulaPass, FormulaShader};
pub use geometry::{GeometryJob, GeometryPass, Scene, ORBIT_THREADS, POINTS_PER_PIXEL};
pub use perturb::{
    glitch_pick, perturb_source, DeepOutcome, GpuOrbit, GpuTable, PerturbParams, PerturbPass,
    BAND_ROWS,
};
pub use progressive::{preview_size, BatchSizer, FRAME_BUDGET_MS};
pub use readback::{read_output_rgba, read_output_rgba_at, read_records, write_records};
pub use shift::ShiftPass;
pub use target::{RenderTarget, OUTPUT_FORMAT};
pub use thumb::{thumbnail_size, Thumbnail, ThumbnailJob, Thumbnailer};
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
