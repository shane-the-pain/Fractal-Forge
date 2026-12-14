// SPDX-License-Identifier: GPL-3.0-or-later

//! Learning content: the Explain panel's text blocks, the glossary and the
//! Field guide.
//!
//! The first two are TOML files compiled into the app (`learn/explain.toml`,
//! `learn/glossary.toml` in this crate), read and checked like demo files:
//! an unknown field, fact, glossary term or placeholder is an error with its
//! line and column. The Field guide's pages are Markdown files with a TOML
//! header (`learn/guide/*.md`), checked the same way (see [`guide`]).
//!
//! **Explain blocks.** Each block has a `when` table of conditions on the
//! facts that [`ff_core::explain`] computes for the view, and text at up to
//! three depths (`plain`, then `more` and `math`, each adding to the one
//! before). Text is demo text (see [`crate::demo::parse_text`]) plus fact
//! placeholders such as `{c_period}`. A placeholder may only name a fact
//! that the block's `when` requires (or one that is always known), so a
//! block can never show a value it did not check for. A block matches only
//! *decided* facts, unless it says `certainty = "likely"`, in which case
//! it is for views where at least one of its facts is only likely: that is
//! how "appears to be" text stays apart from "is" text.
//!
//! **Glossary.** One entry per term, with a short definition for hovering
//! and a longer one for clicking. Any learning or demo text links a term
//! with `[[term]]` or `[[term|other words]]`.
//!
//! **Links.** Blocks and glossary entries may list outside references
//! (`links = [{ title = "...", url = "https://..." }]`), shown as "Read
//! more" links that open in the browser. Only `https` links to sources
//! listed in `docs/learn-sources.md` are allowed (a test checks).

pub mod guide;
mod read;
#[cfg(test)]
mod tests;

use std::sync::OnceLock;

use ff_core::explain::{Certainty, Facts, Value};

pub use crate::demo::DemoError as LearnError;
pub use guide::{parse_page, Guide, GuidePage, GuideTry, Layers, PageKind};
pub use read::{parse_explain, parse_glossary};

/// The bundled Explain blocks.
pub const EXPLAIN_TOML: &str = include_str!("../../learn/explain.toml");

/// The bundled glossary.
pub const GLOSSARY_TOML: &str = include_str!("../../learn/glossary.toml");

/// Facts every view has, which any block may show without asking for them.
pub const ALWAYS: &[&str] = &["type", "type_title", "form"];

/// A link to an outside reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// What the link says ("Mandelbrot set, Wikipedia").
    pub title: String,
    /// Where it goes: an `https` URL.
    pub url: String,
}

/// What a condition asks of a fact.
#[derive(Clone, Debug, PartialEq)]
pub enum Expect {
    /// The fact has this value.
    Is(Value),
    /// The fact has any of these values.
    OneOf(Vec<Value>),
    /// The fact is known, whatever its value (`"any"`).
    Known,
    /// The fact is not known (`"none"`): for text about views the engine
    /// says nothing about, such as types that are not `z^d + c`.
    Absent,
    /// The fact is a number in this range (either end may be open).
    Between(Option<f64>, Option<f64>),
}

/// One condition of a block's `when`.
#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    /// The fact.
    pub fact: String,
    /// What it must be.
    pub expect: Expect,
}

impl Condition {
    /// Whether `facts` meet this condition, and how sure that is.
    pub fn check(&self, facts: &Facts) -> Option<Certainty> {
        if self.expect == Expect::Absent {
            return facts
                .get(&self.fact)
                .is_none()
                .then_some(Certainty::Decided);
        }
        let fact = facts.get(&self.fact)?;
        let ok = match (&self.expect, &fact.value) {
            (Expect::Known, _) => true,
            (Expect::Absent, _) => false,
            (Expect::Is(want), have) => same(want, have),
            (Expect::OneOf(wants), have) => wants.iter().any(|w| same(w, have)),
            (Expect::Between(lo, hi), have) => {
                let x = match have {
                    Value::Int(n) => *n as f64,
                    Value::Num(x) => *x,
                    _ => return None,
                };
                lo.is_none_or(|lo| x >= lo) && hi.is_none_or(|hi| x <= hi)
            }
        };
        ok.then_some(fact.certainty)
    }
}

fn same(want: &Value, have: &Value) -> bool {
    match (want, have) {
        (Value::Int(a), Value::Num(b)) | (Value::Num(b), Value::Int(a)) => (*a as f64) == *b,
        (Value::Text(a), Value::Text(b)) => a.eq_ignore_ascii_case(b),
        _ => want == have,
    }
}

/// One block of Explain text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExplainBlock {
    /// A name for tests, reviews and the sources list.
    pub id: String,
    /// Higher shows first.
    pub priority: i64,
    /// The conditions, all of which must hold.
    pub when: Vec<Condition>,
    /// For views where some of the facts are only likely.
    pub likely: bool,
    /// Plain words (always shown).
    pub plain: String,
    /// Added at the More depth.
    pub more: Option<String>,
    /// Added at the Math depth.
    pub math: Option<String>,
    /// Outside references.
    pub links: Vec<Link>,
}

/// How much an explanation says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Depth {
    /// A museum label.
    #[default]
    Plain,
    /// A good popular-science book.
    More,
    /// Lecture notes.
    Math,
}

impl Depth {
    /// Every depth, shallow first.
    pub const ALL: [Depth; 3] = [Depth::Plain, Depth::More, Depth::Math];

    /// Its name on the panel.
    pub fn label(self) -> &'static str {
        match self {
            Depth::Plain => "Plain",
            Depth::More => "More",
            Depth::Math => "Math",
        }
    }
}

impl ExplainBlock {
    /// Whether the block is for these facts.
    pub fn matches(&self, facts: &Facts) -> bool {
        let mut any_likely = false;
        for c in &self.when {
            match c.check(facts) {
                None => return false,
                Some(Certainty::Likely) if !self.likely => return false,
                Some(Certainty::Likely) => any_likely = true,
                Some(Certainty::Decided) => {}
            }
        }
        !self.likely || any_likely
    }

    /// Its texts at `depth`, deepest last.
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

    /// Every text it has, with its field name.
    pub fn all_texts(&self) -> Vec<(&'static str, &str)> {
        let mut out = vec![("plain", self.plain.as_str())];
        out.extend(self.more.as_deref().map(|t| ("more", t)));
        out.extend(self.math.as_deref().map(|t| ("math", t)));
        out
    }
}

/// The blocks for `facts`, highest priority first, at most `max`.
pub fn select<'b>(blocks: &'b [ExplainBlock], facts: &Facts, max: usize) -> Vec<&'b ExplainBlock> {
    let mut out: Vec<&ExplainBlock> = blocks.iter().filter(|b| b.matches(facts)).collect();
    out.sort_by_key(|b| std::cmp::Reverse(b.priority));
    out.truncate(max);
    out
}

/// `text` with each `{fact}` placeholder replaced by the fact's value (other
/// braces, such as `{key:Undo}` and `{mag}`, are left for the demo text
/// renderer). A fact that is missing shows as "?".
pub fn fill(text: &str, facts: &Facts) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open..];
        if let Some(r) = after.strip_prefix("{{") {
            out.push_str("{{");
            rest = r;
            continue;
        }
        let Some(close) = after.find('}') else {
            out.push_str(after);
            return out;
        };
        let token = &after[1..close];
        if ff_core::explain::is_fact(token) {
            let value = facts.text(token).unwrap_or_else(|| "?".into());
            out.push_str(&value.replace('{', "{{").replace('}', "}}"));
        } else {
            out.push_str(&after[..=close]);
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

/// One glossary entry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlossaryEntry {
    /// The term ("Julia set").
    pub name: String,
    /// Other ways text writes it ("Julia sets").
    pub aliases: Vec<String>,
    /// One sentence, shown on hover.
    pub short: String,
    /// A paragraph or two, shown on click.
    pub long: String,
    /// Outside references.
    pub links: Vec<Link>,
}

/// The glossary.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Glossary {
    /// Its entries, in file order.
    pub entries: Vec<GlossaryEntry>,
}

impl Glossary {
    /// The entry for `term`, by name or alias, ignoring case.
    pub fn find(&self, term: &str) -> Option<&GlossaryEntry> {
        let term = term.trim();
        self.entries.iter().find(|e| {
            e.name.eq_ignore_ascii_case(term)
                || e.aliases.iter().any(|a| a.eq_ignore_ascii_case(term))
        })
    }

    /// Entries sorted by name, for the glossary window.
    pub fn sorted(&self) -> Vec<&GlossaryEntry> {
        let mut out: Vec<&GlossaryEntry> = self.entries.iter().collect();
        out.sort_by_key(|e| e.name.to_lowercase());
        out
    }
}

/// The bundled learning content.
#[derive(Clone, Debug, Default)]
pub struct Content {
    /// Explain blocks.
    pub blocks: Vec<ExplainBlock>,
    /// The glossary.
    pub glossary: Glossary,
    /// The Field guide.
    pub guide: Guide,
    /// Problems found reading them (none for a good build; a test checks).
    pub errors: Vec<LearnError>,
}

/// Whether `name` is a fractal type a Field guide page can cover: a
/// built-in type, an attractor, or one of [`guide::OTHER_TYPES`].
pub fn is_type_name(name: &str) -> bool {
    ff_formula::builtins::find(name).is_some()
        || ff_core::attractor::find(name).is_some()
        || guide::OTHER_TYPES
            .iter()
            .any(|t| t.eq_ignore_ascii_case(name))
}

/// The bundled content, read once.
pub fn bundled() -> &'static Content {
    static CONTENT: OnceLock<Content> = OnceLock::new();
    CONTENT.get_or_init(|| {
        let (glossary, mut errors) = parse_glossary(Some("glossary.toml"), GLOSSARY_TOML);
        let glossary = Glossary { entries: glossary };
        let (blocks, e) = parse_explain(Some("explain.toml"), EXPLAIN_TOML, &glossary);
        errors.extend(e);
        let (guide, e) = Guide::parse(
            guide::GUIDE_PAGES,
            Some("guide.par"),
            guide::GUIDE_PAR,
            &glossary,
            &is_type_name,
        );
        errors.extend(e);
        Content {
            blocks,
            glossary,
            guide,
            errors,
        }
    })
}

/// The bundled glossary.
pub fn glossary() -> &'static Glossary {
    &bundled().glossary
}

/// The bundled Field guide.
pub fn field_guide() -> &'static Guide {
    &bundled().guide
}

/// Every link in the bundled content, for checks.
pub fn all_links() -> Vec<&'static Link> {
    let c = bundled();
    c.blocks
        .iter()
        .flat_map(|b| &b.links)
        .chain(c.glossary.entries.iter().flat_map(|e| &e.links))
        .chain(c.guide.pages.iter().flat_map(|p| &p.links))
        .collect()
}
