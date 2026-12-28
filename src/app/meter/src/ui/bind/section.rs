// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The section's tabs of numbers under the reading: the statistics, the limit test, the energy; how they write
//! their values.

use super::charts::{push_hist, push_second, push_trend};
use super::{sync_rows, Binding};
use crate::app::{App, Places, Section};
use crate::ui::layout;
use crate::ui::plot::{HistPlot, Picture};
use crate::ui::{LimitRuler, MainWindow, Meter as UiMeter, StatCell};
use opendm858_dmm::Calculation;
use slint::{ComponentHandle, SharedString};

/// How the section writes its values: as the read-out does - its prefix, its range's places - with their unit.
pub(super) struct Writer {
    places: Option<Places>,
    /// before a reading gives the places: display units a base unit
    disp: f64,
    pub(super) unit: String,
}

impl Writer {
    fn of(app: &App) -> Self {
        let places = app.places();
        let symbol = match app.meter.calculation() {
            Calculation::Db => "dB",
            Calculation::Dbm => "dBm",
            _ => app.unit_symbol(),
        };
        let unit = places.map_or_else(|| app.main_parts().1, |p| format!("{}{symbol}", p.prefix));
        let disp = if unit.is_empty() { 1.0 } else { 1.0 / layout::unit_mul(&unit) };
        Self { places, disp, unit }
    }

    /// A value in the read-out's places: a reading, the highest, the lowest, their distance.
    pub(super) fn text(&self, v: f64) -> String {
        match self.places {
            Some(p) => p.text(v),
            None if v.is_finite() => layout::fmt_num(v * self.disp),
            None => "---".into(),
        }
    }

    /// A value with one place more: the average and the standard deviation (docs/resolution.md).
    fn finer(&self, v: f64) -> String {
        match self.places {
            Some(p) => p.finer(v),
            None if v.is_finite() => layout::fmt_num(v * self.disp),
            None => "---".into(),
        }
    }
}

/// The section under the reading: its tabs, what CLEAR resets in words, the REL reference, and the view on show.
pub(super) fn push_section(ui: &MainWindow, app: &App, b: &Binding) {
    let g = ui.global::<UiMeter>();
    // the 2ND's view only where there is a 2ND measurement to show, the energy's on a power function
    let has_second = app.has_second();
    let section = app.section_shown();
    g.set_section(Section::ALL.iter().position(|s| *s == section).unwrap_or(0) as i32);
    g.set_second_tab(has_second);
    g.set_energy_tab(app.meter.settings().function.is_power());
    g.set_sensor_tab(app.meter.settings().function == opendm858_dmm::Function::Sensor);
    g.set_second_on(app.second.is_some());

    let mut chart = b.chart.borrow_mut();
    let mem = app.meter.memory();
    let span = mem.span();
    let off = app.trend_offset();
    let wr = Writer::of(app);
    // two cursors on the trend: the statistics of the readings between them; else those since the last clear
    let window = app.trend.window().filter(|_| section == Section::Trend).map(|(lo, hi)| {
        let key = (span.generation, lo, hi, mem.seek(hi));
        if chart.window.as_ref().is_none_or(|(k, _)| *k != key) {
            let mut s = opendm858_dmm::core::stats::Stats::default();
            for r in mem.range(mem.seek(lo), key.3) {
                s.add(&r);
            }
            chart.window = Some((key, s));
        }
        (hi - lo, chart.window.as_ref().map(|(_, s)| *s).unwrap_or_default())
    });
    let stats = match window {
        Some((_, s)) => s.shifted(off),
        None => app.meter.statistics().shifted(off),
    };
    // what CLEAR resets: how many readings, over how long
    let now_ns = app.meter.now_ns();
    let since = match window {
        Some((d, _)) => d,
        None => app.meter.statistics().first_t_ns.map_or(0, |first| now_ns.saturating_sub(first)),
    } / 1_000_000_000;
    let time = crate::app::duration_text(since);
    // (on the Limits tab the parts it judged: what that view counts)
    let (n, one, many) = match section {
        Section::Limits => (app.limit.parts.total(), "part", "parts"),
        _ => (stats.n(), "reading", "readings"),
    };
    g.set_section_count(
        match n {
            0 => format!("No {many}"),
            1 => format!("1 {one} in {time}"),
            n => format!("{n} {many} in {time}"),
        }
        .into(),
    );
    g.set_section_rel(match (app.meter.rel(), app.meter.reference()) {
        (true, Some(r)) => format!("REL {} {}", wr.text(r), wr.unit).into(),
        _ => SharedString::new(),
    });
    g.set_trend_paused(app.trend.is_paused());

    match section {
        Section::Trend => push_trend(ui, app, b, &mut chart, &mem, &stats, &wr),
        Section::Histogram => push_hist(ui, app, b, &mut chart, &mem, &stats),
        Section::Statistics => {
            // no chart: the band's colour where one was
            b.clear_chart(ui);
            push_stats(app, b, &stats, &wr)
        }
        Section::Second => push_second(ui, app, b),
        Section::Energy => {
            b.clear_chart(ui);
            push_energy(app, b);
        }
        Section::Limits => {
            b.clear_chart(ui);
            push_limits(ui, app, b, &wr);
        }
        // (its rows are the settings', pushed with them: `push_sensor_rows`)
        Section::Sensor => b.clear_chart(ui),
    }
    // the trend and the histogram share one place: each draws again when it is back
    if section != Section::Trend {
        chart.picture = Picture::default();
        chart.shown = None;
    }
    if section != Section::Histogram {
        chart.hist_plot = HistPlot::default();
    }
}

/// A drift a minute in the places of the range's spec figure (their factor, prefix and decimals), with the prefix it is
/// written in. One too large for them - ten thousand or more - goes up a prefix and keeps its digits, three decimals
/// at most: `+66.066` m rather than `+66066` micro.
pub(super) fn drift_text(per_min: f64, (factor, prefix, dec): (f64, &'static str, usize)) -> (String, &'static str) {
    const UP: [&str; 7] = ["p", "n", "\u{b5}", "m", "", "k", "M"];
    let mut i = UP.iter().position(|p| *p == prefix).unwrap_or(4);
    let (mut factor, mut dec) = (factor, dec);
    while (per_min / factor).abs() >= 10_000.0 && i + 1 < UP.len() {
        i += 1;
        factor *= 1000.0;
        dec = 3;
    }
    (signed(per_min / factor, dec), UP[i])
}

/// A drift or another small signed quantity: its sign, unless it rounds to zero.
pub(super) fn signed(v: f64, dec: usize) -> String {
    if !v.is_finite() {
        return "---".into();
    }
    let s = format!("{:.dec$}", v.abs());
    if s.bytes().all(|c| matches!(c, b'0' | b'.')) {
        s
    } else {
        format!("{}{s}", if v < 0.0 { '-' } else { '+' })
    }
}

/// The statistics since the last clear, as a table of names, values and units (docs/resolution.md): the highest, the
/// lowest and their distance in the read-out's places, the average and the standard deviation with one place more;
/// the drift a minute in the places of the range's spec figure; and the readings a second.
pub(super) fn push_stats(app: &App, b: &Binding, stats: &opendm858_dmm::core::stats::Stats, wr: &Writer) {
    let unit = wr.unit.as_str();
    // the drift: the slope of the line through the readings, a minute
    let per_min = stats.slope() * 60.0;
    let (drift, drift_unit) = match (app.fine_places(), wr.places) {
        (Some(fine), _) => {
            let (text, prefix) = drift_text(per_min, fine);
            (text, format!("{prefix}{}/min", app.unit_symbol()))
        }
        // no figure to take the places from: the read-out's, one finer
        (None, Some(p)) => (signed(per_min / p.factor, p.dec + 1), format!("{unit}/min")),
        (None, None) => ("---".to_string(), String::new()),
    };
    let rate = match stats.rate() {
        r if !r.is_finite() => "---".to_string(),
        r if r >= 100.0 => format!("{r:.0}"),
        r if r >= 10.0 => format!("{r:.1}"),
        r => format!("{r:.2}"),
    };
    // the readings' own values carry a figure space for the place more the average and the deviation have (a
    // punctuation space before it where they have no point), so a column's points line up
    let pad = |t: String| match (t.contains('.'), t.chars().any(|c| c.is_ascii_digit())) {
        (true, _) => t + "\u{2007}",
        (false, true) => t + "\u{2008}\u{2007}",
        (false, false) => t,
    };
    // when the highest and the lowest came, since the first reading counted
    let first = stats.first_t_ns.unwrap_or(0);
    let at = |t: u64| match stats.n() {
        0 => String::new(),
        _ => format!("at {}", crate::app::duration_text(t.saturating_sub(first) / 1_000_000_000)),
    };
    // the readings left out of the statistics, while there are any: overloads, counters without a signal
    let (left_name, left, left_unit) = match (stats.overloads, stats.no_signal) {
        (0, 0) => ("", String::new(), ""),
        (n, 0) => ("Left out", n.to_string(), if n == 1 { "overload" } else { "overloads" }),
        (0, n) => ("Left out", n.to_string(), "without a signal"),
        (a, b) => ("Left out", (a + b).to_string(), "readings"),
    };
    let none = String::new;
    let cells = [
        ("Max", pad(wr.text(stats.max())), unit, at(stats.max_t_ns)),
        ("Average", wr.finer(stats.mean()), unit, none()),
        ("Min", pad(wr.text(stats.min())), unit, at(stats.min_t_ns)),
        ("Peak to peak", pad(wr.text(stats.span())), unit, none()),
        ("Std deviation", wr.finer(stats.sdev()), unit, none()),
        ("", none(), "", none()),
        ("Drift", drift, drift_unit.as_str(), none()),
        ("Rate", rate, "/s", none()),
        (left_name, left, left_unit, none()),
    ];
    sync_rows(
        &b.stat_cells,
        cells.into_iter().map(|(name, value, unit, note)| StatCell {
            name: name.into(),
            value: value.into(),
            unit: unit.into(),
            note: note.into(),
        }),
    );
}

/// The Limits view.
/// - The verdict in words and its lamp: PASS or FAIL, outlined while it settles and filled once it has held for the
///   steady time (a part judged); Off, or a dash while the test is on with nothing to judge.
/// - Why, in the reading's own unit and places: how far the value it judged (the reading as shown, less REL's
///   reference) is inside the nearer limit, or past the one it failed.
/// - The window ruler: the window in its middle two thirds, a quarter of its width either side (limits alike: a
///   window 2 % of their value wide); the needle on that value, or an arrow at the end it is past; the lowest and
///   the highest part judged. It reads the reading while the test is off too, against the limits it would use.
/// - The parts judged since the readings started over: passed with the passed share, failed low, failed high
///   ("---" while the test is off and has judged none).
pub(super) fn push_limits(ui: &MainWindow, app: &App, b: &Binding, wr: &Writer) {
    let g = ui.global::<UiMeter>();
    let text = |d: f64| format!("{} {}", wr.text(d), wr.unit);
    let (lo, hi) = (app.meter.limits().lo, app.meter.limits().hi);
    let value = app.newest.as_ref().filter(|r| !r.overload);
    let judged = value.map(|r| r.raw - r.rel.unwrap_or(0.0)).filter(|v| v.is_finite());
    let (word, why) = match (app.meter.limits().on, app.limit.pass, judged) {
        (false, ..) => ("Off", "The readings are not judged".to_string()),
        (true, None, _) => ("\u{2014}", "No reading to judge".to_string()),
        (true, Some(true), Some(v)) if v - lo <= hi - v => ("PASS", format!("{} inside the low limit", text(v - lo))),
        (true, Some(true), Some(v)) => ("PASS", format!("{} inside the high limit", text(hi - v))),
        (true, Some(false), Some(v)) if v < lo => ("FAIL", format!("{} under the low limit", text(lo - v))),
        (true, Some(false), Some(v)) => ("FAIL", format!("{} over the high limit", text(v - hi))),
        (true, Some(pass), None) => (if pass { "PASS" } else { "FAIL" }, String::new()),
    };
    let lamp = match (app.meter.limits().on, app.limit.pass, app.limit.held) {
        (true, Some(true), held) => {
            if held {
                3
            } else {
                1
            }
        }
        (true, Some(false), held) => {
            if held {
                4
            } else {
                2
            }
        }
        _ => 0,
    };
    g.set_limit_word(word.into());
    g.set_limit_lamp(lamp);
    g.set_limit_why(why.into());
    let ruler = limit_ruler(lo, hi, judged, app.limit.parts.spread);
    if g.get_limit_ruler() != ruler {
        g.set_limit_ruler(ruler);
    }
    let p = &app.limit.parts;
    let count = |n: u64| if app.meter.limits().on || p.total() > 0 { n.to_string() } else { "---".to_string() };
    let share = p.share().map(|s| format!("{s:.1} %")).unwrap_or_default();
    let cells = [
        ("Passed", count(p.passed), share),
        ("Failed low", count(p.low), String::new()),
        ("Failed high", count(p.high), String::new()),
    ];
    sync_rows(
        &b.limit_cells,
        cells.into_iter().map(|(name, value, unit)| StatCell {
            name: name.into(),
            value: value.into(),
            unit: unit.into(),
            note: SharedString::new(),
        }),
    );
}

/// The Limits view's window ruler as shares of its width: the window `lo` to `hi` in the middle two thirds, a quarter
/// of its width either side (limits alike: a window 2 % of their value wide; at zero a nanounit); the needle on the
/// value judged, or the end it is past; the parts' spread, held to the ruler.
pub(super) fn limit_ruler(lo: f64, hi: f64, judged: Option<f64>, spread: Option<(f64, f64)>) -> LimitRuler {
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    let c = (lo + hi) / 2.0;
    let h = if hi > lo { (hi - lo) / 2.0 } else { (c.abs() * 0.01).max(1e-9) };
    let share = |v: f64| ((v - (c - 1.5 * h)) / (3.0 * h)) as f32;
    let needle = judged.map(share);
    let (from, to) = spread.map_or((0.0, 0.0), |(a, b)| (share(a).clamp(0.0, 1.0), share(b).clamp(0.0, 1.0)));
    LimitRuler {
        lo: share(lo),
        hi: share(hi),
        needle_on: needle.is_some_and(|x| (0.0..=1.0).contains(&x)),
        needle: needle.unwrap_or(0.0).clamp(0.0, 1.0),
        pin: match needle {
            Some(x) if x < 0.0 => -1,
            Some(x) if x > 1.0 => 1,
            _ => 0,
        },
        spread_on: spread.is_some(),
        spread_from: from,
        spread_to: to,
    }
}

/// The power functions' energy since its reset (`App::energy_text`), in the statistics' grid: the energy, the charge
/// and the time measured; their means over that time and when the count began; the time without a number in the
/// third column's last place, while there was any (RESET stands in its first).
pub(super) fn push_energy(app: &App, b: &Binding) {
    let t = app.energy_text();
    let without = t.without.is_some();
    let cells = [
        ("Energy", t.energy.0, t.energy.1),
        ("Charge", t.charge.0, t.charge.1),
        ("Time", t.time, String::new()),
        ("Average power", t.power.0, t.power.1),
        ("Average current", t.current.0, t.current.1),
        ("Since", t.since, String::new()),
        ("", String::new(), String::new()),
        ("", String::new(), String::new()),
        (if without { "Without a reading" } else { "" }, t.without.unwrap_or_default(), String::new()),
    ];
    sync_rows(
        &b.energy_cells,
        cells.into_iter().map(|(name, value, unit)| StatCell {
            name: name.into(),
            value: value.into(),
            unit: unit.into(),
            note: SharedString::new(),
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drift_reads_in_the_specs_places_until_it_outgrows_them() {
        let micro = (1e-6, "\u{b5}", 1);
        assert_eq!(drift_text(0.2e-6, micro), ("+0.2".to_string(), "\u{b5}"));
        assert_eq!(drift_text(-12.34e-6, micro), ("-12.3".to_string(), "\u{b5}"));
        // one that rounds to nothing has no sign
        assert_eq!(drift_text(-0.04e-6, micro), ("0.0".to_string(), "\u{b5}"));
        // ten thousand and more: the next prefix, its digits kept
        assert_eq!(drift_text(9999.9e-6, micro), ("+9999.9".to_string(), "\u{b5}"));
        assert_eq!(drift_text(66066e-6, micro), ("+66.066".to_string(), "m"));
        assert_eq!(drift_text(-2.5e4, (1e-3, "m", 0)), ("-25.000".to_string(), "k"));
        // no reading to take a slope from
        assert_eq!(drift_text(f64::NAN, micro), ("---".to_string(), "\u{b5}"));
    }
}
