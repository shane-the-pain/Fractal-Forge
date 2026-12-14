// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The formula iterate pass's parameters and bindings (see codegen.rs). The
// generated shader is this file, common.wgsl and the formula's own code.

struct Params {
    size: vec2<u32>,          // active image size in pixels (row stride = size.x)
    max_iter: u32,
    options: u32,             // OPT_* bits
    center: vec2<f32>,        // complex point at the middle of the image
    step_x: vec2<f32>,        // complex step for one pixel to the right
    step_y: vec2<f32>,        // complex step for one pixel up
    bailout: f32,             // the bailout limit (Fractint's rqlim)
    smooth_degree: f32,       // degree for smooth colouring
    p1: vec2<f32>,
    p2: vec2<f32>,
    p3: vec2<f32>,
    p4: vec2<f32>,
    p5: vec2<f32>,
    scrnmax: vec2<f32>,       // `scrnmax`
    frame_center: vec2<f32>,  // `center`
    magxmag: vec2<f32>,       // `magxmag`
    rotskew: vec2<f32>,       // `rotskew`
    rand_seed: u32,
    ismand: f32,
    proximity: f32,           // Fractint's closeprox (epscross, fmod)
    closenuff: f32,           // periodicity tolerance (inside=period)
    period_incr: u32,         // saves before the period check lengthens its interval
    row_offset: u32,          // first row of this dispatch (images render in bands)
    origin: vec2<u32>,        // this image's top-left pixel in the whole picture (tiles)
    row_end: u32,             // end of this dispatch's rows (whole workgroups overshoot)
    col_offset: u32,          // first column of this dispatch (strips exposed by a pan)
    col_end: u32,             // end of this dispatch's columns
    _pad0: u32,
    ring: vec2<u32>,          // where pixel (0, 0) is kept: the records wrap around
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read_write> records: array<Record>;

// The record that holds pixel (col, row): the records wrap around from the
// ring origin (RenderTarget::ring), which a pan moves.
fn record_index(col: u32, row: u32) -> u32 {
    let x = (col + params.ring.x) % params.size.x;
    let y = (row + params.ring.y) % params.size.y;
    return y * params.size.x + x;
}

// ff_core::PixelMap::pixel_f32
fn pixel_coord(col: u32, row: u32) -> vec2<f32> {
    let half_size = vec2<f32>(params.size) * 0.5;
    let px = f32(col) + 0.5 - half_size.x;
    let py = half_size.y - (f32(row) + 0.5);
    return params.center + px * params.step_x + py * params.step_y;
}
