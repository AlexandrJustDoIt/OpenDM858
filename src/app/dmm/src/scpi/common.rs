// Copyright (C) 2026 Julian Decker
// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The commands both languages share: the IEEE 488.2 common commands, measuring (`CONFigure`, `MEASure?`, `READ?`,
//! `INITiate`, `FETCh?`, `ABORt`), triggering, each function's settings, the status registers and the system basics.
//! The Truevolt and the 34401A tables are built from these and their own.

use crate::core::config::FilterSpec;
use crate::core::instrument::Command;
use crate::core::limits::Limits;
use crate::core::math::Calculation;
use crate::core::trigger::Source;
use crate::settings::{Function, Range, Rate};

use super::error::{code, esr, Error, Result};
use super::exec::{bus_trigger, h, After, Cx, Handler, Reply, Wait};
use super::format;
use super::instrument::{Change, TempUnit};
use super::lex::{Header, Node};
use super::model::{self, FnSettings, Language, TriggerSettings, MAX_DELAY_S, MAX_SAMPLES, MAX_TRIGGERS};
use super::param::{self, Args, Num};
use super::tree::{Pattern, Table};

/// A command's answer when it has none to give.
pub fn done() -> Result<Reply> {
    Ok(Reply::Done)
}

/// A query's answer: `s` as the response.
pub fn text(s: impl Into<String>) -> Result<Reply> {
    Ok(Reply::Text(s.into()))
}

/// A command the meter knows but cannot do: Keysight's error for a feature the model lacks.
pub fn unavailable() -> Option<Handler> {
    h(|_, _| Err(Error::with(code::COMMAND_PROTECTED, "feature not available on this model")))
}

/// A command for hardware the meter does not have (an external trigger input, GPIB).
pub fn missing(what: &'static str) -> Option<Handler> {
    h(move |_, _| Err(Error::with(code::HARDWARE_MISSING, what)))
}

/// The help of a command the meter knows but cannot do: what it is, and that it answers -203.
pub fn not_here(what: &str) -> String {
    format!("Not available: {what} (-203)")
}

/// Adds a command the meter knows but cannot do, as a command and as a query.
pub fn add_unavailable(t: &mut Table<Handler>, pattern: &str, what: &'static str) {
    t.add(pattern, "", not_here(what), unavailable(), unavailable());
}

/// Each function's own SCPI path, for its settings.
pub const SENSE: [(Function, &str); 12] = [
    (Function::Dcv, "[SENSe:]VOLTage[:DC]"),
    (Function::Acv, "[SENSe:]VOLTage:AC"),
    (Function::Dci, "[SENSe:]CURRent[:DC]"),
    (Function::Aci, "[SENSe:]CURRent:AC"),
    (Function::Ohm2, "[SENSe:]RESistance"),
    (Function::Ohm4, "[SENSe:]FRESistance"),
    (Function::Cap, "[SENSe:]CAPacitance"),
    (Function::Freq, "[SENSe:]FREQuency"),
    (Function::Period, "[SENSe:]PERiod"),
    (Function::Sensor, "[SENSe:]TEMPerature"),
    (Function::DcPower, "[SENSe:]POWer[:DC]"),
    (Function::AcPower, "[SENSe:]POWer:AC"),
];

/// The CONFigure and MEASure? forms of each function, after `CONFigure:` or `MEASure:`.
pub const CONF: [(Function, &str); 15] = [
    (Function::Dcv, "VOLTage[:DC]"),
    (Function::Dcv, "DC"),
    (Function::Acv, "[VOLTage]:AC"),
    (Function::Dci, "CURRent[:DC]"),
    (Function::Aci, "CURRent:AC"),
    (Function::Ohm2, "RESistance"),
    (Function::Ohm4, "FRESistance"),
    (Function::Cap, "CAPacitance"),
    (Function::Cont, "CONTinuity"),
    (Function::Diode, "DIODe"),
    (Function::Freq, "FREQuency"),
    (Function::Period, "PERiod"),
    (Function::Sensor, "TEMPerature"),
    (Function::DcPower, "POWer[:DC]"),
    (Function::AcPower, "POWer:AC"),
];

// ---------------------------------------------------------------------------------------------------------------
// the settings, each function's own

/// The functions a range setting is for: frequency and period share their input range, as on a Truevolt.
fn range_group(f: Function) -> &'static [Function] {
    match f {
        Function::Freq | Function::Period => &[Function::Freq, Function::Period],
        Function::Dcv => &[Function::Dcv],
        Function::Acv => &[Function::Acv],
        Function::Dci => &[Function::Dci],
        Function::Aci => &[Function::Aci],
        Function::Ohm2 => &[Function::Ohm2],
        Function::Ohm4 => &[Function::Ohm4],
        Function::Cap => &[Function::Cap],
        Function::Cont => &[Function::Cont],
        Function::Diode => &[Function::Diode],
        Function::Sensor => &[Function::Sensor],
        Function::DcPower => &[Function::DcPower],
        Function::AcPower => &[Function::AcPower],
    }
}

/// The present function: its range set now; another: kept for when it is selected.
pub fn set_range(cx: &mut Cx, f: Function, r: Range) -> Result<()> {
    let now = cx.function();
    for &g in range_group(f) {
        cx.m.fun_mut(g).range = r;
        if g == now {
            cx.apply(Change::Range(r))?;
        }
    }
    Ok(())
}

/// The present function: its rate set now; another: kept. Where the meter fixes the rate it stays.
pub fn set_rate(cx: &mut Cx, f: Function, r: Rate) -> Result<()> {
    if let Some(fixed) = Rate::fixed_for(f) {
        cx.m.fun_mut(f).rate = fixed;
        return Ok(());
    }
    if cx.function() == f {
        cx.apply(Change::Rate(r))
    } else {
        cx.m.fun_mut(f).rate = r;
        Ok(())
    }
}

/// The settings of `f` as they are: the meter's for the present function, the kept ones otherwise.
fn settings_of(cx: &Cx, f: Function) -> FnSettings {
    *cx.m.fun(f)
}

/// The full scale of the range `f` uses or will use: the fixed one, else the one autorange is on (another function
/// in autorange: its top range).
fn range_fs(cx: &Cx, f: Function) -> f64 {
    let s = cx.snap();
    if s.setup.function == f {
        return model::range_in_use(&s);
    }
    match cx.m.fun(f).range {
        Range::Index(i) => model::full_scale(f, i),
        Range::Auto => model::range_count(f).checked_sub(1).map_or(0.0, |i| model::full_scale(f, i as u8)),
    }
}

/// A query's MIN, MAX or DEF, or nothing.
fn query_word(a: &Args) -> Result<Option<Num>> {
    a.count(0, 1)?;
    match a.num_opt(0, "", &[])? {
        Some(Num::Value(_)) => Err(Error::new(code::ILLEGAL_PARAMETER_VALUE)),
        n => Ok(n),
    }
}

/// The query of a number that a setting takes from `min` to `max`: `now`, or what MIN, MAX and DEF stand for.
pub fn number(a: &Args, min: f64, max: f64, def: f64, now: f64) -> Result<Reply> {
    text(format::nr3(match query_word(a)? {
        Some(Num::Min) => min,
        Some(Num::Max) => max,
        Some(Num::Def) => def,
        _ => now,
    }))
}

/// `<function>:RANGe` and its query.
fn range_cmds(t: &mut Table<Handler>, f: Function, path: &str) {
    t.add(
        &format!("{path}:RANGe[:UPPer]"),
        "{<range>|MIN|MAX|DEF}",
        "Fixed range (autorange off): the smallest range that holds the value",
        h(move |cx, a| {
            a.count(1, 1)?;
            let n = a.num(0, model::unit_of(f), &[])?;
            let (r, e) = model::range_param(f, n);
            cx.warn(e);
            set_range(cx, f, r).map(|_| Reply::Done)
        }),
        h(move |cx, a| {
            let count = model::range_count(f);
            let fs = match query_word(a)? {
                Some(Num::Min) => model::full_scale(f, 0),
                Some(Num::Max) => model::full_scale(f, (count - 1) as u8),
                Some(Num::Def) => match model::default_range(f) {
                    Range::Index(i) => model::full_scale(f, i),
                    Range::Auto => model::full_scale(f, (count - 1) as u8),
                },
                _ => range_fs(cx, f),
            };
            text(format::nr3(fs))
        }),
    );
    t.add(
        &format!("{path}:RANGe:AUTO"),
        "{OFF|ON|ONCE}",
        "Autorange: on, off (the range it is on stays), or once",
        h(move |cx, a| {
            a.count(1, 1)?;
            if matches!(a.get(0), Some(super::lex::Param::Chars(w)) if param::word_is(w, "ONCE")) {
                let s = cx.snap();
                set_range(cx, f, Range::Auto)?;
                if s.setup.function == f {
                    cx.m.range_once = Some(s.last.map_or(0, |r| r.seq));
                }
                return done();
            }
            let on = a.boolean(0)?;
            let s = cx.snap();
            let r = if on {
                Range::Auto
            } else if s.setup.function == f {
                Range::Index(s.range)
            } else {
                match cx.m.fun(f).range {
                    Range::Auto => Range::Index((model::range_count(f) - 1) as u8),
                    r => r,
                }
            };
            set_range(cx, f, r).map(|_| Reply::Done)
        }),
        h(move |cx, a| {
            a.none()?;
            text(format::boolean(settings_of(cx, f).range == Range::Auto))
        }),
    );
}

/// The integration time in power-line cycles.
fn nplc_cmds(t: &mut Table<Handler>, f: Function, path: &str) {
    t.add(
        &format!("{path}:NPLCycles"),
        "{<PLCs>|MIN|MAX|DEF}",
        "Integration time in power-line cycles: 0.4, 5 or 20 (a value between rounds up)",
        h(move |cx, a| {
            a.count(1, 1)?;
            let plc = match a.num(0, "", &[])? {
                Num::Min => Rate::Fast.nplc(),
                Num::Max => Rate::Slow.nplc(),
                Num::Def => 10.0,
                Num::Value(v) if v <= 0.0 => {
                    return Err(Error::with(code::DATA_OUT_OF_RANGE, "value clipped to lower limit"));
                }
                Num::Value(v) => v,
                Num::Word(_) => unreachable!("no words"),
            };
            let (rate, e) = model::rate_for_nplc(plc);
            cx.warn(e);
            set_rate(cx, f, rate).map(|_| Reply::Done)
        }),
        h(move |cx, a| {
            let rate = match query_word(a)? {
                Some(Num::Min) => Rate::Fast,
                Some(Num::Max) => Rate::Slow,
                Some(Num::Def) => model::default_rate(f),
                _ => settings_of(cx, f).rate,
            };
            let rate = Rate::fixed_for(f).unwrap_or(rate);
            text(format::nr3(rate.nplc()))
        }),
    );
}

/// The resolution, in the function's unit: the fastest rate that reaches it.
fn resolution_cmds(t: &mut Table<Handler>, f: Function, path: &str) {
    t.add(
        &format!("{path}:RESolution"),
        "{<resolution>|MIN|MAX|DEF}",
        "Resolution in the function's unit: sets the rate that reaches it on the range in use",
        h(move |cx, a| {
            a.count(1, 1)?;
            let fs = range_fs(cx, f);
            let rate = match a.num(0, model::unit_of(f), &[])? {
                Num::Min => Rate::Slow,
                Num::Max => Rate::Fast,
                Num::Def => model::default_rate(f),
                Num::Value(v) => {
                    let (r, e) = model::rate_for_resolution(f, v, fs);
                    cx.warn(e);
                    r
                }
                Num::Word(_) => unreachable!("no words"),
            };
            set_rate(cx, f, rate).map(|_| Reply::Done)
        }),
        h(move |cx, a| {
            let rate = match query_word(a)? {
                Some(Num::Min) => Rate::Slow,
                Some(Num::Max) => Rate::Fast,
                Some(Num::Def) => model::default_rate(f),
                _ => settings_of(cx, f).rate,
            };
            text(format::nr3(model::resolution(f, rate, range_fs(cx, f))))
        }),
    );
}

/// The frequency counter's gate: 25, 100 or 400 ms (Keysight's 10 ms, 100 ms and 1 s round to them).
fn aperture_cmds(t: &mut Table<Handler>, f: Function, path: &str) {
    t.add(
        &format!("{path}:APERture"),
        "{<seconds>|MIN|MAX|DEF}",
        "The counter's gate time: 25 ms, 100 ms or 400 ms (a value between rounds up)",
        h(move |cx, a| {
            a.count(1, 1)?;
            let rate = match a.num(0, "S", &[])? {
                Num::Min => Rate::Fast,
                Num::Max => Rate::Slow,
                Num::Def => model::default_rate(f),
                Num::Value(v) => {
                    let s = v.max(0.0);
                    if s <= 0.025 + 1e-12 {
                        Rate::Fast
                    } else if s <= 0.1 + 1e-12 {
                        Rate::Medium
                    } else {
                        if s > 0.4 + 1e-12 {
                            cx.warn(Some(Error::with(code::DATA_OUT_OF_RANGE, "value clipped to upper limit")));
                        }
                        Rate::Slow
                    }
                }
                Num::Word(_) => unreachable!("no words"),
            };
            // the gate is the rate's window, for the function's own rate
            if cx.function() == f {
                cx.apply(Change::Gate(rate))?;
            }
            cx.m.fun_mut(f).rate = rate;
            done()
        }),
        h(move |cx, a| {
            let rate = match query_word(a)? {
                Some(Num::Min) => Rate::Fast,
                Some(Num::Max) => Rate::Slow,
                Some(Num::Def) => model::default_rate(f),
                _ => {
                    let s = cx.snap();
                    if s.setup.function == f {
                        s.setup.rate_in_force()
                    } else {
                        cx.m.fun(f).rate
                    }
                }
            };
            text(format::nr3(crate::core::timing::window_ns(rate) as f64 * 1e-9))
        }),
    );
}

/// Adds each function's settings both languages have: range, autorange, resolution, NPLC, the counter's gate and
/// input range.
pub fn sense(t: &mut Table<Handler>, lang: Language) {
    for (f, path) in SENSE {
        match f {
            Function::Freq | Function::Period => {
                // the counter's input range (frequency and period share it)
                range_cmds(t, f, &format!("{path}:VOLTage"));
                aperture_cmds(t, f, path);
            }
            Function::Sensor => {
                if lang == Language::Truevolt {
                    nplc_cmds(t, f, path);
                }
            }
            _ => {
                range_cmds(t, f, path);
                if model::has_nplc(f) {
                    nplc_cmds(t, f, path);
                    resolution_cmds(t, f, path);
                } else if lang == Language::Hp34401a && matches!(f, Function::Acv | Function::Aci) {
                    resolution_cmds(t, f, path);
                }
            }
        }
    }
    let function_pattern = if lang == Language::Truevolt { "[SENSe:]FUNCtion[:ON]" } else { "[SENSe:]FUNCtion" };
    t.add(
        function_pattern,
        "\"<function>\"",
        "Selects the function by name (\"VOLT:AC\", \"RES\", ...), with its own range and settings",
        h(|cx, a| {
            a.count(1, 1)?;
            let name = a.string(0)?;
            let f = function_by_name(name)?;
            cx.select(f)?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::quoted(model::function_name(cx.function())))
        }),
    );
}

/// A function from its name in a `FUNCtion` string: `VOLT`, `VOLTage:AC`, `CURR:DC`, `TEMP`.
pub fn function_by_name(name: &str) -> Result<Function> {
    let nodes: Vec<Node> = name.trim().trim_start_matches(':').split(':').map(|n| Node::new(n.trim())).collect();
    let header = Header::Compound(nodes);
    if Pattern::new("VOLTage[:DC]:RATio").matches(&header) != super::tree::Match::No {
        return Err(Error::with(code::COMMAND_PROTECTED, "feature not available on this model"));
    }
    model::FUNCTION_PATTERNS
        .iter()
        .find(|(p, _)| matches!(Pattern::new(p).matches(&header), super::tree::Match::Yes(_)))
        .map(|&(_, f)| f)
        .ok_or_else(|| Error::with(code::ILLEGAL_PARAMETER_VALUE, name.to_string()))
}

// ---------------------------------------------------------------------------------------------------------------
// measuring

/// `CONFigure:<function>`: the function, its range and resolution; the trigger and the math as CONFigure leaves
/// them on a Truevolt (one reading per READ?, the math off, the function's null off).
pub fn configure(cx: &mut Cx, f: Function, a: &Args) -> Result<()> {
    if cx.m.pending() {
        return Err(Error::new(code::NOT_WHILE_MEASURING));
    }
    let max = match f {
        Function::Cont | Function::Diode => 0,
        Function::Sensor => 4,
        _ => 2,
    };
    a.count(0, max)?;
    // its parameters are read before anything changes: a CONFigure the meter refuses leaves it as it was
    let (mut range, mut resolution) = (None, None);
    if f == Function::Sensor {
        let given = |i| a.get(i).filter(|p| !matches!(p, super::lex::Param::Chars(w) if param::word_is(w, "DEFault")));
        if let Some(p) = given(0) {
            set_transducer(cx, p)?;
        }
        if let Some(p) = given(1) {
            set_sensor_kind(cx, p)?;
        }
    } else {
        // the range: AUTO unless one is given (DEF is AUTO here); a counter's is its expected frequency
        range = a.num_opt(0, model::unit_of(f), &["AUTO"])?;
        resolution = a.num_opt(1, model::unit_of(f), &[])?;
        let auto = matches!(range, None | Some(Num::Def | Num::Word(_)));
        let counter = matches!(f, Function::Freq | Function::Period);
        if auto && !counter && matches!(resolution, Some(Num::Value(_))) {
            return Err(Error::new(code::RESOLUTION_WITH_AUTO_RANGE));
        }
    }
    cx.own_trigger()?;
    cx.m.trigger = TriggerSettings::default();
    cx.m.stats = false;
    cx.m.hp_math_on = false;
    cx.m.fun_mut(f).null = false;
    let s = cx.snap();
    if s.calc != Calculation::None {
        cx.apply(Change::Calc(Calculation::None))?;
    }
    if s.setup.limits.on {
        cx.apply(Change::Limits(Limits { on: false, ..s.setup.limits }))?;
    }
    if s.rel && s.setup.function == f {
        cx.apply(Change::Rel(false))?;
    }
    if f == Function::Sensor {
        return cx.select(f);
    }
    match f {
        Function::Freq | Function::Period => {
            if let Some(Num::Value(v)) = range {
                if f == Function::Freq {
                    cx.m.freq_range = v.abs();
                } else {
                    cx.m.period_range = v.abs();
                }
            }
            cx.m.fun_mut(f).range = Range::Auto;
        }
        Function::Cont | Function::Diode => {}
        _ => {
            let (r, e) = match range {
                None | Some(Num::Def) | Some(Num::Word(_)) => (Range::Auto, None),
                Some(n) => model::range_param(f, n),
            };
            cx.warn(e);
            cx.m.fun_mut(f).range = r;
            let rate = match resolution {
                None | Some(Num::Def) => model::default_rate(f),
                Some(Num::Min) => Rate::Slow,
                Some(Num::Max) => Rate::Fast,
                Some(Num::Value(v)) => {
                    let fs = match r {
                        Range::Index(i) => model::full_scale(f, i),
                        Range::Auto => return Err(Error::new(code::RESOLUTION_WITH_AUTO_RANGE)),
                    };
                    let (rate, e) = model::rate_for_resolution(f, v, fs);
                    cx.warn(e);
                    rate
                }
                Some(Num::Word(_)) => unreachable!("no words"),
            };
            cx.m.fun_mut(f).rate = Rate::fixed_for(f).unwrap_or(rate);
        }
    }
    if cx.function() == f {
        // the same function: its range and rate set as CONFigure gives them
        let own = *cx.m.fun(f);
        cx.apply(Change::Range(own.range))?;
        cx.take_rate(f, own.rate)?;
    } else {
        cx.select(f)?;
    }
    Ok(())
}

/// `READ?`: a new acquisition, its readings when it is done.
pub fn read(cx: &mut Cx) -> Result<Reply> {
    if cx.m.trigger.source == Source::Bus {
        return Err(Error::new(code::TRIGGER_DEADLOCK));
    }
    if cx.m.trigger.count.is_none() {
        return Err(Error::with(code::SETTINGS_CONFLICT, "READ? with an infinite trigger count"));
    }
    if cx.m.pending() {
        return Err(Error::new(code::INIT_IGNORED));
    }
    cx.arm()?;
    Ok(Reply::Wait(Wait::Read))
}

/// Adds the measuring commands.
pub fn measure(t: &mut Table<Handler>, lang: Language) {
    for (f, form) in CONF {
        let params = match f {
            Function::Cont | Function::Diode => "",
            Function::Sensor => {
                "[{FRTD|RTD|FTHermistor|THERmistor|TCouple|DEF}[,{<type>|DEF}[,1[,{<resolution>|DEF}]]]]"
            }
            _ => "[{<range>|AUTO|MIN|MAX|DEF}[,{<resolution>|MIN|MAX|DEF}]]",
        };
        t.add(
            &format!("CONFigure:{form}"),
            params,
            "Sets up a measurement: the function, range and resolution; one reading per READ?, the math off",
            h(move |cx, a| configure(cx, f, a).map(|_| Reply::Done)),
            None,
        );
        t.add(
            &format!("MEASure:{form}"),
            params,
            "CONFigure, then READ?",
            None,
            h(move |cx, a| {
                configure(cx, f, a)?;
                read(cx)
            }),
        );
    }
    t.add(
        "CONFigure",
        "",
        "The function, range and resolution set up: \"VOLT +1.00000000E+01,+1.00000000E-04\"",
        None,
        h(|cx, a| {
            a.none()?;
            let s = cx.snap();
            text(cx.m.conf_text(&s))
        }),
    );
    add_unavailable(t, "CONFigure[:VOLTage][:DC]:RATio", "DC voltage ratio (the meter has no reference input)");
    add_unavailable(t, "MEASure[:VOLTage][:DC]:RATio", "DC voltage ratio (the meter has no reference input)");
    t.add(
        "INITiate[:IMMediate]",
        "",
        "Starts an acquisition into the reading memory: trigger count x sample count readings",
        h(|cx, a| {
            a.none()?;
            if cx.m.pending() {
                return Err(Error::new(code::INIT_IGNORED));
            }
            cx.arm()?;
            done()
        }),
        None,
    );
    t.add(
        "READ",
        "",
        "INITiate, then FETCh?",
        None,
        h(|cx, a| {
            a.none()?;
            read(cx)
        }),
    );
    t.add(
        "FETCh",
        "",
        "The readings of the last acquisition, when it is done",
        None,
        h(|cx, a| {
            a.none()?;
            if cx.m.acq.is_none() {
                return Err(Error::new(code::DATA_STALE));
            }
            Ok(Reply::Wait(Wait::Fetch))
        }),
    );
    t.add(
        "ABORt",
        "",
        "Stops the acquisition; the trigger system idles",
        h(|cx, a| {
            a.none()?;
            cx.own_trigger()?;
            cx.abort()?;
            done()
        }),
        None,
    );
    let _ = lang;
}

// ---------------------------------------------------------------------------------------------------------------
// triggering

/// Adds the trigger and sample commands.
pub fn trigger(t: &mut Table<Handler>, lang: Language) {
    t.add(
        "TRIGger:SOURce",
        "{IMMediate|BUS|EXTernal}",
        "Where a trigger comes from: at once, or *TRG",
        h(|cx, a| {
            a.count(1, 1)?;
            let s = a.choice(
                0,
                &[
                    ("IMMediate", Some(Source::Immediate)),
                    ("BUS", Some(Source::Bus)),
                    ("EXTernal", None),
                    ("INTernal", None),
                ],
            )?;
            match s {
                Some(s) => {
                    cx.m.trigger.source = s;
                    done()
                }
                None => Err(Error::with(code::HARDWARE_MISSING, "no external or level trigger")),
            }
        }),
        h(|cx, a| {
            a.none()?;
            text(cx.m.trigger.source.name())
        }),
    );
    t.add(
        "TRIGger:COUNt",
        "{<count>|MIN|MAX|DEF|INFinity}",
        "Triggers an acquisition takes (INFinity: until ABORt)",
        h(|cx, a| {
            a.count(1, 1)?;
            let n = a.num(0, "", &["INFinity", "INFinite"])?;
            cx.m.trigger.count = match n {
                Num::Word(_) => None,
                Num::Min | Num::Def => Some(1),
                Num::Max => Some(MAX_TRIGGERS as u32),
                Num::Value(v) => {
                    let v = v.round();
                    if v >= 9.9e37 {
                        None
                    } else if !(1.0..=MAX_TRIGGERS as f64).contains(&v) {
                        return Err(Error::new(code::DATA_OUT_OF_RANGE));
                    } else {
                        Some(v as u32)
                    }
                }
            };
            done()
        }),
        h(|cx, a| {
            let v = match query_word(a)? {
                Some(Num::Min) | Some(Num::Def) => 1.0,
                Some(Num::Max) => MAX_TRIGGERS as f64,
                _ => cx.m.trigger.count.map_or(format::OVERLOAD, f64::from),
            };
            text(format::nr3(v))
        }),
    );
    t.add(
        "TRIGger:DELay",
        "{<seconds>|MIN|MAX|DEF}",
        "Delay from a trigger to its first reading (automatic delay off)",
        h(|cx, a| {
            a.count(1, 1)?;
            match a.num(0, "S", &[])? {
                Num::Def => cx.m.trigger.delay = None,
                n => {
                    let (v, e) = param::clipped(n, 0.0, MAX_DELAY_S, 0.0);
                    cx.warn(e);
                    cx.m.trigger.delay = Some(v);
                }
            }
            done()
        }),
        h(|cx, a| {
            let v = match query_word(a)? {
                Some(Num::Min) | Some(Num::Def) => 0.0,
                Some(Num::Max) => MAX_DELAY_S,
                _ => cx.m.trigger.delay.unwrap_or(0.0),
            };
            text(format::nr3(v))
        }),
    );
    t.add(
        "TRIGger:DELay:AUTO",
        "{OFF|ON}",
        "Automatic trigger delay: the meter settles a change on its own",
        h(|cx, a| {
            a.count(1, 1)?;
            cx.m.trigger.delay = if a.boolean(0)? { None } else { Some(cx.m.trigger.delay.unwrap_or(0.0)) };
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::boolean(cx.m.trigger.delay.is_none()))
        }),
    );
    t.add(
        "SAMPle:COUNt",
        "{<count>|MIN|MAX|DEF}",
        "Readings each trigger takes",
        h(|cx, a| {
            a.count(1, 1)?;
            cx.m.trigger.samples = a.integer(0, 1, MAX_SAMPLES, 1)? as u32;
            done()
        }),
        h(|cx, a| {
            let v = match query_word(a)? {
                Some(Num::Min) | Some(Num::Def) => 1,
                Some(Num::Max) => MAX_SAMPLES,
                _ => i64::from(cx.m.trigger.samples),
            };
            text(format::nr1(v))
        }),
    );
    if lang == Language::Truevolt {
        t.add(
            "TRIGger:SLOPe",
            "{POSitive|NEGative}",
            "The edge of an external trigger (kept: the meter has no trigger input)",
            h(|cx, a| {
                a.count(1, 1)?;
                cx.m.trigger.slope_negative = a.choice(0, &[("POSitive", false), ("NEGative", true)])?;
                done()
            }),
            h(|cx, a| {
                a.none()?;
                text(if cx.m.trigger.slope_negative { "NEG" } else { "POS" })
            }),
        );
        t.add(
            "SAMPle:SOURce",
            "{IMMediate|TIMer}",
            "How readings after a trigger are paced: one after the other (a sample timer is not available)",
            h(|_, a| {
                a.count(1, 1)?;
                if a.choice(0, &[("IMMediate", true), ("TIMer", false)])? {
                    done()
                } else {
                    Err(Error::with(code::COMMAND_PROTECTED, "feature not available on this model"))
                }
            }),
            h(|_, a| {
                a.none()?;
                text("IMM")
            }),
        );
        add_unavailable(t, "SAMPle:TIMer", "Sample timer");
        add_unavailable(t, "SAMPle:COUNt:PRETrigger", "Pretrigger samples");
        add_unavailable(t, "TRIGger:LEVel", "Level trigger");
        t.add(
            "OUTPut:TRIGger:SLOPe",
            "{POSitive|NEGative}",
            "Not available: no VM Comp output (-241)",
            missing("no VM Comp output"),
            missing("no VM Comp output"),
        );
    }
}

// ---------------------------------------------------------------------------------------------------------------
// temperature

/// `TEMPerature:TRANsducer:TYPE`: an RTD or a thermistor on two wires or four (FRTD, FTHermistor: the sense pair as
/// well), or a thermocouple.
pub fn set_transducer(cx: &mut Cx, p: &super::lex::Param) -> Result<()> {
    use opendm858_hal::dm858::sensor::SensorType as T;
    let (t, four_wire) = param::choice(
        p,
        &[
            ("FRTD", (T::Rtd, Some(true))),
            ("RTD", (T::Rtd, Some(false))),
            ("FTHermistor", (T::Thermistor, Some(true))),
            ("THERmistor", (T::Thermistor, Some(false))),
            ("TCouple", (T::TcK, None)),
        ],
    )?;
    let t = if t == T::TcK { cx.m.tc_type } else { t };
    let params = cx.snap().setup.sensor_params;
    if let Some(four_wire) = four_wire.filter(|w| *w != params.four_wire) {
        cx.apply(Change::SensorParams(crate::core::sensor::SensorParams { four_wire, ..params }))?;
    }
    if cx.snap().setup.sensor != t {
        cx.apply(Change::Sensor(t))?;
    }
    Ok(())
}

/// `CONFigure:TEMPerature`'s type, as the transducer takes it: a thermocouple's letter, an RTD's alpha (85, 91, 92:
/// 85 keeps a 385 curve, IEC 60751 unless DIN 43760 is chosen), a thermistor's resistance at 25 C (a YSI curve's).
fn set_sensor_kind(cx: &mut Cx, p: &super::lex::Param) -> Result<()> {
    use opendm858_hal::dm858::sensor::{RtdCurve, SensorType as T, ThermistorCurve};
    let params = cx.snap().setup.sensor_params;
    let wrong = || Error::with(code::ILLEGAL_PARAMETER_VALUE, "not a type of this transducer");
    let figure = match p {
        super::lex::Param::Number { value, suffix: None } => *value,
        _ => f64::NAN,
    };
    let next = match cx.snap().setup.sensor {
        t if t.is_tc() => return set_tc_type(cx, p),
        T::Rtd => {
            let rtd_curve = match figure {
                85.0 if params.rtd_curve == RtdCurve::Din43760 => RtdCurve::Din43760,
                85.0 => RtdCurve::Iec60751,
                91.0 => RtdCurve::Us3911,
                92.0 => RtdCurve::Its3926,
                _ => return Err(wrong()),
            };
            crate::core::sensor::SensorParams { rtd_curve, ..params }
        }
        T::Thermistor => {
            let curve = ThermistorCurve::by_r25(figure).ok_or_else(wrong)?;
            crate::core::sensor::SensorParams { ntc_curve: Some(curve), ..params }
        }
        _ => return Err(wrong()),
    };
    if next != params {
        cx.apply(Change::SensorParams(next))?;
    }
    Ok(())
}

/// `TEMPerature:TRANsducer:TCouple:TYPE`: the thermocouple's letter.
pub fn set_tc_type(cx: &mut Cx, p: &super::lex::Param) -> Result<()> {
    use opendm858_hal::dm858::sensor::SensorType as T;
    let t = param::choice(
        p,
        &[
            ("B", T::TcB),
            ("E", T::TcE),
            ("J", T::TcJ),
            ("K", T::TcK),
            ("N", T::TcN),
            ("R", T::TcR),
            ("S", T::TcS),
            ("T", T::TcT),
        ],
    )?;
    cx.m.tc_type = t;
    let now = cx.snap().setup.sensor;
    if now.is_tc() && now != t {
        cx.apply(Change::Sensor(t))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// the status registers

/// Adds `STATus`; the 34401A has only the questionable register.
pub fn status(t: &mut Table<Handler>, lang: Language) {
    let reg = |path: &'static str, oper: bool| {
        let cond = h(move |cx, a| {
            a.none()?;
            let v = if oper {
                // the trigger system as it is now, not as the last look found it
                let s = cx.snap();
                let span = cx.core().memory().span();
                let fresh = super::exec::trigger_conditions(cx.m, &s, span);
                let mask = super::status::oper::MEASURING
                    | super::status::oper::WAITING_FOR_TRIGGER
                    | super::status::oper::MEMORY_THRESHOLD;
                (cx.m.conditions.oper & !mask) | fresh
            } else {
                cx.m.conditions.ques
            };
            text(format::nr1(i64::from(v)))
        });
        let enable_set = h(move |cx, a| {
            a.count(1, 1)?;
            let v = a.integer(0, 0, 65535, 0)? as u16;
            if oper {
                cx.regs.oper_enable = v;
            } else {
                cx.regs.ques_enable = v;
            }
            done()
        });
        let enable_q = h(move |cx, a| {
            a.none()?;
            text(format::nr1(i64::from(if oper { cx.regs.oper_enable } else { cx.regs.ques_enable })))
        });
        let event = h(move |cx, a| {
            a.none()?;
            let v =
                if oper { std::mem::take(&mut cx.regs.oper_event) } else { std::mem::take(&mut cx.regs.ques_event) };
            text(format::nr1(i64::from(v)))
        });
        (path, cond, enable_set, enable_q, event)
    };
    let mut regs = vec![reg("STATus:QUEStionable", false)];
    if lang == Language::Truevolt {
        regs.push(reg("STATus:OPERation", true));
    }
    for (path, cond, enable_set, enable_q, event) in regs {
        t.add(&format!("{path}:CONDition"), "", "The condition register: what holds now", None, cond);
        t.add(&format!("{path}:ENABle"), "<enable_value>", "Which events reach the Status Byte", enable_set, enable_q);
        t.add(&format!("{path}[:EVENt]"), "", "The event register, read and cleared", None, event);
    }
    t.add(
        "STATus:PRESet",
        "",
        "Clears the questionable and operation enable registers",
        h(|cx, a| {
            a.none()?;
            cx.regs.preset();
            done()
        }),
        None,
    );
}

// ---------------------------------------------------------------------------------------------------------------
// IEEE 488.2 and the system basics

/// `*RST`: the meter as a Truevolt's factory reset leaves it (DC volts, autorange, 10 PLC and the rest), the reading
/// memory empty; the status, the error queue and the dBm reference stay.
pub fn reset(cx: &mut Cx) -> Result<()> {
    cx.own_trigger()?;
    cx.abort()?;
    cx.m.trigger = TriggerSettings::default();
    cx.m.per_fn = Function::ALL.map(FnSettings::default_for);
    cx.m.acq = None;
    cx.m.stats = false;
    cx.m.real = false;
    cx.m.swapped = false;
    cx.m.image = Default::default();
    cx.m.threshold = 1;
    cx.m.range_once = None;
    cx.m.data2_cleared = None;
    cx.m.freq_range = 20.0;
    cx.m.period_range = 0.05;
    cx.m.scale_fn = None;
    cx.m.smoothing = 10;
    cx.m.hp_math = Default::default();
    cx.m.hp_math_on = false;
    cx.m.hp_feed = true;
    cx.m.armed_config = None;
    let s = cx.snap();
    if s.setup.function != Function::Dcv {
        cx.apply(Change::Function(Function::Dcv))?;
    }
    cx.apply(Change::Range(Range::Auto))?;
    cx.apply(Change::Rate(model::default_rate(Function::Dcv)))?;
    cx.apply(Change::Calc(Calculation::None))?;
    cx.apply(Change::Rel(false))?;
    cx.apply(Change::Reference(None))?;
    cx.apply(Change::DbRef(0.0))?;
    cx.apply(Change::Limits(Limits { on: false, lo: 0.0, hi: 0.0 }))?;
    cx.apply(Change::Filter(FilterSpec::default()))?;
    cx.apply(Change::InputZ(Default::default()))?;
    cx.apply(Change::Chop(true))?;
    cx.apply(Change::TempUnit(TempUnit::C))?;
    cx.apply(Change::Display(true))?;
    cx.call(Command::ClearStats)
}

/// `*IDN?`: maker, model, serial, firmware.
pub fn identify(cx: &Cx) -> String {
    let id = cx.inst.identity();
    let clean = |s: &str| s.replace([',', ';', '\n', '"'], " ");
    if cx.m.idn_hp {
        format!("HEWLETT-PACKARD,34401A,{},{}", clean(&id.serial), clean(&id.firmware))
    } else {
        format!("{},{},{},{}", clean(&id.manufacturer), clean(&id.model), clean(&id.serial), clean(&id.firmware))
    }
}

/// The self-test: the front end answers.
fn self_test(cx: &mut Cx) -> Result<Reply> {
    match cx.snap().fault {
        None => text("+0"),
        Some(f) => {
            cx.regs.push(Error::with(code::HARDWARE, f.to_string()));
            text("+1")
        }
    }
}

/// Adds the IEEE 488.2 common commands.
pub fn ieee488(t: &mut Table<Handler>, lang: Language) {
    t.add(
        "*CLS",
        "",
        "Clears the event registers and the error queue",
        h(|cx, a| {
            a.none()?;
            cx.regs.clear();
            cx.m.opc.remove(&cx.session);
            done()
        }),
        None,
    );
    t.add(
        "*ESE",
        "<enable_value>",
        "Which standard events reach the Status Byte",
        h(|cx, a| {
            a.count(1, 1)?;
            cx.regs.ese = a.integer(0, 0, 255, 0)? as u8;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::nr1(i64::from(cx.regs.ese)))
        }),
    );
    t.add(
        "*ESR",
        "",
        "The Standard Event Status Register, read and cleared",
        None,
        h(|cx, a| {
            a.none()?;
            text(format::nr1(i64::from(cx.regs.take_esr())))
        }),
    );
    t.add(
        "*IDN",
        "",
        "Maker, model, serial number, firmware",
        None,
        h(|cx, a| {
            a.none()?;
            text(identify(cx))
        }),
    );
    t.add(
        "*OPC",
        "",
        "Operation complete: sets the event bit (*OPC) or answers 1 (*OPC?) when the acquisition is done",
        h(|cx, a| {
            a.none()?;
            if cx.m.pending() {
                cx.m.opc.insert(cx.session);
            } else {
                cx.regs.esr |= esr::OPC;
            }
            done()
        }),
        h(|cx, a| {
            a.none()?;
            Ok(if cx.m.pending() { Reply::Wait(Wait::OpcQuery) } else { Reply::Text("1".into()) })
        }),
    );
    t.add(
        "*PSC",
        "{0|1}",
        "Power-on status clear",
        h(|cx, a| {
            a.count(1, 1)?;
            cx.m.psc = a.boolean(0)?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::boolean(cx.m.psc))
        }),
    );
    t.add(
        "*RST",
        "",
        "Factory reset of the measurement settings",
        h(|cx, a| {
            a.none()?;
            reset(cx)?;
            done()
        }),
        None,
    );
    t.add(
        "*SRE",
        "<enable_value>",
        "Which Status Byte bits request service",
        h(|cx, a| {
            a.count(1, 1)?;
            cx.regs.sre = (a.integer(0, 0, 255, 0)? as u8) & !super::status::stb::MSS;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::nr1(i64::from(cx.regs.sre)))
        }),
    );
    t.add(
        "*STB",
        "",
        "The Status Byte",
        None,
        h(|cx, a| {
            a.none()?;
            text(format::nr1(i64::from(cx.regs.stb(cx.answered))))
        }),
    );
    t.add(
        "*TRG",
        "",
        "A bus trigger (TRIGger:SOURce BUS)",
        h(|cx, a| {
            a.none()?;
            bus_trigger(cx.m, cx.inst)?;
            done()
        }),
        None,
    );
    t.add(
        "*TST",
        "",
        "Self-test: +0 when the front end answers",
        None,
        h(|cx, a| {
            a.none()?;
            self_test(cx)
        }),
    );
    t.add(
        "*WAI",
        "",
        "Waits until the acquisition is done",
        h(|cx, a| {
            a.none()?;
            Ok(if cx.m.pending() { Reply::Wait(Wait::Wai) } else { Reply::Done })
        }),
        None,
    );
    if lang == Language::Truevolt {
        t.add(
            "*OPT",
            "",
            "Installed options: none",
            None,
            h(|_, a| {
                a.none()?;
                text("0")
            }),
        );
        t.add(
            "TEST:ALL",
            "",
            "Self-test, as *TST?",
            None,
            h(|cx, a| {
                a.none()?;
                self_test(cx)
            }),
        );
        for p in ["*LRN", "*SAV", "*RCL", "*CAL"] {
            add_unavailable(t, p, "State storage and calibration");
        }
    }
}

/// Adds the system commands both languages have.
pub fn system(t: &mut Table<Handler>, lang: Language) {
    t.add(
        "SYSTem:ERRor[:NEXT]",
        "",
        "The oldest error of this session, taken off its queue",
        None,
        h(|cx, a| {
            a.none()?;
            text(cx.regs.next_error().response())
        }),
    );
    t.add(
        "SYSTem:VERSion",
        "",
        "The SCPI version the language follows",
        None,
        h(move |_, a| {
            a.none()?;
            text(if lang == Language::Truevolt { "1994.0" } else { "1991.0" })
        }),
    );
    t.add(
        "SYSTem:BEEPer[:IMMediate]",
        "",
        "One beep",
        h(|cx, a| {
            a.none()?;
            cx.inst.beep();
            done()
        }),
        None,
    );
    t.add(
        "SYSTem:BEEPer:STATe",
        "{OFF|ON}",
        "The beeper on or off",
        h(|cx, a| {
            a.count(1, 1)?;
            let on = a.boolean(0)?;
            cx.apply(Change::Beeper(on))?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::boolean(cx.inst.owned().beeper))
        }),
    );
    t.add(
        "SYSTem:LOCal",
        "",
        "Hands the meter back to its front panel",
        h(|cx, a| {
            a.none()?;
            cx.after.push(After::Local);
            done()
        }),
        None,
    );
    if lang == Language::Hp34401a {
        t.add(
            "SYSTem:REMote",
            "",
            "The meter under the program, LOCAL on the panel still",
            h(|cx, a| {
                a.none()?;
                cx.after.push(After::Remote);
                done()
            }),
            None,
        );
        t.add(
            "SYSTem:RWLock",
            "",
            "The meter under the program, LOCAL locked out",
            h(|cx, a| {
                a.none()?;
                cx.after.push(After::Lockout);
                done()
            }),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn functions_by_their_names() {
        assert_eq!(function_by_name("VOLT").unwrap(), Function::Dcv);
        assert_eq!(function_by_name("volt:dc").unwrap(), Function::Dcv);
        assert_eq!(function_by_name("VOLTage:AC").unwrap(), Function::Acv);
        assert_eq!(function_by_name("CURR").unwrap(), Function::Dci);
        assert_eq!(function_by_name("CURRent:AC").unwrap(), Function::Aci);
        assert_eq!(function_by_name("RES").unwrap(), Function::Ohm2);
        assert_eq!(function_by_name("FRESistance").unwrap(), Function::Ohm4);
        assert_eq!(function_by_name("TEMP").unwrap(), Function::Sensor);
        assert_eq!(function_by_name("DIOD").unwrap(), Function::Diode);
        assert_eq!(function_by_name("VOLT:DC:RAT").unwrap_err().code, code::COMMAND_PROTECTED);
        assert_eq!(function_by_name("VOLTS").unwrap_err().code, code::ILLEGAL_PARAMETER_VALUE);
    }
}
