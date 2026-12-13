// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicUsize, Ordering};

use ff_formats::demo::Condition;

use super::*;
use crate::colors::Cycling;
use crate::demo::record::CycleState;
use crate::demo::scene::use_preset;
use crate::document::Document;

/// A folder of its own for one test, removed when it ends.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ff-record-editor-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn step(name: &str, doc: &Document, duration: f64) -> RecordedStep {
    RecordedStep {
        name: name.into(),
        doc: doc.clone(),
        cycle: CycleState::of(&Cycling::default()),
        took: 0.0,
        duration,
        caption: String::new(),
        notes: String::new(),
    }
}

fn three_steps() -> Vec<RecordedStep> {
    let start = Document::default();
    let mut closer = start.clone();
    closer.view.mag *= 8.0;
    closer.sync_precise_center();
    let mut icy = closer.clone();
    use_preset(&mut icy, "Ice");
    vec![
        step("Start", &start, 3.0),
        step("Zoom in", &closer, 4.5),
        step("Palette Ice", &icy, 3.0),
    ]
}

#[test]
fn steps_move_and_go_but_one_always_stays() {
    let mut e = RecordEditor::with_steps(three_steps());
    let names =
        |e: &RecordEditor| -> Vec<String> { e.steps.iter().map(|s| s.name.clone()).collect() };
    e.edit(Edit::Later(0));
    assert_eq!(names(&e), ["Zoom in", "Start", "Palette Ice"]);
    e.edit(Edit::Earlier(2));
    assert_eq!(names(&e), ["Zoom in", "Palette Ice", "Start"]);
    // Off either end: nothing happens.
    e.edit(Edit::Earlier(0));
    e.edit(Edit::Later(2));
    e.edit(Edit::Delete(7));
    assert_eq!(names(&e), ["Zoom in", "Palette Ice", "Start"]);
    e.edit(Edit::Delete(1));
    e.edit(Edit::Delete(0));
    assert_eq!(names(&e), ["Start"]);
    e.edit(Edit::Delete(0));
    assert_eq!(names(&e), ["Start"], "the last step stays");
    assert_eq!(e.seconds(), 3.0);
}

#[test]
fn ids_come_from_the_name() {
    assert_eq!(demo_id("My demo"), "my-demo");
    assert_eq!(demo_id("  Deep  dive, take 2! "), "deep-dive-take-2");
    assert_eq!(demo_id("Ünïcode"), "n-code");
    assert_eq!(demo_id("…"), "my-demo");
}

#[test]
fn edits_round_trip_through_save_and_reload() {
    let dir = TempDir::new();
    let mut e = RecordEditor::with_steps(three_steps());
    e.title = "Into the valley".into();
    e.steps[1].caption = "Down into **Seahorse Valley**, at {mag}".into();
    e.steps[1].duration = 7.5;
    e.steps[2].notes = "Ice is a preset: {key:TabPalette} opens the palette.".into();
    // The extension is added; only the demo and its scenes are written.
    let path = e.save(&dir.0.join("Valley")).unwrap();
    assert_eq!(path, dir.0.join("Valley.ffdemo"));
    assert_eq!(dir.files(), ["Valley.ffdemo", "Valley.par"]);
    // It loads as `ff-cli demo --check` loads it.
    let (demo, _, warnings) = ff_formats::demo::open(path.to_str().unwrap()).expect("it loads");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(demo.id, "valley");
    assert_eq!(demo.title, "Into the valley");
    assert_eq!(demo.kind, DemoKind::Showcase);
    assert_eq!(demo.par.as_deref(), Some("Valley.par"));
    let s = &demo.steps[1];
    assert_eq!(s.duration, Some(7.5));
    assert_eq!(
        s.captions[0].text,
        "Down into **Seahorse Valley**, at {mag}"
    );
    assert_eq!(
        demo.steps[2].notes.as_deref(),
        Some("Ice is a preset: {key:TabPalette} opens the palette.")
    );

    // Saved again as a Tour, over its own files.
    e.kind = DemoKind::Tour;
    e.save(&path).unwrap();
    assert_eq!(dir.files(), ["Valley.ffdemo", "Valley.par"]);
    let (demo, _, _) = ff_formats::demo::open(path.to_str().unwrap()).unwrap();
    let s = &demo.steps[1];
    assert_eq!(demo.kind, DemoKind::Tour);
    assert_eq!(s.until, Some(Condition::Next));
    assert_eq!(
        s.text.as_deref(),
        Some("Down into **Seahorse Valley**, at {mag}")
    );
    assert_eq!(s.title.as_deref(), Some("Zoom in"));
}

#[test]
fn another_par_file_is_never_replaced() {
    let dir = TempDir::new();
    let mine = "Mine { ; someone's own entry\n  type=mandel\n}\n";
    std::fs::write(dir.0.join("trip.par"), mine).unwrap();
    let e = RecordEditor::with_steps(three_steps());
    let err = e.save(&dir.0.join("trip.ffdemo")).unwrap_err();
    assert!(err.contains("trip.par"), "{err}");
    assert_eq!(
        std::fs::read_to_string(dir.0.join("trip.par")).unwrap(),
        mine
    );
    assert_eq!(dir.files(), ["trip.par"], "nothing written");
}

#[test]
fn a_caption_the_reader_cannot_take_is_refused_before_writing() {
    let dir = TempDir::new();
    let mut e = RecordEditor::with_steps(three_steps());
    e.steps[0].caption = "Press {key:Fly}".into();
    let err = e.save(&dir.0.join("x.ffdemo")).unwrap_err();
    assert!(err.contains("Fly"), "{err}");
    assert!(dir.files().is_empty());
}
