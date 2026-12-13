// SPDX-License-Identifier: GPL-3.0-or-later

//! Palettes: the list of colors the color pass indexes.
//!
//! A classic `.map` is a palette of 256 entries. Gradients are baked into a
//! palette of up to [`Palette::MAX_LEN`] entries. The editing tools here work
//! on inclusive index ranges, like Fractint's palette editor.

use std::ops::RangeInclusive;

use crate::oklab::{mix_oklab, mix_srgb, oklab_to_rgb8, oklch_to_oklab};
use crate::Gradient;

/// How colors between two stops are blended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    /// Perceptually even, in OKLab (the default for gradients).
    #[default]
    Oklab,
    /// Channel by channel in sRGB-encoded values, as Fractint did.
    Srgb,
}

impl Blend {
    /// Blends `a` to `b`.
    pub fn mix(self, a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
        match self {
            Blend::Oklab => mix_oklab(a, b, t),
            Blend::Srgb => mix_srgb(a, b, t),
        }
    }
}

/// What a randomized palette looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RandomStyle {
    /// A smooth gradient through a few random colors.
    #[default]
    Smooth,
    /// Bands of solid random colors.
    Banded,
}

/// An ordered list of 8-bit sRGB colors, 1 to [`Palette::MAX_LEN`] entries.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Palette {
    colors: Vec<[u8; 3]>,
}

/// The 16 EGA colors that start the VGA palette, in 6-bit values.
const EGA: [[u8; 3]; 16] = [
    [0, 0, 0],
    [0, 0, 42],
    [0, 42, 0],
    [0, 42, 42],
    [42, 0, 0],
    [42, 0, 42],
    [42, 21, 0],
    [42, 42, 42],
    [21, 21, 21],
    [21, 21, 63],
    [21, 63, 21],
    [21, 63, 63],
    [63, 21, 21],
    [63, 21, 63],
    [63, 63, 21],
    [63, 63, 63],
];

/// The gray ramp at indices 16 to 31, in 6-bit values.
const GRAYS: [u8; 16] = [0, 5, 8, 11, 14, 17, 20, 24, 28, 32, 36, 40, 45, 50, 56, 63];

/// The VGA hue wheel's channel levels: per intensity (high, medium, low), per
/// saturation (high, medium, low), the five levels `v0..v4`.
const LEVELS: [[[u8; 5]; 3]; 3] = [
    [
        [0, 16, 31, 47, 63],
        [31, 39, 47, 55, 63],
        [45, 49, 54, 58, 63],
    ],
    [
        [0, 7, 14, 21, 28],
        [14, 17, 21, 24, 28],
        [20, 22, 24, 26, 28],
    ],
    [[0, 4, 8, 12, 16], [8, 10, 12, 14, 16], [11, 12, 13, 15, 16]],
];

/// The 24 hues as indices into a level list: blue, through magenta, red,
/// yellow, green and cyan, back towards blue.
const HUES: [[usize; 3]; 24] = [
    [0, 0, 4],
    [1, 0, 4],
    [2, 0, 4],
    [3, 0, 4],
    [4, 0, 4],
    [4, 0, 3],
    [4, 0, 2],
    [4, 0, 1],
    [4, 0, 0],
    [4, 1, 0],
    [4, 2, 0],
    [4, 3, 0],
    [4, 4, 0],
    [3, 4, 0],
    [2, 4, 0],
    [1, 4, 0],
    [0, 4, 0],
    [0, 4, 1],
    [0, 4, 2],
    [0, 4, 3],
    [0, 4, 4],
    [0, 3, 4],
    [0, 2, 4],
    [0, 1, 4],
];

pub use ff_core::coloring::{eight_to_six, six_to_eight};

/// A small deterministic generator (xorshift64*), so random palettes can be
/// reproduced from a seed.
#[derive(Clone, Debug)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `0..1`.
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

impl Palette {
    /// The most entries a palette can have.
    pub const MAX_LEN: usize = 4096;

    /// Builds a palette; an empty list becomes one black entry and a longer
    /// one than [`Palette::MAX_LEN`] is cut.
    pub fn new(mut colors: Vec<[u8; 3]>) -> Self {
        if colors.is_empty() {
            colors.push([0, 0, 0]);
        }
        colors.truncate(Self::MAX_LEN);
        Self { colors }
    }

    /// The default VGA palette that Fractint starts with: 16 EGA colors, a
    /// gray ramp, a 24-hue wheel at three intensities and three saturations,
    /// and eight blacks.
    pub fn vga() -> Self {
        let mut six: Vec<[u8; 3]> = Vec::with_capacity(256);
        six.extend_from_slice(&EGA);
        six.extend(GRAYS.iter().map(|&g| [g, g, g]));
        for intensity in &LEVELS {
            for levels in intensity {
                for hue in &HUES {
                    six.push(hue.map(|i| levels[i]));
                }
            }
        }
        six.resize(256, [0, 0, 0]);
        Self::new(six.iter().map(|c| c.map(six_to_eight)).collect())
    }

    /// `n` evenly spaced samples of `gradient`, blended as it says.
    pub fn from_gradient(gradient: &Gradient, n: usize) -> Self {
        let n = n.clamp(1, Self::MAX_LEN);
        Self::new(
            (0..n)
                .map(|i| gradient.sample_rgb8(i as f32 / n as f32))
                .collect(),
        )
    }

    /// A random palette of `len` entries from `seed`.
    pub fn random(seed: u64, style: RandomStyle, len: usize) -> Self {
        let len = len.clamp(2, Self::MAX_LEN);
        let mut rng = Rng::new(seed);
        // Random hues at a pleasant lightness and chroma, in OKLCH.
        let color = |rng: &mut Rng| {
            let l = 0.35 + 0.55 * rng.unit();
            let c = 0.04 + 0.14 * rng.unit();
            let h = 360.0 * rng.unit();
            oklab_to_rgb8(oklch_to_oklab([l, c, h]))
        };
        match style {
            RandomStyle::Smooth => {
                let stops = 3 + (rng.next() % 5) as usize;
                let keys: Vec<[u8; 3]> = (0..stops).map(|_| color(&mut rng)).collect();
                let colors = (0..len)
                    .map(|i| {
                        let pos = i as f32 * stops as f32 / len as f32;
                        let k = pos.floor() as usize % stops;
                        let next = (k + 1) % stops;
                        Blend::Oklab.mix(keys[k], keys[next], pos.fract())
                    })
                    .collect();
                Self::new(colors)
            }
            RandomStyle::Banded => {
                let band = (len / 32).max(1);
                let mut colors = Vec::with_capacity(len);
                while colors.len() < len {
                    let c = color(&mut rng);
                    colors.extend(std::iter::repeat_n(c, band.min(len - colors.len())));
                }
                Self::new(colors)
            }
        }
    }

    /// The colors.
    pub fn colors(&self) -> &[[u8; 3]] {
        &self.colors
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.colors.len()
    }

    /// Always false: a palette has at least one entry.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Entry `i`, wrapping.
    pub fn get(&self, i: usize) -> [u8; 3] {
        self.colors[i % self.colors.len()]
    }

    /// Sets entry `i`, if it exists.
    pub fn set(&mut self, i: usize, color: [u8; 3]) {
        if let Some(c) = self.colors.get_mut(i) {
            *c = color;
        }
    }

    /// The palette stretched (or shrunk) to `n` entries by interpolating
    /// between neighbours in sRGB, the way short `.map` files are stretched.
    pub fn resized(&self, n: usize) -> Self {
        let n = n.clamp(1, Self::MAX_LEN);
        let len = self.colors.len();
        if n == len {
            return self.clone();
        }
        if len == 1 || n == 1 {
            return Self::new(vec![self.colors[0]; n]);
        }
        let colors = (0..n)
            .map(|i| {
                let pos = i as f32 * (len - 1) as f32 / (n - 1) as f32;
                let k = (pos.floor() as usize).min(len - 2);
                Blend::Srgb.mix(self.colors[k], self.colors[k + 1], pos - k as f32)
            })
            .collect();
        Self::new(colors)
    }

    /// RGBA floats (sRGB-encoded, alpha 1) for upload to the GPU.
    pub fn to_gpu(&self) -> Vec<[f32; 4]> {
        self.colors
            .iter()
            .map(|c| {
                let [r, g, b] = c.map(|v| f32::from(v) / 255.0);
                [r, g, b, 1.0]
            })
            .collect()
    }

    fn clamp_range(&self, range: RangeInclusive<usize>) -> Option<RangeInclusive<usize>> {
        let last = self.colors.len() - 1;
        let (a, b) = (*range.start().min(&last), *range.end().min(&last));
        (a <= b).then_some(a..=b)
    }

    /// Reverses the order of the entries in `range`.
    pub fn reverse(&mut self, range: RangeInclusive<usize>) {
        if let Some(r) = self.clamp_range(range) {
            self.colors[r].reverse();
        }
    }

    /// Replaces each color in `range` by its complement.
    pub fn invert(&mut self, range: RangeInclusive<usize>) {
        if let Some(r) = self.clamp_range(range) {
            for c in &mut self.colors[r] {
                *c = c.map(|v| 255 - v);
            }
        }
    }

    /// Rotates the entries in `range` by `by` places (positive moves colors to
    /// higher indices).
    pub fn rotate(&mut self, range: RangeInclusive<usize>, by: i64) {
        if let Some(r) = self.clamp_range(range) {
            let slice = &mut self.colors[r];
            let shift = by.rem_euclid(slice.len() as i64) as usize;
            slice.rotate_right(shift);
        }
    }

    /// Replaces the inside of `range` by a ramp from its first to its last color.
    pub fn interpolate(&mut self, range: RangeInclusive<usize>, blend: Blend) {
        if let Some(r) = self.clamp_range(range) {
            let (a, b) = (*r.start(), *r.end());
            if b - a < 2 {
                return;
            }
            let (ca, cb) = (self.colors[a], self.colors[b]);
            let span = (b - a) as f32;
            for (k, c) in self.colors[a + 1..b].iter_mut().enumerate() {
                *c = blend.mix(ca, cb, (k + 1) as f32 / span);
            }
        }
    }

    /// Applies a gamma curve to the colors in `range` (`gamma > 1` darkens).
    pub fn gamma(&mut self, range: RangeInclusive<usize>, gamma: f32) {
        if !(gamma.is_finite() && gamma > 0.0) {
            return;
        }
        if let Some(r) = self.clamp_range(range) {
            for c in &mut self.colors[r] {
                *c = c.map(|v| crate::to_u8((f32::from(v) / 255.0).powf(gamma)));
            }
        }
    }
}

impl Default for Palette {
    /// The default gradient, baked to 1024 entries.
    fn default() -> Self {
        Self::from_gradient(&Gradient::forge(), 1024)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vga_palette_spot_checks() {
        let p = Palette::vga();
        assert_eq!(p.len(), 256);
        assert_eq!(p.get(0), [0, 0, 0]);
        assert_eq!(p.get(1), [0, 0, 170]);
        assert_eq!(p.get(6), [170, 85, 0]);
        assert_eq!(p.get(15), [255, 255, 255]);
        assert_eq!(p.get(16), [0, 0, 0]);
        assert_eq!(p.get(31), [255, 255, 255]);
        // The hue wheel starts at pure blue, then reaches red and green.
        assert_eq!(p.get(32), [0, 0, 255]);
        assert_eq!(p.get(40), [255, 0, 0]);
        assert_eq!(p.get(48), [0, 255, 0]);
        // Low-intensity, low-saturation block, then the eight blacks.
        assert_eq!(p.get(247), [45, 49, 65]);
        assert!((248..256).all(|i| p.get(i) == [0, 0, 0]));
    }

    #[test]
    fn six_and_eight_bit_values_round_trip() {
        for v in 0..64u8 {
            assert_eq!(eight_to_six(six_to_eight(v)), v);
        }
        assert_eq!(six_to_eight(63), 255);
        assert_eq!(six_to_eight(42), 170);
    }

    #[test]
    fn resize_stretches_like_a_short_map_file() {
        let p = Palette::new(vec![[0, 0, 0], [255, 255, 255]]);
        let big = p.resized(256);
        assert_eq!(big.len(), 256);
        assert_eq!(big.get(0), [0, 0, 0]);
        assert_eq!(big.get(255), [255, 255, 255]);
        assert_eq!(big.get(128), [128, 128, 128]);
        assert_eq!(Palette::vga().resized(256), Palette::vga());
    }

    #[test]
    fn range_tools() {
        let mut p = Palette::new((0..8u8).map(|i| [i, i, i]).collect());
        p.reverse(2..=4);
        assert_eq!(p.get(2), [4, 4, 4]);
        assert_eq!(p.get(4), [2, 2, 2]);
        p.reverse(2..=4);
        p.rotate(0..=7, 1);
        assert_eq!(p.get(0), [7, 7, 7]);
        assert_eq!(p.get(1), [0, 0, 0]);
        p.rotate(0..=7, -1);
        assert_eq!(p.get(0), [0, 0, 0]);
        p.invert(7..=100);
        assert_eq!(p.get(7), [248, 248, 248]);
        p.set(0, [0, 0, 0]);
        p.set(4, [200, 100, 0]);
        p.interpolate(0..=4, Blend::Srgb);
        assert_eq!(p.get(2), [100, 50, 0]);
        p.gamma(0..=7, 1.0);
        assert_eq!(p.get(2), [100, 50, 0]);
        // Ranges are clipped to the palette.
        p.reverse(6..=900);
        assert_eq!(p.get(6), [248, 248, 248]);
    }

    #[test]
    fn random_palettes_are_reproducible() {
        let a = Palette::random(7, RandomStyle::Smooth, 256);
        assert_eq!(a, Palette::random(7, RandomStyle::Smooth, 256));
        assert_ne!(a, Palette::random(8, RandomStyle::Smooth, 256));
        let b = Palette::random(7, RandomStyle::Banded, 256);
        assert_eq!(b.len(), 256);
        assert_eq!(b.get(0), b.get(7));
    }

    #[test]
    fn sizes_are_bounded() {
        assert_eq!(Palette::new(Vec::new()).len(), 1);
        assert_eq!(Palette::new(vec![[1, 2, 3]; 5000]).len(), Palette::MAX_LEN);
        assert_eq!(Palette::from_gradient(&Gradient::forge(), 9999).len(), 4096);
        assert_eq!(Palette::default().len(), 1024);
        assert_eq!(Palette::default().get(0), [8, 10, 40]);
    }
}
