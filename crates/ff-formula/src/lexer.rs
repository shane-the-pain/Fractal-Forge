// SPDX-License-Identifier: GPL-3.0-or-later

//! Tokens of a formula body.
//!
//! Fractint reads formulas through a character filter before tokenizing, and
//! old files depend on its quirks, so this lexer keeps them:
//!
//! * spaces, tabs and carriage returns are ignored everywhere, even inside
//!   numbers and names (`1 000` is `1000`, `else if` is `elseif`);
//! * `;` starts a comment that runs to the end of the line;
//! * a `\` makes the next line break disappear, joining two lines;
//! * everything is case-insensitive;
//! * runs of `,`, line breaks and `:` collapse into one separator, which is a
//!   [`TokKind::Colon`] if any of them was a colon.

use crate::source::Cursor;
use crate::{FormulaError, Pos};

/// A token.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    /// What it is.
    pub kind: TokKind,
    /// Where its first character is.
    pub pos: Pos,
}

/// Token kinds.
#[derive(Clone, Debug, PartialEq)]
pub enum TokKind {
    /// A real number.
    Num(f64),
    /// A complex constant `(re, im)`, parentheses included.
    Complex(f64, f64),
    /// A variable name (lower case).
    Var(String),
    /// A function name; the `(` that follows is the next token.
    Func(String),
    /// `if`, followed by `(`.
    If,
    /// `elseif`, followed by `(`.
    ElseIf,
    /// `else`.
    Else,
    /// `endif`.
    Endif,
    /// `+`.
    Plus,
    /// `-`.
    Minus,
    /// `*`.
    Star,
    /// `/`.
    Slash,
    /// `^`.
    Caret,
    /// `=`.
    Assign,
    /// `==`.
    Eq,
    /// `!=`.
    Ne,
    /// `<`.
    Lt,
    /// `<=`.
    Le,
    /// `>`.
    Gt,
    /// `>=`.
    Ge,
    /// `&&`.
    And,
    /// `||`.
    Or,
    /// `|`, one side of a modulus `|x|`.
    Bar,
    /// `(`.
    LParen,
    /// `)`.
    RParen,
    /// End of a statement (`,` or line break).
    Sep,
    /// End of the initialization section (`:`).
    Colon,
    /// `}`, the end of the formula.
    End,
}

/// Function names a formula may call, besides `fn1`..`fn4`.
const FUNCTIONS: &[&str] = &[
    "sin", "sinh", "cos", "cosh", "sqr", "log", "exp", "abs", "conj", "real", "imag", "flip",
    "tan", "tanh", "cotan", "cotanh", "cosxx", "srand", "asin", "asinh", "acos", "acosh", "atan",
    "atanh", "sqrt", "cabs", "floor", "ceil", "trunc", "round",
];

/// Extra functions of the built-in dialect.
const BUILTIN_FUNCTIONS: &[&str] = &["ident", "recip", "zero", "one", "bailtest"];

/// The functions a classic formula may call, `fn1`..`fn4` included.
pub fn function_names() -> impl Iterator<Item = &'static str> {
    FUNCTIONS
        .iter()
        .copied()
        .chain(["fn1", "fn2", "fn3", "fn4"])
}

/// "`name` is not a known function", with a suggestion when one is close.
pub fn unknown_function(name: &str) -> String {
    match crate::vocab::suggest(name) {
        Some(s) => format!("`{name}` is not a known function; did you mean `{s}`?"),
        None => format!("`{name}` is not a known function"),
    }
}

/// Whether `name` is a function in the given dialect.
pub fn is_function(name: &str, builtin: bool) -> bool {
    FUNCTIONS.contains(&name)
        || matches!(name, "fn1" | "fn2" | "fn3" | "fn4")
        || (builtin && BUILTIN_FUNCTIONS.contains(&name))
}

/// The filtered character stream: what Fractint's tokenizer sees.
struct Chars {
    chars: Vec<(char, Pos)>,
    end: Pos,
}

/// Applies the character filter to `text`, starting at `start` (whose position
/// is `pos`). Stops after the first `}` outside a comment.
fn filter(text: &str, start: usize, pos: Pos) -> Chars {
    let mut cur = Cursor::at(text, start, pos);
    let mut chars = Vec::new();
    let mut wrap = false;
    while let Some(c) = cur.peek() {
        let at = cur.pos;
        cur.bump();
        match c {
            ' ' | '\t' | '\r' => {}
            '\\' => wrap = true,
            ';' => cur.skip_line(),
            '\n' => {
                if wrap {
                    wrap = false;
                } else {
                    chars.push(('\n', at));
                }
            }
            _ => {
                chars.push((c.to_ascii_lowercase(), at));
                if c == '}' {
                    break;
                }
            }
        }
    }
    Chars {
        chars,
        end: cur.pos,
    }
}

struct Lexer {
    chars: Chars,
    i: usize,
    builtin: bool,
}

fn err(pos: Pos, message: impl Into<String>) -> FormulaError {
    FormulaError::at(pos, message)
}

impl Lexer {
    fn peek(&self) -> Option<char> {
        self.chars.chars.get(self.i).map(|&(c, _)| c)
    }

    fn peek_at(&self, k: usize) -> Option<char> {
        self.chars.chars.get(self.i + k).map(|&(c, _)| c)
    }

    fn pos(&self) -> Pos {
        self.chars
            .chars
            .get(self.i)
            .map_or(self.chars.end, |&(_, p)| p)
    }

    /// Reads an unsigned number starting at the current character.
    fn number(&mut self) -> Result<f64, FormulaError> {
        let start = self.pos();
        let mut s = String::new();
        let mut seen_dot = false;
        let mut seen_exp = false;
        while let Some(c) = self.peek() {
            match c {
                '0'..='9' => s.push(c),
                '.' if !seen_dot && !seen_exp => {
                    seen_dot = true;
                    s.push(c);
                }
                '.' => return Err(err(self.pos(), "a number has a second decimal point")),
                'e' if !seen_exp && s.chars().any(|d| d.is_ascii_digit()) => {
                    seen_exp = true;
                    s.push('e');
                    if let Some(sign @ ('+' | '-')) = self.peek_at(1) {
                        self.i += 1;
                        s.push(sign);
                    }
                    if !matches!(self.peek_at(1), Some('0'..='9')) {
                        return Err(err(start, "a number's exponent has no digits"));
                    }
                }
                c if c.is_ascii_alphabetic() || c == '_' => {
                    return Err(err(
                        self.pos(),
                        format!("`{c}` cannot follow a number (write `*` to multiply)"),
                    ))
                }
                _ => break,
            }
            self.i += 1;
        }
        if !s.chars().any(|d| d.is_ascii_digit()) {
            return Err(err(start, "a `.` must be part of a number"));
        }
        s.parse::<f64>()
            .map_err(|_| err(start, format!("`{s}` is not a valid number")))
    }

    /// After a `(`: a complex constant `(re, im)` if one follows, else `None` with
    /// the position unchanged.
    fn complex_constant(&mut self) -> Option<(f64, f64)> {
        let save = self.i;
        let part = |lx: &mut Lexer| -> Option<f64> {
            let neg = if lx.peek() == Some('-') {
                lx.i += 1;
                true
            } else {
                false
            };
            if !matches!(lx.peek(), Some('0'..='9' | '.')) {
                return None;
            }
            let v = lx.number().ok()?;
            Some(if neg { -v } else { v })
        };
        let parsed = (|| {
            let re = part(self)?;
            if self.peek() != Some(',') {
                return None;
            }
            self.i += 1;
            let im = part(self)?;
            if self.peek() != Some(')') {
                return None;
            }
            self.i += 1;
            Some((re, im))
        })();
        if parsed.is_none() {
            self.i = save;
        }
        parsed
    }

    fn ident(&mut self, pos: Pos) -> Result<TokKind, FormulaError> {
        let mut name = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '_' {
                name.push(c);
                self.i += 1;
            } else {
                break;
            }
        }
        let next = self.peek();
        if next == Some('.') {
            return Err(err(
                self.pos(),
                format!("`{name}.`: names cannot contain `.`"),
            ));
        }
        let is_flow = matches!(name.as_str(), "if" | "elseif" | "else" | "endif");
        let is_fn = is_function(&name, self.builtin);
        if next == Some('(') {
            return match name.as_str() {
                "if" => Ok(TokKind::If),
                "elseif" => Ok(TokKind::ElseIf),
                "else" | "endif" => Err(err(
                    pos,
                    format!("`{name}` must be on its own, not followed by `(`"),
                )),
                _ if is_fn => Ok(TokKind::Func(name)),
                _ => Err(err(pos, unknown_function(&name))),
            };
        }
        if is_fn {
            return Err(err(
                pos,
                format!("`{name}` is a function, so it needs an argument in parentheses"),
            ));
        }
        if is_flow {
            return match name.as_str() {
                "if" | "elseif" => Err(err(
                    pos,
                    format!("`{name}` needs a condition in parentheses"),
                )),
                // Fractint requires a statement end after else/endif; `}` is
                // accepted too.
                _ if matches!(next, None | Some(',' | '\n' | ':' | '}')) => Ok(if name == "else" {
                    TokKind::Else
                } else {
                    TokKind::Endif
                }),
                _ => Err(err(
                    pos,
                    format!("nothing may follow `{name}` on the same statement"),
                )),
            };
        }
        Ok(TokKind::Var(name))
    }

    fn next(&mut self) -> Result<Option<Token>, FormulaError> {
        let Some(c) = self.peek() else {
            return Ok(None);
        };
        let pos = self.pos();
        let simple = |kind| Ok(Some(Token { kind, pos }));
        let two = |lx: &mut Lexer, second: char, yes: TokKind, no: Option<TokKind>, what: &str| {
            lx.i += 1;
            if lx.peek() == Some(second) {
                lx.i += 1;
                Ok(Some(Token { kind: yes, pos }))
            } else {
                match no {
                    Some(kind) => Ok(Some(Token { kind, pos })),
                    None => Err(err(pos, format!("unknown operator `{what}`"))),
                }
            }
        };
        match c {
            '0'..='9' | '.' => {
                let v = self.number()?;
                simple(TokKind::Num(v))
            }
            'a'..='z' | '_' => {
                let kind = self.ident(pos)?;
                simple(kind)
            }
            '(' => {
                self.i += 1;
                match self.complex_constant() {
                    Some((re, im)) => simple(TokKind::Complex(re, im)),
                    None => simple(TokKind::LParen),
                }
            }
            ')' => {
                self.i += 1;
                simple(TokKind::RParen)
            }
            '+' => {
                self.i += 1;
                simple(TokKind::Plus)
            }
            '-' => {
                self.i += 1;
                simple(TokKind::Minus)
            }
            '*' => {
                self.i += 1;
                simple(TokKind::Star)
            }
            '/' => {
                self.i += 1;
                simple(TokKind::Slash)
            }
            '^' => {
                self.i += 1;
                simple(TokKind::Caret)
            }
            '=' => two(self, '=', TokKind::Eq, Some(TokKind::Assign), "="),
            '<' => two(self, '=', TokKind::Le, Some(TokKind::Lt), "<"),
            '>' => two(self, '=', TokKind::Ge, Some(TokKind::Gt), ">"),
            '!' => two(self, '=', TokKind::Ne, None, "!"),
            '&' => two(self, '&', TokKind::And, None, "&"),
            '|' => two(self, '|', TokKind::Or, Some(TokKind::Bar), "|"),
            ',' | '\n' | ':' => {
                let mut colon = false;
                while let Some(c @ (',' | '\n' | ':')) = self.peek() {
                    colon |= c == ':';
                    self.i += 1;
                }
                if self.peek() == Some('}') {
                    // A separator right before the end is dropped.
                    let pos = self.pos();
                    self.i += 1;
                    return Ok(Some(Token {
                        kind: TokKind::End,
                        pos,
                    }));
                }
                simple(if colon { TokKind::Colon } else { TokKind::Sep })
            }
            '}' => {
                self.i += 1;
                simple(TokKind::End)
            }
            other => Err(err(
                pos,
                format!("the character `{other}` is not allowed in formulas"),
            )),
        }
    }
}

/// Tokenizes a formula body that starts at byte `start` of `text` (at position
/// `pos`) and runs to the first `}`. The result always ends with
/// [`TokKind::End`]; a body without `}` is an error.
pub fn tokenize(
    text: &str,
    start: usize,
    pos: Pos,
    builtin: bool,
) -> Result<Vec<Token>, FormulaError> {
    let mut lx = Lexer {
        chars: filter(text, start, pos),
        i: 0,
        builtin,
    };
    let mut tokens = Vec::new();
    while let Some(tok) = lx.next()? {
        let end = tok.kind == TokKind::End;
        tokens.push(tok);
        if end {
            return Ok(tokens);
        }
    }
    Err(err(lx.chars.end, "the formula has no closing `}`"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokKind> {
        tokenize(src, 0, Pos { line: 1, col: 1 }, false)
            .unwrap()
            .into_iter()
            .map(|t| t.kind)
            .collect()
    }

    fn lex_err(src: &str) -> FormulaError {
        tokenize(src, 0, Pos { line: 1, col: 1 }, false).unwrap_err()
    }

    use TokKind::*;

    #[test]
    fn basic_formula() {
        assert_eq!(
            kinds("z = pixel:\n z = sqr(z) + c, |z| <= 4 }"),
            vec![
                Var("z".into()),
                Assign,
                Var("pixel".into()),
                Colon,
                Var("z".into()),
                Assign,
                Func("sqr".into()),
                LParen,
                Var("z".into()),
                RParen,
                Plus,
                Var("c".into()),
                Sep,
                Bar,
                Var("z".into()),
                Bar,
                Le,
                Num(4.0),
                End,
            ]
        );
    }

    #[test]
    fn whitespace_comments_and_case_are_ignored() {
        assert_eq!(
            kinds("Z = 1 000 ; comment } not the end\n ELSE IF ( z ) }"),
            vec![
                Var("z".into()),
                Assign,
                Num(1000.0),
                Sep,
                ElseIf,
                LParen,
                Var("z".into()),
                RParen,
                End
            ]
        );
    }

    #[test]
    fn line_continuation_joins_lines() {
        assert_eq!(
            kinds("a = b + \\\n c }"),
            vec![
                Var("a".into()),
                Assign,
                Var("b".into()),
                Plus,
                Var("c".into()),
                End
            ]
        );
    }

    #[test]
    fn separators_collapse() {
        assert_eq!(
            kinds("a,\n,b\n:\nc,\n}"),
            vec![
                Var("a".into()),
                Sep,
                Var("b".into()),
                Colon,
                Var("c".into()),
                End
            ]
        );
    }

    #[test]
    fn numbers_and_complex_constants() {
        // Spaces are dropped before lexing, so `1 000` is one number.
        for (src, v) in [
            ("1.5e3", 1500.0),
            (".5", 0.5),
            ("2.", 2.0),
            ("1e-2", 0.01),
            ("1 000", 1000.0),
        ] {
            assert_eq!(kinds(&format!("{src} }}")), vec![Num(v), End], "{src}");
        }
        assert_eq!(
            kinds("(1,-2) + (-.5, 3e1) + (a, 1) }"),
            vec![
                Complex(1.0, -2.0),
                Plus,
                Complex(-0.5, 30.0),
                Plus,
                LParen,
                Var("a".into()),
                Sep,
                Num(1.0),
                RParen,
                End
            ]
        );
    }

    #[test]
    fn operators() {
        assert_eq!(
            kinds("< <= > >= == != && || | = - * / ^ }"),
            vec![Lt, Le, Gt, Ge, Eq, Ne, And, Or, Bar, Assign, Minus, Star, Slash, Caret, End]
        );
    }

    #[test]
    fn errors_have_positions() {
        let e = lex_err("z = 2pi }");
        assert_eq!((e.pos.line, e.pos.col), (1, 6));
        assert!(e.message.contains("cannot follow a number"), "{e}");
        let e = lex_err("z = 1\n  z = foo(z) }");
        assert_eq!((e.pos.line, e.pos.col), (2, 7));
        assert!(e.message.contains("not a known function"));
        assert!(lex_err("z = sin }").message.contains("needs an argument"));
        assert!(lex_err("z = a & b }").message.contains("unknown operator"));
        assert!(lex_err("z = a ! b }").message.contains("unknown operator"));
        assert!(lex_err("z = z.x }").message.contains("cannot contain"));
        assert!(lex_err("z = 1.2.3 }")
            .message
            .contains("second decimal point"));
        assert!(lex_err("z = 1e }").message.contains("exponent"));
        assert!(lex_err("z = $ }").message.contains("not allowed"));
        assert!(lex_err("z = 1").message.contains("closing"));
        assert!(lex_err("if\n z }").message.contains("condition"));
        assert!(lex_err("else + z }").message.contains("nothing may follow"));
        assert!(lex_err("endif(z) }").message.contains("on its own"));
    }

    #[test]
    fn builtin_dialect_adds_functions() {
        assert!(tokenize("z = ident(z) }", 0, Pos::START, false).is_err());
        assert!(tokenize("z = ident(z) }", 0, Pos::START, true).is_ok());
        assert!(tokenize("bailtest(z) }", 0, Pos::START, true).is_ok());
    }
}
