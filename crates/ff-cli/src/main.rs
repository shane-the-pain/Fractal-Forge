// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `ff-cli`: render, benchmark and compare images without opening a window.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use ff_cli::cpu::{render_cpu, CpuPrecision};
use ff_cli::{
    parse_center_mag, BenchResult, CycleBenchResult, Fractal, HeadlessRenderer, ParOrigin,
    RenderRequest,
};
use ff_color::{ColorMode, Palette};
use ff_core::coloring::{InsideMode, OutsideMode};
use ff_core::ir::{BailoutTest, Func};
use ff_core::{Complex, Location};
use ff_formula::builtins::{self, BUILTIN_TYPES};
use ff_formula::FrmFile;
use ff_render::BackendChoice;

#[derive(Debug, Parser)]
#[command(name = "ff-cli", version, about = "Fractal Forge headless tools")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Render to a PNG: a .par entry (`ff-cli render file.par entry`), a PNG
    /// saved by Fractal Forge (`ff-cli render image.png`), a built-in type
    /// (`--type julia`), or the Mandelbrot set by default. The PNG carries
    /// the image's parameters as `.par` text.
    Render {
        #[command(flatten)]
        image: ImageArgs,
        /// Output PNG path.
        #[arg(short, long, default_value = "out.png")]
        output: PathBuf,
        /// Render on the CPU with the formula interpreter instead of the GPU.
        #[arg(long, value_parser = ["f32", "f64"])]
        cpu: Option<String>,
        /// Leave the parameters out of the PNG.
        #[arg(long)]
        no_metadata: bool,
        /// Entry name for the parameters of an image that is not from a .par entry.
        #[arg(long, default_value = "ff_cli_render")]
        name: String,
    },
    /// Print the .par text stored in a PNG saved by Fractal Forge.
    ParFromPng {
        /// The PNG file.
        png: PathBuf,
    },
    /// Read .par files and write them back, reporting any entry whose
    /// settings would change (M3 round-trip check).
    CheckPar {
        /// The .par files.
        #[arg(required = true)]
        files: Vec<PathBuf>,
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
    /// Time color cycling: iterate once, then re-run only the color pass per
    /// frame (M2 target: 4K holds 60 fps with zero iterate dispatches).
    BenchCycle {
        #[command(flatten)]
        image: ImageArgs,
        /// Timed frames.
        #[arg(long, default_value_t = 120)]
        frames: usize,
        /// Untimed warm-up frames.
        #[arg(long, default_value_t = 5)]
        warmup: usize,
        /// Palette entries to advance per frame.
        #[arg(long, default_value_t = 1.0)]
        step: f32,
        /// Exit with an error if the median frame time exceeds this many milliseconds.
        #[arg(long)]
        max_median_ms: Option<f64>,
        /// Also print the result as Markdown (for CI job summaries).
        #[arg(long)]
        markdown: bool,
    },
    /// Parse and compile every formula in .frm files; report errors with line and column.
    CheckFrm {
        /// The .frm files.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Print every error, not just the totals.
        #[arg(long)]
        verbose: bool,
    },
    /// List the built-in fractal types.
    Types,
    /// Print the WGSL shader generated for a type or a .par entry.
    Shader {
        #[command(flatten)]
        fractal: FractalArgs,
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

/// What to render.
#[derive(Debug, Args)]
struct FractalArgs {
    /// A .par file (or a PNG saved by Fractal Forge) to take the image from.
    par: Option<PathBuf>,
    /// The entry in the .par file (the first one if not given).
    entry: Option<String>,
    /// A built-in type instead of a .par entry (see `ff-cli types`).
    #[arg(long = "type", conflicts_with = "par")]
    type_name: Option<String>,
    /// With --type: parameters as Fractint's params=, e.g. 0.3/0.6.
    #[arg(long, requires = "type_name", allow_hyphen_values = true)]
    params: Option<String>,
    /// With --type: functions as Fractint's function=, e.g. sin/cos.
    #[arg(long = "fn", requires = "type_name")]
    functions: Option<String>,
    /// With --type: the bailout value.
    #[arg(long, requires = "type_name")]
    bailout: Option<f64>,
    /// With --type: the bailout test (mod, real, imag, or, and, manh, manr).
    #[arg(long, requires = "type_name")]
    bailoutest: Option<String>,
    /// Extra directories to look for formula files in (after the .par file's own).
    #[arg(long = "formula-dir")]
    formula_dirs: Vec<PathBuf>,
}

impl FractalArgs {
    /// A `.par` entry, rendered as Fractint shows it, if one was named.
    fn par_request(&self, width: u32, height: u32) -> Result<Option<RenderRequest>> {
        Ok(self.par_origin(width, height)?.map(|(req, _)| req))
    }

    /// A `.par` entry (the first, if none was named) and where it came from.
    fn par_origin(&self, width: u32, height: u32) -> Result<Option<(RenderRequest, ParOrigin)>> {
        let Some(par) = &self.par else {
            return Ok(None);
        };
        let loaded = ff_formats::disk::load_entry(par, self.entry.as_deref(), &self.formula_dirs)
            .map_err(anyhow::Error::msg)?;
        for w in &loaded.resolved.warnings {
            eprintln!("warning: {}: {w}", par.display());
        }
        let req = RenderRequest::from_resolved(loaded.resolved, width, height);
        let origin = ParOrigin {
            entry: loaded.entry,
            loaded: req.save_state(),
        };
        Ok(Some((req, origin)))
    }

    /// The fractal and its default location and iteration limit.
    fn fractal(&self) -> Result<Option<(Fractal, Location, Option<u32>)>> {
        if let Some(req) = self.par_request(1, 1)? {
            return Ok(Some((req.fractal, req.location, req.max_iter)));
        }
        let Some(name) = &self.type_name else {
            return Ok(None);
        };
        let Some(t) = builtins::find(name) else {
            bail!("unknown type `{name}`; `ff-cli types` lists them");
        };
        let mut params = t.default_params();
        if let Some(p) = &self.params {
            let values = ff_formats::par::numbers(p).map_err(anyhow::Error::msg)?;
            if values.len() > 10 {
                bail!("--params takes at most 10 values");
            }
            let mut all = [0.0; 10];
            all[..values.len()].copy_from_slice(&values);
            params.p = std::array::from_fn(|i| Complex::new(all[2 * i], all[2 * i + 1]));
        }
        if let Some(fns) = &self.functions {
            for (slot, name) in params.fns.iter_mut().zip(fns.split('/')) {
                *slot = Func::fn_choice(&name.trim().to_ascii_lowercase())
                    .with_context(|| format!("unknown function `{name}`"))?;
            }
        }
        if let Some(b) = self.bailout {
            params.bailout = b;
        }
        if let Some(test) = &self.bailoutest {
            params.bailout_test = BailoutTest::from_name(&test.to_ascii_lowercase())
                .with_context(|| format!("unknown bailout test `{test}`"))?;
        }
        let location = Location::Corners {
            corners: t.corners,
            third: None,
        };
        Ok(Some((Fractal::builtin_with(t, &params), location, None)))
    }
}

#[derive(Debug, Args)]
struct ImageArgs {
    #[command(flatten)]
    fractal: FractalArgs,
    /// Image width in pixels.
    #[arg(long, default_value_t = 1920)]
    width: u32,
    /// Image height in pixels.
    #[arg(long, default_value_t = 1080)]
    height: u32,
    /// Location as Fractint's x/y/mag[/xmag[/rotation[/skew]]].
    #[arg(long, value_parser = parse_center_mag, allow_hyphen_values = true)]
    center_mag: Option<Location>,
    /// Iteration limit (default: the .par file's, else 500 at the default view, scaled with depth).
    #[arg(long)]
    max_iter: Option<u32>,
    /// GPU backend: auto, vulkan, metal, dx12 or gl.
    #[arg(long, default_value = "auto")]
    backend: BackendChoice,
    #[command(flatten)]
    colors: ColorArgs,
}

/// How to color the image. A .par entry starts from Fractint's look (classic
/// mode, its inside=, outside= and colors=); anything else from the default
/// smooth gradient.
#[derive(Debug, Args)]
struct ColorArgs {
    /// Color mode: classic, smooth, log, distance or angle.
    #[arg(long = "color-mode", value_parser = ["classic", "smooth", "log", "distance", "angle"])]
    color_mode: Option<String>,
    /// Fractint's inside=: a palette index, or maxiter, zmag, bof60, bof61,
    /// epscross, startrail, period, fmod or atan.
    #[arg(long)]
    inside: Option<String>,
    /// Fractint's outside=: iter, real, imag, mult, summ, atan, fmod, tdis or a palette index.
    #[arg(long)]
    outside: Option<String>,
    /// A .map palette file.
    #[arg(long)]
    map: Option<PathBuf>,
    /// Use Fractint's default VGA palette.
    #[arg(long, conflicts_with = "map")]
    vga: bool,
    /// Palette cycles per unit of the mapped value (smooth modes).
    #[arg(long)]
    density: Option<f32>,
    /// Palette offset in cycles (smooth modes).
    #[arg(long, allow_hyphen_values = true)]
    offset: Option<f32>,
    /// Color cycling position, in palette entries.
    #[arg(long, allow_hyphen_values = true)]
    cycle: Option<f32>,
    /// Darken pixels near the set using the distance estimate.
    #[arg(long)]
    edges: bool,
}

impl ColorArgs {
    fn apply(&self, req: &mut RenderRequest) -> Result<()> {
        let c = &mut req.colors;
        if let Some(mode) = &self.color_mode {
            c.mode = ColorMode::from_key(mode).expect("checked by clap");
        }
        if let Some(v) = &self.inside {
            c.inside =
                InsideMode::from_par(v).with_context(|| format!("unknown inside mode `{v}`"))?;
        }
        if let Some(v) = &self.outside {
            c.outside =
                OutsideMode::from_par(v).with_context(|| format!("unknown outside mode `{v}`"))?;
        }
        if let Some(d) = self.density {
            c.density = d;
        }
        if let Some(o) = self.offset {
            c.offset = o;
        }
        if let Some(cycle) = self.cycle {
            c.cycle = cycle;
        }
        c.edge_shading |= self.edges;
        if self.vga {
            req.palette = Palette::vga();
        }
        if let Some(path) = &self.map {
            let (colors, warnings) =
                ff_formats::disk::read_map(path).map_err(anyhow::Error::msg)?;
            for w in warnings {
                eprintln!("warning: {w}");
            }
            req.palette = Palette::new(colors);
        }
        Ok(())
    }
}

impl ImageArgs {
    fn request(&self) -> Result<RenderRequest> {
        Ok(self.request_with_origin()?.0)
    }

    /// The image to render, and the `.par` entry it came from (if any).
    fn request_with_origin(&self) -> Result<(RenderRequest, Option<ParOrigin>)> {
        if self.width == 0 || self.height == 0 {
            bail!("width and height must be at least 1");
        }
        let mut req = RenderRequest::default_view(self.width, self.height);
        let mut origin = None;
        if let Some((par, o)) = self.fractal.par_origin(self.width, self.height)? {
            req = par;
            origin = Some(o);
        } else if let Some((fractal, location, max_iter)) = self.fractal.fractal()? {
            req.fractal = fractal;
            req.location = location;
            req.max_iter = max_iter;
        }
        self.colors.apply(&mut req)?;
        if let Some(location) = self.center_mag {
            req.location = location;
        }
        if let Some(m) = self.max_iter {
            req.max_iter = Some(m);
        }
        if req.max_iter() < 2 {
            bail!("the iteration limit must be at least 2");
        }
        Ok((req, origin))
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
        Command::Render {
            image,
            output,
            cpu,
            no_metadata,
            name,
        } => {
            let (req, origin) = image.request_with_origin()?;
            let img = match cpu.as_deref() {
                Some(p) => render_cpu(
                    &req,
                    if p == "f32" {
                        CpuPrecision::F32
                    } else {
                        CpuPrecision::F64
                    },
                ),
                None => image.renderer()?.render(&req)?,
            };
            if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)
                    .with_context(|| format!("creating {}", dir.display()))?;
            }
            let png = output
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("png"));
            if png {
                let par = (!no_metadata).then(|| req.par_text(origin.as_ref(), &name));
                ff_cli::write_png(&img, &output, par.as_deref().map(|p| (p, &req.palette)))
                    .map_err(anyhow::Error::msg)?;
            } else {
                img.save(&output)
                    .with_context(|| format!("writing {}", output.display()))?;
            }
            println!(
                "wrote {} ({}, {}×{}, max_iter {})",
                output.display(),
                req.fractal.title,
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
            let result = renderer.bench(&req, warmup, frames)?;
            print_bench(&req, &result, markdown);
            if let Some(limit) = max_median_ms {
                if result.wall_ms.median > limit {
                    bail!(
                        "median frame time {:.2} ms exceeds the {limit} ms limit",
                        result.wall_ms.median
                    );
                }
            }
        }
        Command::BenchCycle {
            image,
            frames,
            warmup,
            step,
            max_median_ms,
            markdown,
        } => {
            if frames == 0 {
                bail!("--frames must be at least 1");
            }
            let req = image.request()?;
            let mut renderer = image.renderer()?;
            let result = renderer.bench_cycle(&req, warmup, frames, step)?;
            print_cycle_bench(&req, &result, markdown);
            if result.iterate_dispatches != 0 {
                bail!(
                    "cycling ran the iterate pass {} times; it must not run at all",
                    result.iterate_dispatches
                );
            }
            if let Some(limit) = max_median_ms {
                if result.wall_ms.median > limit {
                    bail!(
                        "median cycled frame time {:.2} ms exceeds the {limit} ms limit",
                        result.wall_ms.median
                    );
                }
            }
        }
        Command::CheckFrm { files, verbose } => check_frm(&files, verbose)?,
        Command::ParFromPng { png } => {
            let bytes =
                std::fs::read(&png).with_context(|| format!("reading {}", png.display()))?;
            let text = ff_formats::png_meta::png_par_text(&bytes)
                .with_context(|| format!("{} has no Fractal Forge parameters", png.display()))?;
            print!("{text}");
        }
        Command::CheckPar { files } => check_par(&files)?,
        Command::Types => {
            for t in BUILTIN_TYPES {
                let fns = if t.fns > 0 {
                    format!("  ({} fn)", t.fns)
                } else {
                    String::new()
                };
                println!("{:<16} {}{fns}", t.name, t.title);
            }
        }
        Command::Shader { fractal } => {
            let Some((f, _, _)) = fractal.fractal()? else {
                bail!("give a .par entry or --type");
            };
            let bound = f.program.bind_fns(&f.params.fns);
            let wgsl = ff_render::generate(&bound, ff_render::shader_options(&f.params))?;
            print!("{wgsl}");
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

fn check_frm(files: &[PathBuf], verbose: bool) -> Result<()> {
    let (mut total, mut failed) = (0usize, 0usize);
    for path in files {
        let text = ff_formats::disk::read_text(path)
            .with_context(|| format!("reading {}", path.display()))?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let file = FrmFile::parse(name.as_deref(), &text);
        let mut file_failed = 0;
        for entry in &file.entries {
            total += 1;
            if let Err(e) = file.compile(entry) {
                failed += 1;
                file_failed += 1;
                if verbose {
                    println!("{e}");
                }
            }
        }
        println!(
            "{}: {} formulas, {} with errors",
            path.display(),
            file.entries.len(),
            file_failed
        );
    }
    println!(
        "total: {total} formulas, {} compiled, {failed} with errors",
        total - failed
    );
    if failed > 0 && !verbose {
        println!("(run with --verbose to see each error with its line and column)");
    }
    Ok(())
}

/// Reads each `.par` file, writes every entry's settings and reads them back;
/// fails if any entry changes.
fn check_par(files: &[PathBuf]) -> Result<()> {
    let (mut entries, mut changed) = (0, 0);
    for path in files {
        let text = ff_formats::disk::read_text(path)
            .with_context(|| format!("reading {}", path.display()))?;
        let file = ff_formats::ParFile::parse(None, &text);
        for e in &file.entries {
            entries += 1;
            let view = e.view();
            for w in &view.warnings {
                eprintln!("{}: {}: {w}", path.display(), e.name);
            }
            let written = ff_formats::ParEntry {
                args: view.to_args(),
                ..e.clone()
            };
            let back = ff_formats::ParFile::parse(None, &written.to_text());
            let same = back
                .entries
                .first()
                .is_some_and(|b| b.view().normalized() == view.normalized());
            if !same {
                changed += 1;
                eprintln!(
                    "{}: {}: settings change when written",
                    path.display(),
                    e.name
                );
            }
        }
    }
    println!(
        "{} files, {entries} entries, {changed} change when written back",
        files.len()
    );
    if changed > 0 {
        bail!("{changed} entries do not round-trip");
    }
    Ok(())
}

fn print_bench(req: &RenderRequest, r: &BenchResult, markdown: bool) {
    let fmt = |s: &ff_cli::Stats| {
        format!(
            "min {:.2}  median {:.2}  p95 {:.2}  mean {:.2} ms",
            s.min, s.median, s.p95, s.mean
        )
    };
    println!(
        "{}×{} {}, max_iter {}, {} frames on {}",
        r.size[0], r.size[1], req.fractal.title, r.max_iter, r.frames, r.adapter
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
            "| Adapter | Fractal | Size | Max iter | Wall median (ms) | Wall p95 (ms) | GPU median (ms) |"
        );
        println!("| --- | --- | --- | --- | --- | --- | --- |");
        println!(
            "| {} | {} | {}×{} | {} | {:.2} | {:.2} | {} |",
            r.adapter,
            req.fractal.title,
            r.size[0],
            r.size[1],
            r.max_iter,
            r.wall_ms.median,
            r.wall_ms.p95,
            gpu
        );
    }
}

fn print_cycle_bench(req: &RenderRequest, r: &CycleBenchResult, markdown: bool) {
    let fmt = |s: &ff_cli::Stats| {
        format!(
            "min {:.2}  median {:.2}  p95 {:.2}  mean {:.2} ms",
            s.min, s.median, s.p95, s.mean
        )
    };
    println!(
        "color cycling: {}×{} {}, {} frames on {}, iterate dispatches while cycling: {}",
        r.size[0], r.size[1], req.fractal.title, r.frames, r.adapter, r.iterate_dispatches
    );
    println!("wall (submit to done): {}", fmt(&r.wall_ms));
    match &r.gpu_ms {
        Some(g) => println!("gpu (timestamps):      {}", fmt(g)),
        None => println!("gpu (timestamps):      not supported by this adapter"),
    }
    let fps = 1000.0 / r.wall_ms.median.max(1e-9);
    println!("frames per second at the median: {fps:.0}");
    if markdown {
        let gpu = r
            .gpu_ms
            .map_or("n/a".to_string(), |g| format!("{:.3}", g.median));
        println!();
        println!(
            "| Adapter | Size | Cycled frames | Iterate dispatches | Wall median (ms) | Wall p95 (ms) | GPU median (ms) |"
        );
        println!("| --- | --- | --- | --- | --- | --- | --- |");
        println!(
            "| {} | {}×{} | {} | {} | {:.3} | {:.3} | {} |",
            r.adapter,
            r.size[0],
            r.size[1],
            r.frames,
            r.iterate_dispatches,
            r.wall_ms.median,
            r.wall_ms.p95,
            gpu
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
