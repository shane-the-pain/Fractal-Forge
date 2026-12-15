// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the formula editor's model, My formulas and the preview.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ff_formula::templates::TEMPLATES;
use ff_formula::testgen::{random_formula, Rng};
use ff_formula::Pos;

use super::mine;
use super::model::{self, analyse, Buffer, Severity};
use super::{template_text, FormulaEditor, PREVIEW_DELAY};

/// A folder of the test's own (tests run in parallel).
fn temp_dir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ff-formula-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn errors_point_at_the_right_character() {
    // The parser's own position cases, in a file: each underline starts
    // where the parser says, on the token it names.
    let cases = [
        ("z = 1 + }", (1, 9), "}"),
        ("z = (1 + 2\n}", (2, 1), "}"),
        ("z = 1 + 2)\n}", (1, 10), ")"),
        ("z = |z + 1\n}", (2, 1), "}"),
        ("z |z|\n}", (1, 3), "|"),
        ("z + 1 = 2 }", (1, 7), "="),
        ("1 = 2 }", (1, 3), "="),
        ("z = 1\n if (z)\n z = 2\n}", (4, 1), "}"),
        ("endif\n }", (1, 1), "endif"),
        ("if (z)\n else\n elseif (z)\n endif }", (3, 2), "elseif"),
        ("if (z)\n z = 1:\n endif }", (2, 7), ":"),
        ("z = 1: z = 2: z = 3 }", (1, 13), ":"),
        ("z = (1) if (z)\n endif }", (1, 9), "if"),
        ("z = sine(z) }", (1, 5), "sine"),
        ("z = 1.2.3 }", (1, 8), "."),
    ];
    for (body, (line, col), token) in cases {
        // The body starts on line 2, after the name line.
        let text = format!("Test {{\n{body}\n");
        let a = analyse(&text, None, None, &[]);
        let e = a.error().unwrap_or_else(|| panic!("{body:?} has no error"));
        assert_eq!(
            (e.pos.line, e.pos.col),
            (line + 1, col),
            "{body:?}: {}",
            e.message
        );
        let underlined: String = text.chars().skip(e.span.start).take(e.span.len()).collect();
        assert_eq!(underlined, token, "{body:?}: {}", e.message);
    }
}

#[test]
fn did_you_mean_offers_a_fix() {
    let text = "Test {\n  z = pixel:\n  z = sine(z) + pixel\n  |z| < 4\n}\n";
    let a = analyse(text, None, None, &[]);
    let e = a.error().unwrap();
    assert_eq!(e.fix.as_deref(), Some("sin"));
    let fixed = model::replace_span(text, e.span.clone(), "sin");
    assert!(analyse(&fixed, None, None, &[]).error().is_none());
    // A variable that looks like a predefined one, never set.
    let a = analyse(
        "T {\n z = pixle:\n z = sqr(z) + pixel\n}\n",
        None,
        None,
        &[],
    );
    let w = &a.issues[0];
    assert_eq!(w.severity, Severity::Warning);
    assert_eq!(w.fix.as_deref(), Some("pixel"));
    assert_eq!(w.pos, Pos { line: 2, col: 6 });
}

#[test]
fn names_are_checked_before_saving() {
    let text = "Same { z = 1 }\nsame { z = 2 }\nAVeryLongFormulaNameIndeed { z = z }\n";
    let a = analyse(text, None, None, &[("Other".into(), "o.frm".into())]);
    let messages: Vec<&str> = a.issues.iter().map(|i| i.message.as_str()).collect();
    assert!(
        messages.iter().any(|m| m.contains("also called `same`")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("first 18 characters")),
        "{messages:?}"
    );
    let a = analyse(
        "Other { z = 1 }",
        None,
        None,
        &[("other".into(), "o.frm".into())],
    );
    assert!(a.issues[0].message.contains("already has"));
    assert_eq!(a.issues[0].severity, Severity::Warning);
    // A duplicate inside the file stops Save.
    let dir = temp_dir("dup");
    let mut ed = FormulaEditor::default();
    ed.open(Buffer::new(text.into(), None));
    assert!(!ed.dirty());
    assert!(!ed.save(Some(&dir)));
    assert!(mine::files(&dir).is_empty());
}

#[test]
fn the_preview_follows_the_cursor_and_waits_for_a_pause() {
    let text =
        "One {\n z = pixel:\n z = sqr(z) + pixel\n}\nTwo {\n z = pixel:\n z = z*z*z + pixel\n}\n";
    let mut ed = FormulaEditor::default();
    ed.open(Buffer::new(text.into(), Some("Two".into())));
    let t0 = Instant::now();
    let p = ed.update(t0, None).expect("a first preview at once");
    assert_eq!(p.program.name, "Two");
    assert!(!p.keep_view, "a formula just opened shows its own view");
    assert_eq!(ed.update(t0, None).map(|p| p.program.name.clone()), None);
    // Typing: nothing until the pause.
    ed.buffer.as_mut().unwrap().text = text.replace("z*z*z", "z*z*z*z");
    ed.edited(t0);
    assert!(ed.update(t0 + Duration::from_millis(100), None).is_none());
    let p = ed
        .update(t0 + PREVIEW_DELAY, None)
        .expect("after the pause");
    assert!(p.definition.contains("z*z*z*z"));
    assert!(p.keep_view, "edits redraw in place");
    // A broken edit keeps the last good picture.
    ed.buffer.as_mut().unwrap().text = text.replace("z*z*z", "z*z*");
    ed.edited(t0);
    assert!(ed.update(t0 + PREVIEW_DELAY * 2, None).is_none());
    assert!(ed.analysis().unwrap().error().is_some());
    // Paused: no preview.
    ed.buffer.as_mut().unwrap().text = text.to_string();
    ed.paused = true;
    assert!(ed.update(t0 + PREVIEW_DELAY * 3, None).is_none());
    ed.paused = false;
    assert!(ed.update(t0 + PREVIEW_DELAY * 3, None).is_some());
}

#[test]
fn every_template_starts_a_working_formula() {
    let dir = temp_dir("templates");
    for (k, t) in TEMPLATES.iter().enumerate() {
        let mut ed = FormulaEditor::default();
        ed.new_from_template(k, Some(&dir));
        assert!(!ed.dirty(), "an untouched template has nothing to lose");
        let p = ed
            .update(Instant::now(), Some(&dir))
            .unwrap_or_else(|| panic!("{} does not preview", t.title));
        assert!(ed.analysis().unwrap().issues.is_empty(), "{}", t.title);
        assert_eq!(p.program.name, t.name);
        assert!(ed.save(Some(&dir)));
    }
    // Saved four files; a second round gets new names.
    assert_eq!(mine::files(&dir).len(), TEMPLATES.len());
    let mut ed = FormulaEditor::default();
    ed.new_from_template(0, Some(&dir));
    let text = &ed.buffer.as_ref().unwrap().text;
    assert!(text.starts_with("PowerSet2"), "{text}");
    assert_eq!(
        template_text(&TEMPLATES[3], "X").lines().next(),
        Some("X { ; describe your formula here")
    );
}

#[test]
fn saved_formulas_reload_and_show_in_the_library() {
    let dir = temp_dir("reload");
    let mut ed = FormulaEditor::default();
    ed.new_from_template(1, Some(&dir));
    assert!(ed.save(Some(&dir)));
    let path = ed.buffer.as_ref().unwrap().path.clone().unwrap();
    assert!(mine::inside(&dir, &path));
    // A fresh start: the Library lists it, and picking it shows it.
    let mut library = crate::library::Library {
        mine_dir: Some(dir.clone()),
        ..Default::default()
    };
    library.reload_mine();
    assert_eq!(library.mine.len(), 1);
    let mut doc = crate::document::Document::default();
    library.apply(crate::library::Pick::Mine(0, 0), &mut doc);
    assert_eq!(library.message, None);
    assert!(doc.title().starts_with("JuliaP1"), "{}", doc.title());
    // Edit opens the file in place; changes are saved to the same file.
    let mut b = mine::open(&path, Some("JuliaP1")).unwrap();
    assert!(!b.dirty());
    b.text = b.text.replace("sqr(z) + c", "sqr(z) + c * 1.01");
    let mut ed = FormulaEditor::default();
    ed.open(b);
    assert!(ed.dirty());
    assert!(ed.save(Some(&dir)));
    assert_eq!(mine::files(&dir), vec![path.clone()]);
    assert!(std::fs::read_to_string(&path).unwrap().contains("1.01"));
}

#[test]
fn a_saved_par_round_trips_its_frm_entry() {
    let mut ed = FormulaEditor::default();
    ed.new_from_template(0, None);
    let p = ed.update(Instant::now(), None).unwrap();
    let mut doc = crate::document::Document::default();
    doc.preview_formula(p.program, p.file, &p.definition, p.keep_view);
    let par = doc.par_text("EditorTest", &[]);
    assert!(par.contains("frm:PowerSet"), "{par}");
    let file = ff_formats::ParFile::parse(Some("t.par"), &par);
    let entry = file.find("EditorTest").unwrap();
    let resolved = ff_formats::resolve(&entry.view(), &file.formulas, &mut |n: &str| {
        Err(format!("{n} not here"))
    })
    .unwrap();
    assert_eq!(resolved.program.name, "PowerSet");
}

#[test]
fn files_outside_my_formulas_are_never_written() {
    let dir = temp_dir("outside");
    let elsewhere = temp_dir("outside-other").join("theirs.frm");
    let original = "Theirs {\n z = pixel:\n z = sqr(z) + pixel\n}\n";
    std::fs::write(&elsewhere, original).unwrap();
    // Even a buffer that names a file elsewhere saves into My formulas.
    let mut b = Buffer::new(original.to_string(), None);
    b.text = original.replace("pixel\n}", "pixel * 2\n}");
    b.path = Some(elsewhere.clone());
    let mut ed = FormulaEditor::default();
    ed.open(b);
    assert!(ed.save(Some(&dir)));
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), original);
    let saved = ed.buffer.as_ref().unwrap().path.clone().unwrap();
    assert!(mine::inside(&dir, &saved), "{}", saved.display());
    // A copy of a formula from another file is new text, in no file yet.
    let mut ed = FormulaEditor::default();
    ed.copy_formula("Theirs", original, false, Some(&dir));
    let b = ed.buffer.as_ref().unwrap();
    assert_eq!(b.path, None);
    assert!(b.text.starts_with("Theirs2 {"), "{}", b.text);
}

#[test]
fn copies_of_builtins_keep_the_canvas() {
    let mut doc = crate::document::Document::default();
    let julia = ff_formula::builtins::find("julia").unwrap();
    doc.set_builtin(julia);
    doc.params.p[0] = ff_core::Complex::new(-0.75, 0.11);
    let view = doc.view;
    let mut ed = FormulaEditor::default();
    ed.copy_builtin(julia, &doc.params, None);
    let p = ed.update(Instant::now(), None).unwrap();
    assert!(p.keep_view);
    assert!(p.definition.starts_with("MyJulia"), "{}", p.definition);
    doc.preview_formula(p.program, p.file, &p.definition, p.keep_view);
    assert_eq!(doc.view, view);
    assert_eq!(doc.params.p[0], ff_core::Complex::new(-0.75, 0.11));
    assert!(doc.builtin().is_none());
}

#[test]
fn switching_files_asks_about_changes() {
    let mut ed = FormulaEditor::default();
    ed.new_from_template(0, None);
    ed.buffer.as_mut().unwrap().text.push_str("; more\n");
    assert!(ed.dirty());
    ed.new_from_template(1, None);
    // Still the first file until the user answers.
    assert!(ed.buffer.as_ref().unwrap().text.starts_with("PowerSet"));
    assert!(ed.pending.is_some());
}

/// The editor model survives 10,000 random edits (the M1 grammar fuzzer's
/// formulas and mutations, typed in at random places) without a panic,
/// and its spans always lie in the text.
#[test]
fn survives_random_edits() {
    let mut rng = Rng::new(10);
    let mut ed = FormulaEditor::default();
    ed.open(Buffer::new(TEMPLATES[0].text.to_string(), None));
    let mut now = Instant::now();
    for i in 0..10_000 {
        let text = ed.buffer.as_ref().unwrap().text.clone();
        let len = text.chars().count();
        let at = if len == 0 { 0 } else { rng.below(len + 1) };
        let new = match rng.below(5) {
            0 => random_formula(&format!("F{i}"), &mut rng),
            1 => ff_formula::testgen::mutate(&text, &mut rng),
            2 => {
                let end = (at + rng.below(8)).min(len);
                model::replace_span(&text, at..end, "")
            }
            3 => {
                let piece = *rng.pick(&[
                    "sin(", "z", "}", "{", ":", "\n", "é", ";", "|", "if (", "endif",
                ]);
                model::replace_span(&text, at..at, piece)
            }
            _ => random_formula("Only", &mut rng),
        };
        // Keep the text from growing without bound.
        let new = if new.len() > 4000 {
            random_formula("Reset", &mut rng)
        } else {
            new
        };
        ed.buffer.as_mut().unwrap().text = new.clone();
        ed.edited(now);
        now += PREVIEW_DELAY;
        let _ = ed.update(now, None);
        let n = new.chars().count();
        if let Some(a) = ed.analysis() {
            for issue in &a.issues {
                assert!(
                    issue.span.start <= issue.span.end && issue.span.end <= n,
                    "{new:?}"
                );
            }
        }
        for k in [0, n / 2, n] {
            let _ = model::word_at(&new, k);
            let _ = model::token_span(&new, k);
            let _ = model::line_col(&new, k);
        }
        let _ = model::char_index(&new, Pos { line: 3, col: 7 });
    }
}

#[test]
fn positions_convert_both_ways() {
    let text = "ab\ncdé\n\nf";
    for i in 0..=text.chars().count() {
        assert_eq!(model::char_index(text, model::line_col(text, i)), i, "{i}");
    }
    assert_eq!(
        model::char_index(text, Pos { line: 9, col: 1 }),
        text.chars().count()
    );
    assert_eq!(model::char_index(text, Pos { line: 1, col: 9 }), 2);
    assert_eq!(
        model::word_at("z = sin(z) ; sin", 5).map(|w| w.0),
        Some("sin".into())
    );
    assert_eq!(
        model::word_at("z = sin(z) ; sin", 14),
        None,
        "comments get no help"
    );
}

#[test]
fn unique_names_follow_fractint() {
    let taken = vec!["MyMandel".to_string(), "mymandel2".to_string()];
    assert_eq!(mine::unique_name("MyMandel", &taken), "MyMandel3");
    assert_eq!(mine::unique_name("my formula!", &[]), "myformula");
    assert_eq!(mine::unique_name("3d", &[]), "F3d");
    let long = "ABCDEFGHIJKLMNOPQRSTUV";
    let first = mine::unique_name(long, &[]);
    assert_eq!(first, "ABCDEFGHIJKLMNOPQR");
    assert_eq!(mine::unique_name(long, &[first]), "ABCDEFGHIJKLMNOPQ2");
}
