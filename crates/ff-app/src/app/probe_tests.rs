// SPDX-License-Identifier: GPL-3.0-or-later

//! The point probe in the whole app (M9b), driven through egui's input.

use eframe::egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Rect, TouchPhase, Vec2,
};

use super::harness::Harness;
use super::*;
use crate::demo::{Command, Exit};

const SIZE: [f32; 2] = [1280.0, 800.0];
const NONE: Modifiers = Modifiers::NONE;

/// Draws a frame (which starts the probe's run if it is not running yet),
/// waits for the run, then draws a frame with the result.
fn finish(h: &mut Harness) {
    h.frames(1);
    h.app.view.probe.finish();
    h.frames(1);
}

/// Scrolls the Explain panel with the mouse wheel until `name` is in view.
fn scroll_to(h: &mut Harness, name: &str) -> Rect {
    let panel = h.anchor("panel:Explain").expect("the panel is drawn");
    for _ in 0..60 {
        if let Some(r) = h.anchor(name).filter(|r| panel.contains_rect(*r)) {
            return r;
        }
        h.frame(vec![
            Event::PointerMoved(panel.center()),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -120.0),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Wheel,
                modifiers: NONE,
            },
        ]);
    }
    panic!("{name} never came into view");
}

/// M9b: "Reachable by mouse and keyboard (M5's rule)", the keyboard half.
/// P picks the Probe tool and, with no probe yet, probes the centre; `,`
/// and `.` step the orbit and Enter plays or pauses it; Shift+J has the
/// Julia preview follow it; Esc takes it away. The Probe tool is not saved
/// as the mouse tool.
#[test]
fn the_probe_works_from_the_keyboard() {
    let mut h = Harness::new(SIZE);
    h.key(Key::P, NONE);
    assert_eq!(h.app.view.tool, Tool::Probe);
    assert_eq!(
        h.app.view.probe.at.as_ref(),
        Some(&h.app.doc.precise_center),
        "with no probe yet, P probes the centre"
    );
    finish(&mut h);
    let probe = h.app.view.probe.probe.as_ref().expect("worked out");
    // The default view's centre, -0.5, is in the main cardioid: its orbit
    // stays and settles on a single point.
    assert!(!probe.fate.escaped());
    assert_eq!(probe.cycle.as_ref().map(|c| c.period), Some(1));
    let point = probe.point;
    assert!(h.app.view.probe.stepper.playing, "it plays from the start");
    h.key(Key::Enter, NONE);
    assert!(!h.app.view.probe.stepper.playing, "Enter pauses");
    let step = h.app.view.probe.stepper.step;
    h.key(Key::Period, NONE);
    assert_eq!(h.app.view.probe.stepper.step, step + 1, ". steps forward");
    h.key(Key::Comma, NONE);
    h.key(Key::Comma, NONE);
    assert_eq!(
        h.app.view.probe.stepper.step,
        step.saturating_sub(1),
        ", steps back"
    );
    h.key(Key::Enter, NONE);
    assert!(h.app.view.probe.stepper.playing, "Enter plays again");

    // Shift+J: the Julia preview follows the probe, and Space opens that
    // Julia set; the preview's own setting is left alone.
    let preview = h.app.julia_preview;
    h.key(Key::J, Modifiers::SHIFT);
    assert!(h.app.view.probe.julia);
    assert_eq!(h.app.julia_preview, preview);
    assert_eq!(h.app.probe_julia_point(), Some(point));

    // Another setting is saved meanwhile: the mouse tool is not the probe.
    h.key(Key::K, NONE);
    let saved = Settings::load_from(&h.app.settings_path.clone().unwrap());
    assert_eq!(saved.crosshair, h.app.view.crosshair, "saved");
    assert_eq!(saved.tool, Tool::Box);

    // Esc takes the probe away; the tool stays.
    h.key(Key::Escape, NONE);
    assert!(!h.app.view.probe.pinned());
    assert_eq!(h.app.view.tool, Tool::Probe);
    assert_eq!(h.app.probe_julia_point(), None);
}

/// The mouse half: "Probe a point" in the Explain panel picks the tool, a
/// click pins the probe at the pixel clicked, a drag pans without moving
/// it, and the stepper's buttons and the toolbar button work.
#[test]
fn the_probe_works_with_the_mouse() {
    let mut h = Harness::new(SIZE);
    h.frames(12);
    assert!(
        h.anchor("explain:probe").is_some(),
        "Go further offers the probe"
    );
    let offer = scroll_to(&mut h, "explain:probe");
    h.click(offer.center());
    assert_eq!(h.app.view.tool, Tool::Probe);
    assert!(h.app.view.probe.pinned(), "at the centre to begin with");

    let target = h.on_canvas(0.3, 0.4);
    h.click(target);
    finish(&mut h);
    let size = h.app.view.size;
    let probe = h.app.view.probe.probe.as_ref().expect("worked out");
    let want = [0.3 * size[0] as f32, 0.4 * size[1] as f32];
    assert!(
        (probe.pixel[0] as f32 - want[0]).abs() <= 1.5
            && (probe.pixel[1] as f32 - want[1]).abs() <= 1.5,
        "pinned at pixel {:?}, clicked near {want:?}",
        probe.pixel
    );
    assert!(h.anchor("explain:probe").is_none(), "pinned: not offered");

    // A left drag pans; the probe stays at its point.
    let at = h.app.view.probe.at.clone();
    let center = h.app.doc.view.center;
    let (a, b) = (h.on_canvas(0.5, 0.5), h.on_canvas(0.6, 0.55));
    h.drag(PointerButton::Primary, a, b);
    assert_ne!(h.app.doc.view.center, center, "a drag pans");
    assert_eq!(h.app.view.probe.at, at, "and leaves the probe where it is");

    // The stepper's play button.
    let play = h.anchor("probe:play").expect("the stepper is drawn");
    let playing = h.app.view.probe.stepper.playing;
    h.click(play.center());
    assert_ne!(h.app.view.probe.stepper.playing, playing);

    // Another tool, and the toolbar's 📍 back: the probe is still there.
    h.key(Key::Num1, NONE);
    assert_eq!(h.app.view.tool, Tool::Box);
    let button = h.anchor("action:ToolProbe").expect("in the toolbar");
    h.click(button.center());
    assert_eq!(h.app.view.tool, Tool::Probe);
    assert_eq!(h.app.view.probe.at, at);
}

/// The probe's keys are plain ones: with no probe, Esc still leaves the
/// Tour. With one, the first Esc takes the probe away and the next leaves;
/// leaving puts the probe back as it was before the demo.
#[test]
fn demos_put_the_probe_back() {
    let mut h = Harness::new(SIZE);
    h.start_tour(2);
    h.key(Key::Escape, NONE);
    assert!(h.app.player.is_none(), "no probe: Esc leaves the Tour");

    h.key(Key::P, NONE);
    let at = h.app.view.probe.at.clone();
    assert!(at.is_some());
    h.start_tour(2);
    h.key(Key::P, NONE);
    h.click(h.on_canvas(0.3, 0.6));
    assert!(h.app.view.probe.pinned());
    assert_ne!(h.app.view.probe.at, at, "moved during the Tour");
    h.key(Key::Escape, NONE);
    assert!(h.app.player.is_some(), "the first Esc is the probe's");
    assert!(!h.app.view.probe.pinned());
    h.key(Key::Escape, NONE);
    assert!(h.app.player.is_none(), "the next one leaves");
    assert_eq!(h.app.view.probe.at, at, "the probe is back");

    // No probe before the demo: none after it.
    h.key(Key::Escape, NONE);
    assert!(!h.app.view.probe.pinned());
    h.start_tour(2);
    h.key(Key::P, NONE);
    assert!(h.app.view.probe.pinned());
    h.command(Command::Leave(Exit::Restore));
    assert!(h.app.player.is_none());
    assert!(!h.app.view.probe.pinned());
}
