// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What a reading was taken in: the function, the sensor type, the range, the converter's period and how many
//! conversions a reading combines, the chopper, the user filter and the calibration. A reading carries a key into a
//! [`ConfigTable`] instead of a copy, so the record stays small and every reading can say exactly how it was measured.

use opendm858_hal::dm858::sensor::SensorType;

use super::math::Quantity;
use crate::settings::Function;

/// The user filter's kind: off, a moving average (a new average every reading), or a repeating one (one average per
/// `count` readings).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilterKind {
    #[default]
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
        Self { kind: FilterKind::Off, count: 10, window_pct: Some(1.0) }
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

    fn dcv(range: u8) -> MeasConfig {
        MeasConfig {
            function: Function::Dcv,
            sensor: None,
            range,
            auto: true,
            period_ns: 6_250_000,
            block: 16,
            chop: false,
            filter: FilterSpec::default(),
            quantity: Quantity::Measured,
            cal: CalId(7),
        }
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
