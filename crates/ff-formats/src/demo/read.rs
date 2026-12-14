// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading `.ffdemo` files: TOML walked with its spans, so every error can
//! say where it is.

use std::ops::Range;

use ff_core::ir::Func;
use toml::de::{DeTable, DeValue};
use toml::Spanned;

use super::text::{parse_text, Piece};
use super::*;

type Val<'i> = Spanned<DeValue<'i>>;

struct Reader<'s> {
    text: &'s str,
    file: Option<String>,
    errors: Vec<DemoError>,
    warnings: Vec<DemoError>,
    /// The file is for a newer format: unknown fields warn.
    newer: bool,
}

/// A table being read: remembers which keys were used, so the others can
/// be reported.
struct Fields<'t, 'i> {
    table: &'t DeTable<'i>,
    used: Vec<&'static str>,
    what: String,
}

impl<'t, 'i> Fields<'t, 'i> {
    fn new(table: &'t DeTable<'i>, what: impl Into<String>) -> Self {
        Self {
            table,
            used: Vec::new(),
            what: what.into(),
        }
    }

    fn get(&mut self, key: &'static str) -> Option<&'t Val<'i>> {
        self.used.push(key);
        self.table.get(key)
    }

    /// Reports keys nobody asked for.
    fn finish(self, r: &mut Reader<'_>) {
        for (k, _) in self.table.iter() {
            let name: &str = k.get_ref();
            if !self.used.contains(&name) {
                let mut known = self.used.clone();
                known.sort_unstable();
                known.dedup();
                r.unknown(
                    k.span(),
                    format!(
                        "unknown field `{name}` in {}; expected one of: {}",
                        self.what,
                        known.join(", ")
                    ),
                );
            }
        }
    }
}

impl Reader<'_> {
    fn located(&self, span: &Range<usize>, message: String) -> DemoError {
        let (line, column) = line_column(self.text, span.start);
        DemoError {
            file: self.file.clone(),
            line,
            column,
            message,
        }
    }

    fn error(&mut self, span: Range<usize>, message: impl Into<String>) {
        let e = self.located(&span, message.into());
        self.errors.push(e);
    }

    /// Something this version does not know: an error, or a warning in a
    /// file written for a newer format.
    fn unknown(&mut self, span: Range<usize>, message: impl Into<String>) {
        let e = self.located(&span, message.into());
        if self.newer {
            self.warnings.push(e);
        } else {
            self.errors.push(e);
        }
    }

    fn string(&mut self, v: &Val<'_>, what: &str) -> Option<String> {
        match v.get_ref() {
            DeValue::String(s) => Some(s.to_string()),
            other => {
                self.error(
                    v.span(),
                    format!("`{what}` must be a string, not {}", other.type_str()),
                );
                None
            }
        }
    }

    fn named(&mut self, v: &Val<'_>, what: &str) -> Option<Named> {
        let name = self.string(v, what)?;
        if name.trim().is_empty() {
            self.error(v.span(), format!("`{what}` is empty"));
            return None;
        }
        Some(Named {
            name,
            span: v.span(),
        })
    }

    fn number(&mut self, v: &Val<'_>, what: &str) -> Option<f64> {
        let n = match v.get_ref() {
            DeValue::Integer(i) => i64::from_str_radix(i.as_str(), i.radix())
                .ok()
                .map(|n| n as f64),
            DeValue::Float(f) => f.as_str().replace('_', "").parse::<f64>().ok(),
            other => {
                self.error(
                    v.span(),
                    format!("`{what}` must be a number, not {}", other.type_str()),
                );
                return None;
            }
        };
        match n {
            Some(n) if n.is_finite() => Some(n),
            _ => {
                self.error(v.span(), format!("`{what}` must be a finite number"));
                None
            }
        }
    }

    /// A number in `range`.
    fn number_in(&mut self, v: &Val<'_>, what: &str, range: Range<f64>) -> Option<f64> {
        let n = self.number(v, what)?;
        if n < range.start || n > range.end {
            self.error(
                v.span(),
                format!(
                    "`{what}` must be from {} to {}, not {n}",
                    range.start, range.end
                ),
            );
            return None;
        }
        Some(n)
    }

    /// A number kept as an `f32`: it must not round to infinity.
    fn number_f32(&mut self, v: &Val<'_>, what: &str) -> Option<f32> {
        let n = self.number(v, what)? as f32;
        if !n.is_finite() {
            self.error(v.span(), format!("`{what}` is too large"));
            return None;
        }
        Some(n)
    }

    /// A number more than 0 kept as an `f32`: it must not round to 0.
    fn positive_f32(&mut self, v: &Val<'_>, what: &str) -> Option<f32> {
        let wide = self.positive(v, what)?;
        let n = self.number_f32(v, what)?;
        if n <= 0.0 {
            self.error(v.span(), format!("`{what}` is too small, not {wide}"));
            return None;
        }
        Some(n)
    }

    fn positive(&mut self, v: &Val<'_>, what: &str) -> Option<f64> {
        let n = self.number(v, what)?;
        if n <= 0.0 {
            self.error(v.span(), format!("`{what}` must be more than 0"));
            return None;
        }
        Some(n)
    }

    fn integer(&mut self, v: &Val<'_>, what: &str) -> Option<i64> {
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

    fn boolean(&mut self, v: &Val<'_>, what: &str) -> Option<bool> {
        match v.get_ref() {
            DeValue::Boolean(b) => Some(*b),
            other => {
                self.error(
                    v.span(),
                    format!("`{what}` must be true or false, not {}", other.type_str()),
                );
                None
            }
        }
    }

    fn numbers<const N: usize>(&mut self, v: &Val<'_>, what: &str) -> Option<[f64; N]> {
        let DeValue::Array(items) = v.get_ref() else {
            self.error(v.span(), format!("`{what}` must be a list of {N} numbers"));
            return None;
        };
        if items.len() != N {
            self.error(
                v.span(),
                format!("`{what}` must have {N} numbers, not {}", items.len()),
            );
            return None;
        }
        let mut out = [0.0; N];
        for (o, item) in out.iter_mut().zip(items.iter()) {
            *o = self.number(item, what)?;
        }
        Some(out)
    }

    fn table<'t, 'i>(&mut self, v: &'t Val<'i>, what: &str) -> Option<&'t DeTable<'i>> {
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

    fn array<'t, 'i>(&mut self, v: &'t Val<'i>, what: &str) -> Option<&'t [Val<'i>]> {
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

    /// A string or a list of strings.
    fn names(&mut self, v: &Val<'_>, what: &str) -> Vec<Named> {
        match v.get_ref() {
            DeValue::String(_) => self.named(v, what).into_iter().collect(),
            DeValue::Array(items) => items.iter().filter_map(|i| self.named(i, what)).collect(),
            other => {
                self.error(
                    v.span(),
                    format!(
                        "`{what}` must be a string or a list of strings, not {}",
                        other.type_str()
                    ),
                );
                Vec::new()
            }
        }
    }

    /// Demo text: markup and braces are checked here.
    fn rich(&mut self, v: &Val<'_>, what: &str) -> Option<String> {
        let s = self.string(v, what)?;
        match parse_text(&s) {
            Err((_, message)) => {
                self.error(v.span(), format!("`{what}`: {message}"));
                return None;
            }
            Ok(pieces) => {
                for p in pieces {
                    if let Piece::Term { term, .. } = p {
                        if crate::learn::glossary().find(&term).is_none() {
                            self.error(
                                v.span(),
                                format!("`{what}`: `[[{term}]]` is not in the glossary"),
                            );
                            return None;
                        }
                    }
                }
            }
        }
        Some(s)
    }

    fn one_of(&mut self, v: &Val<'_>, what: &str, names: &[&str]) -> Option<String> {
        let s = self.string(v, what)?;
        if names.contains(&s.as_str()) {
            Some(s)
        } else {
            self.unknown(
                v.span(),
                format!(
                    "unknown {what} `{s}`; expected one of: {}",
                    names.join(", ")
                ),
            );
            None
        }
    }
}

/// Reads a whole file.
pub(super) fn read(file: Option<&str>, text: &str) -> Parsed {
    let mut r = Reader {
        text,
        file: file.map(str::to_string),
        errors: Vec::new(),
        warnings: Vec::new(),
        newer: false,
    };
    let root = match DeTable::parse(text) {
        Ok(t) => t,
        Err(e) => {
            r.error(
                e.span().unwrap_or(0..0),
                format!("not valid TOML: {}", e.message().trim()),
            );
            return finish(r, None);
        }
    };
    let mut root_fields = Fields::new(root.get_ref(), "the file");
    let Some(header) = root_fields.get("demo") else {
        r.error(0..0, "a demo starts with a [demo] table");
        return finish(r, None);
    };
    let Some(header_table) = r.table(header, "demo") else {
        return finish(r, None);
    };
    let mut demo = Demo::default();
    let mut h = Fields::new(header_table, "[demo]");
    demo.format = match h.get("format") {
        Some(v) => r
            .integer(v, "format")
            .filter(|n| *n >= 1)
            .map_or(FORMAT, |n| n.min(i64::from(u32::MAX)) as u32),
        None => FORMAT,
    };
    r.newer = demo.format > FORMAT;
    if r.newer {
        let span = h.get("format").map_or(0..0, |v| v.span());
        let w = r.located(
            &span,
            format!(
                "written for demo format {}; this version reads format {FORMAT}, so newer fields are skipped",
                demo.format
            ),
        );
        r.warnings.push(w);
    }
    match h.get("id").and_then(|v| r.named(v, "id")) {
        Some(id) => {
            if id
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                demo.id = id.name;
            } else {
                r.error(id.span, "`id` may hold only letters, digits, `-` and `_`");
            }
        }
        None => r.error(header.span(), "[demo] needs an `id`"),
    }
    match h.get("title").and_then(|v| r.string(v, "title")) {
        Some(t) if !t.trim().is_empty() => demo.title = t,
        _ => r.error(header.span(), "[demo] needs a `title`"),
    }
    match h.get("kind") {
        Some(v) => {
            if let Some(k) = r.one_of(v, "kind", &["tour", "showcase"]) {
                demo.kind = if k == "tour" {
                    DemoKind::Tour
                } else {
                    DemoKind::Showcase
                };
            }
        }
        None => r.error(
            header.span(),
            "[demo] needs a `kind`: \"tour\" or \"showcase\"",
        ),
    }
    if let Some(v) = h.get("summary") {
        demo.summary = r.string(v, "summary").unwrap_or_default();
    }
    if let Some(v) = h.get("seed") {
        demo.seed = r.integer(v, "seed").map_or(0, |n| n as u64);
    }
    if let Some(v) = h.get("par") {
        demo.par = r.named(v, "par").map(|n| n.name);
    }
    if let Some(v) = h.get("minutes") {
        demo.minutes = r.positive(v, "minutes");
    }
    if let Some(v) = h.get("warning") {
        demo.warning = r.string(v, "warning");
    }
    h.finish(&mut r);

    if let Some(steps) = root_fields.get("step") {
        if let Some(items) = r.array(steps, "step") {
            for (i, item) in items.iter().enumerate() {
                if let Some(t) = r.table(item, "step") {
                    let step = read_step(&mut r, t, item.span(), i, demo.kind);
                    demo.steps.push(step);
                }
            }
        }
    }
    root_fields.finish(&mut r);
    if demo.steps.is_empty() {
        r.error(0..0, "a demo needs at least one [[step]]");
    }
    finish(r, Some(demo))
}

fn finish(r: Reader<'_>, demo: Option<Demo>) -> Parsed {
    Parsed {
        demo,
        errors: r.errors,
        warnings: r.warnings,
    }
}

fn read_step(
    r: &mut Reader<'_>,
    t: &DeTable<'_>,
    span: Range<usize>,
    index: usize,
    kind: DemoKind,
) -> Step {
    let mut f = Fields::new(t, format!("step {}", index + 1));
    let mut s = Step {
        span: span.clone(),
        ..Step::default()
    };
    match f.get("name").and_then(|v| r.named(v, "name")) {
        Some(n) => s.name = n.name,
        None => {
            r.error(span.clone(), format!("step {} needs a `name`", index + 1));
            s.name = format!("Step {}", index + 1);
        }
    }
    if let Some(v) = f.get("load") {
        s.load = r.named(v, "load");
    }
    if let Some(v) = f.get("look") {
        s.look = read_look(r, v);
    }
    if let Some(v) = f.get("duration") {
        s.duration = r.positive(v, "duration");
    }
    if let Some(v) = f.get("reveal") {
        s.reveal = r.positive(v, "reveal");
    }
    if let Some(v) = f.get("until") {
        s.until = read_condition(r, v);
    }
    if let Some(v) = f.get("title") {
        s.title = r.rich(v, "title");
    }
    if let Some(v) = f.get("text") {
        s.text = r.rich(v, "text");
    }
    if let Some(v) = f.get("notes") {
        s.notes = r.rich(v, "notes");
    }
    if let Some(v) = f.get("anchor") {
        s.anchor = r.names(v, "anchor");
        for a in s.anchor.clone() {
            if let Err(e) = check_anchor(&a.name) {
                r.unknown(a.span, e);
            }
        }
    }
    if let Some(v) = f.get("mark") {
        if let Some(t) = r.table(v, "mark") {
            let mut m = Fields::new(t, "mark");
            match m.get("at") {
                Some(at) => s.mark = r.numbers::<2>(at, "mark.at"),
                None => r.error(v.span(), "`mark` needs `at = [x, y]`"),
            }
            m.finish(r);
        }
    }
    if let Some(v) = f.get("show_me") {
        if let Some(items) = r.array(v, "show_me") {
            for item in items {
                if let Some(m) = read_show_me(r, item) {
                    s.show_me.push(m);
                }
            }
        }
    }
    if let Some(v) = f.get("buttons") {
        s.buttons = r.names(v, "buttons");
        for b in s.buttons.clone() {
            let ok = b.name == "keep"
                || b.name == "back"
                || b.name.strip_prefix("demo:").is_some_and(|d| !d.is_empty())
                || ACTION_NAMES.contains(&b.name.as_str());
            if !ok {
                r.unknown(
                    b.span,
                    format!(
                        "unknown button `{}`; use a command name, `demo:<id>`, `keep` or `back`",
                        b.name
                    ),
                );
            }
        }
    }
    if let Some(v) = f.get("camera") {
        s.camera = read_camera(r, v);
    }
    if let Some(v) = f.get("animate") {
        if let Some(items) = r.array(v, "animate") {
            for item in items {
                if let Some(track) = read_track(r, item) {
                    s.animate.push(track);
                }
            }
        }
    }
    if let Some(v) = f.get("cycle") {
        s.cycle = read_cycle(r, v);
    }
    if let Some(v) = f.get("caption") {
        s.captions.extend(read_caption(r, v));
    }
    if let Some(v) = f.get("captions") {
        if let Some(items) = r.array(v, "captions") {
            for item in items {
                s.captions.extend(read_caption(r, item));
            }
        }
    }
    if let Some(v) = f.get("readout") {
        for n in r.names(v, "readout") {
            match Readout::from_name(&n.name) {
                Some(x) => s.readout.push(x),
                None => r.unknown(
                    n.span,
                    format!(
                        "unknown readout `{}`; expected one of: {}",
                        n.name,
                        Readout::NAMES.join(", ")
                    ),
                ),
            }
        }
    }
    if let Some(v) = f.get("typewriter") {
        s.typewriter = read_typewriter(r, v);
    }
    if let Some(v) = f.get("split") {
        s.split = read_split(r, v);
    }
    if let Some(v) = f.get("evolver") {
        s.evolver = read_evolver(r, v);
    }
    if let Some(v) = f.get("transition") {
        s.transition = read_transition(r, v);
    }
    if let Some(v) = f.get("ui") {
        s.ui = read_ui(r, v);
    }
    f.finish(r);

    match kind {
        DemoKind::Showcase => {
            if s.duration.is_none() {
                r.error(
                    span.clone(),
                    format!(
                        "step `{}` needs a `duration`: showcase steps are timed",
                        s.name
                    ),
                );
            }
            if s.until.is_some() {
                r.error(
                    span,
                    format!(
                        "step `{}`: showcase steps are timed and cannot wait (`until`)",
                        s.name
                    ),
                );
            }
        }
        DemoKind::Tour => {
            if s.title.is_none() && s.text.is_none() {
                r.error(
                    span,
                    format!("tour step `{}` needs a `title` or `text`", s.name),
                );
            }
        }
    }
    s
}

/// Checks an anchor name such as `action:CyclePlay` or `tab:Palette`.
pub(super) fn check_anchor(name: &str) -> Result<(), String> {
    if name == "canvas" {
        return Ok(());
    }
    let (kind, rest) = name.split_once(':').unwrap_or((name, ""));
    let list: &[&str] = match kind {
        "action" => ACTION_NAMES,
        "tab" => TAB_NAMES,
        "panel" => PANEL_NAMES,
        "status" => STATUS_NAMES,
        "field" => FIELD_NAMES,
        _ => {
            return Err(format!(
                "unknown anchor `{name}`; use canvas, action:<Command>, tab:<Tab>, panel:<Panel>, status:<field> or field:<name>"
            ))
        }
    };
    if list.contains(&rest) {
        Ok(())
    } else {
        Err(format!(
            "unknown anchor `{name}`; {kind}: can be one of {}",
            list.join(", ")
        ))
    }
}

fn read_look(r: &mut Reader<'_>, v: &Val<'_>) -> Option<Look> {
    let t = r.table(v, "look")?;
    let mut f = Fields::new(t, "look");
    let mut look = Look::default();
    if let Some(x) = f.get("mode") {
        look.mode = r.one_of(x, "coloring mode", MODE_KEYS);
    }
    if let Some(x) = f.get("density") {
        look.density = r.positive_f32(x, "density");
    }
    if let Some(x) = f.get("offset") {
        look.offset = r.number_f32(x, "offset");
    }
    if let Some(x) = f.get("inside_color") {
        if let Some(c) = r.numbers::<3>(x, "inside_color") {
            if c.iter().all(|v| (0.0..=1.0).contains(v)) {
                look.inside_color = Some(c.map(|v| v as f32));
            } else {
                r.error(x.span(), "`inside_color` values go from 0 to 1");
            }
        }
    }
    if let Some(x) = f.get("edge_shading") {
        look.edge_shading = r.boolean(x, "edge_shading");
    }
    if let Some(x) = f.get("palette") {
        look.palette = r.one_of(x, "palette", PRESET_NAMES);
    }
    if let Some(x) = f.get("max_iter") {
        look.max_iter = r
            .number_in(x, "max_iter", 2.0..10_000_000.0)
            .map(|n| n as u32);
    }
    if let Some(x) = f.get("auto_max_iter") {
        look.auto_max_iter = r.boolean(x, "auto_max_iter");
    }
    f.finish(r);
    Some(look)
}

fn read_condition(r: &mut Reader<'_>, v: &Val<'_>) -> Option<Condition> {
    if let DeValue::String(s) = v.get_ref() {
        return if s == "next" {
            Some(Condition::Next)
        } else {
            r.unknown(
                v.span(),
                format!("`until` is \"next\" or a table such as {{ event = \"zoomed\", factor = 4.0 }}, not \"{s}\""),
            );
            None
        };
    }
    let t = r.table(v, "until")?;
    let mut f = Fields::new(t, "until");
    let all = f.get("all");
    let any = f.get("any");
    if let Some(list) = all.or(any) {
        let items = r.array(list, if all.is_some() { "all" } else { "any" })?;
        let inner: Vec<Condition> = items.iter().filter_map(|i| read_condition(r, i)).collect();
        f.finish(r);
        return Some(if all.is_some() {
            Condition::All(inner)
        } else {
            Condition::Any(inner)
        });
    }
    let Some(event) = f.get("event") else {
        r.error(v.span(), "`until` needs an `event` (or `all`/`any`)");
        f.finish(r);
        return None;
    };
    let event = r.one_of(event, "event", EVENT_NAMES)?;
    let c = match event.as_str() {
        "next" => Some(Condition::Next),
        "action" => match f.get("name") {
            Some(n) => r.one_of(n, "command", ACTION_NAMES).map(Condition::Action),
            None => {
                r.error(v.span(), "an `action` event needs the command's `name`");
                None
            }
        },
        "zoomed" => {
            let factor = match f.get("factor") {
                Some(x) => r.positive(x, "factor"),
                None => Some(2.0),
            };
            factor.map(Condition::Zoomed)
        }
        "panned" => {
            let fraction = match f.get("fraction") {
                Some(x) => r.positive(x, "fraction"),
                None => Some(0.2),
            };
            fraction.map(Condition::Panned)
        }
        "zoom_box_applied" => Some(Condition::ZoomBoxApplied),
        "julia_toggled" => {
            let to = match f.get("to") {
                Some(x) => Some(r.one_of(x, "form", &["julia", "mandelbrot"])? == "julia"),
                None => None,
            };
            Some(Condition::JuliaToggled(to))
        }
        "type_changed" => Some(Condition::TypeChanged),
        "palette_changed" => Some(Condition::PaletteChanged),
        "cycling" => {
            let on = match f.get("on") {
                Some(x) => r.boolean(x, "on"),
                None => Some(true),
            };
            on.map(Condition::Cycling)
        }
        "param_changed" => match f.get("name") {
            Some(n) => r
                .one_of(n, "parameter", PARAM_NAMES)
                .map(Condition::ParamChanged),
            None => {
                r.error(
                    v.span(),
                    "a `param_changed` event needs the parameter's `name`",
                );
                None
            }
        },
        "history_used" => Some(Condition::HistoryUsed),
        "bookmarked" => Some(Condition::Bookmarked),
        _ => None,
    };
    f.finish(r);
    c
}

fn read_show_me(r: &mut Reader<'_>, v: &Val<'_>) -> Option<ShowMe> {
    let t = r.table(v, "show_me")?;
    let mut f = Fields::new(t, "a show_me action");
    const KINDS: [&str; 9] = [
        "camera",
        "action",
        "zoom_box",
        "set",
        "palette",
        "load",
        "preview_at",
        "highlight",
        "wait",
    ];
    let present: Vec<&str> = KINDS
        .iter()
        .copied()
        .filter(|k| t.contains_key(*k))
        .collect();
    if present.len() != 1 {
        r.error(
            v.span(),
            format!(
                "each show_me item does one thing: one of {}",
                KINDS.join(", ")
            ),
        );
        return None;
    }
    let m = match present[0] {
        "camera" => f
            .get("camera")
            .and_then(|x| read_camera(r, x))
            .map(ShowMe::Camera),
        "action" => {
            let name = f.get("action").and_then(|x| r.named(x, "action"))?;
            if !ACTION_NAMES.contains(&name.name.as_str()) {
                r.unknown(name.span.clone(), format!("no command `{}`", name.name));
                return None;
            }
            let at = match f.get("at") {
                Some(x) => Some(r.numbers::<2>(x, "at")?),
                None => None,
            };
            Some(ShowMe::Action { name, at })
        }
        "zoom_box" => {
            let rect = f
                .get("zoom_box")
                .and_then(|x| r.numbers::<4>(x, "zoom_box"))?;
            let ok = rect.iter().all(|v| (0.0..=1.0).contains(v))
                && rect[0] < rect[2]
                && rect[1] < rect[3];
            if !ok {
                r.error(
                    v.span(),
                    "`zoom_box` is [left, top, right, bottom] in fractions of the canvas (0 to 1)",
                );
                return None;
            }
            let seconds = match f.get("seconds") {
                Some(x) => r.positive(x, "seconds")?,
                None => 1.5,
            };
            Some(ShowMe::ZoomBox { rect, seconds })
        }
        "set" => {
            let x = f.get("set")?;
            let st = r.table(x, "set")?;
            let mut sf = Fields::new(st, "set");
            let target = sf
                .get("target")
                .and_then(|n| r.one_of(n, "parameter", PARAM_NAMES));
            let from = match sf.get("from") {
                Some(n) => r.number(n, "from"),
                None => None,
            };
            let to = sf.get("to").and_then(|n| r.number(n, "to"));
            let seconds = match sf.get("seconds") {
                Some(n) => r.positive(n, "seconds"),
                None => Some(2.0),
            };
            sf.finish(r);
            match (target, to, seconds) {
                (Some(target), Some(to), Some(seconds)) => Some(ShowMe::Set {
                    target,
                    from,
                    to,
                    seconds,
                }),
                _ => {
                    r.error(x.span(), "`set` needs a `target` and a `to` value");
                    None
                }
            }
        }
        "palette" => f
            .get("palette")
            .and_then(|x| r.one_of(x, "palette", PRESET_NAMES))
            .map(ShowMe::Palette),
        "load" => f
            .get("load")
            .and_then(|x| r.named(x, "load"))
            .map(ShowMe::Load),
        "preview_at" => f
            .get("preview_at")
            .and_then(|x| r.numbers::<2>(x, "preview_at"))
            .map(ShowMe::PreviewAt),
        "highlight" => {
            let n = f.get("highlight").and_then(|x| r.named(x, "highlight"))?;
            if let Err(e) = check_anchor(&n.name) {
                r.unknown(n.span.clone(), e);
                return None;
            }
            Some(ShowMe::Highlight(n))
        }
        "wait" => f
            .get("wait")
            .and_then(|x| r.positive(x, "wait"))
            .map(ShowMe::Wait),
        _ => None,
    };
    f.finish(r);
    m
}

fn read_camera(r: &mut Reader<'_>, v: &Val<'_>) -> Option<Camera> {
    let t = r.table(v, "camera")?;
    let mut f = Fields::new(t, "camera");
    let mut c = Camera::default();
    if let Some(x) = f.get("to") {
        c.to = r.named(x, "to");
    }
    if let Some(x) = f.get("zoom") {
        c.zoom = r.positive(x, "zoom");
    }
    if let Some(x) = f.get("at") {
        c.at = r.numbers::<2>(x, "at");
    }
    if let Some(x) = f.get("pan") {
        c.pan = r.numbers::<2>(x, "pan");
    }
    if let Some(x) = f.get("ease") {
        c.ease = r.number_in(x, "ease", 0.0..0.5);
    }
    if let Some(x) = f.get("ladder") {
        c.ladder = r.boolean(x, "ladder").unwrap_or(false);
    }
    if let Some(x) = f.get("seconds") {
        c.seconds = r.positive(x, "seconds");
    }
    f.finish(r);
    if c.to.is_none() && c.zoom.is_none() && c.at.is_none() && c.pan.is_none() {
        r.error(v.span(), "`camera` needs `to`, `zoom`, `at` or `pan`");
        return None;
    }
    if c.to.is_some() && (c.zoom.is_some() || c.pan.is_some()) {
        r.error(
            v.span(),
            "`camera` flies `to` a scene, or zooms and pans; not both",
        );
        return None;
    }
    Some(c)
}

/// What kind of values a target takes.
enum ValueKind {
    Number,
    Pair,
    Palettes,
    Functions,
}

fn value_kind(target: &Target) -> ValueKind {
    match target {
        Target::Param(_) | Target::JuliaC => ValueKind::Pair,
        Target::Density | Target::Offset | Target::DrawnOrder | Target::MaxIter => {
            ValueKind::Number
        }
        Target::Palette => ValueKind::Palettes,
        Target::Function(_) => ValueKind::Functions,
    }
}

fn read_track_value(
    r: &mut Reader<'_>,
    v: &Val<'_>,
    kind: &ValueKind,
    what: &str,
) -> Option<TrackValue> {
    match kind {
        ValueKind::Number => r.number(v, what).map(TrackValue::Number),
        ValueKind::Pair => r.numbers::<2>(v, what).map(TrackValue::Pair),
        ValueKind::Palettes | ValueKind::Functions => {
            let names = r.names(v, what);
            let mut out = Vec::new();
            for n in names {
                let ok = match kind {
                    ValueKind::Palettes => PRESET_NAMES.contains(&n.name.as_str()),
                    _ => Func::FN_CHOICES.iter().any(|f| f.name() == n.name),
                };
                if ok {
                    out.push(n.name);
                } else {
                    let list = match kind {
                        ValueKind::Palettes => PRESET_NAMES.join(", "),
                        _ => Func::FN_CHOICES
                            .iter()
                            .map(|f| f.name())
                            .collect::<Vec<_>>()
                            .join(", "),
                    };
                    r.unknown(
                        n.span,
                        format!("unknown name `{}`; expected one of: {list}", n.name),
                    );
                }
            }
            Some(TrackValue::Names(out))
        }
    }
}

fn read_track(r: &mut Reader<'_>, v: &Val<'_>) -> Option<Track> {
    let t = r.table(v, "animate")?;
    let mut f = Fields::new(t, "an animate track");
    let Some(target_v) = f.get("target") else {
        r.error(v.span(), "each animate track needs a `target`");
        f.finish(r);
        return None;
    };
    let name = r.string(target_v, "target")?;
    let Some(target) = Target::from_name(&name) else {
        r.unknown(
            target_v.span(),
            format!(
                "unknown target `{name}`; expected one of: {}",
                Target::NAMES.join(", ")
            ),
        );
        f.finish(r);
        return None;
    };
    let kind = value_kind(&target);
    let mut track = Track {
        target,
        from: None,
        to: None,
        path: Vec::new(),
        curve: Curve::Linear,
        period: None,
        every: None,
        blend: None,
        start: 0.0,
        end: None,
    };
    if let Some(x) = f.get("from") {
        track.from = read_track_value(r, x, &kind, "from");
    }
    if let Some(x) = f.get("to") {
        track.to = read_track_value(r, x, &kind, "to");
    }
    if let Some(x) = f.get("path") {
        if !matches!(track.target, Target::JuliaC | Target::Param(_)) {
            r.error(
                x.span(),
                "only point targets (`julia.c`, `params.p1`...) take a `path`",
            );
        } else if let Some(items) = r.array(x, "path") {
            for item in items {
                if let Some(p) = r.numbers::<2>(item, "path") {
                    track.path.push(p);
                }
            }
            if track.path.len() < 2 {
                r.error(x.span(), "a `path` needs at least two points");
            }
        }
    }
    if let Some(x) = f.get("curve") {
        if let Some(c) = r.one_of(x, "curve", Curve::NAMES) {
            track.curve = Curve::from_name(&c).unwrap_or_default();
        }
    }
    if let Some(x) = f.get("period") {
        track.period = r.positive(x, "period");
    }
    if let Some(x) = f.get("every") {
        track.every = r.positive(x, "every");
    }
    if let Some(x) = f.get("blend") {
        track.blend = r.number_in(x, "blend", 0.0..600.0);
    }
    if let Some(x) = f.get("start") {
        track.start = r.number_in(x, "start", 0.0..86_400.0).unwrap_or(0.0);
    }
    if let Some(x) = f.get("end") {
        track.end = r.number_in(x, "end", 0.0..86_400.0);
    }
    f.finish(r);
    let list = matches!(kind, ValueKind::Palettes | ValueKind::Functions);
    if list && track.names().is_empty() {
        r.error(
            v.span(),
            format!("track `{name}` needs names to step through in `to`"),
        );
        return None;
    }
    if !list && track.to.is_none() && track.path.is_empty() && track.curve != Curve::Sine {
        r.error(
            v.span(),
            format!("track `{name}` needs a `to` value (or a `path`)"),
        );
        return None;
    }
    Some(track)
}

fn read_cycle(r: &mut Reader<'_>, v: &Val<'_>) -> Option<Cycle> {
    let t = r.table(v, "cycle")?;
    let mut f = Fields::new(t, "cycle");
    let mut c = Cycle {
        on: true,
        speed: 24.0,
        direction: 1.0,
    };
    if let Some(x) = f.get("on") {
        c.on = r.boolean(x, "on").unwrap_or(true);
    }
    if let Some(x) = f.get("speed") {
        if let Some(s) = r.number_in(x, "speed", 0.0..240.0) {
            c.speed = s as f32;
        }
    }
    if let Some(x) = f.get("direction") {
        if let Some(d) = r.number(x, "direction") {
            if d == 1.0 || d == -1.0 {
                c.direction = d as f32;
            } else {
                r.error(x.span(), "`direction` is 1 (forward) or -1 (backward)");
            }
        }
    }
    f.finish(r);
    Some(c)
}

fn read_caption(r: &mut Reader<'_>, v: &Val<'_>) -> Option<Caption> {
    let t = r.table(v, "caption")?;
    let mut f = Fields::new(t, "caption");
    let mut c = Caption::default();
    match f.get("text").and_then(|x| r.rich(x, "text")) {
        Some(text) => c.text = text,
        None => {
            if !t.contains_key("text") {
                r.error(v.span(), "a caption needs `text`");
            }
            f.finish(r);
            return None;
        }
    }
    if let Some(x) = f.get("sub") {
        c.sub = r.rich(x, "sub");
    }
    if let Some(x) = f.get("at") {
        c.at = r.number_in(x, "at", 0.0..86_400.0);
    }
    if let Some(x) = f.get("at_mag") {
        c.at_mag = r.positive(x, "at_mag");
    }
    if let Some(x) = f.get("hold") {
        c.hold = r.positive(x, "hold");
    }
    if c.at.is_some() && c.at_mag.is_some() {
        r.error(
            v.span(),
            "a caption appears `at` a time or `at_mag`, not both",
        );
    }
    f.finish(r);
    Some(c)
}

fn read_typewriter(r: &mut Reader<'_>, v: &Val<'_>) -> Option<Typewriter> {
    let t = r.table(v, "typewriter")?;
    let mut f = Fields::new(t, "typewriter");
    let formula = f.get("formula").and_then(|x| r.named(x, "formula"));
    let chars_per_second = match f.get("chars_per_second") {
        Some(x) => r
            .number_in(x, "chars_per_second", 1.0..1000.0)
            .unwrap_or(14.0),
        None => 14.0,
    };
    let start = match f.get("start") {
        Some(x) => r.number_in(x, "start", 0.0..86_400.0).unwrap_or(0.0),
        None => 0.0,
    };
    f.finish(r);
    match formula {
        Some(formula) => Some(Typewriter {
            formula,
            chars_per_second,
            start,
        }),
        None => {
            r.error(
                v.span(),
                "`typewriter` needs a `formula` (an frm: entry of the scene library)",
            );
            None
        }
    }
}

fn read_split(r: &mut Reader<'_>, v: &Val<'_>) -> Option<Split> {
    let t = r.table(v, "split")?;
    let mut f = Fields::new(t, "split");
    let left = f.get("left").and_then(|x| r.named(x, "left"));
    let right = f.get("right").and_then(|x| r.named(x, "right"));
    let expand = match f.get("expand") {
        Some(x) => r.positive(x, "expand"),
        None => None,
    };
    f.finish(r);
    match (left, right) {
        (Some(left), Some(right)) => Some(Split {
            left,
            right,
            expand,
        }),
        _ => {
            r.error(v.span(), "`split` needs `left` and `right` scenes");
            None
        }
    }
}

fn read_evolver(r: &mut Reader<'_>, v: &Val<'_>) -> Option<EvolverStep> {
    let t = r.table(v, "evolver")?;
    let mut f = Fields::new(t, "evolver");
    let mut e = EvolverStep {
        grid: 4,
        generations: 2,
        interval: 4.0,
        strength: 0.35,
    };
    if let Some(x) = f.get("grid") {
        if let Some(n) = r.number_in(x, "grid", 3.0..5.0) {
            e.grid = n as u32;
        }
    }
    if let Some(x) = f.get("generations") {
        if let Some(n) = r.number_in(x, "generations", 1.0..20.0) {
            e.generations = n as u32;
        }
    }
    if let Some(x) = f.get("interval") {
        if let Some(n) = r.positive(x, "interval") {
            e.interval = n;
        }
    }
    if let Some(x) = f.get("strength") {
        if let Some(n) = r.number_in(x, "strength", 0.01..1.0) {
            e.strength = n;
        }
    }
    f.finish(r);
    Some(e)
}

fn read_transition(r: &mut Reader<'_>, v: &Val<'_>) -> Option<Transition> {
    let t = r.table(v, "transition")?;
    let mut f = Fields::new(t, "transition");
    let kind = f
        .get("kind")
        .and_then(|x| r.one_of(x, "transition", TransitionKind::NAMES))
        .and_then(|k| TransitionKind::from_name(&k));
    let seconds = match f.get("seconds") {
        Some(x) => r.number_in(x, "seconds", 0.0..60.0),
        None => Some(1.0),
    };
    f.finish(r);
    match (kind, seconds) {
        (Some(kind), Some(seconds)) => Some(Transition { kind, seconds }),
        (None, _) if !t.contains_key("kind") => {
            r.error(v.span(), "`transition` needs a `kind`");
            None
        }
        _ => None,
    }
}

fn read_ui(r: &mut Reader<'_>, v: &Val<'_>) -> Option<UiStep> {
    let t = r.table(v, "ui")?;
    let mut f = Fields::new(t, "ui");
    let mut u = UiStep::default();
    if let Some(x) = f.get("panels") {
        u.panels = r
            .one_of(x, "panels setting", &["hidden", "shown"])
            .map(|s| s == "shown");
    }
    if let Some(x) = f.get("status_bar") {
        u.status_bar = r.boolean(x, "status_bar");
    }
    if let Some(x) = f.get("theme") {
        u.light_theme = r
            .one_of(x, "theme", &["dark", "light"])
            .map(|s| s == "light");
    }
    f.finish(r);
    Some(u)
}
