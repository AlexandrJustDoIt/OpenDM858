// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The calculations, as views of the readings. A decibel calculation defines a quantity of its own: the readings are
//! stored in dB, and switching it on or off starts a new segment. REL is a lens: the readings stay what was measured
//! and the reference is subtracted where they are shown, so REL on, off or zeroed keeps the history and its
//! statistics, exactly shifted. MIN, MAX, AVERAGE and TOTAL show the statistics since the last clear.

use super::reading::Reading;
use super::stats::Stats;

/// The reference resistance of dBm. A bench DMM usually offers it as a setting; the DM858 app only shows `DBM`, so
/// 50 ohm is a documented starting assumption until the meter's menu is checked.
pub const DBM_REFERENCE_OHM: f64 = 50.0;

/// The calculations the stock app offers (`CalculationFunction` in `ProtoData`; `CALCulate:FUNCtion`).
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

/// What the readings are: the measured value, or a decibel value of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Quantity {
    Measured,
    /// 20 log10(|v| / reference), the reference the REL/dB one (1 V without).
    Db { reference: f64 },
    /// 10 log10(v^2 / ohm / 1 mW).
    Dbm { ohm: f64 },
}

impl Quantity {
    /// The quantity a calculation stores.
    pub fn of(calc: Calculation, reference: Option<f64>, dbm_ohm: f64) -> Self {
        match calc {
            Calculation::Db => Quantity::Db { reference: reference.map_or(1.0, f64::abs) },
            Calculation::Dbm => Quantity::Dbm { ohm: dbm_ohm },
            _ => Quantity::Measured,
        }
    }

    /// The quantity's value of a measured value; not a number where it has none (0 V in dB).
    pub fn value(self, measured: f64) -> f64 {
        match self {
            Quantity::Measured => measured,
            Quantity::Db { reference } if reference > 0.0 && measured != 0.0 => {
                20.0 * (measured.abs() / reference).log10()
            }
            Quantity::Dbm { ohm } if ohm > 0.0 && measured != 0.0 => 10.0 * (measured * measured / ohm / 1e-3).log10(),
            _ => f64::NAN,
        }
    }
}

/// What the read-out shows for a reading's value `v` (of its quantity): REL's reference subtracted, or a statistic
/// since the last clear (not a number before the first reading).
pub fn shown(calc: Calculation, reference: Option<f64>, v: f64, stats: &Stats) -> f64 {
    let some = |x: f64| if stats.n() > 0 { x } else { f64::NAN };
    match calc {
        Calculation::None | Calculation::Db | Calculation::Dbm => v,
        Calculation::Rel => v - reference.unwrap_or(0.0),
        Calculation::Min => some(stats.min()),
        Calculation::Max => some(stats.max()),
        Calculation::Average => some(stats.mean()),
        Calculation::Total => stats.total(),
        Calculation::Pf => f64::NAN,
    }
}

/// A REL or dB reference from a reading: refused without a reading, for an overload, a saturated or signal-less one,
/// and for one without a number - an infinite reference would make every shown value wrong.
pub fn zero(r: Option<&Reading>) -> Result<f64, &'static str> {
    let r = r.ok_or("no reading to use as reference")?;
    if !r.is_measurement() || !r.value.is_finite() {
        return Err("the reading is not a value: no reference taken");
    }
    Ok(r.value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::ConfigKey;
    use crate::core::reading::Status;

    fn reading(value: f64, status: Status) -> Reading {
        Reading { seq: 0, t_ns: 0, aperture_ns: 0, n: 1, cfg: ConfigKey(0), value, status, aux: None }
    }

    #[test]
    fn decibels_follow_their_formulas() {
        let db = Quantity::of(Calculation::Db, Some(-0.5), 50.0);
        assert_eq!(db, Quantity::Db { reference: 0.5 });
        assert!((db.value(5.0) - 20.0).abs() < 1e-12);
        assert!(db.value(0.0).is_nan());
        // 1 V into 50 ohm is 20 mW: 13.0103 dBm
        let dbm = Quantity::of(Calculation::Dbm, None, 50.0);
        assert!((dbm.value(1.0) - 13.010_299_956_639_812).abs() < 1e-9);
        let rel = Quantity::of(Calculation::Rel, Some(2.0), 50.0);
        assert_eq!(rel, Quantity::Measured, "REL is a lens, not a quantity");
    }

    #[test]
    fn rel_is_an_exact_shift_and_the_statistics_show_themselves() {
        let mut s = Stats::default();
        for (i, v) in [1.0, 2.0, 4.0].into_iter().enumerate() {
            s.add(&Reading { seq: i as u64, ..reading(v, Status::NONE) });
        }
        assert_eq!(shown(Calculation::Rel, Some(1.5), 2.0, &s), 0.5);
        assert_eq!(shown(Calculation::None, Some(1.5), 2.0, &s), 2.0, "the reference waits while REL is off");
        assert_eq!(shown(Calculation::Min, None, 9.0, &s), 1.0);
        assert_eq!(shown(Calculation::Max, None, 9.0, &s), 4.0);
        assert!((shown(Calculation::Average, None, 9.0, &s) - 7.0 / 3.0).abs() < 1e-12);
        assert_eq!(shown(Calculation::Total, None, 9.0, &s), 7.0);
        assert!(shown(Calculation::Average, None, 9.0, &Stats::default()).is_nan(), "no reading, no average");
        assert_eq!(Calculation::parse("average"), Some(Calculation::Average));
    }

    #[test]
    fn zero_refuses_what_is_not_a_value() {
        assert_eq!(zero(Some(&reading(1.25, Status::NONE))), Ok(1.25));
        assert!(zero(None).is_err());
        assert!(zero(Some(&reading(f64::INFINITY, Status::OVERLOAD | Status::SATURATED))).is_err());
        assert!(zero(Some(&reading(0.0, Status::NO_SIGNAL))).is_err());
        assert!(zero(Some(&reading(f64::NAN, Status::NONE))).is_err());
    }
}
