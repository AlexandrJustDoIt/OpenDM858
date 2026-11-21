// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Range tables of the DM858, as the stock app numbers them.
//!
//! The app sends a range index per function; `-1` means autorange. The full-scale values below are taken from the range
//! labels the stock app shows (`100 mV` … `1000 V`, `100 µA` … `10 A`, `100 Ω` … `100 MΩ`).
//!
//! Only voltage, current and resistance have a documented table. The stock protocol also has indices for capacitance,
//! continuity, diode, period, frequency and sensor, but their range lists were not recovered from the app, so
//! [`table`] returns `None` for them instead of guessing. A real front end will fill these in once measured.

use super::frontend::WireFunction;

/// Full-scale values of DCV ranges, index 0..=5.
pub const DCV_VOLTAGE: [f64; 6] = [0.1, 1.0, 10.0, 100.0, 750.0, 1000.0];
/// Full-scale values of ACV ranges, index 0..=4 (no 1000V range in stock).
pub const ACV_VOLTAGE: [f64; 5] = [0.1, 1.0, 10.0, 100.0, 750.0];
/// Full-scale values of current ranges, index 0..=5.
pub const CURRENT: [f64; 6] = [100e-6, 1e-3, 10e-3, 100e-3, 1.0, 10.0];
/// Full-scale values of resistance ranges, index 0..=6.
pub const RESISTANCE: [f64; 7] = [100.0, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8];

/// The documented full-scale table of a function, or `None` when its ranges are not known yet.
pub const fn table(function: WireFunction) -> Option<&'static [f64]> {
    match function {
        WireFunction::Dcv => Some(&DCV_VOLTAGE),
        WireFunction::Acv => Some(&ACV_VOLTAGE),
        WireFunction::Dci | WireFunction::Aci => Some(&CURRENT),
        WireFunction::Ohm2 | WireFunction::Ohm4 => Some(&RESISTANCE),
        WireFunction::Cap
        | WireFunction::Cont
        | WireFunction::Diode
        | WireFunction::Period
        | WireFunction::Freq
        | WireFunction::Sensor => None,
    }
}

/// Number of selectable range indices of a function (without autorange).
pub fn range_count(function: WireFunction) -> usize {
    table(function).map_or(0, <[f64]>::len)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_tables() {
        assert_eq!(range_count(WireFunction::Dcv), 6);
        assert_eq!(range_count(WireFunction::Acv), 5);
        assert_eq!(range_count(WireFunction::Dci), 6);
        assert_eq!(range_count(WireFunction::Ohm2), 7);
        assert_eq!(full_scale(WireFunction::Dcv, 4), 750.0);
        assert_eq!(full_scale(WireFunction::Acv, 4), 750.0);
        assert_eq!(full_scale(WireFunction::Dci, 0), 100e-6);
        assert_eq!(full_scale(WireFunction::Ohm4, 6), 1e8);
        assert_eq!(full_scale(WireFunction::Dcv, -1), 0.0);
    }

    #[test]
    fn unknown_tables_do_not_guess() {
        for f in [WireFunction::Cap, WireFunction::Freq, WireFunction::Sensor] {
            assert_eq!(table(f), None);
            assert_eq!(range_count(f), 0);
            assert!(!is_valid(f, 0));
            assert!(is_valid(f, -1));
        }
    }
}
