// SPDX-License-Identifier: GPL-3.0-or-later

//! The per-pixel record written by the iterate pass (SPEC.md, "Per-pixel record").
//!
//! The WGSL side declares the same layout as
//! `struct Record { iter: f32, angle_de: u32, inside_aux: u32, flags: u32 }`
//! and packs the f16 pairs with `pack2x16float`, low half first.

use bytemuck::{Pod, Zeroable};
use half::f16;

/// Bit flags stored in [`PixelRecord::flags`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RecordFlags(pub u32);

impl RecordFlags {
    /// The orbit escaped the bailout.
    pub const ESCAPED: u32 = 1 << 0;
    /// The orbit reached max iterations (the pixel is treated as inside).
    pub const MAX_ITER: u32 = 1 << 1;
    /// Perturbation glitch detected (M4).
    pub const GLITCH: u32 = 1 << 2;
    /// Periodicity checking found a cycle (P1).
    pub const PERIOD: u32 = 1 << 3;
    /// Inside, proven analytically (main cardioid or period-2 bulb) without iterating.
    pub const INTERIOR_SHORTCUT: u32 = 1 << 4;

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
    /// `final_angle` (low f16) and `de` (high f16).
    pub angle_de: u32,
    /// `inside_val` (low f16) and `aux` (high f16).
    pub inside_aux: u32,
    /// [`RecordFlags`] bits.
    pub flags: u32,
}

/// Size of one record in bytes.
pub const RECORD_SIZE: u64 = std::mem::size_of::<PixelRecord>() as u64;

fn pack2(lo: f32, hi: f32) -> u32 {
    u32::from(f16::from_f32(lo).to_bits()) | (u32::from(f16::from_f32(hi).to_bits()) << 16)
}

fn unpack2(v: u32) -> (f32, f32) {
    (
        f16::from_bits((v & 0xffff) as u16).to_f32(),
        f16::from_bits((v >> 16) as u16).to_f32(),
    )
}

impl PixelRecord {
    /// Builds a record, packing the four f16 fields the way WGSL's `pack2x16float` does.
    pub fn new(
        iter: f32,
        final_angle: f32,
        de: f32,
        inside_val: f32,
        aux: f32,
        flags: u32,
    ) -> Self {
        Self {
            iter,
            angle_de: pack2(final_angle, de),
            inside_aux: pack2(inside_val, aux),
            flags,
        }
    }

    /// The whole iteration count, stored above the flag bits.
    pub fn count(&self) -> u32 {
        self.flags >> crate::ir::COUNT_SHIFT
    }

    /// `arg(z)` at escape.
    pub fn final_angle(&self) -> f32 {
        unpack2(self.angle_de).0
    }

    /// Distance estimate in pixels.
    pub fn de(&self) -> f32 {
        unpack2(self.angle_de).1
    }

    /// Inside-mode value or Newton root index.
    pub fn inside_val(&self) -> f32 {
        unpack2(self.inside_aux).0
    }

    /// Orbit-trap distance or period, mode dependent.
    pub fn aux(&self) -> f32 {
        unpack2(self.inside_aux).1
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

    #[test]
    fn record_is_16_bytes() {
        assert_eq!(RECORD_SIZE, 16);
        assert_eq!(std::mem::align_of::<PixelRecord>(), 4);
    }

    #[test]
    fn f16_fields_round_trip() {
        let r = PixelRecord::new(12.5, -1.5, 0.25, 3.0, -0.125, RecordFlags::ESCAPED);
        assert_eq!(r.final_angle(), -1.5);
        assert_eq!(r.de(), 0.25);
        assert_eq!(r.inside_val(), 3.0);
        assert_eq!(r.aux(), -0.125);
        assert!(r.flags().contains(RecordFlags::ESCAPED));
        assert!(!r.flags().contains(RecordFlags::MAX_ITER));
        assert!(!r.is_inside());
    }

    #[test]
    fn packing_matches_wgsl_pack2x16float_layout() {
        // pack2x16float(vec2(1.0, -2.0)): 1.0 = 0x3C00 in the low half, -2.0 = 0xC000 high.
        assert_eq!(pack2(1.0, -2.0), 0xC000_3C00);
    }
}
