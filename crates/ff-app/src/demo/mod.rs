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
//!   else wanted leaves it. Each step waits for its `until` ([`progress`]),
//!   which the app's own events and the document's changes meet, and Show
//!   me ([`show`]) does the step for the user.

pub mod anchors;
pub mod attract;
pub mod frames;
pub mod ladder;
pub mod live;
pub mod notes;
mod overlay;
pub mod picker;
pub mod picture;
pub mod progress;
pub mod record;
pub mod record_editor;
pub mod rich;
pub mod save_movie;
pub mod scene;
pub mod show;
pub mod stage;
pub mod thumbs;
pub mod timeline;

use std::path::PathBuf;

use eframe::egui::{self, Key, Modifiers};
use egui_dock::DockState;
use ff_core::bigfix::BigComplex;
use ff_core::Complex;
use ff_formats::demo::{Demo, DemoError, DemoKind, Loaded, SceneLibrary, Step};

use crate::actions::{self, Action};
use crate::app::{InspectorTab, Tab};
use crate::bookmarks::Bookmarks;
use crate::canvas::{CanvasState, Quality};
use crate::colors::Cycling;
use crate::document::Document;
use crate::history::History;
use crate::navigate::{Tool, ZoomBox};
use crate::settings::Settings;

pub use overlay::Stage;
pub use progress::Event;
use progress::Progress;
pub use rich::LiveValues;
pub use show::Request;
use show::ShowRun;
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
    /// Bookmarks (Show me may make one, and offers to remove it).
    pub bookmarks: &'a mut Bookmarks,
}

impl std::fmt::Debug for Host<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host").finish_non_exhaustive()
    }
}

/// Everything [`Host`] holds, as it was when a demo started (bookmarks are
/// files, not state: Show me's bookmark is offered for removal instead).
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
    /// Where the probe was pinned, and whether the Julia preview followed
    /// it.
    probe: Option<(BigComplex, bool)>,
}

impl std::fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snapshot").finish_non_exhaustive()
    }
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
            probe: h.view.probe.at.clone().map(|at| (at, h.view.probe.julia)),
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
        // The probe is worked out again, with its whole orbit at once.
        let probe = &mut h.view.probe;
        match &self.probe {
            None => probe.clear(),
            Some((at, julia)) => {
                if probe.at.as_ref() != Some(at) {
                    probe.pin(at.clone(), true, std::time::Instant::now());
                }
                probe.julia = *julia;
            }
        }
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
    /// Do the Tour step for me.
    ShowMe,
    /// Delete the bookmark Show me made.
    RemoveBookmark,
    /// Show or hide the Notes panel (N); the choice is remembered.
    ToggleNotes,
}

/// Seconds the Showcase's control bar stays after the last input.
pub const CONTROLS_HIDE_AFTER: f64 = 2.5;

/// Seconds a Tour step shows that it is done before the next one.
pub const DONE_PAUSE: f64 = 1.5;

/// Seconds a step's notes take to fade in.
pub const NOTES_FADE: f64 = 0.6;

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
    /// The Tour step's progress towards its `until`.
    progress: Option<Progress>,
    /// Show me, while it plays.
    show: Option<ShowRun>,
    /// When (in `clock` time) the Tour step's `until` was met.
    done_at: Option<f64>,
    /// Whether a met step moves on by itself (not after Back).
    auto_advance: bool,
    /// Commands Show me wants the app to run.
    requests: Vec<Request>,
    /// Show me asked for a bookmark that is not saved yet.
    bookmark_asked: bool,
    /// The bookmark Show me made, offered for removal: name and file.
    made_bookmark: Option<(String, PathBuf)>,
    /// How far into the step the show may go (the zoom ladder's rungs
    /// ready); it eases to a stop there.
    limit: Option<f64>,
    /// `clock` when the current step was entered (the notes fade in from
    /// then).
    entered_at: f64,
    /// Play again from the start instead of stopping at the end card
    /// (attract mode).
    looping: bool,
    /// Has come round to the start again (it crossfades in rather than
    /// fading from black).
    looped: bool,
}

/// Seconds before a [`Player::set_limit`] limit that the show starts
/// slowing down.
const LIMIT_EASE: f64 = 1.0;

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
    /// Starts `loaded` at step `first` (0 for the start; a Tour can be
    /// resumed part way): snapshots the app and shows that step.
    pub fn start(loaded: Loaded, host: &mut Host, first: usize) -> Result<Self, String> {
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
            progress: None,
            show: None,
            done_at: None,
            auto_advance: true,
            requests: Vec::new(),
            bookmark_asked: false,
            made_bookmark: None,
            limit: None,
            entered_at: 0.0,
            looping: false,
            looped: false,
        };
        if player.is_showcase() {
            // Cycling follows the timeline, not the cycling controls.
            host.cycling.playing = false;
            host.view.zoom_box = None;
        }
        player.enter(first, host);
        Ok(player)
    }

    /// A player for rendering a demo without the app (a saved movie,
    /// `ff-cli`): its timeline starts from the default document, and there
    /// is nothing to restore.
    pub fn offline(loaded: Loaded) -> Result<Self, String> {
        let mut doc = Document::default();
        let mut history = History::new(&doc);
        let mut dock = DockState::new(vec![Tab::Canvas]);
        let mut tab = InspectorTab::default();
        let mut settings = Settings::default();
        let mut view = CanvasState::new(Tool::default(), Quality::Full, false);
        let mut cycling = Cycling::default();
        let mut preview = false;
        let mut bookmarks = Bookmarks::default();
        let mut host = Host {
            doc: &mut doc,
            history: &mut history,
            dock: &mut dock,
            inspector_tab: &mut tab,
            settings: &mut settings,
            view: &mut view,
            cycling: &mut cycling,
            julia_preview: &mut preview,
            bookmarks: &mut bookmarks,
        };
        Self::start(loaded, &mut host, 0)
    }

    /// The timeline.
    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// The scene library.
    pub fn scenes(&self) -> &SceneLibrary {
        &self.scenes
    }

    /// The step playing and the seconds into it.
    pub fn position(&self) -> (usize, f64) {
        (self.step, self.t)
    }

    /// Lets the show go no further than `limit` seconds into the current
    /// step (`None`: to its end). The live app sets this every frame from
    /// the zoom ladder, so the camera never outruns the rungs ready.
    pub fn set_limit(&mut self, limit: Option<f64>) {
        self.limit = limit;
    }

    /// Puts an offline player `t` seconds (on the clock) into the demo
    /// (finished at its end). The documents are the timeline's; nothing
    /// else changes.
    pub fn set_time(&mut self, t: f64) {
        let speed = self.timeline.speed();
        let show = t * speed;
        let (step, into) = self.timeline.locate(show);
        self.step = step;
        self.t = into;
        self.clock = t.max(0.0);
        self.entered_at = self.clock - into / speed;
        self.state = if show >= self.timeline.total() {
            State::Finished
        } else {
            State::Playing
        };
    }

    /// Plays the show calmer (see [`Timeline::calmer`]) or not.
    pub fn set_calmer(&mut self, on: bool) {
        self.timeline.calmer = on;
    }

    /// The show's length in seconds on the clock (longer when calmer).
    pub fn clock_total(&self) -> f64 {
        self.timeline.total() / self.timeline.speed()
    }

    /// Seconds on the clock into a Showcase (paused time aside).
    pub fn clock_elapsed(&self) -> f64 {
        self.elapsed() / self.timeline.speed()
    }

    /// The picture on the stage now.
    pub fn picture(&self) -> picture::Picture {
        let mut p = picture::Picture::at(&self.timeline, &self.demo, self.step, self.t);
        if self.looped && self.step == 0 {
            // Round again: the end crossfades into the cold open.
            p.previous = p.previous.max(p.black);
            p.black = 0.0;
        }
        p
    }

    /// Plays round and round with no end card (attract mode).
    pub fn set_looping(&mut self, on: bool) {
        self.looping = on;
    }

    /// Whether the demo has played to its end (a Showcase's end card).
    pub fn is_finished(&self) -> bool {
        self.state == State::Finished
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

    /// Whether any step has notes (the Notes panel has something to show).
    pub fn has_notes(&self) -> bool {
        self.demo.steps.iter().any(|s| s.notes.is_some())
    }

    /// How far the current step's notes have faded in, 0 to 1.
    pub fn notes_fade(&self) -> f32 {
        ff_formats::demo::smoothstep((self.clock - self.entered_at) / NOTES_FADE) as f32
    }

    /// Shows step `i` from its start.
    fn enter(&mut self, i: usize, host: &mut Host) {
        self.step = i.min(self.demo.steps.len() - 1);
        self.t = 0.0;
        self.entered_at = self.clock;
        self.dispatch_base = None;
        self.show = None;
        self.done_at = None;
        self.auto_advance = true;
        if self.is_showcase() {
            *host.doc = self.shown_doc();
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
        // A field the coach mark points at is on one Inspector tab.
        for a in &step.anchor {
            if let Some(tab) = field_tab(&a.name) {
                *host.inspector_tab = tab;
                break;
            }
        }
        self.progress = Some(Progress::new(host.doc));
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
        // Slow down nearing the limit, rather than stop dead at it.
        let rate = self
            .limit
            .map_or(1.0, |limit| ((limit - self.t) / LIMIT_EASE).clamp(0.0, 1.0));
        self.t += dt * rate * self.timeline.speed();
        if !self.is_showcase() {
            self.tour_tick(host, dt);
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
            } else if self.looping {
                let over = self.t - duration;
                self.enter(0, host);
                self.t = over;
                self.looped = true;
            } else {
                self.t = duration;
                self.state = State::Finished;
                break;
            }
        }
        *host.doc = self.shown_doc();
    }

    /// The document on screen in a Showcase: the main layer of its
    /// picture (an evolver's picked cell, the Julia set of a split screen),
    /// which "Explore from here" keeps.
    pub fn shown_doc(&self) -> Document {
        let picture = self.picture();
        match picture.main_doc() {
            Some(doc) => doc.clone(),
            None => self.timeline.doc_at(&self.demo, self.step, self.t),
        }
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
                    *host.doc = self.shown_doc();
                } else {
                    return Some((Exit::Keep, Then::Nothing));
                }
            }
            Command::Seek(i) => self.go(i.min(last), host),
            Command::Replay => self.go(0, host),
            Command::ShowControls => self.controls_at = self.clock,
            Command::Leave(exit) => return Some((exit, Then::Nothing)),
            Command::Button(name) => return Some(button(&name)),
            Command::ShowMe => {
                if self.can_show_me() {
                    self.show = Some(ShowRun::new(&self.current().show_me));
                }
            }
            Command::ToggleNotes => {
                host.settings.demo_notes = !host.settings.demo_notes;
                self.controls_at = self.clock;
            }
            Command::RemoveBookmark => {
                if let Some((_, path)) = self.made_bookmark.take() {
                    let b = &mut host.bookmarks;
                    if let Some(i) = b.items.iter().position(|x| x.path == path) {
                        if let Err(e) = b.remove(i) {
                            log::warn!("removing the tour's bookmark: {e}");
                        }
                    }
                }
            }
        }
        None
    }

    fn go(&mut self, i: usize, host: &mut Host) {
        if self.state == State::Finished {
            self.state = State::Playing;
        }
        let back = i < self.step;
        self.enter(i, host);
        // Going back to a step already done shows it as done, without
        // bouncing forward again.
        self.auto_advance = !back;
        self.controls_at = self.clock;
    }

    /// A Tour step's clock: Show me plays, and a step whose `until` was met
    /// moves on after a moment.
    fn tour_tick(&mut self, host: &mut Host, dt: f64) {
        if let Some(run) = self.show.as_mut() {
            let progress = self.progress.get_or_insert_with(|| Progress::new(host.doc));
            let asked = run.tick(dt, host, &self.scenes, progress);
            if asked.iter().any(|r| r.action == Action::Bookmark) {
                self.bookmark_asked = true;
            }
            self.requests.extend(asked);
            if run.done() {
                self.show = None;
            }
        }
        let last = self.demo.steps.len() - 1;
        if let Some(at) = self.done_at {
            if self.auto_advance && self.step < last && self.clock - at >= DONE_PAUSE {
                self.enter(self.step + 1, host);
            }
        }
    }

    /// What happened in the app this frame, for a Tour step's `until`:
    /// the app's events, then the document as it is after them.
    pub fn observe(&mut self, events: &[Event], host: &Host) {
        if self.is_showcase() {
            return;
        }
        let progress = self.progress.get_or_insert_with(|| Progress::new(host.doc));
        for e in events {
            if let Event::Bookmarked(path) = e {
                if std::mem::take(&mut self.bookmark_asked) {
                    let name = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    self.made_bookmark = Some((name, path.clone()));
                }
            }
            progress.note(e);
        }
        progress.watch(host.doc, host.view.size);
        // Show me finishes before its step counts as done.
        if self.done_at.is_none() && self.show.is_none() {
            if let Some(until) = &self.demo.steps[self.step].until {
                if progress.met(until, host.cycling.playing) {
                    self.done_at = Some(self.clock);
                }
            }
        }
    }

    /// Whether the Tour step's `until` has been met.
    pub fn step_done(&self) -> bool {
        self.done_at.is_some()
    }

    /// Whether Show me can run now: the step has one, is not done, and is
    /// not showing already.
    pub fn can_show_me(&self) -> bool {
        !self.is_showcase()
            && !self.current().show_me.is_empty()
            && self.show.is_none()
            && self.done_at.is_none()
    }

    /// Whether Show me is playing.
    pub fn showing(&self) -> bool {
        self.show.is_some()
    }

    /// Where Show me points in the plane, standing in for the mouse.
    pub fn pointer(&self) -> Option<Complex> {
        self.show.as_ref().and_then(|s| s.pointer)
    }

    /// The zoom box Show me is drawing, in fractions of the canvas.
    pub fn shown_zoom_box(&self) -> Option<[f64; 4]> {
        self.show.as_ref().and_then(|s| s.zoom_box)
    }

    /// The anchor Show me points at instead of the step's.
    pub fn highlight(&self) -> Option<&str> {
        self.show.as_ref().and_then(|s| s.highlight.as_deref())
    }

    /// The commands Show me wants run, oldest first.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// The bookmark Show me made, while it can still be removed.
    pub fn made_bookmark(&self) -> Option<&str> {
        self.made_bookmark.as_ref().map(|(n, _)| n.as_str())
    }

    /// The step to offer "Resume the tour" at, if this Tour is left now:
    /// none once it has reached its last step.
    pub fn resume_step(&self) -> Option<usize> {
        let last = self.demo.steps.len() - 1;
        (!self.is_showcase() && self.step > 0 && self.step < last).then_some(self.step)
    }

    /// The step being played.
    #[cfg(test)]
    pub fn step_index(&self) -> usize {
        self.step
    }

    /// Ends the demo: restores the snapshot, and with [`Exit::Keep`] makes
    /// the image on screen the document, as one History entry.
    pub fn finish(self, host: &mut Host, exit: Exit) {
        let shown = host.doc.clone();
        // Showing the notes is the user's choice, made during the demo.
        let notes = host.settings.demo_notes;
        self.snapshot.restore(host);
        host.settings.demo_notes = notes;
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
            key(Key::N, Command::ToggleNotes);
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

/// The Inspector tab an Inspector field anchor (`field:max_iter`) is on.
fn field_tab(anchor: &str) -> Option<InspectorTab> {
    Some(match anchor.strip_prefix("field:")? {
        "max_iter" => InspectorTab::Parameters,
        "density" => InspectorTab::Coloring,
        "palette" | "cycling" => InspectorTab::Palette,
        _ => return None,
    })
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
