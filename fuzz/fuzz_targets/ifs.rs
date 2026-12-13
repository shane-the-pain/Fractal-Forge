// SPDX-License-Identifier: GPL-3.0-or-later

//! `.ifs` reader and chaos game: no input may panic, and what the reader
//! builds must survive being written back.

#![no_main]

use ff_formats::ifs::entries;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text: String = data.iter().map(|&b| char::from(b)).collect();
    for (_, entry) in entries(&text) {
        let Ok(system) = entry.system else { continue };
        let _ = system.sample(256, 1);
        let _ = ff_core::ifs::robust_bounds(&system.sample(256, 2));
        let written = system.to_text();
        let again = entries(&written);
        assert_eq!(again.len(), 1, "{written}");
        let (_, back) = &again[0];
        assert_eq!(back.system.as_ref().ok(), Some(&system), "{written}");
    }
});
