// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// Copyright (C) 2026 Fractal Forge contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Fractint formulas: `.frm` files to IR, and the CPU interpreter.
//!
//! * [`FrmFile`] lists the entries of a `.frm` file and compiles them to
//!   [`ff_core::Program`]s. Errors carry the file, entry, line and column.
//! * [`builtins`] defines Fractint's classic fractal types (mandel, julia,
//!   lambda, newton and the rest) as formulas in the same IR, so one GPU path
//!   runs them all.
//! * [`interp`] runs programs on the CPU in `f32` or `f64`; it is the oracle the
//!   GPU code is tested against.
//! * [`cmath`] defines the complex functions with Fractint's semantics.
//! * [`source`] splits Fractint-style files into entries (shared with the `.par`
//!   reader).

pub mod builtins;
pub mod classic;
pub mod cmath;
pub mod fmath;
pub mod interp;
mod lexer;
mod parse;
pub mod source;
pub mod templates;
#[doc(hidden)]
pub mod testgen;
pub mod vocab;

use std::fmt;

use ff_core::ir::{Program, Symmetry};

pub use builtins::{BuiltinType, BUILTIN_TYPES};
pub use interp::{Interpreter, PixelInput, PixelOutcome, Walk};
pub use lexer::function_names;

/// A position in a file: 1-based line and column (columns count characters).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    /// Line, from 1.
    pub line: u32,
    /// Column, from 1.
    pub col: u32,
}

impl Pos {
    /// Line 1, column 1.
    pub const START: Pos = Pos { line: 1, col: 1 };
}

/// A formula that could not be compiled, with where and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormulaError {
    /// What is wrong.
    pub message: String,
    /// Where (in the file the formula came from).
    pub pos: Pos,
    /// The formula's name, when known.
    pub entry: Option<String>,
    /// The file name, when known.
    pub file: Option<String>,
}

impl FormulaError {
    /// An error at `pos`.
    pub fn at(pos: Pos, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            pos,
            entry: None,
            file: None,
        }
    }

    fn located(mut self, file: Option<&str>, entry: &str) -> Self {
        self.file = file.map(str::to_string);
        self.entry = Some(entry.to_string());
        self
    }
}

impl fmt::Display for FormulaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{file}:")?;
        }
        write!(f, "{}:{}: ", self.pos.line, self.pos.col)?;
        if let Some(entry) = &self.entry {
            write!(f, "in `{entry}`: ")?;
        }
        f.write_str(&self.message)
    }
}

impl std::error::Error for FormulaError {}

/// Fractint matched formula names on their first 18 characters only, and `.par`
/// files store names cut to that length.
pub const FRACTINT_NAME_LEN: usize = 18;

/// One formula entry of a `.frm` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormulaEntry {
    /// The formula name as written.
    pub name: String,
    /// The symmetry tag (`NOSYM` when absent or not recognised).
    pub symmetry: Symmetry,
    /// A symmetry tag that was not recognised, if any (Fractint used NOSYM and
    /// warned).
    pub unknown_symmetry: Option<String>,
    /// Per-image settings from `[...]` after the name, such as `float=y`.
    pub presets: Vec<String>,
    /// Where the entry is in the file.
    pub source: source::Entry,
}

/// A `.frm` file: its text and the formulas in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrmFile {
    /// File name for error messages.
    pub file_name: Option<String>,
    /// The file's text.
    pub text: String,
    /// The formulas, in file order.
    pub entries: Vec<FormulaEntry>,
}

fn header_parts(header: &str) -> (Option<String>, Vec<String>) {
    let mut symmetry = None;
    let mut presets = Vec::new();
    let mut rest = header;
    if let Some(open) = rest.find('(') {
        // Anything between the name and `(` is ignored, as in Fractint.
        let after = &rest[open + 1..];
        match after.find(')') {
            Some(close) => {
                let tag: String = after[..close]
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                symmetry = Some(tag);
                rest = &after[close + 1..];
            }
            None => {
                symmetry = Some(String::from("("));
                rest = "";
            }
        }
    }
    if let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let inner = after.find(']').map_or(after, |close| &after[..close]);
        presets = inner.split_whitespace().map(str::to_string).collect();
    }
    (symmetry, presets)
}

impl FrmFile {
    /// Lists the formulas in `text`. Never fails: problems in a formula are
    /// reported when it is compiled.
    pub fn parse(file_name: Option<&str>, text: &str) -> Self {
        let entries = source::scan_entries(text)
            .into_iter()
            .map(|e| {
                let (tag, presets) = header_parts(&e.header);
                let symmetry = tag.as_deref().and_then(Symmetry::from_tag);
                let unknown_symmetry = match (&tag, symmetry) {
                    (Some(t), None) => Some(t.clone()),
                    _ => None,
                };
                FormulaEntry {
                    name: e.name.clone(),
                    symmetry: symmetry.unwrap_or_default(),
                    unknown_symmetry,
                    presets,
                    source: e,
                }
            })
            .collect();
        Self {
            file_name: file_name.map(str::to_string),
            text: text.to_string(),
            entries,
        }
    }

    /// The `frm:` entries embedded in a `.par` file, named without the prefix.
    pub fn parse_embedded(file_name: Option<&str>, text: &str) -> Self {
        let mut file = Self::parse(file_name, text);
        file.entries.retain_mut(|e| match e.source.split_prefix() {
            (Some("frm:"), name) => {
                let name = name.to_string();
                e.name = name;
                true
            }
            _ => false,
        });
        file
    }

    /// Finds a formula by name, ignoring case; falls back to Fractint's
    /// 18-character names.
    pub fn find(&self, name: &str) -> Option<&FormulaEntry> {
        if let Some(e) = self
            .entries
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
        {
            return Some(e);
        }
        let short = |s: &str| -> String {
            s.chars()
                .take(FRACTINT_NAME_LEN)
                .collect::<String>()
                .to_ascii_lowercase()
        };
        let wanted = short(name);
        self.entries.iter().find(|e| short(&e.name) == wanted)
    }

    /// Compiles one of this file's entries.
    pub fn compile(&self, entry: &FormulaEntry) -> Result<Program, FormulaError> {
        compile_entry(&self.text, entry, false)
            .map_err(|e| e.located(self.file_name.as_deref(), &entry.name))
    }

    /// The text of `entry` as written, from its name to the closing `}`,
    /// without an `frm:` prefix: what a `.frm` file (or an `frm:` entry) holds.
    pub fn definition(&self, entry: &FormulaEntry) -> &str {
        let text = self.text.get(entry.source.span.clone()).unwrap_or_default();
        match entry.source.split_prefix() {
            (Some(prefix), _) => text.get(prefix.len()..).unwrap_or_default(),
            (None, _) => text,
        }
    }

    /// Compiles the formula called `name`.
    pub fn compile_named(&self, name: &str) -> Result<Program, FormulaError> {
        let entry = self.find(name).ok_or_else(|| {
            let mut e = FormulaError::at(Pos::START, format!("no formula named `{name}`"));
            e.file = self.file_name.clone();
            e
        })?;
        self.compile(entry)
    }
}

fn compile_entry(text: &str, entry: &FormulaEntry, builtin: bool) -> Result<Program, FormulaError> {
    if entry.unknown_symmetry.as_deref() == Some("(") {
        return Err(FormulaError::at(
            entry.source.pos,
            "the symmetry after the name has no closing `)`",
        ));
    }
    let tokens = lexer::tokenize(
        text,
        entry.source.body.start,
        entry.source.body_pos,
        builtin,
    )?;
    parse::compile(&entry.name, entry.symmetry, &tokens, builtin)
}

/// Compiles every entry of `text` in the built-in dialect, which adds the
/// variables `bailout` and `root` and the functions `ident`, `recip`, `zero`,
/// `one` and `bailtest`. Used for [`builtins`].
pub fn compile_builtin_file(text: &str) -> Vec<(String, Result<Program, FormulaError>)> {
    let file = FrmFile::parse(Some("builtins.frm"), text);
    file.entries
        .iter()
        .map(|e| {
            (
                e.name.clone(),
                compile_entry(text, e, true)
                    .map_err(|err| err.located(Some("builtins.frm"), &e.name)),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
Simple(XAXIS) { ; an original test formula
  z = pixel:
  z = z * z + pixel
  |z| <= 4
}

Odd(bogus) [float=y periodicity=0] {
  z = 1 }

Broken {
  z = 1 +
}

AVeryLongFormulaNameIndeed { z = z }
";

    #[test]
    fn lists_and_compiles_entries() {
        let f = FrmFile::parse(Some("sample.frm"), SAMPLE);
        let names: Vec<_> = f.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            ["Simple", "Odd", "Broken", "AVeryLongFormulaNameIndeed"]
        );
        assert_eq!(f.entries[0].symmetry, Symmetry::XAxis);
        assert_eq!(f.entries[1].symmetry, Symmetry::None);
        assert_eq!(f.entries[1].unknown_symmetry.as_deref(), Some("bogus"));
        assert_eq!(f.entries[1].presets, ["float=y", "periodicity=0"]);
        assert!(f.compile_named("simple").is_ok());
        assert!(f.compile_named("Odd").is_ok());
        let e = f.compile_named("Broken").unwrap_err();
        assert_eq!(
            e.to_string(),
            "sample.frm:12:1: in `Broken`: expected a value before `}`"
        );
        // Fractint's 18-character names still find the formula.
        assert!(f.find("AVeryLongFormulaNa").is_some());
        assert!(f.compile_named("missing").is_err());
    }

    #[test]
    fn header_parsing() {
        assert_eq!(header_parts(""), (None, vec![]));
        assert_eq!(header_parts("( x axis )"), (Some("xaxis".into()), vec![]));
        assert_eq!(header_parts("(XAXIS"), (Some("(".into()), vec![]));
        assert_eq!(
            header_parts("ignored (ORIGIN) [a=1 b=2]"),
            (Some("ORIGIN".into()), vec!["a=1".into(), "b=2".into()])
        );
        let f = FrmFile::parse(None, "Bad(XAXIS {\n z }");
        assert!(f.compile(&f.entries[0]).is_err());
    }
}
