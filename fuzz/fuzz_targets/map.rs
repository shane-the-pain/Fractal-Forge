// SPDX-License-Identifier: GPL-3.0-or-later

//! `.map` reader and inline `colors=` decoder: no input may panic, and what
//! they read must survive being written back.

#![no_main]

use ff_formats::colors::{decode_inline, encode_inline};
use ff_formats::map::{write_map, MapFile, MapFill};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text: String = data.iter().map(|&b| char::from(b)).collect();
    let map = MapFile::parse(&text);
    let full = map.to_256(MapFill::Stretch);
    assert_eq!(full.len(), 256);
    let _ = map.to_256(MapFill::PadBlack);
    assert_eq!(MapFile::parse(&write_map(&full)).colors, full);
    let (colors, _) = decode_inline(&text);
    assert_eq!(colors.len(), 256);
    assert_eq!(decode_inline(&encode_inline(&colors)).0, colors);
});
