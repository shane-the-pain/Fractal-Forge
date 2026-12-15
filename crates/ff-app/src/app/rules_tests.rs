// SPDX-License-Identifier: GPL-3.0-or-later

//! The Rules panel in the whole app (M11c), driven through egui's input:
//! its key, opening beside Step mode, Edit a copy, the copy handles on the
//! canvas, saving to My rules and closing.

use std::sync::Arc;

use eframe::egui::{Key, Modifiers, PointerButton, Pos2};
use ff_core::drawn::Drawn;
use ff_core::ifs::Ifs;
use ff_core::Complex;

use super::harness::{cmd, Harness};
use super::*;
use crate::rules::{blank_ifs, Rule};

const SIZE: [f32; 2] = [1280.0, 800.0];
const NONE: Modifiers = Modifiers::NONE;

fn cmd_shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..cmd()
    }
}

fn triangle() -> Drawn {
    Drawn::Ifs {
        system: Arc::new(Ifs {
            name: "Triangle".into(),
            ..blank_ifs()
        }),
        file: "guide.par".into(),
    }
}

fn rules_open(h: &Harness) -> bool {
    h.app.dock.find_tab(&Tab::Rules).is_some()
}

/// Where world point `p` is on the canvas, as the canvas draws it.
fn screen(h: &Harness, p: [f64; 2]) -> Pos2 {
    let rect = h.canvas();
    let ppp = h.ctx.pixels_per_point();
    let size = crate::canvas::physical_size(rect.size(), ppp);
    let doc = &h.app.doc;
    let frame = crate::navigate::LocalFrame::new(size, doc.view.mag, doc.frame_terms);
    let (x, y) =
        crate::navigate::to_pixel(&frame.map(), Complex::new(p[0], p[1]) - doc.view.center)
            .expect("on the canvas");
    Pos2::new(
        rect.min.x + (x / f64::from(ppp)) as f32,
        rect.min.y + (y / f64::from(ppp)) as f32,
    )
}

#[test]
fn the_rules_panel_opens_and_closes_from_its_key() {
    let mut h = Harness::new(SIZE);
    assert!(!rules_open(&h));
    h.key(Key::Y, cmd_shift());
    assert!(rules_open(&h));
    h.key(Key::Y, cmd_shift());
    assert!(!rules_open(&h));
    // The View menu's command does the same.
    h.app.run(Action::RulesPanel);
    h.frames(1);
    assert!(rules_open(&h));
}

/// Step mode on an IFS opens the panel beside it; Edit a copy takes the
/// picture under a new name; dragging inside a copy moves only that map's
/// `e` and `f`, the steps stay put, and one Undo puts the map back.
#[test]
fn handles_change_the_rule_beside_step_mode() {
    let mut h = Harness::new(SIZE);
    h.app.library.rules_dir = Some(h.dir.join("rules"));
    std::fs::create_dir_all(h.dir.join("rules")).unwrap();
    std::fs::write(h.dir.join("rules/taken.ifs"), "Triangle {\n}\n").unwrap();
    h.app.doc.set_drawn(triangle());
    h.app.doc.refit_drawn();
    h.seconds(1.0);
    h.key(Key::G, NONE);
    assert!(h.app.view.step.is_open() && h.app.view.step.is_ifs());
    assert!(rules_open(&h), "the rules open beside the steps");
    h.key(Key::Home, NONE);
    h.key(Key::Period, NONE);
    h.seconds(0.5);
    let step = h.app.view.step.stepper.step;
    assert_eq!(step, 1);
    let view = h.app.doc.view;

    h.app.copy_rule();
    h.seconds(0.5);
    assert_eq!(h.app.rules.title(), "Rules: Triangle2 ●");
    assert!(
        h.app.doc.title().starts_with("Triangle2"),
        "{}",
        h.app.doc.title()
    );
    assert_eq!(h.app.view.step.stepper.step, step);
    assert_eq!(h.app.view.rule_handles, Some(0), "handles on the canvas");

    // Drag the middle of map 2's copy (the bottom right) by a little.
    let (_, start) = h.app.view.step.copies_box().expect("copies");
    let before = h.app.rules.ifs().unwrap().clone();
    let copy = before.maps[1].apply_box(&start);
    let c = copy.centre();
    let from = screen(&h, [c[0], c[1]]);
    let to = screen(&h, [c[0] + 0.1, c[1] + 0.05]);
    h.drag(PointerButton::Primary, from, to);
    h.seconds(0.5);
    let after = h.app.rules.ifs().unwrap().clone();
    assert_eq!(after.maps[0], before.maps[0]);
    assert_eq!(after.maps[2], before.maps[2]);
    let (m0, m1) = (before.maps[1], after.maps[1]);
    assert_eq!(m1.m, m0.m, "a move keeps the 2×2 part");
    assert!((m1.t[0] - m0.t[0] - 0.1).abs() < 0.01, "{:?}", m1.t);
    assert!((m1.t[1] - m0.t[1] - 0.05).abs() < 0.01, "{:?}", m1.t);
    assert_eq!(h.app.rules.selected, 1);
    assert_eq!(h.app.view.rule_handles, Some(1));
    assert_eq!(h.app.view.step.stepper.step, step);
    assert_eq!(h.app.doc.view, view, "the frame stays put");
    let Some(Drawn::Ifs { system, .. }) = h.app.doc.drawn() else {
        panic!("not an IFS")
    };
    assert_eq!(system.maps, after.maps);

    // The panel's Undo puts the map back on the canvas too.
    let out = h.app.rules.undo();
    h.app.rules_out(crate::rules::RulesOut {
        apply: out,
        ..Default::default()
    });
    h.seconds(0.5);
    assert_eq!(h.app.rules.ifs().unwrap().maps, before.maps);
    let Some(Drawn::Ifs { system, .. }) = h.app.doc.drawn() else {
        panic!("not an IFS")
    };
    assert_eq!(system.maps, before.maps);

    // Saved, the Library lists it.
    let path = h
        .app
        .rules
        .save(h.app.library.rules_dir.as_deref())
        .unwrap();
    h.app.rules_out(crate::rules::RulesOut {
        saved: true,
        ..Default::default()
    });
    assert!(h
        .app
        .library
        .rules
        .iter()
        .any(|(p, n)| *p == path && n == &["Triangle2"]));
    assert_eq!(h.app.rules.title(), "Rules: Triangle2");

    // Leaving Step mode keeps the panel; its Close button hides it.
    h.key(Key::Escape, NONE);
    assert!(!h.app.view.step.is_open());
    assert!(rules_open(&h));
    h.app.rules_out(crate::rules::RulesOut {
        close: true,
        ..Default::default()
    });
    assert!(!rules_open(&h));
    assert!(
        matches!(
            h.app.rules.buffer.as_ref().map(|b| &b.rule),
            Some(Rule::Ifs(_))
        ),
        "the rule stays open"
    );
}

/// A new rule replaces the picture and opens the panel.
#[test]
fn a_new_rule_shows_on_the_canvas() {
    let mut h = Harness::new(SIZE);
    h.app.new_rule(crate::rules::Kind::LSystem);
    h.seconds(0.5);
    assert!(rules_open(&h));
    assert!(
        h.app.doc.title().starts_with("MyLSystem"),
        "{}",
        h.app.doc.title()
    );
    assert!(h.app.enabled(Action::StepMode));
}
