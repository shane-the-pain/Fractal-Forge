// SPDX-License-Identifier: GPL-3.0-or-later

//! `ff-cli bench-pan`: the app's own canvas renderer, dragged on a headless
//! GPU (docs/specs/smooth-navigation.md, M8): per-frame time while the view
//! pans, how long the canvas lacks part of the image, how much it computes,
//! and, after a zoom, how soon a preview of the new image shows.

use std::path::Path;

use ff_app::canvas::bench::{bench_first_image, bench_pan, render_state_for, FirstImage, PanBench};
use ff_app::canvas::Overscan;
use ff_app::document::Document;
use ff_core::bigfix::{frac_limbs_for_text, BigComplex};
use ff_render::{BackendChoice, GpuContext};

/// Where to pan.
#[derive(Debug, Default)]
pub struct PanView {
    /// A `.par` file and entry, if any.
    pub par: Option<(String, String)>,
    /// Fractint's `x/y/mag`, with any number of digits.
    pub center_mag: Option<String>,
    pub max_iter: Option<u32>,
}

/// The document for `view`.
pub fn document(view: &PanView) -> Result<Document, String> {
    let mut doc = Document::default();
    if let Some((file, entry)) = &view.par {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        let par = ff_formats::ParFile::parse(Some(file), &text);
        let found = par
            .find(entry)
            .ok_or_else(|| format!("{file} has no entry `{entry}`"))?;
        let dir = Path::new(file).parent().map(Path::to_path_buf);
        let resolved = ff_formats::resolve(&found.view(), &par.formulas, &mut |name| {
            let path = dir.clone().unwrap_or_default().join(name);
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(ff_formula::FrmFile::parse(Some(name), &text))
        })
        .map_err(|e| e.to_string())?;
        doc.apply_resolved(&resolved);
    }
    if let Some(text) = &view.center_mag {
        let (location, center_text) = ff_cli::parse_center_mag_text(text)?;
        doc.view = location.view();
        doc.sync_precise_center();
        if let Some([x, y]) = center_text {
            let limbs = doc
                .precise_center
                .frac_limbs()
                .max(frac_limbs_for_text(&x))
                .max(frac_limbs_for_text(&y));
            if let Some(c) = BigComplex::parse(&x, &y, limbs) {
                doc.view.center = c.to_complex();
                doc.precise_center = c;
            }
        }
    }
    if let Some(m) = view.max_iter {
        doc.params.max_iter = m;
        doc.base_max_iter = m;
        doc.auto_max_iter = false;
    }
    Ok(doc)
}

/// What `run` measured.
#[derive(Debug)]
pub struct Report {
    /// The drags (at least one), each from a new image of the same view.
    pub drags: Vec<PanBench>,
    /// New images from scratch with the margin, then without it (empty
    /// unless asked for).
    pub first: Vec<FirstImage>,
    pub title: String,
    pub adapter: String,
}

impl Report {
    /// The median over the drags of `f` (of an even number, the larger of
    /// the two in the middle). The limits apply to these medians, so that
    /// one drag caught in a stall of the GPU's does not decide them.
    pub fn median(&self, f: impl Fn(&PanBench) -> f64) -> f64 {
        let values: Vec<f64> = self.drags.iter().map(f).collect();
        percentile(&values, 0.5)
    }
}

/// A drag's 95th-percentile frame.
pub fn p95(drag: &PanBench) -> f64 {
    percentile(&drag.frame_ms, 0.95)
}

/// Runs the drag `drag_runs` times (at least once), each from a new image,
/// then, if `first_image_runs` is not 0, times new images with and without
/// the margin.
pub fn run(
    backend: BackendChoice,
    view: &PanView,
    size: [u32; 2],
    overscan: Overscan,
    frames: usize,
    drag_runs: usize,
    first_image_runs: usize,
) -> Result<Report, String> {
    let gpu = GpuContext::new_headless(backend).map_err(|e| e.to_string())?;
    let adapter = ff_render::adapter_summary(&gpu.adapter.get_info());
    let title = document(view)?.title();
    let rs = render_state_for(&gpu);
    let mut drags = Vec::new();
    for _ in 0..drag_runs.max(1) {
        let mut doc = document(view)?;
        drags.push(bench_pan(&rs, &mut doc, size, overscan, frames));
    }
    let first = if first_image_runs > 0 {
        let mut doc = document(view)?;
        let without = Overscan {
            margin: 0,
            ..overscan
        };
        bench_first_image(&rs, &mut doc, size, &[overscan, without], first_image_runs)
    } else {
        Vec::new()
    };
    Ok(Report {
        drags,
        first,
        title,
        adapter,
    })
}

/// How much longer, in percent, the visible image took with the margin than
/// without it: the median over the rounds, each round's two images timed
/// one after the other.
pub fn visible_slowdown(first: &[FirstImage]) -> Option<f64> {
    let [with, without] = first else {
        return None;
    };
    let ratios: Vec<f64> = with
        .visible_ms
        .iter()
        .zip(&without.visible_ms)
        .filter(|(_, b)| **b > 0.0)
        .map(|(a, b)| (a / b - 1.0) * 100.0)
        .collect();
    (!ratios.is_empty()).then(|| percentile(&ratios, 0.5))
}

/// The time limits `bench-pan` holds a run to; `None` holds it to nothing.
#[derive(Debug, Default)]
pub struct TimeLimits {
    /// The median frame, in milliseconds.
    pub median_ms: Option<f64>,
    /// The 95th-percentile frame, in milliseconds.
    pub p95_ms: Option<f64>,
    /// How long part of the image may be missing, in milliseconds.
    pub gap_ms: Option<f64>,
    /// How soon after the zoom its preview must show, in milliseconds.
    pub preview_ms: Option<f64>,
    /// How much longer, in percent, the visible image may take with the margin.
    pub visible_slowdown: Option<f64>,
}

/// The time limits `report` misses, a sentence each; the drags' limits
/// apply to the medians over the drags.
pub fn missed_limits(report: &Report, limits: &TimeLimits) -> Vec<String> {
    let of_drags = if report.drags.len() > 1 {
        format!(" (the median of {} drags)", report.drags.len())
    } else {
        String::new()
    };
    let mut missed = Vec::new();
    let median = report.median(|d| percentile(&d.frame_ms, 0.5));
    if let Some(limit) = limits.median_ms.filter(|l| median > *l) {
        missed.push(format!(
            "median frame {median:.2} ms{of_drags} exceeds the {limit} ms limit"
        ));
    }
    let p95_ms = report.median(p95);
    if let Some(limit) = limits.p95_ms.filter(|l| p95_ms > *l) {
        missed.push(format!(
            "95th-percentile frame {p95_ms:.2} ms{of_drags} exceeds the {limit} ms limit"
        ));
    }
    let gap = report.median(|d| d.longest_behind_ms);
    if let Some(limit) = limits.gap_ms.filter(|l| gap > *l) {
        missed.push(format!(
            "the canvas lacked part of the image for {gap:.0} ms{of_drags}, over the {limit} ms limit"
        ));
    }
    let preview = report.median(|d| d.preview_ms.unwrap_or(f64::INFINITY));
    if let Some(limit) = limits.preview_ms.filter(|l| preview > *l) {
        missed.push(format!(
            "the preview showed {preview:.0} ms after the zoom{of_drags}, over the {limit} ms limit"
        ));
    }
    let slowdown = visible_slowdown(&report.first);
    if let (Some(limit), Some(s)) = (limits.visible_slowdown, slowdown) {
        if s > limit {
            missed.push(format!(
                "the visible image took {s:.1}% longer with the margin, over the {limit}% limit"
            ));
        }
    }
    missed
}

/// The value below which `p` of `v` lie.
pub fn percentile(v: &[f64], p: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    if s.is_empty() {
        return 0.0;
    }
    let i = ((s.len() - 1) as f64 * p).round() as usize;
    s[i.min(s.len() - 1)]
}

/// Prints the result, and Markdown tables with `markdown`.
pub fn print(report: &Report, markdown: bool) {
    let (title, adapter) = (report.title.as_str(), report.adapter.as_str());
    let n = report.drags.len();
    if let Some(r) = report.drags.first() {
        println!(
            "pan: {}×{} {title} ({}), margin {} px, on {adapter}",
            r.size[0], r.size[1], r.precision, r.margin
        );
    }
    for (k, r) in report.drags.iter().enumerate() {
        if n > 1 {
            println!("drag {} of {n}:", k + 1);
        }
        print_drag(r);
    }
    if n > 1 {
        println!(
            "over the {n} drags: median frame {:.2} ms, median p95 {:.2} ms, median longest gap {:.0} ms",
            report.median(|d| percentile(&d.frame_ms, 0.5)),
            report.median(p95),
            report.median(|d| d.longest_behind_ms)
        );
    }
    if markdown {
        println!();
        println!("| Adapter | Fractal | Size | Margin | Drag | Frames | Median (ms) | p95 (ms) | Max (ms) | Moved | References | Frames missing pixels | Longest gap (ms) | Canvases computed | Preview after a zoom (ms) |");
        println!(
            "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"
        );
        for (k, r) in report.drags.iter().enumerate() {
            let canvas = u64::from(r.size[0]) * u64::from(r.size[1]);
            let max = r.frame_ms.iter().copied().fold(0.0, f64::max);
            let preview = r
                .preview_ms
                .map_or_else(|| "none".to_owned(), |ms| format!("{ms:.0}"));
            println!(
                "| {adapter} | {title} ({}) | {}×{} | {} | {} of {n} | {} | {:.2} | {:.2} | {max:.2} | {} | {} | {} | {:.0} | {:.2} | {preview} |",
                r.precision,
                r.size[0],
                r.size[1],
                r.margin,
                k + 1,
                r.frame_ms.len(),
                percentile(&r.frame_ms, 0.5),
                p95(r),
                r.shifts,
                r.references,
                r.frames_behind,
                r.longest_behind_ms,
                r.pixels_iterated as f64 / canvas.max(1) as f64
            );
        }
        if n > 1 {
            println!();
            println!(
                "Over the {n} drags: median frame {:.2} ms, median p95 {:.2} ms, median longest gap {:.0} ms",
                report.median(|d| percentile(&d.frame_ms, 0.5)),
                report.median(p95),
                report.median(|d| d.longest_behind_ms)
            );
        }
    }
    print_first(report, markdown);
}

/// Prints one drag.
fn print_drag(r: &PanBench) {
    let (median, p95) = (percentile(&r.frame_ms, 0.5), p95(r));
    let max = r.frame_ms.iter().copied().fold(0.0, f64::max);
    let canvas = u64::from(r.size[0]) * u64::from(r.size[1]);
    println!("first image with its margin: {:.0} ms", r.first_image_ms);
    println!(
        "{} drag frames: median {median:.2}  p95 {p95:.2}  max {max:.2} ms; {} moved the image, {} reference orbits",
        r.frame_ms.len(),
        r.shifts,
        r.references
    );
    println!(
        "frames with part of the image missing: {}; longest gap {:.0} ms; pixels computed {} ({:.2} canvases)",
        r.frames_behind,
        r.longest_behind_ms,
        r.pixels_iterated,
        r.pixels_iterated as f64 / canvas.max(1) as f64
    );
    println!("slowest frames: {}", slowest_frames(r, 5));
    if !r.idle_round_trip_ms.is_empty() {
        println!(
            "GPU round trip with no work, after each frame: median {:.2}  p95 {:.2}  max {:.2} ms",
            percentile(&r.idle_round_trip_ms, 0.5),
            percentile(&r.idle_round_trip_ms, 0.95),
            r.idle_round_trip_ms.iter().copied().fold(0.0, f64::max)
        );
    }
    match r.preview_ms {
        Some(ms) => println!(
            "zoom by 2: a preview showed after {ms:.0} ms ({} frames)",
            r.preview_frames
        ),
        None => println!(
            "zoom by 2: the image came in without a preview ({} frames)",
            r.preview_frames
        ),
    }
}

/// The `n` slowest drag frames: their number, time, the CPU's part and the
/// wait for the GPU, and the pixels they computed.
pub fn slowest_frames(r: &PanBench, n: usize) -> String {
    let mut order: Vec<usize> = (0..r.frame_ms.len()).collect();
    order.sort_by(|&a, &b| r.frame_ms[b].total_cmp(&r.frame_ms[a]));
    order
        .into_iter()
        .take(n)
        .map(|k| {
            let f = r.frames.get(k).copied().unwrap_or_default();
            format!(
                "#{k} {:.1} ms (CPU {:.1}, GPU wait {:.1}; {} px)",
                r.frame_ms[k], f.prepare_ms, f.wait_ms, f.pixels
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Prints the new-image timings, if any.
fn print_first(report: &Report, markdown: bool) {
    if report.first.is_empty() {
        return;
    }
    let runs = report.first[0].visible_ms.len();
    for f in &report.first {
        println!(
            "new image, margin {} px (median of {runs}): visible {:.1} ms, with its margin {:.1} ms",
            f.margin,
            percentile(&f.visible_ms, 0.5),
            percentile(&f.whole_ms, 0.5)
        );
    }
    let slowdown = visible_slowdown(&report.first);
    if let Some(s) = slowdown {
        println!("the visible image took {s:+.1}% with the margin (median of the rounds' ratios)");
    }
    if markdown {
        println!();
        println!("| Adapter | Fractal | Margin | Runs | Visible image, median (ms) | With its margin, median (ms) |");
        println!("| --- | --- | --- | --- | --- | --- |");
        for f in &report.first {
            println!(
                "| {} | {} | {} | {runs} | {:.1} | {:.1} |",
                report.adapter,
                report.title,
                f.margin,
                percentile(&f.visible_ms, 0.5),
                percentile(&f.whole_ms, 0.5)
            );
        }
        if let Some(s) = slowdown {
            println!();
            println!("Visible image with the margin: {s:+.1}% (median of the rounds' ratios)");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_app::canvas::bench::DragFrame;

    #[test]
    fn the_slowest_frames_come_first_with_their_parts() {
        let part = |prepare_ms, wait_ms, pixels| DragFrame {
            prepare_ms,
            wait_ms,
            pixels,
        };
        let pan = PanBench {
            frame_ms: vec![5.0, 30.0, 7.0],
            frames: vec![part(1.0, 4.0, 10), part(2.0, 28.0, 20), part(1.0, 6.0, 30)],
            ..PanBench::default()
        };
        assert_eq!(
            slowest_frames(&pan, 2),
            "#1 30.0 ms (CPU 2.0, GPU wait 28.0; 20 px), #2 7.0 ms (CPU 1.0, GPU wait 6.0; 30 px)"
        );
    }

    #[test]
    fn the_limits_take_the_median_over_the_drags() {
        // 20 frames each, so the p95 is the second slowest.
        let drag = |slow: f64, gap: f64| {
            let mut frame_ms = vec![5.0; 20];
            frame_ms[3] = slow;
            frame_ms[9] = slow;
            PanBench {
                frame_ms,
                longest_behind_ms: gap,
                ..PanBench::default()
            }
        };
        let report = |drags| Report {
            drags,
            first: Vec::new(),
            title: String::new(),
            adapter: String::new(),
        };
        // One drag caught in a stall does not decide the limits.
        let three = report(vec![drag(7.0, 0.0), drag(34.0, 300.0), drag(8.0, 10.0)]);
        assert_eq!(p95(&three.drags[1]), 34.0);
        assert_eq!(three.median(p95), 8.0);
        assert_eq!(three.median(|d| d.longest_behind_ms), 10.0);
        // Of two, the slower counts; one is its own median.
        let two = report(vec![drag(7.0, 0.0), drag(34.0, 300.0)]);
        assert_eq!(two.median(p95), 34.0);
        assert_eq!(report(vec![drag(9.0, 4.0)]).median(p95), 9.0);
    }

    #[test]
    fn missed_limits_are_named_one_by_one_on_the_medians() {
        let drag = |frame: f64, gap: f64, preview: f64| PanBench {
            frame_ms: vec![frame; 20],
            longest_behind_ms: gap,
            preview_ms: Some(preview),
            ..PanBench::default()
        };
        let report = Report {
            drags: vec![
                drag(5.0, 300.0, 90.0),
                drag(40.0, 900.0, 200.0),
                drag(6.0, 280.0, 95.0),
            ],
            first: Vec::new(),
            title: String::new(),
            adapter: String::new(),
        };
        // The medians: a 6 ms frame and p95, a 300 ms gap, a 95 ms preview.
        let held = TimeLimits {
            median_ms: Some(16.7),
            p95_ms: Some(33.4),
            gap_ms: Some(300.0),
            preview_ms: Some(100.0),
            visible_slowdown: Some(5.0),
        };
        assert_eq!(missed_limits(&report, &held), Vec::<String>::new());
        assert_eq!(
            missed_limits(&report, &TimeLimits::default()),
            Vec::<String>::new()
        );
        let tight = TimeLimits {
            median_ms: Some(5.5),
            gap_ms: Some(250.0),
            preview_ms: Some(90.0),
            ..TimeLimits::default()
        };
        assert_eq!(
            missed_limits(&report, &tight),
            [
                "median frame 6.00 ms (the median of 3 drags) exceeds the 5.5 ms limit",
                "the canvas lacked part of the image for 300 ms (the median of 3 drags), over the 250 ms limit",
                "the preview showed 95 ms after the zoom (the median of 3 drags), over the 90 ms limit",
            ]
        );
    }
}
