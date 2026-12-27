// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! A reading's specified accuracy - the limit of its error the meter's specification states: the 1-year accuracy
//! tables of Rigol's DM858 Series Data Sheet (docs/datasheet/Rigol_DM858_Series_Data_Sheet_EN.pdf), that is
//! +/- (% of reading + % of range) at 23 +/- 5 degrees C. The sheet guarantees them after a 30-minute warm-up, at the
//! Slow rate; docs/accuracy.md has the tables and what this module makes of them, and a test holds the two together.
//!
//! A limit, not an uncertainty in the GUM's sense: the sheet states no coverage probability and no distribution, so
//! its terms are added as limits are (linearly) and the read-out calls the figure the specification.
//!
//! Where the sheet gives no figure, neither does this module: a function without a table, a range the sheet does
//! not list for the model, an AC input below 5 % of its range, a capacitance without REL or below 10 % of its range,
//! a frequency outside 20 Hz to 100 kHz. The terms the sheet's notes add are added (0.2 Ohm on 2-wire without REL,
//! 0.02 mV for every volt above 500 V DC). One thing is ours and not Rigol's: at Medium and Fast, which the sheet does
//! not cover, one and two counts of these rates' 4.5 digits are added for their resolution and scatter (measured,
//! docs/resolution.md). Whether the meter has warmed up and is calibrated is the caller's to check.

use opendm858_hal::dm858::model::Model;

use crate::core::ranges;
use crate::settings::{Function, Rate};

/// A line of the data sheet: +/- (% of reading + % of range).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub reading_pct: f64,
    pub range_pct: f64,
}

const fn s(reading_pct: f64, range_pct: f64) -> Spec {
    Spec { reading_pct, range_pct }
}

/// DC voltage, 100 mV to 1000 V: the share of the range. The share of the reading is the model's.
const DCV_RANGE: [f64; 5] = [0.004, 0.003, 0.004, 0.003, 0.003];
/// DC current, 100 uA to 10 A.
const DCI: [Spec; 7] = [
    s(0.055, 0.005),
    s(0.055, 0.005),
    s(0.095, 0.020),
    s(0.070, 0.008),
    s(0.170, 0.020),
    s(0.250, 0.010),
    s(0.250, 0.010),
];
/// Resistance, 100 Ohm to 50 MOhm: 4-wire, or 2-wire with REL.
const OHMS: [Spec; 7] =
    [s(0.050, 0.020), s(0.050, 0.020), s(0.050, 0.020), s(0.10, 0.05), s(1.00, 0.05), s(1.50, 0.05), s(3.00, 0.05)];
/// The diode test's 2 V and the continuity test's 1 kOhm.
const DIODE: Spec = s(0.050, 0.15);
const CONT: Spec = s(0.3, 0.15);
/// AC voltage, a sine of 45 Hz to 1 kHz, every range.
const ACV: Spec = s(0.2, 0.1);
/// AC current, a sine of 45 Hz to 1 kHz, 100 uA to 10 A.
const ACI: [Spec; 7] =
    [s(0.50, 0.10), s(0.50, 0.10), s(0.50, 0.10), s(0.30, 0.10), s(0.50, 0.20), s(0.50, 0.15), s(0.50, 0.15)];
/// Capacitance, 1 nF to 10 mF, with REL.
const CAP: [Spec; 8] =
    [s(5.0, 1.5), s(5.0, 1.5), s(1.0, 0.5), s(1.0, 0.5), s(1.0, 0.5), s(1.0, 0.5), s(2.0, 0.5), s(2.0, 0.5)];
/// Frequency (and period) on a voltage input: the bands' upper ends in hertz, each with its line. The sheet's
/// "% of range" is taken of the band's upper end; it starts at [`FREQ_FROM`].
const FREQ: [(f64, Spec); 4] =
    [(2e3, s(0.01, 0.003)), (20e3, s(0.01, 0.003)), (50e3, s(0.01, 0.003)), (100e3, s(0.01, 0.006))];
const FREQ_FROM: f64 = 20.0;

/// The shares of the range the AC and the capacitance figures start at, in percent.
pub const AC_FROM_PCT: u8 = 5;
pub const CAP_FROM_PCT: u8 = 10;
/// What 2-wire resistance adds without REL, in ohms.
pub const LEADS_OHM: f64 = 0.2;
/// DC voltage above this adds [`ABOVE_PER_VOLT`] for every volt beyond it.
pub const ABOVE_VOLT: f64 = 500.0;
pub const ABOVE_PER_VOLT: f64 = 0.02e-3;

/// The sheet's line for a range of a function on a model, where it is one line whatever the reading: the DC
/// functions, capacitance, and the AC functions in their 45 Hz to 1 kHz band. `None` where the sheet has no line -
/// a temperature (the sensor sets its accuracy), a range it does not list for the model (3 A on the DM858, 10 A and
/// 10 mF on the DM858E) - and for the counters, whose line depends on the frequency ([`limit`]).
pub fn spec(model: Model, f: Function, range: u8) -> Option<Spec> {
    let i = usize::from(range);
    let top_current = |row: &[Spec; 7]| match (model, i) {
        (Model::DM858, 5) | (Model::DM858E, 6) => None,
        _ => row.get(i).copied(),
    };
    match f {
        Function::Dcv => {
            DCV_RANGE.get(i).map(|&range_pct| s(if model == Model::DM858 { 0.03 } else { 0.06 }, range_pct))
        }
        Function::Dci => top_current(&DCI),
        Function::Aci => top_current(&ACI),
        Function::Acv => (i < 5).then_some(ACV),
        Function::Ohm2 | Function::Ohm4 => OHMS.get(i).copied(),
        Function::Cap if model == Model::DM858E && i == 7 => None,
        Function::Cap => CAP.get(i).copied(),
        Function::Diode => Some(DIODE),
        Function::Cont => Some(CONT),
        // power: the data sheet has none (the stock has no power function)
        Function::Freq | Function::Period | Function::Sensor | Function::DcPower | Function::AcPower => None,
    }
}

/// Why the specification says nothing about a reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unspecified {
    /// The sheet has no accuracy for the function, or for this range on this model.
    NoSpec,
    /// Capacitance: the sheet's figures are for the Relative operation.
    NeedsRel,
    /// The input is below the share of the range (in percent) the figures start at.
    BelowRange(u8),
    /// A frequency outside the bands the sheet covers.
    OutOfBand,
}

/// What the sheet's notes add to a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    None,
    /// 2-wire resistance without REL: the leads, [`LEADS_OHM`].
    Leads,
    /// DC voltage above [`ABOVE_VOLT`].
    Above500V,
    /// The AC figures: a sine of 45 Hz to 1 kHz.
    Sine45To1k,
}

/// The measurement a limit is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measured {
    pub model: Model,
    pub function: Function,
    pub range: u8,
    pub rate: Rate,
    /// The measured value in base units, before REL.
    pub value: f64,
    /// REL is on.
    pub rel: bool,
}

/// A reading's specified limit of error, and what it is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    /// +/- this, in the reading's base unit.
    pub value: f64,
    /// The sheet's line.
    pub spec: Spec,
    /// What a note of the sheet adds, in base units, and which.
    pub added: f64,
    pub note: Note,
    /// The counts of the read-out added at a rate the sheet does not cover ([`rate_counts`]).
    pub counts: u8,
}

/// The counts of the read-out added for a rate: none where the sheet's Slow applies or the function's rate is fixed,
/// else one of the rating's 4.5 digits at Medium and two at Fast. A current shows a digit more than its rating: the
/// same amount is ten and twenty counts of its read-out.
pub fn rate_counts(f: Function, rate: Rate) -> u8 {
    let of_the_rating = match (Rate::fixed_for(f), rate) {
        (Some(_), _) | (None, Rate::Slow) => 0,
        (None, Rate::Medium) => 1,
        (None, Rate::Fast) => 2,
    };
    let more_digits = (rate.shown_halves(f) - rate.resolution_halves(f)) / 2;
    of_the_rating * 10u8.pow(u32::from(more_digits))
}

/// The specified limit of a measured value's error, or why the specification has none for it.
pub fn limit(m: &Measured) -> Result<Limit, Unspecified> {
    let a = m.value.abs();
    if matches!(m.function, Function::Freq | Function::Period) {
        return counter(m.function, a);
    }
    let spec = spec(m.model, m.function, m.range).ok_or(Unspecified::NoSpec)?;
    let fs = match m.function {
        Function::Cont => 1000.0,
        Function::Diode => 2.0,
        f => ranges::full_scale(f, m.range),
    };
    let below = |pct: u8| a < f64::from(pct) / 100.0 * fs;
    let (added, note) = match m.function {
        Function::Acv | Function::Aci if below(AC_FROM_PCT) => return Err(Unspecified::BelowRange(AC_FROM_PCT)),
        Function::Acv | Function::Aci => (0.0, Note::Sine45To1k),
        Function::Cap if !m.rel => return Err(Unspecified::NeedsRel),
        Function::Cap if below(CAP_FROM_PCT) => return Err(Unspecified::BelowRange(CAP_FROM_PCT)),
        Function::Ohm2 if !m.rel => (LEADS_OHM, Note::Leads),
        Function::Dcv if a > ABOVE_VOLT => (ABOVE_PER_VOLT * (a - ABOVE_VOLT), Note::Above500V),
        _ => (0.0, Note::None),
    };
    let counts = rate_counts(m.function, m.rate);
    let count = if counts == 0 { 0.0 } else { ranges::resolution(m.function, m.range, m.rate) };
    let value = spec.reading_pct / 100.0 * a + spec.range_pct / 100.0 * fs + added + f64::from(counts) * count;
    Ok(Limit { value, spec, added, note, counts })
}

/// A frequency's limit from its band; a period takes its frequency's relative limit (one is the other's
/// reciprocal, and the meter counts one to show either).
fn counter(f: Function, a: f64) -> Result<Limit, Unspecified> {
    let hz = if f == Function::Period { 1.0 / a } else { a };
    if !hz.is_finite() || hz < FREQ_FROM {
        return Err(Unspecified::OutOfBand);
    }
    let &(top, spec) = FREQ.iter().find(|(top, _)| hz <= *top).ok_or(Unspecified::OutOfBand)?;
    let in_hz = spec.reading_pct / 100.0 * hz + spec.range_pct / 100.0 * top;
    let value = if f == Function::Period { a * in_hz / hz } else { in_hz };
    Ok(Limit { value, spec, added: 0.0, note: Note::None, counts: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(model: Model, function: Function, range: u8, rate: Rate, value: f64, rel: bool) -> Result<f64, Unspecified> {
        limit(&Measured { model, function, range, rate, value, rel }).map(|u| u.value)
    }

    fn near(got: Result<f64, Unspecified>, want: f64) {
        let got = got.expect("a figure");
        assert!((got / want - 1.0).abs() < 1e-9, "{got} is not {want}");
    }

    /// Figures worked by hand from the data sheet's lines.
    #[test]
    fn the_dc_lines_by_hand() {
        use Function as F;
        use Model::{DM858, DM858E};
        // 64.52 mV on 100 mV: 0.03 % of 64.52 mV is 19.356 uV, 0.004 % of 100 mV is 4 uV
        near(of(DM858, F::Dcv, 0, Rate::Slow, 0.06452, false), 23.356e-6);
        near(of(DM858, F::Dcv, 0, Rate::Slow, -0.06452, false), 23.356e-6);
        near(of(DM858E, F::Dcv, 0, Rate::Slow, 0.06452, false), 42.712e-6);
        // 5 V on 10 V: 1.5 mV + 0.4 mV
        near(of(DM858, F::Dcv, 2, Rate::Slow, 5.0, false), 1.9e-3);
        // 800 V on 1000 V: 0.24 V + 0.03 V + 0.02 mV for each of the 300 V above 500
        near(of(DM858, F::Dcv, 4, Rate::Slow, 800.0, false), 0.24 + 0.03 + 0.006);
        near(of(DM858, F::Dcv, 4, Rate::Slow, 500.0, false), 0.15 + 0.03);
        // 5 mA on 10 mA: 0.095 % of 5 mA + 0.020 % of 10 mA
        near(of(DM858, F::Dci, 2, Rate::Slow, 5e-3, false), 4.75e-6 + 2e-6);
        // 470 Ohm on 1 kOhm: 0.235 + 0.2 Ohm, and the leads' 0.2 Ohm on 2-wire without REL
        near(of(DM858, F::Ohm4, 1, Rate::Slow, 470.0, false), 0.435);
        near(of(DM858, F::Ohm2, 1, Rate::Slow, 470.0, true), 0.435);
        near(of(DM858, F::Ohm2, 1, Rate::Slow, 470.0, false), 0.635);
        // 30 MOhm on 50 MOhm: 3 % of 30 MOhm + 0.05 % of 50 MOhm
        near(of(DM858, F::Ohm4, 6, Rate::Slow, 30e6, false), 0.9e6 + 25e3);
        // a 0.6 V junction on the diode's 2 V, 100 Ohm on continuity's 1 kOhm: both at their fixed rate
        near(of(DM858, F::Diode, 0, Rate::Fast, 0.6, false), 0.3e-3 + 3e-3);
        near(of(DM858, F::Cont, 0, Rate::Fast, 100.0, false), 0.3 + 1.5);
    }

    #[test]
    fn the_ac_capacitance_and_counter_lines_by_hand() {
        use Function as F;
        use Model::DM858;
        // 5 V on 10 V AC: 0.2 % of 5 V + 0.1 % of 10 V; below 5 % of the range the sheet says nothing
        near(of(DM858, F::Acv, 2, Rate::Slow, 5.0, false), 0.02);
        assert_eq!(of(DM858, F::Acv, 2, Rate::Slow, 0.49, false), Err(Unspecified::BelowRange(5)));
        near(of(DM858, F::Acv, 2, Rate::Slow, 0.5, false), 0.011);
        // 50 mA on 100 mA AC: the one current range with 0.30 %
        near(of(DM858, F::Aci, 3, Rate::Slow, 0.05, false), 0.15e-3 + 0.1e-3);
        // 0.47 uF on 1 uF: 1 % + 0.5 % of the range, with REL and from 10 % of the range
        near(of(DM858, F::Cap, 3, Rate::Slow, 0.47e-6, true), 4.7e-9 + 5e-9);
        assert_eq!(of(DM858, F::Cap, 3, Rate::Slow, 0.47e-6, false), Err(Unspecified::NeedsRel));
        assert_eq!(of(DM858, F::Cap, 3, Rate::Slow, 0.05e-6, true), Err(Unspecified::BelowRange(10)));
        // 1 kHz: 0.01 % of 1 kHz + 0.003 % of its band's 2 kHz; 60 kHz: 0.01 % + 0.006 % of 100 kHz
        near(of(DM858, F::Freq, 0, Rate::Slow, 1e3, false), 0.1 + 0.06);
        near(of(DM858, F::Freq, 0, Rate::Slow, 60e3, false), 6.0 + 6.0);
        near(of(DM858, F::Freq, 0, Rate::Slow, 2e3, false), 0.2 + 0.06);
        near(of(DM858, F::Freq, 0, Rate::Slow, 2001.0, false), 0.2001 + 0.6);
        assert_eq!(of(DM858, F::Freq, 0, Rate::Slow, 19.0, false), Err(Unspecified::OutOfBand));
        assert_eq!(of(DM858, F::Freq, 0, Rate::Slow, 100_001.0, false), Err(Unspecified::OutOfBand));
        // a 1 ms period is 1 kHz: the same share of the reading
        near(of(DM858, F::Period, 0, Rate::Slow, 1e-3, false), 1e-3 * 0.16 / 1e3);
        assert_eq!(of(DM858, F::Period, 0, Rate::Slow, 0.0, false), Err(Unspecified::OutOfBand));
    }

    #[test]
    fn what_the_sheet_does_not_list_has_no_figure() {
        use Function as F;
        use Model::{DM858, DM858E};
        assert_eq!(of(DM858, F::Sensor, 0, Rate::Slow, 23.5, false), Err(Unspecified::NoSpec));
        // 3 A is the DM858E's top current range, 10 A the DM858's; 10 mF is the DM858's only
        assert_eq!(of(DM858, F::Dci, 5, Rate::Slow, 2.0, false), Err(Unspecified::NoSpec));
        near(of(DM858E, F::Dci, 5, Rate::Slow, 2.0, false), 5e-3 + 0.3e-3);
        near(of(DM858, F::Dci, 6, Rate::Slow, 2.0, false), 5e-3 + 1e-3);
        assert_eq!(of(DM858E, F::Aci, 6, Rate::Slow, 2.0, false), Err(Unspecified::NoSpec));
        assert_eq!(of(DM858E, F::Cap, 7, Rate::Slow, 5e-3, true), Err(Unspecified::NoSpec));
        near(of(DM858, F::Cap, 7, Rate::Slow, 5e-3, true), 0.1e-3 + 0.05e-3);
        assert!(
            spec(DM858, F::Dcv, 5).is_none() && spec(DM858, F::Acv, 5).is_none() && spec(DM858, F::Ohm2, 7).is_none()
        );
    }

    /// docs/accuracy.md's tables are this module's: every range with a line on either model, in the ranges' order, and
    /// the counters' bands.
    #[test]
    fn the_accuracy_guide_matches_the_code() {
        use Function as F;
        use Model::{DM858, DM858E};
        let guide = include_str!("../../../../docs/accuracy.md");
        let table = guide.split("<!-- accuracy table:").nth(1).expect("the guide's table");
        let rows =
            |t: &'static str| t.lines().skip_while(|l| !l.starts_with('|')).skip(2).take_while(|l| l.starts_with('|'));
        let cell = |c: &str| {
            (c != "-").then(|| {
                let (a, b) = c.split_once(" + ").unwrap_or_else(|| panic!("not a line: {c}"));
                s(a.parse().expect(a), b.parse().expect(b))
            })
        };
        // a full scale as the range labels write it, in ASCII
        let label = |f: F, i: u8| {
            let (fs, unit) = match f {
                F::Diode => (2.0, "V"),
                F::Cont => (1000.0, "Ohm"),
                F::Dcv | F::Acv => (ranges::full_scale(f, i), "V"),
                F::Dci | F::Aci => (ranges::full_scale(f, i), "A"),
                F::Cap => (ranges::full_scale(f, i), "F"),
                _ => (ranges::full_scale(f, i), "Ohm"),
            };
            let (factor, prefix) = match fs {
                x if x < 1e-6 => (1e-9, "n"),
                x if x < 1e-3 => (1e-6, "u"),
                x if x < 1.0 => (1e-3, "m"),
                x if unit == "Ohm" && x >= 1e6 => (1e6, "M"),
                x if unit == "Ohm" && x >= 1e3 => (1e3, "k"),
                _ => (1.0, ""),
            };
            format!("{} {prefix}{unit}", (fs / factor).round())
        };
        let functions = [F::Dcv, F::Dci, F::Ohm2, F::Ohm4, F::Diode, F::Cont, F::Acv, F::Aci, F::Cap];
        let mut listed = std::collections::BTreeMap::new();
        for line in rows(table) {
            let c: Vec<&str> = line.split('|').map(str::trim).collect();
            let f = *functions.iter().find(|f| f.name() == c[1]).unwrap_or_else(|| panic!("no function: {line}"));
            let i = *listed.entry(f.name()).and_modify(|i| *i += 1).or_insert(0u8);
            assert_eq!(c[2], label(f, i), "{line}");
            assert_eq!((cell(c[3]), cell(c[4])), (spec(DM858, f, i), spec(DM858E, f, i)), "{line}");
        }
        for f in functions {
            // the diode's and continuity's one range answers to any index
            let ranges = if matches!(f, F::Diode | F::Cont) { 1 } else { 16 };
            let with_a_line =
                (0..ranges).filter(|&i| spec(DM858, f, i).is_some() || spec(DM858E, f, i).is_some()).count();
            assert_eq!(
                listed.get(f.name()).map(|&i| usize::from(i) + 1),
                Some(with_a_line),
                "{} in the guide",
                f.name()
            );
        }
        // the counters' bands: each starts where the one before ends, the first at FREQ_FROM
        let bands = guide.split("| Frequency | % of reading").nth(1).expect("the guide's frequency table");
        let hz = |t: &str| {
            let (n, unit) = t.split_once(' ').unwrap_or_else(|| panic!("not a frequency: {t}"));
            n.parse::<f64>().expect(n) * if unit == "kHz" { 1e3 } else { 1.0 }
        };
        let mut from = FREQ_FROM;
        let mut n = 0;
        for (line, &(top, line_spec)) in bands.lines().skip(2).take_while(|l| l.starts_with('|')).zip(&FREQ) {
            let c: Vec<&str> = line.split('|').map(str::trim).collect();
            let (lo, hi) = c[1].split_once(" to ").unwrap_or_else(|| panic!("not a band: {line}"));
            assert_eq!((hz(lo), hz(hi), cell(c[2])), (from, top, Some(line_spec)), "{line}");
            from = top;
            n += 1;
        }
        assert_eq!(n, FREQ.len());
    }

    /// Medium and Fast add one and two counts of their 4.5-digit read-out where the rate is the user's to choose.
    #[test]
    fn the_rates_the_sheet_does_not_cover_add_counts() {
        use Function as F;
        use Model::DM858;
        // 100 mV at 4.5 digits reads to 10 uV
        near(of(DM858, F::Dcv, 0, Rate::Medium, 0.06452, false), 23.356e-6 + 10e-6);
        near(of(DM858, F::Dcv, 0, Rate::Fast, 0.06452, false), 23.356e-6 + 20e-6);
        // 1 kOhm at 4.5 digits reads to 0.1 Ohm
        near(of(DM858, F::Ohm4, 1, Rate::Medium, 470.0, false), 0.435 + 0.1);
        assert_eq!(rate_counts(F::Dcv, Rate::Slow), 0);
        // 5 A on 10 A: the same 1 and 2 mA of 4.5 digits, in counts of the 5.5 a current shows
        let at =
            |rate| limit(&Measured { model: DM858, function: F::Dci, range: 6, rate, value: 5.0, rel: false }).unwrap();
        let slow = at(Rate::Slow).value;
        for (rate, amps, counts) in [(Rate::Slow, 0.0, 0), (Rate::Medium, 1e-3, 10), (Rate::Fast, 2e-3, 20)] {
            assert!((at(rate).value - slow - amps).abs() < 1e-12, "{rate:?}");
            assert_eq!(at(rate).counts, counts, "{rate:?}");
        }
        for f in [F::Cont, F::Diode, F::Cap, F::Freq, F::Period, F::Sensor] {
            for rate in [Rate::Slow, Rate::Medium, Rate::Fast] {
                assert_eq!(rate_counts(f, rate), 0, "{f:?} runs at the rate the manual fixes");
            }
        }
        let u =
            limit(&Measured { model: DM858, function: F::Ohm2, range: 1, rate: Rate::Fast, value: 470.0, rel: false })
                .unwrap();
        assert_eq!((u.counts, u.note, u.added), (2, Note::Leads, LEADS_OHM));
        assert_eq!(u.spec, Spec { reading_pct: 0.05, range_pct: 0.02 });
    }
}
