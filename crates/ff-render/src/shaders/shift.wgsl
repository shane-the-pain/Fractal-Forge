// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Moving an image's records when the view pans (see shift.rs), and marking
// records as not computed yet.

struct Record {
    iter: f32,
    data0: f32,
    data1: f32,
    flags: u32,
}

const FLAG_EMPTY: u32 = 4294967295u;  // a pixel not computed yet

struct ShiftParams {
    size: vec2<u32>,   // image size (row stride = size.x)
    d: vec2<i32>,      // the image moves this many pixels right and down
    // `clear`: the rectangle to mark, [x0, y0) to [x1, y1)
    lo: vec2<u32>,
    hi: vec2<u32>,
}

@group(0) @binding(0) var<uniform> params: ShiftParams;
@group(0) @binding(1) var<storage, read_write> dst: array<Record>;
@group(0) @binding(2) var<storage, read> src: array<Record>;

// dst[x, y] = src[x - d.x, y - d.y], or not computed where that is outside.
@compute @workgroup_size(8, 8, 1)
fn shift(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.size.x || gid.y >= params.size.y) {
        return;
    }
    let sx = i32(gid.x) - params.d.x;
    let sy = i32(gid.y) - params.d.y;
    let i = gid.y * params.size.x + gid.x;
    if (sx < 0 || sy < 0 || sx >= i32(params.size.x) || sy >= i32(params.size.y)) {
        dst[i] = Record(0.0, 0.0, 0.0, FLAG_EMPTY);
    } else {
        dst[i] = src[u32(sy) * params.size.x + u32(sx)];
    }
}
