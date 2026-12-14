// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Fractal Forge desktop application.

use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
use ff_app::app;
use ff_render::BackendChoice;

/// Command-line options.
#[derive(Debug, Parser)]
#[command(
    name = "fractal-forge",
    version,
    about = "A GPU fractal explorer inspired by Fractint"
)]
struct Args {
    /// A .par, .frm or .map file, or a PNG saved by Fractal Forge, to open.
    file: Option<PathBuf>,
    /// The entry in that file to show.
    entry: Option<String>,
    /// GPU backend: auto, vulkan, metal, dx12 or gl. `auto` also honours WGPU_BACKEND.
    #[arg(long, default_value = "auto")]
    backend: BackendChoice,
    /// Play a demo at start: a bundled one by id (`tour`, `showcase`,
    /// `sample`), or a .ffdemo file.
    #[arg(long, value_name = "ID|FILE")]
    demo: Option<String>,
    /// With --demo: start at this step, counting from 1 (for demo authors).
    #[arg(long, value_name = "N", requires = "demo", value_parser = clap::value_parser!(u32).range(1..))]
    demo_step: Option<u32>,
    /// The window's size in points at start, such as 1280x800.
    #[arg(long, value_name = "WxH", value_parser = parse_size)]
    window: Option<[f32; 2]>,
    /// With --demo: close the window when the demo ends (a Showcase at its
    /// end card). With FF_DEMO_LOG=path set, a Showcase writes a frame log
    /// there: how CI times the Showcase.
    #[arg(long, requires = "demo")]
    quit_after_demo: bool,
    /// With --demo: show the Notes panel beside a Showcase, as N does.
    #[arg(long, requires = "demo")]
    notes: bool,
}

/// Reads a size such as `1280x800`.
fn parse_size(text: &str) -> Result<[f32; 2], String> {
    let (w, h) = text
        .split_once(['x', 'X'])
        .ok_or("write the size as WIDTHxHEIGHT, such as 1280x800")?;
    let read = |s: &str| {
        s.trim()
            .parse::<f32>()
            .ok()
            .filter(|v| (320.0..=16384.0).contains(v))
            .ok_or(format!("`{s}` is not a size from 320 to 16384"))
    };
    Ok([read(w)?, read(h)?])
}

fn main() -> eframe::Result {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,wgpu_hal::gles=off"),
    )
    .init();
    let args = Args::parse();

    let mut setup = WgpuSetupCreateNew::without_display_handle();
    if args.backend != BackendChoice::Auto {
        setup.instance_descriptor.backends = args.backend.backends();
    }
    setup.device_descriptor = Arc::new(ff_render::device_descriptor);

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Fractal Forge")
            .with_inner_size(args.window.unwrap_or([1440.0, 900.0]))
            .with_min_inner_size([720.0, 480.0])
            // The Dock and app switcher icon on macOS, the window icon elsewhere.
            .with_icon(ff_app::icon::icon_data(512)),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: WgpuConfiguration {
            wgpu_setup: WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native(
        "Fractal Forge",
        options,
        Box::new(move |cc| {
            let step = args.demo_step.map_or(0, |n| n as usize - 1);
            let launch = app::Launch {
                file: args.file,
                entry: args.entry,
                demo: args.demo.map(|d| (d, step)),
                quit_after_demo: args.quit_after_demo,
                notes: args.notes,
            };
            Ok(Box::new(app::ForgeApp::new(cc, launch)))
        }),
    )
}
