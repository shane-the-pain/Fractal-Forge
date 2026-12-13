// Fractal Forge, a GPU fractal explorer inspired by Fractint.
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Deltas as plain f32 complex numbers, for magnifications where they cannot
// underflow (ff_core::PrecisionMode::PerturbationF32).

alias D = vec2<f32>;

fn d_from(m: vec2<f32>, e: i32) -> D {
    if (e > 126) {
        return m * F32_MAX;
    }
    if (e < -149) {
        return vec2<f32>(0.0, 0.0);
    }
    // Two halves keep each ldexp exponent in its defined range.
    let h = e / 2;
    return ldexp(ldexp(m, vec2<i32>(h)), vec2<i32>(e - h));
}

fn d_from_f32(v: vec2<f32>) -> D {
    return v;
}

fn d_zero() -> D {
    return vec2<f32>(0.0, 0.0);
}

fn d_add(a: D, b: D) -> D {
    return a + b;
}

fn d_mul(a: D, b: D) -> D {
    return c_mul(a, b);
}

fn d_scale(a: D, s: f32) -> D {
    return a * s;
}

fn d_to_f32(a: D) -> vec2<f32> {
    return a;
}

// log2 |a|, -1e30 for zero; scaled first so tiny values do not underflow.
fn d_log2_norm(a: D) -> f32 {
    let big = max(abs(a.x), abs(a.y));
    if (big == 0.0) {
        return -1e30;
    }
    let s = a / big;
    return log2(big) + 0.5 * log2(dot(s, s));
}
