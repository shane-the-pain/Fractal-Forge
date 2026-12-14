// SPDX-License-Identifier: GPL-3.0-or-later

//! Learning content readers (Explain blocks, the glossary and Field guide
//! pages): no input may panic, every text that reads must parse as demo text
//! once its fact placeholders are filled, and every link that reads must be
//! https.

#![no_main]

use ff_core::explain::Facts;
use ff_formats::demo::parse_text;
use ff_formats::learn::{fill, glossary, parse_explain, parse_glossary, parse_page, Depth};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let (blocks, errors) = parse_explain(Some("fuzz.toml"), &text, glossary());
    for e in &errors {
        let _ = e.to_string();
    }
    for b in &blocks {
        for t in b.texts(Depth::Math) {
            parse_text(&fill(t, &Facts::default())).expect("checked when read");
        }
        for l in &b.links {
            assert!(l.url.starts_with("https://"));
        }
    }
    let (entries, errors) = parse_glossary(Some("fuzz.toml"), &text);
    for e in &errors {
        let _ = e.to_string();
    }
    for e in &entries {
        parse_text(&e.short).expect("checked when read");
        parse_text(&e.long).expect("checked when read");
    }
    let (page, errors) = parse_page(Some("guide/fuzz.md"), "fuzz", &text, glossary());
    for e in &errors {
        let _ = e.to_string();
    }
    if let Some(page) = page {
        for (_, t) in page.all_texts() {
            parse_text(t).expect("checked when read");
        }
        for l in &page.links {
            assert!(l.url.starts_with("https://"));
        }
    }
});
