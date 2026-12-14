// SPDX-License-Identifier: GPL-3.0-or-later

//! Demo text: coach marks, captions and notes.
//!
//! A light markdown: `**bold**`, `*italic*`, `` `code` ``, a blank line
//! starts a new paragraph, and a line that starts with `- ` is a bullet.
//! Braces hold key chips and live values: `{key:Undo}` shows the Undo
//! command's key on this platform (so text cannot drift from the keymap),
//! `{mag}` the magnification as it changes, and so on (see [`Live`]).
//! `{{` and `}}` are literal braces. `[[orbit]]` links a glossary term
//! (shown as written), and `[[orbit|orbits]]` shows other words for it.

use super::ACTION_NAMES;

/// A piece of demo text.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// Text in one style.
    Text {
        /// The text.
        text: String,
        /// Bold.
        bold: bool,
        /// Italic.
        italic: bool,
        /// Code (monospace, no other styling).
        code: bool,
    },
    /// A key chip for a command (see [`ACTION_NAMES`]).
    Key(String),
    /// A live value.
    Live(Live),
    /// A glossary term, linked: hovering shows its definition.
    Term {
        /// The glossary entry, as written (looked up without case).
        term: String,
        /// The words shown.
        text: String,
    },
    /// A new paragraph starts.
    Paragraph,
    /// A bullet item starts.
    Bullet,
}

/// A value that updates as a demo plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Live {
    /// Magnification as 10^n.
    Mag,
    /// The arithmetic: f32, perturbation or floatexp.
    Precision,
    /// Max iterations in use.
    Iterations,
    /// Milliseconds the last frame took.
    FrameMs,
    /// Iterate passes since the step began.
    Rerenders,
    /// The fractal type's name.
    Type,
    /// A parameter, `p1` to `p5` (index 0 to 4).
    Param(u8),
    /// The Julia constant.
    JuliaC,
}

impl Live {
    /// Every live token, as written between braces.
    pub const TOKENS: &'static [&'static str] = &[
        "mag",
        "precision",
        "iterations",
        "frame_ms",
        "rerenders",
        "type",
        "param:p1",
        "param:p2",
        "param:p3",
        "param:p4",
        "param:p5",
        "julia_c",
    ];

    /// Reads a token (without braces).
    pub fn from_token(token: &str) -> Option<Self> {
        Some(match token {
            "mag" => Live::Mag,
            "precision" => Live::Precision,
            "iterations" => Live::Iterations,
            "frame_ms" => Live::FrameMs,
            "rerenders" => Live::Rerenders,
            "type" => Live::Type,
            "julia_c" => Live::JuliaC,
            _ => {
                let n: u8 = token.strip_prefix("param:p")?.parse().ok()?;
                return n.checked_sub(1).filter(|&i| i < 5).map(Live::Param);
            }
        })
    }
}

/// Builds pieces, merging runs of text in the same style.
#[derive(Default)]
struct Builder {
    pieces: Vec<Piece>,
    bold: bool,
    italic: bool,
}

impl Builder {
    fn push_text(&mut self, s: &str, code: bool) {
        if s.is_empty() {
            return;
        }
        let (bold, italic) = if code {
            (false, false)
        } else {
            (self.bold, self.italic)
        };
        if let Some(Piece::Text {
            text,
            bold: b,
            italic: i,
            code: c,
        }) = self.pieces.last_mut()
        {
            if *b == bold && *i == italic && *c == code {
                text.push_str(s);
                return;
            }
        }
        self.pieces.push(Piece::Text {
            text: s.to_string(),
            bold,
            italic,
            code,
        });
    }

    fn ends_with_space(&self) -> bool {
        match self.pieces.last() {
            None | Some(Piece::Paragraph | Piece::Bullet) => true,
            Some(Piece::Text { text, .. }) => text.ends_with(' '),
            Some(_) => false,
        }
    }
}

/// Parses demo text into pieces. An error gives the byte offset in `s`
/// and what is wrong.
pub fn parse_text(s: &str) -> Result<Vec<Piece>, (usize, String)> {
    let mut b = Builder::default();
    let mut offset = 0;
    let mut blank = false;
    for raw in s.split('\n') {
        let line_start = offset;
        offset += raw.len() + 1;
        let line = raw.trim_end_matches('\r');
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            blank = true;
            continue;
        }
        let indent = line.len() - trimmed.len();
        let (content, content_start) = if let Some(rest) = trimmed.strip_prefix("- ") {
            if !b.pieces.is_empty() && blank {
                b.pieces.push(Piece::Paragraph);
            }
            b.pieces.push(Piece::Bullet);
            b.bold = false;
            b.italic = false;
            (rest, line_start + indent + 2)
        } else {
            if blank && !b.pieces.is_empty() {
                b.pieces.push(Piece::Paragraph);
                b.bold = false;
                b.italic = false;
            } else if !b.ends_with_space() {
                b.push_text(" ", false);
            }
            (trimmed, line_start + indent)
        };
        blank = false;
        inline(&mut b, content, content_start)?;
    }
    // Trailing spaces from joined lines say nothing.
    if let Some(Piece::Text { text, .. }) = b.pieces.last_mut() {
        let len = text.trim_end().len();
        text.truncate(len);
        if text.is_empty() {
            b.pieces.pop();
        }
    }
    Ok(b.pieces)
}

/// One line's inline markup.
fn inline(b: &mut Builder, line: &str, base: usize) -> Result<(), (usize, String)> {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut run = String::new();
    while i < line.len() {
        let c = line[i..].chars().next().unwrap_or(' ');
        match c {
            '{' if bytes.get(i + 1) == Some(&b'{') => {
                run.push('{');
                i += 2;
            }
            '}' if bytes.get(i + 1) == Some(&b'}') => {
                run.push('}');
                i += 2;
            }
            '}' => return Err((base + i, "a lone `}` (write `}}` for a brace)".into())),
            '{' => {
                let Some(close) = line[i + 1..].find('}') else {
                    return Err((base + i, "`{` is not closed on this line".into()));
                };
                let token = &line[i + 1..i + 1 + close];
                b.push_text(&run, false);
                run.clear();
                if let Some(name) = token.strip_prefix("key:") {
                    if !ACTION_NAMES.contains(&name) {
                        return Err((base + i, format!("`{{{token}}}`: no command `{name}`")));
                    }
                    b.pieces.push(Piece::Key(name.to_string()));
                } else if let Some(live) = Live::from_token(token) {
                    b.pieces.push(Piece::Live(live));
                } else {
                    return Err((
                        base + i,
                        format!(
                            "unknown `{{{token}}}`; use {{key:Command}} or one of {}",
                            Live::TOKENS.join(", ")
                        ),
                    ));
                }
                i += close + 2;
            }
            '[' if bytes.get(i + 1) == Some(&b'[') => {
                let Some(close) = line[i + 2..].find("]]") else {
                    return Err((base + i, "`[[` is not closed with `]]` on this line".into()));
                };
                let inner = &line[i + 2..i + 2 + close];
                let (term, shown) = inner.split_once('|').unwrap_or((inner, inner));
                let (term, shown) = (term.trim(), shown.trim());
                if term.is_empty() || shown.is_empty() || inner.contains('[') {
                    return Err((
                        base + i,
                        format!("`[[{inner}]]`: write [[term]] or [[term|words]]"),
                    ));
                }
                b.push_text(&run, false);
                run.clear();
                b.pieces.push(Piece::Term {
                    term: term.to_string(),
                    text: shown.to_string(),
                });
                i += close + 4;
            }
            '`' => {
                let Some(close) = line[i + 1..].find('`') else {
                    return Err((base + i, "`` ` `` is not closed on this line".into()));
                };
                b.push_text(&run, false);
                run.clear();
                b.push_text(&line[i + 1..i + 1 + close], true);
                i += close + 2;
            }
            '*' => {
                b.push_text(&run, false);
                run.clear();
                if bytes.get(i + 1) == Some(&b'*') {
                    b.bold = !b.bold;
                    i += 2;
                } else {
                    b.italic = !b.italic;
                    i += 1;
                }
            }
            _ => {
                run.push(c);
                i += c.len_utf8();
            }
        }
    }
    b.push_text(&run, false);
    Ok(())
}

/// The text with markup removed and chips and live values written as
/// `[name]`: for logs, tests and search.
pub fn plain(pieces: &[Piece]) -> String {
    let mut out = String::new();
    for p in pieces {
        match p {
            Piece::Text { text, .. } => out.push_str(text),
            Piece::Key(name) => {
                out.push('[');
                out.push_str(name);
                out.push(']');
            }
            Piece::Live(l) => out.push_str(&format!("[{l:?}]")),
            Piece::Term { text, .. } => out.push_str(text),
            Piece::Paragraph => out.push_str("\n\n"),
            Piece::Bullet => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("• ");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str, bold: bool, italic: bool, code: bool) -> Piece {
        Piece::Text {
            text: s.into(),
            bold,
            italic,
            code,
        }
    }

    #[test]
    fn markup_chips_and_live_values() {
        let p = parse_text("Press {key:JuliaToggle} to **jump in**, *now*.").unwrap();
        assert_eq!(
            p,
            vec![
                text("Press ", false, false, false),
                Piece::Key("JuliaToggle".into()),
                text(" to ", false, false, false),
                text("jump in", true, false, false),
                text(", ", false, false, false),
                text("now", false, true, false),
                text(".", false, false, false),
            ]
        );
        let p = parse_text("At {mag} with {precision}; c = {param:p1} {{not a chip}}").unwrap();
        assert!(p.contains(&Piece::Live(Live::Mag)));
        assert!(p.contains(&Piece::Live(Live::Precision)));
        assert!(p.contains(&Piece::Live(Live::Param(0))));
        assert!(plain(&p).ends_with("{not a chip}"));
    }

    #[test]
    fn glossary_terms() {
        let p = parse_text("Each [[orbit]] of the [[Julia set|Julia sets]] [x].").unwrap();
        assert_eq!(
            p,
            vec![
                text("Each ", false, false, false),
                Piece::Term {
                    term: "orbit".into(),
                    text: "orbit".into()
                },
                text(" of the ", false, false, false),
                Piece::Term {
                    term: "Julia set".into(),
                    text: "Julia sets".into()
                },
                text(" [x].", false, false, false),
            ]
        );
        assert_eq!(plain(&p), "Each orbit of the Julia sets [x].");
    }

    #[test]
    fn paragraphs_bullets_and_code() {
        let p = parse_text("One\nline.\n\nTwo `z*z + c` here.\n- first\n- second").unwrap();
        assert_eq!(
            plain(&p),
            "One line.\n\nTwo z*z + c here.\n• first\n• second"
        );
        assert!(p.contains(&text("z*z + c", false, false, true)));
    }

    #[test]
    fn bad_braces_are_located() {
        assert_eq!(parse_text("ok {key:Nope}").unwrap_err().0, 3);
        assert!(parse_text("{mag").is_err());
        assert!(parse_text("a } b").is_err());
        assert!(parse_text("{weird}").unwrap_err().1.contains("unknown"));
        assert_eq!(parse_text("x\n  {bad}").unwrap_err().0, 4);
        assert_eq!(parse_text("an [[orbit").unwrap_err().0, 3);
        assert!(parse_text("[[|x]]").is_err());
        assert!(parse_text("[[a|]]").is_err());
        assert!(parse_text("`open").is_err());
    }

    #[test]
    fn odd_input_never_panics() {
        for s in [
            "",
            "\n\n",
            "*",
            "**",
            "- ",
            "{",
            "}}",
            "é{key:Undo}ü",
            "\r\n- x\r\n",
            "[[",
            "[[]]",
            "[[é|]]",
            "[[a]]]",
        ] {
            let _ = parse_text(s);
        }
    }
}
