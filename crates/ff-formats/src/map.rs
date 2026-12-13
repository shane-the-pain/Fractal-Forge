// SPDX-License-Identifier: GPL-3.0-or-later

//! `.map` palette files: one color per line as `R G B` (0 to 255), with an
//! optional comment after the numbers, up to 256 lines.
//!
//! The reader is lenient: blank lines and comment lines are skipped, values out
//! of range are clamped, and a bad line is reported and skipped. Files with
//! fewer than 256 colors are stretched by interpolation (or, as an option,
//! padded with black as Fractint did). The writer always writes 256 lines.

use std::fmt;

/// Colors in a classic palette.
pub const MAP_COLORS: usize = 256;

/// A problem found while reading a `.map` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapWarning {
    /// 1-based line number.
    pub line: usize,
    /// What was wrong.
    pub message: String,
}

impl fmt::Display for MapWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// How a palette with fewer than 256 colors is filled out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MapFill {
    /// Stretch the colors over all 256 entries by interpolating.
    #[default]
    Stretch,
    /// Keep the colors at the start and fill the rest with black (Fractint).
    PadBlack,
}

/// A `.map` file as read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapFile {
    /// The colors in the file, at most 256.
    pub colors: Vec<[u8; 3]>,
    /// Lines that could not be read in full.
    pub warnings: Vec<MapWarning>,
}

impl MapFile {
    /// Reads a `.map` file's text.
    pub fn parse(text: &str) -> Self {
        let mut out = MapFile::default();
        for (i, raw) in text.lines().enumerate() {
            let line = i + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with([';', '#']) {
                continue;
            }
            let mut values = [0u8; 3];
            let mut fields = trimmed.split_whitespace();
            let mut ok = true;
            for v in &mut values {
                let Some(field) = fields.next() else {
                    ok = false;
                    break;
                };
                // Keep the leading digits; "255;" or "255," still read as 255.
                let digits: String = field
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '-')
                    .collect();
                match digits.parse::<i64>() {
                    Ok(n) => {
                        if !(0..=255).contains(&n) {
                            out.warnings.push(MapWarning {
                                line,
                                message: format!("value {n} clamped to 0..255"),
                            });
                        }
                        *v = n.clamp(0, 255) as u8;
                    }
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                out.warnings.push(MapWarning {
                    line,
                    message: "expected three numbers `R G B`; line skipped".into(),
                });
                continue;
            }
            if out.colors.len() == MAP_COLORS {
                out.warnings.push(MapWarning {
                    line,
                    message: "more than 256 colors; the rest are ignored".into(),
                });
                break;
            }
            out.colors.push(values);
        }
        out
    }

    /// The palette as 256 colors, filled out as `fill` says. A file without
    /// colors gives a black palette.
    pub fn to_256(&self, fill: MapFill) -> Vec<[u8; 3]> {
        let n = self.colors.len();
        match (n, fill) {
            (0, _) => vec![[0, 0, 0]; MAP_COLORS],
            (MAP_COLORS, _) => self.colors.clone(),
            (1, MapFill::Stretch) => vec![self.colors[0]; MAP_COLORS],
            (_, MapFill::PadBlack) => {
                let mut c = self.colors.clone();
                c.resize(MAP_COLORS, [0, 0, 0]);
                c
            }
            (_, MapFill::Stretch) => stretch(&self.colors, MAP_COLORS),
        }
    }
}

/// `colors` resampled to `n` entries by linear interpolation in sRGB values,
/// keeping the first and last colors at the ends.
pub fn stretch(colors: &[[u8; 3]], n: usize) -> Vec<[u8; 3]> {
    let len = colors.len();
    if len == 0 {
        return vec![[0, 0, 0]; n];
    }
    if len == 1 || n <= 1 {
        return vec![colors[0]; n];
    }
    (0..n)
        .map(|i| {
            let pos = i as f64 * (len - 1) as f64 / (n - 1) as f64;
            let k = (pos.floor() as usize).min(len - 2);
            let t = pos - k as f64;
            std::array::from_fn(|c| {
                let (a, b) = (f64::from(colors[k][c]), f64::from(colors[k + 1][c]));
                (a + (b - a) * t).round().clamp(0.0, 255.0) as u8
            })
        })
        .collect()
}

/// Writes a `.map` file: exactly 256 lines of `R G B`. Palettes of another
/// length are resampled to 256 colors first.
pub fn write_map(colors: &[[u8; 3]]) -> String {
    let colors = if colors.len() == MAP_COLORS {
        colors.to_vec()
    } else {
        stretch(colors, MAP_COLORS)
    };
    let mut out = String::with_capacity(MAP_COLORS * 12);
    for [r, g, b] in colors {
        out.push_str(&format!("{r} {g} {b}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_values_and_comments() {
        let m = MapFile::parse(
            "; a palette\n0 0 0  black\n\n255 128 7 ; orange\n  1   2   3\n# note\n",
        );
        assert_eq!(m.colors, vec![[0, 0, 0], [255, 128, 7], [1, 2, 3]]);
        assert!(m.warnings.is_empty());
    }

    #[test]
    fn bad_lines_warn_and_continue() {
        let m = MapFile::parse("1 2\n300 -4 5\nred green blue\n9 9 9");
        assert_eq!(m.colors, vec![[255, 0, 5], [9, 9, 9]]);
        let lines: Vec<usize> = m.warnings.iter().map(|w| w.line).collect();
        assert_eq!(lines, vec![1, 2, 2, 3]);
        assert!(m.warnings[0].to_string().starts_with("line 1:"));
    }

    #[test]
    fn long_files_stop_at_256() {
        let text: String = (0..300).map(|i| format!("{} 0 0\n", i % 256)).collect();
        let m = MapFile::parse(&text);
        assert_eq!(m.colors.len(), 256);
        assert_eq!(m.warnings.len(), 1);
        assert_eq!(m.warnings[0].line, 257);
    }

    #[test]
    fn short_files_stretch_or_pad() {
        let m = MapFile::parse("0 0 0\n255 255 255\n");
        let s = m.to_256(MapFill::Stretch);
        assert_eq!(s.len(), 256);
        assert_eq!(s[0], [0, 0, 0]);
        assert_eq!(s[255], [255, 255, 255]);
        assert_eq!(s[51], [51, 51, 51]);
        let p = m.to_256(MapFill::PadBlack);
        assert_eq!(p[1], [255, 255, 255]);
        assert_eq!(p[2], [0, 0, 0]);
        assert_eq!(
            MapFile::default().to_256(MapFill::Stretch),
            vec![[0; 3]; 256]
        );
        assert_eq!(
            MapFile::parse("5 6 7").to_256(MapFill::Stretch)[200],
            [5, 6, 7]
        );
    }

    #[test]
    fn write_then_read_round_trips() {
        let colors: Vec<[u8; 3]> = (0..256)
            .map(|i| [i as u8, (255 - i) as u8, (i * 7 % 256) as u8])
            .collect();
        let text = write_map(&colors);
        assert_eq!(text.lines().count(), 256);
        let back = MapFile::parse(&text);
        assert_eq!(back.colors, colors);
        assert!(back.warnings.is_empty());
        // Other lengths are resampled to 256 lines.
        assert_eq!(write_map(&[[1, 1, 1], [2, 2, 2]]).lines().count(), 256);
    }
}
