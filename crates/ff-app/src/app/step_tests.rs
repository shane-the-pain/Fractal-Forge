// SPDX-License-Identifier: GPL-3.0-or-later

//! Step mode in the whole app (M11a), driven through egui's input.

use std::sync::Arc;

use eframe::egui::{Key, Modifiers};
use ff_core::drawn::Drawn;
use ff_core::lsystem::LSystem;

use super::harness::{cmd, Harness};
use super::*;

const SIZE: [f32; 2] = [1280.0, 800.0];
const NONE: Modifiers = Modifiers::NONE;

fn sapling() -> Drawn {
    Drawn::LSystem {
        system: Arc::new(LSystem::new(
            "Sapling",
            18,
            "++++C190X",
            &[
                ('X', "F[+>16X]F[-->16X][+++>16X]F>16X".to_string()),
                ('F', "FF".to_string()),
            ],
        )),
        file: "test.l".into(),
    }
}

fn order(h: &Harness) -> u32 {
    Drawn::order(h.app.doc.drawn_params())
}

/// M11a: G opens Step mode, `,` and `.` step, Home and End go to the
/// ends, Esc leaves keeping the generation as the Order, and one Undo
/// puts back the picture from before.
#[test]
fn step_mode_works_from_the_keyboard_and_undoes_in_one_step() {
    let mut h = Harness::new(SIZE);
    h.app.doc.set_drawn(sapling());
    h.app.doc.set_drawn_params([5.0, 0.0, 0.0, 0.0]);
    h.app.doc.refit_drawn();
    h.seconds(1.0);
    let before = h.app.doc.clone();
    assert!(h.app.enabled(Action::StepMode));
    h.key(Key::G, NONE);
    assert!(h.app.view.step.is_open());
    assert!(
        !h.app.enabled(Action::Undo),
        "Undo waits until Step mode is left"
    );
    h.key(Key::Home, NONE);
    assert_eq!(order(&h), 0);
    h.key(Key::Period, NONE);
    h.key(Key::Period, NONE);
    h.key(Key::Comma, NONE);
    h.key(Key::Period, NONE);
    assert_eq!(order(&h), 2);
    h.key(Key::End, NONE);
    let last = h.app.view.step.last() as u32;
    assert!(last > 5);
    assert_eq!(order(&h), last);
    h.key(Key::Home, NONE);
    h.key(Key::Period, NONE);
    h.key(Key::Period, NONE);
    h.key(Key::Escape, NONE);
    assert!(!h.app.view.step.is_open());
    assert_eq!(order(&h), 2, "the generation becomes the Order");
    h.seconds(1.0);
    h.key(Key::Z, cmd());
    assert_eq!(h.app.doc, before, "one Undo step");
}

/// The Inspector's button and the toolbar open it too; it is offered for
/// formulas but not for attractors.
#[test]
fn step_mode_is_offered_where_it_can_step() {
    let mut h = Harness::new(SIZE);
    assert!(
        h.app.enabled(Action::StepMode),
        "the Mandelbrot set steps its iterations"
    );
    h.app.inspector_tab = InspectorTab::Parameters;
    h.frames(2);
    let button = h.anchor("inspector:step").expect("the Inspector's button");
    h.click(button.center());
    h.frames(1);
    assert!(h.app.view.step.is_open());
    assert_eq!(h.app.doc.base_max_iter, 1);
    let toolbar = h.anchor("action:StepMode").expect("in the toolbar");
    h.click(toolbar.center());
    h.frames(1);
    assert!(!h.app.view.step.is_open());
    h.app.doc.set_drawn(Drawn::Attractor(
        ff_core::attractor::find("lorenz").expect("lorenz"),
    ));
    h.frames(1);
    assert!(!h.app.enabled(Action::StepMode));
}

/// The formula editor closes from its Close button and from Cmd+Shift+U,
/// and its tab is the one tab with a × (egui_dock draws it; closing it
/// goes through `on_close`, as these do). The formula stays open.
#[test]
fn the_formula_editor_closes_from_its_toolbar_and_keys() {
    let mut h = Harness::new(SIZE);
    h.key(Key::U, cmd() | Modifiers::SHIFT);
    h.frames(2);
    assert!(h.app.dock.find_tab(&Tab::Formula).is_some(), "opened");
    let close = h.anchor("formula:close").expect("a Close button");
    h.click(close.center());
    h.frames(1);
    assert!(
        h.app.dock.find_tab(&Tab::Formula).is_none(),
        "Close hides it"
    );
    // With a formula open, the toolbar has it too, and the formula stays.
    h.app.formula.new_from_template(TEMPLATE_BLANK, None);
    h.key(Key::U, cmd() | Modifiers::SHIFT);
    h.frames(2);
    assert!(h.app.formula.buffer.is_some());
    let close = h.anchor("formula:close").expect("in the toolbar");
    h.click(close.center());
    h.frames(1);
    assert!(h.app.dock.find_tab(&Tab::Formula).is_none());
    assert!(h.app.formula.buffer.is_some(), "its formula stays open");
    h.key(Key::U, cmd() | Modifiers::SHIFT);
    h.frames(1);
    assert!(h.app.dock.find_tab(&Tab::Formula).is_some());
    h.key(Key::U, cmd() | Modifiers::SHIFT);
    h.frames(1);
    assert!(h.app.dock.find_tab(&Tab::Formula).is_none());
}
