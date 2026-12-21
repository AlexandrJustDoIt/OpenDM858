// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! A reading as a read-out shows it, and its formatting: a core reading (`crate::core::reading`) through the active
//! calculation, labelled with its function, range and unit. The app builds it from the core's snapshot; the number
//! format SCPI shares lives here too ([`scpi_number`]).

use crate::core::reading::Status;
use crate::settings::{Function, Range};
pub use opendm858_hal::dm858::frontend::PowerParts;

/// Unit of a reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Volt,
    Amp,
    Ohm,
    Farad,
    Hertz,
    Second,
    DegreeCelsius,
    DegreeFahrenheit,
    Kelvin,
    Watt,
    /// No unit (a ratio, e.g. after a dB calculation).
    None,
}

impl Unit {
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Volt => "V",
            Self::Amp => "A",
            Self::Ohm => "Ω",
            Self::Farad => "F",
            Self::Hertz => "Hz",
            Self::Second => "s",
            Self::DegreeCelsius => "°C",
            Self::DegreeFahrenheit => "°F",
            Self::Kelvin => "K",
            Self::Watt => "W",
            Self::None => "",
        }
    }
}

/// One measurement, after the user calculation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    /// The measured value before `REL`/`dB`/statistics.
    pub raw: f64,
    /// The value the meter shows: `raw` with the active calculation applied.
    pub value: f64,
    pub function: Function,
    pub range: Range,
    /// The front end reported an overload.
    pub overload: bool,
    /// What the core said of the reading it came from: uncalibrated, beyond the calibration points, a filter still
    /// filling, and the rest.
    pub status: Status,
    /// Unit of `value`; `None` when a calculation replaced it (`dB`, `dBm`).
    pub unit: Unit,
    /// Name of the active calculation, for the UI and SCPI status (`REL` with REL on and no other).
    pub calculation: Option<&'static str>,
    /// REL's relative value while REL is on: `value` is less it, a statistic's too.
    pub rel: Option<f64>,
    /// Monotonic timestamp in nanoseconds.
    pub timestamp_ns: u64,
    /// Duty cycle in percent, when measured (frequency/period counter mode).
    pub duty_pct: Option<f64>,
    /// The chip's internal (cold-junction) temperature in degrees C when the front end sampled it - the Sensor
    /// function's cold-junction sequence; `None` otherwise.
    pub internal_temp_c: Option<f64>,
    /// The power functions' volts and amps the watts came from.
    pub power: Option<PowerParts>,
    /// The count the reading's block decoded from, in the calibration files' count space, before the filter and dB:
    /// what a calibration step averages. None where no calibration points decode the function.
    pub count: Option<f64>,
}

impl Reading {
    /// Common case: no calculation.
    pub fn new(raw: f64, function: Function, range: Range, overload: bool, timestamp_ns: u64) -> Self {
        Self {
            raw,
            value: raw,
            function,
            range,
            overload,
            status: if overload { Status::OVERLOAD } else { Status::NONE },
            unit: function.unit(),
            calculation: None,
            rel: None,
            timestamp_ns,
            duty_pct: None,
            internal_temp_c: None,
            power: None,
            count: None,
        }
    }

    /// SCPI answer. Overload is `9.9E+37`, as on the 34401A and the DM858; `digits` is the number of significant
    /// digits after the decimal point (4..=7).
    pub fn scpi(&self, digits: u8) -> String {
        if self.overload {
            return "9.9E+37".into();
        }
        scpi_number(self.value, digits)
    }

    /// Human-readable value with an SI prefix, e.g. `1.234567 V`, `999.98 mΩ`, `OL`.
    pub fn display(&self) -> String {
        if self.overload {
            return "OL".into();
        }
        if !self.value.is_finite() {
            return "---".into();
        }
        if let Some(name) = self.calculation {
            if name == "dB" || name == "dBm" {
                return format!("{:.3} {name}", self.value);
            }
        }
        let (scaled, prefix) = si_prefix(self.value);
        let digits = if scaled.abs() >= 100.0 {
            2
        } else if scaled.abs() >= 10.0 {
            3
        } else {
            4
        };
        let mut out = format!("{scaled:.digits$} {prefix}{}", self.unit.symbol());
        if self.function == Function::Cont {
            out = format!("{scaled:.3} Ω");
        }
        out
    }
}

/// Formats a value the way a SCPI DMM answers: `1.23400000E+00`, `digits` decimals (the SCPI session writes
/// `core::format::DECIMALS`, as the stock firmware). Zero is written without a sign.
pub fn scpi_number(value: f64, digits: u8) -> String {
    if !value.is_finite() {
        return "9.9E+37".into();
    }
    let value = if value == 0.0 { 0.0 } else { value };
    let digits = digits.clamp(0, 12) as usize;
    let s = format!("{:.*e}", digits, value);
    // Rust writes `1.234e5`; SCPI wants `1.234000E+05`.
    let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    format!("{mantissa}E{exp:+03}")
}

/// Scales a value to `1..1000` and returns the matching SI prefix.
fn si_prefix(v: f64) -> (f64, &'static str) {
    let a = v.abs();
    if a == 0.0 || !a.is_finite() {
        return (v, "");
    }
    const STEPS: [(f64, &str); 9] = [
        (1e9, "G"),
        (1e6, "M"),
        (1e3, "k"),
        (1.0, ""),
        (1e-3, "m"),
        (1e-6, "µ"),
        (1e-9, "n"),
        (1e-12, "p"),
        (1e-15, "f"),
    ];
    // Pick the largest step that keeps |scaled| >= 1.
    let mut chosen = STEPS[STEPS.len() - 1];
    for &(factor, prefix) in &STEPS {
        if a >= factor {
            chosen = (factor, prefix);
            break;
        }
    }
    (v / chosen.0, chosen.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scpi_uses_uppercase_exponent_with_sign() {
        let r = Reading::new(1.234_567, Function::Dcv, Range::Auto, false, 0);
        assert_eq!(r.scpi(6), "1.234567E+00");
        assert_eq!(r.scpi(3), "1.235E+00");
        let small = Reading::new(0.000_123, Function::Dcv, Range::Auto, false, 0);
        assert_eq!(small.scpi(3), "1.230E-04");
    }

    #[test]
    fn overload_is_9_9e37() {
        let mut r = Reading::new(f64::INFINITY, Function::Dcv, Range::Index(0), true, 0);
        assert_eq!(r.scpi(6), "9.9E+37");
        r.overload = false;
        assert_eq!(r.display(), "---");
    }

    #[test]
    fn display_uses_si_prefixes() {
        let r = Reading::new(1.234_567, Function::Dcv, Range::Auto, false, 0);
        assert_eq!(r.display(), "1.2346 V");
        let r = Reading::new(0.000_123_4, Function::Dci, Range::Auto, false, 0);
        assert_eq!(r.display(), "123.40 µA");
        let r = Reading::new(999.0, Function::Ohm2, Range::Auto, false, 0);
        assert_eq!(r.display(), "999.00 Ω");
    }

    #[test]
    fn math_units_replace_the_function_unit() {
        let mut r = Reading::new(-20.0, Function::Dcv, Range::Auto, false, 0);
        r.calculation = Some("dB");
        assert_eq!(r.display(), "-20.000 dB");
    }
}
