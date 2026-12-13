// SPDX-License-Identifier: GPL-3.0-or-later

//! Movie files. MP4 and GIF are encoded by the system's `ffmpeg`, as the
//! spec asks (no codecs are bundled): frames go to its standard input as
//! raw RGBA. A folder of numbered PNG frames needs no `ffmpeg` at all.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::thread::JoinHandle;

/// Movie file formats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VideoFormat {
    /// H.264 video in an MP4 file.
    #[default]
    Mp4,
    /// An animated GIF that loops forever, with a palette made for it.
    Gif,
    /// A folder of numbered PNG files, one per frame.
    PngFrames,
}

impl VideoFormat {
    /// Every format, for menus.
    pub const ALL: [Self; 3] = [Self::Mp4, Self::Gif, Self::PngFrames];

    /// Name in menus.
    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4 (H.264)",
            Self::Gif => "GIF (loops)",
            Self::PngFrames => "PNG frames (a folder)",
        }
    }

    /// File extension (none for a folder of frames).
    pub fn extension(self) -> Option<&'static str> {
        match self {
            Self::Mp4 => Some("mp4"),
            Self::Gif => Some("gif"),
            Self::PngFrames => None,
        }
    }

    /// Whether writing this format runs `ffmpeg`.
    pub fn needs_ffmpeg(self) -> bool {
        self != Self::PngFrames
    }

    /// The format a path names: `.mp4`, `.m4v` or `.mov` is MP4, `.gif` is
    /// GIF, and a path without an extension is a folder of PNG frames.
    pub fn from_path(path: &Path) -> Result<Self, String> {
        match path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .as_deref()
        {
            Some("mp4" | "m4v" | "mov") => Ok(Self::Mp4),
            Some("gif") => Ok(Self::Gif),
            None => Ok(Self::PngFrames),
            Some(other) => Err(format!(
                "`.{other}` is not a movie format: use .mp4, .gif, or a folder name for PNG frames"
            )),
        }
    }
}

/// The name of the environment variable that can point at an `ffmpeg`
/// program.
pub const FFMPEG_VAR: &str = "FF_FFMPEG";

/// Folders `ffmpeg` is often installed in but that an app opened from the
/// Finder does not have on its `PATH`: Homebrew on Apple Silicon and on
/// Intel Macs, and MacPorts.
const EXTRA_DIRS: [&str; 3] = ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"];

fn program_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// Finds `ffmpeg`: the program named by `FF_FFMPEG`, else `ffmpeg` on the
/// `PATH`, else in the usual Homebrew and MacPorts folders.
pub fn find_ffmpeg() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(FFMPEG_VAR).map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let name = program_name("ffmpeg");
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(EXTRA_DIRS.iter().map(PathBuf::from))
        .map(|dir| dir.join(&name))
        .find(|p| p.is_file())
}

/// `ffprobe` from the same folder as `ffmpeg`, else from the `PATH`.
fn ffprobe_for(ffmpeg: &Path) -> PathBuf {
    let name = program_name("ffprobe");
    ffmpeg
        .parent()
        .map(|dir| dir.join(&name))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}

/// A short note on getting `ffmpeg`, for messages.
pub fn install_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "Install ffmpeg (for example `brew install ffmpeg`), or export PNG frames instead."
    } else if cfg!(windows) {
        "Install ffmpeg (for example `winget install ffmpeg`), or export PNG frames instead."
    } else {
        "Install ffmpeg with your package manager, or export PNG frames instead."
    }
}

/// How a movie file is written.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoSettings {
    /// Frame size in pixels.
    pub size: [u32; 2],
    /// Frames per second.
    pub fps: u32,
    /// MP4 quality as an x264 constant rate factor: 0 is lossless and 51
    /// the worst; 18 looks lossless to most eyes.
    pub crf: u32,
    /// The `ffmpeg` program (see [`find_ffmpeg`]); MP4 and GIF need it.
    pub ffmpeg: Option<PathBuf>,
}

/// Largest frame side: H.264 levels stop near 8K.
pub const MAX_SIDE: u32 = 8192;

/// The H.264 encoders tried, best first, and how to drive each one.
fn encoder_args(name: &str, settings: &VideoSettings) -> Vec<String> {
    let [w, h] = settings.size;
    // Fractal detail is busy: about 0.15 bits per pixel, at least 2 Mbit/s.
    let rate = (0.15 * f64::from(w) * f64::from(h) * f64::from(settings.fps)).max(2e6);
    let rate = format!("{}k", (rate / 1000.0).round());
    let args: Vec<&str> = match name {
        "libx264" => vec!["-preset", "medium", "-crf"],
        "h264_videotoolbox" | "libopenh264" => vec!["-b:v", &rate],
        _ => vec!["-q:v", "2"],
    };
    let mut out = vec!["-c:v".to_string(), name.to_string()];
    out.extend(args.iter().map(|s| s.to_string()));
    if name == "libx264" {
        out.push(settings.crf.min(51).to_string());
    }
    out.extend(["-pix_fmt", "yuv420p"].map(String::from));
    out
}

/// The best H.264 encoder this `ffmpeg` has, else MPEG-4 part 2, which
/// every build has.
fn pick_encoder(ffmpeg: &Path) -> String {
    let listed = Command::new(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let has = |name: &str| {
        listed
            .lines()
            .any(|l| l.split_whitespace().nth(1) == Some(name))
    };
    ["libx264", "h264_videotoolbox", "libopenh264"]
        .into_iter()
        .find(|n| has(n))
        .unwrap_or("mpeg4")
        .to_string()
}

enum Sink {
    Ffmpeg {
        child: Child,
        stdin: Option<ChildStdin>,
        log: Option<JoinHandle<String>>,
        /// The file being written; renamed to the movie's path when done.
        part: PathBuf,
    },
    Frames {
        dir: PathBuf,
    },
}

/// Writes frames to a movie file. Dropping it before [`Self::finish`]
/// stops `ffmpeg` and removes the unfinished file.
pub struct VideoWriter {
    sink: Option<Sink>,
    path: PathBuf,
    size: [u32; 2],
    frames: u64,
    encoder: Option<String>,
}

impl std::fmt::Debug for VideoWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoWriter")
            .field("path", &self.path)
            .field("size", &self.size)
            .field("frames", &self.frames)
            .field("encoder", &self.encoder)
            .finish_non_exhaustive()
    }
}

/// The last lines `ffmpeg` printed, for error messages.
fn tail(log: &str) -> String {
    let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
    let start = lines.len().saturating_sub(6);
    lines[start..].join("\n")
}

impl VideoWriter {
    /// Starts a movie at `path` in `format`.
    pub fn create(
        path: &Path,
        format: VideoFormat,
        settings: &VideoSettings,
    ) -> Result<Self, String> {
        let [w, h] = settings.size;
        if w < 2 || h < 2 || w > MAX_SIDE || h > MAX_SIDE {
            return Err(format!("{w}×{h} is outside 2 to {MAX_SIDE} pixels a side"));
        }
        if settings.fps == 0 || settings.fps > 240 {
            return Err(format!(
                "{} frames per second is outside 1 to 240",
                settings.fps
            ));
        }
        let mut writer = Self {
            sink: None,
            path: path.to_path_buf(),
            size: settings.size,
            frames: 0,
            encoder: None,
        };
        if format == VideoFormat::PngFrames {
            std::fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?;
            writer.sink = Some(Sink::Frames {
                dir: path.to_path_buf(),
            });
            return Ok(writer);
        }
        let ffmpeg = settings.ffmpeg.clone().ok_or_else(|| {
            format!(
                "{} needs ffmpeg, which was not found. {}",
                format.label(),
                install_hint()
            )
        })?;
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let mut args: Vec<String> = [
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-video_size",
        ]
        .map(String::from)
        .to_vec();
        args.push(format!("{w}x{h}"));
        args.push("-framerate".into());
        args.push(settings.fps.to_string());
        args.extend(["-i", "pipe:0"].map(String::from));
        match format {
            VideoFormat::Mp4 => {
                let encoder = pick_encoder(&ffmpeg);
                if w % 2 == 1 || h % 2 == 1 {
                    // 4:2:0 color needs even sizes: repeat the last row or column.
                    args.extend(["-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2"].map(String::from));
                }
                args.extend(encoder_args(&encoder, settings));
                args.extend(["-movflags", "+faststart", "-f", "mp4"].map(String::from));
                writer.encoder = Some(encoder);
            }
            VideoFormat::Gif => {
                args.extend(
                    [
                        "-vf",
                        "split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a",
                        "-loop",
                        "0",
                        "-f",
                        "gif",
                    ]
                    .map(String::from),
                );
                writer.encoder = Some("gif".into());
            }
            VideoFormat::PngFrames => unreachable!("handled above"),
        }
        args.push(part.to_string_lossy().into_owned());
        let mut child = Command::new(&ffmpeg)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not run {}: {e}", ffmpeg.display()))?;
        let stdin = child.stdin.take();
        // Read what ffmpeg prints as it goes, so a full pipe never stalls it.
        let log = child.stderr.take().map(|mut err| {
            std::thread::spawn(move || {
                let mut text = String::new();
                let _ = err.read_to_string(&mut text);
                text
            })
        });
        writer.sink = Some(Sink::Ffmpeg {
            child,
            stdin,
            log,
            part,
        });
        Ok(writer)
    }

    /// The encoder `ffmpeg` uses (`libx264`, `gif`...), if it runs.
    pub fn encoder(&self) -> Option<&str> {
        self.encoder.as_deref()
    }

    /// Frames written so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Adds a frame of 8-bit RGBA pixels, rows top to bottom.
    pub fn write_frame(&mut self, rgba: &[u8]) -> Result<(), String> {
        let [w, h] = self.size;
        if rgba.len() != w as usize * h as usize * 4 {
            return Err(format!("{} bytes is not a {w}×{h} RGBA frame", rgba.len()));
        }
        let index = self.frames + 1;
        match self.sink.as_mut() {
            Some(Sink::Frames { dir }) => {
                let bytes = crate::png_meta::encode_png(
                    w,
                    h,
                    rgba,
                    &[("Software", &crate::png_meta::software())],
                )?;
                let file = dir.join(format!("frame_{index:05}.png"));
                std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
            }
            Some(Sink::Ffmpeg { stdin, .. }) => {
                let pipe = stdin.as_mut().ok_or("ffmpeg's input is closed")?;
                if let Err(e) = pipe.write_all(rgba) {
                    let log = self.stop();
                    return Err(format!("ffmpeg stopped ({e}): {log}"));
                }
            }
            None => return Err("the movie is already finished".into()),
        }
        self.frames = index;
        Ok(())
    }

    /// Kills `ffmpeg`, removes the unfinished file and returns what it printed.
    fn stop(&mut self) -> String {
        match self.sink.take() {
            Some(Sink::Ffmpeg {
                mut child,
                stdin,
                log,
                part,
            }) => {
                drop(stdin);
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&part);
                tail(&log.and_then(|l| l.join().ok()).unwrap_or_default())
            }
            _ => String::new(),
        }
    }

    /// Finishes the file: waits for `ffmpeg` to write it out.
    pub fn finish(mut self) -> Result<PathBuf, String> {
        if self.frames == 0 {
            self.stop();
            return Err("no frames were written".into());
        }
        match self.sink.take() {
            Some(Sink::Frames { dir }) => Ok(dir),
            Some(Sink::Ffmpeg {
                mut child,
                stdin,
                log,
                part,
            }) => {
                drop(stdin);
                let status = child.wait().map_err(|e| format!("ffmpeg: {e}"))?;
                let log = log.and_then(|l| l.join().ok()).unwrap_or_default();
                if !status.success() {
                    let _ = std::fs::remove_file(&part);
                    return Err(format!("ffmpeg failed ({status}): {}", tail(&log)));
                }
                std::fs::rename(&part, &self.path)
                    .map_err(|e| format!("{}: {e}", self.path.display()))?;
                Ok(self.path.clone())
            }
            None => Err("the movie is already finished".into()),
        }
    }
}

impl Drop for VideoWriter {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What `ffprobe` says about a movie file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProbeInfo {
    /// Codec of the first video stream (`h264`, `gif`...).
    pub codec: String,
    /// Frame size.
    pub size: [u32; 2],
    /// Frames counted in the stream.
    pub frames: u64,
    /// Length in seconds.
    pub seconds: f64,
}

/// Reads a movie's codec, size, frame count and length with the `ffprobe`
/// that comes with `ffmpeg`.
pub fn probe(path: &Path, ffmpeg: &Path) -> Result<ProbeInfo, String> {
    let ffprobe = ffprobe_for(ffmpeg);
    let out = Command::new(&ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_packets",
            "-show_entries",
            "stream=codec_name,width,height,nb_read_packets:format=duration",
            "-of",
            "default=noprint_wrappers=1",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run {}: {e}", ffprobe.display()))?;
    if !out.status.success() {
        return Err(format!(
            "ffprobe failed: {}",
            tail(&String::from_utf8_lossy(&out.stderr))
        ));
    }
    let mut info = ProbeInfo::default();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "codec_name" => info.codec = value.to_string(),
            "width" => info.size[0] = value.parse().unwrap_or(0),
            "height" => info.size[1] = value.parse().unwrap_or(0),
            "nb_read_packets" => info.frames = value.parse().unwrap_or(0),
            "duration" => info.seconds = value.parse().unwrap_or(0.0),
            _ => {}
        }
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ffmpeg`, or `None` to skip (a failure when `FF_REQUIRE_FFMPEG=1`,
    /// as in CI).
    fn ffmpeg() -> Option<PathBuf> {
        let found = find_ffmpeg();
        if found.is_none() && std::env::var("FF_REQUIRE_FFMPEG").as_deref() == Ok("1") {
            panic!("FF_REQUIRE_FFMPEG=1 but ffmpeg was not found");
        }
        found
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ff-video-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A moving gradient, so frames differ.
    fn frame(size: [u32; 2], i: u32) -> Vec<u8> {
        let [w, h] = size;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                out.extend([
                    ((x * 255 / w + i * 8) % 256) as u8,
                    (y * 255 / h) as u8,
                    ((i * 16) % 256) as u8,
                    255,
                ]);
            }
        }
        out
    }

    fn settings(size: [u32; 2], ffmpeg: Option<PathBuf>) -> VideoSettings {
        VideoSettings {
            size,
            fps: 10,
            crf: 23,
            ffmpeg,
        }
    }

    #[test]
    fn formats_come_from_the_path() {
        let f = |p: &str| VideoFormat::from_path(Path::new(p));
        assert_eq!(f("zoom.mp4"), Ok(VideoFormat::Mp4));
        assert_eq!(f("zoom.MOV"), Ok(VideoFormat::Mp4));
        assert_eq!(f("loop.gif"), Ok(VideoFormat::Gif));
        assert_eq!(f("frames"), Ok(VideoFormat::PngFrames));
        assert!(f("zoom.avi").is_err());
        assert!(VideoFormat::Mp4.needs_ffmpeg() && !VideoFormat::PngFrames.needs_ffmpeg());
    }

    #[test]
    fn png_frames_need_no_ffmpeg() {
        let dir = scratch("png").join("frames");
        let size = [16, 8];
        let mut w =
            VideoWriter::create(&dir, VideoFormat::PngFrames, &settings(size, None)).unwrap();
        for i in 0..3 {
            w.write_frame(&frame(size, i)).unwrap();
        }
        assert!(w.write_frame(&[0; 7]).is_err(), "wrong size");
        assert_eq!(w.finish().unwrap(), dir);
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["frame_00001.png", "frame_00002.png", "frame_00003.png"]
        );
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn bad_settings_and_missing_ffmpeg_are_explained() {
        let dir = scratch("bad");
        let e = VideoWriter::create(
            &dir.join("a.mp4"),
            VideoFormat::Mp4,
            &settings([16, 8], None),
        )
        .unwrap_err();
        assert!(e.contains("ffmpeg") && e.contains("PNG frames"), "{e}");
        let e = VideoWriter::create(
            &dir.join("a.mp4"),
            VideoFormat::Mp4,
            &settings([1, 8], None),
        )
        .unwrap_err();
        assert!(e.contains("pixels"), "{e}");
        let mut s = settings([16, 8], None);
        s.fps = 0;
        assert!(VideoWriter::create(&dir.join("f"), VideoFormat::PngFrames, &s).is_err());
        let missing = settings([16, 8], Some(dir.join("no-such-ffmpeg")));
        let e = VideoWriter::create(&dir.join("a.gif"), VideoFormat::Gif, &missing).unwrap_err();
        assert!(e.contains("could not run"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mp4_and_gif_hold_every_frame() {
        let Some(ffmpeg) = ffmpeg() else {
            eprintln!("skipped: ffmpeg not found");
            return;
        };
        let dir = scratch("ffmpeg");
        // An odd size checks the padding for 4:2:0 color.
        let size = [65, 37];
        for (name, format, codec) in [
            ("t.mp4", VideoFormat::Mp4, None),
            ("t.gif", VideoFormat::Gif, Some("gif")),
        ] {
            let path = dir.join(name);
            let mut w =
                VideoWriter::create(&path, format, &settings(size, Some(ffmpeg.clone()))).unwrap();
            for i in 0..20 {
                w.write_frame(&frame(size, i)).unwrap();
            }
            let encoder = w.encoder().unwrap().to_string();
            assert_eq!(w.finish().unwrap(), path);
            assert!(!dir.join(format!("{name}.part")).exists());
            let info = probe(&path, &ffmpeg).unwrap();
            assert_eq!(info.frames, 20, "{name}: {info:?}");
            match codec {
                Some(c) => assert_eq!(info.codec, c),
                None => {
                    assert_eq!(info.size, [66, 38], "padded to even");
                    let want = if encoder == "mpeg4" { "mpeg4" } else { "h264" };
                    assert_eq!(info.codec, want, "{encoder}");
                    assert!((info.seconds - 2.0).abs() < 0.15, "{info:?}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dropped_writer_leaves_no_file() {
        let Some(ffmpeg) = ffmpeg() else {
            eprintln!("skipped: ffmpeg not found");
            return;
        };
        let dir = scratch("drop");
        let path = dir.join("cancelled.mp4");
        let size = [32, 32];
        let mut w =
            VideoWriter::create(&path, VideoFormat::Mp4, &settings(size, Some(ffmpeg))).unwrap();
        w.write_frame(&frame(size, 0)).unwrap();
        drop(w);
        assert!(!path.exists());
        assert!(!dir.join("cancelled.mp4.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
