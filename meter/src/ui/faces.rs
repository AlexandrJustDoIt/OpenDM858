// SPDX-License-Identifier: GPL-2.0-or-later

//! More faces for the value: digit bitmaps rendered once at 256 px (the faces of the earlier hand-drawn screen: the
//! stock's own and others), in `value-faces.bin` - on the meter `/data/opendm858/value-faces.bin`, elsewhere the
//! working folder's, or `OPEN_DM_VALUE_FACES`. The fonts behind them are not free to pass on, so the file is not part
//! of the repository or the firmware: it lives on the meter, and a meter without it simply lists none of them.
//!
//! A reading in one of them is drawn here as an image, at fixed width: every digit (and the sign) takes the cell of
//! the widest digit, the decimal point its own narrow one - so the digits stand still as the reading changes,
//! whatever the face does. The image is made at the size it is drawn (area averaging down from 256 px), stretched
//! vertically when the grip asks for it.

use std::collections::HashMap;
use std::sync::OnceLock;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// One glyph: its bitmap's size, its place against the pen (x) and the baseline (y, up is negative), its advance.
struct Glyph {
    w: usize,
    h: usize,
    x0: i32,
    y0: i32,
    adv: i32,
    off: usize,
}

/// A face: its name in the Value font list, its ascent and descent, its glyphs and their bitmaps.
pub struct Face {
    pub name: String,
    ascent: i32,
    descent: i32,
    glyphs: HashMap<char, Glyph>,
    alpha: Vec<u8>,
}

static FACES: OnceLock<Vec<Face>> = OnceLock::new();

/// Where the faces' file is looked for.
fn path() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("OPEN_DM_VALUE_FACES") {
        return p.into();
    }
    if std::path::Path::new("/data/opendm858").is_dir() {
        return "/data/opendm858/value-faces.bin".into();
    }
    "value-faces.bin".into()
}

/// Loads the faces (once; none for scripts and shots, which draw the same everywhere); returns their names.
pub fn load(scripted: bool) -> Vec<String> {
    let faces = FACES.get_or_init(|| {
        if scripted {
            return Vec::new();
        }
        match std::fs::read(path()) {
            Ok(b) => match parse(&b) {
                Some(f) => {
                    eprintln!("opendm858: {} value faces from {}", f.len(), path().display());
                    f
                }
                None => {
                    eprintln!("opendm858: {}: not a value-faces file", path().display());
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        }
    });
    faces.iter().map(|f| f.name.clone()).collect()
}

/// The face named `name`, if it is one of these.
pub fn get(name: &str) -> Option<&'static Face> {
    FACES.get()?.iter().find(|f| f.name.eq_ignore_ascii_case(name))
}

fn parse(b: &[u8]) -> Option<Vec<Face>> {
    let u16le = |o: usize| Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?));
    let i16le = |o: usize| Some(i16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?));
    let u32le = |o: usize| Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?));
    if b.get(0..4)? != b"ODMV" {
        return None;
    }
    let n = u16le(4)? as usize;
    let mut o = 6;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let nl = *b.get(o)? as usize;
        let name = String::from_utf8_lossy(b.get(o + 1..o + 1 + nl)?).into_owned();
        o += 1 + nl;
        let (ascent, descent, ng, alen) = (u16le(o + 2)? as i32, u16le(o + 4)? as i32, u16le(o + 6)? as usize, u32le(o + 8)? as usize);
        o += 12;
        let mut glyphs = HashMap::new();
        for _ in 0..ng {
            let cp = char::from_u32(u32le(o)?)?;
            glyphs.insert(
                cp,
                Glyph {
                    w: i16le(o + 4)?.max(0) as usize,
                    h: i16le(o + 6)?.max(0) as usize,
                    x0: i16le(o + 8)? as i32,
                    y0: i16le(o + 10)? as i32,
                    adv: i16le(o + 12)? as i32,
                    off: u32le(o + 16)? as usize,
                },
            );
            o += 20;
        }
        let alpha = b.get(o..o + alen)?.to_vec();
        o += alen;
        out.push(Face { name, ascent, descent, glyphs, alpha });
    }
    Some(out)
}

impl Face {
    /// Every character of `text` is in the face.
    pub fn has_all(&self, text: &str) -> bool {
        text.chars().all(|c| self.glyphs.contains_key(&c))
    }

    /// The digits' cell: the widest digit's advance.
    fn cell(&self) -> i32 {
        ('0'..='9').filter_map(|c| self.glyphs.get(&c)).map(|g| g.adv).max().unwrap_or(100)
    }

    /// The cell of a character: a digit's (the sign and the letters too), the point its own advance.
    fn cell_of(&self, c: char) -> i32 {
        match c {
            '.' | ',' | ':' => self.glyphs.get(&c).map_or(self.cell() / 3, |g| g.adv),
            _ => self.cell(),
        }
    }

    /// `text` in `rgb`: the line box `px` pixels per em (the face's 256-px line scaled), its width at most `max_w`
    /// (smaller when it would not fit), stretched `stretch` times vertically. The image and its size.
    pub fn render(&self, text: &str, rgb: [u8; 3], px: f32, stretch: f32, max_w: f32) -> Option<(Image, f32, f32)> {
        // at the face's own size: the line box, the glyphs in their cells
        let src_w: i32 = text.chars().map(|c| self.cell_of(c)).sum::<i32>().max(1);
        let src_h = (self.ascent + self.descent).max(1);
        let mut src = vec![0u8; (src_w * src_h) as usize];
        let mut pen = 0;
        for c in text.chars() {
            let cell = self.cell_of(c);
            if let Some(g) = self.glyphs.get(&c) {
                // the glyph in the middle of its cell
                let x = pen + (cell - g.adv) / 2 + g.x0;
                let y = self.ascent + g.y0;
                for j in 0..g.h {
                    let yy = y + j as i32;
                    if yy < 0 || yy >= src_h {
                        continue;
                    }
                    for i in 0..g.w {
                        let xx = x + i as i32;
                        if xx < 0 || xx >= src_w {
                            continue;
                        }
                        let a = self.alpha[g.off + j * g.w + i];
                        let d = &mut src[(yy * src_w + xx) as usize];
                        *d = (*d).max(a);
                    }
                }
            }
            pen += cell;
        }
        // to the size it is drawn at: the face's 256 px are `px`, narrower when the width does not hold it
        let k = (px / 256.0).min(max_w / src_w as f32).max(0.01);
        let (w, h) = ((src_w as f32 * k).round().max(1.0) as usize, (src_h as f32 * k * stretch).round().max(1.0) as usize);
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
        let px_buf = buf.make_mut_slice();
        let (kx, ky) = (src_w as f32 / w as f32, src_h as f32 / h as f32);
        for y in 0..h {
            let (sy0, sy1) = ((y as f32 * ky) as usize, (((y + 1) as f32 * ky).ceil() as usize).min(src_h as usize).max(1));
            for x in 0..w {
                let (sx0, sx1) = ((x as f32 * kx) as usize, (((x + 1) as f32 * kx).ceil() as usize).min(src_w as usize).max(1));
                // the mean of the source pixels under this one (a box filter: down-scaling without aliasing)
                let (mut sum, mut n) = (0u32, 0u32);
                for sy in sy0..sy1.max(sy0 + 1).min(src_h as usize) {
                    for sx in sx0..sx1.max(sx0 + 1).min(src_w as usize) {
                        sum += src[sy * src_w as usize + sx] as u32;
                        n += 1;
                    }
                }
                let a = if n > 0 { (sum / n) as u8 } else { 0 };
                if a > 0 {
                    px_buf[y * w + x] = Rgba8Pixel { r: rgb[0], g: rgb[1], b: rgb[2], a };
                }
            }
        }
        Some((Image::from_rgba8(buf), w as f32, h as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A face of two glyphs: a 4x10 bar "1" (advance 6) and a 2x2 point (advance 3), 8 above the baseline.
    fn face() -> Face {
        let mut glyphs = HashMap::new();
        glyphs.insert('1', Glyph { w: 4, h: 10, x0: 1, y0: -10, adv: 6, off: 0 });
        glyphs.insert('.', Glyph { w: 2, h: 2, x0: 0, y0: -2, adv: 3, off: 40 });
        Face { name: "T".into(), ascent: 12, descent: 4, glyphs, alpha: vec![255; 44] }
    }

    #[test]
    fn the_digits_take_fixed_cells_and_the_point_its_own() {
        let f = face();
        assert!(f.has_all("1.1") && !f.has_all("1.2"));
        // at 256 px nothing is scaled: 6 + 3 + 6 wide, 16 high
        let (img, w, h) = f.render("1.1", [255, 0, 0], 256.0, 1.0, 1000.0).unwrap();
        assert_eq!((w, h), (15.0, 16.0));
        let px = img.to_rgba8().unwrap();
        let at = |x: usize, y: usize| px.as_slice()[y * 15 + x].a;
        assert!(at(2, 5) == 255 && at(0, 5) == 0, "the first 1 in the middle of its cell");
        assert!(at(11, 5) == 255, "the second 1 after the point's cell");
        // stretched twice, and held to a width
        let (_, w2, h2) = f.render("1.1", [255, 0, 0], 256.0, 2.0, 1000.0).unwrap();
        assert_eq!((w2, h2), (15.0, 32.0));
        let (_, w3, _) = f.render("1.1", [255, 0, 0], 256.0, 1.0, 7.5).unwrap();
        assert_eq!(w3, 8.0);
    }

    #[test]
    fn a_file_round_trips() {
        let mut b = b"ODMV".to_vec();
        b.extend(1u16.to_le_bytes());
        b.push(1);
        b.extend(b"X");
        for v in [256u16, 12, 4, 1] {
            b.extend(v.to_le_bytes());
        }
        b.extend(4u32.to_le_bytes());
        b.extend(('8' as u32).to_le_bytes());
        for v in [2i16, 2, 0, -2, 3, 0] {
            b.extend(v.to_le_bytes());
        }
        b.extend(0u32.to_le_bytes());
        b.extend([9u8; 4]);
        let f = parse(&b).unwrap();
        assert_eq!(f[0].name, "X");
        assert!(f[0].has_all("88"));
        assert!(parse(b"nope").is_none());
    }
}
