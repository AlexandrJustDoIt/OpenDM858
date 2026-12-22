// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The frame's pixel: 32 bits, 0x00RRGGBB, which is the display's XRGB8888 and the canvas' format, so a frame goes to
//! the display and into a screenshot as it is.

use slint::platform::software_renderer::{PremultipliedRgbaColor, TargetPixel};

#[repr(transparent)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Xrgb8888(pub u32);

/// The pixels as plain words.
pub fn as_words(px: &[Xrgb8888]) -> &[u32] {
    // SAFETY: Xrgb8888 is a repr(transparent) u32.
    unsafe { std::slice::from_raw_parts(px.as_ptr() as *const u32, px.len()) }
}

/// One channel blended the way Slint blends its own 8-bit pixels: the old value scaled by the colour's transparency,
/// plus the (premultiplied) new one.
fn channel(old: u32, add: u8, keep: u16) -> u32 {
    ((old as u16 * keep / 255) as u8).wrapping_add(add) as u32
}

impl TargetPixel for Xrgb8888 {
    fn blend(&mut self, c: PremultipliedRgbaColor) {
        let keep = (u8::MAX - c.alpha) as u16;
        let p = self.0;
        self.0 = channel(p >> 16 & 0xff, c.red, keep) << 16
            | channel(p >> 8 & 0xff, c.green, keep) << 8
            | channel(p & 0xff, c.blue, keep);
    }

    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self((r as u32) << 16 | (g as u32) << 8 | b as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Rgb8Pixel;

    #[test]
    fn it_blends_exactly_like_slints_rgb_pixel() {
        let values = [0u8, 1, 17, 64, 127, 128, 200, 254, 255];
        for &alpha in &values {
            for &base in &values {
                for &v in &values {
                    // premultiplied: no channel above alpha
                    let c = PremultipliedRgbaColor { red: v.min(alpha), green: (v / 2).min(alpha), blue: alpha, alpha };
                    let mut ours = Xrgb8888::from_rgb(base, base / 3, 255 - base);
                    let mut theirs = Rgb8Pixel::new(base, base / 3, 255 - base);
                    ours.blend(c);
                    theirs.blend(c);
                    assert_eq!(
                        ours,
                        Xrgb8888::from_rgb(theirs.r, theirs.g, theirs.b),
                        "alpha {alpha} base {base} v {v}"
                    );
                }
            }
        }
    }

    #[test]
    fn it_is_one_word_in_xrgb_order() {
        assert_eq!(std::mem::size_of::<Xrgb8888>(), 4);
        assert_eq!(Xrgb8888::from_rgb(0x12, 0x34, 0x56).0, 0x0012_3456);
    }
}
