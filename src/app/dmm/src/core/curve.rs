// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! A user's sensor curve: from what the meter measures - DC volts, DC current, resistance on two or four wires,
//! frequency - to the sensor's own quantity, through points the user measured or typed. Between the points the curve
//! runs straight from one to the next, or is the least-squares polynomial of degree 1 to 3 through them all; past the
//! first and the last point it carries on (the end segments, or the polynomial), and says so ([`Side`]), as a reading
//! there is extrapolated. The Sensor function reads through it when its type is [`SensorType::User`].
//!
//! [`SensorType::User`]: opendm858_hal::dm858::sensor::SensorType::User

use crate::settings::Function;

/// The functions a user's sensor may read its input in.
pub const INPUTS: [Function; 5] = [Function::Dcv, Function::Dci, Function::Ohm2, Function::Ohm4, Function::Freq];

/// The highest degree a fit takes.
pub const MAX_DEGREE: u8 = 3;

/// A user's sensor's unit (`bar`, `%RH`): its text kept in place - up to [`UnitText::CAP`] bytes of UTF-8, cut
/// between characters - so the setup and the readings' configurations that carry it stay `Copy`.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct UnitText {
    len: u8,
    bytes: [u8; UnitText::CAP],
}

impl UnitText {
    pub const CAP: usize = 32;

    pub fn new(s: &str) -> Self {
        let mut end = s.len().min(Self::CAP);
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        let mut bytes = [0; Self::CAP];
        bytes[..end].copy_from_slice(&s.as_bytes()[..end]);
        Self { len: end as u8, bytes }
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }
}

impl std::fmt::Debug for UnitText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}

/// How the curve runs between its points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Straight from each point to the next, through every one.
    Lines,
    /// The least-squares polynomial of this degree (1 to [`MAX_DEGREE`], and below the points' count) through them.
    Fit(u8),
}

/// Where an input is against the points: before the first, among them, past the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Below,
    Within,
    Above,
}

/// Why points make no curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveError {
    /// Fewer than two points.
    TooFew,
    /// A point that is no number.
    NotANumber,
    /// Two points at the same input: the lines between them would have no slope to follow.
    SameInput,
    /// An input function a sensor cannot read in.
    Input,
}

/// A polynomial in the input scaled to -1..1 over the points (`u = (x - x0) / k`), so that its equations stay well
/// conditioned in any unit; coefficients from the constant up.
#[derive(Clone, Debug, PartialEq)]
struct Poly {
    x0: f64,
    k: f64,
    c: Vec<f64>,
}

impl Poly {
    fn at(&self, x: f64) -> f64 {
        let u = (x - self.x0) / self.k;
        self.c.iter().rev().fold(0.0, |y, c| y * u + c)
    }
}

/// A user's sensor curve, its points in order of their inputs.
#[derive(Clone, Debug, PartialEq)]
pub struct UserCurve {
    input: Function,
    points: Vec<(f64, f64)>,
    shape: Shape,
    fit: Option<Poly>,
}

impl UserCurve {
    /// The curve through `points` (input, output), read in `input`; a fit's degree is taken down to the points'
    /// count less one.
    pub fn new(input: Function, points: &[(f64, f64)], shape: Shape) -> Result<Self, CurveError> {
        if !INPUTS.contains(&input) {
            return Err(CurveError::Input);
        }
        if points.len() < 2 {
            return Err(CurveError::TooFew);
        }
        if points.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
            return Err(CurveError::NotANumber);
        }
        let mut points = points.to_vec();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        if points.windows(2).any(|w| same_input(w[0].0, w[1].0)) {
            return Err(CurveError::SameInput);
        }
        let shape = match shape {
            Shape::Fit(d) => Shape::Fit(d.clamp(1, MAX_DEGREE).min((points.len() - 1) as u8)),
            lines => lines,
        };
        let fit = match shape {
            Shape::Fit(d) => Some(least_squares(&points, d)),
            Shape::Lines => None,
        };
        Ok(Self { input, points, shape, fit })
    }

    /// The function its input is read in.
    pub fn input(&self) -> Function {
        self.input
    }

    /// Its points, in order of their inputs.
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// How it runs between its points (a fit's degree as it was taken).
    pub fn shape(&self) -> Shape {
        self.shape
    }

    /// Where `x` is against the points.
    pub fn side(&self, x: f64) -> Side {
        let (first, last) = (self.points[0].0, self.points[self.points.len() - 1].0);
        if x < first {
            Side::Below
        } else if x > last {
            Side::Above
        } else {
            Side::Within
        }
    }

    /// The output for the input `x`; `None` for an input that is no number.
    pub fn output(&self, x: f64) -> Option<f64> {
        if !x.is_finite() {
            return None;
        }
        let y = match &self.fit {
            Some(p) => p.at(x),
            None => {
                // the segment `x` is on - the first or the last carried on past the points
                let p = &self.points;
                let i = p.partition_point(|q| q.0 < x).clamp(1, p.len() - 1);
                let (a, b) = (p[i - 1], p[i]);
                a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0)
            }
        };
        y.is_finite().then_some(y)
    }

    /// How steep it is at `x`: the output's change for the input's, which carries the input's uncertainty over. On
    /// lines, at a point, the steeper of the two segments that meet there.
    pub fn slope(&self, x: f64) -> f64 {
        let span = self.points[self.points.len() - 1].0 - self.points[0].0;
        match &self.fit {
            Some(_) => {
                let h = 1e-6 * span;
                match (self.output(x + h), self.output(x - h)) {
                    (Some(a), Some(b)) => (a - b) / (2.0 * h),
                    _ => f64::NAN,
                }
            }
            None => {
                let p = &self.points;
                let seg = |i: usize| (p[i].1 - p[i - 1].1) / (p[i].0 - p[i - 1].0);
                let i = p.partition_point(|q| q.0 < x).clamp(1, p.len() - 1);
                if i < p.len() - 1 && same_input(x, p[i].0) {
                    let (a, b) = (seg(i), seg(i + 1));
                    if a.abs() >= b.abs() {
                        a
                    } else {
                        b
                    }
                } else {
                    seg(i)
                }
            }
        }
    }

    /// How far the curve misses its points at most: a fit's residual; lines go through every one.
    pub fn worst_miss(&self) -> f64 {
        self.points.iter().map(|&(x, y)| self.output(x).map_or(f64::INFINITY, |o| (o - y).abs())).fold(0.0, f64::max)
    }

    /// A checksum of what decides its outputs - the input function, the shape, every point - for a reading's
    /// configuration to say which curve it went through (FNV-1a over their bits).
    pub fn id(&self) -> u32 {
        let mut h: u32 = 0x811c_9dc5;
        let mut eat = |bytes: &[u8]| {
            for b in bytes {
                h ^= u32::from(*b);
                h = h.wrapping_mul(0x0100_0193);
            }
        };
        eat(&[INPUTS.iter().position(|f| *f == self.input).unwrap_or(0) as u8]);
        eat(&[match self.shape {
            Shape::Lines => 0,
            Shape::Fit(d) => d,
        }]);
        for (x, y) in &self.points {
            eat(&x.to_bits().to_le_bytes());
            eat(&y.to_bits().to_le_bytes());
        }
        h.max(1)
    }
}

/// Two inputs one point would stand on: equal to nine figures.
fn same_input(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1e-30)
}

/// The least-squares polynomial of degree `d` through `points` (sorted, at least `d + 1` of them): the normal
/// equations in the scaled input, solved by Gauss-Jordan with partial pivoting.
fn least_squares(points: &[(f64, f64)], d: u8) -> Poly {
    let (first, last) = (points[0].0, points[points.len() - 1].0);
    let (x0, k) = ((first + last) / 2.0, ((last - first) / 2.0).max(f64::MIN_POSITIVE));
    let n = usize::from(d) + 1;
    let mut a = vec![vec![0.0; n + 1]; n];
    for &(x, y) in points {
        let u = (x - x0) / k;
        let mut pw = vec![1.0; 2 * n];
        for i in 1..2 * n {
            pw[i] = pw[i - 1] * u;
        }
        for i in 0..n {
            a[i][n] += y * pw[i];
            for j in 0..n {
                a[i][j] += pw[i + j];
            }
        }
    }
    for i in 0..n {
        let piv = (i..n).max_by(|&p, &q| a[p][i].abs().total_cmp(&a[q][i].abs())).unwrap_or(i);
        a.swap(i, piv);
        let pivot = a[i].clone();
        if pivot[i] == 0.0 {
            continue;
        }
        for (r, row) in a.iter_mut().enumerate() {
            if r != i {
                let f = row[i] / pivot[i];
                for (v, p) in row.iter_mut().zip(&pivot).skip(i) {
                    *v -= f * p;
                }
            }
        }
    }
    let c = (0..n).map(|i| if a[i][i] != 0.0 { a[i][n] / a[i][i] } else { 0.0 }).collect();
    Poly { x0, k, c }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4-20 mA transmitter for 0 to 10 bar, measured against a gauge.
    fn pressure() -> Vec<(f64, f64)> {
        vec![(0.0040003, 0.0), (0.0080118, 2.5), (0.0120307, 5.0), (0.0160182, 7.5), (0.0199871, 10.0)]
    }

    #[test]
    fn lines_go_through_every_point_and_carry_on_past_the_ends() {
        let c = UserCurve::new(Function::Dci, &pressure(), Shape::Lines).unwrap();
        for (x, y) in pressure() {
            assert!((c.output(x).unwrap() - y).abs() < 1e-12, "{x} -> {y}");
        }
        assert_eq!(c.worst_miss(), 0.0);
        // halfway between two points: halfway between their outputs
        let mid = c.output((0.0080118 + 0.0120307) / 2.0).unwrap();
        assert!((mid - 3.75).abs() < 1e-12, "{mid}");
        // past the last: the last segment carried on, and the side says so
        let past = 0.0199871 + 0.0010;
        let slope = 2.5 / (0.0199871 - 0.0160182);
        assert!((c.output(past).unwrap() - (10.0 + slope * 0.0010)).abs() < 1e-9);
        assert_eq!(c.side(past), Side::Above);
        assert_eq!(c.side(0.003), Side::Below);
        assert_eq!(c.side(0.005), Side::Within);
        assert_eq!(c.side(0.0040003), Side::Within, "on the first point");
        assert!((c.output(0.0030003).unwrap() - (-2.5 / (0.0080118 - 0.0040003) * 0.001)).abs() < 1e-9);
    }

    #[test]
    fn a_fit_misses_noisy_points_a_little_and_is_exact_on_a_polynomial() {
        // a humidity probe's table, a fit of degree 2
        let pts = [(0.958, 5.0), (1.597, 25.0), (2.389, 50.0), (3.172, 75.0), (3.701, 92.0)];
        let c = UserCurve::new(Function::Dcv, &pts, Shape::Fit(2)).unwrap();
        assert_eq!(c.shape(), Shape::Fit(2));
        let miss = c.worst_miss();
        assert!(miss > 0.0 && miss < 1.5, "{miss}");
        // points on y = 3 - 2x + 0.5x^2, in megohms: the fit finds it again
        let f = |x: f64| 3.0 - 2.0 * x * 1e-6 + 0.5 * (x * 1e-6) * (x * 1e-6);
        let pts: Vec<(f64, f64)> = [0.5e6, 1e6, 2e6, 3.5e6, 5e6].iter().map(|&x| (x, f(x))).collect();
        let c = UserCurve::new(Function::Ohm2, &pts, Shape::Fit(2)).unwrap();
        assert!(c.worst_miss() < 1e-9, "{}", c.worst_miss());
        assert!((c.output(4e6).unwrap() - f(4e6)).abs() < 1e-9);
        assert!((c.slope(2e6) - (-2e-6 + 1e-12 * 2e6)).abs() < 1e-12, "{}", c.slope(2e6));
        // a cubic asked of three points: a quadratic through all three
        let c = UserCurve::new(Function::Freq, &[(1e3, 1.0), (2e3, 4.0), (3e3, 9.0)], Shape::Fit(3)).unwrap();
        assert_eq!(c.shape(), Shape::Fit(2));
        assert!(c.worst_miss() < 1e-9);
    }

    #[test]
    fn the_slope_is_the_segments_and_carries_the_inputs_uncertainty() {
        let c = UserCurve::new(Function::Dcv, &[(0.0, 0.0), (1.0, 10.0), (2.0, 40.0)], Shape::Lines).unwrap();
        assert_eq!(c.slope(0.5), 10.0);
        assert_eq!(c.slope(1.5), 30.0);
        assert_eq!(c.slope(1.0), 30.0, "at a point: the steeper side");
        assert_eq!(c.slope(5.0), 30.0, "past the last: the last segment's");
        assert_eq!(c.slope(-1.0), 10.0);
    }

    /// A unit is kept as typed, and a longer one cut between characters.
    #[test]
    fn a_unit_is_kept_in_place() {
        assert_eq!(UnitText::new("bar").as_str(), "bar");
        assert_eq!(UnitText::default().as_str(), "");
        let long = "\u{b5}".repeat(20);
        let cut = UnitText::new(&long);
        assert_eq!(cut.as_str(), "\u{b5}".repeat(16), "two bytes a character: 16 of them in 32");
        assert_eq!(format!("{:?}", UnitText::new("%RH")), "\"%RH\"");
    }

    #[test]
    fn points_that_make_no_curve_are_refused() {
        assert_eq!(UserCurve::new(Function::Dcv, &[(1.0, 1.0)], Shape::Lines), Err(CurveError::TooFew));
        assert_eq!(UserCurve::new(Function::Dcv, &[(1.0, 1.0), (1.0, 2.0)], Shape::Lines), Err(CurveError::SameInput));
        assert_eq!(
            UserCurve::new(Function::Dcv, &[(1.0, f64::NAN), (2.0, 2.0)], Shape::Lines),
            Err(CurveError::NotANumber)
        );
        assert_eq!(UserCurve::new(Function::Acv, &[(1.0, 1.0), (2.0, 2.0)], Shape::Lines), Err(CurveError::Input));
        // points in any order: sorted
        let c = UserCurve::new(Function::Dcv, &[(2.0, 20.0), (1.0, 10.0)], Shape::Lines).unwrap();
        assert_eq!(c.points(), &[(1.0, 10.0), (2.0, 20.0)]);
        assert_eq!(c.output(f64::NAN), None);
    }

    /// Another point, another shape or another input is another curve; the same is the same.
    #[test]
    fn the_id_follows_what_decides_the_outputs() {
        let a = UserCurve::new(Function::Dci, &pressure(), Shape::Lines).unwrap();
        assert_eq!(a.id(), UserCurve::new(Function::Dci, &pressure(), Shape::Lines).unwrap().id());
        assert_ne!(a.id(), UserCurve::new(Function::Dci, &pressure(), Shape::Fit(2)).unwrap().id());
        assert_ne!(a.id(), UserCurve::new(Function::Dcv, &pressure(), Shape::Lines).unwrap().id());
        let mut moved = pressure();
        moved[2].1 = 5.01;
        assert_ne!(a.id(), UserCurve::new(Function::Dci, &moved, Shape::Lines).unwrap().id());
        assert_ne!(a.id(), 0);
    }
}
