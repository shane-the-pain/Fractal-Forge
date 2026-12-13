// SPDX-License-Identifier: GPL-3.0-or-later

//! Color gradients: stops on a looping `0..1` axis.

use std::fmt;

/// One gradient stop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    /// Position in `0.0..=1.0`.
    pub pos: f32,
    /// sRGB color, 8 bits per channel.
    pub color: [u8; 3],
}

/// Why a stop list was rejected.
#[derive(Clone, Debug, PartialEq)]
pub enum GradientError {
    /// Fewer than two stops.
    TooFewStops,
    /// A position outside `0..=1`, or positions not in ascending order.
    BadPositions,
}

impl fmt::Display for GradientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooFewStops => f.write_str("a gradient needs at least two stops"),
            Self::BadPositions => f.write_str("stop positions must be ascending and within 0..=1"),
        }
    }
}

impl std::error::Error for GradientError {}

/// A looping gradient. Sampling wraps, so `t` and `t + 1` give the same color.
///
/// Colors interpolate in sRGB-encoded space, matching the GUI mockup and how
/// Fractint blends palette ranges. OKLab interpolation is an M2 option.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    stops: Vec<Stop>,
}

impl Gradient {
    /// Builds a gradient from stops sorted by position.
    pub fn new(stops: Vec<Stop>) -> Result<Self, GradientError> {
        if stops.len() < 2 {
            return Err(GradientError::TooFewStops);
        }
        let in_range = stops.iter().all(|s| (0.0..=1.0).contains(&s.pos));
        let ascending = stops.windows(2).all(|w| w[0].pos <= w[1].pos);
        if !(in_range && ascending) {
            return Err(GradientError::BadPositions);
        }
        Ok(Self { stops })
    }

    /// "Forge", the default palette: deep blue, cyan, white-hot, amber, ember, back
    /// to deep blue. Same stops as the GUI mockup.
    pub fn forge() -> Self {
        const STOPS: [(f32, [u8; 3]); 8] = [
            (0.0, [8, 10, 40]),
            (0.16, [20, 70, 160]),
            (0.33, [90, 190, 235]),
            (0.42, [245, 250, 255]),
            (0.55, [255, 190, 70]),
            (0.7, [200, 70, 20]),
            (0.85, [60, 10, 40]),
            (1.0, [8, 10, 40]),
        ];
        let stops = STOPS
            .iter()
            .map(|&(pos, color)| Stop { pos, color })
            .collect();
        Self::new(stops).expect("built-in gradient is valid")
    }

    /// The stops.
    pub fn stops(&self) -> &[Stop] {
        &self.stops
    }

    /// Color at `t` (wrapped into `0..1`), sRGB-encoded channels in `0.0..=1.0`.
    pub fn sample(&self, t: f32) -> [f32; 3] {
        let t = t - t.floor();
        let first = self.stops[0];
        let last = self.stops[self.stops.len() - 1];
        // Between the last stop and the first one (wrapping round), blend the two.
        let (a, b, u) = if t < first.pos || t > last.pos {
            let span = 1.0 - last.pos + first.pos;
            let along = if t > last.pos {
                t - last.pos
            } else {
                t + 1.0 - last.pos
            };
            (last, first, if span > 0.0 { along / span } else { 0.0 })
        } else {
            let i = self
                .stops
                .windows(2)
                .position(|w| t <= w[1].pos)
                .unwrap_or(self.stops.len() - 2);
            let (a, b) = (self.stops[i], self.stops[i + 1]);
            let span = b.pos - a.pos;
            (a, b, if span > 0.0 { (t - a.pos) / span } else { 0.0 })
        };
        let mut out = [0.0; 3];
        for (k, channel) in out.iter_mut().enumerate() {
            let ca = f32::from(a.color[k]) / 255.0;
            let cb = f32::from(b.color[k]) / 255.0;
            *channel = ca + (cb - ca) * u;
        }
        out
    }

    /// `n` evenly spaced samples, as RGBA with alpha 1, for upload to the GPU.
    pub fn bake(&self, n: usize) -> Vec<[f32; 4]> {
        (0..n)
            .map(|i| {
                let [r, g, b] = self.sample(i as f32 / n as f32);
                [r, g, b, 1.0]
            })
            .collect()
    }
}

impl Default for Gradient {
    fn default() -> Self {
        Self::forge()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(c: [u8; 3]) -> [f32; 3] {
        c.map(|v| f32::from(v) / 255.0)
    }

    #[test]
    fn rejects_bad_stops() {
        let s = |pos| Stop {
            pos,
            color: [0, 0, 0],
        };
        assert_eq!(Gradient::new(vec![s(0.0)]), Err(GradientError::TooFewStops));
        assert_eq!(
            Gradient::new(vec![s(0.5), s(0.2)]),
            Err(GradientError::BadPositions)
        );
        assert_eq!(
            Gradient::new(vec![s(0.0), s(1.5)]),
            Err(GradientError::BadPositions)
        );
    }

    fn assert_close(a: [f32; 3], b: [f32; 3]) {
        assert!(
            a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5),
            "{a:?} != {b:?}"
        );
    }

    #[test]
    fn hits_stops_and_wraps() {
        let g = Gradient::forge();
        assert_eq!(g.sample(0.0), rgb([8, 10, 40]));
        assert_close(g.sample(0.42), rgb([245, 250, 255]));
        assert_close(g.sample(1.42), g.sample(0.42));
        assert_close(g.sample(-0.58), g.sample(0.42));
    }

    #[test]
    fn interpolates_between_stops() {
        let g = Gradient::new(vec![
            Stop {
                pos: 0.0,
                color: [0, 0, 0],
            },
            Stop {
                pos: 1.0,
                color: [255, 255, 255],
            },
        ])
        .unwrap();
        let mid = g.sample(0.5);
        assert!(mid.iter().all(|&v| (v - 0.5).abs() < 1e-6), "{mid:?}");
    }

    #[test]
    fn wraps_between_last_and_first_stop() {
        let g = Gradient::new(vec![
            Stop {
                pos: 0.25,
                color: [0, 0, 0],
            },
            Stop {
                pos: 0.75,
                color: [255, 255, 255],
            },
        ])
        .unwrap();
        // 0.0 sits halfway along the wrap segment 0.75 -> 1.25.
        let v = g.sample(0.0);
        assert!(v.iter().all(|&c| (c - 0.5).abs() < 1e-6), "{v:?}");
    }

    #[test]
    fn bake_has_requested_length_and_opaque_alpha() {
        let baked = Gradient::forge().bake(256);
        assert_eq!(baked.len(), 256);
        assert!(baked.iter().all(|c| c[3] == 1.0));
        assert_eq!(baked[0][..3], rgb([8, 10, 40]));
    }
}
