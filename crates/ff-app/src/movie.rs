// SPDX-License-Identifier: GPL-3.0-or-later

//! The Export movie window: a zoom through a list of views, or a color
//! cycling loop, rendered frame by frame on a thread of its own and encoded
//! by the system's `ffmpeg` (or written as numbered PNG frames).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Instant;

use eframe::egui::{self, RichText};
use eframe::egui_wgpu::wgpu;
use ff_core::movie::{frame_count, frame_time, Keyframe, Shot, ZoomPath};
use ff_formats::video::{self, VideoFormat, VideoSettings, VideoWriter};

use crate::document::Document;
use crate::export::Renderer;
use crate::settings::Settings;

/// Largest frame: 4K UHD, which still renders in one piece.
pub const MAX_SIZE: [u32; 2] = [3840, 2160];

/// Size presets.
pub const PRESETS: [(&str, [u32; 2]); 4] = [
    ("720p", [1280, 720]),
    ("1080p", [1920, 1080]),
    ("4K", [3840, 2160]),
    ("Square 1080", [1080, 1080]),
];

/// Frame rates offered.
pub const RATES: [u32; 5] = [24, 25, 30, 50, 60];

/// What the movie shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MovieKind {
    /// A zoom through the listed views.
    #[default]
    Zoom,
    /// Color cycling at this view, looping seamlessly.
    CycleLoop,
}

/// The view `doc` shows, as a keyframe.
pub fn keyframe_of(doc: &Document) -> Keyframe {
    let mut d = doc.clone();
    d.sync_precise_center();
    Keyframe::new(d.precise_center, d.view.mag, d.frame_terms[1])
}

/// Everything a movie export needs apart from the GPU.
#[derive(Clone, Debug)]
pub struct MovieJob {
    /// The image: fractal, colors and the last view.
    pub doc: Document,
    /// Where each frame looks.
    pub path: ZoomPath,
    /// Number of frames.
    pub frames: u32,
    /// Frames per second.
    pub fps: u32,
    /// Color cycling, in palette entries per second.
    pub cycle_speed: f32,
    /// Frame size.
    pub size: [u32; 2],
}

impl MovieJob {
    /// A zoom through `keys`, `seconds` long.
    pub fn zoom(
        doc: &Document,
        keys: Vec<Keyframe>,
        seconds: f64,
        fps: u32,
        ease: f64,
        cycle_speed: f32,
        size: [u32; 2],
    ) -> Result<Self, String> {
        if keys.len() < 2 {
            return Err("a zoom needs at least two views".into());
        }
        Ok(Self {
            doc: doc.clone(),
            path: ZoomPath::new(keys, ease)?,
            frames: frame_count(seconds, fps),
            fps: fps.max(1),
            cycle_speed,
            size,
        })
    }

    /// Color cycling at `doc`'s view: `turns` whole turns of the palette,
    /// so the last frame leads back into the first.
    pub fn cycle_loop(doc: &Document, turns: u32, seconds: f64, fps: u32, size: [u32; 2]) -> Self {
        let frames = frame_count(seconds, fps);
        let fps = fps.max(1);
        let period = doc.colors.cycle_period(doc.palette.len());
        let video_seconds = f64::from(frames) / f64::from(fps);
        Self {
            doc: doc.clone(),
            path: ZoomPath::still(keyframe_of(doc)),
            frames,
            fps,
            cycle_speed: (f64::from(period) * f64::from(turns.max(1)) / video_seconds) as f32,
            size,
        }
    }

    /// Movie length in seconds.
    pub fn seconds(&self) -> f64 {
        f64::from(self.frames) / f64::from(self.fps)
    }

    /// Where frame `i` looks.
    pub fn shot(&self, i: u32) -> Shot {
        self.path.at(frame_time(i, self.frames))
    }

    /// The document for frame `i` looking at `shot`.
    pub fn frame_doc(&self, shot: &Shot, i: u32) -> Document {
        let mut d = self.doc.clone();
        d.view = shot.view();
        d.precise_center = shot.center.clone();
        d.frame_terms[1] = shot.rotation;
        let t = (f64::from(i) / f64::from(self.fps)) as f32;
        d.colors.cycle = self.doc.colors.cycle + self.cycle_speed * t;
        d
    }
}

/// Renders every frame of `job` and writes the movie to `out`.
/// `frames_done` counts finished frames; setting `cancel` stops early and
/// leaves no file behind.
#[allow(clippy::too_many_arguments)]
pub fn export_movie(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    job: &MovieJob,
    out: &Path,
    format: VideoFormat,
    settings: &VideoSettings,
    frames_done: &AtomicU32,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let [w, h] = job.size;
    if w > MAX_SIZE[0] || h > MAX_SIZE[1] {
        return Err(format!("movies stop at {}×{}", MAX_SIZE[0], MAX_SIZE[1]));
    }
    let mut writer = VideoWriter::create(out, format, settings)?;
    let mut renderer = Renderer::new(device, queue, &job.doc.palette);
    let rows = AtomicU32::new(0);
    let mut last: Option<Shot> = None;
    let mut rgba: Vec<u8> = Vec::with_capacity(w as usize * h as usize * 4);
    for i in 0..job.frames {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let shot = job.shot(i);
        let doc = job.frame_doc(&shot, i);
        rgba.clear();
        let mut collect = |pixels: &[[f32; 4]]| {
            rgba.extend(
                pixels
                    .iter()
                    .flat_map(|p| [p[0], p[1], p[2], 1.0].map(ff_color::to_u8)),
            );
            Ok(())
        };
        // A frame that looks where the last one did only needs new colors.
        let recolored = last.as_ref() == Some(&shot)
            && renderer.recolor(device, queue, &doc, job.size, &mut collect)?;
        if !recolored {
            renderer.render(
                device,
                queue,
                &doc,
                job.size,
                (&rows, cancel),
                u64::MAX,
                &mut collect,
            )?;
        }
        writer.write_frame(&rgba)?;
        last = Some(shot);
        frames_done.store(i + 1, Ordering::Relaxed);
    }
    writer.finish()
}

struct Job {
    frames_done: Arc<AtomicU32>,
    frames: u32,
    cancel: Arc<AtomicBool>,
    done: mpsc::Receiver<Result<PathBuf, String>>,
    started: Instant,
    seconds: f64,
}

/// A view in the zoom's list.
#[derive(Clone, Debug)]
struct Stop {
    key: Keyframe,
    label: String,
}

impl Stop {
    fn of(doc: &Document, name: &str) -> Self {
        let key = keyframe_of(doc);
        Self {
            label: format!("{name} · 10^{:.1}", key.mag.log10()),
            key,
        }
    }
}

/// The Export movie window.
#[derive(Default)]
pub struct MovieDialog {
    /// The window is open.
    pub open: bool,
    kind: MovieKind,
    stops: Vec<Stop>,
    seconds: f64,
    fps: u32,
    size: [u32; 2],
    format: VideoFormat,
    turns: u32,
    cycle: bool,
    cycle_speed: f32,
    ease: f64,
    ffmpeg: Option<PathBuf>,
    job: Option<Job>,
    message: Option<String>,
}

impl std::fmt::Debug for MovieDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MovieDialog")
            .field("open", &self.open)
            .field("kind", &self.kind)
            .field("stops", &self.stops.len())
            .finish_non_exhaustive()
    }
}

impl MovieDialog {
    /// Whether a job is running.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Opens the window. The zoom starts as the whole fractal to this view.
    pub fn show(&mut self, doc: &Document) {
        self.open = true;
        if self.fps == 0 {
            self.seconds = 20.0;
            self.fps = 30;
            self.size = [1920, 1080];
            self.turns = 1;
            self.cycle_speed = 30.0;
            self.ease = 0.1;
        }
        if self.stops.is_empty() {
            self.start_over(doc);
        }
        // Looked up each time, so installing ffmpeg needs no restart.
        self.ffmpeg = video::find_ffmpeg();
    }

    fn start_over(&mut self, doc: &Document) {
        let mut home = doc.clone();
        home.view = doc.home_view();
        home.frame_terms = crate::document::PLAIN_TERMS;
        self.stops = vec![Stop::of(&home, "Whole fractal"), Stop::of(doc, "This view")];
    }

    /// The window.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        doc: &Document,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
        settings: &mut Settings,
    ) {
        self.poll(ctx);
        if !self.open {
            return;
        }
        let mut open = self.open;
        let mut start = None;
        egui::Window::new("Export movie")
            .open(&mut open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.kind, MovieKind::Zoom, "Zoom");
                    ui.selectable_value(&mut self.kind, MovieKind::CycleLoop, "Color cycling loop");
                });
                ui.add_space(4.0);
                match self.kind {
                    MovieKind::Zoom => self.zoom_ui(ui, doc),
                    MovieKind::CycleLoop => {
                        ui.label("Cycles the colors of this view. The last frame leads back into the first, so the movie loops seamlessly.");
                        ui.horizontal(|ui| {
                            ui.label("Turns of the palette");
                            ui.add(egui::DragValue::new(&mut self.turns).range(1..=20));
                        });
                    }
                }
                ui.separator();
                self.output_ui(ui);
                ui.add_space(6.0);
                match &self.job {
                    Some(job) => {
                        let done = job.frames_done.load(Ordering::Relaxed);
                        let fraction = done as f32 / job.frames.max(1) as f32;
                        ui.add(egui::ProgressBar::new(fraction).show_percentage());
                        let elapsed = job.started.elapsed().as_secs_f64();
                        let left = if done > 0 {
                            format!(
                                ", about {:.0} s left",
                                elapsed / f64::from(done) * f64::from(job.frames - done)
                            )
                        } else {
                            String::new()
                        };
                        ui.label(format!("Frame {done} of {}{left}", job.frames));
                        if ui.button("Cancel").clicked() {
                            job.cancel.store(true, Ordering::Relaxed);
                        }
                    }
                    None => {
                        let ready = self.kind == MovieKind::CycleLoop || self.stops.len() >= 2;
                        let encodable = !self.format.needs_ffmpeg() || self.ffmpeg.is_some();
                        let enabled = render_state.is_some() && ready && encodable;
                        if ui.add_enabled(enabled, egui::Button::new("Export…")).clicked() {
                            start = self.pick_path(doc, settings);
                        }
                    }
                }
                if let Some(m) = &self.message {
                    ui.label(m);
                }
            });
        self.open = open;
        if let (Some(path), Some(rs)) = (start, render_state) {
            settings.last_image_dir = path.parent().map(Path::to_path_buf);
            let _ = settings.save();
            self.start(rs, doc, path);
        }
    }

    fn zoom_ui(&mut self, ui: &mut egui::Ui, doc: &Document) {
        ui.label("The zoom passes through these views in order:");
        let mut remove = None;
        for (i, stop) in self.stops.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("{}. {}", i + 1, stop.label));
                if ui
                    .small_button("✕")
                    .on_hover_text("Remove this view")
                    .clicked()
                {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.stops.remove(i);
        }
        ui.horizontal(|ui| {
            if ui
                .button("Add this view")
                .on_hover_text("Add the view in the window as the next stop")
                .clicked()
            {
                let n = self.stops.len() + 1;
                self.stops.push(Stop::of(doc, &format!("View {n}")));
            }
            if ui
                .button("Start over")
                .on_hover_text("From the whole fractal to the view in the window")
                .clicked()
            {
                self.start_over(doc);
            }
        });
        if self.stops.len() < 2 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "A zoom needs at least two views.",
            );
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.cycle, "Cycle colors while zooming");
            ui.add_enabled(
                self.cycle,
                egui::DragValue::new(&mut self.cycle_speed)
                    .range(-480.0..=480.0)
                    .suffix(" entries/s"),
            );
        });
        ui.horizontal(|ui| {
            ui.label("Smooth start and stop");
            let mut pct = self.ease * 100.0;
            if ui
                .add(egui::Slider::new(&mut pct, 0.0..=50.0).suffix("%"))
                .on_hover_text(
                    "Share of the movie spent speeding up at the start and slowing down at the end",
                )
                .changed()
            {
                self.ease = pct / 100.0;
            }
        });
    }

    fn output_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Length");
            ui.add(
                egui::DragValue::new(&mut self.seconds)
                    .range(1.0..=600.0)
                    .speed(0.5)
                    .suffix(" s"),
            );
            ui.label("at");
            egui::ComboBox::from_id_salt("movie-fps")
                .selected_text(format!("{} fps", self.fps))
                .show_ui(ui, |ui| {
                    for r in RATES {
                        ui.selectable_value(&mut self.fps, r, format!("{r} fps"));
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            for (name, size) in PRESETS {
                if ui.selectable_label(self.size == size, name).clicked() {
                    self.size = size;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Size");
            ui.add(
                egui::DragValue::new(&mut self.size[0])
                    .range(16..=MAX_SIZE[0])
                    .suffix(" px"),
            );
            ui.label("×");
            ui.add(
                egui::DragValue::new(&mut self.size[1])
                    .range(16..=MAX_SIZE[1])
                    .suffix(" px"),
            );
        });
        ui.horizontal(|ui| {
            ui.label("Format");
            egui::ComboBox::from_id_salt("movie-format")
                .selected_text(self.format.label())
                .show_ui(ui, |ui| {
                    for f in VideoFormat::ALL {
                        ui.selectable_value(&mut self.format, f, f.label());
                    }
                });
        });
        let frames = frame_count(self.seconds, self.fps);
        let mut note = format!("{frames} frames.");
        if self.format == VideoFormat::Gif && self.size[0] * self.size[1] > 640 * 480 {
            note.push_str(" GIFs this large get big; 640×360 keeps them easy to share.");
        }
        ui.label(RichText::new(note).weak().small());
        match (&self.ffmpeg, self.format.needs_ffmpeg()) {
            (None, true) => {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("ffmpeg was not found. {}", video::install_hint()),
                );
            }
            (Some(p), true) => {
                ui.label(
                    RichText::new(format!("Encoded by {}", p.display()))
                        .weak()
                        .small(),
                );
            }
            _ => {}
        }
    }

    fn pick_path(&self, doc: &Document, settings: &Settings) -> Option<PathBuf> {
        let name = doc.suggested_name();
        let mut dialog = rfd::FileDialog::new().set_title("Export the movie");
        if let Some(dir) = &settings.last_image_dir {
            dialog = dialog.set_directory(dir);
        }
        match self.format.extension() {
            Some(ext) => dialog
                .add_filter(self.format.label(), &[ext])
                .set_file_name(format!("{name}.{ext}"))
                .save_file(),
            // A folder of frames: the name given becomes a new folder.
            None => dialog.set_file_name(format!("{name}_frames")).save_file(),
        }
    }

    /// The movie for the current settings.
    fn job_for(&self, doc: &Document) -> Result<MovieJob, String> {
        let size = [
            self.size[0].clamp(16, MAX_SIZE[0]),
            self.size[1].clamp(16, MAX_SIZE[1]),
        ];
        match self.kind {
            MovieKind::Zoom => MovieJob::zoom(
                doc,
                self.stops.iter().map(|s| s.key.clone()).collect(),
                self.seconds,
                self.fps,
                self.ease,
                if self.cycle { self.cycle_speed } else { 0.0 },
                size,
            ),
            MovieKind::CycleLoop => Ok(MovieJob::cycle_loop(
                doc,
                self.turns,
                self.seconds,
                self.fps,
                size,
            )),
        }
    }

    fn start(&mut self, rs: &eframe::egui_wgpu::RenderState, doc: &Document, path: PathBuf) {
        let job = match self.job_for(doc) {
            Ok(j) => j,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let format = VideoFormat::from_path(&path).unwrap_or(self.format);
        let settings = VideoSettings {
            size: job.size,
            fps: job.fps,
            crf: 18,
            ffmpeg: self.ffmpeg.clone(),
        };
        let frames_done = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (device, queue) = (rs.device.clone(), rs.queue.clone());
        let (fd, c) = (Arc::clone(&frames_done), Arc::clone(&cancel));
        let (frames, seconds) = (job.frames, job.seconds());
        let spawned = std::thread::Builder::new()
            .name("movie".into())
            .spawn(move || {
                let r = export_movie(&device, &queue, &job, &path, format, &settings, &fd, &c);
                let _ = tx.send(r);
            });
        match spawned {
            Ok(_) => {
                self.message = None;
                self.job = Some(Job {
                    frames_done,
                    frames,
                    cancel,
                    done: rx,
                    started: Instant::now(),
                    seconds,
                });
            }
            Err(e) => self.message = Some(format!("Could not start the movie: {e}")),
        }
    }

    /// Collects a finished export.
    fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        match job.done.try_recv() {
            Ok(result) => {
                let secs = job.started.elapsed().as_secs_f64();
                self.message = Some(match result {
                    Ok(path) => {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        format!(
                            "Saved {name} ({} frames, {:.1} s) in {secs:.0} s.",
                            job.frames, job.seconds
                        )
                    }
                    Err(e) => format!("The movie stopped: {e}"),
                });
                self.job = None;
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100))
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.message = Some("The movie stopped unexpectedly".into());
                self.job = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_gpu::gpu;
    use ff_core::{Complex, View};

    fn frames_in(dir: &Path) -> Vec<image::RgbaImage> {
        let mut names: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        names.sort();
        names
            .iter()
            .map(|p| image::open(p).unwrap().to_rgba8())
            .collect()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ff-app-movie-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn settings(size: [u32; 2], fps: u32) -> VideoSettings {
        VideoSettings {
            size,
            fps,
            crf: 18,
            ffmpeg: None,
        }
    }

    #[test]
    fn a_zoom_runs_from_the_whole_fractal_to_this_view() {
        let Some(ctx) = gpu() else { return };
        let doc = Document {
            view: View {
                center: Complex::new(-0.7436439, 0.1318259),
                mag: 3e4,
            },
            ..Document::default()
        };
        let mut dialog = MovieDialog::default();
        dialog.show(&doc);
        assert_eq!(dialog.stops.len(), 2);
        dialog.seconds = 1.0;
        dialog.fps = 5;
        dialog.size = [64, 48];
        let job = dialog.job_for(&doc).unwrap();
        assert_eq!(job.frames, 5);
        let first = job.frame_doc(&job.shot(0), 0);
        assert_eq!(first.view, doc.home_view());
        let last = job.frame_doc(&job.shot(4), 4);
        assert_eq!(last.view, doc.view);
        let dir = scratch("zoom");
        let done = AtomicU32::new(0);
        let out = export_movie(
            &ctx.device,
            &ctx.queue,
            &job,
            &dir,
            VideoFormat::PngFrames,
            &settings([64, 48], 5),
            &done,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(done.load(Ordering::Relaxed), 5);
        let frames = frames_in(&out);
        assert_eq!(frames.len(), 5);
        assert!(frames.windows(2).all(|w| w[0] != w[1]), "every frame moves");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cycle_loop_iterates_once_and_comes_back_around() {
        let Some(ctx) = gpu() else { return };
        let doc = Document::default();
        let job = MovieJob::cycle_loop(&doc, 1, 1.0, 6, [48, 36]);
        assert_eq!(job.frames, 6);
        // One turn of the palette later the colors are where they began.
        let period = doc.colors.cycle_period(doc.palette.len());
        let end = job.frame_doc(&job.shot(6), 6);
        assert!((end.colors.cycle - doc.colors.cycle - period).abs() < 1e-3);
        let dir = scratch("loop");
        let out = export_movie(
            &ctx.device,
            &ctx.queue,
            &job,
            &dir,
            VideoFormat::PngFrames,
            &settings([48, 36], 6),
            &AtomicU32::new(0),
            &AtomicBool::new(false),
        )
        .unwrap();
        let frames = frames_in(&out);
        assert_eq!(frames.len(), 6);
        assert!(frames[0] != frames[3], "the colors move");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancelled_movie_stops() {
        let Some(ctx) = gpu() else { return };
        let doc = Document::default();
        let job = MovieJob::cycle_loop(&doc, 1, 1.0, 6, [48, 36]);
        let dir = scratch("cancel");
        let r = export_movie(
            &ctx.device,
            &ctx.queue,
            &job,
            &dir.join("movie"),
            VideoFormat::PngFrames,
            &settings([48, 36], 6),
            &AtomicU32::new(0),
            &AtomicBool::new(true),
        );
        assert_eq!(r.unwrap_err(), "cancelled");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zooms_need_two_views() {
        let doc = Document::default();
        let one = vec![keyframe_of(&doc)];
        assert!(MovieJob::zoom(&doc, one, 1.0, 30, 0.1, 0.0, [64, 48]).is_err());
    }
}
