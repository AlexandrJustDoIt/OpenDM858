// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The HP/Agilent 34401A language, for the many programs written for it: its measuring, triggering and status
//! commands are the shared ones; its math is one function at a time (`CALCulate:FUNCtion NULL|DB|DBM|AVERage|
//! LIMit`, `CALCulate:STATe`), and `SYSTem:REMote`/`SYSTem:RWLock` take the meter from the panel as its RS-232 did.

use crate::core::instrument::Command;
use crate::core::limits::Limits;
use crate::core::math::{self, Calculation};
use crate::settings::InputZ;

use super::common::{self, add_unavailable, done, text};
use super::error::{code, Error, Result};
use super::exec::{h, Cx, Handler};
use super::format;
use super::instrument::Change;
use super::model::{self, HpMath, Language};
use super::param::{self, Num};
use super::tree::Table;

/// The 34401A table.
pub fn table() -> Table<Handler> {
    let mut t = Table::new();
    common::ieee488(&mut t, Language::Hp34401a);
    common::measure(&mut t, Language::Hp34401a);
    common::trigger(&mut t, Language::Hp34401a);
    common::sense(&mut t, Language::Hp34401a);
    common::status(&mut t, Language::Hp34401a);
    common::system(&mut t, Language::Hp34401a);
    math(&mut t);
    rest(&mut t);
    t
}

/// The math function chosen, on or off, onto the meter.
fn apply_math(cx: &mut Cx, on: bool) -> Result<()> {
    let s = cx.snap();
    // what the last function left on goes off first
    if s.rel {
        cx.apply(Change::Rel(false))?;
    }
    if s.calc != Calculation::None {
        cx.apply(Change::Calc(Calculation::None))?;
    }
    if s.setup.limits.on {
        cx.apply(Change::Limits(Limits { on: false, ..s.setup.limits }))?;
    }
    cx.m.stats = false;
    cx.m.hp_math_on = on;
    if !on {
        return Ok(());
    }
    match cx.m.hp_math {
        HpMath::Null => {
            cx.apply(Change::Reference(None))?;
            cx.apply(Change::Rel(true))
        }
        HpMath::Db | HpMath::Dbm => {
            if !matches!(s.setup.function, crate::settings::Function::Dcv | crate::settings::Function::Acv) {
                cx.m.hp_math_on = false;
                return Err(Error::with(code::SETTINGS_CONFLICT, "dB and dBm are for volts"));
            }
            cx.apply(Change::Calc(if cx.m.hp_math == HpMath::Db { Calculation::Db } else { Calculation::Dbm }))
        }
        HpMath::Average => {
            cx.m.stats = true;
            cx.call(Command::ClearStats)
        }
        HpMath::Limit => cx.apply(Change::Limits(Limits { on: true, ..s.setup.limits })),
    }
}

fn math(t: &mut Table<Handler>) {
    t.add(
        "CALCulate:FUNCtion",
        "{NULL|DB|DBM|AVERage|LIMit}",
        "The math function CALCulate:STATe turns on",
        h(|cx, a| {
            a.count(1, 1)?;
            cx.m.hp_math = a.choice(
                0,
                &[
                    ("NULL", HpMath::Null),
                    ("DB", HpMath::Db),
                    ("DBM", HpMath::Dbm),
                    ("AVERage", HpMath::Average),
                    ("LIMit", HpMath::Limit),
                ],
            )?;
            if cx.m.hp_math_on {
                apply_math(cx, true)?;
            }
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(cx.m.hp_math.name())
        }),
    );
    t.add(
        "CALCulate:STATe",
        "{OFF|ON}",
        "The math function on or off",
        h(|cx, a| {
            a.count(1, 1)?;
            let on = a.boolean(0)?;
            apply_math(cx, on)?;
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(format::boolean(cx.m.hp_math_on))
        }),
    );
    let stat = |which: u8| {
        h(move |cx, a| {
            a.none()?;
            let s = cx.snap();
            let st = s.stats.shifted(model::rel_of(&s));
            let v = if st.n() == 0 {
                0.0
            } else {
                match which {
                    0 => st.min(),
                    1 => st.max(),
                    2 => st.mean(),
                    _ => return text(format::nr1(st.n() as i64)),
                }
            };
            text(format::nr3(v))
        })
    };
    t.add("CALCulate:AVERage:MINimum", "", "The smallest reading", None, stat(0));
    t.add("CALCulate:AVERage:MAXimum", "", "The largest reading", None, stat(1));
    t.add("CALCulate:AVERage:AVERage", "", "The mean", None, stat(2));
    t.add("CALCulate:AVERage:COUNt", "", "Readings counted", None, stat(3));
    t.add(
        "CALCulate:NULL:OFFSet",
        "{<value>|MIN|MAX}",
        "The null's offset",
        h(|cx, a| {
            a.count(1, 1)?;
            let f = cx.function();
            let top = model::range_count(f).checked_sub(1).map_or(1e3, |i| model::full_scale(f, i as u8)) * 1.2;
            let (v, e) = param::clipped(a.num(0, model::unit_of(f), &[])?, -top, top, 0.0);
            cx.warn(e);
            cx.apply(Change::Reference(Some(v)))?;
            let own = cx.m.fun_mut(f);
            own.null_value = v;
            own.null_auto = false;
            done()
        }),
        h(|cx, a| {
            a.count(0, 1)?;
            let s = cx.snap();
            text(format::nr3(s.reference.unwrap_or(0.0)))
        }),
    );
    t.add(
        "CALCulate:DB:REFerence",
        "{<value>|MIN|MAX}",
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
            a.count(0, 1)?;
            text(format::nr3(cx.snap().db_ref))
        }),
    );
    t.add(
        "CALCulate:DBM:REFerence",
        "{<value>|MIN|MAX}",
        "The reference resistance of dBm, ohm",
        h(|cx, a| {
            a.count(1, 1)?;
            let (v, e) =
                param::clipped(a.num(0, "OHM", &[])?, math::DBM_OHM_MIN, math::DBM_OHM_MAX, math::DBM_REFERENCE_OHM);
            cx.warn(e);
            cx.apply(Change::DbmOhm(v))?;
            done()
        }),
        h(|cx, a| {
            a.count(0, 1)?;
            text(format::nr3(cx.snap().dbm_ohm))
        }),
    );
    for (node, upper) in [("LOWer", false), ("UPPer", true)] {
        t.add(
            &format!("CALCulate:LIMit:{node}"),
            "{<value>|MIN|MAX}",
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
                } else {
                    l.lo = v;
                }
                cx.apply(Change::Limits(l))?;
                done()
            }),
            h(move |cx, a| {
                a.count(0, 1)?;
                let l = cx.snap().setup.limits;
                text(format::nr3(if upper { l.hi } else { l.lo }))
            }),
        );
    }
}

fn rest(t: &mut Table<Handler>) {
    t.add(
        "DATA:FEED",
        "RDG_STORE,{\"CALCulate\"|\"\"}",
        "Readings to the memory or not (kept; the memory takes them)",
        h(|cx, a| {
            a.count(2, 2)?;
            param::choice(a.req(0)?, &[("RDG_STORE", ())])?;
            let what = a.string(1)?;
            cx.m.hp_feed = !what.trim().is_empty();
            done()
        }),
        h(|cx, a| {
            a.none()?;
            text(if cx.m.hp_feed { "RDG_STORE \"CALC\"" } else { "RDG_STORE \"\"" })
        }),
    );
    t.add(
        "DATA:POINts",
        "",
        "Readings in the memory",
        None,
        h(|cx, a| {
            a.none()?;
            let (lo, hi, _) = cx.m.window(cx.core().memory().span());
            text(format::nr1((hi - lo) as i64))
        }),
    );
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
    add_unavailable(t, "DISPlay:TEXT[:DATA]", "Display text");
    add_unavailable(t, "DISPlay:TEXT:CLEar", "Display text");
    t.add(
        "[SENSe:]DETector:BANDwidth",
        "{3|20|200|MIN|MAX}",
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
    t.add(
        "[SENSe:]ZERO:AUTO",
        "{OFF|ON}",
        "Autozero: the converter's input chopper",
        h(|cx, a| {
            a.count(1, 1)?;
            if matches!(a.get(0), Some(super::lex::Param::Chars(w)) if param::word_is(w, "ONCE")) {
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
    t.add(
        "INPut:IMPedance:AUTO",
        "{OFF|ON}",
        "DC volts input impedance: ON is >10 GOhm on the 100 mV and 1 V ranges",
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
    for p in [
        "CALibration",
        "CALibration:COUNt",
        "CALibration:SECure:CODE",
        "CALibration:SECure:STATe",
        "CALibration:STRing",
        "CALibration:VALue",
    ] {
        add_unavailable(t, p, "Calibration over SCPI: the meter's Calibration page does it");
    }
}
