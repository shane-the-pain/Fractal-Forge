// SPDX-License-Identifier: GPL-3.0-or-later

//! The Showcase in the whole app, driven through egui's input without a
//! window or a GPU: the Notes panel toggles with N and the control bar
//! without changing the show's timing, and attract mode starts when the app
//! has been idle, loops, and gives way to any input, which it swallows.

use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2};

use super::harness::*;
use super::*;

/// The default window size.
const SIZE: [f32; 2] = [1440.0, 900.0];

fn showcase(h: &mut Harness) {
    h.app.start_demo(demo::Source::Bundled(SHOWCASE));
    h.frames(2);
    assert!(h.app.player.as_ref().is_some_and(Player::is_showcase));
}

#[test]
fn the_notes_panel_toggles_with_n_and_the_control_bar() {
    let mut h = Harness::new(SIZE);
    showcase(&mut h);
    let full = h.canvas();
    assert!(!h.app.settings.demo_notes, "off by default");
    assert!(h.anchor("demo:notes").is_none());

    // N slides it in from the right; the stage gives up the room.
    h.key(Key::N, Modifiers::NONE);
    h.seconds(0.5);
    assert!(h.app.settings.demo_notes, "the choice is remembered");
    let notes = h.anchor("demo:notes").expect("the panel shows");
    assert!(
        notes.right() > SIZE[0] - 30.0 && notes.width() > 250.0,
        "{notes:?}"
    );
    let stage = h.canvas();
    assert!(stage.right() <= notes.left(), "{stage:?} beside {notes:?}");
    assert!(stage.width() < full.width() - 300.0);

    // The control bar's Notes button takes it away again.
    h.hover(h.on_canvas(0.5, 0.5));
    let button = h
        .anchor("demo:notes-button")
        .expect("the control bar has a Notes button");
    h.click(button.center());
    h.seconds(0.5);
    assert!(!h.app.settings.demo_notes);
    assert!(h.anchor("demo:notes").is_none());
    assert!((h.canvas().width() - full.width()).abs() < 1.0);
    assert!(h.app.player.is_some(), "the show goes on");
}

#[test]
fn the_notes_panel_does_not_change_the_shows_timing() {
    let played = |notes: bool| {
        let mut h = Harness::with_settings(
            SIZE,
            Settings {
                asked_for_fractint_folder: true,
                demo_notes: notes,
                ..Settings::default()
            },
        );
        showcase(&mut h);
        h.seconds(8.0);
        assert_eq!(h.anchor("demo:notes").is_some(), notes);
        (h.player().position(), h.player().clock_elapsed())
    };
    assert_eq!(played(true), played(false));
}

/// An app that has been used, with attract mode after a minute.
fn idle_app(explained: bool) -> Harness {
    let mut h = Harness::with_settings(
        SIZE,
        Settings {
            asked_for_fractint_folder: true,
            attract: true,
            attract_minutes: 1,
            attract_explained: explained,
            ..Settings::default()
        },
    );
    // A view of the user's own, with History behind it.
    h.app.doc.view.mag = 40.0;
    h.app.doc.view.center = ff_core::Complex::new(-0.75, 0.1);
    h.app.doc.sync_precise_center();
    h.app.history.commit(&h.app.doc);
    h.frames(2);
    h
}

#[test]
fn attract_mode_starts_after_the_idle_time_and_loops() {
    let mut h = idle_app(false);
    h.seconds(58.0);
    assert!(h.app.player.is_none(), "not before the idle time");
    // Any input starts the wait again.
    h.hover(h.on_canvas(0.4, 0.4));
    h.seconds(58.0);
    assert!(
        h.app.player.is_none(),
        "the wait started again at the input"
    );
    h.seconds(4.0);
    assert!(h.app.attract.playing(), "the Showcase plays when idle");
    assert!(h.player().is_showcase());
    // The first time, a caption says why, once.
    assert!(h.app.attract_caption.is_some());
    assert!(h.app.settings.attract_explained);
    assert!(h.anchor("demo:notes").is_none(), "no Notes in attract mode");

    // No end card: after the last scene it starts again.
    let last = h.player().demo.steps.len() - 1;
    h.app.demo_commands(vec![Command::Seek(last)]);
    let end_card = h.player().timeline().plans[last].duration;
    h.seconds(end_card + 1.5);
    let p = h.player();
    assert!(!p.is_finished(), "it loops");
    assert_eq!(p.position().0, 0, "back at the cold open");
    assert!(h.app.attract.playing());
}

/// Input to send, frame by frame, worked out from the app under test.
type Input = fn(&Harness) -> Vec<Vec<Event>>;

#[test]
fn any_input_ends_attract_mode_with_everything_restored_and_is_swallowed() {
    let inputs: [(&str, Input); 4] = [
        // Space would switch to a Julia set.
        ("a key", |_| {
            vec![
                vec![press(Key::Space, Modifiers::NONE, true)],
                vec![press(Key::Space, Modifiers::NONE, false)],
            ]
        }),
        // A pinch would zoom.
        ("a pinch", |_| vec![vec![Event::Zoom(2.0)]]),
        // A click would zoom in with the zoom tool.
        ("a click", |h| {
            let p = h.on_canvas(0.5, 0.5);
            vec![
                vec![
                    Event::PointerMoved(p),
                    button(p, PointerButton::Primary, true),
                ],
                vec![button(p, PointerButton::Primary, false)],
            ]
        }),
        ("the pointer moving", |h| {
            vec![
                vec![Event::PointerMoved(h.on_canvas(0.3, 0.3))],
                vec![Event::PointerMoved(Pos2::new(700.0, 400.0))],
            ]
        }),
    ];
    for (what, events) in inputs {
        let mut h = idle_app(true);
        let before = h.fingerprint();
        h.seconds(61.0);
        assert!(h.app.attract.playing(), "{what}: attract mode is on");
        h.seconds(3.0);
        for frame in events(&h) {
            h.frame(frame);
        }
        h.frames(3);
        assert!(h.app.player.is_none(), "{what} ends attract mode");
        assert!(!h.app.attract.playing());
        assert_eq!(h.fingerprint(), before, "{what}: everything is as it was");
    }
}
