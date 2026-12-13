// SPDX-License-Identifier: GPL-3.0-or-later

//! Movies without a window: a zoom along keyframed locations, or a color
//! cycling loop, rendered frame by frame and handed to
//! [`ff_formats::video`] for encoding.

use std::path::{Path, PathBuf};
use std::time::Instant;

use ff_core::bigfix::{frac_limbs_for, frac_limbs_for_text, BigComplex};
use ff_core::movie::{frame_count, frame_time, Keyframe, Shot, ZoomPath};
use ff_core::Location;
use ff_formats::video::{VideoFormat, VideoSettings, VideoWriter};

use crate::{HeadlessRenderer, RenderRequest};

/// From this magnification frame centres are passed with all their digits
/// (an `f64` holds about 16).
const TEXT_CENTER_MAG: f64 = 1e8;

/// A keyframe at `location`, with the centre's digits from `center_text`
/// when it has more than an `f64` holds.
pub fn keyframe_of(location: &Location, center_text: Option<&[String; 2]>) -> Keyframe {
    let view = location.view();
    let (_, [rotation, _]) = location.mag_terms();
    let frac = frac_limbs_for(2.0 / view.mag / 8192.0);
    let center = center_text
        .and_then(|[x, y]| {
            let frac = frac.max(frac_limbs_for_text(x)).max(frac_limbs_for_text(y));
            BigComplex::parse(x, y, frac)
        })
        .unwrap_or_else(|| BigComplex::from_complex(view.center, frac));
    Keyframe::new(center, view.mag, rotation)
}

/// Where a zoom into `req`'s fractal starts by default: the whole of it,
/// as the GUI's home view frames it.
pub fn home_location(req: &RenderRequest) -> Location {
    if let Some(d) = &req.drawn {
        return ff_core::drawn::location_for(d.drawn.frame(d.params));
    }
    let corners = req
        .fractal
        .builtin
        .map_or(ff_formats::resolve::FORMULA_CORNERS, |t| t.corners);
    Location::Corners {
        corners,
        third: None,
    }
}

/// Every frame of a movie.
#[derive(Clone, Debug)]
pub struct MoviePlan {
    /// The image at the end of the path: size, fractal and colors. Its
    /// location is replaced frame by frame.
    pub base: RenderRequest,
    /// Where each frame looks.
    pub path: ZoomPath,
    /// Number of frames.
    pub frames: u32,
    /// Frames per second.
    pub fps: u32,
    /// Color cycling, in palette entries per second.
    pub cycle_speed: f32,
}

impl MoviePlan {
    /// A zoom from `start` through `via` to `base`'s location, `seconds`
    /// long, easing in and out over `ease` of it (see [`ZoomPath::new`]).
    pub fn zoom(
        base: RenderRequest,
        start: Keyframe,
        via: Vec<Keyframe>,
        seconds: f64,
        fps: u32,
        ease: f64,
    ) -> Result<Self, String> {
        let end = keyframe_of(&base.location, base.center_text.as_ref());
        let mut keys = vec![start];
        keys.extend(via);
        keys.push(end);
        Ok(Self {
            path: ZoomPath::new(keys, ease)?,
            frames: frame_count(seconds, fps),
            fps: fps.max(1),
            cycle_speed: 0.0,
            base,
        })
    }

    /// A color cycling loop at `base`'s location: `turns` whole turns of
    /// the palette in `seconds`, so the last frame leads back into the first.
    pub fn cycle_loop(base: RenderRequest, turns: u32, seconds: f64, fps: u32) -> Self {
        let frames = frame_count(seconds, fps);
        let fps = fps.max(1);
        let period = base.colors.cycle_period(base.palette.len());
        let video_seconds = f64::from(frames) / f64::from(fps);
        Self {
            path: ZoomPath::still(keyframe_of(&base.location, base.center_text.as_ref())),
            frames,
            fps,
            cycle_speed: (f64::from(period) * f64::from(turns.max(1)) / video_seconds) as f32,
            base,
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

    /// The image for frame `i` (`i == frames` gives the frame a loop
    /// returns to).
    pub fn frame(&self, i: u32) -> RenderRequest {
        self.request_for(&self.shot(i), i)
    }

    fn request_for(&self, shot: &Shot, i: u32) -> RenderRequest {
        let mut req = self.base.clone();
        let (xmag, skew) = match self.base.location {
            Location::CenterMag { xmag, skew, .. } => (xmag, skew),
            Location::Corners { .. } => (1.0, 0.0),
        };
        req.location = Location::CenterMag {
            center: shot.view().center,
            mag: shot.mag,
            xmag,
            rotation: shot.rotation,
            skew,
        };
        req.center_text = (shot.mag >= TEXT_CENTER_MAG).then(|| shot.center_text());
        let t = (f64::from(i) / f64::from(self.fps)) as f32;
        req.colors.cycle = self.base.colors.cycle + self.cycle_speed * t;
        req
    }
}

/// How a movie export went.
#[derive(Clone, Debug)]
pub struct MovieReport {
    /// The file or folder written.
    pub path: PathBuf,
    /// Frames written.
    pub frames: u32,
    /// Frames rendered with the iterate pass (the rest were only recolored).
    pub iterated: u32,
    /// Movie length in seconds.
    pub seconds: f64,
    /// Wall time of the whole export, in seconds.
    pub elapsed: f64,
    /// The encoder ffmpeg used, if it ran.
    pub encoder: Option<String>,
}

/// Renders every frame of `plan` and writes them to `path` as `format`.
/// `progress` hears about each finished frame (done, total).
pub fn export_movie(
    renderer: &mut HeadlessRenderer,
    plan: &MoviePlan,
    path: &Path,
    format: VideoFormat,
    settings: &VideoSettings,
    progress: &mut dyn FnMut(u32, u32),
) -> Result<MovieReport, String> {
    let started = Instant::now();
    if settings.size != [plan.base.width, plan.base.height] {
        return Err("the movie and its frames differ in size".into());
    }
    let mut writer = VideoWriter::create(path, format, settings)?;
    let encoder = writer.encoder().map(str::to_string);
    let mut last: Option<Shot> = None;
    let mut iterated = 0;
    for i in 0..plan.frames {
        let shot = plan.shot(i);
        // A frame that looks where the last one did only needs new colors.
        let recolor = last.as_ref() == Some(&shot);
        let req = plan.request_for(&shot, i);
        let img = renderer
            .render_frame(&req, recolor)
            .map_err(|e| format!("frame {}: {e}", i + 1))?;
        if !recolor {
            iterated += 1;
        }
        writer.write_frame(img.as_raw())?;
        last = Some(shot);
        progress(i + 1, plan.frames);
    }
    let path = writer.finish()?;
    Ok(MovieReport {
        path,
        frames: plan.frames,
        iterated,
        seconds: plan.seconds(),
        elapsed: started.elapsed().as_secs_f64(),
        encoder,
    })
}
