// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading the learning content: TOML walked with its spans, so every
//! error says where it is (as for demo files).

use std::ops::Range;

use ff_core::explain::{is_fact, Value};
use toml::de::{DeTable, DeValue};
use toml::Spanned;

use super::{Condition, Expect, ExplainBlock, Glossary, GlossaryEntry, LearnError, Link, ALWAYS};
use crate::demo::{line_column, parse_text, Piece};

pub(super) type Val<'i> = Spanned<DeValue<'i>>;

/// A TOML key or string as `&str`.
pub(super) fn st(s: &str) -> &str {
    s
}

pub(super) struct Reader<'s> {
    pub(super) text: &'s str,
    pub(super) file: Option<String>,
    pub(super) errors: Vec<LearnError>,
    /// Where in `text` the spans count from: a TOML header read on its own
    /// (a guide page's) starts part way into the file.
    pub(super) base: usize,
}

impl<'s> Reader<'s> {
    pub(super) fn new(file: Option<&str>, text: &'s str) -> Self {
        Self {
            text,
            file: file.map(str::to_string),
            errors: Vec::new(),
            base: 0,
        }
    }

    pub(super) fn error(&mut self, span: Range<usize>, message: impl Into<String>) {
        let (line, column) = if span.start == 0 && span.end == 0 && self.base == 0 {
            (0, 0)
        } else {
            line_column(self.text, self.base + span.start)
        };
        self.errors.push(LearnError {
            file: self.file.clone(),
            line,
            column,
            message: message.into(),
        });
    }

    pub(super) fn string(&mut self, v: &Val<'_>, what: &str) -> Option<String> {
        match v.get_ref() {
            DeValue::String(s) if !s.trim().is_empty() => Some(s.to_string()),
            DeValue::String(_) => {
                self.error(v.span(), format!("`{what}` is empty"));
                None
            }
            other => {
                self.error(
                    v.span(),
                    format!("`{what}` must be a string, not {}", other.type_str()),
                );
                None
            }
        }
    }

    pub(super) fn integer(&mut self, v: &Val<'_>, what: &str) -> Option<i64> {
        match v.get_ref() {
            DeValue::Integer(i) => {
                let n = i64::from_str_radix(i.as_str(), i.radix()).ok();
                if n.is_none() {
                    self.error(v.span(), format!("`{what}` is too large"));
                }
                n
            }
            other => {
                self.error(
                    v.span(),
                    format!("`{what}` must be a whole number, not {}", other.type_str()),
                );
                None
            }
        }
    }

    pub(super) fn number(&mut self, v: &Val<'_>, what: &str) -> Option<f64> {
        let n = match v.get_ref() {
            DeValue::Integer(i) => i64::from_str_radix(i.as_str(), i.radix())
                .ok()
                .map(|n| n as f64),
            DeValue::Float(f) => f.as_str().replace('_', "").parse::<f64>().ok(),
            _ => None,
        };
        match n {
            Some(n) if n.is_finite() => Some(n),
            _ => {
                self.error(v.span(), format!("`{what}` must be a finite number"));
                None
            }
        }
    }

    /// A value a fact is compared with.
    pub(super) fn value(&mut self, v: &Val<'_>, what: &str) -> Option<Value> {
        Some(match v.get_ref() {
            DeValue::String(s) => Value::Text(s.to_string()),
            DeValue::Boolean(b) => Value::Bool(*b),
            DeValue::Integer(_) => Value::Int(self.integer(v, what)?),
            DeValue::Float(_) => Value::Num(self.number(v, what)?),
            other => {
                self.error(
                    v.span(),
                    format!(
                        "`{what}` must be a word, number, true or false, a list of them, \
                         \"any\", or {{ min, max }}, not {}",
                        other.type_str()
                    ),
                );
                return None;
            }
        })
    }

    pub(super) fn table<'t, 'i>(&mut self, v: &'t Val<'i>, what: &str) -> Option<&'t DeTable<'i>> {
        match v.get_ref() {
            DeValue::Table(t) => Some(t),
            other => {
                self.error(
                    v.span(),
                    format!("`{what}` must be a table, not {}", other.type_str()),
                );
                None
            }
        }
    }

    pub(super) fn array<'t, 'i>(&mut self, v: &'t Val<'i>, what: &str) -> Option<&'t [Val<'i>]> {
        match v.get_ref() {
            DeValue::Array(a) => Some(a),
            other => {
                self.error(
                    v.span(),
                    format!("`{what}` must be a list, not {}", other.type_str()),
                );
                None
            }
        }
    }

    /// Learning text: demo markup, glossary terms that exist, and fact
    /// placeholders from `facts` only (`None`: no placeholders at all).
    pub(super) fn rich(
        &mut self,
        v: &Val<'_>,
        what: &str,
        glossary: Option<&Glossary>,
        facts: Option<&[String]>,
    ) -> Option<String> {
        let s = self.string(v, what)?;
        self.rich_text(&s, v.span(), what, glossary, facts)
            .then_some(s)
    }

    /// Checks learning text `s` (see [`Self::rich`]), reporting problems at
    /// `span`; true if it is good.
    pub(super) fn rich_text(
        &mut self,
        s: &str,
        span: Range<usize>,
        what: &str,
        glossary: Option<&Glossary>,
        facts: Option<&[String]>,
    ) -> bool {
        // Fact placeholders first: the demo text reader does not know them.
        let mut stripped = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(open) = rest.find('{') {
            stripped.push_str(&rest[..open]);
            let after = &rest[open..];
            if let Some(r) = after.strip_prefix("{{") {
                stripped.push_str("{{");
                rest = r;
                continue;
            }
            let Some(close) = after.find('}') else {
                stripped.push_str(after);
                rest = "";
                break;
            };
            let token = &after[1..close];
            if is_fact(token) {
                let allowed =
                    facts.is_some_and(|f| f.iter().any(|n| n == token) || ALWAYS.contains(&token));
                if !allowed {
                    self.error(
                        span,
                        format!(
                            "`{what}`: `{{{token}}}` is a fact this block's `when` does not ask for"
                        ),
                    );
                    return false;
                }
                stripped.push('x');
            } else {
                stripped.push_str(&after[..=close]);
            }
            rest = &after[close + 1..];
        }
        stripped.push_str(rest);
        let pieces = match parse_text(&stripped) {
            Ok(p) => p,
            Err((_, message)) => {
                self.error(span, format!("`{what}`: {message}"));
                return false;
            }
        };
        let mut ok = true;
        if let Some(glossary) = glossary {
            for p in &pieces {
                if let Piece::Term { term, .. } = p {
                    if glossary.find(term).is_none() {
                        self.error(
                            span.clone(),
                            format!("`{what}`: `[[{term}]]` is not in the glossary"),
                        );
                        ok = false;
                    }
                }
            }
        }
        ok
    }

    pub(super) fn links(&mut self, v: &Val<'_>) -> Vec<Link> {
        let Some(items) = self.array(v, "links") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in items {
            let Some(t) = self.table(item, "a link") else {
                continue;
            };
            let mut title = None;
            let mut url = None;
            for (k, val) in t.iter() {
                match st(k.get_ref()) {
                    "title" => title = self.string(val, "title"),
                    "url" => {
                        url = self.string(val, "url");
                        if let Some(u) = &url {
                            if let Err(why) = check_url(u) {
                                self.error(val.span(), format!("`url`: {why}"));
                                url = None;
                            }
                        }
                    }
                    other => self.error(
                        k.span(),
                        format!("unknown field `{other}` in a link; expected title, url"),
                    ),
                }
            }
            match (title, url) {
                (Some(title), Some(url)) => out.push(Link { title, url }),
                _ => self.error(item.span(), "a link needs a `title` and a `url`"),
            }
        }
        out
    }

    pub(super) fn root<'i>(&mut self, text: &'i str, what: &str) -> Option<Spanned<DeTable<'i>>> {
        match DeTable::parse(text) {
            Ok(t) => Some(t),
            Err(e) => {
                self.error(
                    e.span().unwrap_or(0..0),
                    format!("{what} is not valid TOML: {}", e.message().trim()),
                );
                None
            }
        }
    }
}

/// Why `url` is not a link the app may show, if it is not.
pub fn check_url(url: &str) -> Result<(), String> {
    let Some(rest) = url.strip_prefix("https://") else {
        return Err("links must start with https://".into());
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || !host.contains('.') || host.contains('@') || host.contains(':') {
        return Err(format!("`{url}` has no plain host name"));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("links may not contain spaces".into());
    }
    Ok(())
}

/// Reads Explain blocks; terms are checked against `glossary`. Gives the
/// blocks that could be read and every problem found.
pub fn parse_explain(
    file: Option<&str>,
    text: &str,
    glossary: &Glossary,
) -> (Vec<ExplainBlock>, Vec<LearnError>) {
    let mut r = Reader::new(file, text);
    let mut blocks = Vec::new();
    let Some(root) = r.root(text, "the file") else {
        return (blocks, r.errors);
    };
    for (k, v) in root.get_ref().iter() {
        if st(k.get_ref()) != "explain" {
            r.error(
                k.span(),
                format!(
                    "unknown table `{}`; the file holds [[explain]] blocks",
                    k.get_ref()
                ),
            );
            continue;
        }
        let Some(items) = r.array(v, "explain") else {
            continue;
        };
        for item in items {
            if let Some(t) = r.table(item, "explain") {
                if let Some(b) = read_block(&mut r, t, item.span(), glossary) {
                    if blocks.iter().any(|o: &ExplainBlock| o.id == b.id) {
                        r.error(item.span(), format!("two blocks are called `{}`", b.id));
                    }
                    blocks.push(b);
                }
            }
        }
    }
    (blocks, r.errors)
}

fn read_block(
    r: &mut Reader<'_>,
    t: &DeTable<'_>,
    span: Range<usize>,
    glossary: &Glossary,
) -> Option<ExplainBlock> {
    let mut b = ExplainBlock::default();
    // `when` first: it says which placeholders the texts may use.
    if let Some(v) = t.get("when") {
        if let Some(w) = r.table(v, "when") {
            for (k, val) in w.iter() {
                let fact = k.get_ref().to_string();
                if !is_fact(&fact) {
                    r.error(k.span(), format!("`when`: no fact called `{fact}`"));
                    continue;
                }
                let expect = match val.get_ref() {
                    DeValue::String(s) if st(s) == "any" => Some(Expect::Known),
                    DeValue::String(s) if st(s) == "none" => Some(Expect::Absent),
                    DeValue::Array(items) => {
                        let vals: Vec<Value> =
                            items.iter().filter_map(|i| r.value(i, &fact)).collect();
                        (!vals.is_empty()).then_some(Expect::OneOf(vals))
                    }
                    DeValue::Table(range) => {
                        let mut lo = None;
                        let mut hi = None;
                        for (rk, rv) in range.iter() {
                            match st(rk.get_ref()) {
                                "min" => lo = r.number(rv, "min"),
                                "max" => hi = r.number(rv, "max"),
                                other => r.error(
                                    rk.span(),
                                    format!(
                                        "unknown field `{other}` in a range; expected min, max"
                                    ),
                                ),
                            }
                        }
                        Some(Expect::Between(lo, hi))
                    }
                    _ => r.value(val, &fact).map(Expect::Is),
                };
                if let Some(expect) = expect {
                    b.when.push(Condition { fact, expect });
                }
            }
        }
    } else {
        r.error(
            span.clone(),
            "a block needs a `when` table (use `when = {}` for every view)",
        );
    }
    // A fact the block requires to be missing cannot be shown.
    let facts: Vec<String> = b
        .when
        .iter()
        .filter(|c| c.expect != Expect::Absent)
        .map(|c| c.fact.clone())
        .collect();
    let mut plain = None;
    for (k, v) in t.iter() {
        let key = st(k.get_ref());
        match key {
            "when" => {}
            "id" => b.id = r.string(v, "id").unwrap_or_default(),
            "priority" => b.priority = r.integer(v, "priority").unwrap_or(0),
            "certainty" => match v.get_ref() {
                DeValue::String(s) if st(s) == "likely" => b.likely = true,
                DeValue::String(s) if st(s) == "decided" => b.likely = false,
                _ => r.error(v.span(), "`certainty` must be \"decided\" or \"likely\""),
            },
            "plain" => plain = r.rich(v, "plain", Some(glossary), Some(&facts)),
            "more" => b.more = r.rich(v, "more", Some(glossary), Some(&facts)),
            "math" => b.math = r.rich(v, "math", Some(glossary), Some(&facts)),
            "links" => b.links = r.links(v),
            other => r.error(
                k.span(),
                format!(
                    "unknown field `{other}` in a block; expected id, priority, when, certainty, \
                     plain, more, math, links"
                ),
            ),
        }
    }
    if b.id.is_empty() {
        r.error(span.clone(), "a block needs an `id`");
    }
    let Some(plain) = plain else {
        r.error(span, "a block needs `plain` text");
        return None;
    };
    b.plain = plain;
    Some(b)
}

/// Reads the glossary. Gives the entries that could be read and every
/// problem found (including terms used in definitions that are missing).
pub fn parse_glossary(file: Option<&str>, text: &str) -> (Vec<GlossaryEntry>, Vec<LearnError>) {
    let mut r = Reader::new(file, text);
    let mut entries = Vec::new();
    // Definitions link other terms; they are checked once all are read.
    let mut texts: Vec<(Range<usize>, String)> = Vec::new();
    let Some(root) = r.root(text, "the file") else {
        return (entries, r.errors);
    };
    for (k, v) in root.get_ref().iter() {
        if st(k.get_ref()) != "term" {
            r.error(
                k.span(),
                format!(
                    "unknown table `{}`; the file holds [[term]] entries",
                    k.get_ref()
                ),
            );
            continue;
        }
        let Some(items) = r.array(v, "term") else {
            continue;
        };
        for item in items {
            let Some(t) = r.table(item, "term") else {
                continue;
            };
            let mut e = GlossaryEntry::default();
            for (fk, fv) in t.iter() {
                match st(fk.get_ref()) {
                    "name" => e.name = r.string(fv, "name").unwrap_or_default(),
                    "aliases" => {
                        if let Some(list) = r.array(fv, "aliases") {
                            e.aliases =
                                list.iter().filter_map(|a| r.string(a, "aliases")).collect();
                        }
                    }
                    "short" => {
                        e.short = r.rich(fv, "short", None, None).unwrap_or_default();
                        texts.push((fv.span(), e.short.clone()));
                    }
                    "long" => {
                        e.long = r.rich(fv, "long", None, None).unwrap_or_default();
                        texts.push((fv.span(), e.long.clone()));
                    }
                    "links" => e.links = r.links(fv),
                    other => r.error(
                        fk.span(),
                        format!(
                            "unknown field `{other}` in a term; expected name, aliases, short, \
                             long, links"
                        ),
                    ),
                }
            }
            if e.name.is_empty() || e.short.is_empty() || e.long.is_empty() {
                r.error(item.span(), "a term needs a `name`, `short` and `long`");
                continue;
            }
            let g = Glossary {
                entries: entries.clone(),
            };
            for n in std::iter::once(&e.name).chain(&e.aliases) {
                if g.find(n).is_some() {
                    r.error(item.span(), format!("`{n}` is in the glossary twice"));
                }
            }
            entries.push(e);
        }
    }
    let g = Glossary {
        entries: entries.clone(),
    };
    for (span, text) in texts {
        if let Ok(pieces) = parse_text(&text) {
            for p in pieces {
                if let Piece::Term { term, .. } = p {
                    if g.find(&term).is_none() {
                        r.error(span.clone(), format!("`[[{term}]]` is not in the glossary"));
                    }
                }
            }
        }
    }
    (entries, r.errors)
}
