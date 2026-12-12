// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The acquisition against the simulated meter: the properties that must hold under any timing - every reading one
//! settled block of the configuration it says, no conversion used twice, none lost unnoticed - and what each feature
//! promises.

use std::collections::{HashMap, HashSet};

use opendm858_hal::dm858::frontend::Configured;
use opendm858_hal::dm858::sim::{Hum, Profile, SimConverter};

use super::*;
use crate::core::config::FilterKind;
use crate::core::trigger::Source;

const MS: u64 = 1_000_000;
const S: u64 = 1_000_000_000;

/// The simulator, with the configuration of every epoch kept; in `stale` mode it breaks the contract: after each
/// configure it hands back the last conversion of the epoch before, stamped as if it came after the settling.
struct Rec {
    sim: SimConverter,
    epochs: HashMap<u32, Config>,
    stale: bool,
    last: Option<Conversion>,
    pending: Option<Conversion>,
}

impl Converter for Rec {
    fn configure(&mut self, cfg: Config, now_ns: u64) -> Result<Configured, FrontEndError> {
        let c = self.sim.configure(cfg, now_ns)?;
        self.epochs.insert(c.epoch, cfg);
        if self.stale {
            self.pending = self.last.map(|mut l| {
                l.t_end_ns = now_ns + c.timing.settle_ns + 10 * l.aperture_ns;
                l
            });
        }
        Ok(c)
    }

    fn poll(&mut self, now_ns: u64) -> Result<Poll, FrontEndError> {
        if let Some(p) = self.pending.filter(|p| p.t_end_ns <= now_ns) {
            self.pending = None;
            return Ok(Poll::New(p));
        }
        let r = self.sim.poll(now_ns)?;
        if let Poll::New(c) = r {
            self.last = Some(c);
        }
        Ok(r)
    }
}

/// A reading with the conversions it was made of.
struct Taken {
    r: Reading,
    block: Vec<Conversion>,
}

struct Rig {
    acq: Acquisition<Rec>,
    now: u64,
    rng: u64,
    taken: Vec<Taken>,
}

impl Rig {
    fn new(profile: Profile, seed: u64, setup: Setup) -> Self {
        Self::with(profile, seed, setup, false)
    }

    fn with(profile: Profile, seed: u64, setup: Setup, stale: bool) -> Self {
        let mut sim = SimConverter::new(profile, seed);
        sim.set_noise(1e-6);
        let rec = Rec { sim, epochs: HashMap::new(), stale, last: None, pending: None };
        let mut acq = Acquisition::new(rec, setup, 0).unwrap();
        acq.run(0);
        Self { acq, now: 0, rng: seed.wrapping_mul(0x2545_f491_4f6c_dd1d) | 1, taken: Vec::new() }
    }

    fn rand(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn unit(&mut self) -> f64 {
        (self.rand() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn sim(&mut self) -> &mut SimConverter {
        &mut self.acq.front_end_mut().sim
    }

    fn input(&mut self, f: Function, v: f64) {
        let now = self.now;
        self.sim().set_input(f.wire(), v, now);
    }

    fn set(&mut self, setup: Setup) {
        let now = self.now;
        self.acq.set(setup, now).unwrap();
    }

    /// Steps until `until`, that moment included: each wait ends at the due time plus up to `jitter`, and one in
    /// `stall_odds` 15-30 ms later.
    fn run(&mut self, until: u64, jitter: u64, stall_odds: u64) {
        loop {
            match self.acq.step(self.now).unwrap() {
                Step::Reading(r) => self.taken.push(Taken { r, block: self.acq.last_block().to_vec() }),
                Step::Busy => {}
                Step::Wait { due_ns } => {
                    if self.now >= until {
                        return;
                    }
                    let mut t = due_ns.max(self.now + 1) + self.rand() % (jitter + 1);
                    if stall_odds > 0 && self.rand().is_multiple_of(stall_odds) {
                        t += 15 * MS + self.rand() % (15 * MS);
                    }
                    self.now = t.min(until);
                }
            }
        }
    }

    fn readings(&self) -> Vec<Reading> {
        self.taken.iter().map(|t| t.r).collect()
    }

    fn label(&self, r: &Reading) -> MeasConfig {
        *self.acq.configs().get(r.cfg).unwrap()
    }

    fn ranges(&self) -> Vec<u8> {
        self.taken.iter().map(|t| self.label(&t.r).range).collect()
    }
}

/// What every run must keep.
fn check(rig: &Rig) {
    let epochs = &rig.acq.front_end().epochs;
    let mut used = HashSet::new();
    let mut prev: Option<&Reading> = None;
    for t in &rig.taken {
        let r = &t.r;
        let label = rig.label(r);
        assert!(!t.block.is_empty());
        let epoch = t.block[0].epoch;
        let truth = epochs[&epoch];
        for (k, c) in t.block.iter().enumerate() {
            assert_eq!(c.epoch, epoch, "{r:?}: a conversion of another epoch: {c:?}");
            assert!(c.truth.unwrap().settled, "{r:?}: an unsettled conversion: {c:?}");
            assert!(used.insert((c.epoch, c.index)), "a conversion used twice: {c:?}");
            if k > 0 {
                assert_eq!(c.index, t.block[k - 1].index + 1, "{r:?}: a hole in its block");
            }
        }
        assert_eq!(label.function.wire(), truth.function, "{r:?}");
        assert_eq!(label.range as i8, truth.range, "{r:?}: labelled with another range than it was measured on");
        if label.filter.kind == FilterKind::Off {
            assert_eq!(r.n as usize, t.block.len());
            assert_eq!(r.t_ns, t.block[0].t_start_ns());
        }
        if let Some(p) = prev {
            assert_eq!(r.seq, p.seq + 1, "the readings' numbers have no gaps");
            assert!(r.t_ns > p.t_ns && r.t_ns + 1_000 >= p.end_ns(), "{r:?} overlaps {p:?}");
        }
        let n = ranges::count(label.function);
        let autoranged = label.auto && n > 1 && !matches!(label.function, Function::Freq | Function::Period);
        if autoranged && r.status.contains(Status::OVERLOAD) {
            assert_eq!(label.range, n - 1, "{r:?}: an overload below the top range in autorange");
        }
        prev = Some(r);
    }
    assert_eq!(rig.acq.counters().lost, rig.acq.front_end().sim.lost(), "every lost conversion counted");
}

const FUNCTIONS: [Function; 12] = [
    Function::Dcv,
    Function::Acv,
    Function::Dci,
    Function::Aci,
    Function::Ohm2,
    Function::Ohm4,
    Function::Cap,
    Function::Cont,
    Function::Diode,
    Function::Period,
    Function::Freq,
    Function::Sensor,
];

/// An input a function's ranges can take; now and then an overload, or no signal.
fn some_input(rig: &mut Rig, f: Function) -> f64 {
    let u = rig.unit();
    match f {
        Function::Cont => 3000.0 * u,
        Function::Diode => 3.0 * u,
        Function::Freq if u < 0.1 => 0.0,
        Function::Freq => 10f64.powf(1.0 + 4.0 * u),
        Function::Period if u < 0.1 => 0.0,
        Function::Period => 10f64.powf(-4.0 + 3.0 * u),
        Function::Sensor => 600.0 * u,
        _ => {
            let r = (rig.rand() % u64::from(ranges::count(f))) as u8;
            ranges::full_scale(f, r) * (0.02 + 1.3 * rig.unit())
        }
    }
}

fn some_setup(rig: &mut Rig) -> Setup {
    let function = FUNCTIONS[(rig.rand() % 12) as usize];
    let rate = [Rate::Slow, Rate::Medium, Rate::Fast][(rig.rand() % 3) as usize];
    let n = u64::from(ranges::count(function));
    let range = if n == 0 || rig.rand().is_multiple_of(2) { Range::Auto } else { Range::Index((rig.rand() % n) as u8) };
    Setup { function, range, rate, ..Setup::default() }
}

#[test]
fn every_reading_is_one_settled_block_of_its_configuration() {
    let mut lost = 0;
    for seed in 1..=16 {
        let mut rig = Rig::new(Profile::Dm858, seed, Setup::default());
        let mut t = 0;
        while t < 30 * S {
            if rig.rand().is_multiple_of(4) {
                let s = some_setup(&mut rig);
                rig.set(s);
            }
            let f = rig.acq.setup().function;
            let v = some_input(&mut rig, f);
            rig.input(f, v);
            t += 300 * MS + rig.rand() % (1200 * MS);
            // a wake-up up to 0.5 ms late, and one wait in 300 stalled 15-30 ms
            rig.run(t, 500_000, 300);
        }
        check(&rig);
        assert!(rig.taken.len() > 100, "seed {seed}: {} readings", rig.taken.len());
        lost += rig.acq.counters().lost;
    }
    assert!(lost > 0, "the stalls lose conversions");
}

#[test]
fn a_prompt_reader_loses_nothing() {
    for seed in 1..=6 {
        let mut rig = Rig::new(Profile::Dm858, seed, Setup::default());
        let mut t = 0;
        while t < 20 * S {
            let s = some_setup(&mut rig);
            rig.set(s);
            let f = rig.acq.setup().function;
            let v = some_input(&mut rig, f);
            rig.input(f, v);
            t += 2 * S;
            // the fastest rows convert every 6.25 ms: a wake-up 0.5 ms late still fetches each conversion
            rig.run(t, 500_000, 0);
        }
        check(&rig);
        assert_eq!(rig.acq.counters().lost, 0);
        assert!(rig.taken.iter().all(|t| !t.r.status.contains(Status::LOST)));
    }
}

#[test]
fn a_late_poll_is_counted_and_marked() {
    let setup = Setup { range: Range::Index(2), rate: Rate::Fast, ..Setup::default() };
    let mut rig = Rig::new(Profile::Dm858, 4, setup);
    rig.input(Function::Dcv, 1.0);
    rig.run(S, 0, 0);
    let n = rig.taken.len();
    rig.now += 20 * MS;
    rig.run(2 * S, 0, 0);
    let lost = rig.acq.counters().lost;
    assert!(lost >= 2, "{lost}");
    assert!(rig.taken[n].r.status.contains(Status::LOST), "the next reading says so");
    assert!(rig.taken[n + 1..].iter().all(|t| !t.r.status.contains(Status::LOST)));
    check(&rig);
}

#[test]
fn a_conversion_of_an_older_epoch_is_never_used() {
    let mut rig = Rig::with(Profile::Dm858, 12, Setup::default(), true);
    for k in 0..12u64 {
        let range = Range::Index((k % 5) as u8);
        rig.set(Setup { range, ..Setup::default() });
        rig.input(Function::Dcv, 0.05 * (k + 1) as f64);
        let t = rig.now + S;
        rig.run(t, 300_000, 0);
    }
    check(&rig);
    assert!(rig.taken.len() > 60, "{} readings", rig.taken.len());
}

#[test]
fn ideal_readings_are_the_input() {
    let setup = Setup { range: Range::Index(1), ..Setup::default() };
    let mut rig = Rig::new(Profile::Ideal, 1, setup);
    rig.input(Function::Dcv, 0.987_654);
    rig.run(S, 0, 0);
    check(&rig);
    let r = rig.readings();
    assert_eq!(r.len(), 10, "one reading per 100 ms window");
    assert!(r.iter().all(|x| x.value == 0.987_654 && x.n == 16), "exactly the input: {r:?}");
    assert!(r[0].status.contains(Status::GAP) && r[1..].iter().all(|x| x.status == Status::NONE));
}

#[test]
fn autorange_goes_straight_to_the_range_that_fits() {
    let mut rig = Rig::new(Profile::Dm858, 8, Setup::default());
    rig.input(Function::Dcv, 0.05);
    rig.run(S, 300_000, 0);
    check(&rig);
    assert_eq!(rig.ranges()[0], 0, "100 mV");
    assert!((rig.taken[0].r.value - 0.05).abs() < 1e-5);
    assert_eq!(rig.acq.front_end().epochs.len(), 2, "from the top range straight to 100 mV");
    // 5 V runs the 100 mV range's converter into its rail, which says only "too much": one range up at a time
    // until a value is known
    rig.input(Function::Dcv, 5.0);
    let t = rig.now + S;
    rig.run(t, 300_000, 0);
    check(&rig);
    assert_eq!(*rig.ranges().last().unwrap(), 2);
    let ranges: Vec<i8> = (1..=4).map(|e| rig.acq.front_end().epochs[&e].range).collect();
    assert_eq!(ranges, [4, 0, 1, 2]);
    // 1.3 V overloads the 1 V range without saturating it: the value is known, straight to 10 V
    rig.set(Setup { range: Range::Index(1), ..Setup::default() });
    let t = rig.now + S;
    rig.run(t, 300_000, 0);
    rig.input(Function::Dcv, 1.3);
    rig.set(Setup::default());
    let t = rig.now + S;
    rig.run(t, 300_000, 0);
    check(&rig);
    assert_eq!(*rig.ranges().last().unwrap(), 2);
    assert_eq!(rig.acq.front_end().epochs.len(), 6, "1 V, then 10 V at once");
}

#[test]
fn a_ramp_through_the_ranges_never_turns_back() {
    let mut rig = Rig::new(Profile::Dm858, 3, Setup::default());
    // 50 mV up to 50 V and back down, a step every 10 ms
    let steps = 2000u32;
    for k in 0..=2 * steps {
        let x = f64::from(if k <= steps { k } else { 2 * steps - k }) / f64::from(steps);
        rig.input(Function::Dcv, 0.05 * 1000f64.powf(x));
        let t = rig.now + 10 * MS;
        rig.run(t, 300_000, 0);
    }
    check(&rig);
    let ranges = rig.ranges();
    let top = *ranges.iter().max().unwrap();
    assert_eq!(top, 3, "50 V on the 100 V range");
    let peak = ranges.iter().position(|&r| r == top).unwrap();
    let last = ranges.iter().rposition(|&r| r == top).unwrap();
    assert!(ranges[..=peak].windows(2).all(|w| w[1] >= w[0]), "up: {ranges:?}");
    assert!(ranges[peak..=last].iter().all(|&r| r == top));
    assert!(ranges[last..].windows(2).all(|w| w[1] <= w[0]), "down: {ranges:?}");
}

#[test]
fn the_first_reading_on_a_range_set_by_hand_says_so() {
    let mut rig = Rig::new(Profile::Dm858, 11, Setup::default());
    rig.input(Function::Dcv, 0.05);
    rig.run(S, 300_000, 0);
    let set = |rig: &Rig| -> Vec<u64> {
        rig.taken.iter().filter(|t| t.r.status.contains(Status::RANGE_SET)).map(|t| t.r.seq).collect()
    };
    assert!(set(&rig).is_empty(), "autorange found its first range by itself");
    // a fixed range: the first reading on it, and that one alone
    let (n, now) = (rig.taken.len(), rig.now);
    rig.acq.set_range(Range::Index(4), now).unwrap();
    rig.run(now + S, 300_000, 0);
    check(&rig);
    assert_eq!(rig.ranges()[n], 4);
    let first = rig.taken[n].r.seq;
    assert_eq!(set(&rig), [first]);
    assert!(rig.taken[n].r.status.contains(Status::GAP), "it is a gap as well: the front end was configured");
    // autorange switched on: the first reading on the range it finds
    let (n, now) = (rig.taken.len(), rig.now);
    rig.acq.set_range(Range::Auto, now).unwrap();
    rig.run(now + S, 300_000, 0);
    check(&rig);
    assert_eq!(rig.ranges()[n], 0);
    assert_eq!(set(&rig), [first, rig.taken[n].r.seq]);
    // the range that runs, fixed and let go again: no other range, nothing marked
    for range in [Range::Index(0), Range::Auto, Range::Auto] {
        let now = rig.now;
        rig.acq.set_range(range, now).unwrap();
        rig.run(now + S, 300_000, 0);
    }
    assert_eq!(set(&rig).len(), 2);
    // a range that autorange takes while it measures follows the signal: nothing marked
    rig.input(Function::Dcv, 5.0);
    let now = rig.now;
    rig.run(now + S, 300_000, 0);
    check(&rig);
    assert_eq!(*rig.ranges().last().unwrap(), 2);
    assert_eq!(set(&rig).len(), 2);
    // set by hand and another function before a reading came: that function's ranges are not these
    let now = rig.now;
    rig.acq.set_range(Range::Index(4), now).unwrap();
    rig.set(Setup { function: Function::Ohm2, ..Setup::default() });
    rig.run(now + 2 * S, 300_000, 0);
    assert_eq!(set(&rig).len(), 2);
}

#[test]
fn a_noisy_input_at_a_range_boundary_settles_on_one_range() {
    for v in [1.0, 1.1, 1.19, 0.999, 0.1, 0.0999] {
        let mut rig = Rig::new(Profile::Dm858, 5, Setup::default());
        rig.sim().set_noise(2e-4);
        rig.input(Function::Dcv, v);
        rig.run(10 * S, 300_000, 0);
        check(&rig);
        let mut visited = rig.ranges();
        visited.dedup();
        assert!(visited.len() <= 2, "{v} V moves back and forth: {visited:?}");
    }
}

#[test]
fn medium_and_slow_reject_50_and_60_hz() {
    for hz in [50.0, 60.0] {
        for rate in [Rate::Fast, Rate::Medium, Rate::Slow] {
            let mut rig = Rig::new(Profile::Dm858, 9, Setup { range: Range::Index(2), rate, ..Setup::default() });
            rig.sim().set_noise(0.0);
            rig.sim().set_hum(Some(Hum { volts: 1.0, hz, phase: 0.4 }));
            rig.input(Function::Dcv, 1.0);
            rig.run(4 * S, 200_000, 0);
            check(&rig);
            let worst = rig.taken.iter().filter(|t| t.r.t_ns > S).map(|t| (t.r.value - 1.0).abs()).fold(0.0, f64::max);
            if rate == Rate::Fast {
                assert!(worst > 1e-3, "{hz} Hz: 25 ms is no whole number of cycles: {worst}");
            } else {
                assert!(worst < 1e-9, "{hz} Hz at {rate:?}: {worst} V of 1 V hum left");
            }
        }
    }
}

#[test]
fn hold_emits_nothing_and_single_its_samples() {
    let mut rig = Rig::new(Profile::Dm858, 2, Setup { range: Range::Index(2), ..Setup::default() });
    rig.input(Function::Dcv, 2.0);
    rig.run(2 * S, 300_000, 0);
    let before = rig.taken.len();
    assert!(before > 10);
    rig.acq.hold();
    rig.run(5 * S, 300_000, 0);
    assert_eq!(rig.taken.len(), before, "hold");
    let t = rig.now;
    rig.acq.single(5, t);
    rig.run(8 * S, 300_000, 0);
    let single = &rig.taken[before..];
    assert_eq!(single.len(), 5);
    assert!(single[0].r.status.contains(Status::GAP) && single[0].r.t_ns >= t);
    assert!(single[1..].iter().all(|x| !x.r.status.contains(Status::GAP)), "the samples follow on");
    assert!(rig.acq.trigger().is_idle());
    check(&rig);
}

#[test]
fn a_bus_trigger_takes_its_samples_after_its_delay() {
    let mut rig = Rig::new(Profile::Dm858, 2, Setup { range: Range::Index(2), ..Setup::default() });
    rig.input(Function::Dcv, 2.0);
    let model = TriggerModel { source: Source::Bus, count: Some(2), samples: 3, delay_ns: 50 * MS };
    rig.acq.start(model, 0);
    rig.run(S, 300_000, 0);
    assert!(rig.taken.is_empty(), "waiting for the trigger");
    for k in 1..=2u64 {
        let t = rig.now;
        assert!(rig.acq.signal(Source::Bus, t));
        rig.run((2 * k + 1) * S, 300_000, 0);
        assert_eq!(rig.taken.len() as u64, 3 * k);
        assert!(rig.taken[3 * (k as usize - 1)].r.t_ns >= t + 50 * MS, "after the delay");
    }
    assert!(rig.acq.trigger().is_idle());
    check(&rig);
}

#[test]
fn overloads_and_missing_signals_are_flags_not_numbers() {
    let mut rig = Rig::new(Profile::Dm858, 1, Setup { range: Range::Index(1), ..Setup::default() });
    // 1.3 V on the 1 V range: an overload, its value kept
    rig.input(Function::Dcv, 1.3);
    rig.run(S, 300_000, 0);
    let r = *rig.readings().last().unwrap();
    assert!(r.status.contains(Status::OVERLOAD) && !r.status.contains(Status::SATURATED) && !r.is_measurement());
    assert!((r.value - 1.3).abs() < 1e-3);
    // 2 V runs the converter into its rail
    rig.input(Function::Dcv, 2.0);
    let t = rig.now + S;
    rig.run(t, 300_000, 0);
    let r = *rig.readings().last().unwrap();
    assert!(r.status.contains(Status::OVERLOAD | Status::SATURATED), "{r:?}");
    // a frequency without a signal is no number, not 0 Hz
    rig.set(Setup { function: Function::Freq, ..Setup::default() });
    rig.input(Function::Freq, 0.0);
    let t = rig.now + 4 * S;
    rig.run(t, 300_000, 0);
    let r = *rig.readings().last().unwrap();
    assert!(r.status.contains(Status::NO_SIGNAL) && r.value.is_nan(), "{r:?}");
    assert!(!r.status.contains(Status::OVERLOAD), "no signal is no overload: {r:?}");
    check(&rig);
}

#[test]
fn a_thermocouple_reads_its_hot_junction() {
    let setup = Setup { function: Function::Sensor, sensor: SensorType::TcK, ..Setup::default() };
    let mut rig = Rig::new(Profile::Dm858, 1, setup);
    rig.input(Function::Sensor, 400.0);
    let now = rig.now;
    rig.sim().set_cold_junction(27.5, now);
    rig.run(6 * S, 300_000, 0);
    check(&rig);
    let r = rig.readings();
    assert!(r.len() > 5);
    for x in &r {
        assert!((x.value - 400.0).abs() < 0.06, "{x:?}");
        assert_eq!(x.aux, Some(27.5));
    }
}

#[test]
fn auto_averages_dci_at_slow_and_not_at_medium() {
    let slow = Setup { function: Function::Dci, range: Range::Index(2), rate: Rate::Slow, ..Setup::default() };
    let mut rig = Rig::new(Profile::Dm858, 9, slow);
    rig.input(Function::Dci, 0.005);
    rig.run(6 * S, 300_000, 0);
    check(&rig);
    let r = rig.readings();
    let f = rig.label(r.last().unwrap()).filter;
    assert_eq!((f.kind, f.count), (FilterKind::Moving, 8), "Auto at Slow: DCI over 8 readings");
    assert!(r[..7].iter().all(|x| x.status.contains(Status::FILTER_FILLING)), "it fills first");
    assert!(!r.last().unwrap().status.contains(Status::FILTER_FILLING));
    // Medium: the readings as measured
    let from = rig.now;
    rig.set(Setup { rate: Rate::Medium, ..slow });
    rig.run(from + 2 * S, 300_000, 0);
    check(&rig);
    let medium: Vec<Reading> = rig.readings().into_iter().filter(|x| x.t_ns > from).collect();
    assert!(!medium.is_empty());
    assert!(medium.iter().all(|x| rig.label(x).filter.kind == FilterKind::Off && !x.status.contains(Status::FILTER_FILLING)));
}

#[test]
fn the_filter_fills_averages_and_follows_a_step() {
    let filter = FilterSpec { kind: FilterKind::Moving, count: 10, window_pct: Some(1.0) };
    let mut rig = Rig::new(Profile::Dm858, 6, Setup { range: Range::Index(2), filter, ..Setup::default() });
    rig.input(Function::Dcv, 1.0);
    rig.run(3 * S, 300_000, 0);
    let r = rig.readings();
    assert!(r[..9].iter().all(|x| x.status.contains(Status::FILTER_FILLING)));
    assert!(r[9..].iter().all(|x| !x.status.contains(Status::FILTER_FILLING)));
    // 3 V is beyond 1 % of 10 V from the average: the filter starts over and shows it at once
    let step = rig.now;
    rig.input(Function::Dcv, 3.0);
    rig.run(6 * S, 300_000, 0);
    let after: Vec<Reading> = rig.readings().into_iter().filter(|x| x.t_ns >= step).collect();
    assert!(after.iter().any(|x| x.status.contains(Status::FILTER_RESET)));
    for x in after.iter().filter(|x| x.t_ns >= step + 100 * MS) {
        assert!((x.value - 3.0).abs() < 0.1, "{x:?}");
    }
    let last = after.last().unwrap();
    assert!((last.value - 3.0).abs() < 1e-4 && last.status == Status::NONE, "{last:?}");
    check(&rig);
}

#[test]
fn a_repeating_filter_makes_one_reading_of_its_count() {
    let filter = FilterSpec { kind: FilterKind::Repeating, count: 5, window_pct: None };
    let mut rig = Rig::new(Profile::Ideal, 6, Setup { range: Range::Index(2), filter, ..Setup::default() });
    rig.input(Function::Dcv, 1.5);
    rig.run(2 * S, 0, 0);
    let r = rig.readings();
    assert_eq!(r.len(), 4, "one reading per 500 ms");
    for x in &r {
        assert_eq!((x.n, x.aperture_ns), (80, 500 * MS));
        assert!((x.value - 1.5).abs() < 1e-12);
    }
    assert!(r.windows(2).all(|w| w[1].seq == w[0].seq + 1));
}

#[test]
fn rel_and_limits_judge_the_value_as_shown() {
    let limits = Limits { on: true, lo: -0.01, hi: 0.01 };
    let setup = Setup { range: Range::Index(2), limits, rel: Some(2.0), ..Setup::default() };
    let mut rig = Rig::new(Profile::Ideal, 1, setup);
    rig.input(Function::Dcv, 2.005);
    rig.run(S, 0, 0);
    let r = rig.readings();
    assert!(r.iter().all(|x| !x.status.intersects(Status::LIMIT_LO | Status::LIMIT_HI)), "2.005 - 2 passes");
    assert!((r[0].value - 2.005).abs() < 1e-12, "the reading stays what was measured");
    rig.input(Function::Dcv, 2.05);
    let t = rig.now + S;
    rig.run(t, 0, 0);
    assert!(rig.readings().last().unwrap().status.contains(Status::LIMIT_HI));
}

#[test]
fn ac_readings_combine_in_quadrature() {
    // the RMS converter gives a result every 13.3 ms: 7 to a Medium window, 30 to a Slow one
    for (rate, n) in [(Rate::Medium, 7u16), (Rate::Slow, 30)] {
        let setup = Setup { function: Function::Acv, range: Range::Index(2), rate, ..Setup::default() };
        let mut rig = Rig::new(Profile::Ideal, 1, setup);
        rig.input(Function::Acv, 2.5);
        rig.run(3 * S, 0, 0);
        let r = rig.readings();
        assert!(r.iter().all(|x| x.n == n && (x.value - 2.5).abs() < 1e-12), "{rate:?}: {r:?}");
    }
}

#[test]
fn the_combinations_weigh_by_aperture() {
    let c = |value: f64, aperture_ns: u64| Conversion {
        epoch: 1,
        index: 0,
        t_end_ns: aperture_ns,
        aperture_ns,
        value,
        code: 0,
        flags: ConvFlags::NONE,
        aux: None,
        truth: None,
    };
    assert_eq!(combine(Combine::Mean, &[c(1.0, 1), c(3.0, 3)]), 2.5);
    assert_eq!(combine(Combine::Rms, &[c(3.0, 5), c(4.0, 5)]), 12.5f64.sqrt());
    // periods of 1 s and 2 s over 10 s each: 10 + 5 cycles in 20 s
    assert!((combine(Combine::Harmonic, &[c(1.0, 10), c(2.0, 10)]) - 20.0 / 15.0).abs() < 1e-12);
}
