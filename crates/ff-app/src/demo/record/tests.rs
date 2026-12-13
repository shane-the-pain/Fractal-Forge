// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;
use std::time::Duration;

use ff_core::{BigComplex, Complex};
use ff_formats::demo::{DemoKind, SceneLibrary};

use super::check::{differences, same_doc};
use super::*;
use crate::demo::scene::{apply_look, scene_doc, use_preset};
use crate::demo::timeline::Timeline;

/// A clock for the recorder: `t` seconds after a fixed start.
struct Clock(Instant);

impl Clock {
    fn new() -> Self {
        Self(Instant::now())
    }

    fn at(&self, t: f64) -> Instant {
        self.0 + Duration::from_secs_f64(t)
    }
}

fn mandel() -> Document {
    Document::default()
}

fn zoomed(doc: &Document, factor: f64) -> Document {
    let mut d = doc.clone();
    let m = doc.view.mag;
    d.move_view(Complex::new(0.01 / m, -0.02 / m), m * factor);
    d
}

/// Feeds `doc` to the recorder every 50 ms from `from` to `to` seconds.
fn hold(r: &mut Recorder, clock: &Clock, doc: &Document, cycling: &Cycling, from: f64, to: f64) {
    let mut t = from;
    while t <= to + 1e-9 {
        r.observe(doc, cycling, clock.at(t));
        t += 0.05;
    }
}

#[test]
fn a_change_becomes_a_key_once_it_settles() {
    let clock = Clock::new();
    let cycling = Cycling::default();
    let start = mandel();
    let mut r = Recorder::start(&start, &cycling, clock.at(0.0));
    hold(&mut r, &clock, &start, &cycling, 0.0, 2.0);
    assert_eq!(r.steps_so_far(), 1, "nothing changed yet");
    // A scroll: the view changes every frame for a second, then stays.
    let mut doc = start.clone();
    let mut t = 2.0;
    while t < 3.0 {
        doc = zoomed(&doc, 1.1);
        r.observe(&doc, &cycling, clock.at(t));
        t += 0.05;
    }
    assert!(r.unsettled());
    hold(&mut r, &clock, &doc, &cycling, t, t + 0.3);
    assert_eq!(r.steps_so_far(), 1, "not settled before 400 ms");
    hold(&mut r, &clock, &doc, &cycling, t + 0.35, t + 1.0);
    assert_eq!(r.steps_so_far(), 2);
    let key = &r.keys[0];
    assert!((key.began - 2.0).abs() < 1e-9, "began {}", key.began);
    assert!(
        (key.settled - (t - 0.05)).abs() < 1e-6,
        "settled {}",
        key.settled
    );
    assert!(!changed(&key.doc, &doc));
    let rec = r.stop(&doc, &cycling, clock.at(6.0));
    assert_eq!(rec.end, 6.0);
    assert_eq!(rec.keys.len(), 1);
}

#[test]
fn going_back_before_it_settles_records_nothing() {
    let clock = Clock::new();
    let cycling = Cycling::default();
    let start = mandel();
    let mut r = Recorder::start(&start, &cycling, clock.at(0.0));
    let other = zoomed(&start, 2.0);
    hold(&mut r, &clock, &other, &cycling, 1.0, 1.2);
    hold(&mut r, &clock, &start, &cycling, 1.25, 3.0);
    assert!(!r.unsettled());
    let rec = r.stop(&start, &cycling, clock.at(3.0));
    assert!(rec.keys.is_empty());
    assert_eq!(rec.steps().len(), 1);
}

#[test]
fn mark_and_cycling_make_steps_and_stop_keeps_a_change_in_progress() {
    let clock = Clock::new();
    let mut cycling = Cycling::default();
    let start = mandel();
    let mut r = Recorder::start(&start, &cycling, clock.at(0.0));
    hold(&mut r, &clock, &start, &cycling, 0.0, 1.0);
    r.mark(&start, &cycling, clock.at(1.0));
    cycling.playing = true;
    cycling.speed = 15.0;
    hold(&mut r, &clock, &start, &cycling, 2.0, 3.0);
    // Cycling turns the colors; that is not a change of the image.
    let mut turned = start.clone();
    turned.colors.cycle = 40.0;
    hold(&mut r, &clock, &turned, &cycling, 3.0, 4.0);
    let deeper = zoomed(&start, 3.0);
    r.observe(&deeper, &cycling, clock.at(4.1));
    let rec = r.stop(&deeper, &cycling, clock.at(4.2));
    assert_eq!(rec.keys.len(), 3, "{:#?}", rec.keys);
    assert!(rec.keys[0].mark);
    assert!(rec.keys[1].cycle.on && rec.keys[1].cycle.speed == 15.0);
    assert!(!changed(&rec.keys[2].doc, &deeper));
    let names: Vec<String> = rec.steps().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["Start", "Step 2", "Color cycling", "Zoom in"]);
}

#[test]
fn steps_are_named_and_timed_by_what_changed() {
    let clock = Clock::new();
    let cycling = Cycling::default();
    let start = mandel();
    let mut r = Recorder::start(&start, &cycling, clock.at(0.0));
    // 3 s on the whole set, a zoom of 32 frames 1/16 s apart, 4 s there, a
    // Julia toggle, 20 s.
    hold(&mut r, &clock, &start, &cycling, 0.0, 3.0);
    let mut doc = start.clone();
    for k in 0..32 {
        doc = zoomed(&doc, 1.2);
        r.observe(&doc, &cycling, clock.at(3.0 + f64::from(k) / 16.0));
    }
    hold(&mut r, &clock, &doc, &cycling, 5.0, 9.0);
    let mut julia = doc.clone();
    julia.toggle_julia(None);
    hold(&mut r, &clock, &julia, &cycling, 9.0, 29.0);
    let mut back = julia.clone();
    back.toggle_julia(None);
    let out = zoomed(&back, 0.25);
    hold(&mut r, &clock, &out, &cycling, 29.0, 31.0);
    let rec = r.stop(&out, &cycling, clock.at(31.0));
    let steps = rec.steps();
    let names: Vec<&str> = steps.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        ["Start", "Zoom in", "Julia set", "Back to Mandelbrot"]
    );
    // The start holds 3 s. The zoom went on for 1.94 s; it glides for
    // longer, 0.8 s and a quarter second a doubling (1.2^32 is 8.4
    // doublings), then holds the 4.06 s it stayed, to a tenth of a second.
    // The Julia set stayed 20 s, which is capped.
    assert_eq!(steps[0].duration, 3.0);
    assert_eq!(steps[1].took, 1.9375);
    assert_eq!(move_seconds(steps[1].took, &start, &doc), 2.9);
    assert_eq!(steps[1].duration, 7.0);
    assert_eq!(steps[2].duration, MAX_HOLD);
    // An instant move still glides, longer for bigger zooms.
    assert_eq!(move_seconds(0.0, &start, &zoomed(&start, 2.0)), 1.1);
    assert_eq!(move_seconds(0.0, &start, &zoomed(&start, 1024.0)), 3.3);
    assert_eq!(move_seconds(60.0, &start, &zoomed(&start, 2.0)), MAX_MOVE);
    assert_eq!(move_seconds(5.0, &start, &start), 0.0);
}

/// A formula, an L-system and an IFS as the Library would load them from
/// the user's own files.
fn from_user_files() -> Vec<(&'static str, Document)> {
    let frm = "Spiral {\n  z = pixel:\n  z = z*z + fn1(z) * p1,\n  |z| <= 4\n}\n";
    let file = ff_formula::FrmFile::parse(Some("my-formulas.frm"), frm);
    let program = file.compile_named("Spiral").expect("compiles");
    let mut formula = Document::default();
    formula.set_formula(
        Arc::new(program),
        "my-formulas.frm".into(),
        file.definition(file.find("Spiral").unwrap()),
    );
    formula.params.p[0] = Complex::new(0.3, -0.1);

    let l = "Twig {\n Angle 12\n Axiom F\n F=F[+F]F[-F]F\n}";
    let system = ff_formats::lsys::find(l, "Twig").unwrap().system.unwrap();
    let mut lsystem = Document::default();
    lsystem.set_drawn(Drawn::LSystem {
        system: Arc::new(system),
        file: "my-plants.l".into(),
    });
    lsystem.set_drawn_params([3.0, 0.0, 0.0, 0.0]);

    let i = "Leaf {\n 0.5 0 0 0.5 0 0 0.34\n 0.5 0 0 0.5 0.5 0 0.33\n 0.5 0 0 0.5 0.25 0.5 0.33\n}";
    let system = ff_formats::ifs::find(i, "Leaf").unwrap().system.unwrap();
    let mut ifs = Document::default();
    ifs.set_drawn(Drawn::Ifs {
        system: Arc::new(system),
        file: "my-shapes.ifs".into(),
    });
    vec![("formula", formula), ("L-system", lsystem), ("IFS", ifs)]
}

/// Documents of every kind a recording meets.
fn every_kind() -> Vec<(&'static str, Document)> {
    let mut out = vec![("default", mandel())];
    let mut deep = mandel();
    deep.precise_center = BigComplex::parse(
        "-0.74837600678337473192155928745301384155246463",
        "0.1164670616394606318808207239034655175200754",
        6,
    )
    .unwrap();
    deep.view.center = deep.precise_center.to_complex();
    deep.view.mag = 3.7e31;
    deep.sync_precise_center();
    out.push(("deep", deep));
    let mut turned = zoomed(&mandel(), 37.3);
    turned.frame_terms = [1.0, 33.5, 0.0];
    turned.colors.mode = ff_color::ColorMode::Distance;
    turned.colors.density = 2.37;
    turned.colors.offset = 0.61;
    turned.colors.edge_shading = true;
    turned.colors.inside_color = [0.2, 0.1, 0.05];
    use_preset(&mut turned, "Ice");
    turned.base_max_iter = 1234;
    turned.params.max_iter = 1234;
    turned.auto_max_iter = false;
    out.push(("rotated, recolored", turned));
    let mut julia = zoomed(&mandel(), 3.0);
    julia.toggle_julia(Some(Complex::new(-0.7453, 0.1127)));
    use_preset(&mut julia, "Fractint VGA");
    out.push(("julia", julia));
    let mut lorenz = mandel();
    lorenz.set_drawn(Drawn::Attractor(
        ff_core::attractor::find("lorenz").unwrap(),
    ));
    out.push(("attractor", lorenz));
    let mut classic = mandel();
    classic.colors.mode = ff_color::ColorMode::Classic;
    classic.colors.inside = ff_core::coloring::InsideMode::Bof60;
    let (colors, _) = ff_formats::colors::decode_inline("000<30>zzz<100>0z0<120>z00");
    classic.set_palette("inline colors", ff_color::Palette::new(colors));
    out.push(("classic with its own 6-bit palette", classic));
    out.extend(from_user_files());
    out
}

fn meta(kind: DemoKind) -> Meta {
    Meta {
        id: "my-demo".into(),
        title: "My demo".into(),
        kind,
        par_file: "my-demo.par".into(),
    }
}

fn step(name: &str, doc: &Document, took: f64, duration: f64) -> RecordedStep {
    RecordedStep {
        name: name.into(),
        // As a recording holds it.
        doc: canonical(doc),
        cycle: CycleState::of(&Cycling::default()),
        took,
        duration,
        caption: String::new(),
        notes: String::new(),
    }
}

fn library(w: &Written) -> SceneLibrary {
    SceneLibrary::parse(Some("my-demo.par"), &w.par_text)
}

#[test]
fn every_kind_of_view_loads_back_as_the_same_document() {
    for (what, doc) in every_kind() {
        let doc = canonical(&doc);
        let w = write(&meta(DemoKind::Tour), &[step(what, &doc, 0.0, 3.0)])
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        let demo = ff_formats::demo::parse(Some("my-demo.ffdemo"), &w.demo_text)
            .ok()
            .unwrap();
        let mut back = scene_doc(&library(&w), &scene_name(0)).unwrap();
        apply_look(&mut back, demo.steps[0].look.as_ref().unwrap());
        assert!(
            same_doc(&doc, &back),
            "{what}: {:#?}\n{}",
            differences(&doc, &back),
            w.par_text
        );
    }
}

#[test]
fn the_files_name_nothing_on_the_users_disk() {
    let steps: Vec<RecordedStep> = from_user_files()
        .iter()
        .map(|(what, d)| step(what, d, 0.0, 3.0))
        .collect();
    let mut with_map = mandel();
    with_map.set_map_palette(
        "C:\\Users\\someone\\maps\\sunset.map",
        with_map.palette.clone(),
    );
    let mut steps = steps;
    steps.push(step("A palette from a file", &with_map, 0.0, 3.0));
    for kind in [DemoKind::Showcase, DemoKind::Tour] {
        let w = write(&meta(kind), &steps).unwrap();
        for text in [&w.demo_text, &w.par_text] {
            for leak in [".frm", ".ifs", ".map", "my-", "someone", "Users", "C:"] {
                let hit = text
                    .lines()
                    .find(|l| l.contains(leak) && !l.contains("my-demo"));
                assert!(hit.is_none(), "{kind:?}: `{leak}` in {hit:?}");
            }
        }
        // The definitions travel with the scenes.
        for d in ["frm:Spiral", "lsys:Twig", "ifs:Leaf"] {
            assert!(w.par_text.contains(d), "{d} in\n{}", w.par_text);
        }
    }
}

/// The document each step of `w` ends on, played as the app plays it.
fn played(w: &Written, first: &Document) -> Vec<Document> {
    let (demo, scenes, _) = ff_formats::demo::load(
        Some("my-demo.ffdemo"),
        &w.demo_text,
        Some("my-demo.par"),
        Some(&w.par_text),
    )
    .unwrap_or_else(|e| panic!("{e:?}\n{}", w.demo_text));
    match demo.kind {
        DemoKind::Showcase => {
            let timeline = Timeline::build(&demo, &scenes, first).unwrap();
            (0..demo.steps.len())
                .map(|i| timeline.doc_at(&demo, i, timeline.plans[i].duration))
                .collect()
        }
        DemoKind::Tour => demo
            .steps
            .iter()
            .map(|s| {
                let mut d = scene_doc(&scenes, &s.load.as_ref().unwrap().name).unwrap();
                apply_look(&mut d, s.look.as_ref().unwrap());
                d
            })
            .collect(),
    }
}

/// A session of every kind of change, as steps.
fn session() -> Vec<RecordedStep> {
    let start = mandel();
    let zoom = zoomed(&start, 40.0);
    let mut julia = zoom.clone();
    julia.toggle_julia(None);
    let mut ice = julia.clone();
    use_preset(&mut ice, "Ice");
    let mut denser = ice.clone();
    denser.colors.density = 3.5;
    denser.colors.offset = 0.4;
    let mut distance = denser.clone();
    distance.colors.mode = ff_color::ColorMode::Distance;
    let deeper = zoomed(&distance, 1e9);
    let mut steps = vec![
        step("Start", &start, 0.0, 3.0),
        step("Zoom in", &zoom, 1.4, 5.0),
        step("Julia set", &julia, 0.0, 3.0),
        step("Palette Ice", &ice, 0.0, 3.0),
        step("Colors", &denser, 2.0, 4.0),
        step("Distance coloring", &distance, 0.0, 2.5),
        step("Zoom in", &deeper, 3.0, 9.0),
    ];
    for s in &mut steps[4..] {
        s.cycle = CycleState {
            on: true,
            speed: 90.0,
            direction: -1.0,
        };
    }
    steps
}

#[test]
fn an_unedited_recording_ends_every_step_on_the_recorded_view() {
    let steps = session();
    for kind in [DemoKind::Showcase, DemoKind::Tour] {
        let w = write(&meta(kind), &steps).unwrap();
        let docs = played(&w, &Document::default());
        for (s, d) in steps.iter().zip(&docs) {
            assert!(
                same_doc(&s.doc, d),
                "{kind:?} step {}: {:#?}\n{}",
                s.name,
                differences(&s.doc, d),
                w.demo_text
            );
        }
    }
    // The Showcase says each change the way the spec asks.
    let w = write(&meta(DemoKind::Showcase), &steps).unwrap();
    let demo = ff_formats::demo::parse(None, &w.demo_text).ok().unwrap();
    let s = &demo.steps;
    assert!(s[0].load.is_some() && s[0].transition.is_some());
    let camera = s[1].camera.as_ref().expect("a zoom flies");
    assert_eq!(
        camera.seconds,
        Some(move_seconds(1.4, &steps[0].doc, &steps[1].doc))
    );
    assert!(s[1].load.is_none() && !camera.ladder);
    assert!(s[2].load.is_some(), "a type change loads its scene");
    assert_eq!(s[3].animate[0].target, Target::Palette, "presets blend");
    assert_eq!(s[4].animate.len(), 2, "density and offset glide");
    assert!(s[4]
        .cycle
        .as_ref()
        .is_some_and(|c| c.on && c.speed == MAX_DEMO_CYCLE_SPEED));
    assert_eq!(
        s[5].look.as_ref().unwrap().mode.as_deref(),
        Some("distance")
    );
    assert!(s[5].cycle.is_none(), "cycling goes on as it was");
    assert!(
        s[6].camera.as_ref().unwrap().ladder,
        "a deep dive renders ahead"
    );
    assert_eq!(
        demo.seconds(),
        steps.iter().map(|s| s.duration).sum::<f64>()
    );
}

#[test]
fn edits_round_trip_and_reordered_steps_still_play() {
    let mut steps = session();
    steps[1].name = "Into the valley".into();
    steps[1].caption = "Look at the **spirals** at {mag}".into();
    steps[1].notes = "Notes with {{braces}} and {key:Undo}.".into();
    steps[1].duration = 7.5;
    steps.swap(2, 3);
    steps.remove(5);
    for kind in [DemoKind::Showcase, DemoKind::Tour] {
        let w = write(&meta(kind), &steps).unwrap();
        let demo = ff_formats::demo::parse(None, &w.demo_text).ok().unwrap();
        assert_eq!(demo.steps.len(), steps.len());
        let s = &demo.steps[1];
        assert_eq!(s.name, "Into the valley");
        assert_eq!(
            s.notes.as_deref(),
            Some("Notes with {{braces}} and {key:Undo}.")
        );
        match kind {
            DemoKind::Showcase => {
                assert_eq!(s.duration, Some(7.5));
                assert_eq!(s.captions[0].text, "Look at the **spirals** at {mag}");
            }
            DemoKind::Tour => {
                assert_eq!(s.text.as_deref(), Some("Look at the **spirals** at {mag}"));
                assert_eq!(s.until, Some(Condition::Next));
            }
        }
        // Written again from what was read, nothing changes.
        assert_eq!(demo.to_toml(), w.demo_text);
        // Each step still ends on its own view, the previous one wherever
        // it is now.
        for (s, d) in steps.iter().zip(&played(&w, &Document::default())) {
            assert!(
                same_doc(&s.doc, d),
                "{kind:?} {}: {:#?}",
                s.name,
                differences(&s.doc, d)
            );
        }
    }
    // Text the reader cannot take is refused, with the reader's message.
    steps[0].caption = "{nonsense}".into();
    let e = write(&meta(DemoKind::Showcase), &steps).unwrap_err();
    assert!(e.contains("nonsense"), "{e}");
}
