// SPDX-License-Identifier: GPL-3.0-or-later

use ff_core::explain::{facts, DrawnSubject, Form, Subject};
use ff_core::Complex;

use super::*;
use crate::demo::parse_text;

fn julia(c: Complex) -> Facts {
    facts(&Subject {
        type_name: "julia".into(),
        type_title: "Julia".into(),
        form: Form::Julia,
        partner: Some("Mandelbrot".into()),
        param: c,
        center: Complex::ZERO,
        ..Subject::default()
    })
}

fn ids(blocks: &[&ExplainBlock]) -> Vec<String> {
    blocks.iter().map(|b| b.id.clone()).collect()
}

#[test]
fn bundled_content_validates() {
    let c = bundled();
    assert!(
        c.errors.is_empty(),
        "{}",
        c.errors
            .iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(c.blocks.len() >= 30, "{} blocks", c.blocks.len());
    assert!(c.glossary.entries.len() >= 35);
    for b in &c.blocks {
        assert!(!b.id.is_empty());
        for (field, text) in b.all_texts() {
            // Filled with made-up values, every text is good demo text.
            let filled = fill(text, &Facts::default());
            parse_text(&filled).unwrap_or_else(|e| panic!("{} {field}: {e:?}", b.id));
        }
    }
    for e in &c.glossary.entries {
        parse_text(&e.short).unwrap();
        parse_text(&e.long).unwrap();
        assert!(!e.short.contains('\n'), "{}: short is one line", e.name);
    }
}

#[test]
fn every_link_is_https_and_listed_in_the_sources() {
    let sources = include_str!("../../../../docs/learn-sources.md");
    let links = all_links();
    assert!(links.len() >= 20, "{} links", links.len());
    for l in links {
        read::check_url(&l.url).unwrap();
        // A whole Link cell, so a listed URL that merely starts with this one
        // (`.../Iterated_function_system` for `.../Iterated_function`) does
        // not count.
        assert!(
            sources.contains(&format!("| {} |", l.url)),
            "{} is not in docs/learn-sources.md",
            l.url
        );
        assert!(!l.title.trim().is_empty());
    }
}

#[test]
fn every_block_id_is_in_the_sources() {
    let sources = include_str!("../../../../docs/learn-sources.md");
    for b in &bundled().blocks {
        assert!(
            sources.contains(&format!("`{}`", b.id)),
            "block `{}` has no entry in docs/learn-sources.md",
            b.id
        );
    }
}

#[test]
fn broken_files_give_located_errors() {
    let glossary = &bundled().glossary;
    let text = r#"
[[explain]]
id = "a"
when = { nonsense = 1 }
plain = "x"

[[explain]]
id = "b"
when = { form = "julia" }
plain = "c is {c} and an [[unknown thing]]"
links = [{ title = "t", url = "http://example.com" }]
colour = 3
"#;
    let (blocks, errors) = parse_explain(Some("bad.toml"), text, glossary);
    let all: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
    let joined = all.join("\n");
    assert!(
        joined.contains("bad.toml:4:10: `when`: no fact called `nonsense`"),
        "{joined}"
    );
    assert!(
        joined.contains("`{c}` is a fact this block's `when` does not ask for"),
        "{joined}"
    );
    assert!(
        joined.contains("links must start with https://"),
        "{joined}"
    );
    assert!(joined.contains("unknown field `colour`"), "{joined}");
    assert_eq!(blocks.len(), 1, "block a reads; b's text does not");

    let (_, errors) = parse_explain(None, "[[explain]]\nid = 1", glossary);
    assert!(!errors.is_empty());
    let (_, errors) = parse_explain(None, "this is not toml [", glossary);
    assert!(errors[0].message.contains("not valid TOML"));

    let g = r#"
[[term]]
name = "a"
short = "see [[b]]"
long = "long"

[[term]]
name = "A"
short = "s"
long = "l"
"#;
    let (entries, errors) = parse_glossary(Some("g.toml"), g);
    let joined: String = errors.iter().map(|e| e.to_string() + "\n").collect();
    assert!(
        joined.contains("`[[b]]` is not in the glossary"),
        "{joined}"
    );
    assert!(joined.contains("`A` is in the glossary twice"), "{joined}");
    assert_eq!(entries.len(), 2);
}

#[test]
fn julia_sets_get_text_about_their_c() {
    let blocks = &bundled().blocks;
    // The rabbit: the 1/3 bulb.
    let f = julia(Complex::new(-0.122_561, 0.744_862));
    let chosen = select(blocks, &f, 5);
    let names = ids(&chosen);
    assert_eq!(names[0], "julia-intro");
    assert!(names.contains(&"julia-c-bulb".to_string()), "{names:?}");
    let text = fill(&chosen[1].plain, &f);
    assert!(
        text.contains("1/3 [[bulb]]") && text.contains("loop of 3 points"),
        "{text}"
    );

    // Dust.
    let names = ids(&select(blocks, &julia(Complex::new(0.3, 0.0)), 5));
    assert!(names.contains(&"julia-c-outside".to_string()), "{names:?}");
    assert!(!names
        .iter()
        .any(|n| n.contains("bulb") || n.contains("cardioid")));

    // Just outside the cusp: dust, but close.
    let names = ids(&select(blocks, &julia(Complex::new(0.2501, 0.0)), 5));
    assert!(names.contains(&"julia-c-outside".to_string()), "{names:?}");
    assert!(names.contains(&"julia-c-near".to_string()), "{names:?}");

    // c = i: a dendrite.
    let names = ids(&select(blocks, &julia(Complex::new(0.0, 1.0)), 5));
    assert!(
        names.contains(&"julia-c-misiurewicz".to_string()),
        "{names:?}"
    );
    assert!(!names.contains(&"julia-c-misiurewicz-likely".to_string()));

    // The real period-3 minibrot.
    let names = ids(&select(blocks, &julia(Complex::new(-1.754_877_67, 0.0)), 5));
    assert!(
        names.contains(&"julia-c-component".to_string()),
        "{names:?}"
    );
}

#[test]
fn likely_text_stays_apart_from_decided_text() {
    let blocks = &bundled().blocks;
    // The cusp, 1/4: parabolic; nothing is decided about where c is.
    let f = julia(Complex::new(0.25, 0.0));
    let names = ids(&select(blocks, &f, 5));
    for decided in [
        "julia-c-cardioid",
        "julia-c-bulb",
        "julia-c-component",
        "julia-c-outside",
    ] {
        assert!(!names.contains(&decided.to_string()), "{names:?}");
    }
    assert!(
        names.iter().any(|n| n.ends_with("-likely")),
        "something is said, as likely: {names:?}"
    );
}

#[test]
fn the_default_view_and_other_kinds_of_picture() {
    let blocks = &bundled().blocks;
    let names = ids(&select(blocks, &facts(&Subject::default()), 5));
    assert_eq!(names, ["mandelbrot-intro", "centre-cardioid", "coloring"]);

    let deep = facts(&Subject {
        center: Complex::new(-0.743_643_887_037_151, 0.131_825_904_205_330),
        mag: 1e20,
        view_width: 4e-20,
        ..Subject::default()
    });
    let names = ids(&select(blocks, &deep, 5));
    assert!(names.contains(&"scale".to_string()), "{names:?}");
    assert!(names.contains(&"deep".to_string()), "{names:?}");

    let kinds = [
        Subject {
            type_name: "burningship".into(),
            unicritical: None,
            ..Subject::default()
        },
        Subject {
            type_name: "phoenix".into(),
            form: Form::Other,
            unicritical: None,
            partner: None,
            ..Subject::default()
        },
        Subject {
            type_name: "newtbasin".into(),
            form: Form::Newton,
            unicritical: None,
            partner: None,
            newton_degree: Some(3.0),
            ..Subject::default()
        },
        Subject {
            type_name: "newton".into(),
            form: Form::Newton,
            unicritical: None,
            partner: None,
            newton_degree: Some(4.0),
            ..Subject::default()
        },
        Subject {
            type_name: "my_formula".into(),
            form: Form::Formula,
            unicritical: None,
            partner: None,
            ..Subject::default()
        },
        Subject {
            type_name: "lorenz".into(),
            form: Form::Drawn,
            unicritical: None,
            partner: None,
            drawn: Some(DrawnSubject::Attractor {
                name: "the Lorenz attractor".into(),
                settles: true,
            }),
            ..Subject::default()
        },
        Subject {
            type_name: "ifs".into(),
            form: Form::Drawn,
            unicritical: None,
            partner: None,
            drawn: Some(DrawnSubject::Ifs {
                name: "fern".into(),
                stretch: vec![0.16, 0.85, 0.34, 0.37],
            }),
            ..Subject::default()
        },
        Subject {
            type_name: "lsystem".into(),
            form: Form::Drawn,
            unicritical: None,
            partner: None,
            drawn: Some(DrawnSubject::LSystem {
                name: "a plant".into(),
            }),
            ..Subject::default()
        },
    ];
    for s in kinds {
        let f = facts(&s);
        let chosen = select(blocks, &f, 5);
        assert!(
            chosen.first().is_some_and(|b| b.priority == 100),
            "{}: {:?}",
            s.type_name,
            ids(&chosen)
        );
        // No claims about the Mandelbrot set's parts for these.
        for b in &chosen {
            assert!(
                !b.id.starts_with("julia-c") && !b.id.starts_with("centre"),
                "{}: {}",
                s.type_name,
                b.id
            );
            for (_, text) in b.all_texts() {
                assert!(!fill(text, &f).contains('?'), "{}: {}", s.type_name, b.id);
            }
        }
    }
}

#[test]
fn placeholders_fill_from_facts() {
    let f = julia(Complex::new(-1.0, 0.0));
    assert_eq!(
        fill("c = {c}, {c_period}, {mag} {key:Undo} {{x}}", &f),
        "c = -1.0000 + 0.0000i, 2, {mag} {key:Undo} {{x}}"
    );
    assert_eq!(fill("{c_escape}", &f), "?", "a missing fact");
    assert_eq!(fill("open {", &f), "open {");
}

#[test]
fn depths_add_to_each_other() {
    let b = ExplainBlock {
        plain: "p".into(),
        more: Some("m".into()),
        math: None,
        ..ExplainBlock::default()
    };
    assert_eq!(b.texts(Depth::Plain), ["p"]);
    assert_eq!(b.texts(Depth::More), ["p", "m"]);
    assert_eq!(b.texts(Depth::Math), ["p", "m"]);
}

#[test]
fn glossary_finds_names_and_aliases_without_case() {
    let g = glossary();
    assert_eq!(g.find("julia sets").unwrap().name, "Julia set");
    assert_eq!(g.find("Orbits").unwrap().name, "orbit");
    assert_eq!(g.find(" IFS ").unwrap().name, "iterated function system");
    assert!(g.find("nothing like this").is_none());
    let sorted = g.sorted();
    assert!(sorted
        .windows(2)
        .all(|w| w[0].name.to_lowercase() <= w[1].name.to_lowercase()));
}

#[test]
fn urls_are_checked() {
    assert!(read::check_url("https://en.wikipedia.org/wiki/Julia_set").is_ok());
    assert!(read::check_url("http://example.com").is_err());
    assert!(read::check_url("https://localhost/x").is_err());
    assert!(read::check_url("https://user@example.com/").is_err());
    assert!(read::check_url("https://example.com:8080/").is_err());
    assert!(read::check_url("https://example.com/a b").is_err());
}

// ---- The Field guide ------------------------------------------------------

#[test]
fn every_type_has_a_field_guide_page() {
    let g = field_guide();
    let mut names: Vec<&str> = ff_formula::BUILTIN_TYPES.iter().map(|t| t.name).collect();
    names.extend(ff_core::attractor::ATTRACTOR_TYPES.iter().map(|t| t.name));
    names.extend(guide::OTHER_TYPES);
    for name in names {
        let page = g
            .page_for_type(name)
            .unwrap_or_else(|| panic!("type `{name}` has no Field guide page"));
        assert_eq!(page.kind, PageKind::Type, "{name}");
    }
}

#[test]
fn every_page_has_the_outline_and_its_sources() {
    let sources = include_str!("../../../../docs/learn-sources.md");
    let g = field_guide();
    assert_eq!(g.pages.len(), guide::GUIDE_PAGES.len(), "every page reads");
    for p in &g.pages {
        assert!(!p.title.is_empty() && !p.line.is_empty(), "{}", p.id);
        assert!(!p.rule.plain.is_empty(), "{}", p.id);
        assert!(!p.history.is_empty() && !p.world.is_empty(), "{}", p.id);
        assert_eq!(p.params.is_some(), p.kind == PageKind::Type, "{}", p.id);
        assert!(
            (2..=4).contains(&p.tries.len()),
            "{}: two to four tries",
            p.id
        );
        assert!(!p.links.is_empty(), "{}: a page links its sources", p.id);
        assert!(
            sources.contains(&format!("`guide/{}.md`", p.id)),
            "page `{}` has no entry in docs/learn-sources.md",
            p.id
        );
        for (field, text) in p.all_texts() {
            parse_text(text).unwrap_or_else(|e| panic!("{} {field}: {e:?}", p.id));
        }
    }
}

#[test]
fn every_page_file_is_bundled_and_every_scene_is_tried() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("learn/guide");
    let mut on_disk: Vec<String> = std::fs::read_dir(&dir)
        .expect("the guide folder")
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    on_disk.sort();
    let mut bundled: Vec<String> = guide::GUIDE_PAGES
        .iter()
        .map(|(id, _)| format!("{id}.md"))
        .collect();
    bundled.sort();
    assert_eq!(on_disk, bundled);
    let g = field_guide();
    for entry in &g.scenes.par.entries {
        assert!(
            g.pages
                .iter()
                .any(|p| p.tries.iter().any(|t| t.scene == entry.name)),
            "scene `{}` is not tried by any page",
            entry.name
        );
    }
}

#[test]
fn field_guide_search_finds_titles_types_and_keywords() {
    let g = field_guide();
    let ids = |text: &str| -> Vec<String> { g.search(text).iter().map(|p| p.id.clone()).collect() };
    assert!(ids("mandelbrot set").contains(&"mandelbrot".to_string()));
    assert!(ids("MANDEL").contains(&"mandelbrot".to_string()));
    assert!(ids("z^2").contains(&"mandelbrot".to_string()));
    assert!(ids("   ").is_empty());
    assert!(ids("nothing at all like this").is_empty());
    assert_eq!(g.page_for_type("*MANDEL").unwrap().id, "mandelbrot");
}

#[test]
fn broken_pages_give_located_errors() {
    let glossary = glossary();
    let page = |text: &str| {
        let (p, e) = parse_page(Some("bad.md"), "bad", text, glossary);
        (
            p,
            e.iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("\n"),
        )
    };
    let (p, e) = page("no header");
    assert!(p.is_none() && e.contains("starts with a `+++` line"), "{e}");
    let (p, e) = page("+++\ntitle = \"x\"\n");
    assert!(p.is_none() && e.contains("no closing `+++`"), "{e}");

    let text = "+++
title = \"Bad\"
line = \"A [[nothing here]] line.\"
kind = \"type\"
types = [\"mandel\"]
colour = 3
tries = [{ title = \"T\", scene = \"S\", look = { palette = \"Plaid\", density = -1 } }]
links = [{ title = \"x\", url = \"http://example.com\" }]
+++

Stray text.

## The idea

Not for a type page.

## The rule

Fine **text**.

### Math

Math first.

### More

More after math.

## Where it came from

An {unclosed brace.

## The rule

Twice.

# A big heading
";
    let (p, e) = page(text);
    assert!(p.is_none(), "a page without a good `line` does not read");
    for want in [
        "bad.md:3:8: `line`: `[[nothing here]]` is not in the glossary",
        "bad.md:6:1: unknown field `colour` in the header",
        "bad.md:7:57: `palette`: `Plaid` is not one of",
        "bad.md:7:76: `density` must be above 0",
        "bad.md:8:31: `url`: links must start with https://",
        "bad.md:11:1: text before the first `## ` section",
        "bad.md:13:1: a type page has no `## The idea` section",
        "bad.md:25:1: `### More` is out of order or twice",
        "bad.md:31:1: `## Where it came from`: `{` is not closed",
        "bad.md:33:1: `## The rule` is out of order or twice",
        "bad.md:37:1: only `## ` and `### ` headings",
        "bad.md: the page has no `## What the parameters do` section",
        "bad.md: the page has no `## In the real world` section",
    ] {
        assert!(e.contains(want), "missing `{want}` in:\n{e}");
    }
    assert!(!e.contains("needs a `line`"), "one error for the line: {e}");

    let topic = "+++
title = \"T\"
line = \"L\"
kind = \"topic\"
types = [\"julia\"]
+++
## The idea
I.
## What the parameters do
P.
## Where it came from
H.
## In the real world
W.
";
    let (_, e) = page(topic);
    assert!(e.contains("a topic page covers no `types`"), "{e}");
    assert!(
        e.contains("a topic page has no `## What the parameters do` section"),
        "{e}"
    );

    // Across pages: related pages, types and scenes are checked.
    let good = "+++
title = \"A\"
line = \"L\"
kind = \"type\"
types = [\"julia\", \"nosuchtype\"]
related = [\"b\", \"missing\"]
tries = [{ title = \"T\", scene = \"Nowhere\" }]
+++
## The rule
R.
## What the parameters do
P.
## Where it came from
H.
## In the real world
W.
";
    let other = good
        .replace("\"nosuchtype\"", "\"mandel\"")
        .replace("[\"b\", \"missing\"]", "[\"a\"]");
    let (guide, errors) = Guide::parse(
        &[("a", good), ("b", &other)],
        Some("x.par"),
        "Here {\n reset type=mandel\n}\n",
        glossary,
        &is_type_name,
    );
    let e: String = errors.iter().map(|e| e.to_string() + "\n").collect();
    assert_eq!(guide.pages.len(), 2);
    for want in [
        "guide/a.md: `related`: no page called `missing`",
        "`types`: no fractal type called `nosuchtype`",
        "guide/b.md: type `julia` is on two pages (also `a`)",
        "try `T`: the scene library has no entry `Nowhere`",
    ] {
        assert!(e.contains(want), "missing `{want}` in:\n{e}");
    }
}
