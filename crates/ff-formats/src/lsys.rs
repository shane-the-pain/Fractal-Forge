// SPDX-License-Identifier: GPL-3.0-or-later

//! `.l` files: L-system entries such as
//!
//! ```text
//! Koch1 { ; a comment
//!   Angle 6
//!   Axiom F--F--F
//!   F=F+F--F+F
//! }
//! ```
//!
//! Each line holds one item, case does not matter, and `;` starts a
//! comment. `Angle n` turns by 360/n degrees, `Axiom` gives the starting
//! commands and `x=text` a rule (a symbol defined twice has both texts
//! joined). The reader is lenient: a line it cannot use is reported and
//! skipped, and only a missing axiom or angle makes an entry unusable.

use ff_core::lsystem::{LSystem, RESERVED};
use ff_formula::source::scan_entries;

/// An entry read from a `.l` file.
#[derive(Clone, Debug, PartialEq)]
pub struct LEntry {
    /// The system, or why it cannot be drawn.
    pub system: Result<LSystem, String>,
    /// Lines that were skipped, with their line numbers in the entry.
    pub warnings: Vec<String>,
}

/// Reads an entry's body (the text between `{` and `}`).
pub fn parse_body(name: &str, body: &str) -> LEntry {
    let mut warnings = Vec::new();
    let mut angle: Option<u32> = None;
    let mut axiom: Option<String> = None;
    let mut rules: Vec<(char, String)> = Vec::new();
    for (n, raw) in body.lines().enumerate() {
        let line_no = n + 1;
        let line = raw.split(';').next().unwrap_or("").to_ascii_lowercase();
        // Words end at white space or `=`, as in Fractint.
        let mut words = line
            .split(|c: char| c.is_whitespace() || c == '=')
            .filter(|w| !w.is_empty());
        let Some(first) = words.next() else {
            continue;
        };
        match first {
            "axiom" => axiom = Some(words.next().unwrap_or("").to_string()),
            "angle" => {
                let v = words.next().unwrap_or("");
                let digits: String = v.chars().take_while(char::is_ascii_digit).collect();
                match digits.parse::<u32>() {
                    Ok(a) if a > 0 => angle = Some(a),
                    _ => warnings.push(format!(
                        "line {line_no}: angle `{v}` is not a whole number above 0"
                    )),
                }
            }
            w if w.chars().count() == 1 => {
                let c = w.chars().next().unwrap_or(' ');
                if c.is_ascii() && RESERVED.contains(&(c as u8)) {
                    warnings.push(format!(
                        "line {line_no}: `{c}` is a command and cannot have a rule"
                    ));
                    continue;
                }
                // `F=` with nothing after it deletes the symbol.
                rules.push((c, words.next().unwrap_or("").to_string()));
            }
            other => {
                warnings.push(format!("line {line_no}: `{other}` is not an L-system item"));
                continue;
            }
        }
        if let Some(extra) = words.next() {
            warnings.push(format!("line {line_no}: extra text `{extra}` ignored"));
        }
    }
    let system = match (angle, axiom) {
        (_, None) => Err(format!("{name}: no axiom")),
        (None, _) => Err(format!("{name}: no angle")),
        (Some(a), Some(ax)) => {
            if !(3..=50).contains(&a) {
                warnings.push(format!(
                    "angle {a} is outside Fractint's 3 to 50; drawn anyway"
                ));
            }
            Ok(LSystem::new(name, a, &ax, &rules))
        }
    };
    LEntry { system, warnings }
}

/// The entry `name` (any case) of a `.l` file's text.
pub fn find(text: &str, name: &str) -> Option<LEntry> {
    let entry = scan_entries(text)
        .into_iter()
        .find(|e| e.name.eq_ignore_ascii_case(name))?;
    Some(parse_body(&entry.name, &text[entry.body.clone()]))
}

/// Every entry of a `.l` file's text, with its name, in file order.
pub fn entries(text: &str) -> Vec<(String, LEntry)> {
    scan_entries(text)
        .into_iter()
        .map(|e| {
            let parsed = parse_body(&e.name, &text[e.body.clone()]);
            (e.name, parsed)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
Koch1 { ; the Koch curve
; from a book
  Angle 6
  Axiom F--F--F
  F=F+F--F+F
  }

Dragon {
  angle 8
  axiom fx
  F=
  y=+FX--FY+
  x=-FX++FY-
  }

Broken {
  Angle 4
  +=F
  nonsense here
  F = FF
  }
NoAxiom { Angle 4
  F=FF }
";

    #[test]
    fn entries_read_like_fractint() {
        let all = entries(FILE);
        let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["Koch1", "Dragon", "Broken", "NoAxiom"]);
        let koch = find(FILE, "koch1").unwrap().system.unwrap();
        assert_eq!(koch.angle, 6);
        assert_eq!(koch.axiom.len(), 7);
        assert_eq!(koch.rules.len(), 1);
        assert_eq!(koch.draw(1, usize::MAX).segments.len(), 12);
        let dragon = find(FILE, "Dragon").unwrap().system.unwrap();
        assert_eq!(dragon.rules.len(), 3);
        assert!(dragon.rules[0].1.is_empty(), "F= deletes F");
        assert_eq!(dragon.draw(4, usize::MAX).segments.len(), 16);
    }

    #[test]
    fn systems_write_back_as_the_same_system() {
        let odd = "Odd {\n Angle 7\n Axiom C12F@Q2F@I.5F<3>4\\30/15.5D|!M[G]\n F=F+F\n F=-F\n}";
        for (text, name) in [(FILE, "Koch1"), (FILE, "Dragon"), (odd, "Odd")] {
            let a = find(text, name).unwrap().system.unwrap();
            let written = a.to_text();
            let b = find(&written, name).unwrap();
            assert!(b.warnings.is_empty(), "{written}: {:?}", b.warnings);
            assert_eq!(b.system.unwrap(), a, "{written}");
        }
    }

    #[test]
    fn bad_lines_are_skipped_with_warnings() {
        let b = find(FILE, "Broken").unwrap();
        assert_eq!(b.warnings.len(), 2, "{:?}", b.warnings);
        assert!(b.system.is_err(), "no axiom");
        let n = find(FILE, "NoAxiom").unwrap();
        assert!(n.system.unwrap_err().contains("no axiom"));
        let spaced = parse_body("S", "Angle 4\nAxiom F\nF = F+F\n");
        let s = spaced.system.unwrap();
        assert_eq!(s.rules[0].1.len(), 3);
        assert!(find(FILE, "missing").is_none());
    }
}
