// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! A simulated DM858 front end for the measurement core ([`Converter`]).
//!
//! [`Profile::Ideal`] converts on time and exactly, settles at once and loses nothing: the UI scripts run on it,
//! deterministic and fast. [`Profile::Dm858`] is the meter as the core has to cope with it:
//!
//! - conversions on a free-running grid at the converter's period (the timing table's); a configure that keeps the
//!   period does not restart it, so the first conversion after one began before it;
//! - after a configure the relays open for a moment, then the input charges through an RC, settled when the timing
//!   table's settle time is over;
//! - the converter's digital filter remembers the `discard` conversions before: a conversion's value is the input's
//!   mean over `1 + discard` periods;
//! - seeded noise, and mains hum integrated like the input;
//! - one result register: a conversion not fetched before the next one lands is lost;
//! - the converter's rail: a value beyond it reads as the rail, flagged saturated;
//! - counter gates that end on a whole input cycle (the HY3131's counter is reciprocal), and no signal when none
//!   comes, or none that its input range counts;
//! - a thermocouple's EMF against its cold junction, whose temperature comes with every conversion;
//! - a die probe, which pauses the converter.
//!
//! Every conversion carries its truth: the input's mean over the aperture, and whether the configuration had settled
//! for all the input the conversion holds. The input is set per function, as if each had its own source.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use super::counter::{self, Count, Fit, Look};
use super::frontend::{
    AdRaw, Config, Configured, ConvFlags, Conversion, Converter, Debug, DebugReply, FrontEndError, Poll, PowerCounts,
    PowerParts, Timing, Truth, WireFunction, WireRate,
};
use super::range;
use super::sensor::{tc_emf, SensorType};
use super::timing::{self, ticks_ns, SYSCLK_HZ};

const MS: u64 = 1_000_000;
/// The DM858 profile's relays: the input reads 0 while they switch (at most a quarter of the settle time).
const RELAY_NS: u64 = 5 * MS;
/// The input's RC time constants in a settle time: within 3e-7 of the final value.
const SETTLE_TAUS: f64 = 15.0;
/// The power functions' converters as a unit has them, for power's calibration to find (`Debug::PowerCounts`): AD2's
/// reference ratio from 1 A up, the volts' counts a volt, and the true zeros' offsets over the converters' zero on
/// AGND - the amps' per range, 100 uA to 10 A, and the volts'. Modelled on one meter's (docs/components/DCPower.md),
/// the small ranges' amps and the volts' scale made up near it.
pub const SIM_POWER_RATIO: f64 = 3.033;
pub const SIM_POWER_VOLTS_COUNTS: f64 = 6_247.0;
pub const SIM_POWER_ZEROS: [f64; 7] = [12.0, 25.0, 60.0, 147.0, 2_206.0, 174.0, 171.0];
pub const SIM_POWER_VOLTS_ZERO: f64 = 240.0;
/// The calibration id the simulator reports: its values need none.
const SIM_CAL: u32 = 0x5157;
/// How long a die probe pauses the simulated converter.
pub const PROBE_NS: u64 = 150 * MS;

/// A change to the simulated input, made from another thread.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Input(WireFunction, f64),
    Level(f64),
    ColdJunction(f64),
    Noise(f64),
    Die(Option<f64>),
    SenseOpen(bool),
    Calibrated(bool),
}

/// A handle on a simulator's inputs for another thread (the simulator itself runs in the core's): a change takes
/// effect at the simulator's next poll.
#[derive(Clone, Debug, Default)]
pub struct SimRemote(Arc<Mutex<Vec<Change>>>);

impl SimRemote {
    pub fn set_input(&self, function: WireFunction, value: f64) {
        self.push(Change::Input(function, value));
    }

    /// The same input on every function, as one signal at the terminals each function reads in its own way.
    pub fn set_all(&self, value: f64) {
        for f in WireFunction::ALL {
            self.push(Change::Input(f, value));
        }
    }

    /// The level of frequency's and period's signal ([`SimConverter::set_level`]).
    pub fn set_level(&self, volts: f64) {
        self.push(Change::Level(volts));
    }

    pub fn set_cold_junction(&self, c: f64) {
        self.push(Change::ColdJunction(c));
    }

    pub fn set_noise(&self, share: f64) {
        self.push(Change::Noise(share));
    }

    /// The die temperature a probe reads (degrees C); `None`: the converter has no die sensor.
    pub fn set_die(&self, c: Option<f64>) {
        self.push(Change::Die(c));
    }

    /// Sense HI unwired: DC power with its volts at the load finds no drop it can trust.
    pub fn set_sense_open(&self, open: bool) {
        self.push(Change::SenseOpen(open));
    }

    /// Whether the meter has its calibration: without it every conversion comes from a nominal scale, and says so.
    pub fn set_calibrated(&self, yes: bool) {
        self.push(Change::Calibrated(yes));
    }

    fn push(&self, c: Change) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(c);
    }

    fn take(&self) -> Vec<Change> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// How real the simulation is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Ideal,
    Dm858,
}

/// Mains hum on the DC voltage input: `volts` peak at `hz`, at phase `phase` (radians) at time 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hum {
    pub volts: f64,
    pub hz: f64,
    pub phase: f64,
}

/// A stretch of a piecewise signal: from `t` it approaches `target` with the time constant `tau` (seconds; 0: at once).
/// `big` is the signal's integral from time 0 to `t`, `s` its value at `t`.
#[derive(Clone, Copy, Debug)]
struct Seg {
    t: u64,
    big: f64,
    s: f64,
    target: f64,
    tau: f64,
}

impl Seg {
    fn dt(&self, x: u64) -> f64 {
        x.saturating_sub(self.t) as f64 * 1e-9
    }

    fn value(&self, x: u64) -> f64 {
        if self.tau <= 0.0 {
            self.target
        } else {
            self.target + (self.s - self.target) * (-self.dt(x) / self.tau).exp()
        }
    }

    fn integral(&self, x: u64) -> f64 {
        let dt = self.dt(x);
        if self.tau <= 0.0 {
            self.big + self.target * dt
        } else {
            self.big + self.target * dt + (self.s - self.target) * self.tau * (1.0 - (-dt / self.tau).exp())
        }
    }
}

/// A signal's history, kept as far back as a conversion can reach.
#[derive(Clone, Debug)]
struct Log {
    segs: Vec<Seg>,
}

impl Log {
    fn new(v: f64) -> Self {
        Self { segs: vec![Seg { t: 0, big: 0.0, s: v, target: v, tau: 0.0 }] }
    }

    fn at(&self, x: u64) -> &Seg {
        let i = self.segs.partition_point(|s| s.t <= x);
        &self.segs[i.saturating_sub(1)]
    }

    fn integral(&self, x: u64) -> f64 {
        self.at(x).integral(x)
    }

    /// The signal's mean over `[a, b]`; exactly its value over a constant stretch.
    fn mean(&self, a: u64, b: u64) -> f64 {
        let seg = self.at(b);
        if b <= a || (seg.t <= a && (seg.tau <= 0.0 || seg.s == seg.target)) {
            return seg.value(b);
        }
        (self.integral(b) - self.integral(a)) / ((b - a) as f64 * 1e-9)
    }

    /// From `t` on, approach `target` with `tau`; what was planned for `t` and later is dropped.
    fn set(&mut self, t: u64, target: f64, tau: f64) {
        while self.segs.len() > 1 && self.segs.last().is_some_and(|s| s.t >= t) {
            self.segs.pop();
        }
        let last = self.segs[self.segs.len() - 1];
        if last.t >= t {
            self.segs[0] = Seg { t: last.t, big: last.big, s: target, target, tau };
            return;
        }
        self.segs.push(Seg { t, big: last.integral(t), s: last.value(t), target, tau });
    }

    /// Forgets what lies wholly before `t`.
    fn prune(&mut self, t: u64) {
        let i = self.segs.partition_point(|s| s.t <= t);
        if i > 1 {
            self.segs.drain(..i - 1);
        }
    }
}

/// The converter's free-running grid: conversion `j` ends at `t0 + (j + 1)` periods.
#[derive(Clone, Copy, Debug)]
struct Grid {
    t0: u64,
    ticks: u64,
    next: u64,
}

impl Grid {
    fn end(&self, j: u64) -> u64 {
        self.t0 + ticks_ns((j + 1) * self.ticks)
    }
}

/// A counter gate, worked out when it starts.
#[derive(Clone, Copy, Debug)]
struct Gate {
    end: u64,
    aperture: u64,
    value: f64,
    truth: f64,
    /// frequency and period: the hertz counted, none without a signal the range counts, and the range asked for
    hz: Option<f64>,
    fit: Fit,
}

/// The simulated front end.
#[derive(Clone, Debug)]
pub struct SimConverter {
    profile: Profile,
    cfg: Config,
    epoch: u32,
    timing: Timing,
    /// the conversions a value holds: the period's own and the filter's memory
    memory: u64,
    t_cfg: u64,
    /// the configuration has settled from here on
    t_settled: u64,
    relay_end: u64,
    tau: f64,
    now: u64,
    grid: Grid,
    gate: Option<Gate>,
    /// the next conversion's index in the epoch
    index: u64,
    inputs: [f64; 14],
    cold_junction: f64,
    /// frequency's and period's signal: a sine of so many volts RMS, and what the front end makes of it
    level: f64,
    level_seen: counter::Input,
    duty: f64,
    hum: Option<Hum>,
    noise: f64,
    /// every this many conversions one is PEAKS_OVER (0: none)
    peaks_every: u64,
    /// how far from zero the current goes, where told ([`Self::set_current`])
    peak: Option<f64>,
    /// the converter chip's temperature a die probe reads (none: no die sensor), and a probe's result with the time it
    /// is there
    die: Option<f64>,
    die_found: Option<(u64, f64)>,
    /// Sense HI unwired (DC power with its volts at the load); the simulated load has no current path to drop
    sense_open: bool,
    calibrated: bool,
    seen: Log,
    truth: Log,
    /// Ideal: every conversion not yet fetched; Dm858: the result register
    queue: VecDeque<Conversion>,
    lost: u64,
    rng: u64,
    remote: SimRemote,
}

impl SimConverter {
    /// A simulator configured for DCV 10 V at Medium at time 0, every input 0.
    pub fn new(profile: Profile, seed: u64) -> Self {
        let cfg = Config {
            function: WireFunction::Dcv,
            range: 2,
            rate: WireRate::Medium,
            sensor: SensorType::TcK,
            chop: true,
            dcv_input: Default::default(),
            power_sense: false,
        };
        let mut s = Self {
            profile,
            cfg,
            epoch: 0,
            timing: timing::timing(&cfg),
            memory: 1,
            t_cfg: 0,
            t_settled: 0,
            relay_end: 0,
            tau: 0.0,
            now: 0,
            grid: Grid { t0: 0, ticks: timing::period_ticks(&cfg), next: 0 },
            gate: None,
            index: 0,
            inputs: [0.0; 14],
            cold_junction: 25.0,
            level: 0.05,
            level_seen: counter::Input::new(0),
            duty: 50.0,
            hum: None,
            noise: 0.0,
            peaks_every: 0,
            peak: None,
            die: None,
            die_found: None,
            sense_open: false,
            calibrated: true,
            seen: Log::new(0.0),
            truth: Log::new(0.0),
            queue: VecDeque::new(),
            lost: 0,
            rng: seed ^ 0x9e37_79b9_7f4a_7c15,
            remote: SimRemote::default(),
        };
        s.timing = s.timing_for(&cfg);
        s.memory = 1 + s.timing.discard as u64;
        s
    }

    pub fn profile(&self) -> Profile {
        self.profile
    }

    /// A handle that changes the inputs from another thread.
    pub fn remote(&self) -> SimRemote {
        self.remote.clone()
    }

    /// The configuration the simulator runs: what its conversions were really taken in.
    pub fn config(&self) -> Config {
        self.cfg
    }

    /// The input of `function` from `now_ns` on: volts, amperes, ohms, farads, hertz, seconds; the hot junction in
    /// degrees C for a thermocouple, ohms for the other sensors.
    pub fn set_input(&mut self, function: WireFunction, value: f64, now_ns: u64) {
        self.advance(now_ns);
        self.inputs[function as usize] = value;
        if matches!(function, WireFunction::Dci | WireFunction::Aci) {
            self.peak = None;
        }
        if self.feeds(function) {
            self.retarget();
        }
    }

    /// The current from `now_ns` on, whole: its DC `mean`, the RMS of its AC part `ac` and the `peak` it reaches from
    /// zero. DC current and DC power read the mean, AC current the AC part, AC power both; the conversions of AC
    /// current and power carry the peak, PEAKS_OVER where the range's converter does not take it (`range::peak_to`).
    pub fn set_current(&mut self, mean: f64, ac: f64, peak: f64, now_ns: u64) {
        self.set_input(WireFunction::Dci, mean, now_ns);
        self.set_input(WireFunction::Aci, ac, now_ns);
        self.peak = Some(peak);
    }

    /// The power functions' volts and amps: DC power the DC volts' and current's inputs, AC power the AC volts' and
    /// the RMS of both currents' (in phase).
    fn power_inputs(&self) -> Option<(f64, f64)> {
        let (v, i) = match self.cfg.function {
            WireFunction::DcPower => (WireFunction::Dcv, WireFunction::Dci),
            WireFunction::AcPower => (WireFunction::Acv, WireFunction::Aci),
            _ => return None,
        };
        let amps = self.inputs[i as usize];
        let dc = if i == WireFunction::Aci { self.inputs[WireFunction::Dci as usize] } else { 0.0 };
        Some((self.inputs[v as usize], if dc == 0.0 { amps } else { amps.hypot(dc) }))
    }

    /// The power functions' counts as the stock front end's watch gives them (`Debug::PowerCounts`): the inputs over
    /// the modelled unit's zeros, the amps on AC current's scale from its file (the user's points left out: they are
    /// the meter's reading, not the chip) times [`SIM_POWER_RATIO`] from 1 A up, the volts on its own scale.
    fn power_counts(&self) -> Option<PowerCounts> {
        let (volts, amps) = self.power_inputs()?;
        let range = self.cfg.range.max(0);
        // (no edits: the factory's points alone)
        let chip = super::calibration::UserCal::default();
        let aci = super::calibration::power_cal(range, super::model::model(), &chip)
            .map_or(range::full_scale(WireFunction::Aci, range) / 100_000.0, |c| c.amps_per_count);
        let ratio = if super::stock_config::power_drops_ad2rg(range) { SIM_POWER_RATIO } else { 1.0 };
        Some(PowerCounts {
            amps: amps / (ratio * aci) + SIM_POWER_ZEROS.get(range as usize).copied().unwrap_or(0.0),
            volts: volts * SIM_POWER_VOLTS_COUNTS + SIM_POWER_VOLTS_ZERO,
            n: 32,
            range,
            sense: None,
        })
    }

    /// An input the configured function reads: its own, or a power function's volts or amps.
    fn feeds(&self, f: WireFunction) -> bool {
        f == self.cfg.function
            || match self.cfg.function {
                WireFunction::DcPower => matches!(f, WireFunction::Dcv | WireFunction::Dci),
                WireFunction::AcPower => matches!(f, WireFunction::Acv | WireFunction::Aci | WireFunction::Dci),
                _ => false,
            }
    }

    pub fn input(&self, function: WireFunction) -> f64 {
        self.inputs[function as usize]
    }

    /// The thermocouple's cold junction (degrees C) from `now_ns` on.
    pub fn set_cold_junction(&mut self, c: f64, now_ns: u64) {
        self.advance(now_ns);
        self.cold_junction = c;
        if self.cfg.function == WireFunction::Sensor {
            self.retarget();
        }
    }

    /// The level of frequency's and period's signal, volts RMS of a sine (50 mV until set): the range it asks for. A
    /// gate takes it when it starts.
    pub fn set_level(&mut self, volts: f64) {
        self.level = volts;
    }

    /// The counter input's duty cycle in percent.
    pub fn set_duty(&mut self, pct: f64) {
        self.duty = pct;
    }

    /// Mains hum on the DC voltage input; set it before measuring (it applies to all time).
    pub fn set_hum(&mut self, hum: Option<Hum>) {
        self.hum = hum;
    }

    /// Noise per conversion, a share of the range's full scale (rms); the DM858 profile only.
    pub fn set_noise(&mut self, share: f64) {
        self.noise = share;
    }

    /// Marks every `n`th conversion PEAKS_OVER (none with 0): the meter's peaks watch on a swing clipped past the
    /// range, which flags the conversions after a peak, not those between.
    pub fn set_peaks_every(&mut self, n: u64) {
        self.peaks_every = n;
    }

    /// The die temperature a probe reads (degrees C); `None`: the converter has no die sensor (the default).
    pub fn set_die(&mut self, c: Option<f64>) {
        self.die = c;
    }

    /// Conversions overwritten in the result register before they were fetched (not counting those of an epoch a
    /// configure ended).
    pub fn lost(&self) -> u64 {
        self.lost
    }

    fn timing_for(&self, cfg: &Config) -> Timing {
        let t = timing::timing(cfg);
        match self.profile {
            Profile::Ideal => Timing { settle_ns: 0, discard: 0, tail_ns: 0, ..t },
            Profile::Dm858 => t,
        }
    }

    fn is_counter(f: WireFunction) -> bool {
        matches!(f, WireFunction::Freq | WireFunction::Period | WireFunction::Cap)
    }

    fn is_tc(&self) -> bool {
        self.cfg.function == WireFunction::Sensor && self.cfg.sensor.is_tc()
    }

    /// What the converter is to read of the input: a thermocouple's EMF in volts, else the input.
    fn target(&self) -> f64 {
        if let Some((v, i)) = self.power_inputs() {
            return v * i;
        }
        let u = self.inputs[self.cfg.function as usize];
        if self.is_tc() {
            match (tc_emf(self.cfg.sensor, u), tc_emf(self.cfg.sensor, self.cold_junction)) {
                (Some(h), Some(c)) => (h - c) * 1e-3,
                _ => f64::NAN,
            }
        } else {
            u
        }
    }

    /// The input changed at `self.now`: the converter sees it behind the relays and the RC.
    fn retarget(&mut self) {
        let target = self.target();
        let at = self.now.max(self.relay_end);
        self.seen.set(at, target, self.tau);
        self.truth.set(self.now, target, 0.0);
    }

    fn full_scale(&self) -> f64 {
        match self.cfg.function {
            WireFunction::Cont => 1000.0,
            WireFunction::Diode => 2.0,
            WireFunction::Sensor if self.is_tc() => 0.1,
            WireFunction::Sensor => 1000.0,
            f => range::full_scale(f, self.cfg.range),
        }
    }

    /// Where the converter runs out: AD2's rail on a sine on ACV 100 mV to 10 V (range::ceiling), else 1.5 x full
    /// scale.
    fn rail(&self) -> f64 {
        let f = self.cfg.function;
        let c = range::ceiling(f, self.cfg.range);
        self.full_scale() * if c.is_finite() { c } else { 1.5 }
    }

    fn next_u64(&mut self) -> u64 {
        // splitmix64
        self.rng = self.rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A standard normal number (Box-Muller).
    fn gauss(&mut self) -> f64 {
        let u1 = ((self.next_u64() >> 11) as f64 + 1.0) / (1u64 << 53) as f64;
        let u2 = (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }

    fn noise_sample(&mut self) -> f64 {
        if self.profile == Profile::Dm858 && self.noise > 0.0 {
            self.noise * self.full_scale() * self.gauss()
        } else {
            0.0
        }
    }

    /// The hum's integral from time 0 to `x`.
    fn hum_integral(&self, x: u64) -> f64 {
        let Some(h) = self.hum else { return 0.0 };
        if self.profile != Profile::Dm858 || !matches!(self.cfg.function, WireFunction::Dcv | WireFunction::Sensor) {
            return 0.0;
        }
        let w = std::f64::consts::TAU * h.hz;
        h.volts / w * (h.phase.cos() - (w * x as f64 * 1e-9 + h.phase).cos())
    }

    /// The count a converter would give for `v`: what the factory's points count for it (the simulator has no
    /// converter); none where no points decode the function, or for no value.
    fn count_of(&self, v: f64) -> Option<f64> {
        let user = super::calibration::UserCal::default();
        v.is_finite()
            .then(|| super::calibration::count_for(self.cfg.function, self.cfg.range, v, super::model::model(), &user))
            .flatten()
    }

    /// A conversion ending at `e`.
    fn convert(&mut self, e: u64) -> Conversion {
        let p = ticks_ns(self.grid.ticks);
        let a = e.saturating_sub(p * self.memory);
        let span = (e - a) as f64 * 1e-9;
        let mut v = self.seen.mean(a, e);
        if span > 0.0 {
            v += (self.hum_integral(e) - self.hum_integral(a)) / span;
        }
        v += self.noise_sample();
        let truth = Truth { value: self.truth.mean(e.saturating_sub(p), e), settled: a >= self.t_settled };
        let mut flags = ConvFlags::NONE;
        if self.peaks_every > 0 && self.index.is_multiple_of(self.peaks_every) {
            flags.insert(ConvFlags::PEAKS_OVER);
        }
        let takes = range::peak_to(self.cfg.function, self.cfg.range);
        // (what the meter's conversions say of it: at least that, the converter's doubts off)
        let (offset, noise) = range::peak_doubt(self.cfg.range);
        let offset = if self.cfg.function == WireFunction::Aci { offset } else { 0.0 };
        let mean = self.inputs[WireFunction::Dci as usize].abs();
        let peak = self.peak.filter(|_| takes.is_finite());
        let seen = peak.map(|p| (mean - offset).max(0.0) + (p - mean - noise).max(0.0));
        let rail = self.rail();
        let power = self.power_inputs().map(|(volts, amps)| {
            // the watts with their noise, the amps carrying it
            let amps = if volts != 0.0 { v / volts } else { amps };
            if self.cfg.function == WireFunction::AcPower {
                PowerParts { volts: 0.0, amps: 0.0, volts_rms: volts, amps_rms: amps }
            } else {
                PowerParts { volts, amps, volts_rms: volts.abs(), amps_rms: f64::NAN }
            }
        });
        if self.cfg.function == WireFunction::DcPower && self.cfg.power_sense && self.sense_open {
            flags.insert(ConvFlags::SENSE_OPEN);
        }
        if !self.calibrated {
            flags.insert(ConvFlags::UNCAL);
        }
        if let Some(p) = power {
            // the amps' converter runs out, not the watts'
            let amps = if p.amps_rms.is_finite() { p.amps_rms } else { p.amps };
            if self.profile == Profile::Dm858 && amps.abs() > rail {
                flags.insert(ConvFlags::SATURATED);
            }
        } else if self.profile == Profile::Dm858 && v.abs() > rail {
            v = rail.copysign(v);
            flags.insert(ConvFlags::SATURATED);
        }
        // (a current whose mean is over already says so)
        if peak.is_some_and(|p| p > takes) && !flags.contains(ConvFlags::SATURATED) {
            flags.insert(ConvFlags::PEAKS_OVER);
        }
        match self.cfg.function {
            WireFunction::Cont if v > 1200.0 => flags.insert(ConvFlags::OVERLOAD),
            WireFunction::Diode if v > 2.4 => flags.insert(ConvFlags::OVERLOAD),
            _ => {}
        }
        let code = if rail.is_finite() && rail > 0.0 { (v / rail * 8_388_607.0).round() as i64 } else { 0 };
        let aux = self.is_tc().then_some(self.cold_junction as f32);
        Conversion {
            epoch: self.epoch,
            index: self.index,
            t_end_ns: e,
            aperture_ns: p,
            value: v,
            code,
            flags,
            aux,
            power,
            peak: seen,
            count: self.count_of(v),
            truth: Some(truth),
        }
    }

    /// The counter gate that starts at `s`.
    fn start_gate(&mut self, s: u64) -> Gate {
        let mut len = ticks_ns(self.grid.ticks);
        let u = self.inputs[self.cfg.function as usize];
        match self.cfg.function {
            WireFunction::Cap => {
                let value = u + self.noise_sample();
                Gate { end: s + len, aperture: len, value, truth: u, hz: None, fit: Fit::Here }
            }
            f => {
                let period = f == WireFunction::Period;
                let hz = if period { 1.0 / u } else { u };
                let signal = hz.is_finite() && hz > 0.0;
                let look = Look::sine(self.cfg.range, if signal { self.level } else { 0.0 });
                // what the counter and the looks say (`counter::Input`), gate after gate until it tells a reading
                let (mut from, mut over, mut t) = (s, s, s);
                let mut look_at = if self.level_seen.is_new() { s } else { s + counter::LOOK_NS };
                loop {
                    // a gate opens on an edge and closes on the first edge after its length: whole cycles
                    let counts = signal && self.level_seen.passes(self.level);
                    let first = (from as f64 * 1e-9 * hz).ceil() / hz;
                    let n = (len as f64 * 1e-9 * hz).ceil().max(1.0);
                    let end = ((first + n / hz) * 1e9).round() as u64;
                    // (asked every 10 ms, as the meter's front end is)
                    let next = look_at.min(t + 10_000_000);
                    let done = counts && end <= next;
                    t = if done { end } else { next };
                    let looks = !done && t == look_at;
                    let ticks = (n / hz * SYSCLK_HZ as f64).round().max(1.0);
                    let gate = if done {
                        let high = (ticks * self.duty / 100.0) as u32;
                        counter::Gate::Done(Count { cycles: n as u32, high, ticks: ticks as u32 })
                    } else if self.level_seen.is_new() {
                        counter::Gate::Void
                    } else if counts && t as f64 * 1e-9 >= first {
                        counter::Gate::Running
                    } else {
                        counter::Gate::Waiting
                    };
                    let next = self.level_seen.step(gate, t - from, len, looks.then_some(look));
                    if looks {
                        look_at += counter::LOOK_NS;
                    }
                    if done && len == ticks_ns(self.grid.ticks) {
                        over = t;
                    }
                    if let Some(start) = next.start {
                        from = t;
                        len = ticks_ns(start.ticks.unwrap_or(self.grid.ticks));
                    }
                    if let Some((count, fit)) = next.tell {
                        let Some(count) = count else {
                            return Gate { end: t, aperture: t - s, value: f64::NAN, truth: u, hz: None, fit };
                        };
                        let hertz = count.hz(SYSCLK_HZ as f64);
                        let value = if period { 1.0 / hertz } else { hertz };
                        // (since the start of its gate: a count may have waited for a look)
                        let aperture = ticks_ns(count.ticks.into()) + (t - over);
                        return Gate { end: t, aperture, value, truth: u, hz: Some(hz), fit };
                    }
                }
            }
        }
    }

    fn deliver(&mut self, c: Conversion) {
        self.index += 1;
        if self.profile == Profile::Dm858 && self.queue.pop_back().is_some() {
            self.lost += 1;
        }
        self.queue.push_back(c);
    }

    /// Runs the converter up to `now`, then takes the changes a remote made.
    fn advance(&mut self, now: u64) {
        self.run_to(now);
        for c in self.remote.take() {
            match c {
                Change::Input(f, v) => {
                    self.inputs[f as usize] = v;
                    if self.feeds(f) {
                        self.retarget();
                    }
                }
                Change::Level(v) => self.level = v,
                Change::SenseOpen(open) => self.sense_open = open,
                Change::Calibrated(yes) => self.calibrated = yes,
                Change::ColdJunction(c) => {
                    self.cold_junction = c;
                    if self.cfg.function == WireFunction::Sensor {
                        self.retarget();
                    }
                }
                Change::Noise(n) => self.noise = n,
                Change::Die(c) => self.die = c,
            }
        }
    }

    fn run_to(&mut self, now: u64) {
        let now = now.max(self.now);
        self.now = now;
        if Self::is_counter(self.cfg.function) {
            while let Some(g) = self.gate.filter(|g| g.end <= now) {
                let mut flags = ConvFlags::NONE;
                if self.cfg.function != WireFunction::Cap {
                    if g.hz.is_none() && g.fit != Fit::Over {
                        flags.insert(ConvFlags::NO_SIGNAL);
                    }
                    match g.fit {
                        Fit::Here => {}
                        Fit::Over => flags.insert(ConvFlags::RANGE_UP),
                        Fit::Under => flags.insert(ConvFlags::RANGE_DOWN),
                    }
                }
                let c = Conversion {
                    epoch: self.epoch,
                    index: self.index,
                    t_end_ns: g.end,
                    aperture_ns: g.aperture,
                    value: g.value,
                    code: 0,
                    flags,
                    aux: g.hz.map(|_| self.duty as f32),
                    power: None,
                    peak: None,
                    count: self.count_of(g.value),
                    truth: Some(Truth { value: g.truth, settled: g.end.saturating_sub(g.aperture) >= self.t_settled }),
                };
                self.deliver(c);
                // the meter restarts the counter when it fetches a gate; the ideal one at once
                let next = if self.profile == Profile::Ideal { g.end } else { now };
                self.gate = Some(self.start_gate(next));
                if self.profile == Profile::Dm858 {
                    break;
                }
            }
            // gates take the input when they start: no history needed
            self.seen.prune(now);
            self.truth.prune(now);
            return;
        }
        loop {
            let e = self.grid.end(self.grid.next);
            if e > now {
                break;
            }
            self.grid.next += 1;
            if e <= self.t_cfg {
                continue;
            }
            let c = self.convert(e);
            self.deliver(c);
        }
        // the next conversion reaches back `memory` periods at most
        let keep = self.grid.end(self.grid.next).saturating_sub(2 * ticks_ns(self.grid.ticks) * self.memory);
        self.seen.prune(keep);
        self.truth.prune(keep);
    }

    /// When the next conversion is due.
    fn due(&self) -> u64 {
        if Self::is_counter(self.cfg.function) {
            return self.gate.map_or(u64::MAX, |g| g.end);
        }
        let mut j = self.grid.next;
        loop {
            let e = self.grid.end(j);
            if e > self.t_cfg {
                return e;
            }
            j += 1;
        }
    }
}

impl Converter for SimConverter {
    fn configure(&mut self, cfg: Config, now_ns: u64) -> Result<Configured, FrontEndError> {
        let n = range::range_count(cfg.function);
        let valid = if n == 0 { cfg.range == 0 } else { cfg.range >= 0 && (cfg.range as usize) < n };
        if !valid {
            return Err(FrontEndError::Invalid);
        }
        // the epoch ends: what it converted and nobody fetched is dropped, not lost
        let lost = self.lost;
        self.advance(now_ns);
        self.lost = lost;
        let now = self.now;
        let was = self.cfg.function;
        let was_counter = Self::is_counter(was);
        self.epoch += 1;
        self.index = 0;
        self.queue.clear();
        self.cfg = cfg;
        self.t_cfg = now;
        self.timing = self.timing_for(&cfg);
        self.memory = 1 + self.timing.discard as u64;
        self.t_settled = now + self.timing.settle_ns;
        let ticks = timing::period_ticks(&cfg);
        if Self::is_counter(cfg.function) {
            self.grid = Grid { t0: now, ticks, next: 0 };
            let level = matches!(was, WireFunction::Freq | WireFunction::Period);
            self.level_seen = if level { self.level_seen.on(cfg.range) } else { counter::Input::new(cfg.range) };
            self.gate = Some(self.start_gate(self.t_settled));
        } else if self.profile == Profile::Ideal || was_counter || ticks != self.grid.ticks {
            // a new period restarts the converter; the same one runs on through the configure
            self.grid = Grid { t0: now, ticks, next: 0 };
        }
        match self.profile {
            Profile::Ideal => {
                self.relay_end = now;
                self.tau = 0.0;
                self.seen.set(now, 0.0, 0.0);
            }
            Profile::Dm858 => {
                let settle = self.timing.settle_ns;
                let relay = RELAY_NS.min(settle / 4);
                self.relay_end = now + relay;
                self.tau = (settle - relay) as f64 * 1e-9 / SETTLE_TAUS;
                self.seen.set(now, 0.0, 0.0);
            }
        }
        self.retarget();
        Ok(Configured { epoch: self.epoch, timing: self.timing, cal: SIM_CAL })
    }

    fn poll(&mut self, now_ns: u64) -> Result<Poll, FrontEndError> {
        self.advance(now_ns);
        Ok(match self.queue.pop_front() {
            Some(c) => Poll::New(c),
            None => Poll::Pending { due_ns: self.due() },
        })
    }

    /// The die probe: the converter pauses for PROBE_NS and starts over on the input after it, a new epoch; a
    /// counter's gates run on through it, nothing paused.
    fn probe_die(&mut self, now_ns: u64) -> Result<Option<Configured>, FrontEndError> {
        // as at a configure: what the epoch converted and nobody fetched is dropped, not lost (and a die set from
        // another thread is taken in first)
        let lost = self.lost;
        self.advance(now_ns);
        self.lost = lost;
        let Some(c) = self.die else { return Err(FrontEndError::Unsupported) };
        let now = self.now;
        if Self::is_counter(self.cfg.function) {
            self.die_found = Some((now, c));
            return Ok(None);
        }
        self.epoch += 1;
        self.index = 0;
        self.queue.clear();
        self.t_cfg = now;
        self.grid = Grid { t0: now + PROBE_NS, ticks: self.grid.ticks, next: 0 };
        self.die_found = Some((now + PROBE_NS, c));
        Ok(Some(Configured { epoch: self.epoch, timing: self.timing, cal: SIM_CAL }))
    }

    fn take_die(&mut self) -> Option<f64> {
        let (at, c) = self.die_found?;
        if self.now < at {
            return None;
        }
        self.die_found = None;
        Some(c)
    }

    /// The acquisition bytes of a pretend chip: the input's bits and a noise word, so a debug page has something to
    /// show; no registers.
    fn debug(&mut self, req: Debug) -> Result<DebugReply, FrontEndError> {
        match req {
            Debug::ReadAd => {
                let mut bytes = [0u8; 16];
                bytes[0..8].copy_from_slice(&self.inputs[self.cfg.function as usize].to_bits().to_le_bytes());
                bytes[8..16].copy_from_slice(&self.next_u64().to_le_bytes());
                Ok(DebugReply::Ad(AdRaw { bytes, len: 16 }))
            }
            Debug::LastError | Debug::LastDebug => Ok(DebugReply::Text(None)),
            Debug::PowerCounts => Ok(DebugReply::PowerCounts(self.power_counts())),
            _ => Err(FrontEndError::Unsupported),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(function: WireFunction, range: i8, rate: WireRate) -> Config {
        Config {
            function,
            range,
            rate,
            sensor: SensorType::TcK,
            chop: true,
            dcv_input: Default::default(),
            power_sense: false,
        }
    }

    /// Polls every `step` from `from` to `to`, collecting every conversion.
    fn run(s: &mut SimConverter, from: u64, to: u64, step: u64) -> Vec<Conversion> {
        let mut out = Vec::new();
        let mut t = from;
        while t <= to {
            while let Poll::New(c) = s.poll(t).unwrap() {
                out.push(c);
            }
            t += step;
        }
        out
    }

    /// A die probe pauses the converter for PROBE_NS - nothing converts meanwhile - and it starts over on the input
    /// after, a new epoch; the temperature is there once the pause ends, once. Without a die sensor: not implemented;
    /// a counter's gates run on through it.
    #[test]
    fn a_die_probe_pauses_the_converter_and_gives_the_temperature_once() {
        let mut s = SimConverter::new(Profile::Ideal, 1);
        s.set_input(WireFunction::Dcv, 1.5, 0);
        let c = s.configure(cfg(WireFunction::Dcv, 1, WireRate::Medium), 0).unwrap();
        assert_eq!(s.probe_die(10 * MS), Err(FrontEndError::Unsupported), "no die sensor by default");
        s.set_die(Some(31.5));
        run(&mut s, 0, 20 * MS, MS);
        let p = s.probe_die(20 * MS).unwrap().expect("a pause");
        assert_eq!(p.epoch, c.epoch + 1);
        assert_eq!(s.take_die(), None, "not before the pause ends");
        let got = run(&mut s, 21 * MS, 20 * MS + PROBE_NS + 30 * MS, MS);
        assert_eq!(
            got[0].t_end_ns,
            20 * MS + PROBE_NS + 6_250_000,
            "the first conversion ends a period after the pause"
        );
        assert!(got.iter().all(|c| c.epoch == p.epoch && (c.value - 1.5).abs() < 1e-12));
        assert_eq!((got[0].index, got.len()), (0, 4));
        assert_eq!(s.take_die(), Some(31.5));
        assert_eq!(s.take_die(), None, "once");
        // a counter: read on the side
        s.configure(cfg(WireFunction::Freq, 0, WireRate::Medium), 400 * MS).unwrap();
        assert_eq!(s.probe_die(410 * MS), Ok(None));
        assert_eq!(s.take_die(), Some(31.5));
    }

    /// Power's counts as the meter's watch gives them: the inputs over the modelled unit's zeros, the amps from 1 A up
    /// on AC current's scale times its own reference ratio, the volts on its own scale; none outside power.
    #[test]
    fn power_s_counts_carry_the_modelled_unit_s_zeros_and_scales() {
        let mut s = SimConverter::new(Profile::Ideal, 1);
        s.set_input(WireFunction::Dcv, 10.0, 0);
        s.set_input(WireFunction::Dci, 2.0, 0);
        let counts = |s: &mut SimConverter| match s.debug(Debug::PowerCounts).unwrap() {
            DebugReply::PowerCounts(c) => c,
            r => panic!("{r:?}"),
        };
        s.configure(cfg(WireFunction::Dcv, 2, WireRate::Medium), 0).unwrap();
        assert_eq!(counts(&mut s), None, "not power");
        for (range, ratio) in [(5, SIM_POWER_RATIO), (3, 1.0)] {
            s.configure(cfg(WireFunction::DcPower, range, WireRate::Medium), 0).unwrap();
            let c = counts(&mut s).expect("power's counts");
            let aci = range::full_scale(WireFunction::Aci, range) / 100_000.0;
            assert_eq!((c.range, c.n, c.sense), (range, 32, None));
            let amps = 2.0 / (ratio * aci) + SIM_POWER_ZEROS[range as usize];
            assert!((c.amps - amps).abs() < 1e-6, "range {range}: {} for {amps}", c.amps);
            assert!((c.volts - (10.0 * SIM_POWER_VOLTS_COUNTS + SIM_POWER_VOLTS_ZERO)).abs() < 1e-9);
        }
    }

    #[test]
    fn ideal_converts_on_time_and_exactly() {
        let mut s = SimConverter::new(Profile::Ideal, 1);
        s.set_input(WireFunction::Dcv, 1.5, 0);
        let c = s.configure(cfg(WireFunction::Dcv, 1, WireRate::Medium), 10 * MS).unwrap();
        assert_eq!((c.timing.settle_ns, c.timing.discard), (0, 0));
        let got = run(&mut s, 10 * MS, 110 * MS, MS);
        assert_eq!(got.len(), 16, "16 conversions of 6.25 ms in 100 ms");
        for (i, c) in got.iter().enumerate() {
            assert_eq!((c.epoch, c.index), (c.epoch, i as u64));
            assert_eq!(c.t_end_ns, 10 * MS + (i as u64 + 1) * 6_250_000);
            assert!((c.value - 1.5).abs() < 1e-12 && c.truth.unwrap().settled, "{c:?}");
        }
    }

    #[test]
    fn a_late_poll_loses_conversions_on_the_meter_only() {
        for profile in [Profile::Dm858, Profile::Ideal] {
            let mut s = SimConverter::new(profile, 1);
            s.configure(cfg(WireFunction::Dcv, 2, WireRate::Medium), 0).unwrap();
            let before = run(&mut s, 0, 100 * MS, MS);
            // a 20 ms stall: three conversions land, the register keeps the last
            let after = run(&mut s, 120 * MS, 140 * MS, MS);
            let last = before.last().unwrap().index;
            match profile {
                Profile::Dm858 => {
                    assert_eq!(after[0].index, last + 3, "two conversions lost");
                    assert_eq!(after[0].t_end_ns, 118_750_000, "the one fetched is the latest");
                    assert_eq!(s.lost(), 2);
                }
                Profile::Ideal => {
                    assert_eq!(after[0].index, last + 1, "the ideal front end keeps them all");
                    assert_eq!(s.lost(), 0);
                }
            }
            let all: Vec<u64> = before.iter().chain(&after).map(|c| c.index).collect();
            assert!(all.windows(2).all(|w| w[1] > w[0]), "each conversion once, in order");
        }
    }

    #[test]
    fn mains_hum_averages_out_over_100_ms_and_not_over_25() {
        for hz in [50.0, 60.0] {
            for phase in [0.0, 1.0, 2.5] {
                let mut s = SimConverter::new(Profile::Dm858, 7);
                s.set_hum(Some(Hum { volts: 1.0, hz, phase }));
                s.configure(cfg(WireFunction::Dcv, 2, WireRate::Medium), 0).unwrap();
                let got = run(&mut s, 0, 400 * MS, MS);
                let settled: Vec<f64> = got.iter().skip(12).take(16).map(|c| c.value).collect();
                let mean = settled.iter().sum::<f64>() / 16.0;
                assert!(mean.abs() < 1e-9, "{hz} Hz, phase {phase}: {mean}");
                let fast = settled.iter().take(4).sum::<f64>() / 4.0;
                if hz == 50.0 && phase == 0.0 {
                    assert!(fast.abs() > 1e-3, "25 ms is 1.25 cycles of 50 Hz: {fast}");
                }
            }
        }
    }

    #[test]
    fn a_switch_settles_as_the_timing_table_says() {
        let mut s = SimConverter::new(Profile::Dm858, 3);
        s.set_input(WireFunction::Dcv, 5.0, 0);
        s.configure(cfg(WireFunction::Dcv, 2, WireRate::Medium), 0).unwrap();
        run(&mut s, 0, 300 * MS, MS);
        // a range change keeps AD1's period: the converter runs on and the first conversion straddles the switch
        let t_cfg = 303 * MS;
        let c = s.configure(cfg(WireFunction::Dcv, 3, WireRate::Medium), t_cfg).unwrap();
        let got = run(&mut s, t_cfg, t_cfg + 200 * MS, MS);
        assert!(got[0].t_start_ns() < t_cfg, "the first conversion began before the configure");
        assert!(!got[0].truth.unwrap().settled && (got[0].value - 5.0).abs() > 0.01);
        let ok = |x: &Conversion| x.t_start_ns() >= t_cfg + c.timing.settle_ns;
        let first = got.iter().position(ok).unwrap();
        for (k, x) in got.iter().enumerate().skip(first) {
            let settled = x.truth.unwrap().settled;
            assert_eq!(settled, k >= first + c.timing.discard as usize, "conversion {k}");
            if settled {
                assert!((x.value - 5.0).abs() < 5.0 * 1e-6, "{}", x.value);
            }
        }
        // a new period restarts it: ohms at Slow converts every 200 ms from the configure
        s.configure(cfg(WireFunction::Ohm2, 2, WireRate::Slow), 600 * MS).unwrap();
        let got = run(&mut s, 600 * MS, 1_000 * MS, MS);
        assert_eq!(got[0].t_end_ns, 800 * MS);
    }

    #[test]
    fn the_rail_saturates_on_the_meter() {
        // AC volts 1 V: AD2's rail on a sine at 147 % of the range
        for (profile, value, flags) in
            [(Profile::Dm858, 1.47, ConvFlags::SATURATED), (Profile::Ideal, 1.6, ConvFlags::NONE)]
        {
            let mut s = SimConverter::new(profile, 1);
            s.set_input(WireFunction::Acv, 1.6, 0);
            s.configure(cfg(WireFunction::Acv, 1, WireRate::Medium), 0).unwrap();
            let c = *run(&mut s, 0, 2_000 * MS, MS).last().unwrap();
            assert!((c.value - value).abs() < 1e-9 && c.flags == flags, "{profile:?}: {c:?}");
        }
    }

    #[test]
    fn counter_gates_end_on_whole_cycles() {
        let mut s = SimConverter::new(Profile::Dm858, 1);
        s.set_input(WireFunction::Freq, 1000.0, 0);
        s.configure(cfg(WireFunction::Freq, 0, WireRate::Medium), 0).unwrap();
        let got = run(&mut s, 0, 1_500 * MS, MS);
        assert!(got.len() >= 8);
        // (the first one waits for a look at the input after it)
        for c in &got[1..] {
            assert!((c.value - 1000.0).abs() < 1000.0 * 1e-5, "{}", c.value);
            assert_eq!(c.aperture_ns, 100 * MS, "100 whole cycles of 1 kHz");
            assert_eq!(c.aux, Some(50.0));
        }
        // 3.3 Hz: a 100 ms gate waits for a whole cycle
        s.set_input(WireFunction::Freq, 3.3, 1_500 * MS);
        s.configure(cfg(WireFunction::Freq, 0, WireRate::Medium), 1_500 * MS).unwrap();
        let c = run(&mut s, 1_500 * MS, 5_000 * MS, MS)[1];
        assert!((c.aperture_ns as f64 * 1e-9 - 1.0 / 3.3).abs() < 1e-6 && (c.value - 3.3).abs() < 1e-5);
        // nothing at the input: no signal, not 0 Hz
        s.set_input(WireFunction::Freq, 0.0, 5_000 * MS);
        s.configure(cfg(WireFunction::Freq, 0, WireRate::Medium), 5_000 * MS).unwrap();
        let c = run(&mut s, 5_000 * MS, 7_000 * MS, MS)[0];
        assert!(c.flags.contains(ConvFlags::NO_SIGNAL) && c.value.is_nan() && c.aux.is_none());
        // a period reads seconds
        s.set_input(WireFunction::Period, 1e-3, 7_000 * MS);
        s.configure(cfg(WireFunction::Period, 0, WireRate::Fast), 7_000 * MS).unwrap();
        let c = run(&mut s, 7_000 * MS, 7_400 * MS, MS)[0];
        assert!((c.value - 1e-3).abs() < 1e-8, "{}", c.value);
    }

    #[test]
    fn a_thermocouple_converts_every_period_with_its_cold_junction() {
        let mut s = SimConverter::new(Profile::Dm858, 1);
        s.set_input(WireFunction::Sensor, 500.0, 0);
        s.set_cold_junction(25.0, 0);
        s.configure(cfg(WireFunction::Sensor, 0, WireRate::Medium), 0).unwrap();
        let got = run(&mut s, 0, 1_000 * MS, MS);
        // the DC volt 100 mV row's conversions, one every 6.25 ms after the configure's settling
        assert!(got.len() > 100, "{}", got.len());
        let emf = (tc_emf(SensorType::TcK, 500.0).unwrap() - tc_emf(SensorType::TcK, 25.0).unwrap()) * 1e-3;
        for (k, c) in got.iter().enumerate() {
            assert_eq!(c.index, k as u64, "every conversion delivered");
            assert_eq!(c.aux, Some(25.0));
            if c.truth.unwrap().settled {
                assert!((c.value - emf).abs() < 1e-9, "{} V", c.value);
            }
        }
    }

    #[test]
    fn the_same_seed_runs_the_same() {
        let go = |seed| {
            let mut s = SimConverter::new(Profile::Dm858, seed);
            s.set_noise(1e-5);
            s.set_input(WireFunction::Dcv, 2.0, 0);
            s.configure(cfg(WireFunction::Dcv, 2, WireRate::Medium), 0).unwrap();
            run(&mut s, 0, 300 * MS, 3 * MS)
        };
        assert_eq!(go(5), go(5));
        assert_ne!(go(5), go(6));
    }

    #[test]
    fn a_remote_changes_the_input_at_the_next_poll() {
        let mut s = SimConverter::new(Profile::Ideal, 1);
        let remote = s.remote();
        s.configure(cfg(WireFunction::Dcv, 2, WireRate::Medium), 0).unwrap();
        remote.set_input(WireFunction::Dcv, 4.5);
        assert_eq!(s.input(WireFunction::Dcv), 0.0, "not before the next poll");
        run(&mut s, 0, 10 * MS, MS);
        assert_eq!(s.input(WireFunction::Dcv), 4.5);
        let got = run(&mut s, 11 * MS, 100 * MS, MS);
        assert!(got.iter().all(|c| c.value == 4.5));
    }

    #[test]
    fn autorange_is_the_core_s_job() {
        let mut s = SimConverter::new(Profile::Ideal, 1);
        assert_eq!(s.configure(cfg(WireFunction::Dcv, -1, WireRate::Medium), 0), Err(FrontEndError::Invalid));
        assert_eq!(s.configure(cfg(WireFunction::Dcv, 5, WireRate::Medium), 0), Err(FrontEndError::Invalid));
        assert!(s.configure(cfg(WireFunction::Cont, 0, WireRate::Medium), 0).is_ok());
    }
}
