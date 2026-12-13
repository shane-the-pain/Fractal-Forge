// SPDX-License-Identifier: GPL-3.0-or-later

//! "Save as movie…" for a Showcase (on its card in the Demo picker): the
//! whole show rendered frame by frame at full quality on a thread of its
//! own, through the same frame renderer as `ff-cli demo -o`, so the deep
//! dive goes all the way down with no zoom ladder. `ffmpeg` encodes an MP4
//! when it is installed; otherwise the frames are written as numbered PNGs.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Instant;

use eframe::egui::{self, RichText};
use eframe::egui_wgpu::{self, wgpu};
use ff_formats::demo::Loaded;
use ff_formats::video::{self, VideoFormat, VideoSettings, VideoWriter};

use super::frames::{FrameMaker, FrameOptions};
use super::Source;
use crate::settings::Settings;

/// Sizes offered.
const SIZES: [(&str, [u32; 2]); 4] = [
    ("720p", [1280, 720]),
    ("1080p", [1920, 1080]),
    ("1440p", [2560, 1440]),
    ("4K", [3840, 2160]),
];

/// Frame rates offered.
const RATES: [u32; 2] = [30, 60];

/// Renders `loaded` from start to end into `out`. `done` counts frames
/// written; setting `cancel` stops early (a partial MP4 is removed).
#[allow(clippy::too_many_arguments)]
pub fn save_movie(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    loaded: Loaded,
    options: FrameOptions,
    fps: u32,
    out: &Path,
    format: VideoFormat,
    settings: &VideoSettings,
    done: &AtomicU64,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let mut maker = FrameMaker::new(device, queue, loaded, options)?;
    let count = frame_count(maker.total(), fps);
    let mut writer = VideoWriter::create(out, format, settings)?;
    for i in 0..count {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let t = i as f64 / f64::from(fps.max(1));
        let rgba = maker.frame(device, queue, t)?;
        writer.write_frame(&rgba)?;
        done.store(i + 1, Ordering::Relaxed);
    }
    writer.finish()
}

/// Frames in `seconds` at `fps`.
pub fn frame_count(seconds: f64, fps: u32) -> u64 {
    (seconds * f64::from(fps.max(1))).round().max(1.0) as u64
}

/// A show of `seconds` as long as it plays, calmer or not.
fn clock_seconds(seconds: f64, calmer: bool) -> f64 {
    if calmer {
        seconds / super::timeline::CALM_SPEED
    } else {
        seconds
    }
}

struct Job {
    done: Arc<AtomicU64>,
    frames: u64,
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<PathBuf, String>>,
    started: Instant,
}

/// The Save as movie window for a Showcase.
pub struct ShowcaseMovie {
    /// The window is open.
    pub open: bool,
    source: Option<Source>,
    title: String,
    /// The show's length in seconds, at normal speed.
    seconds: f64,
    size: [u32; 2],
    fps: u32,
    notes: bool,
    format: VideoFormat,
    ffmpeg: Option<PathBuf>,
    job: Option<Job>,
    message: Option<String>,
}

impl Default for ShowcaseMovie {
    fn default() -> Self {
        Self {
            open: false,
            source: None,
            title: String::new(),
            seconds: 0.0,
            size: [1920, 1080],
            fps: 60,
            notes: false,
            format: VideoFormat::Mp4,
            ffmpeg: None,
            job: None,
            message: None,
        }
    }
}

impl std::fmt::Debug for ShowcaseMovie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShowcaseMovie")
            .field("open", &self.open)
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

impl ShowcaseMovie {
    /// Whether a movie is being made.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Opens the window for `source`, a show `seconds` long at normal
    /// speed.
    pub fn show(&mut self, source: Source, title: &str, seconds: f64) {
        if self.source.as_ref() != Some(&source) {
            self.message = None;
        }
        self.source = Some(source);
        self.title = title.to_string();
        self.seconds = seconds;
        self.open = true;
        // Looked up each time, so installing ffmpeg needs no restart.
        self.ffmpeg = video::find_ffmpeg();
        if self.ffmpeg.is_none() && self.format.needs_ffmpeg() {
            self.format = VideoFormat::PngFrames;
        }
    }

    /// The window. `calmer` is the Calmer demos setting, which the movie
    /// follows.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
        settings: &mut Settings,
        calmer: bool,
    ) {
        self.poll(ctx);
        if !self.open {
            return;
        }
        let mut open = self.open;
        let mut save = false;
        egui::Window::new("Save the showcase as a movie")
            .open(&mut open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                ui.label(format!(
                    "“{}”, rendered frame by frame at full quality. The deep dive goes all \
                     the way down, as deep as the demo says.",
                    self.title
                ));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Size");
                    for (name, size) in SIZES {
                        ui.selectable_value(&mut self.size, size, name);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Frame rate");
                    for r in RATES {
                        ui.selectable_value(&mut self.fps, r, format!("{r} fps"));
                    }
                });
                ui.checkbox(&mut self.notes, "Include notes panel")
                    .on_hover_text("The Notes panel beside the show, as in the app");
                ui.horizontal(|ui| {
                    ui.label("Format");
                    egui::ComboBox::from_id_salt("showcase-movie-format")
                        .selected_text(self.format.label())
                        .show_ui(ui, |ui| {
                            for f in [VideoFormat::Mp4, VideoFormat::PngFrames] {
                                ui.selectable_value(&mut self.format, f, f.label());
                            }
                        });
                });
                let seconds = clock_seconds(self.seconds, calmer);
                let frames = frame_count(seconds, self.fps);
                let mut note = format!(
                    "{} frames, {}:{:02}.",
                    frames,
                    seconds as u64 / 60,
                    seconds as u64 % 60
                );
                if calmer {
                    note.push_str(" Calmer demos is on: the movie plays at half speed.");
                }
                ui.label(RichText::new(note).weak().small());
                match (&self.ffmpeg, self.format.needs_ffmpeg()) {
                    (None, true) => {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            format!("ffmpeg was not found. {}", video::install_hint()),
                        );
                    }
                    (None, false) => {
                        ui.label(
                            RichText::new(format!(
                                "Without ffmpeg the frames are saved as PNGs. {}",
                                video::install_hint()
                            ))
                            .weak()
                            .small(),
                        );
                    }
                    _ => {}
                }
                ui.add_space(6.0);
                match &self.job {
                    Some(job) => {
                        let done = job.done.load(Ordering::Relaxed);
                        let fraction = done as f32 / job.frames.max(1) as f32;
                        ui.add(egui::ProgressBar::new(fraction).show_percentage());
                        let elapsed = job.started.elapsed().as_secs_f64();
                        let left = if done > 0 {
                            format!(
                                ", about {:.0} min left",
                                (elapsed / done as f64 * (job.frames - done) as f64 / 60.0).ceil()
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
                        let encodable = !self.format.needs_ffmpeg() || self.ffmpeg.is_some();
                        let enabled = render_state.is_some() && encodable && self.source.is_some();
                        if ui
                            .add_enabled(enabled, egui::Button::new("Save…"))
                            .clicked()
                        {
                            save = true;
                        }
                    }
                }
                if let Some(m) = &self.message {
                    ui.label(m);
                }
            });
        self.open = open;
        if !save {
            return;
        }
        let Some(rs) = render_state else { return };
        if let Some(path) = self.pick_path(settings) {
            settings.last_image_dir = path.parent().map(Path::to_path_buf);
            let _ = settings.save();
            self.start(rs, path, calmer);
        }
    }

    fn pick_path(&self, settings: &Settings) -> Option<PathBuf> {
        let name = match &self.source {
            Some(Source::Bundled(id)) => (*id).to_string(),
            Some(Source::File(p)) => p
                .file_stem()
                .map_or("demo".into(), |s| s.to_string_lossy().into_owned()),
            None => "demo".into(),
        };
        let mut dialog = rfd::FileDialog::new().set_title("Save the movie");
        if let Some(dir) = &settings.last_image_dir {
            dialog = dialog.set_directory(dir);
        }
        match self.format.extension() {
            Some(ext) => dialog
                .add_filter(self.format.label(), &[ext])
                .set_file_name(format!("{name}.{ext}"))
                .save_file(),
            None => dialog.set_file_name(format!("{name}_frames")).save_file(),
        }
    }

    fn start(&mut self, rs: &egui_wgpu::RenderState, path: PathBuf, calmer: bool) {
        let Some(source) = self.source.clone() else {
            return;
        };
        let loaded = match source.load() {
            Ok(l) => l,
            Err(errors) => {
                let first = errors.first().map(ToString::to_string).unwrap_or_default();
                self.message = Some(format!("The demo does not load: {first}"));
                return;
            }
        };
        let options = FrameOptions {
            size: self.size,
            quality: 1.0,
            frame_seconds: 1.0 / f64::from(self.fps),
            notes: self.notes,
            calmer,
        };
        let format = VideoFormat::from_path(&path).unwrap_or(self.format);
        let settings = VideoSettings {
            size: self.size,
            fps: self.fps,
            crf: 18,
            ffmpeg: self.ffmpeg.clone(),
        };
        let fps = self.fps;
        let frames = frame_count(clock_seconds(self.seconds, calmer), fps);
        let done = Arc::new(AtomicU64::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (device, queue) = (rs.device.clone(), rs.queue.clone());
        let (d, c) = (Arc::clone(&done), Arc::clone(&cancel));
        let spawned = std::thread::Builder::new()
            .name("showcase movie".into())
            .spawn(move || {
                let r = save_movie(
                    &device, &queue, loaded, options, fps, &path, format, &settings, &d, &c,
                );
                let _ = tx.send(r);
            });
        match spawned {
            Ok(_) => {
                self.message = None;
                self.job = Some(Job {
                    done,
                    frames,
                    cancel,
                    result: rx,
                    started: Instant::now(),
                });
            }
            Err(e) => self.message = Some(format!("Could not start the movie: {e}")),
        }
    }

    /// Collects a finished movie.
    fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        match job.result.try_recv() {
            Ok(result) => {
                let minutes = job.started.elapsed().as_secs_f64() / 60.0;
                self.message = Some(match result {
                    Ok(path) => {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        format!("Saved {name} in {minutes:.0} min.")
                    }
                    Err(e) => format!("The movie stopped: {e}"),
                });
                self.job = None;
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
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

    #[test]
    fn frame_counts_round_to_whole_frames() {
        assert_eq!(frame_count(190.0, 60), 11_400);
        assert_eq!(frame_count(23.0, 30), 690);
        assert_eq!(frame_count(0.0, 30), 1);
    }

    /// The sample demo saved as PNG frames: every frame written, and the
    /// first matches a frame rendered on its own.
    #[test]
    fn a_saved_movie_has_every_frame() {
        let Some(gpu) = gpu() else { return };
        let dir = std::env::temp_dir().join(format!("ff-showcase-movie-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let options = FrameOptions {
            size: [160, 90],
            quality: 1.0,
            frame_seconds: 1.0 / 2.0,
            notes: false,
            calmer: false,
        };
        let settings = VideoSettings {
            size: options.size,
            fps: 2,
            crf: 18,
            ffmpeg: None,
        };
        let loaded = ff_formats::demo::open("sample").unwrap();
        let done = AtomicU64::new(0);
        let out = save_movie(
            &gpu.device,
            &gpu.queue,
            loaded,
            options,
            2,
            &dir,
            VideoFormat::PngFrames,
            &settings,
            &done,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(done.load(Ordering::Relaxed), 46, "23 s at 2 fps");
        let mut frames: Vec<PathBuf> = std::fs::read_dir(&out)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        frames.sort();
        assert_eq!(frames.len(), 46);
        let first = image::open(&frames[10]).unwrap().to_rgba8();
        let mut maker = FrameMaker::new(
            &gpu.device,
            &gpu.queue,
            ff_formats::demo::open("sample").unwrap(),
            options,
        )
        .unwrap();
        let alone = maker.frame(&gpu.device, &gpu.queue, 5.0).unwrap();
        assert_eq!(first.as_raw(), &alone, "frame 10 is the show at 5 s");
        // Cancelled, nothing is left behind.
        let dir2 = dir.with_extension("cancelled");
        let r = save_movie(
            &gpu.device,
            &gpu.queue,
            ff_formats::demo::open("sample").unwrap(),
            options,
            2,
            &dir2,
            VideoFormat::PngFrames,
            &settings,
            &AtomicU64::new(0),
            &AtomicBool::new(true),
        );
        assert!(r.is_err());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }
}
