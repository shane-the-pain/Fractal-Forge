// SPDX-License-Identifier: GPL-3.0-or-later

//! sRGB, linear sRGB, OKLab and OKLCH conversions.
//!
//! OKLab (Björn Ottosson, 2020) is a perceptual color space: equal steps look
//! about equally large, so gradients blended in it stay even and hues do not
//! muddy in the middle. The matrices are the published ones.

/// sRGB transfer function: encoded channel (`0..=1`) to linear light.
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Inverse sRGB transfer function: linear light to an encoded channel.
pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Linear sRGB to OKLab `[L, a, b]`.
pub fn linear_srgb_to_oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = 0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// OKLab `[L, a, b]` to linear sRGB (may fall outside `0..=1`).
pub fn oklab_to_linear_srgb([l, a, b]: [f32; 3]) -> [f32; 3] {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3,
        -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3,
    ]
}

/// 8-bit sRGB to OKLab.
pub fn rgb8_to_oklab(c: [u8; 3]) -> [f32; 3] {
    linear_srgb_to_oklab(c.map(|v| srgb_to_linear(f32::from(v) / 255.0)))
}

/// OKLab to 8-bit sRGB, clipping out-of-gamut colors per channel.
pub fn oklab_to_rgb8(lab: [f32; 3]) -> [u8; 3] {
    oklab_to_linear_srgb(lab).map(|v| crate::to_u8(linear_to_srgb(v.clamp(0.0, 1.0))))
}

/// OKLab to OKLCH `[L, C, h]`, with the hue `h` in degrees `0..360`.
pub fn oklab_to_oklch([l, a, b]: [f32; 3]) -> [f32; 3] {
    let c = (a * a + b * b).sqrt();
    let h = b.atan2(a).to_degrees();
    [l, c, if h < 0.0 { h + 360.0 } else { h }]
}

/// OKLCH `[L, C, h°]` to OKLab.
pub fn oklch_to_oklab([l, c, h]: [f32; 3]) -> [f32; 3] {
    let (s, co) = h.to_radians().sin_cos();
    [l, c * co, c * s]
}

/// Blends two 8-bit sRGB colors in OKLab; `t = 0` gives `a`, `t = 1` gives `b`.
pub fn mix_oklab(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let (la, lb) = (rgb8_to_oklab(a), rgb8_to_oklab(b));
    oklab_to_rgb8(std::array::from_fn(|k| la[k] + (lb[k] - la[k]) * t))
}

/// Blends two 8-bit sRGB colors channel by channel in sRGB-encoded space.
pub fn mix_srgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|k| {
        let (x, y) = (f32::from(a[k]), f32::from(b[k]));
        (x + (y - x) * t).round().clamp(0.0, 255.0) as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_functions_invert() {
        for i in 0..=255u8 {
            let v = f32::from(i) / 255.0;
            assert!((linear_to_srgb(srgb_to_linear(v)) - v).abs() < 1e-5);
        }
    }

    #[test]
    fn known_oklab_values() {
        // White is L = 1, a = b = 0; black is all zero.
        let w = rgb8_to_oklab([255, 255, 255]);
        assert!((w[0] - 1.0).abs() < 1e-3 && w[1].abs() < 1e-3 && w[2].abs() < 1e-3);
        assert_eq!(rgb8_to_oklab([0, 0, 0]), [0.0, 0.0, 0.0]);
        // Published value for sRGB red: L 0.62796, a 0.22486, b 0.12585.
        let r = rgb8_to_oklab([255, 0, 0]);
        assert!((r[0] - 0.627_96).abs() < 1e-3, "{r:?}");
        assert!((r[1] - 0.224_86).abs() < 1e-3, "{r:?}");
        assert!((r[2] - 0.125_85).abs() < 1e-3, "{r:?}");
    }

    #[test]
    fn round_trips_every_gray_and_primary() {
        for c in [
            [0, 0, 0],
            [255, 255, 255],
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [12, 200, 99],
            [128, 128, 128],
        ] {
            assert_eq!(oklab_to_rgb8(rgb8_to_oklab(c)), c);
            let lch = oklab_to_oklch(rgb8_to_oklab(c));
            assert_eq!(oklab_to_rgb8(oklch_to_oklab(lch)), c);
        }
    }

    #[test]
    fn mixes_hit_the_ends() {
        let (a, b) = ([10, 20, 30], [200, 100, 0]);
        assert_eq!(mix_oklab(a, b, 0.0), a);
        assert_eq!(mix_oklab(a, b, 1.0), b);
        assert_eq!(mix_srgb(a, b, 0.5), [105, 60, 15]);
        // The perceptual middle of black and white is darker than the sRGB one.
        let mid = mix_oklab([0, 0, 0], [255, 255, 255], 0.5);
        assert!(mid[0] == mid[1] && mid[1] == mid[2], "{mid:?}");
        assert!((90..110).contains(&mid[0]), "{mid:?}");
    }
}
