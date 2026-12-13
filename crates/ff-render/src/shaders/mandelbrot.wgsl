// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Iterate pass for the built-in Mandelbrot type in f32 (M0).
// Writes one 16-byte record per pixel; see ff_core::record::PixelRecord.
// ff_core::reference::mandelbrot_f32 mirrors this shader operation for operation
// and is the oracle for the GPU/CPU agreement test. Keep the two in step.

struct Params {
    size: vec2<u32>,      // active image size in pixels (row stride = size.x)
    max_iter: u32,
    options: u32,         // bit 0: interior (cardioid and period-2 bulb) shortcut
    center: vec2<f32>,    // complex point at the middle of the image
    step: f32,            // complex units per pixel
    bailout_sq: f32,      // escape when |z|^2 exceeds this
}

struct Record {
    iter: f32,            // smooth iteration count, negative = inside
    angle_de: u32,        // pack2x16float(final_angle, de)
    inside_aux: u32,      // pack2x16float(inside_val, aux)
    flags: u32,
}

const FLAG_ESCAPED: u32 = 1u;
const FLAG_MAX_ITER: u32 = 2u;
const FLAG_INTERIOR_SHORTCUT: u32 = 16u;
const OPTION_INTERIOR_CHECK: u32 = 1u;

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read_write> records: array<Record>;

fn in_cardioid_or_bulb(c: vec2<f32>) -> bool {
    let x = c.x - 0.25;
    let y2 = c.y * c.y;
    let q = x * x + y2;
    let in_cardioid = q * (q + x) <= 0.25 * y2;
    let bx = c.x + 1.0;
    let in_bulb = bx * bx + y2 <= 0.0625;
    return in_cardioid || in_bulb;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.size.x || gid.y >= params.size.y) {
        return;
    }
    let index = gid.y * params.size.x + gid.x;
    let half_size = vec2<f32>(params.size) * 0.5;
    let px = f32(gid.x) + 0.5 - half_size.x;
    let py = half_size.y - (f32(gid.y) + 0.5);
    let c = vec2<f32>(params.center.x + px * params.step, params.center.y + py * params.step);

    if ((params.options & OPTION_INTERIOR_CHECK) != 0u && in_cardioid_or_bulb(c)) {
        records[index] = Record(-1.0, 0u, 0u, FLAG_MAX_ITER | FLAG_INTERIOR_SHORTCUT);
        return;
    }

    var z = vec2<f32>(0.0, 0.0);
    var n = 0u;
    var mag2 = 0.0;
    loop {
        if (n >= params.max_iter) {
            break;
        }
        let x2 = z.x * z.x;
        let y2 = z.y * z.y;
        mag2 = x2 + y2;
        if (mag2 > params.bailout_sq) {
            break;
        }
        z = vec2<f32>(x2 - y2 + c.x, 2.0 * z.x * z.y + c.y);
        n = n + 1u;
    }

    if (mag2 > params.bailout_sq) {
        let smooth_iter = max(f32(n) + 1.0 - log2(0.5 * log(mag2)), 0.0);
        let angle = atan2(z.y, z.x);
        records[index] = Record(smooth_iter, pack2x16float(vec2<f32>(angle, 0.0)), 0u, FLAG_ESCAPED);
    } else {
        records[index] = Record(-1.0, 0u, pack2x16float(vec2<f32>(min(dot(z, z), 65504.0), 0.0)), FLAG_MAX_ITER);
    }
}
