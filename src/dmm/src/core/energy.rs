// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The power functions' energy: the readings' power and current summed over the time they cover, since the energy's
//! own reset - its RESET, or a new function. The readings' Clear leaves it: an energy count runs for hours while the
//! statistics start over as often as they are looked at.
//!
//! A reading is the mean over its aperture, so its power times the time it covers is that time's energy. The time a
//! reading adds is its aperture less what the readings before it covered: a power reading's window overlaps the next
//! one's, and counted twice the overlap would count its energy twice. A reading without a number - an overload, a load
//! the rebuild cannot follow - adds its time to the time without a reading, and so does time no reading covered while
//! the readings ran (a range change, the converters' restart): the sums cover the time measured and no more, and say
//! how much they miss. They count only the free run; holding the meter, a single reading or the trigger model pause
//! them until the readings run free again.

use super::reading::Reading;
use super::stats::Sum;

/// The energy since its reset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Energy {
    /// watt-seconds and ampere-seconds
    joules: Sum,
    coulombs: Sum,
    /// the time the sums cover, and the time the readings ran without a number for them
    pub measured_ns: u64,
    pub without_ns: u64,
    /// when the count began, in the core's clock
    pub start_ns: u64,
    /// where the time covered ends while the readings run free; `None` before the first reading and after a pause
    covered_to: Option<u64>,
}

impl Energy {
    /// A count from `now_ns`.
    pub fn new(now_ns: u64) -> Self {
        Self { start_ns: now_ns, ..Self::default() }
    }

    /// The readings stopped running free: the time until they do again is not measured.
    pub fn pause(&mut self) {
        self.covered_to = None;
    }

    /// Takes a power reading: its watts, and its amps - AC power's RMS (`ac`), DC power's mean with its sign, a
    /// battery's charge in and out - over the time it adds.
    pub fn add(&mut self, r: &Reading, ac: bool) {
        let end = r.end_ns();
        let from = match self.covered_to {
            Some(to) => {
                // time between two readings that neither covered
                self.without_ns += r.t_ns.saturating_sub(to);
                to.max(r.t_ns)
            }
            None => r.t_ns,
        };
        self.covered_to = Some(self.covered_to.map_or(end, |to| to.max(end)));
        let dt_ns = end.saturating_sub(from);
        if dt_ns == 0 {
            return;
        }
        let amps = r.power.map(|p| f64::from(if ac { p.amps_rms } else { p.amps }));
        match amps {
            Some(a) if r.is_measurement() && r.value.is_finite() && a.is_finite() => {
                let dt = dt_ns as f64 * 1e-9;
                self.joules.add(r.value * dt);
                self.coulombs.add(a * dt);
                self.measured_ns += dt_ns;
            }
            _ => self.without_ns += dt_ns,
        }
    }

    /// Watt-hours.
    pub fn wh(&self) -> f64 {
        self.joules.get() / 3600.0
    }

    /// Ampere-hours.
    pub fn ah(&self) -> f64 {
        self.coulombs.get() / 3600.0
    }

    /// The mean power over the time measured; not a number before any.
    pub fn mean_watts(&self) -> f64 {
        if self.measured_ns == 0 {
            f64::NAN
        } else {
            self.joules.get() / (self.measured_ns as f64 * 1e-9)
        }
    }

    /// The mean current over the time measured; not a number before any.
    pub fn mean_amps(&self) -> f64 {
        if self.measured_ns == 0 {
            f64::NAN
        } else {
            self.coulombs.get() / (self.measured_ns as f64 * 1e-9)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::ConfigKey;
    use crate::core::reading::Status;
    use opendm858_hal::dm858::frontend::PowerParts;

    const MS: u64 = 1_000_000;

    fn reading(t_ns: u64, aperture_ns: u64, watts: f64, amps: f32, status: Status) -> Reading {
        let power = PowerParts { volts: 5.0, amps, volts_rms: f32::NAN, amps_rms: f32::NAN };
        Reading {
            seq: 0,
            t_ns,
            aperture_ns,
            n: 1,
            cfg: ConfigKey(0),
            value: watts,
            status,
            aux: None,
            power: Some(power),
        }
    }

    #[test]
    fn readings_that_follow_each_other_sum_to_the_power_over_the_time() {
        let mut e = Energy::new(0);
        // 2 W, 0.4 A for 100 s, a reading every 100 ms
        for i in 0..1000 {
            e.add(&reading(i * 100 * MS, 100 * MS, 2.0, 0.4, Status::NONE), false);
        }
        assert!((e.wh() - 200.0 / 3600.0).abs() < 1e-12, "{}", e.wh());
        assert!((e.ah() - 40.0 / 3600.0).abs() < 1e-9, "{}", e.ah());
        assert_eq!((e.measured_ns, e.without_ns), (100_000 * MS, 0));
        assert!((e.mean_watts() - 2.0).abs() < 1e-12 && (e.mean_amps() - 0.4).abs() < 1e-6);
    }

    #[test]
    fn overlapping_windows_count_once() {
        // a 106.7 ms window every 53.3 ms: the time covered is the first start to the last end
        let mut e = Energy::new(0);
        let (step, window) = (53_333_333u64, 106_666_667u64);
        for i in 0..100 {
            e.add(&reading(i * step, window, 1.0, 0.1, Status::NONE), false);
        }
        let span = 99 * step + window;
        assert_eq!(e.measured_ns, span);
        assert!((e.wh() * 3600.0 - span as f64 * 1e-9).abs() < 1e-9);
    }

    #[test]
    fn time_without_a_number_is_counted_apart() {
        let mut e = Energy::new(0);
        e.add(&reading(0, 100 * MS, 1.0, 0.1, Status::NONE), false);
        // an overload's time
        e.add(&reading(100 * MS, 100 * MS, f64::NAN, 0.1, Status::OVERLOAD), false);
        // a load the rebuild cannot follow: an overload with a value
        e.add(&reading(200 * MS, 100 * MS, 3.0, 0.1, Status::OVERLOAD | Status::UNSTEADY), false);
        // 1.5 s no reading covered: a range change
        e.add(&reading(1800 * MS, 100 * MS, 1.0, 0.1, Status::NONE), false);
        assert_eq!(e.measured_ns, 200 * MS);
        assert_eq!(e.without_ns, 200 * MS + 1500 * MS);
        assert!((e.wh() * 3600.0 - 0.2).abs() < 1e-12, "only the measured time's energy");
    }

    #[test]
    fn a_pause_is_not_measured_time() {
        let mut e = Energy::new(0);
        e.add(&reading(0, 100 * MS, 1.0, 0.1, Status::NONE), false);
        e.pause();
        e.add(&reading(60_000 * MS, 100 * MS, 1.0, 0.1, Status::NONE), false);
        assert_eq!((e.measured_ns, e.without_ns), (200 * MS, 0));
    }

    #[test]
    fn dc_charge_keeps_its_sign_and_ac_takes_the_rms() {
        let mut e = Energy::new(0);
        e.add(&reading(0, 1000 * MS, -2.0, -0.4, Status::NONE), false);
        assert!(
            (e.ah() * 3600.0 + 0.4).abs() < 1e-6 && (e.wh() * 3600.0 + 2.0).abs() < 1e-12,
            "charging: both negative"
        );
        let mut e = Energy::new(0);
        let mut r = reading(0, 1000 * MS, 1.0, 0.0, Status::NONE);
        r.power = Some(PowerParts { volts: 0.0, amps: 0.001, volts_rms: 10.0, amps_rms: 0.25 });
        e.add(&r, true);
        assert!((e.ah() * 3600.0 - 0.25).abs() < 1e-6, "AC: the RMS current");
        // a reading without its parts has no current: its time is without a number
        r.power = None;
        e.add(&Reading { t_ns: 1000 * MS, ..r }, true);
        assert_eq!((e.measured_ns, e.without_ns), (1000 * MS, 1000 * MS));
    }
}
