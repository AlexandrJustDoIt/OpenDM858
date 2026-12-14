// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The DM858 daemon's session: SCPI and panel commands on the measurement core, shared by the SCPI server, the
//! measurement printout and panel input.
//!
//! The core runs on a thread of its own, over the simulated front end on a PC or the HY3131 front end on the target
//! (Linux) when built with hardware support; tests run it on a virtual clock ([`SteppedCore`]).
//!
//! SCPI as meters have it: `READ?` stops the trigger model, arms it and returns the readings it takes - fresh ones,
//! taken after any configuration change and its settling; `INIT` arms it and `FETC?` returns what it took, or the
//! newest reading while the meter runs on its own, or -230 when there is none of the present configuration.
//! `TRIG:COUN` and `SAMP:COUN` count apart; `READ?` waiting for a bus trigger is -214. An overload reads 9.9E+37 by its
//! sign, a reading without a number 9.91E+37.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use opendm858_dmm::core::acquire::Setup;
use opendm858_dmm::core::config::FilterSpec;
use opendm858_dmm::core::format;
use opendm858_dmm::core::instrument::{Command, CommandError, Snapshot, Stepper};
use opendm858_dmm::core::limits::Limits;
use opendm858_dmm::core::math::{self, Calculation, Quantity};
use opendm858_dmm::core::memory::Memory;
use opendm858_dmm::core::reading::{Reading, Status};
use opendm858_dmm::core::runtime::{self, Core, SteppedCore};
use opendm858_dmm::core::timing::window_ns;
use opendm858_dmm::core::trigger::{self, Source, TriggerModel};
use opendm858_dmm::scpi::{self, CommandSet, Extreme, Request};
use opendm858_dmm::{scpi_number, Function, Range, Rate};
use opendm858_hal::dm858::frontend::WireFunction;
use opendm858_hal::dm858::range as hal_range;
use opendm858_hal::dm858::sim::{Profile, SimConverter, SimRemote};
use opendm858_hal::dm858::thermal::SocThermal;

#[cfg(target_os = "linux")]
use opendm858_hal::dm858::native::Native;
#[cfg(target_os = "linux")]
use opendm858_hal::dm858::stock_hw::{ActuationPolicy, Noop595, Shift595, StockFrontEnd, Sysfs595};

/// What the daemon answers to `*IDN?`. The serial and firmware strings are placeholders until a unit is probed.
pub const IDN: &str = "RIGOL TECHNOLOGIES,DM858,DM858000000000,0.1.0-oos";

/// The trigger model after `*RST`: one reading per `READ?`.
const SCPI_MODEL: TriggerModel = TriggerModel { source: Source::Immediate, count: Some(1), samples: 1, delay_ns: 0 };

/// A SCPI error: its code and text.
type Fail = (i32, String);

/// An execution error (the code the daemon has always used for them).
fn exec(text: impl Into<String>) -> Fail {
    (-222, text.into())
}

fn refused(e: CommandError) -> Fail {
    exec(match e {
        CommandError::NoReading => "no reading yet".to_string(),
        CommandError::NotAValue => "the reading is not a value: no reference taken".to_string(),
        CommandError::NotApplicable => "only in dB".to_string(),
        CommandError::FrontEnd(e) => e.to_string(),
    })
}

/// Shared daemon state.
pub struct Session {
    core: Arc<dyn Core>,
    /// the simulator's inputs, when it is simulated
    sim: Option<SimRemote>,
    /// what the hardware front end was opened with
    hw: Option<String>,
    pub command_set: CommandSet,
    /// The display is on by default; `DISP OFF` stops the measurement-loop printout.
    pub display: bool,
    pub beep: bool,
    /// The SoC temperature sensor for `SYST:TEMP?` (`None` where the kernel exposes no zone); replaceable in tests.
    pub thermal: Option<SocThermal>,
    /// `CALC:AVER[:STAT]`: the statistics queries answer only while it is on (the stock's rule; off at power-on).
    statistics: bool,
    digits: u8,
    /// the trigger model `READ?` and `INIT` arm
    model: TriggerModel,
    /// the first reading of the last `INIT` or `READ?`: what `FETC?` returns
    init_from: Option<u64>,
    /// readings before this one were taken in another configuration
    valid_from: u64,
    /// the last reading the printout showed
    printed: Option<u64>,
    errors: VecDeque<(i32, String)>,
}

impl Session {
    /// A session on a core already running.
    pub fn with_core(command_set: CommandSet, core: Arc<dyn Core>, sim: Option<SimRemote>, hw: Option<String>) -> Self {
        Self {
            core,
            sim,
            hw,
            command_set,
            display: true,
            beep: true,
            thermal: SocThermal::discover(),
            statistics: false,
            digits: format::DECIMALS,
            model: SCPI_MODEL,
            init_from: None,
            valid_from: 0,
            printed: None,
            errors: VecDeque::new(),
        }
    }

    fn simulator(profile: Profile, input: f64) -> SimConverter {
        let mut sim = SimConverter::new(profile, 1);
        if profile == Profile::Dm858 {
            sim.set_noise(1e-6);
        }
        for f in WireFunction::ALL {
            sim.set_input(f, input, 0);
        }
        sim
    }

    /// The simulated meter on a thread of its own, every input at `input`.
    pub fn simulated(command_set: CommandSet, profile: Profile, input: f64, setup: Setup) -> Result<Self, String> {
        let sim = Self::simulator(profile, input);
        let remote = sim.remote();
        let core = runtime::spawn(sim, setup, || {}, None).map_err(|e| e.to_string())?;
        Ok(Self::with_core(command_set, Arc::new(core), Some(remote), None))
    }

    /// The simulated meter on a virtual clock that moves only while a query waits: the same run every time.
    pub fn stepped(command_set: CommandSet, profile: Profile, input: f64) -> Self {
        let sim = Self::simulator(profile, input);
        let remote = sim.remote();
        let stepper = Stepper::new(sim, Setup::default(), Arc::new(Memory::new(1 << 16))).expect("the simulator");
        Self::with_core(command_set, Arc::new(SteppedCore::new(stepper)), Some(remote), None)
    }

    /// The HY3131 front end over SPI, on a thread of its own.
    #[cfg(target_os = "linux")]
    pub fn hardware(
        command_set: CommandSet,
        spi_path: &str,
        actuate_hy3131: bool,
        actuate_595: bool,
        setup: Setup,
    ) -> Result<Self, String> {
        let policy = ActuationPolicy { hy3131: actuate_hy3131, shift595: actuate_595 };
        let shift: Box<dyn Shift595> = if actuate_595 {
            match Sysfs595::new_default() {
                Ok(s) => Box::new(s),
                Err(e) => return Err(format!("cannot init 595 sysfs GPIO (PE8/9/10): {e}")),
            }
        } else {
            Box::new(Noop595::default())
        };
        let hw = StockFrontEnd::open_boxed(spi_path, shift, policy)
            .map_err(|e| format!("cannot open SPI {spi_path}: {e}"))?;
        let info = format!("HW {spi_path}, hy3131={actuate_hy3131}, 595={actuate_595}");
        let core = runtime::spawn(Native::new(hw), setup, || {}, None).map_err(|e| e.to_string())?;
        Ok(Self::with_core(command_set, Arc::new(core), None, Some(info)))
    }

    /// The instrument as it stands.
    #[cfg(test)]
    pub fn snapshot(&self) -> Snapshot {
        self.core.snapshot()
    }

    /// Executes one SCPI line and returns the answers of its queries, one string per query.
    pub fn execute_line(&mut self, line: &str) -> Vec<String> {
        let requests = match scpi::parse_line(self.command_set, line) {
            Ok(r) => r,
            Err(e) => {
                let code = e.code();
                self.push_error(code, &e.message);
                return vec![format!("{code},\"{}\"", escape(&e.message))];
            }
        };
        let mut out = Vec::new();
        for request in requests {
            let query = request.is_query();
            match self.execute(request) {
                Ok(Some(answer)) => out.push(answer),
                Ok(None) => {}
                Err((code, message)) => {
                    self.push_error(code, &message);
                    if query {
                        out.push(format!("{code},\"{}\"", escape(&message)));
                    }
                }
            }
        }
        out
    }

    fn call(&self, cmd: Command) -> Result<(), Fail> {
        self.core.call(cmd).map_err(refused)
    }

    /// REL on or off; on already, it stays as it is, its relative value too.
    fn set_rel(&self, on: bool) -> Result<(), Fail> {
        if self.core.snapshot().rel == on {
            return Ok(());
        }
        self.call(Command::Rel(on))
    }

    /// A command that changes what the readings are: what was taken before is stale for `FETC?`.
    fn configure(&mut self, cmd: Command) -> Result<(), Fail> {
        self.call(cmd)?;
        self.valid_from = self.core.memory().span().total;
        self.init_from = None;
        Ok(())
    }

    fn execute(&mut self, request: Request) -> Result<Option<String>, Fail> {
        let snap = self.core.snapshot();
        match request {
            Request::Identify => Ok(Some(IDN.into())),
            Request::Reset => self.reset().map(|_| None),
            Request::ClearStatus => {
                self.errors.clear();
                Ok(None)
            }
            Request::OperationComplete => Ok(Some("1".into())),
            Request::Error => {
                let (code, text) = self.errors.pop_front().unwrap_or((0, "No error".into()));
                Ok(Some(format!("{code},\"{}\"", escape(&text))))
            }

            Request::SetFunction(f) => self.configure(Command::Function(f)).map(|_| None),
            Request::GetFunction => Ok(Some(function_name(self.command_set, snap.setup.function))),
            Request::Configure(f, range) => {
                self.configure(Command::Function(f))?;
                if let Some(r) = range {
                    self.configure(Command::Range(r))?;
                }
                Ok(None)
            }
            Request::Measure { function, range } => {
                if let Some(f) = function {
                    self.configure(Command::Function(f))?;
                }
                if let Some(r) = range {
                    self.configure(Command::Range(r))?;
                }
                self.read()
            }

            Request::SetRange { function, range } => {
                if let Some(f) = function {
                    self.configure(Command::Function(f))?;
                }
                self.configure(Command::Range(range)).map(|_| None)
            }
            Request::SetRangeValue(value) => {
                let index = resolve_range(snap.setup.function, value).map_err(exec)?;
                self.configure(Command::Range(Range::Index(index))).map(|_| None)
            }
            Request::SetRangeExtreme(extreme) => {
                let f = snap.setup.function;
                let count = hal_range::range_count(f.wire());
                if count == 0 {
                    return Err(exec(format!("no range table for {}", f.name())));
                }
                let index = match extreme {
                    Extreme::Min => 0,
                    Extreme::Max => (count - 1) as u8,
                };
                self.configure(Command::Range(Range::Index(index))).map(|_| None)
            }
            Request::GetRange(_) => Ok(Some(match snap.setup.range {
                Range::Auto => "AUTO".into(),
                Range::Index(i) => {
                    let fs = hal_range::full_scale(snap.setup.function.wire(), i as i8);
                    if fs > 0.0 {
                        scpi_number(fs, format::DECIMALS)
                    } else {
                        i.to_string()
                    }
                }
            })),
            Request::SetAutoRange(on) => {
                // off keeps the range autorange found
                let range = if on { Range::Auto } else { Range::Index(snap.range) };
                self.configure(Command::Range(range)).map(|_| None)
            }
            Request::GetAutoRange => Ok(Some(bool_num(snap.setup.range == Range::Auto))),

            Request::SetRate(rate) => self.configure(Command::Rate(rate)).map(|_| None),
            Request::GetRate => Ok(Some(snap.setup.rate.name().to_string())),
            Request::SetDigits(digits) => {
                self.digits = digits;
                Ok(None)
            }
            Request::GetDigits => Ok(Some(self.digits.to_string())),
            Request::GetConfiguration => Ok(Some(configuration(&snap))),
            Request::GetNplc => Ok(Some(scpi_number(snap.setup.rate.nplc(), format::DECIMALS))),

            Request::SetTriggerSource(source) => {
                self.model.source = source;
                Ok(None)
            }
            Request::GetTriggerSource => Ok(Some(self.model.source.name().into())),
            Request::SetTriggerCount(count) => {
                if count == Some(0) {
                    return Err(exec("trigger count out of range (1..=100000 or INF)"));
                }
                self.model.count = count;
                Ok(None)
            }
            Request::GetTriggerCount => {
                Ok(Some(self.model.count.map_or_else(|| scpi_number(format::OVERLOAD, format::DECIMALS), |n| n.to_string())))
            }
            Request::SetTriggerDelay(s) => {
                self.model.delay_ns = (s * 1e9).round() as u64;
                Ok(None)
            }
            Request::GetTriggerDelay => Ok(Some(scpi_number(self.model.delay_ns as f64 * 1e-9, format::DECIMALS))),
            Request::SetSampleCount(n) => {
                if !(1..=100_000).contains(&n) {
                    return Err(exec("sample count out of range (1..=100000)"));
                }
                self.model.samples = n;
                Ok(None)
            }
            Request::GetSampleCount => Ok(Some(self.model.samples.to_string())),

            Request::Init => self.arm().map(|_| None),
            Request::Abort => self.call(Command::Abort).map(|_| None),
            Request::Read => self.read(),
            Request::Fetch => self.fetch(),
            Request::Trigger => self.call(Command::BusTrigger).map(|_| None),

            Request::SetCalculation { calc, rel } => {
                self.call(Command::Calc(calc))?;
                self.set_rel(rel).map(|_| None)
            }
            // the stock's list has REL among the calculations
            Request::GetCalculation => {
                Ok(Some(if snap.rel && snap.calc == Calculation::None { "REL" } else { snap.calc.name() }.into()))
            }
            Request::SetRel(on) => self.set_rel(on).map(|_| None),
            Request::GetRel => Ok(Some(bool_num(snap.rel))),
            Request::SetReference(reference) => self.call(Command::Reference(reference)).map(|_| None),
            Request::GetReference => Ok(Some(scpi_number(snap.reference.unwrap_or(0.0), format::DECIMALS))),
            Request::SetDbReference(dbm) => {
                if !(math::DB_REF_MIN..=math::DB_REF_MAX).contains(&dbm) {
                    return Err(exec("dB reference out of range (-120..=120 dBm)"));
                }
                self.call(Command::DbRef(dbm)).map(|_| None)
            }
            Request::GetDbReference => Ok(Some(scpi_number(snap.db_ref, format::DECIMALS))),
            Request::SetDbmReference(ohm) => {
                if !(math::DBM_OHM_MIN..=math::DBM_OHM_MAX).contains(&ohm) {
                    return Err(exec("dBm reference resistance out of range (2..=8000 ohm)"));
                }
                self.call(Command::DbmOhm(ohm)).map(|_| None)
            }
            Request::GetDbmReference => Ok(Some(scpi_number(snap.dbm_ohm, format::DECIMALS))),

            Request::SetStatistics(on) => {
                if on && snap.setup.range == Range::Auto {
                    return Err(exec("statistics are not available in auto range"));
                }
                // they count from switching on
                if on && !self.statistics {
                    self.call(Command::ClearStats)?;
                }
                self.statistics = on;
                Ok(None)
            }
            Request::GetStatistics => Ok(Some(bool_num(self.statistics))),
            Request::ClearStatistics => self.call(Command::ClearStats).map(|_| None),
            Request::StatisticsAll
            | Request::StatisticsAverage
            | Request::StatisticsCount
            | Request::StatisticsMaximum
            | Request::StatisticsMinimum
            | Request::StatisticsDeviation => {
                if !self.statistics {
                    return Err(exec("statistics are off: CALC:AVER ON"));
                }
                let st = snap.stats;
                let num = |x: f64| format::scpi_value(x, Status::NONE, format::DECIMALS);
                // of the readings as answered: through REL
                let rel = rel_of(&snap);
                Ok(Some(match request {
                    Request::StatisticsAll => {
                        let (mean, sdev) = (num(st.mean() - rel), num(st.sdev()));
                        format!("{mean},{sdev},{},{}", num(st.min() - rel), num(st.max() - rel))
                    }
                    Request::StatisticsAverage => num(st.mean() - rel),
                    Request::StatisticsCount => st.n().to_string(),
                    Request::StatisticsMaximum => num(st.max() - rel),
                    Request::StatisticsMinimum => num(st.min() - rel),
                    _ => num(st.sdev()),
                }))
            }

            Request::SetDisplay(on) => {
                self.display = on;
                Ok(None)
            }
            Request::GetDisplay => Ok(Some(bool_num(self.display))),
            Request::SetBeep(on) => {
                self.beep = on;
                Ok(None)
            }
            Request::GetBeep => Ok(Some(bool_num(self.beep))),

            Request::GetInternalTemp => match self.thermal.as_ref().and_then(|t| t.read_celsius()) {
                Some(c) => Ok(Some(scpi_number(c, 2))),
                None => Err(exec("no internal temperature sensor")),
            },
            Request::GetColdJunctionTemp => {
                match snap.last.and_then(|r| r.aux).filter(|_| snap.setup.function == Function::Sensor) {
                    Some(c) => Ok(Some(scpi_number(f64::from(c), 2))),
                    None => Err(exec("no cold-junction data (Sensor function only)")),
                }
            }
        }
    }

    /// `*RST`: the power-on settings, the readings and the statistics cleared, the meter running.
    fn reset(&mut self) -> Result<(), Fail> {
        for c in [
            Command::Abort,
            Command::Function(Function::Dcv),
            Command::Range(Range::Auto),
            Command::Rate(Rate::Medium),
            Command::Calc(Calculation::None),
            Command::Reference(None),
            Command::Filter(FilterSpec::default()),
            Command::Limits(Limits::default()),
            Command::Clear,
            Command::Run,
        ] {
            self.configure(c)?;
        }
        self.display = true;
        self.beep = true;
        self.statistics = false;
        self.digits = format::DECIMALS;
        self.model = SCPI_MODEL;
        self.errors.clear();
        Ok(())
    }

    /// Readings per arming of the model; `None` without an end.
    fn expected(&self) -> Option<usize> {
        Some(self.model.count? as usize * self.model.samples as usize)
    }

    /// Stops the model, arms it from the next reading on, and returns that reading's number.
    fn arm(&mut self) -> Result<u64, Fail> {
        self.call(Command::Abort)?;
        let from = self.core.memory().span().total;
        self.call(Command::Trigger(self.model))?;
        self.call(Command::Init)?;
        self.init_from = Some(from);
        Ok(from)
    }

    /// The longest `n` readings may take: three windows each, half a second for a counter gate's whole cycles, and
    /// time for a configure to settle.
    fn timeout(&self, n: usize) -> Duration {
        let rate = self.core.snapshot().setup.rate;
        let each = 3 * window_ns(rate) + 500_000_000;
        Duration::from_nanos(3_000_000_000 + self.model.delay_ns + n as u64 * each)
    }

    /// `n` readings from reading `from` on, waiting for them; fewer when the model stopped before.
    fn collect(&self, from: u64, n: usize) -> Result<Vec<Reading>, Fail> {
        let mem = self.core.memory();
        let timeout = self.timeout(n);
        let mut out = Vec::with_capacity(n);
        let mut next = from;
        loop {
            let span = mem.span();
            while next < span.total && out.len() < n {
                out.push(mem.get(next).ok_or_else(|| (-230, "readings overwritten before they were fetched".into()))?);
                next += 1;
            }
            if out.len() == n {
                return Ok(out);
            }
            if self.core.snapshot().trigger == trigger::State::Idle && mem.span().total == span.total {
                return if out.is_empty() {
                    Err((-230, "data stale: the trigger model took no reading".into()))
                } else {
                    Ok(out)
                };
            }
            if self.core.wait(next.checked_sub(1), timeout).is_none() {
                return Err((-230, "no reading within the timeout".into()));
            }
        }
    }

    /// `READ?`: a fresh set of readings of the model, then the meter runs on.
    fn read(&mut self) -> Result<Option<String>, Fail> {
        if self.model.source == Source::Bus {
            return Err((-214, "trigger deadlock: READ? would wait for a bus trigger".into()));
        }
        let n = self
            .expected()
            .ok_or_else(|| (-221, "settings conflict: READ? with an infinite trigger count".to_string()))?;
        let from = self.arm()?;
        let readings = self.collect(from, n);
        self.call(Command::Run)?;
        Ok(Some(self.answer(&readings?)))
    }

    /// `FETC?`: what the last arming took, or the newest reading while the meter runs on its own.
    fn fetch(&mut self) -> Result<Option<String>, Fail> {
        if let Some(from) = self.init_from {
            let n = self.expected().unwrap_or(1);
            return Ok(Some(self.answer(&self.collect(from, n)?)));
        }
        match self.core.snapshot().last.filter(|r| r.seq >= self.valid_from) {
            Some(r) => Ok(Some(self.answer(&[r]))),
            None => Err((-230, "data stale: no reading of the present configuration".into())),
        }
    }

    /// Readings as SCPI writes them: through REL, overloads and readings without a number as their codes.
    fn answer(&self, readings: &[Reading]) -> String {
        let rel = rel_of(&self.core.snapshot());
        readings.iter().map(|r| format::scpi_value(r.value - rel, r.status, self.digits)).collect::<Vec<_>>().join(",")
    }

    /// One look at the measurement for the printout: a line for a reading not shown yet, while the display is on.
    pub fn tick(&mut self) -> Option<String> {
        if !self.display {
            return None;
        }
        let snap = self.core.snapshot();
        let r = snap.last?;
        if self.printed.is_some_and(|p| r.seq <= p) {
            return None;
        }
        self.printed = Some(r.seq);
        Some(self.status_line(&snap, &r))
    }

    /// The line the daemon prints for a reading: function, value, range, rate, calculation.
    pub fn status_line(&self, snap: &Snapshot, r: &Reading) -> String {
        let s = snap.setup;
        let range = match s.range {
            Range::Auto => format!("auto #{}", snap.range),
            Range::Index(i) => format!("#{i}"),
        };
        let calc = match snap.calc {
            Calculation::None => String::new(),
            c => format!("  {}", c.name()),
        };
        format!("[{}] {:>14}  {range:>7}  {}{calc}", s.function.name(), display(snap, r), s.rate.name())
    }

    /// Applies a panel-style key/command from stdin. Returns a short status text for the user.
    pub fn panel_command(&mut self, line: &str) -> String {
        let line = line.trim();
        if line.is_empty() {
            return String::new();
        }
        let (cmd, arg) = match line.split_once(char::is_whitespace) {
            Some((c, a)) => (c, a.trim()),
            None => (line, ""),
        };
        let lower = cmd.to_ascii_lowercase();
        let snap = self.core.snapshot();
        let result: Result<Option<String>, Fail> = match lower.as_str() {
            "dcv" | "acv" | "dci" | "aci" | "ohm" | "ohm2" | "ohm4" | "cap" | "cont" | "diode" | "period"
            | "freq" | "sensor" | "2wr" | "4wr" | "temp" => match scpi::parse_function(cmd) {
                Ok(f) => self.configure(Command::Function(f)).map(|_| None),
                Err(e) => Err(exec(e.to_string())),
            },
            "range" => {
                let range = if arg.eq_ignore_ascii_case("auto") {
                    Ok(Range::Auto)
                } else {
                    arg.parse::<u8>().map(Range::Index).map_err(|_| exec("range expects an index or auto"))
                };
                range.and_then(|r| self.configure(Command::Range(r))).map(|_| None)
            }
            "auto" => {
                let next = if snap.setup.range == Range::Auto { Range::Index(snap.range) } else { Range::Auto };
                self.configure(Command::Range(next)).map(|_| None)
            }
            "rate" => match Rate::parse(arg) {
                Some(r) => self.configure(Command::Rate(r)).map(|_| None),
                None => Err(exec("rate expects S, M or F")),
            },
            "digits" => arg
                .parse::<u8>()
                .map(|d| {
                    self.digits = d.clamp(4, format::DECIMALS);
                    None
                })
                .map_err(|_| exec("digits expects a number")),
            "run" | "resume" => self.call(Command::Run).map(|_| None),
            "hold" => self.call(Command::Hold).map(|_| None),
            "single" => self.call(Command::Single(1)).map(|_| None),
            "rel" => self.set_rel(true).map(|_| None),
            "reloff" => self.set_rel(false).map(|_| None),
            "calc" => match Calculation::parse(arg) {
                Some(c) => self.call(Command::Calc(c)).map(|_| None),
                None => {
                    Err(exec(format!("calc expects one of NONE DB DBM MIN MAX AVERAGE (REL: rel, reloff); got {arg}")))
                }
            },
            "input" => match (arg.parse::<f64>(), self.sim.as_ref()) {
                (Ok(v), Some(sim)) => {
                    sim.set_input(snap.setup.function.wire(), v);
                    Ok(None)
                }
                (Err(_), _) => Err(exec("input expects a number")),
                (_, None) => Err(exec("input is only supported with the simulated front end")),
            },
            "display" => {
                self.display = !self.display;
                Ok(None)
            }
            "adraw" => Err(exec("raw AD bytes are not available while the measurement core owns the front end")),
            "hw" => Ok(Some(self.hw.clone().unwrap_or_else(|| "simulated front end".into()))),
            "help" => Ok(Some(
                "keys: dcv acv dci aci 2wr 4wr cap cont diode period freq sensor | \
                 range <n|auto> auto rate <S|M|F> digits <n> | run hold single | rel reloff calc <name> | \
                 input <value> display hw quit"
                    .into(),
            )),
            _ => Err(exec(format!("unknown panel command: {cmd}"))),
        };
        match result {
            Ok(Some(text)) => text,
            Ok(None) => String::new(),
            Err((_, e)) => format!("error: {e}"),
        }
    }

    fn push_error(&mut self, code: i32, text: &str) {
        if self.errors.len() >= 32 {
            self.errors.pop_front();
        }
        self.errors.push_back((code, text.to_string()));
    }
}

/// A reading as the printout shows it: through REL, with an SI prefix and its unit; OL, or --- without a number.
fn display(snap: &Snapshot, r: &Reading) -> String {
    if r.status.intersects(Status::OVERLOAD | Status::SATURATED) {
        return "OL".into();
    }
    let v = r.value - rel_of(snap);
    if !v.is_finite() {
        return "---".into();
    }
    let unit = match snap.setup.quantity {
        Quantity::Db { .. } => return format!("{v:.3} dB"),
        Quantity::Dbm { .. } => return format!("{v:.3} dBm"),
        Quantity::Measured => snap.setup.function.unit().symbol(),
    };
    const STEPS: [(f64, &str); 7] =
        [(1e9, "G"), (1e6, "M"), (1e3, "k"), (1.0, ""), (1e-3, "m"), (1e-6, "u"), (1e-9, "n")];
    let (scale, prefix) = STEPS.iter().copied().find(|&(s, _)| v.abs() >= s).unwrap_or((1e-12, "p"));
    let (scale, prefix) = if v == 0.0 { (1.0, "") } else { (scale, prefix) };
    format!("{:.5} {prefix}{unit}", v / scale)
}

/// Turns a range value into the index of the smallest range that covers it.
fn resolve_range(function: Function, value: f64) -> Result<u8, String> {
    let table = hal_range::table(function.wire())
        .ok_or_else(|| format!("no range table for {}", function.name()))?;
    let want = value.abs();
    if want <= 0.0 {
        return Err("range value must be positive".into());
    }
    table
        .iter()
        .position(|&fs| want <= fs)
        .map(|i| i as u8)
        .ok_or_else(|| format!("no range of {} covers {value}", function.name()))
}

/// `CONFigure?` as the stock answers it: the function by its 34401A name, the range in use and the resolution the
/// read-out shows there (the range's decade over 10^4 at 4.5 digits, 10^5 at 5.5): `VOLT 1.00000000E+01,1.00000000E-04`.
/// A function without a range answers with its name alone.
fn configuration(snap: &Snapshot) -> String {
    let f = snap.setup.function;
    let name = function_name(CommandSet::Agilent, f);
    let index = match snap.setup.range {
        Range::Index(i) => i,
        Range::Auto => snap.range,
    };
    let fs = hal_range::full_scale(f.wire(), index as i8);
    if fs <= 0.0 {
        return name;
    }
    let decade = 10f64.powf((fs.log10() - 1e-9).ceil());
    let digits = i32::from(snap.setup.rate.resolution_halves(f) / 2);
    format!(
        "{name} {},{}",
        scpi_number(fs, format::DECIMALS),
        scpi_number(decade / 10f64.powi(digits), format::DECIMALS)
    )
}

fn function_name(set: CommandSet, f: Function) -> String {
    match set {
        CommandSet::Rigol => f.name().into(),
        CommandSet::Agilent => match f {
            Function::Dcv => "VOLT",
            Function::Acv => "VOLT:AC",
            Function::Dci => "CURR",
            Function::Aci => "CURR:AC",
            Function::Ohm2 => "RES",
            Function::Ohm4 => "FRES",
            Function::Cap => "CAP",
            Function::Cont => "CONT",
            Function::Diode => "DIOD",
            Function::Period => "PER",
            Function::Freq => "FREQ",
            Function::Sensor => "TEMP",
        }
        .into(),
        CommandSet::Fluke => match f {
            Function::Dcv => "VDC",
            Function::Acv => "VAC",
            Function::Dci => "ADC",
            Function::Aci => "AAC",
            Function::Ohm2 => "OHM",
            Function::Ohm4 => "OHM4",
            Function::Cap => "CAP",
            Function::Cont => "CONT",
            Function::Diode => "DIOD",
            Function::Period => "PER",
            Function::Freq => "FREQ",
            Function::Sensor => "TEMP",
        }
        .into(),
    }
}

/// What REL takes from a reading: its relative value while REL is on.
fn rel_of(snap: &Snapshot) -> f64 {
    if snap.rel { snap.reference.unwrap_or(0.0) } else { 0.0 }
}

fn bool_num(b: bool) -> String {
    if b { "1" } else { "0" }.into()
}

/// SCPI strings are double-quoted; an embedded quote is doubled.
fn escape(s: &str) -> String {
    s.replace('"', "\"\"")
}

impl Default for Session {
    fn default() -> Self {
        Self::stepped(CommandSet::Rigol, Profile::Ideal, 1.234_567)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(s: &str) -> f64 {
        s.parse::<f64>().unwrap_or_else(|_| panic!("not a number: {s}"))
    }

    #[test]
    fn identify_and_reset() {
        let mut s = Session::default();
        assert_eq!(s.execute_line("*IDN?"), vec![IDN.to_string()]);
        assert_eq!(s.execute_line("*OPC?"), vec!["1".to_string()]);
        assert_eq!(s.execute_line("*CLS"), Vec::<String>::new());
        s.execute_line(":FUNC ACV;:SAMP:COUN 5");
        s.execute_line("*RST");
        assert_eq!(s.execute_line(":FUNC?;:SAMP:COUN?"), vec!["DCV".to_string(), "1".to_string()]);
    }

    #[test]
    fn internal_temperature_comes_from_the_soc_zone() {
        let root = std::env::temp_dir().join(format!("opendm858-session-temp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let zone = root.join("thermal_zone0");
        std::fs::create_dir_all(&zone).unwrap();
        std::fs::write(zone.join("type"), "cpu-thermal").unwrap();
        std::fs::write(zone.join("temp"), "42375").unwrap();
        let mut s = Session { thermal: SocThermal::discover_in(&root), ..Default::default() };
        assert_eq!(s.execute_line("SYST:TEMP?"), vec![scpi_number(42.375, 2)]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn temperatures_without_a_sensor_are_reported_as_errors() {
        let mut s = Session { thermal: None, ..Default::default() };
        assert_eq!(s.execute_line("SYST:TEMP?"), vec!["-222,\"no internal temperature sensor\"".to_string()]);
        // the cold junction only exists in the Sensor function's sequence
        assert_eq!(
            s.execute_line("SYST:TEMP:CJ?"),
            vec!["-222,\"no cold-junction data (Sensor function only)\"".to_string()]
        );
    }

    #[test]
    fn read_answers_a_reading() {
        let mut s = Session::default();
        let out = s.execute_line(":READ?");
        assert_eq!(out.len(), 1);
        assert_eq!(number(&out[0]), 1.234_567, "{}", out[0]);
    }

    #[test]
    fn read_after_a_function_change_is_a_settled_reading_of_it() {
        let mut s = Session::stepped(CommandSet::Rigol, Profile::Dm858, 1.0);
        s.sim.as_ref().unwrap().set_input(WireFunction::Ohm2, 470.0);
        assert!((number(&s.execute_line(":READ?")[0]) - 1.0).abs() < 1e-4);
        s.execute_line(":FUNC 2WR");
        let v = number(&s.execute_line(":READ?")[0]);
        assert!((v - 470.0).abs() < 0.01, "a settled ohms reading, not the volts before: {v}");
        assert_eq!(s.snapshot().config.unwrap().function, Function::Ohm2);
        // MEAS? the same, through its settling
        let v = number(&s.execute_line(":MEAS:VOLT:DC?")[0]);
        assert!((v - 1.0).abs() < 1e-4, "{v}");
    }

    #[test]
    fn init_and_fetch_take_samples_times_triggers() {
        let mut s = Session::default();
        s.execute_line(":SAMP:COUN 4;:TRIG:COUN 3");
        assert_eq!(s.execute_line(":SAMP:COUN?;:TRIG:COUN?"), vec!["4".to_string(), "3".to_string()]);
        s.execute_line(":INIT");
        let out = s.execute_line(":FETC?");
        assert_eq!(out[0].split(',').count(), 12, "{}", out[0]);
        // the readings were consecutive: one model, nothing between
        let mem = s.core.memory();
        let from = s.init_from.unwrap();
        let seqs: Vec<u64> = mem.range(from, from + 12).map(|r| r.seq).collect();
        assert_eq!(seqs, (from..from + 12).collect::<Vec<_>>());
        // READ? takes them afresh, and FETC? returns the same again
        let read = s.execute_line(":READ?");
        assert_eq!(read[0].split(',').count(), 12);
        assert_eq!(s.execute_line(":FETC?"), read);
    }

    #[test]
    fn fetch_without_data_of_the_configuration_is_stale() {
        let mut s = Session::default();
        s.execute_line(":FUNC ACV");
        let out = s.execute_line(":FETC?");
        assert!(out[0].starts_with("-230"), "{}", out[0]);
    }

    #[test]
    fn read_cannot_wait_for_a_bus_trigger_and_bus_triggers_go_through() {
        let mut s = Session::default();
        s.execute_line(":TRIG:SOUR BUS");
        assert!(s.execute_line(":READ?")[0].starts_with("-214"));
        s.execute_line(":SAMP:COUN 2;:INIT;*TRG");
        assert_eq!(s.execute_line(":FETC?")[0].split(',').count(), 2);
    }

    #[test]
    fn statistics_are_those_of_the_memory() {
        let mut s = Session::stepped(CommandSet::Rigol, Profile::Dm858, 1.0);
        s.execute_line(":RANG 10;:CALC:AVER ON;:SAMP:COUN 20;:READ?");
        let all: Vec<f64> = s.execute_line(":CALC:AVER:ALL?")[0].split(',').map(number).collect();
        let mem = s.core.memory();
        let span = mem.span();
        let mut again = opendm858_dmm::core::stats::Stats::default();
        for r in mem.range(span.first, span.total) {
            again.add(&r);
        }
        assert!(again.n() >= 20);
        let want = [again.mean(), again.sdev(), again.min(), again.max()];
        for (got, want) in all.iter().zip(want) {
            assert!((got - want).abs() <= want.abs() * 1e-7, "{all:?} vs {want}");
        }
        assert_eq!(number(&s.execute_line(":CALC:AVER:COUN?")[0]) as u64, again.n());
    }

    #[test]
    fn no_signal_is_no_data_and_an_overload_its_sign() {
        let mut s = Session::default();
        s.sim.as_ref().unwrap().set_input(WireFunction::Freq, 0.0);
        s.execute_line(":FUNC FREQ");
        assert_eq!(s.execute_line(":READ?"), vec!["9.91000000E+37".to_string()]);
        s.execute_line(":FUNC DCV;:RANG 1");
        s.sim.as_ref().unwrap().set_input(WireFunction::Dcv, -5.0);
        assert_eq!(s.execute_line(":READ?"), vec!["-9.90000000E+37".to_string()]);
        s.execute_line(":CALC:AVER OFF;:RANG 10;:CALC:AVER ON");
        assert_eq!(s.execute_line(":CALC:AVER:AVER?"), vec!["9.91000000E+37".to_string()], "no readings yet");
    }

    #[test]
    fn configuration_reads_as_the_stock_writes_it() {
        let mut s = Session::default();
        s.execute_line(":CONF:VOLT:DC 10;:RATE S");
        assert_eq!(s.execute_line(":CONF?"), vec!["VOLT 1.00000000E+01,1.00000000E-04".to_string()]);
        s.execute_line(":VOLT:DC:NPLC 0.4");
        assert_eq!(s.execute_line(":CONF?"), vec!["VOLT 1.00000000E+01,1.00000000E-03".to_string()]);
        assert_eq!(s.execute_line(":VOLT:DC:NPLC?"), vec!["4.00000000E-01".to_string()]);
        s.execute_line(":SENS:VOLT:DC:NPLC 20");
        assert_eq!(s.execute_line(":VOLT:NPLC?"), vec!["2.00000000E+01".to_string()]);
        s.execute_line(":CONF:CURR:AC 1");
        assert_eq!(s.execute_line(":CONF?"), vec!["CURR:AC 1.00000000E+00,1.00000000E-05".to_string()]);
        s.execute_line(":CONF:FRES 100");
        assert_eq!(s.execute_line(":CONF?"), vec!["FRES 1.00000000E+02,1.00000000E-03".to_string()]);
        s.execute_line(":CONF:CONT");
        assert_eq!(s.execute_line(":CONF?"), vec!["CONT".to_string()]);
        assert_eq!(s.execute_line(":SYST:ERR?"), vec!["0,\"No error\"".to_string()]);
    }

    #[test]
    fn function_and_range_round_trip() {
        let mut s = Session::default();
        s.execute_line(":FUNC ACV");
        assert_eq!(s.execute_line(":FUNC?"), vec!["ACV".to_string()]);
        s.execute_line(":RANG 10");
        assert_eq!(s.snapshot().setup.range, Range::Index(2));
        s.execute_line(":RANG:AUTO ON");
        assert_eq!(s.execute_line(":RANG?"), vec!["AUTO".to_string()]);
        assert_eq!(s.execute_line(":RANG:AUTO?"), vec!["1".to_string()]);
    }

    #[test]
    fn engineering_range_value_is_resolved() {
        let mut s = Session::default();
        s.execute_line(":RANG 0.5");
        assert_eq!(s.snapshot().setup.range, Range::Index(1));
        s.execute_line(":RANG 800");
        assert_eq!(s.snapshot().setup.range, Range::Index(4)); // 1000 V
    }

    #[test]
    fn function_qualified_range_switches_the_function() {
        let mut s = Session::default();
        s.execute_line(":FUNC ACV");
        s.execute_line(":VOLT:DC:RANG 0.5");
        assert_eq!(s.snapshot().setup.function, Function::Dcv);
        assert_eq!(s.snapshot().setup.range, Range::Index(1));
    }

    #[test]
    fn fluke_commands_reach_the_meter() {
        let mut s = Session::stepped(CommandSet::Fluke, Profile::Ideal, 2.5);
        s.execute_line("VDC");
        let r = s.execute_line("VAL?");
        assert!(r[0].starts_with("2.5"), "{}", r[0]);
    }

    #[test]
    fn the_polling_rate_goes_over_scpi() {
        let mut s = Session::default();
        assert_eq!(s.execute_line(":RATE?"), vec!["M".to_string()]);
        s.execute_line(":RATE F");
        assert_eq!(s.execute_line(":RATE?"), vec!["F".to_string()]);
        s.execute_line(":RATE SLOW");
        assert_eq!(s.execute_line(":RATE?"), vec!["S".to_string()]);
    }

    #[test]
    fn error_queue_and_bad_command() {
        let mut s = Session::default();
        // An unknown header is -113, a bad value of a known one is -224 (oos #516, IEEE 488.2).
        let out = s.execute_line(":NOPE");
        assert!(out[0].starts_with("-113"), "{}", out[0]);
        let out = s.execute_line(":DIG 2");
        assert!(out[0].starts_with("-224"), "{}", out[0]);
        let err = s.execute_line("SYST:ERR?");
        assert!(err[0].starts_with("-113,\""), "{}", err[0]);
        let err = s.execute_line("SYST:ERR?");
        assert!(err[0].starts_with("-224,\""), "{}", err[0]);
        let none = s.execute_line("SYST:ERR?");
        assert_eq!(none, vec!["0,\"No error\"".to_string()]);
    }

    #[test]
    fn rel_uses_last_reading() {
        let mut s = Session::default();
        s.sim.as_ref().unwrap().set_input(WireFunction::Dcv, 5.0);
        s.execute_line(":READ?");
        s.execute_line(":CALC:REL:STAT ON");
        assert_eq!(s.snapshot().reference, Some(5.0));
        s.execute_line(":CALC:FUNC REL");
        let out = s.execute_line(":READ?");
        assert_eq!(number(&out[0]), 0.0, "{}", out[0]);
        assert_eq!(s.execute_line(":CALC:REL:STAT?")[0], "1");
        assert_eq!(s.execute_line(":CALC:FUNC?")[0], "REL");
        // CALC:FUNC is the stock's one or the other; CALC:REL:STAT puts REL beside a calculation
        s.execute_line(":CALC:FUNC MAX");
        assert_eq!(s.execute_line(":CALC:REL:STAT?")[0], "0");
        s.execute_line(":CALC:REL:STAT ON");
        assert_eq!(s.execute_line(":CALC:REL:STAT?")[0], "1");
        assert_eq!(s.execute_line(":CALC:FUNC?")[0], "MAX");
        // a reference given with REL off is the one it goes on with
        s.execute_line(":CALC:REL:STAT OFF");
        s.execute_line(":CALC:REL:REF 1.25");
        s.execute_line(":CALC:REL:STAT ON");
        let out = s.execute_line(":READ?");
        assert!((number(&out[0]) - 3.75).abs() < 1e-9, "{}", out[0]);
        s.execute_line(":RANG 10;:CALC:AVER ON");
        s.execute_line(":READ?");
        let out = s.execute_line(":CALC:AVER:MAX?");
        assert!((number(&out[0]) - 3.75).abs() < 1e-9, "the statistics through REL: {}", out[0]);
    }

    /// The DM858's dB reference and dBm reference resistance: set, asked, refused out of range, and taken by dB.
    #[test]
    fn the_decibel_references_over_scpi() {
        let mut s = Session::default();
        s.execute_line(":CALC:SCAL:DB:REF 10");
        assert_eq!(number(&s.execute_line(":CALC:SCAL:DB:REF?")[0]), 10.0);
        s.execute_line(":CALC:SCAL:DBM:REF DEF");
        assert_eq!(number(&s.execute_line(":CALC:SCAL:DBM:REF?")[0]), 600.0);
        s.execute_line(":CALC:SCAL:DBM:REF 9000");
        assert!(s.execute_line(":SYST:ERR?")[0].starts_with("-222"), "out of range");
        assert_eq!(number(&s.execute_line(":CALC:SCAL:DBM:REF?")[0]), 600.0, "refused, kept");
        s.execute_line(":CALC:SCAL:DBM:REF 50");
        s.sim.as_ref().unwrap().set_input(WireFunction::Dcv, 1.0);
        s.execute_line(":CALC:FUNC DB");
        let out = s.execute_line(":READ?");
        assert!((number(&out[0]) - 3.010_299_956_639_812).abs() < 1e-4, "1 V at 50 ohm, against 10 dBm: {}", out[0]);
    }

    #[test]
    fn panel_keys_select_functions() {
        let mut s = Session::default();
        s.panel_command("4wr");
        assert_eq!(s.snapshot().setup.function, Function::Ohm4);
        s.panel_command("rate f");
        assert_eq!(s.snapshot().setup.rate, Rate::Fast);
        s.panel_command("range auto");
        assert_eq!(s.snapshot().setup.range, Range::Auto);
        s.panel_command("input 12.5");
        assert_eq!(number(&s.execute_line(":READ?")[0]), 12.5);
        assert!(s.panel_command("hold").is_empty());
        assert_eq!(s.panel_command("hw"), "simulated front end");
    }

    #[test]
    fn the_printout_shows_each_reading_once() {
        let mut s = Session::default();
        s.execute_line(":READ?");
        let line = s.tick().unwrap();
        assert!(line.starts_with("[DCV]") && line.contains("1.23457 V"), "{line}");
        assert_eq!(s.tick(), None);
    }
}
