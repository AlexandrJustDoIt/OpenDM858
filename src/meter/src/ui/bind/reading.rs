// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The rail and the reading card: the function's controls, the value in its cells with its unit and its spec,
//! the counter's other value, the bar graph's scale and track.

use super::{color_of, sync_rows, Binding};
use crate::app::{full_scale_label, Action, App, ListKind, DEFAULT_VALUE_FACE};
use crate::ui::actions::Tables;
use crate::ui::bar::Bar;
use crate::ui::layout;
use crate::ui::under;
use crate::ui::{BarLabel, LimitMark, MainWindow, Meter as UiMeter, Theme as UiTheme};
use opendm858_dmm::{Calculation, Function, Range, Rate};
use slint::{Color, ComponentHandle, SharedString, VecModel};

pub(super) fn push_rail(ui: &MainWindow, app: &App, tables: &mut Tables) {
    let g = ui.global::<UiMeter>();
    let s = app.meter.settings();
    g.set_holding(app.meter.is_holding());
    let range_label = match s.function {
        Function::Cont => format!("THR {:.0}\u{3a9}", app.meter.continuity()),
        Function::Diode => "2.1 V".to_string(),
        Function::Sensor => app.range_label(),
        _ => match s.range {
            Range::Auto => "AUTO".to_string(),
            Range::Index(i) => full_scale_label(s.function, i),
        },
    };
    g.set_range_label(range_label.into());
    // (SENSOR's button: what it reads by, and a tap opens the Sensor tab, where that is changed)
    let sensor = s.function == Function::Sensor;
    tables.range = if sensor { Action::Section(crate::app::Section::Sensor) } else { Action::RangeDropdown };
    g.set_range_active(sensor && app.section_shown() == crate::app::Section::Sensor);
    let fixed = Rate::fixed_for(s.function);
    g.set_rate_label(app.meter.rate_in_force().word().to_uppercase().into());
    g.set_rate_fixed(fixed.is_some());
    g.set_rate_open(app.list_open(ListKind::Rate));
    g.set_rel_on(app.meter.rel());
    // MATH: its list open; on while the read-out shows a calculation (REL is a switch of its own, beside them)
    g.set_math_open(app.list_open(ListKind::Math));
    g.set_math_on(app.meter.calculation() != Calculation::None);
    g.set_lan_up(app.network.lan.up);
    // Wi-Fi only while it is on, a dongle is in and it has joined a network
    let wlan = app.network.wifi_link();
    g.set_wlan_up(wlan.is_some());
    g.set_wlan_bars(if wlan.is_some() { app.wifi_bars() } else { 0 });
    g.set_remote_on(app.remote_access.control);
    // a program has the meter: LOCAL, the locks, its glyph (blinking twice a second while it asks where the meter is),
    // the display it switched off
    use opendm858_dmm::scpi::RemoteMode;
    g.set_remote(app.program_has_meter());
    g.set_lockout(app.programs.mode == RemoteMode::Lockout);
    let blink = app.programs.identify && (app.meter.now_ns() / 500_000_000) % 2 == 1;
    g.set_program_glyph((app.program_has_meter() || app.programs.identify) && !blink);
    g.set_program_slot(app.program_has_meter() || app.programs.identify);
    g.set_display_off(!app.programs.display_on);
    g.set_temp_unit(match app.meter.settings().temp_unit {
        opendm858_dmm::settings::TempUnit::C => 0,
        opendm858_dmm::settings::TempUnit::F => 1,
        opendm858_dmm::settings::TempUnit::K => 2,
    });
    g.set_usb_in(app.stick().is_some());
    g.set_handle_mark(match app.handle_mark() {
        crate::app::Mark::Quiet => 0,
        crate::app::Mark::Fresh => 1,
        crate::app::Mark::Warn => 2,
        crate::app::Mark::Error => 3,
    });
    g.set_touch_locked(app.touch_lock);
    let held = app.lock_hold.map_or(0.0, |since| {
        app.clock.now().duration_since(since).as_secs_f32() / crate::app::UNLOCK_HOLD.as_secs_f32()
    });
    g.set_lock_hold(held.clamp(0.0, 1.0));
}

/// The reading card but its bar graph: the value in its cells with its unit, the spec beside it, the limit
/// test's verdict, and what a counter or READ AD adds.
pub(super) fn push_reading(ui: &MainWindow, app: &App, b: &Binding) {
    let g = ui.global::<UiMeter>();
    let t = &app.theme;
    let (value, unit) = app.main_parts();
    // the value in its cells, in the value's colour; an overload in the danger colour. While a reading of the input's
    // new path is awaited, the busy pattern in a cell of its own, in the segments face and without a unit
    g.set_main_color(color_of(if crate::app::is_overload(&value) { t.danger } else { t.value }));
    g.set_main_unit(unit.as_str().into());
    let busy = app.busy_step();
    g.set_main_busy(busy.is_some());
    match busy {
        Some(step) => sync_rows(&b.main_cells, [SharedString::from(crate::app::busy_glyph(step).to_string())]),
        None => sync_rows(&b.main_cells, cells(&shown(&value))),
    }
    g.set_value_face(app.value_face.as_str().into());
    g.set_value_reach(value_reach(&app.value_face));
    // the spec: the figure in its range's places, or why there is none; then its lines
    let trust = app.spec();
    let (figure, trust_unit) = trust.figure.clone().unwrap_or_default();
    g.set_trust_figure(figure.into());
    g.set_trust_unit(trust_unit.into());
    g.set_trust_shape(trust.shape.as_str().into());
    g.set_trust_why(trust.why.into());
    sync_rows(&b.trust_lines, trust.lines.iter().map(SharedString::from));
    g.set_trust_warn_line(trust.warn.map_or(-1, |i| i as i32));
    let (input, input_warn) = app.input_line().unwrap_or_default();
    g.set_input_text(input.into());
    g.set_input_warn(input_warn.unwrap_or_default().into());
    // dB: SET 0 dB at the card's foot; resistance: 4W there
    g.set_db_zero_shown(app.meter.calculation() == Calculation::Db);
    let function = app.meter.settings().function;
    g.set_four_wire_shown(matches!(function, Function::Ohm2 | Function::Ohm4));
    g.set_four_wire_on(function == Function::Ohm4);
    // DC power: SENSE there, lit while the volts are read at the load
    g.set_sense_shown(function == Function::DcPower);
    g.set_sense_on(app.meter.settings().power_sense);
    // the power functions: the volts and the amps in the spec's place
    let power = app.power_text();
    g.set_power_column(power.is_some());
    let p = power.unwrap_or_default();
    g.set_power_volts(p.volts.0.into());
    g.set_power_volts_unit(p.volts.1.into());
    g.set_power_amps(p.amps.0.into());
    g.set_power_amps_unit(p.amps.1.into());
    g.set_power_shape(p.shape.into());
    g.set_power_pf(p.pf.into());
    g.set_power_va(p.va.into());
    g.set_power_why(p.why.into());
    sync_rows(&b.power_means, p.means.iter().map(SharedString::from));
    g.set_limit_state(match (app.meter.limits().on, app.limit.pass) {
        (false, _) => 0,
        (true, Some(true)) => 1,
        (true, Some(false)) => 2,
        (true, None) => 3,
    });
    push_counter(ui, app);
    g.set_ad_text(match app.ad.as_ref() {
        Some(ad) => format!(
            "AD1: {}\nAD2: {}\nRAW: {}",
            layout::hex_bytes(ad.ad1()),
            layout::hex_bytes(ad.ad2()),
            layout::hex_bytes(ad.as_slice())
        )
        .into(),
        None => SharedString::new(),
    });
}

/// How far a value face's ink reaches past a character's advance, as a share of its size: a cell's text is drawn
/// only inside its box, which reaches that far on both sides. DSEG7's digits stay inside their advance; its decimal
/// point, which shares its digit's cell, reaches 0.018 past it. A face a user added may be italic and reach further.
pub(super) fn value_reach(face: &str) -> f32 {
    if face == DEFAULT_VALUE_FACE {
        0.05
    } else {
        0.2
    }
}

/// A value as drawn: seven segments show the overload as 0L (the face draws a letter O as a small o).
pub(super) fn shown(value: &str) -> String {
    if crate::app::is_overload(value) {
        value.replace("OL", "0L")
    } else {
        value.into()
    }
}

/// A value's cells: a character each, a decimal point with the digit before it.
pub(super) fn cells(value: &str) -> Vec<SharedString> {
    let mut cells: Vec<String> = Vec::new();
    for c in value.chars() {
        match cells.last_mut() {
            Some(last) if matches!(c, '.' | ',') => last.push(c),
            _ => cells.push(c.to_string()),
        }
    }
    cells.into_iter().map(SharedString::from).collect()
}

/// FREQ and PERIOD, one measurement (`App::counter_text`): in the bar's place the duty cycle and the pulse width, once
/// there are any; at the card's foot the other of the two, which a tap makes the reading.
pub(super) fn push_counter(ui: &MainWindow, app: &App) {
    let g = ui.global::<UiMeter>();
    let t = app.counter_text();
    g.set_counter_other_shown(t.is_some());
    let t = t.unwrap_or_default();
    g.set_counter_other_name(t.other_name.into());
    g.set_counter_other(t.other.into());
    g.set_duty_value(t.duty.unwrap_or_default().into());
    g.set_width_value(t.width.unwrap_or_default().into());
}

/// The bar graph: continuous, from zero to the newest conversion on its range's own scale, which ends where the range
/// shows (ranges::shown_to: the DC volt 100 mV and 1 V ranges to 140 %, where their converter is measured linear;
/// elsewhere the overload point, 20 % past full scale on most, full scale on the top ranges, where the RMS converter
/// rails on AC volts); from the centre for the functions that read both ways (DC volts, current and power), from the
/// left for the rest. The power functions' scale is in watts, to where their amps overload at the volts' 40 V. The
/// limits are lines on it. A frequency, a period and a temperature have no range to fill: no bar.
///
/// The scale and the limits' values go to the screen; the track comes back as it is to be drawn (bar.rs), `rows`
/// high with its left end at the screen's column `x0`: the data sheet's part of the range (to the overload point) in
/// the track's colour, what the range shows past it in the track's darker shade; the fill - the bar colour, orange
/// (the warning colour) past the overload point, a quieter red when a limit failed, so the Limits tab's FAIL stays the
/// loud one; red, the danger colour, over the whole track on an overload only - and the limits' lines.
pub(super) fn push_bar(ui: &MainWindow, app: &App, scale: &VecModel<BarLabel>, x0: i32, rows: i32) -> Option<Bar> {
    use opendm858_dmm::core::ranges;
    let g = ui.global::<UiMeter>();
    let func = app.meter.settings().function;
    // every frame the core's newest conversion (a contact between overloads kept, continuity's lowest - core/bar.rs),
    // on the range it was taken on; before one, the newest reading
    let reading = app.newest.as_ref().or(app.last.as_ref()).filter(|r| r.function == func);
    let sample = match app.bar.filter(|b| b.function == func) {
        Some(b) => Some((b.value, b.overload, b.range)),
        None => reading.map(|r| (r.raw, r.overload, if let Range::Index(i) = r.range { i } else { 0 })),
    };
    let fs = |range: u8| match func {
        Function::Cont => 1000.0,
        Function::Diode => 2.0,
        f => ranges::reading_full_scale(f, range),
    };
    // (none while Display > Bar graph is off)
    let Some((value, overload, range)) = sample.filter(|s| {
        app.bar_on && !matches!(func, Function::Freq | Function::Period | Function::Sensor) && fs(s.2) > 0.0
    }) else {
        g.set_bar_shown(false);
        return None;
    };
    let fs = fs(range);
    // the power functions' range is the amps': their scale, in watts, ends where the amps overload, at the volts' 40 V
    let top = ranges::reading_overload_at(func, range);
    let end = if func.is_power() { top } else { ranges::shown_to(func, range) };
    let spec = if top.is_finite() { top / fs } else { 1.2 };
    let over = if end.is_finite() { end / fs } else { spec };
    let bipolar = matches!(func, Function::Dcv | Function::Dci | Function::DcPower);
    // a value's place on the bar, as a share of its width
    let at = |v: f64| {
        let f = v / (over * fs);
        (if bipolar { (f + 1.0) / 2.0 } else { f }).clamp(0.0, 1.0) as f32
    };
    // the fill's ends on whole pixels: a conversion that moves one by less than a pixel changes nothing (the bar
    // follows every conversion, some eighty a second)
    let points = ui.get_bar_points().max(1) as f32;
    let w = points as i32;
    let px = |share: f32| (share * points).round() as i32;
    g.set_bar_shown(true);
    g.set_bar_bipolar(bipolar);
    g.set_bar_over(over as f32);
    let theme = ui.global::<UiTheme>();
    let word = |c: Color| under::word([c.red(), c.green(), c.blue()]);
    let failed = app.meter.limits().on && app.limit.pass == Some(false);
    let (fill, ink) = match (overload, value.is_finite()) {
        (true, _) => ((0, w), theme.get_danger()),
        (false, false) => ((0, 0), theme.get_bar_fill()),
        (false, true) => {
            let fill = Bar::fill(px(at(value.min(0.0))), px(at(value.max(0.0))));
            let ink = if value.abs() > top {
                theme.get_warn()
            } else if failed {
                theme.get_fail().mix(&theme.get_unlit(), 0.72)
            } else {
                theme.get_bar_fill()
            };
            (fill, ink)
        }
    };
    // the range on the track, and the limits' lines below, where the screen's renderer puts a rectangle that starts
    // at a share of the width: each edge on the nearest pixel of the screen, a half upwards (the scale's ticks are
    // such rectangles, and the range ends on one)
    let edge = |x: f32| (x + 0.5).floor() as i32 - x0;
    let over_f = over as f32;
    let place = |f: f32| if bipolar { (f / over_f + 1.0) / 2.0 * points } else { f / over_f * points };
    let spec_f = spec as f32;
    let left = place(if bipolar { -spec_f } else { 0.0 });
    let range = (edge(x0 as f32 + left), edge(x0 as f32 + left + (place(spec_f) - left)));
    // the scale's numbers in the range's prefix: both full scales, their halves and zero; zero carries no unit
    let (factor, prefix) = if func == Function::Cont { (1.0, "") } else { crate::app::range_prefix(func, fs) };
    let unit = format!("{prefix}{}", func.unit().symbol());
    let label = |v: f64| BarLabel {
        sign: if v < 0.0 { "-" } else { "" }.into(),
        number: layout::fmt_num(v.abs() / factor).into(),
        unit: if v == 0.0 { SharedString::new() } else { unit.as_str().into() },
        at: at(v),
    };
    let marks: &[f64] = if bipolar { &[-1.0, -0.5, 0.0, 0.5, 1.0] } else { &[0.0, 0.5, 1.0] };
    sync_rows(scale, marks.iter().map(|m| label(m * fs)));
    // the limits where they fall on the scale; REL moves them with the reading they judge. One beyond the scale is
    // named at that end; both beyond one end, together
    let off = if app.meter.rel() { app.meter.reference().unwrap_or(0.0) } else { 0.0 };
    let (lo, hi) = (app.meter.limits().lo.min(app.meter.limits().hi), app.meter.limits().lo.max(app.meter.limits().hi));
    let name = |v: f64| format!("{} {unit}", layout::fmt_num(v / factor));
    let span = over * fs;
    let beyond = |v: f64| {
        if v + off >= span {
            1
        } else if v + off <= if bipolar { -span } else { 0.0 } && !(v + off == 0.0 && !bipolar) {
            -1
        } else {
            0
        }
    };
    let mark = |v: f64, shown: bool| {
        let side = beyond(v);
        LimitMark {
            shown,
            at: at(v + off),
            beyond: side,
            sign: if v < 0.0 { "-" } else { "" }.into(),
            number: layout::fmt_num(v.abs() / factor).into(),
            unit: unit.as_str().into(),
            text: match side {
                1 => format!("{} \u{203a}", name(v)),
                -1 => format!("\u{2039} {}", name(v)),
                _ => name(v),
            }
            .into(),
        }
    };
    let (mut l, mut h) = (mark(lo, app.meter.limits().on), mark(hi, app.meter.limits().on));
    if app.meter.limits().on && l.beyond != 0 && l.beyond == h.beyond {
        l.shown = false;
        h.text = if h.beyond > 0 {
            format!("{} \u{2013} {} \u{203a}", name(lo), name(hi))
        } else {
            format!("\u{2039} {} \u{2013} {}", name(lo), name(hi))
        }
        .into();
    }
    // a limit's line: four columns from two before its place, the line the middle two
    let line = |m: &LimitMark| (m.shown && m.beyond == 0).then(|| edge(x0 as f32 + (m.at * points - 2.0)) + 2);
    let limits = [line(&l), line(&h)];
    g.set_bar_lo(l);
    g.set_bar_hi(h);
    Some(Bar {
        w,
        h: rows,
        range,
        fill,
        ink: word(ink),
        limits,
        ground: word(theme.get_panel()),
        over: word(theme.get_unlit().mix(&theme.get_panel(), 0.45)),
        unlit: word(theme.get_unlit()),
        limit: word(theme.get_limit()),
    })
}
