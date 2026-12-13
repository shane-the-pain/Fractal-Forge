// SPDX-License-Identifier: GPL-3.0-or-later

//! `.frm` reader, compiler and interpreter: no input may panic.

#![no_main]

use ff_core::ir::{FrameConsts, ProgramParams};
use ff_formula::{FrmFile, Interpreter, PixelInput};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Fractint read bytes; map them one to one, as the app does for non-UTF-8 files.
    let text: String = data.iter().map(|&b| char::from(b)).collect();
    let file = FrmFile::parse(Some("fuzz.frm"), &text);
    for entry in &file.entries {
        let Ok(program) = file.compile(entry) else { continue };
        let params = ProgramParams {
            max_iter: 8,
            ..ProgramParams::default()
        };
        let frame = FrameConsts::default();
        let mut it = Interpreter::<f32>::new(&program, &params, &frame);
        for pixel in [[0.0, 0.0], [-0.75, 0.1], [1e30, -1e30]] {
            let out = it.run(&PixelInput { pixel, col: 0, row: 0 });
            assert!(out.count <= 8);
        }
    }
});
