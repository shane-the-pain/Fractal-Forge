// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `ff-cli`: render, benchmark and compare images without opening a window.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use ff_cli::{parse_center_mag, BenchResult, HeadlessRenderer, RenderRequest};
use ff_core::View;
use ff_render::BackendChoice;

#[derive(Debug, Parser)]
#[command(name = "ff-cli", version, about = "Fractal Forge headless tools")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Render the built-in Mandelbrot to a PNG (.par entries arrive in M1/M3).
    Render {
        #[command(flatten)]
        image: ImageArgs,
        /// Output PNG path.
        #[arg(short, long, default_value = "out.png")]
        output: PathBuf,
    },
    /// Time the iterate and color passes (M0 target: 1920×1080 under 16 ms).
    Bench {
        #[command(flatten)]
        image: ImageArgs,
        /// Timed frames.
        #[arg(long, default_value_t = 60)]
        frames: usize,
        /// Untimed warm-up frames.
        #[arg(long, default_value_t = 5)]
        warmup: usize,
        /// Exit with an error if the median wall time exceeds this many milliseconds.
        #[arg(long)]
        max_median_ms: Option<f64>,
        /// Also print the result as Markdown (for CI job summaries).
        #[arg(long)]
        markdown: bool,
    },
    /// List the GPU adapters wgpu can see on each backend.
    Adapters,
    /// Compare two PNGs perceptually (SSIM on luma).
    Compare {
        /// First image.
        a: PathBuf,
        /// Second image.
        b: PathBuf,
        /// Exit with an error if SSIM falls below this.
        #[arg(long, default_value_t = 0.98)]
        min_ssim: f64,
    },
}

#[derive(Debug, Args)]
struct ImageArgs {
    /// Image width in pixels.
    #[arg(long, default_value_t = 1920)]
    width: u32,
    /// Image height in pixels.
    #[arg(long, default_value_t = 1080)]
    height: u32,
    /// Location as Fractint's x/y/mag.
    #[arg(long, value_parser = parse_center_mag, allow_hyphen_values = true)]
    center_mag: Option<View>,
    /// Iteration limit (default: 500 at the default view, scaled with depth).
    #[arg(long)]
    max_iter: Option<u32>,
    /// GPU backend: auto, vulkan, metal, dx12 or gl.
    #[arg(long, default_value = "auto")]
    backend: BackendChoice,
}

impl ImageArgs {
    fn request(&self) -> Result<RenderRequest> {
        if self.width == 0 || self.height == 0 {
            bail!("width and height must be at least 1");
        }
        let mut req = RenderRequest::default_view(self.width, self.height);
        if let Some(view) = self.center_mag {
            req.view = view;
        }
        req.max_iter = self.max_iter;
        Ok(req)
    }

    fn renderer(&self) -> Result<HeadlessRenderer> {
        let r = HeadlessRenderer::new(self.backend)
            .with_context(|| format!("GPU setup failed (backend {})", self.backend))?;
        eprintln!("GPU: {}", r.adapter_summary());
        Ok(r)
    }
}

fn main() -> ExitCode {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,wgpu_hal::gles=off"),
    )
    .init();
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Render { image, output } => {
            let req = image.request()?;
            let mut renderer = image.renderer()?;
            let img = renderer.render(&req);
            if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)
                    .with_context(|| format!("creating {}", dir.display()))?;
            }
            img.save(&output)
                .with_context(|| format!("writing {}", output.display()))?;
            println!(
                "wrote {} ({}×{}, max_iter {})",
                output.display(),
                req.width,
                req.height,
                req.max_iter()
            );
        }
        Command::Bench {
            image,
            frames,
            warmup,
            max_median_ms,
            markdown,
        } => {
            if frames == 0 {
                bail!("--frames must be at least 1");
            }
            let req = image.request()?;
            let mut renderer = image.renderer()?;
            let result = renderer.bench(&req, warmup, frames);
            print_bench(&result, markdown);
            if let Some(limit) = max_median_ms {
                if result.wall_ms.median > limit {
                    bail!(
                        "median frame time {:.2} ms exceeds the {limit} ms limit",
                        result.wall_ms.median
                    );
                }
            }
        }
        Command::Adapters => list_adapters(),
        Command::Compare { a, b, min_ssim } => {
            let load = |p: &PathBuf| {
                image::open(p)
                    .with_context(|| format!("reading {}", p.display()))
                    .map(|i| i.to_rgba8())
            };
            let c = ff_cli::compare::compare(&load(&a)?, &load(&b)?).map_err(anyhow::Error::msg)?;
            println!(
                "ssim {:.5}  mean |diff| {:.3}  pixels differing {:.3}%",
                c.ssim,
                c.mean_abs_diff,
                c.fraction_differing * 100.0
            );
            if c.ssim < min_ssim {
                bail!("SSIM {:.5} is below {min_ssim}", c.ssim);
            }
        }
    }
    Ok(())
}

fn print_bench(r: &BenchResult, markdown: bool) {
    let fmt = |s: &ff_cli::Stats| {
        format!(
            "min {:.2}  median {:.2}  p95 {:.2}  mean {:.2} ms",
            s.min, s.median, s.p95, s.mean
        )
    };
    println!(
        "{}×{} default view, max_iter {}, {} frames on {}",
        r.size[0], r.size[1], r.max_iter, r.frames, r.adapter
    );
    println!("wall (submit to done): {}", fmt(&r.wall_ms));
    match &r.gpu_ms {
        Some(g) => println!("gpu (timestamps):      {}", fmt(g)),
        None => println!("gpu (timestamps):      not supported by this adapter"),
    }
    if markdown {
        let gpu = r
            .gpu_ms
            .map_or("n/a".to_string(), |g| format!("{:.2}", g.median));
        println!();
        println!(
            "| Adapter | Size | Max iter | Wall median (ms) | Wall p95 (ms) | GPU median (ms) |"
        );
        println!("| --- | --- | --- | --- | --- | --- |");
        println!(
            "| {} | {}×{} | {} | {:.2} | {:.2} | {} |",
            r.adapter, r.size[0], r.size[1], r.max_iter, r.wall_ms.median, r.wall_ms.p95, gpu
        );
    }
}

fn list_adapters() {
    use ff_render::wgpu;
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(desc);
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    if adapters.is_empty() {
        println!("no adapters found");
    }
    for a in adapters {
        let info = a.get_info();
        let compute = a
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS);
        println!(
            "{:<8} {:<40} {:?}{}",
            format!("{:?}", info.backend),
            info.name,
            info.device_type,
            if compute { "" } else { "  (no compute)" }
        );
    }
}
