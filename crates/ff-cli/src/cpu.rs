// SPDX-License-Identifier: GPL-3.0-or-later

//! CPU reference renderer: the same image as the GPU passes, computed with the
//! formula interpreter (`ff_formula::Interpreter`) and
//! [`ff_color::ColorSettings::shade_pixel`]. Slow; for tests and for checking
//! a GPU image.

use ff_color::ColorFrame;
use ff_core::PixelRecord;
use ff_formula::{Interpreter, PixelInput};
use image::RgbaImage;

use crate::RenderRequest;

/// Arithmetic for the reference iteration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuPrecision {
    /// Mirror the GPU shader in f32, pixel coordinates included.
    F32,
    /// Iterate in f64 from exact pixel coordinates (closer to the true image;
    /// differs from f32 near the boundary).
    F64,
}

/// Per-pixel records for `req`, computed on all cores.
pub fn cpu_records(req: &RenderRequest, precision: CpuPrecision) -> Vec<PixelRecord> {
    let params = req.formula_params();
    let [w, h] = params.map.size;
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()) as u32;
    let rows_per = h.div_ceil(threads).max(1);
    let program = &req.fractal.program;
    let params = &params;
    let mut out = Vec::with_capacity((w * h) as usize);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..h)
            .step_by(rows_per as usize)
            .map(|y0| {
                scope.spawn(move || {
                    let rows = y0..(y0 + rows_per).min(h);
                    let mut part = Vec::with_capacity((rows.len() as u32 * w) as usize);
                    match precision {
                        CpuPrecision::F32 => {
                            let mut it =
                                Interpreter::<f32>::new(program, &params.program, &params.frame);
                            for y in rows {
                                for x in 0..w {
                                    let c = params.map.pixel_f32(x, y);
                                    let input = PixelInput {
                                        pixel: [f64::from(c[0]), f64::from(c[1])],
                                        col: x,
                                        row: y,
                                    };
                                    part.push(it.run(&input).record(&params.program));
                                }
                            }
                        }
                        CpuPrecision::F64 => {
                            let mut it =
                                Interpreter::<f64>::new(program, &params.program, &params.frame);
                            for y in rows {
                                for x in 0..w {
                                    let c = params
                                        .map
                                        .to_complex(f64::from(x) + 0.5, f64::from(y) + 0.5);
                                    let input = PixelInput {
                                        pixel: [c.re, c.im],
                                        col: x,
                                        row: y,
                                    };
                                    part.push(it.run(&input).record(&params.program));
                                }
                            }
                        }
                    }
                    part
                })
            })
            .collect();
        for worker in workers {
            out.extend(worker.join().expect("CPU render worker panicked"));
        }
    });
    out
}

/// Renders `req` on the CPU.
pub fn render_cpu(req: &RenderRequest, precision: CpuPrecision) -> RgbaImage {
    let records = cpu_records(req, precision);
    let palette = req.palette.to_gpu();
    let frame = ColorFrame::for_params(&req.formula_params().program);
    let size = [req.width, req.height];
    let mut img = RgbaImage::new(req.width, req.height);
    for (i, dst) in img.pixels_mut().enumerate() {
        let (x, y) = (i as u32 % req.width, i as u32 / req.width);
        let rgb = req
            .colors
            .shade_pixel(&palette, &frame, &records, size, x, y);
        *dst = image::Rgba([
            ff_color::to_u8(rgb[0]),
            ff_color::to_u8(rgb[1]),
            ff_color::to_u8(rgb[2]),
            255,
        ]);
    }
    img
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

    #[test]
    fn records_follow_fractint_counting() {
        // At the default view, the leftmost column's middle is c ≈ -2.5, which
        // escapes after the first iteration.
        let req = RenderRequest::default_view(64, 48);
        let recs = cpu_records(&req, CpuPrecision::F64);
        let left = recs[24 * 64];
        assert!(
            left.flags().contains(ff_core::RecordFlags::ESCAPED),
            "{left:?}"
        );
        assert_eq!(left.count(), 1);
        let centre = recs[24 * 64 + 40];
        assert!(centre.is_inside(), "{centre:?}");
    }
}
