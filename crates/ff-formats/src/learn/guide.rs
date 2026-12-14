// SPDX-License-Identifier: GPL-3.0-or-later

//! The Field guide (M9c): a page for each fractal type or family of types,
//! and a few topic pages.
//!
//! Each page is a Markdown file (`learn/guide/<id>.md` in this crate) that
//! starts with a TOML header between `+++` lines and then has a fixed
//! outline, so every page is consistent and can be reviewed the same way:
//!
//! ```text
//! +++
//! title = "Burning Ship"
//! line = "One sentence, shown as the Library tooltip too."
//! kind = "type"                     # or "topic"
//! types = ["burningship"]           # the types the page covers
//! related = ["mandelbrot"]          # See also: other pages
//! terms = ["orbit"]                 # See also: glossary terms
//! keywords = ["ship"]               # more words the search finds it by
//! tries = [{ title = "The ship", scene = "Ship", look = { palette = "Ember" } }]
//! links = [{ title = "Burning Ship fractal, Wikipedia", url = "https://..." }]
//! +++
//!
//! ## The rule          (a type page; a topic page has "## The idea")
//! Plain words.
//! ### More
//! Added at the More depth.
//! ### Math
//! Added at the Math depth.
//! ## What the parameters do   (type pages only)
//! ## Where it came from
//! ## In the real world
//! ```
//!
//! The text is demo text (see [`crate::demo::parse_text`]): `**bold**`,
//! bullets, key chips and `[[glossary terms]]`, checked when read. "Try it"
//! buttons load scenes from the guide's own scene library
//! (`learn/guide.par`), with a demo `look` on top; every scene must
//! resolve inside that library. Links follow the same rule as the rest of
//! the learning content: `https` only, and listed in `docs/learn-sources.md`.

use std::ops::Range;

use toml::de::DeValue;

use super::read::{st, Reader, Val};
use super::{Depth, Glossary, LearnError, Link};
use crate::demo::{Look, SceneLibrary, MODE_KEYS, PRESET_NAMES};

/// The guide's scene library: the views "Try it" loads.
pub const GUIDE_PAR: &str = include_str!("../../learn/guide.par");

macro_rules! pages {
    ($($id:literal),* $(,)?) => {
        /// The bundled pages, as (id, text), in the order the window lists
        /// them within each kind.
        pub const GUIDE_PAGES: &[(&str, &str)] = &[
            $(($id, include_str!(concat!("../../learn/guide/", $id, ".md"))),)*
        ];
    };
}

pages!(
    "mandelbrot-julia",
    "mandelbrot",
    "julia",
    "higher-powers",
    "burning-ship",
    "lambda",
    "newton",
    "phoenix",
    "magnet",
    "function-types",
    "barnsley",
    "spider-manowar-tetrate",
    "sierpinski",
    "formulas",
    "lsystems",
    "ifs",
    "attractors",
    "orbit-maps",
    "complex-numbers",
    "iteration",
    "self-similarity",
    "deep-zoom",
    "color",
    "fractint",
);

/// Type names a page may cover besides the built-in and attractor types.
pub const OTHER_TYPES: &[&str] = &["formula", "lsystem", "ifs", "ifs3d"];

/// Section headings, as written after `## ` and `### `.
pub const RULE: &str = "The rule";
/// A topic page's first section.
pub const IDEA: &str = "The idea";
/// A type page's parameters.
pub const PARAMS: &str = "What the parameters do";
/// History.
pub const HISTORY: &str = "Where it came from";
/// Uses and look-alikes.
pub const WORLD: &str = "In the real world";
/// Added at the More depth.
pub const MORE: &str = "More";
/// Added at the Math depth.
pub const MATH: &str = "Math";

/// What a page is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageKind {
    /// A fractal type or a family of types.
    #[default]
    Type,
    /// An idea behind them (complex numbers, iteration, ...).
    Topic,
}

/// Text at up to three depths, each adding to the one before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layers {
    /// Plain words (always shown).
    pub plain: String,
    /// Added at the More depth.
    pub more: Option<String>,
    /// Added at the Math depth.
    pub math: Option<String>,
}

impl Layers {
    /// The texts shown at `depth`, deepest last.
    pub fn texts(&self, depth: Depth) -> Vec<&str> {
        let mut out = vec![self.plain.as_str()];
        if depth >= Depth::More {
            out.extend(self.more.as_deref());
        }
        if depth >= Depth::Math {
            out.extend(self.math.as_deref());
        }
        out
    }
}

/// A "Try it" button.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GuideTry {
    /// What the button says.
    pub title: String,
    /// The scene it loads from [`GUIDE_PAR`].
    pub scene: String,
    /// Colors and iterations on top of the scene.
    pub look: Look,
}

/// One page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GuidePage {
    /// Its file name without `.md`.
    pub id: String,
    /// Its title.
    pub title: String,
    /// In one line (also the Library's tooltip).
    pub line: String,
    /// Type or topic.
    pub kind: PageKind,
    /// The types it covers (`type=` names).
    pub types: Vec<String>,
    /// See also: other pages, by id.
    pub related: Vec<String>,
    /// See also: glossary terms.
    pub terms: Vec<String>,
    /// More words a search finds it by.
    pub keywords: Vec<String>,
    /// "Try it" buttons.
    pub tries: Vec<GuideTry>,
    /// Read more.
    pub links: Vec<Link>,
    /// The rule (a type page) or the idea (a topic page).
    pub rule: Layers,
    /// What the parameters do (type pages).
    pub params: Option<String>,
    /// Where it came from.
    pub history: String,
    /// In the real world.
    pub world: String,
}

impl GuidePage {
    /// Every text on the page with a name for messages.
    pub fn all_texts(&self) -> Vec<(&'static str, &str)> {
        let mut out = vec![
            ("line", self.line.as_str()),
            ("rule", self.rule.plain.as_str()),
        ];
        out.extend(self.rule.more.as_deref().map(|t| ("more", t)));
        out.extend(self.rule.math.as_deref().map(|t| ("math", t)));
        out.extend(self.params.as_deref().map(|t| ("params", t)));
        out.push(("history", self.history.as_str()));
        out.push(("world", self.world.as_str()));
        out
    }

    /// The heading of its first section.
    pub fn rule_heading(&self) -> &'static str {
        match self.kind {
            PageKind::Type => RULE,
            PageKind::Topic => IDEA,
        }
    }

    /// Whether a search for `needle` (lower case) finds it.
    pub fn matches(&self, needle: &str) -> bool {
        let has = |s: &str| s.to_lowercase().contains(needle);
        !needle.is_empty()
            && (has(&self.title)
                || self.types.iter().any(|t| has(t))
                || self.keywords.iter().any(|k| has(k)))
    }
}

/// The Field guide: its pages and scenes.
#[derive(Clone, Debug, Default)]
pub struct Guide {
    /// The pages, in [`GUIDE_PAGES`] order.
    pub pages: Vec<GuidePage>,
    /// The scenes "Try it" loads.
    pub scenes: SceneLibrary,
}

impl Guide {
    /// The page `id`.
    pub fn page(&self, id: &str) -> Option<&GuidePage> {
        self.pages.iter().find(|p| p.id == id)
    }

    /// The page about type `name` (a `type=` name, any case).
    pub fn page_for_type(&self, name: &str) -> Option<&GuidePage> {
        let name = name.trim().trim_start_matches('*');
        self.pages
            .iter()
            .find(|p| p.types.iter().any(|t| t.eq_ignore_ascii_case(name)))
    }

    /// Pages of `kind`, in order.
    pub fn of_kind(&self, kind: PageKind) -> impl Iterator<Item = &GuidePage> {
        self.pages.iter().filter(move |p| p.kind == kind)
    }

    /// The pages a search for `text` finds.
    pub fn search(&self, text: &str) -> Vec<&GuidePage> {
        let needle = text.trim().to_lowercase();
        self.pages.iter().filter(|p| p.matches(&needle)).collect()
    }

    /// Reads `pages` (id and text) and the scene library, and checks what
    /// one page cannot check alone: related pages, glossary terms, scenes
    /// and types each covered once.
    pub fn parse(
        pages: &[(&str, &str)],
        par_file: Option<&str>,
        par_text: &str,
        glossary: &Glossary,
        is_type: &dyn Fn(&str) -> bool,
    ) -> (Guide, Vec<LearnError>) {
        let mut errors = Vec::new();
        let scenes = SceneLibrary::parse(par_file, par_text);
        let mut out: Vec<GuidePage> = Vec::new();
        for (id, text) in pages {
            let file = format!("guide/{id}.md");
            let (page, e) = parse_page(Some(&file), id, text, glossary);
            errors.extend(e);
            if let Some(page) = page {
                out.push(page);
            }
        }
        let at = |id: &str, message: String| LearnError {
            file: Some(format!("guide/{id}.md")),
            line: 0,
            column: 0,
            message,
        };
        for (i, p) in out.iter().enumerate() {
            for r in &p.related {
                if r == &p.id {
                    errors.push(at(&p.id, "`related` names the page itself".into()));
                } else if !out.iter().any(|o| &o.id == r) {
                    errors.push(at(&p.id, format!("`related`: no page called `{r}`")));
                }
            }
            for t in &p.types {
                if !is_type(t) {
                    errors.push(at(&p.id, format!("`types`: no fractal type called `{t}`")));
                }
                if let Some(other) = out[..i]
                    .iter()
                    .find(|o| o.types.iter().any(|u| u.eq_ignore_ascii_case(t)))
                {
                    errors.push(at(
                        &p.id,
                        format!("type `{t}` is on two pages (also `{}`)", other.id),
                    ));
                }
            }
            for t in &p.tries {
                if let Err(e) = scenes.resolve(&t.scene) {
                    errors.push(at(&p.id, format!("try `{}`: {e}", t.title)));
                }
            }
        }
        (Guide { pages: out, scenes }, errors)
    }
}

/// Reads one page. Gives the page if it could be read, and every problem
/// found (terms are checked against `glossary`).
pub fn parse_page(
    file: Option<&str>,
    id: &str,
    text: &str,
    glossary: &Glossary,
) -> (Option<GuidePage>, Vec<LearnError>) {
    let mut r = Reader::new(file, text);
    let page = read_page(&mut r, id, text, glossary);
    (page, r.errors)
}

/// The lines of `text` with their byte ranges (without the line break).
fn lines(text: &str) -> Vec<(Range<usize>, &str)> {
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.len();
        let bare = line.trim_end_matches(['\n', '\r']);
        out.push((start..start + bare.len(), bare));
        start = end;
    }
    out
}

fn read_page(r: &mut Reader<'_>, id: &str, text: &str, glossary: &Glossary) -> Option<GuidePage> {
    let all = lines(text);
    if all.first().map(|(_, l)| l.trim_end()) != Some("+++") {
        r.error(
            0..0,
            "a page starts with a `+++` line, then its TOML header",
        );
        return None;
    }
    let Some(close) = all.iter().skip(1).position(|(_, l)| l.trim_end() == "+++") else {
        r.error(0..1, "the header has no closing `+++` line");
        return None;
    };
    let close = close + 1;
    let header = all[0].0.end.min(text.len())..all[close].0.start;
    // Past the opening line's break.
    let header_start = text[header.clone()]
        .find(|c| c != '\r' && c != '\n')
        .map_or(header.end, |i| header.start + i);
    let mut page = GuidePage {
        id: id.to_string(),
        ..GuidePage::default()
    };
    r.base = header_start;
    let ok = read_header(r, &text[header_start..header.end], &mut page, glossary);
    r.base = 0;
    read_body(r, &all[close + 1..], &mut page, glossary);
    ok.then_some(page)
}

fn read_header(
    r: &mut Reader<'_>,
    header: &str,
    page: &mut GuidePage,
    glossary: &Glossary,
) -> bool {
    let Some(root) = r.root(header, "the header") else {
        return false;
    };
    let mut kind = None;
    let mut has_title = false;
    let mut has_line = false;
    // Fields that were there, read or not: one error each is enough.
    let mut present: Vec<&str> = Vec::new();
    for (k, v) in root.get_ref().iter() {
        let key = st(k.get_ref());
        present.extend(["title", "line", "kind"].into_iter().find(|f| *f == key));
        match key {
            "title" => {
                if let Some(t) = r.string(v, "title") {
                    page.title = t;
                    has_title = true;
                }
            }
            "line" => {
                if let Some(t) = r.rich(v, "line", Some(glossary), None) {
                    if t.contains('\n') {
                        r.error(v.span(), "`line` is one line");
                    } else {
                        page.line = t;
                        has_line = true;
                    }
                }
            }
            "kind" => match v.get_ref() {
                DeValue::String(s) if st(s) == "type" => kind = Some(PageKind::Type),
                DeValue::String(s) if st(s) == "topic" => kind = Some(PageKind::Topic),
                _ => r.error(v.span(), "`kind` must be \"type\" or \"topic\""),
            },
            "types" => page.types = strings(r, v, "types"),
            "related" => page.related = strings(r, v, "related"),
            "keywords" => page.keywords = strings(r, v, "keywords"),
            "terms" => {
                page.terms = strings(r, v, "terms");
                for t in &page.terms {
                    if glossary.find(t).is_none() {
                        r.error(v.span(), format!("`terms`: `{t}` is not in the glossary"));
                    }
                }
            }
            "tries" => {
                if let Some(items) = r.array(v, "tries") {
                    for item in items {
                        if let Some(t) = read_try(r, item) {
                            page.tries.push(t);
                        }
                    }
                }
            }
            "links" => page.links = r.links(v),
            other => r.error(
                k.span(),
                format!(
                    "unknown field `{other}` in the header; expected title, line, kind, types, \
                     related, terms, keywords, tries, links"
                ),
            ),
        }
    }
    if !present.contains(&"title") {
        r.error(0..0, "a page needs a `title`");
    }
    if !present.contains(&"line") {
        r.error(
            0..0,
            "a page needs a `line`: what it is about, in one sentence",
        );
    }
    match kind {
        Some(k) => page.kind = k,
        None if !present.contains(&"kind") => {
            r.error(0..0, "a page needs a `kind`: \"type\" or \"topic\"")
        }
        None => {}
    }
    match page.kind {
        PageKind::Type if page.types.is_empty() => {
            r.error(0..0, "a type page needs the `types` it covers");
        }
        PageKind::Topic if !page.types.is_empty() => {
            r.error(0..0, "a topic page covers no `types`");
        }
        _ => {}
    }
    if page.tries.len() > 4 {
        r.error(0..0, "at most four `tries`");
    }
    has_title && has_line && kind.is_some()
}

fn strings(r: &mut Reader<'_>, v: &Val<'_>, what: &str) -> Vec<String> {
    match r.array(v, what) {
        Some(items) => items.iter().filter_map(|i| r.string(i, what)).collect(),
        None => Vec::new(),
    }
}

fn read_try(r: &mut Reader<'_>, v: &Val<'_>) -> Option<GuideTry> {
    let t = r.table(v, "a try")?;
    let mut out = GuideTry::default();
    let mut ok = true;
    for (k, val) in t.iter() {
        match st(k.get_ref()) {
            "title" => match r.string(val, "title") {
                Some(s) => out.title = s,
                None => ok = false,
            },
            "scene" => match r.string(val, "scene") {
                Some(s) => out.scene = s,
                None => ok = false,
            },
            "look" => match read_look(r, val) {
                Some(l) => out.look = l,
                None => ok = false,
            },
            other => r.error(
                k.span(),
                format!("unknown field `{other}` in a try; expected title, scene, look"),
            ),
        }
    }
    if out.title.is_empty() || out.scene.is_empty() {
        r.error(v.span(), "a try needs a `title` and a `scene`");
        return None;
    }
    ok.then_some(out)
}

/// A demo `look` table (see `docs/specs/demos.md`).
fn read_look(r: &mut Reader<'_>, v: &Val<'_>) -> Option<Look> {
    let t = r.table(v, "look")?;
    let mut look = Look::default();
    let mut ok = true;
    for (k, val) in t.iter() {
        let key = st(k.get_ref());
        let good = match key {
            "mode" => one_of(r, val, "mode", MODE_KEYS).map(|m| look.mode = Some(m)),
            "palette" => one_of(r, val, "palette", PRESET_NAMES).map(|p| look.palette = Some(p)),
            "density" => r
                .number(val, "density")
                .filter(|d| *d > 0.0 && *d <= 1000.0)
                .map(|d| look.density = Some(d as f32)),
            "offset" => r
                .number(val, "offset")
                .map(|o| look.offset = Some(o as f32)),
            "max_iter" => r
                .integer(val, "max_iter")
                .filter(|n| (2..=10_000_000).contains(n))
                .map(|n| look.max_iter = Some(n as u32)),
            "auto_max_iter" => {
                boolean(r, val, "auto_max_iter").map(|b| look.auto_max_iter = Some(b))
            }
            "edge_shading" => boolean(r, val, "edge_shading").map(|b| look.edge_shading = Some(b)),
            "inside_color" => inside_color(r, val).map(|c| look.inside_color = Some(c)),
            other => {
                r.error(
                    k.span(),
                    format!(
                        "unknown field `{other}` in a look; expected mode, palette, density, \
                         offset, max_iter, auto_max_iter, edge_shading, inside_color"
                    ),
                );
                Some(())
            }
        };
        if good.is_none() {
            if matches!(key, "density" | "max_iter") {
                r.error(
                    val.span(),
                    match key {
                        "density" => "`density` must be above 0 and at most 1000",
                        _ => "`max_iter` must be from 2 to 10000000",
                    },
                );
            }
            ok = false;
        }
    }
    ok.then_some(look)
}

fn one_of(r: &mut Reader<'_>, v: &Val<'_>, what: &str, names: &[&str]) -> Option<String> {
    let s = r.string(v, what)?;
    if names.contains(&s.as_str()) {
        Some(s)
    } else {
        r.error(
            v.span(),
            format!("`{what}`: `{s}` is not one of {}", names.join(", ")),
        );
        None
    }
}

fn boolean(r: &mut Reader<'_>, v: &Val<'_>, what: &str) -> Option<bool> {
    match v.get_ref() {
        DeValue::Boolean(b) => Some(*b),
        other => {
            r.error(
                v.span(),
                format!("`{what}` must be true or false, not {}", other.type_str()),
            );
            None
        }
    }
}

fn inside_color(r: &mut Reader<'_>, v: &Val<'_>) -> Option<[f32; 3]> {
    let items = r.array(v, "inside_color")?;
    let values: Vec<f64> = items
        .iter()
        .filter_map(|i| r.number(i, "inside_color"))
        .collect();
    match values.as_slice() {
        [a, b, c] if values.iter().all(|x| (0.0..=1.0).contains(x)) => {
            Some([*a as f32, *b as f32, *c as f32])
        }
        _ => {
            r.error(v.span(), "`inside_color` is three numbers from 0 to 1");
            None
        }
    }
}

/// A section of the body: its heading, where the heading is, and its text
/// with where the text is.
struct Section {
    level: usize,
    name: String,
    at: Range<usize>,
    text: String,
    text_at: Range<usize>,
}

fn sections(r: &mut Reader<'_>, body: &[(Range<usize>, &str)]) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    for (span, line) in body {
        let heading = if let Some(h) = line.strip_prefix("### ") {
            Some((3, h))
        } else if let Some(h) = line.strip_prefix("## ") {
            Some((2, h))
        } else if line.starts_with('#') {
            r.error(
                span.clone(),
                "only `## ` and `### ` headings are allowed (and the text needs none of its own)",
            );
            continue;
        } else {
            None
        };
        match heading {
            Some((level, name)) => out.push(Section {
                level,
                name: name.trim().to_string(),
                at: span.clone(),
                text: String::new(),
                text_at: span.end..span.end,
            }),
            None => match out.last_mut() {
                Some(s) => {
                    if s.text.is_empty() && line.trim().is_empty() {
                        continue;
                    }
                    if s.text.is_empty() {
                        s.text_at.start = span.start;
                    } else {
                        s.text.push('\n');
                    }
                    s.text.push_str(line);
                    s.text_at.end = span.end;
                }
                None if line.trim().is_empty() => {}
                None => r.error(span.clone(), "text before the first `## ` section"),
            },
        }
    }
    for s in &mut out {
        let trimmed = s.text.trim_end().len();
        s.text.truncate(trimmed);
    }
    out
}

fn read_body(
    r: &mut Reader<'_>,
    body: &[(Range<usize>, &str)],
    page: &mut GuidePage,
    glossary: &Glossary,
) {
    let (first, wrong_first) = match page.kind {
        PageKind::Type => (RULE, IDEA),
        PageKind::Topic => (IDEA, RULE),
    };
    let order: &[&str] = match page.kind {
        PageKind::Type => &[RULE, PARAMS, HISTORY, WORLD],
        PageKind::Topic => &[IDEA, HISTORY, WORLD],
    };
    let mut seen: Vec<&str> = Vec::new();
    let mut parent: Option<&str> = None;
    let mut subs: Vec<&str> = Vec::new();
    for s in sections(r, body) {
        if s.text.is_empty() {
            r.error(s.at.clone(), format!("`{}` is empty", s.name));
            continue;
        }
        let what = format!("{} {}", "#".repeat(s.level), s.name);
        let ok = r.rich_text(&s.text, s.text_at.clone(), &what, Some(glossary), None);
        if s.level == 3 {
            let name = match s.name.as_str() {
                MORE => MORE,
                MATH => MATH,
                _ => {
                    r.error(s.at.clone(), "a `### ` section is `More` or `Math`");
                    continue;
                }
            };
            if parent != Some(first) {
                r.error(
                    s.at.clone(),
                    format!("`### {name}` belongs under `## {first}`"),
                );
                continue;
            }
            if subs.contains(&name) || (name == MORE && subs.contains(&MATH)) {
                r.error(
                    s.at.clone(),
                    format!("`### {name}` is out of order or twice"),
                );
                continue;
            }
            subs.push(name);
            if ok {
                if name == MORE {
                    page.rule.more = Some(s.text);
                } else {
                    page.rule.math = Some(s.text);
                }
            }
            continue;
        }
        let Some(&name) = order.iter().find(|n| **n == s.name) else {
            let message =
                if s.name == wrong_first || (s.name == PARAMS && page.kind == PageKind::Topic) {
                    format!(
                        "a {} page has no `## {}` section",
                        if page.kind == PageKind::Type {
                            "type"
                        } else {
                            "topic"
                        },
                        s.name
                    )
                } else {
                    format!(
                        "unknown section `## {}`; expected {}",
                        s.name,
                        order.join(", ")
                    )
                };
            r.error(s.at.clone(), message);
            parent = None;
            continue;
        };
        let place = order.iter().position(|n| *n == name).unwrap_or(0);
        if seen.contains(&name)
            || seen
                .iter()
                .any(|n| order.iter().position(|o| o == n).unwrap_or(0) > place)
        {
            r.error(
                s.at.clone(),
                format!(
                    "`## {name}` is out of order or twice; the sections go {}",
                    order.join(", ")
                ),
            );
            parent = None;
            continue;
        }
        seen.push(name);
        parent = Some(name);
        if !ok {
            continue;
        }
        match name {
            RULE | IDEA => page.rule.plain = s.text,
            PARAMS => page.params = Some(s.text),
            HISTORY => page.history = s.text,
            _ => page.world = s.text,
        }
    }
    for name in order {
        if !seen.contains(name) {
            r.error(0..0, format!("the page has no `## {name}` section"));
        }
    }
}
