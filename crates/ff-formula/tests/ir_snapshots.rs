// SPDX-License-Identifier: GPL-3.0-or-later

//! `insta` snapshots of the IR the compiler emits (SPEC.md, "Testing"). A
//! change in the snapshots is a change in what every GPU shader and CPU run
//! computes: review it with `cargo insta review` (or rerun with
//! `INSTA_UPDATE=always` and read the diff) before committing.

use ff_core::ir::Func;
use ff_formula::{builtins, FrmFile};

fn compile(text: &str) -> String {
    let file = FrmFile::parse(Some("snap.frm"), text);
    let program = file
        .compile(&file.entries[0])
        .unwrap_or_else(|e| panic!("{e}"));
    program.to_string()
}

#[test]
fn quadratic() {
    insta::assert_snapshot!(compile(
        "Quad(XAXIS) { z = pixel, c = p1: z = z * z + c + pixel, |z| <= 4 }"
    ));
}

#[test]
fn branches_and_user_variables() {
    insta::assert_snapshot!(compile(
        "Branchy {
           z = 0, v = pixel, n = 0:
           if (real(z) > 0 && n < 10)
             z = sqr(z) + v, n = n + 1
           elseif (|z| < 0.25)
             z = z ^ 3 - v
           else
             z = conj(z) * v
           endif
           |z| <= 16
         }"
    ));
}

#[test]
fn functions_powers_and_predefined_values() {
    insta::assert_snapshot!(compile(
        "Mixed {
           z = pixel * magxmag + center, t = rand:
           z = fn1(z) ^ 2.5 + fn2(p2) / (z - 1) + whitesq * scrnpix / scrnmax + pi + e,
           lastsqr <= p3 + maxit
         }"
    ));
}

#[test]
fn builtin_types_bind_their_functions() {
    let t = builtins::find("lambdafn").expect("lambdafn");
    let mut fns = Func::DEFAULT_FNS;
    fns[0] = Func::Cosh;
    let program = t.program(&fns).bind_fns(&fns);
    insta::assert_snapshot!(program.to_string());
}

#[test]
fn magnet_is_written_around_its_fixed_point() {
    let t = builtins::find("magnet1m").expect("magnet1m");
    insta::assert_snapshot!(t.program(&Func::DEFAULT_FNS).to_string());
}
