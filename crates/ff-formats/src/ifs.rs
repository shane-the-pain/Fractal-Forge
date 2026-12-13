// SPDX-License-Identifier: GPL-3.0-or-later

//! `.ifs` files: iterated function systems such as
//!
//! ```text
//! fern { ; Barnsley's
//!     0    0    0  .16 0    0 .01
//!    .85  .04 -.04 .85 0  1.6 .85
//! }
//! 3dfern (3D) {
//!    .00 .00 0 .0 .18 .0 0 0.0 0.00 0 0.0 0 .01
//! }
//! ```
//!
//! An entry holds rows of seven numbers (`a b c d e f p`), or thirteen when
//! its name is followed by `(3D)`; `;` starts a comment. The reader is
//! lenient: words that are not numbers and a short last row are reported
//! and skipped.

use ff_core::ifs::{Ifs, IfsMap, MAX_MAPS};
use ff_formula::source::scan_entries;

/// An entry read from a `.ifs` file.
#[derive(Clone, Debug, PartialEq)]
pub struct IfsEntry {
    /// The system, or why it cannot be drawn.
    pub system: Result<Ifs, String>,
    /// What was skipped.
    pub warnings: Vec<String>,
}

/// Reads an entry: its name, the text between the name and `{` (where
/// `(3D)` goes) and its body.
pub fn parse_body(name: &str, header: &str, body: &str) -> IfsEntry {
    let three_d = header.to_ascii_lowercase().contains("3d");
    let row = if three_d { 13 } else { 7 };
    let mut warnings = Vec::new();
    let mut numbers = Vec::new();
    for (n, raw) in body.lines().enumerate() {
        let line = raw.split(';').next().unwrap_or("");
        for word in line.split_whitespace() {
            match word.parse::<f64>() {
                Ok(v) if v.is_finite() => numbers.push(v),
                _ => warnings.push(format!("line {}: `{word}` is not a number", n + 1)),
            }
        }
    }
    if numbers.len() % row != 0 {
        warnings.push(format!(
            "{} numbers left over after the last full row of {row}; ignored",
            numbers.len() % row
        ));
    }
    let mut maps: Vec<IfsMap> = numbers
        .chunks_exact(row)
        .map(|r| {
            if three_d {
                IfsMap::from_3d(std::array::from_fn(|i| r[i]))
            } else {
                IfsMap::from_2d(std::array::from_fn(|i| r[i]))
            }
        })
        .collect();
    if maps.len() > MAX_MAPS {
        warnings.push(format!(
            "only the first {MAX_MAPS} of {} maps are used",
            maps.len()
        ));
        maps.truncate(MAX_MAPS);
    }
    let system = if maps.is_empty() {
        Err(format!("{name}: no maps"))
    } else {
        Ok(Ifs {
            name: name.to_string(),
            three_d,
            maps,
        })
    };
    IfsEntry { system, warnings }
}

/// The entry `name` (any case) of a `.ifs` file's text.
pub fn find(text: &str, name: &str) -> Option<IfsEntry> {
    let e = scan_entries(text)
        .into_iter()
        .find(|e| e.name.eq_ignore_ascii_case(name))?;
    Some(parse_body(&e.name, &e.header, &text[e.body.clone()]))
}

/// Every entry of a `.ifs` file's text, with its name, in file order.
pub fn entries(text: &str) -> Vec<(String, IfsEntry)> {
    scan_entries(text)
        .into_iter()
        .map(|e| {
            let parsed = parse_body(&e.name, &e.header, &text[e.body.clone()]);
            (e.name, parsed)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
 binary { ; comment allowed here
  ; and here
  .5  .0 .0 .5 -2.5 -0.000004 .333333   ; also here
  .5  .0 .0 .5\t2.5 -0.000004 .333333
  .0 -.5 .5 .0\t4.75  7.25 .333333
  }

cube (3D) {
  0.35 0 0 0 0.35 0 0 0 0.35 1 1 1 0.5
  0.35 0 0 0 0.35 0 0 0 0.35 -1 -1 -1 0.5
}
messy {
  .5 0 0 .5 0 0 x .5
  .5 0 0 .5 1 1 .5 1
}
empty { }
";

    #[test]
    fn rows_of_seven_or_thirteen() {
        let b = find(FILE, "BINARY").unwrap();
        assert!(b.warnings.is_empty());
        let b = b.system.unwrap();
        assert!(!b.three_d);
        assert_eq!(b.maps.len(), 3);
        assert_eq!(b.maps[2].m[0][1], -0.5);
        assert_eq!(b.maps[2].t, [4.75, 7.25, 0.0]);
        let c = find(FILE, "cube").unwrap().system.unwrap();
        assert!(c.three_d);
        assert_eq!(c.maps.len(), 2);
        assert_eq!(c.maps[1].t, [-1.0, -1.0, -1.0]);
    }

    #[test]
    fn systems_write_back_as_the_same_system() {
        for name in ["binary", "cube"] {
            let a = find(FILE, name).unwrap().system.unwrap();
            let text = a.to_text();
            let b = find(&text, name).unwrap();
            assert!(b.warnings.is_empty(), "{text}: {:?}", b.warnings);
            assert_eq!(b.system.unwrap(), a, "{text}");
        }
    }

    #[test]
    fn junk_is_skipped_and_empty_entries_fail() {
        let m = find(FILE, "messy").unwrap();
        assert_eq!(m.warnings.len(), 2, "{:?}", m.warnings);
        assert_eq!(m.system.unwrap().maps.len(), 2);
        assert!(find(FILE, "empty").unwrap().system.is_err());
        assert_eq!(entries(FILE).len(), 4);
    }
}
