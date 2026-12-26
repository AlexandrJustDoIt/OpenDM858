// Copyright (C) 2026 Julian Decker
// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The executor: the one parser every session's program messages go through, in the order they came, as on an
//! instrument with several interfaces.
//!
//! It never blocks. Its owner hands it what the transports received ([`Executor::input`]), calls
//! [`Executor::poll`] from its loop, and passes [`Executor::outputs`] back to the transports. A query that needs
//! readings (`READ?`, `FETCh?`, `DATA:REMove? ..,WAIT`) or the end of an operation (`*OPC?`, `*WAI`) parks its
//! message; later polls carry it on, and the messages behind it - every session's - wait, as behind a busy parser.
//! A device clear and a closed session reach the executor at once and end that session's work.
//!
//! Every message ends in one [`Output::Done`] - with its response, if it had queries that answered - so a transport
//! knows what is still running. A command error (-1xx) ends the message where it was found; an execution error ends
//! only its own unit. Errors go to the error queue of the session whose message caused them.
//!
//! The first message from a program takes the meter REMOTE: the panel is locked but for LOCAL. The program owns the
//! trigger system from its first measurement command on (CONF, INIT, READ?, MEASure?, ABORt, *RST): the meter's free
//! run stops and readings are taken when the program triggers them. LOCAL, or the last session leaving, gives the
//! meter back, running free.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use crate::core::instrument::{Command, CommandError, Snapshot};
use crate::core::reading::Status;
use crate::core::runtime::Core;
use crate::core::trigger::{Source, State as TriggerState};
use crate::settings::{Function, Rate};

use super::error::{code, esr, Error, Result};
use super::format;
use super::instrument::{Change, Instrument, RemoteMode, TempUnit};
use super::lex::{self, Unit};
use super::model::{self, Acquisition, Fingerprint, Language, Model};
use super::param::Args;
use super::status::{oper, ques, Conditions, Registers};
use super::tree::Table;

/// A session: one client connection - a socket, a VXI-11 link.
pub type SessionId = u64;

/// What a transport hands the executor for a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// A session began.
    Opened,
    /// A program message, its terminator taken off. `interrupted`: it came while the session's last response was
    /// still unread, which the transport dropped (-410, Query INTERRUPTED).
    Message {
        bytes: Vec<u8>,
        interrupted: bool,
    },
    /// A message too long for the input buffer (-223).
    Overflow,
    /// A bus trigger (VXI-11's device_trigger), in order with the messages.
    Trigger,
    /// Device clear: the session's work is dropped and the measurement aborted.
    Clear,
    /// VXI-11's device_remote and device_local.
    Remote,
    Local,
    /// The session read with nothing to read and nothing coming (-420, Query UNTERMINATED).
    Unterminated,
    /// The session ended.
    Closed,
}

/// What the executor hands a transport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// A message (or a trigger) is done; its response, terminator included, if it has one.
    Done { session: SessionId, response: Option<Vec<u8>> },
    /// A device clear is done.
    Cleared(SessionId),
}

/// What a command does.
#[derive(Debug)]
pub enum Reply {
    Done,
    Text(String),
    Bytes(Vec<u8>),
    /// The query answers later.
    Wait(Wait),
}

/// What a parked query waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// READ? and MEASure?: the acquisition it started, all of it.
    Read,
    /// FETCh?: the acquisition to end.
    Fetch,
    /// DATA:REMove? n,WAIT: n readings in the memory.
    Remove(u64),
    /// *OPC?: the operations to complete; it answers 1.
    OpcQuery,
    /// *WAI: the same, without an answer.
    Wai,
    /// SYSTem:TEMPerature?: a die probe newer than this one (none: any).
    Die(Option<u32>),
}

/// What a command handler works on.
pub struct Cx<'a> {
    pub m: &'a mut Model,
    pub inst: &'a mut dyn Instrument,
    /// The session's registers and error queue.
    pub regs: &'a mut Registers,
    pub session: SessionId,
    /// The message has answers waiting before this one (MAV for `*STB?`).
    pub answered: bool,
    /// What the executor is to do once the command is done.
    pub after: Vec<After>,
}

/// What a command asks of the executor, beyond its session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// LOCAL (`SYSTem:LOCal`).
    Local,
    /// REMOTE (`SYSTem:REMote`).
    Remote,
    /// Lockout (`SYSTem:RWLock`).
    Lockout,
}

/// A command's handler.
pub type Handler = Box<dyn Fn(&mut Cx<'_>, &Args<'_>) -> Result<Reply> + Send + Sync>;

/// A boxed handler.
pub fn h<F>(f: F) -> Option<Handler>
where
    F: Fn(&mut Cx<'_>, &Args<'_>) -> Result<Reply> + Send + Sync + 'static,
{
    Some(Box::new(f))
}

/// A core command's refusal as a SCPI error.
pub fn refused(e: CommandError) -> Error {
    match e {
        CommandError::NoReading => Error::with(code::DATA_STALE, "no reading yet"),
        CommandError::NotAValue => Error::with(code::EXECUTION, "the reading is not a value"),
        CommandError::NotApplicable => Error::new(code::SETTINGS_CONFLICT),
        CommandError::FrontEnd(e) => Error::with(code::HARDWARE, e.to_string()),
    }
}

impl Cx<'_> {
    pub fn core(&self) -> &dyn Core {
        self.inst.core()
    }

    pub fn snap(&self) -> Snapshot {
        self.inst.core().snapshot()
    }

    /// A core command.
    pub fn call(&self, cmd: Command) -> Result<()> {
        self.inst.core().call(cmd).map_err(refused)
    }

    /// A setting, through the meter's owner.
    pub fn apply(&mut self, c: Change) -> Result<()> {
        self.inst.apply(c)
    }

    /// An error that does not stop the command (a value clipped): queued at once.
    pub fn warn(&mut self, e: Option<Error>) {
        if let Some(e) = e {
            self.regs.push(e);
        }
    }

    pub fn function(&self) -> Function {
        self.snap().setup.function
    }

    /// The unit temperatures are read in (the core's).
    pub fn temp_unit(&self) -> TempUnit {
        self.snap().setup.temp_unit
    }

    /// The program takes the trigger system: the free run stops (the meter is REMOTE by now).
    pub fn own_trigger(&mut self) -> Result<()> {
        if !self.m.owns_trigger {
            self.m.owns_trigger = true;
            self.call(Command::Abort)?;
        }
        Ok(())
    }

    /// Stops the trigger model; an acquisition running ends where it is.
    pub fn abort(&mut self) -> Result<()> {
        self.call(Command::Abort)?;
        let total = self.core().memory().span().total;
        if let Some(a) = self.m.acq.as_mut() {
            if a.end.is_none() {
                a.end = Some(total);
            }
        }
        Ok(())
    }

    /// Arms the trigger model with the trigger settings: a new acquisition, the memory cleared.
    pub fn arm(&mut self) -> Result<()> {
        self.own_trigger()?;
        self.call(Command::Abort)?;
        let span = self.core().memory().span();
        self.call(Command::Trigger(self.m.trigger.model()))?;
        self.m.acq = Some(Acquisition {
            from: span.total,
            expected: self.m.trigger.expected(),
            end: None,
            generation: span.generation,
        });
        self.m.start = span.total;
        self.m.seen = span.total;
        self.m.armed_config = Some(Fingerprint::of(&self.snap()));
        // the statistics count from here (Keysight clears them at INIT, READ? and MEASure?)
        self.call(Command::ClearStats)?;
        self.call(Command::Init)
    }

    /// Selects a function with its own settings (range, rate, null), as a Truevolt does.
    pub fn select(&mut self, f: Function) -> Result<()> {
        let s = self.snap();
        if s.setup.function == f {
            return Ok(());
        }
        let own = *self.m.fun(f);
        self.apply(Change::Function(f))?;
        if own.range != crate::settings::Range::Auto {
            self.apply(Change::Range(own.range))?;
        }
        self.take_rate(f, own.rate)?;
        if own.null {
            self.apply(Change::Reference(if own.null_auto { None } else { Some(own.null_value) }))?;
            self.apply(Change::Rel(true))?;
        }
        Ok(())
    }

    /// The meter takes the rate of `f`, its present function: the counter's gate where the counter measures.
    pub fn take_rate(&mut self, f: Function, rate: Rate) -> Result<()> {
        if self.snap().setup.rate_in_force() == rate {
            return Ok(());
        }
        self.apply(match f {
            Function::Freq | Function::Period => Change::Gate(rate),
            _ => Change::Rate(rate),
        })
    }

    /// The readings of SCPI's memory from `lo` to `hi`, as answered.
    pub fn readings(&self, lo: u64, hi: u64) -> Result<Vec<f64>> {
        let s = self.snap();
        let mem = self.core().memory();
        (lo..hi)
            .map(|seq| {
                mem.get(seq)
                    .map(|r| model::answered(&s, &r))
                    .ok_or(Error::with(code::DATA_STALE, "readings overwritten"))
            })
            .collect()
    }

    /// Values as the data format writes them: ASCII numbers apart by commas, or a block of doubles.
    pub fn data(&self, values: &[f64]) -> Reply {
        if self.m.real {
            Reply::Bytes(format::real64(values, self.m.swapped))
        } else {
            Reply::Text(values.iter().map(|&v| format::nr3(v)).collect::<Vec<_>>().join(","))
        }
    }
}

enum Job {
    Message(Vec<u8>, bool),
    Overflow,
    Trigger,
}

struct Running {
    session: SessionId,
    units: Vec<Result<Unit>>,
    next: usize,
    responses: Vec<Vec<u8>>,
    wait: Option<(Wait, Instant)>,
}

/// Longest a parked query waits for the next reading before it gives up (-230): the core stalled.
const STALL: Duration = Duration::from_secs(60);

/// The executor.
pub struct Executor {
    truevolt: Table<Handler>,
    hp34401a: Table<Handler>,
    pub model: Model,
    sessions: BTreeMap<SessionId, Registers>,
    /// Sessions that have closed and not ended yet: what they sent before runs in its turn ([`Executor::end_closed`]).
    closed: BTreeSet<SessionId>,
    queue: VecDeque<(SessionId, Job)>,
    running: Option<Running>,
    outputs: Vec<Output>,
    mode: RemoteMode,
    /// The newest reading seen, and when: a parked query that sees none for [`STALL`] gives up.
    last_progress: (u64, Instant),
}

impl Executor {
    pub fn new(language: Language) -> Self {
        Self {
            truevolt: super::truevolt::table(),
            hp34401a: super::hp34401a::table(),
            model: Model { language, ..Model::default() },
            sessions: BTreeMap::new(),
            closed: BTreeSet::new(),
            queue: VecDeque::new(),
            running: None,
            outputs: Vec::new(),
            mode: RemoteMode::Local,
            last_progress: (0, Instant::now()),
        }
    }

    /// The language the next messages are read in.
    pub fn set_language(&mut self, l: Language) {
        self.model.language = l;
    }

    pub fn language(&self) -> Language {
        self.model.language
    }

    /// The table of a language: its commands, for the command reference and the tests.
    pub fn table(&self, l: Language) -> &Table<Handler> {
        match l {
            Language::Truevolt => &self.truevolt,
            Language::Hp34401a => &self.hp34401a,
        }
    }

    /// Who controls the meter.
    pub fn mode(&self) -> RemoteMode {
        self.mode
    }

    /// The sessions open.
    pub fn sessions(&self) -> usize {
        self.sessions.len()
    }

    /// A session's Status Byte, its message-available bit left to the transport.
    pub fn stb(&self, s: SessionId) -> u8 {
        self.sessions.get(&s).map_or(0, |r| r.stb(false))
    }

    /// Whether the executor has work: a message running or queued.
    pub fn busy(&self) -> bool {
        self.running.is_some() || !self.queue.is_empty()
    }

    /// What the transports are to send.
    pub fn outputs(&mut self) -> Vec<Output> {
        std::mem::take(&mut self.outputs)
    }

    fn regs(&mut self, s: SessionId) -> &mut Registers {
        self.sessions.entry(s).or_insert_with(Registers::powered_on)
    }

    /// What a transport received.
    pub fn input(&mut self, s: SessionId, input: Input, inst: &mut dyn Instrument) {
        match input {
            Input::Opened => {
                self.regs(s);
            }
            Input::Message { bytes, interrupted } => {
                self.regs(s);
                self.remote(inst);
                self.queue.push_back((s, Job::Message(bytes, interrupted)));
            }
            Input::Overflow => {
                self.regs(s);
                self.queue.push_back((s, Job::Overflow));
            }
            Input::Trigger => {
                self.regs(s);
                self.remote(inst);
                self.queue.push_back((s, Job::Trigger));
            }
            Input::Clear => {
                self.drop_work(s, inst);
                // a measurement in progress is aborted, the trigger system idle (Keysight's device clear)
                if self.model.pending() {
                    let _ = inst.core().call(Command::Abort);
                    let total = inst.core().memory().span().total;
                    if let Some(a) = self.model.acq.as_mut() {
                        a.end.get_or_insert(total);
                    }
                }
                self.outputs.push(Output::Cleared(s));
            }
            Input::Remote => {
                self.regs(s);
                self.remote(inst);
            }
            Input::Local => self.go_local(inst),
            Input::Unterminated => self.regs(s).push(Error::new(code::QUERY_UNTERMINATED)),
            Input::Closed => {
                self.closed.insert(s);
                self.end_closed(inst);
            }
        }
    }

    /// Ends the sessions that have closed and have nothing left to run. What a client sent whole before it went runs
    /// first (`echo "CONF:VOLT" | nc`), but a query of its that waits has nobody to answer and is dropped. Whether
    /// anything ended.
    fn end_closed(&mut self, inst: &mut dyn Instrument) -> bool {
        let waits = |r: &Running| r.wait.is_some() && self.closed.contains(&r.session);
        let dropped = self.running.as_ref().is_some_and(waits);
        if dropped {
            self.drop_running(inst);
        }
        let at_work = |s: SessionId| {
            self.running.as_ref().is_some_and(|r| r.session == s) || self.queue.iter().any(|(o, _)| *o == s)
        };
        let over: Vec<SessionId> = self.closed.iter().copied().filter(|&s| !at_work(s)).collect();
        for &s in &over {
            self.closed.remove(&s);
            self.model.opc.remove(&s);
            self.sessions.remove(&s);
            if self.model.lock.is_some_and(|(o, _)| o == s) {
                self.model.lock = None;
            }
            if self.sessions.is_empty() {
                self.go_local(inst);
            }
        }
        dropped || !over.is_empty()
    }

    /// Drops a session's queued and running work.
    fn drop_work(&mut self, s: SessionId, inst: &mut dyn Instrument) {
        self.queue.retain(|(o, _)| *o != s);
        if self.running.as_ref().is_some_and(|r| r.session == s) {
            self.drop_running(inst);
        }
        self.model.opc.remove(&s);
    }

    /// Drops the running message; a READ? it was waiting in is aborted.
    fn drop_running(&mut self, inst: &mut dyn Instrument) {
        if self.running.take().is_some_and(|r| matches!(r.wait, Some((Wait::Read, _)))) {
            let _ = inst.core().call(Command::Abort);
            let total = inst.core().memory().span().total;
            if let Some(a) = self.model.acq.as_mut() {
                a.end.get_or_insert(total);
            }
        }
    }

    /// The meter goes REMOTE (not out of a lockout).
    fn remote(&mut self, inst: &mut dyn Instrument) {
        if self.mode == RemoteMode::Local {
            self.mode = RemoteMode::Remote;
            inst.set_remote(self.mode);
        }
    }

    /// LOCAL from the panel: refused (false) while a program has locked it out.
    pub fn local(&mut self, inst: &mut dyn Instrument) -> bool {
        if self.mode == RemoteMode::Lockout {
            return false;
        }
        self.go_local(inst);
        true
    }

    fn go_local(&mut self, inst: &mut dyn Instrument) {
        if self.model.owns_trigger {
            // the acquisition ends where it is; the meter runs free again
            let total = inst.core().memory().span().total;
            if let Some(a) = self.model.acq.as_mut() {
                a.end.get_or_insert(total);
            }
            let _ = inst.core().call(Command::Run);
            self.model.owns_trigger = false;
        }
        if self.mode != RemoteMode::Local {
            self.mode = RemoteMode::Local;
            inst.set_remote(self.mode);
        }
    }

    /// Runs what can run: the status from the meter, a parked query, then the queue until a query parks.
    pub fn poll(&mut self, inst: &mut dyn Instrument) {
        self.sync(inst);
        loop {
            if let Some(r) = self.running.as_mut() {
                if let Some((w, since)) = r.wait {
                    let session = r.session;
                    match self.finish_wait(inst, session, w, since) {
                        None if self.end_closed(inst) => continue,
                        None => break,
                        Some(result) => {
                            let r = self.running.as_mut().expect("running");
                            r.wait = None;
                            match result {
                                Ok(Reply::Text(t)) => r.responses.push(t.into_bytes()),
                                Ok(Reply::Bytes(b)) => r.responses.push(b),
                                Ok(_) => {}
                                Err(e) => {
                                    let stop = e.is_command_error();
                                    self.regs(session).push(e);
                                    if stop {
                                        self.running.as_mut().expect("running").next = usize::MAX;
                                    }
                                }
                            }
                        }
                    }
                }
                if !self.step(inst) && !self.end_closed(inst) {
                    break;
                }
                continue;
            }
            self.end_closed(inst);
            let Some((s, job)) = self.queue.pop_front() else { break };
            self.sync(inst);
            match job {
                Job::Overflow => {
                    self.regs(s).push(Error::new(code::TOO_MUCH_DATA));
                    self.outputs.push(Output::Done { session: s, response: None });
                }
                Job::Trigger => {
                    if let Err(e) = bus_trigger(&mut self.model, inst) {
                        self.regs(s).push(e);
                    }
                    self.outputs.push(Output::Done { session: s, response: None });
                }
                Job::Message(bytes, interrupted) => {
                    if interrupted {
                        self.regs(s).push(Error::new(code::QUERY_INTERRUPTED));
                    }
                    let units: Vec<Result<Unit>> = lex::units(&bytes).collect();
                    self.running = Some(Running { session: s, units, next: 0, responses: Vec::new(), wait: None });
                }
            }
        }
        self.sync(inst);
    }

    /// Carries the running message on; false while it waits.
    fn step(&mut self, inst: &mut dyn Instrument) -> bool {
        let table = match self.model.language {
            Language::Truevolt => &self.truevolt,
            Language::Hp34401a => &self.hp34401a,
        };
        let r = self.running.as_mut().expect("running");
        let session = r.session;
        let regs = self.sessions.entry(session).or_insert_with(Registers::powered_on);
        while r.next < r.units.len() {
            let unit = std::mem::replace(&mut r.units[r.next], Err(Error::new(code::NO_ERROR)));
            r.next += 1;
            let unit = match unit {
                Ok(u) => u,
                Err(e) => {
                    regs.push(e);
                    break;
                }
            };
            let (handler, suffix) = match table.find(&unit.header, unit.query) {
                Ok(x) => x,
                Err(e) => {
                    regs.push(e);
                    break;
                }
            };
            let mut args = Args::new(&unit.params, unit.query);
            args.suffix = suffix;
            let mut cx = Cx {
                m: &mut self.model,
                inst: &mut *inst,
                regs: &mut *regs,
                session,
                answered: !r.responses.is_empty(),
                after: Vec::new(),
            };
            let result = handler(&mut cx, &args);
            let after = std::mem::take(&mut cx.after);
            for a in after {
                match a {
                    After::Local => {
                        if self.model.owns_trigger {
                            let total = inst.core().memory().span().total;
                            if let Some(acq) = self.model.acq.as_mut() {
                                acq.end.get_or_insert(total);
                            }
                            let _ = inst.core().call(Command::Run);
                            self.model.owns_trigger = false;
                        }
                        self.mode = RemoteMode::Local;
                        inst.set_remote(self.mode);
                    }
                    After::Remote => {
                        self.mode = RemoteMode::Remote;
                        inst.set_remote(self.mode);
                    }
                    After::Lockout => {
                        self.mode = RemoteMode::Lockout;
                        inst.set_remote(self.mode);
                    }
                }
            }
            match result {
                Ok(Reply::Done) => {}
                Ok(Reply::Text(t)) => r.responses.push(t.into_bytes()),
                Ok(Reply::Bytes(b)) => r.responses.push(b),
                Ok(Reply::Wait(w)) => {
                    r.wait = Some((w, Instant::now()));
                    return false;
                }
                Err(e) => {
                    let stop = e.is_command_error();
                    regs.push(e);
                    if stop {
                        break;
                    }
                }
            }
        }
        let r = self.running.take().expect("running");
        let response = (!r.responses.is_empty()).then(|| {
            let mut out = r.responses.join(&b';');
            out.push(b'\n');
            out
        });
        self.outputs.push(Output::Done { session, response });
        true
    }

    /// A parked query: its reply when it is over, `None` while it waits.
    fn finish_wait(
        &mut self,
        inst: &mut dyn Instrument,
        s: SessionId,
        w: Wait,
        since: Instant,
    ) -> Option<Result<Reply>> {
        let snap = inst.core().snapshot();
        let span = inst.core().memory().span();
        if let Some(f) = snap.fault {
            return Some(Err(Error::with(code::HARDWARE, f.to_string())));
        }
        let waiting_on_bus =
            self.model.pending() && snap.trigger == TriggerState::Waiting && self.model.trigger.source == Source::Bus;
        let stalled = self.last_progress.1.elapsed() > STALL && since.elapsed() > STALL;
        let regs = self.sessions.entry(s).or_insert_with(Registers::powered_on);
        let cx = Cx { m: &mut self.model, inst, regs, session: s, answered: false, after: Vec::new() };
        match w {
            Wait::Read | Wait::Fetch => {
                let Some(acq) = cx.m.acq else {
                    return Some(Err(Error::new(code::DATA_STALE)));
                };
                if !acq.done() {
                    if waiting_on_bus {
                        return Some(Err(Error::new(code::TRIGGER_DEADLOCK)));
                    }
                    if stalled {
                        return Some(Err(Error::with(code::DATA_STALE, "no reading")));
                    }
                    return None;
                }
                let (lo, hi, _) = cx.m.window(span);
                if w == Wait::Read && acq.short() {
                    return Some(Err(Error::with(code::DATA_STALE, "the measurement was aborted")));
                }
                if lo == hi {
                    return Some(Err(Error::new(code::DATA_STALE)));
                }
                Some(cx.readings(lo, hi).map(|v| cx.data(&v)))
            }
            Wait::Remove(n) => {
                let (lo, hi, _) = cx.m.window(span);
                if hi - lo >= n {
                    let v = cx.readings(lo, lo + n);
                    cx.m.start = lo + n;
                    return Some(v.map(|v| cx.data(&v)));
                }
                if cx.m.acq.is_none_or(|a| a.done()) {
                    return Some(Err(Error::with(code::DATA_OUT_OF_RANGE, "fewer readings than asked")));
                }
                if waiting_on_bus {
                    return Some(Err(Error::new(code::TRIGGER_DEADLOCK)));
                }
                if stalled {
                    return Some(Err(Error::with(code::DATA_STALE, "no reading")));
                }
                None
            }
            Wait::Die(before) => {
                if let Some(d) = snap.die.filter(|d| before.is_none_or(|b| d.seq != b)) {
                    return Some(Ok(Reply::Text(format::nr3(d.celsius))));
                }
                // the probe comes between two readings: none come while the trigger system idles
                if snap.trigger == TriggerState::Idle || since.elapsed() > Duration::from_secs(5) {
                    return Some(Err(Error::with(
                        code::DATA_STALE,
                        "no chip temperature: the meter takes no readings",
                    )));
                }
                None
            }
            Wait::OpcQuery | Wait::Wai => {
                if cx.m.pending() {
                    if waiting_on_bus {
                        return Some(Err(Error::new(code::TRIGGER_DEADLOCK)));
                    }
                    if stalled {
                        return Some(Err(Error::with(code::DATA_STALE, "no reading")));
                    }
                    return None;
                }
                Some(Ok(if w == Wait::OpcQuery { Reply::Text("1".into()) } else { Reply::Done }))
            }
        }
    }

    /// The status from the meter: the acquisition's end, the conditions and their events, *OPC.
    fn sync(&mut self, inst: &mut dyn Instrument) {
        let snap = inst.core().snapshot();
        let mem = inst.core().memory();
        let span = mem.span();
        self.model.sync(&snap);
        if span.total != self.last_progress.0 {
            self.last_progress = (span.total, Instant::now());
        }
        // the acquisition is done when the trigger model is idle again, or it took all it was to take
        if let Some(a) = self.model.acq.as_mut() {
            if a.end.is_none() {
                let target = a.expected.map(|e| a.from + e);
                if span.generation != a.generation {
                    a.end = Some(a.from);
                } else if target.is_some_and(|t| span.total >= t) {
                    a.end = target;
                } else if snap.trigger == TriggerState::Idle {
                    a.end = Some(span.total);
                }
            }
        }
        // RANGe:AUTO ONCE: fixed where autorange is, once it read after the command
        if let Some(after) = self.model.range_once {
            if snap.last.is_some_and(|r| r.seq > after) {
                self.model.range_once = None;
                let _ = inst.apply(Change::Range(crate::settings::Range::Index(snap.range)));
            }
        }
        let mut events = Conditions::default();
        // the overloads among the acquisition's new readings (events only, as on a Truevolt)
        if self.model.acq.is_some() {
            let (lo, hi, _) = self.model.window(span);
            let from = self.model.seen.max(lo).max(hi.saturating_sub(4096));
            for seq in from..hi {
                if let Some(r) = mem.get(seq) {
                    if r.status.intersects(Status::OVERLOAD | Status::SATURATED) {
                        events.ques |= overload_bit(snap.setup.function);
                    }
                }
            }
            self.model.seen = self.model.seen.max(hi);
        }
        let mut now = Conditions::default();
        let (_, _, lost) = self.model.window(span);
        if lost {
            now.ques |= ques::MEMORY_OVERFLOW;
        }
        now.oper |= trigger_conditions(&self.model, &snap, span);
        if self.model.armed_config.is_some_and(|c| c != Fingerprint::of(&snap)) {
            now.oper |= oper::CONFIG_CHANGE;
        }
        if self.model.lock.is_some() {
            now.oper |= oper::LOCKED;
        }
        if self.sessions.values().any(|r| r.error_count() > 0) {
            now.oper |= oper::GLOBAL_ERROR;
        }
        match snap.verdict {
            Some(crate::core::limits::Verdict::Low) => now.ques |= ques::LOWER_LIMIT_FAILED,
            Some(crate::core::limits::Verdict::High) => now.ques |= ques::UPPER_LIMIT_FAILED,
            _ => {}
        }
        let rose = self.model.conditions.update(now, events);
        if rose != Conditions::default() {
            for r in self.sessions.values_mut() {
                r.latch(rose.oper, rose.ques);
            }
        }
        // *OPC: the operation-complete bit once nothing is pending
        if !self.model.pending() && !self.model.opc.is_empty() {
            for s in std::mem::take(&mut self.model.opc) {
                if let Some(r) = self.sessions.get_mut(&s) {
                    r.esr |= esr::OPC;
                }
            }
        }
    }

    /// The instrument's conditions now (`STATus:...:CONDition?`).
    pub fn conditions(&self) -> Conditions {
        self.model.conditions
    }
}

/// The operation condition bits the trigger system and the memory give now: measuring, waiting for a trigger, the
/// memory threshold.
pub fn trigger_conditions(m: &Model, snap: &Snapshot, span: crate::core::memory::Span) -> u16 {
    let mut c = 0;
    let (lo, hi, _) = m.window(span);
    if m.acq.is_some() && hi - lo >= m.threshold {
        c |= oper::MEMORY_THRESHOLD;
    }
    if m.pending() {
        match snap.trigger {
            TriggerState::Waiting => c |= oper::WAITING_FOR_TRIGGER,
            TriggerState::Sampling { .. } => c |= oper::MEASURING,
            TriggerState::Idle => {}
        }
    }
    c
}

/// The overload event a function's readings set.
fn overload_bit(f: Function) -> u16 {
    match f {
        Function::Dcv | Function::Acv | Function::Diode => ques::VOLTAGE_OVERLOAD,
        Function::Dci | Function::Aci => ques::CURRENT_OVERLOAD,
        Function::Ohm2 | Function::Ohm4 | Function::Cont => ques::RESISTANCE_OVERLOAD,
        Function::Cap => ques::CAPACITANCE_OVERLOAD,
        Function::Freq | Function::Period => ques::FREQUENCY_OVERLOAD,
        Function::Sensor => ques::TEMPERATURE_OVERLOAD,
        // the range is the amps'
        Function::DcPower | Function::AcPower => ques::CURRENT_OVERLOAD,
    }
}

/// A bus trigger (`*TRG`, VXI-11's device_trigger): taken while the trigger model waits for one.
pub fn bus_trigger(m: &mut Model, inst: &mut dyn Instrument) -> Result<()> {
    if m.trigger.source != Source::Bus {
        return Err(Error::with(code::TRIGGER_IGNORED, "*TRG when TRIG:SOUR BUS not selected"));
    }
    if !m.pending() || inst.core().snapshot().trigger != TriggerState::Waiting {
        return Err(Error::new(code::TRIGGER_IGNORED));
    }
    inst.core().call(Command::BusTrigger).map_err(refused)
}
