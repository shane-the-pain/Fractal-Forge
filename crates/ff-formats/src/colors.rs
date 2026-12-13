// SPDX-License-Identifier: GPL-3.0-or-later

//! Fractint's inline palette encoding, the `colors=` value of a `.par` entry
//! when it is not `@file.map`.
//!
//! Each color is three characters, one per channel, each a 6-bit value from
//! the alphabet `0-9` (0 to 9), `A-Z` (10 to 35), `_` (36), `` ` `` (37) and
//! `a-z` (38 to 63). `<n>` stands for `n` colors blended between the colors
//! on either side. Entries the value does not reach are gray (Fractint's 40),
//! and values are scaled from `0..=63` to `0..=255` on load.

use ff_core::coloring::{eight_to_six, six_to_eight};

/// Colors in a classic palette.
const COLORS: usize = 256;

/// What Fractint fills unset entries with (6-bit).
const UNSET: u8 = 40;

fn digit_value(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'A'..=b'Z' => Some(c - b'A' + 10),
        b'_' | b'`' | b'a'..=b'z' => Some(c - b'_' + 36),
        _ => None,
    }
}

fn digit_char(v: u8) -> char {
    let v = v.min(63);
    char::from(match v {
        0..=9 => b'0' + v,
        10..=35 => b'A' + v - 10,
        _ => b'_' + v - 36,
    })
}

/// Fractint's blend of a `<n>` run: entry `k` of `spread` steps from `a` to `b`.
fn blend(a: u8, b: u8, k: usize, spread: usize) -> u8 {
    if a == b {
        return a;
    }
    ((k * usize::from(b) + (spread - k) * usize::from(a) + spread / 2) / spread) as u8
}

/// Decodes an inline `colors=` value into 256 colors (8-bit), with warnings for
/// anything that could not be read. Reading stops at the first bad character.
pub fn decode_inline(value: &str) -> (Vec<[u8; 3]>, Vec<String>) {
    let mut six: Vec<[u8; 3]> = Vec::with_capacity(COLORS);
    let mut warnings = Vec::new();
    let bytes = value.trim().as_bytes();
    let mut i = 0;
    let mut pending: Option<usize> = None;
    while i < bytes.len() {
        if six.len() >= COLORS {
            warnings.push("more than 256 colors; the rest are ignored".to_string());
            break;
        }
        if bytes[i] == b'<' {
            let Some(close) = bytes[i..].iter().position(|&b| b == b'>') else {
                warnings.push("`<` without `>`".to_string());
                break;
            };
            let n = std::str::from_utf8(&bytes[i + 1..i + close])
                .ok()
                .and_then(|s| s.trim().parse::<usize>().ok());
            match n {
                Some(n) if n >= 1 && !six.is_empty() && pending.is_none() => {
                    pending = Some(n.min(COLORS));
                }
                _ => {
                    warnings.push(format!(
                        "bad blend `{}`",
                        String::from_utf8_lossy(&bytes[i..=i + close])
                    ));
                    break;
                }
            }
            i += close + 1;
            continue;
        }
        if i + 3 > bytes.len() {
            warnings.push("a color needs three characters".to_string());
            break;
        }
        let rgb = [bytes[i], bytes[i + 1], bytes[i + 2]].map(digit_value);
        let [Some(r), Some(g), Some(b)] = rgb else {
            warnings.push(format!(
                "`{}` is not a color",
                String::from_utf8_lossy(&bytes[i..i + 3])
            ));
            break;
        };
        let color = [r, g, b];
        if let Some(n) = pending.take() {
            let start = *six.last().expect("checked when `<n>` was read");
            let spread = n + 1;
            for k in 1..=n {
                if six.len() >= COLORS {
                    break;
                }
                six.push(std::array::from_fn(|c| {
                    blend(start[c], color[c], k, spread)
                }));
            }
        }
        if six.len() < COLORS {
            six.push(color);
        }
        i += 3;
    }
    if pending.is_some() {
        warnings.push("`<n>` at the end has no color after it".to_string());
    }
    six.resize(COLORS, [UNSET; 3]);
    (six.iter().map(|c| c.map(six_to_eight)).collect(), warnings)
}

/// Encodes colors (8-bit) for `colors=`: each color in 6 bits, with runs that
/// Fractint's blend reproduces exactly written as `<n>`. Decoding the result
/// gives back the 6-bit values exactly.
pub fn encode_inline(colors: &[[u8; 3]]) -> String {
    let six: Vec<[u8; 3]> = colors
        .iter()
        .take(COLORS)
        .map(|c| c.map(eight_to_six))
        .collect();
    let mut out = String::new();
    let push = |out: &mut String, c: [u8; 3]| {
        for v in c {
            out.push(digit_char(v));
        }
    };
    let Some(&first) = six.first() else {
        return out;
    };
    push(&mut out, first);
    let mut a = 0;
    while a + 1 < six.len() {
        // The farthest color that a blend from `a` reaches exactly.
        let mut best = a + 1;
        for b in a + 3..six.len() {
            let spread = b - a;
            let exact = (1..spread)
                .all(|k| (0..3).all(|c| blend(six[a][c], six[b][c], k, spread) == six[a + k][c]));
            if exact {
                best = b;
            } else {
                break;
            }
        }
        if best > a + 2 {
            out.push_str(&format!("<{}>", best - a - 1));
        } else {
            best = a + 1;
        }
        push(&mut out, six[best]);
        a = best;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alphabet_round_trips() {
        for v in 0..64u8 {
            assert_eq!(digit_value(digit_char(v) as u8), Some(v));
        }
        assert_eq!(digit_value(b'_'), Some(36));
        assert_eq!(digit_value(b'`'), Some(37));
        assert_eq!(digit_value(b'z'), Some(63));
        assert_eq!(digit_value(b'['), None);
    }

    #[test]
    fn decodes_colors_and_blends() {
        let (c, w) = decode_inline("000<3>zzz");
        assert!(w.is_empty(), "{w:?}");
        // 0 to 63 in four steps: 16, 32, 47 (Fractint rounds half up).
        let six: Vec<u8> = c[..5].iter().map(|c| eight_to_six(c[0])).collect();
        assert_eq!(six, vec![0, 16, 32, 47, 63]);
        assert_eq!(c[5], [six_to_eight(40); 3]);
        assert_eq!(c.len(), 256);
    }

    #[test]
    fn bad_input_warns_and_keeps_what_was_read() {
        let (c, w) = decode_inline("zzz00[");
        assert_eq!(c[0], [255, 255, 255]);
        assert_eq!(w.len(), 1);
        assert!(decode_inline("<4>000").1[0].contains("bad blend"));
        assert!(decode_inline("000<4").1[0].contains("without"));
        assert!(!decode_inline("000<4>").1.is_empty());
    }

    #[test]
    fn encode_then_decode_is_exact() {
        // A smooth ramp, a hard edge and noise.
        let mut colors: Vec<[u8; 3]> = (0..128u32)
            .map(|i| {
                [
                    six_to_eight((i / 2) as u8),
                    0,
                    six_to_eight(63 - (i / 2) as u8),
                ]
            })
            .collect();
        colors.extend((0..128u32).map(|i| {
            let v = (i.wrapping_mul(2_654_435_761) >> 26) as u8;
            [six_to_eight(v), six_to_eight(v / 2), 0]
        }));
        let text = encode_inline(&colors);
        assert!(text.contains('<'), "ramps compress: {text}");
        let (back, w) = decode_inline(&text);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(back, colors);
        // VGA-style values survive load, save and load.
        let (again, _) = decode_inline(&encode_inline(&back));
        assert_eq!(again, back);
    }
}
