// SPDX-License-Identifier: GPL-2.0-or-later

//! The value drawn as an image, for when the grip pulls it past the largest size: then the digits stretch
//! vertically only, which Slint's software renderer cannot do with text. The bundled DSEG7 face is rasterized here
//! (swash, which Slint brings along) at the size the layout gives the value and stretched, one line box high, its
//! baseline at the ascent - the way a Text lays out. The image is exactly the size it is drawn: no scaling while a
//! finger drags the grip.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::{Format, Transform};
use swash::FontRef;

/// The face the value is drawn in (ui/fonts).
static FONT: &[u8] = include_bytes!("../../ui/fonts/DSEG7Classic-BoldItalic.ttf");

/// The value `text` in `rgb` at `px` pixels per em, stretched `stretch` times vertically: the image (exactly the
/// size it is drawn at - Slint only copies it), and its width and height.
pub fn value_image(text: &str, rgb: [u8; 3], px: f32, stretch: f32) -> Option<(Image, f32, f32)> {
    let font = FontRef::from_index(FONT, 0)?;
    let px = px.max(1.0);
    let metrics = font.metrics(&[]).scale(px);
    let glyphs = font.glyph_metrics(&[]).scale(px);
    let charmap = font.charmap();
    let ids: Vec<u16> = text.chars().map(|c| charmap.map(c)).collect();
    let width: f32 = ids.iter().map(|&g| glyphs.advance_width(g)).sum();
    let line = (metrics.ascent + metrics.descent) * stretch;
    let (w, h) = (width.ceil().max(1.0) as usize, line.ceil().max(1.0) as usize);
    let baseline = (metrics.ascent * stretch).round() as i32;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    let px_buf = buf.make_mut_slice();
    let mut ctx = ScaleContext::new();
    let mut scaler = ctx.builder(font).size(px).hint(false).build();
    let mut render = Render::new(&[Source::Outline]);
    render.format(Format::Alpha).transform(Some(Transform::scale(1.0, stretch)));
    let mut pen = 0.0f32;
    for &g in &ids {
        if let Some(img) = render.render(&mut scaler, g) {
            let p = img.placement;
            let (x0, y0) = (pen.round() as i32 + p.left, baseline - p.top);
            for gy in 0..p.height as i32 {
                let y = y0 + gy;
                if y < 0 || y >= h as i32 {
                    continue;
                }
                for gx in 0..p.width as i32 {
                    let x = x0 + gx;
                    if x < 0 || x >= w as i32 {
                        continue;
                    }
                    let a = img.data[(gy * p.width as i32 + gx) as usize];
                    let d = &mut px_buf[y as usize * w + x as usize];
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
        let (img, w, h) = super::value_image("-1.234", [255, 255, 0], 120.0, 1.5).expect("the face loads");
        let (_, w1, h1) = super::value_image("-1.234", [255, 255, 0], 120.0, 1.0).unwrap();
        assert!(w > 250.0 && (w - w1).abs() < 1.0, "as wide stretched: {w} {w1}");
        assert!((h / h1 - 1.5).abs() < 0.02, "1.5 times as high: {h} {h1}");
        let px = img.to_rgba8().unwrap();
        let ink = px.as_slice().iter().filter(|p| p.a > 128).count();
        assert!(ink > 3000, "the digits have ink: {ink}");
    }
}

