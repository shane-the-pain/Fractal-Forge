// SPDX-License-Identifier: GPL-3.0-or-later

//! CPU reference implementations, used as test oracles for the GPU passes.
//!
//! [`mandelbrot_f32`] mirrors `ff-render`'s `mandelbrot.wgsl` operation for
//! operation, so GPU and CPU results can be compared pixel by pixel. From M1 on,
//! the formula interpreter in `ff-formula` takes over as the general oracle.

/// Inputs for an escape-time iteration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EscapeParams {
    /// Iteration limit.
    pub max_iter: u32,
    /// Escape when `|z|²` exceeds this.
    pub bailout_sq: f32,
    /// Skip pixels proven inside the main cardioid or the period-2 bulb.
    pub interior_check: bool,
}

/// Outcome of iterating one point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Escape {
    /// Completed iterations.
    pub iterations: u32,
    /// Whether the orbit escaped.
    pub escaped: bool,
    /// Whether the interior shortcut decided the point without iterating.
    pub interior_shortcut: bool,
    /// Smooth iteration count, `-1` when inside.
    pub smooth: f32,
    /// Final `z` (the escaped value, or the last iterate when inside).
    pub z: [f32; 2],
}

/// Whether `c` lies in the main cardioid or the period-2 bulb, where every orbit is bounded.
pub fn in_cardioid_or_bulb(c: [f32; 2]) -> bool {
    let x = c[0] - 0.25;
    let y2 = c[1] * c[1];
    let q = x * x + y2;
    let in_cardioid = q * (q + x) <= 0.25 * y2;
    let bx = c[0] + 1.0;
    let in_bulb = bx * bx + y2 <= 0.0625;
    in_cardioid || in_bulb
}

/// Continuous ("smooth") iteration count for an orbit that escaped after `n`
/// iterations with `|z|² = mag2`, clamped to be non-negative.
pub fn smooth_iteration(n: u32, mag2: f32) -> f32 {
    (n as f32 + 1.0 - (0.5 * mag2.ln()).log2()).max(0.0)
}

/// The point that pixel `(x, y)` samples, computed exactly as the shader does.
pub fn pixel_c_f32(center: [f32; 2], step: f32, size: [u32; 2], x: u32, y: u32) -> [f32; 2] {
    let half = [size[0] as f32 * 0.5, size[1] as f32 * 0.5];
    let px = x as f32 + 0.5 - half[0];
    let py = half[1] - (y as f32 + 0.5);
    [center[0] + px * step, center[1] + py * step]
}

/// Iterates `z ← z² + c` from `z = 0` in `f32`.
pub fn mandelbrot_f32(c: [f32; 2], params: &EscapeParams) -> Escape {
    if params.interior_check && in_cardioid_or_bulb(c) {
        return Escape {
            iterations: params.max_iter,
            escaped: false,
            interior_shortcut: true,
            smooth: -1.0,
            z: [0.0, 0.0],
        };
    }
    let mut z = [0.0f32, 0.0f32];
    let mut n = 0u32;
    let mut mag2 = 0.0f32;
    while n < params.max_iter {
        let x2 = z[0] * z[0];
        let y2 = z[1] * z[1];
        mag2 = x2 + y2;
        if mag2 > params.bailout_sq {
            break;
        }
        z = [x2 - y2 + c[0], 2.0 * z[0] * z[1] + c[1]];
        n += 1;
    }
    let escaped = mag2 > params.bailout_sq;
    Escape {
        iterations: n,
        escaped,
        interior_shortcut: false,
        smooth: if escaped {
            smooth_iteration(n, mag2)
        } else {
            -1.0
        },
        z,
    }
}

/// Iterates `z ← z² + c` from `z = 0` in `f64`; returns the completed iterations
/// and whether the orbit escaped. Used to tell well-conditioned pixels (where
/// f32 and f64 agree) from chaotic ones in GPU/CPU comparisons.
pub fn mandelbrot_f64(c: [f64; 2], params: &EscapeParams) -> (u32, bool) {
    let bailout_sq = f64::from(params.bailout_sq);
    let mut z = [0.0f64, 0.0f64];
    let mut n = 0u32;
    while n < params.max_iter {
        let x2 = z[0] * z[0];
        let y2 = z[1] * z[1];
        if x2 + y2 > bailout_sq {
            return (n, true);
        }
        z = [x2 - y2 + c[0], 2.0 * z[0] * z[1] + c[1]];
        n += 1;
    }
    (n, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: EscapeParams = EscapeParams {
        max_iter: 1000,
        bailout_sq: 4.0,
        interior_check: false,
    };

    #[test]
    fn known_points() {
        // 0 and -1 are bounded; 1 escapes after a few steps (0, 1, 2, 5).
        assert!(!mandelbrot_f32([0.0, 0.0], &P).escaped);
        assert!(!mandelbrot_f32([-1.0, 0.0], &P).escaped);
        let e = mandelbrot_f32([1.0, 0.0], &P);
        assert!(e.escaped);
        assert_eq!(e.iterations, 3);
        assert_eq!(e.z, [5.0, 0.0]);
    }

    #[test]
    fn f64_agrees_with_f32_on_easy_points() {
        for c in [[1.0f32, 0.0], [0.3, 0.6], [-2.1, 0.0], [0.0, 0.0]] {
            let a = mandelbrot_f32(c, &P);
            let b = mandelbrot_f64([f64::from(c[0]), f64::from(c[1])], &P);
            assert_eq!((a.iterations, a.escaped), b, "{c:?}");
        }
    }

    #[test]
    fn interior_shortcut_agrees_with_iteration() {
        let with = EscapeParams {
            interior_check: true,
            ..P
        };
        for i in 0..200 {
            for j in 0..100 {
                let c = [-2.0 + i as f32 * 0.0125, j as f32 * 0.0125];
                let shortcut = mandelbrot_f32(c, &with);
                if shortcut.interior_shortcut {
                    assert!(!mandelbrot_f32(c, &P).escaped, "{c:?} escaped");
                }
            }
        }
        assert!(in_cardioid_or_bulb([-0.1, 0.1]));
        assert!(in_cardioid_or_bulb([-1.0, 0.0]));
        assert!(!in_cardioid_or_bulb([0.5, 0.5]));
    }

    #[test]
    fn smooth_iteration_is_continuous_across_bands() {
        // Points along a ray just outside the set: smooth counts change gradually even
        // where the integer count jumps.
        let p = EscapeParams {
            bailout_sq: 1e6,
            ..P
        };
        let mut prev: Option<f32> = None;
        for k in 0..400 {
            let c = [0.3 + k as f32 * 0.0005, 0.0];
            let s = mandelbrot_f32(c, &p).smooth;
            if let Some(prev) = prev {
                assert!((s - prev).abs() < 0.5, "jump at {c:?}: {prev} -> {s}");
            }
            prev = Some(s);
        }
    }

    #[test]
    fn pixel_centres_are_symmetric() {
        let a = pixel_c_f32([0.0, 0.0], 0.5, [4, 2], 0, 0);
        let b = pixel_c_f32([0.0, 0.0], 0.5, [4, 2], 3, 1);
        assert_eq!(a, [-0.75, 0.25]);
        assert_eq!(b, [0.75, -0.25]);
    }
}
