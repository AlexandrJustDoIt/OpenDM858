// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The display's gamma: a curve the user sets on nine sliders, the 256-entry table it makes for the TCON's gamma unit
//! (src/tcon.rs), and the test pattern of the calibration screen.
//!
//! The panel (JD9365 with Rigol's own register table) is far from sRGB: nearly all of its light comes from the
//! codes above 190, so the mid tones look flat and dark. The table maps each code the UI draws to the code the panel
//! needs for it; the pattern shows, pixel for pixel, where the result still differs from an sRGB screen.

/// The input codes the sliders stand at.
pub const INPUTS: [u8; 9] = [0, 32, 64, 96, 128, 160, 192, 224, 255];

/// The straight line: the panel gets what the UI draws.
pub const IDENTITY: [u8; 9] = INPUTS;

/// The curve: on or off, the output code at each of [`INPUTS`], and a measured calibration under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gamma {
    pub on: bool,
    pub points: [u8; 9],
    /// The panel's calibration per channel (R, G, B: the code the panel needs for each sRGB code), measured with a
    /// camera (tools/dm858/gamma-cal.py) and kept in `gamma-cal.txt` beside the state file. The sliders' curve
    /// comes first, this after it: with the sliders straight the calibration is what the panel gets.
    pub cal: Option<[[u8; 256]; 3]>,
}

/// The DM858 panel's calibration, measured with a camera (tools/dm858/gamma-cal.py, 2026-12-12): the code the
/// panel needs for each sRGB code, the same for R, G and B. It skips the panel's fold (codes ~124..200 are darker
/// than 124) and ends at 244, where the panel saturates. A meter's own gamma-cal.txt replaces it.
pub const DM858_CAL: [u8; 256] = [
    0, 0, 0, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 3,
    3, 3, 3, 4, 4, 4, 5, 6, 7, 7, 8, 9, 10, 11, 13, 14,
    15, 17, 18, 19, 21, 22, 23, 24, 25, 27, 28, 30, 32, 33, 35, 37,
    39, 41, 43, 45, 47, 49, 51, 53, 56, 59, 61, 61, 62, 63, 64, 65,
    66, 67, 69, 70, 71, 72, 73, 74, 76, 77, 78, 79, 80, 81, 82, 83,
    84, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100,
    101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116,
    117, 118, 119, 120, 121, 122, 124, 124, 124, 200, 200, 200, 201, 201, 201, 201,
    202, 202, 202, 203, 203, 203, 204, 204, 204, 205, 205, 205, 206, 206, 206, 207,
    207, 207, 208, 208, 208, 209, 209, 209, 210, 210, 210, 211, 211, 211, 212, 212,
    212, 213, 213, 213, 214, 214, 214, 214, 215, 215, 215, 216, 216, 216, 217, 217,
    217, 217, 218, 218, 218, 219, 219, 219, 220, 220, 220, 220, 221, 221, 221, 222,
    222, 222, 222, 223, 223, 223, 224, 224, 224, 225, 225, 225, 225, 226, 226, 226,
    227, 227, 227, 228, 228, 228, 228, 229, 229, 229, 230, 230, 230, 231, 231, 231,
    232, 232, 232, 232, 233, 233, 233, 233, 234, 234, 234, 235, 235, 235, 235, 236,
    236, 236, 237, 237, 237, 238, 238, 239, 239, 239, 240, 240, 241, 242, 243, 244,
];

/// Out of the box: the curve on, straight, over the DM858's calibration - what a meter shows until its user sets
/// the gamma (the state file's `gamma` and `gamma_points`) or measures its own panel (`gamma-cal.txt`).
impl Default for Gamma {
    fn default() -> Self {
        Self { on: true, points: IDENTITY, cal: Some([DM858_CAL; 3]) }
    }
}

impl Gamma {
    /// The 256 output codes, a smooth curve through the points (monotone cubic: no overshoot between two of them).
    pub fn table(&self) -> [u8; 256] {
        let xs = INPUTS.map(f64::from);
        let ys = self.points.map(f64::from);
        let n = xs.len();
        let mut d = [0.0f64; 8];
        for k in 0..n - 1 {
            d[k] = (ys[k + 1] - ys[k]) / (xs[k + 1] - xs[k]);
        }
        // Fritsch-Carlson tangents
        let mut m = [0.0f64; 9];
        m[0] = d[0];
        m[n - 1] = d[n - 2];
        for k in 1..n - 1 {
            m[k] = if d[k - 1] * d[k] <= 0.0 {
                0.0
            } else {
                let (w1, w2) = (2.0 * (xs[k + 1] - xs[k]) + (xs[k] - xs[k - 1]), (xs[k + 1] - xs[k]) + 2.0 * (xs[k] - xs[k - 1]));
                (w1 + w2) / (w1 / d[k - 1] + w2 / d[k])
            };
        }
        let mut out = [0u8; 256];
        for (i, o) in out.iter_mut().enumerate() {
            let x = i as f64;
            let k = (0..n - 1).find(|&k| x <= xs[k + 1]).unwrap_or(n - 2);
            let h = xs[k + 1] - xs[k];
            let t = (x - xs[k]) / h;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2.0 * t3 - 3.0 * t2 + 1.0) * ys[k]
                + (t3 - 2.0 * t2 + t) * h * m[k]
                + (-2.0 * t3 + 3.0 * t2) * ys[k + 1]
                + (t3 - t2) * h * m[k + 1];
            *o = y.round().clamp(0.0, 255.0) as u8;
        }
        out
    }

    /// The TCON's table, 0x00RRGGBB per code: the curve, then the calibration of each channel.
    pub fn words(&self) -> [u32; 256] {
        let t = self.table();
        let mut out = [0u32; 256];
        for (o, &v) in out.iter_mut().zip(&t) {
            let [r, g, b] = match &self.cal {
                Some(c) => [c[0][v as usize], c[1][v as usize], c[2][v as usize]],
                None => [v, v, v],
            };
            *o = (r as u32) << 16 | (g as u32) << 8 | b as u32;
        }
        out
    }

    /// The table to load, or `None` when the curve is off (the panel then gets the codes as they are).
    pub fn active_words(&self) -> Option<[u32; 256]> {
        self.on.then(|| self.words())
    }

    /// The panel code a curve code ends up as (the green channel's calibration: the three are one table today).
    fn panel(&self, code: u8) -> u8 {
        self.cal.as_ref().map_or(code, |c| c[1][code as usize])
    }

    /// What the sliders show: the panel code each of [`INPUTS`] ends up as, the calibration included.
    pub fn shown(&self) -> [u8; 9] {
        let t = self.table();
        INPUTS.map(|x| self.panel(t[x as usize]))
    }

    /// Where each slider stands with the curve straight: the calibration alone (the tracks' marks).
    pub fn defaults(&self) -> [u8; 9] {
        INPUTS.map(|x| self.panel(x))
    }

    /// A slider set to panel code `p`: the curve's point that comes nearest to it. Codes the calibration never
    /// sends (the panel's fold) are not reachable; the slider lands on the nearer side.
    pub fn set_shown(&mut self, i: usize, p: u8) {
        let Some(pt) = self.points.get_mut(i) else { return };
        *pt = match &self.cal {
            None => p,
            Some(c) => {
                let c = &c[1];
                (0..=255u8).min_by_key(|&k| ((c[k as usize] as i32 - p as i32).abs(), k)).unwrap_or(p)
            }
        };
    }

    /// One usable step up or down: the curve's point moves until the panel code changes.
    pub fn step(&mut self, i: usize, up: bool) {
        let Some(&start) = self.points.get(i) else { return };
        let now = self.panel(start);
        let mut k = start;
        loop {
            k = match (up, k) {
                (true, 255) | (false, 0) => break,
                (true, k) => k + 1,
                (false, k) => k - 1,
            };
            if self.panel(k) != now {
                break;
            }
        }
        self.points[i] = k;
    }

    /// `gamma-cal.txt`: three lines (R, G, B) of 256 codes.
    pub fn parse_cal(s: &str) -> Option<[[u8; 256]; 3]> {
        let mut cal = [[0u8; 256]; 3];
        let mut lines = s.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'));
        for ch in cal.iter_mut() {
            let v: Vec<u8> = lines.next()?.split_whitespace().map(str::parse).collect::<Result<_, _>>().ok()?;
            *ch = v.try_into().ok()?;
        }
        Some(cal)
    }

    /// `gamma_points=0,32,...` of the state file.
    pub fn points_text(&self) -> String {
        self.points.iter().map(u8::to_string).collect::<Vec<_>>().join(",")
    }

    pub fn parse_points(s: &str) -> Option<[u8; 9]> {
        let v: Vec<u8> = s.split(',').map(|p| p.trim().parse::<u8>()).collect::<Result<_, _>>().ok()?;
        v.try_into().ok()
    }
}

/// The sRGB code of a relative luminance (0..1): what a calibrated screen shows as that much light.
pub fn srgb_code(l: f64) -> u8 {
    let v = if l <= 0.003_130_8 { 12.92 * l } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The test pattern's size in pixels; it is shown 1:1.
pub const PATTERN_W: usize = 560;
pub const PATTERN_H: usize = 552;

/// The rows of the pattern, for the labels beside it: (top y, height, label).
pub const PATTERN_ROWS: [(usize, usize, &str); 9] = [
    (0, 48, "Steps"),
    (56, 28, "Grey"),
    (86, 28, "Red"),
    (116, 28, "Green"),
    (146, 28, "Blue"),
    (184, 76, "12.5 %"),
    (268, 76, "25 %"),
    (352, 76, "50 %"),
    (436, 76, "75 %"),
];

/// Where the near-black steps start (0, 4, ... 40), under the matching rows.
pub const PATTERN_DARK_Y: usize = 520;

/// The fractions of the matching rows: a background of full and black lines (`on` of every `of` lines lit) and in
/// its middle a solid square of the sRGB code of that much light. With the curve right the square disappears.
const MATCH: [(usize, usize); 4] = [(1, 8), (1, 4), (1, 2), (3, 4)];

/// The pattern, 0x00RRGGBB per pixel, row by row.
pub fn pattern() -> Vec<u32> {
    let (w, h) = (PATTERN_W, PATTERN_H);
    let mut px = vec![0u32; w * h];
    let grey = |v: u32| v << 16 | v << 8 | v;
    let mut fill = |x0: usize, y0: usize, x1: usize, y1: usize, f: &dyn Fn(usize, usize) -> u32| {
        for y in y0..y1.min(h) {
            for x in x0..x1.min(w) {
                px[y * w + x] = f(x, y);
            }
        }
    };
    // 16 steps, 0 .. 255
    let sw = w / 16;
    for i in 0..16 {
        let v = (i * 255 / 15) as u32;
        fill(i * sw, 0, (i + 1) * sw - 2, 48, &|_, _| grey(v));
    }
    // smooth ramps: grey, red, green, blue
    for (r, mask) in [0x00ff_ffffu32, 0x00ff_0000, 0x0000_ff00, 0x0000_00ff].into_iter().enumerate() {
        let y0 = 56 + r * 30;
        fill(0, y0, w, y0 + 28, &|x, _| {
            let v = (x * 255 / (w - 1)) as u32;
            grey(v) & mask
        });
    }
    // the matching rows: grey, red, green, blue across
    let cw = w / 4;
    for (r, &(on, of)) in MATCH.iter().enumerate() {
        let y0 = 184 + r * 84;
        let solid = srgb_code(on as f64 / of as f64) as u32;
        for (c, mask) in [0x00ff_ffffu32, 0x00ff_0000, 0x0000_ff00, 0x0000_00ff].into_iter().enumerate() {
            let x0 = c * cw;
            fill(x0, y0, x0 + cw - 6, y0 + 76, &|_, y| if (y - y0) % of < on { mask } else { 0 });
            fill(x0 + 34, y0 + 20, x0 + cw - 40, y0 + 56, &|_, _| grey(solid) & mask);
        }
    }
    // near black: 0, 4, ... 40
    let dw = w / 11;
    for i in 0..11 {
        let v = (i * 4) as u32;
        fill(i * dw, PATTERN_DARK_Y, (i + 1) * dw - 2, h, &|_, _| grey(v));
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identity_curve_is_the_identity_table() {
        let t = Gamma { on: true, points: IDENTITY, cal: None }.table();
        assert!(t.iter().enumerate().all(|(i, &v)| v as usize == i));
    }

    #[test]
    fn the_table_goes_through_its_points_and_does_not_overshoot() {
        let g = Gamma { on: true, points: [0, 100, 150, 180, 200, 212, 224, 240, 255], cal: None };
        let t = g.table();
        for (x, y) in INPUTS.iter().zip(g.points) {
            assert_eq!(t[*x as usize], y);
        }
        assert!(t.windows(2).all(|w| w[0] <= w[1]), "monotone points give a monotone table");
    }

    #[test]
    fn points_round_trip_through_the_state_file() {
        let g = Gamma { on: true, points: [0, 1, 2, 3, 4, 5, 6, 7, 255], cal: None };
        assert_eq!(Gamma::parse_points(&g.points_text()), Some(g.points));
        assert_eq!(Gamma::parse_points("1,2,3"), None);
    }

    #[test]
    fn the_calibration_comes_after_the_curve() {
        let mut text = String::new();
        for k in 0..3u32 {
            let line: Vec<String> = (0..256u32).map(|i| (255 - (i + k).min(255)).to_string()).collect();
            text.push_str(&line.join(" "));
            text.push('\n');
        }
        let cal = Gamma::parse_cal(&text).expect("three lines of 256");
        let g = Gamma { on: true, points: IDENTITY, cal: Some(cal) };
        assert_eq!(g.words()[0], 0x00ff_fefd);
        assert_eq!(Gamma::parse_cal("1 2 3"), None);
    }

    #[test]
    fn the_sliders_show_the_panel_codes_and_skip_the_fold() {
        // a calibration with a fold: 0..99 -> 0..99, 100..255 -> 200..255 (codes 100..199 never sent)
        let t: [u8; 256] = std::array::from_fn(|i| if i < 100 { i as u8 } else { (200 + (i - 100) * 55 / 155) as u8 });
        let mut g = Gamma { on: true, points: IDENTITY, cal: Some([t; 3]) };
        assert_eq!(g.shown()[0], 0);
        assert_eq!(g.shown()[4], t[128]);
        assert_eq!(g.defaults(), g.shown());
        g.set_shown(3, 150); // inside the fold: the nearer side
        assert!(g.shown()[3] == 99 || g.shown()[3] == 200, "{}", g.shown()[3]);
        g.set_shown(3, 210);
        assert!((g.shown()[3] as i32 - 210).abs() <= 1);
        let before = g.shown()[3];
        g.step(3, true);
        assert!(g.shown()[3] > before);
        g.step(3, false);
        assert_eq!(g.shown()[3], before);
    }

    #[test]
    fn out_of_the_box_the_panel_gets_the_dm858_calibration() {
        let g = Gamma::default();
        assert!(g.on);
        assert_eq!(g.shown(), [0, 15, 66, 101, 202, 212, 222, 232, 244]);
        assert_eq!(g.defaults(), g.shown());
    }

    #[test]
    fn srgb_codes_of_the_matching_rows() {
        assert_eq!(srgb_code(0.5), 188);
        assert_eq!(srgb_code(0.25), 137);
        assert_eq!(srgb_code(1.0), 255);
        assert_eq!(pattern().len(), PATTERN_W * PATTERN_H);
    }
}
