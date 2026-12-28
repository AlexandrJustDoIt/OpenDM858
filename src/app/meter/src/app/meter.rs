// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The app's view of the measurement core, through the calls the screens were written against.
//!
//! Every reading, statistic and verdict comes from the core (`opendm858_dmm::core`): it runs on a thread of its own on
//! the meter and in `--live`/`--serve`, and on a clock that moves a frame at a time in scripts and tests. This keeps
//! the core's last snapshot, turns the screens' requests into core commands, and gives the newest reading in the form
//! the read-outs format.

use log::warn;
use std::sync::Arc;
use std::time::Duration;

use opendm858_dmm::core::acquire::Setup;
use opendm858_dmm::core::bar::Bar;
use opendm858_dmm::core::beeper::Sound;
use opendm858_dmm::core::config::{FilterKind, FilterSpec};
use opendm858_dmm::core::energy::Energy;
use opendm858_dmm::core::instrument::{Command, CommandError, Snapshot, Stepper};
use opendm858_dmm::core::limits::Limits;
use opendm858_dmm::core::math::{Calculation, Quantity};
use opendm858_dmm::core::memory::{Memory, CAPACITY};
use opendm858_dmm::core::reading::Status;
use opendm858_dmm::core::runtime::{self, Core, SteppedCore};
use opendm858_dmm::core::sensor::SensorParams;
use opendm858_dmm::core::stats::Stats;
use opendm858_dmm::core::trigger;
use opendm858_dmm::{Function, Range, Rate, Reading, Settings, Unit};
use opendm858_hal::dm858::frontend::{Converter, Debug, DebugReply, FrontEndError};
use opendm858_hal::dm858::range as hal_range;
use opendm858_hal::dm858::sensor::SensorType;
use opendm858_hal::dm858::sim::{Profile, SimConverter, SimRemote};

/// The simulated input the meter starts with: the reference picture's 99.996 mV.
pub const SIM_INPUT: f64 = 0.099_996;

/// The filters the Display page offers (the core's, Keithley's model): Auto, the meter's choice - at Slow, DCI and the
/// ohms averaged over seconds as the stock does (`FilterSpec::effective`) - none, or an average of readings that starts
/// over when a reading leaves 1 % of the range's full scale.
pub const FILTERS: [(&str, FilterKind, u8); 5] = [
    ("Auto", FilterKind::Auto, 10),
    ("None", FilterKind::Off, 10),
    ("Moving 10", FilterKind::Moving, 10),
    ("Moving 50", FilterKind::Moving, 50),
    ("Repeating 10", FilterKind::Repeating, 10),
];

/// A filter of [`FILTERS`].
pub fn filter_spec(i: usize) -> FilterSpec {
    let (_, kind, count) = FILTERS[i.min(FILTERS.len() - 1)];
    FilterSpec { kind, count, window_pct: Some(1.0) }
}

/// The name of a filter as the Display page shows it.
pub fn filter_name(f: &FilterSpec) -> String {
    match FILTERS
        .iter()
        .find(|(_, k, n)| *k == f.kind && (matches!(f.kind, FilterKind::Off | FilterKind::Auto) || *n == f.count))
    {
        Some((name, _, _)) => name.to_string(),
        None => format!("{:?} {}", f.kind, f.count),
    }
}

/// What the user set that the core holds: the limit test, the continuity threshold and the dB references
/// ([`CoreMeter::user_setup`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UserSetup {
    limits: Limits,
    continuity: f64,
    db_ref: f64,
    dbm_ohm: f64,
}

/// A core the app measures with.
pub struct CoreMeter {
    core: Arc<dyn Core>,
    /// the simulator's inputs, when the core runs one
    sim: Option<SimRemote>,
    /// a core on a frame clock (scripts, tests): the app moves it on
    stepped: Option<Arc<SteppedCore<SimConverter>>>,
    snap: Snapshot,
    settings: Settings,
    /// readings before this one were taken in a function or sensor type left since: the read-out shows none of them
    fresh_from: u64,
    /// the simulator's profile and the input it was last given
    profile: Option<Profile>,
    input: f64,
    /// the beeper's switch: the buzzer is behind it (beep.rs)
    mute: super::beep::Mute,
    /// the calibration this meter reads by, which the app changes and the hardware front end decodes by
    cal: opendm858_hal::dm858::calibration::InForce,
}

impl CoreMeter {
    fn with(core: Arc<dyn Core>, sim: Option<SimRemote>, stepped: Option<Arc<SteppedCore<SimConverter>>>) -> Self {
        let snap = core.snapshot();
        let mut m = Self {
            cal: Default::default(),
            core,
            sim,
            stepped,
            snap,
            settings: Settings::default(),
            fresh_from: 0,
            profile: None,
            input: 0.0,
            mute: super::beep::Mute::default(),
        };
        m.refresh();
        m
    }

    fn simulator(profile: Profile, input: f64) -> SimConverter {
        let mut sim = SimConverter::new(profile, 1);
        if profile == Profile::Dm858 {
            sim.set_noise(1e-6);
        }
        sim.remote().set_all(input);
        sim
    }

    /// The simulated meter on a clock that moves a frame at a time ([`Self::advance`]): a run is the same every time.
    /// Like a meter switched on a moment before its screen, it has its first reading.
    pub fn stepped(profile: Profile, input: f64) -> Self {
        let sim = Self::simulator(profile, input);
        let remote = sim.remote();
        let stepper = Stepper::new(sim, Setup::default(), Arc::new(Memory::new(CAPACITY))).expect("the simulator");
        let core = Arc::new(SteppedCore::new(stepper));
        let mut m = Self { profile: Some(profile), input, ..Self::with(core.clone(), Some(remote), Some(core)) };
        m.warm_up();
        m
    }

    /// Runs a frame-clocked core until it has a reading (two seconds at most).
    fn warm_up(&mut self) {
        for _ in 0..200 {
            self.refresh();
            if self.snap.last.is_some() {
                return;
            }
            self.advance(Duration::from_millis(10));
        }
    }

    /// The simulated meter on a thread of its own, on the system clock.
    pub fn simulated(profile: Profile, input: f64) -> Result<Self, String> {
        let sim = Self::simulator(profile, input);
        let remote = sim.remote();
        let core = runtime::spawn(sim, Setup::default(), || {}, || {}, None).map_err(|e| e.to_string())?;
        Ok(Self { profile: Some(profile), input, ..Self::with(Arc::new(core), Some(remote), None) })
    }

    /// Another simulated meter like this one - on the same kind of clock, with the same profile and input - for the
    /// 2ND read-out.
    pub fn sibling(&self) -> Result<Self, String> {
        let profile = self.profile.ok_or("2ND is only supported with the simulated front end")?;
        if self.stepped.is_some() {
            Ok(Self::stepped(profile, self.input))
        } else {
            Self::simulated(profile, self.input)
        }
    }

    /// The simulated input last given.
    pub fn input(&self) -> f64 {
        self.input
    }

    /// The simulated input of every function.
    pub fn set_input(&mut self, v: f64) -> Result<(), &'static str> {
        let sim = self.sim.as_ref().ok_or("input is only supported with the simulated front end")?;
        sim.set_all(v);
        self.input = v;
        Ok(())
    }

    /// The power functions' input: `volts` on the V jack, a DC of `dc` and an AC of `ac` amps RMS through the current
    /// jack - every function reads the volts, the current functions their part, AC power's amps the RMS of both.
    pub fn set_power_input(&mut self, volts: f64, dc: f64, ac: f64) -> Result<(), &'static str> {
        let sim = self.sim.as_ref().ok_or("input is only supported with the simulated front end")?;
        sim.set_all(volts);
        sim.set_input(Function::Dci.wire(), dc);
        sim.set_input(Function::Aci.wire(), ac);
        self.input = volts;
        Ok(())
    }

    /// A front end on a thread of its own; `on_start` runs on that thread first (real-time priority on the meter),
    /// `on_turn` at each of its turns (the meter's guard told), and the beeper tells `sound` from it.
    pub fn spawn<C, F, T>(fe: C, on_start: F, on_turn: T, sound: Option<Sound>) -> Result<Self, String>
    where
        C: Converter + Send + 'static,
        F: FnOnce() + Send + 'static,
        T: FnMut() + Send + 'static,
    {
        let core = runtime::spawn(fe, Setup::default(), on_start, on_turn, sound).map_err(|e| e.to_string())?;
        Ok(Self::with(Arc::new(core), None, None))
    }

    /// The HY3131 front end over SPI (the driver under `Native`) on a thread of its own, at real-time priority
    /// where the meter allows it: a slow frame or a busy socket cannot make it miss a conversion.
    #[cfg(target_os = "linux")]
    pub fn hardware(spi_path: &str, actuate_hy3131: bool, actuate_595: bool) -> Result<Self, String> {
        use opendm858_hal::dm858::model::{set_model, stored_model, Model};
        use opendm858_hal::dm858::native::Native;
        use opendm858_hal::dm858::stock_hw::{ActuationPolicy, Noop595, Shift595, StockFrontEnd, Sysfs595};
        // a meter that does not name its model counts as the one with the smaller fuses, as in the stock's program
        if stored_model().is_none() {
            set_model(Model::DM858E);
        }
        let policy = ActuationPolicy { hy3131: actuate_hy3131, shift595: actuate_595 };
        let shift: Box<dyn Shift595> = if actuate_595 {
            let relays = Sysfs595::new_default().map_err(|e| format!("cannot init 595 sysfs GPIO (PE8/9/10): {e}"))?;
            Box::new(crate::guard::Told(relays))
        } else {
            Box::new(Noop595::default())
        };
        let cal = opendm858_hal::dm858::calibration::InForce::default();
        let hw = StockFrontEnd::open_boxed(spi_path, shift, policy, cal.clone())
            .map_err(|e| format!("cannot open SPI {spi_path}: {e}"))?;
        let mute = super::beep::Mute::default();
        let buzzer = super::beep::buzzer().map(|sound| mute.gate(sound));
        Ok(Self { mute, cal, ..Self::spawn(Native::new(hw), realtime, crate::guard::beat(), buzzer)? })
    }

    /// The beeper on or off: off, nothing sounds - neither the core's beeps nor the limit test's tunes (the core
    /// judges continuity, a diode and the limits all the same).
    pub fn set_beeper(&self, on: bool) {
        self.mute.set(on);
    }

    /// One short beep (nothing while the beeper is off).
    pub fn beep_once(&self) {
        self.mute.chirp();
    }

    /// Plays `notes` once on the buzzer, a limit test's tune (nothing while the beeper is off, or without a buzzer).
    pub fn play(&self, notes: &[super::limit_sound::Note]) {
        self.mute.play(notes);
    }

    /// The beeper's tone from its next beep, in Hz (0: the stock's 2 kHz), and a short beep in it to hear it.
    pub fn set_beeper_tone(&self, hz: u32, chirp: bool) {
        super::beep::set_tone(hz);
        if chirp {
            self.mute.chirp();
        }
    }

    pub fn is_sim(&self) -> bool {
        self.sim.is_some()
    }

    /// The simulator's inputs.
    pub fn sim(&self) -> Option<&SimRemote> {
        self.sim.as_ref()
    }

    /// The reading memory.
    pub fn memory(&self) -> Arc<Memory> {
        self.core.memory()
    }

    /// The bargraph's conversion since the last take: the conversions, faster than the readings.
    pub fn take_bar(&self) -> Option<Bar> {
        self.core.take_bar()
    }

    /// The core's clock now, on the time scale of its readings.
    pub fn now_ns(&self) -> u64 {
        self.core.now_ns()
    }

    /// Moves a frame-clocked core on by `dt`; a core on its own thread runs by itself.
    pub fn advance(&self, dt: Duration) {
        if let Some(s) = self.stepped.as_ref() {
            s.advance(dt);
        }
    }

    /// Takes the core's state as it is now.
    pub fn refresh(&mut self) {
        self.snap = self.core.snapshot();
        let s = self.snap.setup;
        self.settings = Settings {
            function: s.function,
            range: s.range,
            rate: s.rate,
            sensor_type: s.sensor,
            temp_unit: s.temp_unit,
            chop: s.chop,
            input_z: s.input_z,
            power_sense: s.power_sense,
            ..Settings::default()
        };
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snap
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn calculation(&self) -> Calculation {
        self.snap.calc
    }

    pub fn reference(&self) -> Option<f64> {
        self.snap.reference
    }

    /// REL on: a switch of its own beside the calculation (the rail's REL).
    pub fn rel(&self) -> bool {
        self.snap.rel
    }

    /// REL on, zeroed on the reading on show (dB and dBm go off), or off.
    pub fn set_rel(&mut self, on: bool) -> Result<(), &'static str> {
        self.call(Command::Rel(on)).map_err(|_| "REL was refused")
    }

    /// REL's value as given: at once while REL is on, else when it next goes on; `None`: the reading on show.
    pub fn set_reference(&mut self, v: Option<f64>) {
        let _ = self.call(Command::Reference(v));
    }

    /// The core itself, for SCPI: its snapshot, its reading memory and its trigger model.
    pub fn core(&self) -> &dyn opendm858_dmm::core::runtime::Core {
        &*self.core
    }

    /// No trigger model runs: Hold, or a Single that took its reading.
    pub fn is_holding(&self) -> bool {
        self.snap.trigger == trigger::State::Idle
    }

    /// One trigger's readings and no more: from a SINGLE, also while its reading is held, until RUN.
    pub fn is_single(&self) -> bool {
        self.snap.model.count == Some(1)
    }

    /// The statistics since the last clear.
    pub fn statistics(&self) -> Stats {
        self.snap.stats
    }

    /// The power functions' energy since its reset.
    pub fn energy(&self) -> Energy {
        self.snap.energy
    }

    /// The energy starts over (the readings and their statistics stay).
    pub fn clear_energy(&mut self) {
        let _ = self.call(Command::ClearEnergy);
    }

    fn call(&mut self, c: Command) -> Result<(), CommandError> {
        let r = self.core.call(c);
        self.refresh();
        r
    }

    /// A change of what is measured or of how a sensor is read. Where the running measurement is that one the core
    /// starts its readings over, and those from before the change leave the screen.
    fn change(&mut self, c: Command) -> Result<(), CommandError> {
        let before = self.core.memory().generation();
        let r = self.call(c);
        let memory = self.core.memory();
        if memory.generation() != before {
            self.fresh_from = memory.span().total;
        }
        r
    }

    /// A reading of the function, the sensor and its settings on show (not of one left since).
    pub fn is_fresh(&self, r: &opendm858_dmm::core::reading::Reading) -> bool {
        r.seq >= self.fresh_from
    }

    pub fn set_function(&mut self, f: Function) {
        if f != self.settings.function {
            let _ = self.change(Command::Function(f));
        }
    }

    pub fn set_range(&mut self, range: Range) -> Result<(), &'static str> {
        if let Range::Index(i) = range {
            if !hal_range::is_valid(self.settings.function.wire(), i as i8) {
                return Err("range index out of range for this function");
            }
        }
        self.call(Command::Range(range)).map_err(|_| "the front end refused the range")
    }

    pub fn set_rate(&mut self, rate: Rate) {
        let _ = self.call(Command::Rate(rate));
    }

    /// The counter's gate, as a program asks for it, until another function is chosen.
    pub fn set_gate(&mut self, rate: Rate) {
        let _ = self.call(Command::Gate(rate));
    }

    /// The rate in force, as the rate button shows it: the counter's gate, a function's own where the manual fixes it,
    /// else the one set.
    pub fn rate_in_force(&self) -> Rate {
        match self.settings.function {
            Function::Freq | Function::Period => self.snap.setup.gate,
            f => Rate::fixed_for(f).unwrap_or(self.settings.rate),
        }
    }

    pub fn set_sensor_type(&mut self, ty: SensorType) {
        if ty != self.settings.sensor_type {
            let _ = self.change(Command::Sensor(ty));
        }
    }

    /// The unit temperatures are read in; the readings start again in it.
    pub fn set_temp_unit(&mut self, u: opendm858_dmm::settings::TempUnit) {
        if u != self.settings.temp_unit {
            let _ = self.change(Command::TempUnit(u));
        }
    }

    /// The sensors' constants as the core has them: the thermistor's R25 and B, the RTD's R0, the diode's line.
    pub fn sensor_params(&self) -> SensorParams {
        self.snap.setup.sensor_params
    }

    pub fn set_sensor_params(&mut self, p: SensorParams) {
        if p != self.sensor_params() {
            let _ = self.change(Command::SensorParams(p));
        }
    }

    /// A user's sensor's curve, which the Sensor function reads through with the user's type.
    pub fn set_user_curve(&mut self, c: Option<std::sync::Arc<opendm858_dmm::core::curve::UserCurve>>) {
        let _ = self.change(Command::UserCurve(c));
    }

    /// What the sensor itself read for the last temperature: a thermistor's or an RTD's ohms, a diode's forward
    /// voltage, a thermocouple's EMF.
    pub fn sensor_raw(&self) -> Option<f64> {
        self.snap.sensor_raw
    }

    /// The 1N4148 is at `t` degrees C now: its line goes through the forward voltage it reads.
    pub fn calibrate_diode(&mut self, t: f64) -> Result<(), &'static str> {
        self.change(Command::DiodeCalibrate(t)).map_err(|e| match e {
            CommandError::NoReading => "no forward voltage read yet",
            CommandError::NotApplicable => "the calibration is the 1N4148's, in the Sensor function",
            _ => "the calibration was refused",
        })
    }

    pub fn set_chop(&mut self, on: bool) {
        let _ = self.call(Command::Chop(on));
    }

    /// DC volts' input impedance of the 100 mV and 1 V ranges.
    pub fn set_input_z(&mut self, z: opendm858_dmm::settings::InputZ) {
        let _ = self.call(Command::InputZ(z));
    }

    /// DC power's volts at the load, through Sense HI, or at the jacks.
    pub fn set_power_sense(&mut self, on: bool) {
        let _ = self.call(Command::PowerSense(on));
    }

    /// The simulated Sense HI: unwired, or on the load's minus.
    pub fn set_sense_open(&mut self, open: bool) -> Result<(), &'static str> {
        let sim = self.sim.as_ref().ok_or("sense is only supported with the simulated front end")?;
        sim.set_sense_open(open);
        Ok(())
    }

    /// The simulated meter with its calibration, or without one.
    pub fn set_calibrated(&mut self, yes: bool) -> Result<(), &'static str> {
        let sim = self.sim.as_ref().ok_or("a meter without calibration is only for the simulated front end")?;
        sim.set_calibrated(yes);
        Ok(())
    }

    /// The front end configured again: its own setup changed (the board's configuration version).
    pub fn reconfigure(&mut self) {
        let _ = self.call(Command::Reconfigure);
    }

    pub fn set_calculation(&mut self, c: Calculation) -> Result<(), &'static str> {
        if c == Calculation::Pf {
            return Err("PF is the limit test: the Limits tab");
        }
        self.call(Command::Calc(c)).map_err(|_| "the calculation was refused")
    }

    /// SET 0 dB: the reading on show reads 0 dB, its power the dB reference.
    pub fn zero_db(&mut self) -> Result<(), &'static str> {
        self.call(Command::ZeroDb).map_err(|e| match e {
            CommandError::NoReading => "no reading in dB yet",
            CommandError::NotAValue => "the reading is not a value: no reference taken",
            CommandError::NotApplicable => "SET 0 dB is for dB",
            CommandError::FrontEnd(_) => "the front end refused the reference",
        })
    }

    /// The calibration this meter reads by: what the app changes, what a hardware front end decodes by.
    pub fn calibration(&self) -> &opendm858_hal::dm858::calibration::InForce {
        &self.cal
    }

    /// dB's reference, dBm, as the core has it (Measurement > dB reference).
    pub fn db_ref(&self) -> f64 {
        self.snap.db_ref
    }

    /// The reference resistance of dBm and dB, ohms, as the core has it (Measurement > Reference resistance).
    pub fn dbm_ohm(&self) -> f64 {
        self.snap.dbm_ohm
    }

    /// The continuity threshold, ohms, as the core has it: a conversion at or under it beeps.
    pub fn continuity(&self) -> f64 {
        self.snap.setup.continuity
    }

    pub fn hold(&mut self) {
        let _ = self.call(Command::Hold);
    }

    pub fn resume(&mut self) {
        let _ = self.call(Command::Run);
    }

    /// Takes one reading, then holds.
    pub fn single(&mut self) {
        let _ = self.call(Command::Single(1));
    }

    /// Clears the reading memory and the statistics: a new segment.
    pub fn clear(&mut self) {
        let _ = self.call(Command::Clear);
    }

    /// The filter the core averages readings with.
    pub fn filter(&self) -> FilterSpec {
        self.snap.setup.filter
    }

    pub fn set_filter(&mut self, f: FilterSpec) {
        let _ = self.call(Command::Filter(f));
    }

    /// What the user set that this core holds, for another core to take over: the limit test, the continuity
    /// threshold and the dB references - the instrument's, whichever core measures (a simulator swapped in, the 2ND
    /// read-out's core swapped to the main one).
    pub fn user_setup(&self) -> UserSetup {
        UserSetup {
            limits: self.limits(),
            continuity: self.continuity(),
            db_ref: self.db_ref(),
            dbm_ohm: self.dbm_ohm(),
        }
    }

    /// Takes over what another core held of the user's setup.
    pub fn set_user_setup(&mut self, u: UserSetup) {
        self.set_limits(u.limits);
        self.set_continuity(u.continuity);
        self.set_db_ref(u.db_ref);
        self.set_dbm_ohm(u.dbm_ohm);
    }

    /// The limit test: on, and its limits in the function's unit. The core judges every reading by it.
    pub fn limits(&self) -> Limits {
        self.snap.setup.limits
    }

    pub fn set_limits(&mut self, limits: Limits) {
        let _ = self.call(Command::Limits(limits));
    }

    /// The continuity threshold, ohms.
    pub fn set_continuity(&mut self, ohm: f64) {
        let _ = self.call(Command::Continuity(ohm));
    }

    /// dB's reference, a power in dBm (-120 to 120).
    pub fn set_db_ref(&mut self, dbm: f64) {
        let _ = self.call(Command::DbRef(dbm));
    }

    /// The reference resistance of dBm and dB (2 to 8000 ohm).
    pub fn set_dbm_ohm(&mut self, ohm: f64) {
        let _ = self.call(Command::DbmOhm(ohm));
    }

    /// Die probes - the front end's own temperature read between two readings - every `every`; none: none.
    pub fn set_die_every(&mut self, every: Option<Duration>) {
        let _ = self.call(Command::DieEvery(every.map(|d| d.as_nanos() as u64)));
    }

    /// One die probe, between the next two readings.
    pub fn probe_die_once(&mut self) {
        let _ = self.call(Command::DieOnce);
    }

    /// The simulated front end's die temperature (degrees C); `None`: no die sensor, as the simulator starts.
    #[cfg(test)]
    pub fn set_sim_die(&self, c: Option<f64>) -> Result<(), &'static str> {
        self.sim.as_ref().ok_or("the die temperature is only set on the simulated front end")?.set_die(c);
        Ok(())
    }

    /// Raw access to the front end, for hardware experiments.
    pub fn debug(&self, req: Debug) -> Result<DebugReply, FrontEndError> {
        self.core.debug(req)
    }

    /// The newest reading as the read-outs format it: its value through the calculation (the statistics'
    /// MIN/MAX/AVERAGE) and REL, labelled with the configuration it was taken in.
    pub fn reading(&self) -> Option<Reading> {
        let r = self.snap.last.filter(|r| self.is_fresh(r))?;
        let cfg = self.snap.config?;
        let f = cfg.function;
        let (unit, calculation) = match (self.snap.calc, cfg.quantity) {
            (_, Quantity::Db { .. }) => (Unit::None, Some("dB")),
            (_, Quantity::Dbm { .. }) => (Unit::None, Some("dBm")),
            (Calculation::Min, _) => (cfg.unit(), Some("MIN")),
            (Calculation::Max, _) => (cfg.unit(), Some("MAX")),
            (Calculation::Average, _) => (cfg.unit(), Some("AVERAGE")),
            _ if self.snap.rel => (cfg.unit(), Some("REL")),
            _ => (cfg.unit(), None),
        };
        let counter = matches!(f, Function::Freq | Function::Period);
        Some(Reading {
            raw: r.value,
            value: self.snap.shown,
            function: f,
            range: Range::Index(cfg.range),
            overload: r.status.intersects(Status::OVERLOAD | Status::SATURATED),
            status: r.status,
            unit,
            calculation,
            rel: self.snap.rel.then_some(self.snap.reference).flatten(),
            timestamp_ns: r.t_ns,
            duty_pct: r.aux.filter(|_| counter).map(f64::from),
            internal_temp_c: r.aux.filter(|_| f == Function::Sensor).map(f64::from),
            power: r.power,
            count: self.snap.count,
        })
    }
}

/// Raises the calling thread (the core's) to real-time priority, below the kernel's interrupt threads.
#[cfg(target_os = "linux")]
fn realtime() {
    fifo(40, "the measurement core");
}

/// Raises the calling thread, `what`, to real-time `priority`; says so when the system does not allow it (not root).
#[cfg(target_os = "linux")]
pub(super) fn fifo(priority: i32, what: &str) {
    // musl's sched_param has more fields than glibc's: start from zero, set the priority
    // SAFETY: sched_param is plain old data; all zero is a valid value of it
    let mut param: libc::sched_param = unsafe { std::mem::zeroed() };
    param.sched_priority = priority;
    // per thread: musl has no sched_setscheduler (it is ENOSYS there, Linux's call being per thread anyway)
    // SAFETY: pthread_self is the calling thread; `param` lives across the call
    let r = unsafe { libc::pthread_setschedparam(libc::pthread_self(), libc::SCHED_FIFO, &param) };
    if r != 0 {
        warn!("{what} runs at normal priority: {}", std::io::Error::from_raw_os_error(r));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(100);

    #[test]
    fn the_read_out_is_the_core_s_reading() {
        let mut m = CoreMeter::stepped(Profile::Ideal, 1.5);
        m.set_range(Range::Index(2)).unwrap();
        for _ in 0..3 {
            m.advance(FRAME);
        }
        m.refresh();
        let r = m.reading().unwrap();
        assert_eq!(
            (r.value, r.raw, r.function, r.range, r.overload),
            (1.5, 1.5, Function::Dcv, Range::Index(2), false)
        );
        assert_eq!(m.set_range(Range::Index(9)), Err("range index out of range for this function"));
        // REL: on zeroed on the reading; the reading stays, the read-out shows the difference
        assert_eq!(m.zero_db(), Err("SET 0 dB is for dB"));
        m.set_rel(true).unwrap();
        m.advance(FRAME);
        m.refresh();
        let r = m.reading().unwrap();
        assert_eq!((r.raw, r.value, r.calculation, r.rel), (1.5, 0.0, Some("REL"), Some(1.5)));
    }

    #[test]
    fn hold_and_single_are_the_core_s_trigger() {
        let mut m = CoreMeter::stepped(Profile::Ideal, 1.0);
        assert!(!m.is_holding());
        m.hold();
        assert!(m.is_holding());
        m.single();
        assert!(m.is_single() && !m.is_holding());
        m.advance(FRAME * 3);
        m.refresh();
        assert!(m.is_single() && m.is_holding(), "the single reading taken, it holds");
    }
}
