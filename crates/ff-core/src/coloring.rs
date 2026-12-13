// SPDX-License-Identifier: GPL-3.0-or-later

//! Fractint's inside and outside coloring modes (`inside=` and `outside=` in
//! `.par` files), and what each needs the iterate pass to record.
//!
//! The color pass turns records into colors; most modes only need the final
//! `z` of an orbit, but a few follow the whole orbit (the minimum of `|z|`, the
//! distance travelled, a cycle) and so change what the iterate pass computes.

use std::fmt;

/// Fractint's default `proximity=` (`closeprox`), used by `epscross` and `fmod`.
pub const DEFAULT_PROXIMITY: f64 = 0.01;

/// The color index range of a classic palette.
pub const CLASSIC_COLORS: u32 = 256;

/// How escaped pixels are colored (`outside=`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OutsideMode {
    /// The iteration count (Fractint's default).
    #[default]
    Iter,
    /// Count plus the real part of the final `z`.
    Real,
    /// Count plus the imaginary part of the final `z`.
    Imag,
    /// Count times real over imaginary part of the final `z`.
    Mult,
    /// Count plus the sum of the parts of the final `z`.
    Summ,
    /// The angle of the final `z`.
    Atan,
    /// How close the orbit came to the bailout test's origin, against `proximity`.
    Fmod,
    /// Total distance travelled by the orbit.
    Tdis,
    /// One fixed palette index for every escaped pixel.
    Color(u8),
}

/// How inside pixels are colored (`inside=`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InsideMode {
    /// One fixed palette index (Fractint's default is 1).
    Color(u8),
    /// The iteration limit, as a color index.
    MaxIter,
    /// `|z|²` of the final `z`.
    Zmag,
    /// The smallest `|z|` the orbit reached ("Beauty of Fractals" p. 60).
    Bof60,
    /// The iteration at which the orbit came closest to 0 (BoF p. 61).
    Bof61,
    /// Whether the orbit came within `proximity` of an axis (stops it there).
    EpsCross,
    /// Star trails: the first 16 iterations compared by their slope.
    StarTrail,
    /// The length of the cycle the orbit falls into.
    Period,
    /// How close the orbit came to the bailout test's origin, against `proximity`.
    Fmod,
    /// The angle of the final `z`.
    Atan,
}

impl Default for InsideMode {
    fn default() -> Self {
        InsideMode::Color(1)
    }
}

/// What the iterate pass records about an orbit that stays inside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InsideTrack {
    /// The final `z`.
    #[default]
    FinalZ,
    /// The smallest `|z|²` and the iteration after which it was reached.
    MinOrbit,
    /// Stop at the first iterate within `proximity` of an axis: 1 for the
    /// imaginary axis (`|re z|` small), 2 for the real axis, 0 if never.
    AxisCross,
    /// Run 16 iterations without a bailout and record which iterate's slope
    /// first matches the first one's.
    StarTrail,
    /// Detect a cycle (Fractint's periodicity check) and record its length.
    Period,
    /// The last value under `proximity` of the bailout test's measure.
    Proximity,
}

/// What the iterate pass records about an orbit that escapes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OutsideTrack {
    /// `z` when it escaped.
    #[default]
    FinalZ,
    /// The total distance travelled.
    Distance,
    /// The last value under `proximity` of the bailout test's measure.
    Proximity,
}

impl OutsideMode {
    /// Every named mode, for menus.
    pub const NAMED: [OutsideMode; 8] = [
        OutsideMode::Iter,
        OutsideMode::Real,
        OutsideMode::Imag,
        OutsideMode::Mult,
        OutsideMode::Summ,
        OutsideMode::Atan,
        OutsideMode::Fmod,
        OutsideMode::Tdis,
    ];

    /// Reads an `outside=` value: a mode name or a color index 0 to 255.
    pub fn from_par(value: &str) -> Option<Self> {
        let v = value.trim().to_ascii_lowercase();
        Some(match v.as_str() {
            "iter" => Self::Iter,
            "real" => Self::Real,
            "imag" => Self::Imag,
            "mult" => Self::Mult,
            "summ" => Self::Summ,
            "atan" => Self::Atan,
            "fmod" => Self::Fmod,
            "tdis" => Self::Tdis,
            n => Self::Color(n.parse::<u8>().ok()?),
        })
    }

    /// The `outside=` value.
    pub fn par_value(self) -> String {
        match self {
            Self::Color(i) => i.to_string(),
            other => other.name().to_string(),
        }
    }

    /// The mode's name, as in Fractint.
    pub fn name(self) -> &'static str {
        match self {
            Self::Iter => "iter",
            Self::Real => "real",
            Self::Imag => "imag",
            Self::Mult => "mult",
            Self::Summ => "summ",
            Self::Atan => "atan",
            Self::Fmod => "fmod",
            Self::Tdis => "tdis",
            Self::Color(_) => "color",
        }
    }

    /// What the iterate pass must record for this mode.
    pub fn track(self) -> OutsideTrack {
        match self {
            Self::Fmod => OutsideTrack::Proximity,
            Self::Tdis => OutsideTrack::Distance,
            _ => OutsideTrack::FinalZ,
        }
    }

    /// Code used by the color shader.
    pub fn code(self) -> u32 {
        match self {
            Self::Iter => 0,
            Self::Real => 1,
            Self::Imag => 2,
            Self::Mult => 3,
            Self::Summ => 4,
            Self::Atan => 5,
            Self::Fmod => 6,
            Self::Tdis => 7,
            Self::Color(_) => 8,
        }
    }
}

impl InsideMode {
    /// Every named mode, for menus.
    pub const NAMED: [InsideMode; 9] = [
        InsideMode::MaxIter,
        InsideMode::Zmag,
        InsideMode::Bof60,
        InsideMode::Bof61,
        InsideMode::EpsCross,
        InsideMode::StarTrail,
        InsideMode::Period,
        InsideMode::Fmod,
        InsideMode::Atan,
    ];

    /// Reads an `inside=` value: a mode name (Fractint accepts the first three
    /// or four letters of the longer ones) or a color index 0 to 255.
    pub fn from_par(value: &str) -> Option<Self> {
        let v = value.trim().to_ascii_lowercase();
        let starts = |name: &str, n: usize| v.len() >= n && name.starts_with(v.as_str());
        Some(if v == "zmag" {
            Self::Zmag
        } else if v == "bof60" {
            Self::Bof60
        } else if v == "bof61" {
            Self::Bof61
        } else if v == "maxiter" {
            Self::MaxIter
        } else if starts("epscross", 3) {
            Self::EpsCross
        } else if starts("startrail", 4) {
            Self::StarTrail
        } else if starts("period", 3) {
            Self::Period
        } else if starts("fmod", 3) {
            Self::Fmod
        } else if starts("atan", 3) {
            Self::Atan
        } else {
            Self::Color(v.parse::<u8>().ok()?)
        })
    }

    /// The `inside=` value.
    pub fn par_value(self) -> String {
        match self {
            Self::Color(i) => i.to_string(),
            other => other.name().to_string(),
        }
    }

    /// The mode's name, as in Fractint.
    pub fn name(self) -> &'static str {
        match self {
            Self::Color(_) => "color",
            Self::MaxIter => "maxiter",
            Self::Zmag => "zmag",
            Self::Bof60 => "bof60",
            Self::Bof61 => "bof61",
            Self::EpsCross => "epscross",
            Self::StarTrail => "startrail",
            Self::Period => "period",
            Self::Fmod => "fmod",
            Self::Atan => "atan",
        }
    }

    /// What the iterate pass must record for this mode.
    pub fn track(self) -> InsideTrack {
        match self {
            Self::Bof60 | Self::Bof61 => InsideTrack::MinOrbit,
            Self::EpsCross => InsideTrack::AxisCross,
            Self::StarTrail => InsideTrack::StarTrail,
            Self::Period => InsideTrack::Period,
            Self::Fmod => InsideTrack::Proximity,
            Self::Color(_) | Self::MaxIter | Self::Zmag | Self::Atan => InsideTrack::FinalZ,
        }
    }

    /// Whether inside pixels need their orbit at all (a fixed color does not,
    /// so the Mandelbrot interior shortcut may skip them).
    pub fn needs_orbit(self) -> bool {
        !matches!(self, Self::Color(_) | Self::MaxIter)
    }

    /// Code used by the color shader.
    pub fn code(self) -> u32 {
        match self {
            Self::Color(_) => 0,
            Self::MaxIter => 1,
            Self::Zmag => 2,
            Self::Bof60 => 3,
            Self::Bof61 => 4,
            Self::EpsCross => 5,
            Self::StarTrail => 6,
            Self::Period => 7,
            Self::Fmod => 8,
            Self::Atan => 9,
        }
    }
}

impl fmt::Display for OutsideMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Color(i) => write!(f, "color {i}"),
            other => f.write_str(other.name()),
        }
    }
}

impl fmt::Display for InsideMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Color(i) => write!(f, "color {i}"),
            other => f.write_str(other.name()),
        }
    }
}

/// A 6-bit VGA DAC value (`0..=63`, as in Fractint palettes) as 8 bits, rounded.
pub fn six_to_eight(v: u8) -> u8 {
    ((u16::from(v.min(63)) * 255 + 31) / 63) as u8
}

/// An 8-bit color value as a 6-bit VGA DAC value, rounded.
pub fn eight_to_six(v: u8) -> u8 {
    ((u16::from(v) * 63 + 127) / 255) as u8
}

/// How often Fractint's periodicity check lengthens its save interval: every
/// `max(4, log10(max_iter))` saves.
pub fn period_save_increment(max_iter: u32) -> u32 {
    let mut digits = 0;
    let mut m = max_iter;
    while m >= 10 {
        m /= 10;
        digits += 1;
    }
    digits.max(4)
}

/// Fractint's classic color index for one pixel (`calcfrac.c`'s rules for
/// `inside=` and `outside=`, with 256 colors and `atan` using all of them).
///
/// `count` is the iteration count, `data` the record's mode data (see
/// [`crate::PixelRecord::data`]), `max_iter` the iteration limit and
/// `proximity` Fractint's `closeprox`. Shared by the CPU renderer and the
/// color shader's tests.
pub fn classic_index(
    inside: Option<InsideMode>,
    outside: OutsideMode,
    count: u32,
    data: [f32; 2],
    max_iter: u32,
    proximity: f32,
) -> u32 {
    // Fractint's `(long)` casts truncate toward zero; keep values in range first.
    let trunc = |v: f32| -> i64 {
        if v.is_nan() {
            0
        } else {
            v.clamp(-1.0e9, 1.0e9) as i64
        }
    };
    let colors = CLASSIC_COLORS as f32;
    let maxit = i64::from(max_iter);
    let iter = if let Some(mode) = inside {
        match mode {
            InsideMode::Color(i) => return u32::from(i),
            InsideMode::MaxIter => maxit,
            InsideMode::Zmag => {
                trunc((data[0] * data[0] + data[1] * data[1]) * (max_iter >> 1) as f32 + 1.0)
            }
            InsideMode::Bof60 => trunc(data[0].max(0.0).sqrt() * 75.0),
            InsideMode::Bof61 => trunc(data[1]),
            InsideMode::EpsCross => match data[0] as i32 {
                1 => 2,
                2 => 6,
                _ => maxit,
            },
            InsideMode::StarTrail => trunc(data[0]),
            InsideMode::Period => {
                let len = trunc(data[0]);
                if len > 0 {
                    len
                } else {
                    maxit
                }
            }
            InsideMode::Fmod => trunc(data[0] * colors / proximity),
            InsideMode::Atan => {
                trunc((data[1].atan2(data[0]) * colors / std::f32::consts::PI).abs())
            }
        }
    } else {
        let n = i64::from(count.max(1));
        let (x, y) = (data[0], data[1]);
        let mut c = match outside {
            OutsideMode::Color(i) => return u32::from(i),
            OutsideMode::Iter => n,
            OutsideMode::Real => n + trunc(x) + 7,
            OutsideMode::Imag => n + trunc(y) + 7,
            OutsideMode::Mult => {
                if y != 0.0 {
                    trunc(n as f32 * (x / y))
                } else {
                    n
                }
            }
            OutsideMode::Summ => n + trunc(x + y),
            OutsideMode::Atan => trunc((y.atan2(x) * colors / std::f32::consts::PI).abs()),
            OutsideMode::Fmod => trunc(x * colors / proximity),
            OutsideMode::Tdis => trunc(x),
        };
        if outside != OutsideMode::Fmod && (c <= 0 || c > maxit) {
            c = 1;
        }
        c
    };
    wrap_index(iter)
}

/// Fractint's mapping from a color iteration to a palette index: indices past
/// the palette wrap around, skipping color 0 (reserved for inside).
pub fn wrap_index(iter: i64) -> u32 {
    let c = iter.unsigned_abs();
    let colors = u64::from(CLASSIC_COLORS);
    if c >= colors {
        (((c - 1) % (colors - 1)) + 1) as u32
    } else {
        c as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn par_values_round_trip() {
        for m in OutsideMode::NAMED {
            assert_eq!(OutsideMode::from_par(&m.par_value()), Some(m));
        }
        for m in InsideMode::NAMED {
            assert_eq!(InsideMode::from_par(&m.par_value()), Some(m));
        }
        assert_eq!(InsideMode::from_par("0"), Some(InsideMode::Color(0)));
        assert_eq!(InsideMode::from_par("EPS"), Some(InsideMode::EpsCross));
        assert_eq!(InsideMode::from_par("star"), Some(InsideMode::StarTrail));
        assert_eq!(InsideMode::from_par("per"), Some(InsideMode::Period));
        assert_eq!(InsideMode::from_par("st"), None);
        assert_eq!(OutsideMode::from_par("255"), Some(OutsideMode::Color(255)));
        assert_eq!(OutsideMode::from_par("256"), None);
        assert_eq!(InsideMode::default(), InsideMode::Color(1));
    }

    #[test]
    fn colors_wrap_like_fractint() {
        assert_eq!(wrap_index(0), 0);
        assert_eq!(wrap_index(255), 255);
        assert_eq!(wrap_index(256), 1);
        assert_eq!(wrap_index(510), 255);
        assert_eq!(wrap_index(511), 1);
        assert_eq!(wrap_index(-3), 3);
    }

    #[test]
    fn classic_indices_follow_calcfrac() {
        let idx = |o, n, d| classic_index(None, o, n, d, 1000, 0.01);
        assert_eq!(idx(OutsideMode::Iter, 37, [3.0, 0.0]), 37);
        assert_eq!(idx(OutsideMode::Real, 37, [-2.5, 0.0]), 37 - 2 + 7);
        assert_eq!(idx(OutsideMode::Imag, 37, [0.0, 3.9]), 37 + 3 + 7);
        assert_eq!(idx(OutsideMode::Mult, 10, [3.0, 2.0]), 15);
        assert_eq!(idx(OutsideMode::Summ, 10, [3.5, -1.0]), 12);
        // Negative or past the limit becomes 1.
        assert_eq!(idx(OutsideMode::Real, 2, [-20.0, 0.0]), 1);
        assert_eq!(idx(OutsideMode::Color(9), 2, [0.0, 0.0]), 9);
        let ins = |m, d| classic_index(Some(m), OutsideMode::Iter, 1000, d, 1000, 0.01);
        assert_eq!(ins(InsideMode::Color(1), [0.0, 0.0]), 1);
        assert_eq!(ins(InsideMode::MaxIter, [0.0, 0.0]), wrap_index(1000));
        assert_eq!(
            ins(InsideMode::Zmag, [0.1, 0.0]),
            (0.01f32 * 500.0 + 1.0) as u32
        );
        assert_eq!(ins(InsideMode::Bof60, [0.04, 7.0]), 15);
        assert_eq!(ins(InsideMode::Bof61, [0.04, 7.0]), 7);
        assert_eq!(ins(InsideMode::EpsCross, [1.0, 0.0]), 2);
        assert_eq!(ins(InsideMode::EpsCross, [2.0, 0.0]), 6);
        assert_eq!(ins(InsideMode::Period, [3.0, 0.0]), 3);
        assert_eq!(ins(InsideMode::Period, [0.0, 0.0]), wrap_index(1000));
    }

    #[test]
    fn tracks() {
        assert_eq!(InsideMode::Bof61.track(), InsideTrack::MinOrbit);
        assert_eq!(InsideMode::Zmag.track(), InsideTrack::FinalZ);
        assert!(!InsideMode::Color(3).needs_orbit());
        assert!(InsideMode::Zmag.needs_orbit());
        assert_eq!(OutsideMode::Tdis.track(), OutsideTrack::Distance);
        assert_eq!(OutsideMode::Summ.track(), OutsideTrack::FinalZ);
    }
}
