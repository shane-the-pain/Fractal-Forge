// SPDX-License-Identifier: GPL-3.0-or-later

//! CPU reference renderer: the same image as the GPU passes, computed with
//! `ff_core::reference` and [`ff_color::ColorSettings::shade`]. Slow; for tests.

use ff_color::{Gradient, PALETTE_LEN};
use ff_core::reference::{mandelbrot_f32, pixel_c_f32, smooth_iteration};
use image::RgbaImage;

use crate::RenderRequest;

/// Arithmetic for the reference iteration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuPrecision {
    /// Mirror the GPU shader exactly in f32.
    F32,
    /// f32 with every multiply-add fused, as some GPU compilers do. Stands in for
    /// "another GPU" when checking that golden-image thresholds are robust.
    F32Fused,
    /// Iterate in f64 (closer to the true image; differs from f32 near the boundary).
    F64,
}

/// Renders `req` on the CPU.
pub fn render_cpu(req: &RenderRequest, precision: CpuPrecision) -> RgbaImage {
    let params = req.mandelbrot_params();
    let escape = params.escape_params();
    let palette = Gradient::forge().bake(PALETTE_LEN);
    RgbaImage::from_fn(req.width, req.height, |x, y| {
        let c = pixel_c_f32(params.center, params.step, params.size, x, y);
        let smooth = match precision {
            CpuPrecision::F32 => mandelbrot_f32(c, &escape).smooth,
            CpuPrecision::F32Fused => smooth_f32_fused(c, &escape),
            CpuPrecision::F64 => smooth_f64([f64::from(c[0]), f64::from(c[1])], &escape),
        };
        let rgb = req.colors.shade(&palette, smooth);
        image::Rgba([
            ff_color::to_u8(rgb[0]),
            ff_color::to_u8(rgb[1]),
            ff_color::to_u8(rgb[2]),
            255,
        ])
    })
}

fn smooth_f32_fused(c: [f32; 2], p: &ff_core::reference::EscapeParams) -> f32 {
    if p.interior_check && ff_core::reference::in_cardioid_or_bulb(c) {
        return -1.0;
    }
    let mut z = [0.0f32, 0.0f32];
    for n in 0..p.max_iter {
        let y2 = z[1] * z[1];
        let mag2 = z[0].mul_add(z[0], y2);
        if mag2 > p.bailout_sq {
            return smooth_iteration(n, mag2);
        }
        z = [
            z[0].mul_add(z[0], -y2) + c[0],
            (2.0 * z[0]).mul_add(z[1], c[1]),
        ];
    }
    -1.0
}

fn smooth_f64(c: [f64; 2], p: &ff_core::reference::EscapeParams) -> f32 {
    if p.interior_check && ff_core::reference::in_cardioid_or_bulb([c[0] as f32, c[1] as f32]) {
        return -1.0;
    }
    let bailout_sq = f64::from(p.bailout_sq);
    let mut z = [0.0f64, 0.0f64];
    for n in 0..p.max_iter {
        let x2 = z[0] * z[0];
        let y2 = z[1] * z[1];
        if x2 + y2 > bailout_sq {
            return smooth_iteration(n, (x2 + y2) as f32);
        }
        z = [x2 - y2 + c[0], 2.0 * z[0] * z[1] + c[1]];
    }
    -1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f32_and_f64_agree_on_a_small_default_view() {
        let req = RenderRequest::default_view(64, 48);
        let a = render_cpu(&req, CpuPrecision::F32);
        let b = render_cpu(&req, CpuPrecision::F64);
        let c = crate::compare::compare(&a, &b).unwrap();
        assert!(c.ssim > 0.99, "{c:?}");
    }
}
