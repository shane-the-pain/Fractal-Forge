// SPDX-License-Identifier: GPL-3.0-or-later

//! The `.frm` language for `egui_code_editor`: which words to color, and
//! which to offer as completions, built from the formula language's own
//! word list ([`ff_formula::vocab::WORDS`]) so it cannot fall behind.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use egui_code_editor::{Color32Theme, ColorTheme, Completer, Syntax};
use ff_formula::vocab::{WordKind, FN_ONLY, WORDS};

/// Characters that never appear in a formula, standing in for the
/// multi-line comment markers the widget requires (`.frm` has none).
const NO_BLOCK_COMMENT: [&str; 2] = ["\u{1}\u{2}", "\u{2}\u{1}"];

fn words(kind: WordKind) -> impl Iterator<Item = &'static str> {
    WORDS
        .iter()
        .filter(move |w| w.kind == kind)
        .map(|w| w.name)
        .filter(|n| !FN_ONLY.contains(n))
}

/// Every word the autocomplete offers before the user's own: functions,
/// predefined variables and keywords, lower case.
pub fn completion_words() -> BTreeSet<&'static str> {
    words(WordKind::Function)
        .chain(words(WordKind::Variable))
        .chain(words(WordKind::Keyword))
        .collect()
}

fn base(language: &'static str) -> Syntax {
    Syntax::new(language)
        .with_comment(";")
        .with_comment_multiline(NO_BLOCK_COMMENT)
        .with_quotes(BTreeSet::new())
        .with_hyperlinks(BTreeSet::new())
        .with_word_start(['_'])
}

/// The widget compares case-insensitive words in upper case.
fn upper(kind: WordKind) -> BTreeSet<&'static str> {
    static UPPER: LazyLock<Vec<(WordKind, &'static str)>> = LazyLock::new(|| {
        WORDS
            .iter()
            .filter(|w| !FN_ONLY.contains(&w.name))
            .map(|w| {
                let s: &'static str = Box::leak(w.name.to_ascii_uppercase().into_boxed_str());
                (w.kind, s)
            })
            .collect()
    });
    UPPER
        .iter()
        .filter(|(k, _)| *k == kind)
        .map(|(_, s)| *s)
        .collect()
}

/// Coloring for `.frm` text: keywords, functions and predefined variables,
/// in any case, as Fractint reads them.
pub fn highlighting() -> Syntax {
    base("Fractint formula")
        .with_case_sensitive(false)
        .with_keywords(upper(WordKind::Keyword))
        .with_types(upper(WordKind::Function))
        .with_special(upper(WordKind::Variable))
}

/// The autocomplete, offering the language's words in lower case and the
/// words already in the text.
pub fn completer() -> Completer {
    let mut completer = Completer::new_with_syntax(&base("Fractint formula words"))
        .with_user_words()
        .with_auto_indent();
    for word in completion_words() {
        completer.push_word(word);
    }
    completer
}

/// The editor's colors for the app's light or dark theme.
pub fn theme(dark: bool) -> &'static Color32Theme {
    static DARK: LazyLock<Color32Theme> = LazyLock::new(|| ColorTheme::GITHUB_DARK.into());
    static LIGHT: LazyLock<Color32Theme> = LazyLock::new(|| ColorTheme::GITHUB_LIGHT.into());
    if dark {
        &DARK
    } else {
        &LIGHT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Autocomplete offers every function in the lexer's tables, every
    /// predefined variable and every keyword.
    #[test]
    fn autocomplete_offers_the_whole_language() {
        let offered = completion_words();
        for f in ff_formula::function_names() {
            assert!(offered.contains(f), "{f} is not offered");
        }
        for v in ff_formula::vocab::variable_names() {
            assert!(offered.contains(v), "{v} is not offered");
        }
        for k in ["if", "elseif", "else", "endif"] {
            assert!(offered.contains(k));
        }
        for f in FN_ONLY {
            assert!(!offered.contains(f), "{f} cannot be called");
        }
    }

    #[test]
    fn coloring_knows_words_in_any_case() {
        let s = highlighting();
        assert!(s.is_type("sin") && s.is_type("SIN") && s.is_type("Sqr"));
        assert!(s.is_keyword("endif") && s.is_keyword("If"));
        assert!(s.is_special("pixel") && s.is_special("Z"));
        assert!(!s.is_type("banana"));
    }
}
