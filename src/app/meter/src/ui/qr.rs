// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! A QR code for a short text: version 3 (29 x 29 modules), error correction M, byte mode. One Reed-Solomon block of
//! 44 data and 26 check bytes holds up to 42 bytes of text, enough for the remote page's address in the curtain's
//! Network pane. The design's encoder (`design/demo/qr.js`) in Rust: the tests hold the two to the same modules.

/// The modules along a side.
pub const N: usize = 29;
/// The light modules around the code, which a reader needs.
pub const QUIET: usize = 4;
const DATA: usize = 44;
const EC: usize = 26;

/// GF(256) multiplication, the field's polynomial x^8 + x^4 + x^3 + x^2 + 1.
fn mul(x: u8, y: u8) -> u8 {
    let mut z = 0u32;
    for i in (0..8).rev() {
        z = (z << 1) ^ ((z >> 7) * 0x11D);
        z ^= u32::from((y >> i) & 1) * u32::from(x);
    }
    z as u8
}

/// The generator polynomial of the check bytes (its leading 1 left out).
fn divisor() -> [u8; EC] {
    let mut r = [0u8; EC];
    r[EC - 1] = 1;
    let mut root = 1u8;
    for _ in 0..EC {
        for j in 0..EC {
            r[j] = mul(r[j], root);
            if j + 1 < EC {
                r[j] ^= r[j + 1];
            }
        }
        root = mul(root, 2);
    }
    r
}

/// A message's remainder by the generator: its check bytes.
fn remainder(data: &[u8]) -> [u8; EC] {
    let div = divisor();
    let mut r = [0u8; EC];
    for &b in data {
        let f = b ^ r[0];
        r.copy_within(1.., 0);
        r[EC - 1] = 0;
        for (i, c) in div.iter().enumerate() {
            r[i] ^= mul(*c, f);
        }
    }
    r
}

/// The 70 bytes: the mode (byte), the length, the text, a terminator, padding to 44, then the 26 check bytes. `None`
/// for a text of more than 42 bytes.
fn codewords(text: &str) -> Option<[u8; DATA + EC]> {
    let bytes = text.as_bytes();
    if bytes.len() > DATA - 2 {
        return None;
    }
    let mut bits: Vec<bool> = Vec::with_capacity(DATA * 8);
    let mut put = |v: u32, n: u32| (0..n).rev().for_each(|i| bits.push((v >> i) & 1 == 1));
    put(4, 4);
    put(bytes.len() as u32, 8);
    bytes.iter().for_each(|&b| put(u32::from(b), 8));
    let terminator = (DATA * 8 - bits.len()).min(4);
    bits.extend(std::iter::repeat_n(false, terminator));
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut out = [0u8; DATA + EC];
    let n = bits.len() / 8;
    for (i, byte) in bits.chunks(8).enumerate() {
        out[i] = byte.iter().fold(0, |a, &b| a << 1 | u8::from(b));
    }
    let mut pad = 0xECu8;
    for b in &mut out[n..DATA] {
        *b = pad;
        pad ^= 0xEC ^ 0x11;
    }
    let check = remainder(&out[..DATA]);
    out[DATA..].copy_from_slice(&check);
    Some(out)
}

type Grid = [[bool; N]; N];

/// The code being made: its modules, and which of them are function modules - not data, never masked.
struct Code {
    m: Grid,
    func: Grid,
}

impl Code {
    fn set(&mut self, x: usize, y: usize, dark: bool) {
        self.m[y][x] = dark;
        self.func[y][x] = true;
    }

    /// The format: error correction M (00) and the mask, with a BCH code, twice; and the module that is always dark.
    fn format(&mut self, mask: u32) {
        let mut rem = mask;
        for _ in 0..10 {
            rem = (rem << 1) ^ ((rem >> 9) * 0x537);
        }
        let bits = (mask << 10 | rem) ^ 0x5412;
        let bit = |i: usize| (bits >> i) & 1 != 0;
        for i in 0..=5 {
            self.set(8, i, bit(i));
        }
        self.set(8, 7, bit(6));
        self.set(8, 8, bit(7));
        self.set(7, 8, bit(8));
        for i in 9..15 {
            self.set(14 - i, 8, bit(i));
        }
        for i in 0..8 {
            self.set(N - 1 - i, 8, bit(i));
        }
        for i in 8..15 {
            self.set(8, N - 15 + i, bit(i));
        }
        self.set(8, N - 8, true);
    }

    /// Mask `k` over the data modules (twice is none).
    fn mask(&mut self, k: usize) {
        for y in 0..N {
            for x in 0..N {
                let flip = match k {
                    0 => (x + y) % 2 == 0,
                    1 => y % 2 == 0,
                    2 => x % 3 == 0,
                    3 => (x + y) % 3 == 0,
                    4 => (x / 3 + y / 2) % 2 == 0,
                    5 => x * y % 2 + x * y % 3 == 0,
                    6 => (x * y % 2 + x * y % 3) % 2 == 0,
                    _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
                };
                if !self.func[y][x] && flip {
                    self.m[y][x] = !self.m[y][x];
                }
            }
        }
    }

    /// The standard's penalty: long runs, 2 x 2 blocks, finder look-alikes, and an uneven share of dark modules.
    fn penalty(&self) -> i32 {
        let n = N as i32;
        let mut p = 0;
        // the last seven runs of a line, the newest first
        fn add(mut run: i32, h: &mut [i32; 7], n: i32) {
            if h[0] == 0 {
                run += n;
            }
            h.copy_within(0..6, 1);
            h[0] = run;
        }
        fn count(h: &[i32; 7]) -> i32 {
            let n = h[1];
            let core = n > 0 && h[2] == n && h[3] == n * 3 && h[4] == n && h[5] == n;
            i32::from(core && h[0] >= n * 4 && h[6] >= n) + i32::from(core && h[6] >= n * 4 && h[0] >= n)
        }
        let mut line = |get: &dyn Fn(usize) -> bool| {
            let (mut colour, mut run) = (false, 0);
            let mut h = [0i32; 7];
            for k in 0..N {
                if get(k) == colour {
                    run += 1;
                    if run == 5 {
                        p += 3;
                    } else if run > 5 {
                        p += 1;
                    }
                } else {
                    add(run, &mut h, n);
                    if !colour {
                        p += count(&h) * 40;
                    }
                    colour = get(k);
                    run = 1;
                }
            }
            if colour {
                add(run, &mut h, n);
                run = 0;
            }
            run += n;
            add(run, &mut h, n);
            p += count(&h) * 40;
        };
        for y in 0..N {
            line(&|x| self.m[y][x]);
        }
        for x in 0..N {
            line(&|y| self.m[y][x]);
        }
        for y in 0..N - 1 {
            for x in 0..N - 1 {
                let c = self.m[y][x];
                if c == self.m[y][x + 1] && c == self.m[y + 1][x] && c == self.m[y + 1][x + 1] {
                    p += 3;
                }
            }
        }
        let dark = self.m.iter().flatten().filter(|c| **c).count() as i32;
        // (the share's distance from a half, in steps of 5 %, rounded up, less one)
        let off = (dark * 20 - n * n * 10).abs();
        p + ((off + n * n - 1) / (n * n) - 1) * 10
    }
}

/// The code for `text`: its modules, a row a line from the top, dark is `true`. `None` for more than 42 bytes.
pub fn matrix(text: &str) -> Option<Grid> {
    let cw = codewords(text)?;
    let mut c = Code { m: [[false; N]; N], func: [[false; N]; N] };
    // the timing lines
    for i in 0..N {
        c.set(6, i, i % 2 == 0);
        c.set(i, 6, i % 2 == 0);
    }
    // the three finders, each with its light separator
    for (cx, cy) in [(3i32, 3i32), (N as i32 - 4, 3), (3, N as i32 - 4)] {
        for dy in -4i32..=4 {
            for dx in -4i32..=4 {
                let (x, y, d) = (cx + dx, cy + dy, dx.abs().max(dy.abs()));
                if (0..N as i32).contains(&x) && (0..N as i32).contains(&y) {
                    c.set(x as usize, y as usize, d != 2 && d != 4);
                }
            }
        }
    }
    // version 3 has one alignment mark, centred on 22, 22
    for dy in -2i32..=2 {
        for dx in -2i32..=2 {
            c.set((22 + dx) as usize, (22 + dy) as usize, dx.abs().max(dy.abs()) != 1);
        }
    }
    // (reserves the format's modules)
    c.format(0);
    // the bytes, most significant bit first, up and down two-module columns from the right; the last 7 modules stay
    // light
    let mut i = 0;
    let mut right = N as i32 - 1;
    while right >= 1 {
        if right == 6 {
            right = 5;
        }
        for vert in 0..N {
            for j in 0..2 {
                let x = (right - j) as usize;
                let up = (right + 1) & 2 == 0;
                let y = if up { N - 1 - vert } else { vert };
                if !c.func[y][x] && i < cw.len() * 8 {
                    c.m[y][x] = (cw[i >> 3] >> (7 - (i & 7))) & 1 != 0;
                    i += 1;
                }
            }
        }
        right -= 2;
    }
    // the mask a reader has the least trouble with
    let (mut best, mut least) = (0, i32::MAX);
    for k in 0..8 {
        c.mask(k);
        c.format(k as u32);
        let p = c.penalty();
        if p < least {
            (best, least) = (k, p);
        }
        c.mask(k);
    }
    c.mask(best);
    c.format(best as u32);
    Some(c.m)
}

/// The code as a picture: dark on white, its four light modules around it, `module` pixels a module - opaque RGBA
/// rows, and their width (which is the height too).
pub fn picture(text: &str, module: usize) -> Option<(Vec<u8>, usize)> {
    let m = matrix(text)?;
    let side = (N + 2 * QUIET) * module;
    let mut px = vec![255u8; side * side * 4];
    for (y, row) in m.iter().enumerate() {
        for (x, _) in row.iter().enumerate().filter(|(_, dark)| **dark) {
            for dy in 0..module {
                let at = ((y + QUIET) * module + dy) * side + (x + QUIET) * module;
                for p in px[at * 4..(at + module) * 4].as_chunks_mut::<4>().0 {
                    p[..3].fill(0);
                }
            }
        }
    }
    Some((px, side))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The design's encoder's modules (`design/demo/qr.js`, each read back by zbar): a row a word, the leftmost
    /// module its bit 28.
    const DEMO: [(&str, [u32; N]); 8] = [
        (
            "http://192.0.2.10",
            [
                0x1fcd447f, 0x10598841, 0x1749225d, 0x1749995d, 0x1755995d, 0x104f7741, 0x1fd5557f, 0x00072200,
                0x15481112, 0x0f93bbe9, 0x02597797, 0x1191ddea, 0x1262666b, 0x1c8e666d, 0x04708843, 0x1f9922da,
                0x1dc31143, 0x0890bbe5, 0x1057778b, 0x0921ddea, 0x17fd67f0, 0x00166717, 0x1fc0895b, 0x10412318,
                0x175311f9, 0x17413a98, 0x1759b59d, 0x10425d8a, 0x1fd825cb,
            ],
        ),
        (
            "http://192.0.2.11",
            [
                0x1fc0447f, 0x104d1a41, 0x17406b5d, 0x1745995d, 0x174a0b5d, 0x10563e41, 0x1fd5557f, 0x000db000,
                0x12d958a0, 0x0584bbe9, 0x124de5de, 0x0b1394ce, 0x09fb666b, 0x1f8af424, 0x18eac167, 0x14a822da,
                0x07ec830a, 0x0fa9f2c1, 0x126c778b, 0x07954fa3, 0x14d02ff4, 0x001a6717, 0x1fc21b52, 0x10546b1c,
                0x174711f9, 0x175daad1, 0x17457cb9, 0x104b1d8a, 0x1fd73782,
            ],
        ),
        (
            "http://10.0.0.1",
            [
                0x1fd0d67f, 0x1044e541, 0x174b4f5d, 0x17590b5d, 0x17510b5d, 0x105a1a41, 0x1fd5557f, 0x001eb000,
                0x117583f9, 0x0688d6df, 0x006d1af1, 0x05a54fd3, 0x1dd3f402, 0x19be0b5b, 0x1c4ae525, 0x1398b0a3,
                0x1340832a, 0x1303d6d3, 0x07541afd, 0x06ae4f53, 0x19d3f5f9, 0x001a0911, 0x1fd9e55d, 0x104eb110,
                0x175b83f3, 0x174fd50c, 0x174ad8eb, 0x10480c23, 0x1fd57452,
            ],
        ),
        (
            "http://192.168.100.200",
            [
                0x1fc0ec7f, 0x1040f841, 0x175dac5d, 0x1755615d, 0x1757365d, 0x10550441, 0x1fd5557f, 0x00115000,
                0x17cc157c, 0x1c91ea51, 0x1a66f830, 0x1a1eaed2, 0x01f361ac, 0x1c2f3655, 0x1a6e04c4, 0x103c53a2,
                0x0c621684, 0x129feadd, 0x13d0f84c, 0x15a1acd2, 0x16ee61f7, 0x0016371f, 0x1fc4075c, 0x105a5113,
                0x175e15fc, 0x1755e8a0, 0x175cb85a, 0x10402fb2, 0x1fdca00c,
            ],
        ),
        (
            "",
            [
                0x1fca997f, 0x10507741, 0x174cdd5d, 0x1744ee5d, 0x1751445d, 0x104c8841, 0x1fd5557f, 0x0005dd00,
                0x15426612, 0x0610662a, 0x126e88be, 0x16ab22eb, 0x1eef119e, 0x0522bb94, 0x1d607741, 0x0317dd14,
                0x075e6675, 0x0708662a, 0x10d688be, 0x0d8322eb, 0x167811fe, 0x001bbb16, 0x1fc57551, 0x104fdd16,
                0x175067f5, 0x1745676a, 0x17514a6d, 0x104360ba, 0x1fddd1ef,
            ],
        ),
        (
            "A",
            [
                0x1fd6ee7f, 0x105fe541, 0x175bc15d, 0x1744665d, 0x1758a15d, 0x1049c141, 0x1fd5557f, 0x000e4f00,
                0x13f6f297, 0x182c446b, 0x07fb4fa2, 0x1db96bcf, 0x1efdccdf, 0x1daa0b9c, 0x14f36b30, 0x013fdd14,
                0x15f6297d, 0x15a50d4d, 0x1cfcddeb, 0x1aaeb0a2, 0x1bff85fb, 0x00119b15, 0x1fdfb15c, 0x10539513,
                0x1756bbf7, 0x17595530, 0x174ad65f, 0x1040a1b9, 0x1fda5ef4,
            ],
        ),
        (
            "http://meter.example.org:8080/remote/page1",
            [
                0x1fdb837f, 0x10509041, 0x174cc15d, 0x1757ea5d, 0x17493a5d, 0x10489e41, 0x1fd5557f, 0x001c5e00,
                0x16e1484b, 0x00981ad1, 0x184f50f6, 0x0f36e309, 0x0a42cc2c, 0x15097643, 0x046342ef, 0x1da07532,
                0x0059a3b2, 0x0992a5a6, 0x15f974dc, 0x073e1904, 0x0ade1bfc, 0x00155b1f, 0x1fdf4b5a, 0x1052f110,
                0x174c3df7, 0x1755ff99, 0x175fc121, 0x104dd5ba, 0x1fda2382,
            ],
        ),
        (
            "OpenDM858 0123456789 +-*/ ()[]{} <>~!@#$%",
            [
                0x1fd70e7f, 0x10514c41, 0x1748e45d, 0x17565e5d, 0x174e735d, 0x10489a41, 0x1fd5557f, 0x001b7900,
                0x16e12a4b, 0x1e270e5f, 0x0353c402, 0x029cc603, 0x004e9fa0, 0x15106bed, 0x0452d24b, 0x0a89245a,
                0x0748c214, 0x0eaeb886, 0x16cb7518, 0x02331a27, 0x0cfbabf6, 0x001d9f16, 0x1fd49b56, 0x1054371b,
                0x174151ff, 0x1758743d, 0x175c8881, 0x1045b312, 0x1fd0fdba,
            ],
        ),
    ];

    fn rows(m: &Grid) -> [u32; N] {
        let mut out = [0u32; N];
        for (y, row) in m.iter().enumerate() {
            out[y] = row.iter().fold(0, |a, &b| a << 1 | u32::from(b));
        }
        out
    }

    #[test]
    fn the_modules_are_the_designs() {
        for (text, want) in DEMO {
            let got = rows(&matrix(text).unwrap_or_else(|| panic!("{text:?} fits")));
            for y in 0..N {
                assert_eq!(got[y], want[y], "{text:?}, row {y}: {:029b} for {:029b}", got[y], want[y]);
            }
        }
    }

    #[test]
    fn the_bytes_are_the_text_with_its_check_bytes() {
        let cw = codewords("http://192.0.2.10").unwrap();
        let hex: String = cw.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "411687474703a2f2f3139322e302e322e31300ec11ec11ec11ec11ec11ec11ec11ec11ec11ec11ec11ec11ecfd06f06af1e55198985eed448bccee876be6aa2c3d4c27da38ac");
        // byte mode (4), 17 bytes, the text from the fourth nibble on
        assert_eq!((cw[0] >> 4, (cw[0] & 15) << 4 | cw[1] >> 4), (4, 17));
        // the check bytes are the data's remainder by the generator
        assert_eq!(&cw[DATA..], &remainder(&cw[..DATA]));
        assert!(codewords(&"x".repeat(42)).is_some() && codewords(&"x".repeat(43)).is_none(), "42 bytes at most");
        assert!(matrix(&"x".repeat(43)).is_none() && picture(&"x".repeat(43), 4).is_none());
    }

    #[test]
    fn the_code_has_what_a_reader_looks_for() {
        let m = matrix("http://192.0.2.10").unwrap();
        // the three finders: a dark ring, a light one, a dark 3 x 3
        for (cx, cy) in [(3usize, 3usize), (N - 4, 3), (3, N - 4)] {
            for d in 0..=3usize {
                let dark = d != 2;
                assert_eq!(m[cy][cx + d], dark, "finder at {cx},{cy}, {d} to the right");
                assert_eq!(m[cy + d][cx], dark);
                assert_eq!(m[cy][cx - d], dark);
                assert_eq!(m[cy - d][cx], dark);
            }
        }
        // the timing lines between them, and the module that is always dark
        assert!((8..N - 8).all(|i| m[6][i] == (i % 2 == 0) && m[i][6] == (i % 2 == 0)));
        assert!(m[N - 8][8]);
        // the format reads the same in both its places, and is a word of its code: mask and check bits
        let a: Vec<bool> =
            (0..=5).map(|i| m[i][8]).chain([m[7][8], m[8][8], m[8][7]]).chain((9..15).map(|i| m[8][14 - i])).collect();
        let b: Vec<bool> = (0..8).map(|i| m[8][N - 1 - i]).chain((8..15).map(|i| m[N - 15 + i][8])).collect();
        assert_eq!(a, b);
        let bits = a.iter().enumerate().fold(0u32, |v, (i, &on)| v | u32::from(on) << i) ^ 0x5412;
        let mut rem = bits >> 10;
        for _ in 0..10 {
            rem = (rem << 1) ^ ((rem >> 9) * 0x537);
        }
        assert_eq!((bits >> 13, bits & 0x3FF), (0, rem & 0x3FF), "error correction M, and the check bits of its mask");
    }

    #[test]
    fn the_picture_is_the_code_in_its_quiet_zone() {
        let (px, side) = picture("http://192.0.2.10", 4).unwrap();
        assert_eq!((side, px.len()), (148, 148 * 148 * 4));
        let at = |x: usize, y: usize| px[(y * side + x) * 4..(y * side + x) * 4 + 4].to_vec();
        assert_eq!(at(0, 0), [255, 255, 255, 255], "white around it");
        assert_eq!(at(15, 15), [255, 255, 255, 255], "four modules of it");
        assert_eq!(at(16, 16), [0, 0, 0, 255], "the finder's corner");
        assert_eq!(at(19, 19), [0, 0, 0, 255]);
        assert_eq!(at(20, 20), [255, 255, 255, 255], "its light ring");
        let m = matrix("http://192.0.2.10").unwrap();
        for (y, row) in m.iter().enumerate() {
            for (x, dark) in row.iter().enumerate() {
                let want = if *dark { 0 } else { 255 };
                assert_eq!(at((x + QUIET) * 4 + 3, (y + QUIET) * 4 + 3)[0], want, "module {x},{y}");
            }
        }
    }
}
