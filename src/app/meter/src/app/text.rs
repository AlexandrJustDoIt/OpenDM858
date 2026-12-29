// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The reading and the range as text, as the screen shows them.

use opendm858_dmm::accuracy::{self, Measured, Note, Unspecified};
use opendm858_dmm::core::{ranges, trigger, Status};
use opendm858_dmm::{Function, Range, Rate, Reading, Unit, WarmupState};
use opendm858_hal::dm858::{model, range};

use super::App;

/// How long the input's new path - a range set by hand or by autorange - may go without a reading before the read-out
/// stops showing the last one, which is of another path, and runs its busy pattern instead.
/// Autorange's quick steps in DC volts stay under it; capacitance's search, AC volts' settling and the slow ranges
/// do not.
pub const BUSY_AFTER: std::time::Duration = std::time::Duration::from_millis(500);

/// How long a step of the busy pattern stands, where no display sets its own (`App::busy_step_ns`).
pub const BUSY_STEP: std::time::Duration = std::time::Duration::from_millis(100);

/// The busy pattern: two neighbouring segments of a digit's ring running round it clockwise - f and a, a and b, ...,
/// e and f - each a character of the segments face (OpenDM858 Segments: U+E000 + the lit segments' bits, a 1, b 2,
/// c 4, d 8, e 16, f 32).
const BUSY: [u32; 6] = [0x21, 0x03, 0x06, 0x0c, 0x18, 0x30];

/// What the main read-out shows while it runs the busy pattern, in words (the scripts' and the REPL's display).
pub const MEASURING: &str = "measuring";

/// The busy pattern's character at `step`.
pub fn busy_glyph(step: u64) -> char {
    char::from_u32(0xE000 + BUSY[(step % BUSY.len() as u64) as usize]).unwrap_or(' ')
}

impl App {
    /// The step of the busy pattern while a measurement runs - free, a Single's or a program's - and the read-out has
    /// no reading of the path the input runs on now: at once where it shows none, else from [`BUSY_AFTER`] after the
    /// path moved (`Snapshot::path_moved`). Held, or waiting for its trigger, the meter measures nothing: the last
    /// reading stays on show, or dashes.
    pub fn busy_step(&self) -> Option<u64> {
        let snap = self.meter.snapshot();
        let trigger::State::Sampling { from, .. } = snap.trigger else { return None };
        let now = self.meter.now_ns();
        let waited = match self.last {
            None => now.saturating_sub(snap.path_moved.unwrap_or(from)),
            Some(_) => now.saturating_sub(snap.path_moved?).checked_sub(BUSY_AFTER.as_nanos() as u64)?,
        };
        Some(waited / self.busy_step_ns.max(1))
    }

    /// Number part and unit part of the main read-out in its fixed places, e.g. `("- 12.34", "mV")`; while it runs
    /// the busy pattern ([`Self::busy_step`]) the word [`MEASURING`] and no unit.
    pub fn main_parts(&self) -> (String, String) {
        if self.busy_step().is_some() {
            return (MEASURING.into(), String::new());
        }
        if let (Some(s), Some(r)) = (self.user_reading(), self.last.as_ref()) {
            if !matches!(r.calculation, Some("dB" | "dBm")) {
                return user_parts(s, r);
            }
        }
        read_parts_in(self.last.as_ref(), self.reading_places())
    }

    /// The unit the read-out's values are in: a user's sensor's own, else the function's symbol (`V`, `degC`).
    pub fn unit_symbol(&self) -> &str {
        match self.user_reading() {
            Some(s) => &s.unit,
            None => self.meter.settings().unit().symbol(),
        }
    }

    /// The main read-out as one string without its blank places, `-12.34 mV`; the form scripts compare against.
    pub fn main_text(&self) -> String {
        join(compact(self.main_parts()))
    }

    /// Number part and unit part of the 2ND read-out; empty when 2ND is off.
    pub fn second_parts(&self) -> (String, String) {
        self.second
            .as_ref()
            .map_or_else(|| (String::new(), String::new()), |s| read_parts(s.last.as_ref(), s.meter.settings().rate))
    }

    /// The places the read-out writes in now, for the statistics and the trend: the reading on show's, else the
    /// newest's; `None` before a reading (or a counter's overload).
    pub fn places(&self) -> Option<Places> {
        let r = self.last.as_ref().or(self.newest.as_ref())?;
        match self.user_reading() {
            Some(s) if !matches!(r.calculation, Some("dB" | "dBm")) => {
                Some(Places { factor: 1.0, prefix: "", int: s.integers(), dec: s.decimals() })
            }
            _ => self.places_of(r),
        }
    }

    /// The places of the reading on show, a user's sensor aside.
    pub fn reading_places(&self) -> Option<Places> {
        self.last.as_ref().and_then(|r| self.places_of(r))
    }

    fn places_of(&self, r: &Reading) -> Option<Places> {
        places_after(r, self.meter.settings().rate, self.held.reading)
    }

    /// The input line at the box's foot. DC volts: the input impedance in effect on the range running - the divider's
    /// about 10 MOhm on 100 mV and 1 V (11.2 MOhm from 10 V up, which always have it), or more than 10 GOhm with it
    /// off. Over it in DC and AC volts and AC current, why the newest reading is an overload when its peaks were rather
    /// than its value (DC: mains hum on a high-impedance source, a ripple, past where the 100 mV range's amplifier
    /// clips; AC: a wave whose crest AD2 clips), and in frequency and period, whose range is the input's volts, that
    /// the input is over it; in DC and AC current, the current that is too much for the range set by hand, and the time
    /// left over 7 A. None in the other functions (power says why in its column), nor in these but DC volts without the
    /// warning.
    pub fn input_line(&self) -> Option<(String, Option<String>)> {
        use opendm858_dmm::InputZ;
        let s = self.meter.settings();
        let newest = self.last.as_ref().or(self.newest.as_ref());
        let over = newest.filter(|r| r.status.contains(Status::PEAKS_OVER)).map(|_| "Peaks over range".to_string());
        let much = newest.filter(|r| r.status.contains(Status::OFF_RANGE) && r.function == s.function);
        let much = || much.map(|r| format!("Too much current: {}", amps_flowing(r.raw)));
        let warn = self.large_current.warning().or(over).or_else(much);
        match s.function {
            Function::Dcv => {
                let z = match (self.meter.snapshot().range, s.input_z) {
                    (0 | 1, InputZ::High) => ">10 G\u{3a9}",
                    (0 | 1, InputZ::Divider) => "10 M\u{3a9}",
                    _ => "11.2 M\u{3a9}",
                };
                Some((format!("Input {z}"), warn))
            }
            Function::Acv | Function::Dci | Function::Aci | Function::Freq | Function::Period => {
                warn.map(|w| (String::new(), Some(w)))
            }
            _ => None,
        }
    }

    /// The reading's specification as the block beside it says it (docs/accuracy.md): the limit while it holds, else
    /// why it does not. Nothing at all before a reading.
    pub fn spec(&self) -> Trust {
        let Some(r) = self.last.as_ref().or(self.newest.as_ref()) else {
            return Trust::default();
        };
        if let Some(s) = self.user_reading() {
            return user_trust(s, r, self.meter.sensor_raw(), self.meter.settings().rate, self.warmup.state());
        }
        trust_own(r, self.meter.settings().rate, model::model(), self.warmup.state(), self.cal_own(r))
    }

    /// The uncertainty of the user's references behind the reading (% of the value and a floor in the plain unit; 0 not
    /// given): the decode reads it on the line between two points in use - where either is a measurement of the user's,
    /// theirs (the HAL's `own_uncertainty`); none where both are the factory's, whose year holds there.
    pub fn cal_own(&self, r: &Reading) -> Option<(f64, f64)> {
        let range = match r.range {
            Range::Index(i) => i,
            Range::Auto => 0,
        };
        // the value the figure is for, as `trust_own` takes it: the measured one, before REL
        let value = if matches!(r.calculation, None | Some("REL")) { r.raw } else { r.value + r.rel.unwrap_or(0.0) };
        opendm858_hal::dm858::calibration::own_uncertainty(r.function.wire(), range as i8, value, &self.cal.user)
    }

    /// The places a quantity much smaller than a reading is written in on the range on show - a drift a minute: those
    /// of the range's spec figure (its prefix's factor, the prefix, the decimals), so the two read alike. `None` where
    /// the sheet gives the range no figure to take them from, and in dB.
    pub fn fine_places(&self) -> Option<(f64, &'static str, usize)> {
        let r = self.last.as_ref().or(self.newest.as_ref())?;
        let Range::Index(index) = r.range else { return None };
        if matches!(r.calculation, Some("dB" | "dBm")) {
            return None;
        }
        // with REL, which the sheet asks of some ranges: the places are the range's either way
        let m = Measured {
            model: model::model(),
            function: r.function,
            range: index,
            rate: self.meter.settings().rate,
            value: 0.0,
            rel: true,
        };
        range_figures(&m).map(|(lo, _)| figure_places(lo))
    }

    /// One line for the REPL: screen, read-outs, range, math, hold and the frame count.
    pub fn status(&self) -> String {
        let s = self.meter.settings();
        let calc = self.meter.calculation().name();
        let math = if self.meter.rel() { format!("{calc} REL") } else { calc.to_string() };
        format!(
            "[{}] {} | 2ND {} | {} | {} | {} | {} | frame {}",
            self.screen.name(),
            self.main_text(),
            self.second_text(),
            s.function.name(),
            self.range_label(),
            if self.meter.is_holding() { "HOLD" } else { "RUN" },
            math,
            self.frames
        )
    }

    /// The 2ND read-out as one string, or `off`.
    pub fn second_text(&self) -> String {
        match self.second.as_ref() {
            Some(_) => join(compact(self.second_parts())),
            None => "off".into(),
        }
    }

    /// The continuity threshold for a button, to three digits: `10Ω`, `12.5Ω`, `250mΩ`.
    pub(crate) fn threshold_label(&self) -> String {
        let ohm = self.meter.continuity();
        let step = if ohm > 0.0 { 10f64.powi(ohm.log10().floor() as i32 - 2) } else { 1.0 };
        crate::keyboard::si_text((ohm / step).round() * step, crate::keyboard::THRESHOLD_UNITS).replace(' ', "")
    }

    /// Label of the active range of the main measurement: `AUTO`, `AUTO 1 V`, or the full scale of a fixed range.
    /// For continuity, shows the continuity threshold; for a sensor, its type (`RTD 4W` on four wires).
    pub fn range_label(&self) -> String {
        let s = self.meter.settings();
        if s.function == Function::Cont {
            format!("THR {}", self.threshold_label())
        } else if let Some(u) = self.user_reading() {
            u.name.clone()
        } else if s.function == Function::Sensor {
            let four_wire =
                opendm858_dmm::core::sensor::measured_as(s.function, s.sensor_type, &self.meter.sensor_params());
            match four_wire {
                Function::Ohm4 => format!("{} 4W", s.sensor_type.name()),
                _ => s.sensor_type.name().to_string(),
            }
        } else {
            range_text(&self.meter, self.last.as_ref())
        }
    }
}

pub(super) fn join((n, u): (String, String)) -> String {
    if u.is_empty() {
        n
    } else {
        format!("{n} {u}")
    }
}

/// The number without its blank places: `- 12.34` is `-12.34`.
fn compact((n, u): (String, String)) -> (String, String) {
    (n.split_whitespace().collect(), u)
}

/// An overload as the read-out writes it: `OL` after its sign cell.
pub const OVERLOAD: &str = "OL";
/// An input below what the range measures, as the read-out writes it (a capacitor too small for the range's charge
/// ramp): no number, the other way from an overload.
pub const UNDERLOAD: &str = "UL";

/// The number part is an overload's (see [`read_parts`]).
pub fn is_overload(number: &str) -> bool {
    number.trim_start_matches(['-', ' ']) == OVERLOAD
}

/// The read-out's number in fixed places, and its unit. A sign cell (`-` or a blank), the integer places the range
/// takes with its overrange right-aligned with the leading zeros blank, the point, and the range's resolution: its
/// decade over the counts of the rate's digits (10^5 at 5.5, 10^4 at 4.5, 10^3 at 3.5 - the manual's resolution per
/// rate and function), so the leading place is the half digit. At 5.5: 100 mV reads `119.999` mV at most, 1 V
/// `1.00000`, 1000 V `1000.00`, 750 V `750.00`, 3 A `3.0000`, 50 MOhm `50.000` MOhm; at 4.5 a place less. The sign
/// and the point stay where they are whatever the reading; another range moves them. Continuity reads its 1 kOhm in
/// ohms, a temperature to a hundredth of a degree; the counters have no range of their own: their value picks the
/// prefix and the point, to the digits of the resolution (`1.23456` kHz). An overload reads `OL` with the sign of what
/// overloaded and the unit of its range, `-OL mV`: which way and on what scale is still worth knowing. In decibels it
/// has none: over the range is up, whichever way the volts go.
pub fn read_parts(r: Option<&Reading>, rate: Rate) -> (String, String) {
    read_parts_in(r, r.and_then(|r| places(r, rate)))
}

fn read_parts_in(r: Option<&Reading>, places: Option<Places>) -> (String, String) {
    let Some(r) = r else {
        return ("---".into(), String::new());
    };
    if r.overload {
        let (unit, below) = match (r.calculation, places) {
            (Some(c @ ("dB" | "dBm")), _) => (c.to_string(), false),
            (_, Some(p)) => (format!("{}{}", p.prefix, r.unit.symbol()), r.raw < 0.0),
            _ => (String::new(), r.raw < 0.0),
        };
        if r.status.contains(Status::UNDERRANGE) {
            return (format!(" {UNDERLOAD}"), unit);
        }
        return (format!("{}{OVERLOAD}", if below { '-' } else { ' ' }), unit);
    }
    let Some(p) = places.filter(|_| r.value.is_finite()) else {
        return ("---".into(), String::new());
    };
    let unit = match r.calculation {
        Some(c @ ("dB" | "dBm")) => c.to_string(),
        _ => format!("{}{}", p.prefix, r.unit.symbol()),
    };
    (fixed(r.value / p.factor, p.int, p.dec), unit)
}

/// How the read-out writes a value: the SI prefix (and its factor), the integer places and the decimals.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Places {
    pub factor: f64,
    pub prefix: &'static str,
    pub int: usize,
    pub dec: usize,
}

impl Places {
    /// `v` (in base units) as the read-out would show it, without its blank places: the statistics, the cursor.
    pub fn text(&self, v: f64) -> String {
        if !v.is_finite() {
            return "---".into();
        }
        fixed(v / self.factor, self.int, self.dec).split_whitespace().collect()
    }

    /// `v` with one decimal place more than the read-out's: the average and the standard deviation. The average of
    /// many readings resolves finer than one of them, and a deviation below a count is still a number.
    pub fn finer(&self, v: f64) -> String {
        if !v.is_finite() {
            return "---".into();
        }
        fixed(v / self.factor, self.int, self.dec + 1).split_whitespace().collect()
    }
}

/// The places a reading is written in (see [`read_parts`]): its range's, whatever its value - an overload's too; a
/// counter's from its value, so `None` for a counter without one.
pub fn places(r: &Reading, rate: Rate) -> Option<Places> {
    places_after(r, rate, None)
}

/// [`places`] of a reading shown after one written in `held`: a counter's stay while its value fits them
/// ([`counter_places`]).
fn places_after(r: &Reading, rate: Rate, held: Option<Places>) -> Option<Places> {
    if matches!(r.calculation, Some("dB" | "dBm")) {
        return Some(Places { factor: 1.0, prefix: "", int: 3, dec: 3 });
    }
    let halves = rate.shown_halves(r.function);
    let index = match r.range {
        Range::Index(i) => i as i8,
        Range::Auto => -1,
    };
    let fs = match r.function {
        // continuity's 1 kOhm and the diode's 2 V, as the front end decodes them
        Function::Cont => 1000.0,
        Function::Diode => 2.0,
        // a power range is the amps', its readings watts
        f => range::reading_full_scale(f.wire(), index),
    };
    match r.function {
        Function::Sensor => Some(Places { factor: 1.0, prefix: "", int: 4, dec: 2 }),
        Function::Freq | Function::Period => counter_places(r.value, halves, held),
        // a range without a full scale: from the value, as a counter's
        _ if fs <= 0.0 => counter_places(r.value, halves, held),
        f => {
            let (factor, prefix) = if f == Function::Cont { (1.0, "") } else { range_prefix(f, fs) };
            let int = integer_places(fs * range::overrange(f.wire(), index.max(0)) / factor);
            Some(Places { factor, prefix, int, dec: range_decimals(fs, factor, halves) })
        }
    }
}

/// The decimals of a range's resolution in its prefix: its decade over the counts of `halves` digits.
fn range_decimals(fs: f64, factor: f64, halves: u8) -> usize {
    let decade = (fs.log10() - 1e-9).ceil() as i32;
    let counts = i32::from(halves.saturating_sub(1) / 2);
    let prefix = factor.log10().round() as i32;
    usize::try_from(prefix - decade + counts).unwrap_or(0)
}

/// `v` in fixed places: a sign cell (`-` or a blank), `int` integer places right-aligned with the leading zeros
/// blank, the point and `dec` decimals. A value larger than the places takes the integer places it needs; one that
/// rounds to zero has no sign.
pub(super) fn fixed(v: f64, int: usize, dec: usize) -> String {
    let digits = format!("{:.dec$}", v.abs());
    let sign = if v < 0.0 && digits.bytes().any(|b| matches!(b, b'1'..=b'9')) { '-' } else { ' ' };
    let whole = digits.split('.').next().map_or(0, str::len);
    let width = int.max(whole) + digits.len() - whole;
    format!("{sign}{digits:>width$}")
}

/// A value without a range of its own: its magnitude picks the SI prefix and the point, to the digits of `halves`
/// (six at 5.5): `1.23456` kHz, `12.3456` kHz, `123.456` kHz - the digits keep their cells, the point moves. Not with
/// every reading of a value at a power of ten, though: `held`, the places of the one before it, stay until it is under
/// [`HOLDS`] of their first digit, and 99.9999 kHz after 100.000 kHz reads `100.000` kHz.
fn counter_places(v: f64, halves: u8, held: Option<Places>) -> Option<Places> {
    if !v.is_finite() {
        return None;
    }
    let digits = usize::from(halves.saturating_sub(1) / 2) + 1;
    let (mut scaled, mut prefix) = si_prefix(v);
    let whole = |x: f64, dec: usize| format!("{:.dec$}", x.abs()).split('.').next().map_or(1, str::len);
    let mut int = (x_trunc(scaled).to_string().len()).min(digits);
    // rounding can carry into another place (9.999996 to 10.0000, 999.9996 Hz to 1.00000 kHz)
    if whole(scaled, digits.saturating_sub(int)) > int {
        int += 1;
        if int > 3 {
            if let Some((s, p)) = si_prefix_up(scaled, prefix) {
                (scaled, prefix, int) = (s, p, 1);
            }
        }
    }
    let factor = if scaled == 0.0 { 1.0 } else { v / scaled };
    let own = Places { factor, prefix, int, dec: digits.saturating_sub(int) };
    let first = |p: &Places| p.factor * 10f64.powi(p.int as i32 - 1);
    let stay = |p: &Places| p.int + p.dec == digits && first(p) > first(&own) && v.abs() >= first(p) * HOLDS;
    Some(held.filter(stay).unwrap_or(own))
}

/// How far a counter's value may fall in the places it is written in: 95 kHz in those of 100.000 kHz.
const HOLDS: f64 = 0.95;

/// The integer part of a value's magnitude.
fn x_trunc(x: f64) -> u64 {
    x.abs().trunc() as u64
}

/// The SI prefix a range is written in, as its label writes it: `100 mV`, `1 kOhm`, `1000 V`, `10 nF`.
pub fn range_prefix(f: Function, fs: f64) -> (f64, &'static str) {
    let ohm = f.unit() == Unit::Ohm;
    if fs < 1e-6 {
        (1e-9, "n")
    } else if fs < 1e-3 {
        (1e-6, "\u{b5}")
    } else if fs < 1.0 {
        (1e-3, "m")
    } else if ohm && fs >= 1e6 {
        (1e6, "M")
    } else if ohm && fs >= 1e3 {
        (1e3, "k")
    } else {
        (1.0, "")
    }
}

/// The integer places of a full scale in its prefix: 1 for 1 and 3, 2 for 10 and 50, 3 for 100 and 750, 4 for 1000.
fn integer_places(x: f64) -> usize {
    (x.round().max(1.0) as u64).to_string().len()
}

pub(super) fn range_text(meter: &super::CoreMeter, last: Option<&Reading>) -> String {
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
    const STEPS: [(f64, &str); 7] =
        [(1e6, "M"), (1e3, "k"), (1.0, ""), (1e-3, "m"), (1e-6, "µ"), (1e-9, "n"), (1e-12, "p")];
    for (factor, prefix) in STEPS {
        if a >= factor {
            return (v / factor, prefix);
        }
    }
    (v / 1e-12, "p")
}

/// The value scaled to the next SI prefix up, when there is one.
fn si_prefix_up(scaled: f64, prefix: &str) -> Option<(f64, &'static str)> {
    const UP: [(&str, &str); 6] = [("p", "n"), ("n", "\u{b5}"), ("\u{b5}", "m"), ("m", ""), ("", "k"), ("k", "M")];
    UP.iter().find(|(from, _)| *from == prefix).map(|&(_, to)| (scaled / 1000.0, to))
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
        // power's range is the amps'
        Function::DcPower | Function::AcPower => Unit::Amp,
        _ => f.unit(),
    };
    let (factor, prefix) = range_prefix(f, fs);
    let n = (fs / factor * 1e6).round() / 1e6;
    format!("{n} {prefix}{}", unit.symbol())
}

/// The power functions' column beside the reading, in the spec's place (the data sheet gives power none): what
/// the watts came from. See [`App::power_text`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PowerText {
    /// the volts and the amps, a number each without its blank places and its unit: DC power's means, AC power's RMS;
    /// `OL` past their limit, `---` where the reading has no number for them
    pub volts: (String, String),
    pub amps: (String, String),
    /// the widest number the two can show, for their common right edge
    pub shape: String,
    /// AC power's power factor and apparent power, while the reading has a number
    pub pf: String,
    pub va: String,
    /// why the reading has no number, in a word, and what it means, a line each; or that power has no calibration
    /// yet, and where to measure it; or the time left over 7 A
    pub why: String,
    pub means: Vec<String>,
}

impl PowerText {
    /// The column as one line, for the scripts: `5.02 V | 84.60 mA | PF 0.870 | 0.540 VA`, the reason's lines after.
    pub fn text(&self) -> String {
        let join = |(n, u): &(String, String)| if n.is_empty() { String::new() } else { format!("{n} {u}") };
        [join(&self.volts), join(&self.amps), self.pf.clone(), self.va.clone(), self.why.to_string()]
            .into_iter()
            .chain(self.means.iter().cloned())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" | ")
    }
}

/// The power functions' energy as the Energy view writes it (see [`App::energy_text`]): each sum a number and its
/// unit, the times as durations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnergyText {
    pub energy: (String, String),
    pub charge: (String, String),
    pub time: String,
    pub power: (String, String),
    pub current: (String, String),
    pub since: String,
    /// the time the readings had no number, while there was a second of it
    pub without: Option<String>,
}

impl EnergyText {
    /// The view as one line, for the scripts: `Energy 208.45 uWh | Charge ... | Since 16:44:11`.
    pub fn text(&self) -> String {
        let pair = |name: &str, (n, u): &(String, String)| format!("{name} {n} {u}");
        let mut parts = vec![
            pair("Energy", &self.energy),
            pair("Charge", &self.charge),
            format!("Time {}", self.time),
            pair("Average power", &self.power),
            pair("Average current", &self.current),
            format!("Since {}", self.since),
        ];
        parts.extend(self.without.as_ref().map(|t| format!("Without a reading {t}")));
        parts.join(" | ")
    }
}

/// What came with a frequency's or a period's count (see [`App::counter_text`]): the other of the two - its name, what
/// a script presses it by, and its value, `---` without a number - and the duty cycle and the pulse width, once there
/// are any.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CounterText {
    pub other_name: &'static str,
    pub other: String,
    pub duty: Option<String>,
    pub width: Option<String>,
}

impl CounterText {
    /// As one line, for the scripts: `Period 1.0003 ms | Duty cycle 50.0 % | Pulse width 500.15 us`.
    pub fn text(&self) -> String {
        let (duty, width) = (self.duty.as_deref().unwrap_or("---"), self.width.as_deref().unwrap_or("---"));
        format!("{} {} | Duty cycle {duty} | Pulse width {width}", self.other_name, self.other)
    }
}

/// The digits, in halves, of the figures beside a reading: five.
const FIGURE_HALVES: u8 = 9;

/// `v` in five digits with the prefix that fits it, as the counters are written (999.996 uWh is 1.0000 mWh, 1.0003 ms,
/// 999.70 Hz): the number and the prefixed unit; `---` and the bare unit without a number.
fn five_digits(v: f64, unit: &str) -> (String, String) {
    in_places(v, counter_places(v, FIGURE_HALVES, None), unit)
}

fn in_places(v: f64, places: Option<Places>, unit: &str) -> (String, String) {
    match places {
        Some(p) => (p.text(v), format!("{}{unit}", p.prefix)),
        None => ("---".to_string(), unit.to_string()),
    }
}

/// The places a counter's figures are on show in - its reading, the other of frequency and period beside it, the pulse
/// width - for the next reading's to stay in ([`counter_places`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct CounterPlaces {
    reading: Option<Places>,
    other: Option<Places>,
    width: Option<Places>,
}

/// A number of bytes as every screen writes it - a file, a stick's room, an update, the memory: in SI units (a kB is
/// 1000 bytes, IEC 80000-13), `512 bytes`, `1.2 kB`, `14.2 GB`; one decimal under 100 of the unit, none from 100, and
/// a round figure without its `.0` (`16 GB`).
pub fn bytes_text(b: u64) -> String {
    if b < 1000 {
        return format!("{b} byte{}", if b == 1 { "" } else { "s" });
    }
    let (mut value, mut unit) = (b as f64 / 1e3, "kB");
    for next in ["MB", "GB", "TB"] {
        // (the unit in which the figure stays under 1000 as written: 999.96 kB is 1 MB)
        if (value * 10.0).round() < 9995.0 {
            break;
        }
        (value, unit) = (value / 1e3, next);
    }
    if value >= 99.95 || (value * 10.0).round() % 10.0 == 0.0 {
        format!("{value:.0} {unit}")
    } else {
        format!("{value:.1} {unit}")
    }
}

/// A duration as the screen writes it: `0:17`, `1:02:03`.
pub fn duration_text(seconds: u64) -> String {
    let s = seconds;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

impl App {
    /// The power functions' energy since its reset, as the Energy view writes it: the sums in five digits with the
    /// prefix that fits each (the counters' way: 999.996 uWh is 1.0000 mWh), `---` before any time measured; the
    /// times as durations; when the count began in the meter's time - the date before it from another day on, `---`
    /// while the clock is not set.
    pub fn energy_text(&self) -> EnergyText {
        let e = self.meter.energy();
        let measured = e.measured_ns > 0;
        let five = |v: f64, unit: &str| five_digits(if measured { v } else { f64::NAN }, unit);
        let since = if self.clock_is_set() {
            let back = (self.meter.now_ns().saturating_sub(e.start_ns) / 1_000_000_000) as i64;
            let now = self.local();
            let start = super::clock::Civil::local(now.unix_s(self.utc_offset_min) - back, self.utc_offset_min);
            if start.date() == now.date() {
                start.time()
            } else {
                format!("{} {} {}", start.day, start.month_short(), start.hour_minute())
            }
        } else {
            "---".to_string()
        };
        EnergyText {
            energy: five(e.wh(), "Wh"),
            charge: five(e.ah(), "Ah"),
            time: duration_text(e.measured_ns / 1_000_000_000),
            power: five(e.mean_watts(), "W"),
            current: five(e.mean_amps(), "A"),
            since,
            without: (e.without_ns >= 1_000_000_000).then(|| duration_text(e.without_ns / 1_000_000_000)),
        }
    }

    /// What came with a frequency's or a period's count, from the reading on show as measured (before REL): the
    /// period beside a frequency, the frequency beside a period (a tap on it makes it the reading), the duty cycle and
    /// the pulse width. `None` in the other functions.
    pub fn counter_text(&self) -> Option<CounterText> {
        let f = self.meter.settings().function;
        let other_name = match f {
            Function::Freq => "Period",
            Function::Period => "Frequency",
            _ => return None,
        };
        let (other, width, duty) = self.beside_the_count();
        let at = self.counter_places();
        let unit = if f == Function::Freq { "s" } else { "Hz" };
        Some(CounterText {
            other_name,
            other: other.map_or("---".into(), |v| join(in_places(v, at.other, unit))),
            duty: duty.map(|d| format!("{d:.1} %")),
            width: width.map(|w| join(in_places(w, at.width, "s"))),
        })
    }

    /// The counter's figures beside the reading on show: the period, s, or the frequency, Hz; the pulse width, s; the
    /// duty cycle, %.
    fn beside_the_count(&self) -> (Option<f64>, Option<f64>, Option<f64>) {
        let f = self.meter.settings().function;
        let count = |l: &&Reading| l.function == f && !l.overload && l.raw.is_finite() && l.raw > 0.0;
        let Some(last) = self.last.as_ref().filter(count) else { return (None, None, None) };
        let period = if f == Function::Freq { 1.0 / last.raw } else { last.raw };
        (Some(1.0 / last.raw), last.duty_pct.map(|d| period * d / 100.0), last.duty_pct)
    }

    /// The places the counter's figures are on show in; none in the other functions.
    pub fn counter_places(&self) -> CounterPlaces {
        if !matches!(self.meter.settings().function, Function::Freq | Function::Period) {
            return CounterPlaces::default();
        }
        let (other, width, _) = self.beside_the_count();
        let figure = |v: Option<f64>, held| v.and_then(|v| counter_places(v, FIGURE_HALVES, held));
        CounterPlaces {
            reading: self.reading_places(),
            other: figure(other, self.held.other),
            width: figure(width, self.held.width),
        }
    }

    /// The power functions' column: `None` in the other functions, empty before a reading.
    pub fn power_text(&self) -> Option<PowerText> {
        let s = self.meter.settings();
        if !s.function.is_power() {
            return None;
        }
        let r = self.last.as_ref().or(self.newest.as_ref()).filter(|r| r.function == s.function);
        let mut t = r.map_or_else(PowerText::default, |r| power_text(r, s.rate));
        if let Some(w) = self.large_current.warning() {
            (t.why, t.means) = (w, Vec::new());
        }
        Some(t)
    }
}

/// A current that is only to be known, in three digits: `150 mA`, `1.50 A`.
fn amps_flowing(amps: f64) -> String {
    join(in_places(amps.abs(), counter_places(amps, 5, None), "A")).trim_start().to_string()
}

/// See [`App::power_text`]. The amps in their range's places at the rate's rating; the volts in those of the path's
/// 40 V. A reading the meter cannot stand behind shows no number derived from it: the part past its
/// limit reads OL; a load the rebuild cannot follow leaves DC's means, which the converters measure whatever the load
/// does, and takes AC's RMS, which come from the same rebuild.
pub fn power_text(r: &Reading, rate: Rate) -> PowerText {
    let ac = r.function == Function::AcPower;
    let index = match r.range {
        Range::Index(i) => i,
        Range::Auto => 0,
    };
    let wire = r.function.wire();
    let halves = rate.resolution_halves(r.function);
    let fs = range::full_scale(wire, index as i8);
    let limit = fs * range::overrange(wire, index as i8);
    let (factor, prefix) = range_prefix(Function::Dci, fs);
    let amps_at =
        Places { factor, prefix, int: integer_places(limit / factor), dec: range_decimals(fs, factor, halves) };
    let volts = range::POWER_VOLTS;
    let volts_at =
        Places { factor: 1.0, prefix: "", int: integer_places(volts), dec: range_decimals(volts, 1.0, halves) };
    // the widest number of each: its limit, with a sign where it can be negative (DC)
    let widest = |p: &Places, x: f64| p.text(if ac { x } else { -x });
    let (wv, wa) = (widest(&volts_at, volts), widest(&amps_at, limit));
    let amps_unit = format!("{prefix}A");
    let mut t = PowerText { shape: if wa.len() >= wv.len() { wa } else { wv }, ..PowerText::default() };
    let Some(p) = r.power else {
        t.volts = ("---".into(), "V".into());
        t.amps = ("---".into(), amps_unit);
        return t;
    };
    let (v, a) = if ac { (p.volts_rms, p.amps_rms) } else { (p.volts, p.amps) };
    let unsteady = r.status.contains(Status::UNSTEADY);
    // DC power with its volts at the load and Sense HI unwired: the volts not known
    let sense_open = r.status.contains(Status::SENSE_OPEN);
    let number = r.raw.is_finite() && !r.overload;
    let (amps_past, volts_past) = (!a.is_finite() || a.abs() > limit, !v.is_finite() || v.abs() > volts);
    let amps_over = amps_past || r.status.contains(Status::PEAKS_OVER);
    // (an overload that is nothing else's: the volts' peaks)
    let volts_over = volts_past || sense_open || !(number || amps_over || unsteady);
    let lost = ac && unsteady;
    let part = |over: bool, at: &Places, x: f64| {
        if over {
            OVERLOAD.to_string()
        } else if lost {
            "---".to_string()
        } else {
            at.text(x)
        }
    };
    t.volts = (part(volts_over, &volts_at, v), "V".into());
    t.amps = (part(amps_over, &amps_at, a), amps_unit);
    if ac && number && !unsteady {
        let s = v * a;
        if s.is_finite() && s > 0.0 {
            t.pf = format!("PF {:.3}", r.raw / s);
            if let Some(w) = places(r, rate) {
                t.va = format!("{} {}VA", w.text(s), w.prefix);
            }
        }
    }
    let amount = |x: f64| format!("{} {prefix}A", (x / factor * 1e6).round() / 1e6);
    let (why, means) = if unsteady {
        ("Unsteady load", vec!["it changes at 7 to 12 Hz".into()])
    } else if sense_open {
        ("Sense HI open", vec!["wire it to the load's".into(), "minus, or SENSE off".into()])
    } else if amps_past {
        let now = r.status.contains(Status::OFF_RANGE).then(|| format!("now {}", amps_flowing(a)));
        ("Overload", [format!("amps over {}", amount(limit))].into_iter().chain(now).collect())
    } else if volts_past {
        ("Overload", vec![format!("volts over {volts} V")])
    } else if amps_over {
        ("Overload", vec![format!("peaks over {}", amount(range::peak_to(wire, index as i8)))])
    } else if volts_over {
        ("Overload", vec![format!("peaks over {volts} V")])
    } else if r.status.contains(Status::UNCAL) {
        ("Uncalibrated", vec!["Settings > Calibration".into()])
    } else {
        ("", Vec::new())
    };
    t.why = why.to_string();
    t.means = means;
    t
}

/// What the block beside the reading says of its uncertainty. `figure` is the number and its unit while the
/// specification holds (`shape` then is the widest number the range can show, so the block keeps its width);
/// otherwise `why` says in a word why there is none. `lines` stand under it, three at most: the sheet's line, what is
/// added to it, and what the figure holds for - or what the word means.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trust {
    pub figure: Option<(String, String)>,
    pub shape: String,
    pub why: &'static str,
    pub lines: Vec<String>,
    /// The line of `lines` in the warning colour (a user's sensor's reading past its points).
    pub warn: Option<usize>,
}

impl Trust {
    fn not(why: &'static str, means: &str) -> Self {
        Self {
            why,
            lines: [means].into_iter().filter(|s| !s.is_empty()).map(String::from).collect(),
            ..Self::default()
        }
    }

    /// The block as one line, for the scripts: `+/- 23.4 uV | 0.03 % + 0.004 % | 1 year`, or the word in the figure's
    /// place.
    pub fn text(&self) -> String {
        let first = self.figure.as_ref().map_or(self.why.to_string(), |(n, u)| format!("\u{b1} {} {u}", n.trim()));
        std::iter::once(first)
            .chain(self.lines.iter().cloned())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" | ")
    }
}

/// See [`App::spec`]. What stops the specification from holding comes first: an overload, a reading without
/// calibration behind it, a meter still warming up; then what the sheet itself leaves out.
#[cfg(test)]
pub fn trust(r: &Reading, rate: Rate, model: model::Model, warmup: WarmupState) -> Trust {
    trust_own(r, rate, model, warmup, None)
}

/// What the specification says of `r` (see [`App::spec`]), on the user's calibration when `own` is what the user's
/// measurement adds - its reference's uncertainty and its own scatter: % of the value and a floor, 0 not set. That term
/// adds to the data sheet's, and the line that gives the period says so in its place - the data sheet's year is the
/// factory's calibration's.
pub fn trust_own(r: &Reading, rate: Rate, model: model::Model, warmup: WarmupState, own: Option<(f64, f64)>) -> Trust {
    if r.status.contains(Status::UNDERRANGE) {
        return Trust::not("Too small", "below what this range measures");
    }
    if r.overload && r.status.contains(Status::UNSTEADY) {
        return Trust::not("Unsteady input", "it changes below 20 Hz");
    }
    if r.overload {
        return Trust::not("Overload", "");
    }
    if r.status.contains(Status::UNCAL) {
        return Trust::not("Uncalibrated", "no calibration for this range");
    }
    if r.status.contains(Status::EXTRAPOLATED) {
        return Trust::not("Beyond calibration", "past the calibration points");
    }
    // no value on show (a counter without a signal): nothing to say of it
    if !r.value.is_finite() {
        return Trust::default();
    }
    if matches!(r.calculation, Some("dB" | "dBm")) {
        return Trust::not("No spec", "not for this calculation");
    }
    let Range::Index(index) = r.range else {
        return Trust::default();
    };
    // the value the figure is for: the measured one, before REL; a statistic on show is its own, before REL too
    let value = if matches!(r.calculation, None | Some("REL")) { r.raw } else { r.value + r.rel.unwrap_or(0.0) };
    let m = Measured { model, function: r.function, range: index, rate, value, rel: r.rel.is_some() };
    let u = match accuracy::limit(&m) {
        Ok(u) => u,
        Err(Unspecified::NoSpec) if r.function == Function::Sensor => {
            return Trust::not("No spec", "set by the sensor")
        }
        Err(Unspecified::NoSpec) => return Trust::not("No spec", "not specified for this range"),
        Err(Unspecified::NeedsRel) => return Trust::not("Needs REL", "specified with REL on"),
        Err(Unspecified::BelowRange(_)) if r.function == Function::Cap => {
            return Trust::not("Low input", "specified from 10 % of range")
        }
        Err(Unspecified::BelowRange(_)) => return Trust::not("Low input", "specified from 5 % of range"),
        Err(Unspecified::OutOfBand) => return Trust::not("Out of band", "specified 20 Hz to 100 kHz"),
    };
    // the sheet's line (with the leads' 0.2 Ohm, which it names as plainly); what is added to it; what it holds for.
    // Each is short enough for the block's width, and three lines are all it has room for
    let mut sheet = format!("{} % + {} %", u.spec.reading_pct, u.spec.range_pct);
    if u.note == Note::Leads {
        sheet.push_str(&format!(" + {} \u{3a9}", accuracy::LEADS_OHM));
    }
    let counts = match u.counts {
        0 => None,
        1 => Some("1 count".to_string()),
        n => Some(format!("{n} counts")),
    };
    let added = match (counts, u.note == Note::Above500V) {
        (None, false) => None,
        (Some(c), false) => Some(format!("+ {c}")),
        (None, true) => Some("+ 0.02 mV per V over 500".to_string()),
        (Some(c), true) => Some(format!("+ {c} + 0.02 mV/V")),
    };
    let period = match own {
        Some((pct, floor)) => {
            let floor = (floor > 0.0).then(|| {
                format!(" + {}", crate::keyboard::si_text(floor, crate::keyboard::units_of(r.function.unit())))
            });
            match (pct > 0.0, floor) {
                (true, f) => format!("My calibration + {} %{}", crate::keyboard::si_number(pct), f.unwrap_or_default()),
                (false, Some(f)) => format!("My calibration{f}"),
                (false, None) => "My calibration".to_string(),
            }
        }
        None => "1 year".to_string(),
    };
    let basis = if u.note == Note::Sine45To1k { format!("{period}, 45 Hz to 1 kHz") } else { period };
    let lines: Vec<String> = [Some(sheet), added, Some(basis)].into_iter().flatten().collect();
    // a range just switched to, still in its filter's tail: right to within a few counts, the figure not yet
    if r.status.contains(Status::SETTLING) {
        return Trust { why: "Settling", lines, ..Trust::default() };
    }
    if warmup == WarmupState::Warming {
        return Trust { why: "Warming up", lines, ..Trust::default() };
    }
    let total = u.value + own.map_or(0.0, |(pct, floor)| value.abs() * pct / 100.0 + floor);
    let (number, prefix, shape) = spec_number(&m, total);
    Trust { figure: Some((number, format!("{prefix}{}", r.unit.symbol()))), shape, why: "", lines, warn: None }
}

/// The main read-out of a user's sensor: its value in the sensor's unit and places (4 1/2 digits on its full scale),
/// OL as every function writes it.
fn user_parts(s: &super::usens::UserSensor, r: &Reading) -> (String, String) {
    if r.overload {
        return (format!("{}{OVERLOAD}", if r.raw < 0.0 { '-' } else { ' ' }), s.unit.clone());
    }
    if !r.value.is_finite() {
        return ("---".into(), String::new());
    }
    (fixed(r.value, s.integers(), s.decimals()), s.unit.clone())
}

/// The block beside a user's sensor's reading (design/demo/usens.js `usColumn`): the meter's part of its uncertainty
/// in the sensor's unit - the input's specification carried through the curve's slope - what the input reads, and
/// the curve in use; past the points, that the reading is extrapolated (in the warning colour) and from where.
fn user_trust(s: &super::usens::UserSensor, r: &Reading, x: Option<f64>, rate: Rate, warmup: WarmupState) -> Trust {
    use opendm858_dmm::core::curve::Side;
    let reads = match x {
        Some(x) => format!("Reads {}", s.in_fmt(x, 0)),
        None => format!("Reads {}", super::usens::input_words(s.input)),
    };
    if r.overload {
        return Trust { why: "Overload", lines: vec![reads], ..Trust::default() };
    }
    let (Some(x), Some(curve)) = (x, s.curve()) else {
        return Trust { lines: vec![reads], ..Trust::default() };
    };
    let mut lines = vec![reads];
    let mut warn = None;
    match curve.side(x) {
        Side::Within => lines.push(s.curve_text()),
        side => {
            let (words, end) = match side {
                Side::Below => ("Below the first point,", curve.points()[0].0),
                _ => ("Past the last point,", curve.points()[curve.points().len() - 1].0),
            };
            warn = Some(lines.len());
            lines.extend(["Extrapolated".to_string(), words.to_string(), s.in_fmt(end, 0)]);
        }
    }
    if r.status.contains(Status::SETTLING) {
        return Trust { why: "Settling", lines, warn, ..Trust::default() };
    }
    if warmup == WarmupState::Warming {
        return Trust { why: "Warming up", lines, warn, ..Trust::default() };
    }
    let Range::Index(range) = r.range else { return Trust { lines, warn, ..Trust::default() } };
    let m = Measured { model: model::model(), function: s.input, range, rate, value: x, rel: false };
    let u = accuracy::limit(&m).ok().map(|u| u.value * curve.slope(x).abs()).filter(|u| u.is_finite() && *u > 0.0);
    let Some(u) = u else { return Trust { lines, warn, ..Trust::default() } };
    // its two first digits, or the reading's places where they are finer; rounded up, as a limit is
    let dec = (s.decimals() as i32).max(1 - u.log10().floor() as i32).clamp(0, 6) as usize;
    let scale = 10f64.powi(dec as i32);
    let figure = format!("{:.dec$}", (u * scale - 1e-9).ceil() / scale);
    Trust { figure: Some((figure.clone(), s.unit.clone())), shape: figure, why: "", lines, warn }
}

/// The smallest and the largest spec figure a range can have: at the lowest input the sheet covers, and where the
/// range overloads. `None` where the sheet gives the range no figure, and for the counters, which have no range.
fn range_figures(m: &Measured) -> Option<(f64, f64)> {
    if matches!(m.function, Function::Freq | Function::Period) {
        return None;
    }
    let at = |value: f64| accuracy::limit(&Measured { value, ..*m }).map(|u| u.value).ok();
    let fs = match m.function {
        Function::Cont => 1000.0,
        Function::Diode => 2.0,
        f => ranges::full_scale(f, m.range),
    };
    let lowest = match m.function {
        Function::Acv | Function::Aci => f64::from(accuracy::AC_FROM_PCT) / 100.0 * fs,
        Function::Cap => f64::from(accuracy::CAP_FROM_PCT) / 100.0 * fs,
        _ => 0.0,
    };
    let top = ranges::overload_at(m.function, m.range);
    let lo = at(lowest).filter(|lo| *lo > 0.0)?;
    Some((lo, at(if top.is_finite() { top } else { 1.2 * fs })?))
}

/// The places a figure as small as `lo` is written in: the largest prefix in which it is 0.1 or more, and the
/// decimals that show two of its digits. Returns the prefix's factor, the prefix and the decimals.
fn figure_places(lo: f64) -> (f64, &'static str, usize) {
    const STEPS: [(f64, &str); 7] =
        [(1e6, "M"), (1e3, "k"), (1.0, ""), (1e-3, "m"), (1e-6, "\u{b5}"), (1e-9, "n"), (1e-12, "p")];
    let &(factor, prefix) = STEPS.iter().find(|(f, _)| lo / f >= 0.1 * (1.0 - 1e-9)).unwrap_or(&STEPS[6]);
    (factor, prefix, usize::try_from(1 - (lo / factor).log10().floor() as i32).unwrap_or(0))
}

/// A spec figure as its line writes it: a prefix and decimals fixed for the range - those of the smallest figure the
/// range can have ([`figure_places`]) - and the number rounded up, as a limit is. The counters have no range to
/// fix them on: theirs go by the figure itself. Returns the number, the prefix, and the widest number of the range.
fn spec_number(m: &Measured, u: f64) -> (String, &'static str, String) {
    let (lo, hi) = range_figures(m).unwrap_or((u, u));
    let (factor, prefix, dec) = figure_places(lo);
    let up = |v: f64| {
        let scale = 10f64.powi(dec as i32);
        format!("{:.dec$}", (v / factor * scale - 1e-9).ceil() / scale)
    };
    (up(u), prefix, up(hi.max(u)))
}

#[cfg(test)]
mod power_tests {
    use super::*;
    use opendm858_hal::dm858::frontend::PowerParts;

    fn reading(function: Function, range: u8, watts: f64, parts: PowerParts, status: Status) -> Reading {
        Reading {
            raw: watts,
            value: watts,
            function,
            range: Range::Index(range),
            overload: status.intersects(Status::OVERLOAD | Status::SATURATED),
            status,
            unit: Unit::Watt,
            calculation: None,
            rel: None,
            timestamp_ns: 0,
            duty_pct: None,
            internal_temp_c: None,
            power: Some(parts),
            count: None,
        }
    }

    const DC: PowerParts = PowerParts { volts: 5.02, amps: 0.0846, volts_rms: f64::NAN, amps_rms: f64::NAN };
    const AC: PowerParts = PowerParts { volts: 0.0, amps: 0.0, volts_rms: 12.0, amps_rms: 0.045 };

    #[test]
    fn the_volts_and_the_amps_stand_in_their_places() {
        let t = power_text(&reading(Function::DcPower, 3, 0.4247, DC, Status::NONE), Rate::Medium);
        assert_eq!((t.volts, t.amps), (("5.02".into(), "V".into()), ("84.60".into(), "mA".into())));
        assert_eq!(t.shape, "-120.00", "the widest: 120 mA with its sign");
        assert_eq!((t.pf.as_str(), t.va.as_str(), t.why.as_str()), ("", "", ""), "DC power: no power factor");
        // Slow: a digit more
        let t = power_text(&reading(Function::DcPower, 3, 0.4247, DC, Status::NONE), Rate::Slow);
        assert_eq!((t.volts.0.as_str(), t.amps.0.as_str()), ("5.020", "84.600"));
        // AC power: the RMS, its power factor and its apparent power, no sign
        let t = power_text(&reading(Function::AcPower, 3, 0.47, AC, Status::NONE), Rate::Medium);
        assert_eq!((t.volts.0.as_str(), t.amps.0.as_str(), t.shape.as_str()), ("12.00", "45.00", "120.00"));
        assert_eq!((t.pf.as_str(), t.va.as_str()), ("PF 0.870", "0.540 VA"));
    }

    /// Nominal zeros and scales: the numbers stay, with the word for it; another reason comes first.
    #[test]
    fn power_without_its_calibration_says_so() {
        let t = power_text(&reading(Function::DcPower, 3, 0.4247, DC, Status::UNCAL), Rate::Medium);
        assert_eq!(t.text(), "5.02 V | 84.60 mA | Uncalibrated | Settings > Calibration");
        let t = power_text(&reading(Function::AcPower, 3, 0.47, AC, Status::UNCAL), Rate::Medium);
        assert_eq!(t.text(), "12.00 V | 45.00 mA | PF 0.870 | 0.540 VA | Uncalibrated | Settings > Calibration");
        let over = PowerParts { amps: 0.15, ..DC };
        let flags = Status::OVERLOAD | Status::UNCAL;
        let t = power_text(&reading(Function::DcPower, 3, f64::NAN, over, flags), Rate::Medium);
        assert_eq!(t.text(), "5.02 V | OL mA | Overload | amps over 120 mA");
    }

    #[test]
    fn a_sum_keeps_five_digits_and_carries_into_the_next_prefix() {
        let s = |v: f64| join(five_digits(v, "Wh"));
        assert_eq!(s(208.4512e-6), "208.45 \u{b5}Wh");
        assert_eq!(s(999.996e-6), "1.0000 mWh", "the rounding's carry: the next prefix");
        assert_eq!(s(0.04), "40.000 mWh");
        assert_eq!(s(-2.5), "-2.5000 Wh", "a battery charged: the sum below zero");
        assert_eq!(s(1234.5), "1.2345 kWh");
        assert_eq!(s(f64::NAN), "--- Wh");
        // the counter's: a period, a frequency carried into kilohertz
        assert_eq!(join(five_digits(1.00030009e-3, "s")), "1.0003 ms");
        assert_eq!(join(five_digits(999.9996, "Hz")), "1.0000 kHz");
        assert_eq!((duration_text(17), duration_text(3723)), ("0:17".to_string(), "1:02:03".to_string()));
    }

    #[test]
    fn a_reading_without_a_number_says_why_and_shows_nothing_from_it() {
        // a load the rebuild cannot follow: DC keeps its means, AC loses its RMS and the power factor
        let flags = Status::OVERLOAD | Status::UNSTEADY;
        let t = power_text(&reading(Function::DcPower, 3, 0.43, DC, flags), Rate::Medium);
        assert_eq!((t.volts.0.as_str(), t.amps.0.as_str(), t.why.as_str()), ("5.02", "84.60", "Unsteady load"));
        assert_eq!(t.means, ["it changes at 7 to 12 Hz"]);
        let t = power_text(&reading(Function::AcPower, 3, 0.47, AC, flags), Rate::Medium);
        assert_eq!((t.volts.0.as_str(), t.amps.0.as_str(), t.pf.as_str(), t.va.as_str()), ("---", "---", "", ""));
        // the amps past their range's limit
        let over = PowerParts { amps: 0.15, ..DC };
        let t = power_text(&reading(Function::DcPower, 3, f64::NAN, over, Status::OVERLOAD), Rate::Medium);
        assert_eq!((t.volts.0.as_str(), t.amps.0.as_str(), t.why.as_str()), ("5.02", "OL", "Overload"));
        assert_eq!(t.means, ["amps over 120 mA"]);
        let t = power_text(&reading(Function::DcPower, 2, f64::NAN, over, Status::OVERLOAD), Rate::Medium);
        assert_eq!(t.means, ["amps over 12 mA"]);
        // set by hand, once the front end is off it: what flows
        let off = Status::OVERLOAD | Status::OFF_RANGE;
        let t = power_text(&reading(Function::DcPower, 3, 0.75, over, off), Rate::Medium);
        assert_eq!((t.volts.0.as_str(), t.amps.0.as_str(), t.why.as_str()), ("5.02", "OL", "Overload"));
        assert_eq!(t.means, ["amps over 120 mA", "now 150 mA"]);
        // the volts past the path's 40 V
        let high = PowerParts { volts: 41.0, ..DC };
        let flags = Status::OVERLOAD | Status::SATURATED;
        let t = power_text(&reading(Function::DcPower, 3, f64::NAN, high, flags), Rate::Medium);
        assert_eq!((t.volts.0.as_str(), t.why.as_str()), ("OL", "Overload"));
        assert_eq!(t.means, ["volts over 40 V"]);
        // peaks past the converter, the values within: a load that draws pulses, a ripple on the volts
        for (index, line) in [(3, "peaks over 250 mA"), (4, "peaks over 7.5 A")] {
            let flags = Status::OVERLOAD | Status::PEAKS_OVER;
            let t = power_text(&reading(Function::DcPower, index, 0.43, DC, flags), Rate::Medium);
            assert_eq!((t.volts.0.as_str(), t.amps.0.as_str(), t.why.as_str()), ("5.02", "OL", "Overload"));
            assert_eq!(t.means, [line]);
        }
        let t = power_text(&reading(Function::DcPower, 3, 0.43, DC, Status::OVERLOAD), Rate::Medium);
        assert_eq!((t.volts.0.as_str(), t.amps.0.as_str(), t.why.as_str()), ("OL", "84.60", "Overload"));
        assert_eq!(t.means, ["peaks over 40 V"]);
    }
}
