// SPDX-License-Identifier: GPL-3.0-or-later

//! Stable-toolchain companion to the `cargo fuzz` targets in `fuzz/`: thousands
//! of mutated `.par` files are read and resolved, and none may panic.

use std::panic::{catch_unwind, AssertUnwindSafe};

use ff_formats::{resolve, ParFile};
use ff_formula::testgen::{mutate, Rng};

const SAMPLE: &str = include_str!("../../ff-cli/tests/fixtures/m1.par");

fn exercise(text: &str) {
    let file = ParFile::parse(Some("fuzz.par"), text);
    for entry in &file.entries {
        let view = entry.view();
        let _ = view.location.as_ref().map(|l| l.pixel_map([8, 6]));
        let _ = resolve(&view, &file.formulas, &mut |name| {
            Err(format!("no file {name}"))
        });
    }
}

#[test]
fn mutated_par_files_never_panic() {
    let mut rng = Rng::new(0xbeef);
    for _ in 0..12000 {
        let text = mutate(SAMPLE, &mut rng);
        if catch_unwind(AssertUnwindSafe(|| exercise(&text))).is_err() {
            panic!("panicked on this input:\n{text:?}");
        }
    }
}
