// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

use std::cell::Cell;
use std::rc::Rc;

use super::polled::Fixed;
use super::*;
use crate::dm858::frontend::{RawReading, WireRate};
use crate::dm858::sensor::SensorType;

const MS: u64 = 1_000_000;
const US: u64 = 1_000;

/// A transfer samples the chip this long after it starts, and is over this long after it starts (as on the meter:
/// some 100 us for two). A result landing while `INTF` is sampled-to-over is cleared unseen.
const SAMPLE_AT: u64 = 30 * US;
const READ_DONE: u64 = 50 * US;

/// A chip converting every `period` from `phase` on.
struct Chip {
    period: u64,
    phase: u64,
}

impl Chip {
    /// How many conversions ended by `t`.
    fn ended(&self, t: u64) -> u64 {
        if t < self.phase {
            0
        } else {
            (t - self.phase) / self.period + 1
        }
    }

    fn end_of(&self, index: u64) -> u64 {
        self.phase + index * self.period
    }
}

/// A deterministic generator for the looks' lateness.
struct Rand(u64);

impl Rand {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[derive(Default, Debug)]
struct Run {
    looks: u64,
    seen: u64,
    /// conversions never handed over (a stall's), by the indices' jumps, and when the last was lost
    jumps: u64,
    last_jump_at: u64,
    /// the worst distance of a stated end after the true one
    worst_end: u64,
    /// phases lost
    lost_phases: u64,
    /// the pacer's span at the end: its anchor and latest bracket
    span: Option<(Bracket, Bracket)>,
}

/// How a run looks: the table's period, the chip, how long, the lateness of a look, one look in `stall_every`
/// stalled by up to `stall`, the generator's seed, and whether every code is the same (a saturated input).
struct Setup {
    nominal: u64,
    chip: Chip,
    seconds: u64,
    jitter: u64,
    stall_every: u64,
    stall: u64,
    seed: u64,
    steady: bool,
}

/// One look at `t`, its reads held up by `held` before they start, done the way the converter does it: what it read,
/// the sample, and the conversion whose result its data holds. `last_intf` is when the last `INTF` read was over.
fn look_at(p: &Pacer, chip: &Chip, t: u64, held: u64, last_intf: &mut u64) -> (Sample, u64) {
    let kind = p.kind(t);
    let mut at = t + held;
    let read_data = |at: &mut u64| {
        let data = chip.ended(*at + SAMPLE_AT).saturating_sub(1);
        *at += READ_DONE;
        (data, *at)
    };
    let read_intf = |at: &mut u64, last_intf: &mut u64| {
        let set = chip.ended(*at + SAMPLE_AT) > chip.ended(*last_intf);
        *at += READ_DONE;
        *last_intf = *at;
        (set, *at)
    };
    let (mut data, mut t_data, mut read) = (0, t, false);
    if kind == Kind::Take {
        (data, t_data) = read_data(&mut at);
        read = true;
    }
    let (set, t_intf) = read_intf(&mut at, last_intf);
    if kind == Kind::Scan && set {
        (data, t_data) = read_data(&mut at);
        read = true;
    }
    (Sample { kind, t0: t, t_intf, t_data, set, data: read, fresh: false }, data)
}

/// Looks as the core would: at the pacer's due time, late by up to `jitter`; - once the phase is found, after the
/// first 100 ms - one look in `stall_every` stalled; and one in fifty with its reads held up 2-5 ms by the kernel, as
/// on the meter. A result landing while `INTF` is read is cleared unseen. Every conversion handed over is the one its
/// data came from, by index - after a lost phase, counted by time, a later index at most - and none twice.
fn run(s: Setup) -> Run {
    let Setup { nominal, chip, seconds, jitter, stall_every, stall, seed, steady } = s;
    let mut rand = Rand(seed);
    let mut p = Pacer::new(nominal, 0);
    let mut r = Run::default();
    let (mut t, mut last_intf, mut last_index, mut last_data) = (0u64, 0u64, None::<u64>, None::<u64>);
    while t < seconds * 1_000 * MS {
        t = p.due().max(t) + rand.next() % (jitter + 1);
        if stall_every > 0 && t > 100 * MS && rand.next().is_multiple_of(stall_every) {
            t += stall / 2 + rand.next() % (stall / 2 + 1);
        }
        let held = if rand.next().is_multiple_of(50) { 2 * MS + rand.next() % (3 * MS) } else { 0 };
        r.looks += 1;
        let (mut sample, data) = look_at(&p, &chip, t, held, &mut last_intf);
        sample.fresh = sample.data && !steady && last_data != Some(data);
        let look = p.look(sample);
        r.lost_phases = p.stats[5];
        let Some(seen) = look else { continue };
        assert!(sample.data, "a conversion handed over without its data read");
        assert!(seen.index >= data, "found at {t}: {} for {data}: a loss went uncounted", seen.index);
        assert!(
            seen.index <= data + r.lost_phases,
            "found at {t}: {} for {data}, {} phases lost",
            seen.index,
            r.lost_phases
        );
        if let Some(i) = last_index {
            assert!(seen.index > i, "{} after {i}: handed over twice", seen.index);
            r.jumps += seen.index - i - 1;
            if seen.index > i + 1 {
                r.last_jump_at = t;
            }
        }
        last_index = Some(seen.index);
        last_data = Some(data);
        r.seen += 1;
        assert!(seen.t_end + 1 >= chip.end_of(data), "the end is stated no earlier than it was");
        r.worst_end = r.worst_end.max(seen.t_end.saturating_sub(chip.end_of(data)));
    }
    r.span = p.span();
    r
}

fn dcv(seconds: u64, stall_every: u64, stall: u64, seed: u64, steady: bool) -> Setup {
    let chip = Chip { period: 6_250 * US, phase: 777 * US };
    Setup { nominal: 6_250 * US, chip, seconds, jitter: 200 * US, stall_every, stall, seed, steady }
}

/// A steady input loses a conversion when a probe's read clears its bit unseen (its data cannot show it). The test's
/// chip clears whatever lands in 20 us of each `INTF` read - the meter's, some 1.6 us (one in sixty of a 94 us read) -
/// and a probe reads inside a bracket of a few hundred microseconds: here about one probe in twenty meets its
/// result, some 0.3 % of the conversions; on the meter a tenth of that. Counted, never handed over twice.
fn rare(r: &Run) -> bool {
    r.jumps * 200 <= r.seen
}

#[test]
fn a_conversion_costs_one_look() {
    // DCV: 6.25 ms, the core waking up to 0.2 ms late; changing codes lose nothing, steady ones next to nothing
    for seed in 1..=8 {
        let r = run(dcv(10, 0, 0, seed, false));
        assert!(r.seen > 1590, "{r:?}");
        assert_eq!((r.jumps, r.lost_phases), (0, 0), "{r:?}");
        let r = run(dcv(10, 0, 0, seed, true));
        assert!(rare(&r) && r.lost_phases == 0, "{r:?}");
        assert!(r.looks as f64 / r.seen as f64 <= 1.1, "{} looks for {} conversions", r.looks, r.seen);
        assert!(r.worst_end <= 1_000 * US, "{r:?}");
    }
}

#[test]
fn stalls_lose_conversions_and_the_index_counts_them() {
    for seed in 1..=32 {
        // one look in 50 stalled 15-30 ms: two to five conversions in one bit
        for steady in [false, true] {
            let r = run(dcv(10, 50, 30 * MS, seed, steady));
            assert!(r.jumps > 0, "{r:?}");
            assert_eq!(r.lost_phases, 0, "a stall loses conversions, not the phase: {r:?}");
        }
    }
}

#[test]
fn the_meters_wake_up_lateness() {
    // DCV and continuity (6.25 ms): the core waking up to 0.4 ms late, and one look in 40 1-2.5 ms late, as on the
    // meter
    for seed in 1..=8 {
        let chip = Chip { period: 6_250 * US, phase: 300 * US };
        let r = run(Setup {
            nominal: 6_250 * US,
            chip,
            seconds: 4,
            jitter: 400 * US,
            stall_every: 40,
            stall: 2_500 * US,
            seed,
            steady: false,
        });
        assert!(r.seen > 630, "{r:?}");
        // a look 2.5 ms late is still in the gap, one held up 5 ms too - both at once are not: the data cannot be
        // placed, and that conversion is lost (counted)
        assert!(r.jumps * 300 <= r.seen && r.lost_phases == 0, "{r:?}");
        assert!(r.looks as f64 / r.seen as f64 <= 1.2, "{r:?}");
    }
}

#[test]
fn late_looks_before_the_period_is_measured_do_not_lock_it_up() {
    // as on the meter right after a configure, the period still the table's +-5 %: every look held up 3-6 ms for a
    // while (the CPU's clock switching), then on time again - it must take conversions again
    for seed in 1..=8 {
        let chip = Chip { period: 6_250 * US, phase: 500 * US };
        let mut rand = Rand(seed);
        let mut p = Pacer::new(6_250 * US, 0);
        let (mut t, mut last_intf, mut taken_late) = (0u64, 0u64, 0u64);
        while t < 2_000 * MS {
            t = p.due().max(t) + rand.next() % (100 * US);
            let held = if (30 * MS..300 * MS).contains(&t) { 3 * MS + rand.next() % (3 * MS) } else { 0 };
            let (sample, _) = look_at(&p, &chip, t, held, &mut last_intf);
            if p.look(Sample { fresh: sample.data, ..sample }).is_some() && t > 1_000 * MS {
                taken_late += 1;
            }
        }
        assert!(taken_late > 150, "seed {seed}: {taken_late} taken in the last second");
    }
}

#[test]
fn a_chip_off_the_nominal_rate_is_followed() {
    // the chip's clock 0.5 % fast and slow (crystals are within 0.01 %), DC's 6.25 ms and AC's 53.3 ms
    for (nominal, ppm_fast) in [(6_250_000, 5_000i64), (6_250_000, -5_000), (53_333_333, 5_000), (53_333_333, -5_000)] {
        let period = (nominal as i64 - nominal as i64 * ppm_fast / 1_000_000) as u64;
        let chip = Chip { period, phase: 333 * US };
        let r = run(Setup {
            nominal,
            chip,
            seconds: 20,
            jitter: 100 * US,
            stall_every: 0,
            stall: 0,
            seed: 3,
            steady: false,
        });
        assert_eq!((r.jumps, r.lost_phases), (0, 0), "{nominal} ns {ppm_fast} ppm: {r:?}");
        assert!(r.looks as f64 / r.seen as f64 <= 1.2, "{nominal} ns {ppm_fast} ppm: {r:?}");
    }
}

#[test]
fn the_span_times_the_crystal_to_a_ppm_in_ten_minutes() {
    // DCV's 6.25 ms on a crystal 20 ppm fast: the anchor and the latest bracket, ten minutes apart, bound the period
    // within a ppm and hold the true one
    let nominal = 6_250_000u64;
    let chip = Chip { period: 6_249_875, phase: 333 * US };
    let r =
        run(Setup { nominal, chip, seconds: 600, jitter: 200 * US, stall_every: 0, stall: 0, seed: 11, steady: false });
    assert_eq!(r.lost_phases, 0, "{r:?}");
    let (a, b) = r.span.expect("a span after ten minutes");
    let n = (b.index - a.index) as f64;
    let (shortest, longest) = ((b.lo - a.hi) as f64 / n, (b.hi - a.lo) as f64 / n);
    assert!(shortest <= 6_249_875.0 && 6_249_875.0 <= longest, "{shortest} .. {longest}");
    let half_ppm = (longest - shortest) / 2.0 / nominal as f64 * 1e6;
    assert!(half_ppm < 1.0, "the span bounds the period to {half_ppm} ppm");
    let ppm = (nominal as f64 / ((shortest + longest) / 2.0) - 1.0) * 1e6;
    assert!((ppm - 20.0).abs() < 1.0, "the crystal measured {ppm} ppm fast");
}

#[test]
fn a_period_off_the_tables_is_measured() {
    // as the chopped rows on the meter: 25.80 ms where the running period says 25.78 (0.07 % off)
    let chip = Chip { period: 25_800 * US, phase: 100 * US };
    let r = run(Setup {
        nominal: 25_781_250,
        chip,
        seconds: 20,
        jitter: 300 * US,
        stall_every: 0,
        stall: 0,
        seed: 5,
        steady: false,
    });
    assert!(r.seen > 770, "{r:?}");
    assert_eq!((r.jumps, r.lost_phases), (0, 0), "{r:?}");
    assert!(r.looks as f64 / r.seen as f64 <= 1.2, "the period is measured: {r:?}");
}

#[test]
fn a_stall_before_the_phase_is_known_never_misses_a_loss() {
    for seed in 1..=16u64 {
        let chip = Chip { period: 6_250 * US, phase: (seed * 397 * US) % (6_250 * US) };
        let mut rand = Rand(seed);
        let mut p = Pacer::new(6_250 * US, 0);
        let (mut t, mut last_intf, mut ahead) = (0u64, 0u64, None::<u64>);
        // the first look stalled 15-30 ms: two to five conversions in one bit, the phase unknown
        let mut stall = 15 * MS + rand.next() % (15 * MS);
        while t < 500 * MS {
            t = p.due().max(t) + rand.next() % (100 * US) + std::mem::take(&mut stall);
            let (sample, newest) = look_at(&p, &chip, t, 0, &mut last_intf);
            if let Some(seen) = p.look(Sample { fresh: sample.data, ..sample }) {
                assert!(seen.index >= newest, "seed {seed}: {} found for {newest}: a loss went uncounted", seen.index);
                assert!(seen.index <= newest + 1, "seed {seed}: one too many at most");
                // once the phase is found, every index is off by what the stall's count was, no more
                let off = seen.index - newest;
                assert!(ahead.is_none_or(|a| a == off), "seed {seed}: {off} after {ahead:?}");
                ahead = Some(off);
            }
        }
    }
}

#[test]
fn continuity_at_the_chips_fastest_rate() {
    // continuity: AD1 over 256, a result every 1.5625 ms; the core waking up to 0.2 ms late, one look in fifty held up
    // 2-5 ms (a conversion or three lost, counted)
    for seed in 1..=8 {
        for steady in [false, true] {
            let chip = Chip { period: 1_562_500, phase: 333 * US };
            let r = run(Setup {
                nominal: 1_562_500,
                chip,
                seconds: 4,
                jitter: 200 * US,
                stall_every: 0,
                stall: 0,
                seed,
                steady,
            });
            // of 2560: what the held-up reads cost, about 5 %
            assert!(r.seen > 2350 && r.jumps * 16 <= r.seen && r.lost_phases == 0, "{r:?}");
            assert!(r.looks as f64 / r.seen as f64 <= 1.3, "{r:?}");
            assert!(r.worst_end <= 500 * US, "{r:?}");
        }
    }
}

/// Many seeds of everything at once: frequent short stalls and rare long ones, chips off the nominal rate.
#[test]
fn many_seeds_hold_the_rules() {
    for seed in 1..=50u64 {
        for (stall_every, stall) in [(20, 3 * MS), (200, 30 * MS)] {
            for steady in [false, true] {
                run(dcv(4, stall_every, stall, seed, steady));
            }
        }
        for ppm in [-5_000i64, 5_000] {
            for nominal in [1_562_500u64, 6_250_000, 53_333_333] {
                let period = (nominal as i64 - nominal as i64 * ppm / 1_000_000) as u64;
                let chip = Chip { period, phase: seed * 1_234 % period };
                run(Setup {
                    nominal,
                    chip,
                    seconds: 4,
                    jitter: 150 * US,
                    stall_every: 25,
                    stall: 4 * nominal,
                    seed,
                    steady: seed % 2 == 0,
                });
            }
        }
    }
}

#[test]
fn a_chip_that_stopped_hands_nothing_over() {
    // one conversion, then nothing: no bit ever again
    let mut p = Pacer::new(6_250 * US, 0);
    let mut t = 0;
    let (mut handed, mut looks) = (0, 0);
    while t < 1_000 * MS {
        t = p.due().max(t + 1);
        looks += 1;
        let first = handed == 0 && t > 3 * MS;
        let kind = p.kind(t);
        let read = kind == Kind::Take || first;
        let s = Sample { kind, t0: t, t_intf: t + 50 * US, t_data: t + 100 * US, set: first, data: read, fresh: first };
        if p.look(s).is_some() {
            handed += 1;
        }
    }
    assert_eq!(handed, 1);
    assert!(looks < 10_000, "{looks} looks in a second of nothing");
}

/// A front end with a chip behind it: the time comes from the test (`clock`), `INTF` is set by each conversion end
/// and cleared by a read, AD1 holds the newest conversion's index as its code (so a reading tells which conversion
/// it was), the RMS registers likewise.
struct Watched {
    cfg: Config,
    clock: Rc<Cell<u64>>,
    chip: Chip,
    last_intf: u64,
    /// a stale bit from before the configure
    stale: bool,
    reads: u64,
    /// a die probe: the reads it lasts, those left, and the temperature it finds
    probe_len: u32,
    probe_left: u32,
    die: Option<f64>,
}

impl FrontEnd for Watched {
    fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
        self.cfg = config;
        Ok(())
    }

    fn read(&mut self) -> Result<Option<RawReading>, FrontEndError> {
        self.reads += 1;
        if self.probe_left > 0 {
            self.probe_left -= 1;
            if self.probe_left == 0 {
                self.die = Some(33.0);
            }
            return Ok(None);
        }
        // a result every other read, as while a gate runs
        if !self.reads.is_multiple_of(2) {
            return Ok(None);
        }
        Ok(Some(RawReading {
            function: self.cfg.function,
            range: self.cfg.range,
            value: 50.0,
            overload: false,
            timestamp_ns: 0,
            aperture_ns: None,
            duty_pct: Some(50.0),
            internal_temp_c: None,
            peaks_over: false,
            peak: None,
            unsteady: false,
            extrapolated: false,
            under: false,
            count: None,
        }))
    }

    fn config(&self) -> Config {
        self.cfg
    }

    fn start_die_probe(&mut self) -> Result<bool, FrontEndError> {
        self.probe_left = self.probe_len;
        Ok(true)
    }

    fn probing(&self) -> bool {
        self.probe_left > 0
    }

    fn take_die(&mut self) -> Option<f64> {
        self.die.take()
    }

    fn read_regs(&mut self, addr: u8, out: &mut [u8]) -> Result<(), FrontEndError> {
        let t = self.clock.get();
        out.fill(0);
        if addr == INTF {
            let set = self.chip.ended(t) > self.chip.ended(self.last_intf) || std::mem::take(&mut self.stale);
            self.last_intf = t;
            let bit = if matches!(self.cfg.function, WireFunction::Acv | WireFunction::Aci) { RMSF } else { AD1F };
            out[0] = if set { bit | 0x02 } else { 0x02 };
        } else {
            let newest = self.chip.ended(t).saturating_sub(1) as u32;
            // AC's look begins with the low-pass mean's three bytes
            let at = if addr == 0x06 { 3 } else { 0 };
            out[at..at + 3].copy_from_slice(&newest.to_le_bytes()[..3]);
        }
        Ok(())
    }

    fn decode_block(&mut self, block: &AdRaw, _at_ns: u64) -> Result<Option<RawReading>, FrontEndError> {
        let at = if matches!(self.cfg.function, WireFunction::Acv | WireFunction::Aci) { 9 } else { 0 };
        let b = &block.bytes[at..at + 3];
        let code = b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16;
        Ok(Some(RawReading {
            function: self.cfg.function,
            range: self.cfg.range,
            value: code as f64,
            overload: false,
            timestamp_ns: 0,
            aperture_ns: None,
            duty_pct: None,
            internal_temp_c: None,
            peaks_over: false,
            peak: None,
            unsteady: false,
            extrapolated: false,
            under: false,
            count: None,
        }))
    }
}

fn config(function: WireFunction) -> Config {
    Config {
        function,
        range: 0,
        rate: WireRate::Medium,
        sensor: SensorType::TcK,
        chop: true,
        dcv_input: Default::default(),
        power_sense: false,
    }
}

fn watched(clock: &Rc<Cell<u64>>, period: u64) -> Native<Watched> {
    let chip = Chip { period, phase: 2 * MS };
    Native::new(Watched {
        cfg: config(WireFunction::Dcv),
        clock: clock.clone(),
        chip,
        last_intf: 0,
        stale: true,
        reads: 0,
        probe_len: 5,
        probe_left: 0,
        die: None,
    })
}

/// Polls from `from` until `until` as the core would, the clock at each look.
fn poll_until(n: &mut Native<Watched>, clock: &Rc<Cell<u64>>, from: u64, until: u64) -> Vec<Conversion> {
    let mut out = Vec::new();
    let mut t = from;
    while t < until {
        clock.set(t);
        match n.poll(t).unwrap() {
            Poll::New(c) => out.push(c),
            Poll::Pending { due_ns } => t = due_ns.max(t + 1) + 37 * US,
        }
    }
    out
}

#[test]
fn every_conversion_is_taken_once_with_its_own_data() {
    let clock = Rc::new(Cell::new(0));
    let mut n = watched(&clock, 6_250 * US);
    let c = n.configure(config(WireFunction::Dcv), 0).unwrap();
    // the chip's own timing, not the driver's read: it settles by time and discards
    assert_eq!(c.timing, timing::timing(&config(WireFunction::Dcv)));
    let got = poll_until(&mut n, &clock, 0, 1_000 * MS);
    assert!(got.len() >= 159, "{} conversions in a second", got.len());
    for (i, c) in got.iter().enumerate() {
        // the stale bit from before the configure was cleared by it: the first conversion is the chip's first
        assert_eq!((c.epoch, c.index), (1, i as u64));
        assert_eq!(c.value, i as f64, "conversion {i} carries its own code");
        assert_eq!(c.code, i as i64);
        assert_eq!(c.aperture_ns, 6_250 * US);
    }
    // the old read was never asked
    assert_eq!(n.inner().reads, 0);
}

#[test]
fn ac_is_watched_by_the_rms_converter() {
    let clock = Rc::new(Cell::new(0));
    let mut n = watched(&clock, 53_333_333);
    n.configure(config(WireFunction::Acv), 0).unwrap();
    let got = poll_until(&mut n, &clock, 0, 4_000 * MS);
    assert!((74..=76).contains(&got.len()), "{}", got.len());
    assert!(got.iter().enumerate().all(|(i, c)| c.value == i as f64));
}

#[test]
fn a_new_configuration_starts_a_new_epoch_from_index_0() {
    let clock = Rc::new(Cell::new(0));
    let mut n = watched(&clock, 6_250 * US);
    n.configure(config(WireFunction::Dcv), 0).unwrap();
    poll_until(&mut n, &clock, 0, 100 * MS);
    clock.set(100 * MS);
    let c = n.configure(config(WireFunction::Ohm2), 100 * MS).unwrap();
    assert_eq!(c.epoch, 2);
    let got = poll_until(&mut n, &clock, 100 * MS, 200 * MS);
    assert!(!got.is_empty());
    assert!(got.iter().all(|c| c.epoch == 2));
    assert_eq!(got[0].index, 0);
}

/// A die probe on a watched function: the watch stops while the driver's reads run it, looked at every 2 ms,
/// then starts over in the probe's epoch from index 0 - the core drops the table's discards and waits out no relays;
/// on a function the driver reads, its probe as there.
#[test]
fn a_die_probe_stops_the_watch_and_starts_it_over() {
    let clock = Rc::new(Cell::new(0));
    let mut n = watched(&clock, 6_250 * US);
    n.configure(config(WireFunction::Dcv), 0).unwrap();
    poll_until(&mut n, &clock, 0, 100 * MS);
    clock.set(100 * MS);
    let p = n.probe_die(100 * MS).unwrap().expect("a pause");
    assert_eq!(p.epoch, 2);
    assert_eq!(p.timing, Timing { settle_ns: 0, tail_ns: 0, ..timing::timing(&config(WireFunction::Dcv)) });
    let reads = n.inner().reads;
    assert_eq!(n.poll(100 * MS), Ok(Poll::Pending { due_ns: 100 * MS + PROBE_POLL_NS }), "nothing while it runs");
    assert_eq!(n.take_die(), None);
    let got = poll_until(&mut n, &clock, 102 * MS, 400 * MS);
    assert_eq!(n.inner().reads, reads + 5, "the probe's reads, and no other old read");
    assert_eq!(n.take_die(), Some(33.0));
    assert!(!got.is_empty() && got.iter().all(|c| c.epoch == 2));
    assert_eq!(got[0].index, 0);
    // watched again AFTER_PROBE_NS after the probe ended, on the chip's own timing: one a period
    assert!(got[0].t_end_ns >= 100 * MS + AFTER_PROBE_NS, "{}", got[0].t_end_ns);
    assert!((30..=33).contains(&got.len()), "{}", got.len());
    // a function the driver reads: its probe, in its reads
    n.configure(config(WireFunction::Freq), 300 * MS).unwrap();
    let q = n.probe_die(301 * MS).unwrap().expect("a pause");
    assert_eq!(q.epoch, 4);
}

#[test]
fn the_functions_not_watched_go_through_the_old_read() {
    let clock = Rc::new(Cell::new(0));
    let mut n = watched(&clock, 6_250 * US);
    n.configure(config(WireFunction::Freq), 0).unwrap();
    let got = poll_until(&mut n, &clock, 0, 50 * MS);
    assert!(got.len() > 1);
    assert_eq!(got.len() as u64, n.inner().reads / 2, "each result is a conversion, the same value or not");
    assert_eq!(got[0].aux, Some(50.0));
}

#[test]
fn a_front_end_that_cannot_be_watched_is_read_as_before() {
    // a driver without INTF (the fixed one): DCV goes through its read
    let mut fixed = Fixed::new();
    fixed.set_input(1.5);
    let mut n = Native::new(fixed);
    let c = n.configure(config(WireFunction::Dcv), 0).unwrap();
    assert_eq!((c.timing.settle_ns, c.timing.discard), (0, 1), "the driver settles by itself");
    assert!(matches!(n.poll(0), Ok(Poll::New(_))));
}
