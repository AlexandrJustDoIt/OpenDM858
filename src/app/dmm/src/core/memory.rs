// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The reading memory: a preallocated ring of the newest readings that one writer fills and any number of readers
//! read without locks.
//!
//! Each slot is four atomic words under a sequence lock whose version encodes the number of the reading it holds, so
//! a reader asking for reading `seq` gets it whole, or learns that it is gone (overwritten) or not there yet - never a
//! torn mix of two readings. A slot keeps every field of a reading but `aux`, which only the newest reading needs (the
//! snapshot carries it). [`Memory::clear`] starts a new segment: the readings before it are gone for readers, and
//! the generation tells a reader that keeps anything from them (a chart's columns) to start over.
//!
//! The configurations the readings were taken in are kept with them, appended as they appear.

use std::sync::atomic::{fence, AtomicU64, Ordering};
use std::sync::RwLock;

use super::config::{ConfigKey, ConfigTable, MeasConfig};
use super::reading::{Reading, Status};

/// The readings the meter keeps: 32 MiB of slots, more than seven hours at the fastest rate.
pub const CAPACITY: usize = 1 << 20;

/// A slot: `[version | n << 32, t_ns, value bits, status | cfg << 16 | aperture_us << 32]`.
struct Slot([AtomicU64; 4]);

impl Slot {
    fn new() -> Self {
        Self([AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)])
    }
}

/// The version of a slot that holds reading `seq` (even); one less while it is written.
fn version(seq: u64) -> u32 {
    (seq as u32).wrapping_mul(2).wrapping_add(2)
}

/// What a reader saw of the memory: readings `first..total` are there, unless overwritten while it reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub first: u64,
    pub total: u64,
    pub generation: u64,
}

impl Span {
    pub fn len(&self) -> u64 {
        self.total - self.first
    }

    pub fn is_empty(&self) -> bool {
        self.total == self.first
    }
}

/// The reading memory: a ring of the newest readings, one writer and lock-free readers (see the module).
pub struct Memory {
    slots: Box<[Slot]>,
    mask: u64,
    /// readings written, ever: the next reading's number
    total: AtomicU64,
    /// the first reading of the segment
    first: AtomicU64,
    generation: AtomicU64,
    configs: RwLock<Vec<MeasConfig>>,
}

impl Memory {
    /// A memory of `capacity` slots (a power of two), allocated now.
    pub fn new(capacity: usize) -> Self {
        assert!(capacity.is_power_of_two());
        Self {
            slots: (0..capacity).map(|_| Slot::new()).collect(),
            mask: capacity as u64 - 1,
            total: AtomicU64::new(0),
            first: AtomicU64::new(0),
            generation: AtomicU64::new(0),
            configs: RwLock::new(Vec::new()),
        }
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// The readings there now.
    pub fn span(&self) -> Span {
        let total = self.total.load(Ordering::Acquire);
        let first = self.first.load(Ordering::Acquire).max(total.saturating_sub(self.slots.len() as u64));
        Span { first: first.min(total), total, generation: self.generation.load(Ordering::Acquire) }
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Writes the next reading (the writer only): its number continues the memory's.
    pub fn push(&self, r: &Reading) {
        let total = self.total.load(Ordering::Relaxed);
        debug_assert_eq!(r.seq, total, "readings come in order, without gaps");
        let seq = r.seq.max(total);
        let s = &self.slots[(seq & self.mask) as usize].0;
        let v = version(seq);
        s[0].store(u64::from(v.wrapping_sub(1)), Ordering::Relaxed);
        fence(Ordering::Release);
        let aperture_us = (r.aperture_ns.saturating_add(500) / 1000).min(u64::from(u32::MAX));
        s[1].store(r.t_ns, Ordering::Relaxed);
        s[2].store(r.value.to_bits(), Ordering::Relaxed);
        // the status' low half beside the configuration and the aperture, its high half over the count
        let status = r.status.bits();
        s[3].store(u64::from(status & 0xffff) | u64::from(r.cfg.0) << 16 | aperture_us << 32, Ordering::Relaxed);
        s[0].store(u64::from(v) | u64::from(r.n) << 32 | u64::from(status >> 16) << 48, Ordering::Release);
        self.total.store(seq + 1, Ordering::Release);
    }

    /// Reading `seq`: `None` when it is not there (before the segment, overwritten, or not written yet).
    pub fn get(&self, seq: u64) -> Option<Reading> {
        let span = self.span();
        if seq < span.first || seq >= span.total {
            return None;
        }
        let s = &self.slots[(seq & self.mask) as usize].0;
        let a = s[0].load(Ordering::Acquire);
        if a as u32 != version(seq) {
            return None;
        }
        let t = s[1].load(Ordering::Relaxed);
        let value = s[2].load(Ordering::Relaxed);
        let packed = s[3].load(Ordering::Relaxed);
        fence(Ordering::Acquire);
        if s[0].load(Ordering::Relaxed) != a {
            // the writer took the slot meanwhile: it holds a newer reading now
            return None;
        }
        Some(Reading {
            seq,
            t_ns: t,
            aperture_ns: (packed >> 32) * 1000,
            n: (a >> 32) as u16,
            cfg: ConfigKey((packed >> 16) as u16),
            value: f64::from_bits(value),
            status: Status::from_bits(u32::from(packed as u16) | ((a >> 48) as u32) << 16),
            aux: None,
            power: None,
        })
    }

    /// The first reading there that began at `t_ns` or later (the span's total when none did).
    pub fn seek(&self, t_ns: u64) -> u64 {
        let span = self.span();
        let (mut lo, mut hi) = (span.first, span.total);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            // a reading gone meanwhile was older still
            match self.get(mid) {
                Some(r) if r.t_ns >= t_ns => hi = mid,
                _ => lo = mid + 1,
            }
        }
        lo
    }

    /// The readings `from..to` that are there, in order.
    pub fn range(&self, from: u64, to: u64) -> impl Iterator<Item = Reading> + '_ {
        (from..to).filter_map(move |s| self.get(s))
    }

    /// Starts a new segment (the writer only): the readings so far are gone for readers.
    pub fn clear(&self) {
        self.first.store(self.total.load(Ordering::Relaxed), Ordering::Release);
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Takes on the configurations of `table` not kept yet (the writer only).
    pub fn sync_configs(&self, table: &ConfigTable) {
        let known = self.configs.read().map(|c| c.len()).unwrap_or(0);
        if table.len() > known {
            if let Ok(mut c) = self.configs.write() {
                for k in c.len()..table.len() {
                    c.push(*table.get(ConfigKey(k as u16)).expect("the table holds it"));
                }
            }
        }
    }

    /// The configuration a reading was taken in.
    pub fn config(&self, key: ConfigKey) -> Option<MeasConfig> {
        self.configs.read().ok()?.get(key.0 as usize).copied()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn reading(seq: u64) -> Reading {
        Reading {
            seq,
            t_ns: seq * 1_000_000,
            aperture_ns: 100_000_000,
            n: 16,
            cfg: ConfigKey((seq % 7) as u16),
            value: seq as f64 * 0.5,
            status: if seq.is_multiple_of(5) { Status::GAP } else { Status::NONE },
            aux: Some(1.0),
            power: None,
        }
    }

    #[test]
    fn a_reading_comes_back_as_it_went_in() {
        let m = Memory::new(16);
        for s in 0..10 {
            m.push(&reading(s));
        }
        for s in 0..10 {
            assert_eq!(m.get(s), Some(Reading { aux: None, ..reading(s) }));
        }
        assert_eq!(m.get(10), None, "not written yet");
        assert_eq!(m.span(), Span { first: 0, total: 10, generation: 0 });
    }

    /// The status' high half (SENSE_OPEN, past the 16 bits beside the configuration) comes back, the count and the
    /// configuration with it.
    #[test]
    fn a_status_past_sixteen_bits_comes_back() {
        let m = Memory::new(16);
        let r = Reading { status: Status::SENSE_OPEN | Status::OVERLOAD | Status::GAP, n: 65_535, ..reading(0) };
        m.push(&r);
        assert_eq!(m.get(0), Some(Reading { aux: None, ..r }));
    }

    #[test]
    fn overwritten_slots_read_as_gone() {
        let m = Memory::new(8);
        for s in 0..20 {
            m.push(&reading(s));
        }
        assert_eq!(m.span().first, 12);
        assert_eq!(m.get(11), None);
        assert_eq!(m.get(12).unwrap().seq, 12);
        assert_eq!(m.range(0, 20).count(), 8);
    }

    #[test]
    fn a_clear_starts_a_segment() {
        let m = Memory::new(16);
        for s in 0..5 {
            m.push(&reading(s));
        }
        m.clear();
        assert_eq!(m.get(3), None);
        assert!(m.span().is_empty());
        assert_eq!(m.generation(), 1);
        m.push(&reading(5));
        assert_eq!(m.span(), Span { first: 5, total: 6, generation: 1 });
    }

    #[test]
    fn seek_finds_a_time() {
        let m = Memory::new(64);
        for s in 0..40 {
            m.push(&reading(s));
        }
        assert_eq!(m.seek(0), 0);
        assert_eq!(m.seek(17_000_000), 17);
        assert_eq!(m.seek(17_500_000), 18);
        assert_eq!(m.seek(u64::MAX), 40);
    }

    #[test]
    fn one_writer_and_three_readers_never_tear() {
        // a small ring so the writer laps the readers all the time
        let m = Arc::new(Memory::new(64));
        let n = 200_000u64;
        let readers: Vec<_> = (0..3)
            .map(|k| {
                let m = Arc::clone(&m);
                std::thread::spawn(move || {
                    let (mut whole, mut gone) = (0u64, 0u64);
                    let mut x = 0x9e37_79b9u64 + k;
                    // (and until one whole: a reader started late on a busy machine finds the writer done, and the
                    // ring holding its last readings)
                    while m.span().total < n || whole == 0 {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        let span = m.span();
                        let s = span.first + x % (span.len().max(1) + 8);
                        match m.get(s) {
                            Some(r) => {
                                // every field from the same reading
                                assert_eq!(r, Reading { aux: None, ..reading(s) });
                                whole += 1;
                            }
                            None => gone += 1,
                        }
                    }
                    (whole, gone)
                })
            })
            .collect();
        for s in 0..n {
            m.push(&reading(s));
        }
        for r in readers {
            let (whole, _) = r.join().unwrap();
            assert!(whole > 0);
        }
    }
}
