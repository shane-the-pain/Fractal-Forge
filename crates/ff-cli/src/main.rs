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
    parse_center_mag_text, BenchResult, CycleBenchResult, DeepBenchResult, Fractal,
    HeadlessRenderer, ParOrigin, ProgressiveBenchResult, RenderRequest, FRAME_BUDGET_MS,
};
use ff_color::{ColorMode, Palette};
use ff_core::attractor;
use ff_core::bigfix::{frac_limbs_for, BigComplex};
use ff_core::coloring::{InsideMode, OutsideMode};
use ff_core::drawn::Drawn;
use ff_core::ir::{BailoutTest, Func};
use ff_core::{deep, Complex, FloatExp, Location, PrecisionMode};
use ff_formats::DrawnFractal;
use ff_formula::builtins::{self, BUILTIN_TYPES};
use ff_formula::FrmFile;
use ff_render::BackendChoice;

mod pan;

#[derive(Debug, Parser)]
#[command(name = "ff-cli", version, about = "Fractal Forge headless tools")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Render to a PNG: a .par entry (`ff-cli render file.par entry`), a PNG
    /// saved by Fractal Forge (`ff-cli render image.png`), an L-system or IFS
    /// (`ff-cli render fractint.l koch1 --params 4`), a built-in type or
    /// attractor (`--type julia`, `--type lorenz`), or the Mandelbrot set by
    /// default. The PNG carries the image's parameters as `.par` text.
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
    /// Export a movie: a zoom from the type's whole view (or --from),
    /// through any --via locations, to the image's location; or with
    /// --cycle-loop, color cycling at that location that loops seamlessly.
    /// MP4 and GIF are encoded by ffmpeg, which must be installed (or named
    /// by FF_FFMPEG); an output path without an extension gets a folder of
    /// numbered PNG frames instead.
    /// Example: `ff-cli movie --center-mag=-0.7436439/0.1318259/1e7 -o zoom.mp4`
    Movie {
        #[command(flatten)]
        image: ImageArgs,
        /// Output: a .mp4 or .gif file, or a folder for PNG frames.
        #[arg(short, long)]
        output: PathBuf,
        /// Length in seconds.
        #[arg(long, default_value_t = 10.0)]
        seconds: f64,
        /// Frames per second.
        #[arg(long, default_value_t = 30)]
        fps: u32,
        /// Where the zoom starts, as x/y/mag[/xmag[/rotation]] (default: the
        /// type's whole view).
        #[arg(long, allow_hyphen_values = true)]
        from: Option<String>,
        /// A location to pass through on the way, as x/y/mag[/xmag[/rotation]];
        /// repeat for more, in order.
        #[arg(long, allow_hyphen_values = true)]
        via: Vec<String>,
        /// Instead of zooming, cycle the colors at the image's location for
        /// this many whole turns of the palette, so the movie loops seamlessly.
        #[arg(long, conflicts_with_all = ["from", "via"])]
        cycle_loop: Option<u32>,
        /// Color cycling during a zoom, in palette entries per second.
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        cycle_speed: f32,
        /// Fraction of a zoom spent speeding up at the start and slowing
        /// down at the end (0 to 0.5).
        #[arg(long, default_value_t = 0.1)]
        ease: f64,
        /// MP4 quality as x264's constant rate factor: lower is better, and
        /// 18 looks lossless to most eyes.
        #[arg(long, default_value_t = 18)]
        crf: u32,
        /// After writing, check the file with ffprobe and fail unless it
        /// has every frame at the right size and length.
        #[arg(long)]
        verify: bool,
        /// Also print the result as Markdown (for CI job summaries).
        #[arg(long)]
        markdown: bool,
    },
    /// Check or render a demo: a bundled one by id (`sample`, `tour`,
    /// `showcase`) or a .ffdemo file, whose scene library is read from
    /// beside it. `--check` validates it (errors are printed with file,
    /// line and column, and the command fails); `--frames` renders stills
    /// into the folder `-o` names; otherwise `-o` gets the whole Showcase
    /// as a movie (MP4 or GIF through ffmpeg, or a folder of PNG frames).
    /// Examples: `ff-cli demo my.ffdemo --check`,
    /// `ff-cli demo showcase --frames 0,12.5,40 -o stills/`,
    /// `ff-cli demo showcase -o showcase.mp4 --size 1920x1080 --fps 60`
    Demo {
        /// A bundled demo's id, or a .ffdemo file.
        demo: String,
        /// Only check the demo and its scenes.
        #[arg(long)]
        check: bool,
        /// Render stills at these times, in seconds (`0,12.5,40`).
        #[arg(long, value_delimiter = ',', allow_hyphen_values = true)]
        frames: Vec<f64>,
        /// Render a still of every scene, once its transition is over.
        #[arg(long)]
        scenes: bool,
        /// A folder for stills, or the movie: a .mp4 or .gif file, or a
        /// folder for numbered PNG frames.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Frame size in pixels, as WIDTHxHEIGHT.
        #[arg(long, default_value = "1920x1080")]
        size: String,
        /// Frames per second of the movie.
        #[arg(long, default_value_t = 30)]
        fps: u32,
        /// Fraction of full resolution the fractals render at.
        #[arg(long, default_value_t = 1.0)]
        quality: f32,
        /// Render only from this many seconds in.
        #[arg(long, default_value_t = 0.0)]
        from: f64,
        /// Render only up to this many seconds in.
        #[arg(long)]
        until: Option<f64>,
        /// Check the frames for flashing (WCAG 2.3.1: at most three flashes
        /// in any second) and fail if they flash; without -o, frames are
        /// rendered for the check only.
        #[arg(long)]
        flash_check: bool,
        /// MP4 quality as x264's constant rate factor.
        #[arg(long, default_value_t = 18)]
        crf: u32,
        /// After writing a movie, check it with ffprobe and fail unless it
        /// has every frame at the right size and length.
        #[arg(long)]
        verify: bool,
        /// Include the Notes panel beside the stage, as in the app.
        #[arg(long)]
        notes: bool,
        /// Calmer demos: the show at half speed, crossfades for cuts.
        #[arg(long)]
        calmer: bool,
        /// Check a frame log the app wrote (FF_DEMO_LOG) against the demo:
        /// its length on the clock, the longest gap between frames and
        /// the deepest magnification reached.
        #[arg(long, value_name = "CSV")]
        timing_log: Option<PathBuf>,
        /// With --timing-log: the longest gap between presented frames
        /// allowed, in milliseconds.
        #[arg(long, default_value_t = 250.0)]
        max_gap_ms: f64,
        /// With --timing-log: how far the show's length may differ from the
        /// demo's, in seconds.
        #[arg(long, default_value_t = 10.0)]
        tolerance: f64,
        /// With --timing-log: the magnification the show must reach.
        #[arg(long)]
        min_mag: Option<f64>,
        /// GPU backend: auto, vulkan, metal, dx12 or gl.
        #[arg(long, default_value = "auto")]
        backend: BackendChoice,
        /// Also print the result as Markdown (for CI job summaries).
        #[arg(long)]
        markdown: bool,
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
    /// Write the app icon (the Mandelbrot set on a rounded tile) as a square
    /// PNG with transparency; `packaging/macos/build-dmg.sh` makes the
    /// `.icns` from it.
    Icon {
        /// Width and height in pixels.
        #[arg(long, default_value_t = 1024, value_parser = clap::value_parser!(u32).range(16..=4096))]
        size: u32,
        /// Output PNG path.
        #[arg(short, long, default_value = "icon.png")]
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
    /// Replay the canvas's progressive rendering and time each frame's GPU
    /// batch (M5 target: UI frames under 16 ms while rendering).
    BenchProgressive {
        #[command(flatten)]
        image: ImageArgs,
        /// Timed renders, after one untimed render that sizes the batches.
        #[arg(long, default_value_t = 3)]
        runs: usize,
        /// Exit with an error if the 95th-percentile batch exceeds this many milliseconds.
        #[arg(long)]
        max_p95_ms: Option<f64>,
        /// Also print the result as Markdown (for CI job summaries).
        #[arg(long)]
        markdown: bool,
    },
    /// Drag the app's canvas on a headless GPU and time each frame (M8
    /// target: the picture follows every frame, p95 under 16.7 ms).
    BenchPan {
        /// A .par file and entry to pan in (default: the Mandelbrot set).
        file: Option<String>,
        entry: Option<String>,
        /// Location as Fractint's x/y/mag; x and y may have any number of digits.
        #[arg(long, allow_hyphen_values = true)]
        center_mag: Option<String>,
        /// Iteration limit.
        #[arg(long)]
        max_iter: Option<u32>,
        /// Canvas width in pixels.
        #[arg(long, default_value_t = 2560)]
        width: u32,
        /// Canvas height in pixels.
        #[arg(long, default_value_t = 1600)]
        height: u32,
        /// Margin rendered around the canvas, in pixels (0 is off).
        #[arg(long, default_value_t = ff_app::canvas::DEFAULT_OVERSCAN)]
        margin: u32,
        /// Drag frames.
        #[arg(long, default_value_t = 60)]
        frames: usize,
        /// Drags, each from a new image; the limits apply to the median over
        /// them of the median and 95th-percentile frames, the longest gap and
        /// the preview's time.
        #[arg(long, default_value_t = 1)]
        drag_runs: usize,
        /// GPU backend: auto, vulkan, metal, dx12 or gl.
        #[arg(long, default_value = "auto")]
        backend: BackendChoice,
        /// Exit with an error if the median frame exceeds this many milliseconds.
        #[arg(long)]
        max_median_ms: Option<f64>,
        /// Exit with an error if the 95th-percentile frame exceeds this many milliseconds.
        #[arg(long)]
        max_p95_ms: Option<f64>,
        /// Exit with an error if the canvas lacks part of the image for longer than this many milliseconds.
        #[arg(long)]
        max_gap_ms: Option<f64>,
        /// Exit with an error if a reference orbit is computed during the drag.
        #[arg(long)]
        no_references: bool,
        /// Exit with an error if, after the zoom that follows the drag, a
        /// preview of the new image takes longer than this many milliseconds
        /// to show (or never shows).
        #[arg(long)]
        max_preview_ms: Option<f64>,
        /// Also time new images from scratch this many times with the margin
        /// and as many without it, taking turns (0 skips this).
        #[arg(long, default_value_t = 0)]
        first_image_runs: usize,
        /// Exit with an error if the visible image takes more than this many
        /// percent longer with the margin (the median of the rounds' ratios).
        #[arg(long)]
        max_visible_slowdown: Option<f64>,
        /// Also print the result as Markdown (for CI job summaries).
        #[arg(long)]
        markdown: bool,
    },
    /// Time a deep-zoom image from reference orbit to colors (M4 target:
    /// 1e-100 at 1920×1080 with 100,000 iterations in under 10 s).
    BenchDeep {
        #[command(flatten)]
        image: ImageArgs,
        /// Timed runs (one more untimed run compiles the shader first).
        #[arg(long, default_value_t = 3)]
        runs: usize,
        /// Exit with an error if the median run takes longer than this many seconds.
        #[arg(long)]
        max_seconds: Option<f64>,
        /// Exit with an error if any pixel is still glitched after correction.
        #[arg(long)]
        no_glitches: bool,
        /// Also print the result as Markdown (for CI job summaries).
        #[arg(long)]
        markdown: bool,
    },
    /// Find the lowest-period minibrot near a point of the Mandelbrot set and
    /// print its nucleus, period and size (for finding deep locations).
    FindMinibrot {
        /// Where to look, as x/y (any number of digits).
        #[arg(allow_hyphen_values = true)]
        near: String,
        /// Search radius around the point.
        #[arg(long)]
        radius: f64,
        /// Highest period to try.
        #[arg(long, default_value_t = 100_000)]
        max_period: u32,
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
    /// Check the learning content, or render the Field guide's "Try it"
    /// views. `--check` reads the bundled Explain blocks, glossary and
    /// Field guide and prints every problem with file, line and column
    /// (the command fails if there is one); `--stills DIR` renders each
    /// "Try it" view into DIR as `<page>-<n>-<title>.png`, the view the
    /// button loads. Examples: `ff-cli learn --check`,
    /// `ff-cli learn --stills stills/ --page julia --size 640x400`
    Learn {
        /// Only check the content.
        #[arg(long)]
        check: bool,
        /// A folder for the "Try it" stills.
        #[arg(long, value_name = "DIR")]
        stills: Option<PathBuf>,
        /// Only this page's stills (its id, such as `julia`).
        #[arg(long)]
        page: Option<String>,
        /// Still size in pixels, as WIDTHxHEIGHT.
        #[arg(long, default_value = "640x400")]
        size: String,
        /// GPU backend: auto, vulkan, metal, dx12 or gl.
        #[arg(long, default_value = "auto")]
        backend: BackendChoice,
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
    /// A .par file (or a PNG saved by Fractal Forge) to take the image from,
    /// or a .l or .ifs file to draw.
    par: Option<PathBuf>,
    /// The entry in the file (the first one if not given).
    entry: Option<String>,
    /// A built-in type or attractor instead of a file entry (see `ff-cli types`).
    #[arg(long = "type", conflicts_with = "par")]
    type_name: Option<String>,
    /// With --type or a .l or .ifs file: parameters as Fractint's params=,
    /// e.g. 0.3/0.6 (for an L-system, its order).
    #[arg(long, allow_hyphen_values = true)]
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

    /// The numbers of `--params`, at most `max` of them.
    fn param_values(&self, max: usize) -> Result<Option<Vec<f64>>> {
        let Some(p) = &self.params else {
            return Ok(None);
        };
        let values = ff_formats::par::numbers(p).map_err(anyhow::Error::msg)?;
        if values.len() > max {
            bail!("--params takes at most {max} values here");
        }
        Ok(Some(values))
    }

    /// An L-system or IFS from a `.l` or `.ifs` file, or an attractor
    /// named by `--type`, with `--params` applied.
    fn drawn(&self) -> Result<Option<DrawnFractal>> {
        let mut drawn = if let Some(path) = self.par.as_ref().filter(|p| is_drawn_file(p)) {
            let (d, warnings) = ff_formats::disk::load_drawn(path, self.entry.as_deref())
                .map_err(anyhow::Error::msg)?;
            for w in warnings {
                eprintln!("warning: {}: {w}", path.display());
            }
            d
        } else if let Some(t) = self
            .type_name
            .as_deref()
            .filter(|n| builtins::find(n).is_none())
            .and_then(attractor::find)
        {
            DrawnFractal {
                drawn: Drawn::Attractor(t),
                params: t.defaults,
            }
        } else {
            return Ok(None);
        };
        if let Some(values) = self.param_values(4)? {
            drawn.params[..values.len()].copy_from_slice(&values);
        }
        Ok(Some(drawn))
    }

    /// A `.par` entry (the first, if none was named) and where it came from.
    fn par_origin(&self, width: u32, height: u32) -> Result<Option<(RenderRequest, ParOrigin)>> {
        let Some(par) = self.par.as_ref().filter(|p| !is_drawn_file(p)) else {
            return Ok(None);
        };
        if self.params.is_some() {
            bail!("--params goes with --type or a .l or .ifs file, not a .par entry");
        }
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
            if attractor::find(name).is_some() {
                bail!("`{name}` is drawn, not iterated per pixel");
            }
            bail!("unknown type `{name}`; `ff-cli types` lists them");
        };
        let mut params = t.default_params();
        if let Some(values) = self.param_values(10)? {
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
    /// Location as Fractint's x/y/mag[/xmag[/rotation[/skew]]]; x and y may
    /// have any number of digits.
    #[arg(long, allow_hyphen_values = true)]
    center_mag: Option<String>,
    /// Arithmetic: auto (by depth), f32, perturbation or floatexp.
    #[arg(long, default_value = "auto", value_parser = ["auto", "f32", "perturbation", "floatexp"])]
    precision: String,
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
        if let Some(d) = self.fractal.drawn()? {
            req = RenderRequest::drawn(d, self.width, self.height);
        } else if let Some((par, o)) = self.fractal.par_origin(self.width, self.height)? {
            req = par;
            origin = Some(o);
        } else if let Some((fractal, location, max_iter)) = self.fractal.fractal()? {
            req.fractal = fractal;
            req.location = location;
            req.max_iter = max_iter;
        }
        self.colors.apply(&mut req)?;
        if let Some(text) = &self.center_mag {
            let (location, center_text) =
                parse_center_mag_text(text).map_err(|e| anyhow::anyhow!("--center-mag: {e}"))?;
            req.location = location;
            req.center_text = center_text;
        }
        req.precision = match self.precision.as_str() {
            "f32" => Some(PrecisionMode::F32),
            "perturbation" => Some(PrecisionMode::PerturbationF32),
            "floatexp" => Some(PrecisionMode::PerturbationFloatExp),
            _ => None,
        };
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

/// The `movie` command's settings beyond the image.
struct MovieArgs {
    seconds: f64,
    fps: u32,
    from: Option<String>,
    via: Vec<String>,
    cycle_loop: Option<u32>,
    cycle_speed: f32,
    ease: f64,
    crf: u32,
    verify: bool,
    markdown: bool,
}

fn movie(image: &ImageArgs, output: &std::path::Path, args: MovieArgs) -> Result<()> {
    use ff_cli::movie::{export_movie, home_location, keyframe_of, MoviePlan};
    use ff_formats::video::{self, VideoFormat, VideoSettings};

    if !(args.seconds.is_finite() && args.seconds > 0.0 && args.seconds <= 3600.0) {
        bail!("--seconds must be above 0 and at most 3600");
    }
    if args.fps == 0 || args.fps > 240 {
        bail!("--fps must be 1 to 240");
    }
    let format = VideoFormat::from_path(output).map_err(anyhow::Error::msg)?;
    let ffmpeg = video::find_ffmpeg();
    if format.needs_ffmpeg() && ffmpeg.is_none() {
        bail!(
            "{} needs ffmpeg, which was not found on the PATH (or in FF_FFMPEG). {}",
            format.label(),
            video::install_hint()
        );
    }
    let base = image.request()?;
    let keyframe = |text: &str, what: &str| -> Result<_> {
        let (location, center_text) =
            parse_center_mag_text(text).map_err(|e| anyhow::anyhow!("{what}: {e}"))?;
        Ok(keyframe_of(&location, center_text.as_ref()))
    };
    let plan = match args.cycle_loop {
        Some(turns) => MoviePlan::cycle_loop(base, turns, args.seconds, args.fps),
        None => {
            let start = match &args.from {
                Some(text) => keyframe(text, "--from")?,
                None => keyframe_of(&home_location(&base), None),
            };
            let via = args
                .via
                .iter()
                .map(|t| keyframe(t, "--via"))
                .collect::<Result<Vec<_>>>()?;
            let mut plan = MoviePlan::zoom(base, start, via, args.seconds, args.fps, args.ease)
                .map_err(anyhow::Error::msg)?;
            plan.cycle_speed = args.cycle_speed;
            plan
        }
    };
    let size = [plan.base.width, plan.base.height];
    if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let mut renderer = image.renderer()?;
    let settings = VideoSettings {
        size,
        fps: plan.fps,
        crf: args.crf,
        ffmpeg: ffmpeg.clone(),
    };
    let started = std::time::Instant::now();
    let mut next_note = 0.0;
    let mut progress = |done: u32, total: u32| {
        let elapsed = started.elapsed().as_secs_f64();
        if done == total || elapsed >= next_note {
            let left = elapsed / f64::from(done) * f64::from(total - done);
            eprintln!(
                "frame {done}/{total} ({:.0}%), {elapsed:.1} s so far, about {left:.0} s left",
                100.0 * f64::from(done) / f64::from(total)
            );
            next_note = elapsed + 5.0;
        }
    };
    let report = export_movie(
        &mut renderer,
        &plan,
        output,
        format,
        &settings,
        &mut progress,
    )
    .map_err(anyhow::Error::msg)?;
    let encoder = report.encoder.as_deref().unwrap_or("png");
    println!(
        "wrote {}: {} frames of {}×{} at {} fps ({:.1} s), {}, in {:.1} s ({:.0} ms a frame; {} iterated, the rest recolored) on {}",
        report.path.display(),
        report.frames,
        size[0],
        size[1],
        plan.fps,
        report.seconds,
        encoder,
        report.elapsed,
        report.elapsed * 1e3 / f64::from(report.frames),
        report.iterated,
        renderer.adapter_summary(),
    );
    let mut checked = None;
    if args.verify && format.needs_ffmpeg() {
        let ffmpeg = ffmpeg.as_deref().expect("checked above");
        let info = video::probe(&report.path, ffmpeg).map_err(anyhow::Error::msg)?;
        println!(
            "ffprobe: {}, {}×{}, {} frames, {:.2} s",
            info.codec, info.size[0], info.size[1], info.frames, info.seconds
        );
        let even = size.map(|v| v + v % 2);
        let size_ok = info.size == size || (format == VideoFormat::Mp4 && info.size == even);
        // GIF frame delays are whole hundredths of a second, so its length
        // can drift from the requested rate.
        let tolerance = if format == VideoFormat::Gif {
            0.1 * report.seconds
        } else {
            1.5 / f64::from(plan.fps)
        };
        if info.frames != u64::from(report.frames)
            || !size_ok
            || (info.seconds - report.seconds).abs() > tolerance
        {
            bail!(
                "the movie is not as written: expected {} frames of {}×{} lasting {:.2} s",
                report.frames,
                size[0],
                size[1],
                report.seconds
            );
        }
        checked = Some(info);
    }
    if args.markdown {
        let start = plan.path.keyframes()[0].mag;
        let end = plan.path.keyframes().last().map_or(start, |k| k.mag);
        let what = if args.cycle_loop.is_some() {
            "color cycling loop".to_string()
        } else {
            format!("zoom from 10^{:.1} to 10^{:.1}", start.log10(), end.log10())
        };
        println!();
        println!(
            "| Movie | Size | Frames | Length | Export time | Per frame | Encoder | Checked |"
        );
        println!("| --- | --- | --- | --- | --- | --- | --- | --- |");
        println!(
            "| {what} | {}×{} at {} fps | {} | {:.1} s | {:.1} s | {:.0} ms | {encoder} | {} |",
            size[0],
            size[1],
            plan.fps,
            report.frames,
            report.seconds,
            report.elapsed,
            report.elapsed * 1e3 / f64::from(report.frames),
            checked.map_or("no".to_string(), |i| format!(
                "ffprobe: {} frames, {:.2} s, {}",
                i.frames, i.seconds, i.codec
            )),
        );
        println!();
        println!("Adapter: {}", renderer.adapter_summary());
    }
    Ok(())
}

/// `ff-cli demo`: checks a demo and its scenes.
/// What `ff-cli demo` renders.
struct DemoArgs {
    frames: Vec<f64>,
    scenes: bool,
    output: Option<PathBuf>,
    size: [u32; 2],
    fps: u32,
    quality: f32,
    from: f64,
    until: Option<f64>,
    flash_check: bool,
    crf: u32,
    verify: bool,
    notes: bool,
    calmer: bool,
    backend: BackendChoice,
    markdown: bool,
}

/// Checks a frame log the app wrote while playing `demo` (`FF_DEMO_LOG`):
/// the show's length on the clock, the longest gap between presented
/// frames, and the deepest magnification reached.
fn check_timing(
    demo: &str,
    log: &std::path::Path,
    max_gap_ms: f64,
    tolerance: f64,
    min_mag: Option<f64>,
    markdown: bool,
) -> Result<()> {
    use ff_cli::demo::FrameLog;
    let text =
        std::fs::read_to_string(log).with_context(|| format!("reading {}", log.display()))?;
    let summary = FrameLog::parse(&text).map_err(anyhow::Error::msg)?;
    let (loaded, _, _) = ff_formats::demo::open(demo).map_err(|e| {
        anyhow::anyhow!(
            "{}",
            e.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        )
    })?;
    let expected = loaded.seconds();
    let verdict = summary.verdict(expected, tolerance, max_gap_ms, min_mag);
    let pass = verdict.is_empty();
    println!(
        "{demo}: played {:.1} s (demo {:.1} s ± {tolerance:.0}), {} frames, longest gap {:.0} ms \
         at {:.1} s (limit {max_gap_ms:.0}), deepest 10^{:.1}, slowest stage {:.1} ms, \
         warm-up {:.2} s ({} frames): {}",
        summary.played,
        expected,
        summary.frames,
        summary.max_gap_ms,
        summary.max_gap_at,
        summary.max_mag.log10(),
        summary.max_stage_ms,
        summary.warm_up,
        summary.warm_frames,
        if pass { "pass" } else { "FAIL" }
    );
    // Where the longest gaps were, and what their frames did: the first
    // thing to look at when a run fails.
    let gaps = &summary.gaps[..summary.gaps.len().min(5)];
    if !markdown {
        for gap in gaps {
            println!("  gap {gap}");
        }
    }
    if markdown {
        println!();
        println!("| Played | Demo | Frames | Longest gap | Deepest | Warm-up | Result |");
        println!("| --- | --- | --- | --- | --- | --- | --- |");
        println!(
            "| {:.1} s | {:.1} s ± {tolerance:.0} | {} | {:.0} ms at {:.1} s | 10^{:.1} | {:.2} s | {} |",
            summary.played,
            expected,
            summary.frames,
            summary.max_gap_ms,
            summary.max_gap_at,
            summary.max_mag.log10(),
            summary.warm_up,
            if pass { "pass" } else { "FAIL" }
        );
        if !gaps.is_empty() {
            println!();
            println!("| Gap | Clock | Show (step) | Stage | Ladder | Next step's shaders | Held |");
            println!("| --- | --- | --- | --- | --- | --- | --- |");
            let ms = |v: Option<f64>| v.map_or("–".to_string(), |v| format!("{v:.1} ms"));
            for g in gaps {
                println!(
                    "| {:.0} ms | {:.1} s | {} | {:.1} ms | {} | {} | {} |",
                    g.ms,
                    g.at,
                    g.show
                        .map_or("–".to_string(), |(s, i)| format!("{s:.1} s ({i})")),
                    g.stage_ms,
                    ms(g.ladder_ms),
                    ms(g.warm_ms),
                    match g.held {
                        Some(true) => "yes",
                        Some(false) => "no",
                        None => "–",
                    }
                );
            }
        }
    }
    if !pass {
        bail!("{}", verdict.join("; "));
    }
    Ok(())
}

/// `WIDTHxHEIGHT`.
fn parse_size(text: &str) -> Result<[u32; 2]> {
    let (w, h) = text
        .split_once(['x', 'X', '×'])
        .context("--size is WIDTHxHEIGHT, such as 1920x1080")?;
    let parse = |v: &str| -> Result<u32> {
        let n: u32 = v.trim().parse().context("--size is WIDTHxHEIGHT")?;
        if n == 0 || n > ff_formats::video::MAX_SIDE {
            bail!("--size sides must be 1 to {}", ff_formats::video::MAX_SIDE);
        }
        Ok(n)
    };
    Ok([parse(w)?, parse(h)?])
}

/// Renders a demo's stills, or its movie, or checks it for flashing.
fn demo_frames(demo: &str, args: DemoArgs) -> Result<()> {
    use ff_app::demo::frames::FrameOptions;
    use ff_cli::demo::{movie, still_name, DemoFrames};
    use ff_formats::video::{self, VideoFormat, VideoSettings};

    if args.fps == 0 || args.fps > 240 {
        bail!("--fps must be 1 to 240");
    }
    if !(args.quality > 0.0 && args.quality <= 1.0) {
        bail!("--quality must be above 0 and at most 1");
    }
    let gpu = ff_render::GpuContext::new_headless(args.backend)
        .with_context(|| format!("GPU setup failed (backend {})", args.backend))?;
    let options = FrameOptions {
        size: args.size,
        quality: args.quality,
        frame_seconds: 1.0 / f64::from(args.fps),
        notes: args.notes,
        calmer: args.calmer,
    };
    let mut frames = DemoFrames::new(gpu, demo, options).map_err(anyhow::Error::msg)?;
    eprintln!("GPU: {}", frames.adapter());
    let stills = !args.frames.is_empty() || args.scenes;
    if stills {
        let dir = args
            .output
            .clone()
            .context("-o must name a folder for the stills")?;
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let mut times: Vec<(Option<String>, f64)> =
            args.frames.iter().map(|&t| (None, t)).collect();
        if args.scenes {
            times.extend(
                frames
                    .maker
                    .scene_stills()
                    .into_iter()
                    .map(|(name, t)| (Some(name), t)),
            );
        }
        for (scene, t) in times {
            let path = dir.join(still_name(demo, t, scene.as_deref()));
            let started = std::time::Instant::now();
            frames.still(t, &path).map_err(anyhow::Error::msg)?;
            println!(
                "wrote {} ({:.0} ms)",
                path.display(),
                started.elapsed().as_secs_f64() * 1e3
            );
        }
        if !args.flash_check {
            return Ok(());
        }
    }
    let target = match (&args.output, stills) {
        (Some(path), false) => {
            let format = VideoFormat::from_path(path).map_err(anyhow::Error::msg)?;
            let ffmpeg = video::find_ffmpeg();
            if format.needs_ffmpeg() && ffmpeg.is_none() {
                bail!(
                    "{} needs ffmpeg, which was not found on the PATH (or in FF_FFMPEG). {}",
                    format.label(),
                    video::install_hint()
                );
            }
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)
                    .with_context(|| format!("creating {}", dir.display()))?;
            }
            let settings = VideoSettings {
                size: args.size,
                fps: args.fps,
                crf: args.crf,
                ffmpeg,
            };
            Some((path.clone(), format, settings))
        }
        _ => None,
    };
    let started = std::time::Instant::now();
    let mut next_note = 0.0;
    let mut progress = |done: u64, total: u64| {
        let elapsed = started.elapsed().as_secs_f64();
        if done == total || elapsed >= next_note {
            let left = elapsed / done as f64 * (total - done) as f64;
            eprintln!(
                "frame {done}/{total} ({:.0}%), {elapsed:.1} s so far, about {left:.0} s left",
                100.0 * done as f64 / total as f64
            );
            next_note = elapsed + 10.0;
        }
    };
    let report = movie(
        &mut frames,
        target.as_ref().map(|(p, f, s)| (p.as_path(), *f, s)),
        args.fps,
        args.from,
        args.until,
        args.flash_check,
        &mut progress,
    )
    .map_err(anyhow::Error::msg)?;
    let [w, h] = args.size;
    if let Some((_, format, settings)) = &target {
        println!(
            "wrote {}: {} frames of {w}×{h} at {} fps ({:.1} s), {}, in {:.1} s ({:.0} ms a frame) on {}",
            report.path.display(),
            report.frames,
            args.fps,
            report.seconds,
            report.encoder.as_deref().unwrap_or("png"),
            report.elapsed,
            report.elapsed * 1e3 / report.frames as f64,
            frames.adapter(),
        );
        let ffmpeg = settings.ffmpeg.as_deref().filter(|_| format.needs_ffmpeg());
        if let (true, Some(ffmpeg)) = (args.verify, ffmpeg) {
            let info = video::probe(&report.path, ffmpeg).map_err(anyhow::Error::msg)?;
            println!(
                "ffprobe: {}, {}×{}, {} frames, {:.2} s",
                info.codec, info.size[0], info.size[1], info.frames, info.seconds
            );
            let even = args.size.map(|v| v + v % 2);
            let size_ok = info.size == args.size || info.size == even;
            let tolerance = if *format == VideoFormat::Gif {
                0.1 * report.seconds
            } else {
                1.5 / f64::from(args.fps)
            };
            if info.frames != report.frames
                || !size_ok
                || (info.seconds - report.seconds).abs() > tolerance
            {
                bail!(
                    "the movie is not as written: expected {} frames of {w}×{h} lasting {:.2} s",
                    report.frames,
                    report.seconds
                );
            }
            if args.markdown {
                println!(
                    "\n| Movie | Frames | Size | fps | Length | Encoder | Time | Checked |\n| --- | --- | --- | --- | --- | --- | --- | --- |\n| {demo} | {} | {w}×{h} | {} | {:.1} s | {} | {:.0} s on {} | ffprobe: {} frames, {:.2} s |",
                    report.frames,
                    args.fps,
                    report.seconds,
                    report.encoder.as_deref().unwrap_or("png"),
                    report.elapsed,
                    frames.adapter(),
                    info.frames,
                    info.seconds
                );
            }
        }
    }
    if let Some(f) = report.flashes {
        let verdict = if f.passes() { "pass" } else { "FAIL" };
        println!(
            "flash check: at most {} flashes in any second (limit {}), worst second from {:.2} s, over {} frames at {} fps: {verdict}",
            f.max_per_second,
            ff_cli::demo::MAX_FLASHES_PER_SECOND,
            f.worst_at,
            f.frames,
            args.fps,
        );
        if args.markdown {
            println!(
                "\n| Demo | Frames | fps | Most flashes in a second | Limit | Result |\n| --- | --- | --- | --- | --- | --- |\n| {demo} | {} | {} | {} | {} | {verdict} |",
                f.frames,
                args.fps,
                f.max_per_second,
                ff_cli::demo::MAX_FLASHES_PER_SECOND
            );
        }
        if !f.passes() {
            bail!(
                "{demo} flashes {} times in the second from {:.2} s; at most {} are allowed",
                f.max_per_second,
                f.worst_at,
                ff_cli::demo::MAX_FLASHES_PER_SECOND
            );
        }
    }
    Ok(())
}

fn check_demo(demo: &str) -> Result<()> {
    match ff_formats::demo::open(demo) {
        Ok((d, library, warnings)) => {
            for w in &warnings {
                eprintln!("warning: {w}");
            }
            let scenes = library.par.entries.len();
            println!(
                "{}: \"{}\", {} ({}), {} steps, {} scenes: ok",
                demo,
                d.title,
                d.kind.key(),
                d.length_label(),
                d.steps.len(),
                scenes
            );
            Ok(())
        }
        Err(errors) => {
            for e in &errors {
                eprintln!("{e}");
            }
            bail!("{demo}: {} error(s)", errors.len())
        }
    }
}

/// Whether `path` names a `.l` or `.ifs` file.
fn is_drawn_file(path: &std::path::Path) -> bool {
    matches!(
        ff_formats::disk::FileKind::of(path),
        Some(ff_formats::disk::FileKind::LSystem | ff_formats::disk::FileKind::Ifs)
    )
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Icon { size, output } => {
            let rgba = ff_app::icon::render_rgba(size);
            image::RgbaImage::from_raw(size, size, rgba)
                .context("icon buffer has the wrong size")?
                .save(&output)
                .with_context(|| format!("writing {}", output.display()))?;
            println!("wrote {}", output.display());
        }
        Command::Render {
            image,
            output,
            cpu,
            no_metadata,
            name,
        } => {
            let (req, origin) = image.request_with_origin()?;
            if cpu.is_some() && req.drawn.is_some() {
                bail!("--cpu renders escape-time fractals only; L-systems, IFS and attractors are drawn on the GPU");
            }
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
                "wrote {} ({}, {}×{}, max_iter {}, {})",
                output.display(),
                req.fractal.title,
                req.width,
                req.height,
                req.max_iter(),
                req.precision().label()
            );
        }
        Command::Movie {
            image,
            output,
            seconds,
            fps,
            from,
            via,
            cycle_loop,
            cycle_speed,
            ease,
            crf,
            verify,
            markdown,
        } => movie(
            &image,
            &output,
            MovieArgs {
                seconds,
                fps,
                from,
                via,
                cycle_loop,
                cycle_speed,
                ease,
                crf,
                verify,
                markdown,
            },
        )?,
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
        Command::BenchProgressive {
            image,
            runs,
            max_p95_ms,
            markdown,
        } => {
            if runs == 0 {
                bail!("--runs must be at least 1");
            }
            let req = image.request()?;
            if matches!(req.deep_plan(), Ok(Some(_))) {
                bail!("the progressive benchmark renders f32 images; this view is a deep zoom");
            }
            let mut renderer = image.renderer()?;
            let result = renderer.bench_progressive(&req, runs)?;
            print_progressive_bench(&req, &result, markdown);
            if let Some(limit) = max_p95_ms {
                if result.frame_ms.p95 > limit {
                    bail!(
                        "95th-percentile batch {:.2} ms exceeds the {limit} ms limit",
                        result.frame_ms.p95
                    );
                }
            }
        }
        Command::BenchPan {
            file,
            entry,
            center_mag,
            max_iter,
            width,
            height,
            margin,
            frames,
            drag_runs,
            backend,
            max_median_ms,
            max_p95_ms,
            max_gap_ms,
            no_references,
            max_preview_ms,
            first_image_runs,
            max_visible_slowdown,
            markdown,
        } => {
            if max_visible_slowdown.is_some() && first_image_runs == 0 {
                bail!("--max-visible-slowdown needs --first-image-runs");
            }
            if drag_runs == 0 {
                bail!("--drag-runs must be at least 1");
            }
            let par = match (file, entry) {
                (Some(f), Some(e)) => Some((f, e)),
                (None, None) => None,
                _ => bail!("give a .par file and an entry, or neither"),
            };
            let view = pan::PanView {
                par,
                center_mag,
                max_iter,
            };
            let overscan = ff_app::canvas::Overscan { margin, deep: true };
            let report = pan::run(
                backend,
                &view,
                [width, height],
                overscan,
                frames,
                drag_runs,
                first_image_runs,
            )
            .map_err(anyhow::Error::msg)?;
            pan::print(&report, markdown);
            let of_drags = if drag_runs > 1 {
                format!(" (the median of {drag_runs} drags)")
            } else {
                String::new()
            };
            let median = report.median(|d| pan::percentile(&d.frame_ms, 0.5));
            if let Some(limit) = max_median_ms {
                if median > limit {
                    bail!("median frame {median:.2} ms{of_drags} exceeds the {limit} ms limit");
                }
            }
            let p95 = report.median(pan::p95);
            if let Some(limit) = max_p95_ms {
                if p95 > limit {
                    bail!(
                        "95th-percentile frame {p95:.2} ms{of_drags} exceeds the {limit} ms limit"
                    );
                }
            }
            let gap = report.median(|d| d.longest_behind_ms);
            if let Some(limit) = max_gap_ms {
                if gap > limit {
                    bail!(
                        "the canvas lacked part of the image for {gap:.0} ms{of_drags}, over the {limit} ms limit"
                    );
                }
            }
            let references: u64 = report.drags.iter().map(|d| d.references).sum();
            if no_references && references > 0 {
                bail!("{references} reference orbits were computed during the drags");
            }
            if let Some(limit) = max_preview_ms {
                if report.drags.iter().any(|d| d.preview_ms.is_none()) {
                    bail!("the zoomed image came in without a preview");
                }
                let ms = report.median(|d| d.preview_ms.unwrap_or(f64::INFINITY));
                if ms > limit {
                    bail!(
                        "the preview showed {ms:.0} ms after the zoom{of_drags}, over the {limit} ms limit"
                    );
                }
            }
            if let (Some(limit), Some(s)) =
                (max_visible_slowdown, pan::visible_slowdown(&report.first))
            {
                if s > limit {
                    bail!("the visible image took {s:.1}% longer with the margin, over the {limit}% limit");
                }
            }
        }
        Command::BenchDeep {
            image,
            runs,
            max_seconds,
            no_glitches,
            markdown,
        } => {
            let req = image.request()?;
            let mut renderer = image.renderer()?;
            let result = renderer
                .bench_deep(&req, runs)
                .map_err(anyhow::Error::msg)?;
            print_deep_bench(&result, markdown);
            if no_glitches && result.last.glitched_left > 0 {
                bail!("{} pixels are still glitched", result.last.glitched_left);
            }
            if let Some(limit) = max_seconds {
                if result.total_ms.median > limit * 1e3 {
                    bail!(
                        "median render time {:.2} s exceeds the {limit} s limit",
                        result.total_ms.median / 1e3
                    );
                }
            }
        }
        Command::FindMinibrot {
            near,
            radius,
            max_period,
        } => find_minibrot(&near, radius, max_period)?,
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
        Command::Demo {
            demo,
            check,
            frames,
            scenes,
            output,
            size,
            fps,
            quality,
            from,
            until,
            flash_check,
            crf,
            verify,
            notes,
            calmer,
            timing_log,
            max_gap_ms,
            tolerance,
            min_mag,
            backend,
            markdown,
        } => {
            if check {
                check_demo(&demo)?;
            }
            if let Some(log) = &timing_log {
                check_timing(&demo, log, max_gap_ms, tolerance, min_mag, markdown)?;
            }
            let render = !frames.is_empty() || scenes || output.is_some() || flash_check;
            if !render && !check && timing_log.is_none() {
                bail!(
                    "nothing to do: pass --check, --frames, --scenes, --flash-check, \
                     --timing-log or -o"
                );
            }
            if render {
                demo_frames(
                    &demo,
                    DemoArgs {
                        frames,
                        scenes,
                        output,
                        size: parse_size(&size)?,
                        fps,
                        quality,
                        from,
                        until,
                        flash_check,
                        crf,
                        verify,
                        notes,
                        calmer,
                        backend,
                        markdown,
                    },
                )?;
            }
        }
        Command::ParFromPng { png } => {
            let bytes =
                std::fs::read(&png).with_context(|| format!("reading {}", png.display()))?;
            let text = ff_formats::png_meta::png_par_text(&bytes)
                .with_context(|| format!("{} has no Fractal Forge parameters", png.display()))?;
            print!("{text}");
        }
        Command::CheckPar { files } => check_par(&files)?,
        Command::Learn {
            check,
            stills,
            page,
            size,
            backend,
        } => learn(check, stills, page.as_deref(), &size, backend)?,
        Command::Types => {
            for t in BUILTIN_TYPES {
                let fns = if t.fns > 0 {
                    format!("  ({} fn)", t.fns)
                } else {
                    String::new()
                };
                println!("{:<16} {}{fns}", t.name, t.title);
            }
            for t in attractor::ATTRACTOR_TYPES {
                println!("{:<16} {}  (drawn)", t.name, t.title);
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

/// `ff-cli learn`: checks the learning content, renders "Try it" stills.
fn learn(
    check: bool,
    stills: Option<PathBuf>,
    page: Option<&str>,
    size: &str,
    backend: BackendChoice,
) -> Result<()> {
    use ff_cli::learn::{still_name, try_views, TryStills};

    if !check && stills.is_none() {
        bail!("give --check, --stills DIR or both");
    }
    let problems = ff_cli::learn::check();
    for p in &problems {
        eprintln!("{p}");
    }
    if check && !problems.is_empty() {
        bail!("{} problem(s) in the learning content", problems.len());
    }
    let guide = ff_formats::learn::field_guide();
    let views = try_views(page).map_err(anyhow::Error::msg)?;
    if check {
        let c = ff_formats::learn::bundled();
        println!(
            "learning content OK: {} Explain blocks, {} glossary terms, {} Field guide pages, {} \"Try it\" views",
            c.blocks.len(),
            c.glossary.entries.len(),
            guide.pages.len(),
            views.len()
        );
    }
    let Some(dir) = stills else {
        return Ok(());
    };
    let size = parse_size(size)?;
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let gpu = ff_render::GpuContext::new_headless(backend)
        .with_context(|| format!("GPU setup failed (backend {backend})"))?;
    let mut renderer = TryStills::new(gpu);
    eprintln!("GPU: {}", renderer.adapter());
    for v in &views {
        let started = std::time::Instant::now();
        let rgba = renderer
            .render(&v.view, size)
            .map_err(|e| anyhow::anyhow!("{} try {} ({}): {e}", v.page, v.number, v.view.title))?;
        let image = image::RgbaImage::from_raw(size[0], size[1], rgba)
            .context("a still of the wrong size")?;
        let path = dir.join(still_name(v));
        image
            .save(&path)
            .with_context(|| format!("writing {}", path.display()))?;
        println!(
            "wrote {} ({:.0} ms)",
            path.display(),
            started.elapsed().as_secs_f64() * 1e3
        );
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

fn print_deep_bench(r: &DeepBenchResult, markdown: bool) {
    println!("adapter: {}", r.adapter);
    println!(
        "image: {}×{}, 1e{:.0} deep, max_iter {}, {}",
        r.size[0],
        r.size[1],
        r.depth,
        r.max_iter,
        r.mode.label()
    );
    println!(
        "whole image: median {:.0} ms, min {:.0} ms, p95 {:.0} ms over {} runs",
        r.total_ms.median, r.total_ms.min, r.total_ms.p95, r.runs
    );
    println!(
        "reference orbits and tables: median {:.0} ms; references {}, glitched pixels {} before correction, {} after",
        r.reference_ms.median, r.last.references, r.last.glitched_first, r.last.glitched_left
    );
    if markdown {
        println!();
        println!("| Deep zoom | Value |");
        println!("| --- | --- |");
        println!("| Adapter | {} |", r.adapter);
        println!(
            "| Image | {}×{}, magnification 1e{:.0}, max_iter {}, {} |",
            r.size[0],
            r.size[1],
            r.depth,
            r.max_iter,
            r.mode.label()
        );
        println!("| Whole image, median | {:.0} ms |", r.total_ms.median);
        println!(
            "| Reference orbits and tables, median | {:.0} ms |",
            r.reference_ms.median
        );
        println!(
            "| References / glitched before / after | {} / {} / {} |",
            r.last.references, r.last.glitched_first, r.last.glitched_left
        );
    }
}

fn find_minibrot(near: &str, radius: f64, max_period: u32) -> Result<()> {
    if !(radius > 0.0 && radius.is_finite()) {
        bail!("--radius must be positive");
    }
    let (x, y) = near.split_once('/').context("expected x/y")?;
    let frac = frac_limbs_for(radius * 1e-3);
    let point = BigComplex::parse(x, y, frac).context("x and y must be numbers")?;
    let found = deep::find_minibrot(&point, FloatExp::from_f64(radius), max_period)
        .context("no minibrot found within the radius and period limit")?;
    let (period, size) = (found.period, found.size.norm());
    // Digits after the point down to a thousandth of the minibrot.
    let digits = (3.0 - size.log2() * std::f64::consts::LOG10_2).ceil() as usize;
    let x = found.nucleus.re.to_decimal(digits);
    let y = found.nucleus.im.to_decimal(digits);
    let mag = FloatExp::from_f64(0.25).div(size);
    println!("period: {period}");
    println!("size: 2^{:.1}", size.log2());
    println!("nucleus: {x}/{y}");
    println!(
        "center-mag (minibrot fills a quarter of the height): {x}/{y}/{}",
        mag_text(mag)
    );
    Ok(())
}

/// A magnification as decimal text, also beyond `f64`'s range.
fn mag_text(mag: FloatExp) -> String {
    let log10 = mag.log2() * std::f64::consts::LOG10_2;
    let exp = log10.floor();
    format!("{:.4}e{exp:.0}", 10f64.powf(log10 - exp))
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

fn print_progressive_bench(req: &RenderRequest, r: &ProgressiveBenchResult, markdown: bool) {
    println!(
        "progressive: {}×{} {}, max_iter {}, {} batches per image ({} for the preview) on {}",
        r.size[0], r.size[1], req.fractal.title, r.max_iter, r.frames, r.preview_frames, r.adapter
    );
    println!(
        "batch (one frame's GPU work), {} timed renders: min {:.2}  median {:.2}  p95 {:.2}  max {:.2} ms; {} over {} ms",
        r.runs,
        r.frame_ms.min,
        r.frame_ms.median,
        r.frame_ms.p95,
        r.max_ms,
        r.over_budget,
        FRAME_BUDGET_MS
    );
    println!(
        "first render (batch sizes still a guess): slowest batch {:.2} ms",
        r.first_render_max_ms
    );
    println!(
        "preview covers the canvas after {:.0} ms; full image after {:.0} ms",
        r.preview_ms, r.total_ms
    );
    if markdown {
        println!();
        println!(
            "| Adapter | Fractal | Size | Max iter | Batches | Batch median (ms) | Batch p95 (ms) | Batch max (ms) | Over 16 ms | Preview (ms) | Full image (ms) |"
        );
        println!("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |");
        println!(
            "| {} | {} | {}×{} | {} | {} | {:.2} | {:.2} | {:.2} | {} | {:.0} | {:.0} |",
            r.adapter,
            req.fractal.title,
            r.size[0],
            r.size[1],
            r.max_iter,
            r.frames,
            r.frame_ms.median,
            r.frame_ms.p95,
            r.max_ms,
            r.over_budget,
            r.preview_ms,
            r.total_ms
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
