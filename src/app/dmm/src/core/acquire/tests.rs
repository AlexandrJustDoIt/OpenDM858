// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The acquisition against the simulated meter: the properties that must hold under any timing - every reading one
//! settled block of the configuration it says, no conversion used twice, none lost unnoticed - and what each feature
//! promises.

use std::collections::{HashMap, HashSet};

use opendm858_hal::dm858::frontend::{Configured, WireFunction};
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
    /// the peaks watch of the lowest range (the 100 mV range's comparator, AC volts' peak hold): its conversions marked
    /// PEAKS_OVER while this is on
    peaks: bool,
    /// a range whose conversions say the input is under it (a capacitor too small for a charge ramp)
    under: Option<i8>,
    /// the conversions marked UNSTEADY while this is on (AC volts' DC draining, a load power cannot follow)
    unsteady: bool,
    /// AC power as the chip runs it: no conversion for 9 of 25 updates, which take the amps' RMS anew; that RMS in the
    /// conversions until the next one, and the amps' mean
    pauses: bool,
    amps_rms: f64,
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
        let mut r = self.sim.poll(now_ns)?;
        if let Poll::New(c) = &mut r {
            if self.peaks && self.epochs.get(&c.epoch).is_some_and(|cfg| cfg.range == 0) {
                c.flags.insert(ConvFlags::PEAKS_OVER);
            }
            if self.under.is_some_and(|u| self.epochs.get(&c.epoch).is_some_and(|cfg| cfg.range == u)) {
                c.flags.insert(ConvFlags::UNDERRANGE);
            }
            if self.unsteady {
                c.flags.insert(ConvFlags::UNSTEADY);
            }
            if let Some(p) = c.power.as_mut().filter(|_| self.pauses) {
                let (cycle, update) = (c.index / 25, c.index % 25);
                if update >= 16 || self.amps_rms.is_nan() {
                    self.amps_rms = p.amps_rms;
                }
                if update >= 16 {
                    return self.poll(now_ns);
                }
                (c.index, p.amps_rms, p.amps) = (cycle * 16 + update, self.amps_rms, self.sim.input(WireFunction::Dci));
            }
            self.last = Some(*c);
        }
        Ok(r)
    }

    fn probe_die(&mut self, now_ns: u64) -> Result<Option<Configured>, FrontEndError> {
        let c = self.sim.probe_die(now_ns)?;
        if let Some(c) = &c {
            // a probe's epoch measures what the one before it did
            self.epochs.insert(c.epoch, self.sim.config());
        }
        Ok(c)
    }

    fn take_die(&mut self) -> Option<f64> {
        self.sim.take_die()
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
        let rec = Rec {
            sim,
            epochs: HashMap::new(),
            stale,
            last: None,
            pending: None,
            peaks: false,
            under: None,
            unsteady: false,
            pauses: false,
            amps_rms: f64::NAN,
        };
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
        if r.status.contains(Status::OFF_RANGE) {
            assert!(r.status.contains(Status::OVERLOAD) && !label.auto, "{r:?}");
            assert!(truth.range > label.range as i8, "{r:?}: off the range set by hand, over it");
        } else {
            assert_eq!(label.range as i8, truth.range, "{r:?}: labelled with another range than it was measured on");
        }
        if label.filter.kind == FilterKind::Off {
            assert_eq!(r.n as usize, t.block.len());
            assert_eq!(r.t_ns, t.block[0].t_start_ns());
        }
        if let Some(p) = prev {
            assert_eq!(r.seq, p.seq + 1, "the readings' numbers have no gaps");
            assert!(r.t_ns > p.t_ns && r.t_ns + 1_000 >= p.end_ns(), "{r:?} overlaps {p:?}");
        }
        let n = ranges::count(label.function);
        let autoranged = label.auto && n > 1;
        if autoranged && r.status.contains(Status::OVERLOAD) {
            assert_eq!(label.range, ranges::auto_top(label.function), "{r:?}: an overload below autorange's top range");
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

/// DC power's volts at the load reach the front end: switching it configures it again, with Sense HI read; the same
/// again does not.
#[test]
fn dc_power_s_volts_at_the_load_configure_the_front_end() {
    let setup = Setup { function: Function::DcPower, range: Range::Index(3), ..Setup::default() };
    let mut rig = Rig::new(Profile::Ideal, 1, setup);
    let last = |rig: &mut Rig| {
        let fe = rig.acq.front_end_mut();
        let newest = *fe.epochs.keys().max().unwrap();
        (fe.epochs.len(), fe.epochs[&newest].power_sense)
    };
    assert_eq!(last(&mut rig), (1, false));
    rig.set(Setup { power_sense: true, ..setup });
    assert_eq!(last(&mut rig), (2, true));
    rig.set(Setup { power_sense: true, ..setup });
    assert_eq!(last(&mut rig).0, 2, "nothing new: no configure");
}

/// The DC volt input reaches the front end: a new impedance configures it again, with the input it makes; the same
/// one again does not.
#[test]
fn the_dc_volt_input_configures_the_front_end() {
    use crate::settings::InputZ;
    use opendm858_hal::dm858::frontend::DcvInput;
    let setup = Setup { range: Range::Index(0), ..Setup::default() };
    let mut rig = Rig::new(Profile::Ideal, 1, setup);
    let last = |rig: &mut Rig| {
        let fe = rig.acq.front_end_mut();
        let newest = *fe.epochs.keys().max().unwrap();
        (fe.epochs.len(), fe.epochs[&newest].dcv_input)
    };
    assert_eq!(last(&mut rig), (1, DcvInput::Divider));
    rig.set(Setup { input_z: InputZ::High, ..setup });
    assert_eq!(last(&mut rig), (2, DcvInput::High));
    rig.set(Setup { input_z: InputZ::High, ..setup });
    assert_eq!(last(&mut rig).0, 2, "nothing new: no configure");
}

/// DC volts on 100 mV: the comparator's PEAKS_OVER lifts autorange at once (1 V carries the peaks), with no reading
/// of the 100 mV range - neither its value nor an OL. While the conversions on 1 V show the swing it stays there -
/// one step, no going back and forth - and it comes back once they are quiet. Peaks the conversions do not show
/// (averaged away) make it go back and meet them again: then it waits twice as long each time.
#[test]
fn peaks_over_the_range_lift_autorange() {
    let mut rig = Rig::new(Profile::Ideal, 1, Setup { rate: Rate::Medium, ..Setup::default() });
    let configures = |rig: &mut Rig| rig.acq.front_end_mut().epochs.len();
    let peaks = |rig: &mut Rig, on: bool| rig.acq.front_end_mut().peaks = on;
    let swing = |rig: &mut Rig, lo: f64, hi: f64, conversions: usize| {
        let period = rig.acq.timing().period_ns;
        for i in 0..conversions {
            rig.input(Function::Dcv, if i % 2 == 0 { hi } else { lo });
            let t = rig.now + period;
            rig.run(t, 0, 0);
        }
    };
    rig.input(Function::Dcv, 0.05);
    let t = rig.now + S;
    rig.run(t, 0, 0);
    assert_eq!(rig.acq.range(), 0, "50 mV: the 100 mV range");
    let from = rig.readings().len();
    swing(&mut rig, 0.035, 0.065, 400);
    assert!(rig.readings()[from..].iter().all(|r| !r.status.contains(Status::PEAKS_OVER)), "no comparator, no mark");
    assert_eq!(rig.acq.range(), 0);
    // the comparator fires, and the conversions show a swing of +-60 mV
    let (from, before) = (rig.readings().len(), configures(&mut rig));
    peaks(&mut rig, true);
    swing(&mut rig, -0.01, 0.11, 400);
    assert!(rig.readings()[from..].iter().all(|r| !r.status.contains(Status::PEAKS_OVER)), "nothing marked");
    assert!(rig.readings()[from..].iter().all(|r| !r.status.contains(Status::OVERLOAD)), "no OL either");
    assert_eq!(rig.acq.range(), 1, "up to 1 V, and there while the peaks last");
    assert_eq!(configures(&mut rig), before + 1, "one step up, no going back and forth");
    peaks(&mut rig, false);
    rig.input(Function::Dcv, 0.05);
    let t = rig.now + 3 * S;
    rig.run(t, 0, 0);
    assert_eq!(rig.acq.range(), 0, "steady again: back on 100 mV");
    // peaks the conversions do not show: it goes back and meets them, each time waiting twice as long (5, 10, 20,
    // 40 readings, then 80 each time)
    peaks(&mut rig, true);
    let (mut moves, mut changes) = (Vec::new(), configures(&mut rig));
    for second in 0..30 {
        let t = rig.now + S;
        rig.run(t, 0, 0);
        let now = configures(&mut rig);
        moves.extend(std::iter::repeat_n(second, now - changes));
        changes = now;
    }
    let ups: Vec<u64> = moves.iter().step_by(2).copied().collect();
    let gaps: Vec<u64> = ups.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(ups.len() >= 4 && ups.len() <= 8, "{} trips back in 30 s: {moves:?}", ups.len());
    // (seconds, counted whole: a second's slack)
    assert!(gaps.windows(2).all(|w| w[1] + 1 >= w[0]), "ever more seldom: {gaps:?}");
    assert!(gaps.last().is_some_and(|g| *g >= 6), "at last about 8 s apart: {gaps:?}");
    peaks(&mut rig, false);
    let t = rig.now + 20 * S;
    rig.run(t, 0, 0);
    assert_eq!(rig.acq.range(), 0, "and back for good once they are gone");
}

/// AC volts: the 100 mV and 1 V ranges set by hand show to 140 % (a sine is measured linear there), autorange moves up
/// past 120 %; AD2's samples at their rail (PEAKS_OVER) lift autorange - no OL, no mark - and it comes back once they
/// are gone (an RMS shows no peaks: it goes back by the readings' count); on a range set by hand they are an OL.
#[test]
fn ac_volts_overrange_and_peaks() {
    let last = |rig: &mut Rig, v: f64| {
        rig.input(Function::Acv, v);
        let t = rig.now + S;
        rig.run(t, 0, 0);
        *rig.readings().last().unwrap()
    };
    let mut rig =
        Rig::new(Profile::Ideal, 1, Setup { function: Function::Acv, range: Range::Index(1), ..Setup::default() });
    let r = last(&mut rig, 1.35);
    assert!(!r.status.contains(Status::OVERLOAD) && (r.value - 1.35).abs() < 1e-9, "1.35 V on 1 V: a value, {r:?}");
    assert!(last(&mut rig, 1.45).status.contains(Status::OVERLOAD), "past 140 %");
    let mut rig = Rig::new(Profile::Ideal, 1, Setup { function: Function::Acv, ..Setup::default() });
    last(&mut rig, 0.05);
    assert_eq!(rig.acq.range(), 0);
    last(&mut rig, 0.125);
    assert_eq!(rig.acq.range(), 1, "autorange: past 120 mV, the 1 V range");
    last(&mut rig, 0.05);
    assert_eq!(rig.acq.range(), 0);
    let (from, before) = (rig.readings().len(), rig.acq.front_end_mut().epochs.len());
    rig.acq.front_end_mut().peaks = true;
    let t = rig.now + S / 4;
    rig.run(t, 0, 0);
    assert_eq!(rig.acq.range(), 1, "the peaks lift it");
    assert!(rig.acq.front_end_mut().epochs.len() > before);
    let t = rig.now + 3 * S;
    rig.run(t, 0, 0);
    assert!(
        rig.readings()[from..]
            .iter()
            .all(|r| !r.status.intersects(Status::PEAKS_OVER | Status::OVERLOAD) && (r.value - 0.05).abs() < 1e-9),
        "in auto: the 1 V range's value, no OL"
    );
    rig.acq.front_end_mut().peaks = false;
    let t = rig.now + 30 * S;
    rig.run(t, 0, 0);
    assert_eq!(rig.acq.range(), 0, "back once they are gone");
    rig.set(Setup { function: Function::Acv, range: Range::Index(0), ..Setup::default() });
    rig.acq.front_end_mut().peaks = true;
    let r = last(&mut rig, 0.05);
    assert!(r.status.contains(Status::PEAKS_OVER | Status::OVERLOAD), "set by hand: OL, and why - {r:?}");
}

/// A current whose peaks pass a range that its value fits - pulses. AC current and power on autorange take the range
/// whose converter carries them, by the peaks the conversions give, and stay there: no try back that would clip them
/// again. Smaller peaks let it down. On the range set by hand they are an overload, with its reason.
#[test]
fn a_currents_peaks_choose_its_range() {
    for f in [Function::Aci, Function::DcPower, Function::AcPower] {
        let setup = Setup { function: f, range: Range::Auto, rate: Rate::Medium, ..Setup::default() };
        let mut rig = Rig::new(Profile::Dm858, 1, setup);
        let current = |rig: &mut Rig, mean: f64, ac: f64, peak: f64| {
            let now = rig.now;
            rig.sim().set_current(mean, ac, peak, now);
        };
        // (power's search looks on the current functions)
        let ran =
            |rig: &Rig| configured(rig).into_iter().filter(|(g, _)| *g == f.wire()).map(|(_, r)| r).collect::<Vec<_>>();
        rig.input(Function::Dcv, 10.0);
        rig.input(Function::Acv, 10.0);
        // 0.5 A for 3 % of the time over 10 mA
        current(&mut rig, 0.0247, 0.0836, 0.5);
        rig.run(20 * S, 0, 0);
        check(&rig);
        assert!(ran(&rig).iter().all(|r| *r >= 4), "{f:?}: never on 100 mA, {:?}", ran(&rig));
        assert_eq!(rig.acq.range(), 4, "{f:?}");
        assert!(rig.readings().iter().all(|r| r.is_measurement()), "{f:?}");
        current(&mut rig, 0.02, 0.05, 0.1);
        rig.run(rig.now + 10 * S, 0, 0);
        assert_eq!(rig.acq.range(), 3, "{f:?}: 0.1 A at most, the 100 mA range");
        let (from, moves) = (rig.readings().len(), ran(&rig).len());
        current(&mut rig, 0.0216, 0.0568, 0.3);
        rig.run(rig.now + 60 * S, 0, 0);
        assert_eq!((rig.acq.range(), ran(&rig).len()), (4, moves + 1), "{f:?}: up once, and there");
        assert!(rig.readings()[from..].iter().all(|r| r.is_measurement()), "{f:?}: no OL on the way");
        rig.set(Setup { range: Range::Index(3), ..setup });
        rig.run(rig.now + 10 * S, 0, 0);
        let moves = ran(&rig).len();
        rig.run(rig.now + 60 * S, 0, 0);
        assert_eq!(ran(&rig).len(), moves, "{f:?}: by hand it is off its shunt once");
        let r = *rig.readings().last().unwrap();
        assert!(r.status.contains(Status::PEAKS_OVER | Status::OVERLOAD), "{f:?}: by hand {r:?}");
        assert!(r.status.contains(Status::OFF_RANGE) && rig.acq.range() == 3, "{f:?}: and off its shunt, {r:?}");
        current(&mut rig, 0.02, 0.05, 0.1);
        rig.run(rig.now + 10 * S, 0, 0);
        let r = *rig.readings().last().unwrap();
        assert!(r.is_measurement() && rig.label(&r).range == 3, "{f:?}: the peaks fit again, {r:?}");
        check(&rig);
    }
}

/// The amps of a reading of a current function or of power.
fn amps_of(r: &Reading) -> f64 {
    r.power.map_or(r.value, |p| if p.amps_rms.is_finite() { p.amps_rms } else { p.amps })
}

/// Sets the current function `f` measures to `amps`: a DC one, an AC one for the AC functions.
fn set_amps(rig: &mut Rig, f: Function, amps: f64) {
    let ac = matches!(f, Function::Aci | Function::AcPower);
    rig.input(if ac { Function::Aci } else { Function::Dci }, amps);
}

/// The front end's ranges while it measured as `f`, from the `from`th configuration on (power's search aside).
fn ranges_run(rig: &Rig, f: Function, from: usize) -> Vec<i8> {
    configured(rig)[from..].iter().filter(|(g, _)| *g == f.wire()).map(|(_, r)| *r).collect()
}

const CURRENTS: [Function; 4] = [Function::Dci, Function::Aci, Function::DcPower, Function::AcPower];

/// Too much current for a range set by hand leaves the range's shunt after 2 s, by way of the top range to the one that
/// takes it, once however long it stands. The readings stay overloads of the range set, with the current that flows; it
/// has the current back when it fits it again, and reads on.
#[test]
fn too_much_current_leaves_the_shunt_of_a_range_set_by_hand() {
    for f in CURRENTS {
        let setup = Setup { function: f, range: Range::Index(3), ..Setup::default() };
        let mut rig = Rig::new(Profile::Dm858, 1, setup);
        rig.input(Function::Dcv, 10.0);
        rig.input(Function::Acv, 10.0);
        set_amps(&mut rig, f, 0.05);
        rig.run(5 * S, 0, 0);
        let r = *rig.readings().last().unwrap();
        assert!(r.is_measurement() && (amps_of(&r) - 0.05).abs() < 1e-5, "{f:?}: {r:?}");
        // a short one stays where it is
        let (from, seen) = (configured(&rig).len(), rig.readings().len());
        set_amps(&mut rig, f, 0.15);
        rig.run(rig.now + 1500 * MS, 0, 0);
        assert_eq!(configured(&rig).len(), from, "{f:?}: 1.5 s of it");
        rig.run(rig.now + 1500 * MS, 0, 0);
        let moves = configured(&rig)[from..].to_vec();
        assert_eq!(moves.first().map(|m| m.1), Some(6), "{f:?}: after 2 s the top range first, {moves:?}");
        rig.run(rig.now + 60 * S, 0, 0);
        assert_eq!(ranges_run(&rig, f, from).last(), Some(&4), "{f:?}: 150 mA is the 1 A range's");
        let moves = configured(&rig).len();
        rig.run(rig.now + 60 * S, 0, 0);
        assert_eq!(configured(&rig).len(), moves, "{f:?}: and there it stays");
        assert!(rig.readings()[seen + 2..].iter().all(|r| r.status.contains(Status::OVERLOAD)), "{f:?}");
        let r = *rig.readings().last().unwrap();
        assert!(r.status.contains(Status::OFF_RANGE) && !r.status.contains(Status::PEAKS_OVER), "{f:?}: {r:?}");
        assert!((amps_of(&r) - 0.15).abs() < 1e-4, "{f:?}: what flows, {r:?}");
        assert!(rig.acq.amps().is_some_and(|a| (a - 0.15).abs() < 1e-4), "{f:?}: {:?}", rig.acq.amps());
        assert_eq!((rig.acq.range(), rig.label(&r).range, rig.label(&r).auto), (3, 3, false), "{f:?}: the range set");
        // just under the range's end, as another range reads it: not yet; under it with room: its own again
        set_amps(&mut rig, f, 0.118);
        rig.run(rig.now + 10 * S, 0, 0);
        assert!(rig.readings().last().unwrap().status.contains(Status::OFF_RANGE), "{f:?}: 118 mA");
        set_amps(&mut rig, f, 0.11);
        rig.run(rig.now + 10 * S, 0, 0);
        let r = *rig.readings().last().unwrap();
        assert!(r.is_measurement() && (amps_of(&r) - 0.11).abs() < 1e-5, "{f:?}: 110 mA, {r:?}");
        assert_eq!(ranges_run(&rig, f, moves), [3], "{f:?}: straight back");
        check(&rig);
    }
}

/// The 2 s are the clock's, also where the conversions pause; and AC power, whose RMS is up to 1.3 s old, sees a step
/// of the DC in it by the mean, at most the pause of 0.5 s later.
#[test]
fn too_much_current_counts_time_not_conversions() {
    for (amps, ac, at_most) in [(0.15, false, 2600 * MS), (0.15, true, 3450 * MS)] {
        for wait in (0..1300).step_by(100) {
            let setup = Setup { function: Function::AcPower, range: Range::Index(3), ..Setup::default() };
            let mut rig = Rig::new(Profile::Dm858, 1, setup);
            rig.acq.fe.pauses = true;
            rig.input(Function::Acv, 10.0);
            rig.input(if ac { Function::Aci } else { Function::Dci }, 0.05);
            rig.run(6 * S + wait * MS, 0, 0);
            let from = configured(&rig).len();
            rig.input(if ac { Function::Aci } else { Function::Dci }, amps);
            let t = rig.now;
            while configured(&rig).len() == from && rig.now < t + 10 * S {
                rig.run(rig.now + 20 * MS, 0, 0);
            }
            let took = rig.now - t;
            assert!((1950 * MS..=at_most).contains(&took), "AC {ac}, {wait} ms: {} ms", took / MS);
        }
    }
}

/// The current is watched while no reading is taken too: in HOLD, and between a program's triggers - on autorange as
/// well, which waits then. The held reading stays; the next run finds the range.
#[test]
fn too_much_current_leaves_the_shunt_in_hold_too() {
    for (f, range) in CURRENTS.into_iter().flat_map(|f| [(f, Range::Index(3)), (f, Range::Auto)]) {
        let mut rig = Rig::new(Profile::Dm858, 1, Setup { function: f, range, ..Setup::default() });
        rig.input(Function::Dcv, 10.0);
        rig.input(Function::Acv, 10.0);
        set_amps(&mut rig, f, 0.05);
        rig.run(8 * S, 0, 0);
        assert_eq!(configured(&rig).last().unwrap().1, 3, "{f:?} {range:?}");
        rig.acq.hold();
        let (from, seen) = (configured(&rig).len(), rig.readings().len());
        set_amps(&mut rig, f, 0.15);
        rig.run(rig.now + 3 * S, 0, 0);
        let moves = configured(&rig)[from..].to_vec();
        assert_eq!(moves.iter().map(|m| m.1).collect::<Vec<_>>(), [6], "{f:?} {range:?}: the top range");
        rig.run(rig.now + 20 * S, 0, 0);
        assert_eq!((configured(&rig).len(), rig.readings().len()), (from + 1, seen), "{f:?} {range:?}: and no more");
        assert_eq!(rig.acq.range(), if range == Range::Auto { 6 } else { 3 }, "{f:?} {range:?}");
        rig.acq.run(rig.now);
        rig.run(rig.now + 8 * S, 0, 0);
        let r = *rig.readings().last().unwrap();
        assert!((amps_of(&r) - 0.15).abs() < 1e-4, "{f:?} {range:?}: {r:?}");
        assert_eq!(r.status.contains(Status::OFF_RANGE), range != Range::Auto, "{f:?} {range:?}: {r:?}");
        // back to 50 mA in the next hold: the first reading after it is the range's own
        rig.acq.hold();
        set_amps(&mut rig, f, 0.05);
        rig.run(rig.now + 3 * S, 0, 0);
        let seen = rig.readings().len();
        rig.acq.run(rig.now);
        rig.run(rig.now + 8 * S, 0, 0);
        let first = rig.readings()[seen];
        if range != Range::Auto {
            assert!(first.is_measurement() && (amps_of(&first) - 0.05).abs() < 1e-4, "{f:?}: {first:?}");
        }
        assert_eq!(configured(&rig).last().unwrap().1, 3, "{f:?} {range:?}");
        check(&rig);
    }
}

/// Bursts for less than half of the time are not too much current for good: the range stays, reading what flows between
/// them. Another range or function ends being off one. The other functions' overloads move nothing.
#[test]
fn only_a_standing_overload_of_a_current_moves_a_range_set_by_hand() {
    let setup = Setup { function: Function::Dci, range: Range::Index(3), rate: Rate::Fast, ..Setup::default() };
    let mut rig = Rig::new(Profile::Dm858, 1, setup);
    let from = configured(&rig).len();
    for _ in 0..60 {
        rig.input(Function::Dci, 0.15);
        rig.run(rig.now + 400 * MS, 0, 0);
        rig.input(Function::Dci, 0.001);
        rig.run(rig.now + 600 * MS, 0, 0);
    }
    assert_eq!(configured(&rig).len(), from, "0.4 s of every second");
    assert!(rig.readings().last().unwrap().is_measurement());
    // 1 A by hand: its shunt takes all the jack does, and the range over it says how much flows
    rig.set(Setup { range: Range::Index(4), ..setup });
    rig.input(Function::Dci, 2.5);
    rig.run(rig.now + 4 * S, 0, 0);
    let r = *rig.readings().last().unwrap();
    assert!(r.status.contains(Status::OFF_RANGE) && (r.value - 2.5).abs() < 1e-3, "{r:?}");
    // the range that measures picked by hand: its reading, marked as the first on it, with nothing set up again
    let from = configured(&rig).len();
    let now = rig.now;
    rig.acq.set_range(Range::Index(5), now).unwrap();
    let seen = rig.readings().len();
    rig.run(rig.now + S, 0, 0);
    let r = rig.readings()[seen];
    assert!(r.is_measurement() && r.status.contains(Status::RANGE_SET) && rig.label(&r).range == 5, "{r:?}");
    assert_eq!(configured(&rig).len(), from);
    // the top range has none over it
    rig.set(Setup { range: Range::Index(6), ..setup });
    rig.input(Function::Dci, 12.0);
    let from = configured(&rig).len();
    rig.run(rig.now + 10 * S, 0, 0);
    let r = *rig.readings().last().unwrap();
    assert!(r.status.contains(Status::OVERLOAD) && !r.status.contains(Status::OFF_RANGE), "{r:?}");
    assert_eq!(configured(&rig).len(), from);
    // volts
    rig.set(Setup { function: Function::Dcv, range: Range::Index(1), ..setup });
    rig.input(Function::Dcv, 5.0);
    let from = configured(&rig).len();
    rig.run(rig.now + 20 * S, 0, 0);
    assert_eq!((configured(&rig).len(), rig.acq.range(), rig.acq.amps()), (from, 1, None), "5 V on 1 V by hand");
    check(&rig);
}

/// AC volts while the input's DC drains (UNSTEADY): no reading, the last one marked as the input's before, and no range
/// down on it - but one up, at once. An input that stays unsteady is a reading without a value after 3 s, with its
/// reason; one whose peaks are over a range set by hand is an overload right away.
#[test]
fn ac_volts_wait_for_an_unsteady_input() {
    let acv = |range| Setup { function: Function::Acv, range, ..Setup::default() };
    let go = |rig: &mut Rig, ns: u64| {
        let (from, t) = (rig.readings().len(), rig.now + ns);
        rig.run(t, 0, 0);
        rig.readings()[from..].to_vec()
    };
    let mut rig = Rig::new(Profile::Ideal, 1, acv(Range::Auto));
    rig.input(Function::Acv, 0.5);
    go(&mut rig, S);
    assert_eq!((rig.acq.range(), rig.acq.path_moved()), (1, None));
    // a drain of two seconds, the signal smaller after it
    rig.acq.front_end_mut().unsteady = true;
    rig.input(Function::Acv, 0.05);
    let asked = rig.now;
    assert!(go(&mut rig, 2 * S).is_empty(), "nothing to go by");
    assert!(rig.acq.path_moved().is_some_and(|t| t - asked < S / 4), "the reading on show is of the input before");
    assert_eq!(rig.acq.range(), 1, "no range down");
    rig.acq.front_end_mut().unsteady = false;
    let r = go(&mut rig, S);
    assert!(r.iter().all(|r| r.is_measurement() && (r.value - 0.05).abs() < 1e-9), "{r:?}");
    assert_eq!((rig.acq.range(), rig.acq.path_moved()), (0, None));
    // over the range meanwhile: up at once
    rig.acq.front_end_mut().unsteady = true;
    rig.input(Function::Acv, 5.0);
    assert!(go(&mut rig, S).is_empty());
    assert_eq!(rig.acq.range(), 2);
    // it stays unsteady: said after 3 s, and over with it
    let r = go(&mut rig, 4 * S);
    assert!(!r.is_empty() && r.iter().all(|r| r.status.contains(Status::UNSTEADY | Status::OVERLOAD)), "{r:?}");
    assert!(r[0].t_ns >= asked + 3 * S);
    assert!(rig.acq.last_block().iter().all(|c| rig.acq.no_value(c)), "nor has the bar graph a value");
    rig.acq.front_end_mut().unsteady = false;
    go(&mut rig, S / 4);
    assert!(go(&mut rig, S).iter().all(|r| r.is_measurement() && (r.value - 5.0).abs() < 1e-9));
    // peaks over a range set by hand, and power, whose front end does its own waiting
    let (hand, power) = (acv(Range::Index(0)), Setup { function: Function::DcPower, ..Setup::default() });
    for (setup, peaks) in [(hand, true), (power, false)] {
        let mut rig = Rig::new(Profile::Ideal, 1, setup);
        rig.acq.front_end_mut().unsteady = true;
        rig.acq.front_end_mut().peaks = peaks;
        assert!(go(&mut rig, S).iter().any(|r| r.status.contains(Status::OVERLOAD)), "{:?}", setup.function);
    }
}

/// The 100 mV range set by hand: peaks over it make its readings OL, PEAKS_OVER saying why - the value is not to be
/// trusted, and no conversion of the block is clean to keep.
#[test]
fn peaks_over_a_fixed_range_are_an_overload() {
    let mut rig = Rig::new(Profile::Ideal, 1, Setup { range: Range::Index(0), rate: Rate::Medium, ..Setup::default() });
    rig.input(Function::Dcv, 0.05);
    let t = rig.now + S;
    rig.run(t, 0, 0);
    let from = rig.readings().len();
    rig.acq.front_end_mut().peaks = true;
    let t = rig.now + S;
    rig.run(t, 0, 0);
    let marked = &rig.readings()[from..];
    assert!(
        !marked.is_empty() && marked.iter().all(|r| r.status.contains(Status::PEAKS_OVER | Status::OVERLOAD)),
        "{marked:?}"
    );
    assert_eq!(rig.acq.range(), 0, "set by hand: it stays");
    rig.acq.front_end_mut().peaks = false;
    let from = rig.readings().len();
    let t = rig.now + S;
    rig.run(t, 0, 0);
    let r = rig.readings()[from..].last().copied().unwrap();
    assert!(!r.status.contains(Status::OVERLOAD) && (r.value - 0.05).abs() < 1e-9, "gone: the value again, {r:?}");
}

/// The DC volt 100 mV, 1 V and 10 V ranges set by hand show to 140 %, where their converter is measured linear
/// (ranges::shown_to); autorange keeps to the data sheet's 120 % and moves up past it.
#[test]
fn a_fixed_dc_volt_range_shows_past_its_overload_point() {
    let mut rig = Rig::new(Profile::Ideal, 1, Setup { range: Range::Index(0), ..Setup::default() });
    let last = |rig: &mut Rig, v: f64| {
        rig.input(Function::Dcv, v);
        let t = rig.now + S;
        rig.run(t, 0, 0);
        *rig.readings().last().unwrap()
    };
    let r = last(&mut rig, 0.13);
    assert!(!r.status.contains(Status::OVERLOAD) && (r.value - 0.13).abs() < 1e-9, "130 mV: a value, {r:?}");
    assert!(last(&mut rig, 0.15).status.contains(Status::OVERLOAD), "150 mV: past what it shows");
    assert_eq!(rig.acq.range(), 0, "set by hand: it stays");
    rig.set(Setup { range: Range::Index(1), ..Setup::default() });
    let r = last(&mut rig, 1.38);
    assert!(!r.status.contains(Status::OVERLOAD) && (r.value - 1.38).abs() < 1e-9, "1 V range, 1.38 V: a value, {r:?}");
    assert!(last(&mut rig, 1.45).status.contains(Status::OVERLOAD), "1.45 V: past what it shows");
    rig.set(Setup { range: Range::Index(2), ..Setup::default() });
    let r = last(&mut rig, 13.8);
    assert!(!r.status.contains(Status::OVERLOAD) && (r.value - 13.8).abs() < 1e-9, "10 V range, 13.8 V: {r:?}");
    assert!(last(&mut rig, -14.5).status.contains(Status::OVERLOAD), "-14.5 V: past what it shows");
    rig.set(Setup { range: Range::Index(3), ..Setup::default() });
    assert!(last(&mut rig, 125.0).status.contains(Status::OVERLOAD), "100 V: the data sheet's 120 %");
    rig.set(Setup { range: Range::Index(0), ..Setup::default() });
    let mut rig = Rig::new(Profile::Ideal, 1, Setup::default());
    last(&mut rig, 0.05);
    assert_eq!(rig.acq.range(), 0);
    last(&mut rig, 0.13);
    assert_eq!(rig.acq.range(), 1, "autorange: past 120 mV, the 1 V range");
    last(&mut rig, 9.0);
    last(&mut rig, 11.8);
    assert_eq!(rig.acq.range(), 2, "the 10 V range up to 12 V");
    last(&mut rig, 12.5);
    assert_eq!(rig.acq.range(), 3, "past it, the 100 V range");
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

/// A capacitor too small for a charge ramp reads as nothing on that range - UNDERRANGE, no number - and autorange takes
/// the range under it, the other way from an overload; from there the value decides.
#[test]
fn under_the_range_shows_no_number_and_autorange_steps_down() {
    let cap = Setup { function: Function::Cap, range: Range::Index(7), ..Setup::default() };
    let mut rig = Rig::new(Profile::Ideal, 19, cap);
    rig.input(Function::Cap, 23e-6);
    rig.acq.front_end_mut().under = Some(7);
    rig.run(5 * S, 300_000, 0);
    let r = rig.taken.last().expect("a reading").r;
    assert!(r.status.contains(Status::UNDERRANGE | Status::OVERLOAD), "{:?}", r.status);
    assert!(!r.is_measurement(), "no number");
    let configured = |rig: &Rig| -> Vec<i8> {
        let mut e: Vec<(&u32, &Config)> = rig.acq.front_end().epochs.iter().collect();
        e.sort_by_key(|(k, _)| **k);
        e.iter().map(|(_, c)| c.range).collect()
    };
    let before = configured(&rig).len();
    rig.set(Setup { range: Range::Auto, ..cap });
    let t = rig.now + 8 * S;
    rig.run(t, 300_000, 0);
    check(&rig);
    assert_eq!(configured(&rig)[before..], [6, 5], "from 10 mF where it stood: the range under it, then 23 uF's");
    assert_eq!(*rig.ranges().last().unwrap(), 5);
}

/// Autorange on frequency and period follows the input's level, which the front end tells: the reading says nothing of
/// it. A range the level passes on the way gives no reading, no word of a missing signal either.
#[test]
fn a_counters_range_follows_the_level() {
    let setup = Setup { function: Function::Freq, ..Setup::default() };
    let mut rig = Rig::new(Profile::Dm858, 23, setup);
    rig.input(Function::Freq, 50.0);
    let levels = [(230.0, 4), (60.0, 3), (10.0, 2), (0.5, 1), (0.05, 0), (0.5, 1), (230.0, 4), (0.05, 0)];
    for (volts, range) in levels {
        rig.sim().set_level(volts);
        let t = rig.now + 5 * S;
        rig.run(t, 300_000, 0);
        assert!(rig.ranges().iter().rev().take(4).all(|&r| r == range), "{volts} V: {:?}", rig.ranges());
    }
    assert!(rig.readings().iter().all(|r| r.is_measurement() && (r.value - 50.0).abs() < 1e-3));
    // by hand the range stays: the count of an input that fits it, no signal of one too small, an overload of one over
    // it
    let hand = [
        (0.05, 4, Status::NO_SIGNAL),
        (230.0, 4, Status::NONE),
        (230.0, 3, Status::PEAKS_OVER | Status::OVERLOAD),
        (24.0, 3, Status::NONE),
        (24.0, 0, Status::PEAKS_OVER | Status::OVERLOAD),
    ];
    for (volts, range, why) in hand {
        rig.sim().set_level(volts);
        rig.set(Setup { range: Range::Index(range), ..setup });
        let t = rig.now + 5 * S;
        rig.run(t, 300_000, 0);
        let r = *rig.readings().last().unwrap();
        assert_eq!(rig.label(&r).range, range);
        assert_eq!(r.is_measurement(), why == Status::NONE, "{volts} V: {r:?}");
        assert!(r.status.contains(why), "{volts} V: {r:?}");
    }
    check(&rig);
}

/// The counters' ranges are AC volts': they start on the one it was on, and so does one after the other.
#[test]
fn a_counter_goes_on_from_ac_volts_range() {
    let acv = Setup { function: Function::Acv, ..Setup::default() };
    let mut rig = Rig::new(Profile::Dm858, 29, acv);
    rig.input(Function::Acv, 0.5);
    rig.input(Function::Freq, 60.0);
    rig.input(Function::Period, 1.0 / 60.0);
    rig.sim().set_level(0.5);
    rig.run(8 * S, 300_000, 0);
    assert_eq!(*rig.ranges().last().unwrap(), 1);
    for function in [Function::Freq, Function::Period] {
        let before = rig.acq.front_end().epochs.len();
        rig.set(Setup { function, ..acv });
        let t = rig.now + 2 * S;
        rig.run(t, 300_000, 0);
        assert_eq!(*rig.ranges().last().unwrap(), 1);
        assert_eq!(rig.acq.front_end().epochs.len(), before + 1, "{function:?}: no search");
    }
    check(&rig);
}

/// Frequency and period measure on the counter's own gate, whatever the rate of the other functions.
#[test]
fn a_counter_runs_its_own_gate() {
    for (gate, ms) in [(Rate::Slow, 400), (Rate::Medium, 100), (Rate::Fast, 25)] {
        let setup = Setup { function: Function::Freq, rate: Rate::Fast, gate, ..Setup::default() };
        let mut rig = Rig::new(Profile::Ideal, 31, setup);
        rig.input(Function::Freq, 1000.0);
        rig.run(4 * S, 0, 0);
        assert!(rig.taken.len() > 4);
        // (the first one waits for a look at the input after it)
        for t in &rig.taken[1..] {
            assert_eq!((t.r.n, t.block[0].aperture_ns), (1, ms * MS), "{gate:?}");
        }
        assert_eq!(rig.acq.setup().rate_in_force(), gate);
        assert_eq!(Setup { function: Function::Dcv, ..setup }.rate_in_force(), Rate::Fast);
    }
}

/// The reading on show stands for the input's path until the path moves: a new function, a range set by hand, each of
/// autorange's steps marks when - the first move since the last reading - and the next reading clears it. A die probe
/// or a new rate leaves the path, and the mark, alone.
#[test]
fn a_moved_path_is_marked_until_its_first_reading() {
    let mut rig = Rig::new(Profile::Dm858, 17, Setup::default());
    rig.input(Function::Dcv, 0.05);
    rig.run(S, 300_000, 0);
    assert_eq!(rig.acq.path_moved(), None, "read on 100 mV");
    // 5 V saturates 100 mV: one range up at a time to 10 V, marked from the first step until 10 V reads
    rig.input(Function::Dcv, 5.0);
    let n = rig.taken.len();
    let mut marks = Vec::new();
    while rig.taken.len() == n {
        let t = rig.now + MS;
        rig.run(t, 0, 0);
        marks.push(rig.acq.path_moved());
    }
    assert_eq!(*rig.ranges().last().unwrap(), 2, "the first reading after the step is on 10 V");
    assert_eq!(rig.acq.path_moved(), None, "and clears the mark");
    let from = marks.iter().position(Option::is_some).expect("marked during the search");
    let held = &marks[from..marks.len() - 1];
    assert!(held.iter().all(|&m| m == marks[from]), "the first step's time, held through the search: {held:?}");
    // a die probe pauses the readings on the same path: no mark
    rig.sim().set_die(Some(30.0));
    rig.acq.probe_die_once();
    let probes = rig.acq.counters().probes;
    let end = rig.now + 2 * S;
    while rig.now < end {
        let t = rig.now + MS;
        rig.run(t, 0, 0);
        assert_eq!(rig.acq.path_moved(), None, "a die probe, at {}", rig.now);
    }
    assert_eq!(rig.acq.counters().probes, probes + 1, "the probe ran");
    // another rate on the same path: no mark
    rig.set(Setup { rate: Rate::Slow, ..*rig.acq.setup() });
    assert_eq!(rig.acq.path_moved(), None, "a new rate");
    // another function: marked at once, cleared by its first reading
    rig.input(Function::Acv, 0.5);
    let t0 = rig.now;
    rig.set(Setup { function: Function::Acv, ..*rig.acq.setup() });
    assert_eq!(rig.acq.path_moved(), Some(t0), "a new function");
    let n = rig.taken.len();
    let t = rig.now + 6 * S;
    rig.run(t, 300_000, 0);
    assert!(rig.taken.len() > n, "AC volts read");
    assert_eq!(rig.acq.path_moved(), None, "AC volts' readings clear it");
}

/// Capacitance's autorange starts in its middle, 10 uF, not at the 10 mF top whose first reading waits seconds; back in
/// capacitance after another function, on the range it left.
#[test]
fn capacitance_starts_in_its_middle_then_where_it_left() {
    let mut rig = Rig::new(Profile::Ideal, 13, Setup::default());
    rig.input(Function::Cap, 23e-6);
    rig.set(Setup { function: Function::Cap, ..Setup::default() });
    let t = rig.now + 5 * S;
    rig.run(t, 300_000, 0);
    check(&rig);
    let cap_ranges = |rig: &Rig| -> Vec<i8> {
        let mut e: Vec<(&u32, &Config)> = rig.acq.front_end().epochs.iter().collect();
        e.sort_by_key(|(k, _)| **k);
        e.iter().filter(|(_, c)| c.function == Function::Cap.wire()).map(|(_, c)| c.range).collect()
    };
    assert_eq!(cap_ranges(&rig).first(), Some(&(CAP_AUTO_START as i8)), "{:?}", cap_ranges(&rig));
    assert_eq!(*rig.ranges().last().unwrap(), 5, "23 uF on 100 uF");
    // away and back: on 100 uF at once
    rig.set(Setup::default());
    let t = rig.now + S;
    rig.run(t, 300_000, 0);
    let before = cap_ranges(&rig).len();
    rig.set(Setup { function: Function::Cap, ..Setup::default() });
    let t = rig.now + 5 * S;
    rig.run(t, 300_000, 0);
    check(&rig);
    assert_eq!(cap_ranges(&rig)[before..], [5], "only 100 uF configured");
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
    // 1.45 V on the 1 V range set by hand: past the 1.4 V it shows, short of the converter's rail - an overload, its
    // value kept
    rig.input(Function::Dcv, 1.45);
    rig.run(S, 300_000, 0);
    let r = *rig.readings().last().unwrap();
    assert!(r.status.contains(Status::OVERLOAD) && !r.status.contains(Status::SATURATED) && !r.is_measurement());
    assert!((r.value - 1.45).abs() < 1e-3);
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
    assert!(medium
        .iter()
        .all(|x| rig.label(x).filter.kind == FilterKind::Off && !x.status.contains(Status::FILTER_FILLING)));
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
    assert!(r.iter().all(|x| x.status.contains(Status::LIMIT_PASS)), "and says so");
    assert!((r[0].value - 2.005).abs() < 1e-12, "the reading stays what was measured");
    rig.input(Function::Dcv, 2.05);
    let t = rig.now + S;
    rig.run(t, 0, 0);
    let last = rig.readings().last().unwrap().status;
    assert!(last.contains(Status::LIMIT_HI) && !last.contains(Status::LIMIT_PASS));
}

#[test]
fn ac_readings_combine_in_quadrature() {
    // the RMS converter gives a result every 53.3 ms: one to a Medium window, 7 to a Slow one
    for (rate, n) in [(Rate::Medium, 1u16), (Rate::Slow, 7)] {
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
        power: None,
        count: None,
        peak: None,
        truth: None,
    };
    assert_eq!(combine(Combine::Mean, &[c(1.0, 1), c(3.0, 3)]), 2.5);
    assert_eq!(combine(Combine::Rms, &[c(3.0, 5), c(4.0, 5)]), 12.5f64.sqrt());
    // periods of 1 s and 2 s over 10 s each: 10 + 5 cycles in 20 s
    assert!((combine(Combine::Harmonic, &[c(1.0, 10), c(2.0, 10)]) - 20.0 / 15.0).abs() < 1e-12);
}

/// Die probes go between two readings, once a period asked: each pauses the converter, the reading after it is
/// marked GAP, and every reading is still one settled block of consecutive conversions on its range - which stands
/// (no autorange search after a probe) - in the same configuration as before; the temperature comes once a probe.
#[test]
fn die_probes_pause_between_readings() {
    let setup = Setup { function: Function::Dcv, range: Range::Auto, rate: Rate::Medium, ..Setup::default() };
    let mut rig = Rig::new(Profile::Dm858, 3, setup);
    rig.input(Function::Dcv, 1.234);
    rig.sim().set_die(Some(31.0));
    rig.acq.set_die_every(Some(S), 0);
    rig.run(6 * S + MS, 200_000, 0);
    check(&rig);
    let probes = rig.acq.counters().probes;
    assert!((6..=7).contains(&probes), "about one a second: {probes}");
    let die = rig.acq.die().expect("a temperature");
    assert_eq!((die.celsius, u64::from(die.seq)), (31.0, probes), "one a probe");
    let rs = rig.readings();
    let first = rig.label(&rs[0]);
    assert!(rs.iter().all(|r| rig.label(r) == first), "one configuration and range throughout");
    // the readings after a probe start a pause later
    let paused = rs.windows(2).filter(|w| w[1].t_ns >= w[0].end_ns() + opendm858_hal::dm858::sim::PROBE_NS).count();
    let gaps = rs.iter().skip(1).filter(|r| r.status.contains(Status::GAP)).count();
    assert!(paused as u64 >= probes - 1 && gaps == paused, "{paused} pauses, {gaps} GAPs, {probes} probes");
}

/// A front end without a die sensor is asked once and never again: nothing pauses.
#[test]
fn no_die_sensor_no_pause() {
    let setup = Setup { function: Function::Dcv, range: Range::Index(2), rate: Rate::Fast, ..Setup::default() };
    let mut rig = Rig::new(Profile::Ideal, 4, setup);
    rig.input(Function::Dcv, 2.5);
    rig.acq.set_die_every(Some(100 * MS), 0);
    rig.run(2 * S, 0, 0);
    check(&rig);
    assert_eq!((rig.acq.counters().probes, rig.acq.die()), (0, None));
    assert!(rig.readings().iter().skip(1).all(|r| !r.status.contains(Status::GAP)), "nothing paused");
}

/// A shorter period brings the next probe closer; none asked, none run.
#[test]
fn a_shorter_die_period_brings_the_next_probe_closer() {
    let setup = Setup { function: Function::Dcv, range: Range::Index(2), rate: Rate::Fast, ..Setup::default() };
    let mut rig = Rig::new(Profile::Ideal, 5, setup);
    rig.sim().set_die(Some(30.0));
    rig.run(S, 0, 0);
    assert_eq!(rig.acq.counters().probes, 0, "none asked");
    rig.acq.set_die_every(Some(10 * S), S);
    rig.run(2 * S, 0, 0);
    assert_eq!(rig.acq.counters().probes, 1, "the first at once");
    rig.acq.set_die_every(Some(S), 2 * S);
    rig.run(4 * S + 500 * MS, 0, 0);
    assert_eq!(rig.acq.counters().probes, 3, "at 3 s and 4 s");
    rig.acq.set_die_every(None, rig.now);
    rig.run(8 * S, 0, 0);
    assert_eq!(rig.acq.counters().probes, 3, "none after");
    check(&rig);
}

/// A probe asked for once runs at the next boundary between two readings, once, with no period set.
#[test]
fn a_probe_asked_once_runs_once() {
    let setup = Setup { function: Function::Dcv, range: Range::Index(2), rate: Rate::Fast, ..Setup::default() };
    let mut rig = Rig::new(Profile::Ideal, 6, setup);
    rig.sim().set_die(Some(30.0));
    rig.run(S, 0, 0);
    rig.acq.probe_die_once();
    rig.run(2 * S, 0, 0);
    assert_eq!(rig.acq.counters().probes, 1);
    assert_eq!(rig.acq.die().map(|d| d.celsius), Some(30.0));
    rig.run(5 * S, 0, 0);
    assert_eq!(rig.acq.counters().probes, 1, "once");
    check(&rig);
}

/// The functions and ranges the front end was configured for, in turn.
fn configured(rig: &Rig) -> Vec<(WireFunction, i8)> {
    let mut e: Vec<_> = rig.acq.front_end().epochs.iter().map(|(epoch, c)| (*epoch, (c.function, c.range))).collect();
    e.sort_by_key(|(epoch, _)| *epoch);
    e.into_iter().map(|(_, c)| c).collect()
}

/// Power's autorange looks for its range on the current functions, on the same shunts, and starts power once, on the
/// range found - also when a setup is written twice in a row, as a remote CONFigure does. DC current looks on every
/// range; AC current after it for AC power, and for DC power before it leaves the big shunt. An overload looks again;
/// a range set by hand takes no look, and one set during a search ends it.
#[test]
fn power_looks_for_its_range_on_the_current_functions() {
    use WireFunction::{Aci, Dci};
    for f in [Function::DcPower, Function::AcPower] {
        let (power, ac) = (f.wire(), f == Function::AcPower);
        // AC power's looks are two a range
        let looks = |ranges: &[i8]| -> Vec<(WireFunction, i8)> {
            ranges.iter().flat_map(|r| [(Dci, *r), (Aci, *r)]).filter(|(g, r)| ac || *g == Dci || *r == 6).collect()
        };
        let setup = Setup { function: f, range: Range::Auto, rate: Rate::Slow, ..Setup::default() };
        let mut rig = Rig::new(Profile::Dm858, 1, setup);
        rig.sim().set_current(0.0005, 0.0, 0.0005, 0);
        rig.set(Setup { rate: Rate::Medium, ..setup });
        rig.run(4 * S, 0, 0);
        check(&rig);
        let mut want = [vec![(Dci, 6)], looks(&[6, 1]), vec![(power, 1)]].concat();
        assert_eq!(configured(&rig), want, "0.5 mA");
        assert!(rig.readings().iter().all(|r| !r.status.contains(Status::SETTLING)), "a look's tail is not power's");
        // 50 mA: over DC current's converter on 1 mA and 10 mA, which needs no second look there
        let now = rig.now;
        rig.sim().set_current(0.05, 0.0, 0.05, now);
        rig.run(rig.now + 5 * S, 0, 0);
        check(&rig);
        want.extend([vec![(Dci, 2)], looks(&[3]), vec![(power, 3)]].concat());
        assert_eq!(configured(&rig), want, "50 mA");
        // by hand: no look; and while a search runs, on the range it is at
        let hand = Setup { rate: Rate::Medium, range: Range::Index(2), ..setup };
        rig.set(hand);
        rig.set(Setup { function: Function::Dcv, ..hand });
        rig.set(Setup { rate: Rate::Medium, ..setup });
        rig.set(Setup { range: Range::Index(6), ..hand });
        rig.run(rig.now + 2 * S, 0, 0);
        want.extend([(power, 2), (WireFunction::Dcv, 2), (Dci, 6), (power, 6)]);
        assert_eq!(configured(&rig), want);
    }
}

/// The search goes by the current as a whole: AC power's DC, which AC current does not see, and the peaks, which DC
/// current does not see. Power starts once, on a range that takes both.
#[test]
fn power_s_search_sees_the_dc_and_the_peaks() {
    // (DC, AC, peak), the range
    let cases = [
        ((0.05, 0.0, 0.05), 3),
        ((0.15, 0.0, 0.15), 4),
        // a square from 50 to 250 mA, pulses of 0.5 A and of 0.3 A
        ((0.15, 0.1, 0.25), 4),
        ((0.059, 0.147, 0.5), 4),
        ((0.0247, 0.0836, 0.5), 4),
        // on 100 mA to its end, with a ripple
        ((0.0995, 0.005, 0.11), 3),
        ((0.0, 0.08, 0.113), 3),
        ((2.0, 0.5, 3.0), 5),
        ((0.0, 0.0, 0.0), 0),
    ];
    for f in [Function::DcPower, Function::AcPower] {
        for ((mean, ac, peak), range) in cases {
            let setup = Setup { function: f, range: Range::Auto, rate: Rate::Medium, ..Setup::default() };
            let mut rig = Rig::new(Profile::Dm858, 1, setup);
            rig.sim().set_current(mean, ac, peak, 0);
            rig.run(6 * S, 0, 0);
            check(&rig);
            let ran = configured(&rig);
            let power: Vec<i8> = ran.iter().filter(|(g, _)| *g == f.wire()).map(|(_, r)| *r).collect();
            assert_eq!(power, [range], "{f:?}, {mean} A and {ac} A to {peak} A: {ran:?}");
            assert!(ran.iter().all(|(_, r)| *r >= range), "{f:?}: no range under it, {ran:?}");
        }
    }
}

/// A pulse that comes while AC current settles, its RMS gone before the look's result, still counts: DC power stays off
/// the small shunts.
#[test]
fn power_s_search_sees_a_pulse_that_is_gone() {
    let setup = Setup { function: Function::DcPower, range: Range::Auto, rate: Rate::Medium, ..Setup::default() };
    let mut rig = Rig::new(Profile::Dm858, 1, setup);
    for (t, peak) in [(0, 0.01), (400, 0.5), (480, 0.01)] {
        rig.run(t * MS, 0, 0);
        let now = rig.now;
        rig.sim().set_current(0.01, 0.0, peak, now);
    }
    rig.run(2 * S, 0, 0);
    use WireFunction::{Aci, DcPower, Dci};
    // (then its own readings say that nothing swings any more, and it goes down)
    assert_eq!(configured(&rig)[..4], [(Dci, 6), (Aci, 6), (Dci, 4), (DcPower, 4)]);
}

/// A load that switches on and off sends power's search up and down: it ends after [`MAX_LOOKS`] ranges.
#[test]
fn power_s_search_ends_on_a_switching_load() {
    for f in [Function::DcPower, Function::AcPower] {
        let setup = Setup { function: f, range: Range::Auto, rate: Rate::Medium, ..Setup::default() };
        let mut rig = Rig::new(Profile::Dm858, 1, setup);
        for i in 0..150 {
            rig.input(Function::Dci, if i % 2 == 0 { 2.0 } else { 0.0 });
            rig.run(rig.now + 100 * MS, 0, 0);
        }
        // the ranges DC current looked at from one start of power to the next
        let ran = configured(&rig);
        let looks =
            ran.split(|(g, _)| *g == f.wire()).map(|l| l.iter().filter(|(g, _)| *g == WireFunction::Dci).count());
        let most = looks.max().unwrap();
        assert!((3..=usize::from(MAX_LOOKS)).contains(&most), "{f:?}: {most} ranges in a row, {ran:?}");
    }
}

/// Power: watts from the volts and the amps at once, with them as its parts; autorange judges the amps, and amps past
/// a range set by hand are an overload whatever the watts.
#[test]
fn power_reads_watts_and_ranges_on_the_amps() {
    let setup = Setup { function: Function::DcPower, range: Range::Auto, rate: Rate::Medium, ..Setup::default() };
    let mut rig = Rig::new(Profile::Dm858, 1, setup);
    rig.input(Function::Dcv, 5.0);
    rig.input(Function::Dci, 0.008);
    rig.run(4 * S, 0, 0);
    check(&rig);
    let r = *rig.readings().last().unwrap();
    assert!((r.value - 0.04).abs() < 1e-6 && r.is_measurement(), "{r:?}");
    let p = r.power.unwrap();
    assert!((p.volts - 5.0).abs() < 1e-4 && (p.amps - 0.008).abs() < 1e-7, "{p:?}");
    assert_eq!(rig.label(&r).range, 2, "8 mA: the 10 mA range");
    rig.set(Setup { range: Range::Index(3), ..setup });
    rig.input(Function::Dci, 0.15);
    let until = rig.now + 2 * S;
    rig.run(until, 0, 0);
    let r = *rig.readings().last().unwrap();
    assert!(r.status.contains(Status::OVERLOAD), "150 mA on 100 mA: {r:?}");
    // AC power: the RMS
    rig.set(Setup { function: Function::AcPower, range: Range::Auto, ..setup });
    rig.input(Function::Dci, 0.0);
    rig.input(Function::Acv, 2.0);
    rig.input(Function::Aci, 0.05);
    let until = rig.now + 4 * S;
    rig.run(until, 0, 0);
    check(&rig);
    let r = *rig.readings().last().unwrap();
    let p = r.power.unwrap();
    assert!(
        (r.value - 0.1).abs() < 1e-6 && (p.volts_rms - 2.0).abs() < 1e-4 && (p.amps_rms - 0.05).abs() < 1e-6,
        "{r:?}"
    );
    assert_eq!(rig.label(&r).range, 3, "50 mA: the 100 mA range");
    // autorange takes every range: 0.5 A goes to the 1 A range; set by hand, that range reads it as well
    rig.input(Function::Aci, 0.5);
    let until = rig.now + 6 * S;
    rig.run(until, 0, 0);
    let r = *rig.readings().last().unwrap();
    assert!((r.value - 1.0).abs() < 1e-5 && r.is_measurement() && rig.label(&r).range == 4, "{r:?}");
    rig.set(Setup { function: Function::AcPower, range: Range::Index(4), ..setup });
    let until = rig.now + 3 * S;
    rig.run(until, 0, 0);
    let r = *rig.readings().last().unwrap();
    assert!((r.value - 1.0).abs() < 1e-5 && r.is_measurement(), "{r:?}");
}
