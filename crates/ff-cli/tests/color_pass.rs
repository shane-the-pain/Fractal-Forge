// SPDX-License-Identifier: GPL-3.0-or-later

//! The GPU color pass against its CPU mirror, `ColorSettings::shade_pixel`,
//! on the same records: every color mode, Fractint's inside and outside modes,
//! cycling and both palette kinds. Without a GPU adapter the test prints a
//! note and passes, unless `FF_REQUIRE_GPU` is set, as in CI.

use ff_cli::{HeadlessRenderer, RenderRequest};
use ff_color::{ColorFrame, ColorMode, ColorSettings, Palette};
use ff_core::coloring::{InsideMode, OutsideMode};
use ff_render::BackendChoice;

fn renderer() -> Option<HeadlessRenderer> {
    match HeadlessRenderer::new(BackendChoice::Auto) {
        Ok(r) => Some(r),
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping color pass test: {e}");
            None
        }
    }
}

fn settings() -> Vec<(String, ColorSettings, Palette)> {
    let mut out = Vec::new();
    for mode in ColorMode::ALL {
        let s = ColorSettings {
            mode,
            cycle: 37.5,
            ..ColorSettings::default()
        };
        out.push((format!("{mode:?}"), s, Palette::default()));
    }
    let edges = ColorSettings {
        mode: ColorMode::Smooth,
        edge_shading: true,
        inside: InsideMode::Zmag,
        ..ColorSettings::default()
    };
    out.push(("smooth+edges+zmag".into(), edges, Palette::default()));
    for inside in InsideMode::NAMED {
        let mut s = ColorSettings::classic(inside, OutsideMode::Iter);
        s.cycle = 3.0;
        out.push((format!("inside={}", inside.name()), s, Palette::vga()));
    }
    for outside in OutsideMode::NAMED {
        let mut s = ColorSettings::classic(InsideMode::Color(0), outside);
        s.cycle_range = [16, 200];
        s.cycle = 300.0;
        out.push((format!("outside={}", outside.name()), s, Palette::vga()));
    }
    out
}

#[test]
fn gpu_color_pass_matches_the_cpu_mirror() {
    let Some(mut r) = renderer() else { return };
    let mut failures = Vec::new();
    for (name, colors, palette) in settings() {
        let mut req = RenderRequest::default_view(160, 120);
        req.max_iter = Some(150);
        req.colors = colors;
        req.palette = palette.clone();
        let records = r.render_records(&req).expect("renders");
        let image = r.render(&req).expect("renders");
        let frame = ColorFrame::for_params(&req.formula_params().program);
        let gpu_palette = palette.to_gpu();
        let mut off = 0usize;
        for y in 0..req.height {
            for x in 0..req.width {
                let want = colors.shade_pixel(
                    &gpu_palette,
                    &frame,
                    &records,
                    [req.width, req.height],
                    x,
                    y,
                );
                let got = image.get_pixel(x, y).0;
                let diff = (0..3)
                    .map(|k| (i32::from(got[k]) - i32::from(ff_color::to_u8(want[k]))).abs())
                    .max()
                    .unwrap_or(0);
                if diff > 2 {
                    off += 1;
                }
            }
        }
        let total = (req.width * req.height) as usize;
        eprintln!("{name}: {off} of {total} pixels differ by more than 2/255");
        // Transcendental functions (atan2, log) may round differently on the
        // GPU and move a pixel across a palette index boundary.
        if off * 200 > total {
            failures.push(format!("{name}: {off} of {total} pixels differ"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
