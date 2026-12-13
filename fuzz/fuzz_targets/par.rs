// SPDX-License-Identifier: GPL-3.0-or-later

//! `.par` reader, writer and resolver: no input may panic, and whatever is
//! read must read back the same after writing.

#![no_main]

use ff_formats::par::clean_entry_name;
use ff_formats::{resolve, ParEntry, ParFile};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text: String = data.iter().map(|&b| char::from(b)).collect();
    let file = ParFile::parse(Some("fuzz.par"), &text);
    for entry in &file.entries {
        let view = entry.view();
        if let Some(location) = &view.location {
            let _ = location.pixel_map([8, 6]);
        }
        let _ = resolve(&view, &file.formulas, &mut |name| Err(format!("no file {name}")));
        // The settings survive writing.
        let written = ParEntry {
            args: view.to_args(),
            ..entry.clone()
        };
        let back = ParFile::parse(None, &written.to_text());
        assert_eq!(back.entries.len(), 1, "{:?}", written.to_text());
        assert_eq!(back.entries[0].view().normalized(), view.normalized());
    }
    // The whole file survives writing.
    let back = ParFile::parse(None, &file.to_text());
    assert_eq!(back.entries.len(), file.entries.len());
    for (a, b) in file.entries.iter().zip(&back.entries) {
        assert_eq!(clean_entry_name(&a.name), b.name);
        assert_eq!(a.comments, b.comments);
        let pairs = |e: &ParEntry| -> Vec<(String, String)> {
            e.args.iter().map(|x| (x.key.clone(), x.value.clone())).collect()
        };
        assert_eq!(pairs(a), pairs(b));
    }
});
