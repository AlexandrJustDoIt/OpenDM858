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
/// 10 A). The DM858E stock limits itself to 3 A in software; the hardware is the same, so the table is the
/// DM858's everywhere.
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
        WireFunction::Dci | WireFunction::Aci => Some(&CURRENT),
        WireFunction::Ohm2 | WireFunction::Ohm4 => Some(&RESISTANCE),
        WireFunction::Cap => Some(&CAPACITANCE),
        WireFunction::Period | WireFunction::Freq => Some(&FREQ_VOLTAGE),
        WireFunction::Cont | WireFunction::Diode | WireFunction::Sensor => None,
    }
}

/// Number of selectable range indices of a function (without autorange). The current functions end
/// at the model's top range: the DM858E has no 10 A (its stock limits the current to 3 A).
pub fn range_count(function: WireFunction) -> usize {
    let Some(t) = table(function) else { return 0 };
    match function {
        WireFunction::Dci | WireFunction::Aci => t.len().min(super::model::model().top_current() as usize + 1),
        _ => t.len(),
    }
}

/// Full scale of a range index, or `0.0` for autorange and for functions whose table is unknown.
pub fn full_scale(function: WireFunction, range: i8) -> f64 {
    if range < 0 {
        return 0.0;
    }
    table(function).and_then(|t| t.get(range as usize)).copied().unwrap_or(0.0)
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
        WireFunction::Dci | WireFunction::Aci => range == 5 || range == 6,
        _ => false,
    };
    if none {
        1.0
    } else {
        1.2
    }
}

/// Where the converter itself runs out, as a share of the range's full scale: a reading beyond it is not a number but
/// "too much". The ACV ranges 100 mV to 10 V read through the RMS converter, whose output rails at about 105 % of full
/// scale (`SQ_FS` in the decode), below their documented 20 % overrange; elsewhere the overrange is the limit.
/// Provisional until the overload points are measured on the meter.
pub fn ceiling(function: WireFunction, range: i8) -> f64 {
    match function {
        WireFunction::Acv if (0..=2).contains(&range) => 1.05,
        _ => f64::INFINITY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_tables() {
        assert_eq!(range_count(WireFunction::Dcv), 5);
        assert_eq!(range_count(WireFunction::Acv), 5);
        assert_eq!(range_count(WireFunction::Dci), 7);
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
