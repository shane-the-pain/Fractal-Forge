// SPDX-License-Identifier: GPL-3.0-or-later

//! Color gradients: stops on a looping `0..1` axis.

use std::fmt;

use crate::Blend;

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
/// Colors between stops blend in OKLab by default, which keeps gradients
/// perceptually even; [`Blend::Srgb`] blends channel by channel, as Fractint
/// did and as the built-in "Forge" gradient does to match the GUI mockup.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    stops: Vec<Stop>,
    blend: Blend,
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
        Ok(Self {
            stops,
            blend: Blend::Oklab,
        })
    }

    /// The same stops, blended with `blend`.
    pub fn with_blend(mut self, blend: Blend) -> Self {
        self.blend = blend;
        self
    }

    /// How colors between stops are blended.
    pub fn blend(&self) -> Blend {
        self.blend
    }

    /// Evenly spaced stops through `colors`, closing the loop back to the first.
    pub fn even(colors: &[[u8; 3]], blend: Blend) -> Result<Self, GradientError> {
        if colors.len() < 2 {
            return Err(GradientError::TooFewStops);
        }
        let n = colors.len();
        let mut stops: Vec<Stop> = colors
            .iter()
            .enumerate()
            .map(|(i, &color)| Stop {
                pos: i as f32 / n as f32,
                color,
            })
            .collect();
        stops.push(Stop {
            pos: 1.0,
            color: colors[0],
        });
        Ok(Self::new(stops)?.with_blend(blend))
    }

    /// The built-in gradients, by name, for the palette menu.
    pub fn presets() -> Vec<(&'static str, Gradient)> {
        let even = |c: &[[u8; 3]]| Self::even(c, Blend::Oklab).expect("valid preset");
        vec![
            ("Forge", Self::forge()),
            (
                "Ice",
                even(&[
                    [4, 8, 24],
                    [30, 80, 160],
                    [160, 220, 255],
                    [250, 252, 255],
                    [70, 130, 200],
                ]),
            ),
            (
                "Ember",
                even(&[
                    [10, 0, 0],
                    [120, 20, 0],
                    [240, 120, 10],
                    [255, 230, 150],
                    [150, 40, 10],
                ]),
            ),
            ("Grayscale", even(&[[0, 0, 0], [255, 255, 255]])),
            (
                "Spectrum",
                even(&[
                    [230, 60, 80],
                    [240, 170, 40],
                    [120, 200, 60],
                    [40, 180, 200],
                    [90, 90, 230],
                    [200, 70, 200],
                ]),
            ),
            (
                "Moss",
                even(&[[10, 20, 10], [60, 110, 40], [200, 210, 120], [90, 60, 30]]),
            ),
        ]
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
        Self::new(stops)
            .expect("built-in gradient is valid")
            .with_blend(Blend::Srgb)
    }

    /// The stops.
    pub fn stops(&self) -> &[Stop] {
        &self.stops
    }

    /// Color at `t` (wrapped into `0..1`) as 8-bit sRGB.
    pub fn sample_rgb8(&self, t: f32) -> [u8; 3] {
        let (a, b, u) = self.segment(t);
        self.blend.mix(a.color, b.color, u)
    }

    /// Color at `t` (wrapped into `0..1`), sRGB-encoded channels in `0.0..=1.0`.
    pub fn sample(&self, t: f32) -> [f32; 3] {
        let (a, b, u) = self.segment(t);
        if self.blend == Blend::Oklab {
            return self.sample_rgb8(t).map(|v| f32::from(v) / 255.0);
        }
        let mut out = [0.0; 3];
        for (k, channel) in out.iter_mut().enumerate() {
            let ca = f32::from(a.color[k]) / 255.0;
            let cb = f32::from(b.color[k]) / 255.0;
            *channel = ca + (cb - ca) * u;
        }
        out
    }

    /// The two stops around `t` and how far along from the first one it is.
    fn segment(&self, t: f32) -> (Stop, Stop, f32) {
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
        (a, b, u)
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
        .unwrap()
        .with_blend(Blend::Srgb);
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
        .unwrap()
        .with_blend(Blend::Srgb);
        // 0.0 sits halfway along the wrap segment 0.75 -> 1.25.
        let v = g.sample(0.0);
        assert!(v.iter().all(|&c| (c - 0.5).abs() < 1e-6), "{v:?}");
    }

    #[test]
    fn presets_are_valid_and_loop() {
        for (name, g) in Gradient::presets() {
            assert!(g.stops().len() >= 2, "{name}");
            assert_eq!(g.sample_rgb8(0.0), g.sample_rgb8(1.0), "{name}");
        }
        let even = Gradient::even(&[[0, 0, 0], [255, 255, 255]], Blend::Srgb).unwrap();
        assert_eq!(even.sample_rgb8(0.5), [255, 255, 255]);
        assert_eq!(even.sample_rgb8(0.25), [128, 128, 128]);
        assert!(Gradient::even(&[[1, 2, 3]], Blend::Oklab).is_err());
    }

    #[test]
    fn bake_has_requested_length_and_opaque_alpha() {
        let baked = Gradient::forge().bake(256);
        assert_eq!(baked.len(), 256);
        assert!(baked.iter().all(|c| c[3] == 1.0));
        assert_eq!(baked[0][..3], rgb([8, 10, 40]));
    }
}
