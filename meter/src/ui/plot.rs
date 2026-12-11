// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The trend's grid and readings, drawn here into an image rather than as Slint paths: the software renderer
//! rasterizes a path's whole outline again whenever any of it is redrawn, and a noisy trace of a few hundred points
//! cost it some 35 ms a reading on the meter's core. Spans and dashes cost the same however the trace looks.
//!
//! Each column of time draws its readings twice. A faint band from the lowest to the highest, joined to the last
//! reading of the column before: together the bands are the envelope of every reading (the M4 reduction - first,
//! last, lowest, highest - draws a pixel-exact line of all of them). And their average as the bold line on top, held
//! flat across columns without a reading. An overload is a red tick at the top; the trace breaks where the history
//! says so (a settle, a hold, an overload).

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// How strongly the band covers the background (of 255): faint, so the average reads over it.
const BAND_ALPHA: u8 = 90;

/// One column of the chart in pixel rows, 0 at the top.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct ColPx {
    /// the column has readings: the rows of the first, the last, the highest (`top`), the lowest (`bottom`) and the
    /// average
    pub data: bool,
    pub first: u32,
    pub last: u32,
    pub top: u32,
    pub bottom: u32,
    pub mean: u32,
    /// an overload fell in the column
    pub ol: bool,
    /// the trace breaks before the column
    pub gap: bool,
}

/// Two pixel buffers taking turns: the image on the screen holds one, the next drawing goes into the other. A new
/// buffer for every drawing cost a fresh mapping and the kernel's zeroing of each of its pages (the allocator maps a
/// block this size on its own and unmaps it when it is freed): some 190 page faults a frame on the meter.
#[derive(Default)]
pub(super) struct Buffers {
    shown: Option<SharedPixelBuffer<Rgba8Pixel>>,
    spare: Option<SharedPixelBuffer<Rgba8Pixel>>,
}

impl Buffers {
    /// A buffer to draw into: the spare one the screen gave back, or a new one for a new size.
    fn take(&mut self, w: u32, h: u32) -> SharedPixelBuffer<Rgba8Pixel> {
        match self.spare.take() {
            Some(b) if (b.width(), b.height()) == (w, h) => b,
            _ => SharedPixelBuffer::<Rgba8Pixel>::new(w, h),
        }
    }

    /// The drawing as the image for the screen; the one it replaces becomes the spare.
    fn give(&mut self, buf: SharedPixelBuffer<Rgba8Pixel>) -> Image {
        self.spare = self.shown.replace(buf.clone());
        Image::from_rgba8(buf)
    }
}

/// What the trend's image shows. An unchanged plot keeps its image, so the screen under it is not redrawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Plot {
    /// the image's size in pixels
    pub w: u32,
    pub h: u32,
    pub grid: [u8; 3],
    pub trace: [u8; 3],
    pub ol: [u8; 3],
    /// the rows of the value scale's lines and the columns of the time scale's
    pub hlines: Vec<u32>,
    pub vlines: Vec<u32>,
    /// the cursors' columns, drawn solid over the rest in `cursor`
    pub cursors: Vec<u32>,
    pub cursor: [u8; 3],
    /// lines across the chart behind the readings (the limits, REL's zero): their rows and colours
    pub marks: Vec<(u32, [u8; 3])>,
    /// one a pixel column, left to right
    pub cols: Vec<ColPx>,
}

impl Plot {
    /// The grid dashed (4 px on, 4 off), then the bands, then the average line two pixels thick, then the overload
    /// ticks. The rest stays transparent. Draws into the spare buffer, which the screen gave up when it took the
    /// image before (a buffer still shared is copied first, so a drawing never changes an image on the screen).
    pub fn draw(&self, bufs: &mut Buffers) -> Image {
        let (w, h) = (self.w as usize, self.h as usize);
        let mut buf = bufs.take(self.w, self.h);
        let px = buf.make_mut_slice();
        px.fill(Rgba8Pixel { r: 0, g: 0, b: 0, a: 0 });
        let mut fill = |x0: usize, y0: usize, x1: usize, y1: usize, [r, g, b]: [u8; 3], a: u8| {
            let (x1, y1) = (x1.min(w), y1.min(h));
            for y in y0..y1 {
                for p in px[y * w..y * w + w].get_mut(x0..x1).into_iter().flatten() {
                    *p = Rgba8Pixel { r, g, b, a };
                }
            }
        };
        for &y in &self.hlines {
            for x in (0..w).step_by(8) {
                fill(x, y as usize, x + 4, y as usize + 1, self.grid, 255);
            }
        }
        for &x in &self.vlines {
            for y in (0..h).step_by(8) {
                fill(x as usize, y, x as usize + 1, y + 4, self.grid, 255);
            }
        }
        for &(y, colour) in &self.marks {
            fill(0, y as usize, w, y as usize + 1, colour, 255);
        }
        // the bands: each from its lowest to its highest reading, reaching to the last reading before it
        let mut prev: Option<(usize, u32)> = None;
        for (x, c) in self.cols.iter().enumerate() {
            if c.gap {
                prev = None;
            }
            if c.data {
                let (mut top, mut bottom) = (c.top, c.bottom);
                if let Some((px0, last)) = prev {
                    fill(px0 + 1, last as usize, x, last as usize + 1, self.trace, BAND_ALPHA);
                    top = top.min(last);
                    bottom = bottom.max(last);
                }
                fill(x, top as usize, x + 1, bottom as usize + 1, self.trace, BAND_ALPHA);
                prev = Some((x, c.last));
            }
            if c.ol {
                prev = None;
            }
        }
        // the average line: from each column's average to the next, held flat across columns without readings
        let mut prev: Option<(usize, u32)> = None;
        for (x, c) in self.cols.iter().enumerate() {
            if c.gap {
                prev = None;
            }
            if c.data {
                let y = c.mean as usize;
                match prev {
                    Some((px0, p)) => {
                        let p = p as usize;
                        fill(px0 + 1, p.saturating_sub(1), x, p + 1, self.trace, 255);
                        fill(x.saturating_sub(1), p.min(y).saturating_sub(1), x + 1, p.max(y) + 1, self.trace, 255);
                    }
                    None => fill(x, y.saturating_sub(1), x + 2, y + 2, self.trace, 255),
                }
                prev = Some((x, c.mean));
            }
            if c.ol {
                fill(x, 0, x + 2, 4, self.ol, 255);
                prev = None;
            }
        }
        for &x in &self.cursors {
            fill(x as usize, 0, x as usize + 1, h, self.cursor, 255);
        }
        bufs.give(buf)
    }
}

/// The histogram's image (see `hist.rs`): the count scale's lines and the value scale's, dashed like the chart's
/// grid; the bars, solid from the bottom; the mean as a line two pixels wide, one standard deviation either side of it
/// dashed, in the marks' colour. The rest stays transparent.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct HistPlot {
    pub w: u32,
    pub h: u32,
    pub grid: [u8; 3],
    pub bar: [u8; 3],
    pub mark: [u8; 3],
    pub hlines: Vec<u32>,
    pub vlines: Vec<u32>,
    /// each bar: its first column, its last, and its top row
    pub bars: Vec<(u32, u32, u32)>,
    /// the mean's column, and the columns one standard deviation either side
    pub mean: Option<u32>,
    pub sigma: Vec<u32>,
}

impl HistPlot {
    pub fn draw(&self, bufs: &mut Buffers) -> Image {
        let (w, h) = (self.w as usize, self.h as usize);
        let mut buf = bufs.take(self.w, self.h);
        let px = buf.make_mut_slice();
        px.fill(Rgba8Pixel { r: 0, g: 0, b: 0, a: 0 });
        let mut fill = |x0: usize, y0: usize, x1: usize, y1: usize, [r, g, b]: [u8; 3]| {
            let (x1, y1) = (x1.min(w), y1.min(h));
            for y in y0..y1 {
                for p in px[y * w..y * w + w].get_mut(x0..x1).into_iter().flatten() {
                    *p = Rgba8Pixel { r, g, b, a: 255 };
                }
            }
        };
        for &y in &self.hlines {
            for x in (0..w).step_by(8) {
                fill(x, y as usize, x + 4, y as usize + 1, self.grid);
            }
        }
        for &x in &self.vlines {
            for y in (0..h).step_by(8) {
                fill(x as usize, y, x as usize + 1, y + 4, self.grid);
            }
        }
        for &(x0, x1, top) in &self.bars {
            fill(x0 as usize, top as usize, x1 as usize + 1, h, self.bar);
        }
        for &x in &self.sigma {
            for y in (0..h).step_by(6) {
                fill(x as usize, y, x as usize + 1, y + 3, self.mark);
            }
        }
        if let Some(x) = self.mean {
            fill(x as usize, 0, x as usize + 2, h, self.mark);
        }
        bufs.give(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_histogram_draws_its_bars_up_from_the_bottom_and_its_mean_across() {
        const BAR: [u8; 3] = [5, 5, 5];
        const MARK: [u8; 3] = [8, 8, 8];
        let p = HistPlot {
            w: 16,
            h: 10,
            grid: [1, 1, 1],
            bar: BAR,
            mark: MARK,
            bars: vec![(2, 4, 6)],
            mean: Some(10),
            ..Default::default()
        };
        let img = p.draw(&mut Buffers::default()).to_rgba8().unwrap();
        let at = |x: usize, y: usize| {
            let q = img.as_slice()[y * 16 + x];
            [q.r, q.g, q.b]
        };
        assert_eq!(at(3, 9), BAR, "the bar reaches the bottom");
        assert_eq!(at(3, 6), BAR, "and its top row");
        assert_ne!(at(3, 5), BAR, "not above it");
        assert_ne!(at(5, 9), BAR, "nor beside it");
        assert_eq!(at(10, 0), MARK, "the mean runs top to bottom");
        assert_eq!(at(11, 9), MARK, "two pixels wide");
    }

    const LINE: [u8; 3] = [9, 9, 9];

    fn plot(cols: Vec<ColPx>) -> Vec<Rgba8Pixel> {
        let p = Plot {
            w: 16,
            h: 16,
            grid: [1, 1, 1],
            trace: LINE,
            ol: [7, 0, 0],
            hlines: vec![8],
            vlines: vec![4],
            cols,
            ..Default::default()
        };
        p.draw(&mut Buffers::default()).to_rgba8().unwrap().as_slice().to_vec()
    }

    fn at(px: &[Rgba8Pixel], x: usize, y: usize) -> Rgba8Pixel {
        px[y * 16 + x]
    }

    fn reading(row: u32) -> ColPx {
        ColPx { data: true, first: row, last: row, top: row, bottom: row, mean: row, ..ColPx::default() }
    }

    #[test]
    fn the_grid_is_dashed_and_the_rest_clear() {
        let px = plot(vec![ColPx::default(); 16]);
        assert_eq!((at(&px, 0, 8).r, at(&px, 0, 8).a), (1, 255));
        assert_eq!(at(&px, 5, 8).a, 0, "a gap in the dash");
        assert_eq!(at(&px, 4, 0).r, 1, "a vertical line");
        assert_eq!(at(&px, 2, 2).a, 0, "nothing else");
    }

    #[test]
    fn the_band_spans_the_readings_and_the_average_is_bold() {
        let mut cols = vec![ColPx::default(); 16];
        cols[6] = ColPx { data: true, first: 3, last: 12, top: 2, bottom: 13, mean: 7, ..ColPx::default() };
        let px = plot(cols);
        assert_eq!(at(&px, 6, 2).a, BAND_ALPHA, "the highest reading");
        assert_eq!(at(&px, 6, 13).a, BAND_ALPHA, "the lowest");
        assert_eq!(at(&px, 6, 7), Rgba8Pixel { r: 9, g: 9, b: 9, a: 255 }, "the average over it");
        assert_eq!(at(&px, 6, 1).a, 0);
    }

    #[test]
    fn readings_join_across_empty_columns_and_a_gap_breaks() {
        let mut cols = vec![ColPx::default(); 16];
        cols[2] = reading(5);
        cols[9] = reading(10);
        cols[12] = ColPx { gap: true, ..reading(3) };
        let px = plot(cols);
        assert_eq!(at(&px, 5, 5).a, 255, "held flat from the reading before");
        assert_eq!(at(&px, 8, 7).a, 255, "then the step to the next");
        assert_eq!(at(&px, 11, 6).a, 0, "no join into the column after a gap");
    }

    #[test]
    fn an_overload_is_a_red_tick_and_breaks_the_line() {
        let mut cols = vec![ColPx::default(); 16];
        cols[3] = reading(10);
        cols[5] = ColPx { ol: true, ..ColPx::default() };
        cols[8] = reading(10);
        let px = plot(cols);
        assert_eq!(at(&px, 5, 1), Rgba8Pixel { r: 7, g: 0, b: 0, a: 255 });
        assert_eq!(at(&px, 6, 10).a, 0, "no line through the overload");
    }

    #[test]
    fn a_reused_buffer_draws_what_a_new_one_does() {
        let full = Plot { w: 16, h: 16, trace: LINE, cols: vec![reading(3); 16], ..Default::default() };
        let empty = Plot { w: 16, h: 16, trace: LINE, cols: vec![ColPx::default(); 16], ..Default::default() };
        let px = |i: &Image| i.to_rgba8().unwrap().as_slice().to_vec();
        let mut bufs = Buffers::default();
        let first = full.draw(&mut bufs);
        let second = empty.draw(&mut bufs);
        // the screen dropped the first image when it took the second: the third drawing reuses its buffer
        drop(first);
        let third = empty.draw(&mut bufs);
        assert_eq!(px(&third), px(&empty.draw(&mut Buffers::default())), "nothing of the first drawing is left");
        assert_eq!(px(&second), px(&third));
        // a buffer the screen still shows is not drawn over
        let mut bufs = Buffers::default();
        let a = full.draw(&mut bufs);
        let _b = empty.draw(&mut bufs);
        let _c = empty.draw(&mut bufs);
        assert_eq!(px(&a), px(&full.draw(&mut Buffers::default())));
    }
}
