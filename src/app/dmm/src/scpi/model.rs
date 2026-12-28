// Copyright (C) 2026 Julian Decker
// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What SCPI keeps beside the meter: each function's own settings (a Truevolt meter keeps a range, an integration
//! time and a null value per function, where the core keeps the present function's), the trigger settings, the
//! acquisition `INITiate` started and the window of the core's reading memory that is SCPI's reading memory, the data
//! format, and the status of the trigger system.
//!
//! The ranges, resolutions and integration times are the meter's own; a value between them is rounded the way
//! Keysight rounds: a range up to the next one that holds it, an integration time up to the next longer one, a
//! resolution to the fastest rate that reaches it. A value beyond the meter's last is set to the last and says so
//! (-222, "value clipped to upper limit").

use std::collections::BTreeSet;

use crate::core::acquire::Setup;
use crate::core::instrument::Snapshot;
use crate::core::math::Quantity;
use crate::core::memory::Span;
use crate::core::reading::Reading;
use crate::core::trigger::{Source, TriggerModel};
use crate::settings::{Function, Range, Rate};
use opendm858_hal::dm858::range as hal_range;

use super::error::{code, Error};
use super::format;
use super::instrument::{ImageFormat, TempUnit};
use super::param::Num;

/// The language a program speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Language {
    /// Keysight's Truevolt meters (34460A/61A/65A/70A), which the DM858's guide follows.
    #[default]
    Truevolt,
    /// The classic HP/Agilent 34401A.
    Hp34401a,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::Truevolt, Language::Hp34401a];

    /// The word the settings file keeps.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Truevolt => "truevolt",
            Self::Hp34401a => "34401a",
        }
    }

    /// The name the settings show.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Truevolt => "Keysight Truevolt",
            Self::Hp34401a => "HP 34401A",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.word().eq_ignore_ascii_case(s.trim()))
    }
}

/// The readings SCPI's reading memory holds (the DM858's own figure); older ones are lost (QUES bit 14).
pub const MEMORY: u64 = 500_000;
/// The sample and trigger counts (Keysight's 34461A).
pub const MAX_SAMPLES: i64 = 1_000_000;
pub const MAX_TRIGGERS: i64 = 1_000_000;
/// The longest trigger delay, s.
pub const MAX_DELAY_S: f64 = 3600.0;

/// A function's secondary measurement (`[SENSe:]<function>:SECondary`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Secondary {
    #[default]
    Off,
    /// The reading before the math (`"CALCulate:DATA"`).
    CalcData,
    /// The sensor's own value: a thermocouple's volts, an RTD's ohms (`"SENSe:DATA"`).
    SenseData,
}

impl Secondary {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::CalcData => "CALC:DATA",
            Self::SenseData => "SENS:DATA",
        }
    }
}

/// A function's own settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FnSettings {
    pub range: Range,
    pub rate: Rate,
    pub null: bool,
    pub null_value: f64,
    /// The null value is taken from the reading on show when null goes on.
    pub null_auto: bool,
    pub secondary: Secondary,
}

impl FnSettings {
    pub fn default_for(f: Function) -> Self {
        Self {
            range: Range::Auto,
            rate: default_rate(f),
            null: false,
            null_value: 0.0,
            null_auto: true,
            secondary: Secondary::Off,
        }
    }
}

/// The rate after a reset: Keysight's 10 PLC rounded up to the meter's next, where the rate is the program's to set;
/// the meter's own where it is fixed or an AC one.
pub fn default_rate(f: Function) -> Rate {
    match f {
        Function::Dcv | Function::Dci | Function::Ohm2 | Function::Ohm4 => Rate::Slow,
        _ => Rate::fixed_for(f).unwrap_or(Rate::Medium),
    }
}

/// Whether a program sets the integration time of `f` (`NPLC`, `RESolution`).
pub const fn has_nplc(f: Function) -> bool {
    matches!(f, Function::Dcv | Function::Dci | Function::Ohm2 | Function::Ohm4)
}

/// The trigger settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TriggerSettings {
    pub source: Source,
    /// Triggers per INIT; `None` is INFinity.
    pub count: Option<u32>,
    pub samples: u32,
    /// The delay after a trigger, s; `None`: automatic (the meter settles a configuration change on its own).
    pub delay: Option<f64>,
    pub slope_negative: bool,
}

impl Default for TriggerSettings {
    fn default() -> Self {
        Self { source: Source::Immediate, count: Some(1), samples: 1, delay: None, slope_negative: true }
    }
}

impl TriggerSettings {
    /// The core's trigger model for these settings.
    pub fn model(&self) -> TriggerModel {
        TriggerModel {
            source: self.source,
            count: self.count,
            samples: self.samples,
            delay_ns: (self.delay.unwrap_or(0.0) * 1e9).round() as u64,
        }
    }

    /// Readings per INIT; `None` without end.
    pub fn expected(&self) -> Option<u64> {
        self.count.map(|c| u64::from(c) * u64::from(self.samples))
    }
}

/// An acquisition INIT, READ? or MEASure? started: its readings from `from` on in the core's memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Acquisition {
    pub from: u64,
    pub expected: Option<u64>,
    /// Where it stopped: done, aborted, or handed back to the panel.
    pub end: Option<u64>,
    /// The memory's generation when it started: a memory cleared since has lost it.
    pub generation: u64,
}

impl Acquisition {
    pub fn done(&self) -> bool {
        self.end.is_some()
    }

    /// Whether it ended before taking what it was to take.
    pub fn short(&self) -> bool {
        match (self.end, self.expected) {
            (Some(end), Some(e)) => end < self.from + e,
            _ => false,
        }
    }
}

/// What a configuration is, to see that it changed (OPER bit 8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fingerprint {
    function: Function,
    range: Range,
    rate: Rate,
    rel: bool,
}

impl Fingerprint {
    pub fn of(s: &Snapshot) -> Self {
        Self { function: s.setup.function, range: s.setup.range, rate: s.setup.rate_in_force(), rel: s.rel }
    }
}

/// SCPI's side of the meter.
#[derive(Clone, Debug)]
pub struct Model {
    /// The temperature unit the Sensor function's null value is in.
    pub temp_unit: TempUnit,
    pub language: Language,
    pub per_fn: [FnSettings; 14],
    pub trigger: TriggerSettings,
    pub acq: Option<Acquisition>,
    /// The first reading R? and DATA:REMove? have not taken.
    pub start: u64,
    pub threshold: u64,
    /// `FORMat:DATA REAL,64` and `FORMat:BORDer SWAPped`.
    pub real: bool,
    pub swapped: bool,
    /// `CALCulate:AVERage:STATe`.
    pub stats: bool,
    pub image: ImageFormat,
    /// `*PSC`.
    pub psc: bool,
    /// The program runs the trigger system: the meter's free run is stopped until LOCAL.
    pub owns_trigger: bool,
    /// Sessions whose `*OPC` waits for the operations to complete.
    pub opc: BTreeSet<u64>,
    /// `SYSTem:IDENtify HP34401A`: `*IDN?` as a 34401A.
    pub idn_hp: bool,
    /// `SYSTem:LOCK`: requests granted, from one session.
    pub lock: Option<(u64, u32)>,
    /// The configuration at the last INIT, READ? or MEASure?.
    pub armed_config: Option<Fingerprint>,
    /// `RANGe:AUTO ONCE`: the range is fixed where autorange is after the reading after this one.
    pub range_once: Option<u64>,
    /// The frequency (or period) a program expects, from `CONF:FREQ <range>`: kept for `CONF?`.
    pub freq_range: f64,
    pub period_range: f64,
    /// The reading the overload events were looked for up to.
    pub seen: u64,
    /// `[SENSe:]DATA2:CLEar`: the secondary reads 9.91E37 until a reading after this one.
    pub data2_cleared: Option<u64>,
    /// The instrument's status conditions, as the executor last found them.
    pub conditions: super::status::Conditions,
    /// `CALCulate:SCALe:FUNCtion`: dB or dBm, chosen before the scaling goes on.
    pub scale_fn: Option<crate::core::math::Calculation>,
    /// `CALCulate:SMOothing:RESPonse`: the readings the moving average takes.
    pub smoothing: u8,
    /// The thermocouple type `TEMPerature:TRANsducer:TYPE TC` selects.
    pub tc_type: opendm858_hal::dm858::sensor::SensorType,
    /// `FREQuency:RANGe:LOWer` and `FREQuency:TIMeout:AUTO`: kept, the counter gate decides.
    pub freq_lower: f64,
    pub freq_timeout_auto: bool,
    /// The 34401A's math: the function `CALCulate:FUNCtion` chose and whether `CALCulate:STATe` has it on.
    pub hp_math: HpMath,
    pub hp_math_on: bool,
    /// The 34401A's `DATA:FEED`: readings go to the memory (`"CALC"`) or not (`""`).
    pub hp_feed: bool,
}

/// The 34401A's math functions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HpMath {
    #[default]
    Null,
    Db,
    Dbm,
    Average,
    Limit,
}

impl HpMath {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Null => "NULL",
            Self::Db => "DB",
            Self::Dbm => "DBM",
            Self::Average => "AVER",
            Self::Limit => "LIM",
        }
    }
}

impl Default for Model {
    fn default() -> Self {
        Self {
            language: Language::Truevolt,
            temp_unit: TempUnit::C,
            per_fn: Function::ALL.map(FnSettings::default_for),
            trigger: TriggerSettings::default(),
            acq: None,
            start: 0,
            threshold: 1,
            real: false,
            swapped: false,
            stats: false,
            image: ImageFormat::Png,
            psc: true,
            owns_trigger: false,
            opc: BTreeSet::new(),
            idn_hp: false,
            lock: None,
            armed_config: None,
            range_once: None,
            freq_range: 20.0,
            period_range: 0.05,
            seen: 0,
            data2_cleared: None,
            conditions: super::status::Conditions::default(),
            scale_fn: None,
            smoothing: 10,
            tc_type: opendm858_hal::dm858::sensor::SensorType::TcJ,
            freq_lower: 20.0,
            freq_timeout_auto: true,
            hp_math: HpMath::Null,
            hp_math_on: false,
            hp_feed: true,
        }
    }
}

/// A function's place in [`Function::ALL`].
pub fn index(f: Function) -> usize {
    Function::ALL.iter().position(|&g| g == f).unwrap_or(0)
}

/// A function's name as `FUNCtion?` and `CONFigure?` give it.
pub const fn function_name(f: Function) -> &'static str {
    match f {
        Function::Dcv => "VOLT",
        Function::Acv => "VOLT:AC",
        Function::Dci => "CURR",
        Function::Aci => "CURR:AC",
        Function::Ohm2 => "RES",
        Function::Ohm4 => "FRES",
        Function::Cap => "CAP",
        Function::Cont => "CONT",
        Function::Diode => "DIOD",
        Function::Period => "PER",
        Function::Freq => "FREQ",
        Function::Sensor => "TEMP",
        // SCPI-99's power (no Truevolt has one)
        Function::DcPower => "POW",
        Function::AcPower => "POW:AC",
    }
}

/// The function a `FUNCtion` string names: its nodes as a header would have them (`"VOLTage:AC"`).
pub const FUNCTION_PATTERNS: [(&str, Function); 14] = [
    ("VOLTage[:DC]", Function::Dcv),
    ("VOLTage:AC", Function::Acv),
    ("CURRent[:DC]", Function::Dci),
    ("CURRent:AC", Function::Aci),
    ("RESistance", Function::Ohm2),
    ("FRESistance", Function::Ohm4),
    ("CAPacitance", Function::Cap),
    ("CONTinuity", Function::Cont),
    ("DIODe", Function::Diode),
    ("PERiod", Function::Period),
    ("FREQuency", Function::Freq),
    ("TEMPerature", Function::Sensor),
    ("POWer[:DC]", Function::DcPower),
    ("POWer:AC", Function::AcPower),
];

/// The unit word `DATA:LAST?` writes after a value: a user's sensor's own unit, as typed.
pub fn unit_word<'a>(setup: &'a Setup, calc_db: Option<&'static str>) -> &'a str {
    if let Some(db) = calc_db {
        return db;
    }
    match setup.function {
        Function::Sensor if setup.sensor == opendm858_hal::dm858::sensor::SensorType::User => {
            setup.sensor_params.user_unit.as_str()
        }
        Function::Dcv | Function::Diode => "VDC",
        Function::Acv => "VAC",
        Function::Dci => "ADC",
        Function::Aci => "AAC",
        Function::Ohm2 | Function::Ohm4 | Function::Cont => "OHM",
        Function::Cap => "F",
        Function::Period => "SEC",
        Function::Freq => "HZ",
        Function::Sensor => setup.temp_unit.letter(),
        Function::DcPower | Function::AcPower => "W",
    }
}

/// The unit a function's values are given in, for their suffixes.
pub const fn unit_of(f: Function) -> &'static str {
    match f {
        Function::Dcv | Function::Acv | Function::Diode => "V",
        Function::Dci | Function::Aci => "A",
        Function::Ohm2 | Function::Ohm4 | Function::Cont => "OHM",
        Function::Cap => "F",
        Function::Period => "S",
        Function::Freq => "HZ",
        Function::Sensor => "",
        Function::DcPower | Function::AcPower => "W",
    }
}

/// The range table a function's `RANGe` picks from (frequency and period: their input voltage).
fn table(f: Function) -> &'static [f64] {
    hal_range::table(f.wire()).unwrap_or(&[])
}

/// How many ranges a function has (current's and power's end where the fuses do).
pub fn range_count(f: Function) -> usize {
    hal_range::range_count(f.wire())
}

/// The full scale of range `i` of `f`.
pub fn full_scale(f: Function, i: u8) -> f64 {
    hal_range::full_scale(f.wire(), i as i8)
}

/// `RANGe DEF`: Keysight's default range of the function, or autorange where it has none.
pub fn default_range(f: Function) -> Range {
    let want = match f {
        Function::Dcv => 1000.0,
        Function::Acv => 10.0,
        Function::Ohm2 | Function::Ohm4 => 1e3,
        _ => return Range::Auto,
    };
    range_for(f, want).0
}

/// The range that holds `value` - the smallest one at least as large - or the last, with -222 when none does.
pub fn range_for(f: Function, value: f64) -> (Range, Option<Error>) {
    let n = range_count(f);
    if n == 0 {
        return (Range::Auto, Some(Error::with(code::SETTINGS_CONFLICT, "the function has no ranges")));
    }
    let v = value.abs();
    match table(f)[..n].iter().position(|&fs| v <= fs * (1.0 + 1e-9)) {
        Some(i) => (Range::Index(i as u8), None),
        None => {
            (Range::Index((n - 1) as u8), Some(Error::with(code::DATA_OUT_OF_RANGE, "value clipped to upper limit")))
        }
    }
}

/// A range parameter: a value, MIN, MAX, DEF, or (where the command takes it) AUTO as `Num::Word(0)`.
pub fn range_param(f: Function, n: Num) -> (Range, Option<Error>) {
    let count = range_count(f);
    if count == 0 {
        return (Range::Auto, None);
    }
    match n {
        Num::Min => (Range::Index(0), None),
        Num::Max => (Range::Index((count - 1) as u8), None),
        Num::Def => (default_range(f), None),
        Num::Word(_) => (Range::Auto, None),
        Num::Value(v) => range_for(f, v),
    }
}

/// The full scale of the range in use: the fixed one, or the one autorange is on.
pub fn range_in_use(s: &Snapshot) -> f64 {
    let i = match s.setup.range {
        Range::Index(i) => i,
        Range::Auto => s.range,
    };
    full_scale(s.setup.function, i)
}

/// The resolution a reading has at `rate` on a range of `full_scale`: the range's decade over the digits the rate
/// gives (5½ digits: 10^5).
pub fn resolution(f: Function, rate: Rate, full_scale: f64) -> f64 {
    if full_scale <= 0.0 {
        return 0.0;
    }
    let decade = 10f64.powf((full_scale.log10() - 1e-9).ceil());
    decade / 10f64.powi(i32::from(rate.resolution_halves(f) / 2))
}

/// The fastest rate that gives `wanted` resolution on a range of `full_scale`; the finest there is, with -222, when
/// none does.
pub fn rate_for_resolution(f: Function, wanted: f64, full_scale: f64) -> (Rate, Option<Error>) {
    for rate in [Rate::Fast, Rate::Medium, Rate::Slow] {
        if resolution(f, rate, full_scale) <= wanted * (1.0 + 1e-9) {
            return (rate, None);
        }
    }
    (Rate::Slow, Some(Error::with(code::DATA_OUT_OF_RANGE, "value clipped to lower limit")))
}

/// The rate for an integration time in power-line cycles: rounded up to the next the meter has (0.4, 5, 20); beyond
/// 20, 20 and -222.
pub fn rate_for_nplc(plc: f64) -> (Rate, Option<Error>) {
    if plc > Rate::Slow.nplc() * (1.0 + 1e-9) {
        (Rate::Slow, Some(Error::with(code::DATA_OUT_OF_RANGE, "value clipped to upper limit")))
    } else {
        (Rate::from_nplc(plc), None)
    }
}

/// REL's value while it is on.
pub fn rel_of(s: &Snapshot) -> f64 {
    if s.rel {
        s.reference.unwrap_or(0.0)
    } else {
        0.0
    }
}

/// A reading as SCPI answers it: through REL; an overload or a reading without a number as their codes. (A
/// temperature is in the unit already: the core reads in it.)
pub fn answered(s: &Snapshot, r: &Reading) -> f64 {
    let coded = format::reading_value(r.value, r.status);
    if coded != r.value {
        // (decibels have no side: an overload's are high, whatever the level)
        return if s.setup.quantity == Quantity::Measured { coded } else { coded.abs() };
    }
    r.value - rel_of(s)
}

impl Model {
    /// The settings of `f`.
    pub fn fun(&self, f: Function) -> &FnSettings {
        &self.per_fn[index(f)]
    }

    pub fn fun_mut(&mut self, f: Function) -> &mut FnSettings {
        &mut self.per_fn[index(f)]
    }

    /// The present function's settings follow the meter: what the panel or the core changed shows in a query.
    pub fn sync(&mut self, s: &Snapshot) {
        // the temperature unit changed (UNIT:TEMP, or the panel): the Sensor function's null value, a temperature but
        // for a user's sensor's, follows it
        if s.setup.temp_unit != self.temp_unit {
            let was = std::mem::replace(&mut self.temp_unit, s.setup.temp_unit);
            if s.setup.sensor != opendm858_hal::dm858::sensor::SensorType::User {
                let e = self.fun_mut(Function::Sensor);
                e.null_value = s.setup.temp_unit.from(was, e.null_value);
            }
        }
        let e = self.fun_mut(s.setup.function);
        e.range = s.setup.range;
        e.rate = s.setup.rate_in_force();
        e.null = s.rel;
        if s.rel {
            if let Some(v) = s.reference {
                e.null_value = v;
            }
        }
        // current and power end where the fuses do, a setting: a range kept from before it changed is autorange's
        for f in [Function::Dci, Function::Aci, Function::DcPower, Function::AcPower] {
            if matches!(self.fun(f).range, Range::Index(i) if usize::from(i) >= range_count(f)) {
                self.fun_mut(f).range = Range::Auto;
            }
        }
    }

    /// An operation is still running: an INIT's acquisition not done (what `*OPC`, `*OPC?` and `*WAI` wait for).
    pub fn pending(&self) -> bool {
        self.acq.is_some_and(|a| !a.done())
    }

    /// The readings of SCPI's memory now: `[lo, hi)` in the core's numbering, and whether older ones were lost.
    pub fn window(&self, span: Span) -> (u64, u64, bool) {
        let Some(a) = self.acq else { return (0, 0, false) };
        if span.generation != a.generation {
            return (0, 0, false);
        }
        let mut hi = span.total;
        if let Some(end) = a.end {
            hi = hi.min(end);
        }
        if let Some(e) = a.expected {
            hi = hi.min(a.from + e);
        }
        let lo = self.start.max(a.from);
        let kept = span.first.max(hi.saturating_sub(MEMORY));
        let lost = kept > lo;
        let lo = lo.max(kept).min(hi);
        (lo, hi, lost)
    }

    /// How many readings SCPI's memory holds.
    pub fn points(&self, span: Span) -> u64 {
        let (lo, hi, _) = self.window(span);
        hi - lo
    }

    /// The text `CONFigure?` answers: `"VOLT +1.00000000E+01,+1.00000000E-04"`.
    pub fn conf_text(&self, s: &Snapshot) -> String {
        let f = s.setup.function;
        let name = function_name(f);
        let body = match f {
            Function::Cont | Function::Diode => name.to_string(),
            Function::Sensor => {
                let (ty, sub) = temperature_names(s.setup.sensor, &s.setup.sensor_params);
                format!("{name} {ty},{sub},{},{}", format::nr3(1.0), format::nr3(0.001))
            }
            Function::Freq | Function::Period => {
                let range = if f == Function::Freq { self.freq_range } else { self.period_range };
                let res = range * 10f64.powi(-i32::from(s.setup.rate_in_force().resolution_halves(f) / 2));
                format!("{name} {},{}", format::nr3(range), format::nr3(res))
            }
            _ => {
                let fs = range_in_use(s);
                format!("{name} {},{}", format::nr3(fs), format::nr3(resolution(f, s.setup.rate, fs)))
            }
        };
        format::quoted(&body)
    }
}

/// The transducer and its type as `CONF?` and the TEMPerature queries name them: a 4-wire RTD or thermistor as FRTD or
/// FTH; an RTD's type is its alpha's last two digits (85, 91, 92), a thermistor's its resistance at 25 C.
pub fn temperature_names(
    t: opendm858_hal::dm858::sensor::SensorType,
    p: &crate::core::sensor::SensorParams,
) -> (&'static str, &'static str) {
    use opendm858_hal::dm858::sensor::{RtdCurve, SensorType as T, ThermistorCurve};
    let rtd = match p.rtd_curve {
        RtdCurve::Iec60751 | RtdCurve::Din43760 => "85",
        RtdCurve::Us3911 => "91",
        RtdCurve::Its3926 => "92",
    };
    let ther = match p.ntc_curve {
        Some(ThermistorCurve::Ysi44001) => "100",
        Some(ThermistorCurve::Ysi44002) => "300",
        Some(ThermistorCurve::Ysi44003) => "1000",
        Some(ThermistorCurve::Ysi44004) => "2252",
        Some(ThermistorCurve::Ysi44005) => "3000",
        Some(ThermistorCurve::Ysi44007) => "5000",
        Some(ThermistorCurve::Ysi44017) => "6000",
        Some(ThermistorCurve::Ysi44016 | ThermistorCurve::Ysi44006) => "10000",
        Some(ThermistorCurve::Ysi44008) => "30000",
        Some(ThermistorCurve::Ysi44011) => "100000",
        Some(ThermistorCurve::Ysi44014) => "300000",
        Some(ThermistorCurve::Ysi44015) => "1000000",
        // the beta model: its R25 as the stock's types name them, a figure of its own otherwise
        None => match p.ntc_r25 {
            5_000.0 => "5000",
            10_000.0 => "10000",
            100_000.0 => "100000",
            _ => "0",
        },
    };
    match t {
        T::Rtd if p.four_wire => ("FRTD", rtd),
        T::Thermistor if p.four_wire => ("FTH", ther),
        T::TcB => ("TC", "B"),
        T::TcE => ("TC", "E"),
        T::TcJ => ("TC", "J"),
        T::TcK => ("TC", "K"),
        T::TcN => ("TC", "N"),
        T::TcR => ("TC", "R"),
        T::TcS => ("TC", "S"),
        T::TcT => ("TC", "T"),
        T::Rtd => ("RTD", rtd),
        T::Thermistor => ("THER", ther),
        T::Diode => ("DIOD", "0"),
        T::User => ("USER", "0"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_round_up_and_clip_at_the_top() {
        assert_eq!(range_for(Function::Dcv, 2.0).0, Range::Index(2));
        assert_eq!(range_for(Function::Dcv, 10.0).0, Range::Index(2));
        assert_eq!(range_for(Function::Dcv, 0.001).0, Range::Index(0));
        assert_eq!(range_for(Function::Dcv, -5.0).0, Range::Index(2));
        let (r, e) = range_for(Function::Dcv, 2000.0);
        assert_eq!(r, Range::Index(4));
        assert_eq!(e.unwrap().code, code::DATA_OUT_OF_RANGE);
        assert_eq!(default_range(Function::Dcv), Range::Index(4));
        assert_eq!(default_range(Function::Acv), Range::Index(2));
        assert_eq!(default_range(Function::Ohm2), Range::Index(1));
        assert_eq!(default_range(Function::Dci), Range::Auto);
        assert_eq!(range_param(Function::Ohm2, Num::Max).0, Range::Index(6));
        assert_eq!(range_param(Function::Ohm2, Num::Word(0)).0, Range::Auto);
    }

    #[test]
    fn a_kept_range_that_is_gone_is_autorange_s() {
        use crate::core::{acquire::Setup, instrument::Stepper, memory::Memory};
        use opendm858_hal::dm858::sim::{Profile, SimConverter};
        let sim = SimConverter::new(Profile::Ideal, 1);
        let meter = Stepper::new(sim, Setup::default(), std::sync::Arc::new(Memory::new(16))).unwrap();
        let mut m = Model::default();
        m.fun_mut(Function::Dci).range = Range::Index(7);
        m.fun_mut(Function::Aci).range = Range::Index(6);
        m.sync(&meter.snapshot());
        assert_eq!((m.fun(Function::Dci).range, m.fun(Function::Aci).range), (Range::Auto, Range::Index(6)));
    }

    #[test]
    fn resolutions_and_integration_times() {
        // 10 V at 5½ digits reads to 100 uV, at 4½ to 1 mV
        assert!((resolution(Function::Dcv, Rate::Slow, 10.0) - 1e-4).abs() < 1e-12);
        assert!((resolution(Function::Dcv, Rate::Fast, 10.0) - 1e-3).abs() < 1e-12);
        assert!((resolution(Function::Dcv, Rate::Slow, 0.1) - 1e-6).abs() < 1e-15);
        assert_eq!(rate_for_resolution(Function::Dcv, 1e-3, 10.0).0, Rate::Fast);
        assert_eq!(rate_for_resolution(Function::Dcv, 1e-4, 10.0).0, Rate::Slow);
        let (r, e) = rate_for_resolution(Function::Dcv, 1e-6, 10.0);
        assert_eq!(r, Rate::Slow);
        assert!(e.is_some());
        assert_eq!(rate_for_nplc(0.02).0, Rate::Fast);
        assert_eq!(rate_for_nplc(1.0).0, Rate::Medium);
        assert_eq!(rate_for_nplc(10.0).0, Rate::Slow);
        assert_eq!(rate_for_nplc(20.0), (Rate::Slow, None));
        assert!(rate_for_nplc(100.0).1.is_some());
    }

    #[test]
    fn the_memory_window() {
        let mut m = Model::default();
        let span = |first, total| Span { first, total, generation: 1 };
        assert_eq!(m.window(span(0, 100)), (0, 0, false));
        m.acq = Some(Acquisition { from: 10, expected: Some(5), end: None, generation: 1 });
        m.start = 10;
        assert_eq!(m.window(span(0, 12)), (10, 12, false));
        assert_eq!(m.window(span(0, 100)), (10, 15, false));
        m.start = 13;
        assert_eq!(m.points(span(0, 100)), 2);
        // the memory cleared since: lost
        assert_eq!(m.window(Span { first: 0, total: 100, generation: 2 }), (0, 0, false));
        // more than the memory holds: the oldest go
        m.acq = Some(Acquisition { from: 0, expected: None, end: None, generation: 1 });
        m.start = 0;
        let (lo, hi, lost) = m.window(span(0, MEMORY + 10));
        assert_eq!((lo, hi, lost), (10, MEMORY + 10, true));
    }

    #[test]
    fn temperatures_convert_both_ways() {
        assert!((TempUnit::F.from_celsius(100.0) - 212.0).abs() < 1e-9);
        assert!((TempUnit::K.from_celsius(0.0) - 273.15).abs() < 1e-9);
        assert!((TempUnit::F.to_celsius(32.0)).abs() < 1e-9);
        assert!((TempUnit::F.from(TempUnit::K, 273.15) - 32.0).abs() < 1e-9);
    }
}
