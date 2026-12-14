// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::Pos2;
use ff_core::attractor::ATTRACTOR_TYPES;
use ff_core::drawn::Drawn;
use ff_core::explain::{facts, Certainty, Form};
use ff_core::ifs::{Ifs, IfsMap};
use ff_core::Complex;
use ff_formats::learn::{bundled, fill, glossary, select, Depth};
use ff_formula::builtins::BUILTIN_TYPES;

use super::subject::form;
use super::*;
use crate::document::Document;
use crate::history::SETTLE;

/// Types whose rule is `z^d + c` iterated from 0: the only ones the panel
/// may say Mandelbrot-set things about.
const UNICRITICAL: &[&str] = &[
    "mandel",
    "julia",
    "mandel4",
    "julia4",
    "manzpower",
    "julzpower",
];

/// Blocks that state facts about the Mandelbrot set or connectedness.
fn about_the_set(id: &str) -> bool {
    id.starts_with("julia-c-")
        || id.starts_with("centre-")
        || matches!(id, "mandelbrot-intro" | "multibrot-intro" | "julia-intro")
}

fn ids(doc: &Document) -> Vec<&'static str> {
    let f = facts(&subject(doc, [1200, 900]));
    select(&bundled().blocks, &f, MAX_BLOCKS)
        .iter()
        .map(|b| b.id.as_str())
        .collect()
}

/// Every block's text at every depth fills in completely and parses.
fn check_text(doc: &Document, what: &str) {
    let s = subject(doc, [1200, 900]);
    let f = facts(&s);
    // Every fact can be shown in the Facts list.
    let shown = Shown {
        subject: s,
        facts: f.clone(),
        blocks: Vec::new(),
        changed_at: Instant::now(),
        took: Duration::ZERO,
    };
    for (name, fact) in f.iter() {
        let text = panel::fact_text(name, fact, &shown);
        assert!(!text.is_empty(), "{what}: {name}");
    }
    for b in select(&bundled().blocks, &f, MAX_BLOCKS) {
        for depth in Depth::ALL {
            for text in b.texts(depth) {
                let filled = fill(text, &f);
                assert_eq!(
                    filled.matches('?').count(),
                    text.matches('?').count(),
                    "{what}: {}: a fact is missing: {filled}",
                    b.id
                );
                assert!(
                    ff_formats::demo::parse_text(&filled).is_ok(),
                    "{what}: {}: {filled}",
                    b.id
                );
            }
        }
    }
}

/// M9a: "The honesty rule is tested: for every built-in type, every block
/// the panel would show has its `when` facts decided for that type (no
/// connectedness claims for non-unicritical types)."
#[test]
fn the_honesty_rule_holds_for_every_built_in_type() {
    let points = [
        Complex::new(-1.0, 0.0),
        Complex::new(0.3, 0.0),
        Complex::new(0.0, 1.0),
        Complex::new(-0.122_561, 0.744_862),
        Complex::new(-0.75, 0.1),
    ];
    for t in BUILTIN_TYPES {
        let mut doc = Document::default();
        doc.set_builtin(t);
        let mut docs = vec![doc.clone()];
        if form(t) == Form::Julia {
            for c in points {
                let mut d = doc.clone();
                d.params.p[0] = c;
                docs.push(d);
            }
        } else {
            for c in points {
                let mut d = doc.clone();
                d.view.center = c;
                docs.push(d);
            }
        }
        // Magnification 1 (a zero exponent) and the extremes.
        for mag in [1.0, 1e-300, 1e300] {
            let mut d = doc.clone();
            d.view.mag = mag;
            docs.push(d);
        }
        for d in &docs {
            let s = subject(d, [1200, 900]);
            let f = facts(&s);
            let chosen = select(&bundled().blocks, &f, MAX_BLOCKS);
            let what = format!("{} at {:?} / {:?}", t.name, d.params.p[0], d.view.center);
            assert!(
                chosen.iter().any(|b| b.priority == 100),
                "{what}: nothing says what kind of picture this is: {:?}",
                chosen.iter().map(|b| &b.id).collect::<Vec<_>>()
            );
            for b in &chosen {
                if !UNICRITICAL.contains(&t.name) {
                    assert!(!about_the_set(&b.id), "{what}: {} is about z^d + c", b.id);
                }
                // Text written for decided facts sees only decided facts.
                for c in &b.when {
                    let certainty = c.check(&f);
                    assert!(certainty.is_some(), "{what}: {} fails {}", b.id, c.fact);
                    if !b.likely {
                        assert_eq!(certainty, Some(Certainty::Decided), "{what}: {}", b.id);
                    }
                }
            }
            check_text(d, &what);
        }
    }
}

#[test]
fn drawn_types_and_formulas_are_explained_too() {
    let mut doc = Document::default();
    for t in ATTRACTOR_TYPES {
        doc.set_drawn(Drawn::Attractor(t));
        let chosen = ids(&doc);
        let want = if matches!(t.name, "kamtorus" | "popcorn") {
            "orbits-intro"
        } else {
            "attractor-intro"
        };
        assert_eq!(chosen.first(), Some(&want), "{}: {chosen:?}", t.name);
        check_text(&doc, t.name);
        let mut at_one = doc.clone();
        at_one.view.mag = 1.0;
        check_text(&at_one, t.name);
    }
    let fern = |m2: [f64; 7]| Ifs {
        name: "fern".into(),
        three_d: false,
        maps: vec![
            IfsMap::from_2d([0.0, 0.0, 0.0, 0.16, 0.0, 0.0, 0.01]),
            IfsMap::from_2d(m2),
            IfsMap::from_2d([0.2, -0.26, 0.23, 0.22, 0.0, 1.6, 0.07]),
            IfsMap::from_2d([-0.15, 0.28, 0.26, 0.24, 0.0, 0.44, 0.07]),
        ],
    };
    doc.set_drawn(Drawn::Ifs {
        system: Arc::new(fern([0.85, 0.04, -0.04, 0.85, 0.0, 1.6, 0.85])),
        file: "test.ifs".into(),
    });
    assert_eq!(ids(&doc), vec!["ifs-intro"]);
    check_text(&doc, "fern");
    doc.set_drawn(Drawn::Ifs {
        system: Arc::new(fern([1.2, 0.0, 0.0, 0.5, 0.0, 1.6, 0.85])),
        file: "test.ifs".into(),
    });
    assert_eq!(ids(&doc), vec!["ifs-intro-loose"]);
}

#[test]
fn facts_read_well() {
    let text = |doc: &Document, name: &str| {
        let s = subject(doc, [1200, 900]);
        let f = facts(&s);
        let fact = f.get(name).cloned().expect(name);
        let shown = Shown {
            subject: s,
            facts: f,
            blocks: Vec::new(),
            changed_at: Instant::now(),
            took: Duration::ZERO,
        };
        panel::fact_text(name, &fact, &shown)
    };
    // The default view's center is in the main cardioid: a cycle of 1.
    let mut doc = Document::default();
    assert_eq!(text(&doc, "center_period"), "1 point");
    assert_eq!(text(&doc, "center_where"), "inside the set");
    doc.view.center = Complex::new(-1.0, 0.0);
    assert_eq!(text(&doc, "center_period"), "2 points");
}

#[test]
fn subjects_follow_the_document() {
    let mut doc = Document::default();
    let s = subject(&doc, [1200, 900]);
    assert_eq!((s.form, s.unicritical), (Form::Mandelbrot, Some(2)));
    assert_eq!(s.center, Complex::new(-0.5, 0.0));
    // The default view is 4 wide on a 4:3 canvas.
    assert!((s.view_width - 4.0).abs() < 1e-9, "{}", s.view_width);
    assert_eq!(
        ids(&doc),
        vec!["mandelbrot-intro", "centre-cardioid", "coloring"]
    );
    // A start offset: not the Mandelbrot set any more.
    doc.params.p[0] = Complex::new(0.1, 0.0);
    assert_eq!(ids(&doc).first(), Some(&"start-offset"));
    // The Julia toggle: c from the point, and its own text.
    let mut doc = Document::default();
    doc.toggle_julia(Some(Complex::new(-1.0, 0.0)));
    let s = subject(&doc, [1200, 900]);
    assert_eq!((s.form, s.param), (Form::Julia, Complex::new(-1.0, 0.0)));
    assert_eq!(ids(&doc)[..2], ["julia-intro", "julia-c-bulb"]);
    // z^p + c is z^d + c for whole powers only.
    let zp = ff_formula::builtins::find("julzpower").unwrap();
    doc.set_builtin(zp);
    doc.params.p[1] = Complex::new(3.0, 0.0);
    assert_eq!(subject(&doc, [8, 8]).unicritical, Some(3));
    doc.params.p[1] = Complex::new(2.5, 0.0);
    assert_eq!(subject(&doc, [8, 8]).unicritical, None);
    // Newton's degree is the formula's: trunc(p1), 3 below 2.
    doc.set_builtin(ff_formula::builtins::find("newtbasin").unwrap());
    assert_eq!(subject(&doc, [8, 8]).newton_degree, Some(3.0));
    doc.params.p[0] = Complex::new(5.7, 0.0);
    assert_eq!(subject(&doc, [8, 8]).newton_degree, Some(5.0));
}

#[test]
fn the_text_waits_for_the_view_to_settle() {
    let t0 = Instant::now();
    let mut e = Explain::default();
    let mut doc = Document::default();
    // The first view is explained at once.
    assert!(e.observe(subject(&doc, [800, 600]), t0));
    assert_eq!(e.updates, 1);
    assert!(!e.observe(subject(&doc, [800, 600]), t0 + Duration::from_secs(5)));
    // While the view moves, nothing changes.
    for k in 1..=20 {
        doc.view.center.re += 0.01;
        let now = t0 + Duration::from_millis(100 * k);
        assert!(!e.observe(subject(&doc, [800, 600]), now));
        assert!(e.unsettled());
    }
    // Once it has held still for the settle time, the text follows.
    let still = t0 + Duration::from_millis(2000);
    assert!(!e.observe(subject(&doc, [800, 600]), still + SETTLE / 2));
    assert!(e.observe(subject(&doc, [800, 600]), still + SETTLE));
    assert_eq!(e.updates, 2);
    assert_eq!(e.shown().unwrap().subject.center, doc.view.center);
    assert!(!e.unsettled());
    // Working it out takes well under a frame.
    assert!(e.shown().unwrap().took < Duration::from_millis(16));
}

#[test]
fn new_text_fades_in_and_same_text_stays() {
    let t0 = Instant::now();
    let mut e = Explain::default();
    let mut doc = Document::default();
    e.observe(subject(&doc, [800, 600]), t0);
    assert!(e.opacity(t0, false) < 0.1);
    assert_eq!(e.opacity(t0, true), 1.0);
    assert_eq!(e.opacity(t0 + Duration::from_secs(1), false), 1.0);
    // A small move inside the cardioid says the same things: no fade.
    doc.view.center.re += 0.001;
    let t1 = t0 + Duration::from_secs(2);
    e.observe(subject(&doc, [800, 600]), t1);
    e.observe(subject(&doc, [800, 600]), t1 + SETTLE);
    assert_eq!(e.opacity(t1 + SETTLE, false), 1.0);
    // Into the 1/2 bulb: new text.
    doc.view.center = Complex::new(-1.0, 0.0);
    let t2 = t1 + Duration::from_secs(2);
    e.observe(subject(&doc, [800, 600]), t2);
    e.observe(subject(&doc, [800, 600]), t2 + SETTLE);
    assert!(e.opacity(t2 + SETTLE, false) < 0.1);
}

#[test]
fn fact_labels_link_to_glossary_entries() {
    for (fact, term) in FACT_TERMS {
        assert!(ff_core::explain::is_fact(fact), "{fact}");
        assert!(glossary().find(term).is_some(), "{fact}: no entry `{term}`");
    }
}

#[test]
fn the_glossary_window_opens_at_a_term() {
    let mut g = GlossaryWindow::default();
    g.show_term(Some("orbits"));
    assert!(g.open);
    assert_eq!(g.selected.as_deref(), Some("orbit"));
    g.show_term(Some("no such word"));
    assert_eq!(g.selected.as_deref(), Some("orbit"));
    g.search = "dust".into();
    let found: Vec<&str> = g.matches().iter().map(|e| e.name.as_str()).collect();
    assert_eq!(found, vec!["Cantor dust"]);
    g.toggle();
    assert!(!g.open);
}

#[test]
fn the_map_shows_the_partner_and_moves_c() {
    let mut doc = Document::default();
    assert!(map_doc(&doc).is_none(), "no map beside a Mandelbrot set");
    doc.toggle_julia(Some(Complex::new(-0.8, 0.156)));
    let m = map_doc(&doc).expect("a map beside a Julia set");
    assert_eq!(m.builtin().unwrap().name, "mandel");
    assert_eq!(m.params.p[0], Complex::ZERO);
    // The whole set fits: -2 to 1 across.
    let left = cmap::point_on_map(&doc, 0.0, 0.5).unwrap();
    let right = cmap::point_on_map(&doc, 1.0, 0.5).unwrap();
    assert!((left.re + 2.0).abs() < 1e-9 && (right.re - 1.0).abs() < 1e-9);
    assert!(left.im.abs() < 1e-9);
    // Types without a Mandelbrot partner get no map.
    doc.set_builtin(ff_formula::builtins::find("newton").unwrap());
    assert!(map_doc(&doc).is_none());
}

#[test]
fn the_parts_are_labeled_where_they_are() {
    let doc = Document::default();
    assert!(parts::applies(&doc));
    let mut j = doc.clone();
    j.toggle_julia(None);
    assert!(!parts::applies(&j));
    let mut offset = doc.clone();
    offset.params.p[0] = Complex::new(0.1, 0.0);
    assert!(!parts::applies(&offset));
    // A screen 100 points per unit, origin at (500, 500), y up.
    let screen = |c: Complex| {
        Some(Pos2::new(
            500.0 + 100.0 * c.re as f32,
            500.0 - 100.0 * c.im as f32,
        ))
    };
    let labels = parts::labels(&screen);
    let find = |name: &str| labels.iter().find(|l| l.name == name).unwrap();
    let half = find("1/2 bulb");
    assert_eq!(
        (half.at, half.radius, half.period),
        (Pos2::new(400.0, 500.0), 25.0, 2)
    );
    let third = find("1/3 bulb");
    assert_eq!(third.period, 3);
    // Near the rabbit's c, above the cardioid.
    assert!((third.at.x - (500.0 - 12.0)).abs() < 3.0 && (third.at.y - (500.0 - 74.0)).abs() < 3.0);
    assert!(labels.iter().any(|l| l.name == "2/5 bulb" && l.period == 5));
    // Fading out on the way to 10^3.
    assert_eq!(parts::opacity(1.0), 1.0);
    assert_eq!(parts::opacity(10f64.powf(2.5)), 1.0);
    assert!(parts::opacity(10f64.powf(2.75)) > 0.4 && parts::opacity(10f64.powf(2.75)) < 0.6);
    assert_eq!(parts::opacity(1e3), 0.0);
}
