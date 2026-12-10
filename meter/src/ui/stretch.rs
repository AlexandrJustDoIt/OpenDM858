// SPDX-License-Identifier: GPL-2.0-or-later

//! The value drawn as an image, for when the grip pulls it past the largest size: then the digits stretch
//! vertically only, and Slint's software renderer stretches images, not text. The bundled DSEG7 face is rasterized
//! here (swash, which Slint brings along) at a reference size, one line box high, its baseline at the ascent - the
//! way a Text lays out - so the image put where the Text was, scaled, looks the same unstretched.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::Format;
use swash::FontRef;

/// The face the value is drawn in (ui/fonts).
static FONT: &[u8] = include_bytes!("../../ui/fonts/DSEG7Classic-BoldItalic.ttf");

/// The size the image is rasterized at, in pixels per em: the panel's value stays under it, so the image is only
/// ever scaled down across (and stretched down the height).
pub const REF_PX: f32 = 220.0;

/// The value `text` in `rgb`, at `REF_PX`: the image, and its width and height at that size.
pub fn value_image(text: &str, rgb: [u8; 3]) -> Option<(Image, f32, f32)> {
    let font = FontRef::from_index(FONT, 0)?;
    let metrics = font.metrics(&[]).scale(REF_PX);
    let glyphs = font.glyph_metrics(&[]).scale(REF_PX);
    let charmap = font.charmap();
    let ids: Vec<u16> = text.chars().map(|c| charmap.map(c)).collect();
    let width: f32 = ids.iter().map(|&g| glyphs.advance_width(g)).sum();
    let (w, h) = (width.ceil().max(1.0) as usize, (metrics.ascent + metrics.descent).ceil().max(1.0) as usize);
    let baseline = metrics.ascent.round() as i32;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    let px = buf.make_mut_slice();
    let mut ctx = ScaleContext::new();
    let mut scaler = ctx.builder(font).size(REF_PX).hint(false).build();
    let mut pen = 0.0f32;
    for &g in &ids {
        if let Some(img) = Render::new(&[Source::Outline]).format(Format::Alpha).render(&mut scaler, g) {
            let p = img.placement;
            let (x0, y0) = (pen.round() as i32 + p.left, baseline - p.top);
            for gy in 0..p.height as i32 {
                for gx in 0..p.width as i32 {
                    let (x, y) = (x0 + gx, y0 + gy);
                    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                        continue;
                    }
                    let a = img.data[(gy * p.width as i32 + gx) as usize];
                    let d = &mut px[y as usize * w + x as usize];
                    // glyphs may touch: keep the stronger coverage
                    if a > d.a {
                        *d = Rgba8Pixel { r: rgb[0], g: rgb[1], b: rgb[2], a };
                    }
                }
            }
        }
        pen += glyphs.advance_width(g);
    }
    Some((Image::from_rgba8(buf), w as f32, h as f32))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_digits_come_out_as_a_line_box_with_ink() {
        let (img, w, h) = super::value_image("-1.234", [255, 255, 0]).expect("the face loads");
        assert!(w > 400.0 && h > 150.0, "{w} x {h}");
        let px = img.to_rgba8().unwrap();
        let ink = px.as_slice().iter().filter(|p| p.a > 128).count();
        assert!(ink > 5000, "the digits have ink: {ink}");
    }
}
