// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Functions, ranges and rates as the DM858 numbers them, with human and SCPI names.
//!
//! The numeric values are from the stock app (`ProtoData` and the range enums); see `docs/dm858.md`.

use opendm858_hal::dm858::frontend::{WireFunction, WireRate};

/// A measurement function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Function {
    Dcv,
    Acv,
    Dci,
    Aci,
    /// Two-wire resistance.
    Ohm2,
    /// Four-wire resistance.
    Ohm4,
    Cap,
    Cont,
    Diode,
    Period,
    Freq,
    Sensor,
    /// Power, volts and amps at once (docs/components/DCPower.md): the mean of their product, and their means.
    DcPower,
    /// Power of an AC load: real power, and the volts' and the amps' RMS.
    AcPower,
}

impl Function {
    pub const ALL: [Self; 14] = [
        Self::Dcv,
        Self::Acv,
        Self::Dci,
        Self::Aci,
        Self::Ohm2,
        Self::Ohm4,
        Self::Cap,
        Self::Cont,
        Self::Diode,
        Self::Period,
        Self::Freq,
        Self::Sensor,
        Self::DcPower,
        Self::AcPower,
    ];

    /// The functions whose current goes through the current jack: DC and AC current, and power.
    pub const fn is_current(self) -> bool {
        matches!(self, Self::Dci | Self::Aci) || self.is_power()
    }

    /// The power functions: their range is the amps', autorange judges the amps.
    pub const fn is_power(self) -> bool {
        matches!(self, Self::DcPower | Self::AcPower)
    }

    /// The stock protocol's function number.
    pub const fn wire(self) -> WireFunction {
        match self {
            Self::Dcv => WireFunction::Dcv,
            Self::Acv => WireFunction::Acv,
            Self::Dci => WireFunction::Dci,
            Self::Aci => WireFunction::Aci,
            Self::Ohm2 => WireFunction::Ohm2,
            Self::Ohm4 => WireFunction::Ohm4,
            Self::Cap => WireFunction::Cap,
            Self::Cont => WireFunction::Cont,
            Self::Diode => WireFunction::Diode,
            Self::Period => WireFunction::Period,
            Self::Freq => WireFunction::Freq,
            Self::Sensor => WireFunction::Sensor,
            Self::DcPower => WireFunction::DcPower,
            Self::AcPower => WireFunction::AcPower,
        }
    }

    pub const fn from_wire(w: WireFunction) -> Self {
        match w {
            WireFunction::Dcv => Self::Dcv,
            WireFunction::Acv => Self::Acv,
            WireFunction::Dci => Self::Dci,
            WireFunction::Aci => Self::Aci,
            WireFunction::Ohm2 => Self::Ohm2,
            WireFunction::Ohm4 => Self::Ohm4,
            WireFunction::Cap => Self::Cap,
            WireFunction::Cont => Self::Cont,
            WireFunction::Diode => Self::Diode,
            WireFunction::Period => Self::Period,
            WireFunction::Freq => Self::Freq,
            WireFunction::Sensor => Self::Sensor,
            WireFunction::DcPower => Self::DcPower,
            WireFunction::AcPower => Self::AcPower,
        }
    }

    /// Front-panel key that selects the function directly (the `2ND`/`SHIFT` variants are handled by the UI).
    pub const fn panel_key(self) -> u8 {
        use opendm858_hal::dm858::panel::key;
        match self {
            Self::Dcv => key::DCV,
            Self::Acv => key::ACV,
            Self::Dci => key::DCI,
            Self::Aci => key::ACI,
            Self::Ohm2 => key::TWO_WIRE,
            Self::Cap => key::CAP,
            Self::Freq => key::FREQ,
            Self::Cont => key::CONT,
            // Four-wire, diode, period and sensor are shifted keys; the caller has to send SHIFT first. The stock has
            // no power: no key of its own either.
            Self::Ohm4 | Self::Diode | Self::Period | Self::Sensor | Self::DcPower | Self::AcPower => key::SECOND,
        }
    }

    /// Unit of the reading (the Sensor function's in Celsius: [`Settings::unit`] has the unit it reads in).
    pub const fn unit(self) -> crate::reading::Unit {
        use crate::reading::Unit;
        match self {
            Self::Dcv | Self::Acv | Self::Diode => Unit::Volt,
            Self::Dci | Self::Aci => Unit::Amp,
            Self::Ohm2 | Self::Ohm4 | Self::Cont => Unit::Ohm,
            Self::Cap => Unit::Farad,
            Self::Period => Unit::Second,
            Self::Freq => Unit::Hertz,
            Self::Sensor => Unit::DegreeCelsius,
            Self::DcPower | Self::AcPower => Unit::Watt,
        }
    }

    /// Short name as the stock app shows it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Dcv => "DCV",
            Self::Acv => "ACV",
            Self::Dci => "DCI",
            Self::Aci => "ACI",
            Self::Ohm2 => "2WR",
            Self::Ohm4 => "4WR",
            Self::Cap => "CAP",
            Self::Cont => "CONT",
            Self::Diode => "DIODE",
            Self::Period => "PERIOD",
            Self::Freq => "FREQ",
            Self::Sensor => "SENSOR",
            Self::DcPower => "DCW",
            Self::AcPower => "ACW",
        }
    }

    /// True for the functions whose ranges were recovered from the app, and power's (the current ranges).
    pub const fn has_ranges(self) -> bool {
        matches!(
            self,
            Self::Dcv | Self::Acv | Self::Dci | Self::Aci | Self::Ohm2 | Self::Ohm4 | Self::DcPower | Self::AcPower
        )
    }
}

/// A range selection: autorange or a fixed range index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Auto,
    Index(u8),
}

impl Range {
    /// The stock protocol's range number (`-1` = autorange).
    pub const fn wire(self) -> i8 {
        match self {
            Self::Auto => -1,
            Self::Index(i) => i as i8,
        }
    }

    pub const fn from_wire(v: i8) -> Self {
        if v < 0 {
            Self::Auto
        } else {
            Self::Index(v as u8)
        }
    }
}

/// The DC volt input impedance of the 100 mV and 1 V ranges: the divider's (about 10 MOhm there; 11.2 MOhm from the
/// 10 V range up, which always have it) or more than 10 GOhm with the divider off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputZ {
    #[default]
    Divider,
    High,
}

impl InputZ {
    pub const ALL: [InputZ; 2] = [Self::Divider, Self::High];

    /// The impedance as the settings name it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Divider => "10 M\u{3a9}",
            Self::High => ">10 G\u{3a9}",
        }
    }

    /// The word the settings file keeps.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Divider => "10M",
            Self::High => "10G",
        }
    }

    /// The front end's DC volt input.
    pub const fn dcv_input(self) -> opendm858_hal::dm858::frontend::DcvInput {
        match self {
            Self::Divider => opendm858_hal::dm858::frontend::DcvInput::Divider,
            Self::High => opendm858_hal::dm858::frontend::DcvInput::High,
        }
    }
}

/// Sample rate (`S`, `M`, `F` in the app). The exact readings per second are not recovered from the app and are not
/// invented here; the UI shows the letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rate {
    Slow,
    Medium,
    Fast,
}

impl Rate {
    pub const fn wire(self) -> WireRate {
        match self {
            Self::Slow => WireRate::Slow,
            Self::Medium => WireRate::Medium,
            Self::Fast => WireRate::Fast,
        }
    }

    pub const fn name(self) -> char {
        match self {
            Self::Slow => 'S',
            Self::Medium => 'M',
            Self::Fast => 'F',
        }
    }

    /// The rate as the UI words it: `Slow`, `Medium`, `Fast`.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Slow => "Slow",
            Self::Medium => "Medium",
            Self::Fast => "Fast",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "S" | "SLOW" => Some(Self::Slow),
            "M" | "MED" | "MEDIUM" => Some(Self::Medium),
            "F" | "FAST" => Some(Self::Fast),
            _ => None,
        }
    }

    /// The stock firmware's integration time for this rate, in power-line cycles (its `[SENSe:]<function>:NPLC`).
    pub fn nplc(self) -> f64 {
        match self {
            Self::Fast => 0.4,
            Self::Medium => 5.0,
            Self::Slow => 20.0,
        }
    }

    /// The rate for an NPLC value: 0.4, 5 and 20 are Fast, Medium and Slow, as on the stock; a value between rounds
    /// up to the next, so the integration is never shorter than asked.
    pub fn from_nplc(plc: f64) -> Self {
        if plc <= 0.4 {
            Self::Fast
        } else if plc <= 5.0 {
            Self::Medium
        } else {
            Self::Slow
        }
    }

    /// The reading resolution the manual ties to this rate and function, in half digits doubled (5½ =
    /// 11). The rate decides for DCV/ACV/DCI/ACI/2WR/4WR (Slow = 5½, Medium and Fast = 4½); the other
    /// functions keep a fixed resolution — Sensor 5½, Continuity/Diode 4½, Freq/Period 5½ (DM858 Series
    /// User Manual 5.2) — and Cap 4½, a place more than the manual's 3½ (docs/resolution.md).
    pub fn resolution_halves(self, function: Function) -> u8 {
        match function {
            Function::Sensor | Function::Freq | Function::Period => 11,
            Function::Cont | Function::Diode => 9,
            Function::Cap => 9,
            _ => match self {
                Self::Slow => 11,
                Self::Medium | Self::Fast => 9,
            },
        }
    }

    /// The digits the read-out shows at this rate, counted as [`Rate::resolution_halves`] counts them: the rating's,
    /// but a current's 5½ at every rate, whose last one moves at Medium and Fast (docs/resolution.md).
    pub fn shown_halves(self, function: Function) -> u8 {
        match function {
            Function::Dci | Function::Aci => Self::Slow.resolution_halves(function),
            _ => self.resolution_halves(function),
        }
    }

    /// The rate a function runs at where the manual fixes it (5.2 remarks): Continuity/Diode at
    /// Fast (4½), Sensor/Freq/Period and Capacitance at Slow. `None` where the rate is selectable
    /// (DCV/DCI/ACV/ACI/2WR/4WR). Switching the rate elsewhere writes nothing to the chip.
    pub fn fixed_for(function: Function) -> Option<Self> {
        match function {
            Function::Cont | Function::Diode => Some(Self::Fast),
            Function::Sensor | Function::Freq | Function::Period | Function::Cap => Some(Self::Slow),
            _ => None,
        }
    }
}

/// Everything the front end needs to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub function: Function,
    /// The unit the Sensor function's temperatures are read in.
    pub temp_unit: TempUnit,
    pub range: Range,
    pub rate: Rate,
    /// Display digits, 4..=7; the DM858 is a 6.5-digit meter.
    pub digits: u8,
    /// Automatic zero correction.
    pub auto_zero: bool,
    /// The sensor type of the Sensor function (the manual: TC B..T, RTD, thermistor, user).
    pub sensor_type: opendm858_hal::dm858::sensor::SensorType,
    /// AD1 input chopper (R22 bits 4:3). On by default; disabling can reduce offset steps but
    /// increases drift/noise. Exposed for DCV/DCI/ohm troubleshooting.
    pub chop: bool,
    /// The DC volt input impedance of the 100 mV and 1 V ranges.
    pub input_z: InputZ,
    /// DC power: the volts at the load, through Sense HI.
    pub power_sense: bool,
}

impl Settings {
    /// The unit readings are in: the function's, a temperature's in the unit chosen.
    pub fn unit(&self) -> crate::reading::Unit {
        match (self.function, self.sensor_type) {
            (Function::Sensor, opendm858_hal::dm858::sensor::SensorType::User) => crate::reading::Unit::None,
            (Function::Sensor, _) => self.temp_unit.unit(),
            _ => self.function.unit(),
        }
    }
}

/// The unit temperatures are read, shown and answered in (the Sensor function's; SCPI's `UNIT:TEMPerature`). The
/// sensors read in degrees Celsius; the core turns that into this unit, so everything after it - the read-out, the
/// trend, the statistics, the limits, the logs, SCPI - is in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TempUnit {
    #[default]
    C,
    F,
    K,
}

impl TempUnit {
    pub const ALL: [TempUnit; 3] = [Self::C, Self::F, Self::K];

    /// Its SCPI letter (`UNIT:TEMP?`, a saved setting).
    pub const fn letter(self) -> &'static str {
        match self {
            Self::C => "C",
            Self::F => "F",
            Self::K => "K",
        }
    }

    pub const fn unit(self) -> crate::reading::Unit {
        use crate::reading::Unit;
        match self {
            Self::C => Unit::DegreeCelsius,
            Self::F => Unit::DegreeFahrenheit,
            Self::K => Unit::Kelvin,
        }
    }

    /// A temperature in degrees Celsius, in this unit.
    pub fn from_celsius(self, c: f64) -> f64 {
        match self {
            Self::C => c,
            Self::F => c * 9.0 / 5.0 + 32.0,
            Self::K => c + 273.15,
        }
    }

    /// A temperature in this unit, in degrees Celsius.
    pub fn to_celsius(self, v: f64) -> f64 {
        match self {
            Self::C => v,
            Self::F => (v - 32.0) * 5.0 / 9.0,
            Self::K => v - 273.15,
        }
    }

    /// A temperature in unit `from`, in this unit.
    pub fn from(self, from: TempUnit, v: f64) -> f64 {
        self.from_celsius(from.to_celsius(v))
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            function: Function::Dcv,
            temp_unit: TempUnit::C,
            range: Range::Auto,
            rate: Rate::Medium,
            digits: 6,
            auto_zero: true,
            sensor_type: opendm858_hal::dm858::sensor::SensorType::TcK,
            chop: true,
            input_z: InputZ::Divider,
            power_sense: false,
        }
    }
}

impl Settings {
    /// Clamp `digits` to the meter's supported range.
    pub fn set_digits(&mut self, digits: u8) {
        self.digits = digits.clamp(4, 7);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_numbers_match_the_stock_app() {
        assert_eq!(Function::Dcv.wire() as u8, 0);
        assert_eq!(Function::Acv.wire() as u8, 1);
        assert_eq!(Function::Dci.wire() as u8, 2);
        assert_eq!(Function::Aci.wire() as u8, 3);
        assert_eq!(Function::Ohm2.wire() as u8, 4);
        assert_eq!(Function::Ohm4.wire() as u8, 5);
        assert_eq!(Function::Cap.wire() as u8, 6);
        assert_eq!(Function::Cont.wire() as u8, 7);
        assert_eq!(Function::Diode.wire() as u8, 8);
        assert_eq!(Function::Period.wire() as u8, 9);
        assert_eq!(Function::Freq.wire() as u8, 10);
        assert_eq!(Function::Sensor.wire() as u8, 11);
        for f in Function::ALL {
            assert_eq!(Function::from_wire(f.wire()), f);
        }
    }

    #[test]
    fn range_wire_round_trip() {
        assert_eq!(Range::Auto.wire(), -1);
        assert_eq!(Range::Index(4).wire(), 4);
        assert_eq!(Range::from_wire(-1), Range::Auto);
        assert_eq!(Range::from_wire(3), Range::Index(3));
    }

    #[test]
    fn digits_are_clamped() {
        let mut s = Settings::default();
        s.set_digits(2);
        assert_eq!(s.digits, 4);
        s.set_digits(9);
        assert_eq!(s.digits, 7);
    }

    #[test]
    fn the_rate_decides_the_resolution_where_the_manual_says_so() {
        // Slow 5½ / Medium and Fast 4½ for the V/A/Ω functions (manual 5.2)
        assert_eq!(Rate::Slow.resolution_halves(Function::Dcv), 11);
        assert_eq!(Rate::Medium.resolution_halves(Function::Dcv), 9);
        assert_eq!(Rate::Fast.resolution_halves(Function::Aci), 9);
        assert_eq!(Rate::Fast.resolution_halves(Function::Ohm2), 9);
        // and the fixed ones: Sensor/Freq/Period 5½, Cont/Diode 4½, Cap 3½
        assert_eq!(Rate::Fast.resolution_halves(Function::Sensor), 11);
        assert_eq!(Rate::Slow.resolution_halves(Function::Freq), 11);
        // the fixed-rate functions keep their rate: Cont/Diode run Fast, the rest Slow
        assert_eq!(Rate::fixed_for(Function::Dcv), None);
        assert_eq!(Rate::fixed_for(Function::Aci), None);
        assert_eq!(Rate::fixed_for(Function::Cont), Some(Rate::Fast));
        assert_eq!(Rate::fixed_for(Function::Diode), Some(Rate::Fast));
        assert_eq!(Rate::fixed_for(Function::Sensor), Some(Rate::Slow));
        assert_eq!(Rate::fixed_for(Function::Cap), Some(Rate::Slow));
        assert_eq!(Rate::Fast.resolution_halves(Function::Diode), 9);
        assert_eq!(Rate::Fast.resolution_halves(Function::Cap), 9);
    }

    #[test]
    fn a_current_shows_the_digits_of_slow_at_every_rate() {
        for rate in [Rate::Fast, Rate::Medium, Rate::Slow] {
            for f in Function::ALL {
                let current = matches!(f, Function::Dci | Function::Aci);
                let want = if current { 11 } else { rate.resolution_halves(f) };
                assert_eq!(rate.shown_halves(f), want, "{f:?} at {rate:?}");
            }
        }
    }
}
