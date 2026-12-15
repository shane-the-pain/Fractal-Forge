// SPDX-License-Identifier: GPL-3.0-or-later

//! Demo files (`.ffdemo`): the built-in Tour and Showcase, and demos people
//! write or record themselves (`docs/specs/demos.md`).
//!
//! A demo is TOML: a `[demo]` header, then `[[step]]` tables in order. Its
//! scenes are ordinary `.par` entries in a scene library next to it (with
//! `frm:`, `lsys:` and `ifs:` blocks for its own definitions), so any view
//! the app can save can become a scene by copy and paste.
//!
//! [`parse`] reads and checks a demo: unknown fields, actions, anchors,
//! events, presets and targets are errors with file, line and column, like
//! `.frm` errors. Unknown fields in a demo of a *newer* `format` only warn.
//! [`SceneLibrary::check`] then makes sure every scene a demo names exists
//! and resolves. Everything here is pure data; the app plays demos and
//! `ff-cli demo` checks and renders them.
//!
//! The timeline helpers ([`Demo::step_at`], [`Track::number_at`],
//! [`Caption::alpha`] and friends) are shared by the app and the movie
//! renderer, so both show the same frame at the same time.

mod read;
pub mod text;
mod write;

use std::ops::Range;

use crate::par::{EmbeddedKind, ParFile};
use crate::resolve::{resolve, resolve_drawn, Resolved};

pub use text::{parse_text, plain as text_plain, Live, Piece};

/// The demo format version this build writes and fully understands.
pub const FORMAT: u32 = 1;

/// The file extension of demo files.
pub const EXTENSION: &str = "ffdemo";

/// Every command a demo may name (`{key:...}` chips, `action` events and
/// steps, `action:` anchors). The app checks that this list is its command
/// table exactly.
pub const ACTION_NAMES: &[&str] = &[
    "Open",
    "SavePar",
    "SaveImage",
    "Export",
    "ExportMovie",
    "Undo",
    "Redo",
    "ToolBox",
    "ToolClick",
    "ToolPan",
    "ToolProbe",
    "ZoomIn",
    "ZoomOut",
    "ZoomBoxIn",
    "ZoomBoxOut",
    "ResetView",
    "JuliaToggle",
    "JuliaPreview",
    "Orbits",
    "Crosshair",
    "Explain",
    "PartLabels",
    "ProbeBack",
    "ProbeForward",
    "ProbePlay",
    "ProbeJulia",
    "ProbeClear",
    "CyclePlay",
    "RenderQuality",
    "Precision",
    "Bookmark",
    "Search",
    "ChooseType",
    "Evolver",
    "TabParameters",
    "TabLocation",
    "TabColoring",
    "TabPalette",
    "Theme",
    "Settings",
    "Keyboard",
    "Glossary",
    "FieldGuide",
    "Demos",
    "RecordDemo",
    "MarkStep",
    "NewFormula",
    "FormulaEditor",
    "StepMode",
    "RulesPanel",
];

/// Inspector tabs a coach mark can point at (`tab:Palette`).
pub const TAB_NAMES: &[&str] = &["Parameters", "Location", "Coloring", "Palette"];

/// Panels a coach mark can point at (`panel:Library`).
pub const PANEL_NAMES: &[&str] = &[
    "Library",
    "Inspector",
    "Canvas",
    "History",
    "Bookmarks",
    "Explain",
];

/// Status-bar fields a coach mark can point at (`status:precision`).
pub const STATUS_NAMES: &[&str] = &["position", "mag", "iterations", "precision", "render"];

/// Inspector fields a coach mark can point at (`field:max_iter`).
pub const FIELD_NAMES: &[&str] = &["max_iter", "density", "palette", "cycling"];

/// Coloring modes a `look` can name (the color pass's mode keys).
pub const MODE_KEYS: &[&str] = &["classic", "smooth", "log", "distance", "angle"];

/// Palettes a `look` or a `palette` track can name: the built-in gradients,
/// and Fractint's own palette.
pub const PRESET_NAMES: &[&str] = &[
    "Forge",
    "Ice",
    "Ember",
    "Grayscale",
    "Spectrum",
    "Moss",
    "Fractint VGA",
];

/// Events a Tour step can wait for (see [`Condition`]).
pub const EVENT_NAMES: &[&str] = &[
    "next",
    "action",
    "zoomed",
    "panned",
    "zoom_box_applied",
    "julia_toggled",
    "type_changed",
    "palette_changed",
    "cycling",
    "param_changed",
    "history_used",
    "bookmarked",
];

/// Parameters a `param_changed` event or a `set` action can name.
pub const PARAM_NAMES: &[&str] = &[
    "max_iter", "p1", "p2", "p3", "p4", "p5", "fn1", "fn2", "fn3", "fn4", "bailout",
];

/// What kind of demo it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DemoKind {
    /// Interactive: each step waits for the user.
    #[default]
    Tour,
    /// Hands-free: each step lasts its `duration`.
    Showcase,
}

impl DemoKind {
    /// The key used in files.
    pub fn key(self) -> &'static str {
        match self {
            DemoKind::Tour => "tour",
            DemoKind::Showcase => "showcase",
        }
    }

    /// How the picker describes it.
    pub fn label(self) -> &'static str {
        match self {
            DemoKind::Tour => "Interactive",
            DemoKind::Showcase => "Hands-free",
        }
    }
}

/// A place in a demo file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DemoError {
    /// The file, when known.
    pub file: Option<String>,
    /// Line, from 1 (0 when the error is about the file as a whole).
    pub line: u32,
    /// Column, from 1.
    pub column: u32,
    /// What is wrong.
    pub message: String,
}

impl std::fmt::Display for DemoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let file = self.file.as_deref().unwrap_or("demo");
        if self.line == 0 {
            write!(f, "{file}: {}", self.message)
        } else {
            write!(f, "{file}:{}:{}: {}", self.line, self.column, self.message)
        }
    }
}

/// A name with the place it was written, so a later check can point at it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Named {
    /// The name.
    pub name: String,
    /// Byte range in the demo file.
    pub span: Range<usize>,
}

impl Named {
    /// A name written nowhere in particular (made by code, not read).
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            span: 0..0,
        }
    }
}

/// A demo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Demo {
    /// Short identifier (`tour`, `showcase`), used by `--demo` and settings.
    pub id: String,
    /// Title for the picker.
    pub title: String,
    /// Tour or Showcase.
    pub kind: DemoKind,
    /// One line for the picker.
    pub summary: String,
    /// Every random choice is derived from this.
    pub seed: u64,
    /// The scene library: a `.par` file relative to the demo.
    pub par: Option<String>,
    /// The format version the file was written for.
    pub format: u32,
    /// For tours, about how many minutes it takes (showcases add up their
    /// steps).
    pub minutes: Option<f64>,
    /// A content note for the picker card, such as "Contains moving,
    /// colorful imagery".
    pub warning: Option<String>,
    /// Steps, in order.
    pub steps: Vec<Step>,
}

/// One step of a demo. Every field but `name` is optional.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    /// Scene name, for the control bar and error messages.
    pub name: String,
    /// Where the step starts in the file.
    pub span: Range<usize>,
    /// Replace the document with this scene.
    pub load: Option<Named>,
    /// Fractal Forge coloring on top of the scene.
    pub look: Option<Look>,
    /// Seconds before the next step (showcases).
    pub duration: Option<f64>,
    /// Seconds over which the image appears: a formula sharpens from a
    /// quarter of full resolution, an L-system, IFS or attractor fills in
    /// point by point (showcases).
    pub reveal: Option<f64>,
    /// What the step waits for (tours).
    pub until: Option<Condition>,
    /// Coach-mark title.
    pub title: Option<String>,
    /// Coach-mark text (see [`text`]).
    pub text: Option<String>,
    /// What the coach mark points at; several mean "in turn".
    pub anchor: Vec<Named>,
    /// A pulsing ring on the canvas at this point of the plane.
    pub mark: Option<[f64; 2]>,
    /// What Show me does.
    pub show_me: Vec<ShowMe>,
    /// Buttons on the coach mark: commands (`Evolver`), other demos
    /// (`demo:showcase`), or `keep` and `back` to end the demo.
    pub buttons: Vec<Named>,
    /// Camera move over the step.
    pub camera: Option<Camera>,
    /// Values moved over the step.
    pub animate: Vec<Track>,
    /// Palette cycling from this step on.
    pub cycle: Option<Cycle>,
    /// Captions.
    pub captions: Vec<Caption>,
    /// Live overlays.
    pub readout: Vec<Readout>,
    /// A formula typed in and compiled.
    pub typewriter: Option<Typewriter>,
    /// Two scenes side by side.
    pub split: Option<Split>,
    /// An evolver grid.
    pub evolver: Option<EvolverStep>,
    /// How the step comes in.
    pub transition: Option<Transition>,
    /// Interface changes.
    pub ui: Option<UiStep>,
    /// Notes panel text (see [`text`]).
    pub notes: Option<String>,
}

/// Fractal Forge coloring on top of a scene.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// Coloring mode key (see [`MODE_KEYS`]).
    pub mode: Option<String>,
    /// Palette cycles per unit.
    pub density: Option<f32>,
    /// Palette offset in cycles.
    pub offset: Option<f32>,
    /// Inside color, sRGB from 0 to 1.
    pub inside_color: Option<[f32; 3]>,
    /// Darken pixels near the set.
    pub edge_shading: Option<bool>,
    /// A preset name (see [`PRESET_NAMES`]).
    pub palette: Option<String>,
    /// Max iterations.
    pub max_iter: Option<u32>,
    /// Raise max iterations with depth.
    pub auto_max_iter: Option<bool>,
}

impl Look {
    /// Whether the look changes nothing.
    pub fn is_empty(&self) -> bool {
        *self == Look::default()
    }
}

/// Waiting for the user (tours). Events come from what the app does, never
/// from raw keys, so a step is met whether the user clicks, types a modern
/// shortcut or a Fractint one.
#[derive(Clone, Debug, PartialEq)]
pub enum Condition {
    /// Only the Next button.
    Next,
    /// A command ran (menu, toolbar or key).
    Action(String),
    /// The magnification grew this many times since the step began
    /// (below 1: shrank).
    Zoomed(f64),
    /// The centre moved by this fraction of the view's width.
    Panned(f64),
    /// A zoom box was applied.
    ZoomBoxApplied,
    /// The Mandelbrot/Julia toggle ran; `Some(true)` waits for a Julia
    /// set, `Some(false)` for the Mandelbrot form.
    JuliaToggled(Option<bool>),
    /// The fractal type changed.
    TypeChanged,
    /// The palette changed.
    PaletteChanged,
    /// Color cycling started (`true`) or stopped.
    Cycling(bool),
    /// A parameter changed (see [`PARAM_NAMES`]).
    ParamChanged(String),
    /// Undo, Redo, or a click in History.
    HistoryUsed,
    /// A bookmark was made.
    Bookmarked,
    /// Every one of these.
    All(Vec<Condition>),
    /// Any one of these.
    Any(Vec<Condition>),
}

/// Something Show me does. They run in order, each taking its `seconds`.
#[derive(Clone, Debug, PartialEq)]
pub enum ShowMe {
    /// A camera move.
    Camera(Camera),
    /// Run a command; `at` is the point for the Julia toggle.
    Action {
        /// The command (see [`ACTION_NAMES`]).
        name: Named,
        /// A point of the plane, for commands that use the cursor.
        at: Option<[f64; 2]>,
    },
    /// Draw a zoom box (fractions of the canvas: left, top, right,
    /// bottom) and apply it.
    ZoomBox {
        /// The box.
        rect: [f64; 4],
        /// How long drawing it takes.
        seconds: f64,
    },
    /// Move a setting from one value to another.
    Set {
        /// What (see [`PARAM_NAMES`]).
        target: String,
        /// Start value (the current one if absent).
        from: Option<f64>,
        /// End value.
        to: f64,
        /// How long.
        seconds: f64,
    },
    /// Use a palette preset.
    Palette(String),
    /// Load a scene.
    Load(Named),
    /// Show the Julia preview for this point.
    PreviewAt([f64; 2]),
    /// Point at something without doing anything.
    Highlight(Named),
    /// Wait.
    Wait(f64),
}

impl ShowMe {
    /// How long it takes to play.
    pub fn seconds(&self) -> f64 {
        match self {
            ShowMe::Camera(c) => c.seconds.unwrap_or(2.0),
            ShowMe::ZoomBox { seconds, .. } | ShowMe::Set { seconds, .. } => *seconds,
            ShowMe::Wait(s) => *s,
            ShowMe::PreviewAt(_) | ShowMe::Highlight(_) => 1.0,
            ShowMe::Action { .. } | ShowMe::Palette(_) | ShowMe::Load(_) => 0.6,
        }
    }
}

/// A camera move.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Camera {
    /// Fly to this scene's location.
    pub to: Option<Named>,
    /// Zoom by this factor.
    pub zoom: Option<f64>,
    /// Zoom towards (or pan to) this point of the plane.
    pub at: Option<[f64; 2]>,
    /// Pan by this many view widths (x right, y up).
    pub pan: Option<[f64; 2]>,
    /// Fraction of the move spent speeding up and slowing down.
    pub ease: Option<f64>,
    /// Render the move ahead as a ladder of images (deep zooms).
    pub ladder: bool,
    /// How long the move takes (the step's duration if absent).
    pub seconds: Option<f64>,
}

/// What a track moves.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// `params.p1` to `params.p5` (complex).
    Param(usize),
    /// The Julia constant of a split scene's right side, along a path.
    JuliaC,
    /// `colors.density`.
    Density,
    /// `colors.offset`.
    Offset,
    /// Blend between palette presets.
    Palette,
    /// `fn1` to `fn4`, stepping through a list.
    Function(usize),
    /// An L-system's order (stepping, with crossfades).
    DrawnOrder,
    /// Max iterations.
    MaxIter,
}

impl Target {
    /// Every target name, for messages.
    pub const NAMES: &'static [&'static str] = &[
        "params.p1",
        "params.p2",
        "params.p3",
        "params.p4",
        "params.p5",
        "julia.c",
        "colors.density",
        "colors.offset",
        "palette",
        "fn1",
        "fn2",
        "fn3",
        "fn4",
        "drawn.order",
        "max_iter",
    ];

    /// Reads a target name.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "julia.c" => Target::JuliaC,
            "colors.density" => Target::Density,
            "colors.offset" => Target::Offset,
            "palette" => Target::Palette,
            "drawn.order" => Target::DrawnOrder,
            "max_iter" => Target::MaxIter,
            _ => {
                if let Some(n) = name.strip_prefix("params.p") {
                    let k: usize = n.parse().ok()?;
                    return k.checked_sub(1).filter(|&i| i < 5).map(Target::Param);
                }
                if let Some(n) = name.strip_prefix("fn") {
                    let k: usize = n.parse().ok()?;
                    return k.checked_sub(1).filter(|&i| i < 4).map(Target::Function);
                }
                return None;
            }
        })
    }

    /// The name as written.
    pub fn name(&self) -> String {
        match self {
            Target::Param(k) => format!("params.p{}", k + 1),
            Target::JuliaC => "julia.c".into(),
            Target::Density => "colors.density".into(),
            Target::Offset => "colors.offset".into(),
            Target::Palette => "palette".into(),
            Target::Function(k) => format!("fn{}", k + 1),
            Target::DrawnOrder => "drawn.order".into(),
            Target::MaxIter => "max_iter".into(),
        }
    }
}

/// How a track moves between `from` and `to`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Curve {
    /// At a steady pace.
    #[default]
    Linear,
    /// Speeding up, then slowing down.
    Ease,
    /// Back and forth, once per `period`.
    Sine,
}

impl Curve {
    /// Every curve name.
    pub const NAMES: &'static [&'static str] = &["linear", "ease", "sine"];

    /// Reads a curve name.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "linear" => Some(Curve::Linear),
            "ease" => Some(Curve::Ease),
            "sine" => Some(Curve::Sine),
            _ => None,
        }
    }

    /// The name as written.
    pub fn name(self) -> &'static str {
        match self {
            Curve::Linear => "linear",
            Curve::Ease => "ease",
            Curve::Sine => "sine",
        }
    }
}

/// A value a track moves through.
#[derive(Clone, Debug, PartialEq)]
pub enum TrackValue {
    /// A number.
    Number(f64),
    /// A point of the plane or a complex parameter.
    Pair([f64; 2]),
    /// Names (palettes, functions) to step through.
    Names(Vec<String>),
}

/// One value moved over a step.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// What moves.
    pub target: Target,
    /// Start value (the scene's own value if absent).
    pub from: Option<TrackValue>,
    /// End value, or the list to step through.
    pub to: Option<TrackValue>,
    /// A path of points (for `julia.c`).
    pub path: Vec<[f64; 2]>,
    /// The shape of the move.
    pub curve: Curve,
    /// Seconds per back-and-forth (sine) or per lap of the path.
    pub period: Option<f64>,
    /// Seconds per item when stepping through a list.
    pub every: Option<f64>,
    /// Seconds each change of a list item blends over.
    pub blend: Option<f64>,
    /// When the track starts, in seconds into the step.
    pub start: f64,
    /// When it ends (the step's end if absent).
    pub end: Option<f64>,
}

impl Track {
    /// Progress (0 to 1) of the track at `t` seconds into a step of
    /// `duration` seconds, shaped by the curve. Sine curves go 0 → 1 → 0
    /// once per period.
    pub fn progress(&self, t: f64, duration: f64) -> f64 {
        let end = self.end.unwrap_or(duration).max(self.start);
        let span = (end - self.start).max(1e-9);
        let local = (t - self.start).clamp(0.0, span);
        match self.curve {
            Curve::Linear => local / span,
            Curve::Ease => smoothstep(local / span),
            Curve::Sine => {
                let period = self.period.filter(|p| *p > 0.0).unwrap_or(span);
                0.5 - 0.5 * (std::f64::consts::TAU * local / period).cos()
            }
        }
    }

    /// A number track's value at `t`; `scene` is the scene's own value,
    /// used when `from` is absent.
    pub fn number_at(&self, t: f64, duration: f64, scene: f64) -> f64 {
        let from = match &self.from {
            Some(TrackValue::Number(v)) => *v,
            _ => scene,
        };
        let to = match &self.to {
            Some(TrackValue::Number(v)) => *v,
            _ => from,
        };
        from + (to - from) * self.progress(t, duration)
    }

    /// A point track's value at `t`: along `path` when there is one (a
    /// closed loop when its last point is its first), else from `from` to
    /// `to`.
    pub fn pair_at(&self, t: f64, duration: f64, scene: [f64; 2]) -> [f64; 2] {
        if self.path.len() >= 2 {
            let u = match self.period {
                Some(p) if p > 0.0 => ((t - self.start).max(0.0) / p).fract(),
                _ => self.progress(t, duration),
            };
            return along_path(&self.path, u);
        }
        let from = match &self.from {
            Some(TrackValue::Pair(v)) => *v,
            _ => scene,
        };
        let to = match &self.to {
            Some(TrackValue::Pair(v)) => *v,
            _ => from,
        };
        let u = self.progress(t, duration);
        [
            from[0] + (to[0] - from[0]) * u,
            from[1] + (to[1] - from[1]) * u,
        ]
    }

    /// A list track at `t`: the index of the current item, the next one,
    /// and how far (0 to 1) the blend into the next has gone. The list is
    /// `from` (when given, it comes first) followed by `to`.
    pub fn list_at(&self, t: f64) -> Option<(usize, usize, f64)> {
        let n = self.names().len();
        if n == 0 {
            return None;
        }
        let every = self.every.filter(|e| *e > 0.0).unwrap_or(1.0);
        let local = (t - self.start).max(0.0);
        let k = (local / every).floor();
        let i = (k as usize).min(n - 1);
        if i + 1 >= n {
            return Some((n - 1, n - 1, 0.0));
        }
        let blend = self.blend.unwrap_or(0.0).clamp(0.0, every);
        // Each change blends over the last `blend` seconds of its item.
        let into = local - k * every;
        let u = if blend > 0.0 {
            ((into - (every - blend)) / blend).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some((i, i + 1, smoothstep(u)))
    }

    /// Whether this is a number track that steps (one with `every`, such
    /// as an L-system's order going 1, 2, 3...) rather than gliding.
    pub fn steps(&self) -> bool {
        self.every.is_some() && !matches!(self.to, Some(TrackValue::Names(_)))
    }

    /// A stepping number track's value at `t` (see [`Track::steps`]): whole
    /// steps from `from` (the scene's `scene` if absent) to `to`, each held
    /// for `every` seconds and blending into the next over its last `blend`
    /// seconds. Returns the value shown, the next one, and how far (0 to 1)
    /// the blend into the next one has gone.
    pub fn steps_at(&self, t: f64, scene: f64) -> (f64, f64, f64) {
        let from = match &self.from {
            Some(TrackValue::Number(v)) => *v,
            _ => scene,
        };
        let to = match &self.to {
            Some(TrackValue::Number(v)) => *v,
            _ => from,
        };
        let span = (to - from).abs().round();
        let n = if span.is_finite() {
            span.min(1e6) as usize + 1
        } else {
            1
        };
        let dir = if to < from { -1.0 } else { 1.0 };
        let value = |i: usize| from + dir * i as f64;
        let every = self.every.filter(|e| *e > 0.0).unwrap_or(1.0);
        let local = (t - self.start).max(0.0);
        let k = (local / every).floor();
        let i = (k.min(1e9) as usize).min(n - 1);
        if i + 1 >= n {
            return (value(n - 1), value(n - 1), 0.0);
        }
        let blend = self.blend.unwrap_or(0.0).clamp(0.0, every);
        let into = local - k * every;
        let u = if blend > 0.0 {
            ((into - (every - blend)) / blend).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (value(i), value(i + 1), smoothstep(u))
    }

    /// The names a list track steps through.
    pub fn names(&self) -> Vec<String> {
        let mut out = Vec::new();
        for v in [&self.from, &self.to].into_iter().flatten() {
            if let TrackValue::Names(n) = v {
                out.extend(n.iter().cloned());
            }
        }
        out
    }
}

/// `3u² - 2u³`: zero slope at both ends.
pub fn smoothstep(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// The point `u` (0 to 1) of the way along a polyline, by length.
pub fn along_path(path: &[[f64; 2]], u: f64) -> [f64; 2] {
    let lens: Vec<f64> = path
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .collect();
    let total: f64 = lens.iter().sum();
    if total <= 0.0 || !total.is_finite() {
        return path[0];
    }
    let mut d = u.clamp(0.0, 1.0) * total;
    for (i, len) in lens.iter().enumerate() {
        if d <= *len || i + 1 == lens.len() {
            let f = if *len > 0.0 { (d / len).min(1.0) } else { 0.0 };
            let (a, b) = (path[i], path[i + 1]);
            return [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
        }
        d -= len;
    }
    path[path.len() - 1]
}

/// Palette cycling from a step on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cycle {
    /// Cycling runs.
    pub on: bool,
    /// Palette entries per second.
    pub speed: f32,
    /// +1 forward, -1 backward.
    pub direction: f32,
}

/// Fastest cycling a demo may ask for, in palette entries per second: with
/// 256-entry classic palettes this keeps bands from strobing (see
/// "Photosensitivity" in the spec). Calmer demos halve it.
pub const MAX_DEMO_CYCLE_SPEED: f32 = 48.0;

/// A caption.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Caption {
    /// The line (see [`text`]).
    pub text: String,
    /// An optional smaller second line.
    pub sub: Option<String>,
    /// Seconds into the step it appears.
    pub at: Option<f64>,
    /// Or: the magnification at which it appears.
    pub at_mag: Option<f64>,
    /// Seconds it stays (until the step ends if absent).
    pub hold: Option<f64>,
}

/// Seconds a caption takes to fade in and out.
pub const CAPTION_FADE: f64 = 0.6;

impl Caption {
    /// How visible (0 to 1) the caption is `since` seconds after it
    /// appeared, in a step with `left` seconds to go.
    pub fn alpha(&self, since: f64, left: f64) -> f64 {
        if since < 0.0 {
            return 0.0;
        }
        let fade_in = (since / CAPTION_FADE).min(1.0);
        let out_at = self.hold.map_or(f64::INFINITY, |h| h - since);
        let fade_out = (out_at.min(left) / CAPTION_FADE).clamp(0.0, 1.0);
        smoothstep(fade_in.min(fade_out))
    }
}

/// Live overlays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readout {
    /// Magnification as 10^n.
    Magnification,
    /// The arithmetic in use.
    Precision,
    /// Max iterations.
    Iterations,
    /// Iterate passes since the step began ("0 re-renders" while cycling).
    Rerenders,
}

impl Readout {
    /// Every readout name.
    pub const NAMES: &'static [&'static str] =
        &["magnification", "precision", "iterations", "rerenders"];

    /// Reads a name.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "magnification" => Some(Readout::Magnification),
            "precision" => Some(Readout::Precision),
            "iterations" => Some(Readout::Iterations),
            "rerenders" => Some(Readout::Rerenders),
            _ => None,
        }
    }

    /// The name as written.
    pub fn name(self) -> &'static str {
        match self {
            Readout::Magnification => "magnification",
            Readout::Precision => "precision",
            Readout::Iterations => "iterations",
            Readout::Rerenders => "rerenders",
        }
    }
}

/// A formula typed in and compiled live.
#[derive(Clone, Debug, PartialEq)]
pub struct Typewriter {
    /// An `frm:` entry of the scene library.
    pub formula: Named,
    /// Typing speed.
    pub chars_per_second: f64,
    /// Seconds into the step typing starts.
    pub start: f64,
}

impl Typewriter {
    /// Characters of `text` typed `t` seconds into the step.
    pub fn typed(&self, text: &str, t: f64) -> usize {
        let n = ((t - self.start).max(0.0) * self.chars_per_second).floor();
        (n as usize).min(text.chars().count())
    }

    /// Seconds into the step when typing ends.
    pub fn done_at(&self, text: &str) -> f64 {
        self.start + text.chars().count() as f64 / self.chars_per_second.max(1e-3)
    }
}

/// Two scenes side by side.
#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    /// Left scene.
    pub left: Named,
    /// Right scene.
    pub right: Named,
    /// Seconds before the step ends that the right side slides to full
    /// screen (none if absent).
    pub expand: Option<f64>,
}

/// An evolver grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EvolverStep {
    /// Cells per side (3 to 5).
    pub grid: u32,
    /// Generations bred.
    pub generations: u32,
    /// Seconds per generation.
    pub interval: f64,
    /// Mutation strength (0 to 1).
    pub strength: f64,
}

/// How a step comes in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    /// The kind.
    pub kind: TransitionKind,
    /// How long.
    pub seconds: f64,
}

/// Kinds of transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionKind {
    /// At once.
    Cut,
    /// The last image fades into the new one.
    Crossfade,
    /// From black.
    FadeFromBlack,
}

impl TransitionKind {
    /// Every name.
    pub const NAMES: &'static [&'static str] = &["cut", "crossfade", "fade-from-black"];

    /// Reads a name.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "cut" => Some(TransitionKind::Cut),
            "crossfade" => Some(TransitionKind::Crossfade),
            "fade-from-black" => Some(TransitionKind::FadeFromBlack),
            _ => None,
        }
    }

    /// The name as written.
    pub fn name(self) -> &'static str {
        match self {
            TransitionKind::Cut => "cut",
            TransitionKind::Crossfade => "crossfade",
            TransitionKind::FadeFromBlack => "fade-from-black",
        }
    }
}

/// Interface changes for a step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiStep {
    /// Show the panels (`Some(false)` collapses them).
    pub panels: Option<bool>,
    /// Show the status bar.
    pub status_bar: Option<bool>,
    /// Use the light theme.
    pub light_theme: Option<bool>,
}

/// The result of reading a demo file.
#[derive(Clone, Debug, Default)]
pub struct Parsed {
    /// The demo, when the file could be read at all.
    pub demo: Option<Demo>,
    /// Errors: the demo must not start.
    pub errors: Vec<DemoError>,
    /// Warnings (unknown fields of a newer format).
    pub warnings: Vec<DemoError>,
}

impl Parsed {
    /// The demo if there were no errors.
    pub fn ok(self) -> Result<Demo, Vec<DemoError>> {
        match (self.demo, self.errors.is_empty()) {
            (Some(d), true) => Ok(d),
            (_, _) if !self.errors.is_empty() => Err(self.errors),
            _ => Err(vec![DemoError {
                message: "not a demo".into(),
                ..DemoError::default()
            }]),
        }
    }
}

/// Reads and checks a demo file. `file` names it in messages.
pub fn parse(file: Option<&str>, text: &str) -> Parsed {
    read::read(file, text)
}

/// Line and column (from 1) of byte `offset` in `text`.
pub fn line_column(text: &str, offset: usize) -> (u32, u32) {
    let offset = offset.min(text.len());
    let mut start = offset;
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    let before = &text[..start];
    let line = before.matches('\n').count() as u32 + 1;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let column = text[line_start..start].chars().count() as u32 + 1;
    (line, column)
}

impl Demo {
    /// Length in seconds of a showcase (the sum of its durations).
    pub fn seconds(&self) -> f64 {
        self.steps.iter().filter_map(|s| s.duration).sum()
    }

    /// The step playing `t` seconds into a showcase, and the time into it.
    /// Past the end: the last step, at its end.
    pub fn step_at(&self, t: f64) -> (usize, f64) {
        let mut start = 0.0;
        for (i, s) in self.steps.iter().enumerate() {
            let d = s.duration.unwrap_or(0.0);
            if t < start + d {
                return (i, (t - start).max(0.0));
            }
            start += d;
        }
        let last = self.steps.len().saturating_sub(1);
        (
            last,
            self.steps.get(last).and_then(|s| s.duration).unwrap_or(0.0),
        )
    }

    /// When step `i` starts, in seconds into a showcase.
    pub fn step_start(&self, i: usize) -> f64 {
        self.steps[..i.min(self.steps.len())]
            .iter()
            .filter_map(|s| s.duration)
            .sum()
    }

    /// How long the demo takes, for the picker: "3:10" for a showcase,
    /// "8 min" for a tour.
    pub fn length_label(&self) -> String {
        match self.kind {
            DemoKind::Showcase => {
                let s = self.seconds().round() as u64;
                format!("{}:{:02}", s / 60, s % 60)
            }
            DemoKind::Tour => match self.minutes {
                Some(m) => format!("{} min", m.round()),
                None => format!("{} steps", self.steps.len()),
            },
        }
    }

    /// The seed for random choices in step `i` (evolver picks, random
    /// palettes), derived from the demo's seed.
    pub fn step_seed(&self, i: usize) -> u64 {
        let mut z = self
            .seed
            .wrapping_add((i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Every piece of text in the demo, with the step it belongs to, for
    /// checks (key chips, live values).
    pub fn texts(&self) -> Vec<(usize, &str)> {
        let mut out = Vec::new();
        for (i, s) in self.steps.iter().enumerate() {
            for t in [&s.title, &s.text, &s.notes].into_iter().flatten() {
                out.push((i, t.as_str()));
            }
            for c in &s.captions {
                out.push((i, c.text.as_str()));
                if let Some(sub) = &c.sub {
                    out.push((i, sub.as_str()));
                }
            }
        }
        out
    }

    /// The scene names the demo uses, with where it names them.
    pub fn scene_refs(&self) -> Vec<&Named> {
        let mut out = Vec::new();
        for s in &self.steps {
            out.extend(&s.load);
            out.extend(s.camera.as_ref().and_then(|c| c.to.as_ref()));
            if let Some(split) = &s.split {
                out.push(&split.left);
                out.push(&split.right);
            }
            for m in &s.show_me {
                match m {
                    ShowMe::Load(n) => out.push(n),
                    ShowMe::Camera(c) => out.extend(c.to.as_ref()),
                    _ => {}
                }
            }
        }
        out
    }

    /// Writes the demo as TOML (see `write.rs`), as the recorder and the
    /// step editor save it.
    pub fn to_toml(&self) -> String {
        write::demo_text(self)
    }
}

/// A demo's scenes: the `.par` entries (and embedded definitions) its
/// steps load. Scenes resolve without any file outside the library, so a
/// demo plays the same anywhere.
#[derive(Clone, Debug)]
pub struct SceneLibrary {
    /// The parsed library.
    pub par: ParFile,
}

impl Default for SceneLibrary {
    /// An empty library.
    fn default() -> Self {
        Self::parse(None, "")
    }
}

impl SceneLibrary {
    /// Reads a scene library.
    pub fn parse(file: Option<&str>, text: &str) -> Self {
        Self {
            par: ParFile::parse(file, text),
        }
    }

    /// Whether the library has an entry `name`.
    pub fn has(&self, name: &str) -> bool {
        self.par.find(name).is_some()
    }

    /// The definition text of an `frm:` formula, for the typewriter.
    pub fn formula_text(&self, name: &str) -> Option<String> {
        self.par
            .embedded
            .iter()
            .find(|e| e.kind == EmbeddedKind::Formula && e.name.eq_ignore_ascii_case(name))
            .map(|e| e.text.clone())
    }

    /// Resolves scene `name`.
    pub fn resolve(&self, name: &str) -> Result<Resolved, String> {
        let entry = self
            .par
            .find(name)
            .ok_or_else(|| format!("the scene library has no entry `{name}`"))?;
        let view = entry.view();
        let outside = |n: &str| format!("`{n}` must be defined inside the scene library");
        let resolved = match resolve_drawn(&view, &self.par.embedded, &mut |n| Err(outside(n))) {
            Some(r) => r,
            None => resolve(&view, &self.par.formulas, &mut |n| Err(outside(n))),
        };
        resolved.map_err(|e| format!("scene `{name}`: {e}"))
    }

    /// Checks that every scene `demo` names exists and resolves, and that
    /// typewriter formulas are defined. `text` is the demo file, for line
    /// numbers.
    pub fn check(&self, demo: &Demo, file: Option<&str>, text: &str) -> Vec<DemoError> {
        let at = |span: &Range<usize>, message: String| {
            let (line, column) = if span.is_empty() && span.start == 0 {
                (0, 0)
            } else {
                line_column(text, span.start)
            };
            DemoError {
                file: file.map(str::to_string),
                line,
                column,
                message,
            }
        };
        let mut errors = Vec::new();
        let mut checked: Vec<String> = Vec::new();
        for r in demo.scene_refs() {
            let key = r.name.to_ascii_lowercase();
            if checked.contains(&key) && self.has(&r.name) {
                continue;
            }
            checked.push(key);
            if let Err(e) = self.resolve(&r.name) {
                errors.push(at(&r.span, e));
            }
        }
        for s in &demo.steps {
            if let Some(t) = &s.typewriter {
                if self.formula_text(&t.formula.name).is_none() {
                    errors.push(at(
                        &t.formula.span,
                        format!(
                            "the scene library has no `frm:{}` definition",
                            t.formula.name
                        ),
                    ));
                }
            }
        }
        errors
    }
}

/// A bundled demo: its file name and text, and its scene library's.
#[derive(Clone, Copy, Debug)]
pub struct Bundled {
    /// The demo's id.
    pub id: &'static str,
    /// Its file name.
    pub file: &'static str,
    /// The demo file.
    pub text: &'static str,
    /// The scene library's file name.
    pub par_file: &'static str,
    /// The scene library.
    pub par_text: &'static str,
}

/// The demos that come with Fractal Forge, in picker order.
pub const BUNDLED: &[Bundled] = &[
    Bundled {
        id: "tour",
        file: "tour.ffdemo",
        text: include_str!("../../demos/tour.ffdemo"),
        par_file: "tour.par",
        par_text: include_str!("../../demos/tour.par"),
    },
    Bundled {
        id: "showcase",
        file: "showcase.ffdemo",
        text: include_str!("../../demos/showcase.ffdemo"),
        par_file: "showcase.par",
        par_text: include_str!("../../demos/showcase.par"),
    },
    Bundled {
        id: "sample",
        file: "sample.ffdemo",
        text: include_str!("../../demos/sample.ffdemo"),
        par_file: "sample.par",
        par_text: include_str!("../../demos/sample.par"),
    },
];

/// The bundled demo `id`.
pub fn bundled(id: &str) -> Option<&'static Bundled> {
    BUNDLED.iter().find(|b| b.id.eq_ignore_ascii_case(id))
}

/// Reads a demo and its scene library and checks both: the demo and its
/// scenes, or every error found.
pub fn load(
    file: Option<&str>,
    text: &str,
    par_file: Option<&str>,
    par_text: Option<&str>,
) -> Result<(Demo, SceneLibrary, Vec<DemoError>), Vec<DemoError>> {
    let parsed = parse(file, text);
    let warnings = parsed.warnings.clone();
    let demo = parsed.ok()?;
    let library = match par_text {
        Some(t) => SceneLibrary::parse(par_file, t),
        None if demo.par.is_some() => {
            return Err(vec![DemoError {
                file: file.map(str::to_string),
                line: 0,
                column: 0,
                message: format!(
                    "scene library `{}` not found next to the demo",
                    demo.par.as_deref().unwrap_or_default()
                ),
            }])
        }
        None => SceneLibrary::default(),
    };
    let errors = library.check(&demo, file, text);
    if errors.is_empty() {
        Ok((demo, library, warnings))
    } else {
        Err(errors)
    }
}

/// A demo with its scene library, ready to play.
pub type Loaded = (Demo, SceneLibrary, Vec<DemoError>);

/// Reads the demo file at `path` and the scene library it names (in the
/// same folder), and checks both. Errors name the file.
pub fn load_path(path: &std::path::Path) -> Result<Loaded, Vec<DemoError>> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let whole = |message: String| {
        vec![DemoError {
            file: name.clone(),
            line: 0,
            column: 0,
            message,
        }]
    };
    let text = crate::disk::read_text(path).map_err(|e| whole(e.to_string()))?;
    let parsed = parse(name.as_deref(), &text);
    let par_name = parsed.demo.as_ref().and_then(|d| d.par.clone());
    let par_text = match &par_name {
        Some(p) => {
            // Only a file beside the demo: a demo cannot reach elsewhere.
            let bare = p.rsplit(['/', '\\']).next().unwrap_or(p);
            let par_path = path.with_file_name(bare);
            Some(
                crate::disk::read_text(&par_path)
                    .map_err(|e| whole(format!("scene library `{bare}`: {e}")))?,
            )
        }
        None => None,
    };
    load(
        name.as_deref(),
        &text,
        par_name.as_deref(),
        par_text.as_deref(),
    )
}

/// A bundled demo by id, or a demo file.
pub fn open(id_or_path: &str) -> Result<Loaded, Vec<DemoError>> {
    match bundled(id_or_path) {
        Some(b) => load(Some(b.file), b.text, Some(b.par_file), Some(b.par_text)),
        None => load_path(std::path::Path::new(id_or_path)),
    }
}

#[cfg(test)]
mod tests;
