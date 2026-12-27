// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Power from the HY3131's two fast converters at once: the chip's own split of it, taken apart and rebuilt
//! (docs/components/DCPower.md, The AC/DC split).
//!
//! AD2 (X, the amps) and AD3 (Y, the volts) sample together. Every update - 53.3 ms on the AC rows' low-pass - the
//! chip gives each converter's low-pass mean over the last two halves (106.7 ms), and the mean of the high-passed
//! samples' product over the same window: X times Y (or X squared) from the upper chain, Y squared from the lower one.
//! The high-pass subtracts the low-pass output from two updates back. So the chip's own sum - the means' product plus
//! the high-passed product - is right for a steady load, and wrong wherever the means move: up to 3.7 times for a load
//! that changes at 0.3 to 12 Hz, and a percent at mains frequencies, whose residue in a window the means keep.
//!
//! The rebuild: an output is the mean of two halves, so the halves follow one from the other, `h(u) = 2 X(u) - h(u-1)`;
//! in half `j` the high-pass subtracted `a = X(j-2)` and `b = Y(j-2)`, so the window's mean product is the chain's
//! output and the mean over its two halves of `b h(j) + a g(j) - a b` (`h`, `g` the halves of X and Y). The start of
//! the recursion is unknown: it shows as an alternation at half the update rate. Each step's difference carries it
//! twice with the half's sign, so a running mean of the signed differences follows it - and the slow walk the outputs'
//! rounding drives into it; what is left of it cancels to first order between a window's two halves. Only the means
//! take part, which run on whatever the chains hold: the upper chain may switch between X times Y and X squared without
//! a break in the rebuild.
//!
//! Content near half the update rate (7 to 12 Hz) is hidden from the outputs: the two halves' mean of it is nearly
//! nothing. On the chip the rebuild is 13 to 24 % off there; [`Rebuild::band`] measures it in the rebuilt halves so a
//! reading it spoils can be told apart.

use super::frontend::{ConvFlags, PowerBlock, PowerParts, PowerScales};

/// One update of the chip, raw: the two low-pass means (counts) and the two chains (counts squared).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Update {
    /// X's low-pass mean (AD2).
    pub x: f64,
    /// The upper chain with `SVXI`: the mean of high-passed X times high-passed Y.
    pub xy: f64,
    /// Y's low-pass mean (AD3).
    pub y: f64,
    /// The lower chain: the mean of high-passed Y squared.
    pub yy: f64,
}

/// How many halves the start's alternation is followed over once there are that many (13.7 s): the signal's own
/// content leaks into the estimate as one over this, the walk the outputs' rounding drives as its root.
pub const ALT_TRACK: f64 = 256.0;
/// How many halves the band is measured over (3.4 s): long enough that a load's steps, which put some of their own
/// into it now and then, count as little as they cost - the share stays up only for content that stays.
pub const BAND_HALVES: usize = 64;
/// The band's product, as a share of the power over the same window, over which a reading is unsteady. Measured on the
/// meter, 6 Vpp on 4 V through 470 Ohm: sines of 7 Hz 0.062 (the power 2.5 % high), 8 Hz 0.21 (4.7 %), 9 and 10 Hz
/// over 1; 2 Hz up to 0.047, 6 Hz 0.014, 12 Hz 0.007, 50 Hz 0.001 (all within 0.5 %); squares of 2 Hz under 0.08
/// (within 0.3 %), 3 Hz at 20 % 0.42 (2.5 % high), 10 Hz 0.54.
pub const BAND_SHARE: f64 = 0.055;
/// The band's noise floor, counts: the walk's residual on a steady input with 5 counts of noise in a half (a model's
/// 18 minutes peaked at 21).
pub const BAND_FLOOR: f64 = 40.0;

/// Whether the band could put the power off by a percent or more (the rebuild's error on the chip for content at 7 to
/// 11 Hz): its product over [`BAND_SHARE`] of `power` - the mean product with the zeros taken out, counts squared -
/// once both bands are over their noise `floor`.
pub fn unsteady(band: (f64, f64), power: f64, floor: (f64, f64)) -> bool {
    band.0 > floor.0 && band.1 > floor.1 && band.0 * band.1 > BAND_SHARE * power.abs()
}

/// The halves of one output sequence: `h(u) = 2 m(u) - h(u-1)`, the start taken as `h(-1) = h(0)`. A wrong start leaves
/// `(-1)^u e` in every half; each step's difference carries `2 (-1)^u e` on top of the signal's own, so a mean of
/// `(-1)^u` times the differences, halved, is `e` - a constant level or a slow change adds nothing to it.
#[derive(Clone, Copy, Debug, Default)]
struct Halves {
    /// the last raw half (the recursion's own, start error included), and the index of the next
    raw: f64,
    n: u64,
    /// the start's error as it shows in the even halves
    err: f64,
}

impl Halves {
    /// The next half, raw.
    fn push(&mut self, m: f64) -> f64 {
        let raw = if self.n == 0 { m } else { 2.0 * m - self.raw };
        if self.n > 0 {
            let sign = if self.n.is_multiple_of(2) { 1.0 } else { -1.0 };
            let d = sign * (raw - self.raw) / 2.0;
            let gain = (1.0 / self.n as f64).max(1.0 / ALT_TRACK);
            self.err += gain * (d - self.err);
        }
        self.raw = raw;
        self.n += 1;
        raw
    }

    /// Half `u` with the start's error taken out.
    fn corrected(&self, raw: f64, u: u64) -> f64 {
        if u.is_multiple_of(2) {
            raw - self.err
        } else {
            raw + self.err
        }
    }
}

/// The rebuild of one stretch of updates without a gap.
#[derive(Clone, Debug, Default)]
pub struct Rebuild {
    x: Halves,
    y: Halves,
    /// the last two updates' raw halves of x and y
    raw: [(f64, f64); 2],
    /// the last four updates' means, newest last: a window's halves had those from three and two updates back
    /// subtracted
    means: Vec<(f64, f64)>,
    /// the raw halves of x and y, newest last, for the band
    recent: Vec<(f64, f64)>,
}

/// Halves kept for the band: its window, the 4-half mean before it and the second difference before that.
const RECENT: usize = BAND_HALVES + 5;

/// A window's half: its means of x and y, and the means the high-pass subtracted in it.
type Half = ((f64, f64), (f64, f64));

impl Rebuild {
    pub fn new() -> Self {
        Self::default()
    }

    /// A gap or a new start: the stretch begins again with the next update.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The updates taken since the last reset.
    pub fn len(&self) -> u64 {
        self.x.n
    }

    pub fn is_empty(&self) -> bool {
        self.x.n == 0
    }

    /// The next update's low-pass means, in order: every update, whatever the chains hold.
    pub fn push(&mut self, x: f64, y: f64) {
        let (hx, gy) = (self.x.push(x), self.y.push(y));
        self.raw = [self.raw[1], (hx, gy)];
        self.means.push((x, y));
        if self.means.len() > 4 {
            self.means.remove(0);
        }
        self.recent.push((hx, gy));
        if self.recent.len() > RECENT {
            self.recent.remove(0);
        }
    }

    /// The stretch holds what a window's products need: the means from three updates back.
    pub fn ready(&self) -> bool {
        self.means.len() == 4
    }

    /// The latest update's means.
    pub fn means(&self) -> Option<(f64, f64)> {
        self.means.last().copied()
    }

    /// The window's two halves, the start's error as estimated now taken out, and what the high-pass subtracted in
    /// each: `((h, g), (a, b))`, the older half first.
    fn window(&self) -> Option<[Half; 2]> {
        if !self.ready() {
            return None;
        }
        let u = self.x.n - 1;
        let half = |k: usize, i: u64| (self.x.corrected(self.raw[k].0, i), self.y.corrected(self.raw[k].1, i));
        Some([(half(0, u - 1), self.means[0]), (half(1, u), self.means[1])])
    }

    /// The window's mean of x times y, from the upper chain's output on X times Y.
    pub fn xy(&self, chain: f64) -> Option<f64> {
        let w = self.window()?;
        Some(chain + w.iter().map(|&((h, g), (a, b))| b * h + a * g - a * b).sum::<f64>() / 2.0)
    }

    /// The window's mean of y squared, from the lower chain's output.
    pub fn yy(&self, chain: f64) -> Option<f64> {
        let w = self.window()?;
        Some(chain + w.iter().map(|&((_, g), (_, b))| 2.0 * b * g - b * b).sum::<f64>() / 2.0)
    }

    /// The window's mean of x squared, from the upper chain's output on X squared.
    pub fn xx(&self, chain: f64) -> Option<f64> {
        let w = self.window()?;
        Some(chain + w.iter().map(|&((h, _), (a, _))| 2.0 * a * h - a * a).sum::<f64>() / 2.0)
    }

    /// The content of the recent rebuilt halves of x and of y near half the update rate, counts over the last
    /// [`BAND_HALVES`] halves: 1 for a sine at 9 Hz, over 0.47 from 7 to 12 Hz, under 0.06 below 5.5 Hz. Each half's
    /// second difference with its sign, `(-1)^i (h(i) - 2 h(i-1) + h(i-2)) / 4` (an alternation of `c` gives `c`), a
    /// mean over 4 of them, and how far those stray from their mean over the window (their standard deviation). An
    /// alternation that stays - the recursion's start, and the jumps model errors give it while content near half the
    /// update rate lasts - is their mean and does not count: the band falls as soon as such content ends. Content
    /// within about 0.3 Hz of half the update rate looks the same within the window and is not seen.
    pub fn band(&self) -> (f64, f64) {
        let n = self.recent.len();
        if n < 6 {
            return (0.0, 0.0);
        }
        let c: Vec<(f64, f64)> = (2..n)
            .map(|i| {
                let ((h, g), (h1, g1), (h2, g2)) = (self.recent[i], self.recent[i - 1], self.recent[i - 2]);
                let sign = if i % 2 == 0 { 0.25 } else { -0.25 };
                (sign * (h - 2.0 * h1 + h2), sign * (g - 2.0 * g1 + g2))
            })
            .collect();
        let m: Vec<(f64, f64)> =
            c.windows(4).map(|w| w.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x / 4.0, b + y / 4.0))).collect();
        let k = m.len().min(BAND_HALVES);
        let w = &m[m.len() - k..];
        let (mx, my) = w.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x / k as f64, b + y / k as f64));
        let (sx, sy) = w.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + (x - mx).powi(2), b + (y - my).powi(2)));
        ((sx / k as f64).sqrt(), (sy / k as f64).sqrt())
    }
}

/// Updates dropped after the converters start, while their first outputs settle and the rise a start of AD3 leaves on
/// it fades (measured: the means settle by the fifth update, the chains by the seventh; AD3 up to 54 counts high,
/// a time constant of 0.3 to 0.5 s - stock_config::POWER_R35).
pub const START_DROP: u8 = 16;
/// Updates the converters' zero is the mean of, on AGND.
pub const ZERO_TAKE: usize = 12;
/// A zero whose volts drift more than this many counts an update over those updates is AD3 still settling from its
/// start: start again.
pub const ZERO_DRIFT: f64 = 1.2;
/// Starts tried for a steady zero before the last one is taken as it is.
pub const STARTS: u8 = 3;
/// Updates dropped after the amplifiers move between AGND and the inputs: the window spans two updates, and the amps'
/// path settles within a third (measured: 0.13 % short on the third update after, settled on the fourth).
pub const SWITCH_DROP: u8 = 5;
/// AC power: updates on X times Y between two windows of X squared (0.85 s), the updates of X squared taken in one,
/// and those whose chain output is dropped after the upper chain changes: its window spans two updates, and a write
/// after a take lands late in the update (measured: the third update after the switch was 95 % the new chain, the
/// fourth all of it - the low-pass means move the same way after the amplifiers switch).
pub const AC_XY_RUN: u32 = 16;
pub const AC_XX_TAKE: usize = 3;
pub const CHAIN_DROP: u8 = 3;
/// A data word this close to the converters' rail is clipping.
pub const RAIL_MARGIN: f64 = 2.0;
/// A converter's low-pass mean driven past its range stops at about 261 500 counts either way (measured: OP2's input
/// on PB0 and on PB2), short of the data word's 262 143: a mean this far out is at the rail.
pub const MEAN_RAIL: f64 = 261_000.0;
/// DC power: the lower chain - the volts' high-passed square - at the first conversion after a start, over this many
/// times the zero's, is volts that still move or ring (measured at that update: good starts 2 600 counts squared
/// against the zero's 3 000; the start that read 1.5 to 3 times the volts, 16 million).
pub const NOISE_OVER_ZERO: f64 = 100.0;
/// The zero's noise is taken as at least this, counts squared, for the check above.
const NOISE_FLOOR: f64 = 1000.0;

/// What a [`PowerWatch`] needs done to the front end before the next update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    None,
    /// Both converters started again on one clock edge, the amplifiers on AGND.
    Start,
    /// The row written whole, as a configure does, and both converters started again on AGND: the first conversion
    /// after a start read wrong.
    Restart,
    /// The amplifiers on AGND (`true`) or the inputs.
    Inputs(bool),
    /// The upper chain on X times Y (`true`) or X squared.
    Chain(bool),
}

/// Where a [`PowerWatch`] is.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// The converters just started, the amplifiers on AGND: updates dropped.
    Starting { left: u8 },
    /// On AGND: the zero's updates, X and Y.
    Zero { seen: Vec<(f64, f64)> },
    /// Just moved to the inputs: updates dropped.
    Settling { left: u8 },
    /// Measuring; AC power counts its updates on X times Y.
    Measuring { run: u32 },
    /// AC power: the upper chain on X squared - updates dropped, then taken.
    Squares { left: u8, seen: Vec<f64> },
    /// AC power: back on X times Y - updates dropped.
    Back { left: u8 },
}

/// The first conversion after a start, when it looked wrong (docs/components/DCPower.md, A start that reads wrong): the
/// volts' mean, their noise (the lower chain, counts squared) and the zero's; `again`, a start was made again for it -
/// the next start's is taken as it reads, the input's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Suspect {
    pub y: i32,
    pub noise: i64,
    pub zero_noise: f64,
    pub again: bool,
}

/// A power conversion's value (watts), parts and flags; the band's product as a share of the power, for the log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Out {
    pub watts: f64,
    pub parts: PowerParts,
    pub flags: ConvFlags,
    /// How far from zero the amps went ([`Conversion::peak`](super::frontend::Conversion::peak)).
    pub peak: f64,
    pub band_share: f64,
}

/// The power functions' reading of every update (docs/components/DCPower.md, The firmware): the converters' zero on
/// AGND after each start, the inputs, then a conversion per update by the rebuild; AC power takes its amps' RMS in
/// windows of the upper chain on X squared.
#[derive(Clone, Debug)]
pub struct PowerWatch {
    ac: bool,
    scales: PowerScales,
    phase: Phase,
    /// the converters' zero on AGND, X and Y
    agnd: (f64, f64),
    starts: u8,
    rebuild: Rebuild,
    /// the last update's index
    last: Option<u64>,
    /// AC power: the amps' mean square about the true zero, counts squared, from the last window of X squared
    xx: Option<f64>,
    /// the recent updates' means over the AGND zero, measuring (Debug::PowerCounts)
    recent: Vec<(f64, f64)>,
    /// DC power with its volts at the load: AD1's counts on Sense HI in the recent updates, and whether it stood at its
    /// rail in the latest
    drops: Vec<f64>,
    sense_rail: bool,
    /// the power of the last POWER_HALVES conversions, counts squared: what the band is weighed against - a load
    /// switched off for a while has its band from the steps, not from a power near nothing
    powers: Vec<f64>,
    /// the lower chain over the zero's updates, and its mean once taken: AD3's own noise
    zero_noises: Vec<f64>,
    zero_noise: f64,
    /// the first conversion after this start was checked; a start was made again for one that read wrong
    checked: bool,
    redone: bool,
    /// the last check's finding, for the log
    suspect: Option<Suspect>,
    /// the updates for which a clipped sample still counts, the amps' and the volts'
    clipped: (u8, u8),
    /// how far the amps' samples went from their mean in the recent updates, counts
    swing: Swing,
    swings: Vec<f64>,
}

/// How far AD2's samples go from their mean by the peak hold, counts. Its lowest sample is now and then one that never
/// was - in one result of 75, short of the converter's end (docs/dm858-hy3131.md, The peak hold) - so a swing down
/// counts once the result before had it too.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Swing {
    down: f64,
}

impl Swing {
    /// The swing of a result with its lowest and highest sample.
    pub(super) fn take(&mut self, mean: f64, (lo, hi): (i32, i32)) -> f64 {
        let down = mean - f64::from(lo);
        (f64::from(hi) - mean).max(down.min(std::mem::replace(&mut self.down, down)))
    }
}

/// Updates the counts over the AGND zero are the mean of (1.7 s).
const COUNTS_OVER: usize = 32;
/// DC power with its volts at the load: the updates whose drop is held against the current path (0.5 s - AD1 converts
/// about every 26 ms, so each update finds one) and those it is taken from, what a drop may stray under and past the
/// path's (its zero and noise, the amps' zero, AD1's offset with the power converters running), and AD1's rail on DC
/// volts' 1 V set-up (about 1.40 V).
const DROPS_OVER: usize = 9;
const DROPS_TAKEN: usize = 2;
const SENSE_SLACK_V: (f64, f64) = (0.003, 0.02);
const AD1_RAIL: i32 = 8_300_000;
/// Conversions whose power the band is weighed against (13.7 s): the load's power over several of its cycles, not
/// the part of one a window of the band holds.
const POWER_HALVES: usize = 256;
/// A clipped sample spoils the updates whose windows hold it: DC power's, two halves behind a filter of four; AC power's
/// until the amps' RMS is taken anew, [`AC_XY_RUN`] and the windows of X squared around it.
const CLIPPED_DC: u8 = 4;
const CLIPPED_AC: u8 = 28;
/// Updates the amps' peaks are the largest of: 1.07 s, so that autorange does not go down between two pulses of a load
/// that draws one a second.
const SWINGS_OVER: usize = 20;

impl PowerWatch {
    /// A watch on converters the caller has just started on AGND ([`Act::Start`]).
    pub fn new(ac: bool, scales: PowerScales) -> Self {
        Self {
            ac,
            scales,
            phase: Phase::Starting { left: START_DROP },
            agnd: (0.0, 0.0),
            starts: 1,
            rebuild: Rebuild::new(),
            last: None,
            xx: None,
            recent: Vec::new(),
            drops: Vec::new(),
            sense_rail: false,
            powers: Vec::new(),
            zero_noises: Vec::new(),
            zero_noise: 0.0,
            checked: false,
            redone: false,
            suspect: None,
            clipped: (0, 0),
            swing: Swing::default(),
            swings: Vec::new(),
        }
    }

    /// The first conversion after a start that looked wrong, once.
    pub fn take_suspect(&mut self) -> Option<Suspect> {
        self.suspect.take()
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// The converters' zero on AGND, X and Y, once taken.
    pub fn agnd(&self) -> (f64, f64) {
        self.agnd
    }

    /// The mean of the recent updates' means over the AGND zero, amps and volts, and how many: with the inputs open the
    /// true zero's offset, with a known voltage on the volts' scale.
    pub fn counts(&self) -> Option<(f64, f64, usize)> {
        let n = self.recent.len();
        (n > 0).then(|| {
            let (a, v) = self.recent.iter().fold((0.0, 0.0), |(a, v), p| (a + p.0, v + p.1));
            (a / n as f64, v / n as f64, n)
        })
    }

    /// DC power with its volts at the load: AD1's mean count on Sense HI over the recent updates.
    pub fn sense_count(&self) -> Option<f64> {
        (!self.drops.is_empty()).then(|| self.drops.iter().sum::<f64>() / self.drops.len() as f64)
    }

    /// The true zeros, counts: the AGND zero and the calibration's offset over it.
    pub fn zeros(&self) -> (f64, f64) {
        (self.agnd.0 + self.scales.amps_offset, self.agnd.1 + self.scales.volts_offset)
    }

    /// The next update (its index in the epoch): a conversion when there is one, and what the front end must do next.
    pub fn update(&mut self, index: u64, b: &PowerBlock) -> (Option<Out>, Act) {
        let (x, y) = (f64::from(b.x), f64::from(b.y));
        if self.last.is_some_and(|l| index != l + 1) {
            self.rebuild.reset();
            self.powers.clear();
            self.drops.clear();
        }
        self.last = Some(index);
        if matches!(self.phase, Phase::Measuring { .. } | Phase::Squares { .. } | Phase::Back { .. }) {
            self.rebuild.push(x, y);
            self.recent.push((x - self.agnd.0, y - self.agnd.1));
            if self.recent.len() > COUNTS_OVER {
                self.recent.remove(0);
            }
            self.peaks(b);
            if let (Some(code), Some(_)) = (b.sense, self.scales.sense) {
                self.sense_rail = code.abs() >= AD1_RAIL;
                self.drops.push(f64::from(code));
                if self.drops.len() > DROPS_OVER {
                    self.drops.remove(0);
                }
            }
        }
        let phase = std::mem::replace(&mut self.phase, Phase::Measuring { run: 0 });
        let (next, out, act) = self.step(phase, b, x, y);
        self.phase = next;
        (out, act)
    }

    /// One update in `phase`: the phase after it, a conversion when there is one, and what the front end must do.
    fn step(&mut self, phase: Phase, b: &PowerBlock, x: f64, y: f64) -> (Phase, Option<Out>, Act) {
        match phase {
            Phase::Starting { left } => {
                let left = left.saturating_sub(1);
                if left > 0 {
                    return (Phase::Starting { left }, None, Act::None);
                }
                self.zero_noises.clear();
                (Phase::Zero { seen: Vec::new() }, None, Act::None)
            }
            Phase::Zero { mut seen } => {
                seen.push((x, y));
                self.zero_noises.push(b.yy as f64);
                if seen.len() < ZERO_TAKE {
                    return (Phase::Zero { seen }, None, Act::None);
                }
                let n = seen.len() as f64;
                let half = seen.len() / 2;
                let mean = |v: &[(f64, f64)]| v.iter().map(|p| p.1).sum::<f64>() / v.len() as f64;
                let drift = (mean(&seen[half..]) - mean(&seen[..half])) / half as f64;
                if drift.abs() > ZERO_DRIFT && self.starts < STARTS {
                    self.starts += 1;
                    return (Phase::Starting { left: START_DROP }, None, Act::Start);
                }
                self.agnd = (seen.iter().map(|p| p.0).sum::<f64>() / n, seen.iter().map(|p| p.1).sum::<f64>() / n);
                self.zero_noise = self.zero_noises.iter().sum::<f64>() / self.zero_noises.len() as f64;
                (Phase::Settling { left: SWITCH_DROP }, None, Act::Inputs(false))
            }
            Phase::Settling { left } => {
                let left = left.saturating_sub(1);
                if left > 0 {
                    return (Phase::Settling { left }, None, Act::None);
                }
                self.rebuild.reset();
                self.powers.clear();
                self.drops.clear();
                if self.ac {
                    // the amps' RMS first: AC power's conversions carry it from the first on (autorange judges it)
                    return (Phase::Squares { left: CHAIN_DROP, seen: Vec::new() }, None, Act::Chain(false));
                }
                (Phase::Measuring { run: 0 }, None, Act::None)
            }
            Phase::Measuring { run } => {
                if !b.xy {
                    // the upper chain is not on X times Y: put it back
                    return (Phase::Back { left: CHAIN_DROP }, None, Act::Chain(true));
                }
                if !self.checked && self.rebuild.ready() {
                    // the first conversion: one that looks wrong takes a start made again, once
                    self.checked = true;
                    if let Some(s) = self.suspect_of(b) {
                        self.suspect = Some(Suspect { again: !self.redone, ..s });
                        if !self.redone {
                            self.redone = true;
                            self.checked = false;
                            self.starts = 1;
                            // the counts the calibration takes: the next start's only
                            self.recent.clear();
                            return (Phase::Starting { left: START_DROP }, None, Act::Restart);
                        }
                    }
                }
                let out = self.conversion(b);
                if self.ac && run + 1 >= AC_XY_RUN {
                    return (Phase::Squares { left: CHAIN_DROP, seen: Vec::new() }, out, Act::Chain(false));
                }
                (Phase::Measuring { run: run + 1 }, out, Act::None)
            }
            Phase::Squares { left, mut seen } => {
                if left > 0 {
                    return (Phase::Squares { left: left - 1, seen }, None, Act::None);
                }
                if b.xy {
                    return (Phase::Back { left: CHAIN_DROP }, None, Act::Chain(true));
                }
                if let (Some(xx), Some((mx, _))) = (self.rebuild.xx(b.upper as f64), self.rebuild.means()) {
                    let x0 = self.zeros().0;
                    seen.push(xx - 2.0 * x0 * mx + x0 * x0);
                }
                if seen.len() < AC_XX_TAKE {
                    return (Phase::Squares { left: 0, seen }, None, Act::None);
                }
                self.xx = Some(seen.iter().sum::<f64>() / seen.len() as f64);
                (Phase::Back { left: CHAIN_DROP }, None, Act::Chain(true))
            }
            Phase::Back { left } => {
                let left = left.saturating_sub(1);
                (if left == 0 { Phase::Measuring { run: 0 } } else { Phase::Back { left } }, None, Act::None)
            }
        }
    }

    /// An update's peaks, one converter's: whether a sample is at the rail, and how far the amps' went.
    fn peaks(&mut self, b: &PowerBlock) {
        let held = if self.ac { CLIPPED_AC } else { CLIPPED_DC };
        let (lo, hi) = (f64::from(b.peak.0), f64::from(b.peak.1));
        let clips = lo.abs().max(hi.abs()) >= self.scales.rail - RAIL_MARGIN;
        let next = |left: u8, watched: bool| if watched && clips { held } else { left.saturating_sub(1) };
        self.clipped = (next(self.clipped.0, !b.volts_peaks), next(self.clipped.1, b.volts_peaks));
        if !b.volts_peaks {
            self.swings.push(self.swing.take(f64::from(b.x), b.peak));
            if self.swings.len() > SWINGS_OVER {
                self.swings.remove(0);
            }
        }
    }

    /// The first conversion's update, when it looks wrong: AD3's mean at its rail, or - DC power, whose volts hold
    /// still - their noise far over the zero's.
    fn suspect_of(&self, b: &PowerBlock) -> Option<Suspect> {
        let rail = f64::from(b.y).abs() >= MEAN_RAIL;
        let noisy = !self.ac && b.yy as f64 > NOISE_OVER_ZERO * self.zero_noise.max(NOISE_FLOOR);
        (rail || noisy).then_some(Suspect { y: b.y, noise: b.yy, zero_noise: self.zero_noise, again: false })
    }

    /// DC power with its volts at the load: the drop from the load's minus to COM as AD1 reads it on Sense HI, and
    /// whether Sense HI is open: AD1 at its rail, or a drop the current path cannot make - less than its shunt alone,
    /// more than its ohms, or against the current. AD1 has a change of the drop an update before the means have it,
    /// through their low-pass filter: the newest code waits.
    fn sense_drop(&self) -> Option<(f64, bool)> {
        let sc = self.scales.sense?;
        let codes = self.drops.split_last()?.1;
        let volts = |codes: &[f64]| (codes.iter().sum::<f64>() / codes.len() as f64 - sc.zero) * sc.volts_per_count;
        let taken = codes.get(codes.len().checked_sub(DROPS_TAKEN)?..)?;
        // the path against the amps of as many updates: a step of the current among these moves the two means apart by
        // up to an update's share
        let over = &self.recent[self.recent.len().saturating_sub(codes.len())..];
        let amps = over.iter().map(|p| (p.0 - self.scales.amps_offset) * self.scales.amps_per_count);
        let (low, high) = amps.clone().fold((f64::MAX, f64::MIN), |(l, h), a| (l.min(a), h.max(a)));
        let n = over.len() as f64;
        let through = amps.sum::<f64>() / n;
        let apart = sc.ohms.1 * (high - low) / n;
        let least = sc.ohms.0 * through.abs() - SENSE_SLACK_V.0 - apart;
        let most = sc.ohms.1 * through.abs() + SENSE_SLACK_V.1 + apart;
        let open = self.sense_rail || !(least..=most).contains(&(volts(codes) * through.signum()));
        Some((volts(taken), open))
    }

    /// A conversion from an update on X times Y: the rebuilt mean products with the true zeros taken out.
    fn conversion(&mut self, b: &PowerBlock) -> Option<Out> {
        let xy = self.rebuild.xy(b.upper as f64)?;
        let yy = self.rebuild.yy(b.yy as f64)?;
        let (x, y) = self.rebuild.means()?;
        let (x0, y0) = self.zeros();
        let power = xy - x0 * y - y0 * x + x0 * y0;
        let vv = yy - 2.0 * y0 * y + y0 * y0;
        let s = &self.scales;
        let mut volts = (y - y0) * s.volts_per_count;
        let amps = (x - x0) * s.amps_per_count;
        let mut watts = power * s.amps_per_count * s.volts_per_count;
        let mut flags = ConvFlags::NONE;
        // DC power with its volts at the load: less the drop to COM, the watts less what the current puts into it
        if let Some((drop, open)) = self.sense_drop() {
            volts -= drop;
            watts -= drop * amps;
            if open {
                flags.insert(ConvFlags::SENSE_OPEN);
            }
        }
        // a sample at the rail is clipping; a mean never gets there - the low-pass filter's stop short of it - so the
        // means count from MEAN_RAIL. The range is the amps': the volts' end is no reason for another one. DC power's
        // peak hold stays on the amps: its volts' peaks are told by their mean and their RMS, as a sine's
        let mean_at_rail = |v: i32| f64::from(v).abs() >= MEAN_RAIL;
        if mean_at_rail(b.x) {
            flags.insert(ConvFlags::SATURATED);
        } else if self.clipped.0 > 0 {
            flags.insert(ConvFlags::PEAKS_OVER);
        }
        let ripple = (2.0 * (yy - y * y).max(0.0)).sqrt();
        if mean_at_rail(b.y) || self.clipped.1 > 0 || y.abs() + ripple >= s.rail || volts.abs() > s.volts_limit {
            flags.insert(ConvFlags::OVERLOAD);
        }
        if !s.calibrated {
            flags.insert(ConvFlags::UNCAL);
        }
        self.powers.push(power.abs());
        if self.powers.len() > POWER_HALVES {
            self.powers.remove(0);
        }
        let mean_power = self.powers.iter().sum::<f64>() / self.powers.len() as f64;
        let band = self.rebuild.band();
        if unsteady(band, mean_power, (BAND_FLOOR, BAND_FLOOR)) {
            flags.insert(ConvFlags::UNSTEADY);
        }
        let parts = PowerParts {
            volts,
            amps,
            volts_rms: vv.max(0.0).sqrt() * s.volts_per_count,
            amps_rms: match (self.ac, self.xx) {
                (true, Some(xx)) => xx.max(0.0).sqrt() * s.amps_per_count,
                _ => f64::NAN,
            },
        };
        let band_share = band.0 * band.1 / mean_power.max(f64::MIN_POSITIVE);
        let swing = self.swings.iter().fold(0.0, |m: f64, v| m.max(*v)) * s.amps_per_count.abs();
        let peak = amps.abs() + (swing - s.amps_noise).max(0.0);
        Some(Out { watts, parts, flags, peak, band_share })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The HY3131 as measured (docs/components/DCPower.md, The AC/DC split): samples summed over halves; each output
    /// the mean of the last two halves; the high-pass subtracts the low-pass output from two updates back; the chains
    /// the mean of the high-passed products over the same two halves; every output rounded to a whole count.
    struct Chip {
        /// per half: means of x, y, x*y, y*y, x*x
        sums: Vec<[f64; 5]>,
        /// the low-pass outputs made so far (one at the end of each half), rounded
        outputs: Vec<(f64, f64)>,
        /// the chains' halves: X times Y, Y squared, X squared
        s: Vec<(f64, f64)>,
        sx: Vec<f64>,
        /// the halves' lowest and highest sample: the amps', the volts'
        ends: Vec<[(f64, f64); 2]>,
        /// the samples' noise (counts RMS) and the generator's state
        noise: f64,
        seed: u64,
    }

    /// Points per half the signals are sampled at.
    const POINTS: usize = 256;
    /// A half's length, s (4096 samples at 76.8 kHz).
    const HALF_S: f64 = 4096.0 / 76_800.0;

    impl Chip {
        fn new() -> Self {
            Self::noisy(0.0)
        }

        fn noisy(noise: f64) -> Self {
            Self {
                sums: Vec::new(),
                outputs: Vec::new(),
                s: Vec::new(),
                sx: Vec::new(),
                ends: Vec::new(),
                noise,
                seed: 0x9E37_79B9_7F4A_7C15,
            }
        }

        /// A normal deviate (Box-Muller on xorshift).
        fn gauss(&mut self) -> f64 {
            let mut next = || {
                self.seed ^= self.seed << 13;
                self.seed ^= self.seed >> 7;
                self.seed ^= self.seed << 17;
                ((self.seed >> 11) as f64 + 0.5) / (1u64 << 53) as f64
            };
            let (u1, u2) = (next(), next());
            (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
        }

        /// One half of the signals (functions of time in seconds), each sample within the data word; the update at its
        /// end.
        fn half(&mut self, x: &dyn Fn(f64) -> f64, y: &dyn Fn(f64) -> f64) -> Update {
            let j = self.sums.len();
            let t0 = j as f64 * HALF_S;
            let dt = HALF_S / POINTS as f64;
            let mut m = [0.0; 5];
            let mut ends = [(f64::INFINITY, f64::NEG_INFINITY); 2];
            for i in 0..POINTS {
                let t = t0 + (i as f64 + 0.5) * dt;
                let (xv, yv) = (x(t) + self.noise * self.gauss(), y(t) + self.noise * self.gauss());
                let (xv, yv) = (xv.clamp(-262_144.0, 262_143.0), yv.clamp(-262_144.0, 262_143.0));
                for (e, v) in ends.iter_mut().zip([xv, yv]) {
                    *e = (e.0.min(v), e.1.max(v));
                }
                m[0] += xv;
                m[1] += yv;
                m[2] += xv * yv;
                m[3] += yv * yv;
                m[4] += xv * xv;
            }
            for v in &mut m {
                *v /= POINTS as f64;
            }
            self.sums.push(m);
            self.ends.push(ends);
            // what the high-pass subtracts in this half: the output two updates back, nothing before there is one
            let (a, b) = if j >= 2 { self.outputs[j - 2] } else { (0.0, 0.0) };
            let s = m[2] - b * m[0] - a * m[1] + a * b;
            let sy = m[3] - 2.0 * b * m[1] + b * b;
            self.s.push((s, sy));
            self.sx.push(m[4] - 2.0 * a * m[0] + a * a);
            let prev = if j >= 1 { self.sums[j - 1] } else { m };
            let out = (((prev[0] + m[0]) / 2.0).round(), ((prev[1] + m[1]) / 2.0).round());
            self.outputs.push(out);
            let ps = if j >= 1 { self.s[j - 1] } else { (s, sy) };
            Update { x: out.0, y: out.1, xy: ((ps.0 + s) / 2.0).round(), yy: ((ps.1 + sy) / 2.0).round() }
        }

        /// The last update as the front end reads it, the upper chain on X times Y (`xy`) or X squared, the peaks the
        /// last half's: the amps' or the `volts`'.
        fn block(&self, xy: bool, volts: bool) -> PowerBlock {
            let j = self.sums.len() - 1;
            let peak = self.ends[j][usize::from(volts)];
            let (x, y) = self.outputs[j];
            let pair = |k: usize| if j >= 1 { (k, j - 1) } else { (k, j) };
            let (_, i) = pair(j);
            let upper = if xy { (self.s[i].0 + self.s[j].0) / 2.0 } else { (self.sx[i] + self.sx[j]) / 2.0 };
            PowerBlock {
                x: x as i32,
                upper: upper.round() as i64,
                y: y as i32,
                yy: ((self.s[i].1 + self.s[j].1) / 2.0).round() as i64,
                xy,
                peak: (peak.0 as i32, peak.1 as i32),
                volts_peaks: volts,
                sense: None,
            }
        }

        /// The true mean of x*x over halves `from..`.
        fn truth_xx(&self, from: usize) -> f64 {
            self.sums[from..].iter().map(|m| m[4]).sum::<f64>() / (self.sums.len() - from) as f64
        }

        /// The true mean of x*y and of y*y over halves `from..`.
        fn truth(&self, from: usize) -> (f64, f64) {
            let n = (self.sums.len() - from) as f64;
            let xy: f64 = self.sums[from..].iter().map(|m| m[2]).sum();
            let yy: f64 = self.sums[from..].iter().map(|m| m[3]).sum();
            (xy / n, yy / n)
        }
    }

    /// The updates after a start that the front end drops (the filters refill): the rebuild starts after them.
    const DROPPED: usize = 3;

    struct Run {
        rebuilt: f64,
        naive: f64,
        truth: f64,
        /// the largest band product as a share of the power, once the start's estimate settled
        band_share: f64,
        /// the largest band of x and of y once settled
        band: (f64, f64),
    }

    /// Runs `halves` halves through the chip and the rebuild.
    fn run_on(chip: &mut Chip, halves: usize, x: &dyn Fn(f64) -> f64, y: &dyn Fn(f64) -> f64) -> Run {
        let mut rb = Rebuild::new();
        let (mut rebuilt, mut naive, mut n) = (0.0, 0.0, 0);
        let (mut band_share, mut band) = (0.0f64, (0.0f64, 0.0f64));
        let mut first = None;
        for j in 0..halves {
            let up = chip.half(x, y);
            if j < DROPPED {
                continue;
            }
            rb.push(up.x, up.y);
            if let Some(xy) = rb.xy(up.xy) {
                first.get_or_insert(j - 1);
                rebuilt += xy;
                naive += up.x * up.y + up.xy;
                n += 1;
                if rb.len() > 40 {
                    let b = rb.band();
                    band_share = band_share.max(b.0 * b.1 / xy.abs());
                    band = (band.0.max(b.0), band.1.max(b.1));
                }
            }
        }
        let (truth, _) = chip.truth(first.unwrap());
        Run { rebuilt: rebuilt / n as f64, naive: naive / n as f64, truth, band_share, band }
    }

    fn run(halves: usize, x: &dyn Fn(f64) -> f64, y: &dyn Fn(f64) -> f64) -> Run {
        run_on(&mut Chip::new(), halves, x, y)
    }

    fn sine(f: f64, offset: f64, amp: f64) -> impl Fn(f64) -> f64 {
        move |t| offset + amp * (2.0 * std::f64::consts::PI * f * t).sin()
    }

    #[test]
    fn a_steady_load_is_right_either_way() {
        let r = run(200, &|_| 4000.0, &|_| 45000.0);
        assert!(
            (r.rebuilt / r.truth - 1.0).abs() < 1e-9 && (r.naive / r.truth - 1.0).abs() < 1e-9,
            "{} {} {}",
            r.rebuilt,
            r.naive,
            r.truth
        );
        assert!(r.band_share == 0.0);
    }

    #[test]
    fn fast_ripple_is_right_either_way() {
        // 100 Hz on an offset, the volts and the amps in phase (a resistor)
        let r = run(600, &sine(100.0, 4000.0, 3000.0), &sine(100.0, 45000.0, 34000.0));
        assert!((r.rebuilt / r.truth - 1.0).abs() < 2e-3, "rebuilt {} truth {}", r.rebuilt, r.truth);
        assert!((r.naive / r.truth - 1.0).abs() < 2e-3, "naive {} truth {}", r.naive, r.truth);
    }

    /// The band the chip's own split gets wrong, rebuilt: within 1 %.
    #[test]
    fn slow_changes_are_rebuilt() {
        for f in [0.2, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0] {
            let r = run(4000, &sine(f, 0.0, 3000.0), &sine(f, 0.0, 34000.0));
            assert!((r.rebuilt / r.truth - 1.0).abs() < 0.01, "{f} Hz: rebuilt {:.4}", r.rebuilt / r.truth);
            if (1.0..=5.0).contains(&f) {
                assert!(
                    (r.naive / r.truth - 1.0).abs() > 0.3,
                    "{f} Hz: the naive sum is off ({:.3})",
                    r.naive / r.truth
                );
            }
        }
    }

    #[test]
    fn a_load_switched_on_and_off_is_rebuilt() {
        // 2 Hz, on a fifth of the time: the meter read 85 % high with the chip's own split
        let square = |lo: f64, hi: f64| move |t: f64| if (t * 2.0).fract() < 0.2 { hi } else { lo };
        let r = run(4000, &square(500.0, 9000.0), &square(11000.0, 78000.0));
        assert!((r.rebuilt / r.truth - 1.0).abs() < 0.01, "rebuilt {:.4}", r.rebuilt / r.truth);
        assert!(r.naive / r.truth - 1.0 > 0.3, "naive {:.3}", r.naive / r.truth);
    }

    /// Content near half the update rate shows in the band; slow changes, mains ripple and a steady load do not - nor
    /// content within 0.3 Hz of half the update rate, which looks like the recursion's start within the window.
    #[test]
    fn content_near_half_the_update_rate_shows_in_the_band() {
        for (f, flagged) in [
            (0.5, false),
            (2.0, false),
            (4.0, false),
            (7.0, true),
            (8.0, true),
            (9.0, true),
            (9.4, false),
            (10.0, true),
            (11.0, true),
            (50.0, false),
            (60.0, false),
            (100.0, false),
        ] {
            let r = run(800, &sine(f, 0.0, 3000.0), &sine(f, 0.0, 34000.0));
            assert_eq!(r.band_share > BAND_SHARE, flagged, "{f} Hz: band {:.4} of the power", r.band_share);
        }
        // on a DC level the ripple's share is what counts
        let r = run(800, &sine(9.0, 4000.0, 100.0), &sine(9.0, 45000.0, 1000.0));
        assert!(r.band_share < BAND_SHARE, "a small ripple: {:.5}", r.band_share);
    }

    #[test]
    fn the_volts_squares_are_rebuilt_too() {
        let mut chip = Chip::new();
        let mut rb = Rebuild::new();
        let (mut yy, mut n, mut first) = (0.0, 0, None);
        for j in 0..4000 {
            let up = chip.half(&sine(3.0, 4000.0, 3000.0), &sine(3.0, 45000.0, 34000.0));
            if j < DROPPED {
                continue;
            }
            rb.push(up.x, up.y);
            if let Some(v) = rb.yy(up.yy) {
                first.get_or_insert(j - 1);
                yy += v;
                n += 1;
            }
        }
        let (_, truth) = chip.truth(first.unwrap());
        assert!((yy / n as f64 / truth - 1.0).abs() < 0.01, "{}", yy / n as f64 / truth);
    }

    /// Noise and the outputs' rounding over 18 minutes: the start's estimate follows the walk the rounding drives, the
    /// band stays at the noise's level and the power at the truth.
    #[test]
    fn a_long_noisy_run_stays_put() {
        // the samples' noise such that a half's mean has about 5 counts, as the volts' halves on the meter
        let noise = 5.0 * (POINTS as f64).sqrt();
        let r = run_on(&mut Chip::noisy(noise), 20_000, &|_| 4000.0, &|_| 45000.0);
        assert!((r.rebuilt / r.truth - 1.0).abs() < 2e-5, "steady: {:.6}", r.rebuilt / r.truth);
        assert!(r.band.0 < BAND_FLOOR && r.band.1 < BAND_FLOOR, "steady: band {:?}", r.band);
        let r = run_on(&mut Chip::noisy(noise), 20_000, &sine(2.0, 0.0, 3000.0), &sine(2.0, 0.0, 34000.0));
        assert!((r.rebuilt / r.truth - 1.0).abs() < 2e-3, "2 Hz: {:.5}", r.rebuilt / r.truth);
        assert!(r.band_share < BAND_SHARE, "2 Hz: band {:.4}", r.band_share);
    }

    #[test]
    fn a_reset_starts_the_stretch_again() {
        let mut rb = Rebuild::new();
        for _ in 0..3 {
            rb.push(1.0, 2.0);
            assert!(rb.xy(0.0).is_none(), "the means from three updates back are wanted");
        }
        rb.push(1.0, 2.0);
        assert_eq!(rb.xy(0.0), Some(2.0));
        rb.reset();
        rb.push(1.0, 2.0);
        assert!(rb.len() == 1 && rb.xy(0.0).is_none());
    }

    /// The window's mean of x squared from the upper chain on X squared, the rebuild running on through the chain's
    /// switches: right at mains frequencies, where the chip's own split keeps a percent of the window's residue.
    #[test]
    fn the_amps_squares_are_rebuilt_across_chain_switches() {
        for f in [2.0, 50.0, 60.0] {
            let mut chip = Chip::new();
            let mut rb = Rebuild::new();
            let (mut xx, mut n, mut first) = (0.0, 0, None);
            for j in 0..2000 {
                chip.half(&sine(f, 400.0, 9000.0), &sine(f, 2000.0, 70000.0));
                if j < DROPPED {
                    continue;
                }
                let b = chip.block(false, false);
                rb.push(f64::from(b.x), f64::from(b.y));
                if let Some(v) = rb.xx(b.upper as f64) {
                    first.get_or_insert(j - 1);
                    xx += v;
                    n += 1;
                }
            }
            let truth = chip.truth_xx(first.unwrap());
            assert!((xx / n as f64 / truth - 1.0).abs() < 2e-3, "{f} Hz: {}", xx / n as f64 / truth);
        }
    }

    fn scales() -> PowerScales {
        PowerScales {
            amps_per_count: 1e-3 / 1027.0,
            volts_per_count: 1.0 / 12446.0,
            amps_offset: 147.0,
            volts_offset: 486.0,
            rail: 262_143.0,
            volts_limit: 20.0,
            amps_noise: 0.0,
            calibrated: true,
            sense: None,
        }
    }

    /// A front end for the watch: the chip model with the amplifiers on AGND or the inputs and the upper chain as the
    /// watch sets them; the AGND levels and the inputs (counts, the true zeros included).
    struct Bench {
        chip: Chip,
        agnd: bool,
        xy: bool,
        starts: u32,
        level: (f64, f64),
        x: Box<dyn Fn(f64) -> f64>,
        y: Box<dyn Fn(f64) -> f64>,
        /// the volts' AGND level a start leaves drifting by this much an update (a tail), for this many starts
        tail: (f64, u32),
        /// the volts on the inputs for this many starts, in place of `y` (a start whose path came up wrong)
        wrong: (u32, Box<dyn Fn(f64) -> f64>),
        /// the starts made again (`Act::Restart`)
        restarts: u32,
        /// AD1's count on Sense HI in every block (DC power with its volts at the load)
        sense: Option<i32>,
    }

    impl Bench {
        fn new(x: impl Fn(f64) -> f64 + 'static, y: impl Fn(f64) -> f64 + 'static) -> Self {
            Self {
                chip: Chip::new(),
                agnd: true,
                xy: true,
                starts: 1,
                level: (300.0, 1700.0),
                x: Box::new(x),
                y: Box::new(y),
                tail: (0.0, 0),
                wrong: (0, Box::new(|_| 0.0)),
                restarts: 0,
                sense: None,
            }
        }

        /// The first `starts` starts read the volts as `y`.
        fn wrong(&mut self, starts: u32, y: impl Fn(f64) -> f64 + 'static) {
            self.wrong = (starts, Box::new(y));
        }

        /// Runs `n` updates through `w`; the conversions.
        fn run(&mut self, w: &mut PowerWatch, n: usize) -> Vec<Out> {
            let mut outs = Vec::new();
            for _ in 0..n {
                let j = self.chip.sums.len() as f64;
                let (agnd, level, tail) =
                    (self.agnd, self.level, if self.starts <= self.tail.1 { self.tail.0 } else { 0.0 });
                let wrong = self.starts <= self.wrong.0;
                let (fx, fy, fw) = (&self.x, &self.y, &self.wrong.1);
                let up = {
                    let xs = move |t: f64| if agnd { level.0 } else { fx(t) };
                    let ys = move |t: f64| match (agnd, wrong) {
                        (true, _) => level.1 + tail * j,
                        (false, true) => fw(t),
                        (false, false) => fy(t),
                    };
                    self.chip.half(&xs, &ys)
                };
                let _ = up;
                // AC power's peak hold is on the volts in every second update
                let volts = w.ac && self.chip.sums.len().is_multiple_of(2);
                let b = PowerBlock { sense: self.sense, ..self.chip.block(self.xy, volts) };
                let (out, act) = w.update(self.chip.sums.len() as u64, &b);
                outs.extend(out);
                match act {
                    Act::None => {}
                    Act::Start | Act::Restart => {
                        self.starts += 1;
                        self.restarts += u32::from(act == Act::Restart);
                        self.agnd = true;
                        self.xy = true;
                    }
                    Act::Inputs(a) => self.agnd = a,
                    Act::Chain(xy) => self.xy = xy,
                }
            }
            outs
        }
    }

    /// DC power: the zero on AGND after the start, the inputs, then a conversion an update - the watts from the true
    /// zeros (the AGND zero and the calibration's offsets over it).
    #[test]
    fn dc_power_takes_its_zero_on_agnd_then_measures() {
        let s = scales();
        // 4.5 V and 9.57 mA over the true zeros
        let (x, y) = (300.0 + 147.0 + 9830.0, 1700.0 + 486.0 + 56007.0);
        let mut bench = Bench::new(move |_| x, move |_| y);
        let mut w = PowerWatch::new(false, s);
        let first = START_DROP as usize + ZERO_TAKE + SWITCH_DROP as usize + 4;
        assert!(bench.run(&mut w, first - 1).is_empty(), "nothing before the rebuild's first pair");
        assert_eq!(w.agnd(), (300.0, 1700.0));
        let outs = bench.run(&mut w, 20);
        assert_eq!(outs.len(), 20, "then one an update");
        let o = outs[19];
        let (volts, amps) = (56007.0 * s.volts_per_count, 9830.0 * s.amps_per_count);
        assert!((o.parts.volts / volts - 1.0).abs() < 1e-6 && (o.parts.amps / amps - 1.0).abs() < 1e-6, "{o:?}");
        assert!((o.watts / (volts * amps) - 1.0).abs() < 1e-6, "{} W, {} W", o.watts, volts * amps);
        assert!((o.parts.volts_rms / volts - 1.0).abs() < 1e-6 && o.parts.amps_rms.is_nan());
        assert_eq!(o.flags, ConvFlags::NONE);
    }

    /// DC power with its volts at the load: the drop AD1 reads on Sense HI comes off the volts, and the current times
    /// it off the watts; a drop the current path cannot make - less than its shunt alone, more than its ohms, against
    /// the current, AD1 at its rail - is Sense HI open.
    #[test]
    fn dc_power_at_the_load_takes_the_drop_off() {
        let sc =
            super::super::frontend::SenseScale { zero: 18_221.0, volts_per_count: 1.0 / 5_947_824.0, ohms: (2.7, 4.5) };
        let s = PowerScales { sense: Some(sc), ..scales() };
        // 4.5 V and 9.57 mA over the true zeros
        let (x, y) = (300.0 + 147.0 + 9830.0, 1700.0 + 486.0 + 56007.0);
        let (volts, amps) = (56007.0 * s.volts_per_count, 9830.0 * s.amps_per_count);
        let run = |code: i32| {
            let mut bench = Bench::new(move |_| x, move |_| y);
            bench.sense = Some(code);
            let mut w = PowerWatch::new(false, s);
            let n = START_DROP as usize + ZERO_TAKE + SWITCH_DROP as usize + 24;
            *bench.run(&mut w, n).last().unwrap()
        };
        let code = |drop: f64| (sc.zero + drop / sc.volts_per_count).round() as i32;
        // the 10 Ohm shunts' 3.3 Ohm at 9.57 mA: 31.6 mV
        let d = 3.3 * amps;
        let o = run(code(d));
        assert!((o.parts.volts - (volts - d)).abs() < 1e-5, "{o:?}");
        assert!((o.watts - (volts - d) * amps).abs() < 1e-8, "{} W", o.watts);
        assert_eq!(o.flags, ConvFlags::NONE);
        assert_eq!(run(code(4.5 * amps + 0.021)).flags, ConvFlags::SENSE_OPEN, "more than the path's ohms");
        assert_eq!(run(code(2.7 * amps - 0.002)).flags, ConvFlags::NONE, "the shunt alone");
        assert_eq!(run(code(0.0)).flags, ConvFlags::SENSE_OPEN, "nothing dropped: Sense HI at COM");
        assert_eq!(run(code(-0.03)).flags, ConvFlags::SENSE_OPEN, "against the current");
        assert_eq!(run(8_388_607).flags, ConvFlags::SENSE_OPEN, "AD1 at its rail");
        let mut bench = Bench::new(move |_| x, move |_| y);
        let mut w = PowerWatch::new(false, scales());
        bench.sense = Some(code(1.0));
        let o = *bench.run(&mut w, START_DROP as usize + ZERO_TAKE + SWITCH_DROP as usize + 24).last().unwrap();
        assert!((o.parts.volts - volts).abs() < 1e-5, "no scale for Sense HI: the volts at the jacks");
    }

    /// The current comes on and goes off: AD1 has the drop's change at once, the means an update or two later. No
    /// reading says Sense HI open for it, and from the third update on the volts are the load's.
    #[test]
    fn the_drop_goes_with_a_step_of_the_current() {
        let sc = super::super::frontend::SenseScale { zero: 0.0, volts_per_count: 1.0 / 5_947_824.0, ohms: (2.7, 4.5) };
        let s = PowerScales { sense: Some(sc), ..scales() };
        let (x0, y0) = (300.0 + s.amps_offset, 1700.0 + s.volts_offset);
        // no current, then 95.7 mA and the 325 mV they drop in the current path, then none: 4.5 V at the load
        let (amps, volts) = (98_300.0, 56007.0 * s.volts_per_count);
        let drop = 3.4 * amps * s.amps_per_count;
        for ahead in 0..=1 {
            let mut w = PowerWatch::new(false, s);
            let mut bench = Bench::new(move |_| x0, move |_| y0 + 56007.0);
            bench.sense = Some(0);
            bench.run(&mut w, START_DROP as usize + ZERO_TAKE + SWITCH_DROP as usize + 24);
            for on in [true, false] {
                bench.sense = Some(if on { (drop / sc.volts_per_count).round() as i32 } else { 0 });
                let mut outs = bench.run(&mut w, ahead);
                let (x, y) = if on { (amps, drop / s.volts_per_count) } else { (0.0, 0.0) };
                bench.x = Box::new(move |_| x0 + x);
                bench.y = Box::new(move |_| y0 + 56007.0 + y);
                outs.extend(bench.run(&mut w, 24));
                for (n, o) in outs.into_iter().enumerate() {
                    let which = format!("on {on}, {ahead} ahead, conversion {n}: {o:?}");
                    assert!(!o.flags.contains(ConvFlags::SENSE_OPEN), "{which}");
                    assert!(n < 3 || (o.parts.volts - volts).abs() < 0.01 * drop, "{which} for {volts} V");
                }
            }
        }
    }

    #[test]
    fn a_zero_that_moves_starts_the_converters_again() {
        let mut bench = Bench::new(|_| 10_000.0, |_| 50_000.0);
        bench.tail = (-15.0, 1);
        let mut w = PowerWatch::new(false, scales());
        bench.run(&mut w, START_DROP as usize + ZERO_TAKE);
        assert_eq!(bench.starts, 2, "the tail took a second start");
        bench.run(&mut w, START_DROP as usize + ZERO_TAKE);
        assert!(matches!(w.phase(), Phase::Settling { .. }), "{:?}", w.phase());
        assert!((w.agnd().1 - 1700.0).abs() < 1.0, "the second start's zero: {:?}", w.agnd());
        // a tail on every start: the last one is taken as it is
        let mut bench = Bench::new(|_| 10_000.0, |_| 50_000.0);
        bench.tail = (-15.0, 99);
        let mut w = PowerWatch::new(false, scales());
        bench.run(&mut w, (START_DROP as usize + ZERO_TAKE) * STARTS as usize);
        assert_eq!(bench.starts, STARTS as u32);
        assert!(matches!(w.phase(), Phase::Settling { .. }));
    }

    #[test]
    fn a_gap_starts_the_rebuild_again() {
        let mut bench = Bench::new(|_| 10_000.0, |_| 50_000.0);
        let mut w = PowerWatch::new(false, scales());
        assert!(!bench.run(&mut w, 50).is_empty());
        // an update lost: the next index jumps
        bench.chip.half(&|_| 10_000.0, &|_| 50_000.0);
        let outs = bench.run(&mut w, 4);
        assert_eq!(outs.len(), 1, "three updates of history, then a pair: {outs:?}");
    }

    /// AC power: real power and the volts' RMS on X times Y, the amps' RMS from windows of X squared, a load in phase
    /// and one 60 degrees off.
    #[test]
    fn ac_power_measures_both_rms_and_the_real_power() {
        for (phase, pf) in [(0.0, 1.0), (std::f64::consts::FRAC_PI_3, 0.5)] {
            let s = scales();
            let (x0, y0) = (300.0 + 147.0, 1700.0 + 486.0);
            let w2 = 2.0 * std::f64::consts::PI * 50.0;
            let mut bench =
                Bench::new(move |t| x0 + 9000.0 * (w2 * t - phase).sin(), move |t| y0 + 70000.0 * (w2 * t).sin());
            let mut w = PowerWatch::new(true, s);
            let outs = bench.run(&mut w, 600);
            let tail: Vec<&Out> = outs.iter().skip(20).collect();
            assert!(
                tail.iter().all(|o| o.parts.amps_rms.is_finite()),
                "the amps' RMS once a window of X squared went by"
            );
            let mean = |f: &dyn Fn(&Out) -> f64| tail.iter().map(|o| f(o)).sum::<f64>() / tail.len() as f64;
            let watts = 9000.0 * 70000.0 / 2.0 * pf * s.amps_per_count * s.volts_per_count;
            let (vrms, irms) = (70000.0 / 2f64.sqrt() * s.volts_per_count, 9000.0 / 2f64.sqrt() * s.amps_per_count);
            assert!((mean(&|o| o.watts) / watts - 1.0).abs() < 2e-3, "pf {pf}: {} W, {} W", mean(&|o| o.watts), watts);
            assert!((mean(&|o| o.parts.volts_rms) / vrms - 1.0).abs() < 2e-3);
            assert!((mean(&|o| o.parts.amps_rms) / irms - 1.0).abs() < 2e-3, "{} A", mean(&|o| o.parts.amps_rms));
            assert!(tail.iter().all(|o| !o.flags.contains(ConvFlags::UNSTEADY)));
            // a conversion on X times Y only: AC_XY_RUN of each cycle
            let cycle = AC_XY_RUN as usize + 2 * CHAIN_DROP as usize + AC_XX_TAKE;
            assert!(outs.len() > (600 - 50) * AC_XY_RUN as usize / cycle - 4, "{} conversions", outs.len());
        }
    }

    /// The updates from a start to its first conversion.
    const FIRST: usize = START_DROP as usize + ZERO_TAKE + SWITCH_DROP as usize + 4;

    #[test]
    fn the_volts_past_the_path_and_the_rail_are_flagged() {
        let s = scales();
        // past AD3's rail: one start made again first (a_start_whose_volts_read_at_the_rail_is_made_again)
        let mut bench = Bench::new(|_| 10_000.0, move |_| 1700.0 + 486.0 + 21.0 * 12446.0);
        let mut w = PowerWatch::new(false, s);
        let o = *bench.run(&mut w, 2 * FIRST + 3).last().unwrap();
        assert!(o.flags.contains(ConvFlags::OVERLOAD), "21 V: {o:?}");
        let mut bench = Bench::new(|_| 10_000.0, |_| 262_143.0);
        let mut w = PowerWatch::new(false, s);
        let o = *bench.run(&mut w, 2 * FIRST + 3).last().unwrap();
        assert_eq!(o.flags, ConvFlags::OVERLOAD, "the volts' rail: no reason for another range of the amps");
        assert_eq!(bench.restarts, 1);
        // the amps driven past their range: the mean stops short of the data word's rail, as the meter's do
        let mut w = PowerWatch::new(false, s);
        let o = *Bench::new(|_| 261_500.0, |_| 50_000.0).run(&mut w, 2 * FIRST + 3).last().unwrap();
        assert!(o.flags.contains(ConvFlags::SATURATED), "a mean at 261 500: {o:?}");
        let mut w = PowerWatch::new(false, PowerScales { calibrated: false, ..s });
        let o = *Bench::new(|_| 10_000.0, |_| 50_000.0).run(&mut w, 40).last().unwrap();
        assert_eq!(o.flags, ConvFlags::UNCAL);
    }

    /// A current whose peaks clip while its mean fits - pulses - is PEAKS_OVER for as long as the clipped samples are
    /// in the windows, and no longer; the conversions carry how far the current went.
    #[test]
    fn a_current_whose_peaks_clip_is_flagged() {
        let s = PowerScales { amps_noise: 500.0 * scales().amps_per_count, ..scales() };
        let volts = 1700.0 + 486.0 + 56007.0;
        for ac in [false, true] {
            let held = usize::from(if ac { CLIPPED_AC } else { CLIPPED_DC });
            // 100 Hz, a tenth of the time on: until `end` past the converter, then 200 000 counts high
            let end = 120.0 * HALF_S;
            let pulses = move |t: f64| match ((t * 100.0).fract() < 0.1, t < end) {
                (true, true) => 400_000.0,
                (true, false) => 200_000.0 + 447.0,
                _ => 5_000.0,
            };
            let mut bench = Bench::new(pulses, move |_| volts);
            let mut w = PowerWatch::new(ac, s);
            let outs = bench.run(&mut w, 120);
            assert!(outs.len() > 40 && outs.iter().all(|o| o.flags == ConvFlags::PEAKS_OVER), "{ac}: {:?}", outs[0]);
            assert!(outs.iter().all(|o| o.peak > 250_000.0 * s.amps_per_count), "{ac}: at least the rail");
            let still = bench.run(&mut w, held + 1);
            assert!(still.iter().any(|o| o.flags == ConvFlags::PEAKS_OVER), "{ac}: the windows still hold them");
            let outs = bench.run(&mut w, 60);
            assert!(outs.iter().all(|o| o.flags == ConvFlags::NONE), "{ac}: {:?}", outs[0]);
            // (over the zeros, 447 counts, less the noise's 500; the mean moves with the pulses' beat)
            let peak = outs.last().unwrap().peak / s.amps_per_count;
            assert!((peak / 199_500.0 - 1.0).abs() < 0.03, "{ac}: {peak} counts from zero");
        }
    }

    /// A lowest sample that never was - one result in a row - is no swing; one that comes again is, and a highest is at
    /// once.
    #[test]
    fn a_lone_lowest_sample_is_no_swing() {
        let mut s = Swing::default();
        let of = |s: &mut Swing, lo, hi| s.take(2_400.0, (lo, hi));
        assert_eq!(of(&mut s, 2_150, 2_650), 250.0);
        assert_eq!(of(&mut s, 368, 2_640), 250.0, "the peak hold's false one");
        assert_eq!(of(&mut s, 2_160, 2_650), 250.0);
        assert_eq!(of(&mut s, 2_160, 20_000), 17_600.0);
        of(&mut s, -15_000, 2_650);
        assert_eq!(of(&mut s, -15_100, 2_650), 17_400.0, "a current that swings down");
    }

    /// The volts' peaks past their converter are an overload, AC power's as the peak hold sees them, DC power's by
    /// their mean and their RMS: an AC on the volts.
    #[test]
    fn volts_whose_peaks_clip_are_an_overload() {
        let w50 = 2.0 * std::f64::consts::PI * 50.0;
        for ac in [false, true] {
            for (level, over) in [(150_000.0, false), (180_000.0, true)] {
                let mut bench = Bench::new(|_| 10_000.0, move |t| 100_000.0 + level * (w50 * t).sin());
                let mut w = PowerWatch::new(ac, scales());
                let outs = bench.run(&mut w, 140);
                let flagged = outs.iter().filter(|o| o.flags.contains(ConvFlags::OVERLOAD)).count();
                assert!(outs.iter().all(|o| !o.flags.intersects(ConvFlags::PEAKS_OVER | ConvFlags::SATURATED)));
                assert_eq!((outs.is_empty(), flagged), (false, if over { outs.len() } else { 0 }), "{ac}, {level}");
            }
        }
    }

    /// A start whose first conversion reads the volts at AD3's rail - the path came up wrong
    /// (docs/components/DCPower.md, A start that reads wrong) - is made again, its conversion dropped; the next start
    /// reads right.
    #[test]
    fn a_start_whose_volts_read_at_the_rail_is_made_again() {
        let s = scales();
        let mut bench = Bench::new(|_| 10_000.0, |_| 1700.0 + 486.0 + 56007.0);
        bench.wrong(1, |_| 261_500.0);
        let mut w = PowerWatch::new(false, s);
        assert!(bench.run(&mut w, FIRST).is_empty(), "the wrong start's first conversion dropped");
        assert_eq!((bench.starts, bench.restarts), (2, 1));
        let found = w.take_suspect().expect("the finding, for the log");
        assert!(found.again && found.y == 261_500, "{found:?}");
        let outs = bench.run(&mut w, FIRST + 4);
        assert_eq!(outs.len(), 5, "then a conversion an update");
        let volts = 56007.0 * s.volts_per_count;
        assert!(outs.iter().all(|o| (o.parts.volts / volts - 1.0).abs() < 1e-6), "{:?}", outs[0]);
        assert_eq!(bench.restarts, 1);
        assert!(w.take_suspect().is_none());
    }

    /// The volts at the rail again after the new start are the input's: taken, as an overload.
    #[test]
    fn a_rail_that_stays_is_the_inputs() {
        let mut bench = Bench::new(|_| 10_000.0, |_| 261_500.0);
        let mut w = PowerWatch::new(false, scales());
        bench.run(&mut w, FIRST);
        assert!(w.take_suspect().is_some_and(|f| f.again));
        let outs = bench.run(&mut w, FIRST + 4);
        assert_eq!((outs.len(), bench.restarts), (5, 1), "one start made again, then the conversions");
        assert!(outs.iter().all(|o| o.flags.contains(ConvFlags::OVERLOAD)));
        assert!(w.take_suspect().is_some_and(|f| !f.again), "the second finding, logged as the input's");
    }

    /// DC power's volts that move or ring at the first conversion - their noise far over the zero's - take a start
    /// made again; AC power's volts move by nature and do not.
    #[test]
    fn dc_volts_that_ring_after_the_switch_start_again() {
        let mut bench = Bench::new(|_| 10_000.0, |_| 58_193.0);
        bench.wrong(1, sine(300.0, 85_000.0, 20_000.0));
        let mut w = PowerWatch::new(false, scales());
        bench.run(&mut w, FIRST);
        assert_eq!(bench.restarts, 1);
        let found = w.take_suspect().unwrap();
        assert!(found.again && found.noise > 100_000, "{found:?}");
        assert_eq!(bench.run(&mut w, FIRST + 4).len(), 5);
        assert_eq!(bench.restarts, 1);
        let mut bench = Bench::new(|_| 10_000.0, sine(50.0, 2186.0, 70_000.0));
        let mut w = PowerWatch::new(true, scales());
        assert!(!bench.run(&mut w, 200).is_empty());
        assert_eq!(bench.restarts, 0, "AC power's volts are its signal");
    }

    #[test]
    #[ignore]
    fn print_the_band_by_frequency() {
        for f in
            [0.2, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 5.5, 6.0, 7.0, 8.0, 9.0, 9.4, 10.0, 11.0, 12.0, 13.0, 15.0, 50.0, 60.0]
        {
            let r = run(3000, &sine(f, 0.0, 3000.0), &sine(f, 0.0, 34000.0));
            println!(
                "{f:5.1} Hz: band {:7.1} {:7.1} share {:.4}  rebuilt {:.4} naive {:.4}",
                r.band.0,
                r.band.1,
                r.band_share,
                r.rebuilt / r.truth,
                r.naive / r.truth
            );
        }
    }
}
