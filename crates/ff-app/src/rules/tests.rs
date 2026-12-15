// SPDX-License-Identifier: GPL-3.0-or-later

//! M11c, the Rules panel's model: where L-system problems are underlined,
//! the IFS map table and its Undo, My rules on disk, copies of the Field
//! guide's rules, Step mode taking edits, and random edits.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ff_core::drawn::Drawn;
use ff_core::ifs::{Ifs, IfsMap};
use ff_formats::disk::FileKind;
use ff_formula::testgen::Rng;

use super::*;
use crate::document::Document;
use crate::step::StepState;
use crate::stepper::Pressed;

/// A folder of the test's own (tests run in parallel).
fn temp_dir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ff-rules-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The characters `span` covers in `text`.
fn under(text: &str, span: &std::ops::Range<usize>) -> String {
    text.chars()
        .skip(span.start)
        .take(span.end - span.start)
        .collect()
}

/// Whether two drawings hold the same rule (`Drawn`'s own `==` asks
/// whether they are the same shared copy).
fn same(a: Option<&Drawn>, b: Option<&Drawn>) -> bool {
    match (a, b) {
        (
            Some(Drawn::LSystem { system: x, file: f }),
            Some(Drawn::LSystem { system: y, file: g }),
        ) => x == y && f == g,
        (Some(Drawn::Ifs { system: x, file: f }), Some(Drawn::Ifs { system: y, file: g })) => {
            x == y && f == g
        }
        (None, None) => true,
        _ => false,
    }
}

fn later(t: Instant) -> Instant {
    t + SETTLE + Duration::from_millis(1)
}

/// "Typing an L-system error underlines the right place": one case per
/// problem the `.l` reader reports, each underlining the word it names.
#[test]
fn each_lsystem_problem_is_underlined_where_it_is() {
    // (text, underlined, line, severity, drawable)
    let cases: &[(&str, &str, usize, Severity, bool)] = &[
        // A rule for a turtle command.
        (
            "Bent {\n  Angle 4\n  Axiom F\n  +=F\n  F=F+F\n}\n",
            "+",
            4,
            Severity::Warning,
            true,
        ),
        // A word the reader does not know (found in any case).
        (
            "Bent {\n  Angle 4\n  Axiom F\n  Grow F\n}\n",
            "Grow",
            4,
            Severity::Warning,
            true,
        ),
        // Extra text after a line's value.
        (
            "Bent {\n  Angle 4\n  Axiom F junk\n}\n",
            "junk",
            3,
            Severity::Warning,
            true,
        ),
        // An angle out of Fractint's range: drawn, the name underlined.
        (
            "Bent {\n  Angle 60\n  Axiom F\n}\n",
            "Bent",
            1,
            Severity::Warning,
            true,
        ),
        // No axiom: cannot be drawn; the name underlined.
        (
            "Bent {\n  Angle 4\n  F=F+F\n}\n",
            "Bent",
            1,
            Severity::Error,
            false,
        ),
        // No angle.
        (
            "  Bent {\n  Axiom F\n}\n",
            "Bent",
            1,
            Severity::Error,
            false,
        ),
    ];
    for (text, word, line, severity, drawable) in cases {
        let a = analyze(text);
        assert_eq!(a.system.is_some(), *drawable, "{text}");
        let issue = a
            .issues
            .iter()
            .find(|i| i.severity == *severity)
            .unwrap_or_else(|| panic!("no {severity:?} in {text}: {:?}", a.issues));
        assert_eq!(under(text, &issue.span), *word, "{text}: {issue:?}");
        assert_eq!(issue.line, *line, "{text}: {issue:?}");
        assert!(!issue.message.is_empty());
    }
    // A bad angle: a warning at the word and, with no angle left, an
    // error at the name.
    let text = "Bent {\n  Angle x\n  Axiom F\n}\n";
    let a = analyze(text);
    assert!(a.system.is_none());
    let words: Vec<(String, Severity)> = a
        .issues
        .iter()
        .map(|i| (under(text, &i.span), i.severity))
        .collect();
    assert_eq!(
        words,
        vec![
            ("Bent".to_string(), Severity::Error),
            ("x".to_string(), Severity::Warning)
        ]
    );
    // Characters, not bytes: a name after `é` is still found.
    let text = "; é\nBent {\n  Angle 4\n  Axiom F\n  Zap F\n}\n";
    let a = analyze(text);
    assert_eq!(under(text, &a.issues[0].span), "Zap");
    // No entry at all.
    let a = analyze("just words");
    assert_eq!(a.issues[0].severity, Severity::Error);
}

/// "... and keeps the last good drawing": the canvas is not given a rule
/// that cannot be drawn.
#[test]
fn a_broken_lsystem_keeps_the_last_good_drawing() {
    let t = Instant::now();
    let mut panel = RulesPanel::default();
    let first = panel.new_rule(Kind::LSystem, None).expect("draws");
    panel.set_text("MyLSystem {\n  Angle 4\n  F=F+F\n}\n", t);
    assert_eq!(panel.tick(t), None, "waits for typing to pause");
    assert_eq!(panel.tick(later(t)), None, "no axiom: nothing to draw");
    assert_eq!(panel.buffer.as_ref().unwrap().applied, Some(first.clone()));
    assert!(panel.analysis.system.is_none());
    assert!(panel.save(Some(&temp_dir("broken"))).is_err());
    // Fixing it draws again.
    panel.set_text("MyLSystem {\n  Angle 4\n  Axiom F\n  F=F-F\n}\n", t);
    let (d, settled) = panel.tick(later(t)).expect("draws");
    assert!(settled);
    assert_ne!(d, first);
}

/// "The 'does not shrink' warning appears exactly when `stretch() >= 1`".
#[test]
fn the_shrink_warning_follows_the_stretch() {
    let mut rng = Rng::new(7);
    let mut r = || (rng.below(4001) as f64 - 2000.0) / 1000.0;
    for i in 0..5000 {
        let m = IfsMap::from_2d([r(), r(), r(), r(), r(), r(), 0.5]);
        assert_eq!(shrink_warning(i, &m).is_some(), m.stretch() >= 1.0, "{m:?}");
    }
    // The edges: a turn keeps size and is warned about; just under is not.
    let turn = IfsMap::from_2d([0.6, -0.8, 0.8, 0.6, 0.0, 0.0, 1.0]);
    assert!(shrink_warning(0, &turn).is_some());
    let small = IfsMap::from_2d([
        0.6 * 0.999,
        -0.8 * 0.999,
        0.8 * 0.999,
        0.6 * 0.999,
        0.0,
        0.0,
        1.0,
    ]);
    assert!(shrink_warning(0, &small).is_none());
    assert!(shrink_warning(2, &turn).unwrap().starts_with("Map 3 "));
    for m in &blank_ifs().maps {
        assert!(shrink_warning(0, m).is_none());
    }
}

/// "Saved rules in My rules reload after a restart, show in the Library,
/// and round-trip through a saved `.par`."
#[test]
fn saved_rules_reload_show_in_the_library_and_round_trip() {
    let dir = temp_dir("reload");
    let mut panel = RulesPanel::default();
    panel.new_rule(Kind::LSystem, Some(&dir));
    let l_path = panel.save(Some(&dir)).unwrap();
    assert!(!panel.dirty());
    panel.new_rule(Kind::Ifs, Some(&dir));
    let ifs_path = panel.save(Some(&dir)).unwrap();
    assert_eq!(mine::files(&dir).len(), 2);
    assert!(mine::inside(&dir, &l_path) && mine::inside(&dir, &ifs_path));
    // A second new L-system gets a name of its own.
    panel.new_rule(Kind::LSystem, Some(&dir));
    assert_eq!(panel.buffer.as_ref().unwrap().rule.name(), "MyLSystem2");

    // A fresh start: the Library lists both, and picking one shows it.
    let mut library = crate::library::Library {
        rules_dir: Some(dir.clone()),
        ..Default::default()
    };
    library.reload_rules();
    assert_eq!(library.rules.len(), 2);
    let mut doc = Document::default();
    library.apply(
        crate::library::Pick::Indexed(l_path.clone(), FileKind::LSystem, Some("MyLSystem".into())),
        &mut doc,
    );
    assert_eq!(library.message, None);
    let Some(Drawn::LSystem { system, .. }) = doc.drawn().cloned() else {
        panic!("not an L-system: {}", doc.title());
    };
    assert_eq!(system.name, "MyLSystem");
    let mut ifs_doc = Document::default();
    library.apply(
        crate::library::Pick::Indexed(ifs_path.clone(), FileKind::Ifs, Some("MyIfs".into())),
        &mut ifs_doc,
    );
    let Some(Drawn::Ifs { system: ifs, .. }) = ifs_doc.drawn().cloned() else {
        panic!("not an IFS: {}", ifs_doc.title());
    };
    assert_eq!(ifs.maps, blank_ifs().maps);

    // Saved as a .par, each carries its rule along.
    for (d, prefix) in [(&doc, "lsys:MyLSystem"), (&ifs_doc, "ifs:MyIfs")] {
        let par = d.par_text("RuleTest", &[]);
        assert!(par.contains(prefix), "{par}");
        let file = ff_formats::ParFile::parse(Some("t.par"), &par);
        let view = file.entries[0].view();
        let r = ff_formats::resolve_drawn(&view, &file.embedded, &mut |n| {
            Err(format!("{n} is not here"))
        })
        .expect("a drawn type")
        .unwrap();
        assert!(same(r.drawn.map(|f| f.drawn).as_ref(), d.drawn()), "{par}");
    }

    // Edit opens the file in place; changes go back to the same file.
    let mut panel = RulesPanel::default();
    panel.open_file(&l_path, "MyLSystem").unwrap();
    assert!(!panel.dirty());
    let t = Instant::now();
    let text = panel.buffer.as_ref().unwrap().rule.text();
    panel.set_text(&text.replace("Angle 4", "Angle 6"), t);
    assert!(panel.dirty() && panel.title().ends_with('●'));
    panel.flush();
    assert_eq!(panel.save(Some(&dir)).unwrap(), l_path);
    assert_eq!(mine::files(&dir).len(), 2);
    assert!(std::fs::read_to_string(&l_path)
        .unwrap()
        .contains("Angle 6"));
}

/// Saving one rule of a file written by hand keeps the file's others.
#[test]
fn saving_keeps_the_other_rules_in_a_file() {
    let dir = temp_dir("others");
    let path = dir.join("two.l");
    std::fs::write(
        &path,
        "One {\n  Angle 4\n  Axiom F\n}\n\nTwo {\n  Angle 6\n  Axiom F\n  F=F+F\n}\n",
    )
    .unwrap();
    let mut panel = RulesPanel::default();
    panel.open_file(&path, "Two").unwrap();
    let text = panel.buffer.as_ref().unwrap().rule.text();
    panel.set_text(&text.replace("F=F+F", "F=F-F"), Instant::now());
    panel.flush();
    assert_eq!(panel.save(Some(&dir)).unwrap(), path);
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(
        saved.contains("One {") && saved.contains("F=F-F"),
        "{saved}"
    );
    assert!(!saved.contains("F=F+F"), "{saved}");
}

/// "Files opened from outside My rules are never written."
#[test]
fn files_outside_my_rules_are_never_written() {
    let dir = temp_dir("outside");
    let elsewhere = temp_dir("outside-other").join("theirs.l");
    let original = "Theirs {\n  Angle 4\n  Axiom F\n  F=F+F-F\n}\n";
    std::fs::write(&elsewhere, original).unwrap();
    // Even a rule that names a file elsewhere saves into My rules.
    let mut panel = RulesPanel::default();
    panel.open(Rule::LSystem(original.into()), Some(elsewhere.clone()));
    panel.set_text(&original.replace("F+F-F", "F-F+F"), Instant::now());
    let saved = panel.save(Some(&dir)).unwrap();
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), original);
    assert!(mine::inside(&dir, &saved), "{}", saved.display());
    assert!(mine::write(&dir, &elsewhere, "x").is_err());
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), original);
    // A copy of a rule from another file is in no file yet, and renamed
    // away from the rules already in My rules.
    let system = ff_formats::lsys::find(original, "Theirs")
        .unwrap()
        .system
        .unwrap();
    let mut panel = RulesPanel::default();
    panel.copy_of(
        &Drawn::LSystem {
            system: Arc::new(system),
            file: "theirs.l".into(),
        },
        Some(&dir),
    );
    let b = panel.buffer.as_ref().unwrap();
    assert_eq!(b.path, None);
    assert_eq!(b.rule.name(), "Theirs2");
    assert!(b.dirty());
}

/// The rules the Field guide's Try-its draw (`learn/guide.par`).
fn guide_rules() -> Vec<Drawn> {
    let par = ff_formats::ParFile::parse(Some("guide.par"), ff_formats::learn::guide::GUIDE_PAR);
    let mut out = Vec::new();
    for e in &par.embedded {
        let Some(entry) = ff_formula::source::scan_entries(&e.text).into_iter().next() else {
            continue;
        };
        let body = &e.text[entry.body.clone()];
        match e.kind {
            ff_formats::par::EmbeddedKind::LSystem => out.push(Drawn::LSystem {
                system: Arc::new(ff_formats::lsys::parse_body(&e.name, body).system.unwrap()),
                file: "guide.par".into(),
            }),
            ff_formats::par::EmbeddedKind::Ifs => out.push(Drawn::Ifs {
                system: Arc::new(
                    ff_formats::ifs::parse_body(&e.name, &entry.header, body)
                        .system
                        .unwrap(),
                ),
                file: "guide.par".into(),
            }),
            _ => {}
        }
    }
    out
}

/// "Edit a copy of every L-system and IFS in the Field guide's Try-its":
/// the copy is the same rule under a new name (the picture is compared
/// on the GPU in `ff-cli/tests/rules.rs`).
#[test]
fn copies_of_the_field_guide_rules_are_the_same_rules() {
    let rules = guide_rules();
    assert!(rules.len() >= 6, "{}", rules.len());
    let dir = temp_dir("guide");
    // Names already in My rules, so the copies are renamed.
    let taken: String = rules
        .iter()
        .map(|d| match d {
            Drawn::LSystem { system, .. } => {
                format!("{} {{\n  Angle 4\n  Axiom F\n}}\n", system.name)
            }
            Drawn::Ifs { system, .. } => format!("{} {{\n}}\n", system.name),
            Drawn::Attractor(_) => String::new(),
        })
        .collect();
    std::fs::write(dir.join("taken.l"), taken).unwrap();
    for original in &rules {
        let mut panel = RulesPanel::default();
        let copy = panel.copy_of(original, Some(&dir)).expect("draws");
        match (original, &copy) {
            (Drawn::LSystem { system: a, .. }, Drawn::LSystem { system: b, .. }) => {
                assert_eq!(b.name, format!("{}2", a.name));
                let mut b = (**b).clone();
                b.name.clone_from(&a.name);
                assert_eq!(&b, &**a);
                assert!(
                    panel.analysis.issues.is_empty(),
                    "{:?}",
                    panel.analysis.issues
                );
                let text = panel.buffer.as_ref().unwrap().rule.text();
                assert!(
                    text.contains("\n  Angle ") && text.contains("\n  Axiom "),
                    "{text}"
                );
                assert_eq!(text.lines().last(), Some("}"), "{text}");
            }
            (Drawn::Ifs { system: a, .. }, Drawn::Ifs { system: b, .. }) => {
                assert_eq!(b.name, format!("{}2", a.name));
                assert_eq!(b.maps, a.maps);
                assert_eq!(b.three_d, a.three_d);
            }
            other => panic!("{other:?}"),
        }
        // Saved and read back, it is still the same rule.
        let path = panel.save(Some(&dir)).unwrap();
        let mut again = RulesPanel::default();
        let name = panel.buffer.as_ref().unwrap().rule.name();
        let back = again.open_file(&path, &name).unwrap();
        assert!(same(back.as_ref(), Some(&copy)), "{}", path.display());
    }
}

fn triangle_panel() -> RulesPanel {
    let mut panel = RulesPanel::default();
    panel.open(Rule::Ifs(blank_ifs()), None);
    panel
}

/// Dragging a handle is one Undo step, however many frames it takes;
/// Undo and Redo walk the steps.
#[test]
fn a_drag_is_one_undo_step() {
    let t = Instant::now();
    let mut panel = triangle_panel();
    let m0 = blank_ifs().maps[1];
    let (_, settled) = panel.set_map(1, m0.moved([0.05, 0.0]), false, t).unwrap();
    assert!(!settled, "drawn at once while dragging");
    panel.set_map(1, m0.moved([0.1, 0.0]), false, t).unwrap();
    let (d, settled) = panel.set_map(1, m0.moved([0.2, 0.0]), true, t).unwrap();
    assert!(settled);
    let Drawn::Ifs { system, .. } = &d else {
        panic!()
    };
    assert_eq!(system.maps[1], m0.moved([0.2, 0.0]));
    // A table edit: another step.
    panel.set_map(0, m0.moved([0.0, 0.3]), true, t).unwrap();
    assert_eq!(panel.can_undo(), (true, false));
    panel.undo().unwrap();
    assert_eq!(panel.ifs().unwrap().maps[1], m0.moved([0.2, 0.0]));
    let (d, _) = panel.undo().unwrap();
    assert_eq!(panel.ifs().unwrap().maps, blank_ifs().maps);
    assert_eq!(panel.can_undo(), (false, true));
    let Drawn::Ifs { system, .. } = &d else {
        panic!()
    };
    assert_eq!(system.maps, blank_ifs().maps);
    panel.redo().unwrap();
    assert_eq!(panel.ifs().unwrap().maps[1], m0.moved([0.2, 0.0]));
    // Adding, copying and removing maps.
    panel.add_map(t).unwrap();
    assert_eq!(panel.ifs().unwrap().maps.len(), 4);
    assert_eq!(panel.selected, 3);
    panel.duplicate_map(0, t).unwrap();
    assert_eq!(panel.ifs().unwrap().maps.len(), 5);
    for _ in 0..10 {
        panel.delete_map(0, t);
    }
    assert_eq!(panel.ifs().unwrap().maps.len(), 1, "an IFS keeps one map");
    assert!(panel.selected < 1);
}

/// The app's Undo puts a rule of the same name back on the canvas: the
/// panel follows it; other pictures leave the panel alone.
#[test]
fn the_panel_follows_the_apps_undo() {
    let t = Instant::now();
    let mut panel = triangle_panel();
    let before = panel.buffer.as_ref().unwrap().applied.clone().unwrap();
    panel.set_map(0, blank_ifs().maps[0].moved([0.3, 0.0]), true, t);
    assert!(!panel.on_canvas(Some(&before)));
    panel.follow(Some(&before));
    assert_eq!(panel.ifs().unwrap().maps, blank_ifs().maps);
    assert!(panel.on_canvas(Some(&before)));
    let other = Drawn::Ifs {
        system: Arc::new(Ifs {
            name: "Other".into(),
            ..blank_ifs()
        }),
        file: "x.ifs".into(),
    };
    panel.set_map(0, blank_ifs().maps[0].moved([0.3, 0.0]), true, t);
    let ours = panel.ifs().cloned();
    panel.follow(Some(&other));
    assert_eq!(panel.ifs().cloned(), ours);
}

/// Step mode takes an edited rule at the same step and frame.
#[test]
fn step_mode_takes_edits_in_place() {
    let t = Instant::now();
    // An IFS, three generations in.
    let mut panel = triangle_panel();
    let first = panel.buffer.as_ref().unwrap().applied.clone().unwrap();
    let mut doc = Document::default();
    doc.set_drawn(first);
    doc.refit_drawn();
    let mut step = StepState::default();
    assert!(step.open(&mut doc, false, t));
    step.press(&mut doc, Pressed::Start, t);
    for _ in 0..3 {
        step.press(&mut doc, Pressed::Forward, t);
    }
    let view = doc.view;
    let (_, start) = step.copies_box().unwrap();
    let m = blank_ifs().maps[2].moved([0.0, -0.2]);
    let (d, _) = panel.set_map(2, m, false, t).unwrap();
    doc.edit_drawn(d);
    step.adopt(&mut doc, true);
    assert_eq!(step.stepper.step, 3);
    assert_eq!(doc.view, view);
    let (system, start_after) = step.copies_box().unwrap();
    assert_eq!(start_after, start, "the starting box stays put");
    assert_eq!(system.maps[2], m);
    step.update(&mut doc, 0.0, true, t);
    assert!(step.scene().is_some());
    step.close(&mut doc);

    // An L-system: a change that makes fewer generations clamps the step.
    let mut panel = RulesPanel::default();
    let d = panel.new_rule(Kind::LSystem, None).unwrap();
    let mut doc = Document::default();
    doc.set_drawn(d);
    doc.refit_drawn();
    let mut step = StepState::default();
    assert!(step.open(&mut doc, false, t));
    step.press(&mut doc, Pressed::Start, t);
    step.press(&mut doc, Pressed::Forward, t);
    step.press(&mut doc, Pressed::Forward, t);
    let view = doc.view;
    let text = panel.buffer.as_ref().unwrap().rule.text();
    panel.set_text(&text.replace("F=F+F-F-F+F", "F=F+F-F"), t);
    let (d, _) = panel.tick(later(t)).unwrap();
    doc.edit_drawn(d);
    step.adopt(&mut doc, false);
    assert_eq!(step.stepper.step, 2);
    assert_eq!(doc.view, view);
    assert!(step.is_lsystem());
}

/// "The panel's editor survives 10,000 random edits" over the `.l` text
/// and the `.ifs` table, and its underlines always lie in the text.
#[test]
fn survives_random_edits() {
    let mut rng = Rng::new(11);
    let mut now = Instant::now();
    let mut panel = RulesPanel::default();
    panel.new_rule(Kind::LSystem, None);
    let pieces = [
        "F",
        "+",
        "-",
        "[",
        "]",
        "{",
        "}",
        "=",
        "\n",
        "Angle ",
        "Axiom ",
        "X=",
        "F=FF",
        "C12",
        ">3",
        "@0.5",
        "\\30",
        ";",
        "é",
        " ",
        "0",
        "999999999999",
        "Q",
    ];
    for _ in 0..5_000 {
        let text = panel.buffer.as_ref().unwrap().rule.text();
        let len = text.chars().count();
        let at = rng.below(len + 1);
        let new: String = match rng.below(4) {
            0 => {
                let end = (at + rng.below(6)).min(len);
                text.chars()
                    .take(at)
                    .chain(text.chars().skip(end))
                    .collect()
            }
            1 if len > 2000 => BLANK_LSYSTEM.into(),
            _ => {
                let piece = *rng.pick(&pieces);
                text.chars()
                    .take(at)
                    .chain(piece.chars())
                    .chain(text.chars().skip(at))
                    .collect()
            }
        };
        panel.set_text(&new, now);
        now = later(now);
        let _ = panel.tick(now);
        let n = new.chars().count();
        for issue in &panel.analysis.issues {
            assert!(
                issue.span.start <= issue.span.end && issue.span.end <= n,
                "{new:?}: {issue:?}"
            );
        }
        if rng.below(50) == 0 {
            let _ = panel.undo();
        }
    }
    // The IFS table: any numbers, any map, adds, removes and undos.
    let mut panel = triangle_panel();
    let odd = [0.0, 1.0, -1.0, 1e300, -1e-300, f64::NAN, f64::INFINITY, 0.5];
    for _ in 0..5_000 {
        let n = panel.ifs().unwrap().maps.len();
        let i = rng.below(n + 1);
        match rng.below(8) {
            0 => {
                let _ = panel.add_map(now);
            }
            1 => {
                let _ = panel.delete_map(i, now);
            }
            2 => {
                let _ = panel.duplicate_map(i, now);
            }
            3 => {
                let _ = panel.undo();
            }
            4 => {
                let _ = panel.redo();
            }
            _ => {
                let mut v = [0.0; 7];
                for x in &mut v {
                    *x = if rng.below(4) == 0 {
                        *rng.pick(&odd)
                    } else {
                        (rng.below(2001) as f64 - 1000.0) / 500.0
                    };
                }
                let m = from_values(&values(&IfsMap::from_2d(v), false), false);
                let _ = panel.set_map(i, m, rng.below(2) == 0, now);
                if let Some(m) = panel.ifs().and_then(|s| s.maps.get(i)) {
                    assert_eq!(shrink_warning(i, m).is_some(), m.stretch() >= 1.0);
                }
            }
        }
        let s = panel.ifs().unwrap();
        assert!(!s.maps.is_empty() && s.maps.len() <= ff_core::ifs::MAX_MAPS);
        assert!(panel.selected < s.maps.len());
        let _ = s.to_text();
    }
}

#[test]
fn the_title_marks_unsaved_changes() {
    let mut panel = RulesPanel::default();
    assert_eq!(panel.title(), "Rules");
    panel.new_rule(Kind::Ifs, None);
    assert_eq!(
        panel.title(),
        "Rules: MyIfs ●",
        "a new rule is not saved yet"
    );
    let dir = temp_dir("title");
    panel.save(Some(&dir)).unwrap();
    assert_eq!(panel.title(), "Rules: MyIfs");
}

#[test]
fn every_turtle_command_has_help() {
    for c in "FGDM+-|![]\\/@C<>".chars() {
        assert!(command_help(c).is_some(), "{c}");
    }
    assert!(command_help('X').is_none());
}
