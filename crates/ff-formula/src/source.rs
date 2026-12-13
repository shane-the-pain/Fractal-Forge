// SPDX-License-Identifier: GPL-3.0-or-later

//! Splitting Fractint-style files into named entries.
//!
//! `.frm`, `.par`, `.l` and `.ifs` files share one layout: entries written as
//! `name [(symmetry)] [[presets]] { ... }`, with `;` comments outside and inside
//! entries. The rules here follow Fractint 20's entry scanner, so a file lists
//! the same entries it did there:
//!
//! * The `{` must be on the same line as the name; a line without one is ignored.
//! * An entry ends at the first `}` that is not inside a comment (entries do not
//!   nest).
//! * A second `{` before the `}` means the entry was not closed: scanning starts
//!   again at the beginning of that line (or at the next line, when the stray `{`
//!   is on the name's own line).
//! * Entries with an empty name or the name `comment` are comments, not entries.

use std::ops::Range;

use crate::Pos;

/// One entry in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name as written, including any `frm:`-style prefix.
    pub name: String,
    /// Text between the name and the `{` (symmetry and presets), trimmed.
    pub header: String,
    /// Where the name starts.
    pub pos: Pos,
    /// Byte range of the whole entry, from the name to the closing `}` inclusive.
    pub span: Range<usize>,
    /// Byte range of the body, between `{` and `}`.
    pub body: Range<usize>,
    /// Position of the first byte of the body (just after the `{`).
    pub body_pos: Pos,
}

impl Entry {
    /// The name without an `frm:`, `par:`, `ifs:` or `lsys:` prefix, and that
    /// prefix (lower case) if there is one.
    pub fn split_prefix(&self) -> (Option<&'static str>, &str) {
        for prefix in ["frm:", "par:", "ifs:", "lsys:"] {
            if self.name.len() >= prefix.len()
                && self.name.is_char_boundary(prefix.len())
                && self.name[..prefix.len()].eq_ignore_ascii_case(prefix)
            {
                return (Some(prefix), &self.name[prefix.len()..]);
            }
        }
        (None, &self.name)
    }
}

/// Byte-level cursor with line and column tracking (columns count characters).
#[derive(Clone, Debug)]
pub(crate) struct Cursor<'a> {
    text: &'a str,
    pub(crate) offset: usize,
    pub(crate) pos: Pos,
}

impl<'a> Cursor<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self {
            text,
            offset: 0,
            pos: Pos { line: 1, col: 1 },
        }
    }

    pub(crate) fn at(text: &'a str, offset: usize, pos: Pos) -> Self {
        Self { text, offset, pos }
    }

    /// The next character, or `None` at the end of the text or at a Ctrl-Z, which
    /// DOS-era files use as an end-of-file mark.
    pub(crate) fn peek(&self) -> Option<char> {
        self.text[self.offset..]
            .chars()
            .next()
            .filter(|&c| c != '\u{1a}')
    }

    pub(crate) fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.offset += c.len_utf8();
        if c == '\n' {
            self.pos.line += 1;
            self.pos.col = 1;
        } else {
            self.pos.col += 1;
        }
        Some(c)
    }

    /// Skips to the end of the line, leaving the newline unread.
    pub(crate) fn skip_line(&mut self) {
        while let Some(c) = self.peek() {
            if c == '\n' || c == '\r' {
                break;
            }
            self.bump();
        }
    }
}

/// Lists the entries in `text`.
pub fn scan_entries(text: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut cur = Cursor::new(text);
    'top: loop {
        // Skip blank space and comment lines.
        loop {
            match cur.peek() {
                None => break 'top,
                Some(' ' | '\t' | '\n' | '\r') => {
                    cur.bump();
                }
                Some(';') => cur.skip_line(),
                Some(_) => break,
            }
        }
        let name_start = cur.offset;
        let name_pos = cur.pos;
        let name_line = cur.pos.line;
        // The name runs up to white space or one of `([{;`.
        while let Some(c) = cur.peek() {
            if matches!(c, ' ' | '\t' | '(' | ';' | '[' | '{' | '\n' | '\r') {
                break;
            }
            cur.bump();
        }
        let name_end = cur.offset;
        // The `{` must follow on the same line.
        loop {
            match cur.peek() {
                None => break 'top,
                Some('{') => break,
                Some('\n' | '\r' | ';') => continue 'top,
                Some(_) => {
                    cur.bump();
                }
            }
        }
        let header_end = cur.offset;
        cur.bump(); // the `{`
        let body_start = cur.offset;
        let body_pos = cur.pos;
        let mut line_start = cur.clone();
        loop {
            match cur.peek() {
                None => break 'top,
                Some('}') => break,
                Some(';') => cur.skip_line(),
                Some('{') => {
                    // Unclosed entry: rescan from this line (or the next one, if
                    // the stray brace is on the name's own line).
                    if cur.pos.line == name_line {
                        cur.skip_line();
                    } else {
                        cur = line_start;
                    }
                    continue 'top;
                }
                Some(c) => {
                    cur.bump();
                    if c == '\n' {
                        line_start = cur.clone();
                    }
                }
            }
        }
        let body_end = cur.offset;
        cur.bump(); // the `}`
        let name = text[name_start..name_end].to_string();
        if name.is_empty() || name.eq_ignore_ascii_case("comment") {
            continue;
        }
        entries.push(Entry {
            name,
            header: text[name_end..header_end].trim().to_string(),
            pos: name_pos,
            span: name_start..cur.offset,
            body: body_start..body_end,
            body_pos,
        });
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_entries_and_skips_comments() {
        let text = "; a comment line\n\
                    First(XAXIS) { ; note\n  z = pixel:\n  z = z*z + pixel\n  |z| < 4 }\n\
                    {--- just a banner ---}\n\
                    comment { ignored }\n\
                    \n\
                    Second [float=y] {\n z = z }\n";
        let e = scan_entries(text);
        let names: Vec<_> = e.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["First", "Second"]);
        assert_eq!(e[0].header, "(XAXIS)");
        assert_eq!(e[0].pos, Pos { line: 2, col: 1 });
        assert_eq!(e[1].header, "[float=y]");
        assert_eq!(&text[e[1].body.clone()], "\n z = z ");
        assert_eq!(e[1].body_pos, Pos { line: 9, col: 19 });
        assert!(text[e[0].span.clone()].starts_with("First(XAXIS) {"));
        assert!(text[e[0].span.clone()].ends_with('}'));
    }

    #[test]
    fn brace_must_be_on_the_name_line() {
        let e = scan_entries("Lonely\n{ z = z }\nOk { z }");
        // "Lonely" has no brace on its line, and "{ z = z }" has an empty name.
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].name, "Ok");
    }

    #[test]
    fn closing_brace_in_comment_does_not_end_entry() {
        let e = scan_entries("A { z = 1 ; } not yet\n z = 2 }\nB { z }");
        assert_eq!(e.len(), 2);
        assert!(e[0].body.len() > 10);
    }

    #[test]
    fn unclosed_entry_restarts_at_the_next_entry_line() {
        let text = "Broken { z = 1\n z = 2\nNext { z = 3 }\n";
        let e = scan_entries(text);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].name, "Next");
    }

    #[test]
    fn prefixes_split_off() {
        let e = scan_entries("frm:Thing { z }\nplain { z }");
        assert_eq!(e[0].split_prefix(), (Some("frm:"), "Thing"));
        assert_eq!(e[1].split_prefix(), (None, "plain"));
    }

    #[test]
    fn odd_input_never_panics() {
        for text in [
            "",
            "{",
            "}",
            "a {",
            "a { ;",
            "é { ü }",
            "\u{1a}x { }",
            "x\r\n{ }",
        ] {
            let _ = scan_entries(text);
        }
        // Ctrl-Z ends the file.
        assert!(scan_entries("\u{1a}A { z }").is_empty());
    }
}
