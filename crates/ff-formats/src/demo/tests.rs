// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Spans say where a name was written; a written-out demo puts things
/// elsewhere, so comparisons leave them out.
fn without_spans(mut d: Demo) -> Demo {
    fn clear(n: &mut Named) {
        n.span = 0..0;
    }
    for s in &mut d.steps {
        s.span = 0..0;
        s.load.iter_mut().for_each(clear);
        s.anchor.iter_mut().for_each(clear);
        s.buttons.iter_mut().for_each(clear);
        if let Some(c) = &mut s.camera {
            c.to.iter_mut().for_each(clear);
        }
        if let Some(t) = &mut s.typewriter {
            clear(&mut t.formula);
        }
        if let Some(sp) = &mut s.split {
            clear(&mut sp.left);
            clear(&mut sp.right);
        }
        for m in &mut s.show_me {
            match m {
                ShowMe::Camera(c) => c.to.iter_mut().for_each(clear),
                ShowMe::Action { name, .. } => clear(name),
                ShowMe::Load(n) | ShowMe::Highlight(n) => clear(n),
                _ => {}
            }
        }
    }
    d
}

fn errors(text: &str) -> Vec<DemoError> {
    parse(Some("t.ffdemo"), text).errors
}

const HEAD: &str = "[demo]\nid = \"t\"\ntitle = \"T\"\nkind = \"showcase\"\n";

#[test]
fn bundled_demos_read_cleanly_and_their_scenes_resolve() {
    assert!(!BUNDLED.is_empty());
    for b in BUNDLED {
        let (demo, library, warnings) =
            load(Some(b.file), b.text, Some(b.par_file), Some(b.par_text))
                .unwrap_or_else(|e| panic!("{}: {e:?}", b.file));
        assert!(warnings.is_empty(), "{}: {warnings:?}", b.file);
        assert_eq!(demo.id, b.id);
        assert_eq!(demo.par.as_deref(), Some(b.par_file));
        for r in demo.scene_refs() {
            library.resolve(&r.name).unwrap();
        }
        for (_, t) in demo.texts() {
            parse_text(t).unwrap();
        }
        assert!(bundled(b.id).is_some());
    }
}

#[test]
fn written_demos_read_back_the_same() {
    for b in BUNDLED {
        let demo = parse(Some(b.file), b.text).ok().unwrap();
        let text = demo.to_toml();
        let back = parse(Some("again.ffdemo"), &text)
            .ok()
            .unwrap_or_else(|e| panic!("{e:?}\n{text}"));
        assert_eq!(without_spans(back), without_spans(demo), "{text}");
    }
    // Every kind of field, including awkward text.
    let text = format!(
        "{HEAD}seed = -3\nminutes = 2.5\nwarning = \"Bright\"\n\
         [[step]]\nname = \"A \\\"quoted\\\" name\"\nload = \"X\"\nduration = 3\nreveal = 1.5\n\
         look = {{ mode = \"distance\", density = 2.5, offset = -0.25, inside_color = [0, 0.5, 1], edge_shading = true, palette = \"Ice\", max_iter = 900, auto_max_iter = false }}\n\
         camera = {{ zoom = 8, at = [-0.75, 0.1], ease = 0.2, ladder = true, seconds = 2 }}\n\
         animate = [{{ target = \"palette\", to = [\"Ember\", \"Ice\"], every = 6, blend = 1.5 }}, \
                    {{ target = \"julia.c\", path = [[0, 0], [0.25, 0.5]], period = 4 }}, \
                    {{ target = \"colors.density\", from = 1, to = 2.5, curve = \"sine\", period = 8, start = 1, end = 9 }}, \
                    {{ target = \"fn1\", to = [\"sin\", \"cosh\"], every = 2 }}]\n\
         cycle = {{ speed = 12, direction = -1 }}\n\
         captions = [{{ text = \"One\\nTwo {{{{x}}}}\", sub = \"s\", at = 1, hold = 2 }}, {{ text = \"Deep\", at_mag = 1e16 }}]\n\
         readout = [\"magnification\", \"precision\", \"rerenders\"]\n\
         typewriter = {{ formula = \"F\", chars_per_second = 20, start = 0.5 }}\n\
         split = {{ left = \"L\", right = \"R\", expand = 2 }}\n\
         evolver = {{ grid = 5, generations = 3, interval = 2.5, strength = 0.5 }}\n\
         transition = {{ kind = \"crossfade\", seconds = 0.75 }}\n\
         ui = {{ panels = \"hidden\", status_bar = true, theme = \"light\" }}\n\
         notes = \"Line one.\\n\\n- a bullet {{mag}}\"\n"
    );
    let demo = parse(None, &text).ok().unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(demo.seed, (-3i64) as u64);
    let s = &demo.steps[0];
    assert_eq!(s.animate.len(), 4);
    assert_eq!(s.captions.len(), 2);
    assert_eq!(s.reveal, Some(1.5));
    let back = parse(None, &demo.to_toml()).ok().unwrap();
    assert_eq!(without_spans(back), without_spans(demo));

    let tour = "[demo]\nid = \"tt\"\ntitle = \"Tour\"\nkind = \"tour\"\n\
        [[step]]\nname = \"a\"\ntitle = \"Zoom\"\ntext = \"Scroll\"\nanchor = [\"canvas\", \"tab:Palette\"]\n\
        mark = { at = [-0.7, 0.1] }\n\
        until = { any = [{ event = \"zoomed\", factor = 4 }, { event = \"action\", name = \"Undo\" }, { all = [{ event = \"julia_toggled\", to = \"julia\" }, { event = \"cycling\", on = false }] }] }\n\
        show_me = [{ camera = { zoom = 8, at = [-0.7, 0.1], seconds = 2 } }, { action = \"JuliaToggle\", at = [0.1, 0.2] }, \
                   { zoom_box = [0.2, 0.2, 0.6, 0.5], seconds = 1.5 }, { set = { target = \"max_iter\", from = 250, to = 2000, seconds = 2 } }, \
                   { palette = \"Ice\" }, { load = \"Newton\" }, { preview_at = [0.3, 0.5] }, { highlight = \"panel:History\" }, { wait = 1 }]\n\
        buttons = [\"Evolver\", \"demo:showcase\", \"keep\", \"back\"]\n\
        [[step]]\nname = \"b\"\ntext = \"Next\"\nuntil = \"next\"\n";
    let demo = parse(None, tour).ok().unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(demo.steps[0].show_me.len(), 9);
    let back = parse(None, &demo.to_toml()).ok().unwrap();
    assert_eq!(without_spans(back), without_spans(demo));
}

#[test]
fn mistakes_are_located() {
    let e = errors(&format!(
        "{HEAD}\n[[step]]\nname = \"a\"\nduration = 2\nlod = \"X\"\n"
    ));
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!((e[0].line, e[0].column), (9, 1));
    assert!(e[0].message.contains("unknown field `lod`"));
    assert!(e[0].to_string().starts_with("t.ffdemo:9:1: "));

    let cases: [(&str, &str); 12] = [
        ("text = \"Press {key:Jump}\"", "no command `Jump`"),
        ("anchor = \"tab:Colours\"", "unknown anchor"),
        ("anchor = \"button:Go\"", "unknown anchor"),
        ("look = { palette = \"Teal\" }", "unknown palette `Teal`"),
        ("look = { mode = \"fancy\" }", "unknown coloring mode"),
        (
            "animate = [{ target = \"colors.hue\", to = 1 }]",
            "unknown target",
        ),
        (
            "animate = [{ target = \"fn1\", to = [\"sine\"] }]",
            "unknown name `sine`",
        ),
        ("readout = [\"speed\"]", "unknown readout"),
        ("transition = { kind = \"wipe\" }", "unknown transition"),
        ("camera = { to = \"X\", zoom = 2 }", "not both"),
        ("caption = { at = 1 }", "needs `text`"),
        ("duration = -1", "more than 0"),
    ];
    for (line, want) in cases {
        let e = errors(&format!("{HEAD}[[step]]\nname = \"a\"\n{line}\n"));
        assert!(
            e.iter().any(|e| e.message.contains(want) && e.line == 7),
            "{line}: {e:?}"
        );
    }
    let tour = "[demo]\nid = \"t\"\ntitle = \"T\"\nkind = \"tour\"\n[[step]]\nname = \"a\"\ntext = \"x\"\n";
    for (line, want) in [
        ("until = { event = \"jumped\" }", "unknown event"),
        (
            "until = { event = \"action\", name = \"Fly\" }",
            "unknown command",
        ),
        ("until = \"later\"", "not \"later\""),
        ("buttons = [\"Fly\"]", "unknown button"),
        (
            "show_me = [{ wait = 1, palette = \"Ice\" }]",
            "does one thing",
        ),
        (
            "show_me = [{ zoom_box = [0.5, 0.5, 0.2, 0.9] }]",
            "fractions of the canvas",
        ),
    ] {
        let e = errors(&format!("{tour}{line}\n"));
        assert!(
            e.iter().any(|e| e.message.contains(want) && e.line == 8),
            "{line}: {e:?}"
        );
    }

    // Broken TOML, a missing header, missing fields, timing rules.
    let e = errors("[demo\nid = 1");
    assert!(e[0].message.starts_with("not valid TOML"), "{e:?}");
    assert_eq!(e[0].line, 1);
    assert!(errors("x = 1\n")[0].message.contains("[demo]"));
    let e = errors("[demo]\nkind = \"movie\"\n");
    assert!(e.iter().any(|e| e.message.contains("needs an `id`")));
    assert!(e.iter().any(|e| e.message.contains("unknown kind")));
    assert!(e
        .iter()
        .any(|e| e.message.contains("at least one [[step]]")));
    let e = errors(&format!("{HEAD}[[step]]\nname = \"a\"\n"));
    assert!(e[0].message.contains("needs a `duration`"), "{e:?}");
    let e = errors("[demo]\nid = \"t\"\ntitle = \"T\"\nkind = \"tour\"\n[[step]]\nname = \"a\"\n");
    assert!(e[0].message.contains("needs a `title` or `text`"), "{e:?}");
    let e = errors(&format!("{HEAD}[[step]]\nduration = 1\n"));
    assert!(e[0].message.contains("needs a `name`"), "{e:?}");
}

#[test]
fn numbered_names_out_of_range_are_mistakes() {
    // `fn0`, `params.p0` and `{param:p0}` once panicked (found by the fuzzer).
    for (line, want) in [
        (
            "animate = [{ target = \"fn0\", to = [\"sin\"] }]",
            "unknown target",
        ),
        (
            "animate = [{ target = \"fn5\", to = [\"sin\"] }]",
            "unknown target",
        ),
        (
            "animate = [{ target = \"params.p0\", to = 1 }]",
            "unknown target",
        ),
        (
            "animate = [{ target = \"params.p6\", to = 1 }]",
            "unknown target",
        ),
        (
            "animate = [{ target = \"params.p99999999999999999999999\", to = 1 }]",
            "unknown target",
        ),
        (
            "caption = { text = \"{param:p0}\" }",
            "unknown `{param:p0}`",
        ),
        (
            "caption = { text = \"{param:p6}\" }",
            "unknown `{param:p6}`",
        ),
        (
            "caption = { text = \"{param:p256}\" }",
            "unknown `{param:p256}`",
        ),
        // Look numbers are kept as f32s; these once read but wrote back as 0.
        ("look = { density = 1e-320 }", "`density` is too small"),
        ("look = { density = 1e308 }", "`density` is too large"),
        ("look = { offset = 1e308 }", "`offset` is too large"),
    ] {
        let e = errors(&format!(
            "{HEAD}[[step]]\nname = \"a\"\nduration = 2\n{line}\n"
        ));
        assert!(e.iter().any(|e| e.message.contains(want)), "{line}: {e:?}");
    }
    for (name, target) in [
        ("fn1", Target::Function(0)),
        ("fn4", Target::Function(3)),
        ("params.p1", Target::Param(0)),
        ("params.p5", Target::Param(4)),
    ] {
        assert_eq!(target.name(), name);
        assert_eq!(Target::from_name(name), Some(target));
    }
    // ...and they are written as short as they read back.
    let text = format!(
        "{HEAD}[[step]]\nname = \"a\"\nduration = 2\nlook = {{ density = 2.37, offset = 0.1 }}\n"
    );
    let written = parse(None, &text).ok().unwrap().to_toml();
    assert!(
        written.contains("density = 2.37, offset = 0.1 }"),
        "{written}"
    );
}

#[test]
fn newer_formats_warn_instead() {
    let text = "[demo]\nid = \"t\"\ntitle = \"T\"\nkind = \"showcase\"\nformat = 9\nsparkle = true\n\
                [[step]]\nname = \"a\"\nduration = 1\nconfetti = 3\nlook = { palette = \"Aurora\" }\n";
    let p = parse(None, text);
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    assert_eq!(p.warnings.len(), 4, "{:?}", p.warnings);
    let demo = p.ok().unwrap();
    assert_eq!(demo.format, 9);
    assert_eq!(demo.steps[0].look.as_ref().unwrap().palette, None);
}

#[test]
fn scene_checks_name_the_missing_scene() {
    let text = format!(
        "{HEAD}par = \"s.par\"\n[[step]]\nname = \"a\"\nduration = 1\nload = \"Nowhere\"\n\
         [[step]]\nname = \"b\"\nduration = 1\ntypewriter = {{ formula = \"Missing\" }}\n\
         [[step]]\nname = \"c\"\nduration = 1\nload = \"Outside\"\n"
    );
    let par = "Here { type=mandel }\nOutside { type=formula formulafile=elsewhere.frm formulaname=Far }\n";
    let e = load(Some("t.ffdemo"), &text, Some("s.par"), Some(par)).unwrap_err();
    assert_eq!(e.len(), 3, "{e:?}");
    assert!(e[0].message.contains("no entry `Nowhere`") && e[0].line == 9);
    assert!(
        e[1].message.contains("defined inside the scene library"),
        "{e:?}"
    );
    assert!(e[2].message.contains("frm:Missing"));
    // A missing library is an error of its own.
    let e = load(Some("t.ffdemo"), &text, None, None).unwrap_err();
    assert!(e[0].message.contains("not found"));
}

#[test]
fn timelines() {
    let text = format!(
        "{HEAD}[[step]]\nname = \"a\"\nduration = 2\n[[step]]\nname = \"b\"\nduration = 3\n"
    );
    let d = parse(None, &text).ok().unwrap();
    assert_eq!(d.seconds(), 5.0);
    assert_eq!(d.length_label(), "0:05");
    assert_eq!(d.step_at(0.0), (0, 0.0));
    assert_eq!(d.step_at(2.5), (1, 0.5));
    assert_eq!(d.step_at(99.0), (1, 3.0));
    assert_eq!(d.step_start(1), 2.0);
    assert_ne!(d.step_seed(0), d.step_seed(1));

    let mut t = Track {
        target: Target::Density,
        from: Some(TrackValue::Number(1.0)),
        to: Some(TrackValue::Number(3.0)),
        path: Vec::new(),
        curve: Curve::Linear,
        period: None,
        every: None,
        blend: None,
        start: 1.0,
        end: Some(3.0),
    };
    assert_eq!(t.number_at(0.0, 10.0, 0.0), 1.0);
    assert_eq!(t.number_at(2.0, 10.0, 0.0), 2.0);
    assert_eq!(t.number_at(5.0, 10.0, 0.0), 3.0);
    t.curve = Curve::Ease;
    assert!(t.number_at(1.5, 10.0, 0.0) < 1.5);
    t.curve = Curve::Sine;
    t.period = Some(2.0);
    assert!((t.number_at(2.0, 10.0, 0.0) - 3.0).abs() < 1e-9);
    assert!((t.number_at(3.0, 10.0, 0.0) - 1.0).abs() < 1e-9);

    let list = Track {
        target: Target::Palette,
        from: None,
        to: Some(TrackValue::Names(vec!["A".into(), "B".into(), "C".into()])),
        path: Vec::new(),
        curve: Curve::Linear,
        period: None,
        every: Some(4.0),
        blend: Some(1.0),
        start: 0.0,
        end: None,
    };
    assert_eq!(list.list_at(1.0), Some((0, 1, 0.0)));
    let (i, j, u) = list.list_at(3.5).unwrap();
    assert_eq!((i, j), (0, 1));
    assert!(u > 0.0 && u < 1.0);
    assert_eq!(list.list_at(5.0), Some((1, 2, 0.0)));
    assert_eq!(list.list_at(100.0), Some((2, 2, 0.0)));

    let path = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]];
    assert_eq!(along_path(&path, 0.25), [0.5, 0.0]);
    assert_eq!(along_path(&path, 0.75), [1.0, 0.5]);
    assert_eq!(along_path(&path, 2.0), [1.0, 1.0]);

    let c = Caption {
        text: "x".into(),
        hold: Some(3.0),
        ..Caption::default()
    };
    assert_eq!(c.alpha(-1.0, 10.0), 0.0);
    assert_eq!(c.alpha(1.0, 10.0), 1.0);
    assert!(c.alpha(2.9, 10.0) < 0.5);
    assert_eq!(c.alpha(3.5, 10.0), 0.0);
    assert!(c.alpha(1.0, 0.1) < 1.0, "fades out as the step ends");

    let tw = Typewriter {
        formula: Named::new("F"),
        chars_per_second: 10.0,
        start: 1.0,
    };
    assert_eq!(tw.typed("abcdef", 0.5), 0);
    assert_eq!(tw.typed("abcdef", 1.35), 3);
    assert_eq!(tw.typed("abcdef", 9.0), 6);
    assert!((tw.done_at("abcdef") - 1.6).abs() < 1e-12);
}

#[test]
fn line_columns() {
    let t = "ab\ncé\nx";
    assert_eq!(line_column(t, 0), (1, 1));
    assert_eq!(line_column(t, 3), (2, 1));
    assert_eq!(line_column(t, 5), (2, 2), "inside é");
    assert_eq!(line_column(t, 7), (3, 1));
    assert_eq!(line_column(t, 99), (3, 2));
}
