// SPDX-License-Identifier: GPL-3.0-or-later

//! Stable-toolchain companion to the `cargo fuzz` targets in `fuzz/`: thousands
//! of mutated formula files go through the parser, the compiler and the
//! interpreter, and none may panic. Deterministic, so a failure replays.

use std::panic::{catch_unwind, AssertUnwindSafe};

use ff_core::ir::{FrameConsts, ProgramParams};
use ff_formula::testgen::{mutate, random_formula, Rng};
use ff_formula::{FrmFile, Interpreter, PixelInput};

/// Parses `text`, compiles every entry and runs each program on a few pixels.
fn exercise(text: &str) {
    let file = FrmFile::parse(Some("fuzz.frm"), text);
    for entry in &file.entries {
        let Ok(program) = file.compile(entry) else {
            continue;
        };
        let params = ProgramParams {
            max_iter: 16,
            ..ProgramParams::default()
        };
        let frame = FrameConsts::default();
        let mut it64 = Interpreter::<f64>::new(&program, &params, &frame);
        let mut it32 = Interpreter::<f32>::new(&program, &params, &frame);
        for (col, pixel) in [[0.0, 0.0], [-0.75, 0.1], [0.3, -0.6], [1e30, -1e30]]
            .into_iter()
            .enumerate()
        {
            let input = PixelInput {
                pixel,
                col: col as u32,
                row: 0,
            };
            let a = it64.run(&input);
            let b = it32.run(&input);
            assert!(a.count <= 16 && b.count <= 16, "{a:?} {b:?}");
        }
    }
}

fn check(text: &str) {
    if catch_unwind(AssertUnwindSafe(|| exercise(text))).is_err() {
        panic!("panicked on this input:\n{text:?}");
    }
}

#[test]
fn mutated_formula_files_never_panic() {
    let builtins = include_str!("../src/builtins.frm");
    let small = "Small(XAXIS) { ; comment\n  z = pixel, c = p1:\n  if (real(z) > 0)\n    z = z * z + c\n  elseif (|z| < 0.5)\n    z = fn1(z) ^ 2.5\n  else\n    z = sqr(z) - pixel\n  endif\n  |z| <= 4\n}\n";
    let mut rng = Rng::new(0x5eed);
    for i in 0..12000 {
        let seed = if i % 3 == 0 { builtins } else { small };
        check(&mutate(seed, &mut rng));
    }
}

#[test]
fn random_formulas_run() {
    let mut rng = Rng::new(0xf00d);
    for i in 0..2000 {
        check(&random_formula(&format!("R{i}"), &mut rng));
    }
}
