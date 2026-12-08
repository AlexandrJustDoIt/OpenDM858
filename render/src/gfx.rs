// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! A plain XRGB8888 pixel canvas: what the meter's screenshots (`png`) and the framebuffer's colour test draw into.

pub type Rgb = u32;

pub const fn rgb(r: u32, g: u32, b: u32) -> Rgb {
    (r << 16) | (g << 8) | b
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
}

/// `w` x `h` pixels, row by row, each 0x00RRGGBB.
pub struct Canvas {
    pub px: Vec<u32>,
    pub w: i32,
    pub h: i32,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Canvas {
        Canvas { px: vec![0; (w * h) as usize], w, h }
    }

    /// Fills `r` with `c`, the part of it on the canvas.
    pub fn fill(&mut self, r: Rect, c: Rgb) {
        let (x0, x1) = (r.x.clamp(0, self.w), (r.x + r.w).clamp(0, self.w));
        for y in r.y.clamp(0, self.h)..(r.y + r.h).clamp(0, self.h) {
            let o = (y * self.w) as usize;
            self.px[o + x0 as usize..o + x1 as usize].fill(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fill_stays_on_the_canvas() {
        let mut cv = Canvas::new(4, 3);
        cv.fill(Rect::new(-2, 1, 4, 9), rgb(1, 2, 3));
        let red = rgb(1, 2, 3);
        assert_eq!(cv.px, [0, 0, 0, 0, red, red, 0, 0, red, red, 0, 0]);
        assert!(Rect::new(1, 1, 2, 2).contains(2, 2) && !Rect::new(1, 1, 2, 2).contains(3, 1));
    }
}
