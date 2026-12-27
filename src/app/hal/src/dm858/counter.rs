// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The HY3131's counter and its gate (the datasheet's section 14): what frequency, period and capacitance's oscillator
//! ranges count with.
//!
//! A gate starts with CTA at a preset and opens on the input's next edge. From there CTA counts SYSCLK, CTB the input's
//! cycles, CTC the ticks it is high. CTA's overflow is the end of the gate's length; the counter runs on to the end of
//! the cycle in progress, stops, and flags it (CTF, INTF's bit 0). So a gate holds whole cycles only, and what it says
//! of the input is good to a tick of SYSCLK over its length, however few the cycles. A counter stopped by its reader
//! has no such end: it cuts a cycle, which at 50 Hz is 20 ms of its window.

use std::cmp::Reverse;
use std::collections::VecDeque;

use super::timing::SYSCLK_HZ;

/// The first register of the counter's block, 14h to 1Dh: CTSTA, then CTC, CTB and CTA, three bytes each.
pub const CTSTA: u8 = 0x14;
/// CTA's first register: the preset goes in here, and INTF (1Eh) follows CTA.
pub const CTA: u8 = 0x1b;
/// INTF's CTF: the gate is over. Stopping a gate that runs (ENCTR = 0) sets it too.
const CTF: u8 = 0x01;
/// CTSTA's CTBOV: more cycles than CTB holds.
const CTBOV: u8 = 0x01;
/// Where the 24-bit CTA overflows.
const CTA_END: u32 = 0x100_0000;

/// A gate not over this long after its length has no signal: the edge that opens it or the one that ends it did not
/// come. An input from 2 Hz up always has both.
pub const NO_SIGNAL_NS: u64 = 1_000_000_000;

/// CTA's preset for a gate of `ticks` SYSCLK ticks: a multiple of 256, as only CTA<23:8> takes a preset.
pub const fn preset(ticks: u64) -> u32 {
    assert!(ticks > 0 && ticks < CTA_END as u64 && ticks.is_multiple_of(256));
    CTA_END - ticks as u32
}

/// What a gate counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    /// The input's whole cycles (CTB).
    pub cycles: u32,
    /// The SYSCLK ticks the input was high in them (CTC).
    pub high: u32,
    /// The SYSCLK ticks they took: the gate's length and the rest of the last cycle (CTA, from its preset).
    pub ticks: u32,
}

impl Count {
    /// The input's frequency in Hz, with SYSCLK at `clock_hz`.
    pub fn hz(&self, clock_hz: f64) -> f64 {
        f64::from(self.cycles) / f64::from(self.ticks) * clock_hz
    }

    /// The part of a cycle the input is high, %.
    pub fn duty_pct(&self) -> f64 {
        f64::from(self.high) / f64::from(self.ticks) * 100.0
    }
}

/// Where a gate is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Waiting for the input's first edge: CTA still at its preset.
    Waiting,
    /// Counting.
    Running,
    /// Over, on whole cycles.
    Done(Count),
    /// Over with nothing to tell: CTB overflowed, or the flag is that of a gate stopped while it ran.
    Void,
}

/// The gate started with `preset` by CTA and INTF: `None` once it is over. The counts are to be read then, not along
/// with the flag: ahead of it in one go they are read while the counter runs, their bytes one after the other, and the
/// length of a gate that ends in that moment comes out up to 50 us off.
pub fn running(preset: u32, cta: u32, intf: u8) -> Option<Gate> {
    if intf & CTF != 0 {
        return None;
    }
    Some(if cta == preset { Gate::Waiting } else { Gate::Running })
}

/// What the counter holds after the gate started with `preset` is over.
pub fn ended(preset: u32, ctsta: u8, ctc: u32, ctb: u32, cta: u32) -> Gate {
    // CTA counts on from 0 after its overflow: at the preset or above, it has not overflowed
    if ctsta & CTBOV != 0 || ctb == 0 || cta >= preset {
        return Gate::Void;
    }
    Gate::Done(Count { cycles: ctb, high: ctc, ticks: CTA_END - preset + cta })
}

/// AD2's samples run to this either way.
pub const AD2_TOP: i32 = 0x3_ffff;
/// ... and from where on a peak is at it.
const END: i32 = AD2_TOP / 40 * 39;
/// The time from a look to the next: an RMS result of the counters' rows (R29 = F0h), 4096 of AD2's samples.
pub const LOOK_NS: u64 = 53_333_333;
/// The looks the input's peaks are taken over: 0.53 s together, a cycle of 2 Hz.
const LOOKS: usize = 10;
/// Without an edge for so long a range does not count its input: one of 2.5 Hz up has had one by then.
const NO_EDGE_NS: u64 = 400_000_000;
/// The looks that hold a cycle of 3 Hz.
const TURNS: usize = 7;
/// The looks the pin has to fade back to 0 V, 3.2 s: it takes 0.5 to 0.8 s for a third each time.
const FADES: u8 = 60;
/// The ticks AD2 needs to see all of a pulse's height, 40 us (it sees half of 10 us, a tenth of 2 us).
const AD2_SEES: u32 = 197;
/// The shortest cycle that has its duty cycle right to a point on 10 V, 0.92 ms, and on the ranges over it, 5 us: the
/// tap of the 10 V range is slow, theirs is not.
const SLOW_EDGES: u32 = 4_500;
const FAST_EDGES: u32 = 25;
/// The longest cycle the comparator's thresholds are tried on, 40 ms: a trial of slower inputs takes seconds, and AD2
/// sees them well.
const TRIED: u32 = 196_608;
/// The gate of a trial, 5 ms: a multiple of 256 ticks.
const TRIAL_TICKS: u64 = 24_576;
/// Two counts nearer than this are of the same input: the data sheet's accuracy.
const SAME: f64 = 1e-4;
/// ... of one next to the noise of the 100 V and 750 V ranges, or a cycle more or less.
const ALIKE: f64 = 3e-4;

/// One look at the input beside the counter, over an RMS result: AD2's lowest and highest sample and the RMS root.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub lo: i32,
    pub hi: i32,
    pub root: f64,
}

impl Look {
    /// A sine of `volts` RMS on `range`.
    pub fn sine(range: i8, volts: f64) -> Self {
        let (mv_a_volt, unit) = pin(range);
        let rms = volts * mv_a_volt / 10.0 * f64::from(unit);
        let peak = (rms * std::f64::consts::SQRT_2).round() as i32;
        Self { lo: -peak.min(AD2_TOP + 1), hi: peak.min(AD2_TOP), root: rms.min(f64::from(AD2_TOP)) }
    }
}

/// The range an input asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// The one it is on.
    Here,
    /// The one over it: the input is over this one.
    Over,
    /// The one under it: this one does not count it, or takes ten times as much.
    Under,
}

/// A gate to start: the comparator's thresholds (R21), and its ticks where they are not the rate's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    pub r21: u8,
    pub ticks: Option<u64>,
}

/// What follows from a look or a gate.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Next {
    pub start: Option<Start>,
    /// A reading: the count, none where this range has none of its input, and the range the input asks for.
    pub tell: Option<(Option<Count>, Fit)>,
}

/// Where the comparator's thresholds sit: either side of 0 V, or both on one side of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Both,
    Above,
    Below,
}

const SIDES: [Side; 3] = [Side::Both, Side::Above, Side::Below];

/// A range at the pin the comparator and AD2 both read (PB4): the mV a volt of the input is there, and AD2's samples in
/// 10 mV. AD2's range is 0.2 V there on 100 mV, 1 V and 10 V, and 2.4 V on 100 V and 750 V (R25's input gain, R26's
/// reference gain).
const fn pin(range: i8) -> (f64, i32) {
    match range {
        0 => (1000.0, 13_107),
        1 => (100.0, 13_107),
        2 => (10.0, 13_107),
        3 => (10.0, 1_092),
        _ => (1.0, 1_092),
    }
}

/// The comparator's levels, in 10 mV at the pin: codes 8 to Dh, the taps of the reference ladder either side of 0 V
/// (the datasheet's section 12.1).
const LEVELS: [i32; 6] = [40, 20, 10, 6, 4, 2];

/// The thresholds of a level (R21): on both sides; or on one, the other threshold 20 mV on that side too, or 0 V under
/// the level of 20 mV itself.
const fn r21(level: usize, side: Side) -> u8 {
    let c = 8 + level as u8;
    let near = if level == 5 { 0x0e } else { 0x0f };
    match side {
        Side::Both => c << 4 | c,
        Side::Above => c << 4 | near,
        Side::Below => near << 4 | c,
    }
}

/// The tap behind a code of R21, in 10 mV on its own side of 0 V.
const fn tap(code: u8) -> i32 {
    match code {
        0xe => 0,
        0xf => -2,
        c => LEVELS[c as usize - 8],
    }
}

/// The lowest level (in [`LEVELS`]) a range's noise allows a side: the 100 V range's amplifier passes 20 mV all the
/// time and 40 mV now and then.
const fn lowest(range: i8, side: Side) -> usize {
    match (range, side) {
        (3, Side::Both) => 3,
        (3, _) => 2,
        _ => 5,
    }
}

/// The level a trial has a side at. An input too small for the 100 V range is next to its noise: any but the lowest
/// thresholds lose cycles of it, at times as many twice.
const fn tried(range: i8, level: usize, side: Side) -> usize {
    if range == 3 && level > 0 {
        lowest(range, side)
    } else {
        level
    }
}

/// The level an input that AD2 sees is counted at: one side's pulses at the one over 20 mV, their other threshold.
const fn usual(range: i8, side: Side) -> usize {
    match (range, side) {
        (3, _) | (_, Side::Both) => lowest(range, side),
        _ => 4,
    }
}

/// R21 as a range starts.
pub const fn thresholds(range: i8) -> u8 {
    r21(usual(range, Side::Both), Side::Both)
}

/// What the counter is at.
#[derive(Clone, Debug)]
enum Phase {
    /// Looking for the input: an edge.
    Find,
    /// Trying which thresholds count it.
    Try(Trial),
    /// Counting it for the readings: as AD2 sees it, or at the thresholds that a trial found.
    Count { tried: bool },
    /// Asking on `side` whether it passes 400 mV, then `below` 0 V as well.
    Ask { side: Side, below: bool },
}

/// The comparator's levels one after the other from the strongest, each on both sides and on either, by two short
/// gates: the strongest thresholds that count the same twice have every cycle of the input once. (A pulse that
/// overloads the amplifier comes back from there, by less than 400 mV, and lower thresholds count it twice.)
#[derive(Clone, Debug)]
struct Trial {
    /// the input's cycle, in ticks
    cycle: u64,
    level: usize,
    side: usize,
    /// the first of the two gates, and whether it is the second one of three
    first: Option<Count>,
    again: bool,
    /// what this level's thresholds counted
    counts: [Option<Count>; 3],
    /// the strongest thresholds that count the input, while the next lower ones are tried
    top: Option<(Side, Count)>,
    /// the input's width has just changed, and with it its level at the pin
    moved: bool,
}

/// The input of a counter's range, as the comparator counts it and AD2 sees it, and what follows from that: the
/// thresholds, the range, and which counts are told.
#[derive(Clone, Debug)]
pub struct Input {
    range: i8,
    /// AD2's samples in 10 mV at the pin
    unit: i32,
    /// the last [`LOOKS`] looks, and those since the gate's start
    looks: VecDeque<Look>,
    since: usize,
    phase: Phase,
    side: Side,
    /// the looks that a cycle of the input takes
    cycle: usize,
    /// the gate that runs
    gate: Start,
    /// the sides looked for an edge on, in a row, and the looks waited for the pin to fade back
    silent: u8,
    faded: u8,
    /// this range has none of its input, found it but too small, or over its end; the range under this one sent it here
    uncounted: bool,
    small: bool,
    over: bool,
    sent: bool,
    /// the range over this one does not take this input: not asked for again until the input has changed; and the RMS
    /// of an input that AD2 sees
    refused: bool,
    refused_rms: f64,
    /// at the last trial of the thresholds the pin had not settled, and the input was at the end of AD2's range
    unsure: bool,
    ended: bool,
    /// the last count's duty cycle, whether the one before it had the same, and the one its thresholds were tried for
    duty: f64,
    steady: bool,
    width: f64,
    /// the last count's cycles a tick, and how near the next one is if the input is the same
    last: Option<(f64, f64)>,
    /// a count to be told once the input proves to be the same, with the looks of its gate; the counts dropped since
    /// one was told
    held: Option<(Count, usize)>,
    dropped: u8,
    /// the input stood still during the held count's gate
    stood: bool,
    /// the level that a trial found, and whether a gate for a reading has counted since
    level: usize,
    long: bool,
    /// the level under it, if that had more cycles in the trial, and its count
    more: Option<(usize, Count)>,
}

impl Trial {
    /// The ticks of the input's cycle, or of a slower one that the first gate had.
    fn longest(&self) -> u64 {
        self.first.map_or(self.cycle, |c| self.cycle.max((c.ticks / c.cycles).into()))
    }
}

impl Count {
    /// Cycles a tick.
    fn rate(&self) -> f64 {
        f64::from(self.cycles) / f64::from(self.ticks)
    }

    /// The ticks of the shorter part of a cycle.
    fn part(&self) -> u32 {
        self.high.min(self.ticks - self.high) / self.cycles
    }

    /// The parts of a cycle are not far from equal.
    fn even(&self) -> bool {
        self.high > self.ticks / 3 && self.high < self.ticks / 3 * 2
    }

    /// The looks that hold a cycle.
    fn looks(&self) -> usize {
        1 + (u64::from(self.ticks / self.cycles) * 1_000_000_000 / SYSCLK_HZ / LOOK_NS) as usize
    }

    /// The same input in both: not a cycle more or less.
    fn same(&self, other: &Self) -> bool {
        (self.rate() / other.rate() - 1.0).abs() < 0.3 / f64::from(self.cycles.min(other.cycles))
    }
}

impl Input {
    /// An input new to the counter, on `range`.
    pub fn new(range: i8) -> Self {
        Self {
            range,
            unit: pin(range).1,
            looks: VecDeque::new(),
            since: 0,
            phase: Phase::Find,
            side: Side::Both,
            cycle: 1,
            gate: Start { r21: thresholds(range), ticks: None },
            silent: 0,
            faded: 0,
            uncounted: false,
            small: false,
            over: false,
            sent: false,
            refused: false,
            unsure: false,
            ended: false,
            duty: 0.0,
            steady: false,
            width: 0.0,
            refused_rms: f64::MAX,
            last: None,
            held: None,
            dropped: 0,
            stood: false,
            level: 0,
            long: false,
            more: None,
        }
    }

    /// The same input on `range`.
    pub fn on(&self, range: i8) -> Self {
        let mut input = Self { side: self.side, ..Self::new(range) };
        if range == self.range {
            (input.refused, input.refused_rms) = (self.refused, self.refused_rms);
        } else if range == self.range + 1 {
            input.sent = self.over;
        } else if range == self.range - 1 {
            // (what comes while the range over this one gives up is not what that range had none of: AD2 saw this input
            // there all the time, or the input was sent there from here)
            let there = 10.0 * f64::from(self.least(3)) / f64::from(self.unit) * pin(range).0 / pin(self.range).0;
            input.refused = self.small || self.uncounted && (self.sent || there >= 150.0);
        }
        input
    }

    /// The gate that runs, `since` ns after its start and `length` ns long, and a look if there is one: what follows.
    pub fn step(&mut self, gate: Gate, since: u64, length: u64, look: Option<Look>) -> Next {
        if let Some(look) = look {
            if self.looks.len() == LOOKS {
                self.looks.pop_front();
            }
            self.looks.push_back(look);
            self.since += 1;
        }
        if let (Gate::Done(count), None) = (gate, self.gate.ticks) {
            let was = std::mem::replace(&mut self.duty, count.duty_pct());
            self.steady = (self.duty - was).abs() < 1.0;
        }
        let next = match self.phase {
            Phase::Find => self.find(gate, since, length, look.is_some()),
            Phase::Try(_) => self.trial(gate, since, length),
            Phase::Ask { .. } => self.asked(gate, since),
            Phase::Count { tried: true } => self.count_tried(gate, since, length, look.is_some()),
            Phase::Count { tried: false } => self.count_seen(gate, since, length, look.is_some()),
        };
        if let Some(start) = next.start {
            self.gate = start;
            self.since = 0;
        }
        next
    }

    /// Whether a sine of `volts` RMS passes the thresholds that run.
    pub fn passes(&self, volts: f64) -> bool {
        let peak = volts * std::f64::consts::SQRT_2 * pin(self.range).0 / 10.0;
        peak >= f64::from(tap(self.gate.r21 >> 4).max(tap(self.gate.r21 & 0xf)))
    }

    /// The duty cycle of a count that was told, if it is the input's: not of a gate in which the input changed; not on
    /// 10 V, which has a pulse up to 8 us too long or too short, for a cycle under 1 ms or a pulse under 40 us; not on
    /// the ranges over it above 200 kHz, nor of an input too small for 750 V; nor over 50 kHz while the pin is off 0 V.
    pub fn duty_pct(&self, count: &Count) -> Option<f64> {
        let cycle = count.ticks / count.cycles;
        let edges = match self.range {
            2 => cycle < SLOW_EDGES || count.part() < AD2_SEES,
            3 => cycle < FAST_EDGES,
            4 => cycle < FAST_EDGES || self.small,
            _ => false,
        };
        let blurred = cycle < 100 && self.is_off();
        (self.steady && !edges && !blurred).then(|| count.duty_pct())
    }

    /// No look yet since the range was set.
    pub fn is_new(&self) -> bool {
        self.looks.is_empty()
    }

    /// Looks for an edge, at the level next to 0 V: on the side AD2 sees the input on, or for a look on each.
    fn find(&mut self, gate: Gate, since: u64, length: u64, look: bool) -> Next {
        self.cycle = if self.turns() { TURNS } else { 1 };
        match gate {
            Gate::Done(count) => return self.found(count),
            Gate::Void => return self.look_for(self.side),
            Gate::Running if since > length + NO_SIGNAL_NS => return self.none(),
            Gate::Running => return Next::default(),
            Gate::Waiting if !look => return Next::default(),
            Gate::Waiting => {}
        }
        if !self.refused && (self.range == 3 && self.ends() || self.range == 0 && self.is_held()) {
            return self.over();
        }
        if self.seen() {
            let side = self.pick();
            return if side != self.side || self.level(side) > self.running() {
                self.look_for(side)
            } else if since > if self.is_off() { 2_000_000_000 } else { NO_EDGE_NS } {
                self.none()
            } else {
                Next::default()
            };
        }
        if since < LOOK_NS / 2 {
            return Next::default();
        }
        // the pin fades back from an overload or a step of the input's DC level: the range under this one has it ten
        // times as far off
        if self.is_out() && (self.sent || self.range == 1) && self.faded < FADES {
            self.faded += 1;
            self.silent = 0;
            return Next { start: None, tell: (self.faded == 3).then_some((None, Fit::Here)) };
        }
        self.silent += 1;
        if self.silent == 3 {
            // (one that holds the pin at the end of every range is not looked for on the range over this one again)
            self.refused &= self.looks.iter().any(|l| self.at_end(l));
            return if self.faded == FADES && self.is_held() { self.over() } else { self.none() };
        }
        self.look_for(match self.side {
            Side::Both => Side::Above,
            Side::Above => Side::Below,
            Side::Below => Side::Both,
        })
    }

    fn look_for(&mut self, side: Side) -> Next {
        self.side = side;
        self.phase = Phase::Find;
        let level = if self.seen() { self.level(side) } else { lowest(self.range, side) };
        self.start(level, side, Some(TRIAL_TICKS))
    }

    /// A count of another input than the last one's: the range over this one may take it.
    fn compare(&mut self, count: &Count) {
        self.refused &= self.last.is_none_or(|(was, _)| (0.7..1.4).contains(&(count.rate() / was)));
    }

    /// The input's first edges: AD2 sees slow ones, for fast ones the thresholds are tried.
    fn found(&mut self, count: Count) -> Next {
        (self.silent, self.faded, self.cycle, self.held) = (0, 0, count.looks(), None);
        self.compare(&count);
        (self.uncounted, self.small, self.over) = (false, false, false);
        let cycle = count.ticks / count.cycles;
        if cycle >= TRIED && self.is_off() {
            return self.look_for(self.side);
        }
        if cycle < TRIED || count.part() < AD2_SEES {
            return self.try_all(cycle);
        }
        self.last = Some((count.rate(), 0.0));
        self.duty = count.duty_pct();
        self.side = self.pick();
        self.phase = Phase::Count { tried: false };
        self.count()
    }

    /// Too small for the 100 V or the 750 V range, and AD2 does not see it pass its thresholds: it does by its edges or
    /// with the noise only. Then a count may have lost cycles or be the beat of the two, the same in every gate.
    fn weak(&self) -> bool {
        self.range >= 3 && self.small && !self.sees_it_pass(r21(self.level, self.side))
    }

    /// The level beside the one that a trial found: the next lower one, or of 20 mV the next stronger. A weak input's
    /// count is right if it is the same at both.
    fn beside(&self) -> usize {
        if self.level + 1 < LEVELS.len() {
            self.level + 1
        } else {
            self.level - 1
        }
    }

    /// The gate for a reading.
    fn count(&self) -> Next {
        match self.phase {
            Phase::Count { tried: true } => self.start(self.level, self.side, None),
            _ => self.start(self.level(self.side), self.side, None),
        }
    }

    fn start(&self, level: usize, side: Side, ticks: Option<u64>) -> Next {
        Next { start: Some(Start { r21: r21(level, side), ticks }), tell: None }
    }

    /// A trial of all thresholds for an input whose cycle takes so many ticks.
    fn try_all(&mut self, cycle: u32) -> Next {
        let (level, side) = (0, 0);
        self.phase = Phase::Try(Trial {
            cycle: cycle.into(),
            level,
            side,
            first: None,
            again: false,
            counts: [None; 3],
            top: None,
            moved: false,
        });
        self.try_next()
    }

    fn try_next(&self) -> Next {
        let Phase::Try(t) = &self.phase else { return Next::default() };
        let ticks = TRIAL_TICKS.max((2 * t.longest()).next_multiple_of(256));
        let level = if t.top.is_some() { t.level } else { tried(self.range, t.level, SIDES[t.side]) };
        self.start(level, SIDES[t.side], Some(ticks))
    }

    /// A trial's gate.
    fn trial(&mut self, gate: Gate, since: u64, length: u64) -> Next {
        let (range, refused, small, off) = (self.range, self.refused, self.small, self.is_off());
        let passes = self.sees_it_pass(self.gate.r21);
        // (as AD2 sees it, it passes these thresholds only while the pin is off)
        let small_swing = off && self.swing() < 4 * self.unit;
        let Phase::Try(t) = &mut self.phase else { return Next::default() };
        // (an interference that thresholds nearer to 0 V count hides a slow input: AD2 sees that)
        let wait = if passes { NO_EDGE_NS } else { t.longest() * 3 / 2 * 1_000_000_000 / SYSCLK_HZ + 2_000_000 };
        let count = match gate {
            Gate::Done(count) => Some(count),
            Gate::Void => return self.try_next(),
            Gate::Waiting if since <= wait => return Next::default(),
            Gate::Running if since <= length + 2 * wait => return Next::default(),
            Gate::Waiting | Gate::Running => None,
        };
        let count = match (t.first.take(), count) {
            (None, Some(count)) => {
                (t.first, t.again) = (Some(count), false);
                return self.try_next();
            }
            (Some(first), Some(count)) if first.same(&count) => Some(count),
            // (one cycle lost or won: a third gate says which count is right)
            (Some(first), Some(count)) if !t.again && (first.rate() / count.rate() - 1.0).abs() < 0.05 => {
                (t.first, t.again) = (Some(count), true);
                return self.try_next();
            }
            // (it passes 400 mV on both sides, but with an interference that makes every count another one)
            _ if gate != Gate::Waiting && (t.level, t.side) == (0, 0) && range < 3 && !refused => return self.over(),
            _ => None,
        };
        // (the stronger thresholds had no time for one so slow. One that does not come twice has lost cycles)
        if let Some(slower) = count.filter(|c| u64::from(c.ticks / c.cycles) > 2 * t.cycle) {
            return self.found(slower);
        }
        if let Some((side, top)) = t.top {
            // the next lower ones: farther from the input's peaks, if they have it once as well
            let level = t.level;
            if let Some(count) = count.filter(|c| c.same(&top)) {
                return self.settled(level, side, count);
            }
            // (or more of it: a smaller pulse in each cycle, or the stronger ones lose some. The next counts show it.
            // An input that passes 400 mV overloads and is there twice)
            let next = self.settled(level - 1, side, top);
            self.more = count.filter(|c| level > 1 && c.rate() > top.rate()).map(|c| (level, c));
            return next;
        }
        t.counts[t.side] = count;
        let last = tried(range, t.level, Side::Both) != t.level;
        // (an even input that passes both sides is one of both, but for one that has lost cycles to the noise)
        let even = t.side == 0 && !last && count.is_some_and(|c| c.even());
        t.side += 1;
        while !even && t.side < 3 && t.level > lowest(range, SIDES[t.side]) {
            t.side += 1;
        }
        if !even && t.side < 3 {
            return self.try_next();
        }
        // those that have every cycle: a level near the input's peaks loses some, even as many twice
        let counts = std::mem::take(&mut t.counts);
        let most = counts.iter().flatten().map(Count::rate).fold(0.0, f64::max);
        let full = counts.map(|c| c.filter(|c| c.rate() * (1.0 + 0.3 / f64::from(c.cycles)) >= most));
        let both = full[0].is_some() || full[1].is_some() && full[2].is_some();
        // (between the wrong ones an edge is far from the input's own: the part of a cycle there is next to none)
        let widest = (0..3).filter_map(|k| Some((k, full[k]?))).max_by_key(|(k, c)| (c.part(), Reverse(*k)));
        let Some((side, count)) = widest else {
            (t.level, t.side) = (t.level + 1, 0);
            if last || t.level > lowest(range, Side::Both) {
                // (an interference fills this range: it is a tenth as strong against the thresholds of the one over it)
                if self.ends() {
                    return self.over();
                }
                self.small = true;
                return self.none();
            }
            return self.try_next();
        };
        let strong = t.level == 0;
        let level = tried(range, t.level, SIDES[side]);
        let fit = match Self::fit(range, LEVELS[t.level], both, off || t.moved, &count) {
            Fit::Here if small_swing && (range == 1 || range == 2) && count.part() >= AD2_SEES => Fit::Under,
            fit => fit,
        };
        match fit {
            Fit::Over if !refused => return self.over(),
            // (said once: a range set by hand stays and counts it)
            Fit::Under if !small => {
                (self.small, self.held) = (true, None);
                return Next { tell: Some((None, Fit::Under)), ..self.settled(level, SIDES[side], count) };
            }
            _ => {}
        }
        // (an input that is not at this range's end any more has changed, as has one that fits 100 V or 750 V now)
        self.refused &= strong;
        self.small &= range < 3 || fit == Fit::Under;
        let Phase::Try(t) = &mut self.phase else { return Next::default() };
        if !last && t.level < lowest(range, SIDES[side]) {
            (t.top, t.level, t.side) = (Some((SIDES[side], count)), t.level + 1, side);
            return self.try_next();
        }
        self.settled(level, SIDES[side], count)
    }

    /// The range for an input whose strongest thresholds are at `level`, on `both` sides of 0 V or on one: up to 400 mV
    /// at the pin, which starts to overload at 475 mV. An even input that passes one side only is off 0 V, no more.
    /// Pulses that do stay on 1 V, and short ones come back to it, for their width: the edges of the 10 V range take
    /// 5 us. (While the pin is `off` they may pass both sides.)
    fn fit(range: i8, level: i32, both: bool, off: bool, count: &Count) -> Fit {
        let short = count.part() < AD2_SEES && !count.even();
        match range {
            0 | 2 if level == 40 && (both || !count.even()) => Fit::Over,
            1 if level == 40 && both && (count.even() || !off) => Fit::Over,
            1 | 2 if level == 2 => Fit::Under,
            2 if short && level <= 6 => Fit::Under,
            3 if level < 40 => Fit::Under,
            4 if level < 10 => Fit::Under,
            _ => Fit::Here,
        }
    }

    /// The thresholds are found: they count for the readings from here on.
    fn settled(&mut self, level: usize, side: Side, count: Count) -> Next {
        let moved = matches!(&self.phase, Phase::Try(t) if t.moved);
        // (a width that changes all the time, as an inverter's: the long count has its mean)
        if !moved {
            self.width = count.duty_pct();
        }
        (self.level, self.side, self.more) = (level, side, None);
        self.phase = Phase::Count { tried: true };
        self.unsure = self.is_off();
        self.ended = self.looks.iter().filter(|l| self.at_end(l)).count() >= 2;
        self.duty = count.duty_pct();
        // a count from before the trial
        let tell = match self.held.take() {
            Some((held, _)) if self.sure(self.stood, (held.rate() / count.rate() - 1.0).abs() < 0.01) => Some(held),
            _ => None,
        };
        let near = SAME.max(0.3 / f64::from(count.cycles));
        // (still the input of the last long count, only its width is another one)
        let kept = moved && self.last.is_some_and(|(rate, _)| (rate / count.rate() - 1.0).abs() < near);
        self.long &= kept;
        self.last = match tell {
            Some(held) => Some((held.rate(), SAME)),
            None if kept => self.last,
            None => Some((count.rate(), near)),
        };
        Next { tell: tell.map(|held| (Some(held), Fit::Here)), ..self.count() }
    }

    /// A gate between thresholds that a trial found.
    fn count_tried(&mut self, gate: Gate, since: u64, length: u64, look: bool) -> Next {
        if self.range >= 3 && self.ends() {
            return self.over();
        }
        // (it has grown to the end of AD2's range since the trial)
        if let (true, false, true, Some((rate, _))) = (look, self.ended, self.ends(), self.last) {
            return self.try_all((1.0 / rate) as u32);
        }
        match gate {
            Gate::Done(count) => {
                self.compare(&count);
                let (rate, weak) = (count.rate(), self.weak());
                let same = if weak { ALIKE.max(0.3 / f64::from(count.cycles)) } else { SAME };
                let (was, near) = self.last.replace((rate, same)).unwrap_or((rate, same));
                let long = std::mem::replace(&mut self.long, true);
                let (off, cycle) = ((rate / was - 1.0).abs(), count.ticks / count.cycles);
                self.stood = self.still(self.since + 1);
                // (more at lower thresholds: with a smaller pulse in each cycle this count comes again and again, with
                // cycles lost it does not)
                if self.more.is_some() && !weak {
                    if off >= near {
                        return self.lost();
                    }
                    if !long {
                        return self.count();
                    }
                }
                self.more = None;
                if off >= near && cycle >= TRIED {
                    return self.found(count);
                }
                // (not a cycle more or less: the thresholds have every one, only the edges have moved)
                let moved = off >= near && off < 0.3 / f64::from(count.cycles) && !weak && !self.unsure;
                if off >= near && !moved || self.unsure && !self.is_off() {
                    if weak {
                        return Next { tell: (off >= near).then_some((None, Fit::Under)), ..self.try_all(cycle) };
                    }
                    self.held = Some((count, 0));
                    return self.try_all(cycle);
                }
                if weak && !long {
                    return self.start(self.beside(), self.side, None);
                }
                // (the trial's own count is a short one)
                let near = long || near <= SAME;
                let tell = self.sure(self.stood || near && !moved, true);
                // pulses of another width may need other thresholds: those they had can have a part of one only
                let (part, apart) = (self.width.min(100.0 - self.width), (count.duty_pct() - self.width).abs());
                let next = if near && apart > 1f64.max(part / 5.0) {
                    self.width = count.duty_pct();
                    let next = self.try_all(cycle);
                    if let Phase::Try(t) = &mut self.phase {
                        t.moved = true;
                    }
                    next
                } else {
                    self.count()
                };
                Next { tell: tell.then_some((Some(count), Fit::Here)), ..next }
            }
            Gate::Void => self.count(),
            Gate::Waiting if since > 2 * LOOK_NS => self.lost(),
            Gate::Running if since > length + 2 * LOOK_NS => self.lost(),
            Gate::Waiting | Gate::Running => Next::default(),
        }
    }

    /// The thresholds that a trial found lose cycles or have none: those under them that had more are next.
    fn lost(&mut self) -> Next {
        match self.more.take() {
            Some((level, count)) => self.settled(level, self.side, count),
            None => self.look_for(Side::Both),
        }
    }

    /// A gate of an input that AD2 sees, and a look at it.
    fn count_seen(&mut self, gate: Gate, since: u64, length: u64, look: bool) -> Next {
        let mut next = Next::default();
        if look {
            // (an input that is not at this range's end any more has changed, and so has one that fills more of it)
            let rms = self.looks.back().map_or(0.0, |l| l.root);
            self.refused &=
                rms < 1.2 * self.refused_rms && (self.looks.len() < LOOKS || self.looks.iter().any(|l| self.at_end(l)));
            if self.looks.len() == LOOKS {
                self.refused_rms = self.refused_rms.min(self.rms());
            }
            if self.ends() && !self.is_out() {
                return if self.range < 3 { self.ask() } else { self.over() };
            }
            // (its edge is overdue: another input)
            if gate == Gate::Waiting && since > (self.cycle as u64 + 1) * LOOK_NS && self.seen() {
                return self.look_for(self.pick());
            }
            next.tell = self.told_with_look();
        }
        let ended = match gate {
            Gate::Done(count) => self.done(count),
            Gate::Void => self.count(),
            Gate::Waiting if since > NO_EDGE_NS => self.none(),
            Gate::Running if since > length + NO_SIGNAL_NS => self.none(),
            // (stopped in the middle)
            Gate::Running if since > length + LOOK_NS && !self.seen() => self.look_for(Side::Both),
            Gate::Waiting | Gate::Running => Next::default(),
        };
        Next { start: ended.start, tell: ended.tell.or(next.tell) }
    }

    /// Asks the comparator about an input at the end of AD2's range: over 400 mV the range is too small.
    fn ask(&mut self) -> Next {
        self.held = None;
        let (below, above) = (self.looks.iter().any(|l| l.lo < -AD2_TOP), self.looks.iter().any(|l| l.hi >= END));
        let side = if above { Side::Above } else { Side::Below };
        self.phase = Phase::Ask { side, below: above && below };
        self.start(0, side, Some(TRIAL_TICKS))
    }

    fn asked(&mut self, gate: Gate, since: u64) -> Next {
        let Phase::Ask { side, below } = self.phase else { return Next::default() };
        match gate {
            Gate::Void => self.start(0, side, Some(TRIAL_TICKS)),
            Gate::Waiting if since <= NO_EDGE_NS => Next::default(),
            Gate::Waiting if below => {
                self.phase = Phase::Ask { side: Side::Below, below: false };
                self.start(0, Side::Below, Some(TRIAL_TICKS))
            }
            Gate::Waiting => {
                (self.refused, self.refused_rms) = (true, self.rms());
                self.phase = Phase::Count { tried: false };
                self.count()
            }
            Gate::Running | Gate::Done(_) => self.over(),
        }
    }

    fn done(&mut self, count: Count) -> Next {
        let cycle = count.ticks / count.cycles;
        if cycle < TRIED || count.part() < AD2_SEES {
            self.held = None;
            return self.try_all(cycle);
        }
        self.cycle = count.looks();
        self.compare(&count);
        let rate = count.rate();
        let was = self.last.replace((rate, SAME));
        if !self.refused && self.looks.back().is_some_and(|l| self.at_end(l)) {
            return self.count();
        }
        if was.is_some_and(|(was, near)| (rate / was - 1.0).abs() < near) {
            self.held = None;
            self.dropped = 0;
            let fit = self.fit_seen();
            return Next { tell: Some((Some(count), fit)), ..self.count() };
        }
        self.held = Some((count, self.since));
        self.count()
    }

    /// The held count, if the input stood still from the look before its gate to the one after it.
    fn told_with_look(&mut self) -> Option<(Option<Count>, Fit)> {
        let (count, looks) = self.held.take()?;
        self.sure(self.still(looks + 2), true).then(|| (Some(count), self.fit_seen()))
    }

    /// Whether a count is told, for which two of three have to speak: the input stood `still`, the count next to it is
    /// `near`, two before it were left out.
    fn sure(&mut self, still: bool, near: bool) -> bool {
        let sure = [still, near, self.dropped >= 2].into_iter().filter(|&yes| yes).count() >= 2;
        self.dropped = if sure { 0 } else { self.dropped + 1 };
        sure
    }

    /// This range has none of the input. The one under it is tried, but not with an input that would be over it.
    fn none(&mut self) -> Next {
        let over = [0, 8, 8, 80, 48][self.range as usize] * self.unit;
        let fit = if self.range > 0 && self.swing() < over { Fit::Under } else { Fit::Here };
        (self.uncounted, self.over) = (true, false);
        self.lose();
        Next { tell: Some((None, fit)), ..self.look_for(Side::Both) }
    }

    fn over(&mut self) -> Next {
        (self.uncounted, self.small, self.over) = (false, false, true);
        self.lose();
        self.looks.clear();
        Next { tell: Some((None, Fit::Over)), ..self.look_for(Side::Both) }
    }

    fn lose(&mut self) {
        self.silent = 0;
        self.cycle = 1;
        self.dropped = 0;
        self.last = None;
        self.held = None;
    }

    /// The input's peaks below and above 0 V over the last `n` looks. (PKHMIN has a value of its own making in one look
    /// of a hundred, near the end of AD2's range: with enough looks the second one counts.)
    fn peaks(&self, n: usize) -> (i32, i32) {
        let looks = || self.looks.iter().rev().take(n);
        let second = |mut v: Vec<i32>| {
            v.sort_unstable();
            v.get(usize::from(v.len() > 1)).map_or(0, |v| -v)
        };
        (second(looks().map(|l| l.lo).collect()), second(looks().map(|l| -l.hi).collect()))
    }

    fn rms(&self) -> f64 {
        self.looks.iter().map(|l| l.root).fold(0.0, f64::max)
    }

    /// The larger peak of the input in the smallest of the last `n` looks.
    fn least(&self, n: usize) -> i32 {
        self.looks.iter().rev().take(n).map(|l| l.hi.max(-l.lo)).min().unwrap_or(0)
    }

    /// AD2 sees the input pass thresholds, in the looks of its last cycle and two more.
    fn seen(&self) -> bool {
        let (below, above) = self.peaks(self.cycle + 2);
        let one = below.max(above) >= LEVELS[usual(self.range, Side::Above)] * self.unit;
        let both = below.min(above) >= LEVELS[usual(self.range, Side::Both)] * self.unit;
        // (the thresholds of a side are 20 mV apart, on the 100 V range 80 mV: over its noise)
        (one || both) && (!self.is_out() || self.swing() >= self.unit * if self.range == 3 { 8 } else { 2 })
    }

    /// How far the input moves within a look, but for the pin's own way back to 0 V.
    fn swing(&self) -> i32 {
        let mut looks = self.looks.iter().rev();
        let (Some(l), Some(was)) = (looks.next(), looks.next()) else { return 0 };
        l.hi - l.lo - (l.hi + l.lo - was.hi - was.lo).abs() / 2
    }

    /// A slow wave: on one side of 0 V in this look, and on the other one a few looks ago.
    fn turns(&self) -> bool {
        let sides = |l: &Look| (l.hi > 2 * self.unit, l.lo < -2 * self.unit);
        let any = |f: fn((bool, bool)) -> bool| self.looks.iter().rev().take(TURNS).any(|l| f(sides(l)));
        any(|s| s.0) && any(|s| s.1) && self.looks.back().is_some_and(|l| sides(l) != (true, true))
    }

    /// The level to count an input at that AD2 sees on `side`: half its peak there, far from any interference on it.
    fn level(&self, side: Side) -> usize {
        let (below, above) = self.peaks(self.cycle + 2);
        let (peak, usual) =
            (if side == Side::Both { below.min(above) } else { below.max(above) }, usual(self.range, side));
        let half = (0..usual).find(|&level| 2 * LEVELS[level] * self.unit <= peak);
        // (a tenth over the lowest ones, for the noise)
        half.unwrap_or(if peak * 10 < LEVELS[usual] * self.unit * 11 { lowest(self.range, side) } else { usual })
    }

    /// The level of the gate that runs.
    fn running(&self) -> usize {
        let code = if self.side == Side::Below { self.gate.r21 & 0xf } else { self.gate.r21 >> 4 };
        usize::from(code) - 8
    }

    /// AD2 saw the input pass both thresholds of `r21` in the last look.
    fn sees_it_pass(&self, r21: u8) -> bool {
        let (high, low) = (tap(r21 >> 4) * self.unit, tap(r21 & 0xf) * self.unit);
        self.looks.back().is_some_and(|l| l.hi >= high && l.lo <= -low)
    }

    /// The input's last cycle is on one side of 0 V, `by` so much: the pin has not settled yet.
    fn is_beside(&self, by: i32) -> bool {
        let looks = || self.looks.iter().rev().take(self.cycle);
        !self.looks.is_empty() && (looks().all(|l| l.lo > by) || looks().all(|l| l.hi < -by))
    }

    /// ... at all. (AD2 is off itself, by 13 mV on 100 V.)
    fn is_off(&self) -> bool {
        self.is_beside(if self.range < 3 { self.unit * 3 / 10 } else { 2 * self.unit })
    }

    /// ... so far that no threshold sees both ends of the input.
    fn is_out(&self) -> bool {
        self.is_beside(2 * self.unit)
    }

    /// The pin stays at one end of AD2's range: a fast input that overloads holds it there, and nothing counts.
    fn is_held(&self) -> bool {
        self.looks.len() >= 3 && self.looks.iter().rev().take(3).all(|l| l.lo >= END || l.hi <= -END)
    }

    /// The side for the input as AD2 sees it: the larger peak's where that is twice the other.
    fn pick(&self) -> Side {
        let (below, above) = self.peaks(self.cycle + 2);
        let (small, large) = (below.min(above), below.max(above));
        let one = if above > below { Side::Above } else { Side::Below };
        // (one that stays near twice the other changes nothing)
        let twice = if self.side == Side::Both { 22 } else { 18 };
        if large * 10 >= small.max(0) * twice && large >= LEVELS[usual(self.range, one)] * self.unit {
            one
        } else if small >= LEVELS[usual(self.range, Side::Both)] * self.unit {
            Side::Both
        } else {
            self.side
        }
    }

    /// The input is at the end of AD2's range in this look, or on 100 V over 110 V RMS. (The RMS of the range before
    /// fades slower than the peaks do.)
    fn at_end(&self, l: &Look) -> bool {
        let strong = self.range == 3 && l.root > 110.0 * f64::from(self.unit) && f64::from(l.hi.max(-l.lo)) >= l.root;
        l.hi >= END || l.hi <= -END || l.lo < -AD2_TOP || strong
    }

    /// AD2 saw the input over the range twice, and the range over it has not refused it.
    fn ends(&self) -> bool {
        !self.refused && self.looks.iter().filter(|l| self.at_end(l)).count() >= 2
    }

    /// The input stood still over the last `n` looks: neither peak moved by 3 % of the swing.
    fn still(&self, n: usize) -> bool {
        let looks = || self.looks.iter().rev().take(n);
        let mut lo: Vec<i32> = looks().map(|l| l.lo).collect();
        lo.sort_unstable();
        let lo = &lo[usize::from(lo.len() > 3)..];
        let hi = || looks().map(|l| l.hi);
        let (Some(&bottom), Some(&lo), Some(top), Some(hi)) = (lo.first(), lo.last(), hi().max(), hi().min()) else {
            return true;
        };
        let moved = (lo - bottom).max(top - hi);
        f64::from(moved) <= 0.03 * f64::from(top - bottom) + 0.03 * f64::from(self.unit)
    }

    /// The range for an input that AD2 sees: 750 V and 100 V are left at 100 V and 10 V of a sine, the others where
    /// its peaks get near 20 mV.
    fn fit_seen(&mut self) -> Fit {
        let (below, above) = self.peaks(LOOKS);
        let rms = self.rms();
        self.small = match self.range {
            0 => false,
            1 | 2 => below.max(above) * 2 < 5 * self.unit,
            _ => below.max(above) < 14 * self.unit && rms < 10.0 * f64::from(self.unit),
        };
        if self.small {
            Fit::Under
        } else {
            Fit::Here
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::frontend::WireRate;
    use super::super::timing::{gate_ticks, SYSCLK_HZ};
    use super::*;

    #[test]
    fn a_preset_leaves_the_gate_s_length_to_the_overflow() {
        let rates = [WireRate::Fast, WireRate::Medium, WireRate::Slow];
        assert_eq!(rates.map(|r| preset(gate_ticks(r))), [0xFE_2000, 0xF8_8000, 0xE2_0000]);
        assert_eq!(preset(0x40_0000), 0xC0_0000, "the stock's 0.853 s");
    }

    #[test]
    fn a_gate_waits_runs_and_ends_on_whole_cycles() {
        let p = preset(gate_ticks(WireRate::Slow));
        assert_eq!(running(p, p, 0), Some(Gate::Waiting));
        assert_eq!(running(p, p + 5, 0x04), Some(Gate::Running), "another converter's flag");
        assert_eq!(running(p, 12, 0), Some(Gate::Running), "in its last cycle");
        assert_eq!(running(p, 12, 0x01), None);
        // 50.1 Hz at a third high: the 21st cycle ends 19.2 ms after the gate's 400 ms
        let Gate::Done(c) = ended(p, 0x50, 686_755, 21, 94_184) else { panic!("over") };
        assert_eq!(c, Count { cycles: 21, high: 686_755, ticks: 2_060_264 });
        let clock = SYSCLK_HZ as f64;
        assert!((c.hz(clock) - 50.1).abs() < 5e-5, "{}", c.hz(clock));
        assert!((c.duty_pct() - 100.0 / 3.0).abs() < 1e-3, "{}", c.duty_pct());
    }

    #[test]
    fn a_gate_without_a_count_is_void() {
        let p = preset(gate_ticks(WireRate::Slow));
        assert_eq!(ended(p, 0x51, 900_000, 20, 12), Gate::Void, "CTB overflowed");
        assert_eq!(ended(p, 0x10, 0, 0, p), Gate::Void, "stopped while it ran");
        assert_eq!(ended(p, 0x50, 900, 3, p + 5), Gate::Void, "the flag of the gate before it");
    }

    /// The pairs of thresholds (R21), from the strongest.
    const PAIRS: [u8; 18] =
        [0x88, 0x8f, 0xf8, 0x99, 0x9f, 0xf9, 0xaa, 0xaf, 0xfa, 0xbb, 0xbf, 0xfb, 0xcc, 0xcf, 0xfc, 0xdd, 0xde, 0xed];

    /// What a pair of thresholds counts of an input: its cycles for one of the input's, and the per cent of a cycle it
    /// has it high.
    type Told = (f64, f64);
    const NO: Told = (0.0, 0.0);

    /// A generator's pulses and squares as the meter's counter told them, at every pair of [`PAIRS`]: the input, the
    /// range, its hertz, its duty cycle, AD2's peaks in mV at the pin, and the counts.
    type Recorded = (&'static str, i8, f64, f64, (i32, i32), [Told; 18]);
    #[rustfmt::skip]
    const RECORDED: [Recorded; 11] = [
        ("10 V, 2 us", 1, 1.0e+04, 2.0, (-34, 86), [
            NO, (1.0, 2.0), NO, NO, (1.068, 2.1), NO,
            (1.0, 99.7), (2.0, 2.4), (1.0, 99.8), (1.0, 99.7), (2.0, 2.4), (1.0, 99.8),
            (2.0, 2.6), (2.0, 2.5), (2.0, 99.5), (2.0, 2.6), (2.0, 2.5), (2.0, 2.6),
        ]),
        ("20 V, 2 us", 1, 1.0e+04, 2.0, (-3, 116), [
            (1.0, 2.4), (1.0, 2.3), (1.0, 99.7), (1.0, 2.4), (2.0, 2.7), (1.0, 99.6),
            (1.0, 99.5), (2.0, 2.8), (1.0, 99.6), (1.0, 99.5), (2.0, 2.9), (1.0, 99.6),
            (1.0, 99.5), (2.0, 2.9), (1.0, 99.6), (1.832, 99.3), (2.0, 2.9), (1.0, 99.5),
        ]),
        ("10 V, low for 10 us", 1, 1.0e+04, 90.0, (-140, 69), [
            NO, NO, (1.0, 89.8), (1.0, 89.7), (1.0, 0.2), (1.0, 89.7),
            (1.0, 89.7), (1.0, 0.3), (1.0, 89.7), (1.0, 89.7), (1.0, 0.3), (1.0, 89.7),
            (1.0, 89.7), (2.0, 0.5), (1.0, 89.7), (1.0, 89.7), (2.0, 89.3), (2.0, 89.5),
        ]),
        ("20 V, 10 us", 1, 1.0e+04, 10.0, (-123, 134), [
            (1.0, 10.4), NO, (1.0, 99.5), (1.0, 10.4), NO, (1.0, 99.5),
            (2.0, 10.6), NO, (2.0, 10.8), (2.0, 10.6), NO, (2.0, 10.7),
            (2.0, 10.6), NO, (2.0, 10.7), (2.0, 10.7), NO, NO,
        ]),
        ("12 V fan, 20 %", 1, 2.5e+04, 20.0, (-153, 99), [
            NO, (1.0, 20.0), NO, (1.0, 20.2), (1.0, 20.1), NO,
            (1.0, 20.2), (1.0, 20.2), (2.0, 21.1), (1.0, 20.2), (1.0, 20.3), (2.0, 20.8),
            (1.0, 20.2), (1.0, 20.3), (2.000, 20.7), (1.0, 20.2), (1.0, 20.4), (1.0, 20.4),
        ]),
        ("12 V fan, 80 %", 1, 2.5e+04, 80.0, (-47, 171), [
            (0.861, 68.1), (0.725, 57.2), (1.0, 79.4), (1.0, 79.2), (1.0, 79.1), (1.0, 79.3),
            (1.0, 79.2), (1.0, 79.1), (1.0, 79.3), (1.0, 79.2), (1.0, 79.1), (1.0, 79.3),
            (1.0, 79.2), (1.0, 79.1), (1.0, 79.2), (1.0, 79.2), (1.0, 79.2), (1.0, 79.2),
        ]),
        ("5 V, 1 MHz", 1, 1.0e+06, 50.0, (8, 9), [
            NO, NO, NO, (1.0, 53.4), (1.0, 38.3), (1.0, 64.6),
            (1.0, 48.6), (1.0, 42.8), (1.0, 54.9), (1.0, 47.9), (1.0, 44.7), (1.0, 52.4),
            (1.0, 47.8), (1.0, 45.7), (1.0, 51.4), (1.0, 47.8), (1.0, 47.7), (1.0, 49.4),
        ]),
        ("0.25 V, 2 us", 0, 1.0e+04, 2.0, (-2, 28), [
            NO, NO, NO, NO, (1.0, 2.0), NO,
            NO, (1.0, 2.1), NO, NO, (1.0, 2.1), NO,
            NO, (1.000, 2.2), NO, NO, (0.717, 99.9), NO,
        ]),
        ("1 V, 2 us", 0, 1.0e+04, 2.0, (-39, 89), [
            NO, (1.0, 2.0), NO, (0.996, 83.2), (1.708, 2.2), (1.0, 99.7),
            (1.0, 99.5), (2.0, 2.4), (1.0, 99.7), (1.0, 99.6), (2.0, 2.4), (1.0, 99.6),
            (1.808, 21.2), (2.0, 2.5), (1.932, 99.5), (2.0, 2.6), (2.0, 2.5), (2.700, 3.6),
        ]),
        ("10 V, 10 us", 2, 1.0e+04, 10.0, (-13, 36), [
            NO, NO, NO, NO, NO, NO,
            NO, (1.0, 2.7), NO, NO, (1.0, 9.7), NO,
            NO, (1.0, 12.4), NO, (1.0, 99.8), (1.0, 18.0), (1.0, 99.8),
        ]),
        ("9.7 V, 500 kHz", 2, 5.0e+05, 50.0, (0, 1), [
            NO, NO, NO, NO, NO, NO,
            NO, NO, NO, NO, NO, NO,
            (1.0, 51.1), (1.0, 9.2), (1.0, 92.0), (1.0, 51.9), (1.0, 45.6), (1.0, 56.1),
        ]),
    ];

    /// A pulse that overloads the amplifier counts twice at low thresholds, one that hardly passes them now and then:
    /// the trial finds a pair that has every cycle once, and as wide as it is.
    #[test]
    fn a_trial_finds_the_thresholds_that_count_right() {
        for (name, range, hz, duty, (lo, hi), told) in RECORDED {
            let mut input = Input::new(range);
            let look = Look { lo: lo * input.unit / 10, hi: hi * input.unit / 10, root: 0.0 };
            let (mut now, mut from, mut start, mut gates) = (0u64, 0u64, None::<Start>, 0);
            let (count, fit) = loop {
                assert!(now < 1_500_000_000, "{name}: nothing told");
                let length = start.and_then(|s| s.ticks).unwrap_or(gate_ticks(WireRate::Slow));
                let ns = length * 1_000_000_000 / SYSCLK_HZ;
                let (rate, high) = start.map_or(NO, |s| told[PAIRS.iter().position(|p| *p == s.r21).unwrap()]);
                let gate = if start.is_none() {
                    Gate::Void
                } else if rate == 0.0 {
                    Gate::Waiting
                } else if now - from < ns {
                    Gate::Running
                } else {
                    // (a pair that loses cycles does not lose as many each time)
                    gates += 1;
                    let rate = if rate.fract() == 0.0 { rate } else { rate * (1.0 + 0.02 * f64::from(gates % 2)) };
                    let cycles = (length as f64 / SYSCLK_HZ as f64 * hz * rate).round();
                    let high = (length as f64 * high / 100.0) as u32;
                    Gate::Done(Count { cycles: cycles as u32, high, ticks: length as u32 })
                };
                let looks = now.is_multiple_of(50_000_000).then_some(look);
                let next = input.step(gate, now - from, ns, looks);
                if next.start.is_some() {
                    (start, from) = (next.start, now);
                }
                match next.tell {
                    // (one that passes 400 mV is counted here only when the range over it has refused it)
                    Some((None, Fit::Over)) if told[..3] != [NO; 3] && !input.refused => input.refused = true,
                    Some(tell) => break tell,
                    None => {}
                }
                now += 10_000_000;
            };
            let count = count.unwrap_or_else(|| panic!("{name}: {fit:?} at {now}"));
            assert!((count.hz(SYSCLK_HZ as f64) / hz - 1.0).abs() < 1e-3, "{name}: {count:?} {start:02x?}");
            assert_eq!(fit, Fit::Here, "{name}");
            match input.duty_pct(&count) {
                Some(d) => assert!((d - duty).abs() < if hz > 20e3 { 5.0 } else { 1.0 }, "{name}: {d} {start:02x?}"),
                None => assert!(range == 2 || lo > 3 || hi < -3, "{name}: no duty cycle"),
            }
        }
    }

    /// What the counter has of 20 V waves, as measured: on 10 V a duty cycle up to 26 points off from 2 kHz up, on
    /// 100 V the input's within a point.
    #[test]
    fn a_duty_cycle_is_told_where_the_edges_leave_it_right() {
        let told = |range, hz: u32, counted: f64| {
            let mut input = Input::new(range);
            input.steady = true;
            let ticks = SYSCLK_HZ as u32;
            input.duty_pct(&Count { cycles: hz, high: (f64::from(ticks) * counted / 100.0) as u32, ticks }).is_some()
        };
        for (hz, counted) in
            [(300, 100.0), (800, 100.0), (2_000, 41.8), (20_000, 44.9), (30_000, 57.2), (500_000, 63.1)]
        {
            assert!(!told(2, hz, counted), "{hz} Hz, {counted} %");
        }
        for (range, hz, counted) in [
            (2, 100, 30.0),
            (2, 1_000, 59.2),
            (2, 1_000, 10.3),
            (3, 25_000, 5.0),
            (3, 20_000, 80.0),
            (3, 100_000, 59.5),
        ] {
            assert!(told(range, hz, counted), "{hz} Hz, {counted} % on range {range}");
        }
        assert!(!told(3, 500_000, 51.0) && told(1, 1_000_000, 47.5));
    }

    /// A signal at the input: its frequency, the part of a cycle it is high, its peaks from 0 V behind the coupling
    /// capacitor, in volts, the part of them that AD2 sees, the step of its DC level as it came, and the peak of a fast
    /// interference on it, in volts.
    #[derive(Clone, Copy)]
    struct Signal {
        sine: bool,
        hz: f64,
        duty: f64,
        above: f64,
        below: f64,
        seen: f64,
        step: f64,
        ripple: f64,
    }

    /// A wave of `vpp` that is high for `duty` of its cycle.
    fn wave(hz: f64, duty: f64, vpp: f64, seen: f64) -> Signal {
        Signal { sine: false, hz, duty, above: vpp * (1.0 - duty), below: vpp * duty, seen, step: 0.0, ripple: 0.0 }
    }

    fn sine(hz: f64, rms: f64) -> Signal {
        let peak = rms * std::f64::consts::SQRT_2;
        Signal { sine: true, hz, duty: 0.5, above: peak, below: peak, seen: 1.0, step: 0.0, ripple: 0.0 }
    }

    /// No signal but a step of the DC level.
    fn dc(step: f64) -> Signal {
        Signal { step, ..wave(0.0, 0.5, 0.0, 1.0) }
    }

    /// Autorange from `range` for `secs`, moved as the core moves it: the ranges, and what was told with its time and
    /// the hertz.
    fn auto(input: &mut Input, signal: Signal, secs: f64) -> (Vec<i8>, Vec<(f64, Option<f64>)>) {
        let (mut way, mut told) = (vec![input.range], Vec::new());
        let (mut now, mut from, mut look_at) = (0u64, 0u64, 0u64);
        let (mut r21, mut length): (Option<u8>, u64) = (None, 0);
        // (a gate in which the signal changed holds both)
        let (mut mixed, mut gates) = (2 * i32::from(matches!(input.phase, Phase::Count { .. })), 0);
        while (now as f64) < secs * 1e9 {
            let mv = pin(input.range).0;
            // (the capacitor takes a step's level in 0.8 s to a third)
            let off = signal.step * (-(now as f64) * 1e-9 / 0.8).exp();
            let (above, below) = ((signal.above + signal.ripple + off) * mv, (signal.below + signal.ripple - off) * mv);
            // the comparator (R21), and the pin's rebound behind an overloading pulse, which counts it twice
            let tap = |code: u8| [400.0, 200.0, 100.0, 60.0, 40.0, 20.0, 0.0, -20.0][usize::from(code) - 8];
            let passes = |r21: u8| above >= tap(r21 >> 4) && below >= tap(r21 & 0xf);
            let twice = input.range < 3 && above > 650.0 && r21.is_some_and(|r| r >> 4 != 8 && r & 0xe != 8);
            let counts = signal.hz > 0.0 && r21.is_some_and(passes);
            // (thresholds nearer than the interference is high count it at every edge)
            let bursts = r21.is_some_and(|r| tap(r >> 4) + tap(r & 0xf) < 2.0 * signal.ripple * mv);
            let cycle = 1e9 / signal.hz;
            let n = (length as f64 / cycle).ceil();
            let end = from.saturating_add(((n + 0.3) * cycle) as u64);
            let done = counts && end <= look_at.min(now + 10_000_000);
            // (the driver asks every 10 ms)
            now = if done { end } else { look_at.min(now + 10_000_000) };
            let looks = !done && now == look_at;
            let gate = match r21 {
                None => Gate::Void,
                Some(_) if done => {
                    let ticks = (n * cycle * 1e-9 * SYSCLK_HZ as f64).round() as u32;
                    gates += 1;
                    // (never the same twice in short gates)
                    let burst = if length < 100_000_000 { 3 + gates % 4 } else { 6 };
                    let cycles = n as u32
                        * if bursts {
                            burst
                        } else if twice {
                            2
                        } else {
                            1
                        };
                    let cycles = if mixed == 1 { cycles - cycles / 60 } else { cycles };
                    Gate::Done(Count { cycles, high: (f64::from(ticks) * signal.duty) as u32, ticks })
                }
                Some(_) if counts && (now - from) as f64 > 0.3 * cycle => Gate::Running,
                Some(_) => Gate::Waiting,
            };
            let ad2 = |volts: f64| (volts * mv / 10.0 * f64::from(pin(input.range).1)) as i32;
            // (a look has the part of a slow wave that was in it)
            let at = |t: f64| match (t * signal.hz).fract() {
                _ if signal.hz > 40.0 => None,
                x if signal.sine => Some((x * std::f64::consts::TAU).sin() * signal.above),
                x => Some(if x < signal.duty { signal.above } else { -signal.below }),
            };
            let part = (0..=50).filter_map(|k| at((now + LOOK_NS * k / 50) as f64 * 1e-9));
            let (bottom, top) = part.fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
            let (bottom, top) = if signal.hz > 40.0 { (-signal.below, signal.above) } else { (bottom, top) };
            let (hi, lo) = (top * signal.seen + signal.ripple + off, off + bottom * signal.seen - signal.ripple);
            let end_at = |v: i32| v.clamp(-AD2_TOP - 1, AD2_TOP);
            let rms = f64::from(ad2((signal.above * signal.below).sqrt() * signal.seen));
            let look = Look { lo: end_at(ad2(lo)), hi: end_at(ad2(hi)), root: rms };
            let next = input.step(gate, now - from, length, looks.then_some(look));
            if looks {
                look_at += LOOK_NS;
            }
            if let Some(start) = next.start {
                mixed -= 1;
                (r21, from) = (Some(start.r21), now);
                length = start.ticks.map_or(400_000_000, |t| t * 1_000_000_000 / SYSCLK_HZ);
            }
            let Some((count, fit)) = next.tell else { continue };
            let to = match fit {
                Fit::Here => input.range,
                Fit::Over => (input.range + 1).min(4),
                Fit::Under => input.range - 1,
            };
            if to == input.range {
                told.push((now as f64 * 1e-9, count.map(|c| c.hz(SYSCLK_HZ as f64))));
            } else {
                way.push(to);
                *input = input.on(to);
                (r21, look_at) = (None, now + 160_000_000);
            }
        }
        (way, told)
    }

    fn everyday() -> [(&'static str, Signal); 24] {
        [
            ("sine 50 Hz 1 V", sine(50.0, 1.0)),
            ("sine 50 Hz 30 mV", sine(50.0, 0.03)),
            ("sine 3 Hz 1 V", sine(3.0, 1.0)),
            ("sine 5 Hz 1 V", sine(5.0, 1.0)),
            ("sine 12 Hz 1 V", sine(12.0, 1.0)),
            ("sine 50 Hz 2.4 V, 10 % on it", Signal { ripple: 0.34, ..sine(50.0, 2.4) }),
            ("sine 50 Hz 1 V, 30 % on it", Signal { ripple: 0.42, ..sine(50.0, 1.0) }),
            ("sine 50 Hz 0.24 V, 25 % on it", Signal { ripple: 0.085, ..sine(50.0, 0.24) }),
            ("sine 12 Hz 0.8 V, 20 % on it", Signal { ripple: 0.23, ..sine(12.0, 0.8) }),
            ("sine 100 kHz 5 V", Signal { seen: 0.0, ..sine(1e5, 5.0) }),
            ("3.3 V logic", wave(1e3, 0.5, 3.3, 1.0)),
            ("5 V logic", wave(1e3, 0.5, 5.0, 1.0)),
            ("5 V 1 MHz", wave(1e6, 0.5, 5.0, 0.0)),
            ("3.3 V PWM 5 %", wave(1e3, 0.05, 3.3, 1.0)),
            ("5 V PWM 95 %", wave(1e3, 0.95, 5.0, 1.0)),
            ("5 V servo", wave(50.0, 0.075, 5.0, 1.0)),
            ("3.3 V servo", wave(50.0, 0.05, 3.3, 1.0)),
            ("12 V fan", wave(25e3, 0.2, 12.0, 0.4)),
            ("10 V 2 us", wave(1e4, 0.02, 10.0, 0.11)),
            ("5 V 100 kHz 5 %", wave(1e5, 0.05, 5.0, 0.0)),
            ("10 us of 4.1 V", wave(1e3, 0.01, 4.14, 0.47)),
            ("1 us of 4.1 V", wave(1e4, 0.01, 4.14, 0.05)),
            ("230 V mains", sine(50.0, 230.0)),
            ("a square of 125 V", wave(50.0, 0.5, 250.0, 1.0)),
        ]
    }

    /// One signal after the other, on whatever range the last one left.
    #[test]
    fn a_signal_is_told_in_time_after_any_other() {
        let signals = everyday();
        for shift in 1..signals.len() {
            let mut input = Input::new(1);
            for k in 0..signals.len() {
                let (name, signal) = signals[k * shift % signals.len()];
                let (way, told) = auto(&mut input, signal, 7.0);
                let what = format!("{name}, every {shift}: {way:?} {told:?}");
                let right = |hz: &Option<f64>| hz.is_some_and(|hz| (hz / signal.hz - 1.0).abs() < 1e-4);
                let (first, _) = told.iter().find(|(_, hz)| right(hz)).unwrap_or_else(|| panic!("{what}"));
                assert!(*first < if signal.hz < 20.0 { 3.5 } else { 2.5 }, "{what}");
                assert!(told.iter().all(|(_, hz)| hz.is_none() || right(hz)), "{what}");
            }
        }
    }

    #[test]
    fn everyday_signals_are_told_in_time_from_any_range() {
        for (name, signal) in everyday() {
            // as it is, and as it comes from 0 V to one side
            for (step, late) in [(0.0, 2.5), (signal.below, 4.5), (-signal.above, 4.5)] {
                for from in 0..=4 {
                    let (way, told) = auto(&mut Input::new(from), Signal { step, ..signal }, 8.0);
                    let what = format!("{name} from {from}, {step:.2} V off: {way:?} {told:?}");
                    let right = |hz: &Option<f64>| hz.is_some_and(|hz| (hz / signal.hz - 1.0).abs() < 1e-4);
                    let first = told.iter().position(|(_, hz)| right(hz)).unwrap_or_else(|| panic!("{what}"));
                    assert!(told[first].0 < if signal.hz < 20.0 { late + 1.0 } else { late }, "{what}");
                    assert!(told.iter().all(|(_, hz)| hz.is_none() || right(hz)), "{what}");
                    assert!(told[first..].iter().all(|(_, hz)| right(hz)), "{what}");
                    assert!(way.len() <= 6, "{what}");
                }
            }
        }
    }

    /// A 50 Hz sine whose height flickers around 200 mV, as the meter counted it: every other cycle there, twice and in
    /// a long gate, but not in the next one. It is told at the thresholds under them.
    #[test]
    fn thresholds_that_lose_cycles_give_way_to_lower_ones() {
        let mut input = Input::new(1);
        input.try_all(98_304);
        let (mut r21, mut long, mut told) = (0x88, false, Vec::new());
        let mut gates = [vec![(9, 22.5), (10, 24.974), (2, 25.1), (1, 24.6)], vec![(2, 33.1), (3, 51.2)]];
        for _ in 0..40 {
            let count = match r21 {
                0x99 => gates[0].pop(),
                0x9f => gates[1].pop(),
                0xaa | 0xbb if long => Some((20, 50.0)),
                0xaa | 0xbb => Some((3, 50.0)),
                _ => None,
            };
            let gate = count.map_or(Gate::Waiting, |(cycles, hz)| {
                let ticks = (f64::from(cycles) / hz * SYSCLK_HZ as f64) as u32;
                Gate::Done(Count { cycles, high: ticks / 2, ticks })
            });
            let next = input.step(gate, 200_000_000, 100_000_000, None);
            if let Some(start) = next.start {
                (r21, long) = (start.r21, start.ticks.is_none());
            }
            told.extend(next.tell.and_then(|(count, _)| count).map(|c| c.hz(SYSCLK_HZ as f64).round()));
        }
        assert!(gates[0].is_empty() && told.len() > 5 && told.iter().all(|&hz| hz == 50.0), "{gates:?} {told:?}");
    }

    /// A pulse and a smaller one after it in each cycle, as a switching supply that rings has it: lower thresholds
    /// count both, all the time, and the input is told as often as it repeats.
    #[test]
    fn a_smaller_pulse_in_each_cycle_is_not_counted() {
        for (peak, part) in
            (0..40).map(|k| (110.0 + f64::from(k % 8) * 40.0, [0.2, 0.3, 0.4, 0.45, 0.5][k as usize / 8]))
        {
            let (mut input, mut start, mut from, mut told) = (Input::new(1), None::<Start>, 0u64, 0);
            for now in (0..4_000_000_000).step_by(5_000_000) {
                let length = start.and_then(|s| s.ticks).unwrap_or(gate_ticks(WireRate::Slow));
                let ns = length * 1_000_000_000 / SYSCLK_HZ;
                let gate = start.map_or(Gate::Void, |s| {
                    // (its low side is just under 0 V: thresholds on both sides have none of it)
                    let (above, one) = (f64::from(tap(s.r21 >> 4)) * 10.0, s.r21 & 0xf == 0xf);
                    let pulses = u32::from(peak > above) + u32::from(peak * part > above);
                    if !one || pulses == 0 {
                        return Gate::Waiting;
                    }
                    if now - from < ns {
                        return Gate::Running;
                    }
                    let ticks = length as u32;
                    Gate::Done(Count { cycles: ticks / 4_915 * pulses, high: ticks / 20, ticks })
                });
                let hi = (peak * f64::from(input.unit) / 10.0) as i32;
                let look =
                    now.is_multiple_of(50_000_000).then_some(Look { lo: -hi / 20, hi, root: f64::from(hi) * 0.2 });
                let next = input.step(gate, now - from, ns, look);
                if next.start.is_some() {
                    (start, from) = (next.start, now);
                }
                if let Some((Some(count), _)) = next.tell {
                    let hz = count.hz(SYSCLK_HZ as f64);
                    assert!((hz / 1e3 - 1.0).abs() < 1e-3, "{peak} mV and {part} of it: {hz} Hz");
                    told += 1;
                }
            }
            assert!(told > 3, "{peak} mV and {part} of it: told {told} times");
        }
    }

    /// Mains hum whose peaks wander around the thresholds, as the comparator counts it: those there lose cycles of it,
    /// at times every other one, and all nearer to 0 V have every one. It is told all the time, and as 50 Hz.
    #[test]
    fn a_hum_that_flickers_around_thresholds_is_told_all_the_time() {
        for (peak, flicker) in
            (0..240).map(|k| (50.0 + f64::from(k % 40) * 5.0, [0.02, 0.05, 0.1, 0.2][k as usize / 60]))
        {
            let height = |k: u64| peak * (1.0 + flicker * (k as f64 * 0.88).sin());
            // the time at which cycle `k` comes over the upper threshold, if it does
            let edge = |k: u64, mv: f64| {
                let part = mv / height(k);
                (part < 1.0).then(|| (k as f64 + part.asin() / std::f64::consts::TAU) * 20e6)
            };
            let (mut input, mut start, mut from, mut told) = (Input::new(1), None::<Start>, 0u64, vec![0u64]);
            for now in (0..20_000_000_000).step_by(10_000_000) {
                let gate = start.map_or(Gate::Void, |s| {
                    let mv = f64::from(tap(s.r21 >> 4).max(tap(s.r21 & 0xf))) * 10.0;
                    let mut edges = (from / 20_000_000..now / 20_000_000 + 1)
                        .filter_map(|k| edge(k, mv))
                        .filter(|&t| t >= from as f64 && t <= now as f64);
                    let Some(first) = edges.next() else { return Gate::Waiting };
                    let length = s.ticks.map_or(400e6, |t| t as f64 * 1e9 / SYSCLK_HZ as f64);
                    let (mut cycles, mut last) = (0, first);
                    while last < first + length {
                        let Some(next) = edges.next() else { return Gate::Running };
                        (cycles, last) = (cycles + 1, next);
                    }
                    let ticks = ((last - first) * 1e-9 * SYSCLK_HZ as f64) as u32;
                    Gate::Done(Count { cycles, high: ticks / 2, ticks })
                });
                let top = (now / 20_000_000).saturating_sub(3)..now / 20_000_000 + 1;
                let top = top.map(height).fold(0.0, f64::max) * f64::from(input.unit) / 10.0;
                let top = (top as i32).min(AD2_TOP);
                let look =
                    (now / 10_000_000 % 5 == 0).then_some(Look { lo: -top, hi: top, root: f64::from(top) * 0.7 });
                let length = start.and_then(|s| s.ticks).map_or(400_000_000, |t| t * 1_000_000_000 / SYSCLK_HZ);
                let next = input.step(gate, now - from, length, look);
                if let Some(s) = next.start {
                    (start, from) = (Some(s), now);
                }
                if let Some((Some(count), _)) = next.tell {
                    let hz = count.hz(SYSCLK_HZ as f64);
                    assert!((hz / 50.0 - 1.0).abs() < 5e-3, "{peak} mV, {flicker}: {hz} Hz at {} ms", now / 1_000_000);
                    told.push(now);
                }
            }
            told.push(20_000_000_000);
            let longest = told.windows(2).map(|w| w[1] - w[0]).max().unwrap() / 1_000_000;
            assert!(longest < 3_000, "{peak} mV, {flicker}: {longest} ms without a count, {} told", told.len() - 2);
        }
    }

    /// What is told of a 1 kHz wave next to the noise of `range`, of which each pair of thresholds counts its share of
    /// the cycles, the same in every gate.
    fn beside_noise(range: i8, share: impl Fn(u8) -> f64) -> Vec<Option<f64>> {
        let (mut input, mut start, mut told) = (Input::new(range), None::<Start>, Vec::new());
        for _ in 0..200 {
            let gate = start.map_or(Gate::Void, |s| {
                let ms = s.ticks.map_or(400, |t| (t / 4_915) as u32);
                let (cycles, ticks) = ((f64::from(ms) * share(s.r21)).round() as u32, ms * 49_152 / 10);
                if cycles == 0 {
                    Gate::Waiting
                } else {
                    Gate::Done(Count { cycles, high: ticks / 2, ticks })
                }
            });
            let since = if gate == Gate::Waiting { 200_000_000 } else { 0 };
            let next = input.step(gate, since, 0, Some(Look { lo: -1_600, hi: 1_600, root: 1_600.0 }));
            start = next.start.or(start);
            told.extend(next.tell.map(|(count, _)| count.map(|c| c.hz(SYSCLK_HZ as f64).round())));
        }
        told
    }

    /// As the meter counted them on the 100 V range: 7 V has a cycle in nine at 100 mV and every one from 60 mV down,
    /// 5 V loses more than half at 60 mV, always the same. And 12 V on 750 V, whose edges ring over 20 mV.
    #[test]
    fn beside_the_noise_a_count_is_told_that_two_pairs_of_thresholds_have() {
        let told = beside_noise(3, |r21| [0.0, 0.0, 0.111, 1.0, 1.0][usize::from((r21 >> 4).min(r21 & 0xf)) - 8]);
        assert!(told.iter().flatten().count() > 50 && told.iter().flatten().all(|&hz| hz == 1000.0), "{told:?}");
        for (range, share) in [(3, [0.0, 0.0, 0.0, 0.446, 1.0, 1.0]), (4, [0.0, 0.0, 0.0, 0.0, 0.3, 2.0])] {
            let told = beside_noise(range, |r21| share[usize::from((r21 >> 4).min(r21 & 0xf)) - 8]);
            assert!(!told.is_empty() && told.iter().all(Option::is_none), "{range}: {told:?}");
        }
    }

    /// Pulses of another width at the same frequency: the thresholds they had may have a part of one only, and all are
    /// tried again. The frequency is told all the time, the duty cycle after that.
    #[test]
    fn another_width_tries_the_thresholds_again() {
        let mut input = Input::new(1);
        auto(&mut input, wave(25e3, 0.2, 3.0, 0.3), 3.0);
        // (25 kHz: 125 cycles in 5 ms)
        let count = |ticks: u32, duty: f64| {
            Gate::Done(Count { cycles: ticks / 24_576 * 125, high: (f64::from(ticks) * duty) as u32, ticks })
        };
        let gate = |input: &mut Input, duty: f64| {
            let next = input.step(count(491_520, duty), 100_000_000, 100_000_000, None);
            let told = next.tell.and_then(|(count, _)| count).expect("a frequency");
            (input.duty_pct(&told).map(f64::round), matches!(input.phase, Phase::Try(_)))
        };
        assert_eq!(gate(&mut input, 0.2), (Some(20.0), false));
        assert_eq!(gate(&mut input, 0.8), (None, true));
        while matches!(input.phase, Phase::Try(_)) {
            input.step(count(24_576, 0.8), 0, 0, None);
        }
        assert_eq!(gate(&mut input, 0.8), (Some(80.0), false));
    }

    /// ... and of an input whose frequency wanders by 0.02 % from gate to gate, which is not a cycle more or less.
    #[test]
    fn another_width_of_an_input_that_wanders_tries_the_thresholds_again() {
        let mut input = Input::new(1);
        auto(&mut input, wave(50.0, 0.05, 5.0, 1.0), 3.0);
        let mut tries = |duty: f64| {
            (0..6).any(|k| {
                let ticks = 1_966_080 + 400 * (1 + k % 2);
                let high = (f64::from(ticks) * duty) as u32;
                input.step(Gate::Done(Count { cycles: 20, high, ticks }), 400_000_000, 400_000_000, None);
                matches!(input.phase, Phase::Try(_))
            })
        };
        assert!(!tries(0.05) && tries(0.1));
    }

    /// A range set by hand that is large for its input says so once and counts it all the same.
    #[test]
    fn a_range_set_by_hand_counts_a_small_input() {
        let (mut input, mut told) = (Input::new(3), Vec::new());
        let (mut now, mut from, mut start) = (0u64, 0u64, None::<Start>);
        while now < 6_000_000_000 {
            let off = 300.0 * (-(now as f64) * 1e-9 / 0.8).exp();
            let ns = start.and_then(|s| s.ticks).unwrap_or(gate_ticks(WireRate::Slow)) * 1_000_000_000 / SYSCLK_HZ;
            let gate = match start {
                None => Gate::Void,
                // (+-100 mV at the pin)
                Some(s) if s.r21 >> 4 == 8 || s.r21 & 0xf == 8 || s.r21 >> 4 == 9 || s.r21 & 0xf == 9 => Gate::Waiting,
                Some(_) if now - from < ns => Gate::Running,
                Some(_) => {
                    let ticks = (ns / 1_000_000 * SYSCLK_HZ / 1000) as u32;
                    Gate::Done(Count { cycles: (ns / 1_000_000) as u32, high: ticks / 2, ticks })
                }
            };
            let unit = f64::from(pin(3).1) / 10.0;
            let look =
                Look { lo: ((off - 100.0) * unit) as i32, hi: ((off + 100.0) * unit) as i32, root: 100.0 * unit };
            let next = input.step(gate, now - from, ns, now.is_multiple_of(50_000_000).then_some(look));
            if next.start.is_some() {
                (start, from) = (next.start, now);
            }
            told.extend(next.tell.map(|(c, _)| (now as f64 * 1e-9, c.map(|c| c.hz(SYSCLK_HZ as f64)))));
            now += 10_000_000;
        }
        let none = told.iter().filter(|(_, hz)| hz.is_none()).count();
        assert!(none <= 1 && told.len() > 10, "{told:?}");
    }

    /// Nothing at the input, or DC: the ranges go down once, and stay.
    #[test]
    fn dc_is_no_signal_and_moves_the_range_twice_at_most() {
        for from in 0..=4 {
            let (way, told) = auto(&mut Input::new(from), dc(0.0), 6.0);
            assert_eq!(way, (0..=from).rev().collect::<Vec<_>>());
            assert!(told[0].0 < 1.5 && told.iter().all(|(_, hz)| hz.is_none()), "{told:?}");
        }
        for step in [0.1, 1.0, -3.3, 5.0, -12.0, 24.0, 100.0] {
            let mut input = Input::new(0);
            auto(&mut input, dc(0.0), 2.0);
            let (way, told) = auto(&mut input, dc(step), 20.0);
            assert!(way.len() <= 3 && way.last() == Some(&0), "{step} V: {way:?}");
            assert!(told[0].0 < 1.0 && told.iter().all(|(_, hz)| hz.is_none()), "{step} V: {told:?}");
        }
    }
}
