// SPDX-License-Identifier: GPL-3.0-or-later

//! Every program the formula compiler accepts must turn into WGSL that naga
//! validates: random formulas and mutated formula files go through the
//! compiler and the code generator. No GPU needed.

use ff_core::ir::ProgramParams;
use ff_formula::testgen::{mutate, random_formula, Rng};
use ff_formula::FrmFile;
use ff_render::{generate, shader_options, validate};

/// Compiles every entry of `text` and checks its shader; returns how many
/// entries compiled.
fn check(text: &str) -> usize {
    let file = FrmFile::parse(Some("fuzz.frm"), text);
    let mut compiled = 0;
    for entry in &file.entries {
        let Ok(program) = file.compile(entry) else {
            continue;
        };
        compiled += 1;
        let mut params = ProgramParams::default();
        // Smoothing on for even entries, off for odd ones: both shader shapes.
        if compiled % 2 == 1 {
            params.smooth_degree = None;
        }
        let bound = program.bind_fns(&params.fns);
        let wgsl = generate(&bound, shader_options(&params))
            .unwrap_or_else(|e| panic!("codegen failed: {e}\ninput:\n{text}"));
        if let Err(e) = validate(&wgsl) {
            panic!("invalid WGSL: {e}\ninput:\n{text}\nshader:\n{wgsl}");
        }
    }
    compiled
}

#[test]
fn random_formulas_generate_valid_wgsl() {
    let mut rng = Rng::new(0xc0de);
    for i in 0..400 {
        let n = check(&random_formula(&format!("R{i}"), &mut rng));
        assert_eq!(n, 1);
    }
}

#[test]
fn mutated_formulas_generate_valid_wgsl() {
    let small = "Small(XAXIS) { ; comment\n  z = pixel, c = p1, v = 0:\n  if (real(z) > 0 && |v| < 9)\n    z = z * z + c, v = v + 1\n  elseif (|z| < 0.5)\n    z = fn1(z) ^ 2.5 + rand\n  else\n    z = sqr(z) - pixel + whitesq * scrnpix / scrnmax\n  endif\n  |z| <= 4\n}\n";
    let builtins = include_str!("../../ff-formula/src/builtins.frm");
    let mut rng = Rng::new(0xfeed);
    let mut compiled = 0;
    for i in 0..2000 {
        let seed = if i % 50 == 0 { builtins } else { small };
        compiled += check(&mutate(seed, &mut rng));
    }
    // Most mutations still compile, so the generator is really exercised.
    assert!(compiled > 500, "only {compiled} mutated entries compiled");
}
