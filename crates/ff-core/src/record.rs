// SPDX-License-Identifier: GPL-3.0-or-later

//! The per-pixel record written by the iterate pass (SPEC.md, "Per-pixel record").
//!
//! The WGSL side declares the same layout as
//! `struct Record { iter: f32, data: vec2<f32>, flags: u32 }`.
//!
//! `data` depends on the coloring mode (see [`crate::coloring`]): by default it
//! is `z` when the orbit escaped (or its final value inside), from which the
//! color pass derives the angle and Fractint's `real`, `imag`, `mult` and `summ`
//! colors; orbit-following modes store their own values instead.

use bytemuck::{Pod, Zeroable};

/// Bit flags stored in [`PixelRecord::flags`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RecordFlags(pub u32);

impl RecordFlags {
    /// The orbit escaped the bailout.
    pub const ESCAPED: u32 = 1 << 0;
    /// The orbit did not escape (the pixel is inside).
    pub const MAX_ITER: u32 = 1 << 1;
    /// Perturbation glitch detected (M4).
    pub const GLITCH: u32 = 1 << 2;
    /// The periodicity check found a cycle (`inside=period`).
    pub const PERIOD: u32 = 1 << 3;
    /// Inside, proven analytically (main cardioid or period-2 bulb) without iterating.
    pub const INTERIOR_SHORTCUT: u32 = 1 << 4;
    /// The whole flags word of a pixel not computed yet (every bit set, which
    /// no computed pixel has: it would be both escaped and inside). The canvas
    /// marks pixels this way while an image comes in or after a pan, and the
    /// color pass leaves them transparent.
    pub const EMPTY: u32 = u32::MAX;

    /// Whether every bit of `mask` is set.
    pub fn contains(self, mask: u32) -> bool {
        self.0 & mask == mask
    }
}

/// One pixel's iteration result. 16 bytes, `#[repr(C)]`, matches the WGSL struct.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct PixelRecord {
    /// Smooth iteration count; negative means inside.
    pub iter: f32,
    /// Mode data: `z` at escape (or final `z` inside) unless the coloring mode
    /// follows the orbit (see [`crate::coloring::InsideTrack`] and
    /// [`crate::coloring::OutsideTrack`]).
    pub data: [f32; 2],
    /// [`RecordFlags`] bits, the basin root index from [`crate::ir::ROOT_SHIFT`]
    /// and the iteration count from [`crate::ir::COUNT_SHIFT`].
    pub flags: u32,
}

/// Size of one record in bytes.
pub const RECORD_SIZE: u64 = std::mem::size_of::<PixelRecord>() as u64;

impl PixelRecord {
    /// A pixel not computed yet (see [`RecordFlags::EMPTY`]).
    pub const EMPTY: PixelRecord = PixelRecord {
        iter: 0.0,
        data: [0.0; 2],
        flags: RecordFlags::EMPTY,
    };

    /// Whether this pixel has not been computed yet.
    pub fn is_empty(&self) -> bool {
        self.flags == RecordFlags::EMPTY
    }

    /// Builds a record.
    pub fn new(iter: f32, data: [f32; 2], flags: u32) -> Self {
        Self { iter, data, flags }
    }

    /// The whole iteration count, stored above the flag bits.
    pub fn count(&self) -> u32 {
        self.flags >> crate::ir::COUNT_SHIFT
    }

    /// The basin a Newton-type orbit converged to (1-based), 0 for none.
    pub fn root(&self) -> u32 {
        (self.flags >> crate::ir::ROOT_SHIFT) & crate::ir::ROOT_MASK
    }

    /// The mode data.
    pub fn data(&self) -> [f32; 2] {
        self.data
    }

    /// `arg(z)` at escape, when the record holds `z`.
    pub fn final_angle(&self) -> f32 {
        self.data[1].atan2(self.data[0])
    }

    /// The flags as a [`RecordFlags`].
    pub fn flags(&self) -> RecordFlags {
        RecordFlags(self.flags)
    }

    /// Whether the pixel counts as inside the set.
    pub fn is_inside(&self) -> bool {
        self.iter < 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{COUNT_SHIFT, ROOT_SHIFT};

    #[test]
    fn record_is_16_bytes() {
        assert_eq!(RECORD_SIZE, 16);
        assert_eq!(std::mem::align_of::<PixelRecord>(), 4);
        assert_eq!(std::mem::offset_of!(PixelRecord, data), 4);
        assert_eq!(std::mem::offset_of!(PixelRecord, flags), 12);
    }

    #[test]
    fn fields_round_trip() {
        let flags = RecordFlags::ESCAPED | (3 << ROOT_SHIFT) | (1234 << COUNT_SHIFT);
        let r = PixelRecord::new(12.5, [-1.0, 0.0], flags);
        assert_eq!(r.count(), 1234);
        assert_eq!(r.root(), 3);
        assert_eq!(r.final_angle(), std::f32::consts::PI);
        assert!(r.flags().contains(RecordFlags::ESCAPED));
        assert!(!r.flags().contains(RecordFlags::MAX_ITER));
        assert!(!r.is_inside());
    }
}
