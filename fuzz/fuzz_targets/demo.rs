// SPDX-License-Identifier: GPL-3.0-or-later

//! `.ffdemo` reader: no input may panic, every piece of text in a demo that
//! reads must parse as demo text, and a demo written back out must read the
//! same (writing it again gives the same file).

#![no_main]

use ff_formats::demo::{parse, parse_text};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let parsed = parse(Some("fuzz.ffdemo"), &text);
    for e in parsed.errors.iter().chain(&parsed.warnings) {
        let _ = e.to_string();
    }
    let Ok(demo) = parsed.ok() else { return };
    for (_, t) in demo.texts() {
        parse_text(t).expect("checked when read");
    }
    let _ = (demo.seconds(), demo.step_at(1.5), demo.length_label());
    let written = demo.to_toml();
    let again = parse(None, &written)
        .ok()
        .unwrap_or_else(|e| panic!("{e:?}\n{written}"));
    assert_eq!(again.to_toml(), written);
});
