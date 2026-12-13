// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Fractal Forge desktop application.

mod actions;
mod app;
mod bookmarks;
mod canvas;
mod colors;
mod demo;
mod document;
mod evolve;
mod export;
mod history;
mod library;
mod movie;
mod navigate;
mod preview;
mod saving;
mod scrub;
mod settings;
#[cfg(test)]
mod test_gpu;
mod theme;

use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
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
    /// Play a demo at start: a bundled one by id (`sample`), or a .ffdemo file.
    #[arg(long, value_name = "ID|FILE")]
    demo: Option<String>,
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
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([720.0, 480.0]),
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
            Ok(Box::new(app::ForgeApp::new(
                cc, args.file, args.entry, args.demo,
            )))
        }),
    )
}
