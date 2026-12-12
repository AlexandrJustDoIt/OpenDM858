// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The reading and the range as text, as the screen shows them.

use opendm858_dmm::{Function, Meter, Range, Rate, Reading, Unit};
use opendm858_hal::dm858::range;

use super::App;

impl App {
    /// Number part and unit part of the main read-out, e.g. `("099.996", "mV")`.
    pub fn main_parts(&self) -> (String, String) {
        read_parts(self.last.as_ref(), self.meter.settings().rate)
    }

    /// The main read-out as one string, `100.00 mV`; the form scripts compare against.
    pub fn main_text(&self) -> String {
        join(self.main_parts())
    }

    /// Number part and unit part of the 2ND read-out; empty when 2ND is off.
    pub fn second_parts(&self) -> (String, String) {
        self.second.as_ref().map_or_else(|| (String::new(), String::new()), |s| read_parts(s.last.as_ref(), s.meter.settings().rate))
    }

    /// One line for the REPL: screen, read-outs, range, math, hold and the frame count.
    pub fn status(&self) -> String {
        let s = self.meter.settings();
        format!(
            "[{}] {} | 2ND {} | {} | {} | {} | {} | frame {}",
            self.screen.name(),
            self.main_text(),
            self.second_text(),
            s.function.name(),
            self.range_label(),
            if self.meter.is_holding() { "HOLD" } else { "RUN" },
            self.meter.calculation().name(),
            self.frames
        )
    }

    /// The 2ND read-out as one string, or `off`.
    pub fn second_text(&self) -> String {
        match self.second.as_ref() {
            Some(_) => join(self.second_parts()),
            None => "off".into(),
        }
    }

    pub fn trend_interval_label(&self) -> String {
        match self.trend_ms {
            0 => "Auto".to_string(),
            ms => format!("{ms} ms"),
        }
    }

    /// Label of the active range of the main measurement: `AUTO`, `AUTO 1 V`, or the full scale of a fixed range.
    /// For continuity, shows the continuity threshold.
    pub fn range_label(&self) -> String {
        let s = self.meter.settings();
        if s.function == Function::Cont {
            format!("THR {:.0}Ω", self.cont_threshold)
        } else if s.function == Function::Sensor {
            super::action::sensor_label(s)
        } else {
            range_text(&self.meter, self.last.as_ref())
        }
    }

    /// Label of the 2ND range, or empty when 2ND is off.
    pub fn second_range_label(&self) -> String {
        self.second.as_ref().map_or_else(String::new, |s| {
            let ss = s.meter.settings();
            if ss.function == Function::Cont {
                format!("THR {:.0}Ω", self.cont_threshold)
            } else if ss.function == Function::Sensor {
                super::action::sensor_label(ss)
            } else {
                range_text(&s.meter, s.last.as_ref())
            }
        })
    }
}

pub(super) fn join((n, u): (String, String)) -> String {
    if u.is_empty() {
        n
    } else {
        format!("{n} {u}")
    }
}

/// Six digits in three integer and three decimal places, with an SI prefix: `100.00 mV`, `001.234 kΩ`.
/// The Slow rate is the high-resolution one and shows a fourth decimal: `099.9960 mV`.
pub fn read_parts(r: Option<&Reading>, rate: Rate) -> (String, String) {
    let Some(r) = r else {
        return ("---".into(), String::new());
    };
    if r.overload {
        return ("OL".into(), String::new());
    }
    if !r.value.is_finite() {
        return ("---".into(), String::new());
    }
    if matches!(r.calculation, Some("dB" | "dBm")) {
        return (format!("{:.3}", r.value), r.calculation.unwrap_or("").into());
    }
    if r.function == Function::Diode {
        let s = format!("{:.6}", r.value.abs());
        let sign = if r.value.is_sign_negative() { "-" } else { "" };
        return (format!("{sign}{s}"), "V".into());
    }
    // the digits of the advertised resolution: Slow is 5.5 digits (six shown), Medium and Fast are 4.5 (five). One
    // digit more shows the ADC noise in the extra place and the reading looks much noisier than it is.
    let digits: usize = if rate == Rate::Slow { 6 } else { 5 };
    // As on a bench meter the RANGE sets the unit's prefix and the decimals, not the value: a short on the 100 ohm
    // range reads 0.01 ohm, not 1.2 milliohm one moment and 800 microohm the next (the value-chosen prefix did that)
    let (scaled, prefix, int_places) = match value_scale(r) {
        Some((factor, prefix, places)) => (r.value / factor, prefix, places),
        None => {
            let (scaled, prefix) = si_prefix(r.value);
            (scaled, prefix, 3)
        }
    };
    let dec = digits.saturating_sub(int_places);
    let width = dec + int_places + 1;
    (no_leading_zeros(&format!("{scaled:0width$.dec$}")), format!("{prefix}{}", r.unit.symbol()))
}

/// The reading's scale from its range: the factor to divide by, the prefix, and the integer places of the range's
/// full scale (100 mV: 1e-3, "m", 3; 1 kOhm: 1e3, "k", 1). `None` where the value chooses: frequency and period are
/// counted (their range is the input's amplitude, not the value's). Continuity is in ohms, a temperature unprefixed.
fn value_scale(r: &Reading) -> Option<(f64, &'static str, usize)> {
    match r.function {
        Function::Freq | Function::Period | Function::Diode => None,
        Function::Cont => Some((1.0, "", 3)),
        _ if r.unit.symbol().contains('\u{b0}') => Some((1.0, "", 3)),
        f => {
            let Range::Index(i) = r.range else { return None };
            let fs = range::full_scale(f.wire(), i as i8);
            if !(fs > 0.0 && fs.is_finite()) {
                return None;
            }
            // Volts and amperes keep their base unit on the top range, as the range label does: 1000 V reads
            // `230.00 V` with four integer places, not `0.23000 kV` (same resolution, the unit of the range).
            if r.unit != Unit::Ohm && fs >= 1e3 && fs < 1e4 {
                return Some((1.0, "", 4));
            }
            let (scaled, prefix) = si_prefix(fs);
            let factor = fs / scaled;
            // 1 -> 1 place, 10 -> 2, 100 -> 3 (a full scale of 50 MOhm has two)
            let places = (scaled.abs().log10().floor() as usize + 1).clamp(1, 3);
            Some((factor, prefix, places))
        }
    }
}

/// The leading zeros of the integer places go, as on a meter's display (the value is right-aligned, so the digits
/// stay where they are): `002.50` -> `2.50`, `-000.123` -> `-0.123`, `100.00` stays.
pub fn no_leading_zeros(s: &str) -> String {
    let (sign, digits) = match s.strip_prefix('-') {
        Some(d) => ("-", d),
        None => ("", s),
    };
    let int_len = digits.find('.').unwrap_or(digits.len());
    let zeros = digits[..int_len].bytes().take_while(|&b| b == b'0').count().min(int_len.saturating_sub(1));
    format!("{sign}{}", &digits[zeros..])
}

pub(super) fn range_text(meter: &Meter, last: Option<&Reading>) -> String {
    let s = meter.settings();
    match s.range {
        Range::Auto => match last.map(|r| r.range) {
            Some(Range::Index(i)) => format!("AUTO {}", full_scale_label(s.function, i)),
            _ => "AUTO".into(),
        },
        Range::Index(i) => full_scale_label(s.function, i),
    }
}

/// Scales a value to `1..1000` with an SI prefix, as the meter's six-digit read-out does. Zero keeps no prefix.
pub(super) fn si_prefix(v: f64) -> (f64, &'static str) {
    let a = v.abs();
    if a == 0.0 || !a.is_finite() {
        return (v, "");
    }
    const STEPS: [(f64, &str); 7] = [(1e6, "M"), (1e3, "k"), (1.0, ""), (1e-3, "m"), (1e-6, "µ"), (1e-9, "n"), (1e-12, "p")];
    for (factor, prefix) in STEPS {
        if a >= factor {
            return (v / factor, prefix);
        }
    }
    (v / 1e-12, "p")
}

/// Full scale of a fixed range as the stock labels write it: `100 mV`, `1000 V`, `10 kΩ`, `50 MΩ`.
pub fn full_scale_label(f: Function, index: u8) -> String {
    let fs = range::full_scale(f.wire(), index as i8);
    if fs <= 0.0 {
        return match f {
            Function::Diode => "2.1 V".into(),
            Function::Cont => "1 kΩ".into(),
            _ => "AUTO".into(),
        };
    }
    // Frequency and period are counted on the input's amplitude ranges (the data sheet's "Frequency and Period
    // Characteristics": Range "100 mV to 750 V", while "Frequency Range" is its own column) - a range is volts
    // there; hertz and seconds are what the counter reads, not what a range measures.
    let unit = match f {
        Function::Freq | Function::Period => Unit::Volt,
        _ => f.unit(),
    };
    let (factor, prefix) = if fs < 1.0 {
        if fs < 1e-3 {
            (1e-6, "µ")
        } else {
            (1e-3, "m")
        }
    } else if unit == Unit::Ohm && fs >= 1e6 {
        (1e6, "M")
    } else if unit == Unit::Ohm && fs >= 1e3 {
        (1e3, "k")
    } else {
        (1.0, "")
    };
    let n = (fs / factor * 1e6).round() / 1e6;
    format!("{n} {prefix}{}", unit.symbol())
}
