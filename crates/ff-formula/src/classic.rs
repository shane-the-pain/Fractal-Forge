// SPDX-License-Identifier: GPL-3.0-or-later

//! Copies of the built-in types as classic `.frm` formulas.
//!
//! The built-in types are written in a small dialect (see `builtins.frm`):
//! `bailtest(z)`, the `bailout` variable and direct calls of `ident`,
//! `recip`, `zero` and `one`. A user's formula file must open in Fractint
//! and Iterated Dynamics too, so "Edit a copy" of a built-in type rewrites
//! those into plain `.frm`:
//!
//! * `bailtest(z)` becomes the bailout test written out, with the bailout
//!   limit as a number, such as `|z| < 4`;
//! * `bailout` becomes that number;
//! * `ident(x)` is `(x)`, `recip(x)` is `(1/(x))`, `zero(x)` is `(0)` and
//!   `one(x)` is `(1)`.
//!
//! `root`, which the built-in dialect reads for basin coloring, is an
//! ordinary variable in a classic formula, so a copy of `newtbasin` or
//! `complexbasin` still runs, colored by steps instead of by basin; the
//! copy says so in [`Copy::notes`].

use ff_core::ir::{BailoutTest, ProgramParams, Symmetry};

use crate::builtins::{BuiltinType, BUILTINS_FRM};
use crate::FrmFile;

/// A built-in type written as a classic formula.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    /// The formula's name.
    pub name: String,
    /// The whole entry, from its name to the closing `}`.
    pub text: String,
    /// What the copy does differently from the built-in type, if anything.
    pub notes: Vec<String>,
}

/// `t`, with the functions, bailout limit and bailout test in `params`,
/// as a classic formula called `name`.
pub fn builtin_copy(t: &BuiltinType, params: &ProgramParams, name: &str) -> Copy {
    let entry = t.entry(&params.fns);
    let file = FrmFile::parse(None, BUILTINS_FRM);
    let def = file
        .find(entry)
        .map(|e| file.definition(e))
        .unwrap_or("{\n  z = pixel:\n  z = sqr(z) + pixel\n  |z| < 4\n}");
    let body = def.find('{').map_or(def, |i| &def[i + 1..]);
    let test = if t.bailout_tests {
        params.bailout_test
    } else {
        BailoutTest::Mod
    };
    let body = rewrite(body, params.bailout, test);
    let symmetry = match t.symmetry {
        Symmetry::None => String::new(),
        s => format!("({})", s.tag()),
    };
    let mut notes = Vec::new();
    if mentions_word(&body, "root") {
        notes.push(
            "Basin colors need the built-in type: this copy colors by the number of steps."
                .to_string(),
        );
    }
    Copy {
        name: name.to_string(),
        text: format!(
            "{name}{symmetry} {{ ; a copy of the built-in type {} ({})\n{}",
            t.title,
            t.name,
            skip_blank_line(&body)
        ),
        notes,
    }
}

/// `text` without its first line when that line is blank (the rest of the
/// line the `{` was on).
fn skip_blank_line(text: &str) -> &str {
    match text.split_once('\n') {
        Some((first, rest)) if first.trim().is_empty() => rest,
        _ => text,
    }
}

/// Whether `text` uses `word` outside comments.
fn mentions_word(text: &str, word: &str) -> bool {
    text.lines().any(|line| {
        let code = line.split(';').next().unwrap_or("");
        code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|w| w.eq_ignore_ascii_case(word))
    })
}

/// A bailout limit as a formula number.
fn number(v: f64) -> String {
    let s = format!("{v}");
    if s.len() > 12 {
        format!("{v:e}")
    } else {
        s
    }
}

/// `bailtest(a)` written out: true while `a` has not escaped.
fn bail_expr(a: &str, limit: &str, test: BailoutTest) -> String {
    let re = format!("real({a})");
    let im = format!("imag({a})");
    match test {
        BailoutTest::Mod => format!("(|{a}| < {limit})"),
        BailoutTest::Real => format!("({re} * {re} < {limit})"),
        BailoutTest::Imag => format!("({im} * {im} < {limit})"),
        BailoutTest::Or => format!("({re} * {re} < {limit} && {im} * {im} < {limit})"),
        BailoutTest::And => format!("({re} * {re} < {limit} || {im} * {im} < {limit})"),
        BailoutTest::Manh => {
            let m = format!("(abs({re}) + abs({im}))");
            format!("({m} * {m} < {limit})")
        }
        BailoutTest::Manr => {
            let m = format!("({re} + {im})");
            format!("({m} * {m} < {limit})")
        }
    }
}

/// Rewrites the built-in dialect in `src` into classic formula text.
fn rewrite(src: &str, bailout: f64, test: BailoutTest) -> String {
    let chars: Vec<char> = src.chars().collect();
    let limit = number(bailout);
    let mut out = String::with_capacity(src.len() + 16);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == ';' {
            while i < chars.len() && chars[i] != '\n' {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if !(c.is_ascii_alphabetic() || c == '_') {
            out.push(c);
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        let lower = word.to_ascii_lowercase();
        let mut k = i;
        while k < chars.len() && matches!(chars[k], ' ' | '\t') {
            k += 1;
        }
        let call = chars.get(k) == Some(&'(');
        let dialect_fn = matches!(
            lower.as_str(),
            "bailtest" | "ident" | "recip" | "zero" | "one"
        );
        if call && dialect_fn {
            if let Some(close) = matching_paren(&chars, k) {
                let inner: String = chars[k + 1..close].iter().collect();
                let arg = rewrite(&inner, bailout, test);
                let simple = arg
                    .trim()
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_');
                let a = if simple {
                    arg.trim().to_string()
                } else {
                    format!("({})", arg.trim())
                };
                // A test alone on its line needs no parentheses around it.
                let alone = chars[..start]
                    .iter()
                    .rev()
                    .take_while(|&&c| c != '\n')
                    .all(|c| c.is_whitespace())
                    && chars[close + 1..]
                        .iter()
                        .take_while(|&&c| c != '\n' && c != ';')
                        .all(|c| c.is_whitespace());
                out.push_str(&match lower.as_str() {
                    "bailtest" if alone => {
                        let e = bail_expr(&a, &limit, test);
                        e[1..e.len() - 1].to_string()
                    }
                    "bailtest" => bail_expr(&a, &limit, test),
                    "ident" => format!("({})", arg.trim()),
                    "recip" => format!("(1/{a})"),
                    "zero" => "(0)".to_string(),
                    _ => "(1)".to_string(),
                });
                i = close + 1;
                continue;
            }
        }
        if lower == "bailout" && !call {
            out.push_str(&limit);
        } else {
            out.push_str(&word);
        }
    }
    out
}

/// The `)` that closes the `(` at `open`, on the same statement.
fn matching_paren(chars: &[char], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (j, &c) in chars.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(j);
                }
            }
            '\n' | ';' | '}' => return None,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtins::BUILTIN_TYPES;
    use crate::interp::{Interpreter, PixelInput};
    use ff_core::ir::{FrameConsts, Func};

    fn compile(copy: &Copy) -> ff_core::Program {
        let f = FrmFile::parse(Some("copy.frm"), &copy.text);
        assert_eq!(f.entries.len(), 1, "{}", copy.text);
        f.compile(&f.entries[0])
            .unwrap_or_else(|e| panic!("{e}\n{}", copy.text))
    }

    #[test]
    fn rewrites_the_dialect() {
        let r = |s: &str| rewrite(s, 4.0, BailoutTest::Mod);
        assert_eq!(r("bailtest(z)"), "|z| < 4");
        assert_eq!(r("  bailtest(z) ; done"), "  |z| < 4 ; done");
        assert_eq!(r("q = bailtest(z)"), "q = (|z| < 4)");
        assert_eq!(
            r("bailtest (z + 1) ; bailtest(q)"),
            "|(z + 1)| < 4 ; bailtest(q)"
        );
        assert_eq!(r("lim = sqrt(bailout)"), "lim = sqrt(4)");
        assert_eq!(r("z = sqr(recip(fn1(z)))"), "z = sqr((1/(fn1(z))))");
        assert_eq!(r("ident(z) + zero(w) * one(q)"), "(z) + (0) * (1)");
        assert_eq!(r("mybailout = 1"), "mybailout = 1");
        assert_eq!(
            rewrite("bailtest(z)", 1e-5, BailoutTest::Or),
            "real(z) * real(z) < 0.00001 && imag(z) * imag(z) < 0.00001"
        );
        assert_eq!(number(1e300), "1e300");
        assert!(mentions_word("  root = k", "root"));
        assert!(!mentions_word("  ; root = k", "root"));
    }

    /// Every built-in type, with each of its entries and every bailout
    /// test, as a classic formula: it compiles without the built-in
    /// dialect and runs the same as the built-in type, pixel for pixel.
    #[test]
    fn copies_of_every_builtin_run_the_same() {
        let tests = [
            BailoutTest::Mod,
            BailoutTest::Real,
            BailoutTest::Imag,
            BailoutTest::Or,
            BailoutTest::And,
            BailoutTest::Manh,
            BailoutTest::Manr,
        ];
        let mut checked = 0;
        for t in BUILTIN_TYPES {
            // Each entry a type can run, chosen through fn1.
            let fn_sets: Vec<[Func; 4]> = [Func::Sin, Func::Sinh, Func::Exp, Func::Sqr]
                .into_iter()
                .map(|f| {
                    let mut fns = Func::DEFAULT_FNS;
                    fns[0] = f;
                    fns
                })
                .collect();
            let bail_tests: &[BailoutTest] = if t.bailout_tests { &tests } else { &tests[..1] };
            for fns in &fn_sets {
                for &test in bail_tests {
                    let mut params = t.default_params();
                    params.fns = *fns;
                    params.bailout_test = test;
                    params.max_iter = 60;
                    let copy = builtin_copy(t, &params, "Copy");
                    let program = compile(&copy);
                    assert_eq!(program.symmetry, t.symmetry, "{}", t.name);
                    let original = t.program(fns);
                    let p = t.effective_params(&params);
                    let frame = FrameConsts::default();
                    let mut a = Interpreter::<f64>::new(&original, &p, &frame);
                    let mut b = Interpreter::<f64>::new(&program, &p, &frame);
                    let [x0, x1, y0, y1] = t.corners;
                    for row in 0..12 {
                        for col in 0..16 {
                            let pixel = [
                                x0 + (x1 - x0) * (f64::from(col) + 0.5) / 16.0,
                                y0 + (y1 - y0) * (f64::from(row) + 0.5) / 12.0,
                            ];
                            let input = PixelInput { pixel, col, row };
                            let ra = a.run(&input);
                            let rb = b.run(&input);
                            // An orbit that turned into NaN: the built-in
                            // test reads it as "not escaped", as Fractint
                            // does, and a written-out `<` as escaped.
                            if ra.z.iter().any(|v| v.is_nan()) {
                                continue;
                            }
                            assert_eq!(
                                (ra.count, ra.escaped),
                                (rb.count, rb.escaped),
                                "{} ({:?}, fn1 {:?}) at {pixel:?}\n{}",
                                t.name,
                                test,
                                fns[0],
                                copy.text
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(checked > 10_000, "{checked}");
    }

    #[test]
    fn basin_types_say_what_changes() {
        let t = crate::builtins::find("newtbasin").unwrap();
        let copy = builtin_copy(t, &t.default_params(), "MyBasins");
        assert_eq!(copy.notes.len(), 1);
        assert!(copy.text.starts_with("MyBasins"));
        let t = crate::builtins::find("mandel").unwrap();
        let copy = builtin_copy(t, &t.default_params(), "MyMandel");
        assert!(copy.notes.is_empty());
        assert!(
            copy.text.starts_with("MyMandel(XAXIS_NOPARM) { ; a copy"),
            "{}",
            copy.text
        );
    }
}
