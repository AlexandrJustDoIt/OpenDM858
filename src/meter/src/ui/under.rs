// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What the screen has under Slint's items: the window's colour, and two bands in the panel's colour with a drawing
//! of ours in each - across the section the chart on show (plot.rs), across the reading card the bar graph (bar.rs).
//!
//! Slint's software renderer clears what it draws again to the window's colour and then draws the items there.
//! [`Frame`] is the frame buffer it draws into, and fills that background itself: the window's colour, and in the
//! band the band's own pixels. So a chart is never an item of the screen. As an image it was cleared, covered by the
//! panel and then blended in pixel by pixel each time the readings moved a column - three passes over its hundred
//! thousand pixels after the one that drew it, on a core that moves memory slowly. Here it is one copy of its rows.
//! What lies over a chart - a cursor's read-out, a list, the menu with its shade - is drawn over it as over any
//! background, by Slint, in Slint's order.
//!
//! A band is the panel's whole width, so the panel is drawn as the two pieces above and below it (ui/section.slint,
//! ui/reading.slint) and nothing opaque of the screen lies between a drawing and the eye but what belongs over it.
//! While a page stands in the section's place the bands are off, and the window's colour is all there is.
//!
//! The bar graph follows every conversion, and its end moves a pixel or two at a time. A drawing of the screen
//! walks every item it has, whatever it then draws: on the meter that is two milliseconds for those pixels. So the
//! bar's band is watched ([`Under::watched`]): the frame knows which of the band's pixels it shows as they are -
//! filled from the band, and no item drawn over them since - and a change of those is copied straight into the
//! frame ([`Under::bare`], [`Under::copy`]), with no drawing of the screen at all. Where an item does lie over them (a
//! list, the menu's shade) the screen draws the place again, as it does a chart's. What lies over a band is not
//! asked of the app's state: [`Frame`] hears every line the renderer draws an item on.

use slint::platform::software_renderer::{PhysicalRegion, TargetPixelBuffer};
use slint::Brush;

use opendm858_render::Rect;

use super::xrgb::Xrgb8888;

/// The band and what is drawn into it.
pub(super) struct Under {
    /// the band on the screen, and its pixels: XRGB words, rows of `band.w`
    band: Rect,
    px: Vec<u32>,
    /// the band's own colour
    ground: [u8; 3],
    /// the chart in the band: its rectangle on the screen
    chart: Option<Rect>,
    /// the section is on show
    on: bool,
    /// a watched band: which of its pixels the frame shows as they are - filled from here by the screen's last
    /// drawing of the place, and no item drawn on their line in it
    bare: Option<Vec<bool>>,
}

/// A colour as the frame's word.
pub(super) fn word([r, g, b]: [u8; 3]) -> u32 {
    (r as u32) << 16 | (g as u32) << 8 | b as u32
}

impl Under {
    /// A band at `band` on the screen, off until [`Under::show`] and in black until [`Under::ground`] gives its
    /// colour.
    pub fn new(band: Rect) -> Self {
        let px = vec![0; (band.w.max(0) * band.h.max(0)) as usize];
        Self { band, px, ground: [0; 3], chart: None, on: false, bare: None }
    }

    /// A band as [`Under::new`] makes it, which also keeps what of it lies bare in the frame ([`Under::bare`]).
    pub fn watched(band: Rect) -> Self {
        let bare = vec![false; (band.w.max(0) * band.h.max(0)) as usize];
        Self { bare: Some(bare), ..Self::new(band) }
    }

    /// The band's colour. True when it is another: the band is that colour all over, and its chart is to be drawn
    /// again.
    pub fn ground(&mut self, ground: [u8; 3]) -> bool {
        if self.ground == ground {
            return false;
        }
        self.ground = ground;
        self.px.fill(word(ground));
        self.chart = None;
        true
    }

    /// Whether the section is on show: off, the band is the window's colour like the rest. True when that changed.
    pub fn show(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.on, on) != on
    }

    /// Where the chart is, if one is drawn.
    pub fn chart(&self) -> Option<Rect> {
        self.chart
    }

    /// The band on the screen.
    pub fn band(&self) -> Rect {
        self.band
    }

    /// A chart at `at` on the screen (clipped to the band), which `draw` paints: it gets the chart's pixels from its
    /// top left corner on, and how long their rows are. A chart that was elsewhere, or larger, leaves the band's
    /// colour behind.
    pub fn draw(&mut self, at: Rect, draw: impl FnOnce(&mut [u32], usize)) {
        let at = self.clip(at);
        if self.chart.is_some_and(|old| old != at) {
            self.clear();
        }
        self.chart = Some(at);
        if at.w <= 0 || at.h <= 0 {
            return;
        }
        let stride = self.band.w as usize;
        let from = (at.y - self.band.y) as usize * stride + (at.x - self.band.x) as usize;
        let to = from + (at.h as usize - 1) * stride + at.w as usize;
        draw(&mut self.px[from..to], stride);
    }

    /// No chart: the band's colour where one was.
    pub fn clear(&mut self) {
        if let Some(old) = self.chart.take() {
            let stride = self.band.w as usize;
            let ground = word(self.ground);
            for y in old.y..old.y + old.h {
                let from = (y - self.band.y) as usize * stride + (old.x - self.band.x) as usize;
                self.px[from..from + old.w as usize].fill(ground);
            }
        }
    }

    /// A drawing of the screen is done: it filled `boxes` from the background again (from this band, where it is on)
    /// and then drew items on the lines `lines` names (one for each line of the screen). Of a watched band, the
    /// pixels in the boxes are bare where no item was drawn on their line, and not bare where one was: across the
    /// box, for where on the line the item lies is not known.
    pub fn drawn(&mut self, boxes: &[Rect], lines: &[bool]) {
        let (b, on) = (self.band, self.on);
        let Some(bare) = self.bare.as_mut() else { return };
        for r in boxes {
            let (x0, x1) = (r.x.max(b.x), (r.x + r.w).min(b.x + b.w));
            if x0 >= x1 {
                continue;
            }
            for y in r.y.max(b.y)..(r.y + r.h).min(b.y + b.h) {
                let from = (y - b.y) as usize * b.w as usize + (x0 - b.x) as usize;
                let item = lines.get(y as usize).copied().unwrap_or(true);
                bare[from..from + (x1 - x0) as usize].fill(on && !item);
            }
        }
    }

    /// Whether the frame shows every pixel of `r` as the band has it, so that a change of them can be copied into
    /// the frame ([`Under::copy`]). False for a band that is not watched or off, and where `r` leaves it.
    pub fn bare(&self, r: Rect) -> bool {
        let b = self.band;
        let Some(bare) = self.bare.as_ref().filter(|_| self.on && self.clip(r) == r && r.w > 0 && r.h > 0) else {
            return false;
        };
        (r.y..r.y + r.h).all(|y| {
            let from = (y - b.y) as usize * b.w as usize + (r.x - b.x) as usize;
            bare[from..from + r.w as usize].iter().all(|&p| p)
        })
    }

    /// The band's pixels of `r` (in the band) into `frame`, `w` pixels a line.
    pub fn copy(&self, frame: &mut [Xrgb8888], w: usize, r: Rect) {
        let r = self.clip(r);
        for y in r.y..r.y + r.h {
            if let Some((x, px)) = self.row(y, r.x, r.x + r.w) {
                let at = y as usize * w + x;
                frame[at..at + px.len()].copy_from_slice(words(px));
            }
        }
    }

    /// The band is on the screen's line `y`.
    fn on_line(&self, y: i32) -> bool {
        self.on && y >= self.band.y && y < self.band.y + self.band.h
    }

    pub fn clip(&self, r: Rect) -> Rect {
        let b = self.band;
        let (x0, y0) = (r.x.max(b.x), r.y.max(b.y));
        let (x1, y1) = ((r.x + r.w).min(b.x + b.w), (r.y + r.h).min(b.y + b.h));
        Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }

    /// The band's pixels on the screen's line `y` between the columns `x0` and `x1`: the first column they are for,
    /// and the pixels. `None` where the band is not.
    fn row(&self, y: i32, x0: i32, x1: i32) -> Option<(usize, &[u32])> {
        let b = self.band;
        if !self.on || y < b.y || y >= b.y + b.h {
            return None;
        }
        let (x0, x1) = (x0.max(b.x), x1.min(b.x + b.w));
        if x0 >= x1 {
            return None;
        }
        let from = (y - b.y) as usize * b.w as usize + (x0 - b.x) as usize;
        Some((x0 as usize, &self.px[from..from + (x1 - x0) as usize]))
    }

    /// The background of the columns `x0..x1` of the screen's line `y`, into `line` (the whole line): `bg`, and the
    /// band's pixels where it is.
    fn fill(&self, line: &mut [Xrgb8888], y: i32, x0: usize, x1: usize, bg: Xrgb8888) {
        match self.row(y, x0 as i32, x1 as i32) {
            Some((from, px)) => {
                line[x0..from].fill(bg);
                line[from..from + px.len()].copy_from_slice(words(px));
                line[from + px.len()..x1].fill(bg);
            }
            None => line[x0..x1].fill(bg),
        }
    }
}

/// The background of the columns `x0..x1` of the screen's line `y`, into `line` (the whole line): `bg`, and the
/// pixels of the band of `under` that is on the line.
fn background(under: &[&Under], line: &mut [Xrgb8888], y: i32, x0: usize, x1: usize, bg: Xrgb8888) {
    match under.iter().find(|u| u.on_line(y)) {
        Some(u) => u.fill(line, y, x0, x1, bg),
        None => line[x0..x1].fill(bg),
    }
}

/// The band's words as the frame's pixels.
fn words(px: &[u32]) -> &[Xrgb8888] {
    // SAFETY: Xrgb8888 is a repr(transparent) u32.
    unsafe { std::slice::from_raw_parts(px.as_ptr() as *const Xrgb8888, px.len()) }
}

/// The frame Slint draws into: `w` pixels a line, over the bands of `under` (no two on one line).
pub(super) struct Frame<'a> {
    pub px: &'a mut [Xrgb8888],
    pub w: usize,
    pub under: [&'a Under; 2],
    /// the lines of the frame an item was drawn on, for [`Under::drawn`]: all `false` before a drawing
    pub lines: &'a mut [bool],
}

impl TargetPixelBuffer for Frame<'_> {
    type TargetPixel = Xrgb8888;

    /// A line for the renderer to draw on: it asks for one for each line of each item it draws (and for the first
    /// before anything, for its length), and never for a background this frame fills itself.
    fn line_slice(&mut self, line: usize) -> &mut [Xrgb8888] {
        if let Some(l) = self.lines.get_mut(line) {
            *l = true;
        }
        &mut self.px[line * self.w..(line + 1) * self.w]
    }

    fn num_lines(&self) -> usize {
        self.px.len() / self.w
    }

    /// The background of what is about to be drawn: the window's colour, and a band's pixels where one is. A
    /// background that is not one opaque colour is left to Slint (the screen has none), which then draws it line by
    /// line like an item: no band lies bare.
    fn fill_background(&mut self, brush: &Brush, region: &PhysicalRegion) -> bool {
        let Brush::SolidColor(c) = brush else { return false };
        if c.alpha() != u8::MAX {
            return false;
        }
        let bg = Xrgb8888(word([c.red(), c.green(), c.blue()]));
        let lines = self.num_lines() as i32;
        for (at, size) in region.iter() {
            let (x0, x1) = (at.x.max(0), (at.x + size.width as i32).min(self.w as i32));
            if x0 >= x1 {
                continue;
            }
            for y in at.y.max(0)..(at.y + size.height as i32).min(lines) {
                let line = &mut self.px[y as usize * self.w..(y as usize + 1) * self.w];
                background(&self.under, line, y, x0 as usize, x1 as usize, bg);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chart_is_drawn_into_the_band_and_leaves_its_colour_behind() {
        let mut u = Under::new(Rect::new(4, 10, 20, 6));
        assert_eq!(u.row(12, 0, 100), None, "off at first");
        assert!(u.show(true) && !u.show(true), "on, once");
        assert!(u.ground([1, 2, 3]));
        assert!(!u.ground([1, 2, 3]), "the same colour changes nothing");
        // a chart of 5 x 2 at (8, 12): its rows start four columns into the band's third row
        u.draw(Rect::new(8, 12, 5, 2), |px, stride| {
            assert_eq!((px.len(), stride), (20 + 5, 20));
            px[..5].fill(9);
            px[stride..stride + 5].fill(9);
        });
        assert_eq!(u.row(12, 0, 100), Some((4, &[vec![0x010203; 4], vec![9; 5], vec![0x010203; 11]].concat()[..])));
        assert_eq!(u.row(11, 0, 100).map(|(x, px)| (x, px.iter().all(|&p| p == 0x010203))), Some((4, true)));
        assert_eq!(u.row(12, 9, 11), Some((9, &[9u32, 9][..])), "a part of a line");
        assert_eq!(u.row(9, 0, 100), None, "above the band");
        assert_eq!(u.row(16, 0, 100), None, "under it");
        assert_eq!(u.row(12, 24, 100), None, "beside it");
        // a chart elsewhere: the first one's place is the band's colour again
        u.draw(Rect::new(4, 10, 2, 1), |px, _| px.fill(7));
        assert_eq!(u.row(12, 0, 100).map(|(_, px)| px.iter().all(|&p| p == 0x010203)), Some(true));
        assert_eq!(u.row(10, 0, 100).map(|(_, px)| px[..3].to_vec()), Some(vec![7, 7, 0x010203]));
        u.clear();
        assert_eq!(u.row(10, 0, 100).map(|(_, px)| px[0]), Some(0x010203));
        assert_eq!(u.chart(), None);
        // a chart reaching past the band is cut to it
        u.draw(Rect::new(20, 14, 10, 10), |px, stride| assert_eq!(px.len(), stride + 4));
        assert_eq!(u.chart(), Some(Rect::new(20, 14, 4, 2)));
        // off: no band at all
        assert!(u.show(false));
        assert_eq!(u.row(12, 0, 100), None);
    }

    #[test]
    fn the_background_is_the_windows_colour_with_the_band_in_it() {
        let mut u = Under::new(Rect::new(2, 1, 3, 2));
        u.show(true);
        u.ground([0, 0, 5]);
        let bg = Xrgb8888(0x000700);
        let line = |u: &Under, y: i32, x0: usize, x1: usize| {
            let mut line = vec![Xrgb8888(0xffffff); 8];
            u.fill(&mut line, y, x0, x1, bg);
            line.iter().map(|p| p.0).collect::<Vec<u32>>()
        };
        assert_eq!(line(&u, 0, 0, 8), vec![0x000700; 8], "above the band");
        assert_eq!(line(&u, 1, 0, 8), vec![0x000700, 0x000700, 5, 5, 5, 0x000700, 0x000700, 0x000700], "across it");
        assert_eq!(
            line(&u, 2, 3, 6),
            vec![0xffffff, 0xffffff, 0xffffff, 5, 5, 0x000700, 0xffffff, 0xffffff],
            "only the columns asked for"
        );
        assert_eq!(
            line(&u, 2, 5, 7),
            vec![0xffffff, 0xffffff, 0xffffff, 0xffffff, 0xffffff, 0x000700, 0x000700, 0xffffff],
            "beside it"
        );
        assert_eq!(line(&u, 3, 0, 8), vec![0x000700; 8], "under it");
        u.show(false);
        assert_eq!(line(&u, 1, 0, 8), vec![0x000700; 8], "off: the window's colour");
        // a background that is not one opaque colour is Slint's to draw
        let mut px = vec![Xrgb8888(0xffffff); 8 * 4];
        let other = Under::new(Rect::new(0, 3, 8, 1));
        let mut lines = [false; 4];
        let mut frame = Frame { px: &mut px, w: 8, under: [&u, &other], lines: &mut lines };
        assert_eq!(frame.num_lines(), 4);
        assert!(!frame
            .fill_background(&Brush::SolidColor(slint::Color::from_argb_u8(0, 0, 0, 0)), &PhysicalRegion::default()));
        assert!(
            frame.fill_background(&Brush::SolidColor(slint::Color::from_rgb_u8(0, 7, 0)), &PhysicalRegion::default())
        );
        assert!(frame.px.iter().all(|p| p.0 == 0xffffff), "an empty region touches nothing");
    }

    #[test]
    fn the_frame_fills_each_band_on_its_lines() {
        // two bands, one over the other with a line between them: each line of the background takes its own
        let mut top = Under::new(Rect::new(1, 0, 3, 1));
        let mut low = Under::watched(Rect::new(0, 2, 4, 1));
        for (u, colour) in [(&mut top, 5), (&mut low, 6)] {
            u.show(true);
            u.ground([0, 0, colour]);
        }
        let bg = Xrgb8888(0x000700);
        let line = |under: [&Under; 2], y: i32| {
            let mut line = vec![Xrgb8888(0xffffff); 4];
            background(&under, &mut line, y, 0, 4, bg);
            line.iter().map(|p| p.0).collect::<Vec<u32>>()
        };
        assert_eq!(line([&top, &low], 0), [0x000700, 5, 5, 5]);
        assert_eq!(line([&top, &low], 1), [0x000700; 4], "between them");
        assert_eq!(line([&top, &low], 2), [6; 4]);
        // one of them off: the window's colour on its line
        low.show(false);
        assert_eq!(line([&top, &low], 2), [0x000700; 4]);
        // the renderer asked for a line: an item is drawn on it
        let mut px = vec![Xrgb8888(0); 4 * 3];
        let mut lines = [false; 3];
        let mut frame = Frame { px: &mut px, w: 4, under: [&top, &low], lines: &mut lines };
        frame.line_slice(1)[2] = Xrgb8888(1);
        assert_eq!((lines, px[6].0), ([false, true, false], 1));
    }

    #[test]
    fn a_watched_band_knows_which_of_its_pixels_lie_bare() {
        // a band of 10 x 3 at (2, 4) on a screen of 12 lines
        let mut u = Under::watched(Rect::new(2, 4, 10, 3));
        u.show(true);
        u.ground([0, 0, 9]);
        let all = Rect::new(2, 4, 10, 3);
        assert!(!u.bare(all), "nothing is known before the screen was drawn");
        // the whole screen drawn, an item on the band's middle line
        let mut lines = [false; 12];
        lines[5] = true;
        u.drawn(&[Rect::new(0, 0, 12, 12)], &lines);
        assert!(u.bare(Rect::new(2, 4, 10, 1)) && u.bare(Rect::new(2, 6, 10, 1)));
        assert!(!u.bare(Rect::new(2, 5, 10, 1)) && !u.bare(all), "an item was drawn on that line");
        assert!(!u.bare(Rect::new(1, 4, 3, 1)) && !u.bare(Rect::new(2, 3, 2, 2)), "not past the band");
        assert!(!u.bare(Rect::new(4, 4, 0, 1)), "nor nothing");
        // a part of that line drawn again without an item: bare there, and only there
        u.drawn(&[Rect::new(0, 5, 6, 1)], &[false; 12]);
        assert!(u.bare(Rect::new(2, 5, 4, 1)) && !u.bare(Rect::new(2, 5, 5, 1)));
        // a box with an item on one of its lines covers that line of it, and leaves the rest of the band as it was
        u.drawn(&[Rect::new(8, 3, 2, 2)], &{
            let mut l = [false; 12];
            l[4] = true;
            l
        });
        assert!(!u.bare(Rect::new(8, 4, 2, 1)) && u.bare(Rect::new(2, 4, 6, 1)) && u.bare(Rect::new(10, 4, 2, 1)));
        // the band's pixels go into the frame as they are
        u.draw(Rect::new(3, 6, 2, 1), |px, _| px.fill(7));
        let mut frame = vec![Xrgb8888(0); 12 * 12];
        u.copy(&mut frame, 12, Rect::new(2, 6, 4, 1));
        assert_eq!(frame[6 * 12 + 2..6 * 12 + 7].iter().map(|p| p.0).collect::<Vec<u32>>(), [9, 7, 7, 9, 0]);
        // off: the screen fills the place with its own colour, and none of the band is in the frame
        u.show(false);
        assert!(!u.bare(Rect::new(2, 6, 10, 1)));
        u.drawn(&[Rect::new(0, 0, 12, 12)], &[false; 12]);
        u.show(true);
        assert!(!u.bare(Rect::new(2, 6, 10, 1)), "on again, and not drawn yet");
        // a band that is not watched lies bare nowhere
        let mut plain = Under::new(all);
        plain.show(true);
        plain.drawn(&[Rect::new(0, 0, 12, 12)], &[false; 12]);
        assert!(!plain.bare(all));
    }
}
