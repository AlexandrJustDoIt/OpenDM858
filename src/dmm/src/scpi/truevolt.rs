// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The Truevolt language: Keysight's 34460A/61A/65A/70A command set, which the DM858's own guide follows, on this
//! meter's hardware.
//!
//! A command the meter cannot carry out - it lacks the hardware (an external trigger input, the VM Comp output, GPIB)
//! or the feature (state files, a sample timer, the histogram and the trend chart over SCPI) - answers with an error,
//! never quietly: -241 "Hardware missing", or -203 "Command protected; feature not available on this model" as a
//! Truevolt answers for a feature its model lacks. The LAN settings are read here and set on the meter's Network page.

use crate::core::config::{FilterKind, FilterSpec};
use crate::core::instrument::Command;
use crate::core::limits::Limits;
use crate::core::math::{self, Calculation};
use crate::core::sensor::SensorParams;
use crate::settings::{Function, InputZ, Range};

use super::common::{self, add_unavailable, done, missing, set_tc_type, set_transducer, text, unavailable, SENSE};
use super::error::{code, Error, Result};
use super::exec::{h, Cx, Handler, Reply, Wait};
use super::format;
use super::instrument::{Change, ImageFormat, TempUnit};
use super::lex::Param;
use super::model::{self, Language, Secondary, MEMORY};
use super::param::{self, Args, Num};
use super::tree::Table;

/// The Truevolt table.
pub fn table() -> Table<Handler> {
    let mut t = Table::new();
    common::ieee488(&mut t, Language::Truevolt);
    common::measure(&mut t, Language::Truevolt);
    common::trigger(&mut t, Language::Truevolt);
    common::sense(&mut t, Language::Truevolt);
    common::status(&mut t, Language::Truevolt);
    common::system(&mut t, Language::Truevolt);
    sense(&mut t);
    temperature(&mut t);
    calculate(&mut t);
    data(&mut t);
    output(&mut t);
    system(&mut t);
    unavailable_features(&mut t);
    help(&mut t);
    t
}

// ---------------------------------------------------------------------------------------------------------------
// each function's null, secondary, autozero, input impedance, bandwidth, terminals

/// The null of `f` on or off: the present function's REL now, another's kept.
fn set_null(cx: &mut Cx, f: Function, on: bool) -> Result<()> {
    let own = *cx.m.fun(f);
    cx.m.fun_mut(f).null = on;
    if cx.function() != f {
        return Ok(());
    }
    if on {
        cx.apply(Change::Reference(if own.null_auto { None } else { Some(own.null_value) }))?;
        cx.apply(Change::Rel(true))
    } else {
        cx.apply(Change::Rel(false))
    }
}

fn sense(t: &mut Table<Handler>) {
    for (f, path) in SENSE {
        t.add(
            &format!("{path}:NULL[:STATe]"),
            "{OFF|ON}",
            "The function's null (REL): its value taken off every reading",
            h(move |cx, a| {
                a.count(1, 1)?;
                let on = a.boolean(0)?;
                set_null(cx, f, on)?;
                done()
            }),
            h(move |cx, a| {
                a.none()?;
                text(format::boolean(cx.m.fun(f).null))
            }),
        );
        t.add(
            &format!("{path}:NULL:VALue"),
            "{<value>|MIN|MAX|DEF}",
            "The null value (null value auto off)",
            h(move |cx, a| {
                a.count(1, 1)?;
                let top = model::range_count(f).checked_sub(1).map_or(1e3, |i| model::full_scale(f, i as u8)) * 1.2;
                let n = a.num(0, model::unit_of(f), &[])?;
                let (v, e) = param::clipped(n, -top, top, 0.0);
                cx.warn(e);
                let s = cx.snap();
                let e = cx.m.fun_mut(f);
                e.null_value = v;
                e.null_auto = false;
                if s.setup.function == f && s.rel {
                    cx.apply(Change::Reference(Some(v)))?;
                }
                done()
            }),
            h(move |cx, a| {
                a.count(0, 1)?;
                text(format::nr3(cx.m.fun(f).null_value))
            }),
        );
        t.add(
            &format!("{path}:NULL:VALue:AUTO"),
            "{OFF|ON}",
            "The null value taken from the reading on show when the null goes on",
            h(move |cx, a| {
                a.count(1, 1)?;
                cx.m.fun_mut(f).null_auto = a.boolean(0)?;
                done()
            }),
            h(move |cx, a| {
                a.none()?;
                text(format::boolean(cx.m.fun(f).null_auto))
            }),
        );
        let secondaries: &'static [(&'static str, Secondary)] = if f == Function::Sensor {
            &[("OFF", Secondary::Off), ("CALCulate:DATA", Secondary::CalcData), ("SENSe:DATA", Secondary::SenseData)]
        } else {
            &[("OFF", Secondary::Off), ("CALCulate:DATA", Secondary::CalcData)]
        };
        t.add(
            &format!("{path}:SECondary"),
            if f == Function::Sensor {
                "{\"OFF\"|\"CALCulate:DATA\"|\"SENSe:DATA\"}"
            } else {
                "{\"OFF\"|\"CALCulate:DATA\"}"
            },
            "The secondary value DATA2? gives: the reading before the math, or the sensor's own value",
            h(move |cx, a| {
                a.count(1, 1)?;
                let name = match a.req(0)? {
                    Param::Str(s) => s.clone(),
                    Param::Chars(c) => c.clone(),
                    p => return Err(param::choice::<u8>(p, &[]).unwrap_err()),
                };
                let nodes: Vec<super::lex::Node> = name.split(':').map(|n| super::lex::Node::new(n.trim())).collect();
                let header = super::lex::Header::Compound(nodes);
                let s = secondaries
                    .iter()
                    .find(|(p, _)| matches!(super::tree::Pattern::new(p).matches(&header), super::tree::Match::Yes(_)))
                    .map(|&(_, s)| s)
                    .ok_or_else(|| Error::with(code::ILLEGAL_PARAMETER_VALUE, name.clone()))?;
                cx.m.fun_mut(f).secondary = s;
                done()
            }),
            h(move |cx, a| {
                a.none()?;
                text(format::quoted(cx.m.fun(f).secondary.name()))
            }),
        );
        if matches!(f, Function::Dcv | Function::Dci | Function::Ohm2 | Function::Sensor) {
            t.add(
                &format!("{path}:ZERO:AUTO"),
                "{OFF|ON}",
                "Autozero: the converter's input chopper (shared by every function)",
                h(|cx, a| {
                    a.count(1, 1)?;
                    if matches!(a.get(0), Some(Param::Chars(w)) if param::word_is(w, "ONCE")) {
                        return Err(Error::with(code::ILLEGAL_PARAMETER_VALUE, "ONCE"));
                    }
                    let on = a.boolean(0)?;
                    cx.apply(Change::Chop(on))?;
                    done()
                }),
                h(|cx, a| {
                    a.none()?;
                    text(format::boolean(cx.snap().setup.chop))
                }),
            );
        }
        if matches!(f, Function::Acv | Function::Aci) {
            t.add(
                &format!("{path}:BANDwidth"),
                "{<filter>|MIN|MAX|DEF}",
                "The AC filter: 20 Hz (a slower one is not available)",
                h(|cx, a| {
                    a.count(1, 1)?;
                    if let Num::Value(v) = a.num(0, "HZ", &[])? {
                        if v < 20.0 {
                            cx.warn(Some(Error::with(code::DATA_OUT_OF_RANGE, "value clipped to lower limit")));
                        }
                    }
                    done()
                }),
                h(|_, a| {
                    a.count(0, 1)?;
                    text(format::nr3(20.0))
                }),
            );
            let _ = f;
        }
        if matches!(f, Function::Dci | Function::Aci) {
            t.add(
                &format!("{path}:TERMinals"),
                "{3|10}",
                "The current terminals: 10 selects the 10 A range, 3 the ranges up to 3 A",
                h(move |cx, a| {
                    a.count(1, 1)?;
                    let n = a.integer(0, 3, 10, 3)?;
                    let top = (model::range_count(f) - 1) as u8;
                    let r = match n {
                        10 => Range::Index(top),
                        3 => {
                            let r = cx.m.fun(f).range;
                            if r == Range::Index(top) {
                                Range::Auto
                            } else {
                                r
                            }
                        }
                        _ => return Err(Error::new(code::ILLEGAL_PARAMETER_VALUE)),
                    };
                    common::set_range(cx, f, r)?;
                    done()
                }),
                h(move |cx, a| {
                    a.none()?;
                    let top = (model::range_count(f) - 1) as u8;
                    let on_ten = cx.m.fun(f).range == Range::Index(top) && model::full_scale(f, top) >= 10.0;
                    text(format::nr1(if on_ten { 10 } else { 3 }))
                }),
            );
        }
        if matches!(f, Function::Freq | Function::Period) {
            t.add(
                &format!("{path}:RANGe:LOWer"),
                "{<freq>|MIN|MAX|DEF}",
                "The lowest frequency expected (kept; the counter's gate decides what it reads)",
                h(|cx, a| {
                    a.count(1, 1)?;
                    let (v, e) = param::clipped(a.num(0, "HZ", &[])?, 3.0, 300e3, 20.0);
                    cx.warn(e);
                    cx.m.freq_lower = v;
                    done()
                }),
                h(|cx, a| {
                    a.count(0, 1)?;
                    text(format::nr3(cx.m.freq_lower))
                }),
            );
            t.add(
                &format!("{path}:TIMeout:AUTO"),
                "{OFF|ON}",
                "Automatic timeout of a measurement without signal (kept)",
                h(|cx, a| {
                    a.count(1, 1)?;
                    cx.m.freq_timeout_auto = a.boolean(0)?;
                    done()
                }),
                h(|cx, a| {
                    a.none()?;
                    text(format::boolean(cx.m.freq_timeout_auto))
                }),
            );
        }
        if matches!(f, Function::Dcv | Function::Dci | Function::Ohm2 | Function::Ohm4 | Function::Sensor) {
            add_unavailable(t, &format!("{path}:APERture"), "Integration time in seconds (34465A/70A)");
            add_unavailable(t, &format!("{path}:APERture:ENABled"), "Integration time in seconds (34465A/70A)");
        }
        if matches!(f, Function::Ohm2 | Function::Ohm4) {
            add_unavailable(t, &format!("{path}:OCOMpensated"), "Offset-compensated ohms");
            add_unavailable(t, &format!("{path}:POWer:LIMit[:STATe]"), "Low-power ohms");
        }
    }
    t.add(
        "[SENSe:]VOLTage[:DC]:IMPedance:AUTO",
        "{OFF|ON}",
        "DC volts input impedance: ON is >10 GOhm on the 100 mV and 1 V ranges, OFF 10 MOhm",
        h(|cx, a| {
            a.count(1, 1)?;
            let on = a.boolean(0)?;
            cx.apply(Change::InputZ(if on { InputZ::High } else { InputZ::Divider }))?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::boolean(cx.snap().setup.input_z == InputZ::High))
        }),
    );
    add_unavailable(t, "[SENSe:]VOLTage[:DC]:RATio:SECondary", "DC voltage ratio");
    add_unavailable(t, "[SENSe:]CURRent:SWITch:MODE", "Current switch mode (34465A/70A)");
    t.add(
        "[SENSe:]DATA2",
        "",
        "The secondary value of the last reading",
        None,
        h(|cx, a| {
            a.none()?;
            let s = cx.snap();
            let f = s.setup.function;
            let Some(r) = s.last.filter(|r| cx.m.data2_cleared.is_none_or(|c| r.seq > c)) else {
                return text(format::nr3(format::NO_DATA));
            };
            let v = match cx.m.fun(f).secondary {
                Secondary::Off => format::NO_DATA,
                Secondary::CalcData => format::reading_value(r.value, r.status),
                Secondary::SenseData => s.sensor_raw.unwrap_or(format::NO_DATA),
            };
            text(format::nr3(v))
        }),
    );
    t.add(
        "[SENSe:]DATA2:CLEar[:IMMediate]",
        "",
        "Clears the secondary value",
        h(|cx, a| {
            a.none()?;
            cx.m.data2_cleared = Some(cx.snap().last.map_or(0, |r| r.seq));
            done()
        }),
        None,
    );
}

// ---------------------------------------------------------------------------------------------------------------
// temperature

fn temperature(t: &mut Table<Handler>) {
    let tr = "[SENSe:]TEMPerature:TRANsducer";
    t.add(
        &format!("{tr}:TYPE"),
        "{FRTD|RTD|FTHermistor|THERmistor|TCouple}",
        "The temperature sensor: an RTD or a thermistor on four wires (FRTD, FTHermistor) or two, or a thermocouple",
        h(|cx, a| {
            a.count(1, 1)?;
            set_transducer(cx, a.req(0)?)?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            let s = cx.snap().setup;
            text(model::temperature_names(s.sensor, &s.sensor_params).0)
        }),
    );
    t.add(
        &format!("{tr}:USER:UNIT"),
        "",
        "The unit of a user's sensor's readings, as typed on the meter (\"\" while the type is not USER)",
        None,
        h(|cx, a| {
            a.none()?;
            let s = cx.snap().setup;
            let user = s.sensor == opendm858_hal::dm858::sensor::SensorType::User;
            text(format::quoted(if user { s.sensor_params.user_unit.as_str() } else { "" }))
        }),
    );
    t.add(
        &format!("{tr}:TCouple:TYPE"),
        "{B|E|J|K|N|R|S|T}",
        "The thermocouple type",
        h(|cx, a| {
            a.count(1, 1)?;
            set_tc_type(cx, a.req(0)?)?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            let s = cx.snap().setup;
            let t = if s.sensor.is_tc() { s.sensor } else { cx.m.tc_type };
            text(model::temperature_names(t, &s.sensor_params).1)
        }),
    );
    for kind in ["FRTD", "RTD"] {
        t.add(
            &format!("{tr}:{kind}:RESistance[:REFerence]"),
            "{<reference>|MIN|MAX|DEF}",
            "The RTD's resistance at 0 C (R0)",
            h(|cx, a| {
                a.count(1, 1)?;
                let (r0, e) = param::clipped(a.num(0, "OHM", &[])?, 49.0, 2100.0, 100.0);
                cx.warn(e);
                let p = cx.snap().setup.sensor_params;
                cx.apply(Change::SensorParams(SensorParams { rtd_r0: r0, ..p }))?;
                done()
            }),
            h(|cx, a| {
                let v = match a.num_opt(0, "", &[])? {
                    Some(Num::Min) => 49.0,
                    Some(Num::Max) => 2100.0,
                    Some(Num::Def) => 100.0,
                    _ => cx.snap().setup.sensor_params.rtd_r0,
                };
                text(format::nr3(v))
            }),
        );
        add_unavailable(t, &format!("{tr}:{kind}:OCOMpensated"), "Offset-compensated RTD");
        add_unavailable(t, &format!("{tr}:{kind}:POWer:LIMit[:STATe]"), "Low-power RTD");
    }
    for kind in ["FTHermistor", "THERmistor"] {
        add_unavailable(t, &format!("{tr}:{kind}:POWer:LIMit[:STATe]"), "Low-power thermistor");
    }
    t.add(
        &format!("{tr}:TCouple:RJUNction:TYPE"),
        "{INTernal|FIXed}",
        "The thermocouple's reference junction: the meter's own (the TMP275 beside the jacks) or a fixed temperature",
        h(|cx, a| {
            a.count(1, 1)?;
            let junction_fixed = a.choice(0, &[("INTernal", false), ("FIXed", true)])?;
            let p = cx.snap().setup.sensor_params;
            if p.junction_fixed != junction_fixed {
                cx.apply(Change::SensorParams(SensorParams { junction_fixed, ..p }))?;
            }
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(if cx.snap().setup.sensor_params.junction_fixed { "FIX" } else { "INT" })
        }),
    );
    t.add(
        &format!("{tr}:TCouple:RJUNction"),
        "{<temperature>|MIN|MAX|DEF}",
        "The fixed reference junction's temperature, in C whatever the unit (-20 to 80 C)",
        h(|cx, a| {
            a.count(1, 1)?;
            use crate::core::sensor::{JUNCTION_DEFAULT_C, JUNCTION_SPAN_C};
            let (lo, hi) = JUNCTION_SPAN_C;
            let (c, e) = param::clipped(a.num(0, "CEL", &[])?, lo, hi, JUNCTION_DEFAULT_C);
            cx.warn(e);
            let p = cx.snap().setup.sensor_params;
            cx.apply(Change::SensorParams(SensorParams { junction_c: c, ..p }))?;
            done()
        }),
        h(|cx, a| {
            use crate::core::sensor::{JUNCTION_DEFAULT_C, JUNCTION_SPAN_C};
            let v = match a.num_opt(0, "", &[])? {
                Some(Num::Min) => JUNCTION_SPAN_C.0,
                Some(Num::Max) => JUNCTION_SPAN_C.1,
                Some(Num::Def) => JUNCTION_DEFAULT_C,
                _ => cx.snap().setup.sensor_params.junction_c,
            };
            text(format::nr3(v))
        }),
    );
    add_unavailable(t, &format!("{tr}:TCouple:RJUNction:OFFSet:ADJust"), "Reference junction offset");
    add_unavailable(t, &format!("{tr}:TCouple:CHECk"), "Thermocouple check");
    t.add(
        "UNIT:TEMPerature",
        "{C|F|K}",
        "The temperature unit, of the readings and the screen",
        h(|cx, a| {
            a.count(1, 1)?;
            let u = a.choice(
                0,
                &[
                    ("C", TempUnit::C),
                    ("CEL", TempUnit::C),
                    ("F", TempUnit::F),
                    ("FAR", TempUnit::F),
                    ("K", TempUnit::K),
                ],
            )?;
            cx.apply(Change::TempUnit(u))?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(cx.temp_unit().letter())
        }),
    );
}

// ---------------------------------------------------------------------------------------------------------------
// math

/// The statistics, through REL and in the temperature unit: mean, deviation, minimum, maximum, count, peak to peak.
fn stats(cx: &Cx) -> [f64; 6] {
    let s = cx.snap();
    let st = s.stats.shifted(model::rel_of(&s));
    if st.n() == 0 {
        return [0.0; 6];
    }
    [st.mean(), st.sdev(), st.min(), st.max(), st.n() as f64, st.max() - st.min()]
}

/// The limits as set, in the reading's unit.
fn limits(cx: &Cx) -> Limits {
    cx.snap().setup.limits
}

fn calculate(t: &mut Table<Handler>) {
    // statistics
    t.add(
        "CALCulate:AVERage[:STATe]",
        "{OFF|ON}",
        "Statistics of the readings: on clears them",
        h(|cx, a| {
            a.count(1, 1)?;
            let on = a.boolean(0)?;
            if on {
                cx.call(Command::ClearStats)?;
            }
            cx.m.stats = on;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::boolean(cx.m.stats))
        }),
    );
    let stat = |i: usize| {
        h(move |cx, a| {
            a.none()?;
            text(format::nr3(stats(cx)[i]))
        })
    };
    t.add(
        "CALCulate:AVERage:ALL",
        "",
        "Mean, standard deviation, minimum and maximum",
        None,
        h(|cx, a| {
            a.none()?;
            let v = stats(cx);
            text([v[0], v[1], v[2], v[3]].iter().map(|&x| format::nr3(x)).collect::<Vec<_>>().join(","))
        }),
    );
    t.add("CALCulate:AVERage:AVERage", "", "Mean", None, stat(0));
    t.add("CALCulate:AVERage:SDEViation", "", "Standard deviation", None, stat(1));
    t.add("CALCulate:AVERage:MINimum", "", "Minimum", None, stat(2));
    t.add("CALCulate:AVERage:MAXimum", "", "Maximum", None, stat(3));
    t.add("CALCulate:AVERage:COUNt", "", "Readings counted", None, stat(4));
    t.add("CALCulate:AVERage:PTPeak", "", "Peak to peak", None, stat(5));
    t.add(
        "CALCulate:AVERage:CLEar[:IMMediate]",
        "",
        "Clears the statistics",
        h(|cx, a| {
            a.none()?;
            cx.call(Command::ClearStats)?;
            done()
        }),
        None,
    );
    // limits
    t.add(
        "CALCulate:LIMit[:STATe]",
        "{OFF|ON}",
        "Limit test of the readings",
        h(|cx, a| {
            a.count(1, 1)?;
            let on = a.boolean(0)?;
            let l = limits(cx);
            cx.apply(Change::Limits(Limits { on, ..l }))?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::boolean(limits(cx).on))
        }),
    );
    for (node, upper) in [("LOWer", false), ("UPPer", true)] {
        t.add(
            &format!("CALCulate:LIMit:{node}[:DATA]"),
            "{<value>|MIN|MAX|DEF}",
            if upper { "The upper limit" } else { "The lower limit" },
            h(move |cx, a| {
                a.count(1, 1)?;
                let s = cx.snap();
                let f = s.setup.function;
                let top = model::range_count(f).checked_sub(1).map_or(1e9, |i| model::full_scale(f, i as u8)) * 1.2;
                let (v, e) = param::clipped(a.num(0, model::unit_of(f), &[])?, -top, top, 0.0);
                cx.warn(e);
                let mut l = s.setup.limits;
                if upper {
                    l.hi = v;
                    if l.lo > l.hi {
                        l.lo = l.hi;
                        cx.warn(Some(Error::with(
                            code::SETTINGS_CONFLICT,
                            "lower limit > upper limit; CALC:LIM:LOW set to CALC:LIM:UPP value",
                        )));
                    }
                } else {
                    l.lo = v;
                    if l.lo > l.hi {
                        l.hi = l.lo;
                        cx.warn(Some(Error::with(
                            code::SETTINGS_CONFLICT,
                            "lower limit > upper limit; CALC:LIM:UPP set to CALC:LIM:LOW value",
                        )));
                    }
                }
                cx.apply(Change::Limits(l))?;
                done()
            }),
            h(move |cx, a| {
                a.count(0, 1)?;
                let s = cx.snap();
                let l = s.setup.limits;
                let v = if upper { l.hi } else { l.lo };
                text(format::nr3(v))
            }),
        );
    }
    t.add(
        "CALCulate:LIMit:CLEar[:IMMediate]",
        "",
        "Clears the limit failures",
        h(|cx, a| {
            a.none()?;
            cx.regs.ques_event &= !(super::status::ques::LOWER_LIMIT_FAILED | super::status::ques::UPPER_LIMIT_FAILED);
            done()
        }),
        None,
    );
    // scaling: dB and dBm
    t.add(
        "CALCulate:SCALe:FUNCtion",
        "{DB|DBM}",
        "The scaling: dB (dBm less the dB reference) or dBm (PCT and SCALe are not available)",
        h(|cx, a| {
            a.count(1, 1)?;
            let c = a.choice(
                0,
                &[("DB", Some(Calculation::Db)), ("DBM", Some(Calculation::Dbm)), ("PCT", None), ("SCALe", None)],
            )?;
            let Some(c) = c else {
                return Err(Error::with(code::COMMAND_PROTECTED, "feature not available on this model"));
            };
            cx.m.scale_fn = Some(c);
            let on = matches!(cx.snap().calc, Calculation::Db | Calculation::Dbm);
            if on {
                cx.apply(Change::Calc(c))?;
            }
            done()
        }),
        h(|cx, a| {
            a.none()?;
            let c = match cx.snap().calc {
                c @ (Calculation::Db | Calculation::Dbm) => Some(c),
                _ => cx.m.scale_fn,
            };
            text(match c {
                Some(Calculation::Dbm) => "DBM",
                Some(Calculation::Db) => "DB",
                _ => "NULL",
            })
        }),
    );
    t.add(
        "CALCulate:SCALe[:STATe]",
        "{OFF|ON}",
        "The scaling on or off",
        h(|cx, a| {
            a.count(1, 1)?;
            let on = a.boolean(0)?;
            if !on {
                if matches!(cx.snap().calc, Calculation::Db | Calculation::Dbm) {
                    cx.apply(Change::Calc(Calculation::None))?;
                }
                return done();
            }
            let Some(c) = cx.m.scale_fn else {
                return Err(Error::with(code::SETTINGS_CONFLICT, "no scaling function: CALC:SCAL:FUNC DB or DBM"));
            };
            if !matches!(cx.function(), Function::Dcv | Function::Acv) {
                return Err(Error::with(
                    code::SETTINGS_CONFLICT,
                    "scaling not allowed in current measurement function",
                ));
            }
            cx.apply(Change::Calc(c))?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::boolean(matches!(cx.snap().calc, Calculation::Db | Calculation::Dbm)))
        }),
    );
    t.add(
        "CALCulate:SCALe:DB:REFerence",
        "{<reference>|MIN|MAX|DEF}",
        "dB's reference, in dBm",
        h(|cx, a| {
            a.count(1, 1)?;
            let (v, e) =
                param::clipped(a.num(0, "DBM", &[])?, math::DB_REF_MIN, math::DB_REF_MAX, math::DB_REFERENCE_DBM);
            cx.warn(e);
            cx.apply(Change::DbRef(v))?;
            done()
        }),
        h(|cx, a| {
            let v = match a.num_opt(0, "", &[])? {
                Some(Num::Min) => math::DB_REF_MIN,
                Some(Num::Max) => math::DB_REF_MAX,
                Some(Num::Def) => math::DB_REFERENCE_DBM,
                _ => cx.snap().db_ref,
            };
            text(format::nr3(v))
        }),
    );
    t.add(
        "CALCulate:SCALe:DBM:REFerence",
        "{<reference>|MIN|MAX|DEF}",
        "The reference resistance of dBm and dB, ohm",
        h(|cx, a| {
            a.count(1, 1)?;
            let (v, e) =
                param::clipped(a.num(0, "OHM", &[])?, math::DBM_OHM_MIN, math::DBM_OHM_MAX, math::DBM_REFERENCE_OHM);
            cx.warn(e);
            cx.apply(Change::DbmOhm(v))?;
            done()
        }),
        h(|cx, a| {
            let v = match a.num_opt(0, "", &[])? {
                Some(Num::Min) => math::DBM_OHM_MIN,
                Some(Num::Max) => math::DBM_OHM_MAX,
                Some(Num::Def) => math::DBM_REFERENCE_OHM,
                _ => cx.snap().dbm_ohm,
            };
            text(format::nr3(v))
        }),
    );
    for p in [
        "CALCulate:SCALe:GAIN",
        "CALCulate:SCALe:OFFSet",
        "CALCulate:SCALe:REFerence",
        "CALCulate:SCALe:REFerence:AUTO",
        "CALCulate:SCALe:UNIT",
        "CALCulate:SCALe:UNIT:STATe",
    ] {
        add_unavailable(t, p, "Percent and linear scaling");
    }
    // smoothing: the meter's moving average
    t.add(
        "CALCulate:SMOothing[:STATe]",
        "{OFF|ON}",
        "A moving average of the readings (off: the meter's own filtering)",
        h(|cx, a| {
            a.count(1, 1)?;
            let spec = if a.boolean(0)? {
                FilterSpec { kind: FilterKind::Moving, count: cx.m.smoothing, window_pct: None }
            } else {
                FilterSpec::default()
            };
            cx.apply(Change::Filter(spec))?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::boolean(cx.snap().setup.filter.kind == FilterKind::Moving))
        }),
    );
    t.add(
        "CALCulate:SMOothing:RESPonse",
        "{SLOW|MEDium|FAST}",
        "The moving average's length: 100, 50 or 10 readings",
        h(|cx, a| {
            a.count(1, 1)?;
            cx.m.smoothing = a.choice(0, &[("SLOW", 100u8), ("MEDium", 50), ("FAST", 10)])?;
            let f = cx.snap().setup.filter;
            if f.kind == FilterKind::Moving {
                cx.apply(Change::Filter(FilterSpec { count: cx.m.smoothing, ..f }))?;
            }
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(match cx.m.smoothing {
                100 => "SLOW",
                50 => "MED",
                _ => "FAST",
            })
        }),
    );
    t.add(
        "CALCulate:CLEar[:IMMediate]",
        "",
        "Clears the statistics and the limit failures",
        h(|cx, a| {
            a.none()?;
            cx.call(Command::ClearStats)?;
            cx.regs.ques_event &= !(super::status::ques::LOWER_LIMIT_FAILED | super::status::ques::UPPER_LIMIT_FAILED);
            done()
        }),
        None,
    );
    for p in [
        "CALCulate:TRANsform:HISTogram[:STATe]",
        "CALCulate:TRANsform:HISTogram:ALL",
        "CALCulate:TRANsform:HISTogram:CLEar[:IMMediate]",
        "CALCulate:TRANsform:HISTogram:COUNt",
        "CALCulate:TRANsform:HISTogram:DATA",
        "CALCulate:TRANsform:HISTogram:POINts",
        "CALCulate:TRANsform:HISTogram:RANGe:AUTO",
        "CALCulate:TRANsform:HISTogram:RANGe:LOWer",
        "CALCulate:TRANsform:HISTogram:RANGe:UPPer",
        "CALCulate:TCHart[:STATe]",
    ] {
        add_unavailable(t, p, "Histogram and trend chart over SCPI");
    }
}

// ---------------------------------------------------------------------------------------------------------------
// the reading memory

/// The readings SCPI's memory holds now: `[lo, hi)`.
fn window(cx: &Cx) -> (u64, u64) {
    let (lo, hi, _) = cx.m.window(cx.core().memory().span());
    (lo, hi)
}

fn data(t: &mut Table<Handler>) {
    t.add(
        "DATA:POINts",
        "",
        "Readings in the memory",
        None,
        h(|cx, a| {
            a.none()?;
            let (lo, hi) = window(cx);
            text(format::nr1((hi - lo) as i64))
        }),
    );
    t.add(
        "DATA:POINts:EVENt:THReshold",
        "<count>",
        "The memory threshold of the operation status register (bit 9)",
        h(|cx, a| {
            a.count(1, 1)?;
            cx.m.threshold = a.integer(0, 1, MEMORY as i64, 1)? as u64;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::nr1(cx.m.threshold as i64))
        }),
    );
    t.add(
        "DATA:REMove",
        "<num_readings>[,WAIT]",
        "Takes the oldest readings out of the memory; WAIT waits for them",
        None,
        h(|cx, a| {
            a.count(1, 2)?;
            let n = a.integer(0, 1, MEMORY as i64, 1)? as u64;
            let wait = match a.get(1) {
                None => false,
                Some(p) => param::choice(p, &[("WAIT", true)])?,
            };
            let (lo, hi) = window(cx);
            if hi - lo >= n {
                let v = cx.readings(lo, lo + n)?;
                cx.m.start = lo + n;
                return Ok(cx.data(&v));
            }
            if wait {
                return Ok(Reply::Wait(Wait::Remove(n)));
            }
            Err(Error::with(code::DATA_OUT_OF_RANGE, "fewer readings than asked"))
        }),
    );
    t.add(
        "R",
        "[<max_readings>]",
        "Takes up to so many of the oldest readings out of the memory, as a block",
        None,
        h(|cx, a| {
            a.count(0, 1)?;
            let (lo, hi) = window(cx);
            let n = match a.get(0) {
                Some(_) => (a.integer(0, 1, 2_000_000, 2_000_000)? as u64).min(hi - lo),
                None => hi - lo,
            };
            let v = cx.readings(lo, lo + n)?;
            cx.m.start = lo + n;
            Ok(Reply::Bytes(if cx.m.real {
                format::real64(&v, cx.m.swapped)
            } else {
                format::block(v.iter().map(|&x| format::nr3(x)).collect::<Vec<_>>().join(",").as_bytes())
            }))
        }),
    );
    t.add(
        "DATA:LAST",
        "",
        "The last reading, with its unit",
        None,
        h(|cx, a| {
            a.none()?;
            let s = cx.snap();
            let db = match s.calc {
                Calculation::Db => Some("DB"),
                Calculation::Dbm => Some("DBM"),
                _ => None,
            };
            let v = s.last.map_or(format::NO_DATA, |r| model::answered(&s, &r));
            match model::unit_word(&s.setup, db) {
                "" => text(format::nr3(v)),
                unit => text(format!("{} {unit}", format::nr3(v))),
            }
        }),
    );
    t.add(
        "FORMat[:DATA]",
        "{ASCii|REAL}[,<length>]",
        "Readings as ASCII numbers (9 digits) or a block of 64-bit doubles",
        h(|cx, a| {
            a.count(1, 2)?;
            let real = a.choice(0, &[("ASCii", false), ("REAL", true)])?;
            if let Some(n) = a.get(1) {
                let len = param::integer(n, 1, 64, if real { 64 } else { 9 })?;
                if len != if real { 64 } else { 9 } {
                    return Err(Error::new(code::ILLEGAL_PARAMETER_VALUE));
                }
            }
            cx.m.real = real;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(if cx.m.real { "REAL,64" } else { "ASC,9" })
        }),
    );
    t.add(
        "FORMat:BORDer",
        "{NORMal|SWAPped}",
        "The byte order of REAL blocks: most significant byte first, or last",
        h(|cx, a| {
            a.count(1, 1)?;
            cx.m.swapped = a.choice(0, &[("NORMal", false), ("SWAPped", true)])?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(if cx.m.swapped { "SWAP" } else { "NORM" })
        }),
    );
}

// ---------------------------------------------------------------------------------------------------------------
// the display, the screen, LXI

fn output(t: &mut Table<Handler>) {
    t.add(
        "DISPlay[:STATe]",
        "{OFF|ON}",
        "The read-out shown or blanked",
        h(|cx, a| {
            a.count(1, 1)?;
            let on = a.boolean(0)?;
            cx.apply(Change::Display(on))?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::boolean(cx.inst.owned().display))
        }),
    );
    for p in ["DISPlay:TEXT[:DATA]", "DISPlay:TEXT:CLEar", "DISPlay:VIEW"] {
        add_unavailable(t, p, "Display text and views");
    }
    t.add(
        "HCOPy:SDUMp:DATA",
        "",
        "The screen as an image, a block (PNG or BMP)",
        None,
        h(|cx, a| {
            a.none()?;
            let img = cx.inst.screen(cx.m.image)?;
            Ok(Reply::Bytes(format::block(&img)))
        }),
    );
    t.add(
        "HCOPy:SDUMp:DATA:FORMat",
        "{PNG|BMP}",
        "The screen image's format",
        h(|cx, a| {
            a.count(1, 1)?;
            cx.m.image = a.choice(0, &[("PNG", ImageFormat::Png), ("BMP", ImageFormat::Bmp)])?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(if cx.m.image == ImageFormat::Bmp { "BMP" } else { "PNG" })
        }),
    );
    t.add(
        "LXI:IDENtify[:STATe]",
        "{OFF|ON}",
        "Shows on the screen that this is the meter being looked for",
        h(|cx, a| {
            a.count(1, 1)?;
            let on = a.boolean(0)?;
            cx.apply(Change::Identify(on))?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::boolean(cx.inst.owned().identify))
        }),
    );
    t.add(
        "LXI:MDNS:ENABle",
        "{OFF|ON}",
        "mDNS: the meter announces itself and its services on the network",
        h(|cx, a| {
            a.count(1, 1)?;
            let on = a.boolean(0)?;
            cx.apply(Change::Mdns(on))?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::boolean(cx.inst.owned().mdns))
        }),
    );
    t.add(
        "LXI:MDNS:HNAMe[:RESolved]",
        "",
        "The mDNS host name in use",
        None,
        h(|cx, a| {
            a.none()?;
            text(format::quoted(&cx.inst.owned().mdns_host))
        }),
    );
    t.add(
        "LXI:MDNS:SNAMe:DESired",
        "\"<name>\"",
        "The mDNS service name asked for",
        h(|cx, a| {
            a.count(1, 1)?;
            let name = a.string(0)?.trim().to_string();
            if name.is_empty() || name.len() > 63 {
                return Err(Error::new(code::ILLEGAL_PARAMETER_VALUE));
            }
            cx.apply(Change::MdnsName(name))?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::quoted(&cx.inst.owned().mdns_name))
        }),
    );
    t.add(
        "LXI:MDNS:SNAMe[:RESolved]",
        "",
        "The mDNS service name in use",
        None,
        h(|cx, a| {
            a.none()?;
            text(format::quoted(&cx.inst.owned().mdns_resolved))
        }),
    );
    add_unavailable(t, "LXI:RESet", "LAN settings over SCPI: the meter's Network page sets them");
    add_unavailable(t, "LXI:RESTart", "LAN settings over SCPI: the meter's Network page sets them");
    t.add(
        "ROUTe:TERMinals",
        "",
        "The input terminals: the front ones",
        None,
        h(|_, a| {
            a.none()?;
            text("FRON")
        }),
    );
}

// ---------------------------------------------------------------------------------------------------------------
// the system

fn system(t: &mut Table<Handler>) {
    t.add(
        "SYSTem:DATE",
        "<year>,<month>,<day>",
        "The meter's date",
        h(|cx, a| {
            a.count(3, 3)?;
            let y = a.integer(0, 2000, 2099, 2026)? as i32;
            let m = a.integer(1, 1, 12, 1)? as u32;
            let d = a.integer(2, 1, 31, 1)? as u32;
            cx.inst.set_now(Some((y, m, d)), None)?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            let (y, m, d, ..) = cx.inst.now();
            text(format!("{},{},{}", format::nr1(i64::from(y)), format::nr1(i64::from(m)), format::nr1(i64::from(d))))
        }),
    );
    t.add(
        "SYSTem:TIME",
        "<hour>,<minute>,<second>",
        "The meter's time",
        h(|cx, a| {
            a.count(3, 3)?;
            let hh = a.integer(0, 0, 23, 0)? as u32;
            let mm = a.integer(1, 0, 59, 0)? as u32;
            let ss = match a.num(2, "S", &[])? {
                Num::Value(v) if (0.0..60.0).contains(&v) => v,
                _ => return Err(Error::new(code::DATA_OUT_OF_RANGE)),
            };
            cx.inst.set_now(None, Some((hh, mm, ss)))?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            let (.., hh, mm, ss) = cx.inst.now();
            text(format!("{},{},{:.3}", format::nr1(i64::from(hh)), format::nr1(i64::from(mm)), ss))
        }),
    );
    t.add(
        "SYSTem:IDENtify",
        "{DEFault|HP34401A}",
        "What *IDN? names: the meter, or an HP 34401A for programs that check for one",
        h(|cx, a| {
            a.count(1, 1)?;
            cx.m.idn_hp = a.choice(0, &[("DEFault", false), ("HP34401A", true)])?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(if cx.m.idn_hp { "HP34401A" } else { "DEF" })
        }),
    );
    t.add(
        "SYSTem:LFRequency",
        "",
        "The mains frequency, Hz",
        None,
        h(|cx, a| {
            a.none()?;
            text(format::nr1(cx.inst.owned().line_hz.round() as i64))
        }),
    );
    t.add(
        "SYSTem:PRESet",
        "",
        "As *RST",
        h(|cx, a| {
            a.none()?;
            common::reset(cx)?;
            done()
        }),
        None,
    );
    t.add(
        "SYSTem:TEMPerature",
        "",
        "The converter chip's temperature, C: probed between two readings",
        None,
        h(|cx, a| {
            a.none()?;
            let s = cx.snap();
            // a probe of the last minute is good; else one more, between the next two readings
            if let Some(d) = s.die.filter(|d| cx.core().now_ns().saturating_sub(d.t_ns) < 60_000_000_000) {
                return text(format::nr3(d.celsius));
            }
            cx.call(Command::DieOnce)?;
            Ok(Reply::Wait(Wait::Die(s.die.map(|d| d.seq))))
        }),
    );
    t.add(
        "SYSTem:UPTime",
        "",
        "Days, hours, minutes and seconds since the meter started",
        None,
        h(|cx, a| {
            a.none()?;
            let s = cx.inst.uptime_s();
            let parts = [s / 86_400, s / 3_600 % 24, s / 60 % 60, s % 60];
            text(parts.iter().map(|&p| format::nr1(p as i64)).collect::<Vec<_>>().join(","))
        }),
    );
    // the interface lock: every session here is on the LAN, so a lock only says one has it
    t.add(
        "SYSTem:LOCK:REQuest",
        "",
        "Asks for the lock: 1 when granted",
        None,
        h(|cx, a| {
            a.none()?;
            let me = cx.session;
            match cx.m.lock {
                Some((owner, n)) if owner == me => cx.m.lock = Some((me, n + 1)),
                Some(_) => return text("0"),
                None => cx.m.lock = Some((me, 1)),
            }
            text("1")
        }),
    );
    t.add(
        "SYSTem:LOCK:RELease",
        "",
        "Gives one lock request back",
        h(|cx, a| {
            a.none()?;
            if let Some((owner, n)) = cx.m.lock {
                if owner == cx.session {
                    cx.m.lock = (n > 1).then_some((owner, n - 1));
                }
            }
            done()
        }),
        None,
    );
    t.add(
        "SYSTem:LOCK:OWNer",
        "",
        "Who holds the lock: LAN or NONE",
        None,
        h(|cx, a| {
            a.none()?;
            text(if cx.m.lock.is_some() { "LAN" } else { "NONE" })
        }),
    );
    t.add(
        "SYSTem:LOCK:NAME",
        "",
        "This session's interface: LAN",
        None,
        h(|_, a| {
            a.none()?;
            text("LAN")
        }),
    );
    // the network, read
    let lan = "SYSTem:COMMunicate:LAN";
    let q = |f: fn(&super::instrument::Lan, Option<u32>) -> String| {
        h(move |cx, a| {
            a.count(0, 1)?;
            if let Some(p) = a.get(0) {
                param::choice(p, &[("CURRent", ()), ("STATic", ())])?;
            }
            text(f(&cx.inst.lan(), a.suffix))
        })
    };
    let read_only = || {
        h(|_, _| {
            Err(Error::with(code::COMMAND_PROTECTED, "LAN settings over SCPI: the meter's Network page sets them"))
        })
    };
    t.add(&format!("{lan}:IPADdress"), "", "The IP address", read_only(), q(|l, _| format::quoted(&l.ip)));
    t.add(&format!("{lan}:SMASk"), "", "The subnet mask", read_only(), q(|l, _| format::quoted(&l.mask)));
    t.add(&format!("{lan}:GATeway"), "", "The default gateway", read_only(), q(|l, _| format::quoted(&l.gateway)));
    t.add(
        &format!("{lan}:DNS#"),
        "",
        "A DNS server",
        read_only(),
        q(|l, n| format::quoted(l.dns.get(n.unwrap_or(1).saturating_sub(1) as usize).map_or("", String::as_str))),
    );
    t.add(&format!("{lan}:WINS#"), "", "A WINS server: none", read_only(), q(|_, _| format::quoted("")));
    t.add(&format!("{lan}:HOSTname"), "", "The host name", read_only(), q(|l, _| format::quoted(&l.hostname)));
    t.add(&format!("{lan}:DOMain"), "", "The domain", None, q(|l, _| format::quoted(&l.domain)));
    t.add(&format!("{lan}:MAC"), "", "The MAC address", None, q(|l, _| format::quoted(&l.mac)));
    t.add(&format!("{lan}:DHCP"), "{OFF|ON}", "DHCP in use", read_only(), q(|l, _| format::boolean(l.dhcp)));
    t.add(&format!("{lan}:AUToip"), "{OFF|ON}", "Auto-IP: not used", read_only(), q(|_, _| format::boolean(false)));
    t.add(&format!("{lan}:CONTrol"), "", "The socket control port: none", None, q(|_, _| format::nr1(0)));
    for p in ["UPDate", "TELNet:PROMpt", "TELNet:WMESsage"] {
        add_unavailable(t, &format!("{lan}:{p}"), "LAN settings over SCPI: the meter's Network page sets them");
    }
    add_unavailable(t, "SYSTem:COMMunicate:ENABle", "Interfaces on and off over SCPI");
    t.add(
        "SYSTem:COMMunicate:GPIB:ADDRess",
        "",
        "Not available: no GPIB interface (-241)",
        missing("no GPIB interface"),
        missing("no GPIB interface"),
    );
    let _ = unavailable;
}

/// The Truevolt commands for features the meter does not have.
fn unavailable_features(t: &mut Table<Handler>) {
    for p in [
        "MMEMory:CATalog[:ALL]",
        "MMEMory:CDIRectory",
        "MMEMory:COPY",
        "MMEMory:DELete",
        "MMEMory:MDIRectory",
        "MMEMory:MOVE",
        "MMEMory:RDIRectory",
        "MMEMory:LOAD:PREFerences",
        "MMEMory:LOAD:STATe",
        "MMEMory:STORe:PREFerences",
        "MMEMory:STORe:STATe",
        "MMEMory:STORe:DATA",
        "MMEMory:STATe:RECall:AUTO",
        "MMEMory:STATe:RECall:SELect",
        "MMEMory:STATe:VALid",
        "MMEMory:DOWNload:DATA",
        "MMEMory:DOWNload:FNAMe",
        "MMEMory:UPLoad",
        "MMEMory:FORMat:READing:CSEParator",
        "MMEMory:FORMat:READing:INFormation",
        "MMEMory:FORMat:READing:RLIMit",
    ] {
        add_unavailable(t, p, "Files on the meter over SCPI");
    }
    for p in [
        "CALibration[:ALL]",
        "CALibration:ADC",
        "CALibration:COUNt",
        "CALibration:DATE",
        "CALibration:SECure:CODE",
        "CALibration:SECure:STATe",
        "CALibration:STORe",
        "CALibration:STRing",
        "CALibration:TEMPerature",
        "CALibration:TIME",
        "CALibration:VALue",
        "SYSTem:ACALibration:DATE",
        "SYSTem:ACALibration:TEMPerature",
        "SYSTem:ACALibration:TIME",
    ] {
        add_unavailable(t, p, "Calibration over SCPI: the meter's Calibration page does it");
    }
    for p in [
        "SYSTem:CLICk:STATe",
        "SYSTem:LABel",
        "SYSTem:WMESsage",
        "SYSTem:SECurity:COUNt",
        "SYSTem:SECurity:IMMediate",
        "SYSTem:USB:HOST:ENABle",
        "SYSTem:LICense:CATalog",
        "SYSTem:LICense:DELete",
        "SYSTem:LICense:DELete:ALL",
        "SYSTem:LICense:DESCription",
        "SYSTem:LICense:ERRor",
        "SYSTem:LICense:ERRor:COUNt",
        "SYSTem:LICense:INSTall",
    ] {
        add_unavailable(t, p, "Not on this meter");
    }
}

/// `SYSTem:HELP?`: every command, a line each, as a block (`/nquery/` a command without a query, `/qonly/` a query
/// only).
fn help(t: &mut Table<Handler>) {
    let mut lines: Vec<String> = t
        .entries()
        .iter()
        .map(|e| {
            let p = e.pattern.text();
            let lead = if p.starts_with('*') { "" } else { ":" };
            match (e.set.is_some(), e.query.is_some()) {
                (true, false) => format!("{lead}{p}/nquery/"),
                (false, true) => format!("{lead}{p}?/qonly/"),
                _ => format!("{lead}{p}"),
            }
        })
        .collect();
    lines.push(":SYSTem:HELP?/qonly/".into());
    lines.sort();
    let mut body = lines.join("\n");
    body.push('\n');
    let block = format::block(body.as_bytes());
    t.add(
        "SYSTem:HELP",
        "",
        "Every command, a line each",
        None,
        h(move |_, a: &Args| {
            a.none()?;
            Ok(Reply::Bytes(block.clone()))
        }),
    );
}
