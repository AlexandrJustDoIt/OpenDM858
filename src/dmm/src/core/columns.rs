// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! A chart's columns over the reading memory: the readings of each slot of `dt` seconds, slots fixed in absolute time
//! (`floor(t / dt)`, so a reading never changes column as time passes), each as its first, last, lowest and highest
//! value - enough to draw a pixel-exact line through all of them (the M4 reduction) - and their average. [`Columns`]
//! keeps a chart's columns up to date with the readings that came since it last looked, so a frame costs the new
//! readings, not the whole span.
//!
//! A chart built anew - another span, a look back further than its width - takes its columns from [`Blocks`]: the
//! memory in blocks of 16, 256 and 4096 readings, each block one column of them, kept as the readings come. A column
//! is then a few dozen blocks and the readings at its two ends, not each reading of its slot: on the meter's core a
//! span of hours over a million readings was a third of a second to build that way, and is a few milliseconds now.

use super::memory::Memory;
use super::reading::{Reading, Status};

/// The readings of one slot of time, as a chart draws them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Column {
    /// readings with a value
    pub n: u32,
    pub first: f64,
    pub last: f64,
    pub min: f64,
    pub max: f64,
    pub sum: f64,
    /// an overload fell in the slot
    pub ol: bool,
    /// the trace breaks in the slot: it is not joined to the column before - a range set by hand (the readings before
    /// it may scatter far wider), or a counter without a signal. Other gaps in the readings - autorange's steps, a die
    /// probe, a hold - are breaks only as long as they are: the chart holds the trace across a short one
    pub gap: bool,
    /// a reading of the slot was the first on a range set by hand (RANGE_SET): those before it were taken on another
    pub range_set: bool,
    /// the readings with a value since that one (all of the slot's where there was none), their lowest and their
    /// highest: what a scale that starts over at a range set by hand goes by ([`since_range_set`])
    pub since: u32,
    pub since_min: f64,
    pub since_max: f64,
}

impl Column {
    /// Takes one more reading of the slot, in time order. A reading without a value (an overload, no signal) is a mark,
    /// not a point: an overload is drawn as one, and the trace breaks around either.
    pub fn add(&mut self, r: &Reading) {
        if r.status.contains(Status::NO_SIGNAL) || r.status.contains(Status::GAP | Status::RANGE_SET) {
            self.gap = true;
        }
        if r.status.contains(Status::RANGE_SET) {
            self.range_set = true;
            self.since = 0;
        }
        if !r.is_measurement() || !r.value.is_finite() {
            self.ol |= r.status.contains(Status::OVERLOAD);
            return;
        }
        let v = r.value;
        if self.n == 0 {
            self.first = v;
            self.min = v;
            self.max = v;
        } else {
            self.min = self.min.min(v);
            self.max = self.max.max(v);
        }
        if self.since == 0 {
            self.since_min = v;
            self.since_max = v;
        } else {
            self.since_min = self.since_min.min(v);
            self.since_max = self.since_max.max(v);
        }
        self.last = v;
        self.sum += v;
        self.n += 1;
        self.since += 1;
    }

    /// Takes the readings that came right after this column's, as `b` holds them: as if each was taken in turn
    /// ([`Column::add`]), but for the rounding of the sum.
    pub fn merge(&mut self, b: &Column) {
        self.gap |= b.gap;
        self.ol |= b.ol;
        if b.range_set {
            self.range_set = true;
            (self.since, self.since_min, self.since_max) = (b.since, b.since_min, b.since_max);
        } else if b.since > 0 {
            if self.since == 0 {
                (self.since_min, self.since_max) = (b.since_min, b.since_max);
            } else {
                self.since_min = self.since_min.min(b.since_min);
                self.since_max = self.since_max.max(b.since_max);
            }
            self.since += b.since;
        }
        if b.n > 0 {
            if self.n == 0 {
                (self.first, self.min, self.max) = (b.first, b.min, b.max);
            } else {
                self.min = self.min.min(b.min);
                self.max = self.max.max(b.max);
            }
            self.last = b.last;
            self.sum += b.sum;
            self.n += b.n;
        }
    }

    /// The average of the slot's readings.
    pub fn mean(&self) -> Option<f64> {
        (self.n > 0).then(|| self.sum / self.n as f64)
    }

    /// Nothing fell in the slot.
    pub fn is_empty(&self) -> bool {
        self.n == 0 && !self.ol && !self.gap
    }
}

/// The lowest and the highest reading of `cols` (a chart's, in time order) since the last range set by hand that
/// falls in them - of all of them where none does - and the column that one is in. A range picked by hand may be far
/// from what the input needs: its readings scatter by a share of the range, which on the range picked next may be
/// ten thousand times the readings there. A scale that held them all would show those as a flat line for as long as
/// the chart's span.
pub fn since_range_set(cols: &[Column]) -> (Option<(f64, f64)>, Option<usize>) {
    let mut ends: Option<(f64, f64)> = None;
    for (i, c) in cols.iter().enumerate().rev() {
        if c.since > 0 {
            ends = Some(ends.map_or((c.since_min, c.since_max), |(lo, hi)| (lo.min(c.since_min), hi.max(c.since_max))));
        }
        if c.range_set {
            return (ends, Some(i));
        }
    }
    (ends, None)
}

/// The slot a reading that began at `t_ns` falls in, for slots of `dt` seconds.
pub fn slot(t_ns: u64, dt: f64) -> i64 {
    (t_ns as f64 * 1e-9 / dt).floor() as i64
}

/// The `n` columns of `dt` seconds ending with slot `right`, from the memory, into `out`.
pub fn build(mem: &Memory, right: i64, dt: f64, n: usize, out: &mut Vec<Column>) {
    out.clear();
    out.resize(n, Column::default());
    let left = right - n as i64 + 1;
    let t0 = (left as f64 * dt * 1e9).max(0.0) as u64;
    let span = mem.span();
    for r in mem.range(mem.seek(t0), span.total) {
        let k = slot(r.t_ns, dt);
        if k > right {
            break;
        }
        if k >= left {
            out[(k - left) as usize].add(&r);
        }
    }
}

/// How many readings a block of each level holds, as a shift: 16, 256 and 4096.
const SHIFT: [u32; 3] = [4, 8, 12];

/// The memory in blocks: at each level (`SHIFT`) the readings `b << shift..(b + 1) << shift` of block `b` as one
/// column, from the block of the first reading there on - kept as the readings come ([`Blocks::update`]).
#[derive(Clone, Debug, Default)]
pub struct Blocks {
    levels: [std::collections::VecDeque<Column>; 3],
    /// the number of the first block kept at each level
    base: [u64; 3],
    generation: u64,
    /// the readings `..seen` are in the blocks
    seen: u64,
}

impl Blocks {
    /// Takes the readings that came since the last call, and lets go of the blocks of those the memory no longer
    /// holds. A new segment (a clear) or readings it missed (the ring lapped it) and it starts over.
    pub fn update(&mut self, mem: &Memory) {
        let span = mem.span();
        if span.generation != self.generation || self.seen < span.first || self.seen > span.total {
            *self = Self {
                generation: span.generation,
                seen: span.first,
                base: SHIFT.map(|s| span.first >> s),
                ..Self::default()
            };
        }
        for (l, shift) in SHIFT.into_iter().enumerate() {
            let keep = span.first >> shift;
            while self.base[l] < keep && self.levels[l].pop_front().is_some() {
                self.base[l] += 1;
            }
            if self.levels[l].is_empty() {
                self.base[l] = self.base[l].max(self.seen >> shift);
            }
        }
        for r in mem.range(self.seen, span.total) {
            for (l, shift) in SHIFT.into_iter().enumerate() {
                let Some(i) = (r.seq >> shift).checked_sub(self.base[l]) else { continue };
                while self.levels[l].len() as u64 <= i {
                    self.levels[l].push_back(Column::default());
                }
                self.levels[l][i as usize].add(&r);
            }
        }
        self.seen = span.total;
    }

    /// The readings `s0..s1` of the memory as one column: the largest whole blocks that fit, and readings of their own
    /// at the ends.
    pub fn column(&self, mem: &Memory, s0: u64, s1: u64) -> Column {
        let mut c = Column::default();
        let mut s = s0;
        // (a block holds what it will only once the reading after its last came in)
        let whole = s1.min(self.seen);
        while s < s1 {
            let block = SHIFT.into_iter().enumerate().rev().find_map(|(l, shift)| {
                let size = 1u64 << shift;
                if !s.is_multiple_of(size) || s + size > whole {
                    return None;
                }
                let i = (s >> shift).checked_sub(self.base[l])?;
                self.levels[l].get(i as usize).map(|b| (b, size))
            });
            match block {
                Some((b, size)) => {
                    c.merge(b);
                    s += size;
                }
                None => {
                    if let Some(r) = mem.get(s) {
                        c.add(&r);
                    }
                    s += 1;
                }
            }
        }
        c
    }
}

/// The first of the readings `lo..hi` (in time order) in slot `k` of `dt` seconds or a later one; `hi` when none is.
/// Galloping from `lo` by `guess` (the readings a slot held before), then halving: a column costs the logarithm of its
/// readings. A reading gone (overwritten) counts as before every slot.
fn first_of_slot(mem: &Memory, lo: u64, hi: u64, k: i64, dt: f64, guess: u64) -> u64 {
    let at = |s: u64| mem.get(s).map_or(i64::MIN, |r| slot(r.t_ns, dt));
    // every reading before `a` is in an earlier slot; the answer is `b` or before it
    let (mut a, mut step) = (lo, guess.max(1));
    let mut b = loop {
        let p = a.saturating_add(step - 1);
        if p >= hi {
            break hi;
        }
        if at(p) >= k {
            break p;
        }
        a = p + 1;
        step = step.saturating_mul(2);
    };
    while a < b {
        let m = a + (b - a) / 2;
        if at(m) >= k {
            b = m;
        } else {
            a = m + 1;
        }
    }
    a
}

/// Clears the columns of the slots `slots` - some of those ending with the column of slot `left` - and fills them
/// with every reading up to `total` that began in them, from the blocks.
fn fill(
    mem: &Memory,
    blocks: &Blocks,
    cols: &mut [Column],
    left: i64,
    slots: std::ops::RangeInclusive<i64>,
    dt: f64,
    total: u64,
) {
    let (from, to) = (*slots.start(), *slots.end());
    let first = mem.span().first;
    let mut s = first_of_slot(mem, first, total, from, dt, 1);
    let mut guess = 1;
    for k in from..=to {
        let e = first_of_slot(mem, s, total, k + 1, dt, guess);
        cols[(k - left) as usize] = if e > s { blocks.column(mem, s, e) } else { Column::default() };
        guess = (e - s).max(1);
        s = e;
    }
}

/// What a chart must draw again after [`Columns::update`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    /// nothing
    None,
    /// readings came into the columns on show
    Live,
    /// the columns moved on (time passed a slot) or were built anew
    Scroll,
}

/// A chart's columns, kept up to date with the memory.
#[derive(Clone, Debug, Default)]
pub struct Columns {
    pub cols: Vec<Column>,
    dt: f64,
    right: i64,
    generation: u64,
    seen: u64,
    built: bool,
    blocks: Blocks,
}

impl Columns {
    /// The slot of the rightmost column.
    pub fn right(&self) -> i64 {
        self.right
    }

    /// The width of a column, in seconds.
    pub fn dt(&self) -> f64 {
        self.dt
    }

    /// Brings the columns to `n` slots of `dt` seconds ending with slot `right`, from what changed since the last
    /// call: a shift either way (time passing a slot, or a look back dragged) fills the slots that came into view from
    /// the memory - whatever their age - and the readings that came since go into the rest.
    pub fn update(&mut self, mem: &Memory, right: i64, dt: f64, n: usize) -> Changed {
        self.blocks.update(mem);
        let span = mem.span();
        let shift = right - self.right;
        if !self.built
            || dt != self.dt
            || n != self.cols.len()
            || span.generation != self.generation
            || shift.unsigned_abs() >= n as u64
            || self.seen < span.first
        {
            self.cols.clear();
            self.cols.resize(n, Column::default());
            let left = right - n as i64 + 1;
            fill(mem, &self.blocks, &mut self.cols, left, left..=right, dt, span.total);
            self.dt = dt;
            self.right = right;
            self.generation = span.generation;
            self.seen = span.total;
            self.built = true;
            return Changed::Scroll;
        }
        let mut changed = Changed::None;
        let left = right - n as i64 + 1;
        // the slots that came into view, filled with every reading they hold (not only the new ones: a chart dragged
        // back toward now brings old slots into view)
        let mut filled = None;
        if shift != 0 {
            let s = shift.unsigned_abs() as usize;
            let (from, to) = if shift > 0 {
                self.cols.rotate_left(s);
                (right - s as i64 + 1, right)
            } else {
                self.cols.rotate_right(s);
                (left, left + s as i64 - 1)
            };
            fill(mem, &self.blocks, &mut self.cols, left, from..=to, dt, span.total);
            filled = Some(from..=to);
            self.right = right;
            changed = Changed::Scroll;
        }
        for r in mem.range(self.seen, span.total) {
            let k = slot(r.t_ns, dt);
            if (left..=right).contains(&k) && !filled.as_ref().is_some_and(|f| f.contains(&k)) {
                self.cols[(k - left) as usize].add(&r);
                if changed == Changed::None {
                    changed = Changed::Live;
                }
            }
        }
        self.seen = span.total;
        changed
    }

    /// Forgets the columns: the next update builds them anew.
    pub fn invalidate(&mut self) {
        self.built = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::ConfigKey;

    const S: f64 = 1e9;

    fn reading(seq: u64, t: f64, value: f64, status: Status) -> Reading {
        Reading {
            seq,
            t_ns: (t * S) as u64,
            aperture_ns: 0,
            n: 1,
            cfg: ConfigKey(0),
            value,
            status,
            aux: None,
            power: None,
        }
    }

    /// The same readings: every field alike, the sum but for its rounding (blocks add up in another order).
    fn same(a: &Column, b: &Column) -> bool {
        let sum = (a.sum - b.sum).abs() <= 1e-12 * a.sum.abs().max(b.sum.abs()).max(1.0) * f64::from(a.n.max(1));
        Column { sum: 0.0, ..*a } == Column { sum: 0.0, ..*b } && sum
    }

    fn same_all(a: &[Column], b: &[Column]) -> Option<usize> {
        if a.len() != b.len() {
            return Some(a.len().min(b.len()));
        }
        (0..a.len()).find(|&i| !same(&a[i], &b[i]))
    }

    /// A noisy, spiky series at irregular times, with overloads and gaps.
    fn series(mem: &Memory) -> Vec<Reading> {
        let mut seed = 99u32;
        let mut t = 0.0;
        (0..5000u64)
            .map(|i| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                t += 0.01 + (seed >> 24) as f64 / 255.0 * 0.2;
                let spike = if i.is_multiple_of(777) { 50.0 } else { 0.0 };
                let status = if i.is_multiple_of(1013) {
                    Status::OVERLOAD
                } else if i.is_multiple_of(907) {
                    Status::GAP
                } else if i.is_multiple_of(331) {
                    Status::GAP | Status::RANGE_SET
                } else {
                    Status::NONE
                };
                let r = reading(i, t, ((seed >> 8) % 1000) as f64 / 100.0 + spike, status);
                mem.push(&r);
                r
            })
            .collect()
    }

    #[test]
    fn columns_equal_brute_force_m4() {
        let mem = Memory::new(8192);
        let all = series(&mem);
        for dt in [0.05, 0.37, 2.0, 30.0] {
            let n = 200;
            let right = slot(all.last().unwrap().t_ns, dt);
            let mut cols = Vec::new();
            build(&mem, right, dt, n, &mut cols);
            let left = right - n as i64 + 1;
            for (i, c) in cols.iter().enumerate() {
                let k = left + i as i64;
                let inside: Vec<&Reading> = all.iter().filter(|r| slot(r.t_ns, dt) == k).collect();
                let vals: Vec<f64> = inside.iter().filter(|r| r.is_measurement()).map(|r| r.value).collect();
                assert_eq!(c.n as usize, vals.len(), "dt {dt} column {i}");
                if let (Some(&first), Some(&last)) = (vals.first(), vals.last()) {
                    assert_eq!((c.first, c.last), (first, last));
                    assert_eq!(c.min, vals.iter().cloned().fold(f64::INFINITY, f64::min));
                    assert_eq!(c.max, vals.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                    let mean = vals.iter().sum::<f64>() / vals.len() as f64;
                    assert!((c.mean().unwrap() - mean).abs() < 1e-9);
                }
                assert_eq!(c.ol, inside.iter().any(|r| r.status.contains(Status::OVERLOAD)));
                let breaks = |r: &Reading| {
                    r.status.contains(Status::NO_SIGNAL) || r.status.contains(Status::GAP | Status::RANGE_SET)
                };
                assert_eq!(c.gap, inside.iter().any(|r| breaks(r)));
                // since the last range set by hand in the slot: all of its readings where there was none
                let set = inside.iter().rposition(|r| r.status.contains(Status::RANGE_SET));
                let since: Vec<f64> =
                    inside[set.unwrap_or(0)..].iter().filter(|r| r.is_measurement()).map(|r| r.value).collect();
                assert_eq!((c.range_set, c.since as usize), (set.is_some(), since.len()), "dt {dt} column {i}");
                if !since.is_empty() {
                    assert_eq!(c.since_min, since.iter().cloned().fold(f64::INFINITY, f64::min));
                    assert_eq!(c.since_max, since.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                }
            }
            // and over the chart: the readings since the last one on show
            let last = all
                .iter()
                .rposition(|r| r.status.contains(Status::RANGE_SET) && (left..=right).contains(&slot(r.t_ns, dt)));
            let from = last.map_or(left, |i| slot(all[i].t_ns, dt));
            let shown: Vec<f64> = all[last.unwrap_or(0)..]
                .iter()
                .filter(|r| r.is_measurement() && (from..=right).contains(&slot(r.t_ns, dt)))
                .map(|r| r.value)
                .collect();
            let ends = shown
                .iter()
                .fold(None, |a: Option<(f64, f64)>, &v| Some(a.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v)))));
            assert_eq!(since_range_set(&cols), (ends, last.map(|_| (from - left) as usize)), "dt {dt}");
        }
    }

    #[test]
    fn a_scale_starts_over_at_a_range_set_by_hand() {
        // a thousand volts' range on an open input scatters by millivolts; the range picked next reads microvolts
        let mem = Memory::new(64);
        for (i, v) in [0.02, -0.03, 0.01].into_iter().enumerate() {
            mem.push(&reading(i as u64, i as f64, v, Status::NONE));
        }
        mem.push(&reading(3, 3.2, 2e-6, Status::GAP | Status::RANGE_SET));
        mem.push(&reading(4, 3.4, -1e-6, Status::NONE));
        mem.push(&reading(5, 5.0, 3e-6, Status::NONE));
        let mut cols = Vec::new();
        // a column a reading: the one it was set in, and those after
        build(&mem, 5, 1.0, 8, &mut cols);
        assert_eq!(since_range_set(&cols), (Some((-1e-6, 3e-6)), Some(5)));
        // columns of four seconds: the range was set in the middle of one, whose earlier readings do not count
        build(&mem, 1, 4.0, 8, &mut cols);
        assert_eq!((cols[6].min, cols[6].max), (-0.03, 0.02), "the column draws all it holds");
        assert_eq!(since_range_set(&cols), (Some((-1e-6, 3e-6)), Some(6)));
        // none on show (the chart looks back before it): every reading counts
        build(&mem, 2, 1.0, 3, &mut cols);
        assert_eq!(since_range_set(&cols), (Some((-0.03, 0.02)), None));
        // set, and nothing but an overload since: no reading to go by yet
        mem.push(&reading(6, 6.0, f64::INFINITY, Status::OVERLOAD | Status::GAP | Status::RANGE_SET));
        build(&mem, 6, 1.0, 8, &mut cols);
        assert_eq!(since_range_set(&cols), (None, Some(7)));
    }

    #[test]
    fn a_spike_between_samples_is_in_its_column_at_every_dt() {
        let mem = Memory::new(65_536);
        for i in 0..36_000u64 {
            let v = if i == 12_345 { 9.0 } else { 1.0 };
            mem.push(&reading(i, i as f64 * 0.1, v, Status::NONE));
        }
        for dt in [0.1, 1.0, 6.0, 60.0] {
            let n = 596;
            let right = slot((3599.9 * S) as u64, dt);
            let mut cols = Vec::new();
            build(&mem, right, dt, n, &mut cols);
            let at = cols.iter().filter(|c| c.max == 9.0).count();
            let shown = slot((1234.5 * S) as u64, dt) > right - n as i64;
            assert_eq!(at, usize::from(shown), "dt {dt}");
        }
    }

    #[test]
    fn a_reading_never_changes_column_as_time_passes() {
        let mem = Memory::new(4096);
        let mut cols = Columns::default();
        let dt = 0.1;
        let mut t = 0.0;
        for i in 0..2000u64 {
            t += 0.033;
            mem.push(&reading(i, t, (i % 17) as f64, Status::NONE));
            let right = slot((t * S) as u64, dt);
            cols.update(&mem, right, dt, 300);
            let mut fresh = Vec::new();
            build(&mem, right, dt, 300, &mut fresh);
            assert_eq!(cols.cols, fresh, "the incremental columns are the ones built anew, at reading {i}");
        }
    }

    #[test]
    fn a_paused_chart_dragged_toward_now_keeps_its_readings() {
        // the look back, dragged one column at a time toward the present and away again: always every reading
        let mem = Memory::new(4096);
        for i in 0..1000u64 {
            mem.push(&reading(i, i as f64 * 0.1, (i % 7) as f64, Status::NONE));
        }
        let (dt, n) = (0.5, 40);
        let mut cols = Columns::default();
        let mut right = 60;
        cols.update(&mem, right, dt, n);
        for step in 0..240 {
            right += if step < 120 { 1 } else { -1 };
            assert_eq!(cols.update(&mem, right, dt, n), Changed::Scroll);
            let mut fresh = Vec::new();
            build(&mem, right, dt, n, &mut fresh);
            assert_eq!(cols.cols, fresh, "step {step}, right {right}");
        }
    }

    #[test]
    fn pans_both_ways_while_readings_arrive_equal_a_fresh_build() {
        let mem = Memory::new(65_536);
        let mut cols = Columns::default();
        let (dt, n) = (0.25, 150);
        let mut seed = 7u32;
        let mut rand = move || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            seed >> 8
        };
        let (mut t, mut seq) = (0.0, 0u64);
        let push = |mem: &Memory, t: &mut f64, seq: &mut u64, k: u32| {
            *t += 0.02 + (k % 100) as f64 / 1000.0;
            let status = if k.is_multiple_of(97) { Status::OVERLOAD } else { Status::NONE };
            mem.push(&reading(*seq, *t, (k % 1000) as f64 / 10.0, status));
            *seq += 1;
        };
        for _ in 0..20_000 {
            let k = rand();
            push(&mem, &mut t, &mut seq, k);
        }
        let mut right = slot((t * S) as u64, dt);
        for step in 0..3000 {
            let k = rand();
            // a drag of up to 40 columns either way, a jump past the chart now and then, readings arriving at times
            let dx = if k % 50 == 0 { 400 } else { (k % 81) as i64 - 40 };
            let newest = slot((t * S) as u64, dt);
            right = (right + if k % 2 == 0 { dx } else { -dx }).clamp(n as i64, newest);
            if k % 3 == 0 {
                for j in 0..(k % 9) {
                    push(&mem, &mut t, &mut seq, k.wrapping_add(j));
                }
            }
            cols.update(&mem, right, dt, n);
            let mut fresh = Vec::new();
            build(&mem, right, dt, n, &mut fresh);
            assert_eq!(same_all(&cols.cols, &fresh), None, "step {step}, right {right}");
        }
    }

    #[test]
    fn a_column_of_blocks_is_the_column_of_its_readings() {
        // readings with every mark (overloads, gaps, ranges set by hand) at irregular times; columns over any stretch
        // of them, from a reading to a whole level's block and past it
        let mem = Memory::new(1 << 16);
        let all = series(&mem);
        let mut blocks = Blocks::default();
        blocks.update(&mem);
        let mut seed = 5u64;
        for _ in 0..2000 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let s0 = (seed >> 33) % all.len() as u64;
            let len = match (seed >> 20) % 4 {
                0 => (seed >> 40) % 20,
                1 => (seed >> 40) % 300,
                2 => (seed >> 40) % 5000,
                _ => 4096 + 16,
            };
            let s1 = (s0 + len).min(all.len() as u64);
            let mut raw = Column::default();
            for r in &all[s0 as usize..s1 as usize] {
                raw.add(r);
            }
            assert!(same(&blocks.column(&mem, s0, s1), &raw), "{s0}..{s1}");
        }
    }

    #[test]
    fn spans_of_a_long_history_built_from_blocks_equal_its_readings() {
        // 300 000 readings, in stretches of quiet and of wide swings, at every width of column a chart has
        let mem = Memory::new(1 << 19);
        let mut seed = 11u64;
        let mut t = 0.0;
        for i in 0..300_000u64 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            t += 0.025 + ((seed >> 50) % 7) as f64 * 0.001;
            let wide = (i / 20_000) % 2 == 1;
            let v = 0.05 + ((seed >> 30) % 1000) as f64 * if wide { 1e-3 } else { 1e-7 };
            let status = if i % 50_021 == 0 {
                Status::GAP | Status::RANGE_SET
            } else if i % 9_973 == 0 {
                Status::OVERLOAD
            } else {
                Status::NONE
            };
            mem.push(&reading(i, t, v, status));
        }
        let newest = (t * S) as u64;
        for dt in [10.0 / 860.0, 60.0 / 860.0, 600.0 / 860.0, 3600.0 / 860.0, 14400.0 / 860.0, 10.0] {
            for back in [0i64, 300, 2000] {
                let right = slot(newest, dt) - back;
                let mut cols = Columns::default();
                cols.update(&mem, right, dt, 860);
                let mut fresh = Vec::new();
                build(&mem, right, dt, 860, &mut fresh);
                assert_eq!(same_all(&cols.cols, &fresh), None, "dt {dt}, {back} back");
            }
        }
    }

    #[test]
    fn blocks_let_go_of_what_the_ring_overwrote_and_start_over_at_a_clear() {
        let mem = Memory::new(4096);
        let mut cols = Columns::default();
        let push = |from: u64, to: u64| {
            for i in from..to {
                mem.push(&reading(i, i as f64 * 0.01, (i % 17) as f64, Status::NONE));
            }
        };
        push(0, 3000);
        cols.update(&mem, slot(2999 * 10_000_000, 0.5), 0.5, 40);
        // the ring laps the blocks' first readings, readings at a time
        for k in 0..20 {
            push(3000 + k * 500, 3500 + k * 500);
            let right = slot((3499 + k * 500) * 10_000_000, 0.5);
            cols.update(&mem, right, 0.5, 40);
            let mut fresh = Vec::new();
            build(&mem, right, 0.5, 40, &mut fresh);
            assert_eq!(same_all(&cols.cols, &fresh), None, "lap {k}");
        }
        // a clear: the blocks start over with the new segment
        mem.clear();
        push(13_000, 13_100);
        let right = slot(13_099 * 10_000_000, 0.5);
        cols.update(&mem, right, 0.5, 40);
        let mut fresh = Vec::new();
        build(&mem, right, 0.5, 40, &mut fresh);
        assert_eq!(same_all(&cols.cols, &fresh), None, "after a clear");
        assert_eq!(cols.cols.iter().map(|c| c.n).sum::<u32>(), 100);
    }

    #[test]
    fn columns_say_what_changed() {
        let mem = Memory::new(64);
        let mut cols = Columns::default();
        mem.push(&reading(0, 0.05, 1.0, Status::NONE));
        assert_eq!(cols.update(&mem, 0, 0.1, 10), Changed::Scroll, "the first build");
        assert_eq!(cols.update(&mem, 0, 0.1, 10), Changed::None);
        mem.push(&reading(1, 0.07, 2.0, Status::NONE));
        assert_eq!(cols.update(&mem, 0, 0.1, 10), Changed::Live);
        assert_eq!(cols.update(&mem, 1, 0.1, 10), Changed::Scroll, "time passed a slot");
        mem.clear();
        assert_eq!(cols.update(&mem, 1, 0.1, 10), Changed::Scroll, "a clear builds anew");
        assert!(cols.cols.iter().all(Column::is_empty));
    }

    #[test]
    fn a_ring_that_laps_the_chart_builds_it_anew() {
        let mem = Memory::new(16);
        let mut cols = Columns::default();
        mem.push(&reading(0, 0.0, 1.0, Status::NONE));
        cols.update(&mem, 0, 1.0, 4);
        for i in 1..40u64 {
            mem.push(&reading(i, i as f64 * 0.01, 2.0, Status::NONE));
        }
        assert_eq!(cols.update(&mem, 0, 1.0, 4), Changed::Scroll, "readings it missed are gone: start over");
        assert_eq!(cols.cols[3].n, 16, "the ring's 16 newest");
    }
}
