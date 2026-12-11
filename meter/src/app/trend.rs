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

/// The trend of the main read-out: the span its chart shows, where it looks, and its cursors.
#[derive(Clone, Copy, Debug)]
pub struct Trend {
    pub span: TrendSpan,
    pub scale: TrendScale,
    pub view: TrendView,
    /// up to two cursors, as times; the second only with the first
    pub cursors: [Option<u64>; 2],
    /// the chart shows the histogram of the readings since the last clear instead of the time
    pub hist: bool,
}

impl Default for Trend {
    fn default() -> Self {
        Self { span: TrendSpan::M1, scale: TrendScale::Auto, view: TrendView::Live, cursors: [None; 2], hist: false }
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
    /// with two already a first anew.
    pub fn tap(&mut self, x: i32, at: &ChartAt) {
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
