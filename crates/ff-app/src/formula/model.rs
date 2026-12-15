// SPDX-License-Identifier: GPL-3.0-or-later

//! What the formula editor knows about its text, without any drawing: the
//! formulas in it, which one the preview shows, and what is wrong where.
//! Kept apart from the panel so tests (and the fuzzer) can run it alone.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use ff_core::ir::{Program, Stmt, VarKind};
use ff_formula::{vocab, FormulaError, FrmFile, Pos, FRACTINT_NAME_LEN};

/// How bad an [`Issue`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// The formula does not compile; the preview keeps the last good one.
    Error,
    /// It compiles, but something looks unintended.
    Warning,
}

/// Something to underline in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// Error or warning.
    pub severity: Severity,
    /// What to underline, in characters (not bytes) of the text.
    pub span: Range<usize>,
    /// Line and column, from 1, for the message strip.
    pub pos: Pos,
    /// What is wrong.
    pub message: String,
    /// A word to put in place of the underlined one ("did you mean").
    pub fix: Option<String>,
}

/// A formula file open in the editor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Buffer {
    /// The text being edited.
    pub text: String,
    /// The file in My formulas it is saved to; `None` until the first save.
    pub path: Option<PathBuf>,
    /// The text as last saved (or loaded), to tell whether it changed.
    pub saved: String,
    /// The formula to show first.
    pub entry: Option<String>,
    /// The first preview keeps the canvas's view and parameters (a copy of
    /// what is on the canvas), instead of the formula's default view.
    pub keep_view: bool,
    /// What a copy does differently from its original.
    pub notes: Vec<String>,
}

impl Buffer {
    /// A new, unsaved file with `text`, not changed yet.
    pub fn new(text: String, entry: Option<String>) -> Self {
        Self {
            saved: text.clone(),
            text,
            entry,
            ..Self::default()
        }
    }

    /// Whether the text changed since it was saved, loaded or made (an
    /// untouched template or copy has nothing to lose).
    pub fn dirty(&self) -> bool {
        self.text != self.saved
    }

    /// The file name to show, or the formula's name while it is not saved.
    pub fn title(&self) -> String {
        match self.path.as_ref().and_then(|p| p.file_name()) {
            Some(n) => n.to_string_lossy().into_owned(),
            None => format!(
                "{} (not saved)",
                self.entry.as_deref().unwrap_or("New formula")
            ),
        }
    }
}

/// The text, read.
#[derive(Clone, Debug)]
pub struct Analysis {
    /// The formulas in the text.
    pub file: FrmFile,
    /// The formula the preview shows.
    pub current: Option<usize>,
    /// It compiled, or why not.
    pub program: Option<Result<Arc<Program>, FormulaError>>,
    /// Errors first, then warnings, each in text order.
    pub issues: Vec<Issue>,
}

impl Analysis {
    /// The formula the preview shows, and its definition as written.
    pub fn current_definition(&self) -> Option<(&str, &str)> {
        let e = &self.file.entries[self.current?];
        Some((e.name.as_str(), self.file.definition(e)))
    }

    /// The first error, if any.
    pub fn error(&self) -> Option<&Issue> {
        self.issues.iter().find(|i| i.severity == Severity::Error)
    }
}

/// Character index of a line and column (both from 1) in `text`, clamped
/// to the text.
pub fn char_index(text: &str, pos: Pos) -> usize {
    let mut line = 1;
    let mut col = 1;
    for (i, c) in text.chars().enumerate() {
        if line == pos.line && col >= pos.col {
            return i;
        }
        if c == '\n' {
            if line == pos.line {
                return i;
            }
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    text.chars().count()
}

/// Line and column (from 1) of a character index.
pub fn line_col(text: &str, index: usize) -> Pos {
    let mut pos = Pos::START;
    for c in text.chars().take(index) {
        if c == '\n' {
            pos.line += 1;
            pos.col = 1;
        } else {
            pos.col += 1;
        }
    }
    pos
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The word (or single character) to underline at character `start`.
pub fn token_span(text: &str, start: usize) -> Range<usize> {
    let chars: Vec<char> = text.chars().collect();
    let start = start.min(chars.len());
    let mut end = start;
    while end < chars.len() && is_word_char(chars[end]) {
        end += 1;
    }
    if end == start && start < chars.len() && chars[start] != '\n' {
        end += 1;
    }
    start..end
}

/// The word around character `index`, and where it is.
pub fn word_at(text: &str, index: usize) -> Option<(String, Range<usize>)> {
    let chars: Vec<char> = text.chars().collect();
    if index > chars.len() {
        return None;
    }
    let mut start = index;
    while start > 0 && is_word_char(chars[start - 1]) {
        start -= 1;
    }
    let mut end = index;
    while end < chars.len() && is_word_char(chars[end]) {
        end += 1;
    }
    if start == end {
        return None;
    }
    // Not inside a comment.
    let line_start = chars[..start]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |i| i + 1);
    if chars[line_start..start].contains(&';') {
        return None;
    }
    Some((chars[start..end].iter().collect(), start..end))
}

fn byte_to_char(text: &str, byte: usize) -> usize {
    text.get(..byte.min(text.len()))
        .map_or_else(|| text.chars().count(), |s| s.chars().count())
}

fn char_to_byte(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(b, _)| b)
}

/// The suggestion in a "did you mean `x`?" message.
fn fix_in(message: &str) -> Option<String> {
    let rest = message.split("did you mean `").nth(1)?;
    Some(rest.split('`').next()?.to_string())
}

/// The first place `word` is written in `text[range]` (bytes), outside
/// comments, as a character span.
fn find_word(text: &str, range: Range<usize>, word: &str) -> Option<Range<usize>> {
    let part = text.get(range.clone())?;
    let mut in_comment = false;
    let mut start: Option<usize> = None;
    for (b, c) in part
        .char_indices()
        .chain(std::iter::once((part.len(), '\n')))
    {
        if in_comment {
            in_comment = c != '\n';
            continue;
        }
        if is_word_char(c) {
            start.get_or_insert(b);
            continue;
        }
        if let Some(s) = start.take() {
            if part[s..b].eq_ignore_ascii_case(word) {
                let first = byte_to_char(text, range.start + s);
                return Some(first..first + word.chars().count());
            }
        }
        in_comment = c == ';';
    }
    None
}

/// User variables that are read but never set, when their name is close
/// to a predefined one (`pixle` for `pixel`): (name, suggestion).
fn unset_lookalikes(program: &Program) -> Vec<(String, &'static str)> {
    let mut stored = vec![false; program.vars.len()];
    let mut mark = |s: &Stmt| {
        if let Stmt::Store(v, _) = s {
            stored[usize::from(v.0)] = true;
        }
    };
    program.init.walk(&mut mark);
    program.body.walk(&mut mark);
    program
        .vars
        .iter()
        .zip(&stored)
        .filter(|(v, &s)| v.kind == VarKind::User && !s)
        .filter_map(|(v, _)| vocab::suggest_variable(&v.name).map(|s| (v.name.clone(), s)))
        .collect()
}

/// Reads `text`: its formulas, the one to preview (the one holding the
/// cursor, else the one called `preferred`, else the first), and what is
/// wrong. `others` are formula names in the other files of My formulas,
/// with their file names, to flag a name used twice.
pub fn analyse(
    text: &str,
    cursor: Option<usize>,
    preferred: Option<&str>,
    others: &[(String, String)],
) -> Analysis {
    let file = FrmFile::parse(Some("editor"), text);
    let mut issues = Vec::new();
    let cursor_byte = cursor.map(|c| char_to_byte(text, c));
    let current = cursor_byte
        .and_then(|b| {
            file.entries.iter().position(|e| {
                e.source.span.start <= b
                    && (b < e.source.span.end || (b == e.source.span.end && b == text.len()))
            })
        })
        .or_else(|| preferred.and_then(|n| file.entries.iter().position(|e| e.name == n)))
        .or(if file.entries.is_empty() {
            None
        } else {
            Some(0)
        });
    if file.entries.is_empty() {
        issues.push(Issue {
            severity: Severity::Error,
            span: 0..0,
            pos: Pos::START,
            message: "No formula yet: write a name, then the formula between { and }.".into(),
            fix: None,
        });
    }
    let mut program = None;
    for (k, entry) in file.entries.iter().enumerate() {
        let result = file.compile(entry).map(Arc::new);
        match &result {
            Err(e) => {
                let at = char_index(text, e.pos);
                issues.push(Issue {
                    severity: Severity::Error,
                    span: token_span(text, at),
                    pos: e.pos,
                    message: if file.entries.len() > 1 {
                        format!("{}: {}", entry.name, e.message)
                    } else {
                        e.message.clone()
                    },
                    fix: fix_in(&e.message),
                });
            }
            Ok(p) => {
                for (name, suggestion) in unset_lookalikes(p) {
                    if let Some(span) = find_word(text, entry.source.span.clone(), &name) {
                        issues.push(Issue {
                            severity: Severity::Warning,
                            pos: line_col(text, span.start),
                            span,
                            message: format!(
                                "`{name}` is never set, so it is always 0; did you mean `{suggestion}`?"
                            ),
                            fix: Some(suggestion.to_string()),
                        });
                    }
                }
            }
        }
        if Some(k) == current {
            program = Some(result);
        }
        let name_span = || {
            let start = byte_to_char(text, entry.source.span.start);
            start..start + entry.name.chars().count()
        };
        let short = |s: &str| -> String {
            s.chars()
                .take(FRACTINT_NAME_LEN)
                .collect::<String>()
                .to_ascii_lowercase()
        };
        if let Some(tag) = &entry.unknown_symmetry {
            if tag != "(" {
                issues.push(Issue {
                    severity: Severity::Warning,
                    span: name_span(),
                    pos: entry.source.pos,
                    message: format!(
                        "`{tag}` is not a symmetry Fractint knows, so the image is drawn without symmetry"
                    ),
                    fix: None,
                });
            }
        }
        if entry.name.chars().count() > FRACTINT_NAME_LEN {
            issues.push(Issue {
                severity: Severity::Warning,
                span: name_span(),
                pos: entry.source.pos,
                message: format!(
                    "Fractint reads only the first {FRACTINT_NAME_LEN} characters of a name: `{}`",
                    entry
                        .name
                        .chars()
                        .take(FRACTINT_NAME_LEN)
                        .collect::<String>()
                ),
                fix: None,
            });
        }
        if file.entries[..k]
            .iter()
            .any(|e| short(&e.name) == short(&entry.name))
        {
            issues.push(Issue {
                severity: Severity::Error,
                span: name_span(),
                pos: entry.source.pos,
                message: format!(
                    "another formula in this file is also called `{}`; rename one",
                    entry.name
                ),
                fix: None,
            });
        } else if let Some((_, other_file)) =
            others.iter().find(|(n, _)| short(n) == short(&entry.name))
        {
            issues.push(Issue {
                severity: Severity::Warning,
                span: name_span(),
                pos: entry.source.pos,
                message: format!(
                    "My formulas already has a `{}` (in {other_file}); saved images will find the first one",
                    entry.name
                ),
                fix: None,
            });
        }
    }
    issues.sort_by_key(|i| (i.severity, i.span.start));
    Analysis {
        file,
        current,
        program,
        issues,
    }
}

/// `text` with the characters in `span` replaced by `with`.
pub fn replace_span(text: &str, span: Range<usize>, with: &str) -> String {
    let a = char_to_byte(text, span.start);
    let b = char_to_byte(text, span.end);
    format!("{}{with}{}", &text[..a], &text[b..])
}

/// Character index where formula `name` starts, if it is in `text`.
pub fn entry_start(text: &str, name: &str) -> Option<usize> {
    let file = FrmFile::parse(None, text);
    let e = file.find(name)?;
    Some(byte_to_char(text, e.source.span.start))
}
