// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The perturbation iterate pass's parameters and bindings (see perturb.rs and
// ff_core::deep). The shader is this file, common.wgsl, one of the number
// files (perturb_f32.wgsl or perturb_floatexp.wgsl) and perturb_main.wgsl.

struct Params {
    size: vec2<u32>,          // image size in pixels
    max_iter: u32,
    options: u32,             // OPT_* bits (perturb_main.wgsl)
    row_offset: u32,          // first row of this dispatch
    row_count: u32,           // rows in this dispatch
    degree: u32,              // d in z^d + c
    init_kind: u32,           // 0: z = pixel (+ p1), 1: z = pixel^d + p1
    bailout_test: u32,        // ff_core::ir::BailoutTest, in BailoutTest::ALL order
    bailout: f32,
    smooth_degree: f32,
    glitch_log2: f32,         // Pauldelbrot's tolerance, as log2
    p1: vec2<f32>,
    ref_c: vec2<f32>,         // the reference point, rounded
    offset_m: vec2<f32>,      // image centre minus reference point (floatexp)
    offset_e: i32,
    julia: u32,               // 1: c is p1 for every pixel
    step_x_m: vec2<f32>,      // complex step for one pixel to the right (floatexp)
    step_x_e: i32,
    start_m: u32,             // index in the start segment where pixels begin
    step_y_m: vec2<f32>,      // complex step for one pixel up (floatexp)
    step_y_e: i32,
    start_base: u32,          // start segment of the reference values
    start_len: u32,
    start_first: u32,
    start_levels: u32,
    zero_base: u32,           // the orbit from zero (rebasing target)
    zero_len: u32,
    zero_first: u32,
    zero_levels: u32,
    col_offset: u32,          // first column of this dispatch
    col_count: u32,           // columns in this dispatch
    _pad0: u32,
    ring: vec2<u32>,          // where pixel (0, 0) is kept: the records wrap around
}

// The record that holds pixel (col, row): the records wrap around from the
// ring origin (RenderTarget::ring), which a pan moves.
fn record_index(col: u32, row: u32) -> u32 {
    let x = (col + params.ring.x) % params.size.x;
    let y = (row + params.ring.y) % params.size.y;
    return y * params.size.x + x;
}

// A reference orbit value, floatexp: m × 2^e.
struct RefValue {
    m: vec2<f32>,
    e: i32,
    _pad: i32,
}

// δz' = A δz + B δc for 2^level steps, valid while log2|δz| < r_log2.
struct BlaEntry {
    a: vec2<f32>,
    a_e: i32,
    r_log2: f32,
    b: vec2<f32>,
    b_e: i32,
    _pad: i32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read_write> records: array<Record>;
@group(0) @binding(2) var<storage, read> refs: array<RefValue>;
@group(0) @binding(3) var<storage, read> blas: array<BlaEntry>;
// (offset, count) of each level: segment * 32 + level.
@group(0) @binding(4) var<storage, read> bla_levels: array<vec2<u32>>;
// [0]: pixels flagged as glitched.
@group(0) @binding(5) var<storage, read_write> counters: array<atomic<u32>>;
