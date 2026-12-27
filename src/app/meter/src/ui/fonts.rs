// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The faces the value can be drawn in: the bundled DSEG7 Classic (ui/fonts, imported by the .slint files), and the
//! TrueType or OpenType files a user puts in the fonts folder, registered with Slint when the UI starts. A face is
//! known by its family name, which the readout's `font-family` takes.

use log::warn;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use slint::fontique_012::fontique;

use crate::app::DEFAULT_VALUE_FACE;

/// Where the meter looks for a user's faces.
pub const FONTS_DIR: &str = "/data/opendm858/fonts";

/// The folder to load faces from: `OPEN_DM_FONTS_DIR` if set; else the meter's folder, but not for a script or a
/// shot (`scripted`), which draw the same on every machine.
pub fn dir(scripted: bool) -> Option<PathBuf> {
    match std::env::var_os("OPEN_DM_FONTS_DIR") {
        Some(d) if !d.is_empty() => Some(PathBuf::from(d)),
        _ if scripted => None,
        _ => Some(PathBuf::from(FONTS_DIR)),
    }
}

/// Registers the `.ttf` and `.otf` files of `dir` (by name order) with Slint; returns the faces there are, the
/// bundled one first, each family once. A file that is no font is skipped with a note.
pub fn register(dir: Option<&Path>) -> Vec<String> {
    let mut faces = vec![DEFAULT_VALUE_FACE.to_string()];
    let Some(dir) = dir else { return faces };
    let Ok(entries) = std::fs::read_dir(dir) else { return faces };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| x.eq_ignore_ascii_case("ttf") || x.eq_ignore_ascii_case("otf"))
        })
        .collect();
    files.sort();
    let mut collection = slint::fontique_012::shared_collection();
    for path in files {
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            Err(e) => {
                warn!("{}: {e}", path.display());
                continue;
            }
        };
        let found = collection.register_fonts(fontique::Blob::new(Arc::new(data)), None);
        if found.is_empty() {
            warn!("{}: not a font", path.display());
        }
        for (family, _) in found {
            if let Some(name) = collection.family_name(family) {
                if !faces.iter().any(|f| f.eq_ignore_ascii_case(name)) {
                    faces.push(name.to_string());
                }
            }
        }
    }
    faces
}

#[cfg(test)]
mod tests {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::OutlinePen;
    use skrifa::{FontRef, MetadataProvider};

    /// A glyph's contours, point lists in font units.
    #[derive(Default)]
    struct Contours(Vec<Vec<(i32, i32)>>);

    impl OutlinePen for Contours {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.push(vec![(x as i32, y as i32)]);
        }
        fn line_to(&mut self, x: f32, y: f32) {
            if let Some(c) = self.0.last_mut() {
                c.push((x as i32, y as i32));
            }
        }
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {
            panic!("a curve in a seven-segment glyph");
        }
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
            panic!("a curve in a seven-segment glyph");
        }
        fn close(&mut self) {}
    }

    fn contours(font: &FontRef, ch: char) -> Vec<Vec<(i32, i32)>> {
        let gid = font.charmap().map(ch).unwrap_or_else(|| panic!("{ch:?} not in the face"));
        let glyph = font.outline_glyphs().get(gid).expect("an outline");
        let mut pen = Contours::default();
        glyph.draw((Size::unscaled(), LocationRef::default()), &mut pen).unwrap();
        let mut c = pen.0;
        c.sort();
        c
    }

    fn advance(font: &FontRef, ch: char) -> f32 {
        let gid = font.charmap().map(ch).expect("mapped");
        font.glyph_metrics(Size::unscaled(), LocationRef::default()).advance_width(gid).expect("an advance")
    }

    /// OpenDM858 Segments is DSEG7's 8 cut up (src/app/meter/tools/segments-font.py): U+E000 + bits lights the segments
    /// of the bits (a 1, b 2, c 4, d 8, e 16, f 32, g 64), each one DSEG7's own outline where DSEG7 has it, every
    /// pattern an 8 wide on DSEG7's line - drawn in a read-out's cell, a pattern stands where a digit would. Slint
    /// draws the outlines unhinted, so the same outlines are the same pixels.
    #[test]
    fn the_segments_face_is_dseg7s_eight_cut_up() {
        let dseg = FontRef::new(include_bytes!("../../ui/fonts/DSEG7Classic-BoldItalic.ttf")).unwrap();
        let segs = FontRef::new(include_bytes!("../../ui/fonts/OpenDM858Segments-BoldItalic.ttf")).unwrap();
        let pattern = |m: u32| char::from_u32(0xE000 + m).unwrap();
        let eight = contours(&dseg, '8');
        assert_eq!(eight.len(), 7);
        let segment: Vec<Vec<(i32, i32)>> = (0..7)
            .map(|bit| {
                let c = contours(&segs, pattern(1 << bit));
                assert_eq!(c.len(), 1, "bit {bit}: one segment");
                c[0].clone()
            })
            .collect();
        // where each lies: a on top, d at the bottom, g between them; b and f above g, c and e under it, b and c right
        let centre = |c: &[(i32, i32)]| {
            let n = c.len() as f64;
            (c.iter().map(|p| f64::from(p.0)).sum::<f64>() / n, c.iter().map(|p| f64::from(p.1)).sum::<f64>() / n)
        };
        let [a, b, c, d, e, f, g] = [0, 1, 2, 3, 4, 5, 6].map(|i| centre(&segment[i]));
        assert!(segment.iter().all(|s| s.len() > 2));
        assert!(a.1 > b.1.max(f.1) && d.1 < c.1.min(e.1), "a on top, d at the bottom");
        assert!(b.1 > g.1 && f.1 > g.1 && c.1 < g.1 && e.1 < g.1, "b and f above the middle, c and e under it");
        assert!(b.0 > f.0 && c.0 > e.0, "b and c on the right");
        for m in 0..128u32 {
            let mut want: Vec<Vec<(i32, i32)>> =
                (0..7).filter(|b| m >> b & 1 == 1).map(|b| segment[b].clone()).collect();
            want.sort();
            assert_eq!(contours(&segs, pattern(m)), want, "pattern {m:#04x}");
            assert_eq!(advance(&segs, pattern(m)), advance(&dseg, '8'), "pattern {m:#04x}: an 8 wide");
        }
        assert_eq!(contours(&segs, pattern(0x7f)), eight, "all seven are DSEG7's 8");
        let line = |f: &FontRef| {
            let m = f.metrics(Size::unscaled(), LocationRef::default());
            (m.units_per_em, m.ascent, m.descent, m.leading)
        };
        assert_eq!(line(&segs), line(&dseg), "DSEG7's line");
    }

    /// The pixels as Slint's software renderer makes them (swash, unhinted, at a pixel size and a quarter-pixel
    /// offset): all seven segments of the face are DSEG7's 8, pixel for pixel, at the main read-out's size and a small
    /// one, at every offset a cell can start at.
    #[test]
    fn the_segments_face_draws_dseg7s_eight_to_the_pixel() {
        use swash::scale::{Render, ScaleContext, Source};
        use swash::zeno::{Format, Vector};
        let dseg = swash::FontRef::from_index(include_bytes!("../../ui/fonts/DSEG7Classic-BoldItalic.ttf"), 0).unwrap();
        let segs =
            swash::FontRef::from_index(include_bytes!("../../ui/fonts/OpenDM858Segments-BoldItalic.ttf"), 0).unwrap();
        let mut ctx = ScaleContext::new();
        let mut draw = |font: swash::FontRef, ch: char, px: f32, dx: f32| {
            let mut scaler = ctx.builder(font).size(px).build();
            let image = Render::new(&[Source::Outline])
                .format(Format::Alpha)
                .offset(Vector::new(dx, 0.0))
                .render(&mut scaler, font.charmap().map(ch))
                .expect("drawn");
            (image.placement, image.data)
        };
        for px in [122.0f32, 44.0] {
            for dx in [0.0, 0.25, 0.5, 0.75] {
                let (p8, d8) = draw(dseg, '8', px, dx);
                let (ps, ds) = draw(segs, '\u{e07f}', px, dx);
                assert_eq!(
                    (ps.left, ps.top, ps.width, ps.height),
                    (p8.left, p8.top, p8.width, p8.height),
                    "{px} px +{dx}"
                );
                assert!(ds == d8, "{px} px +{dx}: the pixels differ");
                let ink = d8.iter().filter(|&&a| a > 128).count();
                assert!(ink as f32 > px * px / 20.0, "{px} px: a glyph's worth of ink, {ink}");
            }
        }
    }
}
