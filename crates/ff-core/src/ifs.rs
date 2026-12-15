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

    /// The image of the direction `v` (the linear part only).
    pub fn linear(&self, v: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| self.m[i][0] * v[0] + self.m[i][1] * v[1] + self.m[i][2] * v[2])
    }

    /// The image of a parallelogram, which is a parallelogram.
    pub fn apply_box(&self, b: &Parallelogram) -> Parallelogram {
        Parallelogram {
            corner: self.apply(b.corner),
            u: self.linear(b.u),
            v: self.linear(b.v),
        }
    }

    /// Moved by `d` (seen from the front): only `e` and `f` change.
    pub fn moved(&self, d: [f64; 2]) -> Self {
        let mut m = *self;
        m.t[0] += d[0];
        m.t[1] += d[1];
        m
    }

    /// The copy of `start` turned and resized about its centre, keeping
    /// its shape, so that the point at `from` goes to `to` (a corner
    /// handle). The linear part is multiplied on the left by a rotation
    /// and a uniform scale; seen from the front, so z is left alone.
    pub fn turned(&self, start: &Parallelogram, from: [f64; 2], to: [f64; 2]) -> Self {
        let c = self.apply(start.centre());
        let (a, b) = (
            [from[0] - c[0], from[1] - c[1]],
            [to[0] - c[0], to[1] - c[1]],
        );
        let n = a[0] * a[0] + a[1] * a[1];
        if n < 1e-300 || !(b[0].is_finite() && b[1].is_finite()) {
            return *self;
        }
        // The complex number b / a: a rotation and a scale.
        let r = [
            (b[0] * a[0] + b[1] * a[1]) / n,
            (b[1] * a[0] - b[0] * a[1]) / n,
        ];
        let turn = |v: [f64; 2]| [r[0] * v[0] - r[1] * v[1], r[1] * v[0] + r[0] * v[1]];
        let mut m = *self;
        for col in 0..2 {
            let v = turn([self.m[0][col], self.m[1][col]]);
            m.m[0][col] = v[0];
            m.m[1][col] = v[1];
        }
        let t = turn([self.t[0] - c[0], self.t[1] - c[1]]);
        m.t[0] = c[0] + t[0];
        m.t[1] = c[1] + t[1];
        m
    }

    /// The copy of `start` stretched or squashed across `side` so that
    /// side's middle goes as far as `to` (an edge handle); the opposite
    /// side stays put. Only the column of the linear part for that
    /// direction changes, with `e` and `f`.
    pub fn stretched(&self, start: &Parallelogram, side: Side, to: [f64; 2]) -> Self {
        let (axis, moving, fixed) = match side {
            Side::Left => (0, 0.0, 1.0),
            Side::Right => (0, 1.0, 0.0),
            Side::Bottom => (1, 0.0, 1.0),
            Side::Top => (1, 1.0, 0.0),
        };
        // Start-box coordinates: corner + x u + y v, with u along x and v
        // along y as `Parallelogram::from_bounds` makes them.
        let size = [start.u[0], start.v[1]];
        let at = |k: f64| {
            let mut p = start.centre();
            p[axis] = start.corner[axis] + k * size[axis];
            p
        };
        let (p0, p1) = (self.apply(at(fixed)), self.apply(at(moving)));
        let d = [p1[0] - p0[0], p1[1] - p0[1]];
        let dd = d[0] * d[0] + d[1] * d[1];
        if dd < 1e-300 || !(to[0].is_finite() && to[1].is_finite()) {
            return *self;
        }
        let mut s = ((to[0] - p0[0]) * d[0] + (to[1] - p0[1]) * d[1]) / dd;
        if s.abs() < 1e-3 {
            s = 1e-3_f64.copysign(s);
        }
        // x -> a + s (x - a) along the axis, with a the fixed side.
        let a = start.corner[axis] + fixed * size[axis];
        let mut m = *self;
        for row in 0..3 {
            m.m[row][axis] *= s;
            m.t[row] += self.m[row][axis] * a * (1.0 - s);
        }
        m
    }

    /// The copy of `start` mirrored about its centre, left to right
    /// (`across_x`) or top to bottom.
    pub fn flipped(&self, start: &Parallelogram, across_x: bool) -> Self {
        let axis = if across_x { 0 } else { 1 };
        let c0 = start.centre();
        let mut m = *self;
        for row in 0..3 {
            m.m[row][axis] = -self.m[row][axis];
            // Keep the centre where it was.
            m.t[row] += 2.0 * self.m[row][axis] * c0[axis];
        }
        m
    }

    /// The most the map stretches a distance: the largest singular value
    /// of its linear part. Below 1 the map is a contraction, which is what
    /// makes the picture a union of smaller copies of itself.
    pub fn stretch(&self) -> f64 {
        // The largest eigenvalue of the symmetric matrix A = MᵀM, by the
        // closed form for 3×3 symmetric matrices; the answer is its root.
        let m = &self.m;
        let a: [[f64; 3]; 3] = std::array::from_fn(|i| {
            std::array::from_fn(|j| (0..3).map(|k| m[k][i] * m[k][j]).sum())
        });
        let off = a[0][1].powi(2) + a[0][2].powi(2) + a[1][2].powi(2);
        if off == 0.0 {
            return a[0][0].max(a[1][1]).max(a[2][2]).max(0.0).sqrt();
        }
        let q = (a[0][0] + a[1][1] + a[2][2]) / 3.0;
        let p2 = (a[0][0] - q).powi(2) + (a[1][1] - q).powi(2) + (a[2][2] - q).powi(2) + 2.0 * off;
        let p = (p2 / 6.0).sqrt();
        let b = |i: usize, j: usize| (a[i][j] - if i == j { q } else { 0.0 }) / p;
        let det = b(0, 0) * (b(1, 1) * b(2, 2) - b(1, 2) * b(2, 1))
            - b(0, 1) * (b(1, 0) * b(2, 2) - b(1, 2) * b(2, 0))
            + b(0, 2) * (b(1, 0) * b(2, 1) - b(1, 1) * b(2, 0));
        let phi = (det / 2.0).clamp(-1.0, 1.0).acos() / 3.0;
        (q + 2.0 * p * phi.cos()).max(0.0).sqrt()
    }
}

/// Most copies a generation of [`Ifs::copies`] may have in Step mode.
pub const MAX_COPIES: usize = 1 << 18;

/// Most generations of copies.
pub const MAX_COPY_GENERATIONS: u32 = 30;

/// A parallelogram: a corner and its two sides. The maps of an IFS turn
/// one into another, which is how Step mode draws an IFS's copies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parallelogram {
    /// One corner.
    pub corner: [f64; 3],
    /// The side from it along x, at first.
    pub u: [f64; 3],
    /// The side from it along y, at first.
    pub v: [f64; 3],
}

/// A side of a parallelogram, as it was in the starting box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// x min.
    Left,
    /// x max.
    Right,
    /// y min.
    Bottom,
    /// y max.
    Top,
}

impl Parallelogram {
    /// Its centre.
    pub fn centre(&self) -> [f64; 3] {
        std::array::from_fn(|i| self.corner[i] + (self.u[i] + self.v[i]) / 2.0)
    }

    /// The middle of `side`, seen from the front.
    pub fn side_middle(&self, side: Side) -> [f64; 2] {
        let c = self.centre();
        let h = |v: [f64; 3], k: f64| [c[0] + k * v[0] / 2.0, c[1] + k * v[1] / 2.0];
        match side {
            Side::Left => h(self.u, -1.0),
            Side::Right => h(self.u, 1.0),
            Side::Bottom => h(self.v, -1.0),
            Side::Top => h(self.v, 1.0),
        }
    }

    /// The rectangle `bounds` (x min, x max, y min, y max), at z = 0.
    pub fn from_bounds(b: [f64; 4]) -> Self {
        Self {
            corner: [b[0], b[2], 0.0],
            u: [b[1] - b[0], 0.0, 0.0],
            v: [0.0, b[3] - b[2], 0.0],
        }
    }

    /// The corners in order around it, seen from the front.
    pub fn corners(&self) -> [[f64; 2]; 4] {
        let c = self.corner;
        let (u, v) = (self.u, self.v);
        [
            [c[0], c[1]],
            [c[0] + u[0], c[1] + u[1]],
            [c[0] + u[0] + v[0], c[1] + u[1] + v[1]],
            [c[0] + v[0], c[1] + v[1]],
        ]
    }

    /// Its size seen from the front: the longer diagonal.
    pub fn size(&self) -> f64 {
        let (u, v) = (self.u, self.v);
        let a = (u[0] + v[0]).hypot(u[1] + v[1]);
        let b = (u[0] - v[0]).hypot(u[1] - v[1]);
        a.max(b)
    }

    /// Whether `p` (seen from the front) lies inside, within `slack`.
    pub fn contains(&self, p: [f64; 2], slack: f64) -> bool {
        let (u, v) = (self.u, self.v);
        let det = u[0] * v[1] - u[1] * v[0];
        if det.abs() < 1e-300 {
            return false;
        }
        let d = [p[0] - self.corner[0], p[1] - self.corner[1]];
        let a = (d[0] * v[1] - d[1] * v[0]) / det;
        let b = (u[0] * d[1] - u[1] * d[0]) / det;
        (-slack..=1.0 + slack).contains(&a) && (-slack..=1.0 + slack).contains(&b)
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

    /// The chaos game from `start`, one move at a time: where each of `n`
    /// moves lands and which map it used. With the same seed the moves are
    /// those of [`Self::orbit`] (whose first 64 are its warm-up); a point
    /// that runs off to infinity starts again at the origin.
    pub fn walk(&self, start: [f64; 3], n: usize, seed: u32) -> Vec<([f64; 3], usize)> {
        let cum = self.cumulative();
        if cum.is_empty() {
            return Vec::new();
        }
        let mut state = pcg_hash(seed ^ 0x9e37_79b9);
        let mut v = start;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let r = (next_u32(&mut state) >> 8) as f32 / 16_777_216.0;
            let k = cum.iter().position(|&c| r < c).unwrap_or(cum.len() - 1);
            v = self.maps[k].apply(v);
            if !v.iter().all(|c| c.is_finite()) {
                v = [0.0; 3];
            }
            out.push((v, k));
        }
        out
    }

    /// Generation `k` of copies of `start`: every box of generation k - 1
    /// replaced by its image under each map, with the map that made it
    /// (the last one applied, which places the copy in the picture).
    /// Generation 0 is `start` itself, with map 0.
    pub fn copies(&self, start: &Parallelogram, k: u32) -> Vec<(Parallelogram, usize)> {
        let mut boxes = vec![(*start, 0)];
        for _ in 0..k {
            let mut next = Vec::with_capacity(boxes.len() * self.maps.len());
            for (i, map) in self.maps.iter().enumerate() {
                next.extend(boxes.iter().map(|(b, _)| (map.apply_box(b), i)));
            }
            boxes = next;
        }
        boxes
    }

    /// The last generation of copies worth drawing: the largest with at
    /// most `max_boxes` boxes, or the first whose boxes are all smaller
    /// than `pixel` (going by the most any map stretches, so it may be a
    /// generation later than needed), and at most
    /// [`MAX_COPY_GENERATIONS`].
    pub fn last_copies(&self, start: &Parallelogram, max_boxes: usize, pixel: f64) -> u32 {
        let n = self.maps.len() as f64;
        if n == 0.0 {
            return 0;
        }
        let s = self.maps.iter().map(IfsMap::stretch).fold(0.0, f64::max);
        let mut k = 0;
        while k < MAX_COPY_GENERATIONS
            && start.size() * s.powi(k as i32) >= pixel
            && n.powi(k as i32 + 1) <= max_boxes as f64
        {
            k += 1;
        }
        k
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

    #[test]
    fn stretch_is_the_largest_singular_value() {
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        // A scaled rotation stretches every way alike.
        let m = IfsMap::from_2d([0.85, 0.04, -0.04, 0.85, 0.0, 1.6, 0.85]);
        assert!(close(m.stretch(), 0.85_f64.hypot(0.04)), "{}", m.stretch());
        // A squash and a shear.
        assert!(close(
            IfsMap::from_2d([2.0, 0.0, 0.0, 0.5, 0.0, 0.0, 1.0]).stretch(),
            2.0
        ));
        assert!(close(
            IfsMap::from_2d([0.0, 0.0, 0.0, 0.16, 0.0, 0.0, 0.01]).stretch(),
            0.16
        ));
        // [[1, 1], [0, 1]] has singular values (√5 ± 1) / 2.
        let shear = IfsMap::from_2d([1.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
        assert!(
            close(shear.stretch(), (5.0_f64.sqrt() + 1.0) / 2.0),
            "{}",
            shear.stretch()
        );
        // 3D: a rotation about z scaled by 0.5, and a stretch along z.
        let (s, c) = 0.3_f64.sin_cos();
        let mut m3 = IfsMap::from_3d([0.0; 13]);
        m3.m = [
            [0.5 * c, -0.5 * s, 0.0],
            [0.5 * s, 0.5 * c, 0.0],
            [0.0, 0.0, 0.9],
        ];
        assert!(close(m3.stretch(), 0.9), "{}", m3.stretch());
        assert!(close(IfsMap::from_3d([0.0; 13]).stretch(), 0.0));
    }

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

    fn fern() -> Ifs {
        let rows = [
            [0.0, 0.0, 0.0, 0.16, 0.0, 0.0, 0.01],
            [0.85, 0.04, -0.04, 0.85, 0.0, 1.6, 0.85],
            [0.2, -0.26, 0.23, 0.22, 0.0, 1.6, 0.07],
            [-0.15, 0.28, 0.26, 0.24, 0.0, 0.44, 0.07],
        ];
        Ifs {
            name: "fern".into(),
            three_d: false,
            maps: rows.iter().map(|r| IfsMap::from_2d(*r)).collect(),
        }
    }

    /// M11b: a walk from the origin makes the chaos game's own moves.
    #[test]
    fn the_walk_is_the_chaos_game() {
        let f = fern();
        let walk = f.walk([0.0; 3], 64 + 500, 3);
        let orbit = f.orbit(500, 3);
        let after: Vec<[f64; 3]> = walk[64..].iter().map(|(p, _)| *p).collect();
        assert_eq!(after, orbit);
        // Each move is its map applied to the point before.
        let mut at = [5.0, -7.0, 0.0];
        for (p, k) in f.walk(at, 30, 9) {
            assert_eq!(p, f.maps[k].apply(at));
            at = p;
        }
    }

    /// M11b: "Copies generation k of the Sierpinski triangle has 3ᵏ
    /// boxes, each inside the starting box".
    #[test]
    fn copies_multiply_and_stay_inside() {
        let s = sierpinski();
        let start = Parallelogram::from_bounds(s.bounds().expect("bounded"));
        for k in 0..=6 {
            let boxes = s.copies(&start, k);
            assert_eq!(boxes.len(), 3usize.pow(k));
            for (b, _) in &boxes {
                assert!(b.corners().iter().all(|c| start.contains(*c, 0.02)));
            }
        }
        // Each copy is colored by the map that put it in place.
        let g1 = s.copies(&start, 1);
        assert_eq!(g1.iter().map(|(_, m)| *m).collect::<Vec<_>>(), [0, 1, 2]);
        assert!((g1[1].0.size() - start.size() / 2.0).abs() < 1e-9);
    }

    /// M11b: "The box cap holds for 2, 3 and 4 maps".
    #[test]
    fn the_last_generation_keeps_to_the_box_cap() {
        let slow = |n: usize| Ifs {
            name: "slow".into(),
            three_d: false,
            maps: (0..n)
                .map(|i| IfsMap::from_2d([0.9, 0.0, 0.0, 0.9, i as f64, 0.0, 1.0]))
                .collect(),
        };
        let start = Parallelogram::from_bounds([0.0, 10.0, 0.0, 10.0]);
        for (n, want) in [(2, 18), (3, 11), (4, 9)] {
            let k = slow(n).last_copies(&start, MAX_COPIES, 1e-3);
            assert_eq!(k, want, "{n} maps");
            assert!(n.pow(k) <= MAX_COPIES && n.pow(k + 1) > MAX_COPIES);
        }
        // Copies below a pixel end it sooner.
        let s = sierpinski();
        let tri = Parallelogram::from_bounds([0.0, 2.0, 0.0, 2.0]);
        let k = s.last_copies(&tri, MAX_COPIES, 2.0 / 64.0);
        assert!(k < 11, "{k}");
        let last = s.copies(&tri, k);
        assert!(last.iter().all(|(b, _)| b.size() < 2.0 / 64.0));
        assert!(s
            .copies(&tri, k - 1)
            .iter()
            .any(|(b, _)| b.size() >= 2.0 / 64.0));
        // One map never multiplies, so the generation limit holds.
        let one = slow(1);
        assert_eq!(
            one.last_copies(&start, MAX_COPIES, 1e-9),
            MAX_COPY_GENERATIONS
        );
    }

    fn close_maps(a: &IfsMap, b: &IfsMap) -> bool {
        (0..3).all(|i| {
            (a.t[i] - b.t[i]).abs() < 1e-9 && (0..3).all(|j| (a.m[i][j] - b.m[i][j]).abs() < 1e-9)
        })
    }

    /// M11c: "Each handle changes only the numbers it should (move: e, f;
    /// corner: the 2×2 part as a rotation and uniform scale; edge: one
    /// direction), tested on the triangle's maps".
    #[test]
    fn handles_change_only_their_numbers() {
        let s = sierpinski();
        let start = Parallelogram::from_bounds([0.0, 2.0, 0.0, 2.0]);
        for map in &s.maps {
            let copy = map.apply_box(&start);
            // Move: e and f only.
            let m = map.moved([0.3, -0.2]);
            assert_eq!(m.m, map.m);
            assert!((m.t[0] - map.t[0] - 0.3).abs() < 1e-12);
            assert!((m.t[1] - map.t[1] + 0.2).abs() < 1e-12);
            // Corner: turn the top right corner a quarter turn about the
            // centre and double its distance.
            let c = copy.centre();
            let corner = copy.corners()[2];
            let off = [corner[0] - c[0], corner[1] - c[1]];
            let to = [c[0] - 2.0 * off[1], c[1] + 2.0 * off[0]];
            let m = map.turned(&start, corner, to);
            // The 2×2 part is [[0, -2], [2, 0]] times the old one.
            let want = |r: usize, col: usize| match r {
                0 => -2.0 * map.m[1][col],
                _ => 2.0 * map.m[0][col],
            };
            for (r, row) in m.m.iter().take(2).enumerate() {
                for (col, x) in row.iter().take(2).enumerate() {
                    assert!((x - want(r, col)).abs() < 1e-12);
                }
            }
            let moved = m.apply_box(&start);
            let got = moved.corners()[2];
            assert!((got[0] - to[0]).abs() < 1e-9 && (got[1] - to[1]).abs() < 1e-9);
            let mc = moved.centre();
            assert!(
                (mc[0] - c[0]).abs() < 1e-9 && (mc[1] - c[1]).abs() < 1e-9,
                "turns about its centre"
            );
            // Edge: drag the top side's middle up by half the copy's
            // height; the y column grows, the x column stays, the bottom
            // stays put.
            let top = copy.side_middle(Side::Top);
            let m = map.stretched(&start, Side::Top, [top[0], top[1] + copy.v[1] / 2.0]);
            for r in 0..3 {
                assert_eq!(m.m[r][0], map.m[r][0]);
                assert!((m.m[r][1] - 1.5 * map.m[r][1]).abs() < 1e-12);
            }
            let after = m.apply_box(&start);
            let (b0, b1) = (
                copy.side_middle(Side::Bottom),
                after.side_middle(Side::Bottom),
            );
            assert!((b0[0] - b1[0]).abs() < 1e-9 && (b0[1] - b1[1]).abs() < 1e-9);
            // And the left side squashed: only the x column changes.
            let left = copy.side_middle(Side::Left);
            let m = map.stretched(&start, Side::Left, [left[0] + copy.u[0] / 2.0, left[1]]);
            for r in 0..3 {
                assert_eq!(m.m[r][1], map.m[r][1]);
            }
            assert!((m.m[0][0] - 0.5 * map.m[0][0]).abs() < 1e-12);
            // Flips mirror the copy in place; twice is no flip.
            let f = map.flipped(&start, true);
            assert!((f.m[0][0] + map.m[0][0]).abs() < 1e-12);
            let fc = f.apply_box(&start).centre();
            assert!((fc[0] - c[0]).abs() < 1e-9 && (fc[1] - c[1]).abs() < 1e-9);
            assert!(close_maps(&f.flipped(&start, true), map));
            assert!(close_maps(
                &map.flipped(&start, false).flipped(&start, false),
                map
            ));
        }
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
