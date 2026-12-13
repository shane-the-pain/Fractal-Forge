// SPDX-License-Identifier: GPL-3.0-or-later

//! `.par` parameter files.
//!
//! ```text
//! MyView {  ; comment
//!   reset=2004 type=formula formulafile=fractint.frm formulaname=MyMandel
//!   center-mag=-0.743643/0.131825/2500 params=0.3/0 maxiter=1024
//!   }
//! ```
//!
//! Entries are split like `.frm` entries ([`ff_formula::source`]). Inside an
//! entry, arguments are separated by white space; `;` starts a comment that
//! runs to the end of the line; a `\` at the very end of a line continues the
//! argument on the next line, whose leading white space is skipped. Each
//! argument is `key=value` (`key:=value` also works). Keys are case
//! insensitive; values are kept as written. Values with several parts separate
//! them with `/`, and an empty part means 0. This follows Fractint 20's command
//! reader. `frm:`, `lsys:` and `ifs:` entries are embedded definitions: they are
//! kept as written, and `frm:` entries are also compiled as formulas.
//!
//! Writing ([`ParEntry::to_text`], [`ParFile::to_text`]) follows Fractint's own
//! layout: the name and first comment on one line, arguments wrapped to
//! [`LINE_WIDTH`] columns, long values split with a `\` at the end of a line.

use ff_core::coloring::{InsideMode, OutsideMode};
use ff_core::ir::BailoutTest;
use ff_core::{Complex, Location};
use ff_formula::source;
use ff_formula::{FrmFile, Pos};

/// One `key=value` argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParArg {
    /// The key in lower case (`center-mag`).
    pub key: String,
    /// The value as written; empty for an argument without `=`.
    pub value: String,
    /// Where the argument starts.
    pub pos: Pos,
}

/// A parameter entry: one saved image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParEntry {
    /// The entry name as written.
    pub name: String,
    /// Where the name starts.
    pub pos: Pos,
    /// Comments inside the entry, in order, without the `;`.
    pub comments: Vec<String>,
    /// The arguments in file order.
    pub args: Vec<ParArg>,
}

/// A problem found while reading an entry. Reading goes on regardless.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParWarning {
    /// Where the problem is.
    pub pos: Pos,
    /// What is wrong.
    pub message: String,
}

impl std::fmt::Display for ParWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.pos.line, self.pos.col, self.message)
    }
}

/// What an embedded definition holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EmbeddedKind {
    /// `frm:Name { ... }`, a formula.
    Formula,
    /// `lsys:Name { ... }`, an L-system.
    LSystem,
    /// `ifs:Name { ... }`, an iterated function system.
    Ifs,
}

impl EmbeddedKind {
    /// The prefix that marks it in a `.par` file.
    pub fn prefix(self) -> &'static str {
        match self {
            EmbeddedKind::Formula => "frm:",
            EmbeddedKind::LSystem => "lsys:",
            EmbeddedKind::Ifs => "ifs:",
        }
    }

    fn from_prefix(prefix: &str) -> Option<Self> {
        match prefix {
            "frm:" => Some(EmbeddedKind::Formula),
            "lsys:" => Some(EmbeddedKind::LSystem),
            "ifs:" => Some(EmbeddedKind::Ifs),
            _ => None,
        }
    }
}

/// A definition embedded in a `.par` file, kept exactly as written so that
/// saving the file writes it back unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Embedded {
    /// What it defines.
    pub kind: EmbeddedKind,
    /// The name without the prefix.
    pub name: String,
    /// The definition as written, from the name (without the prefix) to the
    /// closing `}`: the text a `.frm`, `.l` or `.ifs` file would hold.
    pub text: String,
    /// Where the prefixed name starts.
    pub pos: Pos,
}

impl Embedded {
    /// The prefixed name, as the file writes it (`frm:Ring`).
    pub fn to_text_name(&self) -> String {
        format!("{}{}", self.kind.prefix(), self.name)
    }

    /// The definition as a `.par` file holds it, prefix included.
    pub fn to_text(&self) -> String {
        format!("{}{}", self.kind.prefix(), self.text)
    }
}

/// A `.par` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParFile {
    /// File name for messages.
    pub file_name: Option<String>,
    /// Parameter entries in file order.
    pub entries: Vec<ParEntry>,
    /// Embedded `frm:` formulas, named without the prefix, ready to compile.
    pub formulas: FrmFile,
    /// Every embedded definition (`frm:`, `lsys:`, `ifs:`) in file order, as written.
    pub embedded: Vec<Embedded>,
}

impl ParFile {
    /// Reads every entry of `text`. Never fails; malformed arguments become
    /// warnings when an entry's settings are read with [`ParEntry::view`].
    pub fn parse(file_name: Option<&str>, text: &str) -> Self {
        let mut entries = Vec::new();
        let mut embedded = Vec::new();
        for e in source::scan_entries(text) {
            match e.split_prefix() {
                (None | Some("par:"), name) => entries.push(
                    ParEntry {
                        name: name.to_string(),
                        pos: e.pos,
                        comments: Vec::new(),
                        args: Vec::new(),
                    }
                    .with_body(&text[e.body.clone()], e.body_pos),
                ),
                (Some(prefix), name) => {
                    if let Some(kind) = EmbeddedKind::from_prefix(prefix) {
                        embedded.push(Embedded {
                            kind,
                            name: name.to_string(),
                            text: text[e.span.start + prefix.len()..e.span.end].to_string(),
                            pos: e.pos,
                        });
                    }
                }
            }
        }
        Self {
            file_name: file_name.map(str::to_string),
            entries,
            formulas: FrmFile::parse_embedded(file_name, text),
            embedded,
        }
    }

    /// Finds an entry by name, ignoring case.
    pub fn find(&self, name: &str) -> Option<&ParEntry> {
        self.entries
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
    }

    /// Finds an embedded definition by kind and name, ignoring case.
    pub fn find_embedded(&self, kind: EmbeddedKind, name: &str) -> Option<&Embedded> {
        self.embedded
            .iter()
            .find(|e| e.kind == kind && e.name.eq_ignore_ascii_case(name))
    }

    /// The whole file in `.par` syntax: every parameter entry, then every
    /// embedded definition as written, separated by blank lines.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for e in &self.entries {
            out.push_str(&e.to_text());
            out.push('\n');
        }
        for e in &self.embedded {
            out.push_str(&e.to_text());
            out.push_str("\n\n");
        }
        out
    }
}

/// Lines written by [`ParEntry::to_text`] are at most this many characters.
pub const LINE_WIDTH: usize = 72;

/// Fractint pads entry names to this width so the braces line up.
const NAME_WIDTH: usize = 18;

/// Makes `name` usable as an entry name: control characters, white space
/// and `([{;` would end the name early, so they become `_`. Names read from a
/// file never contain them, so those come back unchanged.
pub fn clean_entry_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| {
            if c <= ' ' || "([{;".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("comment") {
        "Untitled".to_string()
    } else {
        cleaned
    }
}

/// Makes `value` safe to write as an argument key or value: control
/// characters, white space, `;`, `{` and `}` would end it early, so they
/// become `_`. Values read from a file never contain them.
pub fn clean_value(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c <= ' ' || ";{}".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect()
}

impl ParEntry {
    fn with_body(mut self, body: &str, start: Pos) -> Self {
        let mut pos = start;
        let mut current = String::new();
        let mut current_pos = pos;
        let mut chars = body.chars().peekable();
        let finish = |current: &mut String, current_pos: Pos, args: &mut Vec<ParArg>| {
            if !current.is_empty() {
                args.push(split_arg(current, current_pos));
                current.clear();
            }
        };
        while let Some(ch) = chars.next() {
            match ch {
                ';' => {
                    finish(&mut current, current_pos, &mut self.args);
                    let mut comment = String::new();
                    pos.col += 1;
                    while let Some(&c) = chars.peek() {
                        if c == '\n' {
                            break;
                        }
                        chars.next();
                        pos.col += 1;
                        comment.push(c);
                    }
                    let comment = comment.trim();
                    if !comment.is_empty() {
                        self.comments.push(comment.to_string());
                    }
                }
                '\\' if matches!(chars.peek(), Some('\n') | Some('\r') | None) => {
                    // Continuation: skip the line end and the next line's indent.
                    if chars.peek() == Some(&'\r') {
                        chars.next();
                    }
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    pos.line += 1;
                    pos.col = 1;
                    while let Some(&c) = chars.peek() {
                        if c == '\n' || !(c <= ' ') {
                            break;
                        }
                        chars.next();
                        pos.col += 1;
                    }
                }
                '\n' => {
                    finish(&mut current, current_pos, &mut self.args);
                    pos.line += 1;
                    pos.col = 1;
                }
                c if c <= ' ' => {
                    finish(&mut current, current_pos, &mut self.args);
                    pos.col += 1;
                }
                c => {
                    if current.is_empty() {
                        current_pos = pos;
                    }
                    current.push(c);
                    pos.col += 1;
                }
            }
        }
        finish(&mut current, current_pos, &mut self.args);
        self
    }

    /// The entry in Fractint's layout. Comments become `;` lines, the
    /// arguments are wrapped to [`LINE_WIDTH`] columns, and a value too long
    /// for one line continues on the next after a `\`. Reading the text back
    /// gives the same name, comments and arguments.
    pub fn to_text(&self) -> String {
        let mut name = clean_entry_name(&self.name);
        // A name that starts like `frm:` would read as an embedded definition;
        // `par:` in front keeps it a parameter entry (the reader drops it).
        let prefixed = ["frm:", "par:", "ifs:", "lsys:"].iter().any(|p| {
            name.get(..p.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(p))
        });
        if prefixed {
            name.insert_str(0, "par:");
        }
        let mut out = format!("{name:<NAME_WIDTH$} {{");
        // Later comment lines line up with the first one's `;`.
        let indent = " ".repeat(out.chars().count());
        for (i, c) in self.comments.iter().enumerate() {
            let c: String = c.chars().filter(|&c| c != '\n').collect();
            if i > 0 {
                out.push('\n');
                out.push_str(&indent);
            }
            out.push_str(" ; ");
            out.push_str(c.trim());
        }
        out.push('\n');
        let args: Vec<String> = self
            .args
            .iter()
            .map(|a| {
                let key = clean_value(&a.key);
                let value = clean_value(&a.value);
                if key.is_empty() || (key.ends_with(':') && !value.is_empty()) {
                    // `key:=value` reads back as `key` and `value` exactly.
                    format!("{key}:={value}")
                } else if value.is_empty() {
                    key
                } else {
                    format!("{key}={value}")
                }
            })
            .collect();
        out.push_str(&wrap_args(&args));
        out.push_str("  }\n");
        out
    }

    /// The last value given for `key` (case insensitive), as later arguments
    /// override earlier ones.
    pub fn get(&self, key: &str) -> Option<&ParArg> {
        self.args
            .iter()
            .rev()
            .find(|a| a.key.eq_ignore_ascii_case(key))
    }

    /// The settings the renderer uses, with a warning for each value that
    /// could not be read (the value is then ignored).
    pub fn view(&self) -> ParView {
        let mut v = ParView::default();
        for arg in &self.args {
            v.apply(arg);
        }
        v
    }
}

/// Lays out arguments two spaces in, filling lines up to [`LINE_WIDTH`]. An
/// argument that does not fit on a line of its own is split with `\` at the
/// end of each line; the reader joins the pieces and skips the indent.
fn wrap_args(args: &[String]) -> String {
    const INDENT: &str = "  ";
    let room = LINE_WIDTH - INDENT.len();
    let mut out = String::new();
    let mut line = String::new();
    let flush = |line: &mut String, out: &mut String| {
        if !line.is_empty() {
            out.push_str(INDENT);
            // A value ending in `\` would read as a continuation: keep a space after it.
            out.push_str(line);
            if line.ends_with('\\') {
                out.push(' ');
            }
            out.push('\n');
            line.clear();
        }
    };
    for arg in args {
        let len = arg.chars().count();
        let sep = usize::from(!line.is_empty());
        if line.chars().count() + sep + len <= room {
            if sep == 1 {
                line.push(' ');
            }
            line.push_str(arg);
            continue;
        }
        flush(&mut line, &mut out);
        if len <= room {
            line.push_str(arg);
            continue;
        }
        // Too long for any line: split it, one `\` per line.
        let chars: Vec<char> = arg.chars().collect();
        let mut rest = &chars[..];
        while rest.len() > room {
            let (head, tail) = rest.split_at(room - 1);
            out.push_str(INDENT);
            out.extend(head.iter());
            out.push_str("\\\n");
            rest = tail;
        }
        line.extend(rest.iter());
    }
    flush(&mut line, &mut out);
    out
}

fn split_arg(text: &str, pos: Pos) -> ParArg {
    // Fractint looks for `=` from the second character on, and reads `:=` as `=`.
    let eq = text
        .char_indices()
        .skip(1)
        .find(|&(_, c)| c == '=')
        .map(|(i, _)| i);
    match eq {
        Some(i) => {
            let key = text[..i].strip_suffix(':').unwrap_or(&text[..i]);
            ParArg {
                key: key.to_ascii_lowercase(),
                value: text[i + 1..].to_string(),
                pos,
            }
        }
        None => ParArg {
            key: text.to_ascii_lowercase(),
            value: String::new(),
            pos,
        },
    }
}

/// The `/`-separated parts of a value as numbers; an empty part is 0.
pub fn numbers(value: &str) -> Result<Vec<f64>, String> {
    value
        .split('/')
        .map(|part| {
            let part = part.trim();
            if part.is_empty() {
                return Ok(0.0);
            }
            match part.parse::<f64>() {
                Ok(v) if v.is_finite() => Ok(v),
                _ => Err(format!("`{part}` is not a number")),
            }
        })
        .collect()
}

/// What an entry asks the renderer for. `None` means "the type's default".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParView {
    /// `reset=`, the Fractint version the file was written for.
    pub reset: Option<String>,
    /// `type=` in lower case, without a trailing `*`.
    pub fractal_type: Option<String>,
    /// `center-mag=` or `corners=`, whichever came last.
    pub location: Option<Location>,
    /// The centre of a `center-mag=` as written, when it has more digits
    /// than an `f64` holds (deep zooms). Writing uses it in place of the
    /// rounded centre.
    pub center_text: Option<[String; 2]>,
    /// `params=`: all ten values; parts not given are 0, as in Fractint.
    pub params: Option<[f64; 10]>,
    /// `function=`: up to four function names.
    pub functions: Vec<String>,
    /// `formulafile=`.
    pub formula_file: Option<String>,
    /// `formulaname=`.
    pub formula_name: Option<String>,
    /// `maxiter=`.
    pub max_iter: Option<u32>,
    /// `bailout=`.
    pub bailout: Option<f64>,
    /// `bailoutest=`.
    pub bailout_test: Option<BailoutTest>,
    /// `inside=`.
    pub inside: Option<InsideMode>,
    /// `outside=`.
    pub outside: Option<OutsideMode>,
    /// `colors=` as written: `@file.map` or Fractint's inline encoding.
    pub colors: Option<String>,
    /// `proximity=` (Fractint's `closeprox`).
    pub proximity: Option<f64>,
    /// `cyclerange=lo/hi`.
    pub cycle_range: Option<[u32; 2]>,
    /// Arguments Fractal Forge does not use (yet), in file order. Saving
    /// writes them back unchanged.
    pub kept: Vec<ParArg>,
    /// For each setting above, the last argument that set it, as written.
    /// Saving writes a setting that has not changed exactly as it was, extra
    /// digits and all.
    pub raw: Vec<ParArg>,
    /// Values that could not be read.
    pub warnings: Vec<ParWarning>,
}

/// The keys [`ParView`] reads into its own fields; every other key is kept.
pub const MODELED_KEYS: [&str; 16] = [
    "reset",
    "type",
    "center-mag",
    "corners",
    "params",
    "function",
    "formulafile",
    "formulaname",
    "maxiter",
    "bailout",
    "bailoutest",
    "inside",
    "outside",
    "colors",
    "proximity",
    "cyclerange",
];

impl ParView {
    fn warn(&mut self, arg: &ParArg, message: impl Into<String>) {
        self.warnings.push(ParWarning {
            pos: arg.pos,
            message: format!("`{}`: {}", arg.key, message.into()),
        });
    }

    fn apply(&mut self, arg: &ParArg) {
        if !MODELED_KEYS.contains(&arg.key.as_str()) {
            self.kept.push(arg.clone());
            return;
        }
        let warnings = self.warnings.len();
        self.read(arg);
        if self.warnings.len() == warnings {
            self.raw.retain(|r| r.key != arg.key);
            self.raw.push(arg.clone());
        }
    }

    fn read(&mut self, arg: &ParArg) {
        let value = arg.value.as_str();
        match arg.key.as_str() {
            "reset" => self.reset = Some(value.to_string()),
            "type" => {
                let t = value.strip_suffix('*').unwrap_or(value);
                self.fractal_type = Some(t.to_ascii_lowercase());
            }
            "center-mag" => match numbers(value) {
                Ok(n) if n.len() >= 3 && n[2] != 0.0 => {
                    let get = |i: usize, d: f64| n.get(i).copied().unwrap_or(d);
                    self.location = Some(Location::CenterMag {
                        center: Complex::new(n[0], n[1]),
                        mag: n[2],
                        xmag: get(3, 1.0),
                        rotation: get(4, 0.0),
                        skew: get(5, 0.0),
                    });
                    let parts: Vec<&str> = value.split('/').map(str::trim).collect();
                    self.center_text = (significant_digits(parts[0]) > F64_DIGITS
                        || significant_digits(parts[1]) > F64_DIGITS)
                        .then(|| [parts[0].to_string(), parts[1].to_string()]);
                }
                Ok(_) => self.warn(arg, "needs x/y/mag with a non-zero mag"),
                Err(e) => self.warn(arg, e),
            },
            "corners" => match numbers(value) {
                Ok(n) if n.len() == 4 || n.len() == 6 => {
                    self.center_text = None;
                    self.location = Some(Location::Corners {
                        corners: [n[0], n[1], n[2], n[3]],
                        third: (n.len() == 6).then(|| [n[4], n[5]]),
                    });
                }
                Ok(_) => self.warn(arg, "needs 4 or 6 values"),
                Err(e) => self.warn(arg, e),
            },
            "params" => match numbers(value) {
                Ok(n) if n.len() <= 10 => {
                    let mut p = [0.0; 10];
                    p[..n.len()].copy_from_slice(&n);
                    self.params = Some(p);
                }
                Ok(_) => self.warn(arg, "takes at most 10 values"),
                Err(e) => self.warn(arg, e),
            },
            "function" => {
                self.functions = value
                    .split('/')
                    .take(4)
                    .map(|f| f.trim().to_ascii_lowercase())
                    .collect();
            }
            "formulafile" => self.formula_file = Some(value.to_string()),
            "formulaname" => self.formula_name = Some(value.to_string()),
            "maxiter" => match numbers(value).ok().and_then(|n| n.first().copied()) {
                Some(v) if (2.0..=f64::from(u32::MAX)).contains(&v) => {
                    self.max_iter = Some(v as u32)
                }
                _ => self.warn(arg, "needs a number of at least 2"),
            },
            "bailout" => match numbers(value).ok().and_then(|n| n.first().copied()) {
                Some(v) if (1.0..=2.1e9).contains(&v) => self.bailout = Some(v.trunc()),
                _ => self.warn(arg, "needs a number from 1 to 2100000000"),
            },
            "bailoutest" => match BailoutTest::from_name(&value.to_ascii_lowercase()) {
                Some(t) => self.bailout_test = Some(t),
                None => self.warn(arg, "use mod, real, imag, or, and, manh or manr"),
            },
            "inside" => match InsideMode::from_par(value) {
                Some(m) => self.inside = Some(m),
                None => self.warn(arg, "unknown inside mode; using the default"),
            },
            "outside" => match OutsideMode::from_par(value) {
                Some(m) => self.outside = Some(m),
                None => self.warn(arg, "unknown outside mode; using the default"),
            },
            "colors" => self.colors = Some(value.to_string()),
            "proximity" => match numbers(value).ok().and_then(|n| n.first().copied()) {
                Some(v) if v.is_finite() && v > 0.0 => self.proximity = Some(v),
                _ => self.warn(arg, "needs a positive number"),
            },
            "cyclerange" => match numbers(value) {
                Ok(n) if n.len() == 2 && n.iter().all(|v| (0.0..=255.0).contains(v)) => {
                    let (lo, hi) = (n[0] as u32, n[1] as u32);
                    self.cycle_range = Some([lo.min(hi), lo.max(hi)]);
                }
                _ => self.warn(arg, "needs lo/hi, each 0 to 255"),
            },
            _ => {}
        }
    }

    /// The raw argument for `key` if reading it alone gives the same value
    /// this view holds for that setting.
    fn unchanged_raw(&self, key: &str) -> Option<&ParArg> {
        let raw = self.raw.iter().find(|r| r.key == key)?;
        let mut probe = ParView::default();
        probe.read(raw);
        let same = match key {
            "reset" => probe.reset == self.reset,
            "type" => probe.fractal_type == self.fractal_type,
            "center-mag" | "corners" => {
                probe.location == self.location && probe.center_text == self.center_text
            }
            "params" => probe.params == self.params,
            "function" => probe.functions == self.functions,
            "formulafile" => probe.formula_file == self.formula_file,
            "formulaname" => probe.formula_name == self.formula_name,
            "maxiter" => probe.max_iter == self.max_iter,
            "bailout" => probe.bailout == self.bailout,
            "bailoutest" => probe.bailout_test == self.bailout_test,
            "inside" => probe.inside == self.inside,
            "outside" => probe.outside == self.outside,
            "colors" => probe.colors == self.colors,
            "proximity" => probe.proximity == self.proximity,
            "cyclerange" => probe.cycle_range == self.cycle_range,
            _ => false,
        };
        same.then_some(raw)
    }

    /// The arguments that write this view, in the order Fractint writes them:
    /// reset and type, the formula, location, parameters, limits, coloring,
    /// the kept arguments, and the colors last. A setting that still has the
    /// value its raw argument gives is written exactly as it was read.
    pub fn to_args(&self) -> Vec<ParArg> {
        let mut out = Vec::new();
        let mut push = |key: &str, value: String| {
            out.push(ParArg {
                key: key.to_string(),
                value,
                pos: Pos::default(),
            })
        };
        let pick = |key: &str, fresh: String| -> String {
            match self.unchanged_raw(key) {
                Some(raw) => raw.value.clone(),
                None => fresh,
            }
        };
        if let Some(r) = &self.reset {
            push("reset", pick("reset", r.clone()));
        }
        if let Some(t) = &self.fractal_type {
            push("type", pick("type", t.clone()));
        }
        if let Some(f) = &self.formula_file {
            push("formulafile", pick("formulafile", f.clone()));
        }
        if let Some(n) = &self.formula_name {
            push("formulaname", pick("formulaname", n.clone()));
        }
        if !self.functions.is_empty() {
            push("function", pick("function", self.functions.join("/")));
        }
        match &self.location {
            Some(loc @ Location::CenterMag { .. }) => {
                let mut fresh = location_value(loc);
                if let Some([x, y]) = &self.center_text {
                    let rest: Vec<&str> = fresh.split('/').skip(2).collect();
                    fresh = format!("{x}/{y}/{}", rest.join("/"));
                }
                push("center-mag", pick("center-mag", fresh))
            }
            Some(loc @ Location::Corners { .. }) => {
                push("corners", pick("corners", location_value(loc)))
            }
            None => {}
        }
        if let Some(p) = &self.params {
            push("params", pick("params", params_value(p)));
        }
        if let Some(m) = self.max_iter {
            push("maxiter", pick("maxiter", m.to_string()));
        }
        if let Some(b) = self.bailout {
            push("bailout", pick("bailout", number_text(b)));
        }
        if let Some(t) = self.bailout_test {
            push("bailoutest", pick("bailoutest", t.name().to_string()));
        }
        if let Some(i) = self.inside {
            push("inside", pick("inside", i.par_value()));
        }
        if let Some(o) = self.outside {
            push("outside", pick("outside", o.par_value()));
        }
        if let Some(p) = self.proximity {
            push("proximity", pick("proximity", number_text(p)));
        }
        for k in &self.kept {
            push(&k.key, k.value.clone());
        }
        if let Some([lo, hi]) = self.cycle_range {
            push("cyclerange", pick("cyclerange", format!("{lo}/{hi}")));
        }
        if let Some(c) = &self.colors {
            push("colors", pick("colors", c.clone()));
        }
        out
    }

    /// The settings alone: no warnings, no raw text, no positions. Two views
    /// that set the same things compare equal once normalized.
    pub fn normalized(&self) -> ParView {
        let mut v = self.clone();
        v.warnings.clear();
        v.raw.clear();
        for k in &mut v.kept {
            k.pos = Pos::default();
        }
        v
    }
}

/// A number as `.par` files write it: the shortest text that reads back as
/// exactly the same `f64`, in plain notation for everyday magnitudes and with
/// an exponent for tiny and huge ones (Fractint reads both).
pub fn number_text(v: f64) -> String {
    let a = v.abs();
    if a == 0.0 {
        "0".to_string()
    } else if (1e-5..1e16).contains(&a) {
        format!("{v}")
    } else {
        format!("{v:e}")
    }
}

/// `x/y/mag[/xmag[/rotation[/skew]]]` or `xmin/xmax/ymin/ymax[/x3/y3]`.
pub fn location_value(loc: &Location) -> String {
    let parts: Vec<f64> = match *loc {
        Location::CenterMag {
            center,
            mag,
            xmag,
            rotation,
            skew,
        } => {
            let mut p = vec![center.re, center.im, mag, xmag, rotation, skew];
            let keep = if skew != 0.0 {
                6
            } else if rotation != 0.0 {
                5
            } else if xmag != 1.0 {
                4
            } else {
                3
            };
            p.truncate(keep);
            p
        }
        Location::Corners { corners, third } => {
            let mut p = corners.to_vec();
            if let Some(t) = third {
                p.extend(t);
            }
            p
        }
    };
    parts
        .iter()
        .map(|&v| number_text(v))
        .collect::<Vec<_>>()
        .join("/")
}

/// Significant digits an `f64` round-trips.
const F64_DIGITS: usize = 17;

/// Significant digits in a decimal number as written (`-0.00125e3` has 3).
pub fn significant_digits(text: &str) -> usize {
    let mantissa = text.split(['e', 'E']).next().unwrap_or("");
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let trimmed = digits.trim_start_matches('0').trim_end_matches('0');
    trimmed.len().max(1)
}

/// `params=` values: trailing pairs of zeros dropped, at least one pair kept.
pub fn params_value(p: &[f64; 10]) -> String {
    let mut n = 10;
    while n > 2 && p[n - 1] == 0.0 && p[n - 2] == 0.0 {
        n -= 2;
    }
    p[..n]
        .iter()
        .map(|&v| number_text(v))
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
; a test file, written for these tests
Spiral { ; first comment
  reset=2004 type=Julia corners=-1.5/1.5/-1.125/1.125
  params=0.3/0.6 maxiter=300 ; second
  colors=000<3>zzz\\
    AAA
}

frm:Ring { z = pixel: z = z * z + p1, |z| <= 4 }

Rotated {
  type=formula formulafile=test.frm formulaname=Ring
  center-mag=-0.5/0/2/1.5/30/10 function=sin/COS bailoutest=REAL
  bailout:=16 unknown-key=Kept
}
";

    #[test]
    fn reads_entries_and_arguments() {
        let f = ParFile::parse(Some("test.par"), SAMPLE);
        assert_eq!(f.entries.len(), 2);
        let s = f.find("spiral").expect("Spiral");
        assert_eq!(s.comments, ["first comment", "second"]);
        let keys: Vec<&str> = s.args.iter().map(|a| a.key.as_str()).collect();
        assert_eq!(
            keys,
            ["reset", "type", "corners", "params", "maxiter", "colors"]
        );
        assert_eq!(
            s.get("colors").map(|a| a.value.as_str()),
            Some("000<3>zzzAAA")
        );
        assert_eq!(s.get("type").map(|a| a.pos), Some(Pos { line: 3, col: 14 }));
        let v = s.view();
        assert!(v.warnings.is_empty(), "{:?}", v.warnings);
        assert_eq!(v.fractal_type.as_deref(), Some("julia"));
        assert_eq!(v.max_iter, Some(300));
        assert_eq!(v.params.map(|p| p[..3].to_vec()), Some(vec![0.3, 0.6, 0.0]));
        assert_eq!(
            v.location,
            Some(Location::Corners {
                corners: [-1.5, 1.5, -1.125, 1.125],
                third: None
            })
        );
    }

    #[test]
    fn reads_formula_settings_and_embedded_formulas() {
        let f = ParFile::parse(Some("test.par"), SAMPLE);
        assert_eq!(f.formulas.entries.len(), 1);
        assert!(f.formulas.compile_named("ring").is_ok());
        let r = f.find("Rotated").expect("Rotated");
        let v = r.view();
        assert_eq!(v.formula_name.as_deref(), Some("Ring"));
        assert_eq!(v.functions, ["sin", "cos"]);
        assert_eq!(v.bailout_test, Some(BailoutTest::Real));
        assert_eq!(v.bailout, Some(16.0));
        assert_eq!(r.get("unknown-key").map(|a| a.value.as_str()), Some("Kept"));
        match v.location {
            Some(Location::CenterMag {
                mag,
                xmag,
                rotation,
                skew,
                ..
            }) => assert_eq!((mag, xmag, rotation, skew), (2.0, 1.5, 30.0, 10.0)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn bad_values_warn_and_are_ignored() {
        let f = ParFile::parse(
            None,
            "Bad { maxiter=1 center-mag=1/2 params=a/b bailoutest=nope corners=1/2/3 bailout=0 }",
        );
        let v = f.entries[0].view();
        assert_eq!(v.warnings.len(), 6, "{:?}", v.warnings);
        assert_eq!(v.max_iter, None);
        assert_eq!(v.location, None);
        assert!(v.warnings[0].to_string().starts_with("1:7: `maxiter`"));
    }

    #[test]
    fn names_that_look_like_prefixes_stay_entries() {
        let f = ParFile::parse(None, "par:frm:Odd { type=mandel }");
        assert_eq!(f.entries[0].name, "frm:Odd");
        let text = f.entries[0].to_text();
        assert!(text.starts_with("par:frm:Odd"), "{text}");
        assert_eq!(ParFile::parse(None, &text).entries[0].name, "frm:Odd");
    }

    #[test]
    fn numbers_follow_fractint() {
        assert_eq!(numbers("1//-2.5e1/").unwrap(), [1.0, 0.0, -25.0, 0.0]);
        assert!(numbers("1/inf").is_err());
        assert!(numbers("x").is_err());
    }

    #[test]
    fn odd_input_does_not_panic() {
        for text in [
            "",
            "{",
            "}",
            "A {",
            "A { = }",
            "A { \\",
            "A { ;",
            "A { é=ü }",
            "A { k== }",
            "A { a=1\\\r\n b=2 }",
            "\u{1a}A { x }",
        ] {
            let f = ParFile::parse(None, text);
            for e in &f.entries {
                let _ = e.view();
            }
        }
    }
}
