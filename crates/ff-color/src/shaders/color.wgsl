// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Color pass: per-pixel records -> display-ready sRGB-encoded RGBA.
// Never re-iterates; changing any setting here costs one cheap pass.
// `ColorSettings::shade_pixel` in pass.rs is the CPU mirror of this file.

struct ColorParams {
    size: vec2<u32>,        // active image size (row stride = size.x)
    palette_len: u32,
    mode: u32,              // MODE_*
    density: f32,           // palette cycles per unit of the mapped value
    offset: f32,            // palette cycles
    cycle_t: f32,           // cycling position, in palette cycles (smooth modes)
    de_scale: f32,          // 1 / (2 ln degree): smooth-count gradient to pixels
    inside_color: vec4<f32>,  // sRGB-encoded, for smooth modes with a fixed inside color
    inside_mode: u32,       // InsideMode::code
    inside_index: u32,      // palette index for a fixed inside color
    outside_mode: u32,      // OutsideMode::code
    outside_index: u32,     // palette index for a fixed outside color
    max_iter: u32,
    proximity: f32,         // Fractint's closeprox
    range_lo: u32,          // classic cycling range
    range_hi: u32,
    cycle_shift: u32,       // classic cycling position, in entries, within the range
    options: u32,           // OPT_*
    row_offset: u32,        // first row this dispatch colors (gid.y counts from it)
    row_end: u32,           // end of its rows (whole workgroups overshoot)
    col_offset: u32,        // first column this dispatch colors (gid.x counts from it)
    col_end: u32,           // end of its columns
    ring: vec2<u32>,        // where pixel (0, 0) is kept: the records wrap around
}

struct Record {
    iter: f32,
    data0: f32,
    data1: f32,
    flags: u32,
}

const MODE_CLASSIC: u32 = 0u;
const MODE_SMOOTH: u32 = 1u;
const MODE_LOG: u32 = 2u;
const MODE_DISTANCE: u32 = 3u;
const OPT_EDGES: u32 = 1u;
const FLAG_ESCAPED: u32 = 1u;
const FLAG_EMPTY: u32 = 4294967295u;  // a pixel not computed yet: left transparent
const COUNT_SHIFT: u32 = 10u;
const PI: f32 = 3.14159265358979;
const COLORS: f32 = 256.0;

@group(0) @binding(0) var<uniform> params: ColorParams;
@group(0) @binding(1) var<storage, read> records: array<Record>;
@group(0) @binding(2) var<storage, read> palette: array<vec4<f32>>;
@group(0) @binding(3) var output: texture_storage_2d<rgba16float, write>;

// NaN test on the bits, which fast-math compilers cannot fold away.
fn is_nan(v: f32) -> bool {
    return (bitcast<u32>(v) & 0x7fffffffu) > 0x7f800000u;
}

// C's `(long)` cast: truncation toward zero, kept in range.
fn trunc_i(v: f32) -> i32 {
    if (is_nan(v)) {
        return 0;
    }
    return i32(clamp(v, -1.0e9, 1.0e9));
}

// Indices past the palette wrap around, skipping color 0.
fn wrap_index(iter: i32) -> u32 {
    let c = u32(abs(iter));
    if (c >= 256u) {
        return ((c - 1u) % 255u) + 1u;
    }
    return c;
}

fn inside_index(d: vec2<f32>) -> u32 {
    let maxit = i32(params.max_iter);
    var it = maxit;
    switch params.inside_mode {
        case 0u: { return params.inside_index; }
        case 1u: { it = maxit; }
        case 2u: { it = trunc_i((d.x * d.x + d.y * d.y) * f32(params.max_iter >> 1u) + 1.0); }
        case 3u: { it = trunc_i(sqrt(max(d.x, 0.0)) * 75.0); }
        case 4u: { it = trunc_i(d.y); }
        case 5u: {
            let hooper = trunc_i(d.x);
            if (hooper == 1) {
                it = 2;
            } else if (hooper == 2) {
                it = 6;
            }
        }
        case 6u: { it = trunc_i(d.x); }
        case 7u: {
            let len = trunc_i(d.x);
            if (len > 0) {
                it = len;
            }
        }
        case 8u: { it = trunc_i(d.x * COLORS / params.proximity); }
        default: { it = trunc_i(abs(atan2(d.y, d.x) * COLORS / PI)); }
    }
    return wrap_index(it);
}

fn outside_index(count: u32, d: vec2<f32>) -> u32 {
    let n = i32(max(count, 1u));
    let maxit = i32(params.max_iter);
    var c = n;
    switch params.outside_mode {
        case 0u: { c = n; }
        case 1u: { c = n + trunc_i(d.x) + 7; }
        case 2u: { c = n + trunc_i(d.y) + 7; }
        case 3u: {
            if (d.y != 0.0) {
                c = trunc_i(f32(n) * (d.x / d.y));
            }
        }
        case 4u: { c = n + trunc_i(d.x + d.y); }
        case 5u: { c = trunc_i(abs(atan2(d.y, d.x) * COLORS / PI)); }
        case 6u: { c = trunc_i(d.x * COLORS / params.proximity); }
        case 7u: { c = trunc_i(d.x); }
        default: { return params.outside_index; }
    }
    if (params.outside_mode != 6u && (c <= 0 || c > maxit)) {
        c = 1;
    }
    return wrap_index(c);
}

// The palette entry shown for classic index `i` (cycling within the range).
fn classic_entry(i: u32) -> vec3<f32> {
    var idx = i;
    if (params.range_hi > params.range_lo && idx >= params.range_lo && idx <= params.range_hi) {
        let len = params.range_hi - params.range_lo + 1u;
        idx = params.range_lo + (idx - params.range_lo + params.cycle_shift) % len;
    }
    let n = params.palette_len;
    return palette[min(idx * n / 256u, n - 1u)].rgb;
}

// The record of pixel (col, row): the records wrap around from the ring
// origin (ff_render::RenderTarget::ring), which a pan moves.
fn record_at(col: u32, row: u32) -> Record {
    let x = (col + params.ring.x) % params.size.x;
    let y = (row + params.ring.y) % params.size.y;
    return records[y * params.size.x + x];
}

// The smooth count at a pixel (clamped to the image), or -1 if it is inside.
fn iter_at(x: i32, y: i32) -> f32 {
    let xx = u32(clamp(x, 0, i32(params.size.x) - 1));
    let yy = u32(clamp(y, 0, i32(params.size.y) - 1));
    let r = record_at(xx, yy);
    if ((r.flags & FLAG_ESCAPED) == 0u || r.flags == FLAG_EMPTY) {
        return -1.0;
    }
    return r.iter;
}

// Distance estimate in pixels from the screen-space gradient of the smooth
// count; 0 next to an inside pixel.
fn distance_px(x: i32, y: i32) -> f32 {
    let w = i32(params.size.x);
    let h = i32(params.size.y);
    let x0 = max(x - 1, 0);
    let x1 = min(x + 1, w - 1);
    let y0 = max(y - 1, 0);
    let y1 = min(y + 1, h - 1);
    let l = iter_at(x0, y);
    let r = iter_at(x1, y);
    let u = iter_at(x, y0);
    let d = iter_at(x, y1);
    if (l < 0.0 || r < 0.0 || u < 0.0 || d < 0.0) {
        return 0.0;
    }
    var gx = 0.0;
    var gy = 0.0;
    if (x1 > x0) {
        gx = (r - l) / f32(x1 - x0);
    }
    if (y1 > y0) {
        gy = (d - u) / f32(y1 - y0);
    }
    let g = sqrt(gx * gx + gy * gy);
    return params.de_scale / max(g, 1.0e-6);
}

fn gradient_color(t: f32) -> vec3<f32> {
    let n = params.palette_len;
    let pos = fract(t) * f32(n);
    let base = floor(pos);
    let i0 = min(u32(base), n - 1u);
    let i1 = (i0 + 1u) % n;
    return mix(palette[i0].rgb, palette[i1].rgb, pos - base);
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let row = gid.y + params.row_offset;
    let col = gid.x + params.col_offset;
    if (col >= params.size.x || col >= params.col_end || row >= params.size.y || row >= params.row_end) {
        return;
    }
    let x = i32(col);
    let y = i32(row);
    let rec = record_at(col, row);
    if (rec.flags == FLAG_EMPTY) {
        textureStore(output, vec2<i32>(x, y), vec4<f32>(0.0));
        return;
    }
    let escaped = (rec.flags & FLAG_ESCAPED) != 0u;
    let d = vec2<f32>(rec.data0, rec.data1);
    var color: vec3<f32>;
    if (params.mode == MODE_CLASSIC) {
        if (escaped) {
            color = classic_entry(outside_index(rec.flags >> COUNT_SHIFT, d));
        } else {
            color = classic_entry(inside_index(d));
        }
    } else if (!escaped) {
        if (params.inside_mode == 0u) {
            color = params.inside_color.rgb;
        } else {
            let n = params.palette_len;
            color = palette[min(inside_index(d) * n / 256u, n - 1u)].rgb;
        }
    } else {
        var v: f32;
        if (params.mode == MODE_SMOOTH) {
            v = rec.iter;
        } else if (params.mode == MODE_LOG) {
            v = log(max(rec.iter, 1.0e-3));
        } else if (params.mode == MODE_DISTANCE) {
            v = log2(1.0 + distance_px(x, y));
        } else {
            v = atan2(d.y, d.x) / (2.0 * PI) + 0.5;
        }
        color = gradient_color(v * params.density + params.offset + params.cycle_t);
        if ((params.options & OPT_EDGES) != 0u) {
            color = color * (0.15 + 0.85 * smoothstep(0.0, 1.0, distance_px(x, y)));
        }
    }
    textureStore(output, vec2<i32>(x, y), vec4<f32>(color, 1.0));
}
