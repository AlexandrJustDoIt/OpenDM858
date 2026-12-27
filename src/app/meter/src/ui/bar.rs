// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The bar graph's track: the range and what lies past it, the fill from zero to the newest conversion, and the
//! limits as lines - as pixels of our own, in the band the screen has under its items across the reading card
//! (under.rs). The scale's ticks and numbers and the limits' values are items of the screen (ui/reading.slint): they
//! change with the range, the track with every conversion.
//!
//! A [`Bar`] says all there is to draw, in whole pixels; two of them say which columns differ ([`Bar::differs`]),
//! and only those are painted and brought to the frame: a conversion moves the fill's end by a pixel or two.

use std::ops::Range;

use opendm858_render::Rect;

/// How far a limit's line reaches past the track: the rows over and under it, and the columns beside its ends (a
/// limit at the scale's end stands half past it).
pub(super) const REACH: i32 = 3;
pub(super) const SIDE: i32 = 2;

/// The track as drawn. Columns count from its left end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Bar {
    /// the track's width and height
    pub w: i32,
    pub h: i32,
    /// the columns of the range; past them, to the track's ends, is what the range takes before it overloads
    pub range: (i32, i32),
    /// the columns of the fill (none: `(0, 0)`), and its colour
    pub fill: (i32, i32),
    pub ink: u32,
    /// the limits' lines: the column each stands before, lower first
    pub limits: [Option<i32>; 2],
    /// the colours, as the frame's words: the card's (about the track, and the cut a limit's line stands in), the
    /// over-range's, the range's, and a limit's line
    pub ground: u32,
    pub over: u32,
    pub unlit: u32,
    pub limit: u32,
}

impl Bar {
    /// The fill from `from` to `to`: none when it is empty or turned around.
    pub fn fill(from: i32, to: i32) -> (i32, i32) {
        if to > from {
            (from, to)
        } else {
            (0, 0)
        }
    }

    /// The drawing's size: the track with what the limits' lines reach past it.
    pub fn size(&self) -> (i32, i32) {
        (self.w + 2 * SIDE, self.h + 2 * REACH)
    }

    /// Paints the columns `cols` of the drawing into `px`, its pixels from the top left corner on in rows `stride`
    /// apart. In the screen's order: the card's colour, the track, the range on it, the fill, and each limit's line
    /// in its cut.
    pub fn paint(&self, px: &mut [u32], stride: usize, cols: Range<i32>) {
        let (dw, dh) = self.size();
        let (c0, c1) = (cols.start.max(0), cols.end.min(dw));
        // the track's columns `x0..x1` on the drawing's rows `y0..y1`, cut to the columns painted
        let mut layer = |x0: i32, x1: i32, (y0, y1): (i32, i32), colour: u32| {
            let (x0, x1) = ((x0 + SIDE).max(c0), (x1 + SIDE).min(c1));
            if x0 < x1 {
                for y in y0..y1 {
                    let at = y as usize * stride;
                    px[at + x0 as usize..at + x1 as usize].fill(colour);
                }
            }
        };
        let (all, track) = ((0, dh), (REACH, REACH + self.h));
        layer(-SIDE, self.w + SIDE, all, self.ground);
        layer(0, self.w, track, self.over);
        layer(self.range.0, self.range.1, track, self.unlit);
        layer(self.fill.0, self.fill.1, track, self.ink);
        for at in self.limits.into_iter().flatten() {
            layer(at - 2, at + 2, all, self.ground);
            layer(at - 1, at + 1, all, self.limit);
        }
    }

    /// What of the drawing is another than `was`'s: a rectangle of it (from its top left corner), or none. A fill
    /// that moved is the columns between where its ends were and are, on the track's rows; anything else is all.
    pub fn differs(&self, was: &Bar) -> Option<Rect> {
        if self == was {
            return None;
        }
        let (dw, dh) = self.size();
        if (Bar { fill: was.fill, ink: was.ink, ..*self }) != *was {
            return Some(Rect::new(0, 0, dw, dh));
        }
        let (a, b) = (was.fill, self.fill);
        let empty = |f: (i32, i32)| f.0 == f.1;
        let (lo, hi) = if empty(a) {
            b
        } else if empty(b) {
            a
        } else if self.ink != was.ink {
            (a.0.min(b.0), a.1.max(b.1))
        } else {
            // the same colour: only where one of them is and the other is not
            let lo = if a.0 != b.0 { a.0.min(b.0) } else { a.1.min(b.1) };
            let hi = if a.1 != b.1 { a.1.max(b.1) } else { a.0.max(b.0) };
            (lo, hi)
        };
        // (two empty fills in different colours differ in nothing drawn)
        (hi > lo).then(|| Rect::new(SIDE + lo, REACH, hi - lo, self.h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: u32 = 1;
    const OVER: u32 = 2;
    const UNLIT: u32 = 3;
    const INK: u32 = 4;
    const LIMIT: u32 = 5;

    /// A track of 20 x 2, its range the columns 2 to 18.
    fn bar(fill: (i32, i32)) -> Bar {
        Bar {
            w: 20,
            h: 2,
            range: (2, 18),
            fill,
            ink: INK,
            limits: [None; 2],
            ground: G,
            over: OVER,
            unlit: UNLIT,
            limit: LIMIT,
        }
    }

    /// The drawing of `b` alone, and its width.
    fn drawn(b: &Bar) -> (Vec<u32>, usize) {
        let (w, h) = b.size();
        let mut px = vec![0; (w * h) as usize];
        b.paint(&mut px, w as usize, 0..w);
        (px, w as usize)
    }

    #[test]
    fn the_track_is_the_range_with_the_fill_on_it_in_the_cards_colour() {
        let b = bar(Bar::fill(10, 14));
        assert_eq!(b.size(), (24, 8));
        let (px, w) = drawn(&b);
        let row = |y: usize| px[y * w..(y + 1) * w].to_vec();
        // over and under the track: the card's colour
        for y in [0, 1, 2, 5, 6, 7] {
            assert_eq!(row(y), [G; 24], "row {y}");
        }
        // the track: two columns of the card either side, the over-range, the range, the fill in it
        let track =
            [vec![G; 2], vec![OVER; 2], vec![UNLIT; 8], vec![INK; 4], vec![UNLIT; 4], vec![OVER; 2], vec![G; 2]]
                .concat();
        assert_eq!(row(3), track);
        assert_eq!(row(4), track);
        // no fill, and one turned around
        assert_eq!(Bar::fill(7, 7), (0, 0));
        assert_eq!(Bar::fill(9, 3), (0, 0));
        assert!(drawn(&bar((0, 0))).0.iter().all(|&p| p != INK));
    }

    #[test]
    fn a_limit_is_a_line_in_a_cut_through_the_track_and_past_it() {
        // one in the fill, and one at the scale's left end: half of it stands past the track
        let b = Bar { limits: [Some(0), Some(12)], ..bar(Bar::fill(10, 14)) };
        let (px, w) = drawn(&b);
        for y in 0..8 {
            let row = &px[y * w..(y + 1) * w];
            assert_eq!(
                row[..4],
                [G, LIMIT, LIMIT, G],
                "row {y}: the cut and the line, from two columns before the track"
            );
            assert_eq!(row[SIDE as usize + 10..SIDE as usize + 14], [G, LIMIT, LIMIT, G], "row {y}");
        }
        assert_eq!(px[3 * w + SIDE as usize + 9], UNLIT, "the fill starts under the cut");
        assert_eq!(px[3 * w + SIDE as usize + 14], UNLIT);
        // two that touch: the upper one's cut takes the lower one's second column, as the screen drew them in turn
        let b = Bar { limits: [Some(6), Some(8)], ..bar((0, 0)) };
        let (px, _) = drawn(&b);
        assert_eq!(px[SIDE as usize + 4..SIDE as usize + 10], [G, LIMIT, G, LIMIT, LIMIT, G]);
    }

    #[test]
    fn two_bars_differ_where_the_fill_moved() {
        let at = |lo: i32, n: i32| Some(Rect::new(SIDE + lo, REACH, n, 2));
        let a = bar(Bar::fill(10, 14));
        assert_eq!(a.differs(&a), None);
        assert_eq!(bar(Bar::fill(10, 15)).differs(&a), at(14, 1), "a column longer");
        assert_eq!(bar(Bar::fill(10, 11)).differs(&a), at(11, 3), "three shorter");
        assert_eq!(bar(Bar::fill(8, 14)).differs(&a), at(8, 2), "from the other end");
        assert_eq!(bar(Bar::fill(6, 10)).differs(&a), at(6, 8), "across the zero: both");
        assert_eq!(bar((0, 0)).differs(&a), at(10, 4), "gone");
        assert_eq!(a.differs(&bar((0, 0))), at(10, 4), "and there again");
        assert_eq!(bar((0, 0)).differs(&bar((0, 0))), None);
        // another colour: all that either fills
        let red = Bar { ink: 9, ..bar(Bar::fill(12, 16)) };
        assert_eq!(red.differs(&a), at(10, 6));
        assert_eq!((Bar { ink: 9, ..a }).differs(&a), at(10, 4));
        // anything else: the whole drawing
        let all = Some(Rect::new(0, 0, 24, 8));
        assert_eq!((Bar { limits: [Some(5), None], ..a }).differs(&a), all);
        assert_eq!((Bar { range: (0, 20), ..a }).differs(&a), all);
        assert_eq!((Bar { ground: 7, ..a }).differs(&a), all);
        assert_eq!((Bar { w: 21, ..a }).differs(&a), Some(Rect::new(0, 0, 25, 8)));
    }

    #[test]
    fn painting_what_differs_gives_the_bar_painted_whole() {
        // every step of a walk over the track, the limits and the colours: the columns `differs` names, painted over
        // the bar before, are the new bar's drawing
        let mut seed = 4242u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            ((seed >> 8) % n) as i32
        };
        let mut was = bar((0, 0));
        let (mut px, w) = drawn(&was);
        for step in 0..2000 {
            let (from, to) = (next(21), next(21));
            let mut b = Bar { ink: if next(8) == 0 { 9 } else { INK }, ..bar(Bar::fill(from.min(to), from.max(to))) };
            if next(10) == 0 {
                b.limits = [Some(next(21)), (next(2) == 0).then(|| next(21))];
            } else {
                b.limits = was.limits;
            }
            if let Some(r) = b.differs(&was) {
                assert!(
                    r.x >= 0 && r.y >= 0 && r.x + r.w <= b.size().0 && r.y + r.h <= b.size().1,
                    "step {step}: {r:?}"
                );
                b.paint(&mut px, w, r.x..r.x + r.w);
            }
            assert!(px == drawn(&b).0, "step {step}: {b:?} over {was:?}");
            was = b;
        }
    }
}
