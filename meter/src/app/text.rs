// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The reading and the range as text, as the screen shows them.

use opendm858_dmm::accuracy::{self, Measured, Note, Unspecified};
use opendm858_dmm::core::{ranges, Status};
use opendm858_dmm::{Function, Range, Rate, Reading, Unit, WarmupState};
use opendm858_hal::dm858::{model, range};

use super::App;

/// How long the input's new path - another function, a range set by hand or by autorange - may go without a reading
/// before the read-out stops showing the last one, which is of another path, and runs its busy pattern instead.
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
    /// The step of the busy pattern while the read-out awaits a reading of the path the input runs on now: the path
    /// moved (`Snapshot::path_moved`) more than [`BUSY_AFTER`] ago with no reading on it since. Only while the meter
    /// runs free: a hold, a Single and a program keep the last reading on show, as they asked for it.
    pub fn busy_step(&self) -> Option<u64> {
        if self.meter.is_holding() || self.meter.is_single_armed() || self.program_has_meter() {
            return None;
        }
        let moved = self.meter.snapshot().path_moved?;
        let waited = self.meter.now_ns().saturating_sub(moved).checked_sub(BUSY_AFTER.as_nanos() as u64)?;
        Some(waited / self.busy_step_ns.max(1))
    }

    /// Number part and unit part of the main read-out in its fixed places, e.g. `("- 12.34", "mV")`; while it runs
    /// the busy pattern ([`Self::busy_step`]) the word [`MEASURING`] and no unit.
    pub fn main_parts(&self) -> (String, String) {
        if self.busy_step().is_some() {
            return (MEASURING.into(), String::new());
        }
        read_parts(self.last.as_ref(), self.meter.settings().rate)
    }

    /// The main read-out as one string without its blank places, `-12.34 mV`; the form scripts compare against.
    pub fn main_text(&self) -> String {
        join(compact(self.main_parts()))
    }

    /// Number part and unit part of the 2ND read-out; empty when 2ND is off.
    pub fn second_parts(&self) -> (String, String) {
        self.second.as_ref().map_or_else(|| (String::new(), String::new()), |s| read_parts(s.last.as_ref(), s.meter.settings().rate))
    }

    /// The places the read-out writes in now, for the statistics and the trend: the reading on show's, else the
    /// newest's; `None` before a reading (or a counter's overload).
    pub fn places(&self) -> Option<Places> {
        let r = self.last.as_ref().or(self.newest.as_ref())?;
        places(r, self.meter.settings().rate)
    }

    /// The input line at the box's foot. DC volts: the input impedance in effect on the range running - the divider's
    /// about 10 MOhm on 100 mV and 1 V (11.2 MOhm from 10 V up, which always have it), or more than 10 GOhm with it
    /// off. Over it in DC and AC volts, why the newest reading is an overload when its peaks were rather than its value
    /// (DC: mains hum on a high-impedance source, a ripple, past where the 100 mV range's amplifier clips; AC: a wave
    /// whose crest AD2 clips). None in the other functions, nor in AC volts without the warning.
    pub fn input_line(&self) -> Option<(String, Option<&'static str>)> {
        use opendm858_dmm::InputZ;
        let s = self.meter.settings();
        let over = self.last.as_ref().or(self.newest.as_ref()).is_some_and(|r| r.status.contains(Status::PEAKS_OVER));
        let warn = over.then_some("Peaks over range");
        match s.function {
            Function::Dcv => {
                let z = match (self.meter.snapshot().range, s.input_z) {
                    (0 | 1, InputZ::High) => ">10 G\u{3a9}",
                    (0 | 1, InputZ::Divider) => "10 M\u{3a9}",
                    _ => "11.2 M\u{3a9}",
                };
                Some((format!("Input {z}"), warn))
            }
            Function::Acv => warn.map(|w| (String::new(), Some(w))),
            _ => None,
        }
    }

    /// The reading's uncertainty as the block beside it says it (docs/accuracy.md): the figure while the specification
    /// holds, else why it does not. Nothing at all before a reading.
    pub fn uncertainty(&self) -> Trust {
        let Some(r) = self.last.as_ref().or(self.newest.as_ref()) else {
            return Trust::default();
        };
        trust_own(r, self.meter.settings().rate, model::model(), self.warmup.state(), self.cal_own(r))
    }

    /// The uncertainty of the user's reference (% of its value, 0 not set) when the reading's range reads by points of
    /// the user's; none on the factory's.
    pub fn cal_own(&self, r: &Reading) -> Option<f64> {
        let range = match r.range {
            Range::Index(i) => i,
            Range::Auto => 0,
        };
        self.cal.in_use(super::calibration::CalRange::new(r.function, range)).then(|| self.cal.user.uncertainty.unwrap_or(0.0))
    }

    /// The places a quantity much smaller than a reading is written in on the range on show - a drift a minute: those
    /// of the range's uncertainty (its prefix's factor, the prefix, the decimals), so the two read alike. `None` where
    /// the sheet gives the range no figure to take them from, and in dB.
    pub fn fine_places(&self) -> Option<(f64, &'static str, usize)> {
        let r = self.last.as_ref().or(self.newest.as_ref())?;
        let Range::Index(index) = r.range else { return None };
        if matches!(r.calculation, Some("dB" | "dBm")) {
            return None;
        }
        // with REL, which the sheet asks of some ranges: the places are the range's either way
        let m = Measured { model: model::model(), function: r.function, range: index, rate: self.meter.settings().rate, value: 0.0, rel: true };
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

    /// Label of the active range of the main measurement: `AUTO`, `AUTO 1 V`, or the full scale of a fixed range.
    /// For continuity, shows the continuity threshold.
    pub fn range_label(&self) -> String {
        let s = self.meter.settings();
        if s.function == Function::Cont {
            format!("THR {:.0}Ω", self.cont_threshold)
        } else if s.function == Function::Sensor {
            s.sensor_type.name().to_string()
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
/// overloaded and the unit of its range, `-OL mV`: which way and on what scale is still worth knowing.
pub fn read_parts(r: Option<&Reading>, rate: Rate) -> (String, String) {
    let Some(r) = r else {
        return ("---".into(), String::new());
    };
    if r.overload {
        let unit = match (r.calculation, places(r, rate)) {
            (Some(c @ ("dB" | "dBm")), _) => c.to_string(),
            (_, Some(p)) => format!("{}{}", p.prefix, r.unit.symbol()),
            _ => String::new(),
        };
        if r.status.contains(Status::UNDERRANGE) {
            return (format!(" {UNDERLOAD}"), unit);
        }
        return (format!("{}{OVERLOAD}", if r.raw < 0.0 { '-' } else { ' ' }), unit);
    }
    let Some(p) = places(r, rate).filter(|_| r.value.is_finite()) else {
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
    if matches!(r.calculation, Some("dB" | "dBm")) {
        return Some(Places { factor: 1.0, prefix: "", int: 3, dec: 3 });
    }
    let halves = rate.resolution_halves(r.function);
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
        Function::Freq | Function::Period => counter_places(r.value, halves),
        // a range without a full scale: from the value, as a counter's
        _ if fs <= 0.0 => counter_places(r.value, halves),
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
/// (six at 5.5): `1.23456` kHz, `12.3456` kHz, `123.456` kHz - the digits keep their cells, the point moves.
fn counter_places(v: f64, halves: u8) -> Option<Places> {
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
    Some(Places { factor, prefix, int, dec: digits.saturating_sub(int) })
}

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
    const STEPS: [(f64, &str); 7] = [(1e6, "M"), (1e3, "k"), (1.0, ""), (1e-3, "m"), (1e-6, "µ"), (1e-9, "n"), (1e-12, "p")];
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
}

impl Trust {
    fn not(why: &'static str, means: &str) -> Self {
        Self { why, lines: [means].into_iter().filter(|s| !s.is_empty()).map(String::from).collect(), ..Self::default() }
    }

    /// The block as one line, for the scripts: `+/- 23.4 uV | 0.03 % + 0.004 % | 1 year`, or the word in the figure's place.
    pub fn text(&self) -> String {
        let first = self.figure.as_ref().map_or(self.why.to_string(), |(n, u)| format!("\u{b1} {} {u}", n.trim()));
        std::iter::once(first).chain(self.lines.iter().cloned()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" | ")
    }
}

/// See [`App::uncertainty`]. What stops the specification from holding comes first: an overload, a reading without
/// calibration behind it, a meter still warming up; then what the sheet itself leaves out.
#[cfg(test)]
pub fn trust(r: &Reading, rate: Rate, model: model::Model, warmup: WarmupState) -> Trust {
    trust_own(r, rate, model, warmup, None)
}

/// [`trust`] on the user's calibration when `own` is the uncertainty of the user's reference (% of its value, 0 not
/// set): its term adds to the data sheet's, and the line that gives the period says so in its place - the data sheet's
/// year is the factory's calibration's.
pub fn trust_own(r: &Reading, rate: Rate, model: model::Model, warmup: WarmupState, own: Option<f64>) -> Trust {
    if r.status.contains(Status::UNDERRANGE) {
        return Trust::not("Too small", "below what this range measures");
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
    let u = match accuracy::uncertainty(&m) {
        Ok(u) => u,
        Err(Unspecified::NoSpec) if r.function == Function::Sensor => return Trust::not("No spec", "set by the sensor"),
        Err(Unspecified::NoSpec) => return Trust::not("No spec", "not specified for this range"),
        Err(Unspecified::NeedsRel) => return Trust::not("Needs REL", "specified with REL on"),
        Err(Unspecified::BelowRange(_)) if r.function == Function::Cap => return Trust::not("Low input", "specified from 10 % of range"),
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
        Some(pct) if pct > 0.0 => format!("My calibration + {} %", crate::keyboard::si_number(pct)),
        Some(_) => "My calibration".to_string(),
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
    let total = u.value + own.map_or(0.0, |pct| value.abs() * pct / 100.0);
    let (number, prefix, shape) = uncertainty_number(&m, total);
    Trust { figure: Some((number, format!("{prefix}{}", r.unit.symbol()))), shape, why: "", lines }
}

/// The smallest and the largest uncertainty a range can have: at the lowest input the sheet covers, and where the
/// range overloads. `None` where the sheet gives the range no figure, and for the counters, which have no range.
fn range_figures(m: &Measured) -> Option<(f64, f64)> {
    if matches!(m.function, Function::Freq | Function::Period) {
        return None;
    }
    let at = |value: f64| accuracy::uncertainty(&Measured { value, ..*m }).map(|u| u.value).ok();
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
    const STEPS: [(f64, &str); 7] = [(1e6, "M"), (1e3, "k"), (1.0, ""), (1e-3, "m"), (1e-6, "\u{b5}"), (1e-9, "n"), (1e-12, "p")];
    let &(factor, prefix) = STEPS.iter().find(|(f, _)| lo / f >= 0.1 * (1.0 - 1e-9)).unwrap_or(&STEPS[6]);
    (factor, prefix, usize::try_from(1 - (lo / factor).log10().floor() as i32).unwrap_or(0))
}

/// An uncertainty as its line writes it: a prefix and decimals fixed for the range - those of the smallest figure the
/// range can have ([`figure_places`]) - and the number rounded up, as an uncertainty is. The counters have no range to
/// fix them on: theirs go by the figure itself. Returns the number, the prefix, and the widest number of the range.
fn uncertainty_number(m: &Measured, u: f64) -> (String, &'static str, String) {
    let (lo, hi) = range_figures(m).unwrap_or((u, u));
    let (factor, prefix, dec) = figure_places(lo);
    let up = |v: f64| {
        let scale = 10f64.powi(dec as i32);
        format!("{:.dec$}", (v / factor * scale - 1e-9).ceil() / scale)
    };
    (up(u), prefix, up(hi.max(u)))
}
