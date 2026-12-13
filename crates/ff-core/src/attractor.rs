// SPDX-License-Identifier: GPL-3.0-or-later

//! Strange attractors and orbit fractals drawn as a density of points
//! (SPEC.md, "Feature set": lorenz, rossler, henon, pickover, kam torus,
//! popcorn). The equations, parameters and default windows are Fractint's;
//! the drawing is new: instead of one orbit plotted pixel by pixel, many
//! orbits run at once on the GPU and every point they visit adds to a
//! density that the color pass maps to the palette.

use crate::random::{next_u32, pcg_hash};

/// How a type is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AttractorKind {
    /// The Lorenz flow, stepped as Fractint does, seen as x against z.
    Lorenz,
    /// The Rössler flow, seen as x against y.
    Rossler,
    /// The Hénon map.
    Henon,
    /// Pickover's 3D map, seen as x against y.
    Pickover,
    /// Orbits of the KAM torus map, each in a color of its own.
    KamTorus,
    /// Pickover's popcorn: the orbit of every pixel.
    Popcorn,
}

/// A type in the Attractors group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AttractorType {
    /// Fractint's type name, as in `type=`.
    pub name: &'static str,
    /// Name shown in the type list.
    pub title: &'static str,
    /// What it is.
    pub kind: AttractorKind,
    /// Labels of `params=` values 1 to 4; empty when unused.
    pub params: [&'static str; 4],
    /// Their defaults.
    pub defaults: [f64; 4],
    /// Default corners: x min, x max, y min, y max.
    pub corners: [f64; 4],
}

/// Every attractor type.
pub const ATTRACTOR_TYPES: &[AttractorType] = &[
    AttractorType {
        name: "lorenz",
        title: "Lorenz attractor",
        kind: AttractorKind::Lorenz,
        params: ["Time step", "a", "b", "c"],
        defaults: [0.02, 5.0, 15.0, 1.0],
        corners: [-15.0, 15.0, 0.0, 30.0],
    },
    AttractorType {
        name: "rossler3d",
        title: "Rössler attractor",
        kind: AttractorKind::Rossler,
        params: ["Time step", "a", "b", "c"],
        defaults: [0.04, 0.2, 0.2, 5.7],
        corners: [-30.0, 30.0, -20.0, 40.0],
    },
    AttractorType {
        name: "henon",
        title: "Hénon map",
        kind: AttractorKind::Henon,
        params: ["a", "b", "", ""],
        defaults: [1.4, 0.3, 0.0, 0.0],
        corners: [-1.4, 1.4, -0.5, 0.5],
    },
    AttractorType {
        name: "pickover",
        title: "Pickover attractor",
        kind: AttractorKind::Pickover,
        params: ["a", "b", "c", "d"],
        defaults: [2.24, 0.43, -0.65, -2.43],
        corners: [-8.0 / 3.0, 8.0 / 3.0, -2.0, 2.0],
    },
    AttractorType {
        name: "kamtorus",
        title: "KAM torus",
        kind: AttractorKind::KamTorus,
        params: ["Angle", "Step size", "Stop", "Points per orbit"],
        defaults: [1.3, 0.05, 1.5, 150.0],
        corners: [-1.0, 1.0, -0.75, 0.75],
    },
    AttractorType {
        name: "popcorn",
        title: "Popcorn",
        kind: AttractorKind::Popcorn,
        params: ["Step size", "", "Constant", ""],
        defaults: [0.05, 0.0, 3.0, 0.0],
        corners: [-3.0, 3.0, -2.25, 2.25],
    },
];

/// Looks up a type by its Fractint name (any case, `*` prefix allowed).
pub fn find(name: &str) -> Option<&'static AttractorType> {
    let n = name.trim().trim_start_matches('*').to_ascii_lowercase();
    let n = match n.as_str() {
        "rossler" => "rossler3d",
        other => other,
    };
    ATTRACTOR_TYPES.iter().find(|t| t.name == n)
}

/// Orbits the KAM torus draws with these parameters, capped at 4096.
pub fn kam_orbits(params: [f64; 4]) -> u32 {
    let step = if params[1] > 0.0 { params[1] } else { 0.01 };
    let stop = params[2];
    if !(stop.is_finite() && step.is_finite()) || stop < step {
        return 0;
    }
    ((stop / step).floor() as u32).min(4096)
}

/// Points per KAM orbit, at least 1 and at most 100 000.
pub fn kam_points(params: [f64; 4]) -> u32 {
    if params[3].is_finite() {
        params[3].clamp(1.0, 100_000.0) as u32
    } else {
        1
    }
}

/// One step of a flow or map, on `(x, y, z)`.
pub fn step(kind: AttractorKind, p: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = v;
    match kind {
        AttractorKind::Lorenz => {
            let (dt, a, b, c) = (p[0], p[1], p[2], p[3]);
            [
                x + dt * a * (y - x),
                y + dt * (b * x - y - z * x),
                z + dt * (x * y - c * z),
            ]
        }
        AttractorKind::Rossler => {
            let (dt, a, b, c) = (p[0], p[1], p[2], p[3]);
            [
                x + dt * (-y - z),
                y + dt * (x + a * y),
                z + dt * (b + z * x - z * c),
            ]
        }
        AttractorKind::Henon => [1.0 + y - p[0] * x * x, p[1] * x, 0.0],
        AttractorKind::Pickover => [
            (p[0] * y).sin() - z * (p[1] * x).cos(),
            z * (p[2] * x).sin() - (p[3] * y).cos(),
            x.sin(),
        ],
        AttractorKind::KamTorus => {
            let (s, c) = p[0].sin_cos();
            let srr = y - x * x;
            [x * c - srr * s, x * s + srr * c, 0.0]
        }
        AttractorKind::Popcorn => {
            let h = p[0];
            let k = p[2];
            [
                x - h * (y + (k * y).tan()).sin(),
                y - h * (x + (k * x).tan()).sin(),
                0.0,
            ]
        }
    }
}

/// The plane a point is seen in.
pub fn project(kind: AttractorKind, v: [f64; 3]) -> [f64; 2] {
    match kind {
        AttractorKind::Lorenz => [v[0], v[2]],
        _ => [v[0], v[1]],
    }
}

/// Where orbits start: Fractint's `(1, 1, 1)`, nudged per orbit so many
/// orbits spread over the attractor.
pub fn start(kind: AttractorKind, nudge: [f64; 3]) -> [f64; 3] {
    match kind {
        AttractorKind::KamTorus | AttractorKind::Popcorn => nudge,
        _ => [1.0 + nudge[0], 1.0 + nudge[1], 1.0 + nudge[2]],
    }
}

/// Steps an orbit takes before its points are drawn.
pub fn warm_up(kind: AttractorKind) -> u32 {
    match kind {
        AttractorKind::Lorenz | AttractorKind::Rossler => 1000,
        AttractorKind::Henon | AttractorKind::Pickover => 100,
        AttractorKind::KamTorus | AttractorKind::Popcorn => 0,
    }
}

/// `n` points on a chaotic attractor from a few orbits on the CPU, each
/// `spacing` steps after the last (after the warm-up). Empty for the KAM
/// torus and popcorn, which are not drawn from orbits that settle.
pub fn orbit_points(
    kind: AttractorKind,
    p: [f64; 4],
    n: usize,
    spacing: usize,
    seed: u32,
) -> Vec<[f64; 3]> {
    if matches!(kind, AttractorKind::KamTorus | AttractorKind::Popcorn) {
        return Vec::new();
    }
    let mut state = pcg_hash(seed ^ 0x51ed_270b);
    let orbits = 16;
    let per = n.div_ceil(orbits);
    let spacing = spacing.max(1);
    let mut out = Vec::with_capacity(n);
    for _ in 0..orbits {
        let mut r = || (next_u32(&mut state) as f64 / 4_294_967_296.0 - 0.5) * 0.02;
        let mut v = start(kind, [r(), r(), r()]);
        let warm = warm_up(kind) as usize;
        for i in 0..warm + per * spacing {
            v = step(kind, p, v);
            if !v.iter().all(|c| c.is_finite() && c.abs() < 1e12) {
                break;
            }
            if i >= warm && (i - warm).is_multiple_of(spacing) && out.len() < n {
                out.push(v);
            }
        }
    }
    out
}

/// `n` points of a chaotic attractor seen in its plane (for framing the
/// view and for tests); see [`orbit_points`].
pub fn sample(kind: AttractorKind, p: [f64; 4], n: usize, seed: u32) -> Vec<[f64; 2]> {
    orbit_points(kind, p, n, 1, seed)
        .into_iter()
        .map(|v| project(kind, v))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_are_found_by_fractints_names() {
        assert_eq!(find("lorenz").unwrap().kind, AttractorKind::Lorenz);
        assert_eq!(find("*Rossler3D").unwrap().kind, AttractorKind::Rossler);
        assert_eq!(find("rossler").unwrap().name, "rossler3d");
        assert!(find("mandel").is_none());
        for t in ATTRACTOR_TYPES {
            assert_eq!(find(t.name).unwrap().name, t.name);
            assert!(t.corners[0] < t.corners[1] && t.corners[2] < t.corners[3]);
        }
    }

    #[test]
    fn chaotic_attractors_stay_in_fractints_windows() {
        for t in ATTRACTOR_TYPES {
            let pts = sample(t.kind, t.defaults, 20_000, 3);
            if matches!(t.kind, AttractorKind::KamTorus | AttractorKind::Popcorn) {
                assert!(pts.is_empty());
                continue;
            }
            assert!(pts.len() > 19_000, "{}: {}", t.name, pts.len());
            let [x0, x1, y0, y1] = crate::ifs::robust_bounds(&pts).unwrap();
            let [cx0, cx1, cy0, cy1] = t.corners;
            // Mostly inside the default window, and not a speck in it.
            assert!(
                x0 > cx0 - 1.0 && x1 < cx1 + 1.0 && y0 > cy0 - 1.0 && y1 < cy1 + 1.0,
                "{}: {:?}",
                t.name,
                [x0, x1, y0, y1]
            );
            assert!(x1 - x0 > (cx1 - cx0) * 0.2, "{}", t.name);
        }
    }

    #[test]
    fn henon_is_the_classic_map() {
        let v = step(AttractorKind::Henon, [1.4, 0.3, 0.0, 0.0], [0.5, 0.2, 0.0]);
        assert!((v[0] - (1.0 + 0.2 - 1.4 * 0.25)).abs() < 1e-12);
        assert!((v[1] - 0.15).abs() < 1e-12);
    }

    #[test]
    fn kam_orbit_counts() {
        assert_eq!(kam_orbits([1.3, 0.05, 1.5, 150.0]), 30);
        assert_eq!(kam_orbits([1.3, 0.0, 0.5, 150.0]), 50);
        assert_eq!(kam_orbits([1.3, 0.05, -1.0, 150.0]), 0);
        assert_eq!(kam_points([0.0, 0.0, 0.0, f64::NAN]), 1);
        assert_eq!(kam_points([0.0, 0.0, 0.0, 150.0]), 150);
    }
}
