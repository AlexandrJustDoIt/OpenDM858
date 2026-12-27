// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Range tables of the DM858, as the stock app numbers them.
//!
//! The app sends a range index per function; `-1` means autorange. The full-scale values below are from the DM858
//! Series User Manual (the parameter tables 5.2–5.11: "Auto, 100 mV, 1 V, 10 V, 100 V, 1000 V" and so on).
//!
//! Continuity and diode have fixed ranges (the manual: "The ranges for continuity test and diode measurement are
//! fixed"), so [`table`] returns `None` for them; sensor has no selectable ranges either.

use super::frontend::WireFunction;

/// Full-scale values of DCV ranges, index 0..=4 (the manual: 100 mV, 1 V, 10 V, 100 V, 1000 V — no 750 V DC).
pub const DCV_VOLTAGE: [f64; 5] = [0.1, 1.0, 10.0, 100.0, 1000.0];
/// Full-scale values of ACV ranges, index 0..=4 (100 mV … 750 V; the 750 V range is AC only).
pub const ACV_VOLTAGE: [f64; 5] = [0.1, 1.0, 10.0, 100.0, 750.0];
/// Full-scale values of current ranges, index 0..=6 (the data sheet: 100 µA, 1 mA, 10 mA, 100 mA, 1 A, 3 A,
/// 10 A). How many of them a meter has, its fuses say ([`range_count`]).
pub const CURRENT: [f64; 7] = [100e-6, 1e-3, 10e-3, 100e-3, 1.0, 3.0, 10.0];
/// Full-scale values of resistance ranges, index 0..=6 (the manual: 100 Ω … 10 MΩ, 50 MΩ).
pub const RESISTANCE: [f64; 7] = [100.0, 1e3, 1e4, 1e5, 1e6, 1e7, 5e7];
/// Full-scale values of capacitance ranges, index 0..=7 (the manual: 1 nF … 10 mF).
pub const CAPACITANCE: [f64; 8] = [1e-9, 1e-8, 1e-7, 1e-6, 1e-5, 1e-4, 1e-3, 1e-2];
/// The input ranges of the frequency and period measurements, index 0..=4 (the manual: 100 mV … 750 V).
pub const FREQ_VOLTAGE: [f64; 5] = [0.1, 1.0, 10.0, 100.0, 750.0];

/// The documented full-scale table of a function, or `None` when its ranges are fixed (continuity, diode) or not
/// selectable (sensor).
pub const fn table(function: WireFunction) -> Option<&'static [f64]> {
    match function {
        WireFunction::Dcv => Some(&DCV_VOLTAGE),
        WireFunction::Acv => Some(&ACV_VOLTAGE),
        // the power functions range the amps
        WireFunction::Dci | WireFunction::Aci | WireFunction::DcPower | WireFunction::AcPower => Some(&CURRENT),
        WireFunction::Ohm2 | WireFunction::Ohm4 => Some(&RESISTANCE),
        WireFunction::Cap => Some(&CAPACITANCE),
        WireFunction::Period | WireFunction::Freq => Some(&FREQ_VOLTAGE),
        WireFunction::Cont | WireFunction::Diode | WireFunction::Sensor => None,
    }
}

/// Number of selectable range indices of a function (without autorange). Current and power end where the fuses in the
/// meter do ([`super::model::ten_amps`]).
pub fn range_count(function: WireFunction) -> usize {
    count_with(function, super::model::ten_amps())
}

/// [`range_count`] with fuses for 10 A, or with those for 3 A: the last current range is the 10 A one.
fn count_with(function: WireFunction, ten_amps: bool) -> usize {
    use WireFunction::{AcPower, Aci, DcPower, Dci};
    let all = table(function).map_or(0, <[f64]>::len);
    match function {
        Dci | Aci | DcPower | AcPower if !ten_amps => all - 1,
        _ => all,
    }
}

/// The stock's index of a range, which its rows, its relay bytes and its calibration files go by: ours, but for the two
/// top current ranges, where the stock has one. That one takes the shunt straight to the converter, to 10 A: our 10 A,
/// and AC current's 3 A, whose peaks 1 A's row does not hold. DC current's 3 A is measured as 1 A is, through the
/// amplifier: ten times the counts an ampere, to 4.5 A.
pub fn stock_index(function: WireFunction, range: i8) -> u8 {
    match (function, range) {
        (WireFunction::Dci, 5) => 4,
        _ if on_ten_amps(function, range) => 5,
        _ => range.max(0) as u8,
    }
}

/// Whether a range is measured on the stock's 10 A range ([`stock_index`]).
pub fn on_ten_amps(function: WireFunction, range: i8) -> bool {
    matches!((function, range), (WireFunction::Dci, 6) | (WireFunction::Aci, 5 | 6))
}

/// Full scale of a range index, or `0.0` for autorange and for functions whose table is unknown.
pub fn full_scale(function: WireFunction, range: i8) -> f64 {
    if range < 0 {
        return 0.0;
    }
    table(function).and_then(|t| t.get(range as usize)).copied().unwrap_or(0.0)
}

/// The most volts the power functions' path takes (the input divider's 10 kOhm tap: AD3 clips at 42 V).
pub const POWER_VOLTS: f64 = 40.0;

/// The full scale of a reading of `function` on `range`: the range's, but a power range is the amps' and its readings
/// are watts - its amps times [`POWER_VOLTS`].
pub fn reading_full_scale(function: WireFunction, range: i8) -> f64 {
    let fs = full_scale(function, range);
    if function.is_power() {
        fs * POWER_VOLTS
    } else {
        fs
    }
}

/// True when `range` is a valid index for this function (autorange included).
pub fn is_valid(function: WireFunction, range: i8) -> bool {
    range == -1 || (range >= 0 && (range as usize) < range_count(function))
}

/// Overrange factor of a range (Data Sheet: "20% over range on all ranges except DCV 1000 V, ACV 750 V,
/// DCI 10 A, 3 A, and ACI 10 A, 3 A"). A reading up to `full_scale * this` is shown; above it the meter
/// reports an overload. The top ranges have none.
pub fn overrange(function: WireFunction, range: i8) -> f64 {
    let none = match function {
        WireFunction::Dcv | WireFunction::Acv => range == 4,
        WireFunction::Dci | WireFunction::Aci | WireFunction::DcPower | WireFunction::AcPower => {
            range == 5 || range == 6
        }
        _ => false,
    };
    if none {
        1.0
    } else {
        1.2
    }
}

/// Where the converter itself runs out, as a share of the range's full scale: a reading beyond it is not a number but
/// "too much". The ACV ranges 100 mV to 10 V read through AD2, whose samples reach their rail (+-2^18) on a sine of
/// about 147 % of full scale - measured on 100 mV and 1 V (the peak hold at 178k counts at full scale, the rail from
/// about 147 %, the reading 0.1 % low at 150 % and 1.5 % at 160 %), 10 V at the same counts per percent of its range;
/// elsewhere the overrange is the limit. A wave with more crest than a sine reaches the rail sooner (the AC peaks
/// watch, stock_hw).
pub fn ceiling(function: WireFunction, range: i8) -> f64 {
    match function {
        WireFunction::Acv if (0..=2).contains(&range) => 1.47,
        _ => f64::INFINITY,
    }
}

/// The largest sample AD2 takes on a range of AC current or power, in amps, its mean and its peaks together: the data
/// word ends at 2.6 times AC current's full scale, the 3 A range runs the 10 A one's row, and power's ranges from 1 A
/// up count a third of AC current's. Infinite for the other functions.
pub fn peak_to(function: WireFunction, range: i8) -> f64 {
    let fs = 2.5 * full_scale(function, if range == 5 { 6 } else { range });
    match function {
        WireFunction::Aci => fs,
        WireFunction::DcPower | WireFunction::AcPower if range >= 4 => 3.0 * fs,
        WireFunction::DcPower | WireFunction::AcPower => fs,
        _ => f64::INFINITY,
    }
}

/// What AD2's peaks of a current may owe to the converter and not to the current, amps, by the shunt (330 Ohm, 3.3 Ohm,
/// 9 mOhm): the offsets - OP1's 2 mV at most, the converter's own - and how far the samples of a quiet input stray from
/// their mean: hum on the high shunt, noise on the others (docs/components/DCPower.md, The amps' peaks).
pub fn peak_doubt(range: i8) -> (f64, f64) {
    match range {
        ..=1 => (7e-6, 40e-6),
        2 | 3 => (0.7e-3, 0.4e-3),
        4 => (0.23, 0.01),
        _ => (0.3, 0.1),
    }
}

/// What a range set by hand shows, as a share of its full scale: where its converter is measured linear past the
/// overrange (docs/dm858-measurement.md), else the overrange or the converter's ceiling. The DC volt ranges to 10 V are
/// to 140 % - 100 mV and 1 V within 0.1 mV of a straight line there, their converter's counts ending just past it (at
/// 143 mV; between 1.40 and 1.42 V), 10 V within 1 mV of the 100 V range, ending after 14.6 V - and so are the AC volt
/// 100 mV and 1 V ranges, within 0.02 % of a straight line for a sine (against the range over them). Autorange keeps to
/// the overrange; between the two a reading is outside the data sheet.
pub fn shown_to(function: WireFunction, range: i8) -> f64 {
    match (function, range) {
        (WireFunction::Dcv, 0..=2) | (WireFunction::Acv, 0 | 1) => 1.4,
        _ => overrange(function, range).min(ceiling(function, range)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a range set by hand shows: 140 % where measured (DC volts to 10 V, AC volts to 1 V), else the overrange -
    /// or the converter's ceiling where that is lower, or full scale on a top range.
    #[test]
    fn a_range_set_by_hand_shows_to_its_measured_end() {
        assert_eq!(shown_to(WireFunction::Dcv, 0), 1.4);
        assert_eq!(shown_to(WireFunction::Dcv, 1), 1.4);
        assert_eq!(shown_to(WireFunction::Dcv, 2), 1.4);
        assert_eq!(shown_to(WireFunction::Dcv, 3), 1.2, "100 V: the data sheet's 120 %");
        assert_eq!(shown_to(WireFunction::Dcv, 4), 1.0, "the top range has no overrange");
        assert_eq!(shown_to(WireFunction::Acv, 0), 1.4, "AC volts 100 mV and 1 V: measured to 140 % on a sine");
        assert_eq!(shown_to(WireFunction::Acv, 1), 1.4);
        assert_eq!(
            shown_to(WireFunction::Acv, 2),
            1.2,
            "10 V: the data sheet's 120 %, its front end not measured past 7 V"
        );
        assert_eq!(shown_to(WireFunction::Acv, 3), 1.2);
        assert!(shown_to(WireFunction::Acv, 1) < ceiling(WireFunction::Acv, 1), "short of AD2's rail on a sine");
    }

    #[test]
    fn documented_tables() {
        assert_eq!(range_count(WireFunction::Dcv), 5);
        assert_eq!(range_count(WireFunction::Acv), 5);
        assert_eq!(range_count(WireFunction::Ohm2), 7);
        assert_eq!(range_count(WireFunction::Cap), 8);
        assert_eq!(range_count(WireFunction::Freq), 5);
        assert_eq!(full_scale(WireFunction::Dcv, 4), 1000.0);
        assert_eq!(full_scale(WireFunction::Acv, 4), 750.0);
        assert_eq!(full_scale(WireFunction::Dci, 5), 3.0);
        assert_eq!(full_scale(WireFunction::Dci, 6), 10.0);
        assert_eq!(full_scale(WireFunction::Ohm4, 6), 5e7);
        assert_eq!(full_scale(WireFunction::Dcv, -1), 0.0);
    }

    /// Current and power end at 10 A, or at 3 A with fuses for that; the other functions do not ask.
    #[test]
    fn the_current_ranges_end_where_the_fuses_do() {
        use WireFunction::{AcPower, Aci, Cap, Cont, DcPower, Dci, Dcv, Ohm2};
        let top = |f, ten| full_scale(f, count_with(f, ten) as i8 - 1);
        for f in [Dci, Aci, DcPower, AcPower] {
            assert_eq!((top(f, true), top(f, false)), (10.0, 3.0), "{f:?}");
        }
        for f in [Dcv, Ohm2, Cap, Cont] {
            assert_eq!(count_with(f, true), count_with(f, false), "{f:?}");
        }
    }

    /// Every range goes by its own index in the stock, but the two top current ranges: DC current's 3 A by 1 A's, the
    /// others by the stock's 10 A.
    #[test]
    fn the_stock_has_one_top_current_range() {
        use WireFunction::{Aci, Cap, Dci, Dcv, Ohm2};
        assert_eq!([4, 5, 6].map(|r| stock_index(Dci, r)), [4, 4, 5]);
        assert_eq!([4, 5, 6].map(|r| stock_index(Aci, r)), [4, 5, 5]);
        for f in [Dcv, Ohm2, Cap] {
            for r in 0..range_count(f) {
                assert_eq!(usize::from(stock_index(f, r as i8)), r, "{f:?}");
            }
        }
        assert!(on_ten_amps(Dci, 6) && on_ten_amps(Aci, 5) && !on_ten_amps(Dci, 5) && !on_ten_amps(Ohm2, 6));
    }

    #[test]
    fn overrange_follows_the_data_sheet() {
        assert_eq!(overrange(WireFunction::Dcv, 3), 1.2); // 100 V: 20%
        assert_eq!(overrange(WireFunction::Dcv, 4), 1.0); // 1000 V: none
        assert_eq!(overrange(WireFunction::Acv, 4), 1.0); // 750 V: none
        assert_eq!(overrange(WireFunction::Dci, 4), 1.2); // 1 A: 20%
        assert_eq!(overrange(WireFunction::Dci, 5), 1.0); // 3 A: none
        assert_eq!(overrange(WireFunction::Aci, 6), 1.0); // 10 A: none
        assert_eq!(overrange(WireFunction::Ohm2, 6), 1.2);
        assert_eq!(overrange(WireFunction::Diode, -1), 1.2);
    }

    #[test]
    fn fixed_ranges_have_no_table() {
        for f in [WireFunction::Cont, WireFunction::Diode, WireFunction::Sensor] {
            assert_eq!(table(f), None);
            assert_eq!(range_count(f), 0);
            assert!(!is_valid(f, 0));
            assert!(is_valid(f, -1));
        }
    }
}
