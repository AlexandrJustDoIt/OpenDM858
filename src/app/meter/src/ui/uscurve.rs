// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! A user's sensor's curve as its page draws it (design/demo/usens.js `drawUsCurve`): the outputs at the left, a row of
//! dots at each step of them between the first and the last point, the inputs under the first and the last point; the
//! curve solid among the points and dashed past them, a little past them each side; the points as dots ringed in the
//! card's colour. It is a scene of ui/circuit.slint's, drawn once into a picture (circuit.rs `picture`) while the
//! sensor and the theme stay as they are; the input now - a line across, the curve's point on it ringed - is the
//! screen's own, over it, as it moves with every reading ([`now`]).

use slint::{ModelRc, VecModel};

use super::circuit::role;
use super::glyphs::text_width;
use super::{CirBox, CirDot, CirPath, CirText, CircuitScene};
use crate::app::usens::UserSensor;

/// The chart, px: its width (the card's content) and height, the outputs' column at its left (wider where a label needs
/// it) and the gap after its labels, the inputs' line under the chart.
pub const W: f32 = 728.0;
pub const H: f32 = 188.0;
const LW: f32 = 64.0;
const GAP: f32 = 10.0;
const BH: f32 = 22.0;
/// The curve's samples across the chart.
const N: usize = 160;
/// The labels' size.
const LABEL: f32 = 13.0;

/// How the chart maps an input and an output to its pixels: the outputs' column, the inputs it spans (12 % past the
/// points each side), the outputs (to whole steps), the step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chart {
    left: f32,
    xa: f64,
    xb: f64,
    lo: f64,
    hi: f64,
    step: f64,
}

impl Chart {
    pub fn x(&self, v: f64) -> f32 {
        self.left + ((v - self.xa) / (self.xb - self.xa)) as f32 * (W - self.left - 1.0)
    }

    /// An output's place: the curve's.
    fn at(&self, v: f64) -> f32 {
        10.5 + ((self.hi - v) / (self.hi - self.lo)) as f32 * (H - BH - 18.0)
    }

    /// An output's place in the middle of a row of pixels: that of a row of dots, a label, a point.
    pub fn y(&self, v: f64) -> f32 {
        self.at(v).floor() + 0.5
    }

    /// The inputs it spans.
    pub fn spans(&self, x: f64) -> bool {
        (self.xa..=self.xb).contains(&x)
    }

    /// The outputs its rows of dots stand at, each with its label and how wide that is.
    fn rows(&self, unit: &str) -> Vec<(f64, String, f32)> {
        let steps = ((self.hi - self.lo) / self.step).round() as usize;
        (0..=steps)
            .map(|k| {
                let v = self.lo + k as f64 * self.step;
                let t = label(v, unit);
                let w = text_width(&t, LABEL, false).ceil();
                (v, t, w)
            })
            .collect()
    }
}

/// A step of 1, 2 or 5 times a power of ten that cuts `span` into about `n`.
fn nice_step(span: f64, n: f64) -> f64 {
    let raw = span / n;
    let p = 10f64.powf(raw.log10().floor());
    let m = raw / p;
    p * if m < 1.5 {
        1.0
    } else if m < 3.0 {
        2.0
    } else if m < 7.0 {
        5.0
    } else {
        10.0
    }
}

/// The chart of `s`'s curve; none while its points make none.
pub fn chart(s: &UserSensor) -> Option<Chart> {
    let curve = s.curve()?;
    let p = curve.points();
    let (x0, x1) = (p[0].0, p[p.len() - 1].0);
    let pad = (x1 - x0) * 0.12;
    let (xa, xb) = (x0 - pad, x1 + pad);
    let ys = (0..=N).filter_map(|i| curve.output(xa + (xb - xa) * i as f64 / N as f64));
    let (lo, hi) = ys.chain(p.iter().map(|q| q.1)).fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(y), b.max(y)));
    let step = nice_step(if hi > lo { hi - lo } else { 1.0 }, 6.0);
    let (lo, hi) = ((lo / step).floor() * step, (hi / step).ceil() * step);
    let hi = if hi > lo { hi } else { lo + step };
    let c = Chart { left: LW, xa, xb, lo, hi, step };
    let widest = c.rows(&s.unit).iter().map(|r| r.2).fold(0.0, f32::max);
    Some(Chart { left: LW.max(widest + GAP), ..c })
}

/// An output as the left column writes it: to six places, without the zeros that end it.
fn label(v: f64, unit: &str) -> String {
    let t = format!("{v:.6}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    let t = if t == "-0" { "0" } else { t };
    format!("{t} {unit}")
}

/// `s`'s curve as a scene, on its chart.
pub fn scene(s: &UserSensor) -> Option<(CircuitScene, Chart)> {
    let (curve, c) = (s.curve()?, chart(s)?);
    let p = curve.points();
    let (mut boxes, mut texts, mut paths, mut dots) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    // the rows of dots, a dot every 7 px or so between each two points' columns
    let cols: Vec<f32> = p.iter().map(|q| c.x(q.0).round()).collect();
    for (v, t, tw) in c.rows(&s.unit) {
        let y = (c.y(v) - 0.5).round();
        for w in cols.windows(2) {
            let n = ((w[1] - w[0]) / 7.0).round().max(1.0) as usize;
            for j in 0..=n {
                let x = (w[0] + (w[1] - w[0]) * j as f32 / n as f32).round();
                boxes.push(CirBox {
                    x,
                    y,
                    w: 1.0,
                    h: 1.0,
                    radius: 0.0,
                    fill: role::FAINT,
                    border: role::NONE,
                    bw: 0.0,
                });
            }
        }
        // its output at the left
        texts.push(CirText {
            x: c.left - GAP - tw,
            y: c.y(v) - 8.0,
            w: tw,
            h: 16.0,
            text: t.into(),
            size: LABEL,
            medium: false,
            role: role::DIM,
        });
    }
    // the first and the last point's inputs under them
    for &(x, _) in [p[0], p[p.len() - 1]].iter() {
        let t = s.in_fmt(x, 0);
        let tw = text_width(&t, LABEL, false).ceil();
        let at = c.x(x).clamp(c.left + 40.0, W - 40.0);
        texts.push(CirText {
            x: at - tw / 2.0,
            y: H - 4.0 - 12.5,
            w: tw,
            h: 16.0,
            text: t.into(),
            size: LABEL,
            medium: false,
            role: role::DIM,
        });
    }
    // the curve: solid among the points, dashed past them
    let sample = |from: f64, to: f64| -> Vec<(f32, f32)> {
        let mut xs: Vec<f64> =
            (0..=N).map(|i| c.xa + (c.xb - c.xa) * i as f64 / N as f64).filter(|x| *x > from && *x < to).collect();
        xs.extend([from, to]);
        xs.sort_by(f64::total_cmp);
        xs.dedup();
        xs.into_iter().filter_map(|x| curve.output(x).map(|y| (c.x(x), c.at(y)))).collect()
    };
    let (x0, x1) = (p[0].0, p[p.len() - 1].0);
    let solid = sample(x0, x1);
    paths.push(CirPath { d: line(&solid).into(), w: 2.0, role: role::PLOT, fill: false });
    for side in [sample(c.xa, x0), sample(x1, c.xb)] {
        let d = dashes(&side, 5.0, 4.0);
        if !d.is_empty() {
            paths.push(CirPath { d: d.into(), w: 2.0, role: role::DIM, fill: false });
        }
    }
    // the points, ringed in the card's colour
    for &(x, y) in p {
        dots.push(CirDot { x: c.x(x), y: c.y(y), r: 5.5, role: role::PANEL });
        dots.push(CirDot { x: c.x(x), y: c.y(y), r: 4.0, role: role::TEXT });
    }
    let scene = CircuitScene {
        width: W,
        height: H,
        paths: ModelRc::new(VecModel::from(paths)),
        boxes: ModelRc::new(VecModel::from(boxes)),
        texts: ModelRc::new(VecModel::from(texts)),
        posts: ModelRc::new(VecModel::default()),
        dots: ModelRc::new(VecModel::from(dots)),
    };
    Some((scene, c))
}

/// A polyline as path data.
fn line(pts: &[(f32, f32)]) -> String {
    let mut d = String::new();
    for (i, (x, y)) in pts.iter().enumerate() {
        d += &format!("{}{x} {y} ", if i == 0 { "M " } else { "L " });
    }
    d.trim_end().to_string()
}

/// A polyline dashed: `on` px drawn, `off` px left, along its length.
fn dashes(pts: &[(f32, f32)], on: f32, off: f32) -> String {
    let mut d = String::new();
    let (mut drawing, mut left) = (true, on);
    for w in pts.windows(2) {
        let ((ax, ay), (bx, by)) = (w[0], w[1]);
        let len = (bx - ax).hypot(by - ay);
        let mut at = 0.0;
        while at < len {
            let step = left.min(len - at);
            let (t0, t1) = (at / len, (at + step) / len);
            if drawing {
                let (x0, y0) = (ax + (bx - ax) * t0, ay + (by - ay) * t0);
                let (x1, y1) = (ax + (bx - ax) * t1, ay + (by - ay) * t1);
                d += &format!("M {x0} {y0} L {x1} {y1} ");
            }
            at += step;
            left -= step;
            if left <= 1e-3 {
                drawing = !drawing;
                left = if drawing { on } else { off };
            }
        }
    }
    d.trim_end().to_string()
}

/// The input now on the chart: the line's x, the ringed point's y, and whether it is past the points (the warning's
/// colour); none off the chart or without a value.
pub fn now(s: &UserSensor, c: &Chart, x: f64) -> Option<(f32, f32, bool)> {
    let curve = s.curve()?;
    if !x.is_finite() || !c.spans(x) {
        return None;
    }
    let y = curve.output(x)?;
    let past = curve.side(x) != opendm858_dmm::core::curve::Side::Within;
    Some((c.x(x).round() + 0.5, c.y(y), past))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::usens::{Made, Point};
    use opendm858_dmm::Function;
    use slint::Model;

    fn pressure() -> UserSensor {
        let pt = |x: f64, y: f64| Point { x, y, made: Made::Typed, when: 0 };
        UserSensor {
            id: 1,
            name: "Pressure".into(),
            input: Function::Dci,
            unit: "bar".into(),
            fit: false,
            degree: 2,
            points: vec![pt(0.004, 0.0), pt(0.008, 2.5), pt(0.012, 5.0), pt(0.016, 7.5), pt(0.020, 10.0)],
        }
    }

    /// The outputs span whole steps that hold the curve; the points sit on the chart, the first and the last 12 % in
    /// from its ends.
    #[test]
    fn the_chart_holds_the_curve() {
        let s = pressure();
        let c = chart(&s).unwrap();
        assert_eq!(c.step, 2.0);
        assert!(c.lo <= -0.5 && c.hi >= 10.5, "{c:?}");
        let (a, b) = (c.x(0.004), c.x(0.020));
        assert!((a - LW - 0.12 / 1.24 * (W - LW - 1.0)).abs() < 0.5, "{a}");
        assert!(b < W && b > a);
        assert!(c.y(c.hi) < c.y(c.lo), "up is more");
        assert_eq!(label(2.5, "bar"), "2.5 bar");
        assert_eq!(label(-0.0, "bar"), "0 bar");
        assert_eq!(nice_step(10.0, 6.0), 2.0);
    }

    /// A straight curve is drawn straight: its pixels are not whole ones.
    #[test]
    fn a_straight_curve_is_drawn_straight() {
        let (scene, c) = scene(&pressure()).unwrap();
        let solid = scene.paths.row_data(0).unwrap();
        let n: Vec<f32> = solid.d.split_whitespace().filter_map(|t| t.parse().ok()).collect();
        let (x0, y0, x1, y1) = (c.x(0.004), c.at(0.0), c.x(0.020), c.at(10.0));
        assert!(n.len() > 200);
        for p in n.chunks(2) {
            let line = y0 + (p[0] - x0) / (x1 - x0) * (y1 - y0);
            assert!((p[1] - line).abs() < 0.01, "{p:?} is off the line's {line}");
        }
    }

    /// No output loses a digit at the left: its column grows with its labels.
    #[test]
    fn the_outputs_fit_their_column() {
        for (unit, top) in [("bar", 10.0), ("mmHg", 1000.0), ("Pa", 1e6), ("mbar", -1000.0), ("mmmmmmmm", 1e9)] {
            let mut s = pressure();
            s.unit = unit.into();
            s.points.iter_mut().for_each(|p| p.y *= top / 10.0);
            let (scene, c) = scene(&s).unwrap();
            let labels: Vec<CirText> = scene.texts.iter().filter(|t| t.text.ends_with(unit)).collect();
            assert!(labels.len() > 5 && labels.iter().all(|t| t.x >= 0.0 && t.x + t.w <= c.left), "{unit}: {labels:?}");
            assert_eq!(c.left == LW, unit == "bar", "{unit}: {}", c.left);
        }
    }

    #[test]
    fn the_scene_has_its_parts() {
        let (scene, c) = scene(&pressure()).unwrap();
        assert_eq!((scene.width, scene.height), (W, H));
        // two dots a point, a solid curve and its two dashed ends
        assert_eq!(scene.dots.row_count(), 10);
        assert_eq!(scene.paths.row_count(), 3);
        assert!(scene.boxes.row_count() > 100, "the rows of dots");
        // the input now: on the curve, and past the points in the warning's colour
        let (x, _, past) = now(&pressure(), &c, 0.012).unwrap();
        assert!(!past && (x - (c.x(0.012).round() + 0.5)).abs() < 1e-3);
        assert!(now(&pressure(), &c, 0.0205).unwrap().2);
        assert!(now(&pressure(), &c, 1.0).is_none(), "off the chart");
    }

    #[test]
    fn dashes_alternate_along_the_line() {
        let d = dashes(&[(0.0, 0.0), (18.0, 0.0)], 5.0, 4.0);
        assert_eq!(d, "M 0 0 L 5 0 M 9 0 L 14 0");
    }
}
