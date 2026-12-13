// SPDX-License-Identifier: GPL-3.0-or-later

//! Recording a demo in the whole app (M7d), driven through egui's input
//! without a window or a GPU: a session of zooms, a Julia toggle, a palette
//! change and cycling, recorded with the app's own commands and saved from
//! the step editor, plays back as a Showcase and as a Tour with every step
//! ending on the view that was recorded, at two window sizes. Saving writes
//! the demo and its scenes and nothing else, and they name nothing on disk.

use std::path::{Path, PathBuf};

use eframe::egui::{Key, Modifiers};
use ff_formats::demo::DemoKind;

use super::harness::*;
use super::*;
use crate::demo::record::check::{differences, same_doc};
use crate::demo::record::RecordedStep;
use crate::demo::scene::use_preset;

const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1024.0, 700.0]];

fn cmd_shift() -> Modifiers {
    cmd() | Modifiers::SHIFT
}

/// Every file under `dir`, with its contents.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push((p.clone(), std::fs::read(&p).unwrap_or_default()));
            }
        }
    }
    out.sort();
    out
}

/// Whether the Library shows the note about recording.
fn showing_recording_note(h: &Harness) -> bool {
    matches!(
        &h.app.library.message,
        Some(crate::library::Message::Info(t)) if t == RECORDING_NOTE
    )
}

/// Records the session and stops: the step editor opens on its steps.
fn record_session(h: &mut Harness) -> Vec<RecordedStep> {
    h.key(Key::R, cmd_shift());
    assert!(h.app.recorder.is_some(), "Record demo starts recording");
    assert!(
        h.anchor("status:recording").is_some(),
        "the status bar shows it"
    );
    assert!(showing_recording_note(h), "and a note says what happens");
    h.seconds(2.0);
    // Two zooms at the centre, then the Julia set of a point.
    h.key(Key::Equals, cmd());
    h.seconds(1.5);
    h.key(Key::Equals, cmd());
    h.seconds(2.0);
    h.hover(h.on_canvas(0.3, 0.4));
    h.key(Key::Space, Modifiers::NONE);
    h.seconds(2.0);
    assert!(h.app.doc.builtin().is_some_and(|t| t.name == "julia"));
    // A palette, then cycling.
    use_preset(&mut h.app.doc, "Ice");
    h.seconds(2.0);
    h.key(Key::C, Modifiers::NONE);
    assert!(h.app.colors.cycling.playing);
    h.seconds(3.0);
    // A step boundary where nothing changed, then stop.
    h.key(Key::K, cmd_shift());
    h.seconds(1.0);
    h.key(Key::R, cmd_shift());
    h.frames(2);
    assert!(h.app.recorder.is_none());
    assert!(h.anchor("status:recording").is_none());
    assert!(!showing_recording_note(h), "the editor takes over from it");
    let editor = h.app.record_editor.as_ref().expect("the step editor opens");
    assert!(h.anchor("record:save").is_some(), "{editor:?}");
    editor.steps.clone()
}

/// The document on screen at the end of each step of the demo at `path`,
/// played in a window of `size`.
fn played(path: &Path, size: [f32; 2], kind: DemoKind, steps: usize) -> Vec<Document> {
    let mut h = Harness::new(size);
    h.app.start_demo(demo::Source::File(path.to_path_buf()));
    h.frames(1);
    assert!(h.app.player.is_some(), "{path:?} starts");
    let mut ends = Vec::new();
    match kind {
        DemoKind::Tour => {
            for i in 0..steps {
                h.frames(3);
                assert_eq!(h.step(), Some(i));
                ends.push(h.app.doc.clone());
                h.command(Command::Next);
            }
        }
        DemoKind::Showcase => {
            // The last frame of each step, until the show ends.
            let mut last: Option<(usize, Document)> = None;
            for _ in 0..(600.0 / f64::from(DT)) as usize {
                let Some(player) = h.app.player.as_ref() else {
                    break;
                };
                if player.is_finished() {
                    break;
                }
                let step = player.position().0;
                if let Some((s, doc)) = last.take() {
                    if s != step {
                        ends.push(doc);
                    }
                }
                last = Some((step, h.app.doc.clone()));
                h.frame(Vec::new());
            }
            ends.extend(last.map(|(_, d)| d));
        }
    }
    assert_eq!(ends.len(), steps, "{kind:?} at {size:?}");
    ends
}

#[test]
fn a_recorded_session_plays_back_on_the_recorded_views_at_two_sizes() {
    let mut h = Harness::new(SIZES[0]);
    let before = snapshot(&h.dir);
    let steps = record_session(&mut h);
    let names: Vec<&str> = steps.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Start",
            "Zoom in",
            "Zoom in",
            "Julia set",
            "Palette Ice",
            "Color cycling",
            "Step 7"
        ]
    );

    // Edit a caption and a time, then save as the Save button does after
    // its dialog.
    let out = std::env::temp_dir().join(format!("ff-record-app-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let editor = h.app.record_editor.as_mut().unwrap();
    editor.title = "Seahorse trip".into();
    editor.steps[3].caption = "The Julia set of the point under the pointer".into();
    editor.steps[3].duration = 6.5;
    let showcase = editor.save(&out.join("trip")).unwrap();
    h.app.recording_saved(&showcase);
    h.frames(2);
    assert!(h.app.record_editor.is_none());
    assert!(h.app.demo_picker.open, "it opens in the Demo picker");

    // Only the chosen file and its scenes were written; the app's own
    // folder (settings, bookmarks) is as it was.
    let mut files: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(files, ["trip.ffdemo", "trip.par"]);
    assert_eq!(snapshot(&h.dir), before);
    // ...which name nothing on this disk and load as `ff-cli demo --check`
    // loads them.
    let folder = out.to_string_lossy().into_owned();
    for f in &files {
        let text = std::fs::read_to_string(out.join(f)).unwrap();
        assert!(!text.contains(&folder), "{f} names {folder}");
    }
    let (demo, _, _) = ff_formats::demo::open(showcase.to_str().unwrap()).expect("it loads");
    assert_eq!(demo.title, "Seahorse trip");
    assert_eq!(demo.steps[3].duration, Some(6.5));
    assert_eq!(
        demo.steps[3].captions[0].text,
        "The Julia set of the point under the pointer"
    );

    // The same steps as a Tour.
    let mut tour = crate::demo::record_editor::RecordEditor::with_steps(steps.clone());
    tour.kind = DemoKind::Tour;
    let tour_path = tour.save(&out.join("trip-tour.ffdemo")).unwrap();

    for (path, kind) in [
        (&showcase, DemoKind::Showcase),
        (&tour_path, DemoKind::Tour),
    ] {
        for size in SIZES {
            let ends = played(path, size, kind, steps.len());
            for (i, (s, d)) in steps.iter().zip(&ends).enumerate() {
                assert!(
                    same_doc(&s.doc, d),
                    "{kind:?} at {size:?}, step {} ({}): {:#?}",
                    i + 1,
                    s.name,
                    differences(&s.doc, d)
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn recording_waits_while_a_demo_plays_and_attract_mode_waits_for_it() {
    let mut h = Harness::new(SIZES[0]);
    h.key(Key::R, cmd_shift());
    assert!(h.app.recorder.is_some());
    assert!(h.app.busy(), "attract mode does not start over a recording");
    // Mark is there only while recording; Record demo is off while a demo
    // plays.
    assert!(h.app.enabled(Action::MarkStep));
    h.app.start_demo(demo::Source::Bundled(SHOWCASE));
    h.seconds(6.0);
    assert!(!h.app.enabled(Action::RecordDemo) || h.app.recorder.is_some());
    h.app.demo_commands(vec![Command::Leave(Exit::Restore)]);
    h.frames(3);
    assert!(h.app.player.is_none());
    h.key(Key::R, cmd_shift());
    let editor = h.app.record_editor.as_ref().expect("the editor opens");
    assert_eq!(editor.steps.len(), 1, "the Showcase's views are not steps");
    assert!(!h.app.enabled(Action::MarkStep));
    assert!(
        !h.app.enabled(Action::RecordDemo),
        "one recording at a time: save or discard it first"
    );
}
