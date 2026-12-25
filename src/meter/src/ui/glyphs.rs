// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The trend's labels as pixels of its chart (bind/charts.rs, `push_trend`): text drawn into the section's band with
//! the plot, so that the frame of a gesture is the band copied into the screen and no drawing of the screen (under.rs).
//! The face and the way it is drawn are Slint's own - Roboto Medium, rasterized by swash at the label's size without
//! hinting, placed across in quarter pixels - so a label looks as the same text of Slint's does.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use slint::platform::software_renderer::{PremultipliedRgbaColor, TargetPixel};
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::{Format, Vector};
use swash::FontRef;

use super::xrgb::Xrgb8888;

/// The face of the screen's labels (ui/main.slint imports it for Slint).
const FACE: &[u8] = include_bytes!("../../ui/fonts/Roboto-Medium.ttf");
/// The screen's text at weight 400 (ui/main.slint imports it for Slint).
const REGULAR: &[u8] = include_bytes!("../../ui/fonts/Roboto-Regular.ttf");
/// A glyph's place across is in this many steps a pixel, as Slint's.
const STEPS: f32 = 4.0;

/// A glyph's coverage, and where it lies from its pen and baseline.
struct Glyph {
    left: i32,
    top: i32,
    w: usize,
    h: usize,
    alpha: Vec<u8>,
}

/// How wide `text` is at `size` pixels in Roboto - Medium (500) or Regular (400) - as the screen lays it out: its
/// glyphs' advances (the release's notes are wrapped by it, layout.rs `note_layout`).
pub(super) fn text_width(text: &str, size: f32, medium: bool) -> f32 {
    let font = FontRef::from_index(if medium { FACE } else { REGULAR }, 0).expect("Roboto");
    let (map, metrics) = (font.charmap(), font.glyph_metrics(&[]).scale(size));
    text.chars().map(|c| metrics.advance_width(map.map(c))).sum()
}

/// The glyphs drawn so far: by the character, the size and the quarter pixel; none for a character without one.
type Drawn = HashMap<(char, u8, u8), Option<Rc<Glyph>>>;

/// The face, and its glyphs as they were drawn - at a size, a quarter pixel across - with their advances.
pub(super) struct Glyphs {
    font: FontRef<'static>,
    ctx: RefCell<ScaleContext>,
    drawn: RefCell<Drawn>,
    advances: RefCell<HashMap<(char, u8), f32>>,
}

impl Glyphs {
    pub fn new() -> Self {
        let font = FontRef::from_index(FACE, 0).expect("the labels' face");
        Self { font, ctx: RefCell::new(ScaleContext::new()), drawn: RefCell::default(), advances: RefCell::default() }
    }

    /// How far `ch` moves the pen at `size` pixels (asked of the face once: a frame of a gesture asks hundreds of
    /// times).
    fn advance(&self, ch: char, size: u8) -> f32 {
        *self.advances.borrow_mut().entry((ch, size)).or_insert_with(|| {
            let id = self.font.charmap().map(ch);
            self.font.glyph_metrics(&[]).scale(f32::from(size)).advance_width(id)
        })
    }

    /// How wide `text` is at `size` pixels as the screen lays it out: its glyphs' advances, rounded up to a whole
    /// pixel (Slint's `preferred-width` of the same text, which placed these labels when they were its items).
    pub fn width(&self, text: &str, size: u8) -> f32 {
        text.chars().map(|c| self.advance(c, size)).sum::<f32>().ceil()
    }

    fn glyph(&self, ch: char, size: u8, step: u8) -> Option<Rc<Glyph>> {
        self.drawn
            .borrow_mut()
            .entry((ch, size, step))
            .or_insert_with(|| {
                let id = self.font.charmap().map(ch);
                let mut ctx = self.ctx.borrow_mut();
                let mut scaler = ctx.builder(self.font).size(f32::from(size)).build();
                let image = Render::new(&[Source::Outline])
                    .format(Format::Alpha)
                    .offset(Vector::new(f32::from(step) / STEPS, 0.0))
                    .render(&mut scaler, id)?;
                let p = image.placement;
                Some(Rc::new(Glyph {
                    left: p.left,
                    top: p.top,
                    w: p.width as usize,
                    h: p.height as usize,
                    alpha: image.data,
                }))
            })
            .clone()
    }

    /// Draws `text` in `rgb` into `px` - rows of `stride` words, `w` by `h` pixels of them - its pen starting at `x`
    /// and its baseline on row `base`: each glyph blended over what is there by its coverage, as Slint blends it, and
    /// cut where Slint cuts a text, at its width ([`Glyphs::width`]) from `x`, both edges to the nearest pixel.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        px: &mut [u32],
        stride: usize,
        (w, h): (usize, usize),
        x: f32,
        base: f32,
        text: &str,
        size: u8,
        rgb: [u8; 3],
    ) {
        let base = base.round() as i32;
        let (left, right) = ((x.round() as i32).max(0), ((x + self.width(text, size)).round() as i32).min(w as i32));
        let mut pen = x;
        for ch in text.chars() {
            // the pen to the nearest quarter pixel: the whole pixel the glyph starts from, and the quarter it is drawn
            // at
            let quarters = (pen * STEPS).round() as i32;
            let (whole, step) = (quarters.div_euclid(STEPS as i32), quarters.rem_euclid(STEPS as i32) as u8);
            if let Some(g) = self.glyph(ch, size, step) {
                let (gx, gy) = (whole + g.left, base - g.top);
                for row in 0..g.h {
                    let y = gy + row as i32;
                    if y < 0 || y >= h as i32 {
                        continue;
                    }
                    for col in 0..g.w {
                        let x = gx + col as i32;
                        let a = g.alpha[row * g.w + col];
                        if a == 0 || x < left || x >= right {
                            continue;
                        }
                        let d = &mut px[y as usize * stride + x as usize];
                        *d = blend(*d, rgb, a);
                    }
                }
            }
            pen += self.advance(ch, size);
        }
    }
}

/// `rgb` over the word `under` by its coverage `a` of 255, as Slint draws a glyph's coverage: the colour itself where
/// the glyph covers the pixel whole, else the colour premultiplied by the coverage and blended as the frame's pixel is.
fn blend(under: u32, [r, g, b]: [u8; 3], a: u8) -> u32 {
    if a == u8::MAX {
        return Xrgb8888::from_rgb(r, g, b).0;
    }
    let times = |c: u8| (u16::from(c) * u16::from(a) / 255) as u8;
    let mut px = Xrgb8888(under);
    px.blend(PremultipliedRgbaColor { red: times(r), green: times(g), blue: times(b), alpha: a });
    px.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_ink_where_its_glyphs_are_and_as_wide_as_their_advances_rounded_up() {
        let g = Glyphs::new();
        let (w, h) = (80usize, 20usize);
        let mut px = vec![0u32; w * h];
        g.draw(&mut px, w, (w, h), 2.0, 14.0, "-0.495", 12, [255, 255, 255]);
        let ink: Vec<usize> = (0..w).filter(|&x| (0..h).any(|y| px[y * w + x] != 0)).collect();
        let (first, last) = (*ink.first().unwrap(), *ink.last().unwrap());
        let wide = g.width("-0.495", 12);
        assert!(first >= 2 && (last as f32) < 2.0 + wide, "ink {first}..{last} for {wide} px of advances");
        // a whole pixel, as Slint's preferred width is
        assert_eq!(wide.fract(), 0.0);
        assert!(wide > 25.0 && wide < 40.0, "{wide}");
        // the digits are of one width, as the scale's figures line up
        assert_eq!(g.width("0", 12), g.width("8", 12));
        // and nothing under the baseline but the descents (none here) nor far over it
        assert!((0..w).all(|x| (16..h).all(|y| px[y * w + x] == 0)));
    }
}
