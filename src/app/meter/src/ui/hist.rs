// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The trend's histogram: the readings since the last clear - those the statistics beside it describe - counted per
//! step: a tenth of a count of the read-out's last digit, the place the average and the standard deviation are
//! written in, so a noise under the last digit still shows its shape. The bars are one step wide where few enough
//! fit, else 2, 5, 10, 20, 50 ... steps: two tenths, half a count, a count, two counts. Counting is incremental: each
//! frame takes in only the readings that arrived since the one before; a clear, a new REL offset or a new resolution
//! counts again from the memory. A signal that wanders over many steps doubles the step until the counts fit
//! (`MAX_KEYS`). Overloads and readings without a number are counted apart, not in a bar.

use std::collections::BTreeMap;

use opendm858_dmm::core::memory::Memory;
use opendm858_dmm::core::reading::Status;

/// The most distinct steps kept; past it the step doubles.
const MAX_KEYS: usize = 4096;

/// The counts so far.
#[derive(Debug, Default)]
pub(super) struct Counts {
    /// what they were counted for: the memory, its segment, the REL offset and the read-out's step
    held_for: (u64, u64, u64, u64),
    /// the next reading to count
    next: u64,
    /// readings per step: the key is the value over `step`, rounded
    counts: BTreeMap<i64, u32>,
    /// the value of one key
    step: f64,
    /// the readings in the bars, and those apart (overload, no number)
    pub n: u64,
    pub ol: u64,
}

/// Equal bars side by side: bar `i` holds the readings from `lo + i * width` up to the next.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bars {
    pub lo: f64,
    pub width: f64,
    pub counts: Vec<u32>,
}

impl Counts {
    /// Takes in the readings not counted yet, as the read-out shows them (`off`, REL's reference, subtracted) at a
    /// resolution of `step`. `mem_id` tells one read-out's memory from the other's.
    pub fn update(&mut self, mem: &Memory, mem_id: u64, off: f64, step: f64) {
        let span = mem.span();
        let held_for = (mem_id, span.generation, off.to_bits(), step.to_bits());
        if held_for != self.held_for || span.first > self.next {
            *self = Self { held_for, next: span.first, step, ..Self::default() };
        }
        for r in mem.range(self.next.max(span.first), span.total) {
            let numeric =
                r.value.is_finite() && !r.status.intersects(Status::OVERLOAD | Status::SATURATED | Status::NO_SIGNAL);
            if numeric {
                let key = ((r.value - off) / self.step).round() as i64;
                *self.counts.entry(key).or_insert(0) += 1;
                self.n += 1;
            } else {
                self.ol += 1;
            }
        }
        self.next = span.total;
        while self.counts.len() > MAX_KEYS {
            self.coarsen();
        }
    }

    /// Twice the step: neighbouring keys merge.
    fn coarsen(&mut self) {
        let mut merged = BTreeMap::new();
        for (&k, &c) in &self.counts {
            *merged.entry(k.div_euclid(2)).or_insert(0) += c;
        }
        self.counts = merged;
        self.step *= 2.0;
    }

    /// The step a bar is made of, now.
    pub fn step(&self) -> f64 {
        self.step
    }

    /// The lowest and the highest value counted.
    pub fn extent(&self) -> Option<(f64, f64)> {
        let lo = *self.counts.keys().next()?;
        let hi = *self.counts.keys().next_back()?;
        Some((lo as f64 * self.step, hi as f64 * self.step))
    }

    /// The counts in bars over `lo..hi` (values as shown), at most `max_bars` of them: one step a bar where they fit,
    /// else whole steps merged - 2, 5, 10, 20, 50 ... of them, the fewest that fit - so no bar holds a part of a step
    /// and every bar is a round width.
    pub fn bars(&self, lo: f64, hi: f64, max_bars: usize) -> Bars {
        let step = self.step;
        // the keys of the ends, both in
        let first = (lo / step).round() as i64;
        let last = ((hi / step).round() as i64 + 1).max(first + 1);
        let fits = |per: i64| {
            (last - first).div_euclid(per) + i64::from((last - first).rem_euclid(per) > 0) <= max_bars.max(1) as i64
        };
        let mut per = 1i64;
        'found: loop {
            for m in [1, 2, 5] {
                if fits(m * per) {
                    per *= m;
                    break 'found;
                }
            }
            per *= 10;
        }
        let n = ((last - first) as usize).div_ceil(per as usize);
        let mut counts = vec![0u32; n];
        for (&k, &c) in self.counts.range(first..first + per * n as i64) {
            counts[((k - first) / per) as usize] += c;
        }
        // a key is the value rounded: its bar reaches half a step either side
        Bars { lo: (first as f64 - 0.5) * step, width: per as f64 * step, counts }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opendm858_dmm::core::config::ConfigKey;
    use opendm858_dmm::core::reading::Reading;

    fn reading(seq: u64, value: f64, status: Status) -> Reading {
        Reading {
            seq,
            t_ns: seq * 1_000_000,
            aperture_ns: 1_000_000,
            n: 1,
            cfg: ConfigKey(0),
            value,
            status,
            aux: None,
            power: None,
        }
    }

    fn memory(values: &[f64]) -> Memory {
        let m = Memory::new(1 << 12);
        for (i, &v) in values.iter().enumerate() {
            m.push(&reading(i as u64, v, Status::NONE));
        }
        m
    }

    #[test]
    fn each_step_of_the_read_out_is_a_bar() {
        let m = memory(&[1.000, 1.001, 1.001, 1.002, 1.001, 0.999]);
        let mut c = Counts::default();
        c.update(&m, 1, 0.0, 0.001);
        assert_eq!(c.n, 6);
        let b = c.bars(0.999, 1.002, 100);
        assert_eq!(b.counts, vec![1, 1, 3, 1]);
        assert!((b.lo - 0.9985).abs() < 1e-12 && (b.width - 0.001).abs() < 1e-12);
    }

    #[test]
    fn counting_as_the_readings_come_is_counting_them_at_once() {
        let values: Vec<f64> = (0..500).map(|i| ((i * 37 % 101) as f64 - 50.0) * 1e-3).collect();
        let m = Memory::new(1 << 12);
        let mut step_by_step = Counts::default();
        for (i, &v) in values.iter().enumerate() {
            m.push(&reading(i as u64, v, Status::NONE));
            if i % 7 == 0 {
                step_by_step.update(&m, 1, 0.0, 1e-3);
            }
        }
        step_by_step.update(&m, 1, 0.0, 1e-3);
        let mut at_once = Counts::default();
        at_once.update(&m, 1, 0.0, 1e-3);
        assert_eq!(step_by_step.counts, at_once.counts);
        assert_eq!(step_by_step.n, 500);
    }

    #[test]
    fn overloads_stay_out_of_the_bars() {
        let m = Memory::new(64);
        m.push(&reading(0, 1.0, Status::NONE));
        m.push(&reading(1, 12.0, Status::OVERLOAD));
        m.push(&reading(2, f64::NAN, Status::NO_SIGNAL));
        let mut c = Counts::default();
        c.update(&m, 1, 0.0, 0.1);
        assert_eq!((c.n, c.ol), (1, 2));
    }

    #[test]
    fn a_clear_rel_or_new_resolution_counts_again() {
        let m = memory(&[1.0, 1.1, 1.2]);
        let mut c = Counts::default();
        c.update(&m, 1, 0.0, 0.1);
        assert_eq!(c.n, 3);
        c.update(&m, 1, 1.0, 0.1);
        assert_eq!(c.extent().map(|(lo, _)| (lo * 10.0).round()), Some(0.0), "REL 1.0: values from 0");
        c.update(&m, 1, 1.0, 0.01);
        assert_eq!(c.n, 3, "a new resolution counts the same readings again");
        m.clear();
        m.push(&reading(3, 5.0, Status::NONE));
        c.update(&m, 1, 1.0, 0.01);
        assert_eq!(c.n, 1, "the readings since the clear");
    }

    #[test]
    fn a_wide_spread_doubles_the_step() {
        let values: Vec<f64> = (0..10_000).map(|i| i as f64).collect();
        let m = Memory::new(1 << 14);
        for (i, &v) in values.iter().enumerate() {
            m.push(&reading(i as u64, v, Status::NONE));
        }
        let mut c = Counts::default();
        c.update(&m, 1, 0.0, 1.0);
        assert!(c.counts.len() <= MAX_KEYS);
        assert_eq!(c.step(), 4.0);
        assert_eq!(c.counts.values().map(|&v| u64::from(v)).sum::<u64>(), 10_000);
    }

    #[test]
    fn many_steps_merge_into_whole_bars() {
        let values: Vec<f64> = (0..100).map(|i| i as f64).collect();
        let m = memory(&values);
        let mut c = Counts::default();
        c.update(&m, 1, 0.0, 1.0);
        // four steps a bar would do for thirty bars: five is the round width that fits
        let b = c.bars(0.0, 99.0, 30);
        assert_eq!((b.counts.len(), b.width), (20, 5.0));
        assert_eq!(b.counts.iter().map(|&v| u64::from(v)).sum::<u64>(), 100);
        // and so on up: 1, 2, 5, 10, 20, 50 steps
        for (max, width) in [(100, 1.0), (99, 2.0), (50, 2.0), (49, 5.0), (19, 10.0), (9, 20.0), (4, 50.0), (1, 100.0)]
        {
            let b = c.bars(0.0, 99.0, max);
            assert!(b.counts.len() <= max, "{max} bars at most: {}", b.counts.len());
            assert_eq!(b.width, width, "at most {max} bars");
            assert_eq!(b.counts.iter().map(|&v| u64::from(v)).sum::<u64>(), 100);
        }
    }
}
