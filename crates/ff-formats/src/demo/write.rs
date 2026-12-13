// SPDX-License-Identifier: GPL-3.0-or-later

//! Writing demos as TOML, field by field in the order the spec lists them,
//! so a written demo reads like a hand-written one and reads back the same.

use std::fmt::Write as _;

use super::*;

/// A TOML basic string.
pub(super) fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A TOML float that reads back as the same `f64`.
pub(super) fn number(v: f64) -> String {
    if !v.is_finite() {
        return "0.0".into();
    }
    let s = format!("{v:?}");
    if s.contains(['.', 'e', 'E']) {
        s
    } else {
        format!("{s}.0")
    }
}

/// A TOML float that reads back as the same `f32`, as short as it can be
/// (`2.37`, not `2.369999885559082`).
pub(super) fn number32(v: f32) -> String {
    if !v.is_finite() {
        return "0.0".into();
    }
    let s = format!("{v:?}");
    if s.contains(['.', 'e', 'E']) {
        s
    } else {
        format!("{s}.0")
    }
}

fn pair(p: [f64; 2]) -> String {
    format!("[{}, {}]", number(p[0]), number(p[1]))
}

fn names(list: &[String]) -> String {
    let items: Vec<String> = list.iter().map(|n| quote(n)).collect();
    format!("[{}]", items.join(", "))
}

/// An inline table from `key = value` parts.
fn inline(parts: &[String]) -> String {
    if parts.is_empty() {
        "{}".into()
    } else {
        format!("{{ {} }}", parts.join(", "))
    }
}

fn look(l: &Look) -> String {
    let mut p = Vec::new();
    if let Some(m) = &l.mode {
        p.push(format!("mode = {}", quote(m)));
    }
    if let Some(d) = l.density {
        p.push(format!("density = {}", number32(d)));
    }
    if let Some(o) = l.offset {
        p.push(format!("offset = {}", number32(o)));
    }
    if let Some(c) = l.inside_color {
        p.push(format!(
            "inside_color = [{}, {}, {}]",
            number32(c[0]),
            number32(c[1]),
            number32(c[2])
        ));
    }
    if let Some(e) = l.edge_shading {
        p.push(format!("edge_shading = {e}"));
    }
    if let Some(pal) = &l.palette {
        p.push(format!("palette = {}", quote(pal)));
    }
    if let Some(m) = l.max_iter {
        p.push(format!("max_iter = {m}"));
    }
    if let Some(a) = l.auto_max_iter {
        p.push(format!("auto_max_iter = {a}"));
    }
    inline(&p)
}

fn condition(c: &Condition) -> String {
    let event = |name: &str, extra: Option<String>| {
        let mut p = vec![format!("event = {}", quote(name))];
        p.extend(extra);
        inline(&p)
    };
    match c {
        Condition::Next => quote("next"),
        Condition::Action(n) => event("action", Some(format!("name = {}", quote(n)))),
        Condition::Zoomed(f) => event("zoomed", Some(format!("factor = {}", number(*f)))),
        Condition::Panned(f) => event("panned", Some(format!("fraction = {}", number(*f)))),
        Condition::ZoomBoxApplied => event("zoom_box_applied", None),
        Condition::JuliaToggled(to) => event(
            "julia_toggled",
            to.map(|j| format!("to = {}", quote(if j { "julia" } else { "mandelbrot" }))),
        ),
        Condition::TypeChanged => event("type_changed", None),
        Condition::PaletteChanged => event("palette_changed", None),
        Condition::Cycling(on) => event("cycling", Some(format!("on = {on}"))),
        Condition::ParamChanged(n) => event("param_changed", Some(format!("name = {}", quote(n)))),
        Condition::HistoryUsed => event("history_used", None),
        Condition::Bookmarked => event("bookmarked", None),
        Condition::All(list) | Condition::Any(list) => {
            let key = if matches!(c, Condition::All(_)) {
                "all"
            } else {
                "any"
            };
            let items: Vec<String> = list.iter().map(condition).collect();
            inline(&[format!("{key} = [{}]", items.join(", "))])
        }
    }
}

fn camera(c: &Camera) -> String {
    let mut p = Vec::new();
    if let Some(to) = &c.to {
        p.push(format!("to = {}", quote(&to.name)));
    }
    if let Some(z) = c.zoom {
        p.push(format!("zoom = {}", number(z)));
    }
    if let Some(at) = c.at {
        p.push(format!("at = {}", pair(at)));
    }
    if let Some(pan) = c.pan {
        p.push(format!("pan = {}", pair(pan)));
    }
    if let Some(e) = c.ease {
        p.push(format!("ease = {}", number(e)));
    }
    if c.ladder {
        p.push("ladder = true".into());
    }
    if let Some(s) = c.seconds {
        p.push(format!("seconds = {}", number(s)));
    }
    inline(&p)
}

fn show_me(m: &ShowMe) -> String {
    match m {
        ShowMe::Camera(c) => inline(&[format!("camera = {}", camera(c))]),
        ShowMe::Action { name, at } => {
            let mut p = vec![format!("action = {}", quote(&name.name))];
            if let Some(at) = at {
                p.push(format!("at = {}", pair(*at)));
            }
            inline(&p)
        }
        ShowMe::ZoomBox { rect, seconds } => inline(&[
            format!(
                "zoom_box = [{}, {}, {}, {}]",
                number(rect[0]),
                number(rect[1]),
                number(rect[2]),
                number(rect[3])
            ),
            format!("seconds = {}", number(*seconds)),
        ]),
        ShowMe::Set {
            target,
            from,
            to,
            seconds,
        } => {
            let mut p = vec![format!("target = {}", quote(target))];
            if let Some(f) = from {
                p.push(format!("from = {}", number(*f)));
            }
            p.push(format!("to = {}", number(*to)));
            p.push(format!("seconds = {}", number(*seconds)));
            inline(&[format!("set = {}", inline(&p))])
        }
        ShowMe::Palette(n) => inline(&[format!("palette = {}", quote(n))]),
        ShowMe::Load(n) => inline(&[format!("load = {}", quote(&n.name))]),
        ShowMe::PreviewAt(p) => inline(&[format!("preview_at = {}", pair(*p))]),
        ShowMe::Highlight(n) => inline(&[format!("highlight = {}", quote(&n.name))]),
        ShowMe::Wait(s) => inline(&[format!("wait = {}", number(*s))]),
    }
}

fn track_value(v: &TrackValue) -> String {
    match v {
        TrackValue::Number(n) => number(*n),
        TrackValue::Pair(p) => pair(*p),
        TrackValue::Names(n) => names(n),
    }
}

fn track(t: &Track) -> String {
    let mut p = vec![format!("target = {}", quote(&t.target.name()))];
    if let Some(f) = &t.from {
        p.push(format!("from = {}", track_value(f)));
    }
    if let Some(to) = &t.to {
        p.push(format!("to = {}", track_value(to)));
    }
    if !t.path.is_empty() {
        let pts: Vec<String> = t.path.iter().map(|q| pair(*q)).collect();
        p.push(format!("path = [{}]", pts.join(", ")));
    }
    if t.curve != Curve::Linear {
        p.push(format!("curve = {}", quote(t.curve.name())));
    }
    if let Some(x) = t.period {
        p.push(format!("period = {}", number(x)));
    }
    if let Some(x) = t.every {
        p.push(format!("every = {}", number(x)));
    }
    if let Some(x) = t.blend {
        p.push(format!("blend = {}", number(x)));
    }
    if t.start != 0.0 {
        p.push(format!("start = {}", number(t.start)));
    }
    if let Some(x) = t.end {
        p.push(format!("end = {}", number(x)));
    }
    inline(&p)
}

fn caption(c: &Caption) -> String {
    let mut p = vec![format!("text = {}", quote(&c.text))];
    if let Some(s) = &c.sub {
        p.push(format!("sub = {}", quote(s)));
    }
    if let Some(a) = c.at {
        p.push(format!("at = {}", number(a)));
    }
    if let Some(a) = c.at_mag {
        p.push(format!("at_mag = {}", number(a)));
    }
    if let Some(h) = c.hold {
        p.push(format!("hold = {}", number(h)));
    }
    inline(&p)
}

/// One step as a `[[step]]` table.
fn step(out: &mut String, s: &Step) {
    let mut line = |key: &str, value: String| {
        let _ = writeln!(out, "{key} = {value}");
    };
    line("name", quote(&s.name));
    if let Some(l) = &s.load {
        line("load", quote(&l.name));
    }
    if let Some(l) = &s.look {
        line("look", look(l));
    }
    if let Some(d) = s.duration {
        line("duration", number(d));
    }
    if let Some(d) = s.reveal {
        line("reveal", number(d));
    }
    if let Some(u) = &s.until {
        line("until", condition(u));
    }
    if let Some(t) = &s.title {
        line("title", quote(t));
    }
    if let Some(t) = &s.text {
        line("text", quote(t));
    }
    match s.anchor.len() {
        0 => {}
        1 => line("anchor", quote(&s.anchor[0].name)),
        _ => line(
            "anchor",
            names(&s.anchor.iter().map(|a| a.name.clone()).collect::<Vec<_>>()),
        ),
    }
    if let Some(m) = s.mark {
        line("mark", inline(&[format!("at = {}", pair(m))]));
    }
    if !s.show_me.is_empty() {
        let items: Vec<String> = s.show_me.iter().map(show_me).collect();
        line("show_me", format!("[{}]", items.join(", ")));
    }
    if !s.buttons.is_empty() {
        line(
            "buttons",
            names(&s.buttons.iter().map(|b| b.name.clone()).collect::<Vec<_>>()),
        );
    }
    if let Some(c) = &s.camera {
        line("camera", camera(c));
    }
    if !s.animate.is_empty() {
        let items: Vec<String> = s
            .animate
            .iter()
            .map(|t| format!("  {}", track(t)))
            .collect();
        line("animate", format!("[\n{},\n]", items.join(",\n")));
    }
    if let Some(c) = &s.cycle {
        let mut p = Vec::new();
        if !c.on {
            p.push("on = false".to_string());
        }
        p.push(format!("speed = {}", number32(c.speed)));
        if c.direction != 1.0 {
            p.push(format!("direction = {}", number32(c.direction)));
        }
        line("cycle", inline(&p));
    }
    match s.captions.len() {
        0 => {}
        1 => line("caption", caption(&s.captions[0])),
        _ => {
            let items: Vec<String> = s
                .captions
                .iter()
                .map(|c| format!("  {}", caption(c)))
                .collect();
            line("captions", format!("[\n{},\n]", items.join(",\n")));
        }
    }
    if !s.readout.is_empty() {
        let items: Vec<String> = s.readout.iter().map(|r| r.name().to_string()).collect();
        line("readout", names(&items));
    }
    if let Some(t) = &s.typewriter {
        line(
            "typewriter",
            inline(&[
                format!("formula = {}", quote(&t.formula.name)),
                format!("chars_per_second = {}", number(t.chars_per_second)),
                format!("start = {}", number(t.start)),
            ]),
        );
    }
    if let Some(sp) = &s.split {
        let mut p = vec![
            format!("left = {}", quote(&sp.left.name)),
            format!("right = {}", quote(&sp.right.name)),
        ];
        if let Some(e) = sp.expand {
            p.push(format!("expand = {}", number(e)));
        }
        line("split", inline(&p));
    }
    if let Some(e) = &s.evolver {
        line(
            "evolver",
            inline(&[
                format!("grid = {}", e.grid),
                format!("generations = {}", e.generations),
                format!("interval = {}", number(e.interval)),
                format!("strength = {}", number(e.strength)),
            ]),
        );
    }
    if let Some(t) = &s.transition {
        line(
            "transition",
            inline(&[
                format!("kind = {}", quote(t.kind.name())),
                format!("seconds = {}", number(t.seconds)),
            ]),
        );
    }
    if let Some(u) = &s.ui {
        let mut p = Vec::new();
        if let Some(panels) = u.panels {
            p.push(format!(
                "panels = {}",
                quote(if panels { "shown" } else { "hidden" })
            ));
        }
        if let Some(sb) = u.status_bar {
            p.push(format!("status_bar = {sb}"));
        }
        if let Some(light) = u.light_theme {
            p.push(format!(
                "theme = {}",
                quote(if light { "light" } else { "dark" })
            ));
        }
        line("ui", inline(&p));
    }
    if let Some(n) = &s.notes {
        line("notes", quote(n));
    }
}

/// The whole demo.
pub(super) fn demo_text(d: &Demo) -> String {
    let mut out = String::new();
    out.push_str("# A Fractal Forge demo (docs/specs/demos.md).\n[demo]\n");
    let _ = writeln!(out, "id = {}", quote(&d.id));
    let _ = writeln!(out, "title = {}", quote(&d.title));
    let _ = writeln!(out, "kind = {}", quote(d.kind.key()));
    if !d.summary.is_empty() {
        let _ = writeln!(out, "summary = {}", quote(&d.summary));
    }
    let _ = writeln!(out, "seed = {}", d.seed as i64);
    if let Some(p) = &d.par {
        let _ = writeln!(out, "par = {}", quote(p));
    }
    let _ = writeln!(out, "format = {}", d.format.max(1));
    if let Some(m) = d.minutes {
        let _ = writeln!(out, "minutes = {}", number(m));
    }
    if let Some(w) = &d.warning {
        let _ = writeln!(out, "warning = {}", quote(w));
    }
    for s in &d.steps {
        out.push_str("\n[[step]]\n");
        step(&mut out, s);
    }
    out
}
