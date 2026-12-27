// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The main read-out's trend: the span its chart shows, and where in the history it looks. The readings and their
//! statistics are the core's - its reading memory and its statistics since the last clear (`opendm858_dmm::core`).
//!
//! The chart follows now (Live) until a finger looks back: a tap pauses it where it is and sets a cursor, a second tap
//! a second one (the statistics then cover the readings between the two), a drag pans through the history, a new span
//! zooms about the cursor, and Live returns to now. Two fingers zoom the span smoothly, to any span between the
//! presets ([`Trend::zoom`]), and magnify the values over their fitted scale ([`Trend::zoom_values`]): the value axis
//! is fitted to the readings always, and is never panned. Times are nanoseconds on the core's clock.

/// The time the chart spans; its columns are the span over its width. `All` spans the whole history, in columns of a
/// 1-2-5 width that grows as the history does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrendSpan {
    S10,
    S30,
    M1,
    M5,
    M10,
    M30,
    H1,
    H4,
    All,
}

impl TrendSpan {
    pub const ALL: [TrendSpan; 9] = [
        TrendSpan::S10,
        TrendSpan::S30,
        TrendSpan::M1,
        TrendSpan::M5,
        TrendSpan::M10,
        TrendSpan::M30,
        TrendSpan::H1,
        TrendSpan::H4,
        TrendSpan::All,
    ];

    /// The span in seconds; `None` for `All`.
    pub fn seconds(self) -> Option<f64> {
        match self {
            TrendSpan::S10 => Some(10.0),
            TrendSpan::S30 => Some(30.0),
            TrendSpan::M1 => Some(60.0),
            TrendSpan::M5 => Some(300.0),
            TrendSpan::M10 => Some(600.0),
            TrendSpan::M30 => Some(1800.0),
            TrendSpan::H1 => Some(3600.0),
            TrendSpan::H4 => Some(14400.0),
            TrendSpan::All => None,
        }
    }

    /// The chip's and the list's text.
    pub fn label(self) -> &'static str {
        match self {
            TrendSpan::S10 => "10 s",
            TrendSpan::S30 => "30 s",
            TrendSpan::M1 => "1 min",
            TrendSpan::M5 => "5 min",
            TrendSpan::M10 => "10 min",
            TrendSpan::M30 => "30 min",
            TrendSpan::H1 => "1 h",
            TrendSpan::H4 => "4 h",
            TrendSpan::All => "All",
        }
    }

    /// The word in the settings file.
    pub fn word(self) -> &'static str {
        match self {
            TrendSpan::S10 => "10s",
            TrendSpan::S30 => "30s",
            TrendSpan::M1 => "1min",
            TrendSpan::M5 => "5min",
            TrendSpan::M10 => "10min",
            TrendSpan::M30 => "30min",
            TrendSpan::H1 => "1h",
            TrendSpan::H4 => "4h",
            TrendSpan::All => "all",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.word() == word.trim())
    }
}

/// How the chart's value axis is set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrendScale {
    /// Round the readings on show - and the limits, while they are on - holding still until they need another.
    #[default]
    Auto,
    /// The range's full scale: what the range can read (both signs for DC).
    Range,
    /// Held as it is.
    Hold,
}

impl TrendScale {
    pub const ALL: [TrendScale; 3] = [TrendScale::Auto, TrendScale::Range, TrendScale::Hold];

    pub fn name(self) -> &'static str {
        match self {
            TrendScale::Auto => "Auto",
            TrendScale::Range => "Range",
            TrendScale::Hold => "Hold",
        }
    }

    /// The word scripts and the settings file use.
    pub fn word(self) -> &'static str {
        match self {
            TrendScale::Auto => "auto",
            TrendScale::Range => "range",
            TrendScale::Hold => "hold",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.word().eq_ignore_ascii_case(word))
    }
}

/// Where the chart looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrendView {
    /// Its right edge is now.
    #[default]
    Live,
    /// Its right edge stays at this time.
    Paused { right_ns: u64 },
}

/// The shortest span two fingers zoom to, in seconds: the shortest preset.
pub const MIN_SPAN: f64 = 10.0;
/// The spans two fingers leave lie on a grid of this many steps an octave, 2.2 % apart: a finger's jitter of a pixel
/// moves nothing, and a span within half a step of a preset is that preset.
pub const ZOOM_STEPS: f64 = 32.0;

/// The most two fingers magnify the values over their fitted scale (the screen stops them sooner: at a tenth of a
/// count across the chart).
pub const MAX_ZOOM_Y: f64 = 1e6;

/// Two taps this close in time and place are a double tap: the view resets (`Trend::reset`).
pub const DOUBLE_TAP_NS: u64 = 400_000_000;
pub const DOUBLE_TAP_PX: i32 = 20;

/// The trend of the main read-out: the span its chart shows, where it looks, and its cursors.
#[derive(Clone, Copy, Debug)]
pub struct Trend {
    pub span: TrendSpan,
    /// the span two fingers left between the presets, in seconds: it stands for `span` while it is there
    /// ([`Trend::seconds`])
    pub free: Option<f64>,
    pub scale: TrendScale,
    pub view: TrendView,
    /// up to two cursors, as times; the second only with the first
    pub cursors: [Option<u64>; 2],
    /// the values magnified by two fingers over their fitted scale, about its middle: 1 is the scale as fitted, and
    /// it is never less
    pub zoom_y: f64,
    /// the readings the chart looks at (the memory shown and its generation): what the fingers made of it - a look
    /// back, the cursors, a span, a magnification - ends with them ([`Trend::reset`])
    pub readings: (u64, u64),
    /// the span before the gestures, which a double tap brings back and the settings keep
    pub before_span: Option<TrendSpan>,
    /// the last tap (the core's time, x), for a double tap
    pub last_tap: Option<(u64, i32)>,
}

impl Default for Trend {
    fn default() -> Self {
        Self {
            span: TrendSpan::M1,
            free: None,
            scale: TrendScale::Auto,
            view: TrendView::Live,
            cursors: [None; 2],
            zoom_y: 1.0,
            readings: (0, 0),
            before_span: None,
            last_tap: None,
        }
    }
}

/// The geometry of a chart at a moment: what the touches on it mean.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChartAt {
    /// the core's clock now, and the time of the first reading there is
    pub now_ns: u64,
    pub first_ns: Option<u64>,
    /// the chart's width in columns
    pub width: usize,
}

impl Trend {
    /// The time at the chart's right edge.
    pub fn right_ns(&self, now_ns: u64) -> u64 {
        match self.view {
            TrendView::Live => now_ns,
            TrendView::Paused { right_ns } => right_ns.min(now_ns),
        }
    }

    pub fn is_paused(&self) -> bool {
        matches!(self.view, TrendView::Paused { .. })
    }

    /// The span in seconds: the one two fingers left, else the preset's (`None` for `All`).
    pub fn seconds(&self) -> Option<f64> {
        self.free.or(self.span.seconds())
    }

    /// The span's text: the preset's, or that of the span two fingers left (`37 s`, `2.7 min`, `1.4 h`).
    pub fn span_label(&self) -> String {
        match self.free {
            Some(s) => span_text(s),
            None => self.span.label().into(),
        }
    }

    /// The time the chart spans on `at`, in seconds (`All`: the whole history, as its columns hold it).
    pub fn shown_seconds(&self, at: &ChartAt) -> f64 {
        self.dt_ns(at) * at.width as f64 * 1e-9
    }

    /// A column's width in nanoseconds on `at`.
    fn dt_ns(&self, at: &ChartAt) -> f64 {
        let s = |t: u64| t as f64 * 1e-9;
        self.column_seconds(at.width, s(at.now_ns), at.first_ns.map(s)) * 1e9
    }

    /// The time of the middle of the column `x` pixels from the chart's left (the right edge's time at most: the
    /// rightmost column reaches past now).
    pub fn time_at(&self, x: i32, at: &ChartAt) -> u64 {
        let dt = self.dt_ns(at);
        let right_ns = self.right_ns(at.now_ns);
        let right = (right_ns as f64 / dt).floor();
        let slot = right - at.width as f64 + 1.0 + x.clamp(0, at.width as i32 - 1) as f64;
        (((slot + 0.5) * dt).max(0.0) as u64).min(right_ns)
    }

    fn pause(&mut self, at: &ChartAt) {
        if self.view == TrendView::Live {
            self.view = TrendView::Paused { right_ns: at.now_ns };
        }
    }

    /// A tap `x` pixels from the left: the chart stops where it is; a cursor goes there - the first, the second, or
    /// with two already a first anew. A second tap within [`DOUBLE_TAP_NS`] and [`DOUBLE_TAP_PX`] of the last resets
    /// the view instead (and so undoes the first one's stop and cursor).
    pub fn tap(&mut self, x: i32, at: &ChartAt) {
        if let Some((t, x0)) = self.last_tap {
            if at.now_ns.saturating_sub(t) <= DOUBLE_TAP_NS && (x - x0).abs() <= DOUBLE_TAP_PX {
                self.reset();
                return;
            }
        }
        self.last_tap = Some((at.now_ns, x));
        self.pause(at);
        let t = self.time_at(x, at);
        self.cursors = match self.cursors {
            [Some(a), None] => [Some(a), Some(t)],
            _ => [Some(t), None],
        };
    }

    /// A drag `dx` pixels to the right: the history moves with the finger, so the chart looks further back. It goes
    /// no further than the first reading there is; dragged back to now, the chart is live again.
    pub fn pan(&mut self, dx: i32, at: &ChartAt) {
        self.pause(at);
        let right = self.right_ns(at.now_ns) as f64 - dx as f64 * self.dt_ns(at);
        self.look_at(right, at);
    }

    /// The chart looking back to `right` (its right edge's time): asked for now or later - a drag or a zoom toward the
    /// future - it is live again, on its span and its magnification, without cursors, as LIVE leaves it (a double tap
    /// goes back to those from before the gestures as well). Else no further back than the first reading there is at
    /// its left edge, and no later than now (where a history shorter than the span keeps it, cursors and all).
    fn look_at(&mut self, right: f64, at: &ChartAt) {
        let now = at.now_ns as f64;
        if right >= now {
            self.live();
            return;
        }
        let earliest = at.first_ns.map_or(now, |f| f as f64 + at.width as f64 * self.dt_ns(at));
        self.view = TrendView::Paused { right_ns: right.max(earliest.min(now)).max(0.0) as u64 };
    }

    /// Back to now: the chart follows the readings again, without cursors.
    pub fn live(&mut self) {
        self.view = TrendView::Live;
        self.cursors = [None; 2];
        self.last_tap = None;
    }

    /// A pinch across: the span becomes `seconds`, [`MIN_SPAN`] at least, on the grid of [`ZOOM_STEPS`]. Asked for
    /// the whole history or more from a view that showed less of it, it is `All`, and stays there while the fingers
    /// ask for that much; a view that shows more than the history (a long span over few readings) zooms to spans of
    /// its own, up to the longest preset. Live stays live; paused, the time under column `x` stays under it. The span
    /// before the gestures is kept for a reset.
    pub fn zoom(&mut self, seconds: f64, x: i32, at: &ChartAt) {
        let all = Trend { span: TrendSpan::All, free: None, ..*self }.shown_seconds(at);
        let on_all = self.span == TrendSpan::All && self.free.is_none();
        let s = seconds.max(MIN_SPAN);
        let (span, free) = if s >= all && (on_all || self.shown_seconds(at) < all) {
            (TrendSpan::All, None)
        } else {
            let longest = TrendSpan::ALL.iter().filter_map(|p| p.seconds()).fold(MIN_SPAN, f64::max);
            let q = (s.min(all.max(longest)).log2() * ZOOM_STEPS).round() / ZOOM_STEPS;
            let near = |p: TrendSpan| p.seconds().is_some_and(|p| (p.log2() - q).abs() <= 0.5 / ZOOM_STEPS);
            match TrendSpan::ALL.into_iter().find(|&p| near(p)) {
                Some(p) => (p, None),
                None => (self.span, Some(q.exp2())),
            }
        };
        if (span, free) == (self.span, self.free) {
            return;
        }
        self.before_span.get_or_insert(self.span);
        let TrendView::Paused { .. } = self.view else {
            (self.span, self.free) = (span, free);
            return;
        };
        let x = x.clamp(0, at.width as i32 - 1);
        let t = self.time_at(x, at) as f64;
        (self.span, self.free) = (span, free);
        let right = t + (at.width as i32 - 1 - x) as f64 * self.dt_ns(at);
        self.look_at(right, at);
    }

    /// Two fingers up and down: the values magnified `zoom` times over their fitted scale - from 1, the scale as
    /// fitted, to [`MAX_ZOOM_Y`]. The axis stays fitted to the readings, about its middle: there is nothing to pan.
    pub fn zoom_values(&mut self, zoom: f64) {
        if zoom.is_finite() {
            self.zoom_y = zoom.clamp(1.0, MAX_ZOOM_Y);
        }
    }

    /// A double tap, and readings that started over: live, no cursors, and the span and scale as they were before the
    /// gestures.
    pub fn reset(&mut self) {
        self.live();
        if let Some(span) = self.before_span.take() {
            self.span = span;
        }
        self.free = None;
        self.zoom_y = 1.0;
    }

    /// A scale picked from the list, shown whole: it stays, and is what a reset keeps.
    pub fn set_scale(&mut self, scale: TrendScale) {
        self.scale = scale;
        self.zoom_y = 1.0;
    }

    /// The span the settings keep: the one before the gestures.
    pub fn kept_span(&self) -> TrendSpan {
        self.before_span.unwrap_or(self.span)
    }

    /// A new span. Paused with a cursor, the cursor keeps its place on the chart: the span zooms about it.
    pub fn set_span(&mut self, span: TrendSpan, now_ns: u64) {
        let old = self.seconds();
        self.free = None;
        let (Some(c), TrendView::Paused { right_ns }, Some(old), Some(new)) =
            (self.cursors[0], self.view, old, span.seconds())
        else {
            self.span = span;
            return;
        };
        let right = right_ns.min(now_ns) as f64;
        let to_right = (right - c as f64).max(0.0) * new / old;
        self.span = span;
        self.view = TrendView::Paused { right_ns: ((c as f64 + to_right) as u64).min(now_ns) };
    }

    /// The window the two cursors set, earlier first.
    pub fn window(&self) -> Option<(u64, u64)> {
        match self.cursors {
            [Some(a), Some(b)] => Some((a.min(b), a.max(b))),
            _ => None,
        }
    }

    /// The width of a column in seconds, for a chart `n` columns wide at `now` (seconds on the core's clock) over
    /// readings since `first`: the span over `n`; for `All` the smallest 1-2-5 width whose `n` columns hold the whole
    /// history (at least 10 s of it).
    pub fn column_seconds(&self, n: usize, now: f64, first: Option<f64>) -> f64 {
        let n = n.max(1) as f64;
        match self.seconds() {
            Some(s) => s / n,
            None => nice_up((now - first.unwrap_or(now)).max(10.0) / n),
        }
    }
}

/// A span of seconds as a label: seconds under three minutes, minutes under an hour, then hours - whole, or to a
/// tenth under ten.
fn span_text(s: f64) -> String {
    let tenth = |v: f64| {
        let r = (v * 10.0).round() / 10.0;
        if r >= 10.0 || r.fract() == 0.0 {
            format!("{}", v.round())
        } else {
            format!("{r:.1}")
        }
    };
    if s.round() < 180.0 {
        format!("{} s", s.round())
    } else if s < 3600.0 {
        format!("{} min", tenth(s / 60.0))
    } else {
        format!("{} h", tenth(s / 3600.0))
    }
}

/// The smallest 1-2-5 x 10^k at least `x`.
fn nice_up(x: f64) -> f64 {
    let decade = 10f64.powf(x.log10().floor());
    for m in [1.0, 2.0, 5.0] {
        if m * decade >= x * (1.0 - 1e-9) {
            return m * decade;
        }
    }
    10.0 * decade
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000_000;

    fn at(now_s: u64) -> ChartAt {
        ChartAt { now_ns: now_s * S, first_ns: Some(0), width: 600 }
    }

    #[test]
    fn a_tap_pauses_and_sets_cursors() {
        let mut t = Trend::default();
        // one minute over 600 columns: 0.1 s a column; the rightmost column is now's
        let a = at(1000);
        t.tap(599, &a);
        assert!(t.is_paused());
        let c = t.cursors[0].unwrap();
        assert!(c <= 1000 * S && c > 1000 * S - S / 10, "the right edge's column: {c}");
        t.tap(0, &at(1005));
        let (lo, hi) = t.window().unwrap();
        assert!((hi - lo) as f64 / 1e9 > 59.8, "a second cursor a minute earlier: {lo} {hi}");
        assert_eq!(t.right_ns(1005 * S), 1000 * S, "paused: the chart stays");
        t.tap(300, &a);
        assert_eq!(t.cursors[1], None, "a third tap starts afresh");
        t.live();
        assert!(!t.is_paused() && t.cursors == [None, None]);
    }

    #[test]
    fn a_drag_looks_back_and_stops_at_the_history() {
        let mut t = Trend::default();
        let a = at(1000);
        t.pan(300, &a);
        assert_eq!(t.right_ns(a.now_ns), 970 * S, "300 columns of 0.1 s back");
        t.pan(1_000_000, &a);
        assert_eq!(t.right_ns(a.now_ns), 60 * S, "the first reading at the left edge, no further");
        // dragged back to now and on: live again
        t.pan(-1_000_000, &a);
        assert!(!t.is_paused());
        assert_eq!(t.right_ns(a.now_ns), 1000 * S);
    }

    #[test]
    fn a_drag_back_to_now_goes_live_on_the_span_and_the_magnification() {
        let mut t = Trend::default();
        let a = at(1000);
        t.zoom(37.0, 300, &a);
        t.zoom_values(3.0);
        t.pan(300, &a);
        t.tap(100, &a);
        assert!(t.is_paused() && t.cursors[0].is_some());
        // a little toward now: still looking back
        t.pan(-100, &a);
        assert!(t.is_paused());
        // and on past now: live, the span and the values as they were, no cursors (a double tap's other part, the
        // span and the values from before the gestures, is not this one's)
        t.pan(-400, &a);
        assert_eq!((t.view, t.cursors, t.span_label().as_str(), t.zoom_y), (TrendView::Live, [None; 2], "37 s", 3.0));
        // a drag toward now on a live chart leaves it live
        t.pan(-50, &a);
        assert!(!t.is_paused());
        // over a history shorter than the span a drag back stays at now, stopped, with its cursors: it asked for no
        // later time
        let mut t = Trend::default();
        let short = ChartAt { now_ns: 1000 * S, first_ns: Some(990 * S), width: 600 };
        t.tap(300, &short);
        t.pan(200, &short);
        assert!(t.is_paused() && t.cursors[0].is_some() && t.right_ns(short.now_ns) == short.now_ns);
    }

    #[test]
    fn a_new_span_zooms_about_the_cursor() {
        let mut t = Trend::default();
        let a = at(1000);
        t.tap(300, &a);
        let c = t.cursors[0].unwrap();
        let before = (t.right_ns(a.now_ns) - c) as f64 / 60e9;
        t.set_span(TrendSpan::S10, a.now_ns);
        let after = (t.right_ns(a.now_ns) - c) as f64 / 10e9;
        assert!((before - after).abs() < 1e-6, "the cursor keeps its place: {before} {after}");
        let px = t.time_at(300, &a) as f64 - c as f64;
        assert!(px.abs() <= 10e9 / 600.0 / 2.0 + 1e3, "and under the same pixel: {px} ns off");
    }

    #[test]
    fn a_pinch_zooms_the_span_smoothly_within_its_ends_and_live_stays_live() {
        let mut t = Trend::default();
        let a = at(1000);
        t.zoom(37.0, 300, &a);
        let s = t.seconds().unwrap();
        assert!((s / 37.0 - 1.0).abs() < 0.012 && t.free.is_some(), "on the grid by 37 s: {s}");
        assert_eq!((t.span_label().as_str(), t.view), ("37 s", TrendView::Live));
        assert!((t.column_seconds(600, 1000.0, Some(0.0)) * 600.0 - s).abs() < 1e-9, "the columns are its");
        t.zoom(30.3, 300, &a);
        assert_eq!((t.span, t.free), (TrendSpan::S30, None), "within half a step of a preset: the preset");
        t.zoom(2.0, 300, &a);
        assert_eq!((t.span, t.free), (TrendSpan::S10, None), "no shorter than 10 s");
        t.zoom(5000.0, 300, &a);
        assert_eq!((t.span, t.free), (TrendSpan::All, None), "the whole history (1000 s, in columns of 2 s): All");
        t.zoom(1e6, 300, &a);
        assert_eq!((t.span, t.free), (TrendSpan::All, None), "and no further");
        t.zoom(600.0, 300, &a);
        assert_eq!(t.span_label(), "10 min", "back in from it");
        assert_eq!(t.before_span, Some(TrendSpan::M1), "the span before the gestures");
        assert_eq!(t.kept_span(), TrendSpan::M1, "which is what the settings keep");
        // a preset from the list ends the span of the fingers
        t.zoom(100.0, 300, &a);
        t.set_span(TrendSpan::M5, a.now_ns);
        assert_eq!((t.span, t.free, t.span_label().as_str()), (TrendSpan::M5, None, "5 min"));
    }

    #[test]
    fn over_few_readings_a_pinch_zooms_to_spans_of_its_own() {
        // 5 s of readings under the minute on show: closer in is 36 s, not All; further out stops at 4 h
        let mut t = Trend::default();
        let a = ChartAt { now_ns: 1000 * S, first_ns: Some(995 * S), width: 600 };
        t.zoom(36.0, 300, &a);
        assert!(t.free.is_some_and(|s| (s / 36.0 - 1.0).abs() < 0.012), "{t:?}");
        t.zoom(1e6, 300, &a);
        assert_eq!((t.span, t.free), (TrendSpan::H4, None));
    }

    #[test]
    fn a_span_between_the_presets_reads_in_the_unit_of_its_size() {
        for (s, text) in [
            (37.24, "37 s"),
            (162.0, "162 s"),
            (195.0, "3.3 min"),
            (2700.0, "45 min"),
            (5040.0, "1.4 h"),
            (43_200.0, "12 h"),
        ] {
            assert_eq!(span_text(s), text);
        }
    }

    #[test]
    fn a_paused_pinch_keeps_the_time_under_the_fingers() {
        let mut t = Trend::default();
        let a = at(3000);
        t.pan(1000, &a);
        let before = [t.time_at(150, &a), t.time_at(450, &a)];
        t.zoom(37.0, 150, &a);
        let after = [t.time_at(150, &a), t.time_at(450, &a)];
        let column = t.seconds().unwrap() * 1e9 / 600.0;
        assert!((after[0] as f64 - before[0] as f64).abs() <= column, "{before:?} -> {after:?}");
        // and the rest of the chart closes in on it, by the ratio of the spans
        let ratio = (after[1] - after[0]) as f64 / (before[1] - before[0]) as f64;
        assert!((ratio - t.seconds().unwrap() / 60.0).abs() < 0.01, "{ratio}");
    }

    #[test]
    fn two_fingers_magnify_the_values_over_their_scale_which_stays_as_it_is() {
        let mut t = Trend { scale: TrendScale::Range, ..Trend::default() };
        t.zoom_values(2.5);
        assert_eq!((t.scale, t.zoom_y), (TrendScale::Range, 2.5), "the scale is still the range's");
        t.zoom_values(0.3);
        assert_eq!(t.zoom_y, 1.0, "no further out than the scale as fitted");
        t.zoom_values(f64::NAN);
        assert_eq!(t.zoom_y, 1.0);
        t.zoom_values(1e12);
        assert_eq!(t.zoom_y, MAX_ZOOM_Y);
        // a scale picked from the list is shown whole
        t.set_scale(TrendScale::Hold);
        assert_eq!((t.scale, t.zoom_y), (TrendScale::Hold, 1.0));
    }

    #[test]
    fn a_double_tap_resets_the_view_and_two_taps_apart_set_two_cursors() {
        let mut t = Trend::default();
        let a = at(1000);
        t.zoom(12.0, 300, &a);
        t.zoom_values(3.0);
        t.tap(400, &a);
        assert!(t.is_paused() && t.cursors[0].is_some());
        // the second tap, at the same moment and 10 px off: everything as before the gestures
        t.tap(410, &a);
        assert_eq!(
            (t.view, t.cursors, t.span, t.free, t.zoom_y),
            (TrendView::Live, [None; 2], TrendSpan::M1, None, 1.0)
        );
        // 300 px apart: two cursors
        t.tap(500, &a);
        t.tap(200, &a);
        assert!(t.cursors[0].is_some() && t.cursors[1].is_some());
        // at one spot but half a second apart: two cursors as well
        t.live();
        t.tap(500, &a);
        t.tap(500, &at(1001));
        assert!(t.cursors[1].is_some(), "{t:?}");
    }

    #[test]
    fn the_spans_read_back_from_their_words() {
        for s in TrendSpan::ALL {
            assert_eq!(TrendSpan::parse(s.word()), Some(s));
        }
        assert_eq!(TrendSpan::parse("20ms"), None);
    }

    #[test]
    fn all_grows_its_columns_in_1_2_5_steps() {
        let t = Trend { span: TrendSpan::All, ..Trend::default() };
        // nothing yet: at least 10 s over the width
        assert_eq!(t.column_seconds(500, 0.0, None), 0.02);
        assert_eq!(t.column_seconds(500, 100.0, Some(0.0)), 0.2);
        assert_eq!(t.column_seconds(500, 101.0, Some(0.0)), 0.5);
        assert_eq!(t.column_seconds(500, 3600.0, Some(0.0)), 10.0);
    }
}
