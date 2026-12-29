// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The instrument: the acquisition with everything that follows from its readings - the memory, the statistics since
//! a clear, the calculation and its reference - driven by [`Command`]s and seen through [`Snapshot`]s. The runtime
//! runs one on its own thread; a [`Stepper`] runs one on the caller's, on a clock the caller advances.
//!
//! What clears what: a new function, sensor, chopper setting or stored quantity (dB or dBm on or off, a new dB
//! reference) starts a new memory segment and new statistics; a new range, rate, filter, REL or statistics view keeps
//! both (the readings mark the gap, and the first on a range set by hand says so); Clear clears both. The power
//! functions' energy starts over with a new function and with its own reset (`ClearEnergy`), not with Clear.
//!
//! The beeper hears each conversion the acquisition takes (continuity, a diode) and each reading (the limits), and
//! tells the buzzer at once, from this thread ([`Instrument::set_sound`]).

use std::sync::Arc;

use opendm858_hal::dm858::frontend::{ConvFlags, Converter, Debug, DebugReply, FrontEndError, Timing};
use opendm858_hal::dm858::sensor::SensorType;

use super::acquire::{Acquisition, Counters, Phase, Setup, Step};
use super::bar::{Bar, BarSlot};
use super::beeper::{Beeper, Heard, Sound};
use super::config::{FilterSpec, MeasConfig};
use super::energy::Energy;
use super::limits::{Limits, Verdict};
use super::math::{self, Calculation, Quantity, DBM_REFERENCE_OHM, DB_REFERENCE_DBM};
use super::memory::{Memory, Span};
use super::ranges;
use super::reading::Reading;
use super::sensor::SensorParams;
use super::stats::Stats;
use super::trigger::{self, Source, TriggerModel};
use crate::settings::{Function, Range, Rate, TempUnit};

/// What the instrument can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// A function; the same one again changes nothing. Math goes off and autorange on.
    Function(Function),
    Sensor(SensorType),
    SensorParams(SensorParams),
    /// A user's sensor's curve (`None`: none), which the Sensor function reads through while its type is
    /// [`SensorType::User`]: another one there starts the readings again.
    UserCurve(Option<std::sync::Arc<super::curve::UserCurve>>),
    /// The unit temperatures are read in. The Sensor function's readings start again in it; REL's reference, a
    /// temperature, follows.
    TempUnit(TempUnit),
    /// The 1N4148 is at this temperature (degrees C) now: its line goes through the forward voltage it reads now.
    DiodeCalibrate(f64),
    Range(Range),
    Rate(Rate),
    /// The counter's gate (frequency and period), until another function is chosen.
    Gate(Rate),
    Chop(bool),
    /// The front end's own setup changed (the board's configuration version): it is configured again, and the
    /// readings start a new segment.
    Reconfigure,
    /// The DC volt input impedance of the 100 mV and 1 V ranges: a new segment.
    InputZ(crate::settings::InputZ),
    /// DC power's volts at the load, through Sense HI, or at the jacks: a new segment.
    PowerSense(bool),
    Filter(FilterSpec),
    /// The read-out's calculation. dB and dBm turn REL off: REL is in volts, they have their own reference.
    Calc(Calculation),
    /// REL on or off: a switch of its own beside the calculation, as the DM858's Relative - the read-out, the
    /// statistics it shows and the limits take the readings less the relative value. On, it is zeroed on the reading on
    /// show, as the DM858 takes the relative value - on the next one measured where the last is not a value or is a dB
    /// or dBm number; or on a reference given while it was off (`Reference`) - and it turns dB and dBm off.
    Rel(bool),
    /// SET 0 dB: the reading on show reads 0 dB - its power becomes the dB reference. Only in dB, on a reading taken
    /// in dB as it is now.
    ZeroDb,
    /// REL's relative value as given: at once with REL on, else when REL next goes on; `None` clears it.
    Reference(Option<f64>),
    /// dB's reference, a power in dBm (-120 to 120).
    DbRef(f64),
    /// The reference resistance of dBm and dB (2 to 8000 ohm).
    DbmOhm(f64),
    Limits(Limits),
    /// The continuity threshold, ohms.
    Continuity(f64),
    ClearStats,
    /// The memory and the statistics.
    Clear,
    /// The power functions' energy starts over.
    ClearEnergy,
    /// Readings without end.
    Run,
    /// No readings until the next Run.
    Hold,
    /// That many readings, then hold.
    Single(u32),
    /// A trigger model, idle until Init.
    Trigger(TriggerModel),
    /// Arms the trigger model.
    Init,
    /// Stops the trigger model.
    Abort,
    /// A bus trigger.
    BusTrigger,
    /// Die probes - the converter chip's temperature read between two readings - every so many nanoseconds; none:
    /// none.
    DieEvery(Option<u64>),
    /// One die probe, between the next two readings.
    DieOnce,
}

/// Why a command was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    /// SET 0 dB needs a reading, taken in dB as it is now.
    NoReading,
    /// The reading is no value (an overload, no signal).
    NotAValue,
    /// Nothing for it to do (SET 0 dB outside dB, a diode calibration without the diode).
    NotApplicable,
    FrontEnd(FrontEndError),
}

impl From<FrontEndError> for CommandError {
    fn from(e: FrontEndError) -> Self {
        Self::FrontEnd(e)
    }
}

/// The instrument as it stands: everything a screen or a remote needs, copied out at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapshot {
    pub last: Option<Reading>,
    /// what the last reading was taken in
    pub config: Option<MeasConfig>,
    /// the read-out's value: the last reading through the calculation
    pub shown: f64,
    pub verdict: Option<Verdict>,
    pub setup: Setup,
    pub calc: Calculation,
    /// REL on: `shown` and the limits are less `reference`
    pub rel: bool,
    pub reference: Option<f64>,
    /// dB's reference (dBm) and the reference resistance of dBm and dB (ohm)
    pub db_ref: f64,
    pub dbm_ohm: f64,
    pub stats: Stats,
    /// the power functions' energy since its reset
    pub energy: Energy,
    /// the range running (`Acquisition::range`), and where the acquisition is
    pub range: u8,
    pub phase: Phase,
    /// the current that flows, in the current functions and power: in HOLD too (`Acquisition::amps`)
    pub amps: Option<f64>,
    /// when the input's path moved (a function, a range) with no reading on it since (`Acquisition::path_moved`)
    pub path_moved: Option<u64>,
    pub timing: Timing,
    pub block: u16,
    pub trigger: trigger::State,
    pub model: TriggerModel,
    pub counters: Counters,
    pub memory: Span,
    /// the front end's last error, if the last step failed
    pub fault: Option<FrontEndError>,
    /// the buzzer sounds
    pub beep: bool,
    /// the converter chip's newest temperature, from a die probe
    pub die: Option<super::acquire::Die>,
    /// the Sensor function's own value of the last reading: a thermistor's or an RTD's ohms, a diode's volts, a
    /// thermocouple's EMF in volts
    pub sensor_raw: Option<f64>,
    /// the count the last reading's block decoded from, before the filter and the quantity
    /// (`Acquisition::last_count`)
    pub count: Option<f64>,
    /// the last reading's value before the quantity: the volts its decibels are of
    pub measured: f64,
}

/// The instrument on a converter `C`: the acquisition and everything that follows from its readings (see the module).
pub struct Instrument<C> {
    acq: Acquisition<C>,
    memory: Arc<Memory>,
    stats: Stats,
    energy: Energy,
    /// the readings run free (Run): the energy counts their time
    free_run: bool,
    calc: Calculation,
    /// REL on (`reference` its relative value, or `zero_pending`)
    rel: bool,
    reference: Option<f64>,
    /// `reference` was given with REL off: REL's next turn on takes it, not a reading
    given: bool,
    zero_pending: bool,
    dbm_ohm: f64,
    /// dB's reference, dBm
    db_ref: f64,
    fault: Option<FrontEndError>,
    beeper: Beeper,
    sound: Option<Sound>,
    bar: Arc<BarSlot>,
    /// peaks over the range: the function and range they were on, and until when they hold the bar (PEAKS_HOLD_NS)
    peaks_held: Option<(Function, u8, u64)>,
}

/// How long a conversion with peaks over its range keeps the bar and the beeper at "too much": the conversions between
/// a clipped swing's peaks look sound and are not (the watch flags those after a peak; the reading they make is OL).
const PEAKS_HOLD_NS: u64 = 300_000_000;

impl<C: Converter> Instrument<C> {
    /// An instrument over `fe`, configured at `now`, holding until Run.
    pub fn new(fe: C, setup: Setup, memory: Arc<Memory>, now: u64) -> Result<Self, FrontEndError> {
        let acq = Acquisition::new(fe, setup, now)?;
        memory.sync_configs(acq.configs());
        Ok(Self {
            acq,
            memory,
            stats: Stats::default(),
            energy: Energy::new(now),
            free_run: false,
            calc: Calculation::None,
            rel: false,
            reference: None,
            given: false,
            zero_pending: false,
            dbm_ohm: DBM_REFERENCE_OHM,
            db_ref: DB_REFERENCE_DBM,
            fault: None,
            beeper: Beeper::default(),
            sound: None,
            bar: Arc::new(BarSlot::default()),
            peaks_held: None,
        })
    }

    /// The bargraph's conversion to show, for the screen to take a frame at a time.
    pub fn bar(&self) -> &Arc<BarSlot> {
        &self.bar
    }

    /// The buzzer the beeper tells, on this thread, at each change (`None`: no buzzer).
    pub fn set_sound(&mut self, sound: Option<Sound>) {
        self.sound = sound;
    }

    fn sound(&mut self, change: Option<bool>) {
        if let (Some(on), Some(sound)) = (change, self.sound.as_mut()) {
            sound(on);
        }
    }

    pub fn acquisition(&self) -> &Acquisition<C> {
        &self.acq
    }

    pub fn acquisition_mut(&mut self) -> &mut Acquisition<C> {
        &mut self.acq
    }

    pub fn memory(&self) -> &Arc<Memory> {
        &self.memory
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    pub fn energy(&self) -> &Energy {
        &self.energy
    }

    /// The readings run free or stop doing so: the energy counts the free run's time only. (Run while they run changes
    /// nothing: the time between two readings still counts.)
    fn set_free_run(&mut self, on: bool) {
        if on != self.free_run {
            self.energy.pause();
        }
        self.free_run = on;
    }

    fn quantity(&self, calc: Calculation) -> Quantity {
        Quantity::of(calc, self.db_ref, self.dbm_ohm)
    }

    /// REL zeroed on the reading on show, if it is a value in volts (the readings' quantity measured), else on the
    /// next.
    fn rel_here(&mut self, quantity: Quantity) {
        self.reference = None;
        self.zero_pending = true;
        if quantity == Quantity::Measured {
            if let Ok(v) = math::zero(self.acq.last()) {
                self.reference = Some(v);
                self.zero_pending = false;
            }
        }
    }

    /// A new segment: the memory and the statistics start over.
    fn new_segment(&mut self) {
        self.memory.clear();
        self.stats = Stats::default();
    }

    /// REL's relative value while REL is on and has one.
    fn rel_reference(&self) -> Option<f64> {
        self.rel.then_some(self.reference).flatten()
    }

    /// Applies the calculation and REL to the acquisition's setup; a new quantity starts a new segment.
    fn apply_math(&mut self, setup: Setup, now: u64) -> Result<(), FrontEndError> {
        let quantity = self.quantity(self.calc);
        let rel = self.rel_reference();
        let changed = quantity != setup.quantity;
        self.acq.set(Setup { quantity, rel, ..setup }, now)?;
        if changed {
            self.new_segment();
        }
        Ok(())
    }

    pub fn apply(&mut self, cmd: Command, now: u64) -> Result<(), CommandError> {
        let mut s = *self.acq.setup();
        match cmd {
            Command::Function(f) if f == s.function => {}
            Command::Function(f) => {
                s.function = f;
                s.range = Range::Auto;
                s.gate = Rate::Slow;
                self.calc = Calculation::None;
                self.rel = false;
                self.reference = None;
                self.given = false;
                self.zero_pending = false;
                let quiet = self.beeper.silence();
                self.sound(quiet);
                self.bar.clear();
                self.apply_math(s, now)?;
                self.new_segment();
                self.energy = Energy::new(now);
            }
            Command::Sensor(t) => {
                let measuring = s.function == Function::Sensor && t != s.sensor;
                s.sensor = t;
                self.acq.set(s, now)?;
                if measuring {
                    self.new_segment();
                }
            }
            Command::TempUnit(u) if u == s.temp_unit => {}
            Command::TempUnit(u) => {
                // (a user's sensor reads in its own unit)
                let measuring = s.function == Function::Sensor && s.sensor != SensorType::User;
                if measuring {
                    self.reference = self.reference.map(|r| u.from(s.temp_unit, r));
                }
                s.temp_unit = u;
                self.apply_math(s, now)?;
                if measuring {
                    self.bar.clear();
                    self.new_segment();
                }
            }
            Command::SensorParams(p) => {
                let measuring = s.function == Function::Sensor
                    && matches!(
                        s.sensor,
                        SensorType::Rtd | SensorType::Thermistor | SensorType::Diode | SensorType::User
                    )
                    && p != s.sensor_params;
                s.sensor_params = p;
                self.acq.set(s, now)?;
                if measuring {
                    self.new_segment();
                }
            }
            Command::UserCurve(c) => {
                let measuring = s.function == Function::Sensor && s.sensor == SensorType::User;
                self.acq.set_user_curve(c);
                if measuring {
                    self.bar.clear();
                    self.new_segment();
                }
            }
            Command::DiodeCalibrate(t) => {
                if s.function != Function::Sensor || s.sensor != SensorType::Diode || !t.is_finite() {
                    return Err(CommandError::NotApplicable);
                }
                let vf = self.acq.sensor_raw().ok_or(CommandError::NoReading)?;
                s.sensor_params.diode = s.sensor_params.diode.calibrated(vf, t);
                self.acq.set(s, now)?;
                self.new_segment();
            }
            Command::Range(r) => self.acq.set_range(r, now)?,
            Command::Rate(r) => {
                s.rate = r;
                self.acq.set(s, now)?;
            }
            Command::Gate(r) => {
                s.gate = r;
                self.acq.set(s, now)?;
            }
            Command::Chop(on) => {
                s.chop = on;
                self.acq.set(s, now)?;
                self.new_segment();
            }
            Command::Reconfigure => {
                self.acq.reconfigure(now)?;
                self.new_segment();
            }
            Command::InputZ(z) => {
                let measuring = s.measured_as() == Function::Dcv;
                s.input_z = z;
                self.acq.set(s, now)?;
                if measuring {
                    self.new_segment();
                }
            }
            Command::PowerSense(on) => {
                s.power_sense = on;
                self.acq.set(s, now)?;
                if s.function == Function::DcPower {
                    self.new_segment();
                }
            }
            Command::Filter(f) => {
                s.filter = f;
                self.acq.set(s, now)?;
            }
            Command::Limits(l) => {
                s.limits = l;
                self.acq.set(s, now)?;
            }
            Command::Continuity(ohm) => {
                if ohm.is_finite() {
                    s.continuity = ohm;
                    self.acq.set(s, now)?;
                }
            }
            Command::Calc(c) => {
                if matches!(c, Calculation::Db | Calculation::Dbm) {
                    // REL is in volts, the decibels have their own reference: they do not combine (and a zero waiting
                    // for a reading goes with REL)
                    self.rel = false;
                    self.zero_pending = false;
                }
                self.calc = c;
                self.apply_math(s, now)?;
            }
            Command::Rel(on) => {
                // a zero waiting for a reading goes with REL
                self.zero_pending = false;
                self.rel = on;
                if on {
                    if matches!(self.calc, Calculation::Db | Calculation::Dbm) {
                        self.calc = Calculation::None;
                    }
                    if !std::mem::take(&mut self.given) {
                        self.rel_here(s.quantity);
                    }
                }
                self.apply_math(s, now)?;
            }
            Command::ZeroDb => {
                if self.calc != Calculation::Db {
                    return Err(CommandError::NotApplicable);
                }
                // a reading taken in dB as it is now, not one from before dB or this reference
                let configs = self.acq.configs();
                let r = self.acq.last().filter(|r| configs.get(r.cfg).is_some_and(|c| c.quantity == s.quantity));
                let v = math::zero(Some(r.ok_or(CommandError::NoReading)?)).map_err(|_| CommandError::NotAValue)?;
                // the reading is its power less the reference: that power is the reference from now
                self.db_ref = (v + self.db_ref).clamp(math::DB_REF_MIN, math::DB_REF_MAX);
                self.apply_math(s, now)?;
            }
            Command::Reference(v) => {
                self.reference = v.filter(|x| x.is_finite());
                self.zero_pending = false;
                self.given = !self.rel && self.reference.is_some();
                self.apply_math(s, now)?;
            }
            Command::DbRef(dbm) => {
                if dbm.is_finite() {
                    self.db_ref = dbm.clamp(math::DB_REF_MIN, math::DB_REF_MAX);
                }
                self.apply_math(s, now)?;
            }
            Command::DbmOhm(ohm) => {
                if ohm.is_finite() {
                    self.dbm_ohm = ohm.clamp(math::DBM_OHM_MIN, math::DBM_OHM_MAX);
                }
                self.apply_math(s, now)?;
            }
            Command::ClearStats => self.stats = Stats::default(),
            Command::Clear => self.new_segment(),
            Command::ClearEnergy => self.energy = Energy::new(now),
            Command::Run => {
                self.acq.run(now);
                self.set_free_run(true);
            }
            Command::Hold | Command::Abort => {
                self.acq.hold();
                self.set_free_run(false);
            }
            Command::Single(n) => {
                self.acq.single(n.max(1), now);
                self.set_free_run(false);
            }
            Command::Trigger(m) => {
                self.acq.set_trigger_model(m);
                self.set_free_run(false);
            }
            Command::Init => {
                self.acq.init(now);
                self.set_free_run(false);
            }
            Command::BusTrigger => {
                self.acq.signal(Source::Bus, now);
            }
            Command::DieEvery(every) => self.acq.set_die_every(every, now),
            Command::DieOnce => self.acq.probe_die_once(),
        }
        self.memory.sync_configs(self.acq.configs());
        Ok(())
    }

    /// Raw access to the front end, for hardware experiments.
    pub fn debug(&mut self, req: Debug) -> Result<DebugReply, FrontEndError> {
        self.acq.front_end_mut().debug(req)
    }

    /// Takes the front end's next conversion; a reading goes into the memory and the statistics. The beeper hears
    /// the conversion, and the reading, at once; a wait ends when a beep does.
    pub fn step(&mut self, now: u64) -> Result<Step, FrontEndError> {
        let over = self.beeper.tick(now);
        self.sound(over);
        let step = self.acq.step(now);
        self.fault = step.as_ref().err().copied();
        if let Some(c) = self.acq.taken().copied() {
            let s = *self.acq.setup();
            // the same end as the readings: a range set by hand shows what its converter carries (ranges::shown_to)
            let past = if s.range == Range::Auto { ranges::overloads } else { ranges::overloads_shown };
            let range = self.acq.range();
            if c.flags.contains(ConvFlags::PEAKS_OVER) {
                self.peaks_held = Some((s.function, range, now.saturating_add(PEAKS_HOLD_NS)));
            }
            let held = self.peaks_held.is_some_and(|(f, r, until)| f == s.function && r == range && now < until);
            // (a power conversion's range is its amps': they are what overloads it, as the readings judge it)
            let open = self.acq.no_value(&c)
                || held
                || !c.value.is_finite()
                || past(s.function, range, super::acquire::judged_of(c.value, c.power));
            let heard = Heard {
                function: s.function,
                value: (!open).then_some(c.value),
                period_ns: self.acq.timing().period_ns,
            };
            let change = self.beeper.conversion(heard, s.continuity, now);
            self.sound(change);
            self.bar.offer(Bar { function: s.function, range: self.acq.range(), value: c.value, overload: open });
        }
        if let Ok(Step::Reading(r)) = step {
            self.memory.sync_configs(self.acq.configs());
            self.memory.push(&r);
            self.stats.add(&r);
            let s = *self.acq.setup();
            if s.function.is_power() && self.free_run && s.quantity == Quantity::Measured {
                self.energy.add(&r, s.function == Function::AcPower);
            }
            if self.zero_pending && r.is_measurement() && r.value.is_finite() {
                self.zero_pending = false;
                self.reference = Some(r.value);
                let s = *self.acq.setup();
                self.apply_math(s, now)?;
            }
        }
        match step {
            Ok(Step::Wait { due_ns }) => Ok(Step::Wait { due_ns: self.beeper.due().map_or(due_ns, |d| d.min(due_ns)) }),
            other => other,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let (last, setup) = (self.acq.last().copied(), self.acq.setup());
        let config = last.and_then(|r| self.acq.configs().get(r.cfg).copied());
        // by the limits and REL as they are now, not as they were for the reading: in Hold it stays on show
        let fits = config.zip(self.acq.config()).is_some_and(|(c, now)| c.same_quantity(now));
        let verdict = last.filter(|_| fits).and_then(|r| setup.limits.judge(&r, r.value - setup.rel.unwrap_or(0.0)));
        Snapshot {
            last,
            config,
            shown: last.map_or(f64::NAN, |r| math::shown(self.calc, self.rel_reference(), r.value, &self.stats)),
            verdict,
            setup: *setup,
            calc: self.calc,
            rel: self.rel,
            reference: self.reference,
            db_ref: self.db_ref,
            dbm_ohm: self.dbm_ohm,
            stats: self.stats,
            energy: self.energy,
            range: self.acq.range(),
            phase: self.acq.phase(),
            amps: self.acq.amps(),
            path_moved: self.acq.path_moved(),
            timing: self.acq.timing(),
            block: self.acq.block_len(),
            trigger: self.acq.trigger().state(),
            model: self.acq.trigger().model(),
            counters: self.acq.counters(),
            memory: self.memory.span(),
            fault: self.fault,
            die: self.acq.die(),
            sensor_raw: self.acq.sensor_raw(),
            count: self.acq.last_count(),
            measured: self.acq.measured(),
            beep: self.beeper.is_on(),
        }
    }
}

/// An instrument on the caller's thread, on a clock the caller advances: scripts and tests run it deterministically.
pub struct Stepper<C> {
    inst: Instrument<C>,
    now: u64,
}

impl<C: Converter> Stepper<C> {
    /// A running instrument at time 0.
    pub fn new(fe: C, setup: Setup, memory: Arc<Memory>) -> Result<Self, FrontEndError> {
        let mut inst = Instrument::new(fe, setup, memory, 0)?;
        inst.apply(Command::Run, 0).map_err(|_| FrontEndError::Invalid)?;
        Ok(Self { inst, now: 0 })
    }

    pub fn now(&self) -> u64 {
        self.now
    }

    pub fn apply(&mut self, cmd: Command) -> Result<(), CommandError> {
        self.inst.apply(cmd, self.now)
    }

    /// Runs `dt_ns` on, stepping as each conversion falls due; the readings it made.
    pub fn advance(&mut self, dt_ns: u64) -> Result<Vec<Reading>, FrontEndError> {
        let until = self.now + dt_ns;
        let mut out = Vec::new();
        loop {
            match self.inst.step(self.now)? {
                Step::Reading(r) => out.push(r),
                Step::Busy => {}
                Step::Wait { due_ns } if due_ns <= until => self.now = due_ns.max(self.now),
                Step::Wait { .. } => break,
            }
        }
        self.now = until;
        Ok(out)
    }

    pub fn snapshot(&self) -> Snapshot {
        self.inst.snapshot()
    }

    pub fn instrument(&self) -> &Instrument<C> {
        &self.inst
    }

    pub fn instrument_mut(&mut self) -> &mut Instrument<C> {
        &mut self.inst
    }
}

#[cfg(test)]
mod tests {
    use opendm858_hal::dm858::sim::{Profile, SimConverter};

    use super::*;
    use crate::core::beeper;
    use crate::core::reading::Status;

    const S: u64 = 1_000_000_000;

    fn stepper(profile: Profile, seed: u64) -> Stepper<SimConverter> {
        let mut sim = SimConverter::new(profile, seed);
        sim.set_noise(1e-5);
        Stepper::new(sim, Setup::default(), Arc::new(Memory::new(1 << 16))).unwrap()
    }

    fn input(s: &mut Stepper<SimConverter>, f: Function, v: f64) {
        let now = s.now();
        s.instrument_mut().acquisition_mut().front_end_mut().set_input(f.wire(), v, now);
    }

    /// A script of commands and inputs, the same every time.
    fn script(s: &mut Stepper<SimConverter>) -> Vec<Reading> {
        let mut all = Vec::new();
        let steps: [(Option<Command>, f64); 8] = [
            (None, 1.5),
            (Some(Command::Range(Range::Index(3))), 2.5),
            (Some(Command::Rate(Rate::Fast)), 0.2),
            (Some(Command::Rel(true)), 0.25),
            (Some(Command::Filter(FilterSpec::default())), 0.3),
            (Some(Command::Range(Range::Auto)), 7.0),
            (Some(Command::Hold), 7.0),
            (Some(Command::Run), 0.01),
        ];
        for (cmd, v) in steps {
            if let Some(c) = cmd {
                s.apply(c).unwrap();
            }
            input(s, Function::Dcv, v);
            all.extend(s.advance(2 * S).unwrap());
        }
        all
    }

    #[test]
    fn two_runs_are_bit_identical() {
        let a = script(&mut stepper(Profile::Dm858, 42));
        let b = script(&mut stepper(Profile::Dm858, 42));
        assert!(a.len() > 50);
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(&b) {
            assert_eq!((x.seq, x.t_ns, x.value.to_bits(), x.status), (y.seq, y.t_ns, y.value.to_bits(), y.status));
        }
    }

    #[test]
    fn a_gate_lasts_until_another_function() {
        let mut s = stepper(Profile::Ideal, 3);
        s.apply(Command::Rate(Rate::Fast)).unwrap();
        s.apply(Command::Function(Function::Freq)).unwrap();
        let in_force = |s: &Stepper<SimConverter>| s.snapshot().setup.rate_in_force();
        assert_eq!(in_force(&s), Rate::Slow);
        s.apply(Command::Gate(Rate::Medium)).unwrap();
        assert_eq!(in_force(&s), Rate::Medium);
        s.apply(Command::Function(Function::Period)).unwrap();
        assert_eq!(in_force(&s), Rate::Slow);
        s.apply(Command::Function(Function::Dcv)).unwrap();
        assert_eq!(in_force(&s), Rate::Fast, "the rate as it was");
    }

    #[test]
    fn the_statistics_are_those_of_the_memory() {
        let mut s = stepper(Profile::Dm858, 7);
        let made = script(&mut s);
        let inst = s.instrument();
        let span = inst.memory().span();
        let mut again = Stats::default();
        for r in inst.memory().range(span.first, span.total) {
            again.add(&r);
        }
        assert_eq!(again.n(), inst.stats().n());
        assert_eq!(again.mean().to_bits(), inst.stats().mean().to_bits());
        assert_eq!(again.sdev().to_bits(), inst.stats().sdev().to_bits());
        assert_eq!((again.overloads, again.no_signal), (inst.stats().overloads, inst.stats().no_signal));
        assert_eq!(span.total, made.len() as u64, "every reading went into the memory");
    }

    /// DC power's energy: the watts over the time the readings cover, the readings' Clear leaves it, a hold pauses it,
    /// its own reset and a new function start it over.
    #[test]
    fn the_energy_counts_the_power_over_the_time_measured() {
        let mut s = stepper(Profile::Ideal, 3);
        s.apply(Command::Function(Function::DcPower)).unwrap();
        input(&mut s, Function::Dcv, 5.0);
        input(&mut s, Function::Dci, 0.008);
        s.advance(10 * S).unwrap();
        let e = s.snapshot().energy;
        let t = e.measured_ns as f64 * 1e-9;
        assert!(t > 6.0 && t < 10.0, "most of 10 s, after the converters' start: {e:?}");
        assert!((e.mean_watts() - 0.04).abs() < 1e-6 && (e.mean_amps() - 0.008).abs() < 1e-7, "{e:?}");
        assert!((e.wh() - 0.04 * t / 3600.0).abs() < 1e-12);
        // the readings' Clear: the energy stays
        s.apply(Command::Clear).unwrap();
        assert_eq!(s.snapshot().energy, e);
        // held: nothing counts, and the hold's time is not the time without a reading
        s.apply(Command::Hold).unwrap();
        s.advance(5 * S).unwrap();
        s.apply(Command::Run).unwrap();
        s.advance(2 * S).unwrap();
        let after = s.snapshot().energy;
        assert!(after.measured_ns > e.measured_ns && after.measured_ns < e.measured_ns + 2 * S, "{after:?}");
        assert!(after.without_ns < S / 2, "{after:?}");
        // Run while running: the count goes on - the block the restart drops is time without a reading, not a pause
        let before = s.snapshot().energy;
        s.apply(Command::Run).unwrap();
        s.advance(2 * S).unwrap();
        let e2 = s.snapshot().energy;
        let (measured, without) = (e2.measured_ns - before.measured_ns, e2.without_ns - before.without_ns);
        assert!(measured + without > 19 * S / 10 && without < S / 10, "{before:?} {e2:?}");
        // its own reset
        s.apply(Command::ClearEnergy).unwrap();
        let e = s.snapshot().energy;
        assert_eq!((e.measured_ns, e.without_ns, e.start_ns), (0, 0, s.now()));
        s.advance(2 * S).unwrap();
        assert!(s.snapshot().energy.measured_ns > 0);
        // a new function: from nothing, and only the power functions count
        s.apply(Command::Function(Function::Dcv)).unwrap();
        s.advance(2 * S).unwrap();
        assert_eq!(s.snapshot().energy.measured_ns, 0);
    }

    /// The bar graph's conversions in power: their range is the amps', so the amps are what overloads them - watts
    /// larger than the amps' full scale are no overload.
    #[test]
    fn a_power_conversion_overloads_on_its_amps() {
        let mut s = stepper(Profile::Ideal, 4);
        s.apply(Command::Function(Function::DcPower)).unwrap();
        input(&mut s, Function::Dcv, 4.5);
        input(&mut s, Function::Dci, 0.0096);
        s.advance(5 * S).unwrap();
        let bar = s.instrument().bar().take().expect("a conversion");
        assert!(!bar.overload && (bar.value - 0.0432).abs() < 1e-6, "43 mW on 10 mA: {bar:?}");
        s.apply(Command::Range(Range::Index(1))).unwrap();
        s.advance(5 * S).unwrap();
        assert!(s.instrument().bar().take().is_some_and(|b| b.overload), "9.6 mA on the 1 mA range");
    }

    /// The bar has no value where the readings have none: Sense HI open, and a range set by hand whose current the
    /// front end took off its shunt, still off it just under the range's end.
    #[test]
    fn the_bar_has_no_value_where_the_reading_has_none() {
        let mut s = stepper(Profile::Dm858, 4);
        // some time on, whether a reading and the bar of a frame have a value
        let values = |s: &mut Stepper<SimConverter>| {
            s.advance(10 * S).unwrap();
            let _ = s.instrument().bar().take();
            let r = *s.advance(S).unwrap().last().expect("a reading");
            (r.is_measurement(), !s.instrument().bar().take().expect("a conversion").overload)
        };
        s.apply(Command::Function(Function::DcPower)).unwrap();
        s.apply(Command::PowerSense(true)).unwrap();
        input(&mut s, Function::Dcv, 5.0);
        input(&mut s, Function::Dci, 0.05);
        assert_eq!(values(&mut s), (true, true), "50 mA at 5 V");
        s.instrument().acquisition().front_end().remote().set_sense_open(true);
        assert_eq!(values(&mut s), (false, false), "Sense HI open");
        s.apply(Command::Function(Function::Dci)).unwrap();
        s.apply(Command::Range(Range::Index(3))).unwrap();
        assert_eq!(values(&mut s), (true, true), "50 mA on the 100 mA range");
        input(&mut s, Function::Dci, 0.15);
        assert_eq!(values(&mut s), (false, false), "150 mA, through the 1 A range's shunt");
        input(&mut s, Function::Dci, 0.118);
        assert_eq!(values(&mut s), (false, false), "118 mA, still through that");
    }

    #[test]
    fn what_clears_what() {
        let mut s = stepper(Profile::Ideal, 1);
        input(&mut s, Function::Dcv, 1.0);
        s.advance(S).unwrap();
        let n = s.snapshot().stats.n();
        assert!(n > 5);
        // a range or a rate keeps the memory and the statistics
        s.apply(Command::Range(Range::Index(2))).unwrap();
        s.apply(Command::Rate(Rate::Fast)).unwrap();
        s.advance(S).unwrap();
        let snap = s.snapshot();
        assert!(snap.stats.n() > n && snap.memory.first == 0, "{snap:?}");
        // REL is a lens: kept, and the readings stay what was measured
        s.apply(Command::Rel(true)).unwrap();
        s.advance(S).unwrap();
        let snap = s.snapshot();
        assert_eq!(snap.memory.first, 0);
        assert!((snap.last.unwrap().value - 1.0).abs() < 1e-12 && snap.shown.abs() < 1e-12);
        // dB is another quantity: a new segment, and REL off
        s.apply(Command::Calc(Calculation::Db)).unwrap();
        let snap = s.snapshot();
        assert_eq!((snap.stats.n(), snap.memory.len(), snap.rel), (0, 0, false));
        s.advance(S).unwrap();
        let snap = s.snapshot();
        assert!(
            (snap.last.unwrap().value - 2.218_487_496_163_564).abs() < 1e-9,
            "1 V at 600 ohm against 0 dBm: 2.2185 dB"
        );
        // a new dB reference, a new reference resistance: new segments
        s.apply(Command::DbRef(2.0)).unwrap();
        assert_eq!(s.snapshot().stats.n(), 0);
        s.advance(S).unwrap();
        assert!((s.snapshot().last.unwrap().value - 0.218_487_496_163_564).abs() < 1e-9);
        s.apply(Command::DbmOhm(50.0)).unwrap();
        assert_eq!(s.snapshot().stats.n(), 0);
        s.advance(S).unwrap();
        assert!((s.snapshot().last.unwrap().value - (13.010_299_956_639_812 - 2.0)).abs() < 1e-9);
        // a new function: a new segment, math off
        s.apply(Command::Function(Function::Ohm2)).unwrap();
        let snap = s.snapshot();
        assert_eq!((snap.stats.n(), snap.memory.len(), snap.calc), (0, 0, Calculation::None));
        // the same function again changes nothing
        s.advance(S).unwrap();
        let before = s.snapshot();
        s.apply(Command::Function(Function::Ohm2)).unwrap();
        assert_eq!(s.snapshot().memory, before.memory);
        // clear: both
        s.apply(Command::Clear).unwrap();
        let snap = s.snapshot();
        assert_eq!((snap.stats.n(), snap.memory.len()), (0, 0));
    }

    #[test]
    fn rel_without_a_reading_takes_the_next() {
        let mut s = stepper(Profile::Ideal, 1);
        input(&mut s, Function::Dcv, 2.0);
        s.apply(Command::Rel(true)).unwrap();
        assert_eq!(s.snapshot().reference, None);
        s.advance(S).unwrap();
        let snap = s.snapshot();
        assert_eq!(snap.reference, Some(2.0));
        assert!(snap.shown.abs() < 1e-12);
        assert_eq!(s.apply(Command::Function(Function::Dcv)), Ok(()));
    }

    /// SET 0 dB: only in dB, on a reading taken in dB that is a value.
    #[test]
    fn set_0_db_wants_a_value_in_db() {
        let mut s = stepper(Profile::Ideal, 1);
        s.apply(Command::Range(Range::Index(1))).unwrap();
        input(&mut s, Function::Dcv, 0.5);
        s.advance(S).unwrap();
        assert_eq!(s.apply(Command::ZeroDb), Err(CommandError::NotApplicable), "only in dB");
        s.apply(Command::Calc(Calculation::Db)).unwrap();
        assert_eq!(s.apply(Command::ZeroDb), Err(CommandError::NoReading), "not the reading in volts from before");
        input(&mut s, Function::Dcv, 5.0);
        s.advance(S).unwrap();
        assert_eq!(s.apply(Command::ZeroDb), Err(CommandError::NotAValue), "an overload");
    }

    /// REL goes on zeroed on the reading on show, every time - never on a reference from before, nor on a dB or dBm
    /// number: coming from dB it takes the next reading, in volts. A zero still waiting goes when REL does.
    #[test]
    fn rel_zeroes_on_a_measured_reading_every_time() {
        let mut s = stepper(Profile::Ideal, 1);
        s.apply(Command::Range(Range::Index(2))).unwrap();
        input(&mut s, Function::Dcv, 1.0);
        s.advance(S).unwrap();
        s.apply(Command::Rel(true)).unwrap();
        assert_eq!(s.snapshot().reference, Some(1.0));
        s.apply(Command::Rel(false)).unwrap();
        input(&mut s, Function::Dcv, 2.0);
        s.advance(S).unwrap();
        s.apply(Command::Rel(true)).unwrap();
        assert_eq!(s.snapshot().reference, Some(2.0), "not the 1 V of before");
        // from dB: dB goes off, and REL takes the next reading, in volts
        s.apply(Command::Calc(Calculation::Db)).unwrap();
        s.advance(S).unwrap();
        assert!((s.snapshot().last.unwrap().value - 8.239_087_409_443_188).abs() < 1e-9, "2 V at 600 ohm");
        s.apply(Command::Rel(true)).unwrap();
        let snap = s.snapshot();
        assert_eq!((snap.reference, snap.calc, snap.rel), (None, Calculation::None, true), "not the dB number");
        input(&mut s, Function::Dcv, 3.0);
        s.advance(S).unwrap();
        let snap = s.snapshot();
        assert_eq!(snap.reference, Some(3.0));
        assert!(snap.shown.abs() < 1e-12);
        // a zero waiting for a value goes with REL: an overload, REL off, then values - no reference taken
        s.apply(Command::Range(Range::Index(1))).unwrap();
        input(&mut s, Function::Dcv, 5.0);
        s.advance(S).unwrap();
        s.apply(Command::Rel(true)).unwrap();
        s.apply(Command::Rel(false)).unwrap();
        input(&mut s, Function::Dcv, 0.5);
        s.advance(S).unwrap();
        assert_eq!(s.snapshot().reference, None);
    }

    /// REL stays on beside the statistics, as the DM858's Relative: MIN, MAX and AVERAGE of the relative readings, the
    /// limits judging them; off and on again, zeroed on the reading now; dB turns it off.
    #[test]
    fn rel_stays_on_beside_the_statistics() {
        let mut s = stepper(Profile::Ideal, 1);
        s.apply(Command::Range(Range::Index(2))).unwrap();
        input(&mut s, Function::Dcv, 1.0);
        s.advance(S).unwrap();
        s.apply(Command::Rel(true)).unwrap();
        s.apply(Command::ClearStats).unwrap();
        s.apply(Command::Calc(Calculation::Max)).unwrap();
        let snap = s.snapshot();
        assert_eq!((snap.rel, snap.calc, snap.setup.rel), (true, Calculation::Max, Some(1.0)), "the limits see REL");
        input(&mut s, Function::Dcv, 3.0);
        s.advance(S).unwrap();
        input(&mut s, Function::Dcv, 2.0);
        s.advance(S).unwrap();
        assert!((s.snapshot().shown - 2.0).abs() < 1e-12, "the 3 V less the 1 V");
        s.apply(Command::Calc(Calculation::Min)).unwrap();
        assert!((s.snapshot().shown - 1.0).abs() < 1e-12);
        s.apply(Command::Rel(false)).unwrap();
        assert!((s.snapshot().shown - 2.0).abs() < 1e-12, "REL off: MIN as measured");
        s.apply(Command::Rel(true)).unwrap();
        let snap = s.snapshot();
        assert_eq!((snap.reference, snap.calc), (Some(2.0), Calculation::Min));
        assert!(snap.shown.abs() < 1e-12, "on again: the least, 2 V, less the 2 V now");
        s.apply(Command::Calc(Calculation::Dbm)).unwrap();
        let snap = s.snapshot();
        assert_eq!((snap.rel, snap.setup.rel), (false, None));
    }

    /// A reference given with REL off (CALC:REL:REF) is the one REL goes on with, once; given with REL on, it is used
    /// at once.
    #[test]
    fn a_given_reference_is_used_when_rel_goes_on() {
        let mut s = stepper(Profile::Ideal, 1);
        s.apply(Command::Range(Range::Index(2))).unwrap();
        input(&mut s, Function::Dcv, 1.0);
        s.advance(S).unwrap();
        s.apply(Command::Reference(Some(0.25))).unwrap();
        assert!((s.snapshot().shown - 1.0).abs() < 1e-12, "REL still off");
        s.apply(Command::Rel(true)).unwrap();
        assert!((s.snapshot().shown - 0.75).abs() < 1e-12);
        s.apply(Command::Reference(Some(0.5))).unwrap();
        assert!((s.snapshot().shown - 0.5).abs() < 1e-12);
        s.apply(Command::Rel(false)).unwrap();
        s.apply(Command::Rel(true)).unwrap();
        assert!(s.snapshot().shown.abs() < 1e-12, "used once: zeroed on the reading again");
    }

    /// SET 0 dB: the reading's power becomes the dB reference, the reading 0 dB.
    #[test]
    fn set_0_db_takes_the_power_as_the_reference() {
        let mut s = stepper(Profile::Ideal, 1);
        s.apply(Command::Range(Range::Index(2))).unwrap();
        input(&mut s, Function::Dcv, 2.0);
        s.apply(Command::Calc(Calculation::Db)).unwrap();
        s.advance(S).unwrap();
        s.apply(Command::ZeroDb).unwrap();
        assert!((s.snapshot().db_ref - 8.239_087_409_443_188).abs() < 1e-9, "2 V at 600 ohm");
        s.advance(S).unwrap();
        assert!(s.snapshot().last.unwrap().value.abs() < 1e-9);
        input(&mut s, Function::Dcv, 4.0);
        s.advance(S).unwrap();
        assert!((s.snapshot().last.unwrap().value - 20.0 * 2f64.log10()).abs() < 1e-9, "twice the voltage: 6.02 dB");
        // the references stay in their bounds
        s.apply(Command::DbRef(500.0)).unwrap();
        s.apply(Command::DbmOhm(0.5)).unwrap();
        s.advance(S).unwrap();
        let want = 10.0 * (16.0f64 / 2.0 / 1e-3).log10() - 120.0;
        assert!((s.snapshot().last.unwrap().value - want).abs() < 1e-9, "120 dBm, 2 ohm at most and least");
    }

    /// A range switched to on DC volts from 10 V up: its readings are SETTLING for the tail's 2 s from the switch - not
    /// after a rate on the same range, nor on the ranges straight to the converter.
    #[test]
    fn the_divider_ranges_readings_settle_for_their_tail() {
        let settling = |r: &Reading| r.status.contains(Status::SETTLING);
        let mut s = stepper(Profile::Dm858, 3);
        s.apply(Command::Range(Range::Index(1))).unwrap();
        input(&mut s, Function::Dcv, 1.0);
        assert!(!s.advance(3 * S).unwrap().iter().any(settling), "1 V: none");
        let t_cfg = s.now();
        s.apply(Command::Range(Range::Index(2))).unwrap();
        let got = s.advance(3 * S).unwrap();
        for r in &got {
            assert_eq!(settling(r), r.t_ns < t_cfg + 2 * S, "{} ms after the switch", (r.t_ns - t_cfg) / 1_000_000);
        }
        assert!(got.iter().any(settling) && !got.iter().all(settling), "{} readings", got.len());
        // a rate on the same range: no tail of its own
        s.apply(Command::Rate(Rate::Fast)).unwrap();
        assert!(!s.advance(S).unwrap().iter().any(settling));
        s.apply(Command::Range(Range::Index(1))).unwrap();
        assert!(!s.advance(S).unwrap().iter().any(settling), "back on 1 V: none");
    }

    /// The temperature unit: the readings come in it, labelled with it; a change starts the readings again and takes
    /// REL's reference along, so the relative value is the same difference in the new unit.
    #[test]
    fn temperatures_are_read_in_the_unit_chosen() {
        let mut s = stepper(Profile::Ideal, 1);
        s.apply(Command::Function(Function::Sensor)).unwrap();
        s.apply(Command::Sensor(SensorType::Thermistor)).unwrap();
        input(&mut s, Function::Ohm2, 10_000.0);
        s.advance(3 * S).unwrap();
        assert!((s.snapshot().last.unwrap().value - 25.0).abs() < 1e-3);
        s.apply(Command::Reference(Some(20.0))).unwrap();
        s.apply(Command::Rel(true)).unwrap();
        s.apply(Command::TempUnit(TempUnit::F)).unwrap();
        let snap = s.snapshot();
        assert_eq!(snap.stats.n(), 0, "the readings start again");
        assert!((snap.reference.unwrap() - 68.0).abs() < 1e-9, "20 C is 68 F: {:?}", snap.reference);
        s.advance(3 * S).unwrap();
        let snap = s.snapshot();
        assert!((snap.last.unwrap().value - 77.0).abs() < 1e-3, "25 C is 77 F: {:?}", snap.last);
        assert_eq!(snap.config.unwrap().unit(), crate::reading::Unit::DegreeFahrenheit);
        assert!((snap.shown - 9.0).abs() < 1e-3, "5 K above the reference is 9 F: {}", snap.shown);
        // another function keeps its own unit; the same unit again changes nothing
        s.apply(Command::TempUnit(TempUnit::F)).unwrap();
        assert!(s.snapshot().stats.n() > 0);
        s.apply(Command::Function(Function::Dcv)).unwrap();
        s.apply(Command::TempUnit(TempUnit::K)).unwrap();
        s.advance(S).unwrap();
        assert_eq!(s.snapshot().config.unwrap().unit(), crate::reading::Unit::Volt);
    }

    /// A user's sensor: its input read in its curve's function, through its curve - OL without one, and past the input
    /// function's top - the end segment carried on past the last point. Another curve starts the readings again, and
    /// a reading's configuration names the curve it went through.
    #[test]
    fn a_users_sensor_reads_its_input_through_its_curve() {
        use crate::core::curve::{Shape, UserCurve};
        use std::sync::Arc;
        let mut s = stepper(Profile::Ideal, 1);
        s.apply(Command::Function(Function::Sensor)).unwrap();
        let p = s.snapshot().setup.sensor_params;
        s.apply(Command::SensorParams(SensorParams { user_input: Function::Dci, ..p })).unwrap();
        s.apply(Command::Sensor(SensorType::User)).unwrap();
        input(&mut s, Function::Dci, 0.012);
        s.advance(3 * S).unwrap();
        assert!(s.snapshot().last.unwrap().status.contains(Status::OVERLOAD), "no curve: OL");
        let c = Arc::new(UserCurve::new(Function::Dci, &[(0.004, 0.0), (0.020, 10.0)], Shape::Lines).unwrap());
        s.apply(Command::UserCurve(Some(Arc::clone(&c)))).unwrap();
        s.advance(3 * S).unwrap();
        let snap = s.snapshot();
        assert!((snap.last.unwrap().value - 5.0).abs() < 1e-3, "12 mA is 5 bar: {:?}", snap.last);
        assert!((snap.sensor_raw.unwrap() - 0.012).abs() < 1e-8, "{:?}", snap.sensor_raw);
        let cfg = snap.config.unwrap();
        assert_eq!(cfg.unit(), crate::reading::Unit::None);
        assert_eq!(cfg.curve, c.id());
        assert!(snap.stats.n() > 0);
        // its unit goes with the readings; another one starts them again, in it
        assert_eq!(cfg.user_unit(), Some(""), "none set yet");
        let unit = crate::core::curve::UnitText::new("bar");
        s.apply(Command::SensorParams(SensorParams { user_unit: unit, ..s.snapshot().setup.sensor_params })).unwrap();
        assert_eq!(s.snapshot().stats.n(), 0, "the readings start again");
        s.advance(3 * S).unwrap();
        assert_eq!(s.snapshot().config.unwrap().user_unit(), Some("bar"));
        // another curve: the readings start again, through it
        let fit = UserCurve::new(Function::Dci, &[(0.004, 0.0), (0.012, 4.0), (0.020, 10.0)], Shape::Fit(2)).unwrap();
        s.apply(Command::UserCurve(Some(Arc::new(fit)))).unwrap();
        assert_eq!(s.snapshot().stats.n(), 0, "the readings start again");
        s.advance(3 * S).unwrap();
        assert!((s.snapshot().last.unwrap().value - 4.0).abs() < 1e-3);
        // past the last point: the curve carries on
        s.apply(Command::UserCurve(Some(c))).unwrap();
        input(&mut s, Function::Dci, 0.024);
        s.advance(3 * S).unwrap();
        assert!((s.snapshot().last.unwrap().value - 12.5).abs() < 1e-3, "{:?}", s.snapshot().last);
        // past the input's top range: OL
        input(&mut s, Function::Dci, 30.0);
        s.advance(5 * S).unwrap();
        assert!(s.snapshot().last.unwrap().status.contains(Status::OVERLOAD));
    }

    /// A user's sensor reads in its own unit: the temperatures' leaves its readings and REL's reference as they are.
    #[test]
    fn the_temperature_unit_is_not_a_users_sensors() {
        use crate::core::curve::{Shape, UnitText, UserCurve};
        let mut s = stepper(Profile::Ideal, 1);
        s.apply(Command::Function(Function::Sensor)).unwrap();
        let p = s.snapshot().setup.sensor_params;
        let p = SensorParams { user_input: Function::Dci, user_unit: UnitText::new("bar"), ..p };
        s.apply(Command::SensorParams(p)).unwrap();
        s.apply(Command::Sensor(SensorType::User)).unwrap();
        let c = UserCurve::new(Function::Dci, &[(0.004, 0.0), (0.020, 10.0)], Shape::Lines).unwrap();
        s.apply(Command::UserCurve(Some(std::sync::Arc::new(c)))).unwrap();
        s.apply(Command::Reference(Some(1.0))).unwrap();
        s.apply(Command::Rel(true)).unwrap();
        input(&mut s, Function::Dci, 0.012);
        s.advance(3 * S).unwrap();
        let was = s.snapshot();
        assert!((was.shown - 4.0).abs() < 1e-3, "5 bar, 1 bar above it: {}", was.shown);
        s.apply(Command::TempUnit(TempUnit::F)).unwrap();
        let now = s.snapshot();
        assert_eq!((now.reference, now.stats.n()), (Some(1.0), was.stats.n()), "the readings go on");
        s.advance(S).unwrap();
        let now = s.snapshot();
        assert!((now.shown - 4.0).abs() < 1e-3, "{}", now.shown);
    }

    /// The Sensor function measures a thermistor in 2-wire ohms and a diode in the diode function, as the stock does:
    /// the simulator gives only that function's input, so a right temperature says it was measured there. The
    /// diode's line takes one point at a known temperature.
    #[test]
    fn sensors_are_measured_in_their_own_function() {
        let mut s = stepper(Profile::Ideal, 1);
        s.apply(Command::Function(Function::Sensor)).unwrap();
        s.apply(Command::Sensor(SensorType::Thermistor)).unwrap();
        input(&mut s, Function::Ohm2, 10_000.0);
        s.advance(3 * S).unwrap();
        let snap = s.snapshot();
        assert!((snap.last.unwrap().value - 25.0).abs() < 1e-3, "{:?}", snap.last);
        assert_eq!(snap.config.unwrap().function, Function::Sensor, "a temperature, read through the ohms");
        assert!((snap.sensor_raw.unwrap() - 10_000.0).abs() < 1e-6);
        assert_eq!(s.apply(Command::DiodeCalibrate(20.0)), Err(CommandError::NotApplicable), "not the diode");
        // the diode: 0.620 V at 25 C, 2 mV less a kelvin warmer
        s.apply(Command::Sensor(SensorType::Diode)).unwrap();
        assert_eq!(s.apply(Command::DiodeCalibrate(20.0)), Err(CommandError::NoReading), "nothing read yet");
        input(&mut s, Function::Diode, 0.618);
        s.advance(2 * S).unwrap();
        assert!((s.snapshot().last.unwrap().value - 26.0).abs() < 1e-6);
        // it is at 21.5 C in fact: the line through 0.618 V there
        s.apply(Command::DiodeCalibrate(21.5)).unwrap();
        let p = s.snapshot().setup.sensor_params.diode;
        assert!((p.vf - 0.618).abs() < 1e-12 && p.t_ref == 21.5 && p.slope == -0.002);
        input(&mut s, Function::Diode, 0.616);
        s.advance(2 * S).unwrap();
        assert!((s.snapshot().last.unwrap().value - 22.5).abs() < 1e-6, "a kelvin warmer than the point");
        // a thermocouple stays on the sensor row, its own value its EMF
        s.apply(Command::Sensor(SensorType::TcK)).unwrap();
        s.advance(S).unwrap();
        let snap = s.snapshot();
        assert!(snap.sensor_raw.is_some_and(|v| v.abs() < 0.1), "an EMF in volts: {:?}", snap.sensor_raw);
    }

    #[test]
    fn single_and_hold_through_commands() {
        let mut s = stepper(Profile::Ideal, 1);
        input(&mut s, Function::Dcv, 1.0);
        s.apply(Command::Hold).unwrap();
        assert!(s.advance(S).unwrap().is_empty());
        s.apply(Command::Single(3)).unwrap();
        assert_eq!(s.advance(S).unwrap().len(), 3);
        s.apply(Command::Trigger(TriggerModel { source: Source::Bus, count: Some(1), samples: 2, delay_ns: 0 }))
            .unwrap();
        s.apply(Command::Init).unwrap();
        assert!(s.advance(S).unwrap().is_empty(), "waiting for the bus trigger");
        s.apply(Command::BusTrigger).unwrap();
        assert_eq!(s.advance(S).unwrap().len(), 2);
    }

    const MS: u64 = 1_000_000;
    /// open probes, ohms or volts: beyond every rail
    const OPEN: f64 = 1e6;

    /// An instrument on the simulated DM858, stepped as the core's thread steps it: the buzzer's words and the
    /// conversions it took, timed.
    struct Bench {
        inst: Instrument<SimConverter>,
        now: u64,
        heard: Arc<std::sync::Mutex<Vec<bool>>>,
        /// when the buzzer was told on or off
        words: Vec<(u64, bool)>,
        /// when each conversion was taken, and its value
        taken: Vec<(u64, f64)>,
        readings: Vec<Reading>,
    }

    impl Bench {
        /// `f` measuring `open` for a second, quietly.
        fn new(f: Function, open: f64, seed: u64) -> Self {
            let mut sim = SimConverter::new(Profile::Dm858, seed);
            sim.set_noise(1e-5);
            let mut inst = Instrument::new(sim, Setup::default(), Arc::new(Memory::new(1 << 16)), 0).unwrap();
            inst.apply(Command::Run, 0).unwrap();
            let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
            let h = Arc::clone(&heard);
            inst.set_sound(Some(Box::new(move |on| h.lock().unwrap().push(on))));
            let mut b = Self { inst, now: 0, heard, words: Vec::new(), taken: Vec::new(), readings: Vec::new() };
            b.apply(Command::Function(f));
            b.input(open);
            b.run(S);
            assert!(b.words.is_empty(), "open probes are quiet");
            b.taken.clear();
            b
        }

        fn input(&mut self, v: f64) {
            let (f, now) = (self.inst.acquisition().setup().function, self.now);
            self.inst.acquisition_mut().front_end_mut().set_input(f.wire(), v, now);
        }

        fn apply(&mut self, cmd: Command) {
            self.inst.apply(cmd, self.now).unwrap();
            self.collect();
        }

        fn collect(&mut self) {
            let now = self.now;
            self.words.extend(self.heard.lock().unwrap().drain(..).map(|on| (now, on)));
        }

        fn period(&self) -> u64 {
            self.inst.acquisition().timing().period_ns
        }

        /// Runs `dt` on as the core's thread does: a step when a conversion or the beeper is due.
        fn run(&mut self, dt: u64) {
            let until = self.now + dt;
            loop {
                let step = self.inst.step(self.now).unwrap();
                if let Some(c) = self.inst.acquisition().taken() {
                    self.taken.push((self.now, c.value));
                }
                if let Step::Reading(r) = step {
                    self.readings.push(r);
                }
                self.collect();
                match step {
                    Step::Wait { due_ns } if due_ns <= until => self.now = due_ns.max(self.now),
                    Step::Wait { .. } => break,
                    _ => {}
                }
            }
            self.now = until;
        }

        /// When the conversions taken were within `band`: the first and the last.
        fn within(&self, band: std::ops::Range<f64>) -> Option<(u64, u64)> {
            let mut t = self.taken.iter().filter(|(_, v)| band.contains(v)).map(|&(t, _)| t);
            let first = t.next()?;
            Some((first, t.next_back().unwrap_or(first)))
        }
    }

    /// Closed: at or under the continuity threshold the core starts with.
    const CLOSED: std::ops::Range<f64> = -1.0..beeper::CONT_OHM + 1e-9;

    #[test]
    fn continuity_beeps_with_the_first_closed_conversion_and_stops_after_the_last() {
        let mut b = Bench::new(Function::Cont, OPEN, 3);
        let p = b.period();
        assert_eq!(p, 1_562_500);
        for k in 0..8 {
            // the probes touch at another moment of a conversion each time
            b.run(k * 222_222 + 200 * MS);
            let t0 = b.now;
            b.taken.clear();
            b.words.clear();
            b.input(2.0);
            b.run(300 * MS);
            let (first, _) = b.within(CLOSED).expect("closed conversions");
            assert_eq!(b.words, [(first, true)], "on in the step that took the first closed conversion, and on");
            // the rest is the simulated chip's: its input's RC, its filter
            assert!(first - t0 <= 20 * MS, "the simulated chip saw the contact {} ms late", (first - t0) / MS);
            b.input(OPEN);
            b.run(100 * MS);
            let (_, last) = b.within(CLOSED).unwrap();
            assert!(b.taken.iter().all(|&(t, v)| t <= last || v > beeper::CONT_OHM));
            assert_eq!(b.words, [(first, true), (last + beeper::hold_ns(p), false)], "off a hold after the last");
        }
    }

    #[test]
    fn a_touch_beeps_from_its_first_closed_conversion_and_the_shortest_beep_at_least() {
        let mut b = Bench::new(Function::Cont, OPEN, 4);
        let p = b.period();
        let mut shortest = 0;
        for touch in (5..=60).map(|ms| ms * MS + 333_333) {
            b.taken.clear();
            b.words.clear();
            b.input(2.0);
            b.run(touch);
            b.input(OPEN);
            b.run(200 * MS);
            match b.within(CLOSED) {
                None => assert!(b.words.is_empty(), "{touch}: no closed conversion, no beep"),
                Some((first, last)) => {
                    let end = (first + beeper::MIN_ON_NS).max(last + beeper::hold_ns(p));
                    assert_eq!(b.words, [(first, true), (end, false)], "a touch of {touch} ns");
                    if end - first == beeper::MIN_ON_NS {
                        shortest += 1;
                    }
                }
            }
        }
        assert!(shortest > 0, "some touch was short enough for the shortest beep");
    }

    #[test]
    fn the_threshold_decides_and_is_the_cores() {
        let mut b = Bench::new(Function::Cont, OPEN, 5);
        b.apply(Command::Continuity(1.0));
        assert_eq!(b.inst.snapshot().setup.continuity, 1.0);
        b.input(2.0);
        b.run(300 * MS);
        assert!(b.words.is_empty(), "2 ohms is over a 1 ohm threshold");
        b.apply(Command::Continuity(5.0));
        let t = b.now;
        b.run(100 * MS);
        assert_eq!(b.words.len(), 1);
        assert!(b.words[0].1 && b.words[0].0 <= t + b.period(), "on at the next conversion: {:?}", b.words);
    }

    #[test]
    fn another_function_or_hold_ends_a_beep() {
        let mut b = Bench::new(Function::Cont, OPEN, 6);
        b.input(2.0);
        b.run(500 * MS);
        assert_eq!(b.words.len(), 1);
        b.apply(Command::Function(Function::Dcv));
        assert_eq!(b.words[1], (b.now, false), "at once");
        assert!(!b.inst.snapshot().beep);
        b.apply(Command::Function(Function::Cont));
        b.run(500 * MS);
        assert!(b.words.len() == 3 && b.words[2].1, "the contact again: {:?}", b.words);
        b.taken.clear();
        b.apply(Command::Hold);
        b.run(500 * MS);
        assert!(b.taken.is_empty(), "nothing taken in hold");
        assert!(b.words.len() == 4 && !b.words[3].1, "quiet in hold: {:?}", b.words);
    }

    #[test]
    fn a_good_diode_chirps_once_and_a_short_beeps_on() {
        let mut b = Bench::new(Function::Diode, OPEN, 7);
        let p = b.period();
        b.input(0.62);
        b.run(2 * S);
        let good: Vec<u64> = b.taken.iter().filter(|(_, v)| (0.030..2.0).contains(v)).map(|&(t, _)| t).collect();
        let second = good.windows(2).find(|w| w[1] - w[0] <= p + MS).expect("two good conversions in a row")[1];
        assert_eq!(b.words, [(second, true), (second + beeper::CHIRP_NS, false)], "one chirp");
        b.taken.clear();
        b.words.clear();
        b.input(0.0);
        b.run(S);
        let (first, _) = b.within(-0.030..0.030).expect("short conversions");
        assert_eq!(b.words, [(first, true)]);
        b.input(OPEN);
        b.run(S);
        let (_, last) = b.within(-0.040..0.040).unwrap();
        assert_eq!(b.words, [(first, true), (last + beeper::hold_ns(p), false)]);
    }

    #[test]
    fn a_touch_too_short_for_a_reading_shows_on_the_bar() {
        let mut b = Bench::new(Function::Cont, OPEN, 9);
        let _ = b.inst.bar().take();
        b.readings.clear();
        b.input(2.0);
        b.run(20 * MS);
        b.input(OPEN);
        b.run(30 * MS);
        // the frame after the touch: the bar shows its lowest conversion
        let shown = b.inst.bar().take().expect("conversions since the last frame");
        assert!(b.words.first().is_some_and(|w| w.1), "the beeper heard the touch: {:?}", b.words);
        assert!(!shown.overload && shown.value <= beeper::CONT_OHM, "{shown:?}");
        b.run(300 * MS);
        assert!(!b.readings.is_empty(), "readings came");
        assert!(b.readings.iter().all(|r| r.status.contains(Status::OVERLOAD)), "none of them could show the touch");
        assert!(b.inst.bar().take().is_some_and(|s| s.overload), "open again");
    }

    /// A swing clipped past a range set by hand: the watch flags one conversion in three, those between look sound. The
    /// bar stays at "too much" from the first flag, frame after frame, and lets go a while after the last.
    #[test]
    fn peaks_over_hold_the_bar_at_too_much() {
        let mut b = Bench::new(Function::Dcv, 0.05, 11);
        b.apply(Command::Range(Range::Index(0)));
        b.run(S);
        assert!(b.inst.bar().take().is_some_and(|s| !s.overload), "a value before");
        b.inst.acquisition_mut().front_end_mut().set_peaks_every(3);
        b.run(20 * MS);
        let _ = b.inst.bar().take();
        for frame in 0..30 {
            b.run(16 * MS);
            assert!(b.inst.bar().take().is_some_and(|s| s.overload), "frame {frame}: too much, not a clipped value");
        }
        b.inst.acquisition_mut().front_end_mut().set_peaks_every(0);
        b.run(PEAKS_HOLD_NS + 50 * MS);
        let _ = b.inst.bar().take();
        b.run(16 * MS);
        assert!(b.inst.bar().take().is_some_and(|s| !s.overload), "the swing gone: the value again");
    }

    /// The limit test's sounds are the app's - one once a verdict has held - so the core judges each reading by the
    /// limits and never sounds the buzzer for them.
    #[test]
    fn a_reading_outside_the_limits_is_judged_in_silence() {
        let mut b = Bench::new(Function::Dcv, 1.5, 8);
        b.apply(Command::Limits(Limits { on: true, lo: 0.0, hi: 1.0 }));
        b.readings.clear();
        b.run(S);
        assert!(b.words.is_empty(), "{:?}", b.words);
        assert!(!b.readings.is_empty() && b.readings.iter().all(|r| r.status.contains(Status::LIMIT_HI)));
    }

    /// In Hold no other reading comes: the one on show is judged by the limits as they are now, while it is of the
    /// quantity they are for.
    #[test]
    fn a_held_reading_is_judged_by_the_limits_set_since() {
        let mut b = Bench::new(Function::Dcv, 5.0, 8);
        let limits = |lo, hi| Command::Limits(Limits { on: true, lo, hi });
        b.apply(Command::Hold);
        let verdict = |b: &Bench| b.inst.snapshot().verdict;
        assert_eq!(verdict(&b), None, "the test is off");
        for (lo, hi, v) in [(0.0, 1.0, Verdict::High), (4.0, 6.0, Verdict::Pass), (6.0, 7.0, Verdict::Low)] {
            b.apply(limits(lo, hi));
            assert_eq!(verdict(&b), Some(v), "{lo} to {hi}");
        }
        // REL set since: the value shown is judged, 5 V less 5 V
        b.apply(limits(-1.0, 1.0));
        b.apply(Command::Rel(true));
        assert_eq!(verdict(&b), Some(Verdict::Pass));
        b.apply(Command::Rel(false));
        assert_eq!(verdict(&b), Some(Verdict::High));
        // the volts held are no decibels, and no ohms
        b.apply(Command::Calc(Calculation::Dbm));
        assert_eq!(verdict(&b), None);
        b.apply(Command::Calc(Calculation::None));
        assert_eq!(verdict(&b), Some(Verdict::High));
        b.apply(Command::Function(Function::Ohm2));
        assert_eq!(verdict(&b), None);
    }

    /// A setting of another function leaves the measurement running: its statistics, its trend and its converter.
    #[test]
    fn a_setting_of_another_function_does_not_disturb_the_measurement() {
        let others = |f: Function| {
            let mut c = vec![
                Command::Sensor(SensorType::Rtd),
                Command::SensorParams(SensorParams { four_wire: true, ..SensorParams::default() }),
                Command::TempUnit(crate::settings::TempUnit::F),
                Command::UserCurve(None),
            ];
            if f != Function::Dcv {
                c.push(Command::InputZ(crate::settings::InputZ::High));
            }
            if f != Function::DcPower {
                c.push(Command::PowerSense(true));
            }
            c
        };
        for (f, v) in [(Function::Dcv, 0.05), (Function::Dci, 0.05), (Function::Ohm2, 50.0), (Function::Freq, 1000.0)] {
            let mut b = Bench::new(f, v, 8);
            b.run(2 * S);
            let before = b.inst.snapshot();
            assert!(before.stats.n() > 2 && before.phase == Phase::Measure, "{f:?}");
            for cmd in others(f) {
                b.apply(cmd.clone());
                let s = b.inst.snapshot();
                assert_eq!((s.stats, s.phase), (before.stats, before.phase), "{f:?}: {cmd:?}");
            }
        }
    }
}
