// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! How a reading is written out. SCPI writes an overload as +/-9.9E+37 by its sign and a reading without a number as
//! 9.91E+37 (Keysight's "no data"), never one as the other.

use super::reading::{Reading, Status};
use crate::reading::scpi_number;

/// The SCPI overload value (signed by the reading).
pub const OVERLOAD: f64 = 9.9e37;
/// The SCPI value of a reading without a number.
pub const NO_DATA: f64 = 9.91e37;
/// The decimals SCPI writes a number with, as the DM858's stock firmware does: `-6.25665493E-06`.
pub const DECIMALS: u8 = 8;

/// A value as SCPI writes it, `digits` decimals in scientific notation.
pub fn scpi_value(value: f64, status: Status, digits: u8) -> String {
    let v = if status.intersects(Status::OVERLOAD | Status::SATURATED) {
        if value.is_sign_negative() {
            -OVERLOAD
        } else {
            OVERLOAD
        }
    } else if !value.is_finite() || status.contains(Status::NO_SIGNAL) {
        NO_DATA
    } else {
        value
    };
    scpi_number(v, digits)
}

/// A reading's value as SCPI writes it.
pub fn scpi(r: &Reading, digits: u8) -> String {
    scpi_value(r.value, r.status, digits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overload_and_no_data_stay_apart() {
        assert_eq!(scpi_value(1.5, Status::NONE, 6), "1.500000E+00");
        assert_eq!(scpi_value(f64::INFINITY, Status::OVERLOAD | Status::SATURATED, 6), "9.900000E+37");
        assert_eq!(scpi_value(-12.0, Status::OVERLOAD, 6), "-9.900000E+37");
        assert_eq!(scpi_value(f64::NAN, Status::NONE, 6), "9.910000E+37");
        assert_eq!(scpi_value(0.0, Status::NO_SIGNAL, 6), "9.910000E+37");
    }

    #[test]
    fn numbers_are_written_as_the_stock_writes_them() {
        // the stock's answers: -6.25665493E-06, 0.00000000E+00, 1.00000000E-01
        assert_eq!(scpi_value(-6.25665493e-6, Status::NONE, DECIMALS), "-6.25665493E-06");
        assert_eq!(scpi_value(0.0, Status::NONE, DECIMALS), "0.00000000E+00");
        assert_eq!(scpi_value(-0.0, Status::NONE, DECIMALS), "0.00000000E+00");
        assert_eq!(scpi_value(0.1, Status::NONE, DECIMALS), "1.00000000E-01");
        assert_eq!(scpi_value(1234.5, Status::OVERLOAD, DECIMALS), "9.90000000E+37");
    }
}
