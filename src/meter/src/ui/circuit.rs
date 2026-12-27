// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Help's circuit drawings for current and power (design/demo/helpdraw.js, the drawing the user picked): the +V rail
//! (V~ for AC) and GND, the load, the meter's posts in its filled case beside the meter's gap. The red lead runs down
//! out of the gap's upper end and turns once into A; the black one leaves LO, runs along under A and turns down into
//! the circuit at the gap's lower end. The current's heads sit on the leads only (none for AC, which goes both ways).
//! Current's meter goes under the load or over it - the same current all along - power's under it only, HI from the
//! +V side round the case and, at the load, SENSE HI from the load's GND end. Every position comes from here, in the
//! drawing's own pixels; ui/circuit.slint draws them. An SVG's box was the ink's in the demo, and so is the scene's:
//! its left edge is the leftmost ink, so the drawing starts where its caption does.

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::{
    Color, ComponentHandle, Image, ModelRc, PhysicalSize, Rgb8Pixel, SharedPixelBuffer, SharedString, VecModel,
};

use super::glyphs::text_width;
use super::icons::Aside;
use super::{CirBox, CirDot, CirPath, CirPost, CirText, CircuitScene, CircuitSheet};
use crate::app::wiring::Topic;
use crate::theme::Theme;

/// The colours a piece is drawn in, by what it is (ui/circuit.slint turns them into the theme's): the circuit's wires
/// and outlines, bright words, dim words, the card, an unlit post, the leads' red and black, a black lead's rim, the
/// case's tone.
pub mod role {
    pub const LABEL: i32 = 0;
    pub const TEXT: i32 = 1;
    pub const DIM: i32 = 2;
    pub const PANEL: i32 = 3;
    /// a chart's curve
    pub const PLOT: i32 = 4;
    pub const RED: i32 = 5;
    pub const BLACK: i32 = 6;
    pub const RIM: i32 = 7;
    pub const CASE: i32 = 8;
    pub const NONE: i32 = 9;
    /// a chart's dots: dim, half through
    pub const FAINT: i32 = 10;
}

/// The picked drawing's measures, px: a post's radius and its words' size; the posts' pitch across and between the
/// input row and the sense pair; where A stands right of the circuit; the runs on either side of the gap, the stub from
/// +V, the run into GND over the load, the gap, the load's length; the leads' width and their corners' radius.
const POST_R: f32 = 10.0;
const WORD: f32 = 12.0;
const DX: f32 = 36.0;
const DY: f32 = 42.0;
/// The pitch between the rows with SENSE HI's lead running between them.
const DY_SENSE: f32 = 50.0;
const REACH: f32 = 112.0;
const RUN: f32 = 30.0;
const STUB: f32 = 18.0;
const FOOT: f32 = 18.0;
const GAP: f32 = 44.0;
const LOAD: f32 = 40.0;
const LEAD_W: f32 = 4.0;
const BEND: f32 = 8.0;
/// The black lead's tail down the circuit, past the gap's lower end.
const TAIL: f32 = 12.0;

/// Where the meter goes in the circuit: between the load and GND, or between the rail and the load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Under,
    Over,
}

/// A drawing being made: its pieces and its ink's box.
#[derive(Default)]
struct Kit {
    paths: Vec<CirPath>,
    boxes: Vec<CirBox>,
    texts: Vec<CirText>,
    posts: Vec<CirPost>,
    dots: Vec<CirDot>,
    ink: Option<(f32, f32, f32, f32)>,
}

/// How a word sits on its point: its left, centre or right edge there; its middle or its bottom.
#[derive(Clone, Copy)]
enum Anchor {
    Start,
    Middle,
    End,
}
#[derive(Clone, Copy)]
enum Base {
    Middle,
    Bottom,
}

impl Kit {
    fn grow(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.ink = Some(match self.ink {
            None => (x0, y0, x1, y1),
            Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
        });
    }
    /// A run of the circuit's own wire, thin, in the labels' grey: straight, so a box.
    fn wire(&mut self, a: (f32, f32), b: (f32, f32)) {
        let (x0, x1, y0, y1) = (a.0.min(b.0) - 1.0, a.0.max(b.0) + 1.0, a.1.min(b.1) - 1.0, a.1.max(b.1) + 1.0);
        self.fill_box(x0, y0, x1 - x0, y1 - y0, 0.0, role::LABEL);
    }
    fn fill_box(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, fill: i32) {
        self.grow(x, y, x + w, y + h);
        self.boxes.push(CirBox { x, y, w, h, radius, fill, border: role::NONE, bw: 0.0 });
    }
    /// A lead: its runs with their corners rounded, red, or black over a grey rim.
    fn lead(&mut self, pts: &[(f32, f32)], color: i32, w: f32) {
        for &(x, y) in pts {
            self.grow(x - w / 2.0 - 1.0, y - w / 2.0 - 1.0, x + w / 2.0 + 1.0, y + w / 2.0 + 1.0);
        }
        let d: SharedString = rounded(pts, BEND).into();
        if color == role::BLACK {
            self.paths.push(CirPath { d: d.clone(), w: w + 2.0, role: role::RIM, fill: false });
        }
        self.paths.push(CirPath { d, w, role: color, fill: false });
    }
    /// The current's way: a small head pointing where it flows (`right` or left).
    fn head(&mut self, x: f32, y: f32, right: bool) {
        let (q, b) = (5.0, 4.0);
        let d = if right {
            format!("M {} {} L {} {} L {} {} Z", x + q, y, x - b, y - q, x - b, y + q)
        } else {
            format!("M {} {} L {} {} L {} {} Z", x - q, y, x + b, y - q, x + b, y + q)
        };
        self.grow(x - q, y - q, x + q, y + q);
        self.paths.push(CirPath { d: d.into(), w: 0.0, role: role::TEXT, fill: true });
    }
    fn dot(&mut self, x: f32, y: f32, r: f32, color: i32) {
        self.grow(x - r, y - r, x + r, y + r);
        self.dots.push(CirDot { x, y, r, role: color });
    }
    /// Words at a point, in Roboto at `size` (`medium`: its 500 weight), measured as the meter draws them.
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, x: f32, y: f32, t: &str, size: f32, medium: bool, color: i32, anchor: Anchor, base: Base) {
        let w = text_width(t, size, medium).ceil();
        let h = (size * 1.25).ceil();
        let left = match anchor {
            Anchor::Start => x,
            Anchor::Middle => x - w / 2.0,
            Anchor::End => x - w,
        };
        let top = match base {
            Base::Middle => y - h / 2.0,
            Base::Bottom => y - h,
        };
        // (the ink is the glyphs': a line's box is taller than its letters by about a fifth)
        let pad = (h - size * 0.9) / 2.0;
        self.grow(left, top + pad, left + w, top + h - pad);
        self.texts.push(CirText { x: left, y: top, w, h, text: t.into(), size, medium, role: color });
    }
    /// A binding post as on the panel: red or black where a lead goes in, a dim ring where none does; its word over it.
    fn post(&mut self, x: f32, y: f32, word: &str, lit: i32) {
        self.grow(x - POST_R, y - POST_R, x + POST_R, y + POST_R);
        self.posts.push(CirPost { x, y, r: POST_R, lit });
        let color = if lit == 0 { role::DIM } else { role::TEXT };
        self.text(x, y - POST_R - 3.0, word, WORD, true, color, Anchor::Middle, Base::Bottom);
    }
}

/// A run's path with its corners rounded to `rad` (each at most half its shorter side), as SVG path data.
fn rounded(pts: &[(f32, f32)], rad: f32) -> String {
    let mut d = format!("M {} {}", pts[0].0, pts[0].1);
    for i in 1..pts.len() - 1 {
        let ((px, py), (cx, cy), (nx, ny)) = (pts[i - 1], pts[i], pts[i + 1]);
        let (l1, l2) = ((cx - px).hypot(cy - py), (nx - cx).hypot(ny - cy));
        let q = rad.min(l1 / 2.0).min(l2 / 2.0);
        let (ax, ay) = (cx - (cx - px) / l1 * q, cy - (cy - py) / l1 * q);
        let (bx, by) = (cx + (nx - cx) / l2 * q, cy + (ny - cy) / l2 * q);
        d += &format!(" L {ax} {ay} Q {cx} {cy} {bx} {by}");
    }
    let (lx, ly) = pts[pts.len() - 1];
    d + &format!(" L {lx} {ly}")
}

/// A drawing's pieces, before they are placed: a kit with the ink's box.
fn draw(topic: Topic, side: Side, load: &str) -> Kit {
    let ac = matches!(topic, Topic::Aci | Topic::AcPower);
    let power = matches!(topic, Topic::DcPower | Topic::DcPowerSense | Topic::AcPower);
    let sense = topic == Topic::DcPowerSense;
    let mut k = Kit::default();
    // the circuit: the rail and its word, the stub, the load and the gap in their order, the run into GND
    k.wire((-9.0, 0.0), (9.0, 0.0));
    k.text(0.0, -5.0, if ac { "V~" } else { "+V" }, 12.0, true, role::TEXT, Anchor::Middle, Base::Bottom);
    k.wire((0.0, 0.0), (0.0, STUB));
    let mut y = STUB;
    let load_at = |k: &mut Kit, y: f32| {
        k.boxes.push(CirBox {
            x: -7.0,
            y,
            w: 14.0,
            h: LOAD,
            radius: 0.0,
            fill: role::PANEL,
            border: role::LABEL,
            bw: 2.0,
        });
        k.grow(-8.0, y - 1.0, 8.0, y + LOAD + 1.0);
        k.text(-14.0, y + LOAD / 2.0, load, 12.0, false, role::DIM, Anchor::End, Base::Middle);
    };
    let (gt, gb);
    match side {
        Side::Under => {
            load_at(&mut k, y);
            y += LOAD;
            k.wire((0.0, y), (0.0, y + RUN));
            y += RUN;
            (gt, gb) = (y, y + GAP);
            y += GAP;
            k.wire((0.0, y), (0.0, y + RUN));
            y += RUN;
        }
        Side::Over => {
            (gt, gb) = (y, y + GAP);
            y += GAP;
            k.wire((0.0, y), (0.0, y + RUN));
            y += RUN;
            load_at(&mut k, y);
            y += LOAD;
            k.wire((0.0, y), (0.0, y + FOOT));
            y += FOOT;
        }
    }
    for (half, dy) in [(10.0, 0.0), (6.0, 5.0), (2.0, 10.0)] {
        k.wire((-half, y + dy), (half, y + dy));
    }
    // the posts where they are on the panel - the sense pair over the input's A, LO, HI - at the gap's height
    let ay = (gt + gb) / 2.0;
    let sy = ay - if sense { DY_SENSE } else { DY };
    let (a, lo, hi, slo, shi) =
        ((REACH, ay), (REACH + DX, ay), (REACH + 2.0 * DX, ay), (REACH + DX, sy), (REACH + 2.0 * DX, sy));
    // the case round them and their words, filled
    let left = REACH - POST_R - 12.0;
    let right = shi.0 + POST_R + 7.0 + text_width("SENSE", 10.0, true).ceil() + 10.0;
    let top = slo.1 - POST_R - (WORD + 4.0) - 8.0;
    let bottom = ay + POST_R + 6.0;
    k.fill_box(left, top, right - left, bottom - top, 8.0, role::CASE);
    // the leads: the red an L into A, the black out of LO, along, and down into the circuit
    k.lead(&[(0.0, gt), (0.0, ay), a], role::RED, LEAD_W);
    k.lead(&[lo, (lo.0, gb), (0.0, gb), (0.0, gb + TAIL)], role::BLACK, LEAD_W);
    // power: HI from the +V side, out over the case and into HI from its right; SENSE HI from the load's GND end,
    // between the rows of posts and up into it
    if power {
        let (yh, xr) = (9.0, right + 18.0);
        k.lead(&[(0.0, yh), (xr, yh), (xr, ay), hi], role::RED, LEAD_W);
        k.dot(0.0, yh, 3.5, role::RED);
    }
    if sense {
        // midway between the sense posts' feet and the tops of the input posts' words
        let y = (sy + POST_R + ay - POST_R - 3.0 - WORD) / 2.0;
        k.lead(&[(0.0, y), (shi.0, y), shi], role::RED, 2.5);
        k.dot(0.0, y, 3.0, role::RED);
    }
    // the current's way, on the leads only: in at A, out at LO (AC goes both ways: none)
    if !ac {
        let hx = (left - 6.0) / 2.0;
        k.head(hx, ay, true);
        k.head(hx, gb, false);
    }
    k.post(a.0, a.1, "A", 1);
    k.post(lo.0, lo.1, "LO", 2);
    k.post(hi.0, hi.1, "HI", if power { 1 } else { 0 });
    k.post(slo.0, slo.1, "LO", 0);
    k.post(shi.0, shi.1, "HI", if sense { 1 } else { 0 });
    k.text(shi.0 + POST_R + 7.0, shi.1, "SENSE", 10.0, true, role::DIM, Anchor::Start, Base::Middle);
    k
}

/// The kit placed: its ink's left at 1 px, its top at 1 px under `y0` (a pair's shared top), `y1` its foot.
fn place(k: Kit, y0: f32, y1: f32) -> CircuitScene {
    let (x0, _, x1, _) = k.ink.expect("a drawing has ink");
    let (dx, dy) = (1.0 - x0, 1.0 - y0);
    let paths: Vec<CirPath> = k.paths.into_iter().map(|p| CirPath { d: shift(&p.d, dx, dy).into(), ..p }).collect();
    let boxes: Vec<CirBox> = k.boxes.into_iter().map(|b| CirBox { x: b.x + dx, y: b.y + dy, ..b }).collect();
    let texts: Vec<CirText> = k.texts.into_iter().map(|t| CirText { x: t.x + dx, y: t.y + dy, ..t }).collect();
    let posts: Vec<CirPost> = k.posts.into_iter().map(|p| CirPost { x: p.x + dx, y: p.y + dy, ..p }).collect();
    let dots: Vec<CirDot> = k.dots.into_iter().map(|d| CirDot { x: d.x + dx, y: d.y + dy, ..d }).collect();
    CircuitScene {
        width: (x1 - x0 + 2.0).ceil(),
        height: (y1 - y0 + 2.0).ceil(),
        paths: ModelRc::new(VecModel::from(paths)),
        boxes: ModelRc::new(VecModel::from(boxes)),
        texts: ModelRc::new(VecModel::from(texts)),
        posts: ModelRc::new(VecModel::from(posts)),
        dots: ModelRc::new(VecModel::from(dots)),
    }
}

/// Path data moved by (dx, dy): every coordinate pair after a command letter.
fn shift(d: &str, dx: f32, dy: f32) -> String {
    let mut out = Vec::new();
    let mut xy = 0;
    for tok in d.split_whitespace() {
        match tok.parse::<f32>() {
            Ok(v) => {
                out.push(format!("{}", v + if xy % 2 == 0 { dx } else { dy }));
                xy += 1;
            }
            Err(_) => {
                out.push(tok.to_string());
                xy = 0;
            }
        }
    }
    out.join(" ")
}

/// A topic's drawings, made, and their shared top and foot: current's two places (under the load, over it) are of one
/// height, so their captions line up; power's one.
fn kits(topic: Topic, load: &str) -> (Vec<Kit>, f32, f32) {
    let sides: &[Side] = match topic {
        Topic::Dci | Topic::Aci => &[Side::Under, Side::Over],
        _ => &[Side::Under],
    };
    let kits: Vec<Kit> = sides.iter().map(|&s| draw(topic, s, load)).collect();
    let (y0, y1) = kits.iter().filter_map(|k| k.ink).fold((f32::MAX, f32::MIN), |(a, b), i| (a.min(i.1), b.max(i.3)));
    (kits, y0, y1)
}

/// A topic's drawings; `load` names the load (a sensor's point names its sensor).
pub fn figures(topic: Topic, load: &str) -> Vec<CircuitScene> {
    let (kits, y0, y1) = kits(topic, load);
    kits.into_iter().map(|k| place(k, y0, y1)).collect()
}

/// How large a topic's drawings are, in whole pixels (as [`figures`] makes them).
pub fn sizes(topic: Topic, load: &str) -> Vec<(i32, i32)> {
    let (kits, y0, y1) = kits(topic, load);
    let h = (y1 - y0 + 2.0).ceil() as i32;
    kits.iter().filter_map(|k| k.ink).map(|(x0, _, x1, _)| ((x1 - x0 + 2.0).ceil() as i32, h)).collect()
}

/// A drawing as a picture in `theme`'s colours, opaque on the card's colour, so the screen copies it in rather than
/// blending it: drawn once by Slint in a window of its own (`CircuitSheet`, which has the Paths the screen may not:
/// ui/icons.slint says why), taken through `aside` as the icons' sheet takes its window.
pub fn picture(aside: &Aside, scene: CircuitScene, theme: &Theme) -> Result<Image, String> {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    *aside.borrow_mut() = Some(window.clone());
    // a component takes its window when it is first asked for it, not when it is made
    let made = CircuitSheet::new().inspect(|sheet| {
        sheet.window();
    });
    let left = aside.borrow_mut().take();
    let sheet = made.map_err(|e| format!("Help's drawing: {e}"))?;
    if left.is_some() {
        return Err("Help's drawing did not take its window".into());
    }
    let rgb = |v: u32| Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8);
    let (w, h) = (scene.width.ceil() as u32, scene.height.ceil() as u32);
    sheet.set_scene(scene);
    sheet.set_label(rgb(theme.label));
    sheet.set_text(rgb(theme.text));
    sheet.set_dim(rgb(theme.dim));
    sheet.set_panel(rgb(theme.panel));
    sheet.set_unlit(rgb(theme.unlit));
    sheet.set_plot(rgb(theme.plot));
    window.set_size(PhysicalSize::new(w, h));
    sheet.show().map_err(|e| format!("Help's drawing: {e}"))?;
    let shot = sheet.window().take_snapshot().map_err(|e| format!("Help's drawing: {e}"));
    let _ = sheet.hide();
    let shot = shot?;
    let mut px = SharedPixelBuffer::<Rgb8Pixel>::new(shot.width(), shot.height());
    for (d, s) in px.make_mut_slice().iter_mut().zip(shot.as_slice()) {
        *d = Rgb8Pixel { r: s.r, g: s.g, b: s.b };
    }
    Ok(Image::from_rgb8(px))
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;

    fn bends(d: &str) -> usize {
        d.matches('Q').count()
    }

    /// The red lead is an L - one turn - and the black one turns at both its ends; the heads sit on the leads only,
    /// two of them, none for AC.
    #[test]
    fn the_leads_have_their_shapes() {
        for topic in [Topic::Dci, Topic::Aci] {
            for scene in figures(topic, "Load") {
                let paths: Vec<CirPath> = scene.paths.iter().collect();
                let red: Vec<&CirPath> = paths.iter().filter(|p| p.role == role::RED).collect();
                let black: Vec<&CirPath> = paths.iter().filter(|p| p.role == role::BLACK).collect();
                assert_eq!(red.len(), 1);
                assert_eq!(bends(&red[0].d), 1, "{}", red[0].d);
                assert_eq!(black.len(), 1);
                assert_eq!(bends(&black[0].d), 2, "{}", black[0].d);
                let heads = paths.iter().filter(|p| p.fill).count();
                assert_eq!(heads, if topic == Topic::Aci { 0 } else { 2 });
            }
        }
    }

    /// Current's two drawings share one height; power's has HI lit and its lead, and SENSE HI only at the load.
    #[test]
    fn pairs_line_up_and_power_lights_its_posts() {
        let pair = figures(Topic::Dci, "Load");
        assert_eq!(pair.len(), 2);
        assert_eq!(pair[0].height, pair[1].height);
        for (topic, sense) in [(Topic::DcPower, false), (Topic::DcPowerSense, true), (Topic::AcPower, false)] {
            let scene = &figures(topic, "Load")[0];
            let lit: Vec<i32> = scene.posts.iter().map(|p| p.lit).collect();
            assert_eq!(lit, vec![1, 2, 1, 0, i32::from(sense)], "{topic:?}");
            let reds = scene.paths.iter().filter(|p| p.role == role::RED).count();
            assert_eq!(reds, 2 + usize::from(sense), "A's lead and HI's, SENSE HI's");
        }
    }

    /// The drawing starts at its ink: nothing left of 0 or above 0, the edges within 2 px of something drawn.
    #[test]
    fn the_box_is_the_inks() {
        for topic in [Topic::Dci, Topic::DcPowerSense] {
            for scene in figures(topic, "Pressure") {
                let lefts = scene.texts.iter().map(|t| t.x).chain(scene.boxes.iter().map(|b| b.x));
                let min = lefts.fold(f32::MAX, f32::min);
                assert!((0.0..=2.0).contains(&min), "{topic:?}: leftmost ink at {min}");
                assert!(scene.width > 200.0 && scene.width < 360.0, "{topic:?}: {}", scene.width);
            }
        }
    }

    #[test]
    fn rounded_corners_stay_on_their_runs() {
        assert_eq!(rounded(&[(0.0, 0.0), (0.0, 20.0), (40.0, 20.0)], 8.0), "M 0 0 L 0 12 Q 0 20 8 20 L 40 20");
        assert_eq!(shift("M 0 0 L 0 12 Q 0 20 8 20", 1.0, 2.0), "M 1 2 L 1 14 Q 1 22 9 22");
    }
}
