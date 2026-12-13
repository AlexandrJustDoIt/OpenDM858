// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The trend's grid and trace, drawn here into an image rather than as Slint paths: the software renderer
//! rasterizes a path's whole outline again whenever any of it is redrawn, and a noisy trace of a few hundred points
//! cost it some 35 ms a reading on the meter's core. Spans and dashes cost the same however the trace looks.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// What the trend's image shows. An unchanged plot keeps its image, so the screen under it is not redrawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Plot {
    /// the grid's size in pixels
    pub w: u32,
    pub h: u32,
    pub grid: [u8; 3],
    pub trace: [u8; 3],
    /// the trace in each pixel column from the left: the rows its samples span (top, bottom; one sample: the same
    /// row twice, many: their lowest and highest); `None` leaves a gap
    pub rows: Vec<Option<(u32, u32)>>,
    /// a histogram instead of the trace: each bar's height in pixels, the bars side by side across the width
    pub bars: Vec<u32>,
    /// a marker line down the histogram at this column (the mean)
    pub marker: Option<u32>,
    /// the steps of the scale: a dashed line across between each two (0: four, the histogram's)
    pub hlines: u32,
}

impl Plot {
    /// Three dashed lines across and seven down (4 px on, 4 off), then the trace two pixels thick: from each sample
    /// to the next a span two columns wide, a lone sample a short dot. The rest stays transparent.
    pub fn draw(&self) -> Image {
        let (w, h) = (self.w as usize, self.h as usize);
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(self.w, self.h);
        let px = buf.make_mut_slice();
        let mut fill = |x0: usize, y0: usize, x1: usize, y1: usize, [r, g, b]: [u8; 3]| {
            let (x1, y1) = (x1.min(w), y1.min(h));
            for y in y0..y1 {
                for p in px[y * w..y * w + w].get_mut(x0..x1).into_iter().flatten() {
                    *p = Rgba8Pixel { r, g, b, a: 255 };
                }
            }
        };
        let steps = if self.hlines == 0 { 4 } else { self.hlines as usize };
        for i in 1..steps {
            let y = h * i / steps;
            for x in (0..w).step_by(8) {
                fill(x, y, x + 4, y + 1, self.grid);
            }
        }
        for i in 1..8 {
            let x = w * i / 8;
            for y in (0..h).step_by(8) {
                fill(x, y, x + 1, y + 4, self.grid);
            }
        }
        let mut prev: Option<(usize, usize)> = None;
        for (x, span) in self.rows.iter().enumerate() {
            let Some((top, bottom)) = span.map(|(a, b)| (a.min(b) as usize, a.max(b) as usize)) else {
                prev = None;
                continue;
            };
            match prev {
                // from the last column's span to this one's: one band covering both, two columns wide
                Some((pt, pb)) => fill(x.saturating_sub(1), pt.min(top).saturating_sub(1), x + 1, pb.max(bottom) + 1, self.trace),
                None => fill(x, top.saturating_sub(1), x + 2, bottom + 2, self.trace),
            }
            prev = Some((top, bottom));
        }
        // the histogram: bars from the bottom, one pixel apart (when there is room for it)
        let n = self.bars.len();
        for (i, &bh) in self.bars.iter().enumerate() {
            let (x0, x1) = (w * i / n, w * (i + 1) / n);
            let x1 = if x1 - x0 > 2 { x1 - 1 } else { x1 };
            let top = h.saturating_sub((bh as usize).min(h));
            fill(x0, top, x1, h, self.trace);
        }
        if let Some(m) = self.marker {
            let m = m as usize;
            for y in (0..h).step_by(6) {
                fill(m, y, m + 2, y + 4, self.grid);
            }
        }
        Image::from_rgba8(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plot(rows: Vec<Option<u32>>) -> Vec<Rgba8Pixel> {
        let rows = rows.into_iter().map(|r| r.map(|y| (y, y))).collect();
        let p = Plot { w: 16, h: 16, grid: [1, 1, 1], trace: [9, 9, 9], rows, ..Default::default() };
        p.draw().to_rgba8().unwrap().as_slice().to_vec()
    }

    #[test]
    fn the_grid_is_dashed_and_the_rest_clear() {
        let px = plot(Vec::new());
        let at = |x: usize, y: usize| px[y * 16 + x];
        // across at rows 4, 8 and 12; down at columns 2, 4, ...
        assert_eq!(at(0, 4).a, 255);
        assert_eq!(at(3, 4).a, 255);
        assert_eq!(at(5, 4).a, 0);
        assert_eq!(at(2, 0).a, 255);
        assert_eq!(at(2, 5).a, 0);
        assert_eq!(at(1, 1).a, 0);
    }

    #[test]
    fn a_step_draws_a_span_between_the_samples() {
        let px = plot(vec![Some(1), Some(1), Some(10), None, Some(14)]);
        let trace = |x: usize, y: usize| px[y * 16 + x].r == 9;
        // flat: two rows thick; the step from row 1 to 10 fills columns 1 and 2 between them
        assert!(trace(0, 0) && trace(0, 1) && trace(1, 1));
        assert!((0..=10).all(|y| trace(1, y) && trace(2, y)));
        assert!(!trace(3, 5), "the gap breaks the trace");
        // the lone sample after the gap: a dot
        assert!(trace(4, 14) && trace(5, 14) && !trace(6, 14));
    }

    #[test]
    fn a_column_of_many_samples_spans_their_rows_and_bars_stand_on_the_bottom() {
        let p = Plot { w: 16, h: 16, grid: [1, 1, 1], trace: [9, 9, 9], rows: vec![Some((3, 12))], ..Default::default() };
        let px = p.draw().to_rgba8().unwrap().as_slice().to_vec();
        assert!((2..=13).all(|y| px[y * 16].r == 9), "the column covers 3..12 and a row beyond each end");
        let p = Plot { w: 16, h: 16, grid: [1, 1, 1], trace: [9, 9, 9], bars: vec![4, 16], ..Default::default() };
        let px = p.draw().to_rgba8().unwrap().as_slice().to_vec();
        let at = |x: usize, y: usize| px[y * 16 + x].r == 9;
        assert!(at(0, 15) && at(0, 12) && !at(0, 11), "the first bar is 4 high");
        assert!(at(8, 0) && at(14, 15) && !at(15, 15), "the second is full height, a gap at its right");
    }
}
