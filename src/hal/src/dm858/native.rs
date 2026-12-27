// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The HY3131 read by its own flags: a conversion is a set bit in `INTF` (1Eh), not a change in the data bytes.
//!
//! The chip sets a bit in `INTF` when a result lands - `AD1F` for AD1 (the DC functions, ohms, continuity, diode),
//! `RMSF` for the RMS converter (AC) - and reading `INTF` clears them all; a result landing during that read is
//! cleared unseen (about one in sixty when reading all the time, measured on the meter). Measured there too: `AD1F`
//! 160 times a second on DCV, 40 on an open 2-wire input whose bytes never change, `RMSF` 18.75 times on AC, each on
//! the chip's crystal.
//!
//! So the conversions are counted by time (`Pacer`): the bit finds their phase, and the data is read half way
//! between two results, where its conversion is certain - also when its code is the one before (a steady or
//! saturated input, which a comparison of the bytes cannot tell from no conversion). A look costs some 106 us of CPU
//! for the two reads, one a conversion; the driver's 16-byte reads at half a period cost twice that.
//!
//! The functions not watched - the counters, the capacitance, the sensor - keep the driver's `read`, which gates them
//! by itself (`native/polled.rs`).
//!
//! A die probe - the chip's own temperature read between two readings - runs in the driver's reads; on a watched
//! function the watch stops for it and starts over after it, on the chip's own timing as after a configure.

use log::{debug, warn};
use std::time::Instant;

mod polled;

use self::polled::{convert, Polled};
use super::frontend::{
    AdRaw, Config, Configured, Conversion, Converter, Debug, DebugReply, EndBracket, FrontEnd, FrontEndError, Poll,
    PowerBlock, PowerCounts, TimebaseSample, Timing, WireFunction,
};
use super::power::{Act, PowerWatch, Suspect};
use super::timing;

/// The HY3131's event register: a bit per conversion source, set when its result lands and cleared, all of them, by
/// reading the register (docs/dm858-hy3131.md, From the datasheet).
const INTF: u8 = 0x1e;
/// `INTF` bits: an AD1 result, and an RMS converter result.
const AD1F: u8 = 1 << 2;
const RMSF: u8 = 1 << 4;

/// A bracket narrower than this needs no probing: a sixteenth of the period, within these bounds. It is how long
/// after a result a look may come.
const NARROW_MIN_NS: u64 = 100_000;
const NARROW_MAX_NS: u64 = 1_000_000;
/// A take goes this long after the latest end of its result: lateness and a read the kernel holds up (2-5 ms now
/// and then on the meter) only make a look later, so the whole gap before the next result is room for them.
const TAKE_AFTER_NS: u64 = 50_000;
/// How often to look while the phase is unknown (an eighth of a period, within these bounds).
const SCAN_MIN_NS: u64 = 100_000;
const SCAN_MAX_NS: u64 = 5_000_000;
/// Until the chip's own period is measured, it is taken to be within 0.5 % of the running period (measured on the
/// meter: every function within 0.03 % of it).
const SLACK_PER_MILLE: u64 = 5;
/// The period is measured over at least this many conversions: two brackets that far apart.
const MEASURE_AFTER: u64 = 16;
/// Every this many conversions a look goes to the next bracket's middle, which keeps the phase fresh. Seldom: a
/// probe's read meets a result now and then (it is in the bracket), and on a steady input that one is lost.
const PROBE_EVERY: u32 = 64;
/// A measured period is taken only within this of the running period (per mille): a flag the chip swallowed must
/// not make the pacer lock onto every other conversion.
const PERIOD_PER_MILLE: u64 = 10;
/// Added to a read's measured end: the core's clock was read a little before the look began.
const GUARD_NS: u64 = 20_000;
/// How soon to look again while a die probe runs (it reads a conversion of its own every 6.25 ms).
const PROBE_POLL_NS: u64 = 2_000_000;
/// How long after a die probe the watch starts over: AD1's first three conversions on a DC row still hold some of the
/// sensor (DC volts on 0.5 V: 0.26 V low, then 1 mV and 0.2 mV high, 0.07 mV after 20 ms); none does after this.
const AFTER_PROBE_NS: u64 = 100_000_000;

/// A look's data bytes at most.
const DATA: usize = 8;

/// The `INTF` bit and the data registers (first, count) that watch a function: AD1 (00h-02h) for the DC functions, the
/// low-pass mean and the RMS converter (06h-08h, 09h-0Dh) for AC. `None`: not watched (the old `read` serves).
fn source(f: WireFunction) -> Option<(u8, u8, usize)> {
    match f {
        WireFunction::Dcv
        | WireFunction::Dci
        | WireFunction::Ohm2
        | WireFunction::Ohm4
        | WireFunction::Cont
        | WireFunction::Diode => Some((AD1F, 0x00, 3)),
        WireFunction::Acv | WireFunction::Aci => Some((RMSF, 0x06, 8)),
        // power reads both converters' sides of the low-pass and RMS registers (FrontEnd::read_power)
        WireFunction::DcPower | WireFunction::AcPower => Some((RMSF, 0x06, 0)),
        _ => None,
    }
}

/// A power update as a look's bytes, for telling it from the last (`Sample::fresh`): a fold of all of it.
fn digest(b: &PowerBlock) -> [u8; DATA] {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in [i64::from(b.x), b.upper, i64::from(b.y), b.yy] {
        h = (h ^ v as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h.to_le_bytes()
}

/// Every power update in the log (`OPEN_DM_POWER_DEBUG=1`).
fn power_debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OPEN_DM_POWER_DEBUG").is_some())
}

/// A power look's data: the update, and its digest as the data.
fn take_power<F: FrontEnd>(fe: &mut F, data: &mut [u8; DATA], block: &mut PowerBlock) -> Result<(), FrontEndError> {
    *block = fe.read_power()?;
    *data = digest(block);
    Ok(())
}

/// The conversion a look's data is: its index in the epoch, and when it ended (at the latest).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    pub index: u64,
    pub t_end: u64,
}

/// What a look reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// `INTF`, until a result shows (the phase unknown) - and the data when it does.
    Scan,
    /// `INTF` alone, inside the next result's bracket: it narrows the bracket, nothing else.
    Probe,
    /// `INTF` and the data, between two results: the data is the one before.
    Take,
}

/// One look, begun at `t0`: what it read (its kind), `INTF`'s bit and when that read was over (`t_intf`), and - when
/// it read the data - when that was over (`t_data`) and whether the data differs from the last conversion's handed
/// over. A take reads the data first and `INTF` after; a scan `INTF` first, then the data when the bit is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sample {
    pub kind: Kind,
    pub t0: u64,
    pub t_intf: u64,
    pub t_data: u64,
    pub set: bool,
    pub data: bool,
    pub fresh: bool,
}

/// What the looks know of the next result's `INTF` bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bit {
    /// Nothing: no look read `INTF` inside its bracket. A take after it finds the bit set.
    Unread,
    /// A probe found it set, and cleared it: a take after it finds it clear.
    Seen,
    /// A probe found it clear: the result came later - or during the probe's read, cleared unseen.
    NotYet,
    /// A look that took nothing read `INTF` inside its bracket: the bit may be gone. No probe after it.
    Spent,
}

/// What is known of a conversion's end: after `lo`, and by `hi`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bracket {
    index: u64,
    lo: u64,
    hi: u64,
}

/// When to look at the chip, what to read, and which conversion a look's data is.
///
/// The chip converts on its crystal: conversion `k` ends one period after `k - 1`. Once one conversion's end is
/// bracketed between the times of two looks, every later end is known to within the bracket and how far the period
/// may be off, and a look's data is told by time alone - it is conversion `k`'s when `k`'s end surely came before
/// the look and `k + 1`'s surely after the data was read. So the data is read in that gap, half way between two
/// results ([`Kind::Take`]): one look a conversion. It never races a result, so its `INTF` read never meets one (the
/// chip clears a bit unseen when its result lands during the read), and the data is never torn.
///
/// The brackets come from `INTF` alone ([`Kind::Probe`]): a look inside the next result's bracket narrows it - a set
/// bit from above, a clear one from below (a result landing during the read is cleared unseen, but it landed after
/// the read began: the bound holds). One probe a conversion, as after a clear one the bit may be gone; probes go
/// while a bracket is wider than a sixteenth of the period ([`NARROW_MIN_NS`]..[`NARROW_MAX_NS`]) and every
/// [`PROBE_EVERY`] conversions. The period is the table's, trusted to [`SLACK_PER_MILLE`], until two probed brackets
/// [`MEASURE_AFTER`] conversions apart measure it.
///
/// A take the core makes late may fall inside the next result's bracket: whether that one is in the data cannot be
/// told, so nothing is taken and the next take, in the gap after it, takes that one; those between are lost and
/// counted so. A take that finds no bit where no probe ran, or a probe that finds a result before its bracket, means
/// the brackets no longer hold (the chip late, early or stopped): the phase is looked for afresh, the next index
/// counted by time - never one too few.
#[derive(Clone, Debug)]
pub(super) struct Pacer {
    nominal: u64,
    /// the period's estimate, and how far the chip's may be from it
    period: u64,
    slack: u64,
    narrow: u64,
    scan: u64,
    /// a conversion whose end is bracketed by looks: the next ends follow from it; `None` while the phase is unknown
    reference: Option<Bracket>,
    /// a probed bracket from earlier in the phase, to measure the period against
    anchor: Option<Bracket>,
    /// the next conversion to take: those before it were taken or lost
    next: u64,
    /// what the looks know of `next`'s bit
    bit: Bit,
    /// conversions taken since the last probe
    since_probe: u32,
    /// the last look's `INTF` read began then
    last_t0: u64,
    due: u64,
    /// counts, for the diagnostics line: looks, set, taken, probed, skipped (a take too late), phases lost, scans;
    /// 11: the worst lateness in the window
    pub stats: [u64; 12],
}

impl Pacer {
    pub fn new(period_ns: u64, now_ns: u64) -> Self {
        let period = period_ns.max(2);
        let scan = (period / 8).clamp(SCAN_MIN_NS, SCAN_MAX_NS);
        Self {
            nominal: period,
            period,
            slack: (period * SLACK_PER_MILLE / 1000).max(1),
            narrow: (period / 16).clamp(NARROW_MIN_NS, NARROW_MAX_NS),
            scan,
            reference: None,
            anchor: None,
            next: 0,
            bit: Bit::Unread,
            since_probe: 0,
            last_t0: now_ns,
            due: now_ns + scan,
            stats: [0; 12],
        }
    }

    /// When to look next.
    pub fn due(&self) -> u64 {
        self.due
    }

    /// The phase's anchor and its latest bracket, once they are far enough apart to measure the period: the span
    /// grows for as long as the phase holds.
    fn span(&self) -> Option<(Bracket, Bracket)> {
        let (a, b) = (self.anchor?, self.reference?);
        (b.index >= a.index + MEASURE_AFTER).then_some((a, b))
    }

    /// The bracket of conversion `k`, from the reference (`k` at or after it).
    fn bracket(&self, r: Bracket, k: u64) -> Bracket {
        let j = k.saturating_sub(r.index);
        Bracket {
            index: k,
            lo: r.lo + j * (self.period - self.slack),
            hi: r.hi.saturating_add(j * (self.period + self.slack)),
        }
    }

    /// The newest conversion whose end surely came by `t`, if any at or after the reference.
    fn surely_by(&self, r: Bracket, t: u64) -> Option<u64> {
        (r.hi <= t).then(|| r.index + (t - r.hi) / (self.period + self.slack))
    }

    /// Whether the next conversion's bracket wants a probe.
    fn wants_probe(&self, r: Bracket) -> bool {
        let n = self.bracket(r, self.next);
        self.bit == Bit::Unread && (n.hi - n.lo > self.narrow || self.since_probe >= PROBE_EVERY)
    }

    /// What a look at `now` reads.
    pub fn kind(&self, now: u64) -> Kind {
        let Some(r) = self.reference else { return Kind::Scan };
        if self.wants_probe(r) && now < self.bracket(r, self.next).hi {
            Kind::Probe
        } else {
            Kind::Take
        }
    }

    /// Takes the period two brackets allow, if it is one the table's can be off to ([`PERIOD_PER_MILLE`]).
    fn measure(&mut self, a: Bracket, b: Bracket) {
        let Some(n) = b.index.checked_sub(a.index).filter(|&n| n > 0) else { return };
        let shortest = b.lo.saturating_sub(a.hi) / n;
        let longest = b.hi.saturating_sub(a.lo).div_ceil(n);
        let period = (shortest + longest) / 2;
        let off = self.nominal * PERIOD_PER_MILLE / 1000;
        if (self.nominal - off..=self.nominal + off).contains(&period) {
            self.period = period;
            self.slack = (longest - shortest).div_ceil(2).clamp(1, period / 2);
        }
    }

    /// A bracket from looks: the reference from now on; with the phase's first - the narrowest of its first few, as
    /// the anchor's width limits the measurement - it measures the period.
    fn refer(&mut self, b: Bracket) {
        match self.anchor {
            None => self.anchor = Some(b),
            Some(a) if b.index >= a.index + MEASURE_AFTER => self.measure(a, b),
            Some(a) if b.hi - b.lo < a.hi - a.lo => self.anchor = Some(b),
            Some(_) => {}
        }
        self.reference = Some(b);
    }

    /// The next look: a probe at the middle of the next result's bracket while it wants one, else the take just after
    /// its latest end. A bracket wider than half a period - grown past use while late looks gave no probe a chance -
    /// sends the phase to be looked for afresh.
    fn schedule(&mut self, now: u64) {
        let Some(r) = self.reference else {
            self.due = now + self.scan;
            return;
        };
        let n = self.bracket(r, self.next);
        if n.hi - n.lo > self.period / 2 {
            self.lose(now);
            return;
        }
        let at = if self.wants_probe(r) { n.lo + (n.hi - n.lo) / 2 } else { n.hi + TAKE_AFTER_NS };
        self.due = at.max(now + 1);
    }

    /// The brackets no longer hold: the phase looked for afresh, the period the table's again. The count goes on from
    /// the first result that cannot have landed by now - every one that may have is counted lost (never one too few).
    fn lose(&mut self, now: u64) {
        self.stats[5] += 1;
        if let Some(r) = self.reference {
            while self.bracket(r, self.next).lo < now {
                self.next += 1;
            }
        }
        self.reference = None;
        self.anchor = None;
        self.bit = Bit::Unread;
        self.period = self.nominal;
        self.slack = (self.nominal * SLACK_PER_MILLE / 1000).max(1);
        self.due = now + self.scan;
    }

    /// A look, and the conversion its data is, when it read data that can be told.
    pub fn look(&mut self, s: Sample) -> Option<Seen> {
        self.stats[0] += 1;
        if s.set {
            self.stats[1] += 1;
        }
        self.stats[11] = self.stats[11].max(s.t0.saturating_sub(self.due));
        let prev = std::mem::replace(&mut self.last_t0, s.t0);
        let shortest = self.period - self.slack;
        let Some(r) = self.reference else {
            // the phase unknown: looking until a result shows
            self.stats[6] += 1;
            if !s.set {
                self.due = s.t_intf + self.scan;
                return None;
            }
            let end = s.t_data.max(s.t_intf);
            if s.t_intf - prev > shortest {
                // a stall while the phase is unknown: as many results as the time could hold may have landed by the
                // time the data was read - the newest that may have is counted (never one too few), and the phase
                // stays unknown: the look says not when the result landed
                let index = self.next + (end - prev).saturating_sub(1) / shortest;
                self.next = index + 1;
                self.due = end + self.scan;
                return s.data.then(|| {
                    self.stats[2] += 1;
                    Seen { index, t_end: end }
                });
            }
            // the first result of the phase: it landed since the look before
            let index = self.next;
            let b = Bracket { index, lo: prev, hi: s.t_intf };
            self.refer(b);
            self.next = index + 1;
            self.bit = Bit::Unread;
            // the data, read after INTF, is it while the next result cannot have landed yet
            let seen = (s.data && b.lo + shortest >= s.t_data).then(|| {
                self.stats[2] += 1;
                Seen { index, t_end: b.hi }
            });
            self.schedule(s.t_data.max(s.t_intf));
            return seen;
        };
        let n = self.bracket(r, self.next);
        if s.kind == Kind::Probe {
            // a probe of the next result
            self.stats[3] += 1;
            self.bit = if s.set { Bit::Seen } else { Bit::NotYet };
            self.since_probe = 0;
            if s.set && s.t_intf <= n.lo {
                // a result before its bracket: the brackets no longer hold (the chip early)
                self.lose(s.t_intf);
                return None;
            }
            if !s.set && s.t0 >= n.hi {
                // past its bracket and no result: the chip late, or stopped
                self.lose(s.t_intf);
                return None;
            }
            let b = if s.set { Bracket { hi: n.hi.min(s.t_intf), ..n } } else { Bracket { lo: n.lo.max(s.t0), ..n } };
            self.refer(b);
            self.schedule(s.t_intf);
            return None;
        }
        // a take: the data, read first, is the newest result surely in before the look began, when the one after
        // surely was not by the time the data was read
        let end = s.t_data.max(s.t_intf);
        let Some(done) = self.surely_by(r, s.t0).filter(|&d| d >= self.next) else {
            // early: nothing to take yet
            self.schedule(end);
            return None;
        };
        if self.bracket(r, done + 1).lo < s.t_data {
            // too late: the one after may be in the data - nothing taken; it is taken after it, those before it are
            // lost. This look's INTF read may have taken its bit: no probe for it
            self.stats[4] += 1;
            self.next = done + 1;
            self.bit = Bit::Spent;
            self.schedule(end);
            return None;
        }
        if !s.set && done == self.next {
            match self.bit {
                Bit::Unread if s.t_intf <= self.bracket(r, done + 1).lo => {
                    // no bit where a result surely came, and no look read it before: the brackets no longer hold
                    // (the chip late, or stopped) - the phase is looked for afresh
                    self.lose(end);
                    return None;
                }
                Bit::NotYet if !s.fresh => {
                    // a probe found it not yet in, no bit came since, and the data is the last one's: cleared unseen
                    // during the probe's read on a steady input - or the chip late, or stopped. Not taken (counted
                    // lost: a conversion is never handed over twice); the next one tells
                    self.stats[4] += 1;
                    self.next = done + 1;
                    self.bit = Bit::Unread;
                    self.schedule(end);
                    return None;
                }
                // new data after a probe that found it not yet in: the result landed during the probe's read, its
                // bit cleared unseen - or the bit read late, past the next one's start
                _ => {}
            }
        }
        self.stats[2] += 1;
        let b = self.bracket(r, done);
        self.next = done + 1;
        // the INTF read, after the data, may have run into the next result's bracket and taken its bit
        self.bit = if s.t_intf > self.bracket(r, self.next).lo { Bit::Spent } else { Bit::Unread };
        self.since_probe += 1;
        self.schedule(end);
        Some(Seen { index: done, t_end: b.hi })
    }
}

/// How the current configuration is watched.
struct Watch {
    cfg: Config,
    epoch: u32,
    period: u64,
    flag: u8,
    addr: u8,
    len: usize,
    pacer: Pacer,
    /// the data of the last conversion handed over
    last: Option<[u8; DATA]>,
    /// the diagnostics line's last time and counts
    shown: (u64, [u64; 12]),
    /// the power functions' reading of every update
    power: Option<PowerWatch>,
}

impl Watch {
    /// The crystal against the core's clock: where this row's period is the crystal's alone and the pacer has a span.
    fn timebase(&self) -> Option<TimebaseSample> {
        let ticks = timing::exact_period_ticks(&self.cfg)?;
        let (a, b) = self.pacer.span()?;
        let end = |b: Bracket| EndBracket { index: b.index, lo_ns: b.lo, hi_ns: b.hi };
        Some(TimebaseSample { ticks, first: end(a), latest: end(b) })
    }

    /// The conversion a look's data is, decoded for the configuration.
    fn conversion<F: FrontEnd>(&self, fe: &mut F, data: &[u8; DATA], seen: Seen) -> Result<Conversion, FrontEndError> {
        let mut block = AdRaw { bytes: [0; 16], len: 16 };
        block.bytes[self.addr as usize..self.addr as usize + self.len].copy_from_slice(&data[..self.len]);
        let raw = fe.decode_block(&block, seen.t_end)?.ok_or(FrontEndError::Unsupported)?;
        let (value, flags, aux) = convert(&self.cfg, &raw);
        Ok(Conversion {
            epoch: self.epoch,
            index: seen.index,
            t_end_ns: seen.t_end,
            aperture_ns: self.period,
            value,
            code: code_of(self.flag, data),
            flags,
            aux,
            power: None,
            peak: raw.peak,
            count: raw.count,
            truth: None,
        })
    }

    /// With `OPEN_DM_NATIVE_STATS` set, a line every 2 s: what the looks found, and the period.
    fn diagnostics(&mut self, now: u64) {
        if now < self.shown.0 + 2_000_000_000 || std::env::var_os("OPEN_DM_NATIVE_STATS").is_none() {
            return;
        }
        let s = self.pacer.stats;
        let d: Vec<u64> = s.iter().zip(self.shown.1.iter()).map(|(a, b)| a.saturating_sub(*b)).collect();
        self.pacer.stats[11] = 0;
        debug!(
            "native {:?} over {:.1} s: looks {} set {} taken {} probed {} skipped {} lost-phase {} scan {} worst-late {} us; period {} ns +-{}",
            self.cfg.function,
            (now - self.shown.0) as f64 / 1e9,
            d[0],
            d[1],
            d[2],
            d[3],
            d[4],
            d[5],
            d[6],
            s[11] / 1000,
            self.pacer.period,
            self.pacer.slack
        );
        self.shown = (now, s);
    }
}

/// The HY3131 front end under the measurement core, its conversions taken from the chip's flags; the driver's `read`
/// for the functions not watched (`native/polled.rs`).
pub struct Native<F> {
    polled: Polled<F>,
    watch: Option<Watch>,
    /// a die probe on a watched function: its configuration and epoch, watched again AFTER_PROBE_NS after it ended
    /// (when, once it has)
    resume: Option<(Config, u32)>,
    resume_at: Option<u64>,
}

impl<F: FrontEnd> Native<F> {
    pub fn new(fe: F) -> Self {
        Self { polled: Polled::new(fe), watch: None, resume: None, resume_at: None }
    }

    /// Watches `cfg`'s source from `now_ns` in `epoch`: a read clears the bits left behind, and the pacer finds the
    /// results' phase anew. `false`: the front end reads no registers (none to watch).
    fn start_watch(&mut self, cfg: Config, epoch: u32, now_ns: u64) -> Result<bool, FrontEndError> {
        let Some((flag, addr, len)) = source(cfg.function) else { return Ok(false) };
        let mut intf = [0u8; 1];
        let fe = self.polled.inner_mut();
        match fe.read_regs(INTF, &mut intf) {
            Ok(()) => {}
            Err(FrontEndError::Unsupported) => return Ok(false),
            Err(e) => return Err(e),
        }
        let power = if cfg.function.is_power() {
            let scales = fe.power_scales().ok_or(FrontEndError::Unsupported)?;
            fe.power_start(true)?;
            Some(PowerWatch::new(cfg.function == WireFunction::AcPower, scales))
        } else {
            None
        };
        let period = timing::running_period_ns(&cfg);
        self.watch = Some(Watch {
            cfg,
            epoch,
            period,
            flag,
            addr,
            len,
            pacer: Pacer::new(period, now_ns),
            last: None,
            shown: (now_ns, [0; 12]),
            power,
        });
        Ok(true)
    }

    pub fn inner(&self) -> &F {
        self.polled.inner()
    }
}

/// The log's line for a first power conversion that looked wrong (docs/components/DCPower.md, A start that reads
/// wrong), with the chip's configuration registers as they read then (R20-R36: R37 on is the datasheet's test mode).
fn log_suspect<F: FrontEnd>(fe: &mut F, s: &Suspect) {
    let mut regs = [0u8; 0x17];
    let regs = match fe.read_regs(0x20, &mut regs) {
        Ok(()) => regs.iter().map(|r| format!("{r:02x}")).collect::<Vec<_>>().join(" "),
        Err(e) => format!("unread ({e:?})"),
    };
    warn!(
        "power: the first conversion after a start read the volts' mean {} counts, their noise {} against \
         the zero's {:.0}: {}; R20-36 {regs}",
        s.y,
        s.noise,
        s.zero_noise,
        if s.again { "started again" } else { "the same after a new start, taken as the input's" }
    );
}

/// The raw code of a watched source's data, for debugging: AD1's 24 bits signed, the RMS converter's 37 bits.
fn code_of(flag: u8, d: &[u8]) -> i64 {
    if flag == RMSF {
        // (after the low-pass mean's three bytes)
        let byte = |i: usize| (if i == 4 { d[3 + i] & 0x1f } else { d[3 + i] }) as i64;
        (0..5).fold(0, |acc, i| acc | (byte(i) << (8 * i)))
    } else {
        let raw = (d[0] as u32) | ((d[1] as u32) << 8) | ((d[2] as u32) << 16);
        ((raw << 8) as i32 >> 8) as i64
    }
}

impl<F: FrontEnd> Converter for Native<F> {
    fn configure(&mut self, cfg: Config, now_ns: u64) -> Result<Configured, FrontEndError> {
        self.watch = None;
        self.resume = None;
        self.resume_at = None;
        let c = self.polled.configure(cfg, now_ns)?;
        // a read now clears the bits the configuration before left behind; the chip's own timing: the settling and the
        // discards the table gives (the driver's own read waits by itself), and its results timed as it runs them
        if !self.start_watch(cfg, c.epoch, now_ns)? {
            return Ok(c);
        }
        Ok(Configured { timing: timing::timing(&cfg), ..c })
    }

    /// A die probe: in the driver's reads, which poll drives while it runs; a watched function is watched again
    /// after it, and the core drops the table's discards - AD1 starts over with an empty filter. It waits out no relays
    /// on a DC row; on an AC row the RMS block started over too, and the table's settling is waited out as after a
    /// configure.
    fn probe_die(&mut self, now_ns: u64) -> Result<Option<Configured>, FrontEndError> {
        let Some((cfg, flag)) = self.watch.as_ref().map(|w| (w.cfg, w.flag)) else {
            return self.polled.probe_die(now_ns);
        };
        if cfg.function.is_power() {
            // a probe stops both fast converters, and power's start after it takes some 2 s: none while power runs
            return Ok(None);
        }
        let Some(c) = self.polled.probe_die(now_ns)? else { return Ok(None) };
        self.watch = None;
        self.resume = Some((cfg, c.epoch));
        // the input's path stays as it was: no tail of a switch
        let t = Timing { tail_ns: 0, ..timing::timing(&cfg) };
        Ok(Some(Configured { timing: if flag == RMSF { t } else { Timing { settle_ns: 0, ..t } }, ..c }))
    }

    fn take_die(&mut self) -> Option<f64> {
        self.polled.take_die()
    }

    fn poll(&mut self, now_ns: u64) -> Result<Poll, FrontEndError> {
        if let Some((cfg, epoch)) = self.resume {
            let fe = self.polled.inner_mut();
            if fe.probing() {
                fe.read()?;
                if fe.probing() {
                    return Ok(Poll::Pending { due_ns: now_ns + PROBE_POLL_NS });
                }
            }
            let at = *self.resume_at.get_or_insert(now_ns + AFTER_PROBE_NS);
            if now_ns < at {
                return Ok(Poll::Pending { due_ns: at });
            }
            self.resume = None;
            self.resume_at = None;
            self.start_watch(cfg, epoch, now_ns)?;
        }
        let Self { polled, watch, .. } = self;
        let Some(w) = watch.as_mut() else { return polled.poll(now_ns) };
        if now_ns < w.pacer.due() {
            return Ok(Poll::Pending { due_ns: w.pacer.due() });
        }
        w.diagnostics(now_ns);
        let fe = polled.inner_mut();
        let kind = w.pacer.kind(now_ns);
        let began = Instant::now();
        let since = |at: Instant| now_ns + at.elapsed().as_nanos() as u64 + GUARD_NS;
        let (mut intf, mut data) = ([0u8; 1], [0u8; DATA]);
        let (mut t_intf, mut t_data) = (now_ns, now_ns);
        let mut read = false;
        let mut block = PowerBlock::default();
        let power = w.power.is_some();
        if kind == Kind::Take {
            if power {
                take_power(fe, &mut data, &mut block)?;
            } else {
                fe.read_regs(w.addr, &mut data[..w.len])?;
            }
            t_data = since(began);
            read = true;
        }
        fe.read_regs(INTF, &mut intf)?;
        t_intf = t_intf.max(since(began));
        let set = intf[0] & w.flag != 0;
        if kind == Kind::Scan && set {
            if power {
                take_power(fe, &mut data, &mut block)?;
            } else {
                fe.read_regs(w.addr, &mut data[..w.len])?;
            }
            t_data = since(began);
            read = true;
        }
        let fresh = read && w.last != Some(data);
        match w.pacer.look(Sample { kind, t0: now_ns, t_intf, t_data, set, data: read, fresh }) {
            Some(seen) => {
                w.last = Some(data);
                let Some(pw) = w.power.as_mut() else { return Ok(Poll::New(w.conversion(fe, &data, seen)?)) };
                let (out, act) = pw.update(seen.index, &block);
                if power_debug() {
                    debug!("power {} {block:?} -> {:?} {act:?} {out:?}", seen.index, pw.phase());
                }
                if let Some(s) = pw.take_suspect() {
                    log_suspect(fe, &s);
                }
                match act {
                    Act::None => {}
                    Act::Start => fe.power_start(true)?,
                    Act::Restart => {
                        // the row whole, as the configure that started it
                        fe.configure(w.cfg)?;
                        fe.power_start(true)?
                    }
                    Act::Inputs(agnd) => fe.power_inputs(agnd)?,
                    Act::Chain(xy) => fe.power_chain(xy)?,
                }
                Ok(match out {
                    Some(o) => Poll::New(Conversion {
                        epoch: w.epoch,
                        index: seen.index,
                        t_end_ns: seen.t_end,
                        aperture_ns: w.period,
                        value: o.watts,
                        code: i64::from(block.x),
                        flags: o.flags,
                        aux: None,
                        power: Some(o.parts),
                        peak: Some(o.peak),
                        count: None,
                        truth: None,
                    }),
                    None => Poll::Pending { due_ns: w.pacer.due() },
                })
            }
            None => Ok(Poll::Pending { due_ns: w.pacer.due() }),
        }
    }

    fn debug(&mut self, req: Debug) -> Result<DebugReply, FrontEndError> {
        match req {
            Debug::Timebase => Ok(DebugReply::Timebase(self.watch.as_ref().and_then(Watch::timebase))),
            Debug::PowerCounts => Ok(DebugReply::PowerCounts(self.watch.as_ref().and_then(|w| {
                let (amps, volts, n) = w.power.as_ref()?.counts()?;
                let sense = w.power.as_ref()?.sense_count();
                Some(PowerCounts { amps, volts, n: n as u32, range: w.cfg.range, sense })
            }))),
            other => self.polled.debug(other),
        }
    }
}

#[cfg(test)]
mod tests;
