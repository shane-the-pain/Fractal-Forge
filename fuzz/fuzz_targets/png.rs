// SPDX-License-Identifier: GPL-3.0-or-later

//! PNG metadata readers (parameters, palette and coloring stored in an
//! image's text chunks): no input may panic.

#![no_main]

use ff_formats::png_meta::{
    is_png, png_map, png_par_text, png_text, png_texts, LOOK_KEYWORD,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = is_png(data);
    if let Ok(texts) = png_texts(data) {
        for (keyword, text) in &texts {
            assert!(!keyword.is_empty() || text.len() < usize::MAX);
        }
    }
    let _ = png_text(data, LOOK_KEYWORD);
    if let Some(par) = png_par_text(data) {
        let _ = ff_formats::ParFile::parse(None, &par);
    }
    if let Some(map) = png_map(data) {
        assert_eq!(map.len(), 256);
    }
});
