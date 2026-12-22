// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The user filter (Keithley's model): the average of `count` readings, moving (a new average with every reading) or
//! repeating (one average per `count` readings). A reading further than `window_pct` percent of the range's full scale
//! from the average starts it over, so a step in the input shows at once. Auto by default (`FilterSpec::effective`):
//! at Slow DCI and the ohms averaged over seconds, as the stock averages them; elsewhere the readings as measured.

use std::collections::VecDeque;

use super::config::{FilterKind, FilterSpec};
use super::reading::Status;

/// A reading as the filter takes it: its value and the time and conversions it covers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub value: f64,
    pub t0: u64,
    pub t1: u64,
    pub n: u32,
}

/// What the filter gives out for a reading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Out {
    pub item: Item,
    pub status: Status,
}

/// The user filter at work: its spec and the readings it averages now (see the module).
#[derive(Clone, Debug, Default)]
pub struct Filter {
    spec: FilterSpec,
    buf: VecDeque<Item>,
    /// a reset happened since the last output
    reset: bool,
}

impl Filter {
    pub fn new(spec: FilterSpec) -> Self {
        Self { spec, buf: VecDeque::new(), reset: false }
    }

    pub fn spec(&self) -> FilterSpec {
        self.spec
    }

    /// Starts over: the next reading is the first.
    pub fn reset(&mut self) {
        self.buf.clear();
    }

    fn count(&self) -> usize {
        self.spec.count.clamp(2, 100) as usize
    }

    fn mean(&self) -> f64 {
        self.buf.iter().map(|i| i.value).sum::<f64>() / self.buf.len() as f64
    }

    /// Takes a reading with a value (`scale`: the range's full scale for the window, 0 for none). `None`: a
    /// repeating filter not full yet gives no reading.
    pub fn push(&mut self, it: Item, scale: f64) -> Option<Out> {
        // Auto stands for its effective filter (`FilterSpec::effective`); given as such it filters nothing
        if matches!(self.spec.kind, FilterKind::Off | FilterKind::Auto) {
            return Some(Out { item: it, status: Status::NONE });
        }
        if let (Some(w), false) = (self.spec.window_pct, self.buf.is_empty()) {
            let m = self.mean();
            let s = if scale > 0.0 { scale } else { m.abs() };
            if (it.value - m).abs() > f64::from(w) / 100.0 * s {
                self.buf.clear();
                self.reset = true;
            }
        }
        if self.spec.kind == FilterKind::Moving && self.buf.len() == self.count() {
            self.buf.pop_front();
        }
        self.buf.push_back(it);
        let full = self.buf.len() == self.count();
        if self.spec.kind == FilterKind::Repeating && !full {
            return None;
        }
        let first = self.buf[0];
        let item = match self.spec.kind {
            // the newest reading's place in time, the average's value
            FilterKind::Moving => Item { value: self.mean(), ..it },
            _ => Item {
                value: self.mean(),
                t0: first.t0,
                t1: it.t1,
                n: self.buf.iter().map(|i| i.n).sum(),
            },
        };
        let mut status = Status::NONE;
        if !full {
            status.insert(Status::FILTER_FILLING);
        }
        if std::mem::take(&mut self.reset) {
            status.insert(Status::FILTER_RESET);
        }
        if self.spec.kind == FilterKind::Repeating {
            self.buf.clear();
        }
        Some(Out { item, status })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(value: f64, k: u64) -> Item {
        Item { value, t0: k * 10, t1: k * 10 + 10, n: 4 }
    }

    #[test]
    fn off_passes_readings_through() {
        // Auto given as such too: it stands for its effective filter
        for kind in [FilterKind::Off, FilterKind::Auto] {
            let mut f = Filter::new(FilterSpec { kind, ..FilterSpec::default() });
            assert_eq!(f.push(it(1.5, 0), 10.0), Some(Out { item: it(1.5, 0), status: Status::NONE }));
        }
    }

    #[test]
    fn autos_window_is_ten_counts_on_a_range_that_is_not_a_decade() {
        // 3 A reads to 100 uA at Slow: a scatter of two counts either way never starts the average over, a step of
        // twenty counts does
        let spec = FilterSpec::default().effective(crate::settings::Function::Dci, crate::settings::Rate::Slow, 3.0);
        let mut f = Filter::new(spec);
        for k in 0..40 {
            let v = if k % 2 == 0 { 1.0002 } else { 0.9998 };
            let o = f.push(it(v, k), 3.0).unwrap();
            assert!(!o.status.contains(Status::FILTER_RESET), "reading {k}: {o:?}");
        }
        let o = f.push(it(1.002, 40), 3.0).unwrap();
        assert!(o.status.contains(Status::FILTER_RESET) && o.item.value == 1.002, "{o:?}");
    }

    #[test]
    fn a_moving_filter_fills_then_averages_the_last_readings() {
        let mut f = Filter::new(FilterSpec { kind: FilterKind::Moving, count: 4, window_pct: None });
        let outs: Vec<Out> = (0..6).map(|k| f.push(it(k as f64, k), 10.0).unwrap()).collect();
        for o in &outs[..3] {
            assert!(o.status.contains(Status::FILTER_FILLING));
        }
        assert_eq!(outs[3].item.value, 1.5);
        assert_eq!(outs[5].item.value, 3.5, "the mean of 2, 3, 4, 5");
        assert_eq!(outs[5].status, Status::NONE);
        assert_eq!(outs[5].item.t0, 50, "the newest reading's time");
    }

    #[test]
    fn a_repeating_filter_gives_one_reading_per_count() {
        let mut f = Filter::new(FilterSpec { kind: FilterKind::Repeating, count: 3, window_pct: None });
        let outs: Vec<Option<Out>> = (0..6).map(|k| f.push(it(k as f64, k), 10.0)).collect();
        assert!(outs[0].is_none() && outs[1].is_none() && outs[3].is_none() && outs[4].is_none());
        let o = outs[2].unwrap();
        assert_eq!((o.item.value, o.item.t0, o.item.t1, o.item.n), (1.0, 0, 30, 12), "it covers its three readings");
        assert_eq!(outs[5].unwrap().item.value, 4.0);
    }

    #[test]
    fn a_step_beyond_the_window_starts_over() {
        let mut f = Filter::new(FilterSpec { kind: FilterKind::Moving, count: 10, window_pct: Some(1.0) });
        for k in 0..10 {
            f.push(it(1.0 + 0.001 * (k % 2) as f64, k), 10.0);
        }
        // 0.05 V is within 1 % of 10 V: averaged in; 0.5 V is not: the filter starts over
        let o = f.push(it(1.05, 10), 10.0).unwrap();
        assert!(o.status == Status::NONE && o.item.value < 1.01);
        let o = f.push(it(1.5, 11), 10.0).unwrap();
        assert!(o.status.contains(Status::FILTER_RESET) && o.status.contains(Status::FILTER_FILLING));
        assert_eq!(o.item.value, 1.5, "the step shows at once");
    }
}
