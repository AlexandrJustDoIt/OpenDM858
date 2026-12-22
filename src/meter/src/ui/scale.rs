// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The trend's scales: a value axis that is round and holds still, and the time grid.
//!
//! The value axis is divisions of a 1-2-5 step, from a multiple of the step to another - three to
//! [`MAX_DIVISIONS`] of them, as few as cover the data - so its labels are round numbers and the data fills most of
//! it. [`AxisHold`] keeps it until the data leaves it (it grows at once, with some headroom) or has used less than
//! [`SHRINK_BELOW`] of it for [`SHRINK_AFTER`] seconds: noise does not re-label it. A chart looked back at that has
//! stood still for [`SETTLE`] seconds has no noise to wait out: its axis fits what it shows at once.
//! The time grid sits at fixed distances from now (the right edge): the data scrolls under it.

/// The most divisions a value axis has.
pub const MAX_DIVISIONS: u32 = 6;
/// The axis shrinks when the data uses less than this share of it ...
pub const SHRINK_BELOW: f64 = 0.3;
/// ... for this long (seconds).
pub const SHRINK_AFTER: f64 = 3.0;
/// A chart looked back at has stood still once it has not moved for this long (seconds): [`AxisHold::settle`].
pub const SETTLE: f64 = 0.3;
/// The room left above and below the data when the axis is built, as a share of the data's span.
pub const HEADROOM: f64 = 0.05;

/// A value axis: `n` steps of `step` up from `lo`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub lo: f64,
    pub step: f64,
    pub n: u32,
}

impl Axis {
    pub fn hi(&self) -> f64 {
        self.lo + self.step * self.n as f64
    }

    pub fn span(&self) -> f64 {
        self.step * self.n as f64
    }

    /// The value of division line `i` (0 is the bottom).
    pub fn value(&self, i: u32) -> f64 {
        self.lo + self.step * i as f64
    }

    /// `lo..hi` lies within the axis.
    pub fn contains(&self, lo: f64, hi: f64) -> bool {
        let eps = self.step * 1e-9;
        lo >= self.lo - eps && hi <= self.hi() + eps
    }
}

/// The axis of the smallest 1-2-5 x 10^k step that covers `lo..hi`, at least `min_span` wide, in no more than
/// [`MAX_DIVISIONS`] steps: from the multiple of the step at or under `lo` to the one at or over `hi`.
pub fn nice_axis(lo: f64, hi: f64, min_span: f64) -> Axis {
    let (mut lo, mut hi) = (lo.min(hi), lo.max(hi));
    let min_span = if min_span > 0.0 { min_span } else { (lo.abs().max(hi.abs()) * 1e-6).max(1e-15) };
    if hi - lo < min_span {
        let c = (lo + hi) / 2.0;
        lo = c - min_span / 2.0;
        hi = c + min_span / 2.0;
    }
    let raw = (hi - lo) / MAX_DIVISIONS as f64;
    let mut decade = 10f64.powf(raw.log10().floor());
    loop {
        for m in [1.0, 2.0, 5.0] {
            let step = m * decade;
            if step < raw * (1.0 - 1e-9) {
                continue;
            }
            // an end that is a multiple of the step, give or take the arithmetic, is that multiple
            let base = (lo / step + 1e-9).floor();
            let n = ((hi / step - 1e-9).ceil() - base).max(1.0);
            if n <= MAX_DIVISIONS as f64 {
                return Axis { lo: base * step, step, n: n as u32 };
            }
        }
        decade *= 10.0;
    }
}

/// The axis the chart shows, held steady over time.
#[derive(Clone, Debug, Default)]
pub struct AxisHold {
    axis: Option<Axis>,
    /// since when the data has fitted a much smaller axis
    small_since: Option<f64>,
}

impl AxisHold {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The axis as it is.
    pub fn current(&self) -> Option<Axis> {
        self.axis
    }

    /// The axis for data spanning `lo..hi` at time `t`; `None` for no data keeps the axis.
    pub fn update(&mut self, data: Option<(f64, f64)>, min_span: f64, t: f64) -> Option<Axis> {
        self.fit(data, min_span, t, SHRINK_AFTER)
    }

    /// [`Self::update`] for data that stays as it is - a chart looked back at, standing still: nothing new comes into
    /// it to wait for, so an axis much wider than the data shrinks at once.
    pub fn settle(&mut self, data: Option<(f64, f64)>, min_span: f64, t: f64) -> Option<Axis> {
        self.fit(data, min_span, t, 0.0)
    }

    /// The axis for data spanning `lo..hi`, shrunk once the data has fitted a much smaller one for `after` seconds.
    fn fit(&mut self, data: Option<(f64, f64)>, min_span: f64, t: f64, after: f64) -> Option<Axis> {
        let Some((lo, hi)) = data else { return self.axis };
        let used = (hi - lo).max(min_span);
        let rebuild = match self.axis {
            Some(a) if a.contains(lo, hi) => {
                if used < SHRINK_BELOW * a.span() {
                    let since = *self.small_since.get_or_insert(t);
                    t - since >= after
                } else {
                    self.small_since = None;
                    false
                }
            }
            _ => true,
        };
        if rebuild {
            let pad = (hi - lo) * HEADROOM;
            self.axis = Some(nice_axis(lo - pad, hi + pad, min_span));
            self.small_since = None;
        }
        self.axis
    }
}

/// The steps of the time grid, in seconds.
const TIME_STEPS: [f64; 19] = [
    1.0, 2.0, 5.0, 10.0, 15.0, 20.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1200.0, 1800.0, 3600.0, 7200.0, 10800.0,
    21600.0, 43200.0,
];

/// The time grid's step for a chart `span` seconds wide: the smallest with at most seven lines.
pub fn time_step(span: f64) -> f64 {
    TIME_STEPS.iter().copied().find(|s| span / s <= 7.0).unwrap_or(TIME_STEPS[TIME_STEPS.len() - 1])
}

/// The label of a time `ago` seconds before now on a scale that reaches `furthest` seconds back. A scale's labels
/// share one unit: seconds up to three minutes (`-50 s`, `-60 s`), then minutes (`-5 min`, and `-1:30` between whole
/// ones), and hours past three of them (`-2 h`, `-1:30 h`). Now itself is `0 s`.
pub fn time_label(ago: f64, furthest: f64) -> String {
    let s = ago.round() as u64;
    if s == 0 {
        "0 s".into()
    } else if furthest < 180.5 {
        format!("-{s} s")
    } else if furthest < 180.5 * 60.0 {
        if s.is_multiple_of(60) {
            format!("-{} min", s / 60)
        } else {
            format!("-{}:{:02}", s / 60, s % 60)
        }
    } else if s.is_multiple_of(3600) {
        format!("-{} h", s / 3600)
    } else {
        format!("-{}:{:02} h", s / 3600, (s % 3600) / 60)
    }
}

/// The SI prefix the axis's labels are written in: that of its largest magnitude.
pub fn axis_prefix(axis: &Axis) -> (f64, &'static str) {
    let a = axis.lo.abs().max(axis.hi().abs());
    const STEPS: [(f64, &str); 7] =
        [(1e6, "M"), (1e3, "k"), (1.0, ""), (1e-3, "m"), (1e-6, "\u{b5}"), (1e-9, "n"), (1e-12, "p")];
    for (factor, prefix) in STEPS {
        if a >= factor {
            return (factor, prefix);
        }
    }
    (1e-12, "p")
}

/// The values on show when two fingers magnified the fitted axis `a` `zoom` times (low, high): its span over the
/// magnification - no narrower than `min_span` (a count of the last digit) and no wider than the axis itself, which,
/// held from readings with a finer count, may be narrower than a count now - about `centre`, the average of the
/// readings on show: the trace stays in the middle of the chart wherever the fitted scale has its middle (headroom,
/// round divisions, the limits kept in view, wider readings it still holds).
pub fn magnified(a: &Axis, centre: f64, zoom: f64, min_span: f64) -> (f64, f64) {
    let half = (a.span() / zoom.max(1.0)).max(min_span).min(a.span()) / 2.0;
    (centre - half, centre + half)
}

/// The round values inside `lo..hi` for a magnified axis's lines and labels: the multiples of the smallest 1-2-5 step
/// that gives no more than five, and that step.
pub fn ticks(lo: f64, hi: f64) -> (f64, Vec<f64>) {
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    let span = (hi - lo).max(f64::MIN_POSITIVE);
    let mut decade = 10f64.powf((span / 50.0).log10().floor());
    loop {
        for m in [1.0, 2.0, 5.0] {
            let step = m * decade;
            let (first, last) = ((lo / step - 1e-9).ceil(), (hi / step + 1e-9).floor());
            if last - first < 5.0 {
                let ticks = (first as i64..=last as i64).map(|k| k as f64 * step).collect();
                return (step, ticks);
            }
        }
        decade *= 10.0;
    }
}

/// The prefix a trend's labels, marks and cursor are written in: the read-out's (`readout`: its factor, prefix and
/// integer places) while the largest value on the axis fits its integer places, the axis's own ([`axis_prefix`])
/// otherwise - a chart that still holds volts read on a millivolt range now reads in volts, not in thousands of
/// millivolts.
pub fn trend_prefix(axis: &Axis, readout: Option<(f64, &'static str, usize)>) -> (f64, &'static str) {
    let a = axis.lo.abs().max(axis.hi().abs());
    match readout {
        Some((factor, prefix, int)) if a / factor < 10f64.powi(int as i32) => (factor, prefix),
        _ => axis_prefix(axis),
    }
}

/// The decimals a value of `v` (base units) takes in `factor` to show its first digit.
fn decimals_of(v: f64, factor: f64) -> f64 {
    (-((v / factor).log10() + 1e-9).floor()).max(0.0)
}

/// The decimals the trend's marks - the highest, the average, the lowest and the standard deviation - are all written
/// with in `factor`: a place finer than the read-out's count (`count`, base units; the average of many readings
/// resolves finer than one), but no more than three places past the axis labels' own (its `step`'s): a chart spanning
/// volts does not write microvolts.
pub fn mark_decimals(count: Option<f64>, step: f64, factor: f64) -> usize {
    let by_axis = decimals_of(step, factor) + 3.0;
    let d = count.filter(|c| *c > 0.0).map_or(by_axis, |c| (decimals_of(c, factor) + 1.0).min(by_axis));
    d.clamp(0.0, 7.0) as usize
}

/// A mark's value in `factor` with `dec` decimals; what rounds to zero is `0`, not `-0`.
pub fn mark_text(v: f64, factor: f64, dec: usize) -> String {
    if !v.is_finite() {
        return "---".into();
    }
    let x = v / factor;
    let x = if x.abs() < 0.5 * 10f64.powi(-(dec as i32)) { 0.0 } else { x };
    format!("{x:.dec$}")
}

/// The axis's division values as text, bottom first, in `factor` (from [`axis_prefix`]) with as many decimals as the
/// step needs.
pub fn axis_labels(axis: &Axis, factor: f64) -> Vec<String> {
    let step = axis.step / factor;
    let dec = (-(step.log10() + 1e-9).floor()).clamp(0.0, 6.0) as usize;
    (0..=axis.n)
        .map(|i| {
            let v = axis.value(i) / factor;
            // no "-0.0" at zero
            let v = if v.abs() < step * 1e-6 { 0.0 } else { v };
            format!("{v:.dec$}")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The trend's prefix follows the read-out's while the axis's values fit it, and the axis otherwise.
    #[test]
    fn the_trend_reads_in_the_read_out_s_prefix_while_its_values_fit() {
        // 100 mV at Medium: mV with three integer places
        let mv = Some((1e-3, "m", 3));
        let small = Axis { lo: -0.005, step: 0.001, n: 5 };
        assert_eq!(trend_prefix(&small, mv), (1e-3, "m"));
        // volts read earlier on another range still on show: 4500 mV does not fit three places
        let volts = Axis { lo: 0.0, step: 1.0, n: 5 };
        assert_eq!(trend_prefix(&volts, mv), (1.0, ""));
        // millivolts on a volt range read as the read-out writes them
        assert_eq!(trend_prefix(&small, Some((1.0, "", 2))), (1.0, ""));
        assert_eq!(trend_prefix(&volts, None), (1.0, ""));
    }

    /// The marks share their decimals: the read-out's count and a place more, no more than three past the labels'.
    #[test]
    fn the_marks_share_one_set_of_decimals() {
        // a steady 2.5 V on 10 V at 4.5 digits (a count of 1 mV), the axis the narrowest
        let d = mark_decimals(Some(1e-3), 0.0002, 1.0);
        assert_eq!(d, 4);
        assert_eq!([2.500_04, 2.5, 2.499_96].map(|v| mark_text(v, 1.0, d)), ["2.5000", "2.5000", "2.5000"]);
        // millivolts of noise on 1 V at 5.5 digits (a count of 10 uV)
        let d = mark_decimals(Some(1e-5), 0.0002, 1.0);
        assert_eq!(
            [-0.0035, -0.003_815_2, -0.004_24].map(|v| mark_text(v, 1.0, d)),
            ["-0.003500", "-0.003815", "-0.004240"]
        );
        // volts on show while the read-out is on 100 mV (a count of 10 uV): a thousandth of the 1 V step
        let d = mark_decimals(Some(1e-5), 1.0, 1.0);
        assert_eq!(d, 3);
        assert_eq!(
            [4.521_01, 1.670_254, 1.437_072, -0.000_01].map(|v| mark_text(v, 1.0, d)),
            ["4.521", "1.670", "1.437", "0.000"]
        );
        // no reading yet: by the axis alone, three places past its labels' (20 mV steps: whole millivolts)
        assert_eq!(mark_decimals(None, 0.02, 1e-3), 3);
        assert_eq!(mark_text(f64::NAN, 1.0, 3), "---");
    }

    #[test]
    fn a_magnified_axis_gets_two_to_five_round_ticks_inside() {
        let (step, t) = ticks(0.0123, 0.0178);
        assert_eq!(step, 0.001);
        assert_eq!(t.len(), 5);
        assert!(t.iter().all(|v| (0.0123..=0.0178).contains(v)), "{t:?}");
        for (lo, hi) in [(-3.3, 12.0), (0.99991, 1.00004), (1e-9, 7.3e-9), (100.0, 100.5), (-0.2, 0.2)] {
            let (step, t) = ticks(lo, hi);
            assert!((2..=5).contains(&t.len()), "{lo}..{hi}: {t:?}");
            assert!(t.iter().all(|v| *v >= lo - step * 1e-6 && *v <= hi + step * 1e-6), "{lo}..{hi}: {t:?}");
            let m = step / 10f64.powf(step.log10().floor());
            assert!([1.0, 2.0, 5.0].iter().any(|k| (m - k).abs() < 1e-9), "a 1-2-5 step: {step}");
        }
    }

    #[test]
    fn nice_axis_is_round_and_covers_the_data() {
        // 2 mV steps from 50 mV: five of them reach 58.7 mV, four reach 57.7; 1 mV steps would take more than six
        let a = nice_axis(0.0512, 0.0587, 0.0);
        assert_eq!(a, Axis { lo: 0.05, step: 0.002, n: 5 });
        let a = nice_axis(0.0512, 0.0577, 0.0);
        assert_eq!(a, Axis { lo: 0.05, step: 0.002, n: 4 });
        assert!(a.contains(0.0512, 0.0577));
        // a swing of 20 to 100 mV with its headroom: 20 mV steps from 0 to 120, not 50 mV steps to 200
        let a = nice_axis(0.016, 0.104, 0.0);
        assert_eq!((a.lo, a.step, a.n), (0.0, 0.02, 6));
        // an end on a step is that step, not one beyond it
        let a = nice_axis(0.0, 0.1, 0.0);
        assert_eq!((a.lo, a.step, a.n), (0.0, 0.02, 5));
        let a = nice_axis(-3.3, 12.0, 0.0);
        assert_eq!((a.lo, a.step), (-5.0, 5.0));
        // a flat trace gets the minimum span, centred
        let a = nice_axis(1.0, 1.0, 0.001);
        assert!(a.contains(0.9995, 1.0005) && a.span() < 0.01, "{a:?}");
        // farads: tiny values, the minimum span from the read-out's resolution
        let a = nice_axis(4.7e-9, 4.7e-9, 1e-12);
        assert!(a.contains(4.7e-9, 4.7e-9) && a.span() < 1e-10, "{a:?}");
    }

    #[test]
    fn nice_axis_steps_are_1_2_5() {
        for (lo, hi) in [(0.0, 0.73), (100.0, 101.1), (-0.0002, 0.0009), (3.0e5, 9.9e5)] {
            let a = nice_axis(lo, hi, 0.0);
            let m = a.step / 10f64.powf(a.step.log10().floor());
            assert!([1.0, 2.0, 5.0].iter().any(|x| (m - x).abs() < 1e-9), "{lo}..{hi}: step {}", a.step);
            assert!(a.contains(lo, hi), "{lo}..{hi}: {a:?}");
            assert!((3..=MAX_DIVISIONS).contains(&a.n), "{lo}..{hi}: {} divisions", a.n);
            assert!((a.lo / a.step - (a.lo / a.step).round()).abs() < 1e-6, "starts on a multiple of the step");
        }
    }

    #[test]
    fn the_axis_grows_at_once_and_shrinks_after_3_s() {
        let mut h = AxisHold::default();
        let a = h.update(Some((1.0, 1.1)), 0.0, 0.0).unwrap();
        // noise inside the axis changes nothing
        assert_eq!(h.update(Some((1.02, 1.08)), 0.0, 0.5), Some(a));
        // a value outside grows it at once
        let b = h.update(Some((1.0, 1.5)), 0.0, 1.0).unwrap();
        assert!(b.contains(1.0, 1.5) && b != a);
        // the data shrinks back: the axis holds for 3 s, then shrinks
        assert_eq!(h.update(Some((1.0, 1.01)), 0.0, 2.0), Some(b));
        assert_eq!(h.update(Some((1.0, 1.01)), 0.0, 4.9), Some(b));
        let c = h.update(Some((1.0, 1.01)), 0.0, 5.0).unwrap();
        assert!(c.span() < b.span() && c.contains(1.0, 1.01));
        // no data keeps it
        assert_eq!(h.update(None, 0.0, 9.0), Some(c));
    }

    #[test]
    fn a_still_chart_fits_its_axis_at_once() {
        let mut h = AxisHold::default();
        let wide = h.update(Some((1.0, 1.5)), 0.0, 0.0).unwrap();
        // dragged on to quieter readings: held while the finger moves
        assert_eq!(h.update(Some((1.0, 1.01)), 0.0, 0.1), Some(wide));
        // standing still: what it shows, at once
        let fit = h.settle(Some((1.0, 1.01)), 0.0, 0.2).unwrap();
        assert!(fit.span() < wide.span() && fit.contains(1.0, 1.01));
        // and readings that use most of it keep it
        assert_eq!(h.settle(Some((1.0, 1.008)), 0.0, 0.3), Some(fit));
    }

    #[test]
    fn a_magnified_axis_is_its_span_over_the_zoom_about_the_readings() {
        let a = Axis { lo: -0.5, step: 0.5, n: 4 };
        assert_eq!(magnified(&a, 0.5, 1.0, 0.01), (-0.5, 1.5), "not magnified: all of it");
        assert_eq!(magnified(&a, 0.5, 4.0, 0.01), (0.25, 0.75), "a quarter, about the readings' average");
        assert_eq!(magnified(&a, 1.2, 4.0, 0.01), (0.95, 1.45), "wherever that is on the axis");
        assert_eq!(magnified(&a, 0.5, 1000.0, 0.1), (0.45, 0.55), "no narrower than a count");
        // an axis held from readings with a finer count than now: as wide as it, never wider
        assert_eq!(magnified(&a, 0.5, 3.0, 10_000.0), (-0.5, 1.5));
    }

    #[test]
    fn time_steps_give_at_most_seven_lines() {
        assert_eq!(time_step(10.0), 2.0);
        assert_eq!(time_step(60.0), 10.0);
        assert_eq!(time_step(300.0), 60.0);
        assert_eq!(time_step(3600.0), 600.0);
        assert_eq!(time_step(14400.0), 3600.0);
    }

    #[test]
    fn a_scale_labels_its_times_in_one_unit() {
        // a minute across: seconds, the left edge too
        assert_eq!(time_label(10.0, 60.0), "-10 s");
        assert_eq!(time_label(60.0, 60.0), "-60 s");
        assert_eq!(time_label(0.2, 60.0), "0 s");
        // ten minutes: minutes, and a time between two of them as a clock writes it
        assert_eq!(time_label(300.0, 600.0), "-5 min");
        assert_eq!(time_label(90.0, 600.0), "-1:30");
        assert_eq!(time_label(3600.0, 3600.0), "-60 min");
        // four hours: hours
        assert_eq!(time_label(7200.0, 14400.0), "-2 h");
        assert_eq!(time_label(5400.0, 14400.0), "-1:30 h");
    }

    #[test]
    fn labels_take_the_axis_prefix_and_the_step_decimals() {
        let a = Axis { lo: 0.05, step: 0.002, n: 4 };
        let (f, p) = axis_prefix(&a);
        assert_eq!((f, p), (1e-3, "m"));
        assert_eq!(axis_labels(&a, f), ["50", "52", "54", "56", "58"]);
        let a = Axis { lo: -1.0, step: 0.5, n: 4 };
        assert_eq!(axis_labels(&a, 1.0), ["-1.0", "-0.5", "0.0", "0.5", "1.0"]);
    }
}
