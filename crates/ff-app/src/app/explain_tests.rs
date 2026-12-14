// SPDX-License-Identifier: GPL-3.0-or-later

//! The Explain panel in the whole app (M9a), driven through egui's input.

use eframe::egui::{Key, Modifiers, PointerButton, Vec2};

use super::harness::{cmd, Harness};
use super::*;

const SIZE: [f32; 2] = [1280.0, 800.0];

fn cmd_shift() -> Modifiers {
    cmd() | Modifiers::SHIFT
}

/// M9a: "The panel opens on start by default; ticking 'Don't show this on
/// opening' keeps it closed on the next start, and the Settings option
/// reopens it."
#[test]
fn the_panel_opens_on_start_unless_told_not_to() {
    let mut h = Harness::new(SIZE);
    assert!(h.app.explain_open(), "open on a first start");
    let panel = h.anchor("panel:Explain").expect("the panel is drawn");
    let inspector = h.anchor("panel:Inspector").unwrap();
    assert!(panel.top() > inspector.top(), "below the inspector");
    assert!(h.app.learn.explain.shown().is_some(), "with text at once");
    // Tick "Don't show this on opening": saved, but the panel stays.
    let tick = h
        .anchor("explain:dont-show")
        .expect("the checkbox is drawn");
    h.click(tick.center());
    assert!(!h.app.settings.explain_on_open);
    assert!(h.app.explain_open());
    let path = h.app.settings_path.clone().unwrap();
    let saved = Settings::load_from(&path);
    assert!(!saved.explain_on_open);
    // The next start: closed.
    let mut next = Harness::with_settings(SIZE, saved.clone());
    assert!(!next.app.explain_open());
    assert!(next.anchor("panel:Explain").is_none());
    // View > Explain panel (Cmd/Ctrl+Shift+I) opens it, and again closes it.
    next.key(Key::I, cmd_shift());
    assert!(next.app.explain_open());
    assert!(next.anchor("panel:Explain").is_some());
    next.key(Key::I, cmd_shift());
    assert!(!next.app.explain_open());
    // The Settings option is the same setting.
    next.app.settings.explain_on_open = true;
    next.app.save_settings();
    let again = Harness::with_settings(
        SIZE,
        Settings::load_from(&next.app.settings_path.clone().unwrap()),
    );
    assert!(again.app.explain_open());
}

/// M9a: "The panel updates within 500 ms of the view settling and costs
/// the canvas no frames." Nothing is worked out while the view moves; the
/// text follows within 500 ms of the view coming to rest.
#[test]
fn the_panel_follows_the_view_once_it_settles() {
    let mut h = Harness::new(SIZE);
    let before = h.app.learn.explain.updates;
    assert!(before >= 1);
    let canvas = h.canvas();
    let from = canvas.center();
    // A slow right-drag pan, one step a frame for two seconds.
    h.frame(vec![
        egui::Event::PointerMoved(from),
        super::harness::button(from, PointerButton::Secondary, true),
    ]);
    let mut slowest = std::time::Duration::ZERO;
    for k in 1..=60 {
        let p = from + Vec2::new(-3.0 * k as f32, 1.0 * k as f32);
        let t = std::time::Instant::now();
        h.frame(vec![egui::Event::PointerMoved(p)]);
        slowest = slowest.max(t.elapsed());
        assert_eq!(
            h.app.learn.explain.updates, before,
            "frame {k}: the text was worked out while the view moved"
        );
    }
    let end = from + Vec2::new(-180.0, 60.0);
    h.frame(vec![super::harness::button(
        end,
        PointerButton::Secondary,
        false,
    )]);
    let moved_center = h.app.doc.view.center;
    assert_ne!(
        h.app.learn.explain.shown().unwrap().subject.center,
        moved_center
    );
    // Within 500 ms of the last move, the text is about the new view.
    let settled = h.until(0.5, |h| h.app.learn.explain.updates > before);
    assert!(settled, "the text did not follow within 500 ms");
    let shown = h.app.learn.explain.shown().unwrap();
    assert_eq!(shown.subject.center, moved_center);
    assert_eq!(h.app.learn.explain.updates, before + 1);
    assert!(
        shown.took < std::time::Duration::from_millis(5),
        "working it out took {:?}",
        shown.took
    );
    // The panel's frames are ordinary UI frames (no GPU here; generous
    // bound for slow CI machines).
    assert!(
        slowest < std::time::Duration::from_millis(250),
        "{slowest:?}"
    );
}

/// A glossary link in the panel opens the glossary window at its entry;
/// Esc closes it, and Help > Glossary opens it again.
#[test]
fn a_term_opens_the_glossary() {
    let mut h = Harness::new(SIZE);
    h.frames(12);
    let term = h
        .anchor("term:mandelbrot set")
        .expect("the panel links the Mandelbrot set");
    h.click(term.center() + Vec2::new(2.0, 0.0));
    assert!(h.app.learn.glossary.open);
    assert_eq!(
        h.app.learn.glossary.selected.as_deref(),
        Some("Mandelbrot set")
    );
    h.frames(2);
    assert!(h.anchor("window:Glossary").is_some());
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.app.learn.glossary.open);
    h.key(Key::G, cmd_shift());
    assert!(h.app.learn.glossary.open);
}

/// The depth buttons change the text and are saved.
#[test]
fn depth_adds_text_and_is_saved() {
    let mut h = Harness::new(SIZE);
    h.frames(12);
    assert_eq!(
        h.app.settings.explain_depth,
        crate::settings::ExplainDepth::Plain
    );
    // Plain text has no Julia toggle chip; More adds one.
    assert!(h.anchor("term:julia set").is_none());
    let more = h.anchor("explain:More").expect("depth buttons are drawn");
    h.click(more.center());
    h.frames(2);
    assert_eq!(
        h.app.settings.explain_depth,
        crate::settings::ExplainDepth::More
    );
    assert!(h.anchor("term:julia set").is_some(), "More text is shown");
    let saved = Settings::load_from(&h.app.settings_path.clone().unwrap());
    assert_eq!(saved.explain_depth, crate::settings::ExplainDepth::More);
}

/// The part labels switch is a View command and a saved setting.
#[test]
fn part_labels_toggle_and_are_saved() {
    let mut h = Harness::new(SIZE);
    assert!(!h.app.view.part_labels);
    h.key(Key::L, cmd_shift());
    assert!(h.app.view.part_labels && h.app.settings.part_labels);
    assert_eq!(h.app.is_on(Action::PartLabels), Some(true));
    let saved = Settings::load_from(&h.app.settings_path.clone().unwrap());
    assert!(saved.part_labels);
    let next = Harness::with_settings(SIZE, saved);
    assert!(next.app.view.part_labels);
}

/// Beside a Julia set the panel says where c is, and its map (with a GPU)
/// moves c: here the document is moved as the map would move it, and the
/// text follows once c holds still.
#[test]
fn julia_text_follows_c() {
    let mut h = Harness::new(SIZE);
    h.app
        .doc
        .toggle_julia(Some(ff_core::Complex::new(-1.0, 0.0)));
    h.seconds(1.0);
    let ids = |h: &Harness| -> Vec<String> {
        h.app
            .learn
            .explain
            .shown()
            .unwrap()
            .blocks
            .iter()
            .map(|b| b.id.clone())
            .collect()
    };
    assert!(
        ids(&h).contains(&"julia-c-bulb".to_string()),
        "{:?}",
        ids(&h)
    );
    let c = crate::learn::cmap::point_on_map(&h.app.doc, 0.85, 0.5).unwrap();
    h.app.doc.params.p[0] = c;
    h.seconds(1.0);
    assert!(
        ids(&h).contains(&"julia-c-outside".to_string()),
        "{:?}",
        ids(&h)
    );
}
