// SPDX-License-Identifier: GPL-2.0-or-later

//! The chart under the reading: a long history of the samples the trend takes (200 000, hours at the usual
//! intervals), the window of it on show - live at the newest sample, or scrolled back and zoomed - and the other
//! view of the same window, the histogram.

use std::time::{Duration, Instant};

use super::App;

/// The samples kept: some 11 hours at the 200 ms of the Fast rate.
pub const HISTORY_CAP: usize = 200_000;
/// The narrowest window a zoom goes to, in samples.
const MIN_SPAN: usize = 16;
/// One zoom step.
const ZOOM_STEP: f64 = 1.5;
/// How long the chart's Clear waits for the confirming tap.
const CLEAR_CONFIRM: Duration = Duration::from_secs(3);
/// The histogram's bin counts, as the bins chip cycles them.
pub const BIN_STEPS: [u32; 5] = [8, 16, 32, 64, 128];

/// What the chart shows of the samples in its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartView {
    Trend,
    Histogram,
}

impl ChartView {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Trend => "trend",
            Self::Histogram => "histogram",
        }
    }
}

/// The chart's state: the view, its window and the histogram's bins.
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub view: ChartView,
    /// The window's width in samples; 0: one sample a pixel column (the trend as it always was).
    pub span: usize,
    /// The window's end (exclusive), an index into the history; `None`: live, at the newest sample.
    pub end: Option<usize>,
    pub bins: u32,
    /// Clear was tapped once: a second tap before then clears.
    pub clear_armed: Option<Instant>,
    /// A pinch (or a wheel zoom) runs: the window at its start (span, start, end of the history then, chart width) and
    /// where between the window's ends its anchor lies (0 left, 1 right).
    pub pinch_from: Option<(usize, usize, usize, usize, f32)>,
}

impl Default for Chart {
    fn default() -> Self {
        Self { view: ChartView::Trend, span: 0, end: None, bins: 32, clear_armed: None, pinch_from: None }
    }
}

/// A histogram of a window: the value range of the bins, their counts, and the statistics.
#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    pub lo: f64,
    pub hi: f64,
    pub counts: Vec<u32>,
    pub mean: f64,
    pub sdev: f64,
    pub n: usize,
}

impl App {
    /// A sample into the history, at `at`.
    pub(crate) fn push_trend(&mut self, v: f32, at: Instant) {
        let t0 = *self.trend_t0.get_or_insert(at);
        self.trend.push(v);
        self.trend_t.push(at.saturating_duration_since(t0).as_secs_f32());
        if self.trend.len() > HISTORY_CAP {
            let drop = self.trend.len() - HISTORY_CAP;
            self.trend.drain(0..drop);
            self.trend_t.drain(0..drop);
            self.trend_base += drop as u64;
            // a window scrolled back keeps its samples in view
            if let Some(e) = self.chart.end.as_mut() {
                *e = e.saturating_sub(drop).max(1);
            }
        }
    }

    /// The history, the window and the statistics start again.
    pub(super) fn clear_trend(&mut self) {
        self.trend.clear();
        self.trend_t.clear();
        self.trend_t0 = None;
        self.trend_base = 0;
        self.chart.end = None;
        self.chart.span = 0;
        self.chart.clear_armed = None;
    }

    /// The window on show for a chart `points` pixel columns wide: (start, end) into the history.
    pub fn chart_window(&self, points: usize) -> (usize, usize) {
        let len = self.trend.len();
        let span = if self.chart.span == 0 { points.max(1) } else { self.chart.span };
        let end = self.chart.end.unwrap_or(len).min(len);
        (end.saturating_sub(span), end)
    }

    /// The window follows the newest sample.
    pub fn chart_live(&self) -> bool {
        self.chart.end.is_none()
    }

    /// Zoom by `steps` (in > 0, out < 0) about the window's right end (live stays live), for a chart `points` wide.
    pub(super) fn chart_zoom(&mut self, steps: i32, points: usize) {
        let len = self.trend.len();
        let cur = if self.chart.span == 0 { points.max(1) } else { self.chart.span } as f64;
        let span = (cur / ZOOM_STEP.powi(steps)).round() as usize;
        let span = span.clamp(MIN_SPAN, len.max(points).max(MIN_SPAN));
        // back to one sample a column: the classic trend
        self.chart.span = if span == points { 0 } else { span };
        if steps < 0 {
            if let Some(e) = self.chart.end {
                // zoomed out past the newest sample: live again
                if e + span / 2 >= len {
                    self.chart.end = None;
                }
            }
        }
    }

    /// A pinch starts with its anchor at `frac` of the window's width (0 left, 1 right) on a chart `points` wide.
    pub(super) fn chart_pinch_start(&mut self, frac: f32, points: usize) {
        let (start, end) = self.chart_window(points);
        let span = (end - start).max(1).max(if self.chart.span == 0 { points } else { self.chart.span });
        self.chart.pinch_from = Some((span, start, self.trend.len(), points, frac.clamp(0.0, 1.0)));
    }

    /// The pinch at `scale` (the fingers' distance against the start; 2: zoomed in twice): the sample under the
    /// anchor stays where it is; a window that reaches the newest sample is live.
    pub(super) fn chart_pinch(&mut self, scale: f32) {
        let Some((span0, start0, len0, points, frac)) = self.chart.pinch_from else { return };
        let len = self.trend.len();
        let span = ((span0 as f32 / scale.max(0.01)).round() as usize).clamp(MIN_SPAN, len.max(points).max(MIN_SPAN));
        let anchor = start0 as f32 + frac * span0 as f32;
        let start = (anchor - frac * span as f32).round().max(0.0) as usize;
        let end = start + span;
        self.chart.span = if span == points { 0 } else { span };
        // live while the window takes in the newest sample (of the history as the pinch began: it grows meanwhile)
        self.chart.end = if end >= len0.min(len) { None } else { Some(end) };
    }

    /// Scroll the window by `dx` pixel columns of a chart `points` wide: a drag to the right goes back in time.
    pub(super) fn chart_pan(&mut self, dx: i32, points: usize) {
        let len = self.trend.len();
        let (start, end) = self.chart_window(points);
        let span = (end - start).max(1);
        let per_col = span as f64 / points.max(1) as f64;
        let shift = (dx as f64 * per_col.max(1.0)).round() as i64;
        let new_end = (end as i64 - shift).clamp(span.min(len) as i64, len as i64) as usize;
        if self.chart.span == 0 {
            self.chart.span = span.max(MIN_SPAN);
        }
        self.chart.end = (new_end < len).then_some(new_end);
    }

    /// The window back to the newest samples; the zoom stays as it is.
    pub(super) fn chart_go_live(&mut self) {
        self.chart.end = None;
    }

    /// The Clear of the chart: the first tap arms it, a second one within 3 s clears.
    pub(super) fn chart_clear_tap(&mut self) {
        let now = self.clock.now();
        if self.chart.clear_armed.is_some_and(|t| now < t) {
            self.clear_trend();
            self.toast = "history cleared".into();
        } else {
            self.chart.clear_armed = Some(now + CLEAR_CONFIRM);
            self.toast = "tap Clear again to clear the history".into();
        }
    }

    /// Clear asks for its confirming tap now.
    pub fn chart_clear_armed(&self) -> bool {
        self.chart.clear_armed.is_some_and(|t| self.clock.now() < t)
    }

    /// The histogram of the window `(start, end)` in `bins` bins; `None` without a finite sample.
    pub fn histogram(&self, (start, end): (usize, usize), bins: u32) -> Option<Histogram> {
        let vals = self.trend.get(start..end)?.iter().filter(|v| v.is_finite()).map(|&v| v as f64);
        let (mut lo, mut hi, mut n, mut sum, mut sq) = (f64::INFINITY, f64::NEG_INFINITY, 0usize, 0.0, 0.0);
        for v in vals.clone() {
            lo = lo.min(v);
            hi = hi.max(v);
            n += 1;
            sum += v;
            sq += v * v;
        }
        if n == 0 {
            return None;
        }
        let mean = sum / n as f64;
        let sdev = if n > 1 { ((sq - sum * mean) / (n - 1) as f64).max(0.0).sqrt() } else { 0.0 };
        if hi - lo < 1e-12 {
            let m = (lo.abs() * 0.01).max(1e-9);
            lo -= m;
            hi += m;
        }
        let bins = bins.max(1);
        let mut counts = vec![0u32; bins as usize];
        for v in vals {
            let i = (((v - lo) / (hi - lo)) * bins as f64).floor() as i64;
            counts[i.clamp(0, bins as i64 - 1) as usize] += 1;
        }
        Some(Histogram { lo, hi, counts, mean, sdev, n })
    }

    /// The time the window `(start, end)` spans, in seconds.
    pub fn window_seconds(&self, (start, end): (usize, usize)) -> f64 {
        if end <= start + 1 {
            return 0.0;
        }
        (self.trend_t[end - 1] - self.trend_t[start]) as f64
    }

    /// How far the window's end lies behind the newest sample, in seconds (0 when live).
    pub fn window_age(&self, (_, end): (usize, usize)) -> f64 {
        match (self.trend_t.last(), end.checked_sub(1).and_then(|i| self.trend_t.get(i))) {
            (Some(&last), Some(&at)) if !self.chart_live() => (last - at) as f64,
            _ => 0.0,
        }
    }
}

/// A duration for the chart: `850 ms`, `12.5 s`, `4:05 min`, `2:10 h`.
/// A round scale for a trace from `min` to `max`: 4, 5 or 6 grid steps of 1, 2 or 5 times a power of ten, the ends
/// multiples of the step, the trace in the middle a little clear of both - of the three the one the trace fills
/// most (four on a tie). Returns (low, high, step, steps).
pub fn nice_scale(min: f64, max: f64) -> (f64, f64, f64, u32) {
    let mut best = scale_of(min, max, 4);
    for n in [5, 6] {
        let s = scale_of(min, max, n);
        if s.1 - s.0 < (best.1 - best.0) * (1.0 - 1e-9) {
            best = s;
        }
    }
    best
}

/// [`nice_scale`] with `n` steps.
fn scale_of(min: f64, max: f64, n: u32) -> (f64, f64, f64, u32) {
    let nf = n as f64;
    let (mut min, mut max) = (min.min(max), min.max(max));
    if max - min < 1e-15 {
        // a flat trace: a sliver around the value
        let m = (min.abs() * 0.05).max(1e-6) / 2.0;
        min -= m;
        max += m;
    }
    let pad = (max - min) * 0.04;
    let (a, b) = (min - pad, max + pad);
    let mut step = nice_step((b - a) / nf);
    loop {
        let lo = (a / step).floor() * step;
        let hi = lo + nf * step;
        if hi >= b || step > 1e30 {
            // centred: move down by whole steps while the room above is the larger
            let k = (((hi - b) - (a - lo)) / (2.0 * step)).floor().max(0.0);
            let lo = lo - k * step;
            // the ends as multiples of the step, without the float's dust
            let lo = (lo / step).round() * step;
            return (lo, lo + nf * step, step, n);
        }
        step = next_step(step);
    }
}

/// The 1-2-5 value at or above `raw`.
fn nice_step(raw: f64) -> f64 {
    let raw = raw.max(1e-15);
    let e = raw.log10().floor();
    let p = 10f64.powf(e);
    let f = raw / p;
    let m = if f <= 1.0 + 1e-9 { 1.0 } else if f <= 2.0 + 1e-9 { 2.0 } else if f <= 5.0 + 1e-9 { 5.0 } else { 10.0 };
    m * p
}

/// The next 1-2-5 value above `step`.
fn next_step(step: f64) -> f64 {
    nice_step(step * 1.5)
}

/// A scale the user set, `lo` to `hi`: 4, 5 or 6 steps when one of them is a round 1-2-5 step, else 4 equal ones.
/// Returns (low, high, step, steps) as [`nice_scale`] does.
pub fn manual_scale(lo: f64, hi: f64) -> (f64, f64, f64, u32) {
    let span = hi - lo;
    for n in [4u32, 5, 6] {
        let step = span / n as f64;
        let nice = nice_step(step);
        if ((nice - step) / step).abs() < 1e-9 {
            return (lo, hi, step, n);
        }
    }
    (lo, hi, span / 4.0, 4)
}

pub fn fmt_duration(s: f64) -> String {
    if !s.is_finite() || s <= 0.0 {
        return "0 s".into();
    }
    if s < 1.0 {
        format!("{:.0} ms", s * 1000.0)
    } else if s < 60.0 {
        format!("{s:.1} s")
    } else if s < 3600.0 {
        let m = (s / 60.0).floor();
        format!("{}:{:02.0} min", m, (s - m * 60.0).floor())
    } else {
        let h = (s / 3600.0).floor();
        format!("{}:{:02.0} h", h, ((s - h * 3600.0) / 60.0).floor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;

    fn filled(n: usize) -> App {
        let mut app = App::new();
        let t0 = Instant::now();
        for i in 0..n {
            app.push_trend(i as f32, t0 + Duration::from_millis(100 * i as u64));
        }
        app
    }

    #[test]
    fn the_window_is_live_one_sample_a_column_until_zoomed_or_scrolled() {
        let app = filled(1000);
        assert_eq!(app.chart_window(600), (400, 1000));
        assert!(app.chart_live());
        let short = filled(100);
        assert_eq!(short.chart_window(600), (0, 100));
    }

    #[test]
    fn zoom_out_shows_more_and_a_drag_goes_back_in_time() {
        let mut app = filled(10_000);
        app.chart_zoom(-2, 600);
        assert_eq!(app.chart_window(600), (10_000 - 1350, 10_000), "two steps out: 600 x 1.5^2");
        assert!(app.chart_live());
        // a drag 100 columns to the right: 100 x 1350/600 samples back
        app.chart_pan(100, 600);
        assert_eq!(app.chart_window(600), (10_000 - 1350 - 225, 10_000 - 225));
        assert!(!app.chart_live());
        assert!((app.window_age(app.chart_window(600)) - 22.5).abs() < 0.01);
        // and back to the newest: live again
        app.chart_pan(-1000, 600);
        assert!(app.chart_live());
        // zoom in to the narrowest, then all the way out: the whole history
        app.chart_zoom(20, 600);
        assert_eq!(app.chart.span, MIN_SPAN);
        app.chart_zoom(-40, 600);
        assert_eq!(app.chart_window(600), (0, 10_000));
        app.chart_zoom(2, 600);
        app.chart_pan(200, 600);
        let (s, e) = app.chart_window(600);
        app.chart_go_live();
        assert_eq!(app.chart_window(600), (10_000 - (e - s), 10_000), "live keeps the zoom");
    }

    #[test]
    fn a_pinch_keeps_the_sample_between_the_fingers_in_place() {
        let mut app = filled(10_000);
        app.chart_zoom(-3, 600); // 2025 samples, live: 7975..10000
        assert_eq!(app.chart_window(600), (7975, 10_000));
        // fingers in the middle, spread twice as far: half the samples around the same middle one
        app.chart_pinch_start(0.5, 600);
        app.chart_pinch(2.0);
        let (s, e) = app.chart_window(600);
        assert_eq!(e - s, 1013);
        assert_eq!((s + e) / 2, (7975 + 10_000) / 2, "the middle stays");
        assert!(!app.chart_live());
        // closed again past the start: wider than before, back to the newest: live
        app.chart_pinch(0.5);
        assert!(app.chart_live());
        assert_eq!(app.chart_window(600).1 - app.chart_window(600).0, 4050);
    }

    #[test]
    fn the_history_keeps_its_cap_and_a_scrolled_window_its_samples() {
        let mut app = filled(HISTORY_CAP);
        app.chart_pan(300, 600);
        let (_, end) = app.chart_window(600);
        let t = Instant::now() + Duration::from_secs(100_000);
        app.push_trend(1.0, t);
        assert_eq!(app.trend.len(), HISTORY_CAP);
        assert_eq!(app.chart_window(600).1, end - 1, "the window moves with its samples");
    }

    #[test]
    fn the_histogram_counts_the_window_and_gives_mean_and_sdev() {
        let app = filled(100);
        let h = app.histogram((0, 100), 10).unwrap();
        assert_eq!(h.counts, vec![10; 10]);
        assert_eq!(h.n, 100);
        assert!((h.mean - 49.5).abs() < 1e-9);
        assert!((h.sdev - 29.011).abs() < 1e-3);
        assert!(app.histogram((0, 0), 10).is_none());
    }

    #[test]
    fn clear_needs_a_second_tap() {
        let mut app = filled(50);
        app.chart_clear_tap();
        assert_eq!(app.trend.len(), 50);
        assert!(app.chart_clear_armed());
        app.chart_clear_tap();
        assert!(app.trend.is_empty() && app.trend_t.is_empty());
        assert!(!app.chart_clear_armed());
    }

    #[test]
    fn durations_read_as_on_the_chart() {
        assert_eq!(fmt_duration(0.85), "850 ms");
        assert_eq!(fmt_duration(12.5), "12.5 s");
        assert_eq!(fmt_duration(245.0), "4:05 min");
        assert_eq!(fmt_duration(7800.0), "2:10 h");
    }
}
