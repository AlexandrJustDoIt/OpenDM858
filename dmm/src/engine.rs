// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The measurement engine: turns front-end samples into readings, autoranges, and applies calculations.
//!
//! It has no clock and no I/O of its own. The caller (the daemon) decides when to call [`Meter::measure`]; the front end
//! is passed in as `&mut impl FrontEnd`.

use opendm858_hal::dm858::frontend::{Config, FrontEnd, FrontEndError, RawReading};
use opendm858_hal::dm858::range;

use crate::reading::{Reading, Unit};
use crate::settings::{Function, Range, Rate, Settings};

/// Reference resistance for the `dBm` calculation. A bench DMM usually offers this as a setting; the DM858 app only
/// shows `DBM`, so 50 Ω is a documented starting assumption until the meter's menu is checked.
pub const DBM_REFERENCE_OHM: f64 = 50.0;

/// The calculations the stock app offers (`CalculationFunction` in `ProtoData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calculation {
    None,
    /// Relative to a stored reference.
    Rel,
    Db,
    Dbm,
    Min,
    Max,
    Average,
    /// Sum of all readings.
    Total,
    /// Power factor. The app has the entry, but its definition for a DMM was not recovered; the engine reports it as
    /// unsupported instead of inventing a formula.
    Pf,
}

impl Calculation {
    pub const ALL: [Self; 9] =
        [Self::None, Self::Rel, Self::Db, Self::Dbm, Self::Min, Self::Max, Self::Average, Self::Total, Self::Pf];

    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::Rel => "REL",
            Self::Db => "DB",
            Self::Dbm => "DBM",
            Self::Min => "MIN",
            Self::Max => "MAX",
            Self::Average => "AVERAGE",
            Self::Total => "TOTAL",
            Self::Pf => "PF",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_uppercase();
        Self::ALL.into_iter().find(|c| c.name() == s)
    }
}

/// Trigger source (`TRIGger:SOURce`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerSource {
    Immediate,
    Bus,
    External,
}

impl TriggerSource {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Immediate => "IMM",
            Self::Bus => "BUS",
            Self::External => "EXT",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "IMM" | "IMMEDIATE" => Some(Self::Immediate),
            "BUS" => Some(Self::Bus),
            "EXT" | "EXTERNAL" => Some(Self::External),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Stats {
    count: u64,
    sum: f64,
    min: f64,
    max: f64,
}

impl Stats {
    fn add(&mut self, v: f64) {
        if !v.is_finite() {
            return;
        }
        if self.count == 0 {
            self.min = v;
            self.max = v;
        } else {
            self.min = self.min.min(v);
            self.max = self.max.max(v);
        }
        self.count += 1;
        self.sum += v;
    }

    fn reset(&mut self) {
        *self = Self::default();
    }

    fn average(&self) -> f64 {
        if self.count == 0 {
            f64::NAN
        } else {
            self.sum / self.count as f64
        }
    }
}

/// The meter: settings, calculation state and statistics.
#[derive(Clone, Debug)]
pub struct Meter {
    settings: Settings,
    calculation: Calculation,
    trigger_source: TriggerSource,
    sample_count: u32,
    rel: Option<f64>,
    dbm_reference_ohm: f64,
    hold: bool,
    single: bool,
    stats: Stats,
    last: Option<Reading>,
    /// Range index autorange starts from and that the next measurement uses.
    auto_index: u8,
    /// AC autorange: the range and the time (`RawReading::timestamp_ns`) since which every reading has wanted a
    /// smaller range. The step down waits [`AC_DOWN_HOLD_NS`] for it.
    down_since: Option<(u8, u64)>,
    configured: Option<Config>,
    /// What the sensor itself read for the last temperature of an NTC (ohm) or a diode (V).
    sensor_input: Option<f64>,
}

impl Default for Meter {
    fn default() -> Self {
        Self::new()
    }
}

impl Meter {
    pub fn new() -> Self {
        Self {
            settings: Settings::default(),
            calculation: Calculation::None,
            trigger_source: TriggerSource::Immediate,
            sample_count: 1,
            rel: None,
            dbm_reference_ohm: DBM_REFERENCE_OHM,
            hold: false,
            single: false,
            stats: Stats::default(),
            last: None,
            auto_index: 0,
            down_since: None,
            configured: None,
            sensor_input: None,
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn calculation(&self) -> Calculation {
        self.calculation
    }

    pub fn trigger_source(&self) -> TriggerSource {
        self.trigger_source
    }

    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    pub fn reference(&self) -> Option<f64> {
        self.rel
    }

    pub fn last(&self) -> Option<&Reading> {
        self.last.as_ref()
    }

    pub fn is_holding(&self) -> bool {
        self.hold
    }

    pub fn is_single_armed(&self) -> bool {
        self.single
    }

    /// The reference resistance of dBm (ohm; 50 by default).
    pub fn dbm_reference_ohm(&self) -> f64 {
        self.dbm_reference_ohm
    }

    /// Sets the dBm reference resistance (ohm, > 0).
    pub fn set_dbm_reference_ohm(&mut self, ohm: f64) -> Result<(), &'static str> {
        if !(ohm.is_finite() && ohm > 0.0) {
            return Err("the dBm reference must be a positive resistance");
        }
        self.dbm_reference_ohm = ohm;
        Ok(())
    }

    pub fn statistics(&self) -> (u64, f64, f64, f64) {
        (self.stats.count, self.stats.min, self.stats.max, self.stats.average())
    }

    pub fn clear_stats(&mut self) {
        self.stats.reset();
    }

    pub fn set_function(&mut self, function: Function) {
        if self.settings.function != function {
            self.settings.function = function;
            self.settings.range = Range::Auto;
            self.auto_index = 0;
            self.down_since = None;
            self.stats.reset();
            self.configured = None;
        }
    }

    pub fn set_range(&mut self, range: Range) -> Result<(), &'static str> {
        if !valid_range(self.settings.function, range) {
            return Err("range index out of range for this function");
        }
        self.settings.range = range;
        if let Range::Index(i) = range {
            self.auto_index = i;
        }
        self.down_since = None;
        self.stats.reset();
        self.configured = None;
        Ok(())
    }

    pub fn set_rate(&mut self, rate: Rate) {
        self.settings.rate = rate;
        self.configured = None;
    }

    /// Sets the sensor type of the Sensor function; the front end is reconfigured on the next reading.
    pub fn set_sensor_type(&mut self, ty: opendm858_hal::dm858::sensor::SensorType) {
        if self.settings.sensor_type != ty {
            self.settings.sensor_type = ty;
            self.configured = None;
            self.auto_index = 0;
            self.sensor_input = None;
            self.stats.reset();
        }
    }

    /// The NTC's R25 and B (the Thermistor sensor type).
    pub fn set_ntc(&mut self, p: opendm858_hal::dm858::sensor::NtcParams) {
        self.settings.ntc = p;
    }

    /// The diode sensor's Vf line.
    pub fn set_diode(&mut self, p: opendm858_hal::dm858::sensor::DiodeParams) {
        self.settings.diode = p;
    }

    /// What the sensor read for the last temperature: ohm of an NTC, volts of a diode (`None` for the others).
    pub fn sensor_input(&self) -> Option<f64> {
        self.sensor_input
    }

    /// The function the front end measures with: the Sensor function's NTC as 2-wire resistance (autoranged), its
    /// diode in the diode function; everything else as itself.
    pub fn hw_function(&self) -> Function {
        use opendm858_hal::dm858::sensor::SensorType;
        match (self.settings.function, self.settings.sensor_type) {
            (Function::Sensor, SensorType::Thermistor) => Function::Ohm2,
            (Function::Sensor, SensorType::Diode) => Function::Diode,
            (f, _) => f,
        }
    }

    /// Toggle AD1 chopper (R22 bits 4:3). Applies on next configure.
    pub fn set_chop(&mut self, on: bool) {
        if self.settings.chop != on {
            self.settings.chop = on;
            self.configured = None;
        }
    }

    pub fn set_digits(&mut self, digits: u8) {
        self.settings.set_digits(digits);
    }

    pub fn set_calculation(&mut self, calculation: Calculation) -> Result<(), &'static str> {
        if calculation == Calculation::Pf {
            return Err("PF is not implemented for the DM858 yet");
        }
        self.calculation = calculation;
        Ok(())
    }

    pub fn set_trigger_source(&mut self, source: TriggerSource) {
        self.trigger_source = source;
    }

    pub fn set_sample_count(&mut self, n: u32) -> Result<(), &'static str> {
        if !(1..=100_000).contains(&n) {
            return Err("sample count out of range (1..=100000)");
        }
        self.sample_count = n;
        Ok(())
    }

    /// Stores the current reading as the `REL`/`dB` reference.
    pub fn zero(&mut self) -> Result<(), &'static str> {
        let v = self.last.ok_or("no reading to use as reference")?.raw;
        self.rel = Some(v);
        Ok(())
    }

    pub fn clear_reference(&mut self) {
        self.rel = None;
    }

    /// Sets the `REL`/`dB` reference explicitly (`CALC:REL:REF`).
    pub fn set_reference(&mut self, value: f64) {
        self.rel = Some(value);
    }

    pub fn clear_statistics(&mut self) {
        self.stats.reset();
    }

    pub fn hold(&mut self) {
        self.hold = true;
    }

    pub fn resume(&mut self) {
        self.hold = false;
        self.single = false;
    }

    /// Arms a single measurement: the next reading is taken and the meter holds afterwards.
    pub fn single(&mut self) {
        self.hold = false;
        self.single = true;
    }

    /// Takes one measurement. Returns `None` while the meter is holding.
    pub fn measure(&mut self, front: &mut impl FrontEnd) -> Result<Option<Reading>, FrontEndError> {
        if self.hold {
            return Ok(None);
        }
        let Some(reading) = self.measure_once(front)? else {
            // a phased read (the sensor mux) is still settling: no reading this frame
            return Ok(None);
        };
        // an overload is not a measurement: its raw code would poison MIN/MAX/AVG
        if !reading.overload {
            self.stats.add(reading.raw);
        }
        self.last = Some(reading);
        if self.single {
            self.single = false;
            self.hold = true;
        }
        Ok(Some(reading))
    }

    /// Takes `SAMPle:COUNt` measurements. For non-immediate trigger sources the engine returns a single reading; the
    /// trigger line itself is UI/hardware work that is not connected yet.
    pub fn measure_block(&mut self, front: &mut impl FrontEnd) -> Result<Vec<Reading>, FrontEndError> {
        let n = if self.trigger_source == TriggerSource::Immediate { self.sample_count } else { 1 };
        let mut out = Vec::with_capacity(n as usize);
        for _ in 0..n {
            match self.measure(front)? {
                Some(r) => out.push(r),
                None => break,
            }
        }
        Ok(out)
    }

    fn measure_once(&mut self, front: &mut impl FrontEnd) -> Result<Option<Reading>, FrontEndError> {
        let shown = self.settings.function;
        // a sensor read through another function (an NTC's ohms, a diode's volts) autoranges as that function
        let function = self.hw_function();
        let auto = self.settings.range == Range::Auto || function != shown;
        let count = range::range_count(function.wire());
        let mut index = match self.settings.range {
            Range::Index(i) if function == shown => i,
            _ if auto && count > 0 => {
                // FREQ/PERIOD readings are Hz/seconds, not volts: their input range is the
                // signal's amplitude and cannot be picked from the value (doing so flip-flopped
                // 0 <-> top range and reconfigured the input relay on every other read). The
                // counter only sees the signal on the 100 mV range (595=0x00, the stock's own
                // freq-auto byte - the attenuated ranges drop it below the comparator's edge) -
                // hold that until the amplitude-based walk is wired up.
                if matches!(function, Function::Freq | Function::Period) {
                    0u8
                } else {
                    self.auto_index.min(count as u8 - 1)
                }
            }
            _ => 0,
        };

        let mut raw = match self.read_at(front, index)? {
            Some(r) => r,
            None => return Ok(None),
        };
        if auto && count > 1 {
            // Walk at most over every range: an overload moves one up, a readable value jumps to the smallest range
            // with 10 % headroom. The loop ends when the choice is stable, so noise cannot make it oscillate.
            // A read that is not ready yet (the new range still settling, a fresh counter window) ends the walk but
            // keeps the range: aborting here lost auto_index and the walk restarted from the old range every time.
            // It gives no reading either: the previous range's value is not this range's, and only a reading of
            // the range the walk stands on is shown (the next frame goes on from there).
            for _ in 0..count + 1 {
                let target = autorange_target(function, index, &raw, count);
                if target >= index {
                    self.down_since = None;
                }
                if target == index {
                    break;
                }
                if target < index && !self.may_step_down(function, index, &raw) {
                    break;
                }
                println!(
                    "opendm858: autorange {} -> {} (overload={} value={:e})",
                    index, target, raw.overload, raw.value
                );
                index = target;
                self.auto_index = index;
                match self.read_at(front, index) {
                    Ok(Some(r)) => raw = r,
                    Ok(None) => return Ok(None),
                    Err(_) => break,
                }
            }
            self.auto_index = index;
        }

        let mut range_out = Range::Index(index);
        if function != shown {
            // the sensor's own reading becomes the temperature; out of its curve it reads OL
            use opendm858_hal::dm858::sensor::SensorType;
            self.sensor_input = (!raw.overload).then_some(raw.value);
            let t = if raw.overload {
                None
            } else if self.settings.sensor_type == SensorType::Thermistor {
                self.settings.ntc.temp(raw.value)
            } else {
                self.settings.diode.temp(raw.value)
            };
            raw.value = t.unwrap_or(f64::NAN);
            raw.overload = t.is_none();
            range_out = Range::Index(0);
        }
        let (value, unit, calculation) = self.apply_calculation(raw.value);
        Ok(Some(Reading {
            raw: raw.value,
            value,
            function: shown,
            range: range_out,
            overload: raw.overload,
            unit,
            calculation,
            timestamp_ns: raw.timestamp_ns,
            duty_pct: raw.duty_pct,
            internal_temp_c: raw.internal_temp_c,
        }))
    }

    /// Whether the autorange may go down from `index` now. The AC functions wait until their readings have asked for
    /// a smaller range for [`AC_DOWN_HOLD_NS`]: a range switch kicks a transient through the input's coupling
    /// capacitor (strongest with DC on the input, e.g. 3.3 V DC in ACV), the next range reads it as a large AC value,
    /// and a quick step down started the next one - the relays clicked on for ever. Up-steps stay immediate. A front
    /// end without a clock (timestamp 0) steps at once.
    fn may_step_down(&mut self, function: Function, index: u8, raw: &RawReading) -> bool {
        let t = raw.timestamp_ns;
        if !matches!(function, Function::Acv | Function::Aci) || t == 0 {
            return true;
        }
        match self.down_since {
            Some((i, since)) if i == index => t.saturating_sub(since) >= AC_DOWN_HOLD_NS,
            _ => {
                self.down_since = Some((index, t));
                false
            }
        }
    }

    fn read_at(&mut self, front: &mut impl FrontEnd, range: u8) -> Result<Option<RawReading>, FrontEndError> {
        let config = Config {
            function: self.hw_function().wire(),
            range: range as i8,
            rate: self.settings.rate.wire(),
            sensor: self.settings.sensor_type,
            chop: self.settings.chop,
        };
        if self.configured != Some(config) {
            front.configure(config)?;
            self.configured = Some(config);
        }
        front.read()
    }

    fn apply_calculation(&self, raw: f64) -> (f64, Unit, Option<&'static str>) {
        let unit = self.settings.function.unit();
        match self.calculation {
            Calculation::None => (raw, unit, None),
            Calculation::Rel => {
                let reference = self.rel.unwrap_or(0.0);
                (raw - reference, unit, Some("REL"))
            }
            Calculation::Db => {
                let reference = self.rel.unwrap_or(1.0).abs();
                let v = if reference > 0.0 && raw != 0.0 { 20.0 * (raw.abs() / reference).log10() } else { f64::NAN };
                (v, Unit::None, Some("dB"))
            }
            Calculation::Dbm => {
                let v = if raw != 0.0 {
                    10.0 * (raw * raw / self.dbm_reference_ohm / 1e-3).log10()
                } else {
                    f64::NAN
                };
                (v, Unit::None, Some("dBm"))
            }
            Calculation::Min => (self.stats.min, unit, Some("MIN")),
            Calculation::Max => (self.stats.max, unit, Some("MAX")),
            Calculation::Average => (self.stats.average(), unit, Some("AVERAGE")),
            Calculation::Total => (self.stats.sum, unit, Some("TOTAL")),
            Calculation::Pf => (f64::NAN, Unit::None, Some("PF")),
        }
    }
}

/// How long an AC reading must ask for a smaller range before the autorange steps down (see `Meter::may_step_down`).
const AC_DOWN_HOLD_NS: u64 = 3_000_000_000;

fn valid_range(function: Function, range: Range) -> bool {
    match range {
        Range::Auto => true,
        Range::Index(i) => range::is_valid(function.wire(), i as i8),
    }
}

/// Picks the range index the value should be measured on: the smallest full scale that can hold the value with 10%
/// overrange margin (i.e. value <= fs * 1.1). An overloaded reading moves one range up; the top range stays.
fn autorange_target(function: Function, current: u8, raw: &RawReading, count: usize) -> u8 {
    let top = count.saturating_sub(1) as u8;
    // FREQ/PERIOD values are Hz/seconds against voltage full scales - the walk cannot judge
    // them; the input range is the signal's amplitude (held at the 10 V default for now).
    if matches!(function, Function::Freq | Function::Period) {
        return current;
    }
    if raw.overload {
        return (current + 1).min(top);
    }
    let abs = raw.value.abs();
    // A 20% hysteresis band around the current range: 98..102 uF stays on the 100 uF
    // range instead of flipping to 1 mF the moment the reading crosses full scale.
    let fs_cur = range::full_scale(function.wire(), current as i8);
    if fs_cur > 0.0 && abs >= fs_cur * 0.8 && abs <= fs_cur * 1.2 {
        return current;
    }
    for i in 0..count {
        let fs = range::full_scale(function.wire(), i as i8);
        if fs * 1.1 >= abs {
            return i as u8;
        }
    }
    top
}

#[cfg(test)]
mod tests {
    use super::*;
    use opendm858_hal::dm858::frontend::Sim;

    fn sim_dcv(value: f64) -> Sim {
        let mut s = Sim::new();
        s.set_input(value);
        s
    }

    #[test]
    fn reads_in_the_selected_unit() {
        let mut m = Meter::new();
        let mut fe = sim_dcv(1.5);
        let r = m.measure(&mut fe).unwrap().unwrap();
        assert_eq!(r.function, Function::Dcv);
        assert_eq!(r.range, Range::Index(2)); // 10 V range for 1.5 V
        assert!((r.value - 1.5).abs() < 1e-9);
        assert_eq!(r.unit, Unit::Volt);
    }

    /// A front end that tags every reading with the chip's cold-junction temperature.
    struct CjFront {
        sim: Sim,
    }

    impl FrontEnd for CjFront {
        fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
            self.sim.configure(config)
        }

        fn read(&mut self) -> Result<Option<RawReading>, FrontEndError> {
            Ok(self.sim.read()?.map(|mut r| {
                r.internal_temp_c = Some(31.5);
                r
            }))
        }

        fn config(&self) -> Config {
            self.sim.config()
        }

        fn read_ad_raw(&mut self) -> Result<opendm858_hal::dm858::frontend::AdRaw, FrontEndError> {
            self.sim.read_ad_raw()
        }
    }

    #[test]
    fn the_cold_junction_temperature_reaches_the_reading() {
        let mut m = Meter::new();
        let mut fe = CjFront { sim: sim_dcv(1.5) };
        let r = m.measure(&mut fe).unwrap().unwrap();
        assert_eq!(r.internal_temp_c, Some(31.5));
    }

    #[test]
    fn an_ntc_and_a_diode_read_as_temperature_through_ohms_and_volts() {
        use opendm858_hal::dm858::sensor::{NtcParams, SensorType};
        let mut m = Meter::new();
        m.set_function(Function::Sensor);
        m.set_sensor_type(SensorType::Thermistor);
        m.set_ntc(NtcParams { r25_ohm: 10_000, beta_k: 3950 });
        let mut fe = Recording { sim: sim_dcv(10_000.0), seen: Vec::new() };
        let r = m.measure(&mut fe).unwrap().unwrap();
        assert_eq!(r.function, Function::Sensor);
        assert!(!r.overload);
        assert!((r.value - 25.0).abs() < 0.01, "{}", r.value);
        assert_eq!(m.sensor_input(), Some(10_000.0));
        assert!(fe.seen.iter().all(|c| c.function == Function::Ohm2.wire()), "measured as 2-wire ohms");
        // the diode: 2 mV under its 25 °C point is a kelvin warmer
        m.set_sensor_type(SensorType::Diode);
        let mut fe = Recording { sim: sim_dcv(0.618), seen: Vec::new() };
        let r = m.measure(&mut fe).unwrap().unwrap();
        assert!((r.value - 26.0).abs() < 0.01, "{}", r.value);
        assert_eq!(fe.seen.last().unwrap().function, Function::Diode.wire());
    }

    #[test]
    fn autorange_steps_down_for_small_values() {
        let mut m = Meter::new();
        let mut fe = sim_dcv(0.05);
        let r = m.measure(&mut fe).unwrap().unwrap();
        assert_eq!(r.range, Range::Index(0)); // 100 mV
    }

    /// A front end that records the configurations it was given.
    struct Recording {
        sim: Sim,
        seen: Vec<Config>,
    }

    impl FrontEnd for Recording {
        fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
            self.seen.push(config);
            self.sim.configure(config)
        }

        fn read(&mut self) -> Result<Option<RawReading>, FrontEndError> {
            self.sim.read()
        }

        fn config(&self) -> Config {
            self.sim.config()
        }
    }

    #[test]
    fn a_rate_change_reaches_the_front_end() {
        use opendm858_hal::dm858::frontend::WireRate;
        let mut m = Meter::new();
        let mut fe = Recording { sim: sim_dcv(1.5), seen: Vec::new() };
        m.measure(&mut fe).unwrap();
        // 1.5 V overloads the 100 mV and 1 V ranges, so the autorange walks up: three configurations
        assert_eq!(fe.seen.len(), 3);
        m.set_rate(Rate::Fast);
        m.measure(&mut fe).unwrap();
        assert_eq!(fe.seen.last().unwrap().rate, WireRate::Fast);
        // the rate change reconfigures once; the next reading reuses that configuration
        m.measure(&mut fe).unwrap();
        assert_eq!(fe.seen.len(), 4);
    }

    #[test]
    fn autorange_steps_up_on_overload() {
        let mut m = Meter::new();
        let mut fe = sim_dcv(800.0);
        // First pass starts at the lowest range, sees an overload and moves up.
        let r = m.measure(&mut fe).unwrap().unwrap();
        assert_eq!(r.range, Range::Index(4)); // 1000 V
        assert!(!r.overload);
    }

    /// A simulated input whose readings carry the time the test sets (ms).
    struct Timed {
        sim: Sim,
        ms: u64,
    }

    impl FrontEnd for Timed {
        fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
            self.sim.configure(config)
        }

        fn read(&mut self) -> Result<Option<RawReading>, FrontEndError> {
            let ms = self.ms;
            Ok(self.sim.read()?.map(|r| RawReading { timestamp_ns: ms * 1_000_000, ..r }))
        }

        fn config(&self) -> Config {
            self.sim.config()
        }
    }

    #[test]
    fn ac_autorange_goes_up_at_once_and_down_only_after_three_seconds() {
        let mut m = Meter::new();
        m.set_function(Function::Acv);
        // a range switch with DC on the input: the transient reads 15 V, then the input is at 0 V AC
        let mut fe = Timed { sim: Sim::new(), ms: 1000 };
        fe.sim.set_input(15.0);
        let r = m.measure(&mut fe).unwrap().unwrap();
        assert_eq!(r.range, Range::Index(3), "up at once: 100 V");
        fe.sim.set_input(0.001);
        for ms in [1100, 2000, 3000, 3900] {
            fe.ms = ms;
            let r = m.measure(&mut fe).unwrap().unwrap();
            assert_eq!(r.range, Range::Index(3), "holds at {ms} ms");
        }
        // a reading that fits the range again restarts the wait
        fe.sim.set_input(50.0);
        fe.ms = 4000;
        m.measure(&mut fe).unwrap();
        fe.sim.set_input(0.001);
        fe.ms = 4100;
        assert_eq!(m.measure(&mut fe).unwrap().unwrap().range, Range::Index(3));
        fe.ms = 7000;
        assert_eq!(m.measure(&mut fe).unwrap().unwrap().range, Range::Index(3));
        fe.ms = 7100;
        assert_eq!(m.measure(&mut fe).unwrap().unwrap().range, Range::Index(0), "3 s low: down to 100 mV");
        // DCV keeps its quick walk down
        let mut m = Meter::new();
        fe.sim.set_input(15.0);
        m.measure(&mut fe).unwrap();
        fe.sim.set_input(0.001);
        fe.ms = 7200;
        assert_eq!(m.measure(&mut fe).unwrap().unwrap().range, Range::Index(0));
    }

    #[test]
    fn fixed_range_reports_overload() {
        let mut m = Meter::new();
        m.set_range(Range::Index(1)).unwrap(); // 1 V
        let mut fe = sim_dcv(2.0);
        let r = m.measure(&mut fe).unwrap().unwrap();
        assert!(r.overload);
        assert_eq!(r.range, Range::Index(1));
    }

    #[test]
    fn rel_and_statistics() {
        let mut m = Meter::new();
        let mut fe = sim_dcv(1.0);
        m.measure(&mut fe).unwrap();
        m.zero().unwrap();
        m.set_calculation(Calculation::Rel).unwrap();
        let r = m.measure(&mut fe).unwrap().unwrap();
        assert!(r.value.abs() < 1e-9);
        assert_eq!(r.calculation, Some("REL"));

        m.set_calculation(Calculation::Average).unwrap();
        let _ = m.measure(&mut fe).unwrap();
        let (count, _, _, avg) = m.statistics();
        assert_eq!(count, 3);
        // The statistics track the measured value, not the REL-corrected display.
        assert!((avg - 1.0).abs() < 1e-9);
    }

    #[test]
    fn dbm_formula() {
        let mut m = Meter::new();
        let mut fe = sim_dcv(1.0);
        m.measure(&mut fe).unwrap();
        m.set_calculation(Calculation::Dbm).unwrap();
        let r = m.measure(&mut fe).unwrap().unwrap();
        // 1 V into 50 Ω = 20 mW = 13.0103 dBm
        assert!((r.value - 13.010_3).abs() < 1e-3);
        assert_eq!(r.calculation, Some("dBm"));
    }

    #[test]
    fn hold_and_single() {
        let mut m = Meter::new();
        let mut fe = sim_dcv(1.0);
        m.hold();
        assert!(m.measure(&mut fe).unwrap().is_none());
        m.single();
        assert!(m.measure(&mut fe).unwrap().is_some());
        assert!(m.is_holding());
        assert!(m.measure(&mut fe).unwrap().is_none());
    }

    #[test]
    fn pf_is_refused() {
        let mut m = Meter::new();
        assert!(m.set_calculation(Calculation::Pf).is_err());
    }

    #[test]
    fn db_and_rel_have_distinct_units() {
        let mut m = Meter::new();
        let mut fe = sim_dcv(10.0);
        m.measure(&mut fe).unwrap();
        m.zero().unwrap();
        m.set_calculation(Calculation::Db).unwrap();
        let r = m.measure(&mut fe).unwrap().unwrap();
        assert!(r.value.abs() < 1e-9);
        assert_eq!(r.unit, Unit::None);
    }
}
