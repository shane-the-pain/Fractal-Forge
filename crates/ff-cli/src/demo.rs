// SPDX-License-Identifier: GPL-3.0-or-later

//! `ff-cli demo`: a Showcase's frames without a window (stills at chosen
//! times, the whole show as a movie) and the photosensitivity check run
//! over them.
//!
//! The frames come from the app's own [`FrameMaker`], so they are the ones
//! the app's "Save as movie" writes.

use std::path::{Path, PathBuf};
use std::time::Instant;

use ff_app::demo::frames::{FrameMaker, FrameOptions};
use ff_formats::video::{VideoFormat, VideoSettings, VideoWriter};
use ff_render::GpuContext;

/// Frames of a demo, rendered on a headless GPU.
#[derive(Debug)]
pub struct DemoFrames {
    gpu: GpuContext,
    /// The frame maker.
    pub maker: FrameMaker,
}

impl DemoFrames {
    /// Frames of `demo` (a bundled demo's id or a `.ffdemo` file) on `gpu`.
    pub fn new(gpu: GpuContext, demo: &str, options: FrameOptions) -> Result<Self, String> {
        let loaded = ff_formats::demo::open(demo).map_err(|errors| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        })?;
        let maker = FrameMaker::new(&gpu.device, &gpu.queue, loaded, options)?;
        Ok(Self { gpu, maker })
    }

    /// The GPU, as "adapter · backend".
    pub fn adapter(&self) -> String {
        self.gpu.summary()
    }

    /// The frame `t` seconds in, as 8-bit sRGB RGBA rows.
    pub fn frame(&mut self, t: f64) -> Result<Vec<u8>, String> {
        self.maker.frame(&self.gpu.device, &self.gpu.queue, t)
    }

    /// Writes the frame `t` seconds in to `path` as a PNG.
    pub fn still(&mut self, t: f64, path: &Path) -> Result<(), String> {
        let [w, h] = self.maker.options().size;
        let rgba = self.frame(t)?;
        let image = image::RgbaImage::from_raw(w, h, rgba).ok_or("a frame of the wrong size")?;
        image
            .save(path)
            .map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// A still's file name: the demo, the time and the scene, such as
/// `showcase-012.50-into-the-valley.png`.
pub fn still_name(demo: &str, t: f64, scene: Option<&str>) -> String {
    let base: String = Path::new(demo)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(demo)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let scene = scene.map(|s| {
        let slug: String = s
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let mut tidy = String::new();
        for c in slug.trim_matches('-').chars() {
            if !(c == '-' && tidy.ends_with('-')) {
                tidy.push(c);
            }
        }
        format!("-{tidy}")
    });
    format!("{base}-{t:06.2}{}.png", scene.unwrap_or_default())
}

/// How a movie of a demo went.
#[derive(Clone, Debug)]
pub struct DemoMovie {
    /// The file or folder written.
    pub path: PathBuf,
    /// Frames written.
    pub frames: u64,
    /// Its length in seconds.
    pub seconds: f64,
    /// Wall time, in seconds.
    pub elapsed: f64,
    /// The encoder ffmpeg used, if it ran.
    pub encoder: Option<String>,
    /// The photosensitivity check over the frames, if asked for.
    pub flashes: Option<FlashReport>,
}

/// Renders `frames` from `from` to `until` seconds (the whole demo by
/// default) at `fps`, into `output` as `format` (none: render and check
/// only). `progress` hears about each frame (done, total).
#[allow(clippy::too_many_arguments)]
pub fn movie(
    frames: &mut DemoFrames,
    output: Option<(&Path, VideoFormat, &VideoSettings)>,
    fps: u32,
    from: f64,
    until: Option<f64>,
    check_flashes: bool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<DemoMovie, String> {
    let started = Instant::now();
    let fps = fps.max(1);
    let total = frames.maker.total();
    let until = until.unwrap_or(total).min(total);
    let from = from.clamp(0.0, until);
    let count = ((until - from) * f64::from(fps)).round().max(1.0) as u64;
    let mut writer = match output {
        Some((path, format, settings)) => Some(VideoWriter::create(path, format, settings)?),
        None => None,
    };
    let encoder = writer
        .as_ref()
        .and_then(|w| w.encoder().map(str::to_string));
    let size = frames.maker.options().size;
    let mut meter = check_flashes.then(|| FlashMeter::new(f64::from(fps)));
    for i in 0..count {
        let t = from + i as f64 / f64::from(fps);
        let rgba = frames
            .frame(t)
            .map_err(|e| format!("frame {} ({t:.2} s): {e}", i + 1))?;
        if let Some(m) = meter.as_mut() {
            m.add_frame(&rgba, size);
        }
        if let Some(w) = writer.as_mut() {
            w.write_frame(&rgba)?;
        }
        progress(i + 1, count);
    }
    let path = match writer {
        Some(w) => w.finish()?,
        None => PathBuf::new(),
    };
    Ok(DemoMovie {
        path,
        frames: count,
        seconds: count as f64 / f64::from(fps),
        elapsed: started.elapsed().as_secs_f64(),
        encoder,
        flashes: meter.map(|m| m.report(from)),
    })
}

/// Most flashes allowed in any one second (WCAG 2.3.1, general flash).
pub const MAX_FLASHES_PER_SECOND: u32 = 3;

/// A change in relative luminance at least this large (of the maximum) is
/// half a flash.
const FLASH_CHANGE: f32 = 0.1;

/// Above this relative luminance a darker state does not count (WCAG:
/// "where the relative luminance of the darker image is below 0.80").
const FLASH_DARK_LIMIT: f32 = 0.8;

/// The frame is measured in a grid of this many tiles a side; a flash
/// counts over any 2 × 2 block of tiles, a quarter of the frame.
const GRID: usize = 4;

/// The photosensitivity check (see the demos spec, "Photosensitivity"): a
/// flash is a pair of opposing changes of at least 10% in mean relative
/// luminance over at least a quarter of the frame, and no one second may
/// hold more than three.
#[derive(Clone, Debug)]
pub struct FlashMeter {
    fps: f64,
    /// Per quarter-frame window, its mean luminance in each frame.
    series: Vec<Vec<f32>>,
    /// sRGB code to linear light.
    linear: [f32; 256],
}

/// What the check found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlashReport {
    /// The most flashes in any one second, over every window.
    pub max_per_second: f64,
    /// When that second starts, in seconds into the demo.
    pub worst_at: f64,
    /// Frames measured.
    pub frames: usize,
}

impl FlashReport {
    /// Whether the frames pass.
    pub fn passes(&self) -> bool {
        self.max_per_second <= f64::from(MAX_FLASHES_PER_SECOND)
    }
}

impl FlashMeter {
    /// A meter for frames `fps` a second.
    pub fn new(fps: f64) -> Self {
        let mut linear = [0.0; 256];
        for (i, v) in linear.iter_mut().enumerate() {
            let c = i as f32 / 255.0;
            *v = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
        }
        let windows = (GRID - 1) * (GRID - 1) + 1;
        Self {
            fps: fps.max(1.0),
            series: vec![Vec::new(); windows],
            linear,
        }
    }

    /// Measures one frame (8-bit sRGB RGBA rows of `size` pixels).
    pub fn add_frame(&mut self, rgba: &[u8], size: [u32; 2]) {
        let [w, h] = [size[0].max(1) as usize, size[1].max(1) as usize];
        let mut sums = [[0f64; GRID]; GRID];
        let mut counts = [[0u32; GRID]; GRID];
        for (y, row) in rgba.chunks_exact(w * 4).take(h).enumerate() {
            let ty = (y * GRID / h).min(GRID - 1);
            for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
                let tx = (x * GRID / w).min(GRID - 1);
                let l = 0.2126 * self.linear[px[0] as usize]
                    + 0.7152 * self.linear[px[1] as usize]
                    + 0.0722 * self.linear[px[2] as usize];
                sums[ty][tx] += f64::from(l);
                counts[ty][tx] += 1;
            }
        }
        let tile = |x: usize, y: usize| (sums[y][x], f64::from(counts[y][x]));
        let mut k = 0;
        for y in 0..GRID - 1 {
            for x in 0..GRID - 1 {
                let parts = [
                    tile(x, y),
                    tile(x + 1, y),
                    tile(x, y + 1),
                    tile(x + 1, y + 1),
                ];
                let (s, n) = parts
                    .iter()
                    .fold((0.0, 0.0), |(s, n), (a, b)| (s + a, n + b));
                self.series[k].push((s / n.max(1.0)) as f32);
                k += 1;
            }
        }
        let (s, n) = (0..GRID * GRID)
            .map(|i| tile(i % GRID, i / GRID))
            .fold((0.0, 0.0), |(s, n), (a, b)| (s + a, n + b));
        self.series[k].push((s / n.max(1.0)) as f32);
    }

    /// The result so far; `start` is the time of the first frame.
    pub fn report(&self, start: f64) -> FlashReport {
        let window = self.fps.round().max(1.0) as usize;
        let mut worst = (0usize, 0usize);
        for series in &self.series {
            let changes = changes(series);
            // The most changes within any `window` frames.
            let mut first = 0;
            for (i, &at) in changes.iter().enumerate() {
                while at - changes[first] >= window {
                    first += 1;
                }
                let n = i + 1 - first;
                if n > worst.0 {
                    worst = (n, changes[first]);
                }
            }
        }
        FlashReport {
            max_per_second: (worst.0 / 2) as f64,
            worst_at: start + worst.1 as f64 / self.fps,
            frames: self.series.first().map_or(0, Vec::len),
        }
    }
}

/// The frames at which `series` completes a change of at least
/// [`FLASH_CHANGE`] from the extreme since the last change, alternating up
/// and down. A change whose darker end is too bright to see as a flash does
/// not count.
fn changes(series: &[f32]) -> Vec<usize> {
    let mut out = Vec::new();
    let Some(&first) = series.first() else {
        return out;
    };
    let (mut low, mut high) = (first, first);
    // +1 after a rise, -1 after a fall, 0 before the first change.
    let mut last = 0i8;
    for (i, &v) in series.iter().enumerate().skip(1) {
        low = low.min(v);
        high = high.max(v);
        let fell = last != -1 && high - v >= FLASH_CHANGE && v < FLASH_DARK_LIMIT;
        let rose = last != 1 && v - low >= FLASH_CHANGE && low < FLASH_DARK_LIMIT;
        if fell || rose {
            out.push(i);
            last = if fell { -1 } else { 1 };
            low = v;
            high = v;
        }
    }
    out
}

/// What a frame log says (the app writes one with `FF_DEMO_LOG=path`; see
/// `ff_app::demo::live`): one row per presented frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameLog {
    /// Frames logged while the show played.
    pub frames: u64,
    /// Seconds on the clock from the first frame of the show to the first
    /// finished one (the end card), or to the last frame.
    pub played: f64,
    /// Whether the show reached its end.
    pub finished: bool,
    /// The longest time between two presented frames while the show
    /// played, in milliseconds.
    pub max_gap_ms: f64,
    /// When that gap began, in seconds on the clock since the show started.
    pub max_gap_at: f64,
    /// The deepest magnification shown.
    pub max_mag: f64,
    /// The slowest stage render, in milliseconds.
    pub max_stage_ms: f64,
    /// Seconds the show waited at its start for the stage to warm up (its
    /// clock held, the screen black), and the frames shown meanwhile.
    pub warm_up: f64,
    /// Frames shown while the stage warmed up.
    pub warm_frames: u64,
    /// The longest gaps between frames while the show played, longest
    /// first: at most [`FrameLog::GAPS`].
    pub gaps: Vec<Gap>,
}

/// A gap between two presented frames, and what the frame that ended it
/// spent its time on (where the log says).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gap {
    /// Milliseconds between the two frames.
    pub ms: f64,
    /// When it began, in seconds on the clock since the show started.
    pub at: f64,
    /// Where it began in the show: seconds into it, and the step.
    pub show: Option<(f64, u64)>,
    /// The later frame's stage, in milliseconds.
    pub stage_ms: f64,
    /// The zoom ladder's share of that stage, in milliseconds.
    pub ladder_ms: Option<f64>,
    /// Compiling the next step's shaders' share, in milliseconds.
    pub warm_ms: Option<f64>,
    /// Whether the zoom ladder was holding the camera back.
    pub held: Option<bool>,
}

impl std::fmt::Display for Gap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:.0} ms at {:.1} s", self.ms, self.at)?;
        if let Some((show, step)) = self.show {
            write!(f, " (show {show:.1} s, step {step})")?;
        }
        write!(f, ": stage {:.1} ms", self.stage_ms)?;
        if let Some(ms) = self.ladder_ms {
            write!(f, ", ladder {ms:.1} ms")?;
        }
        if let Some(ms) = self.warm_ms {
            write!(f, ", next step's shaders {ms:.1} ms")?;
        }
        if self.held == Some(true) {
            write!(f, ", held by the ladder")?;
        }
        Ok(())
    }
}

impl FrameLog {
    /// Gaps kept in [`FrameLog::gaps`].
    pub const GAPS: usize = 8;

    /// Reads a frame log: `wall_s,show_s,step,mag,stage_ms,ladder_ms,
    /// warm_ms,held,state` (only `wall_s`, `mag`, `stage_ms` and `state`
    /// are required). Rows whose state is `warming` came before the show's
    /// clock started; they count towards the warm-up, not the show.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        let header = lines.next().ok_or("the frame log is empty")?;
        let columns: Vec<&str> = header.split(',').map(str::trim).collect();
        let find = |name: &str| columns.iter().position(|c| *c == name);
        let col = |name: &str| find(name).ok_or(format!("the frame log has no `{name}` column"));
        let (wall, mag, stage, state) =
            (col("wall_s")?, col("mag")?, col("stage_ms")?, col("state")?);
        let (show, step, ladder, warm, held) = (
            find("show_s"),
            find("step"),
            find("ladder_ms"),
            find("warm_ms"),
            find("held"),
        );
        let mut log = FrameLog::default();
        let mut warming_since: Option<f64> = None;
        let mut first: Option<f64> = None;
        let mut last: Option<(f64, Option<(f64, u64)>)> = None;
        for (n, line) in lines.enumerate() {
            let fields: Vec<&str> = line.split(',').map(str::trim).collect();
            if fields.len() < columns.len() {
                // A run cut short can leave half a line at the end.
                continue;
            }
            let num = |i: usize| {
                fields[i]
                    .parse::<f64>()
                    .map_err(|e| format!("line {}: `{}`: {e}", n + 2, fields[i]))
            };
            let optional = |i: Option<usize>| i.map(num).transpose();
            let t = num(wall)?;
            if log.finished {
                break;
            }
            if fields[state] == "warming" {
                let since = *warming_since.get_or_insert(t);
                log.warm_up = t - since;
                log.warm_frames += 1;
                continue;
            }
            let start = *first.get_or_insert_with(|| {
                // The warm-up lasted until the show's first frame.
                if let Some(since) = warming_since {
                    log.warm_up = t - since;
                }
                t
            });
            let place = match (optional(show)?, optional(step)?) {
                (Some(s), Some(i)) => Some((s, i as u64)),
                _ => None,
            };
            if let Some((prev, prev_place)) = last {
                let gap = Gap {
                    ms: (t - prev) * 1e3,
                    at: prev - start,
                    show: prev_place,
                    stage_ms: num(stage)?,
                    ladder_ms: optional(ladder)?,
                    warm_ms: optional(warm)?,
                    held: optional(held)?.map(|h| h != 0.0),
                };
                if gap.ms > log.max_gap_ms {
                    log.max_gap_ms = gap.ms;
                    log.max_gap_at = gap.at;
                }
                log.keep_gap(gap);
            }
            last = Some((t, place));
            log.frames += 1;
            log.max_mag = log.max_mag.max(num(mag)?);
            log.max_stage_ms = log.max_stage_ms.max(num(stage)?);
            log.played = t - start;
            log.finished = fields[state] == "finished";
        }
        if log.frames == 0 {
            return Err("the frame log has no frames of the show".into());
        }
        Ok(log)
    }

    /// Keeps `gap` if it is among the [`FrameLog::GAPS`] longest.
    fn keep_gap(&mut self, gap: Gap) {
        if self.gaps.len() == Self::GAPS && self.gaps.last().is_some_and(|g| g.ms >= gap.ms) {
            return;
        }
        let at = self.gaps.partition_point(|g| g.ms >= gap.ms);
        self.gaps.insert(at, gap);
        self.gaps.truncate(Self::GAPS);
    }

    /// What is wrong with this run of a show `expected` seconds long:
    /// nothing (empty) when it finished within `tolerance` seconds of that,
    /// no gap was over `max_gap_ms`, and it reached `min_mag`.
    pub fn verdict(
        &self,
        expected: f64,
        tolerance: f64,
        max_gap_ms: f64,
        min_mag: Option<f64>,
    ) -> Vec<String> {
        let mut out = Vec::new();
        if !self.finished {
            out.push(format!(
                "the show did not reach its end ({:.1} s logged)",
                self.played
            ));
        } else if (self.played - expected).abs() > tolerance {
            out.push(format!(
                "it played {:.1} s, not {expected:.1} ± {tolerance:.0} s",
                self.played
            ));
        }
        if self.max_gap_ms > max_gap_ms {
            let over = self.gaps.iter().filter(|g| g.ms > max_gap_ms).count();
            let more = if over == self.gaps.len() && over == Self::GAPS {
                " or more"
            } else {
                ""
            };
            out.push(format!(
                "{over}{more} gaps between frames over {max_gap_ms:.0} ms, the longest {}",
                self.gaps.first().map_or_else(
                    || format!("{:.0} ms at {:.1} s", self.max_gap_ms, self.max_gap_at),
                    ToString::to_string
                )
            ));
        }
        if let Some(m) = min_mag {
            if self.max_mag < m {
                out.push(format!(
                    "it reached 10^{:.1}, not 10^{:.1}",
                    self.max_mag.log10(),
                    m.log10()
                ));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(v: u8) -> Vec<u8> {
        [v, v, v, 255].repeat(16 * 16)
    }

    #[test]
    fn still_names_sort_by_time() {
        assert_eq!(
            still_name("showcase", 12.5, Some("Into the valley")),
            "showcase-012.50-into-the-valley.png"
        );
        assert_eq!(
            still_name("dir/my demo.ffdemo", 3.0, None),
            "my-demo-003.00.png"
        );
        assert_eq!(
            still_name("showcase", 102.0, Some("Two sets, one family")),
            "showcase-102.00-two-sets-one-family.png"
        );
    }

    #[test]
    fn a_steady_or_slow_change_is_no_flash() {
        let mut m = FlashMeter::new(30.0);
        for i in 0..90 {
            m.add_frame(&gray((i * 2) as u8), [16, 16]);
        }
        let r = m.report(0.0);
        assert_eq!(r.frames, 90);
        assert!(r.max_per_second <= 1.0, "{r:?}");
        assert!(r.passes());
    }

    #[test]
    fn strobing_fails_and_says_when() {
        let mut m = FlashMeter::new(30.0);
        // A second of calm, then black and white every three frames.
        for i in 0..60 {
            let v = if i < 30 || (i / 3) % 2 == 0 { 0 } else { 255 };
            m.add_frame(&gray(v), [16, 16]);
        }
        let r = m.report(10.0);
        assert!(!r.passes(), "{r:?}");
        assert!(r.max_per_second >= 4.0);
        assert!(r.worst_at >= 10.9, "{r:?}");
    }

    #[test]
    fn three_flashes_a_second_pass() {
        let mut m = FlashMeter::new(30.0);
        // Three dark-light-dark pulses a second, five frames each way.
        for i in 0..90 {
            let v = if (i % 10) < 5 { 20 } else { 200 };
            m.add_frame(&gray(v), [16, 16]);
        }
        let r = m.report(0.0);
        assert!(r.max_per_second <= 3.0, "{r:?}");
    }

    #[test]
    fn bright_changes_above_the_dark_limit_do_not_count() {
        let mut m = FlashMeter::new(30.0);
        for i in 0..60 {
            // Relative luminance between about 0.87 and 1.
            let v = if i % 2 == 0 { 240 } else { 255 };
            m.add_frame(&gray(v), [16, 16]);
        }
        assert_eq!(m.report(0.0).max_per_second, 0.0);
    }
    const LOG: &str = "wall_s,show_s,step,mag,stage_ms,ladder_ms,warm_ms,held,state\n\
        0.0000,0.0000,0,7.5e-1,300.00,2.00,40.00,0,warming\n\
        0.3650,0.0000,0,7.5e-1,4.00,0.10,0.00,0,warming\n\
        0.3810,0.0000,0,7.5e-1,4.00,0.10,0.00,0,warming\n\
        0.3970,0.0000,0,7.5e-1,12.00,0.10,0.00,0,playing\n\
        0.4140,0.0170,0,7.5e-1,3.00,0.10,0.00,0,playing\n\
        0.6140,0.2170,1,2.1e2,40.00,0.50,30.00,0,playing\n\
        0.6300,0.2330,2,3.0e40,5.00,0.20,0.00,1,playing\n\
        0.6470,0.2500,2,3.0e40,5.00,0.20,0.00,0,finished\n\
        0.6640,0.2500,2,3.0e40,5.00,0.20,0.00,0,finished\n\
        0.68";

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn a_frame_log_gives_length_gaps_and_depth() {
        let log = FrameLog::parse(LOG).unwrap();
        assert_eq!(
            log.frames, 5,
            "the show's frames, up to the first finished one"
        );
        assert!(log.finished);
        assert!(close(log.played, 0.25), "{}", log.played);
        assert!(close(log.max_gap_ms, 200.0), "{}", log.max_gap_ms);
        assert!(close(log.max_gap_at, 0.017), "{}", log.max_gap_at);
        assert_eq!(log.max_mag, 3.0e40);
        assert_eq!(log.max_stage_ms, 40.0, "the warm-up's frames do not count");
        assert!(log.verdict(0.25, 0.1, 250.0, Some(1e40)).is_empty());
        let bad = log.verdict(10.0, 1.0, 100.0, Some(1e50));
        assert_eq!(bad.len(), 3, "{bad:?}");
        assert!(
            bad[1].starts_with("1 gaps between frames over 100 ms, the longest 200 ms at 0.0 s"),
            "{}",
            bad[1]
        );
        // Cut short: not finished.
        let cut: String = LOG.lines().take(7).collect::<Vec<_>>().join("\n");
        let short = FrameLog::parse(&cut).unwrap();
        assert!(!short.finished);
        assert!(short.verdict(0.25, 1.0, 250.0, None)[0].contains("did not reach"));
        assert!(FrameLog::parse("").is_err());
        assert!(FrameLog::parse("wall_s,mag\n").is_err());
        let only_warming: String = LOG.lines().take(3).collect::<Vec<_>>().join("\n");
        assert!(
            FrameLog::parse(&only_warming).is_err(),
            "no frames of the show"
        );
    }

    #[test]
    fn the_warm_up_is_reported_apart_from_the_show() {
        let log = FrameLog::parse(LOG).unwrap();
        assert_eq!(log.warm_frames, 3);
        assert!(close(log.warm_up, 0.397), "{}", log.warm_up);
        // Its 365 ms gap is not the show's.
        assert!(log.max_gap_ms < 365.0);
    }

    #[test]
    fn the_longest_gaps_say_where_they_were_and_what_the_frame_did() {
        let log = FrameLog::parse(LOG).unwrap();
        assert_eq!(log.gaps.len(), 4, "one between each two frames of the show");
        let g = &log.gaps[0];
        assert!(close(g.ms, 200.0) && close(g.at, 0.017));
        assert_eq!(g.show, Some((0.017, 0)));
        assert_eq!(
            (g.stage_ms, g.ladder_ms, g.warm_ms),
            (40.0, Some(0.5), Some(30.0))
        );
        assert_eq!(g.held, Some(false));
        assert!(
            log.gaps.windows(2).all(|w| w[0].ms >= w[1].ms),
            "longest first"
        );
        assert_eq!(
            g.to_string(),
            "200 ms at 0.0 s (show 0.0 s, step 0): stage 40.0 ms, ladder 0.5 ms, \
             next step's shaders 30.0 ms"
        );
        let held: Vec<String> = log
            .gaps
            .iter()
            .filter(|g| g.held == Some(true))
            .map(ToString::to_string)
            .collect();
        assert_eq!(held.len(), 1);
        assert!(held[0].ends_with(", held by the ladder"), "{}", held[0]);

        // Many gaps: the longest few are kept, longest first.
        let mut text = String::from("wall_s,mag,stage_ms,state\n");
        let mut t = 0.0;
        for i in 0..40 {
            t += 0.010 + f64::from(i % 13) * 0.003;
            text.push_str(&format!("{t:.4},1.0,1.0,playing\n"));
        }
        let log = FrameLog::parse(&text).unwrap();
        assert_eq!(log.gaps.len(), FrameLog::GAPS);
        assert!(close(log.gaps[0].ms, 46.0), "{:?}", log.gaps[0]);
        assert!(log.gaps.windows(2).all(|w| w[0].ms >= w[1].ms));
        assert_eq!(log.gaps[0].show, None, "an older log has no show column");
        assert_eq!(log.gaps[0].ladder_ms, None);
        assert_eq!(log.warm_frames, 0);
    }
}
