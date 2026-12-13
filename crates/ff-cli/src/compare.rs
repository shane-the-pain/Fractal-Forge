// SPDX-License-Identifier: GPL-3.0-or-later

//! Image comparison for golden-image tests.
//!
//! GPUs differ in the last bits of f32 arithmetic (fused multiply-add, fast-math),
//! and chaotic orbits amplify that near the set boundary, so golden images are
//! compared perceptually, not bit for bit (SPEC.md, "Testing").

use image::RgbaImage;

/// How similar two images are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Comparison {
    /// Mean structural similarity of the luma channels, `1.0` for identical images.
    pub ssim: f64,
    /// Mean absolute difference per RGB channel, in 0..255 units.
    pub mean_abs_diff: f64,
    /// Fraction of pixels where some channel differs by more than 16/255.
    pub fraction_differing: f64,
}

/// Compares two images of the same size.
///
/// # Errors
///
/// If the sizes differ.
pub fn compare(a: &RgbaImage, b: &RgbaImage) -> Result<Comparison, String> {
    if a.dimensions() != b.dimensions() {
        return Err(format!(
            "size mismatch: {:?} vs {:?}",
            a.dimensions(),
            b.dimensions()
        ));
    }
    let (w, h) = a.dimensions();
    let mut abs_sum = 0u64;
    let mut differing = 0u64;
    for (pa, pb) in a.pixels().zip(b.pixels()) {
        let mut worst = 0u8;
        for k in 0..3 {
            let d = pa[k].abs_diff(pb[k]);
            abs_sum += u64::from(d);
            worst = worst.max(d);
        }
        if worst > 16 {
            differing += 1;
        }
    }
    let pixels = (u64::from(w) * u64::from(h)).max(1) as f64;
    Ok(Comparison {
        ssim: ssim(&luma(a), &luma(b), w as usize, h as usize),
        mean_abs_diff: abs_sum as f64 / (pixels * 3.0),
        fraction_differing: differing as f64 / pixels,
    })
}

/// Rec. 709 luma of the sRGB-encoded values, 0..255.
pub fn luma(img: &RgbaImage) -> Vec<f64> {
    img.pixels()
        .map(|p| 0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2]))
        .collect()
}

/// Mean SSIM over 8×8 windows with a stride of 4 (Wang et al. 2004, uniform window).
///
/// Images smaller than one window are compared as a single window.
pub fn ssim(a: &[f64], b: &[f64], width: usize, height: usize) -> f64 {
    const C1: f64 = (0.01 * 255.0) * (0.01 * 255.0);
    const C2: f64 = (0.03 * 255.0) * (0.03 * 255.0);
    const WIN: usize = 8;
    const STRIDE: usize = 4;
    assert_eq!(a.len(), width * height);
    assert_eq!(b.len(), width * height);
    if width == 0 || height == 0 {
        return 1.0;
    }
    let win_w = WIN.min(width);
    let win_h = WIN.min(height);
    let starts = |len: usize, win: usize| -> Vec<usize> {
        let mut v: Vec<usize> = (0..=len - win).step_by(STRIDE).collect();
        if v.last() != Some(&(len - win)) {
            v.push(len - win);
        }
        v
    };
    let (xs, ys) = (starts(width, win_w), starts(height, win_h));
    let n = (win_w * win_h) as f64;
    let mut total = 0.0;
    let mut count = 0usize;
    for &y0 in &ys {
        for &x0 in &xs {
            let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for y in y0..y0 + win_h {
                for x in x0..x0 + win_w {
                    let (va, vb) = (a[y * width + x], b[y * width + x]);
                    sa += va;
                    sb += vb;
                    saa += va * va;
                    sbb += vb * vb;
                    sab += va * vb;
                }
            }
            let (ma, mb) = (sa / n, sb / n);
            let var_a = (saa / n - ma * ma).max(0.0);
            let var_b = (sbb / n - mb * mb).max(0.0);
            let cov = sab / n - ma * mb;
            total += ((2.0 * ma * mb + C1) * (2.0 * cov + C2))
                / ((ma * ma + mb * mb + C1) * (var_a + var_b + C2));
            count += 1;
        }
    }
    total / count as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: u32, h: u32, shift: u8) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            let v = ((x * 7 + y * 3) % 256) as u8;
            image::Rgba([v.wrapping_add(shift), v / 2, 255 - v, 255])
        })
    }

    #[test]
    fn identical_images_score_one() {
        let img = gradient(37, 23, 0);
        let c = compare(&img, &img).unwrap();
        assert!((c.ssim - 1.0).abs() < 1e-12);
        assert_eq!(c.mean_abs_diff, 0.0);
        assert_eq!(c.fraction_differing, 0.0);
    }

    #[test]
    fn noise_lowers_ssim() {
        let a = gradient(64, 64, 0);
        let b = RgbaImage::from_fn(64, 64, |x, y| {
            let n = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) % 97;
            let p = a.get_pixel(x, y);
            image::Rgba([p[0].saturating_add(n as u8), p[1], p[2], 255])
        });
        let c = compare(&a, &b).unwrap();
        assert!(c.ssim < 0.95, "{c:?}");
        assert!(c.fraction_differing > 0.1);
    }

    #[test]
    fn tiny_images_and_size_mismatch() {
        let a = gradient(3, 2, 0);
        assert!((compare(&a, &a).unwrap().ssim - 1.0).abs() < 1e-12);
        assert!(compare(&a, &gradient(2, 3, 0)).is_err());
    }
}
