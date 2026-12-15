// SPDX-License-Identifier: GPL-3.0-or-later

//! The words of the formula language, with a line of help for each, and
//! "did you mean" suggestions for names that are almost right.
//!
//! The formula editor builds its coloring, autocomplete, hover help and
//! quick reference from [`WORDS`]; the lexer uses [`suggest`] in its
//! "not a known function" error. Tests keep [`WORDS`] in step with the
//! lexer's function table and the IR's predefined variables, so a new
//! function cannot be added without its help.

use ff_core::ir::Predef;

/// What kind of word it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordKind {
    /// A function called with one argument in parentheses.
    Function,
    /// A predefined variable.
    Variable,
    /// `if`, `elseif`, `else`, `endif`.
    Keyword,
}

/// A word of the language and its help.
#[derive(Clone, Copy, Debug)]
pub struct Word {
    /// The name, lower case.
    pub name: &'static str,
    /// Function, variable or keyword.
    pub kind: WordKind,
    /// How it is written, such as `sin(z)`.
    pub usage: &'static str,
    /// What it does, in a sentence or two.
    pub help: &'static str,
}

const fn func(name: &'static str, usage: &'static str, help: &'static str) -> Word {
    Word {
        name,
        kind: WordKind::Function,
        usage,
        help,
    }
}

const fn var(name: &'static str, usage: &'static str, help: &'static str) -> Word {
    Word {
        name,
        kind: WordKind::Variable,
        usage,
        help,
    }
}

const fn keyword(name: &'static str, usage: &'static str, help: &'static str) -> Word {
    Word {
        name,
        kind: WordKind::Keyword,
        usage,
        help,
    }
}

/// Every word a classic `.frm` formula can use, with its help.
pub const WORDS: &[Word] = &[
    // Variables.
    var("z", "z", "The orbit value. The formula updates it every step, and the color comes from where it ends up."),
    var("pixel", "pixel", "The point of the plane this pixel shows, as a complex number."),
    var("p1", "p1", "Parameter 1, set in the Inspector (Fractint's params values 1 and 2)."),
    var("p2", "p2", "Parameter 2 (params values 3 and 4)."),
    var("p3", "p3", "Parameter 3 (params values 5 and 6)."),
    var("p4", "p4", "Parameter 4 (params values 7 and 8)."),
    var("p5", "p5", "Parameter 5 (params values 9 and 10)."),
    var("lastsqr", "lastsqr", "|x|² of the argument of the latest sqr(x): a cheap bailout test after z = sqr(z) + c."),
    var("pi", "pi", "π, about 3.14159."),
    var("e", "e", "e, about 2.71828."),
    var("rand", "rand", "A new random complex number in [0, 1) × [0, 1) every time it is read."),
    var("whitesq", "whitesq", "1 on the white squares of a checkerboard of pixels, 0 on the black ones."),
    var("scrnpix", "scrnpix", "The pixel's (column, row) on the screen, from (0, 0) at the top left."),
    var("scrnmax", "scrnmax", "The image's (width, height) in pixels."),
    var("maxit", "maxit", "The iteration limit, as a real number."),
    var("ismand", "ismand", "1 in the Mandelbrot form, 0 in the Julia form (Space toggles them)."),
    var("center", "center", "The centre of the view, as a complex number."),
    var("magxmag", "magxmag", "(magnification, x magnification factor) of the view."),
    var("rotskew", "rotskew", "(rotation, skew) of the view, in degrees."),
    // Keywords.
    keyword("if", "if (condition)", "Runs the lines below it when the condition's real part is not 0. Ends with endif."),
    keyword("elseif", "elseif (condition)", "Inside an if: tried when the conditions above it were false."),
    keyword("else", "else", "Inside an if: runs when no condition above it was true."),
    keyword("endif", "endif", "Ends an if block."),
    // Functions.
    func("sin", "sin(x)", "Sine."),
    func("cos", "cos(x)", "Cosine."),
    func("cosxx", "cosxx(x)", "conj(cos(x)): reproduces the cosine of Fractint 16, which old formulas were drawn with."),
    func("tan", "tan(x)", "Tangent: sin(x) / cos(x)."),
    func("cotan", "cotan(x)", "Cotangent: cos(x) / sin(x)."),
    func("sinh", "sinh(x)", "Hyperbolic sine."),
    func("cosh", "cosh(x)", "Hyperbolic cosine."),
    func("tanh", "tanh(x)", "Hyperbolic tangent."),
    func("cotanh", "cotanh(x)", "Hyperbolic cotangent."),
    func("asin", "asin(x)", "Inverse sine."),
    func("acos", "acos(x)", "Inverse cosine."),
    func("atan", "atan(x)", "Inverse tangent."),
    func("asinh", "asinh(x)", "Inverse hyperbolic sine."),
    func("acosh", "acosh(x)", "Inverse hyperbolic cosine."),
    func("atanh", "atanh(x)", "Inverse hyperbolic tangent."),
    func("exp", "exp(x)", "e to the power x."),
    func("log", "log(x)", "Natural logarithm (principal value); log(0) is 0."),
    func("sqr", "sqr(x)", "x · x, faster than x^2. Also sets lastsqr."),
    func("sqrt", "sqrt(x)", "Square root (principal value)."),
    func("abs", "abs(x)", "|real| + i·|imag|: makes both parts positive. sqr(abs(z)) + pixel is the Burning Ship."),
    func("cabs", "cabs(x)", "The distance of x from 0, as a real number: √(re² + im²). |x| is its square."),
    func("conj", "conj(x)", "Complex conjugate: re − i·im (mirrors across the real axis)."),
    func("flip", "flip(x)", "Swaps the real and imaginary parts: im + i·re."),
    func("real", "real(x)", "The real part of x, as a real number."),
    func("imag", "imag(x)", "The imaginary part of x, as a real number."),
    func("floor", "floor(x)", "Rounds both parts down."),
    func("ceil", "ceil(x)", "Rounds both parts up."),
    func("trunc", "trunc(x)", "Rounds both parts toward 0."),
    func("round", "round(x)", "Rounds both parts to the nearest whole number."),
    func("srand", "srand(x)", "Seeds rand with x, so the random numbers repeat from image to image."),
    func("fn1", "fn1(x)", "Function slot 1: the function picked in the Inspector (sin unless set)."),
    func("fn2", "fn2(x)", "Function slot 2 (sqr unless set in the Inspector)."),
    func("fn3", "fn3(x)", "Function slot 3 (sinh unless set in the Inspector)."),
    func("fn4", "fn4(x)", "Function slot 4 (cosh unless set in the Inspector)."),
    // Only as fn1..fn4 choices: listed for the Inspector's menu and hover
    // help, and offered by "did you mean" as what to write instead.
    func("recip", "fn1 = recip", "1 / x. A choice for fn1..fn4; in a formula write 1/x."),
    func("ident", "fn1 = ident", "x itself. A choice for fn1..fn4; in a formula write the value."),
    func("zero", "fn1 = zero", "Always 0. A choice for fn1..fn4."),
    func("one", "fn1 = one", "Always 1. A choice for fn1..fn4."),
];

/// The functions only the `fn1`..`fn4` slots can be set to.
pub const FN_ONLY: &[&str] = &["recip", "ident", "zero", "one"];

/// The help for `name` (any case), if it is a word of the language.
pub fn find(name: &str) -> Option<&'static Word> {
    let lower = name.to_ascii_lowercase();
    WORDS.iter().find(|w| w.name == lower)
}

/// Whether a formula may call `name` (lower case).
fn callable(name: &str) -> bool {
    WORDS
        .iter()
        .any(|w| w.kind == WordKind::Function && w.name == name && !FN_ONLY.contains(&name))
}

/// Other names people write for a function, and the name to use.
const ALIASES: &[(&str, &str)] = &[
    ("sine", "sin"),
    ("cosine", "cos"),
    ("tangent", "tan"),
    ("cot", "cotan"),
    ("coth", "cotanh"),
    ("arcsin", "asin"),
    ("arccos", "acos"),
    ("arctan", "atan"),
    ("arsinh", "asinh"),
    ("arcosh", "acosh"),
    ("artanh", "atanh"),
    ("ln", "log"),
    ("log10", "log"),
    ("square", "sqr"),
    ("squareroot", "sqrt"),
    ("root", "sqrt"),
    ("modulus", "cabs"),
    ("mod", "cabs"),
    ("magnitude", "cabs"),
    ("absolute", "abs"),
    ("conjugate", "conj"),
    ("re", "real"),
    ("im", "imag"),
    ("imaginary", "imag"),
    ("ceiling", "ceil"),
    ("int", "trunc"),
    ("fn", "fn1"),
    ("func1", "fn1"),
    ("func2", "fn2"),
    ("f1", "fn1"),
    ("f2", "fn2"),
    ("elsif", "elseif"),
    ("elif", "elseif"),
];

/// Edit distance with transpositions (optimal string alignment).
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = v;
        }
    }
    d[a.len()][b.len()]
}

/// The nearest function name to `name`, for "did you mean". `None` when
/// nothing is close, or when `name` is already a function.
pub fn suggest(name: &str) -> Option<&'static str> {
    suggest_among(name, WordKind::Function)
}

/// The nearest predefined variable to `name` (such as `pixel` for
/// `pixle`), for a warning about a variable that is never set.
pub fn suggest_variable(name: &str) -> Option<&'static str> {
    suggest_among(name, WordKind::Variable)
}

fn suggest_among(name: &str, kind: WordKind) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if WORDS.iter().any(|w| w.kind == kind && w.name == lower) {
        return None;
    }
    if kind == WordKind::Function {
        if let Some(&(_, to)) = ALIASES.iter().find(|(from, _)| *from == lower) {
            return Some(to);
        }
    }
    // Short names are easy to mistake for each other: allow one edit up to
    // four letters, two beyond.
    let allowed = if lower.chars().count() <= 4 { 1 } else { 2 };
    WORDS
        .iter()
        .filter(|w| w.kind == kind)
        .filter(|w| kind != WordKind::Function || callable(w.name))
        // One-letter variables (`z`, `e`) would match any short name.
        .filter(|w| w.name.len() > 1)
        .map(|w| (distance(&lower, w.name), w.name))
        .filter(|&(d, _)| d <= allowed)
        .min_by_key(|&(d, n)| (d, n.len().abs_diff(lower.len())))
        .map(|(_, n)| n)
}

/// Every predefined variable a classic formula can read, from the IR.
pub fn variable_names() -> impl Iterator<Item = &'static str> {
    Predef::ALL
        .into_iter()
        .filter(|p| !p.builtin_only())
        .map(Predef::name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::ir::Func;

    #[test]
    fn every_function_and_variable_has_help() {
        for f in Func::FN_CHOICES.iter().chain(&[Func::Real, Func::Imag]) {
            let w = find(f.name()).unwrap_or_else(|| panic!("no help for {}", f.name()));
            assert_eq!(w.kind, WordKind::Function);
        }
        for name in crate::lexer::function_names() {
            assert!(find(name).is_some(), "no help for function {name}");
        }
        for name in variable_names() {
            let w = find(name).unwrap_or_else(|| panic!("no help for variable {name}"));
            assert_eq!(w.kind, WordKind::Variable);
        }
        for w in WORDS {
            assert!(!w.help.is_empty() && w.usage.contains(w.name.trim()));
            assert_eq!(w.name, w.name.to_ascii_lowercase());
        }
        // No word twice.
        for (i, w) in WORDS.iter().enumerate() {
            assert!(!WORDS[..i].iter().any(|v| v.name == w.name), "{}", w.name);
        }
        // Every function a formula may call is callable here, and nothing
        // else is offered as one.
        for w in WORDS.iter().filter(|w| w.kind == WordKind::Function) {
            assert_eq!(
                crate::lexer::is_function(w.name, false),
                !FN_ONLY.contains(&w.name),
                "{}",
                w.name
            );
        }
    }

    #[test]
    fn did_you_mean_common_typos() {
        let cases = [
            ("sine", "sin"),
            ("SINE", "sin"),
            ("cosine", "cos"),
            ("sni", "sin"),
            ("cso", "cos"),
            ("sqtr", "sqrt"),
            ("squareroot", "sqrt"),
            ("ln", "log"),
            ("lg", "log"),
            ("expp", "exp"),
            ("conjg", "conj"),
            ("conjugate", "conj"),
            ("cabbs", "cabs"),
            ("modulus", "cabs"),
            ("abss", "abs"),
            ("flp", "flip"),
            ("reel", "real"),
            ("real_", "real"),
            ("imaj", "imag"),
            ("imaginary", "imag"),
            ("tnah", "tanh"),
            ("cosh_", "cosh"),
            ("arctan", "atan"),
            ("floorr", "floor"),
            ("ceiling", "ceil"),
            ("trnc", "trunc"),
            ("roudn", "round"),
            ("fn5", "fn1"),
            ("fnl", "fn1"),
            ("f1", "fn1"),
            ("srnad", "srand"),
        ];
        for (typo, want) in cases {
            assert_eq!(suggest(typo), Some(want), "{typo}");
        }
        // Real functions and far-off names get no suggestion.
        for name in ["sin", "fn2", "banana", "xyzzy", "q"] {
            assert_eq!(suggest(name), None, "{name}");
        }
        // fn-only choices are never suggested for a call.
        assert_eq!(suggest("recipe"), None);
    }

    #[test]
    fn variables_that_look_like_predefined_ones() {
        assert_eq!(suggest_variable("pixle"), Some("pixel"));
        assert_eq!(suggest_variable("pxel"), Some("pixel"));
        assert_eq!(suggest_variable("p6"), Some("p1"));
        assert_eq!(suggest_variable("maxiter"), Some("maxit"));
        assert_eq!(suggest_variable("pixel"), None);
        assert_eq!(suggest_variable("c"), None);
        assert_eq!(suggest_variable("w"), None);
    }

    #[test]
    fn distance_counts_edits() {
        assert_eq!(distance("sin", "sin"), 0);
        assert_eq!(distance("sni", "sin"), 1);
        assert_eq!(distance("sine", "sin"), 1);
        assert_eq!(distance("", "abc"), 3);
    }
}
