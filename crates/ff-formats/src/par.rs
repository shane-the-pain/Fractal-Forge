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
//! reader. `frm:` entries hold formulas; `lsys:` and `ifs:` entries are kept for
//! later milestones.

use ff_core::coloring::{InsideMode, OutsideMode};
use ff_core::ir::BailoutTest;
use ff_core::{Complex, Location};
use ff_formula::source::{self, Entry};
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

/// A `.par` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParFile {
    /// File name for messages.
    pub file_name: Option<String>,
    /// Parameter entries in file order.
    pub entries: Vec<ParEntry>,
    /// Embedded `frm:` formulas, named without the prefix.
    pub formulas: FrmFile,
    /// Other embedded entries (`lsys:`, `ifs:`), not used yet.
    pub other: Vec<Entry>,
}

impl ParFile {
    /// Reads every entry of `text`. Never fails; malformed arguments become
    /// warnings when an entry's settings are read with [`ParEntry::view`].
    pub fn parse(file_name: Option<&str>, text: &str) -> Self {
        let mut entries = Vec::new();
        let mut other = Vec::new();
        for e in source::scan_entries(text) {
            match e.split_prefix() {
                (Some("frm:"), _) => {}
                (None | Some("par:"), name) => entries.push(
                    ParEntry {
                        name: name.to_string(),
                        pos: e.pos,
                        comments: Vec::new(),
                        args: Vec::new(),
                    }
                    .with_body(&text[e.body.clone()], e.body_pos),
                ),
                _ => other.push(e),
            }
        }
        Self {
            file_name: file_name.map(str::to_string),
            entries,
            formulas: FrmFile::parse_embedded(file_name, text),
            other,
        }
    }

    /// Finds an entry by name, ignoring case.
    pub fn find(&self, name: &str) -> Option<&ParEntry> {
        self.entries
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
    }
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
    /// Values that could not be read.
    pub warnings: Vec<ParWarning>,
}

impl ParView {
    fn warn(&mut self, arg: &ParArg, message: impl Into<String>) {
        self.warnings.push(ParWarning {
            pos: arg.pos,
            message: format!("`{}`: {}", arg.key, message.into()),
        });
    }

    fn apply(&mut self, arg: &ParArg) {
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
                }
                Ok(_) => self.warn(arg, "needs x/y/mag with a non-zero mag"),
                Err(e) => self.warn(arg, e),
            },
            "corners" => match numbers(value) {
                Ok(n) if n.len() == 4 || n.len() == 6 => {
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
            // Everything else stays in ParEntry::args for later milestones.
            _ => {}
        }
    }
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
