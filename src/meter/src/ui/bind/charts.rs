// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The section's charts: the trend, the histogram, the 2ND reading's trace; their axes, scale labels and marks.

use super::reading::{cells, shown};
use super::section::Writer;
use super::{sync_rows, Binding, TrendChart};
use crate::app::{App, TrendScale};
use crate::ui::plot::{Arrow, ColPx, HistPlot, Label, Mark, Picture, Plot};
use crate::ui::scale;
use crate::ui::{AxisLabel, BarLabel, MainWindow, Meter as UiMeter, Theme as UiTheme};
use opendm858_dmm::{Calculation, Function, Range, Rate};
use opendm858_render::Rect;
use slint::{Color, ComponentHandle, SharedString};

/// The time lines of a chart `n` columns wide, a column `dt` seconds, whose right edge is `behind` seconds before now:
/// at fixed distances from the right edge, so the readings scroll under them. Each with its column and how long before
/// now it is; one that falls on the left edge is kept there.
pub(super) fn time_lines(n: usize, dt: f64, behind: f64) -> Vec<(u32, f64)> {
    let step = scale::time_step(dt * n as f64);
    (1..)
        .map(|i| (i, (n - 1) as f64 - (i as f64 * step / dt).round()))
        .take_while(|&(_, x)| x >= -1.0)
        .map(|(i, x)| (x.max(0.0) as u32, i as f64 * step + behind))
        .collect()
}

/// A scale's label in its parts: the sign, the number and the unit of a text like `-50 s` or `-1:30`.
pub(super) fn hung(text: &str, at: f32) -> BarLabel {
    let (sign, rest) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text),
    };
    let (number, unit) = rest.split_once(' ').unwrap_or((rest, ""));
    BarLabel { sign: sign.into(), number: number.into(), unit: unit.into(), at }
}

/// The labels under a time chart `n` columns of `dt` seconds wide: `t` (now) under its right edge, or how long before
/// now the edge is, and the time of each line before it.
pub(super) fn time_labels(lines: &[(u32, f64)], n: usize, dt: f64, behind: f64) -> Vec<BarLabel> {
    let last = (n - 1).max(1) as f32;
    let furthest = n as f64 * dt + behind;
    let edge = if behind < 0.5 { hung("t", 1.0) } else { hung(&scale::time_label(behind, furthest), 1.0) };
    let lines = lines.iter().map(|&(x, ago)| hung(&scale::time_label(ago, furthest), x as f32 / last));
    std::iter::once(edge).chain(lines).collect()
}

/// The labels of a value axis: one on each line inside the chart (the frame's top line carries the unit).
pub(super) fn value_labels(axis: &scale::Axis, factor: f64, rows: u32) -> Vec<AxisLabel> {
    let texts = scale::axis_labels(axis, factor);
    (1..axis.n)
        .rev()
        .map(|i| AxisLabel {
            text: texts[i as usize].as_str().into(),
            y: ((axis.n - i) as f32 * (rows - 1) as f32 / axis.n as f32).round(),
        })
        .collect()
}

/// The marks' labels, each about its row, pushed clear of one another in their order down the strip (15 px apart, the
/// first a line under the strip's unit, which stands on the top row), and all moved up together when the last would
/// pass the chart's end.
pub(super) fn spread(rows: &[f32], height: f32) -> Vec<f32> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&a, &b| rows[a].total_cmp(&rows[b]));
    let mut at = vec![0.0; rows.len()];
    let mut prev: Option<f32> = None;
    for &k in &order {
        at[k] = prev.map_or(rows[k].max(14.0), |p| rows[k].max(p + 15.0));
        prev = Some(at[k]);
    }
    let over = prev.map_or(0.0, |last| last - height - 4.0);
    if over > 0.0 {
        at.iter_mut().for_each(|y| *y -= over);
    }
    at
}

/// Adds a line of text to the trend's picture: its pen's start across and its baseline, in pixels of the picture. An
/// empty text adds nothing.
pub(super) fn label(labels: &mut Vec<Label>, x: f32, base: f32, text: &str, size: u8, rgb: [u8; 3]) {
    if !text.is_empty() {
        labels.push(Label { x, base, text: text.to_string(), size, rgb });
    }
}

/// The labels of a chart of the section, where the screen's `Chart` has its own (ui/section.slint), in `rgb` at 12
/// px: from the plot's top left `(x, y)` in the picture, `n` columns by `rows`, the unit and the scale's values right
/// of the plot's left less 6 px, each value's baseline 4 px under its row; under the plot, 19 px, the times (or the
/// values), each number centred on its line with its sign before it and its unit 3 px after it.
pub(in crate::ui) fn chart_labels(
    glyphs: &crate::ui::glyphs::Glyphs,
    (x, y): (f32, f32),
    (n, rows): (usize, u32),
    unit: &str,
    ylabels: &[AxisLabel],
    xlabels: &[BarLabel],
    rgb: [u8; 3],
) -> Vec<Label> {
    let mut labels = Vec::new();
    let left = |t: &str| x - 6.0 - glyphs.width(t, 12);
    label(&mut labels, left(unit), y + 4.0, unit, 12, rgb);
    for l in ylabels {
        label(&mut labels, left(&l.text), y + l.y + 4.0, &l.text, 12, rgb);
    }
    let base = y + rows as f32 + 19.0;
    for l in xlabels {
        let num = x + l.at * (n as f32 - 1.0) - glyphs.width(&l.number, 12) / 2.0;
        label(&mut labels, num - glyphs.width(&l.sign, 12), base, &l.sign, 12, rgb);
        label(&mut labels, num, base, &l.number, 12, rgb);
        label(&mut labels, num + glyphs.width(&l.number, 12) + 3.0, base, &l.unit, 12, rgb);
    }
    labels
}

/// A mark in the strip right of the trend: its value on a line about row `at`, pushed clear of its neighbours (the
/// arrow that points at its row is drawn with the plot). `kind`: 0 the highest or the lowest reading, 1 the average,
/// 2 the standard deviation (no arrow: it names the band's edge).
pub(super) struct StripMark {
    kind: i32,
    at: f32,
    text: String,
}

/// The trend: the readings in columns of time over a grid fixed to now (the right edge), on a value axis that holds
/// still (scale.rs), REL drawn as an offset; behind them the average since the last clear as a line and one standard
/// deviation either side of it as a band; the scales' labels, and the marks in the strip at its right. The chart is
/// drawn again only when what it shows changed.
pub(super) fn push_trend(
    ui: &MainWindow,
    app: &App,
    b: &Binding,
    chart: &mut TrendChart,
    mem: &std::sync::Arc<opendm858_dmm::core::memory::Memory>,
    stats: &opendm858_dmm::core::stats::Stats,
    wr: &Writer,
) {
    let g = ui.global::<UiMeter>();
    let theme = ui.global::<UiTheme>();
    let n = ui.get_trend_points().max(2) as usize;
    let rows = ui.get_trend_rows().max(2) as u32;
    let span = mem.span();
    let now_ns = app.meter.now_ns();
    let t = now_ns as f64 * 1e-9;
    let first = mem.get(span.first).map(|r| r.t_ns as f64 * 1e-9);
    let dt = app.trend.column_seconds(n, t, first);
    // live the right edge is now; looking back, where the finger left it
    let right_ns = app.trend.right_ns(now_ns);
    let right = opendm858_dmm::core::columns::slot(right_ns, dt);
    let behind = (now_ns - right_ns) as f64 * 1e-9;

    // the readings on show, as the read-out shows them (REL subtracted)
    let off = app.trend_offset();
    let paused = app.trend.is_paused();
    let held_for = (std::sync::Arc::as_ptr(mem) as u64, span.generation, off.to_bits(), dt.to_bits(), paused);
    if chart.held_for != held_for {
        if chart.held_for.0 != held_for.0 {
            // the other read-out's memory (a swap): its columns are not these
            chart.cols.invalidate();
        }
        chart.hold.clear();
        chart.held_for = held_for;
    }
    chart.cols.update(mem, right, dt, n);
    // the readings the scale goes by: those on show since the last range set by hand (all of them when none is on
    // show). The readings of a range picked too high scatter far wider than those of the one picked after it, and a
    // scale holding both would draw the new ones flat for as long as the old ones stay on show. They stay on the
    // chart, and run off the scale where they are beyond it. A range autorange took follows the signal: its
    // readings belong with those before
    let (since, set_at) = opendm858_dmm::core::columns::since_range_set(&chart.cols.cols);
    let data = since.map(|(lo, hi)| (lo - off, hi - off));
    let set_at = set_at.map(|i| right - n as i64 + 1 + i as i64);
    if set_at != chart.range_set && (data.is_some() || set_at.is_none()) {
        // another range by hand, and a reading on it (until one has a value - an overload has none - the scale stays
        // as it is): the scale of its readings at once, not when the one held has been too wide for a while
        if set_at.is_some() && app.trend.scale == TrendScale::Auto {
            chart.hold.clear();
        }
        chart.range_set = set_at;
    }
    g.set_trend_note(
        if span.is_empty() {
            "No readings yet"
        } else if chart.cols.cols.iter().all(|c| c.n == 0) && chart.cols.cols.iter().any(|c| c.ol) {
            "Overload"
        } else {
            ""
        }
        .into(),
    );
    // the limits while they are on, as the bar graph draws them, and REL's zero, dashed: lines across the chart (in
    // the values as shown)
    let rgb = |c: Color| [c.red(), c.green(), c.blue()];
    let mut marks: Vec<(f64, [u8; 3], bool)> = Vec::new();
    if app.meter.limits().on {
        marks.push((app.meter.limits().lo, rgb(theme.get_limit()), false));
        marks.push((app.meter.limits().hi, rgb(theme.get_limit()), false));
    }
    if app.meter.rel() {
        marks.push((0.0, rgb(theme.get_label()), true));
    }
    let min_span = trend_min_span(app);
    // a chart looked back at, standing still since the finger left it: nothing new comes into it, so its scale fits
    // what it shows at once, not after the wait that keeps the noise of a running chart from re-labelling it
    if chart.view_at != (right, dt.to_bits()) {
        chart.view_at = (right, dt.to_bits());
        chart.moved_at = t;
    }
    let still = paused && t - chart.moved_at >= scale::SETTLE;
    let axis = match app.trend.scale {
        // the readings, and the limits while they are on
        TrendScale::Auto => {
            let lim = app.meter.limits().on.then(|| {
                (app.meter.limits().lo.min(app.meter.limits().hi), app.meter.limits().lo.max(app.meter.limits().hi))
            });
            let both = match (data, lim) {
                (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
                (d, None) => d,
                (None, l) => l,
            };
            if still {
                chart.hold.settle(both, min_span, t)
            } else {
                chart.hold.update(both, min_span, t)
            }
        }
        TrendScale::Hold => chart.hold.current().or_else(|| chart.hold.update(data, min_span, t)),
        TrendScale::Range => match range_extent(app) {
            Some((lo, hi)) => {
                let a = scale::nice_axis(lo - off, hi - off, min_span);
                chart.hold.clear();
                Some(a)
            }
            None => chart.hold.update(data, min_span, t),
        },
    };
    // the scale on show, in the values as shown: low and high - the fitted one, or, magnified by two fingers, its
    // span over the magnification about the average of the readings on show, the middle of the trace (the value axis
    // is fitted to the readings always: nothing pans it)
    let zoom = app.trend.zoom_y;
    let (n_on, sum_on) = chart.cols.cols.iter().fold((0u64, 0.0), |(n, s), c| (n + u64::from(c.n), s + c.sum));
    let magnified = axis.filter(|_| zoom > 1.0).map(|a| {
        let centre = if n_on > 0 { sum_on / n_on as f64 - off } else { (a.lo + a.hi()) / 2.0 };
        scale::magnified(&a, centre, zoom, min_span)
    });
    let extent = magnified.or(axis.map(|a| (a.lo, a.hi())));
    (chart.shown, chart.fitted) = (extent, axis.map(|a| (a.lo, a.hi())));

    // the chart: value to row on the scale, the time lines at fixed distances from the right edge
    let left = right - n as i64 + 1;
    let column = |t_ns: u64| opendm858_dmm::core::columns::slot(t_ns, dt) - left;
    let lines = time_lines(n, dt, behind);
    let last_row = (rows - 1) as f64;
    // a value as shown to its row, 0 at the top; beyond the scale it is the row past the edge
    let place = |v: f64| extent.map(|(lo, hi)| (hi - v) / (hi - lo).max(f64::MIN_POSITIVE) * last_row);
    let row = |v: f64| place(v).map_or(0, |y| y.round().clamp(0.0, last_row) as u32);
    let inside = |v: f64| extent.is_some_and(|(lo, hi)| v >= lo - (hi - lo) * 1e-9 && v <= hi + (hi - lo) * 1e-9);
    let mut plot = Plot {
        w: n as u32,
        h: rows,
        ground: rgb(theme.get_panel()),
        grid: rgb(theme.get_dim()),
        trace: rgb(theme.get_plot()),
        ol: rgb(theme.get_danger()),
        hlines: Vec::new(),
        vlines: lines.iter().map(|&(x, _)| x).collect(),
        cursors: app
            .trend
            .cursors
            .iter()
            .flatten()
            .map(|&c| column(c))
            .filter(|&x| (0..n as i64).contains(&x))
            .map(|x| x as u32)
            .collect(),
        cursor: rgb(theme.get_accent()),
        marks: Vec::new(),
        shade: rgb(theme.get_text()),
        band: None,
        mean: None,
        margin: ui.get_trend_margin().max(0) as u32,
        reach: ui.get_trend_reach().max(0) as u32,
        arrows: Vec::new(),
        cols: vec![ColPx::default(); n],
        join: (TRACE_JOIN_S / dt).ceil().clamp(1.0, n as f64) as u32,
    };
    let mut ylabels = Vec::new();
    let mut unit = String::new();
    // the prefix factor and the step the labels are written by, for the marks and the cursor too
    let mut written: Option<(f64, f64)> = None;
    if extent.is_some() {
        plot.marks = marks
            .iter()
            .filter(|m| inside(m.0))
            .map(|&(v, colour, dashed)| Mark { row: row(v), colour, dashed })
            .collect();
        // beyond the scale by more than half a row, as the arrows have it
        let beyond = |v: f64| {
            place(v).map_or(0, |y| {
                if y < -0.5 {
                    -1
                } else if y > last_row + 0.5 {
                    1
                } else {
                    0
                }
            })
        };
        for (px, c) in plot.cols.iter_mut().zip(&chart.cols.cols) {
            *px = col_px(c, |v| row(v - off), |v| beyond(v - off));
        }
        // the statistics behind the readings: one standard deviation either side of the average, and the average
        if stats.n() > 0 {
            let (mean, sd) = (stats.mean(), stats.sdev());
            if sd.is_finite() && sd > 0.0 && extent.is_some_and(|(lo, hi)| mean + sd >= lo && mean - sd <= hi) {
                plot.band = Some((row(mean + sd), row(mean - sd)));
            }
            plot.mean = inside(mean).then(|| row(mean));
        }
    }
    if let Some((lo, hi)) = magnified {
        // the part magnified: lines and labels at the round values inside it; a label too near the top line gives way
        // to the unit there
        let whole = scale::Axis { lo, step: hi - lo, n: 1 };
        let (factor, prefix, symbol) = label_units(app, &whole);
        let (step, ticks) = scale::ticks(lo, hi);
        plot.hlines = ticks.iter().map(|&v| row(v)).collect();
        let dec = (-((step / factor).log10() + 1e-9).floor()).clamp(0.0, 6.0) as usize;
        for &v in ticks.iter().rev() {
            let x = v / factor;
            let x = if x.abs() < step / factor * 1e-6 { 0.0 } else { x };
            let y = row(v) as f32;
            if y >= 14.0 {
                ylabels.push(AxisLabel { text: format!("{x:.dec$}").into(), y });
            }
        }
        unit = format!("{prefix}{symbol}");
        written = Some((factor, step));
    } else if let Some(a) = axis {
        // a line and a label on each division inside the chart
        plot.hlines = (1..a.n).map(|i| row(a.value(i))).collect();
        let (factor, prefix, symbol) = label_units(app, &a);
        ylabels = value_labels(&a, factor, rows);
        unit = format!("{prefix}{symbol}");
        written = Some((factor, a.step));
    }
    // the marks and the cursor in the labels' prefix, all with one set of decimals (scale::mark_decimals)
    let count = app.places().map(|p| 10f64.powi(-(p.dec as i32)) * p.factor);
    let mark = |v: f64| match written {
        Some((factor, step)) => scale::mark_text(v, factor, scale::mark_decimals(count, step, factor)),
        None => wr.text(v),
    };
    // the marks in the strip: the highest, the average and the lowest reading, each an arrow on the plot's own scale
    // (hollow at the edge when the value lies beyond it) with its value beside it, and the standard deviation level
    // with its band's top. The average's arrow first: where two meet, the highest's or the lowest's shows
    let mut strip: Vec<StripMark> = Vec::new();
    if stats.n() > 0 && extent.is_some() {
        let sd = stats.sdev();
        let (ink, quiet) = (rgb(theme.get_text()), rgb(theme.get_label()));
        let mut add = |kind: i32, v: f64, text: String| {
            let y = place(v).unwrap_or(0.0);
            let row = y.round().clamp(0.0, last_row);
            if kind != 2 {
                let colour = if kind == 1 { quiet } else { ink };
                plot.arrows.push(Arrow { row: row as u32, colour, hollow: !(-0.5..=last_row + 0.5).contains(&y) });
            }
            strip.push(StripMark { kind, at: row as f32, text });
        };
        add(1, stats.mean(), mark(stats.mean()));
        add(0, stats.max(), mark(stats.max()));
        add(0, stats.min(), mark(stats.min()));
        if sd.is_finite() {
            add(2, stats.mean() + sd, mark(sd));
        }
        // each value about its row; equal rows keep the order highest, average, lowest
        let rows_at: Vec<f32> = [1, 0, 2, 3].iter().filter_map(|&i| strip.get(i).map(|m: &StripMark| m.at)).collect();
        for (&i, y) in [1usize, 0, 2, 3].iter().zip(spread(&rows_at, rows as f32)) {
            strip[i].at = y.round();
        }
    }
    // the picture across the band: the plot, and its labels where the screen's items had them (ui/section.slint) -
    // the chart's, and the strip's 14 px right of the plot: the unit over its values, level with the scale's. Text
    // the screen would draw every time a gesture moves them: here a frame of a gesture is the band copied into the
    // frame
    let band = b.under.borrow().band();
    let (gx, gy) = (ui.get_trend_grid_x().round() as i32, ui.get_trend_grid_y().round() as i32);
    let (ox, oy) = ((gx - band.x) as f32, (gy - band.y) as f32);
    let (dim, quiet, ink) = (rgb(theme.get_dim()), rgb(theme.get_label()), rgb(theme.get_text()));
    let glyphs = &b.glyphs;
    let mut labels =
        chart_labels(glyphs, (ox, oy), (n, rows), &unit, &ylabels, &time_labels(&lines, n, dt, behind), dim);
    let sx = ox + n as f32 + 14.0;
    if !strip.is_empty() {
        label(&mut labels, sx, oy + 4.0, &unit, 12, dim);
    }
    for m in &strip {
        if m.kind == 2 {
            label(&mut labels, sx, oy + m.at + 4.0, "\u{3c3}", 12, dim);
            label(&mut labels, sx + glyphs.width("\u{3c3}", 12) + 4.0, oy + m.at + 4.0, &m.text, 12, quiet);
        } else {
            label(&mut labels, sx, oy + m.at + 5.0, &m.text, 14, if m.kind == 1 { quiet } else { ink });
        }
    }
    let plot_at = ((gx - band.x).max(0) as u32, (gy - plot.reach as i32 - band.y).max(0) as u32);
    let picture = Picture { w: band.w as u32, h: band.h as u32, ground: rgb(theme.get_panel()), plot, plot_at, labels };
    b.draw_picture(band, &mut chart.picture, picture);

    // what the cursors read: one, the time and the column's average there; two, how far apart they are
    let cursor = match app.trend.cursors {
        [Some(a), Some(c)] => {
            let apart = a.abs_diff(c) as f64 * 1e-9;
            format!("\u{394} {}", scale::time_label(apart, apart).trim_start_matches('-'))
        }
        [Some(c), None] => {
            let x = column(c);
            let col = usize::try_from(x).ok().and_then(|x| chart.cols.cols.get(x));
            let shown = if written.is_some() { &unit } else { &wr.unit };
            let v = col.and_then(|c| c.mean()).map_or("---".to_string(), |m| format!("{} {shown}", mark(m - off)));
            let ago = now_ns.saturating_sub(c) as f64 * 1e-9;
            format!("{}   {v}", scale::time_label(ago, ago))
        }
        _ => String::new(),
    };
    g.set_trend_cursor(cursor.into());
}

/// The steps of the histogram's share scale, in percent of the readings.
pub(super) const SHARE_STEPS: [f64; 15] =
    [1.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0, 30.0, 40.0, 50.0, 60.0, 80.0, 100.0];

/// The top of the share scale for a tallest bar of `share` percent, from the top before (0: none): the first step
/// that holds the bar; up as soon as the bar passes it, down only once the bar is well under the step below, so the
/// scale never flickers between two steps.
pub(super) fn share_top(before: f64, share: f64) -> f64 {
    let need = SHARE_STEPS.iter().copied().find(|t| *t >= share - 1e-9).unwrap_or(100.0);
    match SHARE_STEPS.iter().position(|t| *t == before) {
        Some(i) if need <= before && !(i > 0 && share < 0.8 * SHARE_STEPS[i - 1]) => before,
        _ => need,
    }
}

/// The most bars the histogram draws across its scale: enough to show a distribution's shape, few enough for each
/// to hold readings while they are still hundreds.
pub(super) const MAX_BARS: usize = 40;

/// The histogram (see `hist.rs`): bars of the readings since the last clear, as fine as a tenth of the read-out's
/// last digit, on a scale in percent of the readings, which settles as they pile up; the value scale under the bars as
/// the read-out writes it; one standard deviation either side of the mean as a band behind the bars, the mean as a
/// line and the limits as the bar graph draws them over them.
pub(super) fn push_hist(
    ui: &MainWindow,
    app: &App,
    b: &Binding,
    chart: &mut TrendChart,
    mem: &std::sync::Arc<opendm858_dmm::core::memory::Memory>,
    stats: &opendm858_dmm::core::stats::Stats,
) {
    let g = ui.global::<UiMeter>();
    let theme = ui.global::<UiTheme>();
    let rgb = |c: Color| [c.red(), c.green(), c.blue()];
    let n = ui.get_trend_points().max(2) as usize;
    let rows = ui.get_trend_rows().max(2) as u32;
    let off = app.trend_offset();
    let places = app.places();
    // what the readings are counted in, in the function's units: a tenth of a count of the read-out's last digit,
    // the place the average and the standard deviation are written in
    let step = places.map_or(trend_min_span(app), |p| 10f64.powi(-(p.dec as i32)) * p.factor) / 10.0;
    chart.hist.update(mem, std::sync::Arc::as_ptr(mem) as u64, off, step);
    let last = (n - 1) as f64;
    let mut plot = HistPlot {
        w: n as u32,
        h: rows,
        grid: rgb(theme.get_dim()),
        bar: rgb(theme.get_plot()),
        mark: rgb(theme.get_text()),
        // the frame's quarters and its middle, whatever the scales
        hlines: vec![(rows - 1) / 2],
        vlines: (1..4).map(|i| (last * f64::from(i) / 4.0).round() as u32).collect(),
        limit: rgb(theme.get_limit()),
        ground: rgb(theme.get_panel()),
        ..Default::default()
    };
    let (mut ylabels, mut xlabels) = (Vec::new(), Vec::new());
    match chart.hist.extent() {
        None => {
            g.set_trend_note(if chart.hist.ol > 0 { "Overload" } else { "No readings yet" }.into());
            g.set_trend_unit(SharedString::new());
            chart.hist_top = 0.0;
        }
        Some((lo, hi)) => {
            g.set_trend_note(SharedString::new());
            g.set_trend_unit("%".into());
            // the readings' extent on a round scale, at least ten steps wide: a count of the read-out
            let a = scale::nice_axis(lo, hi, 10.0 * chart.hist.step());
            let bars = chart.hist.bars(a.lo, a.hi(), MAX_BARS);
            // the tallest bar as a share of the readings sets the scale's top; the top in readings
            let total = chart.hist.n.max(1) as f64;
            let peak = f64::from(bars.counts.iter().copied().max().unwrap_or(0));
            chart.hist_top = share_top(chart.hist_top, peak / total * 100.0);
            let top = chart.hist_top / 100.0 * total;
            let col = |v: f64| ((v - a.lo) / a.span() * last).round().clamp(0.0, last) as u32;
            let row = |c: f64| ((top - c) / top * (rows - 1) as f64).round().clamp(0.0, (rows - 1) as f64) as u32;
            plot.vlines = (1..a.n).map(|i| col(a.value(i))).collect();
            plot.bars = bars
                .counts
                .iter()
                .enumerate()
                .filter(|&(_, &c)| c > 0)
                .map(|(i, &c)| {
                    let x0 = col(bars.lo + i as f64 * bars.width);
                    let x1 = col(bars.lo + (i + 1) as f64 * bars.width).saturating_sub(1).max(x0);
                    // a pixel between bars wide enough to spare one
                    (x0, if x1 > x0 + 2 { x1 - 1 } else { x1 }, row(f64::from(c)))
                })
                .collect();
            if stats.n() > 0 {
                let (mean, sd) = (stats.mean(), stats.sdev());
                plot.mean = a.contains(mean, mean).then(|| col(mean));
                if sd.is_finite() && sd > 0.0 && mean + sd >= a.lo && mean - sd <= a.hi() {
                    plot.sigma = Some((col(mean - sd), col(mean + sd)));
                }
            }
            if app.meter.limits().on {
                plot.limits = [app.meter.limits().lo, app.meter.limits().hi]
                    .into_iter()
                    .filter(|&v| a.contains(v, v))
                    .map(col)
                    .collect();
            }
            // the scale's middle: half its top (zero is the value scale's line, the top line carries the unit)
            let half = chart.hist_top / 2.0;
            let text = if half.fract() == 0.0 { format!("{half:.0}") } else { format!("{half:.1}") };
            ylabels.push(AxisLabel { text: text.into(), y: ((rows - 1) / 2) as f32 });
            // the values under the lines as the read-out writes them, each with its unit but zero
            let (factor, prefix) = match places {
                Some(p) => (p.factor, p.prefix),
                None => scale::axis_prefix(&a),
            };
            let unit = format!(
                "{prefix}{}",
                match app.meter.calculation() {
                    Calculation::Db => "dB",
                    Calculation::Dbm => "dBm",
                    _ => app.meter.settings().unit().symbol(),
                }
            );
            for (i, text) in scale::axis_labels(&a, factor).iter().enumerate() {
                let zero = text.bytes().all(|c| matches!(c, b'0' | b'.' | b'-'));
                let mut label = hung(text, i as f32 / a.n as f32);
                label.unit = if zero { SharedString::new() } else { unit.as_str().into() };
                xlabels.push(label);
            }
        }
    }
    let at = Rect::new(
        ui.get_trend_grid_x().round() as i32,
        ui.get_trend_grid_y().round() as i32,
        plot.w as i32,
        plot.h as i32,
    );
    b.draw_chart(ui, at, &mut chart.hist_plot, plot, |p, px, stride| p.draw(px, stride));
    sync_rows(&b.ylabels, ylabels);
    sync_rows(&b.xlabels, xlabels);
}

/// The 2ND measurement's view: its function on the button, its value in its cells, and its own trend - live, over the
/// main trend's span, on a scale that follows its readings. Off: the grid alone.
pub(super) fn push_second(ui: &MainWindow, app: &App, b: &Binding) {
    let g = ui.global::<UiMeter>();
    let theme = ui.global::<UiTheme>();
    let rgb = |c: Color| [c.red(), c.green(), c.blue()];
    let n = ui.get_second_points().max(2) as usize;
    let rows = ui.get_trend_rows().max(2) as u32;
    let mut chart = b.chart2.borrow_mut();
    let mut plot = Plot {
        w: n as u32,
        h: rows,
        ground: rgb(theme.get_panel()),
        grid: rgb(theme.get_dim()),
        trace: rgb(theme.get_text()),
        ol: rgb(theme.get_danger()),
        cols: vec![ColPx::default(); n],
        // its readings come between the main ones': the trace held across any stretch
        join: n as u32,
        ..Default::default()
    };
    let (mut ylabels, mut xlabels) = (Vec::new(), Vec::new());
    let mut unit = String::new();
    match app.second.as_ref() {
        None => {
            g.set_second_function("Off".into());
            sync_rows(&b.second_cells, []);
            // the frame's sixths and its middle
            plot.hlines = vec![(rows - 1) / 2];
            plot.vlines = (1..6).map(|k| ((n - 1) as f64 * f64::from(k) / 6.0).round() as u32).collect();
            // its readings went with it: the next 2ND starts its scale afresh
            chart.cols.invalidate();
            chart.hold.clear();
            chart.held_for = (0, 0, 0);
        }
        Some(s) => {
            let settings = s.meter.settings();
            let (value, value_unit) = app.second_parts();
            g.set_second_function(settings.function.name().into());
            g.set_second_unit(value_unit.into());
            g.set_second_color(if crate::app::is_overload(&value) { theme.get_danger() } else { theme.get_text() });
            sync_rows(&b.second_cells, cells(&shown(&value)));

            let mem = s.meter.memory();
            let span = mem.span();
            let now_ns = s.meter.now_ns();
            let t = now_ns as f64 * 1e-9;
            let first = mem.get(span.first).map(|r| r.t_ns as f64 * 1e-9);
            let dt = app.trend.column_seconds(n, t, first);
            let right = opendm858_dmm::core::columns::slot(now_ns, dt);
            let held_for = (std::sync::Arc::as_ptr(&mem) as u64, span.generation, dt.to_bits());
            if chart.held_for != held_for {
                if chart.held_for.0 != held_for.0 {
                    chart.cols.invalidate();
                }
                chart.hold.clear();
                chart.held_for = held_for;
            }
            chart.cols.update(&mem, right, dt, n);
            // the scale as the trend's: by the readings since a range set by hand (while it was the main read-out)
            let data = opendm858_dmm::core::columns::since_range_set(&chart.cols.cols).0;
            let lines = time_lines(n, dt, 0.0);
            plot.vlines = lines.iter().map(|&(x, _)| x).collect();
            xlabels = time_labels(&lines, n, dt, 0.0);
            let min_span = min_span(Calculation::None, settings.function, settings.rate, s.last.as_ref());
            if let Some(a) = chart.hold.update(data, min_span, t) {
                let last_row = (rows - 1) as f64;
                let row = |v: f64| ((a.hi() - v) / a.span() * last_row).round().clamp(0.0, last_row) as u32;
                plot.hlines = (1..a.n).map(|i| row(a.value(i))).collect();
                for (px, c) in plot.cols.iter_mut().zip(&chart.cols.cols) {
                    // (its scale holds every reading it goes by; one from before a range set by hand may lie beyond)
                    *px = col_px(c, row, |v| {
                        if v > a.hi() {
                            -1
                        } else if v < a.lo {
                            1
                        } else {
                            0
                        }
                    });
                }
                // its scale in its read-out's prefix
                let places = s.last.as_ref().and_then(|r| crate::app::places(r, settings.rate));
                let (factor, prefix) = places.map_or_else(|| scale::axis_prefix(&a), |p| (p.factor, p.prefix));
                ylabels = value_labels(&a, factor, rows);
                unit = format!("{prefix}{}", settings.unit().symbol());
            }
        }
    }
    let at = Rect::new(
        ui.get_second_grid_x().round() as i32,
        ui.get_trend_grid_y().round() as i32,
        plot.w as i32,
        plot.h as i32,
    );
    b.draw_chart(ui, at, &mut chart.plot, plot, |p, px, stride| p.draw(px, stride));
    g.set_second_chart_unit(unit.into());
    sync_rows(&b.ylabels2, ylabels);
    sync_rows(&b.xlabels2, xlabels);
}

/// What the range on show can read, in its function's units: its full scale, both signs for DC. `None` without a
/// reading, without a range table, or in dB.
pub(super) fn range_extent(app: &App) -> Option<(f64, f64)> {
    let snap = app.meter.snapshot();
    let cfg = snap.config?;
    if !matches!(cfg.quantity, opendm858_dmm::core::math::Quantity::Measured) {
        return None;
    }
    let fs = opendm858_hal::dm858::range::reading_full_scale(cfg.function.wire(), cfg.range as i8);
    if fs <= 0.0 {
        return None;
    }
    Some(if matches!(cfg.function, Function::Dcv | Function::Dci | Function::DcPower) { (-fs, fs) } else { (0.0, fs) })
}

/// The longest stretch without a reading the trend's trace is held across: autorange's steps and a die probe pause the
/// readings well under a second (a probe 0.37 s on DC volts at Medium, 0.63 s on AC volts); a hold or a trigger wait
/// is a break.
pub(super) const TRACE_JOIN_S: f64 = 2.0;

/// A column's pixels: its readings at the rows `row` gives them (the edge's for one beyond the scale), and where
/// `beyond` says its average lies: -1 over the scale's top, 1 under its bottom, 0 on it.
pub(super) fn col_px(
    c: &opendm858_dmm::core::columns::Column,
    row: impl Fn(f64) -> u32,
    beyond: impl Fn(f64) -> i8,
) -> ColPx {
    ColPx {
        data: c.n > 0,
        first: row(c.first),
        last: row(c.last),
        top: row(c.max),
        bottom: row(c.min),
        mean: c.mean().map_or(0, &row),
        beyond: c.mean().map_or(0, &beyond),
        ol: c.ol,
        gap: c.gap,
    }
}

/// The prefix factor, the prefix and the unit symbol a value axis's labels are written in: the read-out's prefix while
/// the axis's values fit its integer places, so the labels, the marks and the digits read alike; the axis's own once
/// they do not (readings of a larger range still on show), and without a reading (dB and dBm as they are).
pub(super) fn label_units(app: &App, axis: &scale::Axis) -> (f64, &'static str, &'static str) {
    let db = app.meter.calculation();
    let (factor, prefix) = match app.places() {
        _ if matches!(db, Calculation::Db | Calculation::Dbm) => (1.0, ""),
        p => scale::trend_prefix(axis, p.map(|p| (p.factor, p.prefix, p.int))),
    };
    let symbol = match db {
        Calculation::Db => "dB",
        Calculation::Dbm => "dBm",
        _ => app.meter.settings().unit().symbol(),
    };
    (factor, prefix, symbol)
}

/// The narrowest value axis: one count of the read-out's last digit (the range's full scale over 10 000 at Medium and
/// Fast, 4.5 digits, over 100 000 at Slow). The chart then resolves a tenth of that digit, the place the average and
/// the standard deviation beside it are written in (docs/resolution.md): the noise under the last digit shows as what
/// it is, and nothing finer than those figures say is blown up to fill the chart.
pub(in crate::ui) fn trend_min_span(app: &App) -> f64 {
    let s = app.meter.settings();
    min_span(app.meter.calculation(), s.function, s.rate, app.last.as_ref())
}

/// [`trend_min_span`] for a read-out in `function` at `rate` showing `last`: a count of the places it is written in
/// (a counter, continuity and a temperature have them from the reading alone); before a reading, of its range.
pub(super) fn min_span(
    calculation: Calculation,
    function: Function,
    rate: Rate,
    last: Option<&opendm858_dmm::Reading>,
) -> f64 {
    if let Some(p) = last.and_then(|r| crate::app::places(r, rate)) {
        return 10f64.powi(-(p.dec as i32)) * p.factor;
    }
    if matches!(calculation, Calculation::Db | Calculation::Dbm) {
        return 0.001;
    }
    let index = match last.map(|r| r.range) {
        Some(Range::Index(i)) => i,
        _ => 0,
    };
    let fs = opendm858_hal::dm858::range::reading_full_scale(function.wire(), index as i8);
    let counts = if rate == Rate::Slow { 100_000.0 } else { 10_000.0 };
    if fs > 0.0 {
        fs / counts
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marks_labels_keep_clear_of_one_another_and_of_the_chart() {
        // apart already: each about its row
        assert_eq!(spread(&[20.0, 60.0, 100.0], 135.0), [20.0, 60.0, 100.0]);
        // two on one row: the second a line lower; the order they came in holds for equal rows
        assert_eq!(spread(&[50.0, 50.0, 90.0], 135.0), [50.0, 65.0, 90.0]);
        // the first no higher than a line under the unit on the top row
        assert_eq!(spread(&[0.0, 3.0, 70.0], 135.0), [14.0, 29.0, 70.0]);
        // whatever order they come in, the highest row first
        assert_eq!(spread(&[100.0, 20.0, 60.0], 135.0), [100.0, 20.0, 60.0]);
        // past the chart's end: all up together, the last 4 px under the end
        assert_eq!(spread(&[134.0, 134.0, 134.0, 134.0], 135.0), [94.0, 109.0, 124.0, 139.0]);
    }

    #[test]
    fn the_share_scale_goes_up_at_once_and_down_only_well_under_the_step_below() {
        // the first step that holds the tallest bar
        assert_eq!(share_top(0.0, 7.3), 8.0);
        assert_eq!(share_top(0.0, 8.0), 8.0);
        assert_eq!(share_top(0.0, 0.2), 1.0);
        assert_eq!(share_top(0.0, 100.0), 100.0);
        // a bar past the top: up at once
        assert_eq!(share_top(8.0, 8.4), 10.0);
        // a bar back under the step below: the top stays until it is under four fifths of it
        assert_eq!(share_top(10.0, 7.9), 10.0);
        assert_eq!(share_top(10.0, 6.5), 10.0);
        assert_eq!(share_top(10.0, 6.3), 8.0);
    }

    #[test]
    fn the_time_lines_stand_at_round_times_before_the_right_edge() {
        // a minute over 858 columns: a line every 10 s, the last on the left edge
        let dt = 60.0 / 858.0;
        let lines = time_lines(858, dt, 0.0);
        assert_eq!(lines.len(), 6);
        assert_eq!((lines[0].0, lines[0].1), (714, 10.0));
        assert_eq!((lines[5].0, lines[5].1), (0, 60.0));
        let labels = time_labels(&lines, 858, dt, 0.0);
        let text = |l: &BarLabel| format!("{}{} {}", l.sign, l.number, l.unit);
        assert_eq!(text(&labels[0]).trim(), "t", "now, under the right edge");
        assert_eq!(text(&labels[1]), "-10 s");
        assert_eq!((text(&labels[6]), labels[6].at), ("-60 s".to_string(), 0.0));
        // looking back 30 s: every time that much earlier, the edge's own under it
        let labels = time_labels(&time_lines(858, dt, 30.0), 858, dt, 30.0);
        assert_eq!((text(&labels[0]), text(&labels[1])), ("-30 s".to_string(), "-40 s".to_string()));
    }

    #[test]
    fn a_scales_label_comes_apart_into_its_sign_number_and_unit() {
        let parts = |t: &str| {
            let l = hung(t, 0.5);
            (l.sign.to_string(), l.number.to_string(), l.unit.to_string())
        };
        assert_eq!(parts("-50 s"), ("-".into(), "50".into(), "s".into()));
        assert_eq!(parts("-1:30"), ("-".into(), "1:30".into(), String::new()));
        assert_eq!(parts("-1:30 h"), ("-".into(), "1:30".into(), "h".into()));
        assert_eq!(parts("t"), (String::new(), "t".into(), String::new()));
        assert_eq!(parts("0.25"), (String::new(), "0.25".into(), String::new()));
    }
}
