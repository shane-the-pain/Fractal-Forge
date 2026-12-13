// SPDX-License-Identifier: GPL-3.0-or-later

//! Iterated function systems, as in Fractint's `.ifs` files (SPEC.md,
//! "`.ifs` files"): affine maps picked at random with their weights, whose
//! attractor the chaos game draws as a density of points.
//!
//! A 2D row `a b c d e f p` maps `(x, y)` to `(a x + b y + e, c x + d y + f)`;
//! a 3D row `a b c d e f g h i j k l p` maps `(x, y, z)` to
//! `(a x + b y + c z + j, d x + e y + f z + k, g x + h y + i z + l)`. Both are
//! kept as 3D maps, and 3D systems are seen from the front (orthographic,
//! dropping `z`).

use crate::random::{next_u32, pcg_hash};

/// Most maps a system may have (Fractint allows 32).
pub const MAX_MAPS: usize = 32;

/// One affine map and its weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IfsMap {
    /// Rows of the linear part.
    pub m: [[f64; 3]; 3],
    /// The translation.
    pub t: [f64; 3],
    /// The weight (Fractint's probability).
    pub p: f64,
}

impl IfsMap {
    /// A 2D row: `a b c d e f p`.
    pub fn from_2d(r: [f64; 7]) -> Self {
        Self {
            m: [[r[0], r[1], 0.0], [r[2], r[3], 0.0], [0.0, 0.0, 0.0]],
            t: [r[4], r[5], 0.0],
            p: r[6],
        }
    }

    /// A 3D row: `a b c d e f g h i j k l p`.
    pub fn from_3d(r: [f64; 13]) -> Self {
        Self {
            m: [[r[0], r[1], r[2]], [r[3], r[4], r[5]], [r[6], r[7], r[8]]],
            t: [r[9], r[10], r[11]],
            p: r[12],
        }
    }

    /// The image of `v`.
    pub fn apply(&self, v: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| {
            self.m[i][0] * v[0] + self.m[i][1] * v[1] + self.m[i][2] * v[2] + self.t[i]
        })
    }
}

/// An iterated function system.
#[derive(Clone, Debug, PartialEq)]
pub struct Ifs {
    /// The entry name.
    pub name: String,
    /// Whether the entry was tagged `(3D)`.
    pub three_d: bool,
    /// The maps, in file order.
    pub maps: Vec<IfsMap>,
}

impl Ifs {
    /// The system as a `.ifs` entry that reads back as the same system.
    pub fn to_text(&self) -> String {
        let mut out = self.name.clone();
        out.push_str(if self.three_d { " (3D) {\n" } else { " {\n" });
        for map in &self.maps {
            let row: Vec<f64> = if self.three_d {
                let mut r: Vec<f64> = map.m.iter().flatten().copied().collect();
                r.extend_from_slice(&map.t);
                r.push(map.p);
                r
            } else {
                vec![
                    map.m[0][0],
                    map.m[0][1],
                    map.m[1][0],
                    map.m[1][1],
                    map.t[0],
                    map.t[1],
                    map.p,
                ]
            };
            let words: Vec<String> = row.iter().map(|v| format!("{v}")).collect();
            out.push_str("  ");
            out.push_str(&words.join(" "));
            out.push('\n');
        }
        out.push('}');
        out
    }

    /// Each map's share of the picks, normalised to add up to 1 (negative
    /// weights count as 0; all zero means equal shares). Fractint gives any
    /// shortfall to the last map instead; with weights that add up to about
    /// 1, as in every published system, the two agree.
    pub fn shares(&self) -> Vec<f64> {
        let w: Vec<f64> = self
            .maps
            .iter()
            .map(|m| if m.p.is_finite() { m.p.max(0.0) } else { 0.0 })
            .collect();
        let total: f64 = w.iter().sum();
        if total <= 0.0 {
            let n = w.len().max(1) as f64;
            return vec![1.0 / n; w.len()];
        }
        w.iter().map(|v| v / total).collect()
    }

    /// Cumulative shares, the last exactly 1 (the GPU picks a map with the
    /// first entry above a uniform number).
    pub fn cumulative(&self) -> Vec<f32> {
        let mut sum = 0.0;
        let mut out: Vec<f32> = self
            .shares()
            .iter()
            .map(|s| {
                sum += s;
                sum as f32
            })
            .collect();
        if let Some(last) = out.last_mut() {
            *last = 1.0;
        }
        out
    }

    /// `n` points of the attractor (after a warm-up), by the chaos game on
    /// the CPU with the given seed.
    pub fn orbit(&self, n: usize, seed: u32) -> Vec<[f64; 3]> {
        let cum = self.cumulative();
        if cum.is_empty() {
            return Vec::new();
        }
        let mut state = pcg_hash(seed ^ 0x9e37_79b9);
        let mut v = [0.0; 3];
        let mut out = Vec::with_capacity(n);
        for i in 0..n + 64 {
            let r = (next_u32(&mut state) >> 8) as f32 / 16_777_216.0;
            let k = cum.iter().position(|&c| r < c).unwrap_or(cum.len() - 1);
            v = self.maps[k].apply(v);
            if !v.iter().all(|c| c.is_finite()) {
                v = [0.0; 3];
                continue;
            }
            if i >= 64 {
                out.push(v);
            }
        }
        out
    }

    /// `n` points of the attractor seen from the front (see [`Self::orbit`]).
    pub fn sample(&self, n: usize, seed: u32) -> Vec<[f64; 2]> {
        self.orbit(n, seed)
            .into_iter()
            .map(|v| [v[0], v[1]])
            .collect()
    }

    /// The extent of the attractor seen from the front, from a sample with
    /// the outermost 0.05% of points on each side left out (a system that
    /// does not contract has a few far-flung points): x min, x max, y min,
    /// y max. `None` when the points run off to infinity.
    pub fn bounds(&self) -> Option<[f64; 4]> {
        robust_bounds(&self.sample(40_000, 1))
    }
}

/// The extent of `points` with the outermost 0.05% on each side left out:
/// x min, x max, y min, y max. `None` without finite points.
pub fn robust_bounds(points: &[[f64; 2]]) -> Option<[f64; 4]> {
    let mut xs: Vec<f64> = points
        .iter()
        .map(|p| p[0])
        .filter(|v| v.is_finite())
        .collect();
    let mut ys: Vec<f64> = points
        .iter()
        .map(|p| p[1])
        .filter(|v| v.is_finite())
        .collect();
    if xs.is_empty() || ys.is_empty() {
        return None;
    }
    xs.sort_by(f64::total_cmp);
    ys.sort_by(f64::total_cmp);
    let cut = |v: &[f64]| {
        let k = v.len() / 2000;
        (v[k], v[v.len() - 1 - k])
    };
    let (x0, x1) = cut(&xs);
    let (y0, y1) = cut(&ys);
    let ok = [x0, x1, y0, y1].iter().all(|v| v.abs() < 1e30);
    ok.then_some([x0, x1, y0, y1])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sierpinski() -> Ifs {
        Ifs {
            name: "triangle".into(),
            three_d: false,
            maps: vec![
                IfsMap::from_2d([0.5, 0.0, 0.0, 0.5, 0.0, 0.0, 0.33]),
                IfsMap::from_2d([0.5, 0.0, 0.0, 0.5, 0.0, 1.0, 0.33]),
                IfsMap::from_2d([0.5, 0.0, 0.0, 0.5, 1.0, 1.0, 0.34]),
            ],
        }
    }

    #[test]
    fn maps_follow_fractints_rows() {
        let m = IfsMap::from_2d([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 0.5]);
        assert_eq!(m.apply([1.0, 1.0, 9.0]), [8.0, 13.0, 0.0]);
        let m3 = IfsMap::from_3d([
            1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 2.0, 1.0, 2.0, 3.0, 1.0,
        ]);
        assert_eq!(m3.apply([1.0, 1.0, 1.0]), [3.0, 3.0, 5.0]);
    }

    #[test]
    fn shares_add_up_and_survive_bad_weights() {
        let s = sierpinski();
        let c = s.cumulative();
        assert_eq!(c.len(), 3);
        assert_eq!(c[2], 1.0);
        assert!((c[0] - 0.33).abs() < 1e-6);
        let mut zero = s.clone();
        for m in &mut zero.maps {
            m.p = 0.0;
        }
        assert!(zero.shares().iter().all(|v| (v - 1.0 / 3.0).abs() < 1e-12));
        let empty = Ifs {
            name: String::new(),
            three_d: false,
            maps: vec![],
        };
        assert!(empty.sample(10, 1).is_empty());
        assert!(empty.bounds().is_none());
    }

    #[test]
    fn the_chaos_game_finds_the_attractor() {
        let b = sierpinski().bounds().expect("bounded");
        // The attractor is the triangle (0,0), (0,2), (2,2).
        assert!(b[0] > -0.01 && b[0] < 0.05, "{b:?}");
        assert!(b[1] > 1.95 && b[1] < 2.01, "{b:?}");
        assert!(b[2] > -0.01 && b[3] < 2.01, "{b:?}");
        // Every point lies above the diagonal y = x.
        assert!(sierpinski()
            .sample(5000, 7)
            .iter()
            .all(|p| p[1] >= p[0] - 1e-9));
    }

    #[test]
    fn expanding_systems_have_no_bounds() {
        let grow = Ifs {
            name: "grow".into(),
            three_d: false,
            maps: vec![IfsMap::from_2d([3.0, 0.0, 0.0, 3.0, 1.0, 1.0, 1.0])],
        };
        assert!(grow.bounds().is_none());
    }
}
