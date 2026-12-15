// SPDX-License-Identifier: GPL-3.0-or-later

//! Starting points for a new formula, written for this project. Each is a
//! complete `.frm` entry; the formula editor renames it before use.

/// A starter formula.
#[derive(Clone, Copy, Debug)]
pub struct Template {
    /// Shown in the New formula menu.
    pub title: &'static str,
    /// One line on what it is.
    pub about: &'static str,
    /// The name the entry has in [`Template::text`].
    pub name: &'static str,
    /// The entry.
    pub text: &'static str,
}

/// The templates, in menu order.
pub const TEMPLATES: &[Template] = &[
    Template {
        title: "z² + c family",
        about: "The Mandelbrot set's rule with a power you choose in p1 (2 is the classic set).",
        name: "PowerSet",
        text: "\
PowerSet(XAXIS) { ; z^n + c, with n in p1 (2 if p1 is 0)
  ; Set p1 to 3, 4 or 2.5 in the Inspector to grow more bulbs.
  n = real(p1)
  if (n == 0)
    n = 2
  endif
  z = 0, c = pixel:
  z = z ^ n + c
  |z| <= 4
}
",
    },
    Template {
        title: "Julia with p1",
        about: "A Julia set: every pixel starts the orbit, and p1 is the fixed c.",
        name: "JuliaP1",
        text: "\
JuliaP1(ORIGIN) { ; the Julia set of z^2 + p1
  ; Try p1 = (-0.8, 0.156), (0.285, 0.01) or (-0.4, 0.6).
  c = p1
  if (|c| == 0)
    c = (-0.8, 0.156)
  endif
  z = pixel:
  z = sqr(z) + c
  |z| <= 4
}
",
    },
    Template {
        title: "Newton for z³ − 1",
        about: "Newton's method finding the three cube roots of 1; colors show how fast each point gets there.",
        name: "Newton3",
        text: "\
Newton3(XAXIS) { ; Newton's method for z^3 - 1 = 0
  z = pixel:
  z2 = sqr(z)
  z = z - (z2 * z - 1) / (3 * z2)
  ; keep going until z stops moving
  |z2 * z - 1| >= 0.000001
}
",
    },
    Template {
        title: "Blank",
        about: "The smallest formula: start, step, and when to stop.",
        name: "MyFormula",
        text: "\
MyFormula { ; describe your formula here
  ; Before the colon: run once per pixel.
  z = pixel:
  ; After the colon: run every step, until the last line is false.
  z = sqr(z) + pixel
  |z| <= 4
}
",
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FrmFile;

    #[test]
    fn every_template_compiles() {
        for t in TEMPLATES {
            let f = FrmFile::parse(Some("template.frm"), t.text);
            assert_eq!(f.entries.len(), 1, "{}", t.title);
            assert_eq!(f.entries[0].name, t.name);
            assert!(f.entries[0].unknown_symmetry.is_none(), "{}", t.title);
            f.compile(&f.entries[0])
                .unwrap_or_else(|e| panic!("{}: {e}", t.title));
            assert!(t.name.len() <= crate::FRACTINT_NAME_LEN);
        }
    }
}
