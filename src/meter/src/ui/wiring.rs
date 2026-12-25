// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! A wiring (`app::wiring`) in pixels, for the Connections widget (ui/connections.slint): every position it draws at
//! comes from here - the posts with their legends, the parts and their names, the leads as straight runs (a grey rim
//! under a black one), the dots where leads meet, a source's terminals.

use slint::{Color, ModelRc, VecModel};

use super::{WireDot, WirePart, WirePost, WireSeg, WiringScene};
use crate::app::wiring::{Label, Lead, PartKind, Post, Wiring};

/// A column and a row of the grid, px; the room over the sense pair (their legends); the margins.
const COL: f32 = 72.0;
const ROW: f32 = 70.0;
const TOP: f32 = 38.0;
const MARGIN: f32 = 8.0;
/// A post's radius.
const POST_R: f32 = 17.0;
/// The SENSE caption beside the sense pair: its gap from the sense HI post, and its width at 11 px.
const CAPTION_GAP: f32 = 12.0;
const CAPTION_W: f32 = 44.0;
/// The room a name under a part takes.
const BELOW: f32 = 24.0;
/// A step's pitch at the right of the drawing (two lines at most), and the gap before them.
pub const STEP_PITCH: f32 = 52.0;

/// The panel's colours, as design/help/binding-posts.svg has them: HI's and A's red, LO's black and its rim; a thin
/// black lead is drawn grey, to show on the dark.
const RED: Color = Color::from_rgb_u8(0xc8, 0x31, 0x2b);
const BLACK: Color = Color::from_rgb_u8(0x12, 0x12, 0x14);
const RIM: Color = Color::from_rgb_u8(0x6b, 0x6b, 0x72);
const SENSE_GREY: Color = Color::from_rgb_u8(0x8a, 0x8a, 0x90);

/// A name's width at 12 px, about.
fn text_w(s: &str) -> f32 {
    s.chars().count() as f32 * 6.6
}

/// The grid's extent the wiring takes: its left and right columns, its foot row (all of it, its names too).
fn bounds(w: &Wiring) -> (f32, f32, f32) {
    let (mut l, mut r, mut foot) = (-POST_R / COL, 2.0 + (POST_R + CAPTION_GAP + CAPTION_W) / COL, 1.0 + POST_R / ROW);
    for p in &w.parts {
        let (x, y, pw, ph) = p.at;
        let name_l = match p.label {
            Label::Left => x - (text_w(&p.name) + 8.0) / COL,
            Label::Below => x + pw / 2.0 - text_w(&p.name) / 2.0 / COL,
            Label::Inside => x,
        };
        l = l.min(x).min(name_l);
        r = r.max(x + pw);
        foot = foot.max(y + ph + if p.label == Label::Below { BELOW / ROW } else { 0.0 });
    }
    for (x, y) in w.wires.iter().flat_map(|w| w.path.iter().copied()) {
        l = l.min(x);
        r = r.max(x);
        foot = foot.max(y);
    }
    (l, r, foot)
}

/// The drawing's height, px.
fn height(w: &Wiring) -> f32 {
    let (_, _, foot) = bounds(w);
    (foot * ROW + TOP + MARGIN).ceil()
}

/// A settings row's height for a wiring: the drawing, or its steps where they take more, with 8 px over and under.
pub fn row_h(w: &Wiring) -> i32 {
    let steps = w.steps.len() as f32 * STEP_PITCH;
    (height(w).max(steps) + 16.0).ceil() as i32
}

/// The wiring in pixels.
pub fn scene(w: &Wiring) -> WiringScene {
    let (l, r, _) = bounds(w);
    let px = |x: f32| (x - l) * COL + MARGIN;
    let py = |y: f32| y * ROW + TOP;
    let posts: Vec<WirePost> = Post::ALL
        .iter()
        .map(|&p| {
            let (x, y) = p.at();
            WirePost { x: px(x), y: py(y), lit: w.uses(p), word: p.word().into(), red: p.red() }
        })
        .collect();
    let parts: Vec<WirePart> = w
        .parts
        .iter()
        .map(|p| {
            let (x, y, pw, ph) = (px(p.at.0), py(p.at.1), p.at.2 * COL, p.at.3 * ROW);
            let upright = ph > pw;
            let (lx, ly, align) = match p.label {
                Label::Inside if upright => (x + pw / 2.0, y + ph / 2.0 - 8.0, 1),
                Label::Inside => (x + 10.0, y + ph - 22.0, 0),
                Label::Below => (x + pw / 2.0, y + ph + 6.0, 1),
                Label::Left => (x - 8.0, y + ph / 2.0 - 8.0, 2),
            };
            let kind = match p.kind {
                PartKind::Source => 0,
                PartKind::Resistor => 1,
                PartKind::Capacitor => 2,
                PartKind::Diode => 3,
            };
            WirePart { x, y, w: pw, h: ph, kind, name: p.name.as_str().into(), lx, ly, align }
        })
        .collect();
    // the leads: a black one's rims first, then every lead over them
    let run = |a: (f32, f32), b: (f32, f32), t: f32, color: Color| {
        let (x0, x1) = (px(a.0).min(px(b.0)), px(a.0).max(px(b.0)));
        let (y0, y1) = (py(a.1).min(py(b.1)), py(a.1).max(py(b.1)));
        WireSeg { x: x0 - t / 2.0, y: y0 - t / 2.0, w: x1 - x0 + t, h: y1 - y0 + t, color }
    };
    let mut segs = Vec::new();
    for wire in w.wires.iter().filter(|w| w.lead == Lead::Black) {
        segs.extend(wire.path.windows(2).map(|p| run(p[0], p[1], 6.0, RIM)));
    }
    for wire in &w.wires {
        let (t, color) = match wire.lead {
            Lead::Red => (4.0, RED),
            Lead::Black => (4.0, BLACK),
            Lead::SenseRed => (2.0, RED),
            Lead::SenseBlack => (2.0, SENSE_GREY),
        };
        segs.extend(wire.path.windows(2).map(|p| run(p[0], p[1], t, color)));
    }
    let dot = |x: f32, y: f32, size: f32, lead: Lead, sign: &str| {
        let black = matches!(lead, Lead::Black | Lead::SenseBlack);
        WireDot { x: px(x), y: py(y), size, color: if black { BLACK } else { RED }, rim: black, sign: sign.into() }
    };
    let mut dots: Vec<WireDot> = w.dots.iter().map(|&(x, y, lead)| dot(x, y, 10.0, lead, "")).collect();
    for p in &w.parts {
        dots.extend(p.pins.iter().map(|&(x, y, lead, sign)| dot(x, y, 12.0, lead, sign)));
    }
    WiringScene {
        width: ((r - l) * COL + 2.0 * MARGIN).ceil(),
        height: height(w),
        sense_x: px(2.0) + POST_R + CAPTION_GAP,
        sense_y: py(0.0),
        posts: ModelRc::new(VecModel::from(posts)),
        parts: ModelRc::new(VecModel::from(parts)),
        segs: ModelRc::new(VecModel::from(segs)),
        dots: ModelRc::new(VecModel::from(dots)),
    }
}
