// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The main read-out's trend: the span its chart shows, and where in the history it looks. The readings and their
//! statistics are the core's - its reading memory and its statistics since the last clear (`opendm858_dmm::core`).
//!
//! The chart follows now (Live) until a finger looks back: a tap pauses it where it is and sets a cursor, a second tap
//! a second one (the statistics then cover the readings between the two), a drag pans through the history, a new span
//! zooms about the cursor, and Live returns to now. Times are nanoseconds on the core's clock.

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
    /// Where two fingers put it ([`Trend::manual`]): a view, never offered in the list nor kept in the settings.
    Manual,
}

impl TrendScale {
    pub const ALL: [TrendScale; 3] = [TrendScale::Auto, TrendScale::Range, TrendScale::Hold];

    pub fn name(self) -> &'static str {
        match self {
            TrendScale::Auto => "Auto",
            TrendScale::Range => "Range",
            TrendScale::Hold => "Hold",
            TrendScale::Manual => "Manual",
        }
    }

    /// The word scripts and the settings file use.
    pub fn word(self) -> &'static str {
        match self {
            TrendScale::Auto => "auto",
            TrendScale::Range => "range",
            TrendScale::Hold => "hold",
            TrendScale::Manual => "manual",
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

/// Two taps this close in time and place are a double tap: the view resets (`Trend::reset`).
pub const DOUBLE_TAP_NS: u64 = 400_000_000;
pub const DOUBLE_TAP_PX: i32 = 20;

/// The trend of the main read-out: the span its chart shows, where it looks, and its cursors.
#[derive(Clone, Copy, Debug)]
pub struct Trend {
    pub span: TrendSpan,
    pub scale: TrendScale,
    pub view: TrendView,
    /// up to two cursors, as times; the second only with the first
    pub cursors: [Option<u64>; 2],
    /// the value axis two fingers set (low, high), in the values as shown (REL subtracted), for [`TrendScale::Manual`]
    pub manual: (f64, f64),
    /// what the manual axis was set on (the memory shown, its generation, the REL offset's bits): it ends with them
    pub manual_for: (u64, u64, u64),
    /// the readings the chart looks at (the memory shown and its generation): what the fingers made of it - a look
    /// back, the cursors, a span, an axis - ends with them ([`Trend::reset`])
    pub readings: (u64, u64),
    /// the span and the scale before the gestures, which a double tap brings back and the settings keep
    pub before_span: Option<TrendSpan>,
    pub before_scale: Option<TrendScale>,
    /// the last tap (the core's time, x), for a double tap
    pub last_tap: Option<(u64, i32)>,
}

impl Default for Trend {
    fn default() -> Self {
        Self {
            span: TrendSpan::M1,
            scale: TrendScale::Auto,
            view: TrendView::Live,
            cursors: [None; 2],
            manual: (0.0, 0.0),
            manual_for: (0, 0, 0),
            readings: (0, 0),
            before_span: None,
            before_scale: None,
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
    /// no further than the first reading there is, nor past now.
    pub fn pan(&mut self, dx: i32, at: &ChartAt) {
        self.pause(at);
        let dt = self.dt_ns(at);
        let right = self.right_ns(at.now_ns) as f64 - dx as f64 * dt;
        let span = at.width as f64 * dt;
        let earliest = at.first_ns.map_or(at.now_ns as f64, |f| f as f64 + span);
        let right = right.max(earliest.min(at.now_ns as f64)).min(at.now_ns as f64);
        self.view = TrendView::Paused { right_ns: right.max(0.0) as u64 };
    }

    /// Back to now: the chart follows the readings again, without cursors.
    pub fn live(&mut self) {
        self.view = TrendView::Live;
        self.cursors = [None; 2];
        self.last_tap = None;
    }

    /// A pinch across: `steps` spans shorter (the fingers apart) or longer, within 10 s..All. Live stays live; paused,
    /// the time under column `x` stays under it. The span before the gestures is kept for a reset.
    pub fn step_span(&mut self, steps: i32, x: i32, at: &ChartAt) {
        let i = TrendSpan::ALL.iter().position(|s| *s == self.span).unwrap_or(2) as i32;
        let span = TrendSpan::ALL[(i - steps).clamp(0, TrendSpan::ALL.len() as i32 - 1) as usize];
        if span == self.span {
            return;
        }
        self.before_span.get_or_insert(self.span);
        let TrendView::Paused { .. } = self.view else {
            self.span = span;
            return;
        };
        let x = x.clamp(0, at.width as i32 - 1);
        let t = self.time_at(x, at) as f64;
        self.span = span;
        let dt = self.dt_ns(at);
        let right = t + (at.width as i32 - 1 - x) as f64 * dt;
        let earliest = at.first_ns.map_or(at.now_ns as f64, |f| f as f64 + at.width as f64 * dt);
        let right = right.max(earliest.min(at.now_ns as f64)).min(at.now_ns as f64);
        self.view = TrendView::Paused { right_ns: right.max(0.0) as u64 };
    }

    /// The value axis where two fingers put it, on the readings of `key` (see [`Trend::manual_for`]). The scale before
    /// is kept for a reset.
    pub fn set_manual(&mut self, lo: f64, hi: f64, key: (u64, u64, u64)) {
        if self.scale != TrendScale::Manual {
            self.before_scale.get_or_insert(self.scale);
        }
        self.scale = TrendScale::Manual;
        self.manual = (lo.min(hi), lo.max(hi));
        self.manual_for = key;
    }

    /// Out of the manual axis: back to the scale before it (Auto without one).
    pub fn leave_manual(&mut self) {
        if self.scale == TrendScale::Manual {
            self.scale = self.before_scale.take().unwrap_or(TrendScale::Auto);
        }
    }

    /// A double tap, and readings that started over: live, no cursors, and the span and scale as they were before the
    /// gestures.
    pub fn reset(&mut self) {
        self.live();
        if let Some(span) = self.before_span.take() {
            self.span = span;
        }
        self.leave_manual();
        self.before_scale = None;
    }

    /// A scale picked from the list: it stays, and is what a reset keeps.
    pub fn set_scale(&mut self, scale: TrendScale) {
        self.scale = scale;
        self.before_scale = None;
    }

    /// The span the settings keep: the one before the gestures.
    pub fn kept_span(&self) -> TrendSpan {
        self.before_span.unwrap_or(self.span)
    }

    /// The scale the settings keep: never the manual axis.
    pub fn kept_scale(&self) -> TrendScale {
        match self.scale {
            TrendScale::Manual => self.before_scale.unwrap_or(TrendScale::Auto),
            s => s,
        }
    }

    /// A new span. Paused with a cursor, the cursor keeps its place on the chart: the span zooms about it.
    pub fn set_span(&mut self, span: TrendSpan, now_ns: u64) {
        let (Some(c), TrendView::Paused { right_ns }, Some(old), Some(new)) =
            (self.cursors[0], self.view, self.span.seconds(), span.seconds())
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
        match self.span.seconds() {
            Some(s) => s / n,
            None => nice_up((now - first.unwrap_or(now)).max(10.0) / n),
        }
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
        t.pan(-1000, &a);
        assert_eq!(t.right_ns(a.now_ns), 1000 * S, "not past now");
        t.pan(1_000_000, &a);
        assert_eq!(t.right_ns(a.now_ns), 60 * S, "the first reading at the left edge, no further");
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
    fn a_pinch_steps_the_span_within_its_ends_and_live_stays_live() {
        let mut t = Trend::default();
        let a = at(1000);
        t.step_span(1, 300, &a);
        assert_eq!((t.span, t.view), (TrendSpan::S30, TrendView::Live));
        t.step_span(5, 300, &a);
        assert_eq!(t.span, TrendSpan::S10, "no shorter than 10 s");
        t.step_span(-20, 300, &a);
        assert_eq!(t.span, TrendSpan::All, "no longer than All");
        assert_eq!(t.before_span, Some(TrendSpan::M1), "the span before the gestures");
        assert_eq!(t.kept_span(), TrendSpan::M1, "which is what the settings keep");
    }

    #[test]
    fn a_paused_pinch_keeps_the_time_under_the_fingers() {
        let mut t = Trend::default();
        let a = at(3000);
        t.pan(1000, &a);
        let before = t.time_at(150, &a);
        t.step_span(1, 150, &a);
        assert_eq!(t.span, TrendSpan::S30);
        let after = t.time_at(150, &a);
        let column = 30e9 / 600.0;
        assert!((after as f64 - before as f64).abs() <= column, "{before} -> {after}");
    }

    #[test]
    fn the_manual_axis_comes_and_goes_and_is_never_kept() {
        let mut t = Trend { scale: TrendScale::Range, ..Trend::default() };
        t.set_manual(2.0, -1.0, (7, 0, 0));
        assert_eq!((t.scale, t.manual, t.manual_for), (TrendScale::Manual, (-1.0, 2.0), (7, 0, 0)));
        assert_eq!(t.kept_scale(), TrendScale::Range);
        t.set_manual(0.0, 1.0, (7, 0, 0));
        assert_eq!(t.before_scale, Some(TrendScale::Range), "the scale before the first gesture");
        t.leave_manual();
        assert_eq!(t.scale, TrendScale::Range);
        // a scale picked from the list stays
        t.set_manual(0.0, 1.0, (7, 0, 0));
        t.set_scale(TrendScale::Hold);
        assert_eq!((t.scale, t.before_scale), (TrendScale::Hold, None));
        assert_eq!(TrendScale::parse("manual"), None, "the settings never bring it back");
        assert!(!TrendScale::ALL.contains(&TrendScale::Manual), "nor the list");
    }

    #[test]
    fn a_double_tap_resets_the_view_and_two_taps_apart_set_two_cursors() {
        let mut t = Trend::default();
        let a = at(1000);
        t.step_span(2, 300, &a);
        t.set_manual(0.0, 1.0, (1, 0, 0));
        t.tap(400, &a);
        assert!(t.is_paused() && t.cursors[0].is_some());
        // the second tap, at the same moment and 10 px off: everything as before the gestures
        t.tap(410, &a);
        assert_eq!((t.view, t.cursors, t.span, t.scale), (TrendView::Live, [None; 2], TrendSpan::M1, TrendScale::Auto));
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
