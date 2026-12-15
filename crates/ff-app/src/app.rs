// SPDX-License-Identifier: GPL-3.0-or-later

//! The application shell: menu bar, toolbar, docked panels, status bar and
//! the windows (keyboard sheet, settings, type picker, export).

use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{self, RichText, Theme};
use egui_dock::{DockArea, DockState, NodeIndex, Style as DockStyle, TabViewer};
use ff_core::drawn::Drawn;
use ff_core::ir::{BailoutTest, Func};
use ff_core::PrecisionMode;
use ff_formula::builtins::{Group, BUILTIN_TYPES};

use crate::actions::{self, Action, Menu, ACTIONS, PROBE_KEYS};
use crate::bookmarks::{BookmarkAction, Bookmarks, BOOKMARK_SIZE};
use crate::canvas::{canvas_ui, CanvasInfo, CanvasRenderer, CanvasState};
use crate::colors::ColorTools;
use crate::demo::attract::{self, Activity, Attract, Decision};
use crate::demo::live::LiveStage;
use crate::demo::notes::{self, NOTES_WIDTH};
use crate::demo::picker::{DemoPicker, PickerAction};
use crate::demo::record::Recorder;
use crate::demo::record_editor::{EditorAction, RecordEditor};
use crate::demo::save_movie::ShowcaseMovie;
use crate::demo::{self, anchors, Command, Exit, Player, Stage, Then};
use crate::document::Document;
use crate::evolve::Evolver;
use crate::export::ExportDialog;
use crate::formula::{self, Confirmed, EditorEnv, EditorOut, FormulaEditor};
use crate::history::{History, THUMB_SIZE};
use crate::learn::{self, probe_view, Learn, Panel, PanelOut};
use crate::library::{Library, LibraryAction, Message};
use crate::movie::MovieDialog;
use crate::navigate::Tool;
use crate::preview::{julia_doc, JuliaPreview, PREVIEW_SIZE};
use crate::saving::{encode_image, save_image_dialog, SaveDialog};
use crate::scrub::scrub_label;
use crate::settings::Settings;
use crate::step;
use crate::system;
use crate::theme;

/// The demo player's view of the app (see [`demo::Host`]): the fields a
/// demo may change, borrowed one by one so the player can be borrowed too.
macro_rules! host {
    ($app:expr) => {
        demo::Host {
            doc: &mut $app.doc,
            history: &mut $app.history,
            dock: &mut $app.dock,
            inspector_tab: &mut $app.inspector_tab,
            settings: &mut $app.settings,
            view: &mut $app.view,
            cycling: &mut $app.colors.cycling,
            julia_preview: &mut $app.julia_preview,
            bookmarks: &mut $app.bookmarks,
        }
    };
}

/// The dockable panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    /// The fractal.
    Canvas,
    /// Fractal types, files, bookmarks and history.
    Library,
    /// Parameters, location, coloring and palette.
    Inspector,
    /// What am I looking at? The view explained in words.
    Explain,
    /// The formula editor.
    Formula,
    /// The Rules panel: change an L-system or IFS.
    Rules,
}

impl Tab {
    fn title(self) -> &'static str {
        match self {
            Self::Canvas => "Canvas",
            Self::Library => "Library",
            Self::Inspector => "Inspector",
            Self::Explain => "Explain",
            Self::Formula => "Formula",
            Self::Rules => "Rules",
        }
    }
}

/// The inspector's tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorTab {
    /// Type, p1..p5, functions, bailout, iterations.
    #[default]
    Parameters,
    /// Centre, magnification, rotation, skew.
    Location,
    /// Inside, outside, smoothing, density, offset.
    Coloring,
    /// Palette, cycling, editor.
    Palette,
}

impl InspectorTab {
    const ALL: [InspectorTab; 4] = [
        InspectorTab::Parameters,
        InspectorTab::Location,
        InspectorTab::Coloring,
        InspectorTab::Palette,
    ];

    fn title(self) -> &'static str {
        match self {
            InspectorTab::Parameters => "Parameters",
            InspectorTab::Location => "Location",
            InspectorTab::Coloring => "Coloring",
            InspectorTab::Palette => "Palette",
        }
    }

    fn action(self) -> Action {
        match self {
            InspectorTab::Parameters => Action::TabParameters,
            InspectorTab::Location => Action::TabLocation,
            InspectorTab::Coloring => Action::TabColoring,
            InspectorTab::Palette => Action::TabPalette,
        }
    }
}

/// The default layout: library left, canvas centre, inspector right, and
/// with `explain`, the Explain panel below the inspector.
pub fn default_dock(explain: bool) -> DockState<Tab> {
    let mut dock = DockState::new(vec![Tab::Canvas]);
    let surface = dock.main_surface_mut();
    // The fraction is the share of the left (or top) side of the split.
    let [canvas, _library] = surface.split_left(NodeIndex::root(), 0.17, vec![Tab::Library]);
    surface.split_right(canvas, 0.75, vec![Tab::Inspector]);
    if explain {
        add_explain(&mut dock);
    }
    dock
}

/// Share of the right column the inspector keeps above the Explain panel.
const EXPLAIN_SPLIT: f32 = 0.5;

/// Puts the Explain panel below the inspector (or at the right, if the
/// inspector has been moved off the main surface).
fn add_explain(dock: &mut DockState<Tab>) {
    match dock.find_tab(&Tab::Inspector) {
        Some(path) => {
            dock[path.surface].split_below(path.node, EXPLAIN_SPLIT, vec![Tab::Explain]);
        }
        None => {
            dock.main_surface_mut()
                .split_right(NodeIndex::root(), 0.75, vec![Tab::Explain]);
        }
    }
}

/// Share of the canvas's column the canvas keeps above the formula editor.
const FORMULA_SPLIT: f32 = 0.58;

/// Puts the formula editor below the canvas, where the preview stays in
/// full view.
fn add_formula(dock: &mut DockState<Tab>) {
    match dock.find_tab(&Tab::Canvas) {
        Some(path) => {
            dock[path.surface].split_below(path.node, FORMULA_SPLIT, vec![Tab::Formula]);
        }
        None => {
            dock.main_surface_mut().split_below(
                NodeIndex::root(),
                FORMULA_SPLIT,
                vec![Tab::Formula],
            );
        }
    }
}

/// Share of the canvas's row the canvas keeps beside the Rules panel.
const RULES_SPLIT: f32 = 0.62;

/// Puts the Rules panel beside the canvas, where the picture it changes
/// stays in view.
fn add_rules(dock: &mut DockState<Tab>) {
    match dock.find_tab(&Tab::Canvas) {
        Some(path) => {
            dock[path.surface].split_right(path.node, RULES_SPLIT, vec![Tab::Rules]);
        }
        None => {
            dock.main_surface_mut()
                .split_right(NodeIndex::root(), RULES_SPLIT, vec![Tab::Rules]);
        }
    }
}

/// Thumbnail tag for a bookmark being made.
const BOOKMARK_THUMB: u64 = u64::MAX;

/// An answer in the first-run Welcome window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Welcome {
    /// Choose a Fractint folder.
    Folder,
    /// Not now.
    NotNow,
    /// Take the tour.
    Tour,
}

/// How long the interface takes per frame.
#[derive(Debug, Default)]
struct FrameStats {
    /// Smoothed CPU time of the last frames, in milliseconds.
    ui_ms: f64,
    /// Slowest frame in the current second.
    worst_ms: f64,
    /// Slowest frame in the last whole second.
    shown_worst_ms: f64,
    second_started: Option<Instant>,
}

impl FrameStats {
    fn record(&mut self, ms: f64) {
        self.ui_ms = if self.ui_ms == 0.0 {
            ms
        } else {
            self.ui_ms * 0.9 + ms * 0.1
        };
        self.worst_ms = self.worst_ms.max(ms);
        let now = Instant::now();
        let started = *self.second_started.get_or_insert(now);
        if now.duration_since(started).as_secs_f64() >= 1.0 {
            self.shown_worst_ms = self.worst_ms;
            self.worst_ms = 0.0;
            self.second_started = Some(now);
        }
    }
}

/// Fractal Forge's eframe application.
pub struct ForgeApp {
    dock: DockState<Tab>,
    doc: Document,
    library: Library,
    renderer: Option<CanvasRenderer>,
    preview: Option<JuliaPreview>,
    gpu_error: Option<String>,
    canvas: CanvasInfo,
    view: CanvasState,
    colors: ColorTools,
    settings: Settings,
    save: SaveDialog,
    export: ExportDialog,
    movie: MovieDialog,
    evolver: Evolver,
    history: History,
    bookmarks: Bookmarks,
    /// A bookmark waiting for its image: name and the document then.
    pending_bookmark: Option<(String, Document)>,
    /// Show the first-run question about a Fractint folder.
    welcome: bool,
    show_keyboard: bool,
    show_settings: bool,
    /// The type picker's filter, while it is open.
    type_picker: Option<String>,
    inspector_tab: InspectorTab,
    julia_preview: bool,
    focus_search: bool,
    /// The Explain panel, the glossary and their pictures.
    learn: Learn,
    /// The formula editor's file and state (kept while its tab is hidden).
    formula: FormulaEditor,
    /// The Rules panel.
    rules: crate::rules::RulesPanel,
    /// The canvas showed the Rules panel's rule at the start of the frame.
    rules_shown: bool,
    stats: FrameStats,
    /// The demo playing, if any, and where it came from.
    player: Option<Player>,
    player_source: Option<demo::Source>,
    /// A Showcase's stage, rendered in place of the canvas while it plays.
    live: Option<LiveStage>,
    /// Close the window once the demo started with the app ends (timing
    /// runs: `--quit-after-demo`).
    quit_after_demo: bool,
    /// Attract mode: the Showcase plays when the app is idle.
    attract: Attract,
    /// Until when attract mode explains itself (the first time it plays).
    attract_caption: Option<Instant>,
    /// The system asks for less motion (macOS Reduce motion), read at start.
    reduce_motion: bool,
    demo_picker: DemoPicker,
    /// Save as movie for a Showcase (from its card in the picker).
    showcase_movie: ShowcaseMovie,
    /// A demo being recorded (File > Record demo…).
    recorder: Option<Recorder>,
    /// The steps of a recording that stopped, being edited.
    record_editor: Option<RecordEditor>,
    /// What the app did since the Tour last looked (`until` events).
    demo_events: Vec<demo::Event>,
    /// Where settings are saved (none in tests).
    settings_path: Option<PathBuf>,
    /// Tests: the clock History settles by, advanced frame by frame.
    #[cfg(test)]
    test_clock: Option<Instant>,
    /// Tests: commands that need the GPU are enabled without one (the
    /// test does the GPU's part).
    #[cfg(test)]
    test_gpu: bool,
    /// Tests: what the battery check says, instead of asking the system.
    #[cfg(test)]
    test_on_battery: Option<Option<bool>>,
}

/// The Blank template: Cmd+N with a formula already open starts one.
const TEMPLATE_BLANK: usize = 3;

/// The bundled Tour's id.
const TOUR: &str = "tour";

/// The bundled Showcase's id.
const SHOWCASE: &str = "showcase";

/// Seconds the Notes panel takes to slide in or out.
const NOTES_SLIDE: f32 = 0.25;

/// The note shown while a demo is being recorded.
const RECORDING_NOTE: &str = "Recording a demo: each view you settle on becomes a step. \
                              Mark a step to start one anywhere; Record demo again stops.";

#[cfg(test)]
mod explain_tests;
#[cfg(test)]
mod harness;
#[cfg(test)]
mod probe_tests;
#[cfg(test)]
mod record_tests;
#[cfg(test)]
mod rules_tests;
#[cfg(test)]
mod showcase_tests;
#[cfg(test)]
mod step_tests;
#[cfg(test)]
mod tour_tests;

impl std::fmt::Debug for ForgeApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ForgeApp")
            .field("doc", &self.doc)
            .field("renderer", &self.renderer)
            .finish_non_exhaustive()
    }
}

/// What the app does as it starts (the command line).
#[derive(Debug, Default)]
pub struct Launch {
    /// A file to open.
    pub file: Option<PathBuf>,
    /// The entry in that file to show.
    pub entry: Option<String>,
    /// A demo to play (a bundled demo's id or a `.ffdemo` file) and the
    /// step to start at.
    pub demo: Option<(String, usize)>,
    /// Close the window when that demo ends: a Showcase at its end card,
    /// a Tour when it is left (timing runs in CI).
    pub quit_after_demo: bool,
    /// Show the Notes panel beside that demo, as N does.
    pub notes: bool,
}

impl ForgeApp {
    /// Builds the app on eframe's wgpu device and does what `launch` asks.
    pub fn new(cc: &eframe::CreationContext<'_>, launch: Launch) -> Self {
        let Launch {
            file,
            entry,
            demo,
            quit_after_demo,
            notes,
        } = launch;
        theme::install(&cc.egui_ctx);
        // Cmd/Ctrl +/- zoom the fractal, not the interface.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let (renderer, preview, gpu_error) = match cc.wgpu_render_state.as_ref() {
            Some(rs) => {
                let compute = rs
                    .adapter
                    .get_downlevel_capabilities()
                    .flags
                    .contains(eframe::wgpu::DownlevelFlags::COMPUTE_SHADERS);
                if compute {
                    (
                        Some(CanvasRenderer::new(rs)),
                        Some(JuliaPreview::new(rs)),
                        None,
                    )
                } else {
                    let name = rs.adapter.get_info().name;
                    (
                        None,
                        None,
                        Some(format!("GPU `{name}` lacks compute shaders")),
                    )
                }
            }
            None => (None, None, Some("eframe started without wgpu".to_owned())),
        };
        if let Some(r) = &renderer {
            log::info!("GPU: {}", r.adapter_summary());
        }
        let settings = Settings::load();
        if settings.light_theme {
            cc.egui_ctx.set_theme(Theme::Light);
        }
        let mut library = Library {
            mine_dir: formula::mine::dir(),
            rules_dir: crate::rules::mine::dir(),
            ..Library::default()
        };
        library.reload_mine();
        library.reload_rules();
        for folder in &settings.library_folders {
            library.add_folder(folder.clone());
        }
        let mut app = Self::build(
            settings,
            Settings::path(),
            library,
            Bookmarks::load(),
            (renderer, preview, gpu_error),
        );
        app.reduce_motion = system::reduce_motion();
        if let Some(file) = file {
            match entry {
                Some(entry) => app
                    .library
                    .open_and_apply(&file, Some(&entry), &mut app.doc),
                None => app.library.open_file(&file, &mut app.doc),
            }
        }
        if let Some((arg, step)) = demo {
            if notes {
                app.settings.demo_notes = true;
            }
            app.start_demo_at(demo::Source::from_arg(&arg), step);
            app.quit_after_demo = quit_after_demo;
        }
        app
    }

    /// The app around its parts, with no demo playing.
    fn build(
        settings: Settings,
        settings_path: Option<PathBuf>,
        library: Library,
        bookmarks: Bookmarks,
        gpu: (Option<CanvasRenderer>, Option<JuliaPreview>, Option<String>),
    ) -> Self {
        let (renderer, preview, gpu_error) = gpu;
        let doc = Document::default();
        let mut history = History::new(&doc);
        history.limit = settings.history_len();
        let mut view = CanvasState::new(settings.tool, settings.quality, settings.crosshair);
        view.overscan = crate::canvas::Overscan {
            margin: settings.overscan,
            deep: settings.overscan_deep,
        };
        view.part_labels = settings.part_labels;
        Self {
            dock: default_dock(settings.explain_on_open),
            doc,
            library,
            renderer,
            preview,
            gpu_error,
            canvas: CanvasInfo::default(),
            view,
            colors: ColorTools::default(),
            welcome: !settings.asked_for_fractint_folder,
            julia_preview: settings.julia_preview,
            settings,
            save: SaveDialog::default(),
            export: ExportDialog::default(),
            movie: MovieDialog::default(),
            evolver: Evolver::default(),
            history,
            bookmarks,
            pending_bookmark: None,
            show_keyboard: false,
            show_settings: false,
            type_picker: None,
            inspector_tab: InspectorTab::default(),
            focus_search: false,
            learn: Learn::default(),
            formula: FormulaEditor::default(),
            rules: crate::rules::RulesPanel::default(),
            rules_shown: false,
            stats: FrameStats::default(),
            player: None,
            player_source: None,
            live: None,
            quit_after_demo: false,
            attract: Attract::default(),
            attract_caption: None,
            reduce_motion: false,
            demo_picker: DemoPicker::default(),
            showcase_movie: ShowcaseMovie::default(),
            recorder: None,
            record_editor: None,
            demo_events: Vec::new(),
            settings_path,
            #[cfg(test)]
            test_clock: None,
            #[cfg(test)]
            test_gpu: false,
            #[cfg(test)]
            test_on_battery: None,
        }
    }

    /// The time History settles by.
    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(t) = self.test_clock {
            return t;
        }
        Instant::now()
    }

    /// Whether commands that render (bookmarks, saving, export) can run.
    fn has_gpu(&self) -> bool {
        #[cfg(test)]
        if self.test_gpu {
            return true;
        }
        self.renderer.is_some()
    }

    /// Plays a demo from its start (ending any demo playing first). A demo
    /// that does not load opens the picker on its errors instead.
    fn start_demo(&mut self, source: demo::Source) {
        self.start_demo_at(source, 0);
    }

    /// Plays a demo from step `first`.
    fn start_demo_at(&mut self, source: demo::Source, first: usize) {
        if self.player.is_some() {
            self.end_demo(Exit::Restore, Then::Nothing);
        }
        let started = source.load().and_then(|loaded| {
            Player::start(loaded, &mut host!(self), first).map_err(|message| {
                vec![ff_formats::demo::DemoError {
                    file: None,
                    line: 0,
                    column: 0,
                    message,
                }]
            })
        });
        match started {
            Ok(mut player) => {
                player.set_calmer(self.settings.calmer(self.reduce_motion));
                self.demo_picker.open = false;
                self.show_keyboard = false;
                self.show_settings = false;
                self.type_picker = None;
                self.welcome = false;
                if player.is_showcase() {
                    self.live = self
                        .renderer
                        .as_ref()
                        .map(|r| LiveStage::new(r.render_state()));
                    if self.live.is_some() {
                        // The clock waits at the start until the stage has
                        // warmed up; from then on the stage sets the limit
                        // every frame.
                        player.set_limit(Some(0.0));
                    }
                }
                self.player = Some(player);
                self.player_source = Some(source);
                self.demo_events.clear();
            }
            Err(errors) => self.demo_picker.show_errors(&source, errors),
        }
    }

    /// Plays the bundled Tour, from where it was left if it was.
    fn take_tour(&mut self) {
        let first = self.settings.tour_step.unwrap_or(0);
        self.start_demo_at(demo::Source::Bundled(TOUR), first);
    }

    /// Ends the demo playing: everything as it was, or with the view kept.
    fn end_demo(&mut self, exit: Exit, then: Then) {
        let Some(player) = self.player.take() else {
            return;
        };
        let tour = self.player_source.take() == Some(demo::Source::Bundled(TOUR));
        let resume = player.resume_step();
        if let Some(mut live) = self.live.take() {
            if let Some(r) = &self.renderer {
                live.release(r.render_state());
            }
        }
        player.finish(&mut host!(self), exit);
        self.demo_events.clear();
        // Help offers to resume a Tour left part way.
        if tour {
            self.settings.tour_step = resume;
        }
        // The demo's own changes may have reached the settings file.
        self.save_settings();
        match then {
            Then::Nothing => {}
            Then::Run(action) => {
                if self.enabled(action) {
                    self.run(action);
                }
            }
            Then::Start(source) => self.start_demo(source),
        }
    }

    /// Notes something a Tour step may be waiting for.
    fn demo_event(&mut self, event: demo::Event) {
        if self.player.as_ref().is_some_and(|p| !p.is_showcase()) {
            self.demo_events.push(event);
        }
    }

    /// Runs what Show me asked for, through the command table like any
    /// other command. Show me turns things on, never off.
    fn demo_requests(&mut self) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        for request in player.take_requests() {
            if self.is_on(request.action) == Some(true) || !self.enabled(request.action) {
                continue;
            }
            if let Some(at) = request.at {
                self.canvas.cursor = Some(at);
            }
            self.run(request.action);
        }
    }

    /// Does what the user asked the demo player.
    fn demo_commands(&mut self, commands: Vec<Command>) {
        for command in commands {
            let Some(player) = self.player.as_mut() else {
                return;
            };
            if let Some((exit, then)) = player.command(command, &mut host!(self)) {
                self.end_demo(exit, then);
            }
        }
    }

    /// Whether the demo playing can show the Notes panel: a Showcase on
    /// the live stage with notes in it (attract mode shows none).
    fn notes_offered(&self) -> bool {
        !self.attract.playing()
            && self
                .player
                .as_ref()
                .is_some_and(|p| p.is_showcase() && p.has_notes())
    }

    /// Whether a job is running that attract mode must not interrupt.
    fn busy(&self) -> bool {
        let rendering = self.renderer.as_ref().is_some_and(|r| {
            r.progress.is_some() || r.deep_status.as_ref().is_some_and(|d| !d.finished)
        });
        rendering
            || self.export.busy()
            || self.movie.busy()
            || self.showcase_movie.busy()
            || self.colors.cycling.playing
            || self.pending_bookmark.is_some()
            || self.recorder.is_some()
    }

    /// Whether a window or question is open over the canvas.
    fn dialog_open(&self) -> bool {
        self.show_settings
            || self.show_keyboard
            || self.type_picker.is_some()
            || self.demo_picker.open
            || self.welcome
            || self.save.is_open()
            || self.export.open
            || self.movie.open
            || self.showcase_movie.open
            || self.evolver.open
            || self.colors.editor_open
            || self.record_editor.is_some()
    }

    /// Attract mode's part of a frame: starts the Showcase when the app has
    /// been idle long enough, and ends it on any input (`input`, seen
    /// before the Showcase swallowed it).
    fn attract_frame(&mut self, ctx: &egui::Context, input: bool) {
        if !self.has_gpu() {
            return;
        }
        let (minimized, occluded) = ctx.input(|i| {
            let v = i.viewport();
            (v.minimized.unwrap_or(false), v.occluded.unwrap_or(false))
        });
        let activity = Activity {
            input,
            busy: self.busy(),
            dialog: self.dialog_open(),
            visible: !minimized && !occluded,
            demo: self.player.is_some(),
        };
        let now = self.now();
        #[cfg(test)]
        let test_battery = self.test_on_battery;
        let mut on_battery = || {
            #[cfg(test)]
            if let Some(b) = test_battery {
                return b;
            }
            system::on_battery()
        };
        match self
            .attract
            .update(now, activity, &self.settings, &mut on_battery)
        {
            Decision::Start => self.start_attract(),
            Decision::Stop => {
                self.attract_caption = None;
                self.end_demo(Exit::Restore, Then::Nothing);
            }
            Decision::Wait => {}
        }
        if let Some(wake) = self.attract.wake_in(now, &self.settings) {
            ctx.request_repaint_after(wake);
        }
    }

    /// Plays the Showcase round and round for attract mode.
    fn start_attract(&mut self) {
        let explain = !self.settings.attract_explained;
        if explain {
            // Before the demo's snapshot, so it is kept.
            self.settings.attract_explained = true;
            self.save_settings();
        }
        self.start_demo(demo::Source::Bundled(SHOWCASE));
        if let Some(player) = self.player.as_mut() {
            player.set_looping(true);
            if explain {
                self.attract_caption =
                    Some(self.now() + std::time::Duration::from_secs_f64(attract::EXPLAIN_SECONDS));
            }
        }
    }

    /// The first attract mode's explanation, at the top of the stage.
    fn attract_caption_ui(&mut self, ctx: &egui::Context) {
        let Some(until) = self.attract_caption else {
            return;
        };
        let left = until.saturating_duration_since(self.now()).as_secs_f64();
        if left <= 0.0 || !self.attract.playing() {
            self.attract_caption = None;
            return;
        }
        let alpha = (left / 0.5).min(1.0) as f32;
        let canvas = self.canvas.rect.unwrap_or(ctx.content_rect());
        egui::Area::new(egui::Id::unique("ff-attract-caption"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(egui::pos2(canvas.center().x, canvas.top() + 16.0))
            .interactable(false)
            .show(ctx, |ui| {
                ui.multiply_opacity(alpha);
                egui::Frame::new()
                    .fill(egui::Color32::from_black_alpha(170))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(attract::EXPLANATION)
                                .color(egui::Color32::from_gray(230))
                                .size(14.0),
                        );
                    });
            });
    }

    /// The Notes panel beside a Showcase's stage, sliding in and out (the
    /// stage shrinks beside it rather than being covered).
    fn notes_panel(&mut self, ui: &mut egui::Ui, stage: bool) {
        let on = stage && self.settings.demo_notes && self.notes_offered();
        let open = ui.ctx().animate_bool_with_time(
            egui::Id::unique("ff-demo-notes-open"),
            on,
            NOTES_SLIDE,
        );
        let Some(player) = &self.player else {
            return;
        };
        if open <= 0.0 || !stage {
            return;
        }
        let values = match &self.live {
            Some(live) => live.values(self.stats.ui_ms),
            None => self.live_values(),
        };
        if ui.ctx().content_rect().width() < notes::NARROW_WINDOW {
            // Over the stage (what the bars leave), see-through, at its
            // right edge.
            let stage = ui.available_rect_before_wrap();
            let width = (open * NOTES_WIDTH).min(stage.width());
            let size = egui::vec2(NOTES_WIDTH - 36.0, stage.height() - 32.0);
            egui::Area::new(egui::Id::unique("ff-demo-notes-over"))
                .fixed_pos(egui::pos2(stage.right() - width, stage.top()))
                .order(egui::Order::Middle)
                .show(ui.ctx(), |ui| {
                    ui.set_clip_rect(stage);
                    let r = notes::overlay_frame().show(ui, |ui| {
                        ui.set_min_size(size);
                        ui.set_max_size(size);
                        notes::contents(ui, player, &values);
                    });
                    anchors::record(ui.ctx(), "demo:notes", r.response.rect);
                });
            return;
        }
        egui::Panel::right("demo-notes")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(open * NOTES_WIDTH)
            .frame(notes::frame())
            .show(ui, |ui| {
                // Laid out at full width as it slides, so the text does
                // not reflow.
                ui.set_min_width(NOTES_WIDTH - 36.0);
                notes::contents(ui, player, &values);
                anchors::record(ui.ctx(), "demo:notes", ui.max_rect());
            });
    }

    /// The values demo text can show, as they are now.
    fn live_values(&self) -> demo::LiveValues {
        let mut v = demo::LiveValues::of(&self.doc);
        if let Some(r) = &self.renderer {
            v.precision = precision_name(r);
            v.dispatches = r.iterate_dispatches();
        }
        v.frame_ms = self.stats.ui_ms;
        v
    }

    /// Opens `path` in the Library, or in the Demo picker for a demo file.
    fn open_path(&mut self, path: &std::path::Path) {
        let is_demo = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ff_formats::demo::EXTENSION));
        if is_demo {
            self.demo_picker.add_file(path);
        } else {
            self.library.open_file(path, &mut self.doc);
        }
    }

    /// Asks for a folder and adds it to the Library and the settings.
    fn add_folder_dialog(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_title("Choose a folder of Fractint files")
            .pick_folder();
        if let Some(dir) = picked {
            self.add_folder(dir);
        }
    }

    fn add_folder(&mut self, dir: PathBuf) {
        self.library.add_folder(dir.clone());
        if !self.settings.library_folders.contains(&dir) {
            self.settings.library_folders.push(dir);
        }
        self.save_settings();
    }

    fn save_settings(&mut self) {
        let Some(path) = &self.settings_path else {
            return;
        };
        if let Err(e) = self.settings.save_to(path) {
            log::warn!("could not save settings: {e}");
        }
    }

    fn info(&mut self, text: impl Into<String>) {
        self.library.message = Some(Message::Info(text.into()));
    }

    fn library_action(&mut self, action: LibraryAction) {
        match action {
            LibraryAction::None => {}
            LibraryAction::AddFolder => self.add_folder_dialog(),
            LibraryAction::Reindex(dir) => {
                self.library.folders.retain(|f| f.root != dir);
                self.library.add_folder(dir);
            }
            LibraryAction::RemoveFolder(dir) => {
                self.library.folders.retain(|f| f.root != dir);
                self.settings.library_folders.retain(|f| *f != dir);
                self.save_settings();
            }
            LibraryAction::OpenBookmark(path) => {
                self.library.open_image_entry(&path, &mut self.doc);
            }
            LibraryAction::Guide(page) => self.learn.guide.show(Some(page)),
            LibraryAction::NewFormula(k) => {
                let dir = self.library.mine_dir.clone();
                self.formula.new_from_template(k, dir.as_deref());
                self.show_formula_editor();
            }
            LibraryAction::EditFormula(path, entry) => {
                match formula::mine::open(&path, Some(&entry)) {
                    Ok(b) => {
                        self.formula.open(b);
                        self.show_formula_editor();
                    }
                    Err(e) => self.library.message = Some(Message::Error(e)),
                }
            }
            LibraryAction::CopyBuiltin(name) => {
                if let Some(t) = ff_formula::builtins::find(name) {
                    // A copy of what is on the canvas keeps its view and
                    // parameters; another type opens first, then is copied.
                    if self.doc.builtin().map(|b| b.name) != Some(t.name) {
                        self.doc.set_builtin(t);
                    }
                    let dir = self.library.mine_dir.clone();
                    self.formula
                        .copy_builtin(t, &self.doc.params, dir.as_deref());
                    self.show_formula_editor();
                }
            }
            LibraryAction::CopyFormula { name, definition } => {
                let dir = self.library.mine_dir.clone();
                self.formula
                    .copy_formula(&name, &definition, false, dir.as_deref());
                self.show_formula_editor();
            }
            LibraryAction::EditRule(path, name) => match self.rules.open_file(&path, &name) {
                Ok(d) => {
                    if let Some(d) = d {
                        self.show_rule(d, false);
                    }
                    self.show_rules_panel();
                }
                Err(e) => self.library.message = Some(Message::Error(e)),
            },
            LibraryAction::CopyRule(r) => {
                self.library.apply(r.pick(), &mut self.doc);
                self.copy_rule();
            }
            LibraryAction::NewRule(kind) => self.new_rule(kind),
            LibraryAction::CopyIndexed(path, name) => {
                let copied = ff_formats::disk::read_text(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))
                    .and_then(|text| {
                        let f = ff_formula::FrmFile::parse(None, &text);
                        f.find(&name)
                            .map(|e| f.definition(e).to_string())
                            .ok_or_else(|| format!("no formula `{name}` in {}", path.display()))
                    });
                match copied {
                    Ok(definition) => {
                        let dir = self.library.mine_dir.clone();
                        self.formula
                            .copy_formula(&name, &definition, false, dir.as_deref());
                        self.show_formula_editor();
                    }
                    Err(e) => self.library.message = Some(Message::Error(e)),
                }
            }
        }
    }

    /// Opens the Rules panel's tab, if it is not open.
    fn show_rules_panel(&mut self) {
        match self.dock.find_tab(&Tab::Rules) {
            None => add_rules(&mut self.dock),
            Some(path) => {
                let _ = self.dock.set_active_tab(path);
            }
        }
    }

    /// Opens or closes the Rules panel's tab. Its rule stays open.
    fn toggle_rules_panel(&mut self) {
        if self.dock.find_tab(&Tab::Rules).is_some() {
            self.hide_rules_panel();
        } else {
            add_rules(&mut self.dock);
        }
    }

    fn hide_rules_panel(&mut self) {
        if let Some(path) = self.dock.find_tab(&Tab::Rules) {
            self.dock.remove_tab(path);
        }
        self.rules.focused = false;
    }

    /// Shows the Rules panel's rule on the canvas: in place of the same
    /// picture (keeping the view and Step mode's step), or as a new one.
    fn show_rule(&mut self, drawn: ff_core::drawn::Drawn, settled: bool) {
        let same_kind = matches!(
            (self.doc.drawn(), &drawn),
            (
                Some(ff_core::drawn::Drawn::LSystem { .. }),
                ff_core::drawn::Drawn::LSystem { .. }
            ) | (
                Some(ff_core::drawn::Drawn::Ifs { .. }),
                ff_core::drawn::Drawn::Ifs { .. }
            )
        );
        let same_name = |a: &ff_core::drawn::Drawn, b: &ff_core::drawn::Drawn| {
            use ff_core::drawn::Drawn;
            match (a, b) {
                (Drawn::LSystem { system: x, .. }, Drawn::LSystem { system: y, .. }) => {
                    x.name.eq_ignore_ascii_case(&y.name)
                }
                (Drawn::Ifs { system: x, .. }, Drawn::Ifs { system: y, .. }) => {
                    x.name.eq_ignore_ascii_case(&y.name)
                }
                _ => false,
            }
        };
        let follows = same_kind
            && (self.rules_shown || self.doc.drawn().is_some_and(|d| same_name(d, &drawn)));
        if follows {
            self.doc.edit_drawn(drawn);
            self.view.step.adopt(&mut self.doc, !settled);
        } else {
            self.doc.set_drawn(drawn);
        }
        self.rules_shown = true;
    }

    /// Edit a copy of the L-system or IFS on the canvas.
    fn copy_rule(&mut self) {
        let Some(drawn) = self.doc.drawn().cloned() else {
            return;
        };
        let dir = self.library.rules_dir.clone();
        if let Some(d) = self.rules.copy_of(&drawn, dir.as_deref()) {
            // The same picture under the copy's name.
            self.doc.edit_drawn(d);
            self.view.step.adopt(&mut self.doc, false);
            self.rules_shown = true;
        }
        self.show_rules_panel();
    }

    /// A new rule in the Rules panel, shown on the canvas.
    fn new_rule(&mut self, kind: crate::rules::Kind) {
        let dir = self.library.rules_dir.clone();
        if let Some(d) = self.rules.new_rule(kind, dir.as_deref()) {
            self.doc.set_drawn(d);
            self.rules_shown = true;
        }
        self.show_rules_panel();
    }

    /// Does what the Rules panel asks.
    fn rules_out(&mut self, out: crate::rules::RulesOut) {
        if let Some((d, settled)) = out.apply {
            self.show_rule(d, settled);
        }
        if out.saved {
            self.library.reload_rules();
        }
        if out.copy {
            self.copy_rule();
        }
        if let Some(kind) = out.new {
            self.new_rule(kind);
        }
        if out.close {
            self.hide_rules_panel();
        }
    }

    /// Asks about an unsaved rule before quitting.
    fn rules_confirm(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested())
            && self.rules.dirty()
            && !self.formula.quitting
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.rules.quitting = true;
            self.show_rules_panel();
        }
        if !self.rules.quitting {
            return;
        }
        let name = self
            .rules
            .buffer
            .as_ref()
            .map_or_else(String::new, |b| b.rule.name());
        let mut answer = None;
        egui::Window::new("Save your rule?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!(
                    "{name} has changes that are not saved in My rules."
                ));
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        answer = Some(0);
                    }
                    if ui.button("Don't save").clicked() {
                        answer = Some(1);
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(2);
                    }
                });
            });
        match answer {
            Some(0) => {
                let dir = self.library.rules_dir.clone();
                match self.rules.save(dir.as_deref()) {
                    Ok(_) => {
                        self.rules.quitting = false;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Err(e) => {
                        self.rules.status = Some((e, false));
                        self.rules.quitting = false;
                    }
                }
            }
            Some(1) => {
                self.rules.quitting = false;
                if let Some(b) = self.rules.buffer.as_mut() {
                    b.saved = b.rule.text();
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(_) => self.rules.quitting = false,
            None => {}
        }
    }

    /// Opens the formula editor's tab, if it is not open.
    fn show_formula_editor(&mut self) {
        if self.dock.find_tab(&Tab::Formula).is_none() {
            add_formula(&mut self.dock);
        } else if let Some(path) = self.dock.find_tab(&Tab::Formula) {
            let _ = self.dock.set_active_tab(path);
        }
    }

    /// Opens or closes the formula editor's tab. Its file stays open.
    fn toggle_formula_editor(&mut self) {
        if self.dock.find_tab(&Tab::Formula).is_some() {
            self.hide_formula_editor();
        } else {
            add_formula(&mut self.dock);
        }
    }

    /// Closes the formula editor's tab (its file stays open).
    fn hide_formula_editor(&mut self) {
        if let Some(path) = self.dock.find_tab(&Tab::Formula) {
            self.dock.remove_tab(path);
        }
        self.formula.focused = false;
    }

    /// Asks about unsaved formula changes before a switch or quitting.
    fn formula_confirm(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && self.formula.dirty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.formula.quitting = true;
            self.show_formula_editor();
        }
        let quitting = self.formula.quitting;
        let dir = self.library.mine_dir.clone();
        let (answer, saved) = self.formula.confirm_ui(ctx, dir.as_deref());
        if saved {
            self.library.reload_mine();
        }
        if quitting && answer == Confirmed::Proceed {
            self.formula.quitting = false;
            // Don't ask again on the way out.
            if let Some(b) = self.formula.buffer.as_mut() {
                b.saved = b.text.clone();
                if b.path.is_none() {
                    self.formula.buffer = None;
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Shows what the formula editor asks for.
    fn formula_out(&mut self, out: EditorOut) {
        if let Some(p) = out.preview {
            self.doc
                .preview_formula(p.program, p.file, &p.definition, p.keep_view);
            self.library.message = None;
        }
        if out.saved {
            self.library.reload_mine();
        }
        if out.close {
            self.hide_formula_editor();
        }
    }

    fn bookmark_action(&mut self, action: BookmarkAction) {
        match action {
            BookmarkAction::None => {}
            BookmarkAction::Open(path) => self.library.open_image_entry(&path, &mut self.doc),
            BookmarkAction::Add => self.run(Action::Bookmark),
            BookmarkAction::Remove(i) => {
                if let Err(e) = self.bookmarks.remove(i) {
                    self.library.message = Some(Message::Error(e));
                }
            }
        }
    }

    /// The first-run question: where is the user's Fractint folder?
    fn welcome_window(&mut self, ctx: &egui::Context) {
        if !self.welcome {
            return;
        }
        let mut answered = None;
        egui::Window::new("Welcome to Fractal Forge")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.label(
                    "Do you have a Fractint or Iterated Dynamics folder? Fractal Forge \
                     lists every .par, .frm, .map, .l and .ifs file in it in the Library, \
                     so your old images are a click away.",
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("📁 Choose my Fractint folder…").clicked() {
                        answered = Some(Welcome::Folder);
                    }
                    if ui.button("Not now").clicked() {
                        answered = Some(Welcome::NotNow);
                    }
                });
                if self.settings.offer_tour {
                    ui.add_space(6.0);
                    ui.separator();
                    ui.label(
                        "New to fractals, or to Fractal Forge? A short tour shows you around.",
                    );
                    let tour = ui.button("▶ Take the tour (8 min)");
                    anchors::record(ui.ctx(), "welcome:tour", tour.rect);
                    if tour.clicked() {
                        answered = Some(Welcome::Tour);
                    }
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("You can add folders later from the Library panel or Settings.")
                        .weak()
                        .small(),
                );
            });
        if let Some(answer) = answered {
            self.welcome = false;
            self.settings.asked_for_fractint_folder = true;
            self.save_settings();
            match answer {
                Welcome::Folder => self.add_folder_dialog(),
                Welcome::NotNow => {}
                Welcome::Tour => self.take_tour(),
            }
        }
    }

    fn reset_view(&mut self) {
        if self.doc.drawn().is_some() {
            self.doc.refit_drawn();
            return;
        }
        self.doc.frame_terms = crate::document::PLAIN_TERMS;
        self.doc.view = self.doc.home_view();
    }

    fn open_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            let path = file.path().to_path_buf();
            if path.as_os_str().is_empty() {
                continue;
            }
            if path.is_dir() {
                self.add_folder(path);
            } else {
                self.open_path(&path);
            }
        }
    }

    fn zoom_centre(&mut self, factor: f64) {
        let c = self.doc.view.center;
        self.doc.view.zoom_about(c, factor);
    }

    fn open_dialog(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_title("Open a Fractint file or a saved image")
            .add_filter(
                "Fractint files, images and demos",
                &[
                    "par", "frm", "map", "png", "l", "ifs", "ffdemo", "PAR", "FRM", "MAP", "PNG",
                    "L", "IFS", "FFDEMO",
                ],
            )
            .add_filter("All files", &["*"])
            .pick_file();
        if let Some(path) = picked {
            self.open_path(&path);
        }
    }

    /// Runs a command from the menu, the toolbar or the keyboard.
    fn run(&mut self, action: Action) {
        self.demo_event(demo::Event::Action(action));
        if matches!(action, Action::Undo | Action::Redo) {
            self.demo_event(demo::Event::HistoryUsed);
        }
        match action {
            Action::Open => self.open_dialog(),
            Action::SavePar => self.save.open_for(&self.doc, &self.settings),
            Action::SaveImage => {
                if let Some(m) =
                    save_image_dialog(&self.doc, self.renderer.as_ref(), &mut self.settings)
                {
                    self.info(m);
                }
            }
            Action::Export => self.export.show(),
            Action::ExportMovie => self.movie.show(&self.doc),
            Action::Evolver => self.evolver.toggle(
                &self.doc,
                self.renderer.as_ref().map(CanvasRenderer::render_state),
            ),
            Action::Bookmark => {
                let name = self.bookmarks.unique_name(&self.doc.suggested_name());
                self.pending_bookmark = Some((name, self.doc.clone()));
            }
            Action::Settings => self.show_settings = !self.show_settings,
            Action::Undo => self.history.undo(&mut self.doc),
            Action::Redo => self.history.redo(&mut self.doc),
            Action::Search => self.focus_search = true,
            Action::ToolBox => self.set_tool(Tool::Box),
            Action::ToolClick => self.set_tool(Tool::Click),
            Action::ToolPan => self.set_tool(Tool::Pan),
            Action::ToolProbe => self.choose_probe(),
            Action::ZoomIn => self.zoom_centre(2.0),
            Action::ZoomOut => self.zoom_centre(0.5),
            Action::ZoomBoxIn => self.view.zoom_box_smaller(),
            Action::ZoomBoxOut => self.view.zoom_box_larger(&mut self.doc),
            Action::ResetView => self.reset_view(),
            Action::JuliaToggle => {
                // The preview shows the probe's Julia set: Space opens that.
                let at = self.probe_julia_point().or(self.canvas.cursor);
                self.doc.toggle_julia(at);
            }
            Action::JuliaPreview => {
                self.julia_preview = !self.julia_preview;
                self.settings.julia_preview = self.julia_preview;
                self.save_settings();
            }
            Action::Orbits => self.view.orbits = !self.view.orbits,
            Action::Crosshair => {
                self.view.crosshair = !self.view.crosshair;
                self.settings.crosshair = self.view.crosshair;
                self.save_settings();
            }
            Action::Explain => self.toggle_explain(),
            Action::FormulaEditor => self.toggle_formula_editor(),
            Action::RulesPanel => self.toggle_rules_panel(),
            Action::NewFormula => {
                if self.formula.buffer.is_some() {
                    let dir = self.library.mine_dir.clone();
                    self.formula
                        .new_from_template(TEMPLATE_BLANK, dir.as_deref());
                }
                self.show_formula_editor();
            }
            Action::PartLabels => {
                self.view.part_labels = !self.view.part_labels;
                self.settings.part_labels = self.view.part_labels;
                self.save_settings();
            }
            Action::Glossary => self.learn.glossary.toggle(),
            Action::FieldGuide => {
                if self.learn.guide.open {
                    self.learn.guide.open = false;
                } else {
                    self.learn.guide.show(
                        learn::guide::page_for_doc(&self.doc)
                            .filter(|_| self.learn.guide.shown.is_none()),
                    );
                }
            }
            Action::ProbeBack => {
                let now = self.now();
                self.view.probe.back(now);
            }
            Action::ProbeForward => {
                let now = self.now();
                self.view.probe.forward(now);
            }
            Action::ProbePlay => {
                let now = self.now();
                self.view.probe.play_pause(now);
            }
            Action::ProbeJulia => self.view.probe.julia = !self.view.probe.julia,
            Action::ProbeClear => self.view.probe.clear(),
            Action::StepMode => self.toggle_step(),
            Action::CyclePlay => self.colors.toggle_cycling(),
            Action::RenderQuality => {
                self.view.quality = self.view.quality.toggled();
                self.settings.quality = self.view.quality;
                self.save_settings();
            }
            Action::Precision => {
                self.doc.precision = match self.doc.precision {
                    None => Some(PrecisionMode::F32),
                    Some(PrecisionMode::F32) => Some(PrecisionMode::PerturbationF32),
                    Some(PrecisionMode::PerturbationF32) => {
                        Some(PrecisionMode::PerturbationFloatExp)
                    }
                    Some(_) => None,
                }
            }
            Action::ChooseType => {
                self.type_picker = match self.type_picker {
                    Some(_) => None,
                    None => Some(String::new()),
                }
            }
            Action::TabParameters => self.inspector_tab = InspectorTab::Parameters,
            Action::TabLocation => self.inspector_tab = InspectorTab::Location,
            Action::TabColoring => self.inspector_tab = InspectorTab::Coloring,
            Action::TabPalette => self.inspector_tab = InspectorTab::Palette,
            Action::Theme => {
                self.settings.light_theme = !self.settings.light_theme;
                self.save_settings();
            }
            Action::Keyboard => self.show_keyboard = !self.show_keyboard,
            Action::Demos => self.demo_picker.toggle(),
            Action::RecordDemo => self.toggle_recording(),
            Action::MarkStep => {
                let now = self.now();
                if let Some(r) = self.recorder.as_mut() {
                    r.mark(&self.doc, &self.colors.cycling, now);
                    let n = r.steps_so_far();
                    self.info(format!("Step {n} starts here"));
                }
            }
        }
    }

    /// Starts recording a demo, or stops and opens the step editor.
    fn toggle_recording(&mut self) {
        let now = self.now();
        if let Some(r) = self.recorder.take() {
            let recording = r.stop(&self.doc, &self.colors.cycling, now);
            self.record_editor = Some(RecordEditor::new(&recording));
            // The editor takes over from the note about recording.
            if matches!(&self.library.message, Some(Message::Info(t)) if t == RECORDING_NOTE) {
                self.library.message = None;
            }
            return;
        }
        if self.player.is_some() || self.record_editor.is_some() {
            return;
        }
        self.recorder = Some(Recorder::start(&self.doc, &self.colors.cycling, now));
        self.info(RECORDING_NOTE);
    }

    /// The step editor's window, and what its buttons did.
    fn record_editor_ui(&mut self, ctx: &egui::Context) {
        let Some(editor) = self.record_editor.as_mut() else {
            return;
        };
        match editor.ui(ctx) {
            EditorAction::None => {}
            EditorAction::Discarded => {
                self.record_editor = None;
                self.info("The recording was thrown away");
            }
            EditorAction::Saved(path) => self.recording_saved(&path),
        }
    }

    /// A saved recording opens in the Demo picker.
    fn recording_saved(&mut self, path: &std::path::Path) {
        self.record_editor = None;
        self.demo_picker.add_file(path);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.info(format!(
            "Saved {name} and its scenes; it is in the Demo picker"
        ));
    }

    /// Asks for a demo file and opens it in the picker.
    fn open_demo_dialog(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_title("Open a demo")
            .add_filter("Fractal Forge demos", &["ffdemo", "FFDEMO"])
            .pick_file();
        if let Some(path) = picked {
            self.demo_picker.add_file(&path);
        }
    }

    /// Keeps the Explain panel's text about the view on screen: worked out
    /// again once the view has settled, and the map's renderer made when it
    /// is first needed.
    fn follow_view(&mut self, ctx: &egui::Context, now: Instant) {
        if !self.explain_open() {
            return;
        }
        let subject = learn::subject(&self.doc, self.view.size);
        self.learn.explain.observe(subject, now);
        if self.learn.explain.unsettled() {
            ctx.request_repaint_after(crate::history::SETTLE);
        }
        if self.learn.explain.opacity(now, false) < 1.0 {
            ctx.request_repaint();
        }
        if self.learn.cmap.is_none() && learn::map_doc(&self.doc).is_some() {
            if let Some(r) = &self.renderer {
                self.learn.cmap = Some(learn::CMap::new(r.render_state()));
            }
        }
    }

    /// What was done in the Explain panel.
    fn learn_action(&mut self, out: PanelOut) {
        if let Some(term) = out.glossary {
            self.learn.glossary.show_term(term.as_deref());
        }
        if out.probe {
            self.run(Action::ToolProbe);
        }
        if out.guide {
            self.learn.guide.show(learn::guide::page_for_doc(&self.doc));
        }
        if out.settings_changed {
            self.save_settings();
        }
    }

    /// What was done in the Field guide.
    fn guide_action(&mut self, out: learn::guide::GuideOut) {
        if let Some(term) = out.term {
            self.learn.glossary.show_term(Some(&term));
        }
        if let Some(doc) = out.load {
            // History keeps the view it replaces: Undo goes back.
            self.doc = doc;
            self.view.probe = Default::default();
        }
        if let Some(e) = out.error {
            self.library.message = Some(Message::Error(e));
        }
        if out.settings_changed {
            self.save_settings();
        }
    }

    /// Opens or closes the Explain panel.
    fn toggle_explain(&mut self) {
        match self.dock.find_tab(&Tab::Explain) {
            Some(path) => {
                self.dock.remove_tab(path);
                self.learn.explain.reset();
            }
            None => add_explain(&mut self.dock),
        }
    }

    /// Whether the Explain panel is in the layout.
    fn explain_open(&self) -> bool {
        self.dock.find_tab(&Tab::Explain).is_some()
    }

    fn set_tool(&mut self, tool: Tool) {
        self.view.tool = tool;
        self.settings.tool = tool;
        self.save_settings();
    }

    /// The Probe tool. It is not saved as the mouse tool: the next start
    /// has the usual one. With no probe yet, the probe starts at the centre
    /// of the view, so the keyboard alone can use it.
    fn choose_probe(&mut self) {
        self.view.tool = Tool::Probe;
        if !self.view.probe.pinned() && self.doc.drawn().is_none() {
            let now = self.now();
            let calm = self.settings.calmer(self.reduce_motion);
            let at = self.doc.precise_center.clone();
            self.view.probe.pin(at, calm, now);
        }
    }

    /// Opens Step mode on the picture (the probe goes: they share keys), or
    /// leaves it.
    fn toggle_step(&mut self) {
        if self.view.step.is_open() {
            self.view.step.close(&mut self.doc);
        } else {
            self.view.probe.clear();
            let now = self.now();
            let calm = self.settings.calmer(self.reduce_motion);
            self.view.step.open(&mut self.doc, calm, now);
            // The rules beside the steps they make.
            if self.view.step.is_lsystem() || self.view.step.is_ifs() {
                self.show_rules_panel();
            }
        }
    }

    /// Step mode's keys while it is open: `,` `.` step, Enter plays,
    /// Home and End go to the first and last step, Esc leaves. Returns the
    /// commands whose keys it took.
    fn step_keys(&mut self, ctx: &egui::Context) -> Vec<Action> {
        if !self.view.step.is_open() || ctx.egui_wants_keyboard_input() {
            return Vec::new();
        }
        use crate::stepper::Pressed;
        let now = self.now();
        let pressed = ctx.input_mut(|i| {
            let none = egui::Modifiers::NONE;
            [
                (egui::Key::Comma, Some(Pressed::Back)),
                (egui::Key::Period, Some(Pressed::Forward)),
                (egui::Key::Enter, Some(Pressed::Play)),
                (egui::Key::Home, Some(Pressed::Start)),
                (egui::Key::End, Some(Pressed::End)),
                (egui::Key::Escape, None),
            ]
            .into_iter()
            .filter(|(k, _)| i.consume_key(none, *k))
            .map(|(_, p)| p)
            .collect::<Vec<_>>()
        });
        for p in pressed {
            match p {
                Some(p) => self.view.step.press(&mut self.doc, p, now),
                None => self.view.step.close(&mut self.doc),
            }
        }
        // Home is Reset view, and Esc and Enter the zoom box's, otherwise.
        let mut taken = PROBE_KEYS.to_vec();
        taken.push(Action::ResetView);
        taken
    }

    /// Whether a toggle-like command is on, for checked menu entries and
    /// highlighted buttons.
    fn is_on(&self, action: Action) -> Option<bool> {
        Some(match action {
            Action::ToolBox => self.view.tool == Tool::Box,
            Action::ToolClick => self.view.tool == Tool::Click,
            Action::ToolPan => self.view.tool == Tool::Pan,
            Action::JuliaPreview => self.julia_preview,
            Action::Orbits => self.view.orbits,
            Action::Crosshair => self.view.crosshair,
            Action::Explain => self.explain_open(),
            Action::FormulaEditor => self.dock.find_tab(&Tab::Formula).is_some(),
            Action::RulesPanel => self.dock.find_tab(&Tab::Rules).is_some(),
            Action::PartLabels => self.view.part_labels,
            Action::ToolProbe => self.view.tool == Tool::Probe,
            Action::ProbePlay => self.view.probe.stepper.playing,
            Action::StepMode => self.view.step.is_open(),
            Action::ProbeJulia => self.view.probe.julia,
            Action::CyclePlay => self.colors.cycling.playing,
            Action::RenderQuality => self.view.quality == crate::canvas::Quality::Half,
            Action::TabParameters => self.inspector_tab == InspectorTab::Parameters,
            Action::TabLocation => self.inspector_tab == InspectorTab::Location,
            Action::TabColoring => self.inspector_tab == InspectorTab::Coloring,
            Action::TabPalette => self.inspector_tab == InspectorTab::Palette,
            Action::RecordDemo => self.recorder.is_some(),
            _ => return None,
        })
    }

    /// Whether a command can run now.
    fn enabled(&self, action: Action) -> bool {
        match action {
            // Step mode makes one Undo step when it is left.
            Action::Undo => !self.view.step.is_open() && self.history.can_undo(&self.doc),
            Action::Redo => !self.view.step.is_open() && self.history.can_redo(),
            Action::StepMode => self.view.step.is_open() || step::offered(&self.doc),
            Action::JuliaToggle => self.doc.counterpart().is_some(),
            Action::Export | Action::SaveImage | Action::Bookmark => self.has_gpu(),
            Action::RecordDemo => {
                self.recorder.is_some() || (self.player.is_none() && self.record_editor.is_none())
            }
            Action::MarkStep => self.recorder.is_some(),
            Action::ToolProbe => self.doc.drawn().is_none(),
            Action::ProbeBack | Action::ProbeForward | Action::ProbePlay | Action::ProbeClear => {
                self.view.probe.pinned()
            }
            Action::ProbeJulia => self.view.probe.pinned() && probe_view::julia_offered(&self.doc),
            _ => true,
        }
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut chosen = None;
        let mut tour = false;
        let mut showcase = false;
        egui::MenuBar::new().ui(ui, |ui| {
            for menu in Menu::ALL {
                let shown = ui.menu_button(menu.title(), |ui| {
                    for a in ACTIONS.iter().filter(|a| a.menu == menu) {
                        let keys = actions::keys_text(ui.ctx(), a);
                        let label = match self.is_on(a.action) {
                            Some(true) => format!("✔ {}", a.label),
                            Some(false) => format!("    {}", a.label),
                            None => a.label.to_string(),
                        };
                        let button = egui::Button::new(label).shortcut_text(keys);
                        if ui
                            .add_enabled(self.enabled(a.action), button)
                            .on_hover_text(a.help)
                            .clicked()
                        {
                            chosen = Some(a.action);
                            ui.close();
                        }
                    }
                    if menu == Menu::File {
                        ui.separator();
                        if ui.button("Add a Fractint folder…").clicked() {
                            ui.close();
                            self.add_folder_dialog();
                        }
                    }
                    if menu == Menu::Help {
                        ui.separator();
                        let label = match self.settings.tour_step {
                            Some(_) => "Resume the tour",
                            None => "Take the tour",
                        };
                        if ui
                            .button(label)
                            .on_hover_text(
                                "An interactive walk through Fractal Forge, about 8 minutes",
                            )
                            .clicked()
                        {
                            ui.close();
                            tour = true;
                        }
                        if ui
                            .button("Play the showcase")
                            .on_hover_text(
                                "A hands-free show of what the engine can do, about 3 minutes",
                            )
                            .clicked()
                        {
                            ui.close();
                            showcase = true;
                        }
                    }
                });
                anchors::record(
                    ui.ctx(),
                    format!("menu:{}", menu.title()),
                    shown.response.rect,
                );
            }
        });
        if tour {
            self.take_tour();
        }
        if showcase {
            self.start_demo(demo::Source::Bundled(SHOWCASE));
        }
        chosen
    }

    /// A toolbar button for `action` showing `icon`, with its name and keys
    /// in the tooltip.
    fn tool_button(&self, ui: &mut egui::Ui, action: Action, icon: &str) -> bool {
        let a = actions::info(action);
        let keys = actions::keys_text(ui.ctx(), a);
        let tip = if keys.is_empty() {
            format!("{}\n{}", a.label, a.help)
        } else {
            format!("{} ({keys})\n{}", a.label, a.help)
        };
        let selected = self.is_on(action).unwrap_or(false);
        let button = egui::Button::new(icon).selected(selected);
        let r = ui
            .add_enabled(self.enabled(action), button)
            .on_hover_text(tip);
        anchors::record_action(ui.ctx(), action, r.rect);
        r.clicked()
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut chosen = None;
        ui.horizontal_centered(|ui| {
            ui.label(RichText::new("Fractal Forge").strong());
            ui.separator();
            if self.tool_button(ui, Action::Open, "📂 Open") {
                chosen = Some(Action::Open);
            }
            let save = ui.menu_button("💾 Save", |ui| {
                for a in [Action::SavePar, Action::SaveImage] {
                    let info = actions::info(a);
                    let keys = actions::keys_text(ui.ctx(), info);
                    if ui
                        .add(egui::Button::new(info.label).shortcut_text(keys))
                        .on_hover_text(info.help)
                        .clicked()
                    {
                        chosen = Some(a);
                        ui.close();
                    }
                }
            });
            anchors::record_action(ui.ctx(), Action::SavePar, save.response.rect);
            anchors::record_action(ui.ctx(), Action::SaveImage, save.response.rect);
            let groups: [&[(Action, &str)]; 6] = [
                &[(Action::Export, "📤"), (Action::Bookmark, "⭐")],
                &[(Action::Undo, "⟲"), (Action::Redo, "⟳")],
                &[
                    (Action::ToolBox, "⬚"),
                    (Action::ToolClick, "🔍"),
                    (Action::ToolPan, "✋"),
                    (Action::ToolProbe, "📍"),
                    (Action::ZoomIn, "＋"),
                    (Action::ZoomOut, "－"),
                    (Action::ResetView, "🏠"),
                ],
                &[
                    (Action::JuliaToggle, "⇄ Julia"),
                    (Action::JuliaPreview, "🗗"),
                    (Action::Orbits, "〰"),
                ],
                &[(Action::CyclePlay, "🎨"), (Action::RenderQuality, "½")],
                &[(Action::Explain, "💡"), (Action::StepMode, "⏵ Step")],
            ];
            for group in groups {
                ui.separator();
                for &(action, icon) in group {
                    if actions::info(action).toolbar && self.tool_button(ui, action, icon) {
                        chosen = Some(action);
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let keys = ui.button("⌨").on_hover_text("Keyboard (F1 or ?)");
                anchors::record_action(ui.ctx(), Action::Keyboard, keys.rect);
                if keys.clicked() {
                    chosen = Some(Action::Keyboard);
                }
                let dark = ui.ctx().theme() == Theme::Dark;
                let label = if dark { "☀" } else { "☾" };
                let theme = ui.button(label).on_hover_text("Light or dark theme");
                anchors::record_action(ui.ctx(), Action::Theme, theme.rect);
                if theme.clicked() {
                    chosen = Some(Action::Theme);
                }
            });
        });
        chosen
    }

    /// While recording: a red dot, the time, the steps so far, and Mark
    /// and Stop. Returns the command a button asks for.
    fn recording_status(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let r = self.recorder.as_ref()?;
        let seconds = r.seconds(self.now()) as u64;
        let steps = r.steps_so_far();
        let mut chosen = None;
        let red = egui::Color32::from_rgb(230, 60, 60);
        let shown = ui.horizontal(|ui| {
            ui.label(RichText::new("●").color(red));
            ui.label(
                RichText::new(format!(
                    "REC {}:{:02} · {steps} step{}",
                    seconds / 60,
                    seconds % 60,
                    if steps == 1 { "" } else { "s" }
                ))
                .monospace()
                .color(red),
            );
            let ctx = ui.ctx().clone();
            let keys = |a: Action| actions::keys_text(&ctx, actions::info(a));
            if ui
                .small_button("Mark")
                .on_hover_text(format!(
                    "A new step starts here ({})",
                    keys(Action::MarkStep)
                ))
                .clicked()
            {
                chosen = Some(Action::MarkStep);
            }
            if ui
                .small_button("Stop")
                .on_hover_text(format!(
                    "Stop, then edit and save the steps ({})",
                    keys(Action::RecordDemo)
                ))
                .clicked()
            {
                chosen = Some(Action::RecordDemo);
            }
        });
        anchors::record(ui.ctx(), "status:recording", shown.response.rect);
        ui.separator();
        chosen
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let mono = |s: String| RichText::new(s).monospace();
        let ctx = ui.ctx().clone();
        if let (Some(live), Some(r)) = (&self.live, &self.renderer) {
            showcase_status_bar(ui, live, r, &self.stats);
            return;
        }
        ui.horizontal_centered(|ui| {
            if let Some(a) = self.recording_status(ui) {
                self.run(a);
            }
            let r = match self.canvas.cursor {
                Some(c) => ui.label(mono(format!("x {:+.10}  y {:+.10}", c.re, c.im))),
                None => ui.label(mono("x —  y —".to_owned())),
            };
            anchors::record(&ctx, "status:position", r.rect);
            ui.separator();
            let r = ui.label(mono(format!("mag 10^{:.2}", self.doc.view.mag_exponent())));
            anchors::record(&ctx, "status:mag", r.rect);
            ui.separator();
            let r = ui.label(mono(format!("iter {}", self.doc.max_iter())));
            anchors::record(&ctx, "status:iterations", r.rect);
            ui.separator();
            if let Some(r) = &self.renderer {
                let p = precision_menu(ui, r, &mut self.doc);
                anchors::record(&ctx, "status:precision", p.rect);
                ui.separator();
                let progress = match (&r.deep_status, r.progress) {
                    (Some(d), _) if !d.finished => Some(d.progress),
                    (_, Some(p)) => Some(p),
                    _ => None,
                };
                let shown = match progress {
                    Some(p) => ui.label(mono(format!("rendering {:>3.0}%", p * 100.0))),
                    None => match r.last_render_s {
                        Some(s) if s >= 0.1 => ui.label(mono(format!("done in {s:.2} s"))),
                        _ => ui.label(mono("done".to_owned())),
                    },
                };
                anchors::record(&ctx, "status:render", shown.rect);
                ui.separator();
                let gpu = r
                    .last_gpu_ms
                    .map_or("—".to_owned(), |ms| format!("{ms:.1}"));
                ui.label(mono(format!(
                    "frame {:.1} ms · gpu {gpu} ms",
                    self.stats.ui_ms.max(0.0)
                )))
                .on_hover_text(format!(
                    "Interface time per frame (slowest in the last second: {:.1} ms), and GPU \
                     time of the last batch or recolor. Images render a batch per frame, sized \
                     to keep frames under 16 ms. Iterate passes so far: {}; recoloring and \
                     cycling add none.",
                    self.stats.shown_worst_ms,
                    r.iterate_dispatches()
                ));
                ui.separator();
                let [w, h] = r.rendered_size;
                ui.label(mono(format!("{w}×{h}")));
                // Shortened to the room left (the recording readout takes
                // some), rather than drawn over the fields before it.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let gpu = format!("GPU: {}", r.adapter_summary());
                    ui.add(egui::Label::new(mono(gpu.clone())).truncate())
                        .on_hover_text(gpu);
                });
            }
        });
    }

    /// The keyboard sheet (Help > Keyboard).
    fn keyboard_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_keyboard;
        // One grid for every section, so the columns line up throughout.
        egui::Window::new("Keyboard")
            .open(&mut open)
            .default_size([760.0, 620.0])
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        "Every command, its keys, and Fractint's own key where it had one.",
                    )
                    .weak(),
                );
                ui.add_space(4.0);
                egui::Grid::new("keyboard-sheet")
                    .num_columns(3)
                    .striped(true)
                    .spacing([14.0, 4.0])
                    .show(ui, |ui| {
                        for menu in Menu::ALL {
                            ui.label(RichText::new(menu.title()).strong());
                            ui.end_row();
                            for a in ACTIONS.iter().filter(|a| a.menu == menu) {
                                ui.label(a.label.trim_end_matches('…'));
                                let modern = a
                                    .shortcut
                                    .map(|s| actions::shortcut_text(ctx, &s))
                                    .unwrap_or_default();
                                let classic = a
                                    .classic
                                    .map(|s| actions::shortcut_text(ctx, &s))
                                    .unwrap_or_default();
                                let keys = match (modern.is_empty(), classic.is_empty()) {
                                    (false, false) => format!("{modern}  ·  {classic}"),
                                    (false, true) => modern,
                                    _ => classic,
                                };
                                ui.label(RichText::new(keys).monospace());
                                ui.label(RichText::new(a.help).weak());
                                ui.end_row();
                            }
                        }
                        ui.label(RichText::new("Mouse, trackpad and other keys").strong());
                        ui.end_row();
                        for (what, how) in [
                            ("Zoom at the pointer", "Mouse wheel, pinch, Cmd/Ctrl+scroll"),
                            ("Pan", "Right-drag, two-finger scroll, arrows, or left-drag with the pan tool"),
                            ("Zoom box", "Left-drag (box tool); Option/Alt+drag zooms out"),
                            ("Zoom in / out 2×", "Double-click / right double-click"),
                            ("Keyboard zoom box", "PgUp smaller, PgDn larger, arrows move, Enter in, Cmd/Ctrl+Enter out, Esc"),
                            ("While cycling", "+/- direction, arrows speed, Enter random palette, Shift+Enter banded, Esc stop"),
                            ("Library search", "Up/Down choose, Enter open"),
                            ("Open an entry", "Click it, or drag it onto the canvas"),
                        ] {
                            ui.label(what);
                            ui.label("");
                            ui.label(RichText::new(how).weak());
                            ui.end_row();
                        }
                    });
            });
        self.show_keyboard = open;
    }

    /// The settings window.
    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        let mut changed = false;
        let mut remove = None;
        let mut add = false;
        egui::Window::new("Settings")
            .open(&mut open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .default_width(420.0)
            .show(ctx, |ui| {
                egui::Grid::new("settings")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Theme");
                        ui.horizontal(|ui| {
                            changed |= ui
                                .radio_value(&mut self.settings.light_theme, false, "Dark")
                                .changed();
                            changed |= ui
                                .radio_value(&mut self.settings.light_theme, true, "Light")
                                .changed();
                        });
                        ui.end_row();
                        ui.label("Render quality");
                        ui.horizontal(|ui| {
                            for q in [crate::canvas::Quality::Full, crate::canvas::Quality::Half] {
                                changed |= ui
                                    .radio_value(&mut self.view.quality, q, q.label())
                                    .changed();
                            }
                        });
                        ui.end_row();
                        ui.label("Render ahead of a pan").on_hover_text(
                            "A margin rendered around the canvas after the image, so \
                                 the start of a drag shows pixels already there",
                        );
                        ui.horizontal(|ui| {
                            for m in crate::canvas::OVERSCAN_CHOICES {
                                let label = if m == 0 {
                                    "Off".to_owned()
                                } else {
                                    format!("{m} px")
                                };
                                changed |= ui
                                    .radio_value(&mut self.view.overscan.margin, m, label)
                                    .changed();
                            }
                            changed |= ui
                                .checkbox(&mut self.view.overscan.deep, "Deep zoom too")
                                .on_hover_text("Adds 15 to 30% to every deep-zoom image")
                                .changed();
                        });
                        ui.end_row();
                        ui.label("Left-drag on the canvas");
                        ui.horizontal(|ui| {
                            for t in [Tool::Box, Tool::Click, Tool::Pan] {
                                changed |=
                                    ui.radio_value(&mut self.view.tool, t, t.label()).changed();
                            }
                        });
                        ui.end_row();
                        ui.label("Canvas");
                        ui.vertical(|ui| {
                            changed |= ui.checkbox(&mut self.view.crosshair, "Crosshair").changed();
                            changed |= ui
                                .checkbox(&mut self.julia_preview, "Julia preview")
                                .changed();
                            changed |= ui
                                .checkbox(
                                    &mut self.view.part_labels,
                                    "Label the parts of the Mandelbrot set",
                                )
                                .changed();
                        });
                        ui.end_row();
                        ui.label("Explain panel");
                        changed |= ui
                            .checkbox(
                                &mut self.settings.explain_on_open,
                                "Show it when the app opens",
                            )
                            .on_hover_text(
                                "The panel that explains what is on screen. View > Explain \
                                 panel opens and closes it at any time.",
                            )
                            .changed();
                        ui.end_row();
                        ui.label("Demos");
                        ui.vertical(|ui| {
                            changed |= ui
                                .checkbox(
                                    &mut self.settings.offer_tour,
                                    "Offer the tour on first run",
                                )
                                .changed();
                            ui.horizontal(|ui| {
                                changed |= ui
                                    .checkbox(
                                        &mut self.settings.attract,
                                        "Play the showcase when idle for",
                                    )
                                    .on_hover_text(
                                        "Attract mode: after this long with no input, no job \
                                         running and no window open, the showcase plays until \
                                         you touch the mouse or keyboard. Not on battery power.",
                                    )
                                    .changed();
                                let mut minutes = self.settings.attract_minutes.clamp(1, 60);
                                if ui
                                    .add_enabled(
                                        self.settings.attract,
                                        egui::DragValue::new(&mut minutes)
                                            .range(1..=60)
                                            .suffix(" min"),
                                    )
                                    .changed()
                                {
                                    self.settings.attract_minutes = minutes;
                                    changed = true;
                                }
                            });
                            let mut calmer = self.settings.calmer(self.reduce_motion);
                            if ui
                                .checkbox(&mut calmer, "Calmer demos")
                                .on_hover_text(
                                    "The showcase at half speed: slower camera moves and color \
                                     cycling, and crossfades instead of cuts. On by default when \
                                     the system's Reduce motion is on.",
                                )
                                .changed()
                            {
                                self.settings.calmer_demos = Some(calmer);
                                changed = true;
                            }
                            if self.settings.calmer_demos.is_none() && self.reduce_motion {
                                ui.label(
                                    RichText::new("On because Reduce motion is on")
                                        .weak()
                                        .small(),
                                );
                            }
                            changed |= ui
                                .checkbox(
                                    &mut self.settings.demo_notes,
                                    "Notes beside the showcase (N)",
                                )
                                .changed();
                        });
                        ui.end_row();
                        ui.label("Undo history");
                        let mut len = self.settings.history_len();
                        if ui
                            .add(
                                egui::DragValue::new(&mut len)
                                    .range(10..=10_000)
                                    .suffix(" views"),
                            )
                            .changed()
                        {
                            self.settings.history_limit = len;
                            self.history.limit = len;
                            changed = true;
                        }
                        ui.end_row();
                    });
                ui.separator();
                ui.label(RichText::new("Library folders").strong());
                if self.settings.library_folders.is_empty() {
                    ui.label(RichText::new("None yet.").weak());
                }
                for (i, dir) in self.settings.library_folders.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button("✕").on_hover_text("Remove").clicked() {
                            remove = Some(i);
                        }
                        ui.label(dir.display().to_string());
                    });
                }
                if ui.button("➕ Add folder…").clicked() {
                    add = true;
                }
                ui.separator();
                if ui.button("Ask about my Fractint folder again").clicked() {
                    self.welcome = true;
                }
                if let Some(path) = Settings::path() {
                    ui.label(
                        RichText::new(format!("Settings file: {}", path.display()))
                            .weak()
                            .small(),
                    );
                }
            });
        self.show_settings = open;
        if changed {
            self.settings.quality = self.view.quality;
            self.settings.overscan = self.view.overscan.margin;
            self.settings.overscan_deep = self.view.overscan.deep;
            if self.view.tool != Tool::Probe {
                self.settings.tool = self.view.tool;
            }
            self.settings.crosshair = self.view.crosshair;
            self.settings.julia_preview = self.julia_preview;
            self.settings.part_labels = self.view.part_labels;
            self.save_settings();
        }
        if let Some(i) = remove {
            let dir = self.settings.library_folders[i].clone();
            self.library_action(LibraryAction::RemoveFolder(dir));
        }
        if add {
            self.add_folder_dialog();
        }
    }

    /// The type picker (`t`): built-in types and opened formulas, filtered
    /// as you type; Enter takes the first.
    fn type_window(&mut self, ctx: &egui::Context) {
        let Some(mut filter) = self.type_picker.take() else {
            return;
        };
        let mut open = true;
        let mut chosen = None;
        let mut chosen_attractor = None;
        egui::Window::new("Choose a fractal type")
            .open(&mut open)
            .collapsible(false)
            .default_width(320.0)
            .default_height(420.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut filter)
                        .hint_text("Type to filter, Enter to choose"),
                );
                r.request_focus();
                let needle = filter.to_lowercase();
                let matches: Vec<_> = BUILTIN_TYPES
                    .iter()
                    .filter(|t| {
                        t.name.to_lowercase().contains(&needle)
                            || t.title.to_lowercase().contains(&needle)
                    })
                    .collect();
                let attractors: Vec<_> = ff_core::attractor::ATTRACTOR_TYPES
                    .iter()
                    .filter(|t| {
                        t.name.to_lowercase().contains(&needle)
                            || t.title.to_lowercase().contains(&needle)
                    })
                    .collect();
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    chosen = matches.first().copied();
                    if chosen.is_none() {
                        chosen_attractor = attractors.first().copied();
                    }
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (group, title) in [
                        (Group::Classic, "Classic"),
                        (Group::Functions, "Function types"),
                        (Group::Newton, "Newton types"),
                    ] {
                        let in_group: Vec<_> =
                            matches.iter().filter(|t| t.group == group).collect();
                        if in_group.is_empty() {
                            continue;
                        }
                        ui.label(RichText::new(title).strong());
                        for t in in_group {
                            if ui
                                .selectable_label(false, format!("{}  ·  {}", t.name, t.title))
                                .clicked()
                            {
                                chosen = Some(t);
                            }
                        }
                    }
                    if !attractors.is_empty() {
                        ui.label(RichText::new("Attractors").strong());
                        for t in attractors {
                            if ui
                                .selectable_label(false, format!("{}  ·  {}", t.name, t.title))
                                .clicked()
                            {
                                chosen_attractor = Some(t);
                            }
                        }
                    }
                    ui.label(
                        RichText::new(
                            "Formulas, L-systems and IFS from your files are in the Library.",
                        )
                        .weak()
                        .small(),
                    );
                });
            });
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if let Some(t) = chosen {
            self.doc.set_builtin(t);
        } else if let Some(t) = chosen_attractor {
            self.doc.set_drawn(Drawn::Attractor(t));
        } else if open && !escape {
            self.type_picker = Some(filter);
        }
    }

    /// The probe's `c`, when the Julia preview follows the probe.
    fn probe_julia_point(&self) -> Option<ff_core::Complex> {
        let probe = &self.view.probe;
        if !(probe.julia && probe.pinned() && probe_view::julia_offered(&self.doc)) {
            return None;
        }
        probe.probe.as_ref().map(|p| p.point)
    }

    /// The floating Julia preview over the canvas's corner: for the point
    /// under the cursor, or for the probe's point with its orbit drawn in
    /// the Julia set (whether the preview is switched on or not).
    fn julia_preview_ui(&mut self, ctx: &egui::Context) {
        let pinned = self.probe_julia_point();
        if !self.julia_preview && pinned.is_none() {
            return;
        }
        let (Some(preview), Some(rect)) = (self.preview.as_mut(), self.canvas.rect) else {
            return;
        };
        let Some(point) = pinned.or(self.canvas.cursor) else {
            return;
        };
        let Some(julia) = julia_doc(&self.doc, point) else {
            return;
        };
        let texture = preview.update(&julia);
        let probe = pinned.and(self.view.probe.probe.as_ref());
        let step = self.view.probe.stepper.step;
        let side = 180.0;
        // Anchored by its bottom-right corner, so it stays inside the canvas
        // whatever its caption's width.
        egui::Area::new(egui::Id::unique("julia-preview"))
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .fixed_pos(rect.right_bottom() - egui::vec2(12.0, 12.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(side);
                    let image = ui.image(egui::load::SizedTexture::new(
                        texture,
                        egui::vec2(side, side),
                    ));
                    if let Some(p) = probe {
                        let map = julia.formula_params([PREVIEW_SIZE; 2]).map;
                        probe_view::draw_in_julia(ui.painter(), image.rect, &map, p, step);
                    }
                    ui.label(
                        RichText::new(format!("Julia {:+.4} {:+.4}i", point.re, point.im))
                            .small()
                            .monospace(),
                    );
                    let note = if probe.is_some() {
                        "The probe's c, and its orbit in this Julia set. Space opens it"
                    } else {
                        "Space opens it"
                    };
                    ui.label(RichText::new(note).small().weak());
                });
            });
    }

    /// Saves the bookmark waiting for its image, now that `image` is made.
    fn save_bookmark(&mut self, image: &egui::ColorImage) {
        let Some((name, doc)) = self.pending_bookmark.take() else {
            return;
        };
        let rgba: Vec<u8> = image.pixels().iter().flat_map(|c| c.to_array()).collect();
        let [w, h] = [image.width(), image.height()];
        let result = encode_image(&doc, &name, &[], w as u32, h as u32, &rgba)
            .and_then(|png| self.bookmarks.add(&name, &png));
        self.library.message = Some(match result {
            Ok(path) => {
                self.demo_event(demo::Event::Bookmarked(path));
                Message::Info(format!("Bookmarked as {name}"))
            }
            Err(e) => Message::Error(format!("Could not save the bookmark: {e}")),
        });
    }

    /// History entries, thumbnails and bookmarks waiting for their images.
    fn housekeeping(&mut self, ctx: &egui::Context) {
        // A Showcase's views are not the user's: History skips them.
        let records = self.player.as_ref().is_none_or(Player::records_history);
        if records {
            let now = self.now();
            // Step mode changes the picture at every step: the change it
            // leaves behind becomes one entry when it closes.
            if !self.view.step.is_open() {
                self.history.observe(&self.doc, now);
            }
            if self.history.unsettled() {
                ctx.request_repaint_after(crate::history::SETTLE);
            }
        }
        // A demo playing is not the user's doing either: the recording
        // waits, and the view it restores to is no change.
        let now = self.now();
        if let Some(r) = self.recorder.as_mut().filter(|_| self.player.is_none()) {
            r.observe(&self.doc, &self.colors.cycling, now);
            // The timer in the status bar, and a change settling.
            ctx.request_repaint_after(if r.unsettled() {
                crate::history::SETTLE
            } else {
                std::time::Duration::from_millis(250)
            });
        }
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        if let Some((id, image)) = renderer.poll_thumbnail() {
            if id == BOOKMARK_THUMB {
                self.save_bookmark(&image);
            } else {
                self.history.set_thumbnail(ctx, id, image);
            }
        }
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        if renderer.thumbnail_pending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
            return;
        }
        if renderer.busy() {
            return;
        }
        if let Some((_, snapshot)) = &self.pending_bookmark {
            if self.doc.differs_from(snapshot) {
                self.pending_bookmark = None;
                self.info("Bookmark cancelled: the view changed before its image was finished");
            } else if renderer.request_thumbnail(BOOKMARK_THUMB, BOOKMARK_SIZE) {
                ctx.request_repaint();
            }
            return;
        }
        if let Some(id) = self.history.wants_thumbnail(&self.doc).filter(|_| records) {
            if !self.history.unsettled() && renderer.request_thumbnail(id, THUMB_SIZE) {
                ctx.request_repaint();
            }
        }
    }
}

impl eframe::App for ForgeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame_ui(ui);
    }
}

impl ForgeApp {
    /// One frame of the whole window.
    fn frame_ui(&mut self, ui: &mut egui::Ui) {
        let frame_start = Instant::now();
        let ctx = ui.ctx().clone();
        anchors::begin_frame(&ctx);
        let want_light = self
            .player
            .as_ref()
            .and_then(Player::light_theme)
            .unwrap_or(self.settings.light_theme);
        if (ctx.theme() == Theme::Light) != want_light {
            ctx.set_theme(if want_light {
                Theme::Light
            } else {
                Theme::Dark
            });
        }
        let dt = ui.input(|i| i.stable_dt);
        let input = ctx.input(user_input);
        if let Some(player) = self.player.as_mut().filter(|p| p.is_showcase()) {
            // A Showcase owns the keys: nothing reaches the app underneath.
            // In attract mode any input only ends the show (below).
            let commands = player.showcase_keys(&ctx);
            if !self.attract.playing() {
                self.demo_commands(commands);
            }
        } else {
            // Esc closes the keyboard sheet or the settings window before
            // it does anything else.
            if (self.show_keyboard
                || self.show_settings
                || self.learn.glossary.open
                || self.learn.guide.open)
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.show_keyboard = false;
                self.show_settings = false;
                self.learn.glossary.open = false;
                self.learn.guide.open = false;
            }
            self.colors.frame(&ctx, &mut self.doc, dt);
            let mut skip: Vec<Action> = if self.type_picker.is_some() {
                ACTIONS.iter().map(|a| a.action).collect()
            } else {
                Vec::new()
            };
            // The probe's keys are plain ones that mean something else when
            // there is no probe (Esc, Enter), or while the zoom box is up.
            let step_taken = self.step_keys(&ctx);
            if !step_taken.is_empty() {
                skip.extend(step_taken);
            } else if !self.view.probe.pinned() {
                skip.extend(PROBE_KEYS);
            } else if self.view.zoom_box.is_some() {
                skip.extend([Action::ProbePlay, Action::ProbeClear]);
            }
            // The formula editor's text field keeps its own Undo, Redo and
            // Save keys while it has the keyboard.
            if self.formula.focused {
                skip.extend([Action::Undo, Action::Redo, Action::SavePar]);
            }
            for action in actions::pressed(&ctx, &skip) {
                if self.enabled(action) {
                    self.run(action);
                }
            }
        }
        if let Some(player) = self.player.as_mut() {
            player.tick(&mut host!(self), f64::from(dt));
        }
        self.demo_requests();
        let showcase = self.player.as_ref().is_some_and(Player::is_showcase);
        let stage = self.player.as_ref().is_some_and(Player::stage);
        let status_bar = self.player.as_ref().is_none_or(|p| p.ui_state().status_bar);
        self.view.locked = showcase;
        self.view.calm = self.settings.calmer(self.reduce_motion);
        let now = self.now();
        self.view.now = Some(now);
        self.colors.probe_entry = self.view.probe.palette_marker(
            &self.doc.colors,
            self.doc.palette.len(),
            now,
            self.view.calm,
        );
        if self.library.poll() {
            // Indexing runs in the background: look again soon.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if !showcase {
            self.open_dropped_files(&ctx);
        }

        let bar = egui::Frame::new()
            .fill(theme::bar_fill(&ctx))
            .inner_margin(egui::Margin::symmetric(10, 4));
        let mut chosen = None;
        if !stage {
            egui::Panel::top("menubar")
                .frame(
                    egui::Frame::new()
                        .fill(theme::bar_fill(&ctx))
                        .inner_margin(egui::Margin::symmetric(6, 2)),
                )
                .show(ui, |ui| chosen = self.menu_bar(ui));
            egui::Panel::top("toolbar")
                .frame(bar)
                .exact_size(36.0)
                .show(ui, |ui| {
                    if let Some(a) = self.toolbar(ui) {
                        chosen = Some(a);
                    }
                });
        }
        if status_bar {
            egui::Panel::bottom("status")
                .frame(bar)
                .exact_size(26.0)
                .show(ui, |ui| self.status_bar(ui));
        }
        self.notes_panel(ui, stage);
        // While a Showcase plays, the menus and toolbar are only a picture.
        if let Some(a) = chosen.filter(|_| !showcase) {
            self.run(a);
        }
        if !showcase {
            self.colors.editor_window(&ctx, &mut self.doc);
            if let Some(m) = self.save.ui(&ctx, &mut self.doc, &mut self.settings) {
                self.info(m);
            }
            let canvas_size = self.view.size;
            self.export.ui(
                &ctx,
                &self.doc,
                self.renderer.as_ref().map(CanvasRenderer::render_state),
                &mut self.settings,
                canvas_size,
            );
            self.movie.ui(
                &ctx,
                &self.doc,
                self.renderer.as_ref().map(CanvasRenderer::render_state),
                &mut self.settings,
            );
            if let Some(picked) = self.evolver.ui(
                &ctx,
                &self.doc,
                self.renderer.as_ref().map(CanvasRenderer::render_state),
            ) {
                self.doc = picked;
            }
            self.welcome_window(&ctx);
            self.record_editor_ui(&ctx);
            self.keyboard_window(&ctx);
            self.settings_window(&ctx);
            self.learn.glossary.ui(&ctx);
            let guide_out = self.learn.guide.ui(&ctx, &mut self.doc, &mut self.settings);
            self.guide_action(guide_out);
            self.type_window(&ctx);
            let notes = self.settings.demo_notes;
            let gpu = self.renderer.as_ref().map(CanvasRenderer::render_state);
            match self
                .demo_picker
                .ui(&ctx, &mut self.settings.demo_notes, gpu)
            {
                PickerAction::None => {}
                PickerAction::Start(source) => self.start_demo(source),
                PickerAction::OpenFile => self.open_demo_dialog(),
                PickerAction::SaveMovie(source, title, seconds) => {
                    self.showcase_movie.show(source, &title, seconds);
                }
            }
            if self.settings.demo_notes != notes {
                self.save_settings();
            }
            let calmer = self.settings.calmer(self.reduce_motion);
            self.showcase_movie.ui(
                &ctx,
                self.renderer.as_ref().map(CanvasRenderer::render_state),
                &mut self.settings,
                calmer,
            );
        }

        let mut library_action = LibraryAction::None;
        let mut bookmark_action = BookmarkAction::None;
        let mut history_pick = None;
        let mut learn_out = PanelOut::default();
        let mut formula_out = EditorOut::default();
        let mut rules_out = crate::rules::RulesOut::default();
        // The canvas's handles edit the panel's IFS while it is on the
        // canvas.
        self.rules.follow(self.doc.drawn());
        self.rules_shown = self.rules.on_canvas(self.doc.drawn());
        self.view.rule_handles = (self.rules.ifs().is_some()
            && self.rules.on_canvas(self.doc.drawn())
            && self.dock.find_tab(&Tab::Rules).is_some())
        .then_some(self.rules.selected);
        if stage {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let live = match (self.live.as_mut(), &self.renderer, self.player.as_mut()) {
                    (Some(live), Some(r), Some(player)) => Some((live, r, player)),
                    _ => None,
                };
                self.canvas = match live {
                    Some((live, r, player)) => {
                        live_stage_ui(ui, live, r, player, self.view.quality.scale())
                    }
                    None => canvas_ui(
                        ui,
                        &mut self.doc,
                        self.renderer.as_mut(),
                        self.gpu_error.as_deref(),
                        &mut self.view,
                    ),
                };
            });
        } else {
            let bookmark_hits: Vec<(String, PathBuf)> = if self.library.search.trim().is_empty() {
                Vec::new()
            } else {
                self.bookmarks
                    .matching(&self.library.search.trim().to_lowercase())
            };
            let now = self.now();
            self.follow_view(&ctx, now);
            let values = self.live_values();
            let calm = self.settings.calmer(self.reduce_motion);
            let mine_dir = self.library.mine_dir.clone();
            let rules_dir = self.library.rules_dir.clone();
            let mut viewer = Viewer {
                doc: &mut self.doc,
                library: &mut self.library,
                library_action: &mut library_action,
                bookmarks: &mut self.bookmarks,
                bookmark_action: &mut bookmark_action,
                bookmark_hits: &bookmark_hits,
                history: &self.history,
                history_pick: &mut history_pick,
                renderer: self.renderer.as_mut(),
                gpu_error: self.gpu_error.as_deref(),
                canvas: &mut self.canvas,
                view: &mut self.view,
                colors: &mut self.colors,
                tab: &mut self.inspector_tab,
                focus_search: std::mem::take(&mut self.focus_search),
                learn: &mut self.learn,
                settings: &mut self.settings,
                values: &values,
                learn_out: &mut learn_out,
                now,
                calm,
                formula: &mut self.formula,
                formula_out: &mut formula_out,
                mine_dir: mine_dir.as_deref(),
                rules: &mut self.rules,
                rules_out: &mut rules_out,
                rules_dir: rules_dir.as_deref(),
            };
            let style = DockStyle::from_egui(ui.style().as_ref());
            egui::CentralPanel::no_frame().show(ui, |ui| {
                DockArea::new(&mut self.dock)
                    .style(style)
                    .show_close_buttons(true)
                    .show_leaf_close_all_buttons(false)
                    .show_leaf_collapse_buttons(false)
                    .show_inside(ui, &mut viewer);
            });
        }
        if std::mem::take(&mut self.view.step.request) {
            self.toggle_step();
        }
        if !showcase {
            if let Some(at) = self.canvas.probe_at.take() {
                let now = self.now();
                self.view.probe.pin(at, self.view.calm, now);
            }
            self.learn_action(learn_out);
            self.formula_out(formula_out);
            self.formula_confirm(&ctx);
            self.rules_out(rules_out);
            if let Some(i) = self.canvas.select_map.take() {
                self.rules.selected = i;
            }
            if let Some((i, map, done)) = self.canvas.handle_edit.take() {
                let now = self.now();
                if let Some((d, settled)) = self.rules.set_map(i, map, done, now) {
                    self.show_rule(d, settled);
                }
            }
            self.rules_confirm(&ctx);
            if let Some(pick) = self.canvas.dropped.take() {
                self.library.apply(pick, &mut self.doc);
            }
            self.library_action(library_action);
            self.bookmark_action(bookmark_action);
            if let Some(i) = history_pick {
                self.history.go_to(i, &mut self.doc);
                self.demo_event(demo::Event::HistoryUsed);
            }
            if self.canvas.box_applied {
                self.demo_event(demo::Event::ZoomBoxApplied);
            }
            // Show me points for the mouse: the Julia preview follows it.
            if let Some(p) = self.player.as_ref().and_then(Player::pointer) {
                self.canvas.cursor = Some(p);
            }
            self.julia_preview_ui(&ctx);
        }
        if let Some(player) = self.player.as_mut() {
            let events = std::mem::take(&mut self.demo_events);
            let host = host!(self);
            player.observe(&events, &host);
        }
        if self.player.is_some() {
            let stage = match self.live.as_ref().filter(|_| stage) {
                Some(live) => Stage {
                    canvas: self.canvas.rect,
                    canvas_px: live.size().0,
                    doc: &self.doc,
                    values: live.values(self.stats.ui_ms),
                    picture: Some(live.picture()),
                    quality: live.size().1,
                    notes: self.notes_offered().then_some(self.settings.demo_notes),
                },
                None => Stage {
                    canvas: self.canvas.rect,
                    canvas_px: self.view.size,
                    doc: &self.doc,
                    values: self.live_values(),
                    picture: None,
                    quality: 1.0,
                    notes: self.notes_offered().then_some(self.settings.demo_notes),
                },
            };
            let mut commands = Vec::new();
            if let Some(player) = self.player.as_mut() {
                commands = player.ui(&ctx, &stage);
                if !player.is_showcase() {
                    commands.extend(player.tour_keys(&ctx));
                }
            }
            if self.attract.playing() {
                commands.clear();
            }
            self.demo_commands(commands);
        }
        self.attract_caption_ui(&ctx);
        self.attract_frame(&ctx, input);
        self.housekeeping(&ctx);
        if self.quit_after_demo && self.player.as_ref().is_none_or(Player::is_finished) {
            self.quit_after_demo = false;
            if let Some(live) = self.live.as_mut() {
                live.flush_log();
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.stats.record(frame_start.elapsed().as_secs_f64() * 1e3);
    }
}

/// Whether this frame has mouse, keyboard or trackpad input.
fn user_input(i: &egui::InputState) -> bool {
    i.pointer.delta() != egui::Vec2::ZERO
        || i.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key { .. }
                    | egui::Event::Text(_)
                    | egui::Event::PointerMoved(_)
                    | egui::Event::MouseMoved(_)
                    | egui::Event::PointerButton { .. }
                    | egui::Event::MouseWheel { .. }
                    | egui::Event::Zoom(_)
                    | egui::Event::Touch { .. }
                    | egui::Event::Copy
                    | egui::Event::Cut
                    | egui::Event::Paste(_)
            )
        })
}

/// The status bar while a Showcase plays: what the stage shows and what it
/// took (nothing to click; the show owns the window).
fn showcase_status_bar(
    ui: &mut egui::Ui,
    live: &LiveStage,
    renderer: &CanvasRenderer,
    stats: &FrameStats,
) {
    let mono = |s: String| RichText::new(s).monospace();
    let ctx = ui.ctx().clone();
    let v = live.values(stats.ui_ms);
    ui.horizontal_centered(|ui| {
        let r = ui.label(mono(format!(
            "mag 10^{}",
            demo::rich::mag_exponent(v.mag.max(f64::MIN_POSITIVE))
        )));
        anchors::record(&ctx, "status:mag", r.rect);
        ui.separator();
        let r = ui.label(mono(format!("iter {}", v.iterations)));
        anchors::record(&ctx, "status:iterations", r.rect);
        ui.separator();
        let r = ui.label(mono(v.precision.clone()));
        anchors::record(&ctx, "status:precision", r.rect);
        ui.separator();
        let r = ui.label(mono(format!(
            "stage {:.1} ms · frame {:.1} ms",
            live.stage_ms,
            stats.ui_ms.max(0.0)
        )));
        anchors::record(&ctx, "status:render", r.rect);
        ui.separator();
        let ([w, h], quality) = live.size();
        let shown = |v: u32| (v as f32 * quality).round() as u32;
        ui.label(mono(format!("{}×{}", shown(w), shown(h))));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(mono(format!("GPU: {}", renderer.adapter_summary())));
        });
    });
}

/// A Showcase's stage in place of the canvas: the live stage's image,
/// filling the space (input only brings up the control bar).
fn live_stage_ui(
    ui: &mut egui::Ui,
    live: &mut LiveStage,
    renderer: &CanvasRenderer,
    player: &mut Player,
    quality: f32,
) -> CanvasInfo {
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, egui::Sense::click_and_drag());
    let ppp = ui.ctx().pixels_per_point();
    let px = [
        (rect.width() * ppp).round().max(1.0) as u32,
        (rect.height() * ppp).round().max(1.0) as u32,
    ];
    let painter = ui.painter_at(rect);
    match live.frame(renderer.render_state(), player, px, quality) {
        Some(id) => {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(id, rect, uv, egui::Color32::WHITE);
        }
        None => {
            painter.rect_filled(rect, 0.0, egui::Color32::BLACK);
        }
    }
    if let Some(e) = &live.error {
        painter.text(
            rect.left_bottom() + egui::vec2(12.0, -12.0),
            egui::Align2::LEFT_BOTTOM,
            e,
            egui::FontId::proportional(13.0),
            theme::colors::ACCENT2,
        );
    }
    anchors::record(ui.ctx(), "canvas", rect);
    CanvasInfo {
        rect: Some(rect),
        ..CanvasInfo::default()
    }
}

struct Viewer<'a> {
    doc: &'a mut Document,
    library: &'a mut Library,
    library_action: &'a mut LibraryAction,
    bookmarks: &'a mut Bookmarks,
    bookmark_action: &'a mut BookmarkAction,
    bookmark_hits: &'a [(String, PathBuf)],
    history: &'a History,
    history_pick: &'a mut Option<usize>,
    renderer: Option<&'a mut CanvasRenderer>,
    gpu_error: Option<&'a str>,
    canvas: &'a mut CanvasInfo,
    view: &'a mut CanvasState,
    colors: &'a mut ColorTools,
    tab: &'a mut InspectorTab,
    focus_search: bool,
    learn: &'a mut Learn,
    settings: &'a mut Settings,
    values: &'a demo::LiveValues,
    learn_out: &'a mut PanelOut,
    now: Instant,
    calm: bool,
    formula: &'a mut FormulaEditor,
    formula_out: &'a mut EditorOut,
    mine_dir: Option<&'a std::path::Path>,
    rules: &'a mut crate::rules::RulesPanel,
    rules_out: &'a mut crate::rules::RulesOut,
    rules_dir: Option<&'a std::path::Path>,
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::unique(("ff-dock-tab", *tab))
    }

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        match tab {
            Tab::Formula => self.formula.title().into(),
            Tab::Rules => self.rules.title().into(),
            _ => tab.title().into(),
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        anchors::record(ui.ctx(), format!("panel:{}", tab.title()), ui.max_rect());
        match tab {
            Tab::Canvas => {
                *self.canvas = canvas_ui(
                    ui,
                    self.doc,
                    self.renderer.as_deref_mut(),
                    self.gpu_error,
                    self.view,
                );
            }
            Tab::Library => {
                // Bookmarks and History get their own resizable pane at the
                // bottom, so they stay in view below a long type list. A
                // search covers bookmarks too, so the pane steps aside then.
                if self.library.search.trim().is_empty() {
                    let height = ui.available_height();
                    egui::Panel::bottom("library-saved")
                        .resizable(true)
                        .default_size(height * 0.4)
                        .size_range(80.0..=(height - 80.0).max(80.0))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("library-saved-scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let b = egui::CollapsingHeader::new("Bookmarks")
                                        .default_open(true)
                                        .show(ui, |ui| {
                                            let a = self.bookmarks.ui(ui);
                                            if a != BookmarkAction::None {
                                                *self.bookmark_action = a;
                                            }
                                        });
                                    anchors::record(
                                        ui.ctx(),
                                        "panel:Bookmarks",
                                        b.header_response.rect,
                                    );
                                    let h = egui::CollapsingHeader::new("History")
                                        .default_open(true)
                                        .show(ui, |ui| {
                                            if let Some(i) = self.history.ui(ui) {
                                                *self.history_pick = Some(i);
                                            }
                                        });
                                    let rect =
                                        h.body_response.map_or(h.header_response.rect, |b| {
                                            h.header_response.rect.union(b.rect)
                                        });
                                    anchors::record(ui.ctx(), "panel:History", rect);
                                });
                        });
                }
                egui::ScrollArea::vertical()
                    .id_salt("library-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let action =
                            self.library
                                .ui(ui, self.doc, self.bookmark_hits, self.focus_search);
                        if action != LibraryAction::None {
                            *self.library_action = action;
                        }
                    });
            }
            Tab::Inspector => {
                self.library.message_ui(ui);
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for t in InspectorTab::ALL {
                        let keys = actions::keys_text(ui.ctx(), actions::info(t.action()));
                        let r = ui
                            .selectable_label(*self.tab == t, t.title())
                            .on_hover_text(format!("{} ({keys})", t.title()));
                        anchors::record(ui.ctx(), format!("tab:{}", t.title()), r.rect);
                        anchors::record_action(ui.ctx(), t.action(), r.rect);
                        if r.clicked() {
                            *self.tab = t;
                        }
                    }
                });
                ui.separator();
                match self.tab {
                    InspectorTab::Parameters => {
                        if parameters_ui(ui, self.doc) {
                            self.learn_out.guide = true;
                        }
                        if step::offered(self.doc) {
                            ui.separator();
                            let keys =
                                actions::keys_text(ui.ctx(), actions::info(Action::StepMode));
                            let label = if self.view.step.is_open() {
                                "⏹ Leave Step mode"
                            } else {
                                "⏵ Step through iterations"
                            };
                            let r = ui.button(label).on_hover_text(format!(
                                "{} ({keys})",
                                actions::info(Action::StepMode).help
                            ));
                            anchors::record(ui.ctx(), "inspector:step", r.rect);
                            if r.clicked() {
                                self.view.step.request = true;
                            }
                        }
                    }
                    InspectorTab::Location => location_ui(ui, self.doc),
                    InspectorTab::Coloring => self.colors.coloring_ui(ui, self.doc),
                    InspectorTab::Palette => self.colors.palette_ui(ui, self.doc),
                }
            }
            Tab::Formula => {
                let env = EditorEnv {
                    gpu: self.renderer.is_some(),
                    dir: self.mine_dir,
                    now: self.now,
                };
                let out = self.formula.ui(ui, env);
                self.formula_out.saved |= out.saved;
                self.formula_out.close |= out.close;
                if out.preview.is_some() {
                    self.formula_out.preview = out.preview;
                }
            }
            Tab::Rules => {
                let out = self
                    .rules
                    .ui(ui, self.doc.drawn(), self.rules_dir, self.now);
                let r = &mut *self.rules_out;
                if out.apply.is_some() {
                    r.apply = out.apply;
                }
                r.saved |= out.saved;
                r.close |= out.close;
                r.copy |= out.copy;
                if out.new.is_some() {
                    r.new = out.new;
                }
            }
            Tab::Explain => {
                let about = self.learn_out.guide;
                *self.learn_out = learn::panel_ui(
                    ui,
                    Panel {
                        explain: &self.learn.explain,
                        settings: self.settings,
                        values: self.values,
                        doc: self.doc,
                        cmap: self.learn.cmap.as_mut(),
                        part_labels: &mut self.view.part_labels,
                        probe: &mut self.view.probe,
                        now: self.now,
                        calm: self.calm,
                    },
                );
                self.learn_out.guide |= about;
            }
        }
    }

    /// Only the formula editor and the Rules panel have a ×: closing one
    /// is the same as its shortcut, and its file stays open.
    fn is_closeable(&self, tab: &Tab) -> bool {
        matches!(tab, Tab::Formula | Tab::Rules)
    }

    fn on_close(&mut self, tab: &mut Tab) -> egui_dock::tab_viewer::OnCloseResponse {
        match tab {
            Tab::Formula => self.formula.focused = false,
            Tab::Rules => self.rules.focused = false,
            _ => {}
        }
        egui_dock::tab_viewer::OnCloseResponse::Close
    }

    fn clear_background(&self, tab: &Tab) -> bool {
        *tab != Tab::Canvas
    }

    fn scroll_bars(&self, tab: &Tab) -> [bool; 2] {
        match tab {
            // The Library and the Explain panel scroll their own panes.
            Tab::Canvas | Tab::Library | Tab::Explain | Tab::Formula => [false, false],
            Tab::Rules => [false, true],
            Tab::Inspector => [false, true],
        }
    }
}

/// Magnification from which the inspector shows the centre as full-precision
/// text instead of `f64` fields.
const DEEP_CENTER_MAG: f64 = 1e12;

/// The inspector's Location tab.
fn location_ui(ui: &mut egui::Ui, doc: &mut Document) {
    let step = 1e-3 / doc.view.mag;
    // f64 holds about 17 digits; deeper centres show at full precision.
    let decimals = ((doc.view.mag.log10().max(0.0) as usize) + 6).min(17);
    let deep = doc.view.mag >= DEEP_CENTER_MAG;
    egui::Grid::new("location")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            if deep {
                doc.sync_precise_center();
                let digits = doc.view.mag.log10() as usize + 8;
                let x = doc.precise_center.re.to_decimal(digits);
                let y = doc.precise_center.im.to_decimal(digits);
                for (name, value) in [("Center x", x), ("Center y", y)] {
                    ui.label(name);
                    let short = if value.len() > 28 {
                        format!("{}…{}", &value[..14], &value[value.len() - 10..])
                    } else {
                        value.clone()
                    };
                    ui.label(RichText::new(short).monospace())
                        .on_hover_text(format!("{value}\n\n{} digits", value.len()));
                    ui.end_row();
                }
            } else {
                let lim = 1e6;
                scrub_label(ui, "Center x", &mut doc.view.center.re, step, -lim..=lim);
                ui.add(
                    egui::DragValue::new(&mut doc.view.center.re)
                        .speed(step)
                        .max_decimals(decimals),
                );
                ui.end_row();
                scrub_label(ui, "Center y", &mut doc.view.center.im, step, -lim..=lim);
                ui.add(
                    egui::DragValue::new(&mut doc.view.center.im)
                        .speed(step)
                        .max_decimals(decimals),
                );
                ui.end_row();
            }
            let mut exponent = doc.view.mag.log10();
            let range = ff_core::view::MIN_MAG.log10()..=300.0;
            let mut changed =
                scrub_label(ui, "Magnification", &mut exponent, 0.01, range.clone()).dragged();
            changed |= ui
                .add(
                    egui::DragValue::new(&mut exponent)
                        .speed(0.01)
                        .range(range)
                        .prefix("10^")
                        .fixed_decimals(2),
                )
                .changed();
            if changed {
                doc.view.mag = 10f64.powf(exponent);
            }
            ui.end_row();
            let [xmag, rotation, skew] = &mut doc.frame_terms;
            scrub_label(ui, "Rotation", rotation, 0.25, -360.0..=360.0);
            ui.add(
                egui::DragValue::new(rotation)
                    .speed(0.25)
                    .range(-360.0..=360.0)
                    .suffix("°"),
            );
            ui.end_row();
            scrub_label(ui, "Skew", skew, 0.25, -89.0..=89.0);
            ui.add(
                egui::DragValue::new(skew)
                    .speed(0.25)
                    .range(-89.0..=89.0)
                    .suffix("°"),
            );
            ui.end_row();
            scrub_label(ui, "Stretch", xmag, 0.005, 0.05..=20.0);
            ui.add(
                egui::DragValue::new(xmag)
                    .speed(0.005)
                    .range(0.05..=20.0)
                    .prefix("× "),
            )
            .on_hover_text("Fractint's x magnification factor: 2 shows half the width");
            ui.end_row();
        });
    ui.horizontal(|ui| {
        if ui
            .button("Copy as center-mag")
            .on_hover_text("Copies the location in Fractint .par syntax")
            .clicked()
        {
            ui.ctx().copy_text(doc.center_mag());
        }
        if doc.frame_terms != crate::document::PLAIN_TERMS
            && ui
                .button("Straighten")
                .on_hover_text("No rotation, skew or stretch")
                .clicked()
        {
            doc.frame_terms = crate::document::PLAIN_TERMS;
        }
    });
}

/// The Parameters tab for an L-system, IFS or attractor.
fn drawn_parameters_ui(ui: &mut egui::Ui, doc: &mut Document, drawn: &Drawn, about: &mut bool) {
    let mut p = doc.drawn_params();
    let before = p;
    egui::Grid::new("drawn-params")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label("Type");
            ui.horizontal(|ui| {
                ui.label(RichText::new(doc.title()).strong());
                *about = about_type_link(ui, doc);
            });
            ui.end_row();
            match drawn {
                Drawn::LSystem { system, .. } => {
                    let mut order = Drawn::order(p);
                    scrub_label(ui, "Order", &mut order, 0.05, 0..=30);
                    ui.add(egui::DragValue::new(&mut order).speed(0.05).range(0..=30))
                        .on_hover_text("Times the rules are applied; each adds detail");
                    p[0] = f64::from(order);
                    ui.end_row();
                    ui.label("Angle");
                    ui.label(format!("360° / {}", system.angle));
                    ui.end_row();
                }
                Drawn::Ifs { system, .. } => {
                    ui.label("Maps");
                    ui.label(format!(
                        "{}{}",
                        system.maps.len(),
                        if system.three_d { " (3D)" } else { "" }
                    ));
                    ui.end_row();
                    ui.label("Color");
                    let mut by_map = p[0] == 1.0;
                    ui.checkbox(&mut by_map, "By map")
                        .on_hover_text("Each map's points in its own color, as Fractint's color method 1; otherwise by density");
                    p[0] = if by_map { 1.0 } else { 0.0 };
                    ui.end_row();
                }
                Drawn::Attractor(t) => {
                    for (i, label) in t.params.iter().enumerate() {
                        if label.is_empty() {
                            continue;
                        }
                        scrub_label(ui, label, &mut p[i], 0.001, -1e6..=1e6);
                        ui.add(egui::DragValue::new(&mut p[i]).speed(0.001).max_decimals(12));
                        ui.end_row();
                    }
                    if t.kind == ff_core::attractor::AttractorKind::Popcorn {
                        scrub_label(
                            ui,
                            "Max iterations",
                            &mut doc.base_max_iter,
                            5.0,
                            2..=100_000,
                        );
                        ui.add(
                            egui::DragValue::new(&mut doc.base_max_iter)
                                .speed(5.0)
                                .range(2..=100_000),
                        );
                        ui.end_row();
                    }
                }
            }
        });
    if p != before {
        doc.set_drawn_params(p);
        // An L-system's size changes with its order: keep it in view, as
        // Fractint does.
        if matches!(drawn, Drawn::LSystem { .. }) {
            doc.refit_drawn();
        }
    }
    ui.horizontal(|ui| {
        if ui
            .button("Reset parameters")
            .on_hover_text("Back to the defaults")
            .clicked()
        {
            doc.set_drawn_params(drawn.default_params());
            if matches!(drawn, Drawn::LSystem { .. }) {
                doc.refit_drawn();
            }
        }
        if ui
            .button("Fit to window")
            .on_hover_text("Frame the whole drawing (Home)")
            .clicked()
        {
            doc.refit_drawn();
        }
    });
}

/// The "About this type" link beside the type's name: true when clicked.
fn about_type_link(ui: &mut egui::Ui, doc: &Document) -> bool {
    if learn::guide::page_for_doc(doc).is_none() {
        return false;
    }
    let r = ui
        .small_button("🧭")
        .on_hover_text("About this type: its Field guide page");
    anchors::record(ui.ctx(), "inspector:about-type", r.rect);
    r.clicked()
}

/// The inspector's Parameters tab. True when "About this type" was clicked.
fn parameters_ui(ui: &mut egui::Ui, doc: &mut Document) -> bool {
    let mut about = false;
    if let Some(drawn) = doc.drawn().cloned() {
        drawn_parameters_ui(ui, doc, &drawn, &mut about);
        return about;
    }
    let builtin = doc.builtin();
    egui::Grid::new("params")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label("Type");
            ui.horizontal(|ui| {
                ui.label(RichText::new(doc.title()).strong())
                    .on_hover_text("Press T to choose another type");
                about = about_type_link(ui, doc);
            });
            ui.end_row();

            // p1..p3 for built-in types (only those the type uses), p1..p5 for formulas.
            let labels: Vec<(usize, String)> = match builtin {
                Some(t) => (0..6)
                    .filter(|&i| !t.params[i].is_empty())
                    .map(|i| (i, t.params[i].to_string()))
                    .collect(),
                None => (0..10)
                    .map(|i| {
                        (
                            i,
                            format!("p{} ({})", i / 2 + 1, if i % 2 == 0 { "re" } else { "im" }),
                        )
                    })
                    .collect(),
            };
            for (i, label) in labels {
                let c = &mut doc.params.p[i / 2];
                let v = if i % 2 == 0 { &mut c.re } else { &mut c.im };
                scrub_label(ui, &label, v, 0.001, -1e6..=1e6);
                ui.add(egui::DragValue::new(v).speed(0.001).max_decimals(12));
                ui.end_row();
            }

            for slot in 0..doc.fn_count().min(4) {
                ui.label(format!("fn{}", slot + 1));
                let current = doc.params.fns[slot];
                egui::ComboBox::from_id_salt(("fn", slot))
                    .selected_text(current.name())
                    .show_ui(ui, |ui| {
                        for f in Func::FN_CHOICES {
                            ui.selectable_value(&mut doc.params.fns[slot], f, f.name());
                        }
                    });
                ui.end_row();
            }

            // User formulas test for escape themselves unless they call `bailtest`.
            let uses_bailout = builtin.is_some() || doc.program().uses_bailtest();
            if uses_bailout {
                scrub_label(ui, "Bailout", &mut doc.params.bailout, 0.5, 1.0..=1e12);
                ui.add(
                    egui::DragValue::new(&mut doc.params.bailout)
                        .speed(0.5)
                        .range(1.0..=1e12),
                );
                ui.end_row();
            }
            if uses_bailout && builtin.is_none_or(|t| t.bailout_tests) {
                ui.label("Bailout test");
                egui::ComboBox::from_id_salt("bailoutest")
                    .selected_text(doc.params.bailout_test.name())
                    .show_ui(ui, |ui| {
                        for t in BailoutTest::ALL {
                            ui.selectable_value(&mut doc.params.bailout_test, t, t.name());
                        }
                    });
                ui.end_row();
            }

            let label = scrub_label(
                ui,
                "Max iterations",
                &mut doc.base_max_iter,
                5.0,
                1..=10_000_000,
            );
            // From 1, where Step mode starts.
            let field = ui.add(
                egui::DragValue::new(&mut doc.base_max_iter)
                    .speed(5.0)
                    .range(1..=10_000_000),
            );
            anchors::record(ui.ctx(), "field:max_iter", label.rect.union(field.rect));
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut doc.auto_max_iter, "Scale with depth")
                .on_hover_text("Raise max iterations as you zoom in");
            ui.end_row();
            if doc.auto_max_iter {
                ui.label("In use");
                ui.label(doc.max_iter().to_string());
                ui.end_row();
            }
        });
    if let Some(t) = builtin {
        if ui
            .button("Reset parameters")
            .on_hover_text("Back to the type's defaults")
            .clicked()
        {
            let fns = doc.params.fns;
            doc.params = t.default_params();
            doc.params.fns = fns;
        }
    }
    about
}

/// The arithmetic of the image on screen, as the status bar and demos
/// name it.
fn precision_name(r: &CanvasRenderer) -> String {
    match (&r.notice, r.precision) {
        (Some(_), _) => "f32 · precision limit".to_owned(),
        (None, PrecisionMode::F32 | PrecisionMode::CpuBignum) => "f32".to_owned(),
        (None, PrecisionMode::PerturbationF32) => "perturbation".to_owned(),
        (None, PrecisionMode::PerturbationFloatExp) => "floatexp".to_owned(),
    }
}

/// The status-bar precision mode: shows what the image on screen uses, and
/// a click picks a mode (auto by depth, or forced).
fn precision_menu(ui: &mut egui::Ui, r: &CanvasRenderer, doc: &mut Document) -> egui::Response {
    let mono = |s: String| RichText::new(s).monospace();
    let name = precision_name(r);
    let detail = match &r.deep_status {
        Some(d) if d.finished && d.references > 1 => format!(" · {} refs", d.references),
        _ => String::new(),
    };
    let forced = if doc.precision.is_some() {
        " (forced)"
    } else {
        ""
    };
    let text = mono(format!("{name}{detail}{forced} ▾"));
    let text = if r.precision == PrecisionMode::F32 && r.notice.is_none() {
        text
    } else {
        text.color(theme::colors::ACCENT2)
    };
    let tip = match &r.notice {
        Some(n) => n.clone(),
        None => "Arithmetic of the image on screen. Deep views switch to perturbation by \
                 themselves: one reference orbit at full precision on the CPU, every pixel as \
                 a small difference from it on the GPU (floatexp differences past about 1e-25 \
                 per pixel). Click to force a mode (F)."
            .to_owned(),
    };
    ui.menu_button(text, |ui| {
        for (choice, label) in [
            (None, "Auto (by depth)"),
            (Some(PrecisionMode::F32), "f32"),
            (
                Some(PrecisionMode::PerturbationF32),
                "Perturbation (f32 deltas)",
            ),
            (
                Some(PrecisionMode::PerturbationFloatExp),
                "Perturbation (floatexp deltas)",
            ),
        ] {
            if ui
                .selectable_label(doc.precision == choice, label)
                .clicked()
            {
                doc.precision = choice;
                ui.close();
            }
        }
    })
    .response
    .on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_dock_has_its_panels() {
        let tabs = |dock: &DockState<Tab>| {
            let mut tabs: Vec<Tab> = dock.iter_all_tabs().map(|(_, t)| *t).collect();
            tabs.sort_by_key(|t| t.title());
            tabs
        };
        assert_eq!(
            tabs(&default_dock(false)),
            vec![Tab::Canvas, Tab::Inspector, Tab::Library]
        );
        let dock = default_dock(true);
        assert_eq!(
            tabs(&dock),
            vec![Tab::Canvas, Tab::Explain, Tab::Inspector, Tab::Library]
        );
        // Below the inspector, in a pane of its own.
        let inspector = dock.find_tab(&Tab::Inspector).unwrap();
        let explain = dock.find_tab(&Tab::Explain).unwrap();
        assert_ne!(inspector.node, explain.node);
    }

    #[test]
    fn every_inspector_tab_has_a_key() {
        for t in InspectorTab::ALL {
            let a = actions::info(t.action());
            assert!(a.shortcut.is_some() || a.classic.is_some());
        }
    }
}
