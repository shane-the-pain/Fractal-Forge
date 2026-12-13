// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Deltas as floatexp complex numbers: f32 mantissas with a shared i32
// exponent, so they never underflow (ff_core::floatexp::FeComplex,
// ff_core::PrecisionMode::PerturbationFloatExp).

struct D {
    m: vec2<f32>,
    e: i32,
}

const D_ZERO_E: i32 = -1000000;

// Mantissa below this after an addition is cancellation noise: zero.
const D_TINY: f32 = 1e-30f;

fn d_norm(m: vec2<f32>, e: i32) -> D {
    let big = max(abs(m.x), abs(m.y));
    if (!(big >= D_TINY)) {
        return D(vec2<f32>(0.0, 0.0), D_ZERO_E);
    }
    let f = frexp(big);
    return D(ldexp(m, vec2<i32>(-f.exp)), e + f.exp);
}

fn d_from(m: vec2<f32>, e: i32) -> D {
    return d_norm(m, e);
}

fn d_from_f32(v: vec2<f32>) -> D {
    return d_norm(v, 0);
}

fn d_zero() -> D {
    return D(vec2<f32>(0.0, 0.0), D_ZERO_E);
}

fn d_add(a: D, b: D) -> D {
    if (a.e >= b.e) {
        return d_norm(a.m + ldexp(b.m, vec2<i32>(max(b.e - a.e, -100))), a.e);
    }
    return d_norm(b.m + ldexp(a.m, vec2<i32>(max(a.e - b.e, -100))), b.e);
}

fn d_mul(a: D, b: D) -> D {
    return d_norm(c_mul(a.m, b.m), a.e + b.e);
}

fn d_scale(a: D, s: f32) -> D {
    return d_norm(a.m * s, a.e);
}

fn d_to_f32(a: D) -> vec2<f32> {
    if (a.e > 126) {
        return a.m * F32_MAX;
    }
    if (a.e < -126) {
        return vec2<f32>(0.0, 0.0);
    }
    return ldexp(a.m, vec2<i32>(a.e));
}

// log2 |a|, -1e30 for zero.
fn d_log2_norm(a: D) -> f32 {
    let n = dot(a.m, a.m);
    if (n == 0.0) {
        return -1e30;
    }
    return 0.5 * log2(n) + f32(a.e);
}
