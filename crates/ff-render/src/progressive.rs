// SPDX-License-Identifier: GPL-3.0-or-later

//! Progressive rendering: an image is computed a batch of rows at a time,
//! each batch sized to take about a set share of a frame on the GPU, so the
//! interface keeps its frame rate however slow the fractal is (SPEC.md,
//! "Scheduling and progressive refinement").

/// Sizes batches of rows from how fast the last batches went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BatchSizer {
    pixels: u64,
    /// GPU time to aim for per batch, in milliseconds.
    pub target_ms: f64,
}

/// GPU time per batch the canvas aims for: half a 60 Hz frame, leaving
/// the rest for the interface and the colour pass.
pub const FRAME_BUDGET_MS: f64 = 8.0;

impl BatchSizer {
    /// Smallest batch, in pixels.
    pub const MIN_PIXELS: u64 = 4096;
    /// Largest batch, in pixels.
    pub const MAX_PIXELS: u64 = 1 << 26;
    /// First batch, before anything is known about the image.
    pub const START_PIXELS: u64 = 1 << 17;
    /// Fewest batches a full image is split into (see [`Self::rows_capped`]).
    pub const MIN_BATCHES_PER_IMAGE: u32 = 16;

    /// A sizer aiming for `target_ms` per batch.
    pub fn new(target_ms: f64) -> Self {
        Self {
            pixels: Self::START_PIXELS,
            target_ms,
        }
    }

    /// A sizer whose first batch is `units` (points, orbits or pixels).
    pub fn starting_at(units: u64, target_ms: f64) -> Self {
        Self {
            pixels: units.clamp(1, Self::MAX_PIXELS),
            target_ms,
        }
    }

    /// Pixels (or other units of work) in the next batch.
    pub fn pixels(&self) -> u64 {
        self.pixels
    }

    /// Rows for the next batch of an image `width` pixels wide: whole
    /// workgroups of 8 rows unless the batch is smaller than that.
    pub fn rows(&self, width: u32) -> u32 {
        let rows = (self.pixels / u64::from(width.max(1))).max(1);
        let rows = if rows >= 8 { rows / 8 * 8 } else { rows };
        rows.min(u64::from(u32::MAX)) as u32
    }

    /// [`Self::rows`] for the full image of a progressive render, `width`
    /// by `height`: at most a sixteenth of the image per batch. Costs vary
    /// from row to row (a band through the set's interior iterates to the
    /// limit), so a batch sized from cheap rows can land on dear ones;
    /// smaller batches keep that overshoot within a frame. The preview is
    /// not capped, so it still comes in one quick batch.
    pub fn rows_capped(&self, width: u32, height: u32) -> u32 {
        let cap = (height.div_ceil(Self::MIN_BATCHES_PER_IMAGE)).div_ceil(8) * 8;
        self.rows(width).min(cap.max(8))
    }

    /// The next batch half as big again (at least one more): the last one
    /// finished well within its frame, though how quickly is not known.
    pub fn grow(&mut self) {
        self.pixels = self.grown();
    }

    fn grown(&self) -> u64 {
        (self.pixels + (self.pixels / 2).max(1)).min(Self::MAX_PIXELS)
    }

    /// Learns from a batch of `pixels` that took `ms`: the next batch aims
    /// for the target at the rate just seen, growing at most 1.5× and
    /// shrinking at most 8× per batch (a slow band means slow rows ahead),
    /// to no less than [`Self::MIN_PIXELS`]. A sizer started below that
    /// (one counting orbits, say) does not shrink.
    pub fn record(&mut self, pixels: u64, ms: f64) {
        let grown = self.grown();
        if !(ms.is_finite() && ms > 0.0) {
            self.pixels = grown;
            return;
        }
        let want = pixels as f64 / ms * self.target_ms;
        let low = (self.pixels / 8).max(Self::MIN_PIXELS.min(self.pixels)) as f64;
        self.pixels = want.clamp(low, grown as f64) as u64;
    }
}

impl Default for BatchSizer {
    fn default() -> Self {
        Self::new(FRAME_BUDGET_MS)
    }
}

/// The size of the quick first pass: a quarter of each side.
pub fn preview_size(size: [u32; 2]) -> [u32; 2] {
    [size[0].div_ceil(4).max(1), size[1].div_ceil(4).max(1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sizer_started_below_the_smallest_batch_still_learns() {
        // Popcorn counts orbits: 2^22 iterations over 2,000 a orbit.
        let mut s = BatchSizer::starting_at(2097, 8.0);
        s.record(2097, 100.0);
        assert_eq!(s.pixels(), 2097, "slow: no smaller than it started");
        s.record(2097, 0.1);
        assert_eq!(s.pixels(), 3145, "quick: half as big again");
        let mut one = BatchSizer::starting_at(1, 8.0);
        one.record(1, 0.001);
        assert_eq!(one.pixels(), 2);
        one.grow();
        assert_eq!(one.pixels(), 3);
    }

    #[test]
    fn batches_settle_at_the_target_time() {
        let mut s = BatchSizer::new(8.0);
        // A GPU doing 100 000 pixels per millisecond.
        for _ in 0..20 {
            let px = s.pixels();
            s.record(px, px as f64 / 100_000.0);
        }
        assert_eq!(s.pixels(), 800_000);
        // A much slower region shrinks the batches quickly.
        let px = s.pixels();
        s.record(px, px as f64 / 1_000.0);
        assert_eq!(s.pixels(), 100_000);
        s.record(s.pixels(), 0.0);
        assert_eq!(s.pixels(), 150_000);
    }

    #[test]
    fn full_images_come_in_at_least_sixteen_batches() {
        let mut s = BatchSizer::new(8.0);
        for _ in 0..40 {
            s.record(s.pixels(), 0.01);
        }
        assert_eq!(s.rows(1920), BatchSizer::MAX_PIXELS as u32 / 1920 / 8 * 8);
        assert_eq!(s.rows_capped(1920, 1080), 72);
        assert_eq!(s.rows_capped(64, 20), 8);
        // Small batches are not made bigger by the cap.
        assert_eq!(BatchSizer::new(8.0).rows_capped(1920, 1080), 64);
    }

    #[test]
    fn rows_come_in_whole_workgroups() {
        let s = BatchSizer::new(8.0);
        assert_eq!(s.rows(1920), 64);
        assert_eq!(s.rows(1 << 20), 1);
        assert_eq!(s.rows(10_000), 8);
        assert_eq!(preview_size([1921, 1080]), [481, 270]);
    }
}
