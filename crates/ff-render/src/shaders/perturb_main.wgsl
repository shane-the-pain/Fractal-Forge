// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The perturbation iterate pass: each pixel iterates its difference δz from a
// high-precision reference orbit. Mirrors ff_core::deep::perturb_pixel step for
// step; keep them in step (the deep-zoom tests compare both).

const OPT_BLA: u32 = 1u;
const OPT_REBASE: u32 = 2u;
const OPT_GLITCH_CHECK: u32 = 4u;
const OPT_ONLY_GLITCHED: u32 = 8u;
const OPT_SMOOTH: u32 = 16u;
const MAX_LEVELS: u32 = 32u;

fn load_ref(i: u32) -> D {
    let r = refs[i];
    return d_from(r.m, r.e);
}

// True while `a` is inside the bailout (codegen.rs's bail_continue, chosen at
// run time).
fn bail_continue(a: vec2<f32>) -> bool {
    let b = params.bailout;
    let x2 = a.x * a.x;
    let y2 = a.y * a.y;
    switch (params.bailout_test) {
        case 1u: {
            return !(x2 >= b);
        }
        case 2u: {
            return !(y2 >= b);
        }
        case 3u: {
            return !(x2 >= b || y2 >= b);
        }
        case 4u: {
            return !(x2 >= b && y2 >= b);
        }
        case 5u: {
            let s = abs(a.x) + abs(a.y);
            return !(s * s >= b);
        }
        case 6u: {
            let s = a.x + a.y;
            return !(s * s >= b);
        }
        default: {
            return !(x2 + y2 >= b);
        }
    }
}

// (Z + dz)^d - Z^d + dc by Horner on the binomial expansion
// (ff_core::deep::perturb_step).
fn perturb_step(zr: D, dz: D, dc: D) -> D {
    let d = params.degree;
    var p = d_add(dz, d_scale(zr, f32(d)));
    var zpow = zr;
    var coef = f32(d);
    var k = d - 1u;
    loop {
        if (k <= 1u) {
            break;
        }
        coef = coef * f32(k) / f32(d - k + 1u);
        zpow = d_mul(zpow, zr);
        p = d_add(d_mul(p, dz), d_scale(zpow, coef));
        k = k - 1u;
    }
    return d_add(d_mul(p, dz), dc);
}

fn c_powu(z: vec2<f32>, d: u32) -> vec2<f32> {
    var r = z;
    for (var i = 1u; i < d; i = i + 1u) {
        r = c_mul(r, z);
    }
    return r;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.col_count || gid.y >= params.row_count) {
        return;
    }
    let col = gid.x + params.col_offset;
    let row = gid.y + params.row_offset;
    if (col >= params.size.x || row >= params.size.y) {
        return;
    }
    let index = row * params.size.x + col;
    // Glitch correction redoes glitched pixels only, never ones not yet
    // computed (FLAG_EMPTY sets every bit).
    let old_flags = records[index].flags;
    if ((params.options & OPT_ONLY_GLITCHED) != 0u
        && ((old_flags & FLAG_GLITCH) == 0u || old_flags == FLAG_EMPTY)) {
        return;
    }
    let half_size = vec2<f32>(params.size) * 0.5;
    let px = f32(col) + 0.5 - half_size.x;
    let py = half_size.y - (f32(row) + 0.5);
    let dc = d_add(
        d_from(params.offset_m, params.offset_e),
        d_add(
            d_scale(d_from(params.step_x_m, params.step_x_e), px),
            d_scale(d_from(params.step_y_m, params.step_y_e), py),
        ),
    );
    var dc_iter = dc;
    if (params.julia != 0u) {
        dc_iter = d_zero();
    }
    var dz = dc;
    if (params.init_kind == 1u) {
        dz = perturb_step(d_from_f32(params.ref_c), dc, d_zero());
    }
    var base = params.start_base;
    var len = params.start_len;
    var first = params.start_first;
    var levels = params.start_levels;
    var seg = 0u;
    var m = params.start_m;
    var z = d_add(load_ref(base + m), dz);
    var n = 0u;
    var escaped = false;
    var glitched = false;
    loop {
        if (n + 1u >= params.max_iter) {
            break;
        }
        var stepped = false;
        if ((params.options & OPT_BLA) != 0u && m >= first && levels > 0u) {
            let rel = m - first;
            var k = levels - 1u;
            if (rel != 0u) {
                k = min(countTrailingZeros(rel), k);
            }
            let lz = d_log2_norm(dz);
            loop {
                let lvl = bla_levels[seg * MAX_LEVELS + k];
                let j = rel >> k;
                let l = 1u << k;
                if (j < lvl.y && n + l < params.max_iter) {
                    let b = blas[lvl.x + j];
                    if (lz < b.r_log2) {
                        dz = d_add(d_mul(d_from(b.a, b.a_e), dz), d_mul(d_from(b.b, b.b_e), dc_iter));
                        m = m + l;
                        n = n + l;
                        stepped = true;
                        break;
                    }
                }
                if (k == 0u) {
                    break;
                }
                k = k - 1u;
            }
        }
        if (!stepped) {
            dz = perturb_step(load_ref(base + m), dz, dc_iter);
            m = m + 1u;
            n = n + 1u;
        }
        let zr = load_ref(base + m);
        z = d_add(zr, dz);
        if (!bail_continue(d_to_f32(z))) {
            escaped = true;
            break;
        }
        if (m + 1u >= len || ((params.options & OPT_REBASE) != 0u && d_log2_norm(z) < d_log2_norm(dz))) {
            // Rebase onto the orbit from zero (Zhuoran).
            dz = z;
            base = params.zero_base;
            len = params.zero_len;
            first = params.zero_first;
            levels = params.zero_levels;
            seg = 1u;
            m = 0u;
        } else if ((params.options & OPT_GLITCH_CHECK) != 0u && d_log2_norm(z) < d_log2_norm(zr) + params.glitch_log2) {
            glitched = true;
            break;
        }
    }
    let z_end = d_to_f32(z);
    if (glitched) {
        atomicAdd(&counters[0], 1u);
        records[index] = Record(-1.0, z_end.x, z_end.y, FLAG_GLITCH | FLAG_MAX_ITER | count_bits(n));
        return;
    }
    if (!escaped) {
        records[index] = inside_record(z_end, 0.0, false);
        return;
    }
    if ((params.options & OPT_SMOOTH) != 0u) {
        // A few more full steps so smooth colouring sees a large |z|.
        var c = params.p1;
        if (params.julia == 0u) {
            c = params.ref_c + d_to_f32(dc);
        }
        var w = z_end;
        var extra = 0u;
        loop {
            if (!(extra < SMOOTH_EXTRA_STEPS && w.x * w.x + w.y * w.y < SMOOTH_TARGET)) {
                break;
            }
            let before = w;
            w = c_powu(w, params.degree) + c;
            if (!(w.x * w.x + w.y * w.y < SMOOTH_LIMIT)) {
                w = before;
                break;
            }
            extra = extra + 1u;
        }
        records[index] = escaped_record(n, z_end, smooth_count(n + extra, w), 0.0);
    } else {
        records[index] = escaped_record(n, z_end, f32(n), 0.0);
    }
}
