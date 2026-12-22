// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The charts' grids and readings, drawn here, straight into the pixels the screen has under Slint's items (under.rs).
//! Not as Slint paths: the software renderer rasterizes a path's whole outline again whenever any of it is redrawn,
//! and a noisy trace of a few hundred points cost it some 35 ms a reading on the meter's core. And not as an image of
//! the screen either: one was cleared, covered and blended in again at every column the readings moved. Spans and
//! dashes cost the same however the trace looks.
//!
//! A chart is drawn on the colour of the panel it lies in; what covers that only partly (the grid's dots, the bands)
//! is mixed with it here, the way Slint would blend it.
//!
//! Each column of time draws its readings twice. A faint band from the lowest to the highest, joined to the last
//! reading of the column before: together the bands are the envelope of every reading (the M4 reduction - first,
//! last, lowest, highest - draws a pixel-exact line of all of them). And their average as the bold line on top, held
//! flat across columns without a reading. An overload is a red tick at the top; the trace breaks at an overload, a
//! range set by hand, a counter without a signal, and where no reading came for longer than [`Plot::join`] columns
//! (a hold, a trigger wait) - not at the short pauses of autorange's steps or a die probe.

use super::under::word;

/// How strongly the band covers the background (of 255): faint, so the average reads over it.
const BAND_ALPHA: u8 = 90;
/// The grid's dots, the shade of one standard deviation either side of the average, and the average's line (two
/// pixels thick, so quieter than the readings' own).
const DOT_ALPHA: u8 = 128;
const SHADE_ALPHA: u8 = 18;
const MEAN_ALPHA: u8 = 115;
/// How far apart the grid's dots are, about: each stretch between two crossings is divided evenly, so every line's
/// dots fall on the crossings and the lines read as one lattice.
const DOT_PITCH: f64 = 7.0;
/// A dashed mark's dash, and the gap after it, in pixels.
const DASH: usize = 4;

/// A colour covering `ground` at `a` of 255, as the frame's word: each channel what Slint's blending of a pixel of
/// that alpha over the ground gives (xrgb.rs), so a chart looks as it did as an image of the screen.
pub(super) fn ink(ground: [u8; 3], colour: [u8; 3], a: u8) -> u32 {
    let keep = u16::from(u8::MAX - a);
    let mix = |old: u8, new: u8| {
        ((u16::from(old) * keep / 255) as u8).wrapping_add((u16::from(new) * u16::from(a) / 255) as u8)
    };
    word([mix(ground[0], colour[0]), mix(ground[1], colour[1]), mix(ground[2], colour[2])])
}

/// A chart's pixels: `w` columns and `h` rows of pixels whose rows are `stride` long (they may reach past the chart),
/// on `ground`.
struct Area<'a> {
    px: &'a mut [u32],
    stride: usize,
    w: usize,
    h: usize,
    ground: [u8; 3],
}

impl Area<'_> {
    fn h(&self) -> usize {
        self.h
    }

    /// Fills the rows `y0..y1` of the columns `x0..x1`, as far as they are the chart's, with a colour at `a` of 255
    /// over the ground (not over what was drawn there before: the last one drawn shows).
    fn fill(&mut self, (x0, y0): (usize, usize), (x1, y1): (usize, usize), colour: [u8; 3], a: u8) {
        let (x1, y1) = (x1.min(self.w), y1.min(self.h()));
        if x0 >= x1 {
            return;
        }
        let ink = ink(self.ground, colour, a);
        for y in y0..y1 {
            self.px[y * self.stride + x0..y * self.stride + x1].fill(ink);
        }
    }

    /// The dotted lattice: a dot a pixel on every line of `rows` and of `columns` (the chart's edges with them),
    /// spaced evenly between the crossings.
    fn lattice(&mut self, rows: &[u32], columns: &[u32], colour: [u8; 3]) {
        let (w, h) = (self.w, self.h());
        if w == 0 || h == 0 {
            return;
        }
        let with_edges = |inner: &[u32], last: usize| {
            let mut v: Vec<usize> = std::iter::once(0)
                .chain(inner.iter().map(|&x| (x as usize).min(last)))
                .chain(std::iter::once(last))
                .collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let (xs, ys) = (with_edges(columns, w - 1), with_edges(rows, h - 1));
        let dot = ink(self.ground, colour, DOT_ALPHA);
        // the places of the dots along one line, through its crossings `at`
        let along = |at: &[usize]| {
            let mut out = vec![at[0]];
            for p in at.windows(2) {
                let (a, b) = (p[0] as f64, p[1] as f64);
                let n = ((b - a) / DOT_PITCH).round().max(1.0) as usize;
                out.extend((1..=n).map(|j| (a + (b - a) * j as f64 / n as f64).round() as usize));
            }
            out
        };
        let (dx, dy) = (along(&xs), along(&ys));
        for &y in &ys {
            for &x in &dx {
                self.px[y * self.stride + x] = dot;
            }
        }
        for &x in &xs {
            for &y in &dy {
                self.px[y * self.stride + x] = dot;
            }
        }
    }
}

/// An arrow right of the chart, pointing left at a row: the mark of a statistic on the chart's scale. Hollow when the
/// value lies beyond the scale and the arrow stands at its edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Arrow {
    pub row: u32,
    pub colour: [u8; 3],
    pub hollow: bool,
}

/// An arrow's size, and the gap between the chart and it.
const ARROW_W: usize = 8;
const ARROW_H: usize = 10;
const ARROW_GAP: usize = 2;

/// How much of each pixel of an arrow's box the arrow covers, of 255: a triangle from the box's right side to its
/// left middle, its outline 1.5 px thick with round corners; `hollow`, the outline alone. Sixteen samples a pixel.
fn arrow_mask(hollow: bool) -> [[u8; ARROW_W]; ARROW_H] {
    const P: [(f64, f64); 3] = [(7.25, 0.75), (7.25, 9.25), (0.75, 5.0)];
    let edges = [(P[0], P[1]), (P[1], P[2]), (P[2], P[0])];
    let near = |(x, y): (f64, f64), ((ax, ay), (bx, by)): ((f64, f64), (f64, f64))| {
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (x - ax - t * dx).hypot(y - ay - t * dy) <= 0.75
    };
    // inside the triangle: on the same side of its three edges
    let inside = |(x, y): (f64, f64)| {
        let side = |((ax, ay), (bx, by)): ((f64, f64), (f64, f64))| (bx - ax) * (y - ay) - (by - ay) * (x - ax) >= 0.0;
        edges.iter().all(|&e| side(e)) || edges.iter().all(|&e| !side(e))
    };
    let mut mask = [[0u8; ARROW_W]; ARROW_H];
    for (y, row) in mask.iter_mut().enumerate() {
        for (x, m) in row.iter_mut().enumerate() {
            let hits = (0..16)
                .filter(|k| {
                    let p = (x as f64 + (f64::from(k % 4) + 0.5) / 4.0, y as f64 + (f64::from(k / 4) + 0.5) / 4.0);
                    edges.iter().any(|&e| near(p, e)) || (!hollow && inside(p))
                })
                .count();
            *m = (hits * 255 / 16) as u8;
        }
    }
    mask
}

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
    /// the average lies beyond the scale: -1 over its top, 1 under its bottom (`mean` is then the edge's row)
    pub beyond: i8,
    /// an overload fell in the column
    pub ol: bool,
    /// the trace breaks before the column
    pub gap: bool,
}

/// A line across the chart at a value: its row and colour; dashed for a reference rather than a bound.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Mark {
    pub row: u32,
    pub colour: [u8; 3],
    pub dashed: bool,
}

/// A line of text the trend's picture draws (glyphs.rs): where its pen starts across and its baseline, from the
/// picture's top left; its text, its size in pixels and its colour.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Label {
    pub x: f32,
    pub base: f32,
    pub text: String,
    pub size: u8,
    pub rgb: [u8; 3],
}

/// What the trend draws across the section's band: the band's colour, the plot ([`Plot::size`]) with its top left at
/// `plot_at`, and the labels around it - the scale's, the time's, the strip's. An unchanged picture is not drawn
/// again.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Picture {
    pub w: u32,
    pub h: u32,
    pub ground: [u8; 3],
    pub plot: Plot,
    pub plot_at: (u32, u32),
    pub labels: Vec<Label>,
}

impl Picture {
    /// Draws into `px`, rows of `stride` from the picture's top left: the ground where the plot is not (it draws its
    /// own), the plot, and the labels over both.
    pub fn draw(&self, px: &mut [u32], stride: usize, glyphs: &super::glyphs::Glyphs) {
        let (w, h) = (self.w as usize, self.h as usize);
        if w == 0 || h == 0 || stride < w || px.len() < (h - 1) * stride + w {
            return;
        }
        let ground = word(self.ground);
        let (x0, y0) = (self.plot_at.0 as usize, self.plot_at.1 as usize);
        let (pw, ph) = (self.plot.size().0 as usize, self.plot.size().1 as usize);
        let (x1, y1) = ((x0 + pw).min(w), (y0 + ph).min(h));
        for y in 0..h {
            let row = &mut px[y * stride..y * stride + w];
            if (y0..y1).contains(&y) {
                row[..x0.min(w)].fill(ground);
                row[x1..].fill(ground);
            } else {
                row.fill(ground);
            }
        }
        if x1 > x0 && y1 > y0 {
            self.plot.draw(&mut px[y0 * stride + x0..], stride);
        }
        for l in &self.labels {
            glyphs.draw(px, stride, (w, h), l.x, l.base, &l.text, l.size, l.rgb);
        }
    }
}

/// What the trend's chart shows. An unchanged plot is not drawn again, and the screen over it is left alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Plot {
    /// the chart's size in pixels
    pub w: u32,
    pub h: u32,
    /// the colour it is drawn on
    pub ground: [u8; 3],
    pub grid: [u8; 3],
    pub trace: [u8; 3],
    pub ol: [u8; 3],
    /// the rows of the value scale's lines and the columns of the time scale's
    pub hlines: Vec<u32>,
    pub vlines: Vec<u32>,
    /// the cursors' columns, drawn solid over the rest in `cursor`
    pub cursors: Vec<u32>,
    pub cursor: [u8; 3],
    /// lines across the chart behind the readings: the limits solid, REL's zero dashed
    pub marks: Vec<Mark>,
    /// the statistics behind everything, in `shade`: the rows one standard deviation above and below the average, as
    /// a faint band between them, and the average's row, as a line
    pub shade: [u8; 3],
    pub band: Option<(u32, u32)>,
    pub mean: Option<u32>,
    /// what is drawn beyond the chart for the marks' arrows: `margin` columns at its right, and `reach` rows above
    /// and below it, so an arrow at the chart's first or last row is whole. They are drawn here, not items of the
    /// screen: Slint blends a `Path` once for every rectangle of a drawing it lies in, and where two of those overlap
    /// its edges come out bolder than in a whole frame
    pub margin: u32,
    pub reach: u32,
    pub arrows: Vec<Arrow>,
    /// one a pixel column, left to right
    pub cols: Vec<ColPx>,
    /// the most columns without a reading the trace is held across; past them it breaks
    pub join: u32,
}

impl Plot {
    /// What it draws: the chart with its margin and the rows the arrows reach over.
    pub fn size(&self) -> (u32, u32) {
        (self.w + self.margin, self.h + 2 * self.reach)
    }

    /// Draws into `all`, pixels in rows of `stride` from the top left corner of what it draws ([`Plot::size`]): the
    /// ground; the statistics' band and line, then the grid as a dotted lattice, the marks, the bands, the average
    /// line two pixels thick and the overload ticks; beside the chart the arrows.
    pub fn draw(&self, all: &mut [u32], stride: usize) {
        let (w, h) = (self.w as usize, self.h as usize);
        let top = self.reach as usize;
        let (iw, ih) = (self.size().0 as usize, self.size().1 as usize);
        if iw == 0 || ih == 0 || stride < iw || all.len() < (ih - 1) * stride + iw {
            return;
        }
        for y in 0..ih {
            all[y * stride..y * stride + iw].fill(word(self.ground));
        }
        let mut area = Area { px: &mut all[top * stride..], stride, w, h, ground: self.ground };
        if let Some((top, bottom)) = self.band {
            area.fill((0, top as usize), (w, bottom as usize + 1), self.shade, SHADE_ALPHA);
        }
        if let Some(y) = self.mean {
            area.fill((0, (y as usize).saturating_sub(1)), (w, y as usize + 1), self.shade, MEAN_ALPHA);
        }
        area.lattice(&self.hlines, &self.vlines, self.grid);
        for m in &self.marks {
            let y = m.row as usize;
            if m.dashed {
                for x in (0..w).step_by(2 * DASH) {
                    area.fill((x, y), (x + DASH, y + 1), m.colour, 255);
                }
            } else {
                area.fill((0, y), (w, y + 1), m.colour, 255);
            }
        }
        // the bands: each from its lowest to its highest reading, reaching to the last reading before it
        let join = self.join as usize;
        let mut prev: Option<(usize, u32)> = None;
        for (x, c) in self.cols.iter().enumerate() {
            if c.gap || prev.is_some_and(|(px0, _)| x - px0 - 1 > join) {
                prev = None;
            }
            if c.data {
                let (mut top, mut bottom) = (c.top, c.bottom);
                if let Some((px0, last)) = prev {
                    area.fill((px0 + 1, last as usize), (x, last as usize + 1), self.trace, BAND_ALPHA);
                    top = top.min(last);
                    bottom = bottom.max(last);
                }
                area.fill((x, top as usize), (x + 1, bottom as usize + 1), self.trace, BAND_ALPHA);
                prev = Some((x, c.last));
            }
            if c.ol {
                prev = None;
            }
        }
        // the average line: from each column's average to the next, held flat across columns without readings. An
        // average beyond the scale is no line along its edge: the line goes to the edge from an average on the scale
        // and comes back from it to the next one that is, and from one beyond to the next there is none - readings
        // that scatter wider than the scale (those of a range set too high, under one set since) are their band
        let mut prev: Option<(usize, u32, bool)> = None;
        for (x, c) in self.cols.iter().enumerate() {
            if c.gap || prev.is_some_and(|(px0, _, _)| x - px0 - 1 > join) {
                prev = None;
            }
            if c.data {
                let (y, on) = (c.mean as usize, c.beyond == 0);
                match prev {
                    Some((px0, p, was_on)) => {
                        let p = p as usize;
                        if was_on {
                            area.fill((px0 + 1, p.saturating_sub(1)), (x, p + 1), self.trace, 255);
                        }
                        if was_on || on {
                            area.fill(
                                (x.saturating_sub(1), p.min(y).saturating_sub(1)),
                                (x + 1, p.max(y) + 1),
                                self.trace,
                                255,
                            );
                        }
                    }
                    None if on => area.fill((x, y.saturating_sub(1)), (x + 2, y + 2), self.trace, 255),
                    None => {}
                }
                prev = Some((x, c.mean, on));
            }
            if c.ol {
                area.fill((x, 0), (x + 2, 4), self.ol, 255);
                prev = None;
            }
        }
        for &x in &self.cursors {
            area.fill((x as usize, 0), (x as usize + 1, h), self.cursor, 255);
        }
        // the arrows, each about its row; where two meet, the stronger ink of either
        let mut inked = vec![0u8; ARROW_W * ih];
        for arrow in &self.arrows {
            for (dy, row) in arrow_mask(arrow.hollow).iter().enumerate() {
                let Some(y) = (top + arrow.row as usize + dy).checked_sub(ARROW_H / 2).filter(|y| *y < ih) else {
                    continue;
                };
                for (dx, &a) in row.iter().enumerate() {
                    let x = w + ARROW_GAP + dx;
                    if x < iw && a >= inked[y * ARROW_W + dx] && a > 0 {
                        inked[y * ARROW_W + dx] = a;
                        all[y * stride + x] = ink(self.ground, arrow.colour, a);
                    }
                }
            }
        }
    }
}

/// The histogram's chart (see `hist.rs`): the share scale's lines and the value scale's as the chart's dotted
/// lattice; one standard deviation either side of the mean as a faint band; the bars from the bottom; over them the
/// mean as a line in the marks' colour and the limits as the bar graph draws them. All on `ground`.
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
    /// the mean's column, and the columns one standard deviation below and above it (a faint band between them)
    pub mean: Option<u32>,
    pub sigma: Option<(u32, u32)>,
    /// the limits' columns, as lines in `limit`, each in a cut of `ground`
    pub limits: Vec<u32>,
    pub limit: [u8; 3],
    pub ground: [u8; 3],
}

/// How strongly a histogram's bars cover what is behind them (of 255).
const BAR_ALPHA: u8 = 204;

impl HistPlot {
    /// Draws into `px`, pixels in rows of `stride` from the chart's top left corner.
    pub fn draw(&self, px: &mut [u32], stride: usize) {
        let (w, h) = (self.w as usize, self.h as usize);
        if w == 0 || h == 0 || stride < w || px.len() < (h - 1) * stride + w {
            return;
        }
        for y in 0..h {
            px[y * stride..y * stride + w].fill(word(self.ground));
        }
        let mut area = Area { px, stride, w, h, ground: self.ground };
        // one standard deviation either side of the mean, faint, under the grid and the bars; then over them the mean
        // as a line and the limits, each in its cut
        if let Some((a, b)) = self.sigma {
            area.fill((a as usize, 0), (b as usize + 1, h), self.mark, SHADE_ALPHA);
        }
        area.lattice(&self.hlines, &self.vlines, self.grid);
        for &(x0, x1, top) in &self.bars {
            area.fill((x0 as usize, top as usize), (x1 as usize + 1, h), self.bar, BAR_ALPHA);
        }
        if let Some(x) = self.mean {
            area.fill(((x as usize).saturating_sub(1), 0), (x as usize + 1, h), self.mark, MEAN_ALPHA);
        }
        for &x in &self.limits {
            let x = x as usize;
            area.fill((x.saturating_sub(2), 0), (x + 2, h), self.ground, 255);
            area.fill((x.saturating_sub(1), 0), (x + 1, h), self.limit, 255);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUND: [u8; 3] = [40, 44, 48];
    const LINE: [u8; 3] = [9, 9, 9];

    /// What a plot draws, a row after the other.
    fn drawn(p: &Plot) -> Vec<u32> {
        let (w, h) = p.size();
        let mut px = vec![0; (w * h) as usize];
        p.draw(&mut px, w as usize);
        px
    }

    fn hist(p: &HistPlot) -> Vec<u32> {
        let mut px = vec![0; (p.w * p.h) as usize];
        p.draw(&mut px, p.w as usize);
        px
    }

    #[test]
    fn ink_is_what_slint_blends() {
        use slint::platform::software_renderer::{PremultipliedRgbaColor, TargetPixel};
        for a in [0u8, 1, 18, 90, 115, 128, 204, 254, 255] {
            for colour in [[0u8, 0, 0], [255, 255, 255], [240, 240, 22], [9, 130, 200]] {
                for ground in [[0u8, 0, 0], [255, 255, 255], [24, 26, 27], [200, 10, 99]] {
                    let mut px = super::super::xrgb::Xrgb8888(word(ground));
                    let pre = |c: u8| (u16::from(c) * u16::from(a) / 255) as u8;
                    px.blend(PremultipliedRgbaColor {
                        red: pre(colour[0]),
                        green: pre(colour[1]),
                        blue: pre(colour[2]),
                        alpha: a,
                    });
                    assert_eq!(ink(ground, colour, a), px.0, "{colour:?} at {a} over {ground:?}");
                }
            }
        }
        assert_eq!(ink(GROUND, LINE, 255), word(LINE), "opaque: the colour itself");
        assert_eq!(ink(GROUND, LINE, 0), word(GROUND), "clear: the ground");
    }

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
            ground: GROUND,
            ..Default::default()
        };
        let px = hist(&p);
        let at = |x: usize, y: usize| px[y * 16 + x];
        let (bar, mark) = (ink(GROUND, BAR, BAR_ALPHA), ink(GROUND, MARK, MEAN_ALPHA));
        assert_eq!(at(3, 9), bar, "the bar reaches the bottom");
        assert_eq!(at(3, 6), bar, "and its top row");
        assert_ne!(at(3, 5), bar, "not above it");
        assert_ne!(at(5, 9), bar, "nor beside it");
        assert_eq!(at(10, 0), mark, "the mean runs top to bottom");
        assert_eq!(at(9, 9), mark, "two pixels wide");
    }

    #[test]
    fn a_histogram_shades_one_deviation_and_cuts_its_limits_through_the_bars() {
        const BAR: [u8; 3] = [5, 5, 5];
        const MARK: [u8; 3] = [8, 8, 8];
        const LIMIT: [u8; 3] = [3, 9, 3];
        let p = HistPlot {
            w: 24,
            h: 10,
            bar: BAR,
            mark: MARK,
            bars: vec![(4, 20, 2)],
            sigma: Some((12, 16)),
            limits: vec![8],
            limit: LIMIT,
            ground: GROUND,
            ..Default::default()
        };
        let px = hist(&p);
        let at = |x: usize, y: usize| px[y * 24 + x];
        let bar = ink(GROUND, BAR, BAR_ALPHA);
        assert_eq!(at(14, 0), ink(GROUND, MARK, SHADE_ALPHA), "the band above the bars");
        assert_eq!(at(14, 5), bar, "the bars over it");
        assert_eq!(at(18, 0), word(GROUND), "nothing outside the band");
        assert_eq!((at(7, 5), at(8, 5)), (word(LIMIT), word(LIMIT)), "the limit, two pixels");
        assert_eq!((at(6, 5), at(9, 5)), (word(GROUND), word(GROUND)), "in its cut of the ground");
        assert_eq!(at(10, 5), bar);
    }

    fn plot(cols: Vec<ColPx>) -> Vec<u32> {
        plot_joined(cols, 16)
    }

    /// The test chart, its trace held across at most `join` columns without a reading.
    fn plot_joined(cols: Vec<ColPx>, join: u32) -> Vec<u32> {
        let p = Plot {
            w: 16,
            h: 16,
            ground: GROUND,
            grid: [1, 1, 1],
            trace: LINE,
            ol: [7, 0, 0],
            hlines: vec![8],
            vlines: vec![4],
            cols,
            join,
            ..Default::default()
        };
        drawn(&p)
    }

    fn at(px: &[u32], x: usize, y: usize) -> u32 {
        px[y * 16 + x]
    }

    fn reading(row: u32) -> ColPx {
        ColPx { data: true, first: row, last: row, top: row, bottom: row, mean: row, ..ColPx::default() }
    }

    #[test]
    fn the_grid_is_a_dotted_lattice_and_the_rest_the_ground() {
        let px = plot(vec![ColPx::default(); 16]);
        let dot = ink(GROUND, [1, 1, 1], DOT_ALPHA);
        assert_eq!(at(&px, 0, 8), dot);
        assert_eq!(at(&px, 5, 8), word(GROUND), "between two dots");
        assert_eq!(at(&px, 4, 0), dot, "a vertical line");
        assert_eq!(at(&px, 2, 2), word(GROUND), "nothing else");
        // a dot on every crossing, the frame's edges with them
        for (x, y) in [(0, 0), (4, 0), (15, 0), (0, 8), (4, 8), (15, 8), (0, 15), (4, 15), (15, 15)] {
            assert_eq!(at(&px, x, y), dot, "the crossing at {x},{y}");
        }
    }

    #[test]
    fn the_lattice_spaces_its_dots_evenly_between_the_crossings() {
        let mut px = vec![0u32; 30 * 3];
        Area { px: &mut px, stride: 30, w: 30, h: 3, ground: GROUND }.lattice(&[], &[21], [1, 1, 1]);
        let dots: Vec<usize> = (0..30).filter(|&x| px[x] != 0).collect();
        assert_eq!(dots, [0, 7, 14, 21, 29], "three steps of 7 to the line, one of 8 to the edge");
    }

    #[test]
    fn the_statistics_lie_behind_the_readings() {
        const SHADE: [u8; 3] = [6, 6, 6];
        let mut cols = vec![ColPx::default(); 16];
        cols[6] = reading(10);
        let p = Plot {
            w: 16,
            h: 16,
            ground: GROUND,
            trace: LINE,
            shade: SHADE,
            band: Some((4, 12)),
            mean: Some(10),
            cols,
            ..Default::default()
        };
        let px = drawn(&p);
        let shade = |a: u8| ink(GROUND, SHADE, a);
        assert_eq!(at(&px, 2, 5), shade(SHADE_ALPHA), "one deviation either side of the average");
        assert_eq!(at(&px, 2, 3), word(GROUND), "and no further");
        assert_eq!((at(&px, 2, 9), at(&px, 2, 10)), (shade(MEAN_ALPHA), shade(MEAN_ALPHA)), "the average, two pixels");
        assert_eq!(at(&px, 6, 10), word(LINE), "the readings over it");
    }

    #[test]
    fn the_arrows_stand_beside_the_chart_whole_at_its_first_and_last_row() {
        const INK: [u8; 3] = [3, 3, 3];
        let p = Plot {
            w: 16,
            h: 16,
            ground: GROUND,
            trace: LINE,
            margin: 12,
            reach: 5,
            arrows: vec![Arrow { row: 0, colour: INK, hollow: false }, Arrow { row: 15, colour: INK, hollow: true }],
            cols: vec![reading(8); 16],
            ..Default::default()
        };
        assert_eq!(p.size(), (28, 26));
        let px = drawn(&p);
        let at = |x: usize, y: usize| px[y * 28 + x];
        let ground = word(GROUND);
        // the chart starts under the rows the arrows reach over; its readings stay inside it
        assert_eq!(at(3, 5 + 8), word(LINE));
        assert!((16..28).all(|x| at(x, 5 + 8) == ground), "nothing of the readings in the margin");
        // the first arrow about row 0: its tip at the chart's side, its back five rows above and below
        assert_eq!(at(16 + 2 + 1, 5), word(INK), "the tip, full");
        assert!(
            at(16 + 2 + 7, 1) != ground && at(16 + 2 + 7, 9) != ground,
            "the back reaches over the chart's first row"
        );
        assert_eq!(at(16 + 2 + 5, 5), word(INK), "filled");
        // the last about row 15, hollow: an outline around nothing
        assert_eq!(at(16 + 2 + 5, 5 + 15), ground, "hollow inside");
        assert!(
            at(16 + 2 + 7, 5 + 15 + 4) != ground && at(16 + 2 + 7, 5 + 15 - 4) != ground,
            "its back whole under the last row"
        );
    }

    #[test]
    fn a_limit_is_a_solid_line_and_a_reference_a_dashed_one() {
        let p = Plot {
            w: 16,
            h: 16,
            ground: GROUND,
            marks: vec![
                Mark { row: 3, colour: [4, 4, 4], dashed: false },
                Mark { row: 9, colour: [5, 5, 5], dashed: true },
            ],
            cols: vec![ColPx::default(); 16],
            ..Default::default()
        };
        let px = drawn(&p);
        assert!((1..15).all(|x| at(&px, x, 3) == word([4, 4, 4])), "solid from edge to edge");
        let dashed: Vec<bool> = (0..16).map(|x| at(&px, x, 9) == word([5, 5, 5])).collect();
        assert_eq!(
            dashed,
            [true, true, true, true, false, false, false, false, true, true, true, true, false, false, false, false]
        );
    }

    #[test]
    fn the_band_spans_the_readings_and_the_average_is_bold() {
        let mut cols = vec![ColPx::default(); 16];
        cols[6] = ColPx { data: true, first: 3, last: 12, top: 2, bottom: 13, mean: 7, ..ColPx::default() };
        let px = plot(cols);
        let band = ink(GROUND, LINE, BAND_ALPHA);
        assert_eq!(at(&px, 6, 2), band, "the highest reading");
        assert_eq!(at(&px, 6, 13), band, "the lowest");
        assert_eq!(at(&px, 6, 7), word(LINE), "the average over it");
        assert_eq!(at(&px, 6, 1), word(GROUND));
    }

    #[test]
    fn readings_join_across_empty_columns_and_a_gap_breaks() {
        let mut cols = vec![ColPx::default(); 16];
        cols[2] = reading(5);
        cols[9] = reading(10);
        cols[12] = ColPx { gap: true, ..reading(3) };
        let px = plot(cols);
        assert_eq!(at(&px, 5, 5), word(LINE), "held flat from the reading before");
        assert_eq!(at(&px, 8, 7), word(LINE), "then the step to the next");
        assert_eq!(at(&px, 11, 6), word(GROUND), "no join into the column after a gap");
    }

    /// The trace is held across a short stretch without readings (autorange's steps, a die probe) and breaks after a
    /// long one (a hold).
    #[test]
    fn a_long_stretch_without_readings_breaks_the_trace() {
        let mut cols = vec![ColPx::default(); 16];
        cols[2] = reading(5);
        cols[5] = reading(5);
        cols[12] = reading(5);
        let px = plot_joined(cols, 3);
        assert_eq!(at(&px, 4, 5), word(LINE), "two columns without a reading: held");
        assert!((7..11).all(|x| at(&px, x, 5) == word(GROUND)), "six of them: a break");
        assert_eq!(at(&px, 12, 5), word(LINE), "the trace starts again");
    }

    #[test]
    fn an_average_beyond_the_scale_is_no_line_along_its_edge() {
        // on the scale at 2, then beyond its top for three columns (their rows the edge's), back on it at 9, and
        // then from over the top to under the bottom and back
        let beyond = |row: u32, side: i8| ColPx { beyond: side, ..reading(row) };
        let mut cols = vec![ColPx::default(); 16];
        cols[2] = reading(8);
        (cols[3], cols[4], cols[5]) = (beyond(0, -1), beyond(0, -1), beyond(0, -1));
        cols[9] = reading(6);
        (cols[11], cols[12], cols[13]) = (beyond(0, -1), beyond(15, 1), beyond(0, -1));
        let px = plot(cols);
        let band = ink(GROUND, LINE, BAND_ALPHA);
        assert_eq!(at(&px, 2, 4), word(LINE), "from the scale up to its edge");
        assert_eq!(at(&px, 4, 0), band, "no line along the edge: the band alone");
        assert_eq!(at(&px, 6, 0), band, "nor is the line held flat from an average beyond: the band's join alone");
        assert_eq!(at(&px, 8, 3), word(LINE), "back from the edge to the next one on the scale");
        assert_eq!(at(&px, 10, 3), word(LINE), "and up again");
        assert_eq!(at(&px, 12, 8), band, "from over the top to under the bottom: the readings' band, no line");
        assert!((0..16).all(|y| at(&px, 13, y) != word(LINE)), "none back either");
    }

    #[test]
    fn an_overload_is_a_red_tick_and_breaks_the_line() {
        let mut cols = vec![ColPx::default(); 16];
        cols[3] = reading(10);
        cols[5] = ColPx { ol: true, ..ColPx::default() };
        cols[8] = reading(10);
        let px = plot(cols);
        assert_eq!(at(&px, 5, 1), word([7, 0, 0]));
        assert_eq!(at(&px, 6, 10), word(GROUND), "no line through the overload");
    }

    #[test]
    fn a_drawing_leaves_nothing_of_the_one_before_and_nothing_beside_itself() {
        let arrows = vec![Arrow { row: 8, colour: LINE, hollow: false }];
        let full = Plot {
            w: 16,
            h: 16,
            ground: GROUND,
            trace: LINE,
            margin: 12,
            reach: 5,
            arrows,
            cols: vec![reading(3); 16],
            ..Default::default()
        };
        let empty = Plot { cols: vec![ColPx::default(); 16], arrows: Vec::new(), ..full.clone() };
        // into rows longer than the drawing, as the screen's are: the pixels beside it stay
        let (w, h) = (full.size().0 as usize, full.size().1 as usize);
        let stride = w + 9;
        let mut px = vec![0xabcdef; (h - 1) * stride + w];
        full.draw(&mut px, stride);
        empty.draw(&mut px, stride);
        let fresh = drawn(&empty);
        for y in 0..h {
            assert_eq!(px[y * stride..y * stride + w], fresh[y * w..(y + 1) * w], "row {y}");
            if y + 1 < h {
                assert!(px[y * stride + w..(y + 1) * stride].iter().all(|&p| p == 0xabcdef), "beside row {y}");
            }
        }
        // pixels too few for it: nothing is drawn
        let mut short = vec![0u32; 10];
        full.draw(&mut short, stride);
        assert!(short.iter().all(|&p| p == 0));
    }
}
