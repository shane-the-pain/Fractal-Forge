// SPDX-License-Identifier: GPL-3.0-or-later

//! The pixels of a canvas image still to compute, as rectangles in the order
//! they are done: what the canvas shows first, then the margin rendered
//! ahead of a pan, nearest the canvas first. A pan moves the rectangles with
//! the image and adds the strips it exposes, their parts in view in front
//! (docs/specs/smooth-navigation.md).

use std::collections::VecDeque;

/// Pixels `[x0, x1) × [y0, y1)` of an image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixRect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl PixRect {
    /// The rectangle from `(x0, y0)` to `(x1, y1)`.
    pub fn new(x0: u32, y0: u32, x1: u32, y1: u32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// The whole of a `size` image.
    pub fn whole(size: [u32; 2]) -> Self {
        Self::new(0, 0, size[0], size[1])
    }

    /// Whether it holds no pixel.
    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.x1.saturating_sub(self.x0)
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.y1.saturating_sub(self.y0)
    }

    /// Pixels held.
    pub fn area(&self) -> u64 {
        u64::from(self.width()) * u64::from(self.height())
    }

    /// Its rows.
    pub fn rows(&self) -> std::ops::Range<u32> {
        self.y0..self.y1
    }

    /// Its columns.
    pub fn cols(&self) -> std::ops::Range<u32> {
        self.x0..self.x1
    }

    /// The pixels in both.
    pub fn intersect(&self, other: &Self) -> Self {
        Self::new(
            self.x0.max(other.x0),
            self.y0.max(other.y0),
            self.x1.min(other.x1),
            self.y1.min(other.y1),
        )
    }

    /// The pixels in this one but not in `other`, as up to four rectangles:
    /// whole-width bands above and below `other`, then the parts left and
    /// right of it.
    pub fn minus(&self, other: &Self) -> Vec<Self> {
        let i = self.intersect(other);
        if i.is_empty() {
            return if self.is_empty() { vec![] } else { vec![*self] };
        }
        [
            Self::new(self.x0, self.y0, self.x1, i.y0),
            Self::new(self.x0, i.y1, self.x1, self.y1),
            Self::new(self.x0, i.y0, i.x0, i.y1),
            Self::new(i.x1, i.y0, self.x1, i.y1),
        ]
        .into_iter()
        .filter(|r| !r.is_empty())
        .collect()
    }

    /// Moved by `d` pixels and clipped to a `size` image.
    pub fn moved(&self, d: [i32; 2], size: [u32; 2]) -> Self {
        let m = |v: u32, d: i32, max: u32| {
            (i64::from(v) + i64::from(d)).clamp(0, i64::from(max)) as u32
        };
        Self::new(
            m(self.x0, d[0], size[0]),
            m(self.y0, d[1], size[1]),
            m(self.x1, d[0], size[0]),
            m(self.y1, d[1], size[1]),
        )
    }

    /// One pixel larger on every side, within a `size` image (coloring a
    /// rectangle also recolors its neighbors, whose distance shading
    /// depends on it).
    pub fn grown(&self, size: [u32; 2]) -> Self {
        Self::new(
            self.x0.saturating_sub(1),
            self.y0.saturating_sub(1),
            (self.x1 + 1).min(size[0]),
            (self.y1 + 1).min(size[1]),
        )
    }

    /// Pixels between this rectangle and `other` along the axis they are
    /// further apart in, 0 if they touch or overlap: about how far the view
    /// must pan before one reaches the other.
    pub fn gap(&self, other: &Self) -> u32 {
        let x = other
            .x0
            .saturating_sub(self.x1)
            .max(self.x0.saturating_sub(other.x1));
        let y = other
            .y0
            .saturating_sub(self.y1)
            .max(self.y0.saturating_sub(other.y1));
        x.max(y)
    }
}

/// The strips of a `size` image that a move by `d` pixels exposes (pixels
/// that came from outside it): whole columns on the side it moved away from,
/// then the rows left. Empty if nothing moved; the whole image if it moved
/// out of sight.
pub fn exposed(d: [i32; 2], size: [u32; 2]) -> Vec<PixRect> {
    let whole = PixRect::whole(size);
    whole.minus(&whole.moved(d, size))
}

/// Work still to do on an image, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Work {
    /// What the canvas shows, then the margin.
    visible: VecDeque<PixRect>,
    margin: VecDeque<PixRect>,
    /// The part of the image the canvas shows.
    view: PixRect,
    size: [u32; 2],
}

impl Work {
    /// A `size` image of which `view` is shown: all of it to do.
    pub fn whole(size: [u32; 2], view: PixRect) -> Self {
        let mut w = Self {
            view,
            size,
            ..Self::default()
        };
        w.add(PixRect::whole(size), false);
        w
    }

    /// Nothing to do on a `size` image of which `view` is shown.
    pub fn none(size: [u32; 2], view: PixRect) -> Self {
        Self {
            view,
            size,
            ..Self::default()
        }
    }

    /// Adds `rect`: the part in view goes with the visible work (first, if
    /// `front`), the rest with the margin.
    fn add(&mut self, rect: PixRect, front: bool) {
        let inside = rect.intersect(&self.view);
        if !inside.is_empty() {
            if front {
                self.visible.push_front(inside);
            } else {
                self.visible.push_back(inside);
            }
        }
        self.margin.extend(rect.minus(&self.view));
    }

    /// The image moved by `d` pixels (see [`exposed`]): what was still to do
    /// moves with it, and the parts of the exposed strips in view come
    /// first. The margin is done nearest the view first, as that comes into
    /// view first; the strips a pan exposes are at the far edge.
    pub fn shift(&mut self, d: [i32; 2]) {
        let old_visible = std::mem::take(&mut self.visible);
        let old_margin = std::mem::take(&mut self.margin);
        for r in old_visible.into_iter().chain(old_margin) {
            let moved = r.moved(d, self.size);
            if !moved.is_empty() {
                self.add(moved, false);
            }
        }
        for strip in exposed(d, self.size).into_iter().rev() {
            self.add(strip, true);
        }
        // Stable: parts as near as each other keep their order.
        let view = self.view;
        self.margin.make_contiguous().sort_by_key(|r| r.gap(&view));
    }

    /// The next batch: up to `rows` whole rows of the first rectangle (the
    /// visible work before the margin), or `None` when all is done.
    pub fn next_batch(&mut self, rows: u32) -> Option<PixRect> {
        let queue = if self.visible.is_empty() {
            &mut self.margin
        } else {
            &mut self.visible
        };
        let front = queue.front_mut()?;
        let take = rows.max(1).min(front.height());
        let batch = PixRect::new(front.x0, front.y0, front.x1, front.y0 + take);
        front.y0 += take;
        if front.is_empty() {
            queue.pop_front();
        }
        Some(batch)
    }

    /// The rectangles of the next batch, in order: about `budget` pixels,
    /// in at most `max` rectangles, each whole workgroups of 8 rows unless
    /// fewer are left or the budget is smaller. A rectangle the budget cuts
    /// short ends the batch: a few more of its rows would each need a
    /// submission of their own. With `end_at_view`, the batch also ends
    /// with the last pixels in view, so the image can be shown at once.
    pub fn next_rects(&mut self, budget: u64, max: usize, end_at_view: bool) -> Vec<PixRect> {
        self.next_rects_where(budget, max, end_at_view, |_| true)
    }

    /// [`Self::next_rects`], ending the batch before the first rectangle
    /// that `ok` refuses, which stays in the work.
    pub fn next_rects_where(
        &mut self,
        budget: u64,
        max: usize,
        end_at_view: bool,
        ok: impl Fn(&PixRect) -> bool,
    ) -> Vec<PixRect> {
        let budget = budget.max(1);
        let mut rects = Vec::new();
        let mut area = 0;
        while area < budget && rects.len() < max {
            let Some(front) = self.front() else {
                break;
            };
            let rows = ((budget - area) / u64::from(front.width().max(1))).max(1);
            let rows = if rows >= 8 { rows / 8 * 8 } else { rows };
            // At most the rectangle's own rows (so at most `u32::MAX`).
            let rows = rows.min(u64::from(front.height())) as u32;
            if !ok(&PixRect::new(front.x0, front.y0, front.x1, front.y0 + rows)) {
                break;
            }
            let Some(rect) = self.next_batch(rows) else {
                break;
            };
            area += rect.area();
            rects.push(rect);
            if rows < front.height() || (end_at_view && self.visible_done()) {
                break;
            }
        }
        rects
    }

    /// The rectangle the next batch starts on, if any.
    fn front(&self) -> Option<PixRect> {
        self.visible
            .front()
            .or_else(|| self.margin.front())
            .copied()
    }

    /// Whether every pixel in view is done.
    pub fn visible_done(&self) -> bool {
        self.visible.is_empty()
    }

    /// Whether everything is done.
    pub fn is_done(&self) -> bool {
        self.visible.is_empty() && self.margin.is_empty()
    }

    /// Pixels in view still to do.
    pub fn visible_left(&self) -> u64 {
        self.visible.iter().map(PixRect::area).sum()
    }

    /// Pixels still to do, in view or not.
    #[cfg(test)]
    pub fn left(&self) -> u64 {
        self.visible_left() + self.margin.iter().map(PixRect::area).sum::<u64>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Marks the pixels of `rects` in a `size` grid; panics on overlap.
    fn cover(size: [u32; 2], rects: &[PixRect]) -> Vec<bool> {
        let mut grid = vec![false; (size[0] * size[1]) as usize];
        for r in rects {
            for y in r.rows() {
                for x in r.cols() {
                    let cell = &mut grid[(y * size[0] + x) as usize];
                    assert!(!*cell, "({x}, {y}) twice");
                    *cell = true;
                }
            }
        }
        grid
    }

    fn drain(mut work: Work, rows: u32) -> Vec<PixRect> {
        let mut out = Vec::new();
        while let Some(b) = work.next_batch(rows) {
            assert!(b.height() <= rows.max(1));
            out.push(b);
        }
        assert!(work.is_done());
        out
    }

    #[test]
    fn rectangles_subtract_into_disjoint_parts() {
        let a = PixRect::new(0, 0, 10, 8);
        let b = PixRect::new(3, 2, 7, 5);
        let parts = a.minus(&b);
        let mut all = parts.clone();
        all.push(b);
        assert!(cover([10, 8], &all).iter().all(|c| *c));
        assert_eq!(a.minus(&PixRect::new(20, 20, 30, 30)), vec![a]);
        assert!(a.minus(&a).is_empty());
    }

    #[test]
    fn a_whole_image_does_the_view_first_and_covers_everything_once() {
        let size = [20, 14];
        let view = PixRect::new(3, 3, 17, 11);
        let mut work = Work::whole(size, view);
        assert_eq!(work.left(), 20 * 14);
        assert_eq!(work.visible_left(), view.area());
        // The view comes out first.
        let mut seen = 0;
        while !work.visible_done() {
            let b = work.next_batch(3).unwrap();
            assert_eq!(b.intersect(&view), b);
            seen += b.area();
        }
        assert_eq!(seen, view.area());
        let rest = drain(work, 3);
        assert!(rest.iter().all(|r| r.intersect(&view).is_empty()));
        let mut all = rest;
        all.push(view);
        assert!(cover(size, &all).iter().all(|c| *c));
    }

    #[test]
    fn exposed_strips_are_what_a_move_brings_in() {
        let size = [10, 8];
        for d in [
            [3, 0],
            [-2, 0],
            [0, 4],
            [0, -1],
            [3, -2],
            [-4, 5],
            [0, 0],
            [10, 0],
            [-30, 2],
        ] {
            let strips = exposed(d, size);
            let grid = cover(size, &strips);
            for y in 0..8i32 {
                for x in 0..10i32 {
                    let (sx, sy) = (x - d[0], y - d[1]);
                    let from_outside = !(0..10).contains(&sx) || !(0..8).contains(&sy);
                    assert_eq!(
                        grid[(y * 10 + x) as usize],
                        from_outside,
                        "{d:?} ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn a_shift_mid_render_still_covers_every_pixel_once() {
        // Half the image done, then a pan: what is left moves, the strips
        // come in, and together with the moved done part that is the image.
        let size = [24, 16];
        let view = PixRect::new(4, 4, 20, 12);
        let mut work = Work::whole(size, view);
        let mut done = Vec::new();
        for _ in 0..3 {
            done.push(work.next_batch(2).unwrap());
        }
        let d = [5, -3];
        work.shift(d);
        // The strips in view come first.
        let first = work.clone().next_batch(100).unwrap();
        assert!(exposed(d, size)
            .iter()
            .any(|s| !s.intersect(&first).is_empty()));
        let moved_done: Vec<PixRect> = done
            .iter()
            .map(|r| r.moved(d, size))
            .filter(|r| !r.is_empty())
            .collect();
        let mut all = drain(work, 4);
        all.extend(moved_done);
        assert!(cover(size, &all).iter().all(|c| *c));
    }

    #[test]
    fn a_finished_image_shifted_has_only_its_strips_to_do() {
        let size = [30, 20];
        let view = PixRect::new(5, 5, 25, 15);
        let mut work = Work::none(size, view);
        work.shift([-3, 2]);
        assert_eq!(
            work.left(),
            exposed([-3, 2], size)
                .iter()
                .map(PixRect::area)
                .sum::<u64>()
        );
        // Small pans inside the margin expose nothing in view.
        assert!(work.visible_done());
        let mut far = Work::none(size, view);
        far.shift([8, 0]);
        assert_eq!(far.visible_left(), 3 * 10);
    }

    #[test]
    fn the_margin_nearest_the_view_comes_first() {
        // A drag to the right: each move exposes a strip at the left edge,
        // and the strip exposed before moves nearer the view, which it
        // enters first.
        let size = [40, 30];
        let view = PixRect::new(10, 10, 30, 20);
        let mut work = Work::none(size, view);
        work.shift([4, 0]);
        work.shift([4, 0]);
        assert_eq!(work.next_batch(100), Some(PixRect::new(4, 0, 8, 30)));
        assert_eq!(work.next_batch(100), Some(PixRect::new(0, 0, 4, 30)));
        assert!(work.is_done());

        // Any moves, mid-render or not: the parts of the exposed strips in
        // view come first, then the margin by its distance from the view.
        let mut work = Work::whole(size, view);
        for d in [[3, -2], [-5, 4], [7, 1], [0, -6], [-2, 0]] {
            work.next_batch(2);
            work.shift(d);
            let in_view: Vec<PixRect> = exposed(d, size)
                .iter()
                .map(|s| s.intersect(&view))
                .filter(|r| !r.is_empty())
                .collect();
            let ahead: Vec<PixRect> = work.visible.iter().take(in_view.len()).copied().collect();
            assert_eq!(ahead, in_view, "{d:?}");
            let gaps: Vec<u32> = work.margin.iter().map(|r| r.gap(&view)).collect();
            assert!(gaps.is_sorted(), "{d:?}: {gaps:?}");
        }
    }

    #[test]
    fn gaps_count_the_pixels_between_rectangles() {
        let view = PixRect::new(10, 10, 30, 20);
        assert_eq!(PixRect::new(0, 0, 4, 30).gap(&view), 6);
        assert_eq!(PixRect::new(4, 0, 10, 30).gap(&view), 0);
        assert_eq!(PixRect::new(30, 22, 40, 30).gap(&view), 2);
        assert_eq!(PixRect::new(35, 0, 40, 3).gap(&view), 7);
        assert_eq!(view.gap(&view), 0);
    }

    #[test]
    fn batches_take_whole_rows_of_one_rectangle() {
        let mut work = Work::whole([10, 10], PixRect::whole([10, 10]));
        assert_eq!(work.front(), Some(PixRect::whole([10, 10])));
        assert_eq!(work.next_batch(4), Some(PixRect::new(0, 0, 10, 4)));
        assert_eq!(work.next_batch(0), Some(PixRect::new(0, 4, 10, 5)));
        assert_eq!(work.next_batch(100), Some(PixRect::new(0, 5, 10, 10)));
        assert_eq!(work.next_batch(1), None);
    }

    #[test]
    fn a_batch_is_whole_workgroups_and_ends_where_the_budget_cuts() {
        // 25 rows' worth: three workgroups, not those and then one row in a
        // submission of its own.
        let size = [64, 40];
        let mut work = Work::whole(size, PixRect::whole(size));
        let rects = work.next_rects(25 * 64, 16, true);
        assert_eq!(rects, [PixRect::new(0, 0, 64, 24)]);
        // Less than a workgroup's worth: what the budget allows.
        assert_eq!(
            work.next_rects(5 * 64, 16, true),
            [PixRect::new(0, 24, 64, 29)]
        );

        // A pan's strips: each whole while the budget lasts, then as much of
        // the next as it allows.
        let mut work = Work::none(size, PixRect::whole(size));
        work.shift([6, 4]);
        let strips = exposed([6, 4], size);
        assert_eq!(strips.len(), 2);
        let s = strips[1];
        let budget = strips[0].area() + 2 * u64::from(s.width());
        let rects = work.next_rects(budget, 16, true);
        assert_eq!(rects, [strips[0], PixRect::new(s.x0, s.y0, s.x1, s.y0 + 2)]);
        let mut work = Work::none(size, PixRect::whole(size));
        work.shift([6, 4]);
        assert_eq!(work.next_rects(1 << 20, 1, true), [strips[0]]);

        // Until the image is shown, a batch ends with its last pixels in
        // view, before the margin; after, it goes on into the margin.
        let view = PixRect::new(8, 8, 56, 32);
        let mut work = Work::whole(size, view);
        assert_eq!(work.next_rects(1 << 20, 16, true), [view]);
        let mut work = Work::whole(size, view);
        let rects = work.next_rects(1 << 20, 16, false);
        assert_eq!(rects[0], view);
        assert!(rects.len() > 1 && work.is_done());
    }
}
