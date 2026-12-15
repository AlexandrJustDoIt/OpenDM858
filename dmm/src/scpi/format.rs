// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Responses as Keysight's Truevolt meters write them (IEEE 488.2 chapter 8): a real number with nine significant
//! digits and its signs (`+1.00520000E+01`), an integer with its sign (`+32`), a boolean as `0` or `1`, a string in
//! double quotes, binary data in a definite-length block (`#<n><length><bytes>`).
//!
//! An overload is written as 9.9E+37 with the sign of the reading, a reading without a number (a counter with no
//! signal) as +9.91E+37.

use crate::core::reading::Status;

/// The value SCPI gives an overload, signed by the reading.
pub const OVERLOAD: f64 = 9.9e37;
/// The value SCPI gives a reading without a number.
pub const NO_DATA: f64 = 9.91e37;

/// A real number: `+1.00000000E+01`, `-4.57553816E-05`, `+0.00000000E+00`.
pub fn nr3(v: f64) -> String {
    if v.is_nan() {
        return nr3(NO_DATA);
    }
    if v.is_infinite() {
        return nr3(OVERLOAD.copysign(v));
    }
    let s = format!("{:.8e}", v.abs());
    let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let sign = if v < 0.0 { '-' } else { '+' };
    format!("{sign}{mantissa}E{exp:+03}")
}

/// An integer: `+32`, `-1`, `+0`.
pub fn nr1(v: i64) -> String {
    format!("{v:+}")
}

/// A boolean: `1` or `0`.
pub fn boolean(b: bool) -> String {
    if b { "1" } else { "0" }.to_string()
}

/// A string, double-quoted, its quotes doubled.
pub fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// The value a reading is written as: its overload or its absence of a number by their codes.
pub fn reading_value(value: f64, status: Status) -> f64 {
    if status.intersects(Status::OVERLOAD | Status::SATURATED) {
        OVERLOAD.copysign(if value.is_nan() { 1.0 } else { value })
    } else if !value.is_finite() || status.contains(Status::NO_SIGNAL) {
        NO_DATA
    } else {
        value
    }
}

/// A reading as text.
pub fn reading(value: f64, status: Status) -> String {
    nr3(reading_value(value, status))
}

/// A definite-length block: `#<digits of the length><length><bytes>`; an empty one is `#10`.
pub fn block(data: &[u8]) -> Vec<u8> {
    let len = data.len().to_string();
    let mut out = Vec::with_capacity(2 + len.len() + data.len());
    out.push(b'#');
    out.extend_from_slice(len.len().to_string().as_bytes());
    out.extend_from_slice(len.as_bytes());
    out.extend_from_slice(data);
    out
}

/// Values as IEEE 754 doubles in a definite-length block, most significant byte first (NORMal) or last (SWAPped).
pub fn real64(values: &[f64], swapped: bool) -> Vec<u8> {
    let mut data = Vec::with_capacity(values.len() * 8);
    for v in values {
        data.extend_from_slice(&if swapped { v.to_le_bytes() } else { v.to_be_bytes() });
    }
    block(&data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_keysight_writes_them() {
        assert_eq!(nr3(10.052), "+1.00520000E+01");
        assert_eq!(nr3(-4.575538157e-5), "-4.57553816E-05");
        assert_eq!(nr3(0.0), "+0.00000000E+00");
        assert_eq!(nr3(-0.0), "+0.00000000E+00");
        assert_eq!(nr3(1e-15), "+1.00000000E-15");
        assert_eq!(nr3(OVERLOAD), "+9.90000000E+37");
        assert_eq!(nr3(f64::NEG_INFINITY), "-9.90000000E+37");
        assert_eq!(nr3(f64::NAN), "+9.91000000E+37");
        assert_eq!(nr1(32), "+32");
        assert_eq!(nr1(-1), "-1");
        assert_eq!(nr1(0), "+0");
        assert_eq!(boolean(true), "1");
        assert_eq!(quoted("say \"hi\""), "\"say \"\"hi\"\"\"");
    }

    #[test]
    fn readings_keep_overload_and_no_data_apart() {
        assert_eq!(reading(1.5, Status::NONE), "+1.50000000E+00");
        assert_eq!(reading(f64::INFINITY, Status::OVERLOAD | Status::SATURATED), "+9.90000000E+37");
        assert_eq!(reading(-12.0, Status::OVERLOAD), "-9.90000000E+37");
        assert_eq!(reading(f64::NAN, Status::NONE), "+9.91000000E+37");
        assert_eq!(reading(0.0, Status::NO_SIGNAL), "+9.91000000E+37");
    }

    #[test]
    fn blocks() {
        assert_eq!(block(b""), b"#10");
        assert_eq!(block(b"hello"), b"#15hello");
        assert_eq!(&block(&[0u8; 1234])[..6], b"#41234");
        let b = real64(&[1.0], false);
        assert_eq!(b, [b'#', b'1', b'8', 0x3f, 0xf0, 0, 0, 0, 0, 0, 0]);
        let b = real64(&[1.0], true);
        assert_eq!(&b[3..], &[0, 0, 0, 0, 0, 0, 0xf0, 0x3f]);
    }
}
