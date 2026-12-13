// SPDX-License-Identifier: GPL-3.0-or-later

//! Movies: zooms along a path of keyframed locations, and the timing of
//! color cycling. Encoding the frames is `ff_formats::video`'s job.
//!
//! A zoom changes magnification at a steady rate (its logarithm moves
//! linearly), which is what the eye reads as a steady zoom. While zooming in
//! towards the next keyframe, that keyframe's centre glides across the screen
//! at a steady pace and arrives in the middle as the magnification arrives;
//! zooming out is the same motion run backwards. A plain pan, at one
//! magnification, moves in a straight line. Centres keep every digit, so a
//! path can end as deep as a still image can.

use crate::bigfix::{frac_limbs_for, BigComplex};
use crate::view::{MAX_MAG, MIN_MAG};
use crate::View;

/// One location a zoom passes through.
#[derive(Clone, Debug, PartialEq)]
pub struct Keyframe {
    /// The image centre at full precision.
    pub center: BigComplex,
    /// Fractint magnification: `2 / height` of the 4:3 reference frame.
    pub mag: f64,
    /// Rotation in degrees.
    pub rotation: f64,
}

impl Keyframe {
    /// A keyframe at `center` (any precision) and `mag`, clamped to the
    /// magnifications a view allows.
    pub fn new(center: BigComplex, mag: f64, rotation: f64) -> Self {
        let mag = if mag.is_finite() && mag > 0.0 {
            mag.clamp(MIN_MAG, MAX_MAG)
        } else {
            1.0
        };
        let rotation = if rotation.is_finite() { rotation } else { 0.0 };
        Self {
            center,
            mag,
            rotation,
        }
    }

    /// A keyframe at a plain view.
    pub fn from_view(view: View) -> Self {
        let frac = frac_limbs_for(pixel_step_at(view.mag));
        Self::new(BigComplex::from_complex(view.center, frac), view.mag, 0.0)
    }
}

/// Where one frame of a movie looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    /// The image centre at full precision.
    pub center: BigComplex,
    /// Fractint magnification.
    pub mag: f64,
    /// Rotation in degrees.
    pub rotation: f64,
}

impl Shot {
    /// The nearest plain view (`f64` centre).
    pub fn view(&self) -> View {
        View {
            center: self.center.to_complex(),
            mag: self.mag,
        }
    }

    /// The centre as decimal text with every digit it holds.
    pub fn center_text(&self) -> [String; 2] {
        let digits = decimal_digits(self.center.frac_limbs());
        [
            self.center.re.to_decimal(digits),
            self.center.im.to_decimal(digits),
        ]
    }
}

/// Decimal places that carry every bit of `frac` fraction limbs.
fn decimal_digits(frac: usize) -> usize {
    (frac as f64 * 64.0 * std::f64::consts::LOG10_2).ceil() as usize + 2
}

/// A pixel at `mag` on an image up to 8K tall: the finest step a movie
/// frame can need, so centres carry enough digits for it.
fn pixel_step_at(mag: f64) -> f64 {
    2.0 / mag / 8192.0
}

/// A path through keyframes (see the module documentation).
#[derive(Clone, Debug)]
pub struct ZoomPath {
    keys: Vec<Keyframe>,
    /// Path time (0 to 1) at each keyframe.
    times: Vec<f64>,
    /// Fraction of the movie spent speeding up at the start, and again
    /// slowing down at the end.
    ease: f64,
}

/// How far apart two keyframes look: the zoom factor between them (in `e`
/// fold steps) plus the pan, in frame heights of the wider of the two. A
/// pan of one frame height takes as long as zooming by `e`.
fn distance(a: &Keyframe, b: &Keyframe) -> f64 {
    let zoom = (b.mag / a.mag).ln().abs();
    let frac = a.center.frac_limbs().max(b.center.frac_limbs());
    let d = b
        .center
        .with_frac(frac)
        .sub(&a.center.with_frac(frac))
        .to_fe();
    let pan = d.norm().to_f64() * a.mag.min(b.mag) * 0.5;
    let turn = (b.rotation - a.rotation).abs() / 90.0;
    let total = zoom + pan + turn;
    if total.is_finite() {
        total
    } else {
        0.0
    }
}

impl ZoomPath {
    /// A path through `keys` in order. Time is shared out by how far apart
    /// they look, so the motion keeps one pace; `ease` (0 to 0.5) is the
    /// fraction of the movie spent speeding up from rest at the start and
    /// slowing to rest at the end.
    pub fn new(keys: Vec<Keyframe>, ease: f64) -> Result<Self, String> {
        if keys.is_empty() {
            return Err("a movie needs at least one location".to_string());
        }
        let gaps: Vec<f64> = keys.windows(2).map(|w| distance(&w[0], &w[1])).collect();
        let total: f64 = gaps.iter().sum();
        let mut times = Vec::with_capacity(keys.len());
        let mut t = 0.0;
        times.push(0.0);
        for (i, gap) in gaps.iter().enumerate() {
            t += if total > 0.0 {
                gap / total
            } else {
                1.0 / gaps.len() as f64
            };
            // The last keyframe is at exactly 1.
            times.push(if i + 1 == gaps.len() { 1.0 } else { t });
        }
        let ease = if ease.is_finite() {
            ease.clamp(0.0, 0.5)
        } else {
            0.0
        };
        Ok(Self { keys, times, ease })
    }

    /// A path that stays at one location (for color cycling movies).
    pub fn still(key: Keyframe) -> Self {
        Self {
            keys: vec![key],
            times: vec![0.0],
            ease: 0.0,
        }
    }

    /// The keyframes.
    pub fn keyframes(&self) -> &[Keyframe] {
        &self.keys
    }

    /// Path time (0 to 1) at each keyframe.
    pub fn times(&self) -> &[f64] {
        &self.times
    }

    /// Whether every keyframe is the same location.
    pub fn is_still(&self) -> bool {
        self.keys.windows(2).all(|w| distance(&w[0], &w[1]) == 0.0)
    }

    /// Where the movie looks at time `t`, from 0 (first keyframe) to 1
    /// (last keyframe).
    pub fn at(&self, t: f64) -> Shot {
        let t = eased(
            if t.is_finite() {
                t.clamp(0.0, 1.0)
            } else {
                0.0
            },
            self.ease,
        );
        let last = self.keys.len() - 1;
        // The segment holding `t`: the last keyframe at or before it.
        let i = self.times[..last]
            .iter()
            .rposition(|&k| k <= t)
            .unwrap_or(0)
            .min(last.saturating_sub(1));
        if last == 0 {
            let k = &self.keys[0];
            return Shot {
                center: k.center.clone(),
                mag: k.mag,
                rotation: k.rotation,
            };
        }
        let span = self.times[i + 1] - self.times[i];
        let u = if span > 0.0 {
            ((t - self.times[i]) / span).clamp(0.0, 1.0)
        } else {
            1.0
        };
        between(&self.keys[i], &self.keys[i + 1], u)
    }
}

/// Path time for movie time `t` (both 0 to 1) when the first and last
/// `ease` of the movie speed up from rest and slow down to rest: the speed
/// ramps linearly there and holds steady in between.
pub fn eased(t: f64, ease: f64) -> f64 {
    let r = ease.clamp(0.0, 0.5);
    if r == 0.0 {
        return t;
    }
    let v = 1.0 / (1.0 - r);
    if t < r {
        v * t * t / (2.0 * r)
    } else if t > 1.0 - r {
        1.0 - v * (1.0 - t) * (1.0 - t) / (2.0 * r)
    } else {
        v * (t - r / 2.0)
    }
}

/// The shot a fraction `u` of the way from `a` to `b`.
fn between(a: &Keyframe, b: &Keyframe, u: f64) -> Shot {
    // The ends are exact, so the first and last frames match still images.
    if u <= 0.0 || u >= 1.0 {
        let k = if u <= 0.0 { a } else { b };
        return Shot {
            center: k.center.clone(),
            mag: k.mag,
            rotation: k.rotation,
        };
    }
    let mag = a.mag * (b.mag / a.mag).powf(u);
    let rotation = a.rotation + (b.rotation - a.rotation) * u;
    let frac = a
        .center
        .frac_limbs()
        .max(b.center.frac_limbs())
        .max(frac_limbs_for(pixel_step_at(mag)));
    let (ac, bc) = (a.center.with_frac(frac), b.center.with_frac(frac));
    let d = bc.sub(&ac).to_fe();
    let center = if b.mag >= a.mag {
        // Zooming in: `b`'s offset from the middle of the screen, in frame
        // heights, shrinks steadily to nothing.
        let k = (1.0 - u) * (a.mag / mag);
        bc.offset(d.scale(-k))
    } else {
        // Zooming out: `a` moves steadily away from the middle.
        let k = u * (b.mag / mag);
        ac.offset(d.scale(k))
    };
    Shot {
        center,
        mag,
        rotation,
    }
}

/// Number of frames in a movie of `seconds` at `fps`, at least one.
pub fn frame_count(seconds: f64, fps: u32) -> u32 {
    let n = (seconds * f64::from(fps)).round();
    if n.is_finite() && n >= 1.0 {
        n.min(f64::from(u32::MAX)) as u32
    } else {
        1
    }
}

/// Path time (0 to 1) of frame `i` of `n`: the first frame shows the first
/// keyframe and the last frame the last one.
pub fn frame_time(i: u32, n: u32) -> f64 {
    if n <= 1 {
        0.0
    } else {
        f64::from(i.min(n - 1)) / f64::from(n - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Complex;

    fn key(x: f64, y: f64, mag: f64) -> Keyframe {
        Keyframe::from_view(View {
            center: Complex::new(x, y),
            mag,
        })
    }

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol * b.abs().max(1e-300)
    }

    #[test]
    fn a_path_starts_and_ends_on_its_keyframes() {
        let path = ZoomPath::new(vec![key(-0.5, 0.0, 0.667), key(-0.75, 0.1, 1e6)], 0.1).unwrap();
        let start = path.at(0.0);
        let end = path.at(1.0);
        assert_eq!(start.view().center, Complex::new(-0.5, 0.0));
        assert!(close(start.mag, 0.667, 1e-12));
        let c = end.view().center;
        assert!((c.re + 0.75).abs() < 1e-15 && (c.im - 0.1).abs() < 1e-15);
        assert!(close(end.mag, 1e6, 1e-12));
    }

    #[test]
    fn magnification_moves_at_a_steady_rate() {
        let path = ZoomPath::new(vec![key(0.0, 0.0, 1.0), key(0.0, 0.0, 1e8)], 0.0).unwrap();
        for i in 0..=8 {
            let t = f64::from(i) / 8.0;
            assert!(close(path.at(t).mag, 10f64.powi(i), 1e-9), "t = {t}");
        }
    }

    #[test]
    fn the_target_glides_to_the_middle_while_zooming_in() {
        // The target starts half a frame height right of the centre.
        let (a, b) = (key(0.0, 0.0, 1.0), key(1.0, 0.0, 1e6));
        let path = ZoomPath::new(vec![a, b], 0.0).unwrap();
        for i in 0..=10 {
            let t = f64::from(i) / 10.0;
            let shot = path.at(t);
            // Offset of the target from the centre, in frame heights.
            let offset = (1.0 - shot.view().center.re) * shot.mag / 2.0;
            assert!((offset - 0.5 * (1.0 - t)).abs() < 1e-9, "t = {t}: {offset}");
        }
    }

    #[test]
    fn zooming_out_is_zooming_in_backwards() {
        let (a, b) = (key(0.0, 0.0, 1.0), key(1.0, 0.5, 1e6));
        let fwd = ZoomPath::new(vec![a.clone(), b.clone()], 0.0).unwrap();
        let back = ZoomPath::new(vec![b, a], 0.0).unwrap();
        for i in 0..=10 {
            let t = f64::from(i) / 10.0;
            let (f, r) = (fwd.at(t), back.at(1.0 - t));
            assert!(close(f.mag, r.mag, 1e-9));
            let (fc, rc) = (f.view().center, r.view().center);
            assert!((fc - rc).norm() < 1e-12, "t = {t}");
        }
    }

    #[test]
    fn a_pan_is_a_straight_line() {
        let path = ZoomPath::new(vec![key(0.0, 0.0, 2.0), key(1.0, -1.0, 2.0)], 0.0).unwrap();
        let mid = path.at(0.25).view();
        assert!((mid.center - Complex::new(0.25, -0.25)).norm() < 1e-12);
        assert!(close(mid.mag, 2.0, 1e-12));
    }

    #[test]
    fn deep_centres_keep_their_digits() {
        // Two points 1e-61 apart, zooming from 1e58 to 1e62.
        let frac = frac_limbs_for(1e-70);
        let a = BigComplex::parse("1.25", "0.1", frac).unwrap();
        let b = BigComplex::parse(&format!("1.25{}1", "0".repeat(58)), "0.1", frac).unwrap();
        let path = ZoomPath::new(
            vec![
                Keyframe::new(a, 1e58, 0.0),
                Keyframe::new(b.clone(), 1e62, 0.0),
            ],
            0.0,
        )
        .unwrap();
        assert_eq!(path.at(1.0).center.with_frac(frac), b);
        let mid = path.at(0.5);
        assert!(close(mid.mag, 1e60, 1e-9));
        let text = mid.center_text();
        assert!(
            text[0].starts_with(&format!("1.25{}", "0".repeat(56))),
            "{}",
            text[0]
        );
        // The text holds the centre far below the pixel size (2e-64 here).
        let reread = BigComplex::parse(&text[0], &text[1], frac).unwrap();
        let error = reread
            .sub(&mid.center.with_frac(frac))
            .to_fe()
            .norm()
            .to_f64();
        assert!(error < 1e-70, "{error}");
        // Halfway, the target is half its starting offset from the middle:
        // 1e-61 / (2 / 1e58) = 5e-4 frame heights at the start.
        let d = b.sub(&mid.center.with_frac(frac)).to_fe().to_complex().re;
        let offset = d * mid.mag / 2.0;
        assert!((offset / 5e-4 - 0.5).abs() < 1e-9, "{offset}");
    }

    #[test]
    fn time_is_shared_by_distance() {
        // A zoom by 1e4 then by 1e2: two thirds of the time, then one third.
        let path = ZoomPath::new(
            vec![key(0.0, 0.0, 1.0), key(0.0, 0.0, 1e4), key(0.0, 0.0, 1e6)],
            0.0,
        )
        .unwrap();
        assert!((path.times()[1] - 2.0 / 3.0).abs() < 1e-12);
        assert!(close(path.at(2.0 / 3.0).mag, 1e4, 1e-9));
        // Identical keyframes share the time evenly instead of dividing by zero.
        let still = ZoomPath::new(vec![key(0.0, 0.0, 1.0), key(0.0, 0.0, 1.0)], 0.1).unwrap();
        assert!(still.is_still());
        assert!(close(still.at(0.5).mag, 1.0, 1e-12));
    }

    #[test]
    fn easing_starts_and_stops_at_rest() {
        let r = 0.1;
        assert_eq!(eased(0.0, r), 0.0);
        assert!((eased(1.0, r) - 1.0).abs() < 1e-12);
        assert!((eased(0.5, r) - 0.5).abs() < 1e-12);
        // Monotonic and continuous.
        let mut last = 0.0;
        for i in 1..=1000 {
            let t = f64::from(i) / 1000.0;
            let e = eased(t, r);
            assert!(e >= last && e - last < 0.002, "t = {t}");
            last = e;
        }
        // Slow at the very start, then a steady pace.
        assert!(eased(0.01, r) < 0.001);
        let pace = (eased(0.6, r) - eased(0.4, r)) / 0.2;
        assert!((pace - 1.0 / 0.9).abs() < 1e-12);
        assert_eq!(eased(0.3, 0.0), 0.3);
    }

    #[test]
    fn frames_cover_the_path() {
        assert_eq!(frame_count(30.0, 30), 900);
        assert_eq!(frame_count(0.0, 30), 1);
        assert_eq!(frame_count(f64::NAN, 30), 1);
        assert_eq!(frame_time(0, 900), 0.0);
        assert_eq!(frame_time(899, 900), 1.0);
        assert_eq!(frame_time(0, 1), 0.0);
    }

    #[test]
    fn bad_input_is_tamed() {
        assert!(ZoomPath::new(Vec::new(), 0.0).is_err());
        let k = Keyframe::new(BigComplex::zero(1), f64::NAN, f64::INFINITY);
        assert_eq!((k.mag, k.rotation), (1.0, 0.0));
        let path = ZoomPath::new(vec![k], f64::NAN).unwrap();
        assert_eq!(path.at(f64::NAN).mag, 1.0);
        assert!(path.is_still());
    }
}
