// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The calculations, as views of the readings, as the DM858 defines them (User Guide 5.6; Programming Guide
//! CALCulate:SCALe and CALCulate:AVERage). A decibel calculation defines a quantity of its own: the readings are stored
//! in dB or dBm, and switching it on or off, a new dB reference or a new reference resistance starts a new segment.
//! MIN, MAX and AVERAGE show the statistics since the last clear. REL is not one of them: it is a switch of its own,
//! as the DM858's Relative, that stays on beside them - a lens: the readings stay what was measured and the reference
//! is subtracted where they are shown, the statistics' too, so REL on or off keeps the history and its statistics. It
//! does not combine with dB and dBm (it is in volts; they have their own reference).

use super::reading::Reading;
use super::stats::Stats;

/// dBm's reference resistance as the DM858 starts, and the resistances it takes (CALCulate:SCALe:DBM:REFerence).
pub const DBM_REFERENCE_OHM: f64 = 600.0;
pub const DBM_OHM_MIN: f64 = 2.0;
pub const DBM_OHM_MAX: f64 = 8000.0;
/// dB's reference, a power in dBm, as the DM858 starts, and the references it takes (CALCulate:SCALe:DB:REFerence).
pub const DB_REFERENCE_DBM: f64 = 0.0;
pub const DB_REF_MIN: f64 = -120.0;
pub const DB_REF_MAX: f64 = 120.0;

/// The read-out's calculations: those the stock app offers (`CalculationFunction` in `ProtoData`; `CALCulate:FUNCtion`)
/// less REL, a switch of its own beside them as on the DM858, and less TOTAL, which the DM858 does not have (the
/// DM3058's word for all the statistics at once).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calculation {
    None,
    Db,
    Dbm,
    Min,
    Max,
    Average,
    /// Pass/fail: the stock's limit operation. Here it is the limit test (the section's Limits tab, and Settings >
    /// Measurement) beside any calculation, not a read-out of its own.
    Pf,
}

impl Calculation {
    pub const ALL: [Self; 7] = [Self::None, Self::Db, Self::Dbm, Self::Min, Self::Max, Self::Average, Self::Pf];

    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::Db => "DB",
            Self::Dbm => "DBM",
            Self::Min => "MIN",
            Self::Max => "MAX",
            Self::Average => "AVERAGE",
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
    /// The DM858's dB: the reading as a power in dBm, less the dB reference in dBm, both at the reference resistance.
    Db {
        ohm: f64,
        reference: f64,
    },
    /// 10 log10(v^2 / ohm / 1 mW).
    Dbm {
        ohm: f64,
    },
}

/// A voltage as a power in dBm at `ohm`; not a number where it has none (0 V).
fn dbm(v: f64, ohm: f64) -> f64 {
    if ohm > 0.0 && v != 0.0 {
        10.0 * (v * v / ohm / 1e-3).log10()
    } else {
        f64::NAN
    }
}

impl Quantity {
    /// The quantity a calculation stores, at dB's reference (dBm) and the reference resistance.
    pub fn of(calc: Calculation, db_reference: f64, dbm_ohm: f64) -> Self {
        match calc {
            Calculation::Db => Quantity::Db { ohm: dbm_ohm, reference: db_reference },
            Calculation::Dbm => Quantity::Dbm { ohm: dbm_ohm },
            _ => Quantity::Measured,
        }
    }

    /// The quantity's value of a measured value; not a number where it has none (0 V in dB).
    pub fn value(self, measured: f64) -> f64 {
        match self {
            Quantity::Measured => measured,
            Quantity::Db { ohm, reference } => dbm(measured, ohm) - reference,
            Quantity::Dbm { ohm } => dbm(measured, ohm),
        }
    }
}

/// What the read-out shows for a reading's value `v` (of its quantity): the value or a statistic since the last clear
/// (not a number before the first reading), less REL's reference `rel` while REL is on - the statistics of the relative
/// readings, as the DM858 shows them beside its Relative (REL is an exact shift).
pub fn shown(calc: Calculation, rel: Option<f64>, v: f64, stats: &Stats) -> f64 {
    let r = rel.unwrap_or(0.0);
    let some = |x: f64| if stats.n() > 0 { x - r } else { f64::NAN };
    match calc {
        Calculation::None | Calculation::Db | Calculation::Dbm => v - r,
        Calculation::Min => some(stats.min()),
        Calculation::Max => some(stats.max()),
        Calculation::Average => some(stats.mean()),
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
        Reading { seq: 0, t_ns: 0, aperture_ns: 0, n: 1, cfg: ConfigKey(0), value, status, aux: None, power: None }
    }

    /// dBm and dB as the DM858 Programming Guide gives them: 10 log10(v^2 / R / 1 mW), and that less the dB reference
    /// in dBm - 1 V at 600 ohm is 2.2185 dBm, and in dB 2.2185 against 0 dBm; 0 V has neither.
    #[test]
    fn decibels_follow_the_dm858s_formulas() {
        let dbm = Quantity::of(Calculation::Dbm, 0.0, DBM_REFERENCE_OHM);
        assert_eq!(dbm, Quantity::Dbm { ohm: 600.0 });
        assert!((dbm.value(1.0) - 2.218_487_496_163_564).abs() < 1e-12);
        assert!((dbm.value(-1.0) - dbm.value(1.0)).abs() < 1e-12, "a power: the sign goes");
        // 1 V into 50 ohm is 20 mW: 13.0103 dBm
        assert!((Quantity::Dbm { ohm: 50.0 }.value(1.0) - 13.010_299_956_639_812).abs() < 1e-9);
        let db = Quantity::of(Calculation::Db, DB_REFERENCE_DBM, DBM_REFERENCE_OHM);
        assert_eq!(db.value(1.0), dbm.value(1.0), "against 0 dBm, dB reads as dBm");
        let db10 = Quantity::of(Calculation::Db, 10.0, 600.0);
        assert!((db10.value(1.0) - (2.218_487_496_163_564 - 10.0)).abs() < 1e-12);
        // twice the voltage: 6.02 dB more, whatever the resistance
        assert!((db10.value(2.0) - db10.value(1.0) - 20.0 * 2f64.log10()).abs() < 1e-12);
        assert!(db.value(0.0).is_nan() && dbm.value(0.0).is_nan());
        let max = Quantity::of(Calculation::Max, 10.0, 600.0);
        assert_eq!(max, Quantity::Measured, "the statistics are of the readings");
    }

    #[test]
    fn rel_is_an_exact_shift_and_the_statistics_show_themselves() {
        let mut s = Stats::default();
        for (i, v) in [1.0, 2.0, 4.0].into_iter().enumerate() {
            s.add(&Reading { seq: i as u64, ..reading(v, Status::NONE) });
        }
        assert_eq!(shown(Calculation::None, Some(1.5), 2.0, &s), 0.5, "REL on");
        assert_eq!(shown(Calculation::None, None, 2.0, &s), 2.0);
        assert_eq!(shown(Calculation::Min, None, 9.0, &s), 1.0);
        assert_eq!(shown(Calculation::Max, None, 9.0, &s), 4.0);
        assert!((shown(Calculation::Average, None, 9.0, &s) - 7.0 / 3.0).abs() < 1e-12);
        // beside REL: the statistics of the relative readings
        assert_eq!(shown(Calculation::Min, Some(0.5), 9.0, &s), 0.5);
        assert_eq!(shown(Calculation::Max, Some(0.5), 9.0, &s), 3.5);
        assert!((shown(Calculation::Average, Some(0.5), 9.0, &s) - (7.0 / 3.0 - 0.5)).abs() < 1e-12);
        assert!(shown(Calculation::Average, None, 9.0, &Stats::default()).is_nan(), "no reading, no average");
        assert!(shown(Calculation::Max, Some(0.5), 9.0, &Stats::default()).is_nan());
        assert_eq!(Calculation::parse("average"), Some(Calculation::Average));
        assert_eq!(Calculation::parse("TOTAL"), None, "not the DM858's");
        assert_eq!(Calculation::parse("REL"), None, "a switch of its own");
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
