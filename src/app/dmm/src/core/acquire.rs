// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The acquisition: the one owner of the front end. It configures it, waits out the settling, autoranges across
//! conversions and combines each rate block of conversions into a reading - a gap-free stream in which every reading
//! is one block of consecutive, settled conversions of one configuration, and no conversion is used twice.
//!
//! - **Settling.** After a configure, a conversion counts once its aperture began `settle_ns` later; the `discard`
//!   after the first that does are dropped too (the converter's filter still holds older input).
//! - **Autorange** is a search across conversions: the first settled conversion on a range decides whether it is the
//!   range ([`ranges::autorange`]). A conversion on a range being left is never part of a reading. While measuring, a
//!   conversion that overloads a range below the top starts the search again at once; a reading that fits a smaller
//!   range moves down after it.
//! - **Losses** are counted: a jump in the front end's index drops the block it falls in, and the next reading is
//!   marked LOST. A configure, a hold or a trigger wait marks the next reading GAP. The first reading on a range that
//!   was set by hand is marked RANGE_SET ([`Acquisition::set_range`]).
//! - **The die probe.** Every so often (the caller says how often) the front end reads its converter chip's own
//!   temperature between two readings: where that pauses the measurement it is a new epoch on the same configuration,
//!   settled as after a configure and back to measuring without a search, the filter kept and the next reading
//!   marked GAP; the temperature is kept as [`Die`].
//! - **The reading.** The block's conversions combine as the front end's timing says (mean, RMS or harmonic mean,
//!   weighted by aperture); the Sensor function's temperature follows from the combined value; overload is the range
//!   table's verdict or the front end's; then the user filter, the stored quantity (dB, dBm) and the limit verdict.

use opendm858_hal::dm858::frontend::{
    Combine, Config, ConvFlags, Conversion, Converter, FrontEndError, Poll, PowerParts, Timing,
};
use opendm858_hal::dm858::range;
use opendm858_hal::dm858::sensor::SensorType;

use super::beeper;
use super::config::{CalId, ConfigKey, ConfigTable, FilterSpec, MeasConfig};
use super::curve::UserCurve;
use super::filter::{self, Filter};
use super::limits::{Limits, Verdict};
use super::math::Quantity;
use super::ranges;
use super::reading::{Reading, Status};
use super::sensor::{self, SensorParams};
use super::timing;
use super::trigger::{Trigger, TriggerModel};
use crate::settings::{Function, InputZ, Range, Rate, TempUnit};

/// What the acquisition measures, as the user set it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub function: Function,
    pub sensor: SensorType,
    pub range: Range,
    pub rate: Rate,
    /// Frequency's and period's own rate, the counter's gate: Slow, as the meter fixes it, but for a program's
    /// aperture.
    pub gate: Rate,
    pub chop: bool,
    /// The DC volt input impedance of the 100 mV and 1 V ranges.
    pub input_z: InputZ,
    /// DC power: the volts at the load, less the drop to COM that AD1 reads on Sense HI.
    pub power_sense: bool,
    pub filter: FilterSpec,
    pub quantity: Quantity,
    pub limits: Limits,
    /// REL's reference, for the limit verdict on the value as shown (`None`: REL off).
    pub rel: Option<f64>,
    pub sensor_params: SensorParams,
    /// The unit the Sensor function reads temperatures in.
    pub temp_unit: TempUnit,
    /// The continuity threshold, ohms: a conversion at or under it beeps.
    pub continuity: f64,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            function: Function::Dcv,
            sensor: SensorType::TcK,
            range: Range::Auto,
            rate: Rate::Medium,
            gate: Rate::Slow,
            chop: true,
            input_z: InputZ::Divider,
            power_sense: false,
            filter: FilterSpec::default(),
            quantity: Quantity::Measured,
            limits: Limits::default(),
            rel: None,
            sensor_params: SensorParams::default(),
            temp_unit: TempUnit::C,
            continuity: beeper::CONT_OHM,
        }
    }
}

impl Setup {
    /// The function the front end measures in: a sensor's own.
    pub fn measured_as(&self) -> Function {
        sensor::measured_as(self.function, self.sensor, &self.sensor_params)
    }

    /// The rate in force: the setup's, or the counter's gate where the counter measures.
    pub fn rate_in_force(&self) -> Rate {
        match self.measured_as() {
            Function::Freq | Function::Period => self.gate,
            _ => self.rate,
        }
    }
}

/// What happened to the conversions the front end converted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// delivered by the front end in the running epoch
    pub conversions: u64,
    /// dropped on purpose: settling, an autorange search, a block cut short, no trigger, an older epoch
    pub discarded: u64,
    /// missed: the front end's index jumped over them
    pub lost: u64,
    pub readings: u64,
    /// die probes that paused the measurement
    pub probes: u64,
}

/// The converter chip's temperature as a die probe found it: when (the caller's clock), degrees C, and a count of
/// them so a reader takes each once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Die {
    pub t_ns: u64,
    pub celsius: f64,
    pub seq: u32,
}

/// How long a die probe's temperature may take to come before the acquisition stops waiting for it.
const DIE_WAIT_NS: u64 = 2_000_000_000;
/// Where capacitance's autorange starts when the function comes to it (the first time; after that its last range):
/// 10 uF, the middle. A capacitor too big for a range shows there as an overload and steps up; a smaller one jumps
/// down from the first reading. The top, 10 mF, waits 3 s for its first reading, and its estimate of a small capacitor
/// lands a range off: 9 s to a first reading of 23 uF measured, against the middle's few.
pub const CAP_AUTO_START: u8 = 4;

/// Where the acquisition is with the running configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Waiting for a conversion that began after the settle time; then the conversions before index `from` drop.
    Settle { from: Option<u64> },
    /// Autorange: the next conversion decides the range.
    Search,
    /// Combining blocks into readings.
    Measure,
}

/// What a step did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Reading(Reading),
    /// A conversion went into the settling, a search or a block: step again.
    Busy,
    /// Nothing new before `due_ns`.
    Wait {
        due_ns: u64,
    },
}

/// Power's search for its range ([`Acquisition::look`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Look {
    /// the ranges it has looked at
    ranges: u8,
    /// the mean DC current found on the range it is at, where AC current looks now
    mean: Option<f64>,
    /// AC current found the current swinging
    swings: bool,
    /// how far from zero the current went while AC current settled, and that a sample of it clipped
    peak: f64,
    over: bool,
}

/// AC current's results from this one on after a configure have the input's peaks, though not yet its RMS: the first
/// hold the rise of their mean.
const PEAKS_FROM: u64 = 3;

/// The ranges power's search looks at before power starts on the one it is at: as many as there are - a load switching
/// on and off could send it up and down for ever.
const MAX_LOOKS: u8 = 7;

/// AC volts' input unsteady (ConvFlags::UNSTEADY) for this long is no drain after a step, which the data sheet gives
/// 3 s: it is a reading, an overload with its reason.
const UNSTEADY_WAIT_NS: u64 = 3_000_000_000;

/// A current too large for the range that runs leaves its shunt after this much time of it
/// ([`Acquisition::watch_current`]): longer than a load's start, short for the small shunts, which Rigol gives 15
/// minutes over 1 A.
const OVER_CURRENT_NS: u64 = 2_000_000_000;
/// A range set by hand has its current back under this share of its overload point: the range over it, which says so,
/// may read a little beside it.
const TAKES_BACK: f64 = 0.95;

/// The acquisition over a front end.
pub struct Acquisition<C> {
    fe: C,
    setup: Setup,
    configs: ConfigTable,
    range: u8,
    epoch: u32,
    timing: Timing,
    cal: u32,
    key: ConfigKey,
    t_cfg: u64,
    phase: Phase,
    block_len: u16,
    block: Vec<Conversion>,
    last_block: Vec<Conversion>,
    next_index: u64,
    seq: u64,
    /// GAP or LOST for the next reading
    mark: Status,
    /// the range that ran when one was set by hand: the next reading says so (RANGE_SET) if it is on another
    by_hand: Option<u8>,
    /// capacitance's last range: autorange starts there when the function comes back to it (`start_range`)
    cap_last: Option<u8>,
    /// when the input's path moved (another function or range) with no reading taken on it since: the reading the
    /// screen holds is of another path from then (`path_moved`)
    moved_at: Option<u64>,
    /// AC volts: since when its results in a row are unsteady (`UNSTEADY_WAIT_NS`)
    unsteady_since: Option<u64>,
    filter: Filter,
    trigger: Trigger,
    counters: Counters,
    last: Option<Reading>,
    /// the conversion the last step took into a block
    taken: Option<Conversion>,
    /// autorange: the lowest range it may take while the input's peaks pass the one under it (set when they sent it
    /// up); the readings in a row since whose peaks look like fitting that one; how many times in a row
    /// going back under the floor met the peaks again at once (each doubles the readings it takes), and the readings
    /// since it last went back
    peaks_floor: Option<u8>,
    fits: u8,
    retries: u8,
    since_release: u32,
    /// die probes: how often (none: never), when the next is due, when the one waited for was asked, the newest
    /// temperature; the settling after a probe goes back to measuring, not to a search
    die_every: Option<u64>,
    die_due: u64,
    die_asked: Option<u64>,
    die: Option<Die>,
    /// one probe asked for at the next boundary, whatever the period
    die_once: bool,
    resume: bool,
    /// the function and range the input's path was last configured for
    path: Option<(Function, u8)>,
    /// power's autorange is looking for its range: the front end runs DC or AC current in power's place
    look: Option<Look>,
    /// the Sensor function's own value of the last reading: a resistive sensor's ohms, a diode's or a thermocouple's
    /// volts, a user's sensor's input
    sensor_raw: Option<f64>,
    /// a user's sensor's curve, which the Sensor function reads through while its type is the user's
    user: Option<std::sync::Arc<UserCurve>>,
    /// the count the last reading's block decoded from: its conversions' counts combined as their values are, before
    /// the filter and the quantity; none where no calibration points decode the function
    last_count: Option<f64>,
    /// the last reading's value before the quantity
    measured: f64,
    /// readings begun before this are SETTLING: the tail of the last move of the input's path
    tail_until: u64,
    /// the current functions and power: how long the current has been too large for the range that ran, less the time
    /// it was not, ns
    over_for: u64,
    /// the last conversion watched for that since the last configure: when it ended, and whether it was too large
    watched: Option<(u64, bool)>,
    /// the front end is on a range over the one set by hand, which has too much current: autorange runs, down to that
    /// one, which ends it (`configure`)
    off_range: bool,
    /// the current by the newest settled conversion, amps
    amps: Option<f64>,
}

/// The 100 mV range: the front end's comparator marks the conversions whose input reached this many times the
/// range's full scale (+-162 mV, where its x10 amplifier comes near clipping) - PEAKS_OVER. On the range over it
/// nothing watches that point, so autorange goes back under the floor when the peaks look like fitting with room to
/// spare: from the conversions, their middle and this many times half their swing - a conversion's filter averages
/// much of a mains swing away (half the conversions' swing measured 0.51 of a 50 Hz sine's peak, 0.39 of a 60 Hz
/// one's, about 0.36 at an unlucky phase) - under `ranges::PEAK_ROOM` of that point for FLOOR_READINGS readings in a
/// row.
const WATCH_SHARE: f64 = 1.62;
const PEAK_MARGIN: f64 = 2.8;
const FLOOR_READINGS: u32 = 5;
/// A swing the conversions do not show at all (one their filter averages away) looks like fitting at once: each
/// time going back meets the peaks again within this many readings, the readings it takes double, up to MAX_RETRIES
/// times.
const RETRY_WITHIN: u32 = 10;
const MAX_RETRIES: u8 = 4;

/// What autorange and the range's overload judge of a conversion: its value; a power conversion's amps - the mean's
/// size, and the RMS where the conversion has it (AC power): it is never under the mean, but taken anew only every
/// 1.3 s, where the mean follows the current at once.
pub(super) fn judged_of(value: f64, power: Option<PowerParts>) -> f64 {
    // (an RMS that was not measured is NaN, which max leaves out)
    power.map_or(value, |p| p.amps.abs().max(p.amps_rms))
}

/// The peaks of an input whose conversions ran from `lo` to `hi` (see PEAK_MARGIN).
fn peaks(lo: f64, hi: f64) -> f64 {
    ((hi + lo) / 2.0).abs() + PEAK_MARGIN * (hi - lo) / 2.0
}

/// How far from zero a current went during a block, where its conversions say.
fn peak_of(block: &[Conversion]) -> Option<f64> {
    block.iter().filter_map(|c| c.peak).reduce(f64::max)
}

/// The filter the readings of `setup` on range `range` go through: the user's, or Auto's choice for them - a sensor
/// measured in another function, that function's.
fn filter_for(setup: &Setup, range: u8) -> Filter {
    let f = setup.measured_as();
    Filter::new(setup.filter.effective(f, setup.rate_in_force(), ranges::full_scale(f, range)))
}

impl<C: Converter> Acquisition<C> {
    /// An acquisition of `setup` on `fe`, configured at `now`; idle until a trigger model runs ([`Self::run`]).
    pub fn new(fe: C, setup: Setup, now: u64) -> Result<Self, FrontEndError> {
        let mut a = Self {
            fe,
            setup,
            configs: ConfigTable::default(),
            range: 0,
            epoch: 0,
            timing: Timing { period_ns: 1, settle_ns: 0, discard: 0, combine: Combine::Mean, tail_ns: 0 },
            cal: 0,
            key: ConfigKey(0),
            t_cfg: now,
            phase: Phase::Measure,
            block_len: 1,
            block: Vec::new(),
            last_block: Vec::new(),
            next_index: 0,
            seq: 0,
            mark: Status::NONE,
            by_hand: None,
            cap_last: None,
            moved_at: None,
            unsteady_since: None,
            filter: filter_for(&setup, 0),
            trigger: Trigger::new(TriggerModel::RUN),
            counters: Counters::default(),
            last: None,
            taken: None,
            peaks_floor: None,
            fits: 0,
            retries: 0,
            since_release: u32::MAX,
            die_every: None,
            die_due: 0,
            die_asked: None,
            die: None,
            die_once: false,
            resume: false,
            path: None,
            look: None,
            sensor_raw: None,
            user: None,
            last_count: None,
            measured: f64::NAN,
            tail_until: 0,
            over_for: 0,
            watched: None,
            off_range: false,
            amps: None,
        };
        let r = a.start_range(None);
        a.configure(r, now)?;
        Ok(a)
    }

    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    /// The range running; the one set by hand while its current is too large for it, though the front end is off it.
    pub fn range(&self) -> u8 {
        self.set_by_hand().unwrap_or(self.range)
    }

    /// The current that flows by the newest settled conversion of a current function or of power (AC: its RMS), amps -
    /// taken into a reading or not, so in HOLD and between a program's triggers too.
    pub fn amps(&self) -> Option<f64> {
        self.amps
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// When the input's path moved - another function, or a range set by hand or by autorange's steps - if no reading
    /// was taken on it since: from then the last reading is of a path the input no longer runs on. So is one from
    /// before AC volts' input became unsteady. The first move since the last reading counts; a die probe, a rate or a
    /// filter leave the path as it was.
    pub fn path_moved(&self) -> Option<u64> {
        self.moved_at
    }

    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    /// The conversions a reading combines.
    pub fn block_len(&self) -> u16 {
        self.block_len
    }

    pub fn counters(&self) -> Counters {
        self.counters
    }

    /// The Sensor function's own value of the last reading - a thermistor's or an RTD's ohms, a diode's forward
    /// voltage, a thermocouple's EMF - while it was a value.
    pub fn sensor_raw(&self) -> Option<f64> {
        self.sensor_raw
    }

    /// The count the last reading's block decoded from, before the filter and the quantity: what a calibration step
    /// averages (a reading's value has been through both).
    pub fn last_count(&self) -> Option<f64> {
        self.last_count
    }

    /// The last reading's value before the quantity: the volts its decibels are of, else the value itself.
    pub fn measured(&self) -> f64 {
        self.measured
    }

    /// The configurations the readings were taken in.
    pub fn configs(&self) -> &ConfigTable {
        &self.configs
    }

    pub fn last(&self) -> Option<&Reading> {
        self.last.as_ref()
    }

    /// The conversion the last step took into a block: settled, of the running configuration, wanted by the trigger.
    pub fn taken(&self) -> Option<&Conversion> {
        self.taken.as_ref()
    }

    /// Whether the readings have no value for `c`, the conversion taken last, though it came with one (`finish`): too
    /// much for the converter, an input that keeps moving, Sense HI open, or the front end off the range set by hand. A
    /// capacitor too small for its range is not among them: it comes as 0.
    pub fn no_value(&self, c: &Conversion) -> bool {
        let too_much = ConvFlags::SATURATED | ConvFlags::OVERLOAD | ConvFlags::RANGE_UP;
        self.off_range || c.flags.intersects(too_much | ConvFlags::UNSTEADY | ConvFlags::SENSE_OPEN)
    }

    /// The conversions of the last block that made a reading.
    pub fn last_block(&self) -> &[Conversion] {
        &self.last_block
    }

    /// The converter chip's newest temperature, if a die probe found one.
    pub fn die(&self) -> Option<Die> {
        self.die
    }

    /// Die probes every `every` nanoseconds from `now` (none: no more); a shorter time brings the next one closer.
    pub fn set_die_every(&mut self, every: Option<u64>, now: u64) {
        self.die_every = every;
        if let Some(e) = every {
            self.die_due = self.die_due.min(now.saturating_add(e));
        }
    }

    /// One die probe at the next boundary between two readings, whether or not they come every so often.
    pub fn probe_die_once(&mut self) {
        self.die_once = true;
    }

    /// A die probe now, between two readings: the next is due a period on. A front end without a die sensor stops the
    /// asking.
    fn probe(&mut self, now: u64) -> Result<(), FrontEndError> {
        self.die_once = false;
        self.die_due = now.saturating_add(self.die_every.unwrap_or(u64::MAX));
        match self.fe.probe_die(now) {
            Ok(Some(c)) => {
                // the measurement paused: a new epoch of the same configuration, settled as after a configure
                self.epoch = c.epoch;
                self.timing = c.timing;
                self.cal = c.cal;
                self.t_cfg = now;
                self.next_index = 0;
                self.phase = Phase::Settle { from: None };
                self.resume = true;
                self.mark.insert(Status::GAP);
                self.counters.probes += 1;
                self.die_asked = Some(now);
            }
            Ok(None) => self.die_asked = Some(now),
            Err(FrontEndError::Unsupported) => self.die_every = None,
            Err(e) => return Err(e),
        }
        Ok(())
    }

    pub fn front_end(&self) -> &C {
        &self.fe
    }

    pub fn front_end_mut(&mut self) -> &mut C {
        &mut self.fe
    }

    pub fn trigger(&self) -> &Trigger {
        &self.trigger
    }

    /// A new trigger model, idle until armed ([`Self::init`]).
    pub fn set_trigger_model(&mut self, model: TriggerModel) {
        self.trigger.set_model(model);
    }

    /// INIT: arms the trigger model at `now`.
    pub fn init(&mut self, now: u64) {
        self.trigger.init(now);
    }

    /// Runs a trigger model from `now`.
    pub fn start(&mut self, model: TriggerModel, now: u64) {
        self.trigger.set_model(model);
        self.trigger.init(now);
    }

    /// The front panel's Run: readings without end from `now`.
    pub fn run(&mut self, now: u64) {
        self.start(TriggerModel::RUN, now);
    }

    /// Hold: no readings until the next run.
    pub fn hold(&mut self) {
        self.trigger.abort();
    }

    /// Single: `samples` readings from `now`, then idle.
    pub fn single(&mut self, samples: u32, now: u64) {
        self.start(TriggerModel::single(samples), now);
    }

    /// A bus or external trigger at `now`; it counts when the model waits for one from there.
    pub fn signal(&mut self, source: super::trigger::Source, now: u64) -> bool {
        self.trigger.signal(source, now)
    }

    /// The function the front end measures in: the setup's, or the one its sensor is measured in.
    fn hw(&self) -> Function {
        self.setup.measured_as()
    }

    fn count(&self) -> u8 {
        ranges::count(self.hw())
    }

    /// The highest range autorange takes (ranges::auto_top).
    fn top(&self) -> u8 {
        ranges::auto_top(self.hw())
    }

    /// Autorange runs: a ranged function set to Auto, or off the range set by hand ([`Self::watch_current`]).
    fn auto(&self) -> bool {
        (self.setup.range == Range::Auto || self.off_range) && self.count() > 1
    }

    /// The range set by hand while the front end is off it.
    fn set_by_hand(&self) -> Option<u8> {
        match self.setup.range {
            Range::Index(i) if self.off_range => Some(i.min(self.top())),
            _ => None,
        }
    }

    /// The range set by hand, `set`, may have a current of `judged` back.
    fn takes_back(&self, set: u8, judged: f64) -> bool {
        judged.abs() <= TAKES_BACK * ranges::shown_to(self.hw(), set)
    }

    /// The range autorange moves to from a value on the running one: down no further than the floor peaks over a range
    /// set, and no further than the range whose converter takes a current's `peak`. Off a range set by hand, back to
    /// that one as soon as it shows the current, and never under it.
    fn next_range(&self, judged: f64, saturated: bool, peak: Option<f64>) -> u8 {
        let f = self.hw();
        let mut t = ranges::autorange(f, self.range, judged, saturated);
        if let Some(set) = self.set_by_hand() {
            t = if !saturated && self.takes_back(set, judged) { set } else { t.max(set) };
        }
        if t >= self.range {
            return t;
        }
        t.max(self.peaks_floor.unwrap_or(0)).max(ranges::takes(f, peak)).min(self.range)
    }

    /// The input's peaks are over the running range: autorange's floor is the one over it, for longer each time going
    /// back met them again at once.
    fn raise_floor(&mut self) {
        self.retries = if self.since_release < RETRY_WITHIN { (self.retries + 1).min(MAX_RETRIES) } else { 0 };
        self.peaks_floor = Some(self.range + 1);
        self.fits = 0;
    }

    /// The range a setup starts on: a fixed one as set (the top if beyond). With autorange the running range when the
    /// function the front end measures in stays (`previous`), and for a counter after AC volts or the other counter,
    /// whose ranges are the same input's; for capacitance its last range, or its middle ([`CAP_AUTO_START`]); else the
    /// top, whose first conversion is never saturated.
    fn start_range(&self, previous: Option<Function>) -> u8 {
        let n = self.count();
        if n == 0 {
            return 0;
        }
        let hw = self.hw();
        let same_input = match hw {
            Function::Freq | Function::Period => {
                matches!(previous, Some(Function::Acv | Function::Freq | Function::Period))
            }
            _ => previous == Some(hw),
        };
        match self.setup.range {
            Range::Index(_) if self.off_range => self.range,
            Range::Index(i) => i.min(n - 1),
            Range::Auto if same_input => self.range.min(ranges::auto_top(hw)),
            Range::Auto if hw == Function::Cap => self.cap_last.unwrap_or(CAP_AUTO_START).min(ranges::auto_top(hw)),
            Range::Auto => ranges::auto_top(hw),
        }
    }

    /// The front end on `range` from `now`. Power on autorange looks at a range it comes to first ([`Self::look`]).
    fn configure(&mut self, range: u8, now: u64) -> Result<(), FrontEndError> {
        if self.set_by_hand() == Some(range) {
            // the range set by hand has its current back, and runs as it was set
            self.off_range = false;
            self.peaks_floor = None;
        }
        let hw = self.hw();
        let comes = self.look.is_some() || self.path != Some((hw, range));
        let look =
            (hw.is_power() && self.auto() && comes).then(|| Look { mean: None, ..self.look.unwrap_or_default() });
        self.run_on(range, look, now)
    }

    /// The next step of power's search, from a settled conversion of the current function that looks. DC current looks
    /// first on every range and finds the mean. AC current looks after it where the RMS or the peaks decide: for AC
    /// power always; for DC power before it leaves the big shunt for a small one, and on a small one once the current
    /// was seen to swing. Both run on power's shunts and answer 0.13 s and 0.64 s after a configure, where power's
    /// start takes 2 s and more on every range: so power starts once, on the range found.
    fn look(&mut self, look: Look, c: &Conversion, now: u64) -> Result<(), FrontEndError> {
        if !self.auto() {
            // a range set by hand meanwhile ends the search on it
            return self.run_on(self.range, None, now);
        }
        let ac = self.hw() == Function::AcPower;
        let saturated = c.flags.contains(ConvFlags::SATURATED);
        if let (Some(floor), None) = (self.peaks_floor, look.mean) {
            // peaks sent the range up, and the mean alone would have: the current stepped, it does not swing
            if saturated || c.value.abs() > range::peak_to(self.hw().wire(), floor as i8 - 1) {
                self.peaks_floor = None;
            }
        }
        let mut swings = look.swings || self.peaks_floor.is_some();
        let t = match look.mean {
            None => {
                let t = self.next_range(c.value, saturated, None);
                let peaks_matter = t < ranges::BIG_SHUNT && (swings || self.range >= ranges::BIG_SHUNT);
                if t <= self.range && (ac || peaks_matter) {
                    let look = Look { mean: Some(c.value), peak: 0.0, over: false, ..look };
                    return self.run_on(self.range, Some(look), now);
                }
                t
            }
            Some(_) if (look.over || c.flags.contains(ConvFlags::PEAKS_OVER)) && self.range < self.top() => {
                self.raise_floor();
                self.range + 1
            }
            Some(mean) => {
                // (without a current AC current reads the end of its calibration's line, which can lie under 0)
                let rms = c.value.max(0.0);
                let amps = if ac { mean.hypot(rms) } else { mean };
                swings = rms > (mean.abs() / 4.0).max(1e-3 * ranges::full_scale(Function::Aci, self.range));
                // a conversion's peak leaves out what the converter's offset and noise could be: the mean's part back
                // from DC current, a small swing by its RMS, as a sine's with some room
                let (offset, _) = range::peak_doubt(self.range as i8);
                let seen = look.peak.max(c.peak.unwrap_or(0.0)) + mean.abs().min(offset);
                let t = self.next_range(amps, saturated, Some(seen.max(mean.abs() + 1.5 * rms)));
                if t > ranges::autorange(self.hw(), self.range, amps, saturated) {
                    // the peaks need more than the amps do: DC current is not to go under it by the mean
                    self.peaks_floor = Some(t);
                    self.fits = 0;
                }
                t
            }
        };
        if self.set_by_hand() == Some(t) {
            return self.configure(t, now);
        }
        let ranges = look.ranges + 1;
        let next = (t != self.range && ranges < MAX_LOOKS).then_some(Look { ranges, swings, ..Look::default() });
        self.run_on(t, next, now)
    }

    /// A conversion dropped while the front end settles: AC current's, of power's search, has the input's peaks.
    fn glance(&mut self, c: &Conversion) {
        if let Some(l) = self.look.as_mut().filter(|l| l.mean.is_some() && c.index >= PEAKS_FROM) {
            l.peak = l.peak.max(c.peak.unwrap_or(0.0));
            l.over |= c.flags.contains(ConvFlags::PEAKS_OVER);
        }
    }

    /// A settled conversion of a current function or of power, whether or not a reading is taken of it: notes the
    /// current, and says when it has been too large for the range that runs for [`OVER_CURRENT_NS`] (the time it was
    /// not counts back). The front end then goes to the top range, whose shunt takes all the jack does, and autorange
    /// finds the range from there: a range set by hand would leave its shunt in the current's way for as long as it
    /// flows, and so would autorange while it waits, in HOLD or for a program's trigger. A conversion stands for the
    /// time since the one before: AC power has none for 0.5 s of every 1.3 s.
    fn watch_current(&mut self, c: &Conversion) -> bool {
        let judged = judged_of(c.value, c.power);
        // (AC current in power's search leaves the DC out)
        if self.look.is_none_or(|l| l.mean.is_none()) {
            self.amps = Some(judged);
        }
        let over = c.flags.intersects(ConvFlags::SATURATED | ConvFlags::PEAKS_OVER)
            || ranges::overloads_shown(self.hw(), self.range, judged);
        let ns = match self.watched.replace((c.t_end_ns, over)) {
            Some((t, before)) if before == over => c.t_end_ns.saturating_sub(t),
            // (a change within a pause: nothing says when)
            _ => self.timing.period_ns,
        };
        self.over_for = if over { (self.over_for + ns).min(OVER_CURRENT_NS) } else { self.over_for.saturating_sub(ns) };
        over && self.over_for == OVER_CURRENT_NS && self.range < self.top()
    }

    /// Off the range set by hand: that range, if the full block says it can have its current back - the value fits it
    /// and so do the peaks.
    fn back_on(&self) -> Option<u8> {
        let set = self.set_by_hand()?;
        let sound = !self.block.iter().any(|c| c.flags.intersects(ConvFlags::SATURATED | ConvFlags::UNSTEADY));
        let power = PowerParts::combine(self.block.iter().filter_map(|c| c.power));
        let judged = judged_of(combine(self.timing.combine, &self.block), power);
        (sound && self.next_range(judged, false, peak_of(&self.block)) == set).then_some(set)
    }

    /// The front end on `range` from `now`; `look`: power's search goes on, a current function in its place.
    fn run_on(&mut self, range: u8, look: Option<Look>, now: u64) -> Result<(), FrontEndError> {
        let s = self.setup;
        self.resume = false;
        self.look = look;
        let hw = self.hw();
        let runs = match look {
            None => hw,
            Some(Look { mean: None, .. }) => Function::Dci,
            Some(_) => Function::Aci,
        };
        let cfg = Config {
            function: runs.wire(),
            range: range as i8,
            rate: s.rate_in_force().wire(),
            sensor: s.sensor,
            chop: s.chop,
            dcv_input: s.input_z.dcv_input(),
            power_sense: s.power_sense,
        };
        let c = self.fe.configure(cfg, now)?;
        // the input's path moved (another function or range): its readings are SETTLING for the tail's length (a rate
        // or a chopper on the same path leaves a tail running as it was)
        if self.path != Some((hw, range)) {
            self.path = Some((hw, range));
            self.sensor_raw = None;
            // (a look's tail is not power's)
            self.tail_until = now.saturating_add(if look.is_some() { 0 } else { c.timing.tail_ns });
            // (off the range set by hand its overload stands)
            if !self.off_range {
                self.moved_at.get_or_insert(now);
            }
        }
        self.range = range;
        if !hw.is_current() {
            self.amps = None;
        }
        if hw == Function::Cap {
            self.cap_last = Some(range);
        }
        self.epoch = c.epoch;
        self.timing = c.timing;
        self.cal = c.cal;
        self.t_cfg = now;
        self.watched = None;
        self.unsteady_since = None;
        self.next_index = 0;
        self.phase = Phase::Settle { from: None };
        self.block_len = timing::block(timing::window_ns(s.rate_in_force()), c.timing.period_ns);
        self.drop_block();
        // a new rate, function or range can mean another filter (Auto's)
        self.filter = filter_for(&s, range);
        self.mark.insert(Status::GAP);
        if look.is_none() {
            // (no reading is taken in a look)
            self.rekey();
        }
        Ok(())
    }

    /// The configuration a reading is taken in now.
    pub fn config(&self) -> Option<&MeasConfig> {
        self.configs.get(self.key)
    }

    fn rekey(&mut self) {
        let s = self.setup;
        self.key = self.configs.key(MeasConfig {
            function: s.function,
            sensor: (s.function == Function::Sensor).then_some(s.sensor),
            temp_unit: s.temp_unit,
            range: self.range(),
            auto: s.range == Range::Auto,
            period_ns: self.timing.period_ns,
            block: self.block_len,
            chop: s.chop,
            filter: self.filter.spec(),
            quantity: s.quantity,
            cal: CalId(self.cal),
            curve: self.reads_curve().map_or(0, |c| c.id()),
            user_unit: if s.function == Function::Sensor && s.sensor == SensorType::User {
                s.sensor_params.user_unit
            } else {
                Default::default()
            },
        });
    }

    /// The user's sensor's curve the readings go through now: while the Sensor function reads by a user's sensor.
    fn reads_curve(&self) -> Option<&UserCurve> {
        let s = &self.setup;
        (s.function == Function::Sensor && s.sensor == SensorType::User).then_some(self.user.as_deref()).flatten()
    }

    /// A user's sensor's curve (`None`: none). While the Sensor function reads by it, another one starts the readings
    /// again: the filter, and a gap before the next.
    pub fn set_user_curve(&mut self, c: Option<std::sync::Arc<UserCurve>>) {
        if self.user == c {
            return;
        }
        let reading = self.reads_curve().is_some();
        self.user = c;
        if reading || self.reads_curve().is_some() {
            self.filter = filter_for(&self.setup, self.range);
            self.mark.insert(Status::GAP);
            self.rekey();
        }
    }

    fn drop_block(&mut self) {
        self.counters.discarded += self.block.len() as u64;
        self.block.clear();
    }

    /// The range set by hand from `now`: a new setup like any other ([`Self::set`]), and the next reading is marked
    /// RANGE_SET if it is on another range than the one running now - set at once, or found by the search that
    /// autorange starts with. Set to the range that runs, nothing changes and nothing is marked.
    pub fn set_range(&mut self, range: Range, now: u64) -> Result<(), FrontEndError> {
        let before = self.range();
        self.set(Setup { range, ..self.setup }, now)?;
        self.by_hand = Some(before);
        Ok(())
    }

    /// Configures the front end again on the range it runs: its own setup changed. Where the ranges end before that one
    /// now, on the last; one set by hand that is gone leaves the choice to autorange.
    pub fn reconfigure(&mut self, now: u64) -> Result<(), FrontEndError> {
        if matches!(self.setup.range, Range::Index(i) if i >= self.count()) {
            return self.set(Setup { range: Range::Auto, ..self.setup }, now);
        }
        let range = self.start_range(Some(self.setup.measured_as()));
        self.configure(range, now)
    }

    /// A new setup from `now`. A new function, rate or chopper configures the front end, and so do a range other than
    /// the running one and what the function measures with: a sensor and its wires, DC volts' input, DC power's volts at
    /// the load. A new filter or quantity starts the filter over.
    pub fn set(&mut self, setup: Setup, now: u64) -> Result<(), FrontEndError> {
        let old = self.setup;
        self.setup = setup;
        if old.measured_as() != setup.measured_as() || old.range != setup.range {
            self.off_range = false;
            self.over_for = 0;
        }
        if old.function != setup.function || setup.range != Range::Auto {
            // another function's ranges are not these; a range by hand takes no floor
            self.peaks_floor = None;
        }
        if old.function != setup.function {
            // another function's ranges are not these
            self.by_hand = None;
        }
        let measured = setup.measured_as();
        let same = old.function == setup.function
            && old.measured_as() == measured
            && (setup.function != Function::Sensor || old.sensor == setup.sensor)
            && old.rate_in_force() == setup.rate_in_force()
            && old.chop == setup.chop
            && (measured != Function::Dcv || old.input_z == setup.input_z)
            && (measured != Function::DcPower || old.power_sense == setup.power_sense);
        let range = self.start_range(Some(old.measured_as()));
        if !same || range != self.range {
            return self.configure(range, now);
        }
        if old.filter != setup.filter || old.quantity != setup.quantity {
            self.filter = filter_for(&setup, self.range);
            self.mark.insert(Status::GAP);
        }
        if self.phase == Phase::Measure && self.auto() && old.range != Range::Auto {
            // autorange from here: the next conversion may decide
            self.phase = Phase::Search;
        } else if self.phase == Phase::Search && !self.auto() {
            // a fixed range ends a search
            self.phase = Phase::Measure;
        }
        self.rekey();
        Ok(())
    }

    /// Takes the front end's next conversion, if one is there at `now`.
    pub fn step(&mut self, now: u64) -> Result<Step, FrontEndError> {
        self.taken = None;
        if let Some(asked) = self.die_asked {
            if let Some(celsius) = self.fe.take_die() {
                self.die = Some(Die { t_ns: now, celsius, seq: self.die.map_or(1, |d| d.seq.wrapping_add(1)) });
                self.die_asked = None;
            } else if now.saturating_sub(asked) > DIE_WAIT_NS {
                self.die_asked = None;
            }
        }
        // a die probe when one is due, between two readings
        let due = self.die_once || (self.die_every.is_some() && now >= self.die_due);
        if due && self.die_asked.is_none() && self.block.is_empty() && self.phase == Phase::Measure {
            self.probe(now)?;
            if self.resume {
                return Ok(Step::Busy);
            }
        }
        let c = match self.fe.poll(now)? {
            Poll::New(c) => c,
            Poll::Pending { due_ns } => return Ok(Step::Wait { due_ns }),
        };
        // a conversion from before the last configure is never used, whatever its time
        if c.epoch != self.epoch {
            self.counters.discarded += 1;
            return Ok(Step::Busy);
        }
        self.counters.conversions += 1;
        if c.index > self.next_index {
            self.counters.lost += c.index - self.next_index;
            if self.phase == Phase::Measure && !self.trigger.is_idle() {
                self.mark.insert(Status::LOST);
            }
            self.drop_block();
        }
        self.next_index = c.index + 1;
        if let Phase::Settle { from } = self.phase {
            if c.t_start_ns() < self.t_cfg + self.timing.settle_ns {
                self.counters.discarded += 1;
                self.glance(&c);
                return Ok(Step::Busy);
            }
            let from = from.unwrap_or(c.index + u64::from(self.timing.discard));
            if c.index < from {
                self.phase = Phase::Settle { from: Some(from) };
                self.counters.discarded += 1;
                self.glance(&c);
                return Ok(Step::Busy);
            }
            // after a die probe the range stands: measuring again, not a search
            self.phase = if self.auto() && !self.resume { Phase::Search } else { Phase::Measure };
            self.resume = false;
        }
        if self.hw().is_current() && self.watch_current(&c) {
            self.counters.discarded += 1;
            self.drop_block();
            self.off_range = self.setup.range != Range::Auto;
            if c.flags.contains(ConvFlags::PEAKS_OVER) {
                // (the top range is too coarse to show them: not back under them from there)
                self.raise_floor();
            }
            self.configure(self.top(), now)?;
            return Ok(Step::Busy);
        }
        if !self.trigger.wants(c.t_start_ns()) {
            self.counters.discarded += 1;
            self.drop_block();
            self.mark.insert(Status::GAP);
            return Ok(Step::Busy);
        }
        if let Some(look) = self.look {
            self.counters.discarded += 1;
            self.look(look, &c, now)?;
            return Ok(Step::Busy);
        }
        let f = self.hw();
        if self.auto() && c.flags.intersects(ConvFlags::RANGE_UP | ConvFlags::RANGE_DOWN) {
            // a counter: its value says nothing of the range, the front end does
            let up = c.flags.contains(ConvFlags::RANGE_UP);
            let t = if up { (self.range + 1).min(self.top()) } else { self.range.saturating_sub(1) };
            if t != self.range {
                self.counters.discarded += 1;
                self.drop_block();
                self.configure(t, now)?;
                return Ok(Step::Busy);
            }
        }
        let saturated = c.flags.contains(ConvFlags::SATURATED);
        let judged = judged_of(c.value, c.power);
        if self.auto() && self.range > 0 && c.flags.contains(ConvFlags::UNDERRANGE) {
            // below what this range measures, and nothing of how far: the range under it, whatever a search or the
            // block was at
            self.counters.discarded += 1;
            self.drop_block();
            self.configure(self.range - 1, now)?;
            return Ok(Step::Busy);
        }
        // AC volts while the input's DC drains: no value to go by yet. Peaks over the range are an overload at once
        let unsteady =
            c.flags.contains(ConvFlags::UNSTEADY) && !c.flags.contains(ConvFlags::PEAKS_OVER) && !f.is_power();
        if !unsteady {
            self.unsteady_since = None;
        }
        if self.phase == Phase::Search && !unsteady {
            // the search decides on one conversion
            let t = self.next_range(judged, saturated, c.peak);
            if t != self.range {
                self.counters.discarded += 1;
                self.configure(t, now)?;
                return Ok(Step::Busy);
            }
            self.phase = Phase::Measure;
        }
        if self.auto() && self.range < self.top() && c.flags.contains(ConvFlags::PEAKS_OVER) {
            // peaks over this range clip its amplifier: no reading of it, as an overload; the range over it carries
            // them - stay there while they last, longer each time going back met them again at once
            self.counters.discarded += 1;
            self.drop_block();
            self.raise_floor();
            self.configure(self.range + 1, now)?;
            return Ok(Step::Busy);
        }
        let over = saturated || !c.flags.contains(ConvFlags::NO_SIGNAL) && ranges::overloads(f, self.range, judged);
        if self.auto() && self.range < self.top() && over {
            // autorange: an overload below the top range searches again at once; the block is cut short
            self.counters.discarded += 1;
            self.drop_block();
            let t = ranges::autorange(f, self.range, judged, saturated);
            self.configure(t, now)?;
            return Ok(Step::Busy);
        }
        if unsteady {
            // no reading of it: the next ones, and after a while one that says so (`finish`). The last reading is of
            // the input before it moved
            self.moved_at.get_or_insert(now);
            if now.saturating_sub(*self.unsteady_since.get_or_insert(now)) < UNSTEADY_WAIT_NS {
                self.counters.discarded += 1;
                self.drop_block();
                self.mark.insert(Status::GAP);
                return Ok(Step::Busy);
            }
        }
        self.taken = Some(c);
        self.block.push(c);
        if self.block.len() < self.block_len as usize {
            return Ok(Step::Busy);
        }
        if let Some(set) = self.back_on() {
            // no reading of it: an overload it is no more, and the range set by hand reads it next
            self.drop_block();
            self.configure(set, now)?;
            return Ok(Step::Busy);
        }
        let (reading, judged) = self.finish();
        if reading.is_some() {
            self.moved_at = None;
        }
        // (off the range set by hand every reading is an overload, its current as good as any)
        let sound = |r: Reading| r.is_measurement() || self.off_range && !r.status.contains(Status::UNSTEADY);
        if self.auto() && judged.is_finite() && reading.is_none_or(sound) {
            let t = self.next_range(judged, false, peak_of(&self.last_block));
            if t < self.range {
                self.configure(t, now)?;
            }
        }
        Ok(reading.map_or(Step::Busy, Step::Reading))
    }

    /// The reading of the full block (`None`: a repeating filter not full), and the value autorange judges: what the
    /// front end measured - a sensor's ohms or volts, not its temperature.
    fn finish(&mut self) -> (Option<Reading>, f64) {
        let convs = std::mem::take(&mut self.block);
        let s = self.setup;
        let (first, last) = (convs[0], convs[convs.len() - 1]);
        let mut status = Status::NONE;
        for c in &convs {
            if c.flags.contains(ConvFlags::SATURATED) {
                status.insert(Status::OVERLOAD | Status::SATURATED);
            }
            if c.flags.contains(ConvFlags::OVERLOAD) {
                status.insert(Status::OVERLOAD);
            }
            if c.flags.contains(ConvFlags::RANGE_UP) {
                // (a range set by hand) a counter's input over it: the count cannot be trusted - an overload, and why,
                // as the value is hertz or seconds and the range volts
                status.insert(Status::PEAKS_OVER | Status::OVERLOAD);
            }
            if c.flags.contains(ConvFlags::NO_SIGNAL) {
                status.insert(Status::NO_SIGNAL);
            }
            if c.flags.contains(ConvFlags::UNCAL) || self.cal == 0 {
                status.insert(Status::UNCAL);
            }
            if c.flags.contains(ConvFlags::EXTRAPOLATED) {
                status.insert(Status::EXTRAPOLATED);
            }
            if c.flags.contains(ConvFlags::UNDERRANGE) {
                status.insert(Status::UNDERRANGE | Status::OVERLOAD);
            }
            if c.flags.contains(ConvFlags::UNSTEADY) {
                // power: a load whose changes the converters' filters hide; AC volts: an input whose DC keeps moving -
                // no number for it, and why
                status.insert(Status::UNSTEADY | Status::OVERLOAD);
            }
            if c.flags.contains(ConvFlags::SENSE_OPEN) {
                // DC power with its volts at the load: Sense HI unwired - no number for it, and why
                status.insert(Status::SENSE_OPEN | Status::OVERLOAD);
            }
            if c.flags.contains(ConvFlags::PEAKS_OVER) {
                // (a range set by hand) peaks where the range's amplifier clips: the value cannot be trusted - an
                // overload, and why; no conversion of the block is clean to keep, the converter's filter spans
                // 25 ms and mains hum peaks every 20
                status.insert(Status::PEAKS_OVER | Status::OVERLOAD);
            }
        }
        if let Some(floor) = self.peaks_floor {
            // the floor goes once the input looks like fitting the range under it again: a current by the peaks its
            // conversions carry; DC volts, its conversions' peaks under 80 % of that range's watch point; AC volts
            // show no peaks in an RMS - the readings' count alone, going back to meet the peaks again (and waiting
            // longer each time it meets them)
            let peak = peak_of(&convs);
            let fits = if peak.is_some() {
                ranges::takes(self.hw(), peak) < floor
            } else if s.function == Function::Dcv && convs.len() > 1 {
                let (lo, hi) = convs
                    .iter()
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), c| (lo.min(c.value), hi.max(c.value)));
                peaks(lo, hi)
                    < ranges::PEAK_ROOM * WATCH_SHARE * ranges::full_scale(s.function, floor.saturating_sub(1))
            } else {
                true
            };
            self.fits = if fits { self.fits.saturating_add(1) } else { 0 };
            if u32::from(self.fits) >= FLOOR_READINGS << self.retries {
                self.peaks_floor = None;
                self.since_release = 0;
            }
        } else {
            self.since_release = self.since_release.saturating_add(1);
        }
        let combined = combine(self.timing.combine, &convs);
        let aux = last.aux;
        let power = PowerParts::combine(convs.iter().filter_map(|c| c.power));
        let mut measured = combined;
        let mut judged = judged_of(combined, power);
        let hw = self.hw();
        if let Some(set) = self.set_by_hand() {
            status.insert(Status::OFF_RANGE | Status::OVERLOAD);
            if self.takes_back(set, judged) && !status.contains(Status::UNSTEADY) {
                // the value would do for it, so it is the peaks (`back_on`)
                status.insert(Status::PEAKS_OVER);
            }
        }
        if s.function == Function::Sensor && s.sensor == SensorType::User {
            // a user's sensor: its input read as its function reads it - OL past that function's overload point - then
            // its curve; OL without one
            let over = !status.contains(Status::NO_SIGNAL)
                && if self.auto() {
                    ranges::overloads(hw, self.range, judged)
                } else {
                    ranges::overloads_shown(hw, self.range, judged)
                };
            if over {
                status.insert(Status::OVERLOAD);
            }
            let clean = !status.intersects(Status::OVERLOAD | Status::SATURATED | Status::NO_SIGNAL);
            self.sensor_raw = (clean && combined.is_finite()).then_some(combined);
            match self.user.as_ref().filter(|_| clean).and_then(|c| c.output(combined)) {
                Some(y) => measured = y,
                None => {
                    status.insert(Status::OVERLOAD);
                    measured = f64::INFINITY.copysign(combined);
                }
            }
        } else if s.function == Function::Sensor {
            // what the sensor itself read - a thermistor's or an RTD's ohms, a diode's or a thermocouple's volts -
            // while it is a value
            let clean = !status.intersects(Status::OVERLOAD | Status::SATURATED | Status::NO_SIGNAL);
            self.sensor_raw = (clean && combined.is_finite()).then_some(combined);
            match sensor::temperature(s.sensor, combined, aux, &s.sensor_params) {
                Some(t) => measured = s.temp_unit.from_celsius(t),
                None => {
                    status.insert(Status::OVERLOAD);
                    measured = f64::INFINITY.copysign(combined);
                }
            }
        } else if !status.contains(Status::NO_SIGNAL) {
            // a range set by hand shows what its converter carries past its overload point (ranges::shown_to)
            let over = if self.auto() {
                ranges::overloads(hw, self.range, judged)
            } else {
                ranges::overloads_shown(hw, self.range, judged)
            };
            if over {
                status.insert(Status::OVERLOAD);
            }
        }
        if status.contains(Status::NO_SIGNAL) {
            measured = f64::NAN;
            judged = f64::NAN;
        }
        let item = filter::Item { value: measured, t0: first.t_start_ns(), t1: last.t_end_ns, n: convs.len() as u32 };
        // the block's count, combined as its values: none unless every conversion has one
        let counts: Option<Vec<Conversion>> =
            convs.iter().map(|c| c.count.filter(|v| v.is_finite()).map(|v| Conversion { value: v, ..*c })).collect();
        let block_count = counts.map(|cs| combine(self.timing.combine, &cs));
        self.last_block = convs;
        let out = if status.is_measurement() {
            // the window as a share of the range's full scale; power's range is the amps', its window the reading's
            let fs = if hw.is_power() { 0.0 } else { ranges::full_scale(hw, self.range) };
            self.filter.push(item, fs)
        } else {
            self.filter.reset();
            Some(filter::Out { item, status: Status::NONE })
        };
        let Some(out) = out else { return (None, judged) };
        // (off the range set by hand the count is another range's)
        self.last_count = block_count.filter(|_| !self.off_range);
        self.measured = out.item.value;
        status.insert(out.status);
        status.insert(std::mem::take(&mut self.mark));
        if self.by_hand.take().is_some_and(|before| before != self.range()) {
            status.insert(Status::RANGE_SET);
        }
        if out.item.t0 < self.tail_until {
            status.insert(Status::SETTLING);
        }
        let mut r = Reading {
            seq: self.seq,
            t_ns: out.item.t0,
            aperture_ns: out.item.t1 - out.item.t0,
            n: out.item.n.min(u32::from(u16::MAX)) as u16,
            cfg: self.key,
            value: s.quantity.value(out.item.value),
            status,
            aux,
            power,
        };
        match s.limits.judge(&r, r.value - s.rel.unwrap_or(0.0)) {
            Some(Verdict::Low) => r.status.insert(Status::LIMIT_LO),
            Some(Verdict::High) => r.status.insert(Status::LIMIT_HI),
            Some(Verdict::Pass) => r.status.insert(Status::LIMIT_PASS),
            None => {}
        }
        self.seq += 1;
        self.counters.readings += 1;
        self.last = Some(r);
        self.trigger.took(last.t_start_ns(), last.t_end_ns);
        (Some(r), judged)
    }
}

/// The conversions' combined value, each weighted by its aperture. Each mean is taken as the first value and the
/// weighted mean of the others' differences from it: exact when they agree, and without the cancellation of large
/// sums when an offset is large against the spread.
pub fn combine(mode: Combine, convs: &[Conversion]) -> f64 {
    let w = |c: &Conversion| c.aperture_ns.max(1) as f64;
    let total: f64 = convs.iter().map(w).sum();
    let v0 = convs[0].value;
    let mean_of = |f: &dyn Fn(f64) -> f64| convs.iter().map(|c| f(c.value) * w(c)).sum::<f64>() / total;
    match mode {
        Combine::Mean => v0 + mean_of(&|v| v - v0),
        Combine::Rms => {
            let q0 = v0 * v0;
            (q0 + mean_of(&|v| v * v - q0)).sqrt()
        }
        // sum(T) / sum(T / v) = v0 / (1 + mean(v0 / v - 1))
        Combine::Harmonic => v0 / (1.0 + mean_of(&|v| v0 / v - 1.0)),
    }
}

#[cfg(test)]
mod tests;
