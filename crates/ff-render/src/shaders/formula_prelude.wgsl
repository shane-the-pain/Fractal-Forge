// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Prelude for generated formula shaders (see codegen.rs): parameters, records,
// f32 elementary functions, complex math, random numbers and bailout helpers.
//
// Everything here mirrors the f32 path of ff-formula operation for operation:
// the f_* functions are ff_formula::fmath and the c_* functions are
// ff_formula::cmath. Keep them in step; the GPU/CPU agreement tests and the
// constant check in codegen.rs catch drift.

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
    _pad: u32,
}

struct Record {
    iter: f32,            // smooth iteration count, negative = inside
    data0: f32,           // mode data: z at escape (or final z), or what the
    data1: f32,           //   inside/outside track records
    flags: u32,           // FLAG_* bits, root index from bit 5, count from bit 10
}

const FLAG_ESCAPED: u32 = 1u;
const FLAG_MAX_ITER: u32 = 2u;
const FLAG_PERIOD: u32 = 8u;
const FLAG_INTERIOR_SHORTCUT: u32 = 16u;
const ROOT_SHIFT: u32 = 5u;
const ROOT_MASK: u32 = 31u;
const COUNT_SHIFT: u32 = 10u;
const MAX_COUNT: u32 = 4194303u;
const F32_MAX: f32 = 3.40282347e38f;
const OPT_INTERIOR_SHORTCUT: u32 = 1u;
const SMOOTH_EXTRA_STEPS: u32 = 6u;
const SMOOTH_TARGET: f32 = 1e10f;
const SMOOTH_LIMIT: f32 = 1e30f;

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read_write> records: array<Record>;

// ---- f32 elementary functions (ff_formula::fmath) ----

const F_PIO2_1: f32 = 1.5703125f;
const F_PIO2_2: f32 = 0.0004837513f;
const F_PIO2_3: f32 = 7.54979e-8f;
const F_TWO_OVER_PI: f32 = 0.63661975f;
const F_LN2_HI: f32 = 0.6933594f;
const F_LN2_LO: f32 = -0.00021219444f;
const F_LOG2E: f32 = 1.442695f;
const F_SQRT_HALF: f32 = 0.70710677f;
const F_TAN_3PI_8: f32 = 2.4142137f;
const F_TAN_PI_8: f32 = 0.41421357f;
const F_PI: f32 = 3.1415927f;
const F_FRAC_PI_2: f32 = 1.5707964f;
const F_FRAC_PI_4: f32 = 0.7853982f;
const F_E: f32 = 2.7182817f;
const F_EXP_MAX: f32 = 88.0f;
const F_EXP_MIN: f32 = -87.0f;
const F_MIN_POSITIVE: f32 = 1.1754944e-38f;
const F_SIN_0: f32 = -0.16666655f;
const F_SIN_1: f32 = 0.008332161f;
const F_SIN_2: f32 = -0.00019515296f;
const F_COS_0: f32 = 0.041666646f;
const F_COS_1: f32 = -0.0013887316f;
const F_COS_2: f32 = 2.4433157e-5f;
const F_EXP_0: f32 = 0.5f;
const F_EXP_1: f32 = 0.16666666f;
const F_EXP_2: f32 = 0.041665796f;
const F_EXP_3: f32 = 0.008333452f;
const F_EXP_4: f32 = 0.0013981999f;
const F_EXP_5: f32 = 0.00019875691f;
const F_LOG_0: f32 = 0.3333333f;
const F_LOG_1: f32 = -0.24999994f;
const F_LOG_2: f32 = 0.20000714f;
const F_LOG_3: f32 = -0.16668057f;
const F_LOG_4: f32 = 0.14249323f;
const F_LOG_5: f32 = -0.12420141f;
const F_LOG_6: f32 = 0.116769984f;
const F_LOG_7: f32 = -0.1151461f;
const F_LOG_8: f32 = 0.070376836f;
const F_ATAN_0: f32 = -0.3333295f;
const F_ATAN_1: f32 = 0.19977711f;
const F_ATAN_2: f32 = -0.13877685f;
const F_ATAN_3: f32 = 0.080537446f;
const F_SINH_0: f32 = 0.16666716f;
const F_SINH_1: f32 = 0.008330284f;
const F_SINH_2: f32 = 0.00020372191f;

fn f_inf() -> f32 {
    return bitcast<f32>(0x7f800000u);
}

// (sin x, cos x)
fn f_sin_cos(x: f32) -> vec2<f32> {
    let k = round(x * F_TWO_OVER_PI);
    let r = ((x - k * F_PIO2_1) - k * F_PIO2_2) - k * F_PIO2_3;
    let z = r * r;
    let s = r + r * z * (F_SIN_0 + z * (F_SIN_1 + z * F_SIN_2));
    let c = 1.0 - 0.5 * z + z * z * (F_COS_0 + z * (F_COS_1 + z * F_COS_2));
    let q = i32(k) & 3;
    if (q == 0) {
        return vec2<f32>(s, c);
    }
    if (q == 1) {
        return vec2<f32>(c, -s);
    }
    if (q == 2) {
        return vec2<f32>(-s, -c);
    }
    return vec2<f32>(-c, s);
}

fn f_pow2i(k: i32) -> f32 {
    return bitcast<f32>(u32(k + 127) << 23u);
}

fn f_exp(x: f32) -> f32 {
    if (x > F_EXP_MAX) {
        return f_inf();
    }
    if (x < F_EXP_MIN) {
        return 0.0;
    }
    let k = round(x * F_LOG2E);
    let r = (x - k * F_LN2_HI) - k * F_LN2_LO;
    let p = 1.0 + r + r * r * (F_EXP_0 + r * (F_EXP_1 + r * (F_EXP_2 + r * (F_EXP_3 + r * (F_EXP_4 + r * F_EXP_5)))));
    return p * f_pow2i(i32(k));
}

fn f_ln(x: f32) -> f32 {
    let bits = bitcast<u32>(x);
    let biased = i32((bits >> 23u) & 0xffu);
    if (biased == 0) {
        return -f_inf();
    }
    if (biased == 255) {
        return x;
    }
    var e = biased - 126;
    var m = bitcast<f32>((bits & 0x807fffffu) | 0x3f000000u);
    if (m < F_SQRT_HALF) {
        e = e - 1;
        m = m + m - 1.0;
    } else {
        m = m - 1.0;
    }
    let ef = f32(e);
    let z = m * m;
    var y = m * z * (F_LOG_0 + m * (F_LOG_1 + m * (F_LOG_2 + m * (F_LOG_3 + m * (F_LOG_4 + m * (F_LOG_5 + m * (F_LOG_6 + m * (F_LOG_7 + m * F_LOG_8))))))));
    y = y + ef * F_LN2_LO;
    y = y - 0.5 * z;
    return m + y + ef * F_LN2_HI;
}

fn f_atan(x: f32) -> f32 {
    let a = abs(x);
    var base = 0.0;
    var t = a;
    if (a > F_TAN_3PI_8) {
        base = F_FRAC_PI_2;
        t = -1.0 / a;
    } else if (a > F_TAN_PI_8) {
        base = F_FRAC_PI_4;
        t = (a - 1.0) / (a + 1.0);
    }
    let z = t * t;
    let y = base + (t + t * z * (F_ATAN_0 + z * (F_ATAN_1 + z * (F_ATAN_2 + z * F_ATAN_3))));
    if (x < 0.0) {
        return -y;
    }
    return y;
}

fn f_atan2(y: f32, x: f32) -> f32 {
    if (x == 0.0) {
        if (y > 0.0) {
            return F_FRAC_PI_2;
        }
        if (y < 0.0) {
            return -F_FRAC_PI_2;
        }
        return 0.0;
    }
    let a = f_atan(y / x);
    if (x > 0.0) {
        return a;
    }
    if (y >= 0.0) {
        return a + F_PI;
    }
    return a - F_PI;
}

fn f_sinh(x: f32) -> f32 {
    let a = abs(x);
    if (a > 1.0) {
        let e = f_exp(a);
        let s = 0.5 * e - 0.5 / e;
        if (x < 0.0) {
            return -s;
        }
        return s;
    }
    let z = x * x;
    return x + x * z * (F_SINH_0 + z * (F_SINH_1 + z * F_SINH_2));
}

fn f_cosh(x: f32) -> f32 {
    let e = f_exp(abs(x));
    return 0.5 * e + 0.5 / e;
}

// ---- complex math (ff_formula::cmath) ----

fn c_inf() -> vec2<f32> {
    return vec2<f32>(f_inf(), f_inf());
}

fn c_bool(b: bool) -> vec2<f32> {
    return vec2<f32>(select(0.0, 1.0, b), 0.0);
}

fn c_mul(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

fn c_div(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let m = b.x * b.x + b.y * b.y;
    if (m <= F_MIN_POSITIVE) {
        return c_inf();
    }
    let br = b.x / m;
    let bi = -b.y / m;
    return vec2<f32>(a.x * br - a.y * bi, a.x * bi + a.y * br);
}

fn c_mod(a: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(a.x * a.x + a.y * a.y, 0.0);
}

fn c_sqr(z: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(z.x * z.x - z.y * z.y, (z.x + z.x) * z.y);
}

fn c_recip(z: vec2<f32>) -> vec2<f32> {
    let m = z.x * z.x + z.y * z.y;
    if (m <= F_MIN_POSITIVE) {
        return c_inf();
    }
    return vec2<f32>(z.x / m, -z.y / m);
}

fn c_exp(z: vec2<f32>) -> vec2<f32> {
    let e = f_exp(z.x);
    let sc = f_sin_cos(z.y);
    return vec2<f32>(e * sc.y, e * sc.x);
}

fn c_log(z: vec2<f32>) -> vec2<f32> {
    if (z.x == 0.0 && z.y == 0.0) {
        return vec2<f32>(0.0, 0.0);
    }
    return vec2<f32>(0.5 * f_ln(z.x * z.x + z.y * z.y), f_atan2(z.y, z.x));
}

fn c_sqrt(z: vec2<f32>) -> vec2<f32> {
    if (z.x == 0.0 && z.y == 0.0) {
        return vec2<f32>(0.0, 0.0);
    }
    let mag = sqrt(sqrt(z.x * z.x + z.y * z.y));
    let theta = f_atan2(z.y, z.x) * 0.5;
    let sc = f_sin_cos(theta);
    return vec2<f32>(sc.y * mag, sc.x * mag);
}

fn c_sin(z: vec2<f32>) -> vec2<f32> {
    let sc = f_sin_cos(z.x);
    return vec2<f32>(sc.x * f_cosh(z.y), sc.y * f_sinh(z.y));
}

fn c_cos(z: vec2<f32>) -> vec2<f32> {
    let sc = f_sin_cos(z.x);
    return vec2<f32>(sc.y * f_cosh(z.y), -(sc.x * f_sinh(z.y)));
}

fn c_cosxx(z: vec2<f32>) -> vec2<f32> {
    let sc = f_sin_cos(z.x);
    return vec2<f32>(sc.y * f_cosh(z.y), sc.x * f_sinh(z.y));
}

fn c_sinh(z: vec2<f32>) -> vec2<f32> {
    let sc = f_sin_cos(z.y);
    return vec2<f32>(f_sinh(z.x) * sc.y, f_cosh(z.x) * sc.x);
}

fn c_cosh(z: vec2<f32>) -> vec2<f32> {
    let sc = f_sin_cos(z.y);
    return vec2<f32>(f_cosh(z.x) * sc.y, f_sinh(z.x) * sc.x);
}

fn c_denom(num: vec2<f32>, d: f32) -> vec2<f32> {
    if (abs(d) <= F_MIN_POSITIVE) {
        return c_inf();
    }
    return vec2<f32>(num.x / d, num.y / d);
}

fn c_tan(z: vec2<f32>) -> vec2<f32> {
    let x2 = z.x + z.x;
    let y2 = z.y + z.y;
    let sc = f_sin_cos(x2);
    return c_denom(vec2<f32>(sc.x, f_sinh(y2)), sc.y + f_cosh(y2));
}

fn c_cotan(z: vec2<f32>) -> vec2<f32> {
    let x2 = z.x + z.x;
    let y2 = z.y + z.y;
    let sc = f_sin_cos(x2);
    return c_denom(vec2<f32>(sc.x, -f_sinh(y2)), f_cosh(y2) - sc.y);
}

fn c_tanh(z: vec2<f32>) -> vec2<f32> {
    let x2 = z.x + z.x;
    let y2 = z.y + z.y;
    let sc = f_sin_cos(y2);
    return c_denom(vec2<f32>(f_sinh(x2), sc.x), f_cosh(x2) + sc.y);
}

fn c_cotanh(z: vec2<f32>) -> vec2<f32> {
    let x2 = z.x + z.x;
    let y2 = z.y + z.y;
    let sc = f_sin_cos(y2);
    return c_denom(vec2<f32>(f_sinh(x2), -sc.x), f_cosh(x2) - sc.y);
}

fn c_asin(z: vec2<f32>) -> vec2<f32> {
    let z2 = c_mul(z, z);
    let root = c_sqrt(vec2<f32>(1.0 - z2.x, -z2.y));
    let l = c_log(vec2<f32>(root.x - z.y, root.y + z.x));
    return vec2<f32>(l.y, -l.x);
}

fn c_acos(z: vec2<f32>) -> vec2<f32> {
    let z2 = c_mul(z, z);
    let root = c_sqrt(vec2<f32>(z2.x - 1.0, z2.y));
    let l = c_log(z + root);
    return vec2<f32>(l.y, -l.x);
}

fn c_asinh(z: vec2<f32>) -> vec2<f32> {
    let z2 = c_mul(z, z);
    let root = c_sqrt(vec2<f32>(z2.x + 1.0, z2.y));
    return c_log(z + root);
}

fn c_acosh(z: vec2<f32>) -> vec2<f32> {
    let z2 = c_mul(z, z);
    let root = c_sqrt(vec2<f32>(z2.x - 1.0, z2.y));
    return c_log(z + root);
}

fn c_atanh(z: vec2<f32>) -> vec2<f32> {
    if (z.x == 0.0) {
        return vec2<f32>(0.0, f_atan(z.y));
    }
    if (z.y == 0.0) {
        if (abs(z.x) == 1.0) {
            return z;
        }
        if (abs(z.x) < 1.0) {
            return vec2<f32>(f_ln((1.0 + z.x) / (1.0 - z.x)) * 0.5, 0.0);
        }
    }
    let q = c_div(vec2<f32>(1.0 + z.x, z.y), vec2<f32>(1.0 - z.x, -z.y));
    let l = c_log(q);
    return vec2<f32>(0.5 * l.x, 0.5 * l.y);
}

fn c_atan(z: vec2<f32>) -> vec2<f32> {
    if (z.x == 0.0 && z.y == 0.0) {
        return vec2<f32>(0.0, 0.0);
    }
    if (z.y == 0.0) {
        return vec2<f32>(f_atan(z.x), 0.0);
    }
    if (z.x == 0.0) {
        let t = c_atanh(vec2<f32>(z.y, 0.0));
        return vec2<f32>(-t.y, t.x);
    }
    let q = c_div(vec2<f32>(1.0 + z.y, -z.x), vec2<f32>(1.0 - z.y, z.x));
    let l = c_log(q);
    return vec2<f32>(-l.y * 0.5, 0.5 * l.x);
}

fn c_cabs(z: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(sqrt(z.x * z.x + z.y * z.y), 0.0);
}

fn c_round(z: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(floor(z.x + 0.5), floor(z.y + 0.5));
}

fn c_pow(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    if (b.y == 0.0 && b.x == floor(b.x) && abs(b.x) <= 64.0) {
        let n = i32(b.x);
        var result = vec2<f32>(1.0, 0.0);
        var base = a;
        var k = u32(abs(n));
        loop {
            if (k == 0u) {
                break;
            }
            if ((k & 1u) == 1u) {
                result = c_mul(result, base);
            }
            k = k >> 1u;
            if (k > 0u) {
                base = c_sqr(base);
            }
        }
        if (n < 0) {
            return c_recip(result);
        }
        return result;
    }
    if (a.x == 0.0 && a.y == 0.0) {
        return vec2<f32>(0.0, 0.0);
    }
    return c_exp(c_mul(c_log(a), b));
}

// ---- random numbers (ff_core::random) ----

fn pcg_hash(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn pixel_state(seed: u32, col: u32, row: u32) -> u32 {
    return pcg_hash(seed ^ pcg_hash(col ^ pcg_hash(row)));
}

fn next_u32(state: ptr<function, u32>) -> u32 {
    *state = *state * 747796405u + 2891336453u;
    let s = *state;
    let word = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (word >> 22u) ^ word;
}

fn next_pair(state: ptr<function, u32>) -> vec2<f32> {
    let re = f32(next_u32(state) >> 8u) * (1.0 / 16777216.0);
    let im = f32(next_u32(state) >> 8u) * (1.0 / 16777216.0);
    return vec2<f32>(re, im);
}

fn fixed_16_16(v: f32) -> u32 {
    return bitcast<u32>(i32(clamp(v * 65536.0, -2147483520.0, 2147483520.0)));
}

fn c_srand(a: vec2<f32>, state: ptr<function, u32>) -> vec2<f32> {
    *state = pcg_hash(fixed_16_16(a.x) ^ pcg_hash(fixed_16_16(a.y)));
    return next_pair(state);
}

// ---- pixels and records ----

// ff_core::PixelMap::pixel_f32
fn pixel_coord(col: u32, row: u32) -> vec2<f32> {
    let half_size = vec2<f32>(params.size) * 0.5;
    let px = f32(col) + 0.5 - half_size.x;
    let py = half_size.y - (f32(row) + 0.5);
    return params.center + px * params.step_x + py * params.step_y;
}

fn in_cardioid_or_bulb(c: vec2<f32>) -> bool {
    let x = c.x - 0.25;
    let y2 = c.y * c.y;
    let q = x * x + y2;
    let in_cardioid = q * (q + x) <= 0.25 * y2;
    let bx = c.x + 1.0;
    return in_cardioid || bx * bx + y2 <= 0.0625;
}

fn count_bits(n: u32) -> u32 {
    return min(n, MAX_COUNT) << COUNT_SHIFT;
}

fn smooth_count(count: u32, z: vec2<f32>) -> f32 {
    let n = f32(count);
    let m = z.x * z.x + z.y * z.y;
    let b = params.bailout;
    let d = params.smooth_degree;
    if (!(m > 1.0 && b > 1.0 && d > 1.0)) {
        return n;
    }
    let ratio = f_ln(m) / f_ln(b);
    return max(n + 1.0 - f_ln(ratio) / f_ln(d), 0.0);
}

fn root_bits(root: f32) -> u32 {
    if (root >= 1.0) {
        return min(u32(root), ROOT_MASK) << ROOT_SHIFT;
    }
    return 0u;
}

fn escaped_record(count: u32, data: vec2<f32>, smooth_count_value: f32, root: f32) -> Record {
    return Record(smooth_count_value, data.x, data.y, FLAG_ESCAPED | root_bits(root) | count_bits(count));
}

fn inside_record(data: vec2<f32>, root: f32, period: bool) -> Record {
    var flags = FLAG_MAX_ITER | root_bits(root) | count_bits(params.max_iter);
    if (period) {
        flags = flags | FLAG_PERIOD;
    }
    return Record(-1.0, data.x, data.y, flags);
}

// Star trails clamp z to the f32 range, as Fractint does (NaN stays NaN).
fn clamp_star(v: f32) -> f32 {
    if (v > F32_MAX) {
        return F32_MAX;
    }
    if (v < -F32_MAX) {
        return -F32_MAX;
    }
    return v;
}
