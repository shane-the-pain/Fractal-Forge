// SPDX-License-Identifier: GPL-3.0-or-later

//! The demo player (`docs/specs/demos.md`): plays a Tour or a Showcase from
//! a `.ffdemo` file on top of the app, and puts everything back after.
//!
//! - [`Player`] is the state machine: playing, paused, finished. When a
//!   demo starts it snapshots what a demo may touch ([`Snapshot`]); leaving
//!   restores all of it exactly, or keeps the view as one History entry
//!   ("Keep this view", "Explore from here").
//! - A Showcase is hands-free. Its [`timeline::Timeline`] gives the
//!   document at any time, the canvas becomes a stage, and keys and clicks
//!   go to the player (Space pauses, arrows change scene, E explores, Esc
//!   leaves) instead of the app.
//! - A Tour runs on the live app: its coach marks point at real controls
//!   ([`anchors`]) and the user keeps full control; only an Esc nothing
//!   else wanted leaves it.

pub mod anchors;
mod overlay;
pub mod picker;
pub mod rich;
pub mod scene;
pub mod timeline;

use std::path::PathBuf;

use eframe::egui::{self, Key, Modifiers};
use egui_dock::DockState;
use ff_formats::demo::{Demo, DemoError, DemoKind, Loaded, SceneLibrary, Step};

use crate::actions::{self, Action};
use crate::app::{InspectorTab, Tab};
use crate::canvas::{CanvasState, Quality};
use crate::colors::Cycling;
use crate::document::Document;
use crate::history::History;
use crate::navigate::{Tool, ZoomBox};
use crate::settings::Settings;

pub use overlay::Stage;
pub use rich::LiveValues;
use timeline::{Timeline, UiState};

/// Where a demo comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// One that comes with Fractal Forge, by id.
    Bundled(&'static str),
    /// A `.ffdemo` file.
    File(PathBuf),
}

impl Source {
    /// The bundled demo `id`, or else the file at that path.
    pub fn from_arg(arg: &str) -> Self {
        match ff_formats::demo::bundled(arg) {
            Some(b) => Source::Bundled(b.id),
            None => Source::File(PathBuf::from(arg)),
        }
    }

    /// Reads and checks the demo and its scene library.
    pub fn load(&self) -> Result<Loaded, Vec<DemoError>> {
        match self {
            Source::Bundled(id) => ff_formats::demo::open(id),
            Source::File(path) => ff_formats::demo::load_path(path),
        }
    }
}

/// The app state a demo may change, borrowed from the app.
pub struct Host<'a> {
    /// The image.
    pub doc: &'a mut Document,
    /// Undo history.
    pub history: &'a mut History,
    /// Panel layout.
    pub dock: &'a mut DockState<Tab>,
    /// The Inspector's tab.
    pub inspector_tab: &'a mut InspectorTab,
    /// Settings (theme, quality, tool, crosshair, Julia preview...).
    pub settings: &'a mut Settings,
    /// Canvas tool, quality, crosshair, orbits and zoom box.
    pub view: &'a mut CanvasState,
    /// Color cycling.
    pub cycling: &'a mut Cycling,
    /// The floating Julia preview.
    pub julia_preview: &'a mut bool,
}

/// Everything [`Host`] holds, as it was when a demo started.
#[derive(Clone)]
pub struct Snapshot {
    doc: Document,
    history: History,
    dock: DockState<Tab>,
    inspector_tab: InspectorTab,
    settings: Settings,
    tool: Tool,
    quality: Quality,
    crosshair: bool,
    orbits: bool,
    zoom_box: Option<ZoomBox>,
    cycling: Cycling,
    julia_preview: bool,
}

impl Snapshot {
    /// Copies the state now.
    pub fn take(h: &Host) -> Self {
        Self {
            doc: h.doc.clone(),
            history: h.history.clone(),
            dock: h.dock.clone(),
            inspector_tab: *h.inspector_tab,
            settings: h.settings.clone(),
            tool: h.view.tool,
            quality: h.view.quality,
            crosshair: h.view.crosshair,
            orbits: h.view.orbits,
            zoom_box: h.view.zoom_box,
            cycling: *h.cycling,
            julia_preview: *h.julia_preview,
        }
    }

    /// Puts the state back exactly.
    pub fn restore(&self, h: &mut Host) {
        *h.doc = self.doc.clone();
        *h.history = self.history.clone();
        *h.dock = self.dock.clone();
        *h.inspector_tab = self.inspector_tab;
        *h.settings = self.settings.clone();
        h.view.tool = self.tool;
        h.view.quality = self.quality;
        h.view.crosshair = self.crosshair;
        h.view.orbits = self.orbits;
        h.view.zoom_box = self.zoom_box;
        *h.cycling = self.cycling;
        *h.julia_preview = self.julia_preview;
    }
}

/// Where a demo is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Running.
    Playing,
    /// Stopped where it is (Showcase).
    Paused,
    /// Past its last step (Showcase), showing the end card.
    Finished,
}

/// How a demo is left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Esc, Close, "Back to where I was": everything as it was.
    Restore,
    /// "Keep this view", "Explore from here": panels and settings as they
    /// were, but the image on screen becomes the document (one History
    /// entry).
    Keep,
}

/// What the app does once a demo has ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Then {
    /// Nothing more.
    Nothing,
    /// Run a command (a coach-mark button such as Evolver).
    Run(Action),
    /// Start another demo (`demo:showcase`).
    Start(Source),
}

/// Something the user asked the player to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Pause or play (Space); on the end card, play again.
    TogglePause,
    /// Previous scene, or the start of this one.
    Prev,
    /// Next scene or tour step.
    Next,
    /// Back one tour step.
    Back,
    /// Jump to the start of step `i`.
    Seek(usize),
    /// From the start.
    Replay,
    /// Show the control bar for a moment.
    ShowControls,
    /// Leave the demo.
    Leave(Exit),
    /// A coach-mark button (see `Step::buttons`).
    Button(String),
}

/// Seconds the Showcase's control bar stays after the last input.
pub const CONTROLS_HIDE_AFTER: f64 = 2.5;

/// A demo being played.
pub struct Player {
    /// The demo.
    pub demo: Demo,
    scenes: SceneLibrary,
    timeline: Timeline,
    snapshot: Snapshot,
    state: State,
    step: usize,
    /// Seconds into the current step.
    t: f64,
    /// Seconds since the demo started, for animations.
    clock: f64,
    /// When the control bar was last asked for, in `clock` time.
    controls_at: f64,
    /// Iterate passes counted when the step began, for "re-renders".
    dispatch_base: Option<(usize, u64)>,
}

impl std::fmt::Debug for Player {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Player")
            .field("demo", &self.demo.id)
            .field("state", &self.state)
            .field("step", &self.step)
            .field("t", &self.t)
            .finish_non_exhaustive()
    }
}

impl Player {
    /// Starts `loaded`: snapshots the app and shows the first step.
    pub fn start(loaded: Loaded, host: &mut Host) -> Result<Self, String> {
        let (demo, scenes, _warnings) = loaded;
        if demo.steps.is_empty() {
            return Err(format!("{}: the demo has no steps", demo.title));
        }
        let snapshot = Snapshot::take(host);
        let timeline = Timeline::build(&demo, &scenes, host.doc)?;
        let mut player = Self {
            demo,
            scenes,
            timeline,
            snapshot,
            state: State::Playing,
            step: 0,
            t: 0.0,
            clock: 0.0,
            controls_at: f64::NEG_INFINITY,
            dispatch_base: None,
        };
        if player.is_showcase() {
            // Cycling follows the timeline, not the cycling controls.
            host.cycling.playing = false;
            host.view.zoom_box = None;
        }
        player.enter(0, host);
        Ok(player)
    }

    /// Whether this is a hands-free Showcase, which owns the keys and the
    /// canvas while it plays.
    pub fn is_showcase(&self) -> bool {
        self.demo.kind == DemoKind::Showcase
    }

    /// The current step's definition.
    pub fn current(&self) -> &Step {
        &self.demo.steps[self.step]
    }

    /// Seconds into a Showcase.
    pub fn elapsed(&self) -> f64 {
        self.demo.step_start(self.step) + self.t
    }

    /// What the current step shows of the app.
    pub fn ui_state(&self) -> UiState {
        self.timeline.plans[self.step].ui
    }

    /// Whether the canvas is the whole window (a Showcase hiding panels).
    pub fn stage(&self) -> bool {
        self.is_showcase() && !self.ui_state().panels
    }

    /// The theme the demo wants, if not the user's.
    pub fn light_theme(&self) -> Option<bool> {
        self.ui_state().light_theme
    }

    /// Whether the app's undo history should record changes: a Tour's
    /// changes are the user's own, a Showcase's are not.
    pub fn records_history(&self) -> bool {
        !self.is_showcase()
    }

    /// Whether the Showcase's control bar is up.
    pub fn controls_visible(&self) -> bool {
        self.state != State::Playing || self.clock - self.controls_at < CONTROLS_HIDE_AFTER
    }

    /// Shows step `i` from its start.
    fn enter(&mut self, i: usize, host: &mut Host) {
        self.step = i.min(self.demo.steps.len() - 1);
        self.t = 0.0;
        self.dispatch_base = None;
        if self.is_showcase() {
            *host.doc = self.timeline.doc_at(&self.demo, self.step, 0.0);
            return;
        }
        // A Tour step works on the user's live document.
        let step = &self.demo.steps[self.step];
        if let Some(load) = &step.load {
            match scene::scene_doc(&self.scenes, &load.name) {
                Ok(doc) => *host.doc = doc,
                Err(e) => log::warn!("demo scene: {e}"),
            }
        }
        if let Some(look) = &step.look {
            scene::apply_look(host.doc, look);
        }
        if let Some(c) = &step.cycle {
            host.cycling.playing = c.on;
            host.cycling.speed = c.speed.abs().min(ff_formats::demo::MAX_DEMO_CYCLE_SPEED);
            host.cycling.direction = if c.direction < 0.0 { -1.0 } else { 1.0 };
        }
    }

    /// Moves the demo on by `dt` seconds.
    pub fn tick(&mut self, host: &mut Host, dt: f64) {
        // At most a quarter second at a time, so a stall slows the show
        // rather than skipping it.
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        self.clock += dt;
        if self.state != State::Playing {
            return;
        }
        self.t += dt;
        if !self.is_showcase() {
            return;
        }
        loop {
            let duration = self.timeline.plans[self.step].duration;
            if self.t < duration {
                break;
            }
            if self.step + 1 < self.demo.steps.len() {
                let over = self.t - duration;
                self.enter(self.step + 1, host);
                self.t = over;
            } else {
                self.t = duration;
                self.state = State::Finished;
                break;
            }
        }
        *host.doc = self.timeline.doc_at(&self.demo, self.step, self.t);
    }

    /// Does what the user asked. Returns how to leave when the command
    /// ends the demo; the app then calls [`Player::finish`].
    pub fn command(&mut self, command: Command, host: &mut Host) -> Option<(Exit, Then)> {
        let last = self.demo.steps.len() - 1;
        match command {
            Command::TogglePause => {
                self.state = match self.state {
                    State::Playing => State::Paused,
                    State::Paused => State::Playing,
                    State::Finished => {
                        self.enter(0, host);
                        State::Playing
                    }
                };
                self.controls_at = self.clock;
            }
            Command::Prev | Command::Back => {
                let restart_only = self.is_showcase() && self.t > 2.0;
                let to = if restart_only || self.step == 0 {
                    self.step
                } else {
                    self.step - 1
                };
                self.go(to, host);
            }
            Command::Next => {
                if self.step < last {
                    self.go(self.step + 1, host);
                } else if self.is_showcase() {
                    self.t = self.timeline.plans[last].duration;
                    self.state = State::Finished;
                    *host.doc = self.timeline.doc_at(&self.demo, last, self.t);
                } else {
                    return Some((Exit::Keep, Then::Nothing));
                }
            }
            Command::Seek(i) => self.go(i.min(last), host),
            Command::Replay => self.go(0, host),
            Command::ShowControls => self.controls_at = self.clock,
            Command::Leave(exit) => return Some((exit, Then::Nothing)),
            Command::Button(name) => return Some(button(&name)),
        }
        None
    }

    fn go(&mut self, i: usize, host: &mut Host) {
        if self.state == State::Finished {
            self.state = State::Playing;
        }
        self.enter(i, host);
        self.controls_at = self.clock;
    }

    /// Ends the demo: restores the snapshot, and with [`Exit::Keep`] makes
    /// the image on screen the document, as one History entry.
    pub fn finish(self, host: &mut Host, exit: Exit) {
        let shown = host.doc.clone();
        self.snapshot.restore(host);
        if exit == Exit::Keep {
            *host.doc = shown;
            host.history.commit(host.doc);
        }
    }

    /// The Showcase's keys, read before the app's: Space pauses, Left and
    /// Right change scene, E explores from here, Esc leaves. Every other key
    /// is swallowed and only shows the control bar, and so does moving the
    /// pointer, so nothing reaches the app underneath.
    pub fn showcase_keys(&mut self, ctx: &egui::Context) -> Vec<Command> {
        let mut out = Vec::new();
        ctx.input_mut(|i| {
            let mut key = |k: Key, c: Command| {
                if i.consume_key(Modifiers::NONE, k) {
                    out.push(c);
                }
            };
            key(Key::Space, Command::TogglePause);
            key(Key::ArrowLeft, Command::Prev);
            key(Key::ArrowRight, Command::Next);
            key(Key::E, Command::Leave(Exit::Keep));
            key(Key::Escape, Command::Leave(Exit::Restore));
            let stirred = i.pointer.delta() != egui::Vec2::ZERO
                || i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key { pressed: true, .. }
                            | egui::Event::PointerButton { pressed: true, .. }
                            | egui::Event::MouseWheel { .. }
                    )
                });
            i.events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::Key { .. }
                        | egui::Event::Text(_)
                        | egui::Event::Copy
                        | egui::Event::Cut
                        | egui::Event::Paste(_)
                        | egui::Event::MouseWheel { .. }
                        | egui::Event::Zoom(_)
                )
            });
            if stirred {
                out.push(Command::ShowControls);
            }
        });
        out
    }

    /// A Tour's Esc, read after the app's: it leaves the tour only when
    /// nothing else (a window, cycling, the zoom box) used it this frame.
    pub fn tour_keys(&mut self, ctx: &egui::Context) -> Vec<Command> {
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            vec![Command::Leave(Exit::Restore)]
        } else {
            Vec::new()
        }
    }

    /// Draws the demo's on-screen pieces over the app and returns what the
    /// user clicked.
    pub fn ui(&mut self, ctx: &egui::Context, stage: &Stage) -> Vec<Command> {
        if self.dispatch_base.is_none_or(|(s, _)| s != self.step) {
            self.dispatch_base = Some((self.step, stage.values.dispatches));
        }
        let mut values = stage.values.clone();
        values.rerenders = values
            .dispatches
            .saturating_sub(self.dispatch_base.map_or(0, |(_, d)| d));
        overlay::draw(self, ctx, stage, &values)
    }
}

/// What a coach-mark button does.
fn button(name: &str) -> (Exit, Then) {
    match name {
        "keep" => (Exit::Keep, Then::Nothing),
        "back" => (Exit::Restore, Then::Nothing),
        _ => {
            if let Some(id) = name.strip_prefix("demo:") {
                return (Exit::Restore, Then::Start(Source::from_arg(id)));
            }
            match actions::by_name(name) {
                Some(a) => (Exit::Keep, Then::Run(a)),
                None => (Exit::Keep, Then::Nothing),
            }
        }
    }
}

/// A button's label.
pub fn button_label(name: &str) -> String {
    match name {
        "keep" => "Keep this view".into(),
        "back" => "Back to where I was".into(),
        _ => {
            if let Some(id) = name.strip_prefix("demo:") {
                return match ff_formats::demo::open(id) {
                    Ok((d, _, _)) => format!("Play “{}”", d.title),
                    Err(_) => format!("Play {id}"),
                };
            }
            match actions::by_name(name) {
                Some(a) => actions::info(a).label.trim_end_matches('…').to_string(),
                None => name.to_string(),
            }
        }
    }
}

#[cfg(test)]
mod tests;
