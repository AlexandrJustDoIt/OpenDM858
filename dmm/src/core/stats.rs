// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The statistics since the last clear: count, mean, sample standard deviation (n - 1, as GUM and NIST TN 1297
//! define it), lowest and highest with the readings they came from, an exact running total, and the readings that did
//! not count (overloads, no signal) counted apart. They count the readings the core emits, nothing else, so the
//! screen, the Math page and `CALC:AVER` show the same numbers.

use super::reading::{Reading, Status};

/// Count, mean, deviation and extremes of a set of values, in one pass; two sets merge exactly (Welford, Chan).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Welford {
    pub n: u64,
    pub mean: f64,
    /// the sum of the squared differences from the mean
    pub m2: f64,
    pub min: f64,
    pub max: f64,
}

impl Welford {
    /// Counts one value; one that is not a number is not counted.
    pub fn add(&mut self, v: f64) {
        if !v.is_finite() {
            return;
        }
        self.n += 1;
        if self.n == 1 {
            self.min = v;
            self.max = v;
        } else {
            self.min = self.min.min(v);
            self.max = self.max.max(v);
        }
        let d = v - self.mean;
        self.mean += d / self.n as f64;
        self.m2 += d * (v - self.mean);
    }

    /// Adds another set's values.
    pub fn merge(&mut self, o: &Welford) {
        if o.n == 0 {
            return;
        }
        if self.n == 0 {
            *self = *o;
            return;
        }
        let n = self.n + o.n;
        let d = o.mean - self.mean;
        self.mean += d * o.n as f64 / n as f64;
        self.m2 += o.m2 + d * d * self.n as f64 * o.n as f64 / n as f64;
        self.min = self.min.min(o.min);
        self.max = self.max.max(o.max);
        self.n = n;
    }

    /// The sample standard deviation (n - 1); not a number below two values.
    pub fn sdev(&self) -> f64 {
        if self.n < 2 {
            f64::NAN
        } else {
            (self.m2 / (self.n - 1) as f64).max(0.0).sqrt()
        }
    }

    /// The highest less the lowest value; not a number without values.
    pub fn span(&self) -> f64 {
        if self.n == 0 {
            f64::NAN
        } else {
            self.max - self.min
        }
    }
}

/// The statistics of the readings since the last clear.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    w: Welford,
    /// the readings the lowest and the highest value came from
    pub min_seq: u64,
    pub max_seq: u64,
    /// the total, summed with Neumaier's compensation so it stays exact over a long run
    sum: f64,
    comp: f64,
    /// readings that did not count: overloads (and saturated codes), and counters without a signal
    pub overloads: u64,
    pub no_signal: u64,
    /// when the first and the last counted reading began
    pub first_t_ns: Option<u64>,
    pub last_t_ns: Option<u64>,
}

impl Stats {
    /// Takes one reading: a value counts, an overload or a missing signal is counted apart.
    pub fn add(&mut self, r: &Reading) {
        if r.status.contains(Status::NO_SIGNAL) {
            self.no_signal += 1;
            return;
        }
        if !r.is_measurement() || !r.value.is_finite() {
            self.overloads += 1;
            return;
        }
        let v = r.value;
        if self.w.n == 0 || v < self.w.min {
            self.min_seq = r.seq;
        }
        if self.w.n == 0 || v > self.w.max {
            self.max_seq = r.seq;
        }
        self.w.add(v);
        let t = self.sum + v;
        self.comp += if self.sum.abs() >= v.abs() { (self.sum - t) + v } else { (v - t) + self.sum };
        self.sum = t;
        self.first_t_ns.get_or_insert(r.t_ns);
        self.last_t_ns = Some(r.t_ns);
    }

    pub fn n(&self) -> u64 {
        self.w.n
    }

    /// The mean; not a number without readings.
    pub fn mean(&self) -> f64 {
        if self.w.n == 0 { f64::NAN } else { self.w.mean }
    }

    pub fn min(&self) -> f64 {
        if self.w.n == 0 { f64::NAN } else { self.w.min }
    }

    pub fn max(&self) -> f64 {
        if self.w.n == 0 { f64::NAN } else { self.w.max }
    }

    pub fn sdev(&self) -> f64 {
        self.w.sdev()
    }

    /// The highest less the lowest reading (peak to peak).
    pub fn span(&self) -> f64 {
        self.w.span()
    }

    /// The sum of the readings.
    pub fn total(&self) -> f64 {
        self.sum + self.comp
    }

    /// The counting part, for merging and recomputation.
    pub fn welford(&self) -> Welford {
        self.w
    }

    /// The statistics as REL shows them: every value less `off`; the deviation and the span stay.
    pub fn shifted(&self, off: f64) -> Stats {
        let mut s = *self;
        if s.w.n > 0 {
            s.w.mean -= off;
            s.w.min -= off;
            s.w.max -= off;
        }
        s.sum -= off * s.w.n as f64;
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::ConfigKey;

    fn reading(seq: u64, value: f64, status: Status) -> Reading {
        Reading { seq, t_ns: seq * 100, aperture_ns: 100, n: 1, cfg: ConfigKey(0), value, status, aux: None }
    }

    /// A noisy, offset series that tests the arithmetic: a large mean and a small spread.
    fn series() -> Vec<f64> {
        let mut seed = 7u32;
        (0..5000)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                1000.0 + ((seed >> 8) % 1000) as f64 * 1e-4
            })
            .collect()
    }

    #[test]
    fn the_statistics_match_two_passes() {
        let v = series();
        let mut s = Stats::default();
        for (i, &x) in v.iter().enumerate() {
            s.add(&reading(i as u64, x, Status::NONE));
        }
        let n = v.len() as f64;
        let mean = v.iter().sum::<f64>() / n;
        let sd = (v.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / (n - 1.0)).sqrt();
        assert_eq!(s.n(), v.len() as u64);
        assert!((s.mean() - mean).abs() < 1e-9 && (s.sdev() - sd).abs() < 1e-9, "{} {}", s.sdev(), sd);
        let lo = v.iter().cloned().fold(f64::INFINITY, f64::min);
        assert_eq!(s.min(), lo);
        assert_eq!(v[s.min_seq as usize], lo, "the lowest reading's number");
        assert_eq!(s.first_t_ns, Some(0));
    }

    #[test]
    fn welford_sets_merge_exactly() {
        let v = series();
        let (mut all, mut a, mut b) = (Welford::default(), Welford::default(), Welford::default());
        for (i, &x) in v.iter().enumerate() {
            all.add(x);
            if i < 1234 { a.add(x) } else { b.add(x) }
        }
        a.merge(&b);
        assert_eq!(a.n, all.n);
        assert!((a.mean - all.mean).abs() < 1e-9 && (a.sdev() - all.sdev()).abs() < 1e-9);
        assert_eq!((a.min, a.max), (all.min, all.max));
        assert!(Welford::default().sdev().is_nan() && Welford::default().span().is_nan());
    }

    #[test]
    fn the_total_stays_exact() {
        // a large value then many small ones: a plain sum loses the small ones, the compensated one does not
        let mut s = Stats::default();
        s.add(&reading(0, 1e16, Status::NONE));
        for i in 1..=1000 {
            s.add(&reading(i, 1.0, Status::NONE));
        }
        assert_eq!(s.total(), 1e16 + 1000.0);
    }

    #[test]
    fn overloads_and_no_signal_are_counted_apart() {
        let mut s = Stats::default();
        s.add(&reading(0, 1.0, Status::NONE));
        s.add(&reading(1, f64::INFINITY, Status::OVERLOAD | Status::SATURATED));
        s.add(&reading(2, 12.0, Status::OVERLOAD));
        s.add(&reading(3, 0.0, Status::NO_SIGNAL));
        s.add(&reading(4, f64::NAN, Status::NONE));
        assert_eq!((s.n(), s.overloads, s.no_signal), (1, 3, 1));
        assert_eq!(s.max(), 1.0, "an overload is never the highest reading");
    }

    #[test]
    fn rel_shifts_exactly() {
        let mut s = Stats::default();
        for (i, x) in [1.0, 2.0, 6.0].into_iter().enumerate() {
            s.add(&reading(i as u64, x, Status::NONE));
        }
        let r = s.shifted(1.0);
        assert_eq!((r.min(), r.max(), r.mean(), r.total()), (0.0, 5.0, 2.0, 6.0));
        assert_eq!(r.sdev(), s.sdev());
        assert!(Stats::default().mean().is_nan() && Stats::default().min().is_nan());
    }
}
