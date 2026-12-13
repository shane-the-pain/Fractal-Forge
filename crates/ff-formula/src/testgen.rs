// SPDX-License-Identifier: GPL-3.0-or-later

//! Random inputs for tests and fuzzing: mutations of file text, and random
//! formulas from a small grammar. Everything is deterministic for a seed, so a
//! failing case can be replayed.

/// A small deterministic PRNG (xorshift64*).
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// A generator for `seed`.
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number in `0..n` (`n` must be positive).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    /// True with probability `p`.
    pub fn chance(&mut self, p: f64) -> bool {
        ((self.next_u64() >> 11) as f64 / (1u64 << 53) as f64) < p
    }

    /// One of `items` (which must not be empty).
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// Pieces of text that matter to the `.frm` and `.par` readers.
const TOKENS: &[&str] = &[
    "(",
    ")",
    "{",
    "}",
    ":",
    ",",
    "=",
    "==",
    "^",
    "|",
    "\\",
    ";",
    "\n",
    "if",
    "endif",
    "else",
    "elseif",
    "1e308",
    "-",
    "z",
    "pixel",
    "fn1",
    "p1",
    "sqr",
    "@",
    "\0",
    "é",
    "\u{1a}",
    " ",
    "&&",
    "||",
    "<=",
    "1.5",
    "(1,2)",
    "0",
    "*",
    "/",
    "+",
    "!",
    "frm:",
    "[",
    "]",
    "\"",
    "\t",
    "\r\n",
    "type=",
    "formula",
    "center-mag=",
    "params=",
    "/",
    "corners=",
    "maxiter=",
    "=-",
    "1e-320",
    "(XAXIS)",
    "&",
    "9999999999999999999999",
];

/// `text` changed in one to four places: a range deleted, a range copied
/// elsewhere, a token inserted or a character replaced.
pub fn mutate(text: &str, rng: &mut Rng) -> String {
    let mut s: Vec<char> = text.chars().collect();
    for _ in 0..1 + rng.below(4) {
        let at = rng.below(s.len() + 1);
        match rng.below(4) {
            0 => {
                let end = (at + 1 + rng.below(16)).min(s.len());
                s.drain(at..end);
            }
            1 => {
                let end = (at + 1 + rng.below(32)).min(s.len());
                let piece = s[at..end].to_vec();
                let to = rng.below(s.len() + 1);
                s.splice(to..to, piece);
            }
            2 => {
                let t = *rng.pick(TOKENS);
                s.splice(at..at, t.chars());
            }
            _ => {
                if !s.is_empty() {
                    let i = rng.below(s.len());
                    s[i] = *rng.pick(&[
                        '(', ')', ',', ':', '{', '}', 'z', '1', '\n', ' ', '|', '^', '=',
                    ]);
                }
            }
        }
    }
    s.into_iter().collect()
}

/// Functions a random formula may call.
const FUNCTIONS: &[&str] = &[
    "sin", "cos", "sinh", "cosh", "tan", "tanh", "cotan", "exp", "log", "sqrt", "abs", "conj",
    "flip", "cabs", "real", "imag", "asin", "acos", "atan", "asinh", "acosh", "atanh", "floor",
    "ceil", "trunc", "round", "fn1", "fn2",
];

/// A random formula entry called `name`: `z` iterated by a random expression
/// of arithmetic, powers, functions and, sometimes, an `if` block. It always
/// compiles; how it looks is up to chance.
pub fn random_formula(name: &str, rng: &mut Rng) -> String {
    let step = expr(rng, 3);
    let body = if rng.chance(0.3) {
        let other = expr(rng, 2);
        let cond = rng.pick(&[
            "real(z) > 0",
            "|z| < 1",
            "imag(z) <= real(k)",
            "real(z) * imag(z) >= 0",
        ]);
        format!("  if ({cond})\n    z = {step} + pixel\n  else\n    z = {other} + pixel\n  endif\n")
    } else {
        format!("  z = {step} + pixel\n")
    };
    let bailout = rng.pick(&["4", "16", "100"]);
    let test = rng.pick(&[
        "|z| <= B",
        "|z| < B",
        "abs(real(z)) + abs(imag(z)) <= B",
        "real(z) * real(z) < B",
    ]);
    let test = test.replace('B', bailout);
    format!("{name} {{ ; random\n  z = pixel, k = p1 * 0.5 + (0.1, 0.2):\n{body}  {test}\n}}\n")
}

fn leaf(rng: &mut Rng) -> String {
    match rng.below(10) {
        0..=4 => "z".to_string(),
        5 => "pixel".to_string(),
        6 => "k".to_string(),
        7 => "p1".to_string(),
        _ => rng
            .pick(&["0.5", "(0.25, -0.5)", "2", "1", "-0.75"])
            .to_string(),
    }
}

fn expr(rng: &mut Rng, depth: u32) -> String {
    if depth == 0 || rng.chance(0.2) {
        return leaf(rng);
    }
    let (a, b) = (expr(rng, depth - 1), expr(rng, depth - 1));
    match rng.below(9) {
        0..=3 => format!("({a} {} {b})", rng.pick(&["+", "-", "*", "*"])),
        4 => format!("({a} / ({b} + (1, 1)))"),
        5 | 6 => format!("{}({a})", rng.pick(FUNCTIONS)),
        7 => format!("sqr({a})"),
        _ => format!(
            "(({a}) ^ {})",
            rng.pick(&["2", "3", "0.5", "(1.5, 0.5)", "-1"])
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FrmFile;

    #[test]
    fn random_formulas_compile() {
        let mut rng = Rng::new(1);
        for i in 0..300 {
            let text = random_formula(&format!("R{i}"), &mut rng);
            let file = FrmFile::parse(None, &text);
            assert_eq!(file.entries.len(), 1, "{text}");
            if let Err(e) = file.compile(&file.entries[0]) {
                panic!("{e}\n{text}");
            }
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_output() {
        let a = mutate("abc { z = z * z }", &mut Rng::new(7));
        let b = mutate("abc { z = z * z }", &mut Rng::new(7));
        assert_eq!(a, b);
        assert_eq!(
            random_formula("x", &mut Rng::new(3)),
            random_formula("x", &mut Rng::new(3))
        );
    }
}
