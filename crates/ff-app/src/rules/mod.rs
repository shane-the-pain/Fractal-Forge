// SPDX-License-Identifier: GPL-3.0-or-later

//! The Rules panel (SPEC.md M11c, `docs/specs/step.md`): change an
//! L-system's axiom, angle and rules, or an IFS's maps, and see the
//! picture (and Step mode's generation) redrawn as you go. Rules are kept
//! in My rules ([`mine`]) as plain `.l` and `.ifs` files; a rule from
//! anywhere else is copied in first, so other files are never changed.
//!
//! An L-system is edited as its `.l` text, checked 300 ms after the last
//! keystroke: a problem is underlined where it is and the canvas keeps
//! the last good drawing. An IFS is edited in a table of its maps, or by
//! the handles Step mode puts on each map's copy on the canvas. Each edit
//! that settles is one step of the panel's Undo.

pub mod mine;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText};
use egui_code_editor::{CodeEditor, Syntax};
use ff_core::drawn::Drawn;
use ff_core::ifs::{Ifs, IfsMap, MAX_MAPS};
use ff_core::lsystem::LSystem;
use ff_formula::source::scan_entries;

/// How long typing pauses before the text is checked and drawn.
pub const SETTLE: Duration = Duration::from_millis(300);

/// Most Undo steps kept.
const MAX_UNDO: usize = 200;

/// A blank L-system: one line rewritten into a bent one.
pub const BLANK_LSYSTEM: &str = "MyLSystem {\n  Angle 4\n  Axiom F\n  F=F+F-F-F+F\n}\n";

/// The kind of a new rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An L-system (`.l`).
    LSystem,
    /// An iterated function system (`.ifs`).
    Ifs,
}

/// A blank IFS: the Sierpinski triangle's three half-size maps.
pub fn blank_ifs() -> Ifs {
    let rows = [
        [0.5, 0.0, 0.0, 0.5, 0.0, 0.0, 0.33],
        [0.5, 0.0, 0.0, 0.5, 1.0, 0.0, 0.33],
        [0.5, 0.0, 0.0, 0.5, 0.5, 0.866, 0.34],
    ];
    Ifs {
        name: "MyIfs".into(),
        three_d: false,
        maps: rows.iter().map(|r| IfsMap::from_2d(*r)).collect(),
    }
}

/// The rule being edited.
#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    /// An L-system, as the text of its `.l` entry.
    LSystem(String),
    /// An IFS.
    Ifs(Ifs),
}

impl Rule {
    /// The rule as it is written in its file.
    pub fn text(&self) -> String {
        match self {
            Rule::LSystem(t) => t.clone(),
            Rule::Ifs(s) => s.to_text(),
        }
    }

    /// Its file extension.
    pub fn ext(&self) -> &'static str {
        match self {
            Rule::LSystem(_) => "l",
            Rule::Ifs(_) => "ifs",
        }
    }

    /// Its name: the IFS's, or the first entry's of the text.
    pub fn name(&self) -> String {
        match self {
            Rule::LSystem(t) => scan_entries(t)
                .into_iter()
                .next()
                .map_or_else(String::new, |e| e.name),
            Rule::Ifs(s) => s.name.clone(),
        }
    }
}

/// How bad a problem is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// The rule cannot be drawn.
    Error,
    /// Drawn anyway, but something was skipped.
    Warning,
}

/// A problem in an L-system's text, at a range of characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// Characters (not bytes) it covers in the text.
    pub span: std::ops::Range<usize>,
    /// Its line, from 1.
    pub line: usize,
    /// What is wrong.
    pub message: String,
    /// Whether the rule can still be drawn.
    pub severity: Severity,
}

/// What checking an L-system's text found: the system, if it can be drawn,
/// and the problems.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Analysis {
    /// The system, when the text has one.
    pub system: Option<LSystem>,
    /// Problems, in text order.
    pub issues: Vec<Issue>,
}

/// Checks the text of an `.l` entry: its first entry is the rule.
pub fn analyze(text: &str) -> Analysis {
    let Some(entry) = scan_entries(text).into_iter().next() else {
        let len = text.chars().count();
        return Analysis {
            system: None,
            issues: vec![Issue {
                span: 0..len.min(1),
                line: 1,
                message: "Write the rule as `Name { ... }`".into(),
                severity: Severity::Error,
            }],
        };
    };
    let body = text.get(entry.body.clone()).unwrap_or("");
    let parsed = ff_formats::lsys::parse_body(&entry.name, body);
    let lines: Vec<&str> = text.split('\n').collect();
    // The character where each line starts.
    let mut starts = Vec::with_capacity(lines.len());
    let mut at = 0;
    for l in &lines {
        starts.push(at);
        at += l.chars().count() + 1;
    }
    let name_line = entry.pos.line as usize;
    let name_span = |len: usize| {
        let s = starts
            .get(name_line.saturating_sub(1))
            .copied()
            .unwrap_or(0)
            + entry.pos.col.saturating_sub(1) as usize;
        s..s + len.max(1)
    };
    let mut issues = Vec::new();
    for w in &parsed.warnings {
        issues.push(place(
            w,
            &lines,
            &starts,
            entry.body_pos.line as usize,
            || name_span(entry.name.chars().count()),
        ));
    }
    let system = match parsed.system {
        Ok(s) => Some(s),
        Err(e) => {
            // "Name: no axiom": underline the name.
            let message = e.split_once(": ").map_or(e.clone(), |(_, m)| m.to_string());
            let message = match message.as_str() {
                "no axiom" => "There is no Axiom line: write `Axiom F`, the commands to start from",
                "no angle" => "There is no Angle line: write `Angle 6` for turns of 60°",
                other => other,
            }
            .to_string();
            issues.push(Issue {
                span: name_span(entry.name.chars().count()),
                line: name_line,
                message,
                severity: Severity::Error,
            });
            None
        }
    };
    issues.sort_by_key(|i| i.span.start);
    Analysis { system, issues }
}

/// Where a reader's warning ("line 3: `q` is not an L-system item") is in
/// the text: the quoted word on that line of the body, else the line.
fn place(
    warning: &str,
    lines: &[&str],
    starts: &[usize],
    body_line: usize,
    whole: impl Fn() -> std::ops::Range<usize>,
) -> Issue {
    let (line, message) = match warning
        .strip_prefix("line ")
        .and_then(|r| r.split_once(": "))
        .and_then(|(n, m)| n.parse::<usize>().ok().map(|n| (n, m)))
    {
        Some((n, m)) => (Some(body_line + n - 1), m.to_string()),
        None => (None, warning.to_string()),
    };
    let message = capitalize(&message);
    let Some(line) = line.filter(|l| *l >= 1 && *l <= lines.len()) else {
        let span = whole();
        return Issue {
            line: 1,
            span,
            message,
            severity: Severity::Warning,
        };
    };
    let text = lines[line - 1];
    let start = starts[line - 1];
    // The word in backquotes, found in the line (the reader lower-cases).
    let quoted = message.split('`').nth(1).filter(|q| !q.is_empty());
    let lower = text.to_ascii_lowercase();
    let span = match quoted.and_then(|q| lower.find(&q.to_ascii_lowercase()).map(|b| (b, q))) {
        Some((b, q)) => {
            let c = lower[..b].chars().count();
            start + c..start + c + q.chars().count()
        }
        None => {
            let lead = text.chars().take_while(|c| c.is_whitespace()).count();
            let len = text.trim_end().chars().count();
            start + lead..start + len.max(lead + 1)
        }
    };
    Issue {
        span,
        line,
        message,
        severity: Severity::Warning,
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The warning for a map that does not shrink, or none.
pub fn shrink_warning(index: usize, map: &IfsMap) -> Option<String> {
    (map.stretch() >= 1.0).then(|| {
        format!(
            "Map {} does not shrink: the picture will spread out instead of settling",
            index + 1
        )
    })
}

/// Turtle commands, for the panel's reference.
pub const COMMANDS: &[(&str, &str)] = &[
    ("F", "Move forward and draw a line"),
    ("G", "Move forward without drawing"),
    ("D", "Move forward and draw (not rewritten)"),
    ("M", "Move forward without drawing (not rewritten)"),
    ("+", "Turn left by the angle"),
    ("-", "Turn right by the angle"),
    ("|", "Turn around"),
    ("\\n", "Turn left by n degrees"),
    ("/n", "Turn right by n degrees"),
    ("!", "Swap left and right"),
    (
        "@n",
        "Multiply the line length by n (@q: square root, @i: inverse)",
    ),
    ("[", "Remember where the turtle is"),
    ("]", "Go back to where it was remembered"),
    ("Cn", "Use color n"),
    ("<n", "Raise the color by n"),
    (">n", "Lower the color by n"),
];

/// A rule open in the panel.
#[derive(Clone, Debug)]
pub struct RuleBuffer {
    /// The rule as it is now.
    pub rule: Rule,
    /// Its file in My rules, once saved there.
    pub path: Option<PathBuf>,
    /// The entry's name in that file when it was opened or saved.
    pub saved_name: Option<String>,
    /// The text as last saved, to tell unsaved changes.
    pub saved: String,
    /// What the canvas was last given from it.
    pub applied: Option<Drawn>,
}

impl RuleBuffer {
    /// Whether there are unsaved changes.
    pub fn dirty(&self) -> bool {
        self.rule.text() != self.saved
    }

    /// The file name the canvas shows for it.
    fn file(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_name()).map_or_else(
            || format!("{}.{}", self.rule.name(), self.rule.ext()),
            |n| n.to_string_lossy().into_owned(),
        )
    }
}

/// What the panel asks of the app this frame.
#[derive(Debug, Default)]
pub struct RulesOut {
    /// Show this on the canvas; `true` when the edit has settled (Step
    /// mode then draws the whole generation).
    pub apply: Option<(Drawn, bool)>,
    /// A rule was saved in My rules.
    pub saved: bool,
    /// Close the panel.
    pub close: bool,
    /// Copy what is on the canvas into the panel.
    pub copy: bool,
    /// Start a new rule.
    pub new: Option<Kind>,
}

/// The Rules panel's state.
#[derive(Debug, Default)]
pub struct RulesPanel {
    /// The rule being edited.
    pub buffer: Option<RuleBuffer>,
    /// The last check of an L-system's text.
    pub analysis: Analysis,
    /// When the rule last changed, while waiting for it to settle.
    edited_at: Option<Instant>,
    /// The rule before the edits that have not settled yet.
    before: Option<Rule>,
    undo: Vec<Rule>,
    redo: Vec<Rule>,
    /// The IFS map whose copy has handles on the canvas.
    pub selected: usize,
    /// A note under the toolbar (saved, or why not).
    pub status: Option<(String, bool)>,
    /// Whether the panel's text has the keyboard.
    pub focused: bool,
    /// Ask before quitting with unsaved changes.
    pub quitting: bool,
}

impl RulesPanel {
    /// The panel's tab title: the rule's name, with a dot while unsaved.
    pub fn title(&self) -> String {
        match &self.buffer {
            Some(b) if b.dirty() => format!("Rules: {} ●", b.rule.name()),
            Some(b) => format!("Rules: {}", b.rule.name()),
            None => "Rules".into(),
        }
    }

    /// Whether there are unsaved changes.
    pub fn dirty(&self) -> bool {
        self.buffer.as_ref().is_some_and(RuleBuffer::dirty)
    }

    /// Opens `rule` for editing (from `path` in My rules, or a new copy),
    /// and gives it to the canvas.
    pub fn open(&mut self, rule: Rule, path: Option<PathBuf>) -> Option<Drawn> {
        let saved = if path.is_some() {
            rule.text()
        } else {
            String::new()
        };
        let saved_name = path.as_ref().map(|_| rule.name());
        self.buffer = Some(RuleBuffer {
            rule,
            path,
            saved_name,
            saved,
            applied: None,
        });
        self.undo.clear();
        self.redo.clear();
        self.before = None;
        self.edited_at = None;
        self.selected = 0;
        self.status = None;
        self.check();
        self.drawn().inspect(|d| {
            if let Some(b) = &mut self.buffer {
                b.applied = Some(d.clone());
            }
        })
    }

    /// Opens rule `name` of file `path` (in My rules).
    pub fn open_file(&mut self, path: &Path, name: &str) -> Result<Option<Drawn>, String> {
        let text =
            ff_formats::disk::read_text(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let rule = read_rule(path, &text, name)?;
        Ok(self.open(rule, Some(path.to_path_buf())))
    }

    /// A copy of the rule `drawn` (what the canvas shows), named so that
    /// no rule in My rules has its name. Not saved yet.
    pub fn copy_of(&mut self, drawn: &Drawn, dir: Option<&Path>) -> Option<Drawn> {
        let taken = dir.map(|d| mine::names(d, None)).unwrap_or_default();
        let rule = match drawn {
            Drawn::LSystem { system, .. } => {
                let mut s = (**system).clone();
                s.name = mine::unique_name(&s.name, &taken);
                Rule::LSystem(lsystem_text(&s))
            }
            Drawn::Ifs { system, .. } => {
                let mut s = (**system).clone();
                s.name = mine::unique_name(&s.name, &taken);
                Rule::Ifs(s)
            }
            Drawn::Attractor(_) => return None,
        };
        self.open(rule, None)
    }

    /// A new rule of `kind`, named so that no rule in My rules has its
    /// name.
    pub fn new_rule(&mut self, kind: Kind, dir: Option<&Path>) -> Option<Drawn> {
        let taken = dir.map(|d| mine::names(d, None)).unwrap_or_default();
        let rule = match kind {
            Kind::LSystem => {
                let name = mine::unique_name("MyLSystem", &taken);
                Rule::LSystem(BLANK_LSYSTEM.replacen("MyLSystem", &name, 1))
            }
            Kind::Ifs => {
                let mut s = blank_ifs();
                s.name = mine::unique_name("MyIfs", &taken);
                Rule::Ifs(s)
            }
        };
        self.open(rule, None)
    }

    /// Checks an L-system's text.
    fn check(&mut self) {
        self.analysis = match &self.buffer {
            Some(RuleBuffer {
                rule: Rule::LSystem(t),
                ..
            }) => analyze(t),
            _ => Analysis::default(),
        };
    }

    /// What the canvas should show for the rule, if it can be drawn.
    fn drawn(&self) -> Option<Drawn> {
        let b = self.buffer.as_ref()?;
        match &b.rule {
            Rule::LSystem(_) => self.analysis.system.clone().map(|s| Drawn::LSystem {
                system: Arc::new(s),
                file: b.file(),
            }),
            Rule::Ifs(s) => (!s.maps.is_empty()).then(|| Drawn::Ifs {
                system: Arc::new(s.clone()),
                file: b.file(),
            }),
        }
    }

    /// Notes an edit: the rule as it was before it, once per burst of
    /// edits, for Undo.
    fn edited(&mut self, before: Rule, now: Instant) {
        if self.before.is_none() {
            self.before = Some(before);
        }
        self.edited_at = Some(now);
        self.status = None;
    }

    /// The panel's clock: an edit settles [`SETTLE`] after the last
    /// change. Returns the drawing to show, and whether it settled.
    pub fn tick(&mut self, now: Instant) -> Option<(Drawn, bool)> {
        let at = self.edited_at?;
        if now.duration_since(at) < SETTLE {
            return None;
        }
        self.settle()
    }

    /// Ends a burst of edits: one Undo step, and the drawing to show.
    fn settle(&mut self) -> Option<(Drawn, bool)> {
        self.edited_at = None;
        if let Some(before) = self.before.take() {
            if self.buffer.as_ref().is_some_and(|b| b.rule != before) {
                self.undo.push(before);
                if self.undo.len() > MAX_UNDO {
                    self.undo.remove(0);
                }
                self.redo.clear();
            }
        }
        self.check();
        let d = self.drawn()?;
        if let Some(b) = &mut self.buffer {
            b.applied = Some(d.clone());
        }
        Some((d, true))
    }

    /// Changes the rule's text (an L-system), as typing does.
    pub fn set_text(&mut self, text: &str, now: Instant) {
        let Some(b) = &mut self.buffer else { return };
        if let Rule::LSystem(t) = &mut b.rule {
            if t != text {
                let before = Rule::LSystem(std::mem::replace(t, text.to_string()));
                self.edited(before, now);
            }
        }
    }

    /// Replaces IFS map `index` (a table edit, or a handle being dragged
    /// when `done` is false). Returns the drawing to show at once.
    pub fn set_map(
        &mut self,
        index: usize,
        map: IfsMap,
        done: bool,
        now: Instant,
    ) -> Option<(Drawn, bool)> {
        let b = self.buffer.as_mut()?;
        let Rule::Ifs(s) = &mut b.rule else {
            return None;
        };
        if *s.maps.get(index)? == map && !done {
            return None;
        }
        let before = Rule::Ifs(s.clone());
        s.maps[index] = map;
        self.edited(before, now);
        if done {
            return self.settle();
        }
        let d = self.drawn()?;
        if let Some(b) = &mut self.buffer {
            b.applied = Some(d.clone());
        }
        Some((d, false))
    }

    /// Changes the IFS as a whole (adding, removing or copying a map, or
    /// its name), settled at once.
    fn change_ifs(&mut self, f: impl FnOnce(&mut Ifs), now: Instant) -> Option<(Drawn, bool)> {
        let b = self.buffer.as_mut()?;
        let Rule::Ifs(s) = &mut b.rule else {
            return None;
        };
        let before = Rule::Ifs(s.clone());
        f(s);
        if Rule::Ifs(s.clone()) == before {
            return None;
        }
        self.edited(before, now);
        self.settle()
    }

    /// Adds a map (a copy of the selected one, moved aside).
    pub fn add_map(&mut self, now: Instant) -> Option<(Drawn, bool)> {
        let sel = self.selected;
        let out = self.change_ifs(
            |s| {
                if s.maps.len() < MAX_MAPS {
                    let m = s
                        .maps
                        .get(sel)
                        .copied()
                        .unwrap_or(IfsMap::from_2d([0.5, 0.0, 0.0, 0.5, 0.0, 0.0, 0.5]));
                    s.maps.push(m.moved([0.1, 0.1]));
                }
            },
            now,
        );
        if let Some(Rule::Ifs(s)) = self.buffer.as_ref().map(|b| &b.rule) {
            self.selected = s.maps.len().saturating_sub(1);
        }
        out
    }

    /// Removes map `i` (an IFS keeps at least one).
    pub fn delete_map(&mut self, i: usize, now: Instant) -> Option<(Drawn, bool)> {
        let out = self.change_ifs(
            |s| {
                if s.maps.len() > 1 && i < s.maps.len() {
                    s.maps.remove(i);
                }
            },
            now,
        );
        if let Some(Rule::Ifs(s)) = self.buffer.as_ref().map(|b| &b.rule) {
            self.selected = self.selected.min(s.maps.len().saturating_sub(1));
        }
        out
    }

    /// Adds a copy of map `i` right after it.
    pub fn duplicate_map(&mut self, i: usize, now: Instant) -> Option<(Drawn, bool)> {
        self.change_ifs(
            |s| {
                if s.maps.len() < MAX_MAPS {
                    if let Some(m) = s.maps.get(i).copied() {
                        s.maps.insert(i + 1, m);
                    }
                }
            },
            now,
        )
    }

    /// Back to the rule before the last settled edit.
    pub fn undo(&mut self) -> Option<(Drawn, bool)> {
        self.settle();
        let prev = self.undo.pop()?;
        let b = self.buffer.as_mut()?;
        self.redo.push(std::mem::replace(&mut b.rule, prev));
        self.after_history()
    }

    /// Forward again after an Undo.
    pub fn redo(&mut self) -> Option<(Drawn, bool)> {
        let next = self.redo.pop()?;
        let b = self.buffer.as_mut()?;
        self.undo.push(std::mem::replace(&mut b.rule, next));
        self.after_history()
    }

    fn after_history(&mut self) -> Option<(Drawn, bool)> {
        if let Some(Rule::Ifs(s)) = self.buffer.as_ref().map(|b| &b.rule) {
            self.selected = self.selected.min(s.maps.len().saturating_sub(1));
        }
        self.check();
        let d = self.drawn()?;
        if let Some(b) = &mut self.buffer {
            b.applied = Some(d.clone());
        }
        Some((d, true))
    }

    /// Whether Undo and Redo have anything.
    pub fn can_undo(&self) -> (bool, bool) {
        (
            !self.undo.is_empty() || self.before.is_some(),
            !self.redo.is_empty(),
        )
    }

    /// Follows the canvas: when it shows the rule's name with other
    /// contents (the app's Undo went back), the panel takes them, so the
    /// two never disagree.
    pub fn follow(&mut self, drawn: Option<&Drawn>) {
        let Some(b) = &mut self.buffer else { return };
        let Some(d) = drawn else { return };
        if b.applied.as_ref() == Some(d) || self.edited_at.is_some() {
            return;
        }
        let name = b.rule.name();
        match (d, &mut b.rule) {
            (Drawn::LSystem { system, .. }, Rule::LSystem(text))
                if system.name.eq_ignore_ascii_case(&name) =>
            {
                if analyze(text).system.as_ref() != Some(&**system) {
                    *text = lsystem_text(system);
                }
            }
            (Drawn::Ifs { system, .. }, Rule::Ifs(s))
                if system.name.eq_ignore_ascii_case(&name) =>
            {
                *s = (**system).clone();
            }
            _ => return,
        }
        b.applied = Some(d.clone());
        self.check();
    }

    /// Whether the canvas shows the rule being edited.
    pub fn on_canvas(&self, drawn: Option<&Drawn>) -> bool {
        match (&self.buffer, drawn) {
            (Some(b), Some(d)) => b.applied.as_ref() == Some(d),
            _ => false,
        }
    }

    /// The IFS being edited, if any.
    pub fn ifs(&self) -> Option<&Ifs> {
        match self.buffer.as_ref().map(|b| &b.rule) {
            Some(Rule::Ifs(s)) => Some(s),
            _ => None,
        }
    }

    /// Saves the rule in My rules (`dir`): in place when it is a file
    /// there, else as a new file named after it. Files elsewhere are never
    /// written.
    pub fn save(&mut self, dir: Option<&Path>) -> Result<PathBuf, String> {
        let dir = dir.ok_or("There is no settings folder to keep My rules in")?;
        if let Some(Rule::LSystem(_)) = self.buffer.as_ref().map(|b| &b.rule) {
            self.check();
            if self.analysis.system.is_none() {
                return Err("Fix the underlined problem first: this rule cannot be drawn".into());
            }
        }
        let b = self.buffer.as_mut().ok_or("Nothing to save")?;
        let name = b.rule.name();
        let entry = b.rule.text();
        let path = match &b.path {
            Some(p) if mine::inside(dir, p) => p.clone(),
            _ => mine::new_file(dir, &name, b.rule.ext()),
        };
        // Other entries in the file (written by hand) are kept.
        let existing = std::fs::read_to_string(&path).unwrap_or_default();
        let text = match (&b.saved_name, existing.trim().is_empty()) {
            (Some(old), false) => {
                ff_formats::save::upsert_entry(&existing, None, old, entry.trim())
            }
            _ => entry.clone(),
        };
        mine::write(dir, &path, &text)?;
        b.path = Some(path.clone());
        b.saved_name = Some(name);
        b.saved = entry;
        // The canvas's file name follows the file.
        b.applied = None;
        Ok(path)
    }

    /// Ends a burst of edits now (before saving, or leaving).
    pub fn flush(&mut self) -> Option<(Drawn, bool)> {
        self.edited_at?;
        self.settle()
    }

    /// The panel. `canvas` is what the canvas shows; `dir` is My rules.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        canvas: Option<&Drawn>,
        dir: Option<&Path>,
        now: Instant,
    ) -> RulesOut {
        let mut out = RulesOut::default();
        self.toolbar_ui(ui, canvas, dir, &mut out);
        if let Some((text, ok)) = &self.status {
            let color = if *ok { ok_color(ui) } else { error_color(ui) };
            ui.label(RichText::new(text).color(color).small());
        }
        ui.separator();
        if self.buffer.is_none() {
            self.start_ui(ui, canvas, &mut out);
            return out;
        }
        if !self.on_canvas(canvas) && self.edited_at.is_none() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("The canvas shows another picture.").weak());
                if ui.button("Show this rule").clicked() {
                    out.apply = self.drawn().map(|d| {
                        if let Some(b) = &mut self.buffer {
                            b.applied = Some(d.clone());
                        }
                        (d, true)
                    });
                }
            });
        }
        let is_ifs = self.ifs().is_some();
        if is_ifs {
            if let Some(a) = self.ifs_ui(ui, now) {
                out.apply = Some(a);
            }
        } else {
            self.lsystem_ui(ui, now);
        }
        if out.apply.is_none() {
            out.apply = self.tick(now);
        }
        if self.edited_at.is_some() {
            ui.ctx().request_repaint_after(SETTLE);
        }
        out
    }

    fn toolbar_ui(
        &mut self,
        ui: &mut egui::Ui,
        canvas: Option<&Drawn>,
        dir: Option<&Path>,
        out: &mut RulesOut,
    ) {
        ui.horizontal_wrapped(|ui| {
            if self.buffer.is_some() {
                let dirty = self.dirty();
                let save = ui
                    .add_enabled(
                        dirty || self.buffer.as_ref().is_some_and(|b| b.path.is_none()),
                        egui::Button::new("💾 Save"),
                    )
                    .on_hover_text("Save in My rules (Cmd/Ctrl+S in the panel)");
                crate::demo::anchors::record(ui.ctx(), "rules:save", save.rect);
                let keys = ui.input(|i| {
                    i.modifiers.command && i.key_pressed(egui::Key::S) && !i.modifiers.shift
                });
                if save.clicked() || (keys && self.focused) {
                    self.save_now(dir, out);
                }
                let (u, r) = self.can_undo();
                if ui
                    .add_enabled(u, egui::Button::new("⟲"))
                    .on_hover_text("Undo the last change to the rule")
                    .clicked()
                {
                    out.apply = self.undo();
                }
                if ui
                    .add_enabled(r, egui::Button::new("⟳"))
                    .on_hover_text("Redo")
                    .clicked()
                {
                    out.apply = self.redo();
                }
            }
            ui.menu_button("➕ New", |ui| {
                if ui
                    .button("L-system")
                    .on_hover_text("Start from a line that bends")
                    .clicked()
                {
                    out.new = Some(Kind::LSystem);
                    ui.close();
                }
                if ui
                    .button("IFS")
                    .on_hover_text("Start from the Sierpinski triangle's three maps")
                    .clicked()
                {
                    out.new = Some(Kind::Ifs);
                    ui.close();
                }
            });
            let copyable = matches!(canvas, Some(Drawn::LSystem { .. } | Drawn::Ifs { .. }));
            if copyable
                && !self.on_canvas(canvas)
                && ui
                    .button("Edit a copy")
                    .on_hover_text(
                        "Copy the L-system or IFS on the canvas into My rules and edit it",
                    )
                    .clicked()
            {
                out.copy = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button("✕ Close")
                    .on_hover_text("Hide the Rules panel; your rule stays open (Cmd/Ctrl+Shift+Y)")
                    .clicked()
                {
                    out.close = true;
                }
            });
        });
    }

    fn save_now(&mut self, dir: Option<&Path>, out: &mut RulesOut) {
        if let Some(a) = self.flush() {
            out.apply = Some(a);
        }
        match self.save(dir) {
            Ok(path) => {
                let name = path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                self.status = Some((format!("Saved as {name} in My rules"), true));
                out.saved = true;
                // The canvas shows it under its file's name.
                out.apply = self.drawn().map(|d| {
                    if let Some(b) = &mut self.buffer {
                        b.applied = Some(d.clone());
                    }
                    (d, true)
                });
            }
            Err(e) => self.status = Some((e, false)),
        }
    }

    /// With nothing open: what the panel is for, and how to start.
    fn start_ui(&mut self, ui: &mut egui::Ui, canvas: Option<&Drawn>, out: &mut RulesOut) {
        ui.heading("Play with the rules");
        ui.label(
            "Change an L-system's rules or an IFS's maps and watch the picture change. \
             Press G for Step mode to see each step of the rule.",
        );
        ui.add_space(6.0);
        let name = match canvas {
            Some(Drawn::LSystem { system, .. }) => Some(system.name.clone()),
            Some(Drawn::Ifs { system, .. }) => Some(system.name.clone()),
            _ => None,
        };
        if let Some(name) = name {
            if ui.button(format!("Edit a copy of {name}")).clicked() {
                out.copy = true;
            }
        }
        ui.horizontal(|ui| {
            if ui.button("New L-system").clicked() {
                out.new = Some(Kind::LSystem);
            }
            if ui.button("New IFS").clicked() {
                out.new = Some(Kind::Ifs);
            }
        });
        ui.label(
            RichText::new(
                "Or right-click an L-system or IFS in the Library and choose Edit a copy. \
                 Saved rules are listed under My rules.",
            )
            .weak()
            .small(),
        );
    }

    fn lsystem_ui(&mut self, ui: &mut egui::Ui, now: Instant) {
        let Some(Rule::LSystem(text)) = self.buffer.as_ref().map(|b| &b.rule) else {
            return;
        };
        let mut text = text.clone();
        let issues = self.analysis.issues.clone();
        // Problems first, so they stay in view under a long text.
        for issue in &issues {
            let color = match issue.severity {
                Severity::Error => error_color(ui),
                Severity::Warning => warning_color(ui),
            };
            ui.label(
                RichText::new(format!("Line {}: {}", issue.line, issue.message))
                    .color(color)
                    .small(),
            );
        }
        if issues.iter().any(|i| i.severity == Severity::Error) {
            ui.label(
                RichText::new("The canvas keeps the last drawing that worked.")
                    .weak()
                    .small(),
            );
        }
        let font = 13.0;
        let row = ui.fonts_mut(|f| f.row_height(&egui::FontId::monospace(font)));
        let rows = ((ui.available_height() - 140.0) / row).clamp(6.0, 40.0) as usize;
        let dark = ui.visuals().dark_mode;
        let (output, _) = CodeEditor::default()
            .id_source("rules-editor")
            .with_rows(rows)
            .with_fontsize(font)
            .with_theme(crate::formula::syntax::theme(dark))
            .with_numlines(true)
            .with_clickable_links(false)
            .vscroll(true)
            .show(ui, &mut text, &lsystem_syntax());
        let response = &output.response.response;
        self.focused = response.has_focus();
        crate::demo::anchors::record(ui.ctx(), "rules:text", response.rect);
        // Underlines from the last check, clamped while it lags typing.
        let len = text.chars().count();
        let painter = ui.painter().with_clip_rect(output.text_clip_rect);
        let to_screen = |i: usize| {
            output
                .galley
                .pos_from_cursor(egui::text::CCursor::new(i.min(len)))
                .translate(output.galley_pos.to_vec2())
        };
        for issue in &issues {
            let color = match issue.severity {
                Severity::Error => error_color(ui),
                Severity::Warning => warning_color(ui),
            };
            let (a, b) = (issue.span.start.min(len), issue.span.end.min(len));
            let start = to_screen(a);
            let mut end = to_screen(b.max(a));
            if b <= a || (end.min.y - start.min.y).abs() > 1.0 {
                end = start.translate(egui::vec2(font * 0.6, 0.0));
            }
            crate::formula::squiggle(&painter, start.left_bottom(), end.min.x, color);
        }
        // Hover: the problem under the pointer, or the command's meaning.
        if let Some(p) = response.hover_pos() {
            let at = output.galley.cursor_from_pos(p - output.galley_pos).index.0;
            let issue = issues
                .iter()
                .find(|i| i.span.start <= at && at < i.span.end.max(i.span.start + 1));
            let help = match issue {
                Some(i) => Some(i.message.clone()),
                None => text
                    .chars()
                    .nth(at)
                    .and_then(command_help)
                    .map(str::to_string),
            };
            if let Some(help) = help {
                let delay = ui.style().interaction.tooltip_delay;
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f32(delay + 0.05));
                response.clone().on_hover_ui_at_pointer(|ui| {
                    ui.label(help);
                });
            }
        }
        egui::CollapsingHeader::new("Turtle commands")
            .default_open(false)
            .show(ui, |ui| {
                egui::Grid::new("rules-commands")
                    .num_columns(2)
                    .show(ui, |ui| {
                        for (c, help) in COMMANDS {
                            ui.label(RichText::new(*c).monospace().strong());
                            ui.label(*help);
                            ui.end_row();
                        }
                    });
                ui.label(
                    RichText::new(
                        "Any other letter is a symbol that rules can rewrite (X=F[+X]F). \
                         Angle n turns by 360/n degrees.",
                    )
                    .weak()
                    .small(),
                );
            });
        self.set_text(&text, now);
    }

    /// The IFS's name and map table. Returns a drawing to show at once.
    fn ifs_ui(&mut self, ui: &mut egui::Ui, now: Instant) -> Option<(Drawn, bool)> {
        let mut apply = None;
        let s = self.ifs()?.clone();
        let mut name = s.name.clone();
        ui.horizontal(|ui| {
            ui.label("Name");
            let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(160.0));
            self.focused = r.has_focus();
        });
        if name != s.name && !name.trim().is_empty() {
            let clean: String = name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if !clean.is_empty() {
                apply = self.change_ifs(|s| s.name = clean, now);
            }
        }
        ui.label(
            RichText::new(
                "Each map shrinks the whole picture into one copy: x' = a x + b y + e, \
                 y' = c x + d y + f. In Step mode (G), drag a copy's box on the canvas: \
                 inside moves it, a corner turns and resizes it, a side's middle stretches it.",
            )
            .weak()
            .small(),
        );
        let three_d = s.three_d;
        let labels: &[&str] = if three_d {
            &[
                "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "w",
            ]
        } else {
            &["a", "b", "c", "d", "e", "f", "w"]
        };
        let mut edit: Option<(usize, IfsMap, bool)> = None;
        let mut delete = None;
        let mut duplicate = None;
        // Each map: its name and buttons, then four numbers to a row, each
        // with its letter, so a map fits a narrow panel: a b c d, then e f
        // and the weight (w).
        const PER_ROW: usize = 4;
        let cell = egui::vec2(62.0, ui.spacing().interact_size.y);
        egui::ScrollArea::vertical()
            .id_salt("rules-maps")
            .max_height((ui.available_height() - 60.0).max(120.0))
            .show(ui, |ui| {
                for (i, map) in s.maps.iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    let mut v = values(map, three_d);
                    let mut changed = false;
                    let mut released = false;
                    let rows = v.len().div_ceil(PER_ROW);
                    let mut cells = v.iter_mut().zip(labels.iter()).enumerate();
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(self.selected == i, format!("Map {}", i + 1))
                            .on_hover_text("Select it: its copy gets the handles on the canvas")
                            .clicked()
                        {
                            self.selected = i;
                        }
                        if ui
                            .small_button("⧉")
                            .on_hover_text("Duplicate this map")
                            .clicked()
                        {
                            duplicate = Some(i);
                        }
                        if ui
                            .add_enabled(s.maps.len() > 1, egui::Button::new("🗑").small())
                            .on_hover_text("Delete this map")
                            .clicked()
                        {
                            delete = Some(i);
                        }
                    });
                    for _ in 0..rows {
                        ui.horizontal(|ui| {
                            for (k, (x, l)) in cells.by_ref().take(PER_ROW) {
                                let weight = k + 1 == labels.len();
                                let r = ui.add_sized(
                                    cell,
                                    egui::DragValue::new(x)
                                        .speed(0.005)
                                        .max_decimals(4)
                                        .min_decimals(2)
                                        .prefix(format!("{l} ")),
                                );
                                let r = if weight {
                                    r.on_hover_text(
                                        "Weight: how often the chaos game picks the map. \
                                         Weights change only the points view and how dense \
                                         the picture is, never the copies",
                                    )
                                } else {
                                    r
                                };
                                changed |= r.changed();
                                released |= r.drag_stopped() || r.lost_focus();
                            }
                        });
                    }
                    if changed || released {
                        edit = Some((i, from_values(&v, three_d), released && !changed));
                    }
                }
            });
        for (i, map) in s.maps.iter().enumerate() {
            if let Some(w) = shrink_warning(i, map) {
                ui.label(RichText::new(w).color(warning_color(ui)).small());
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(s.maps.len() < MAX_MAPS, egui::Button::new("➕ Add map"))
                .clicked()
            {
                apply = self.add_map(now);
            }
            ui.separator();
            ui.label(format!("Map {}:", self.selected + 1));
            let start = crate::step::start_box_of(&s);
            if let Some(map) = s.maps.get(self.selected).copied() {
                if ui.button("⇋ Flip left-right").clicked() {
                    apply = self.set_map(self.selected, map.flipped(&start, true), true, now);
                }
                if ui.button("⇅ Flip up-down").clicked() {
                    apply = self.set_map(self.selected, map.flipped(&start, false), true, now);
                }
            }
        });
        if let Some((i, map, done)) = edit {
            if let Some(a) = self.set_map(i, map, done, now) {
                apply = Some(a);
            }
        }
        if let Some(i) = duplicate {
            apply = self.duplicate_map(i, now);
        }
        if let Some(i) = delete {
            apply = self.delete_map(i, now);
        }
        apply
    }
}

/// A map's numbers as the table shows them (without the weight first).
fn values(m: &IfsMap, three_d: bool) -> Vec<f64> {
    let mut v = if three_d {
        let mut r: Vec<f64> = m.m.iter().flatten().copied().collect();
        r.extend_from_slice(&m.t);
        r
    } else {
        vec![m.m[0][0], m.m[0][1], m.m[1][0], m.m[1][1], m.t[0], m.t[1]]
    };
    v.push(m.p);
    v
}

fn from_values(v: &[f64], three_d: bool) -> IfsMap {
    let clean = |x: f64| if x.is_finite() { x } else { 0.0 };
    if three_d {
        IfsMap::from_3d(std::array::from_fn(|i| {
            clean(v.get(i).copied().unwrap_or(0.0))
        }))
    } else {
        IfsMap::from_2d(std::array::from_fn(|i| {
            clean(v.get(i).copied().unwrap_or(0.0))
        }))
    }
}

/// What turtle command `c` does, for hover help.
pub fn command_help(c: char) -> Option<&'static str> {
    let key = match c.to_ascii_uppercase() {
        '\\' => "\\n",
        '/' => "/n",
        '@' => "@n",
        'C' => "Cn",
        '<' => "<n",
        '>' => ">n",
        other => {
            let s: &'static str = match other {
                'F' => "F",
                'G' => "G",
                'D' => "D",
                'M' => "M",
                '+' => "+",
                '-' => "-",
                '|' => "|",
                '!' => "!",
                '[' => "[",
                ']' => "]",
                _ => return None,
            };
            s
        }
    };
    COMMANDS.iter().find(|(k, _)| *k == key).map(|(_, h)| *h)
}

/// An L-system written the way people write `.l` files: `Angle`, `Axiom`
/// and the commands in capitals (the reader ignores case).
pub fn lsystem_text(system: &LSystem) -> String {
    let mut out = String::new();
    for (i, line) in system.to_text().lines().enumerate() {
        let t = line.trim_start();
        let lead = &line[..line.len() - t.len()];
        let fixed = if i == 0 || t == "}" {
            line.to_string()
        } else if let Some(v) = t.strip_prefix("angle ") {
            format!("{lead}Angle {v}")
        } else if let Some(v) = t.strip_prefix("axiom ") {
            format!("{lead}Axiom {}", v.to_ascii_uppercase())
        } else {
            format!("{lead}{}", t.to_ascii_uppercase())
        };
        out.push_str(&fixed);
        out.push('\n');
    }
    out
}

/// Reads rule `name` from a file's text, as `.l` or `.ifs` by its
/// extension. An `.l` rule keeps its text as written.
pub fn read_rule(path: &Path, text: &str, name: &str) -> Result<Rule, String> {
    let ifs = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ifs"));
    let entry = scan_entries(text)
        .into_iter()
        .find(|e| e.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("no `{name}` in {}", path.display()))?;
    if ifs {
        let parsed =
            ff_formats::ifs::parse_body(&entry.name, &entry.header, &text[entry.body.clone()]);
        parsed.system.map(Rule::Ifs)
    } else {
        let mut t = text[entry.span.clone()].to_string();
        t.push('\n');
        Ok(Rule::LSystem(t))
    }
}

/// The `.l` language for the editor: its two keywords and `;` comments.
fn lsystem_syntax() -> Syntax {
    Syntax::new("lsystem")
        .with_comment(";")
        .with_comment_multiline(["\u{1}\u{2}", "\u{2}\u{1}"])
        .with_quotes(std::collections::BTreeSet::<char>::new())
        .with_hyperlinks(std::collections::BTreeSet::<&'static str>::new())
        .with_case_sensitive(false)
        .with_keywords(["ANGLE", "AXIOM"])
}

pub(crate) fn error_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(255, 110, 100)
    } else {
        Color32::from_rgb(200, 40, 30)
    }
}

pub(crate) fn warning_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(240, 190, 80)
    } else {
        Color32::from_rgb(160, 110, 0)
    }
}

fn ok_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(120, 200, 130)
    } else {
        Color32::from_rgb(30, 130, 50)
    }
}

#[cfg(test)]
mod tests;
