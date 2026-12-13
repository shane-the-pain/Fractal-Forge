// SPDX-License-Identifier: GPL-3.0-or-later

//! `.par` reader and resolver: no input may panic.

#![no_main]

use ff_formats::{resolve, ParFile};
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
    }
});
