// SPDX-License-Identifier: GPL-3.0-or-later

//! Stable-toolchain companion to the `cargo fuzz` targets in `fuzz/`: thousands
//! of mutated `.par` files are read, resolved and written, none may panic, and
//! each reads back the same after writing.

use std::panic::{catch_unwind, AssertUnwindSafe};

use ff_formats::par::clean_entry_name;
use ff_formats::{resolve, ParEntry, ParFile};
use ff_formula::testgen::{mutate, Rng};

const SAMPLES: [&str; 2] = [
    include_str!("../../ff-cli/tests/fixtures/m1.par"),
    include_str!("../../ff-cli/tests/fixtures/m3.par"),
];

fn exercise(text: &str) {
    let file = ParFile::parse(Some("fuzz.par"), text);
    for entry in &file.entries {
        let view = entry.view();
        let _ = view.location.as_ref().map(|l| l.pixel_map([8, 6]));
        let _ = resolve(&view, &file.formulas, &mut |name| {
            Err(format!("no file {name}"))
        });
        let written = ParEntry {
            args: view.to_args(),
            ..entry.clone()
        };
        let back = ParFile::parse(None, &written.to_text());
        assert_eq!(back.entries.len(), 1, "{:?}", written.to_text());
        assert_eq!(back.entries[0].view().normalized(), view.normalized());
    }
    let back = ParFile::parse(None, &file.to_text());
    assert_eq!(
        back.entries.len(),
        file.entries.len(),
        "{:?}",
        file.to_text()
    );
    for (a, b) in file.entries.iter().zip(&back.entries) {
        assert_eq!(clean_entry_name(&a.name), b.name);
        assert_eq!(a.comments, b.comments);
        let pairs = |e: &ParEntry| -> Vec<(String, String)> {
            e.args
                .iter()
                .map(|x| (x.key.clone(), x.value.clone()))
                .collect()
        };
        assert_eq!(pairs(a), pairs(b));
    }
}

#[test]
fn mutated_par_files_never_panic() {
    let mut rng = Rng::new(0xbeef);
    for i in 0..12000 {
        let text = mutate(SAMPLES[i % 2], &mut rng);
        if catch_unwind(AssertUnwindSafe(|| exercise(&text))).is_err() {
            panic!("panicked on this input:\n{text:?}");
        }
    }
}
