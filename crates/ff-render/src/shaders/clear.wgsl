// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Marks a rectangle of an image's records as not computed yet (see shift.rs).

struct Record {
    iter: f32,
    data0: f32,
    data1: f32,
    flags: u32,
}

const FLAG_EMPTY: u32 = 4294967295u;  // a pixel not computed yet

struct ClearParams {
    size: vec2<u32>,   // image size (row stride = size.x)
    ring: vec2<u32>,   // where pixel (0, 0) is kept: the records wrap around
    // the rectangle to mark, [x0, y0) to [x1, y1)
    lo: vec2<u32>,
    hi: vec2<u32>,
}

@group(0) @binding(0) var<uniform> params: ClearParams;
@group(0) @binding(1) var<storage, read_write> dst: array<Record>;

@compute @workgroup_size(8, 8, 1)
fn clear(@builtin(global_invocation_id) gid: vec3<u32>) {
    let x = gid.x + params.lo.x;
    let y = gid.y + params.lo.y;
    if (x >= params.hi.x || y >= params.hi.y || x >= params.size.x || y >= params.size.y) {
        return;
    }
    let px = (x + params.ring.x) % params.size.x;
    let py = (y + params.ring.y) % params.size.y;
    dst[py * params.size.x + px] = Record(0.0, 0.0, 0.0, FLAG_EMPTY);
}
