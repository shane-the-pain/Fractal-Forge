// SPDX-License-Identifier: GPL-3.0-or-later

//! `.l` reader and turtle: no input may panic, drawing stays within its
//! segment cap, and what the reader builds must survive being written back.

#![no_main]

use ff_formats::lsys::entries;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text: String = data.iter().map(|&b| char::from(b)).collect();
    for (_, entry) in entries(&text) {
        let Ok(system) = entry.system else { continue };
        // Low orders and a small cap keep each run quick.
        let order = u32::from(data.first().copied().unwrap_or(0) % 4);
        let drawing = system.draw(order, 2_000);
        assert!(drawing.segments.len() <= 2_000);
        let written = system.to_text();
        let again = entries(&written);
        assert_eq!(again.len(), 1, "{written}");
        let (_, back) = &again[0];
        assert_eq!(back.system.as_ref().ok(), Some(&system), "{written}");
    }
});
