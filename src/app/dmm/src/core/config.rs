// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What a reading was taken in: the function, the sensor type, the range, the converter's period and how many
//! conversions a reading combines, the chopper, the user filter and the calibration. A reading carries a key into a
//! [`ConfigTable`] instead of a copy, so the record stays small and every reading can say exactly how it was measured.

use opendm858_hal::dm858::sensor::SensorType;

use super::math::Quantity;
use crate::reading::Unit;
use crate::settings::{Function, Rate, TempUnit};

/// The user filter's kind: the meter's choice by function and rate ([`FilterSpec::effective`]), off, a moving average
/// (a new average every reading), or a repeating one (one average per `count` readings).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilterKind {
    #[default]
    Auto,
    Off,
    Moving,
    Repeating,
}

/// The user filter (Keithley's model): `count` readings averaged; a reading further than `window_pct` percent of the
/// range's full scale from the average starts it over (`None`: never).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterSpec {
    pub kind: FilterKind,
    pub count: u8,
    pub window_pct: Option<f32>,
}

impl Default for FilterSpec {
    fn default() -> Self {
        Self { kind: FilterKind::Auto, count: 10, window_pct: Some(1.0) }
    }
}

impl FilterSpec {
    /// The filter a reading on a range of `full_scale` goes through. `Auto` averages where the stock does, at Slow: DCI
    /// over 8 readings and the ohms over 16 (3.2 s and 6.4 s - the stock's DCI and ohm readings at Slow are moving
    /// averages over some 3 s and 4 to 12 s), moving, and a reading more than ten counts of the 5.5 digits shown off
    /// the average starts it over, so a step shows at once; elsewhere none. Ten counts are 0.01 % of the decade the
    /// range reads in: of 1 kOhm on 1 kOhm, of 10 A on 3 A (which reads to 100 uA).
    pub fn effective(self, function: Function, rate: Rate, full_scale: f64) -> FilterSpec {
        if self.kind != FilterKind::Auto {
            return self;
        }
        let count = match (rate, function) {
            (Rate::Slow, Function::Dci) => 8,
            (Rate::Slow, Function::Ohm2 | Function::Ohm4) => 16,
            _ => return FilterSpec { kind: FilterKind::Off, ..self },
        };
        let decade = 10f64.powf((full_scale.log10() - 1e-9).ceil());
        FilterSpec { kind: FilterKind::Moving, count, window_pct: Some((0.01 * decade / full_scale) as f32) }
    }
}

/// The calibration a reading was decoded with: a checksum of its points; 0 for none (a nominal scale).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CalId(pub u32);

/// Everything that decides what a reading means.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeasConfig {
    pub function: Function,
    /// The Sensor function's sensor type; `None` for the others.
    pub sensor: Option<SensorType>,
    /// The unit the Sensor function's temperatures are in (the others: Celsius, unused).
    pub temp_unit: TempUnit,
    pub range: u8,
    /// The range was picked by autorange.
    pub auto: bool,
    /// The converter's period, and the conversions a reading combines.
    pub period_ns: u64,
    pub block: u16,
    /// The ADC's chopper (offset cancellation) was on.
    pub chop: bool,
    pub filter: FilterSpec,
    /// What the value is: the measured quantity, or dB or dBm of it.
    pub quantity: Quantity,
    pub cal: CalId,
    /// A user's sensor's curve (`core::curve::UserCurve::id`); 0 for none. And its unit (none for the others).
    pub curve: u32,
    pub user_unit: super::curve::UnitText,
}

impl MeasConfig {
    /// Whether values taken in the two are of one quantity in one unit: limits set for the one fit the other.
    pub fn same_quantity(&self, o: &MeasConfig) -> bool {
        let of = |c: &MeasConfig| (c.function, c.quantity, c.sensor, c.user_unit);
        of(self) == of(o) && self.unit() == o.unit()
    }

    /// A user's sensor's unit, while its readings are a user's sensor's.
    pub fn user_unit(&self) -> Option<&str> {
        (self.function == Function::Sensor && self.sensor == Some(SensorType::User)).then(|| self.user_unit.as_str())
    }

    /// The unit its readings are in: the function's, a temperature's in the unit it was read in; none of the meter's
    /// for a user's sensor, whose unit is its own ([`Self::user_unit`]).
    pub fn unit(&self) -> Unit {
        match (self.function, self.sensor) {
            (Function::Sensor, Some(SensorType::User)) => Unit::None,
            (Function::Sensor, _) => self.temp_unit.unit(),
            _ => self.function.unit(),
        }
    }
}

/// A configuration's place in its [`ConfigTable`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConfigKey(pub u16);

/// The configurations readings were taken in, each kept once.
#[derive(Clone, Debug, Default)]
pub struct ConfigTable {
    entries: Vec<MeasConfig>,
}

impl ConfigTable {
    /// The key of `c`, added if it is new. A session sees a few dozen configurations, so a scan is enough.
    pub fn key(&mut self, c: MeasConfig) -> ConfigKey {
        if let Some(i) = self.entries.iter().position(|e| *e == c) {
            return ConfigKey(i as u16);
        }
        self.entries.push(c);
        ConfigKey((self.entries.len() - 1) as u16)
    }

    pub fn get(&self, k: ConfigKey) -> Option<&MeasConfig> {
        self.entries.get(k.0 as usize)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_averages_dci_and_the_ohms_at_slow_only() {
        let auto = FilterSpec::default();
        assert_eq!(auto.kind, FilterKind::Auto);
        let dci = auto.effective(Function::Dci, Rate::Slow, 0.01);
        assert_eq!((dci.kind, dci.count), (FilterKind::Moving, 8));
        for f in [Function::Ohm2, Function::Ohm4] {
            let o = auto.effective(f, Rate::Slow, 1e3);
            assert_eq!((o.kind, o.count), (FilterKind::Moving, 16), "{f:?}");
        }
        for (f, r) in [
            (Function::Dci, Rate::Medium),
            (Function::Ohm4, Rate::Fast),
            (Function::Dcv, Rate::Slow),
            (Function::Aci, Rate::Slow),
        ] {
            assert_eq!(auto.effective(f, r, 1.0).kind, FilterKind::Off, "{f:?} {r:?}");
        }
        // the window is ten counts of the 5.5 digits shown, on every range: 0.01 % of the decade it reads in
        for (f, fs, window) in [
            (Function::Ohm4, 1e3, 0.1),
            (Function::Dci, 0.01, 1e-6),
            (Function::Dci, 3.0, 1e-3),
            (Function::Ohm2, 50e6, 1e4),
        ] {
            let pct = auto.effective(f, Rate::Slow, fs).window_pct.unwrap() as f64;
            assert!((pct / 100.0 * fs / window - 1.0).abs() < 1e-6, "{f:?} {fs}: {pct} %");
        }
        let chosen = FilterSpec { kind: FilterKind::Moving, count: 50, window_pct: Some(1.0) };
        assert_eq!(chosen.effective(Function::Dci, Rate::Slow, 3.0), chosen, "a chosen filter is kept");
        let none = FilterSpec { kind: FilterKind::Off, ..chosen };
        assert_eq!(none.effective(Function::Ohm2, Rate::Slow, 1e3).kind, FilterKind::Off, "and none is none");
    }

    fn dcv(range: u8) -> MeasConfig {
        MeasConfig {
            function: Function::Dcv,
            sensor: None,
            temp_unit: TempUnit::C,
            range,
            auto: true,
            period_ns: 6_250_000,
            block: 16,
            chop: false,
            filter: FilterSpec::default(),
            quantity: Quantity::Measured,
            cal: CalId(7),
            curve: 0,
            user_unit: Default::default(),
        }
    }

    /// The temperature unit is a temperature's alone: a user's sensor goes by its own unit, volts by none of them.
    #[test]
    fn the_temperature_unit_makes_another_quantity_of_a_temperature_only() {
        let sensor = |kind, unit: &str, temp_unit| MeasConfig {
            function: Function::Sensor,
            sensor: Some(kind),
            temp_unit,
            user_unit: crate::core::curve::UnitText::new(unit),
            ..dcv(0)
        };
        let (rtd, user) = (SensorType::Rtd, SensorType::User);
        assert!(dcv(1).same_quantity(&MeasConfig { temp_unit: TempUnit::F, ..dcv(2) }));
        assert!(!sensor(rtd, "", TempUnit::C).same_quantity(&sensor(rtd, "", TempUnit::F)));
        assert!(sensor(user, "bar", TempUnit::C).same_quantity(&sensor(user, "bar", TempUnit::F)));
        assert!(!sensor(user, "bar", TempUnit::C).same_quantity(&sensor(user, "psi", TempUnit::C)));
    }

    #[test]
    fn a_configuration_is_kept_once() {
        let mut t = ConfigTable::default();
        let a = t.key(dcv(1));
        let b = t.key(dcv(2));
        assert_ne!(a, b);
        assert_eq!(t.key(dcv(1)), a);
        assert_eq!(t.len(), 2);
        assert_eq!(t.get(b).unwrap().range, 2);
        assert!(t.get(ConfigKey(9)).is_none());
    }
}
