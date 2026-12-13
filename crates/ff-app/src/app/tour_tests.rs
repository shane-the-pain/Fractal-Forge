// SPDX-License-Identifier: GPL-3.0-or-later

//! The Tour in the whole app, driven through egui's input without a window
//! or a GPU: every step is met by doing what it asks and by its Show me,
//! every anchor is on screen at two window sizes, the app stays usable,
//! Esc and Skip work at every step, a Tour left part way resumes there, and
//! the Welcome window offers it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use eframe::egui::{
    self, Color32, ColorImage, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2,
};
use ff_core::Complex;
use ff_formats::demo::{self as format, ShowMe};

use super::*;
use crate::demo::{Command, DONE_PAUSE};

/// Seconds per simulated frame.
const DT: f32 = 1.0 / 30.0;

/// The window sizes the Tour must fit (M7b).
const SIZES: [[f32; 2]; 2] = [[1280.0, 800.0], [2560.0, 1600.0]];

/// The whole app in a window of `size` points, with a settings folder of
/// its own, no GPU, and a clock that moves one frame at a time.
struct Harness {
    ctx: egui::Context,
    app: ForgeApp,
    size: Vec2,
    dir: PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Cmd on macOS, Ctrl elsewhere, as a real key press sets them.
fn cmd() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::MAC_CMD | Modifiers::COMMAND
    } else {
        Modifiers::CTRL | Modifiers::COMMAND
    }
}

fn press(key: Key, modifiers: Modifiers, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

impl Harness {
    /// A first run's app that has already answered the Welcome window.
    fn new(size: [f32; 2]) -> Self {
        Self::with_settings(
            size,
            Settings {
                asked_for_fractint_folder: true,
                ..Settings::default()
            },
        )
    }

    fn with_settings(size: [f32; 2], settings: Settings) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ff-tour-test-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let mut app = ForgeApp::build(
            settings,
            Some(dir.join(crate::settings::FILE_NAME)),
            Library::default(),
            Bookmarks::load_from(Some(dir.join("bookmarks"))),
            (None, None, Some("no GPU in this test".into())),
        );
        app.test_clock = Some(Instant::now());
        app.test_gpu = true;
        let mut h = Self {
            ctx,
            app,
            size: Vec2::from(size),
            dir,
        };
        h.frames(3);
        h
    }

    /// One frame with these input events.
    fn frame(&mut self, events: Vec<Event>) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            predicted_dt: DT,
            events,
            ..RawInput::default()
        };
        if let Some(t) = self.app.test_clock.as_mut() {
            *t += Duration::from_secs_f32(DT);
        }
        let app = &mut self.app;
        self.ctx
            .run_ui(raw, |ui| app.frame_ui(ui))
            .drop_without_applying_deltas();
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(Vec::new());
        }
    }

    fn seconds(&mut self, s: f64) {
        self.frames((s / f64::from(DT)).ceil() as usize);
    }

    /// Runs frames until `f` holds, for at most `s` seconds.
    fn until(&mut self, s: f64, f: impl Fn(&Self) -> bool) -> bool {
        for _ in 0..(s / f64::from(DT)).ceil() as usize {
            if f(self) {
                return true;
            }
            self.frame(Vec::new());
        }
        f(self)
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![press(key, modifiers, true)]);
        self.frame(vec![press(key, modifiers, false)]);
    }

    fn text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())]);
    }

    fn hover(&mut self, p: Pos2) {
        self.frame(vec![Event::PointerMoved(p)]);
    }

    fn click(&mut self, p: Pos2) {
        self.frame(vec![
            Event::PointerMoved(p),
            button(p, PointerButton::Primary, true),
        ]);
        self.frame(vec![button(p, PointerButton::Primary, false)]);
    }

    fn drag(&mut self, b: PointerButton, from: Pos2, to: Pos2) {
        self.frame(vec![Event::PointerMoved(from), button(from, b, true)]);
        for k in 1..=8 {
            let p = from + (to - from) * (k as f32 / 8.0);
            self.frame(vec![Event::PointerMoved(p)]);
        }
        self.frame(vec![button(to, b, false)]);
    }

    fn anchor(&self, name: &str) -> Option<Rect> {
        if name == "canvas" || name.starts_with("demo:") || name.starts_with("welcome:") {
            anchors::get(&self.ctx, name)
        } else {
            anchors::find(&self.ctx, name)
        }
    }

    fn canvas(&self) -> Rect {
        self.anchor("canvas").expect("the canvas is drawn")
    }

    /// A point of the canvas, in fractions of its size, clear of the coach
    /// mark (which sits in the canvas's top-right corner).
    fn on_canvas(&self, u: f32, v: f32) -> Pos2 {
        let c = self.canvas();
        Pos2::new(c.left() + u * c.width(), c.top() + v * c.height())
    }

    fn start_tour(&mut self, step: usize) {
        self.app.start_demo_at(demo::Source::Bundled(TOUR), step);
        assert!(self.app.player.is_some(), "the Tour starts");
        self.frames(2);
    }

    fn player(&self) -> &Player {
        self.app.player.as_ref().expect("the Tour is playing")
    }

    fn step(&self) -> Option<usize> {
        self.app.player.as_ref().map(Player::step_index)
    }

    fn done(&self) -> bool {
        self.app.player.as_ref().is_some_and(Player::step_done)
    }

    fn command(&mut self, c: Command) {
        self.app.demo_commands(vec![c]);
        self.frame(Vec::new());
    }

    /// The GPU's part of a bookmark: its image arrives.
    fn bookmark_image_arrives(&mut self) {
        assert!(
            self.app.pending_bookmark.is_some(),
            "a bookmark is waiting for its image"
        );
        self.app
            .save_bookmark(&ColorImage::filled([8, 6], Color32::DARK_BLUE));
        self.frame(Vec::new());
    }

    /// Everything a demo must put back, as text (the Tour's resume step
    /// aside: leaving part way is meant to set it).
    fn fingerprint(&self) -> String {
        let a = &self.app;
        let v = &a.view;
        let settings = Settings {
            tour_step: None,
            ..a.settings.clone()
        };
        format!(
            "{:?}\n{}\n{:?}\n{:?}\n{:?}\n{:?} {:?} {} {} {:?}\n{:?} {}",
            a.doc,
            a.history.fingerprint(),
            a.dock,
            a.inspector_tab,
            settings,
            v.tool,
            v.quality,
            v.crosshair,
            v.orbits,
            v.zoom_box,
            a.colors.cycling,
            a.julia_preview
        )
    }
}

/// How a Tour step is done in a test.
struct Way {
    /// Sets the app up before the step starts.
    prepare: fn(&mut Harness),
    /// Does what the step asks, as a user would.
    user: fn(&mut Harness),
    /// What happens after the user or Show me acted (the GPU's part).
    after: fn(&mut Harness),
}

fn nothing(_: &mut Harness) {}

/// M7b: "Each step's `until` condition is met by a simulated user action
/// and by its Show me". The step must not be done before, must be done
/// after, and must then move on to the next step by itself.
fn check_step(i: usize, way: Way) {
    let (demo, _, _) = format::open(TOUR).unwrap();
    assert!(
        demo.steps[i].until.is_some(),
        "step {i} waits for something"
    );
    assert!(!demo.steps[i].show_me.is_empty(), "step {i} has a Show me");
    for by_show_me in [false, true] {
        let how = if by_show_me { "Show me" } else { "the user" };
        let mut h = Harness::new(SIZES[0]);
        (way.prepare)(&mut h);
        h.start_tour(i);
        h.seconds(0.5);
        assert_eq!(h.step(), Some(i));
        assert!(!h.done(), "step {i} was done before anything happened");
        if by_show_me {
            assert!(h.player().can_show_me());
            h.command(Command::ShowMe);
            assert!(h.player().showing(), "step {i}: Show me plays");
            assert!(
                h.until(15.0, |h| !h.player().showing()),
                "step {i}: Show me never ended"
            );
        } else {
            (way.user)(&mut h);
        }
        (way.after)(&mut h);
        assert!(
            h.until(3.0, Harness::done),
            "step {i} ({}) was not met by {how}",
            demo.steps[i].name
        );
        assert!(
            h.until(DONE_PAUSE + 1.0, |h| h.step() == Some(i + 1)),
            "step {i} did not move on after {how} met it"
        );
    }
}

#[test]
fn tour_step_2_zoom() {
    check_step(
        1,
        Way {
            prepare: nothing,
            user: |h| {
                // Pinch to zoom, three times 1.8x, with the pointer on the canvas.
                h.hover(h.on_canvas(0.3, 0.6));
                for _ in 0..3 {
                    h.frame(vec![Event::Zoom(1.8)]);
                }
            },
            after: nothing,
        },
    );
}

#[test]
fn tour_step_3_zoom_box() {
    check_step(
        2,
        Way {
            prepare: nothing,
            user: |h| {
                assert_eq!(h.app.view.tool, Tool::Box);
                let (a, b) = (h.on_canvas(0.15, 0.45), h.on_canvas(0.4, 0.75));
                h.drag(PointerButton::Primary, a, b);
            },
            after: nothing,
        },
    );
}

#[test]
fn tour_step_4_pan() {
    check_step(
        3,
        Way {
            prepare: nothing,
            user: |h| {
                let (a, b) = (h.on_canvas(0.15, 0.6), h.on_canvas(0.5, 0.6));
                h.drag(PointerButton::Secondary, a, b);
            },
            after: nothing,
        },
    );
}

#[test]
fn tour_step_5_undo() {
    check_step(
        4,
        Way {
            // Something to undo: a view History has recorded.
            prepare: |h| {
                h.app.doc.view.mag *= 3.0;
                h.app.doc.sync_precise_center();
                h.seconds(0.6);
                assert!(h.app.history.can_undo(&h.app.doc));
            },
            user: |h| h.key(Key::Z, cmd()),
            after: nothing,
        },
    );
}

#[test]
fn tour_step_6_julia() {
    check_step(
        5,
        Way {
            prepare: nothing,
            user: |h| {
                h.hover(h.on_canvas(0.3, 0.55));
                h.key(Key::J, Modifiers::NONE);
                assert!(h.app.julia_preview);
                h.key(Key::Space, Modifiers::NONE);
            },
            after: nothing,
        },
    );
}

#[test]
fn tour_step_7_back_again() {
    check_step(
        6,
        Way {
            prepare: |h| h.app.doc.toggle_julia(Some(Complex::new(-0.7453, 0.1127))),
            user: |h| {
                h.hover(h.on_canvas(0.3, 0.55));
                h.key(Key::Space, Modifiers::NONE);
            },
            after: nothing,
        },
    );
}

#[test]
fn tour_step_8_parameters() {
    check_step(
        7,
        Way {
            prepare: nothing,
            user: |h| {
                // Drag the Max iterations label to the right.
                assert_eq!(h.app.inspector_tab, InspectorTab::Parameters);
                let r = h.anchor("field:max_iter").expect("Max iterations is shown");
                let from = Pos2::new(r.left() + 12.0, r.center().y);
                h.drag(PointerButton::Primary, from, from + Vec2::new(90.0, 0.0));
            },
            after: nothing,
        },
    );
}

#[test]
fn tour_step_9_color() {
    check_step(
        8,
        Way {
            prepare: nothing,
            user: |h| {
                assert_eq!(h.app.inspector_tab, InspectorTab::Palette);
                crate::demo::scene::use_preset(&mut h.app.doc, "Ember");
                h.frame(Vec::new());
                h.key(Key::C, Modifiers::NONE);
                assert!(h.app.colors.cycling.playing);
            },
            after: nothing,
        },
    );
}

#[test]
fn tour_step_10_other_fractals() {
    check_step(
        9,
        Way {
            // The colors picked in step 9.
            prepare: |h| {
                crate::demo::scene::use_preset(&mut h.app.doc, "Ember");
            },
            user: |h| {
                // The type picker: T, type a name, Enter.
                h.key(Key::T, Modifiers::NONE);
                assert!(h.app.type_picker.is_some());
                h.text("newtbasin");
                h.key(Key::Enter, Modifiers::NONE);
            },
            // Either way the type changes and the colors stay.
            after: |h| {
                assert_eq!(h.app.doc.builtin().map(|t| t.name), Some("newtbasin"));
                assert_eq!(h.app.doc.palette_name, "Ember");
            },
        },
    );
}

#[test]
fn tour_step_11_keep_it() {
    check_step(
        10,
        Way {
            prepare: nothing,
            user: |h| h.key(Key::D, cmd()),
            after: |h| {
                h.seconds(0.2);
                h.bookmark_image_arrives();
            },
        },
    );
}

/// Show me's bookmark is offered for removal, on the next card too, and
/// one click deletes it; a bookmark the user made is theirs.
#[test]
fn show_me_offers_to_remove_its_bookmark() {
    let mut h = Harness::new(SIZES[0]);
    h.start_tour(10);
    h.command(Command::ShowMe);
    h.seconds(1.0);
    h.bookmark_image_arrives();
    let path = h.app.bookmarks.items.last().unwrap().path.clone();
    assert!(path.exists());
    assert!(h.until(DONE_PAUSE + 1.0, |h| h.step() == Some(11)));
    assert!(
        h.player().made_bookmark().is_some(),
        "the last card still offers removal"
    );
    h.command(Command::RemoveBookmark);
    assert!(!path.exists());
    assert!(h.app.bookmarks.items.is_empty());
    assert!(h.player().made_bookmark().is_none());

    // The user's own bookmark is not offered for removal.
    let mut h = Harness::new(SIZES[0]);
    h.start_tour(10);
    h.key(Key::D, cmd());
    h.bookmark_image_arrives();
    assert!(h.done());
    assert!(h.player().made_bookmark().is_none());
}

/// The first and last steps: Welcome waits for Next; Where next ends the
/// Tour with its buttons.
#[test]
fn the_first_step_waits_for_next_and_the_last_ends_with_its_buttons() {
    let mut h = Harness::new(SIZES[0]);
    h.app.doc.view.mag = 50.0;
    h.start_tour(0);
    let whole = Document::default().view.mag;
    assert!(
        (h.app.doc.view.mag / whole - 1.0).abs() < 1e-6,
        "step 1 loads the whole set"
    );
    assert!(!h.player().can_show_me());
    h.seconds(3.0);
    assert_eq!(h.step(), Some(0), "Welcome waits for Next");
    h.command(Command::Next);
    assert_eq!(h.step(), Some(1));

    // "Keyboard" keeps the view and opens the keyboard sheet.
    h.command(Command::Seek(11));
    h.app.doc.view.mag = 7.0;
    h.command(Command::Button("Keyboard".into()));
    assert!(h.app.player.is_none());
    assert!(h.app.show_keyboard);
    assert_eq!(h.app.doc.view.mag, 7.0);
    assert_eq!(
        h.app.settings.tour_step, None,
        "a finished Tour is not resumed"
    );

    // "Back to where I was" restores everything.
    let mut h = Harness::new(SIZES[0]);
    let before = h.fingerprint();
    h.start_tour(11);
    h.app.doc.view.mag = 7.0;
    h.command(Command::Button("back".into()));
    assert!(h.app.player.is_none());
    assert_eq!(h.fingerprint(), before);
}

/// A step already done when it is reached passes at once; going Back to
/// a done step shows it done without bouncing forward.
#[test]
fn steps_done_early_pass_and_back_does_not_bounce() {
    let mut h = Harness::new(SIZES[0]);
    h.app.doc.toggle_julia(Some(Complex::new(-0.7453, 0.1127)));
    h.start_tour(5);
    assert!(h.until(1.0, Harness::done), "already in a Julia set");
    assert!(h.until(DONE_PAUSE + 1.0, |h| h.step() == Some(6)));
    h.command(Command::Back);
    assert_eq!(h.step(), Some(5));
    h.seconds(DONE_PAUSE + 1.0);
    assert_eq!(h.step(), Some(5), "Back stays where it was asked to go");
    assert!(h.done());
}

/// M7b: "Every anchor in the tour resolves to a visible widget at window
/// sizes 1280×800 and 2560×1600". Inspector fields lie inside the
/// Inspector, History and Bookmarks inside the Library, and the coach mark
/// itself is on screen.
#[test]
fn every_tour_anchor_is_visible_at_both_window_sizes() {
    let (demo, _, _) = format::open(TOUR).unwrap();
    for size in SIZES {
        let mut h = Harness::new(size);
        let screen = Rect::from_min_size(Pos2::ZERO, h.size);
        for (i, step) in demo.steps.iter().enumerate() {
            h.start_tour(i);
            h.frames(2);
            let mut names: Vec<String> = step.anchor.iter().map(|a| a.name.clone()).collect();
            for m in &step.show_me {
                if let ShowMe::Highlight(a) = m {
                    names.push(a.name.clone());
                }
            }
            for name in &names {
                let r = h
                    .anchor(name)
                    .unwrap_or_else(|| panic!("{size:?} step {i}: `{name}` is not drawn"));
                assert!(
                    r.width() >= 4.0 && r.height() >= 4.0 && screen.contains_rect(r),
                    "{size:?} step {i}: `{name}` at {r:?} is not on screen"
                );
                let inside = if name.starts_with("field:") || name.starts_with("tab:") {
                    Some("panel:Inspector")
                } else if name == "panel:History" || name == "panel:Bookmarks" {
                    Some("panel:Library")
                } else {
                    None
                };
                if let Some(panel) = inside {
                    let p = h.anchor(panel).unwrap();
                    assert!(
                        p.expand(1.0).contains_rect(r),
                        "{size:?} step {i}: `{name}` at {r:?} is outside {panel} {p:?}"
                    );
                }
            }
            // The card is on screen, in the corner of the canvas, and never
            // covers what the step points at (bar the canvas it sits in).
            let card = h.anchor("demo:card").expect("the coach mark is drawn");
            assert!(
                screen.contains_rect(card),
                "{size:?} step {i}: the card {card:?} is off screen"
            );
            let canvas = h.anchor("canvas").unwrap();
            assert!(
                canvas.contains_rect(card),
                "{size:?} step {i}: the card {card:?} is not in the canvas {canvas:?}"
            );
            for name in names.iter().filter(|n| *n != "canvas") {
                let r = h.anchor(name).unwrap();
                assert!(
                    !card.intersects(r),
                    "{size:?} step {i}: the card {card:?} covers `{name}` {r:?}"
                );
            }
            h.app.end_demo(Exit::Restore, Then::Nothing);
        }
    }
}

/// The coach mark stays where it is while a step plays, whatever the step
/// points at in turn or Show me highlights: it sits in the canvas's
/// bottom-right corner (a card that hopped between anchors was hard to
/// read).
#[test]
fn the_coach_mark_stays_in_the_canvas_corner() {
    let (demo, _, _) = format::open(TOUR).unwrap();
    for size in SIZES {
        let mut h = Harness::new(size);
        for (i, step) in demo.steps.iter().enumerate() {
            h.start_tour(i);
            h.frames(2);
            let card = h.anchor("demo:card").expect("the coach mark is drawn");
            let canvas = h.anchor("canvas").unwrap();
            assert!(
                (canvas.right() - card.right() - 16.0).abs() < 1.0
                    && (canvas.bottom() - card.bottom() - 16.0).abs() < 1.0,
                "{size:?} step {i}: the card {card:?} is not in the corner of {canvas:?}"
            );
            // It may grow (a "Done" line) but its corner stays put: ten
            // seconds on, and while Show me plays and points at things.
            let stays = |h: &Harness, when: &str| {
                let now = h.anchor("demo:card").unwrap();
                assert!(
                    (now.right() - card.right()).abs() < 0.5
                        && (now.bottom() - card.bottom()).abs() < 0.5,
                    "{size:?} step {i} ({}): the card moved {when}: {card:?} to {now:?}",
                    step.name
                );
            };
            let same_step = |h: &Harness| h.app.player.as_ref().map(Player::step_index) == Some(i);
            for _ in 0..4 {
                h.seconds(2.5);
                if !same_step(&h) {
                    break;
                }
                stays(&h, "as the step played");
            }
            if same_step(&h) && h.app.player.as_ref().is_some_and(Player::can_show_me) {
                h.command(Command::ShowMe);
                for _ in 0..8 {
                    h.seconds(0.5);
                    if !same_step(&h) {
                        break;
                    }
                    stays(&h, "during Show me");
                }
            }
            h.app.end_demo(Exit::Restore, Then::Nothing);
        }
    }
}

/// M7b: "The app stays fully usable during the tour": keys, the mouse,
/// menus' windows and Esc for them all work as usual, and only an Esc
/// nothing else wanted leaves.
#[test]
fn the_app_stays_usable_during_the_tour() {
    let mut h = Harness::new(SIZES[0]);
    h.start_tour(2);
    h.key(Key::Num3, Modifiers::NONE);
    assert_eq!(h.app.view.tool, Tool::Pan);
    let mag = h.app.doc.view.mag;
    h.key(Key::Equals, cmd());
    assert!((h.app.doc.view.mag / mag - 2.0).abs() < 1e-9);
    let center = h.app.doc.view.center;
    let (a, b) = (h.on_canvas(0.2, 0.6), h.on_canvas(0.35, 0.7));
    h.drag(PointerButton::Primary, a, b);
    assert_ne!(h.app.doc.view.center, center, "the pan tool drags the view");
    h.key(Key::F1, Modifiers::NONE);
    assert!(h.app.show_keyboard);
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.app.show_keyboard, "Esc closes the keyboard sheet first");
    assert!(h.app.player.is_some(), "and the Tour goes on");
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.app.player.is_none(), "a second Esc leaves the Tour");
}

/// M7b: "Skip/Esc work at every step", putting everything back, and a
/// Tour left part way is offered for resuming at that step.
#[test]
fn skip_and_esc_leave_at_every_step_and_put_everything_back() {
    let (demo, _, _) = format::open(TOUR).unwrap();
    let last = demo.steps.len() - 1;
    for esc in [true, false] {
        let mut h = Harness::new(SIZES[0]);
        // Someone's app: a deeper view in History, another palette and tab.
        h.app.doc.view.mag = 12.0;
        h.app.doc.sync_precise_center();
        h.seconds(0.6);
        crate::demo::scene::use_preset(&mut h.app.doc, "Moss");
        h.app.inspector_tab = InspectorTab::Location;
        h.seconds(0.6);
        let before = h.fingerprint();
        for i in 0..=last {
            h.start_tour(i);
            // The user does things during the step.
            h.app.doc.view.mag *= 5.0;
            h.key(Key::C, Modifiers::NONE);
            h.seconds(0.6);
            if esc {
                // The first Esc stops the cycling the user started; the
                // next one, which nothing else wants, leaves.
                for _ in 0..2 {
                    if h.app.player.is_some() {
                        h.key(Key::Escape, Modifiers::NONE);
                    }
                }
            } else {
                h.command(Command::Leave(Exit::Restore));
            }
            assert!(h.app.player.is_none(), "step {i}: the Tour ended");
            assert_eq!(h.fingerprint(), before, "step {i}: everything is back");
            let resume = (i > 0 && i < last).then_some(i);
            assert_eq!(h.app.settings.tour_step, resume, "step {i}");
            h.app.settings.tour_step = None;
        }
    }
}

/// Leaving part way stores the step, in the settings file too; taking the
/// Tour again resumes there, and finishing it forgets the step.
#[test]
fn a_tour_left_part_way_resumes_there() {
    let mut h = Harness::new(SIZES[0]);
    h.app.take_tour();
    assert_eq!(h.step(), Some(0));
    for _ in 0..3 {
        h.command(Command::Next);
    }
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.app.settings.tour_step, Some(3));
    let saved = Settings::load_from(&h.dir.join(crate::settings::FILE_NAME));
    assert_eq!(saved.tour_step, Some(3));
    h.app.take_tour();
    assert_eq!(h.step(), Some(3), "Resume the tour");
    h.command(Command::Seek(11));
    h.command(Command::Button("keep".into()));
    assert!(h.app.player.is_none());
    assert_eq!(h.app.settings.tour_step, None);
    h.app.take_tour();
    assert_eq!(
        h.step(),
        Some(0),
        "a finished Tour starts from the beginning"
    );
}

/// The first-run Welcome window offers the Tour, unless the setting says
/// not to.
#[test]
fn the_welcome_window_offers_the_tour() {
    let mut h = Harness::with_settings(SIZES[0], Settings::default());
    assert!(h.app.welcome);
    let b = h
        .anchor("welcome:tour")
        .expect("the Welcome window offers the Tour");
    h.click(b.center());
    h.frame(Vec::new());
    assert_eq!(h.step(), Some(0), "the Tour started");
    assert!(!h.app.welcome);
    assert!(h.app.settings.asked_for_fractint_folder);

    let h = Harness::with_settings(
        SIZES[0],
        Settings {
            offer_tour: false,
            ..Settings::default()
        },
    );
    assert!(h.app.welcome);
    assert!(h.anchor("welcome:tour").is_none());
}
