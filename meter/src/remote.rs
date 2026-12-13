// SPDX-License-Identifier: GPL-2.0-or-later

//! SCPI for remote control: the HP/Agilent 34401A command set (with DM858 extensions), one engine
//! for every transport - VXI-11 (`vxi11.rs`) and the raw socket on port 5025 speak the same
//! language and share one error queue and one status, as on an instrument.
//!
//! The transports run in their own threads and hand each program message to the main loop
//! ([`Msg`]); [`Scpi::poll`] executes it against the app (the same meter the screen shows) and
//! replies. A query that needs readings - `READ?`, `MEASure?`, `FETCh?` - does not block: its job
//! waits over the next loop iterations for fresh readings (the raw ones, before the display
//! smoothing), so the screen keeps running.
//!
//! The command reference (also on the web page): `web/scpi.html`.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use opendm858_dmm::{Calculation, Function, Range, Rate, Reading};
use opendm858_hal::dm858::range as hw_range;

use crate::app::{Action, App, RemoteMode};

/// What a transport hands to the main loop.
pub enum Msg {
    /// A program message; the reply is the answer text (empty when there is none).
    Line { text: String, reply: Sender<String> },
    /// VXI-11 device_remote / device_local / device_lock.
    Remote,
    Local,
    Lock(bool),
    /// VXI-11 device_trigger (= *TRG); the reply is empty or an error text.
    Trigger { reply: Sender<String> },
    /// VXI-11 device_clear: drops what is queued and running.
    Clear,
}

/// What the transports read without the main loop: the status byte (MAV they add themselves).
pub struct Shared {
    pub stb: AtomicU8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrigSrc {
    Imm,
    Bus,
    Ext,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CalcFunc {
    Null,
    Db,
    Dbm,
    Aver,
    Lim,
}

impl CalcFunc {
    const fn name(self) -> &'static str {
        match self {
            Self::Null => "NULL",
            Self::Db => "DB",
            Self::Dbm => "DBM",
            Self::Aver => "AVER",
            Self::Lim => "LIM",
        }
    }
}

/// An INITiate acquisition (into reading memory, for FETCh?).
struct Acq {
    n: usize,
    got: Vec<f64>,
    waiting_bus: bool,
    deadline: Instant,
}

/// The instrument state of SCPI that the meter itself does not keep.
struct State {
    errors: VecDeque<(i32, String)>,
    esr: u8,
    ese: u8,
    sre: u8,
    trig_src: TrigSrc,
    trig_count: u32,
    samp_count: u32,
    trig_delay: Option<f64>,
    imp_auto: bool,
    zero_auto: bool,
    display_on: bool,
    calc_func: CalcFunc,
    calc_on: bool,
    db_ref_dbm: f64,
    det_band: f64,
    aperture: f64,
    acq: Option<Acq>,
    memory: Vec<f64>,
    fn_range: HashMap<Function, Range>,
}

impl State {
    fn new() -> Self {
        Self {
            errors: VecDeque::new(),
            esr: 0,
            ese: 0,
            sre: 0,
            trig_src: TrigSrc::Imm,
            trig_count: 1,
            samp_count: 1,
            trig_delay: None,
            imp_auto: false,
            zero_auto: true,
            display_on: true,
            calc_func: CalcFunc::Null,
            calc_on: false,
            db_ref_dbm: 0.0,
            det_band: 20.0,
            aperture: 0.1,
            acq: None,
            memory: Vec::new(),
            fn_range: HashMap::new(),
        }
    }
}

/// One program message unit: `VOLT:DC:RANG 10` -> header ["VOLT","DC","RANG"], params ["10"].
#[derive(Clone, Debug)]
struct Unit {
    common: bool,
    absolute: bool,
    hdr: Vec<String>,
    query: bool,
    params: Vec<String>,
}

/// A wait for readings.
enum WaitKind {
    /// READ?, MEASure?: `n` fresh readings.
    Read,
    /// FETCh?: the INITiate acquisition to finish.
    Fetch,
}

struct Wait {
    kind: WaitKind,
    n: usize,
    got: Vec<f64>,
    deadline: Instant,
}

struct Running {
    units: Vec<Unit>,
    next: usize,
    prefix: Vec<String>,
    answers: Vec<String>,
    reply: Sender<String>,
    wait: Option<Wait>,
}

enum Out {
    Done(Option<String>),
    Wait(Wait),
}

/// An error of the 34401A's list: code and text.
type Err = (i32, &'static str);

const E_SYNTAX: Err = (-102, "Syntax error");
const E_PARAM_NOT_ALLOWED: Err = (-108, "Parameter not allowed");
const E_MISSING: Err = (-109, "Missing parameter");
const E_UNDEFINED: Err = (-113, "Undefined header");
const E_DATA_TYPE: Err = (-104, "Data type error");
const E_TRIGGER_IGNORED: Err = (-211, "Trigger ignored");
const E_INIT_IGNORED: Err = (-213, "Init ignored");
const E_DEADLOCK: Err = (-214, "Trigger deadlock");
const E_CONFLICT: Err = (-221, "Settings conflict");
const E_RANGE: Err = (-222, "Data out of range");
const E_ILLEGAL: Err = (-224, "Illegal parameter value");
const E_STALE: Err = (-230, "Data stale");
const E_NO_READING: Err = (-240, "Hardware error; no reading");
const E_OVERFLOW: Err = (-350, "Queue overflow");

/// The SCPI engine on the main loop.
/// A queued piece of work: program messages and VXI-11 triggers run in the order they came.
enum Job {
    Line(String, Sender<String>),
    Trigger(Sender<String>),
}

pub struct Scpi {
    rx: Receiver<Msg>,
    pub shared: Arc<Shared>,
    jobs: VecDeque<Job>,
    cur: Option<Running>,
    st: State,
    seen: u64,
}

impl Scpi {
    pub fn new(rx: Receiver<Msg>, shared: Arc<Shared>) -> Self {
        Self { rx, shared, jobs: VecDeque::new(), cur: None, st: State::new(), seen: 0 }
    }

    /// Runs what the clients sent (call once per main-loop iteration, after the measurement).
    pub fn poll(&mut self, app: &mut App) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Line { text, reply } => {
                    app.go_remote(false);
                    self.jobs.push_back(Job::Line(text, reply));
                }
                Msg::Remote => app.go_remote(false),
                Msg::Local => {
                    app.release_remote();
                    app.remote_text = None;
                }
                Msg::Lock(on) => {
                    if on {
                        app.go_remote(true);
                    } else if app.remote == RemoteMode::Lockout {
                        app.remote = RemoteMode::Remote;
                    }
                }
                // in order with the messages: an INIT written just before must arm first
                Msg::Trigger { reply } => self.jobs.push_back(Job::Trigger(reply)),
                Msg::Clear => {
                    self.jobs.clear();
                    if let Some(c) = self.cur.take() {
                        let _ = c.reply.send(String::new());
                    }
                    self.st.acq = None;
                }
            }
        }
        // the readings that arrived since the last call
        let fresh: Vec<f64> = app.raw_log.iter().filter(|(s, _)| *s > self.seen).map(|(_, r)| reading_value(r)).collect();
        self.seen = app.raw_seq;
        if let Some(acq) = self.st.acq.as_mut() {
            if !acq.waiting_bus {
                for &v in &fresh {
                    if acq.got.len() < acq.n {
                        acq.got.push(v);
                    }
                }
            }
            if acq.got.len() >= acq.n {
                self.st.memory = std::mem::take(&mut acq.got);
                self.st.acq = None;
            } else if Instant::now() > acq.deadline {
                self.st.acq = None;
                self.error(E_NO_READING);
            }
        }
        if let Some(Running { wait: Some(w), .. }) = self.cur.as_mut() {
            if matches!(w.kind, WaitKind::Read) {
                for &v in &fresh {
                    if w.got.len() < w.n {
                        w.got.push(v);
                    }
                }
            }
        }
        // run: the waiting job first, then the next ones, until one waits
        loop {
            if self.cur.is_none() {
                let (text, reply) = match self.jobs.pop_front() {
                    None => break,
                    Some(Job::Trigger(reply)) => {
                        let r = match self.bus_trigger() {
                            Ok(()) => String::new(),
                            Err(e) => {
                                self.error(e);
                                format!("{},\"{}\"", e.0, e.1)
                            }
                        };
                        self.update_stb();
                        let _ = reply.send(r);
                        continue;
                    }
                    Some(Job::Line(text, reply)) => (text, reply),
                };
                match parse_message(&text) {
                    Ok(units) => {
                        self.cur = Some(Running { units, next: 0, prefix: Vec::new(), answers: Vec::new(), reply, wait: None })
                    }
                    Err(e) => {
                        self.error(e);
                        self.update_stb();
                        let _ = reply.send(String::new());
                        continue;
                    }
                }
            }
            if !self.step(app) {
                break; // waiting for readings
            }
        }
        self.update_stb();
    }

    /// Advances the running job; false while it waits for readings.
    fn step(&mut self, app: &mut App) -> bool {
        let mut cur = self.cur.take().expect("a running job");
        if let Some(w) = cur.wait.take() {
            match self.finish_wait(app, w) {
                Ok(Some(answer)) => cur.answers.push(answer),
                Ok(None) => {}
                Err(Some(w)) => {
                    cur.wait = Some(w);
                    self.cur = Some(cur);
                    return false;
                }
                Err(None) => {} // failed: the error is queued, the message goes on
            }
        }
        while cur.next < cur.units.len() {
            let mut u = cur.units[cur.next].clone();
            cur.next += 1;
            if !u.common && !u.absolute && !cur.prefix.is_empty() {
                let mut with = cur.prefix.clone();
                with.extend(u.hdr.iter().cloned());
                let relative = Unit { hdr: with, ..u.clone() };
                if is_known(&relative) {
                    u = relative;
                }
            }
            if !u.common && u.hdr.len() > 1 {
                cur.prefix = u.hdr[..u.hdr.len() - 1].to_vec();
            }
            match self.exec(app, &u) {
                Ok(Out::Done(Some(a))) => cur.answers.push(a),
                Ok(Out::Done(None)) => {}
                Ok(Out::Wait(w)) => {
                    cur.wait = Some(w);
                    self.cur = Some(cur);
                    return false;
                }
                Err(e) => self.error(e),
            }
        }
        // the status first: a client that reads the status byte after the reply sees this message's effect
        self.update_stb();
        let _ = cur.reply.send(cur.answers.join(";"));
        true
    }

    /// A wait that may be over: Ok(answer) done, Err(Some) still waiting, Err(None) failed.
    fn finish_wait(&mut self, _app: &mut App, w: Wait) -> Result<Option<String>, Option<Wait>> {
        match w.kind {
            WaitKind::Read => {
                if w.got.len() >= w.n {
                    self.st.memory = w.got.clone();
                    return Ok(Some(join_readings(&w.got)));
                }
            }
            WaitKind::Fetch => {
                if self.st.acq.is_none() {
                    if self.st.memory.is_empty() {
                        self.error(E_STALE);
                        return Err(None);
                    }
                    return Ok(Some(join_readings(&self.st.memory)));
                }
            }
        }
        if Instant::now() > w.deadline {
            self.error(E_NO_READING);
            return Err(None);
        }
        Err(Some(w))
    }

    fn error(&mut self, e: Err) {
        self.push_error(e.0, e.1.to_string());
    }

    fn push_error(&mut self, code: i32, text: String) {
        self.st.esr |= match code {
            -199..=-100 => 0x20,
            -299..=-200 => 0x10,
            -399..=-300 => 0x08,
            -499..=-400 => 0x04,
            _ => 0x08,
        };
        if self.st.errors.len() >= 20 {
            self.st.errors.pop_back();
            self.st.errors.push_back((E_OVERFLOW.0, E_OVERFLOW.1.into()));
        } else {
            self.st.errors.push_back((code, text));
        }
    }

    fn update_stb(&self) {
        let mut stb = 0u8;
        if !self.st.errors.is_empty() {
            stb |= 0x04;
        }
        if self.st.esr & self.st.ese != 0 {
            stb |= 0x20;
        }
        if stb & self.st.sre & 0xBF != 0 {
            stb |= 0x40;
        }
        self.shared.stb.store(stb, Ordering::Relaxed);
    }

    fn bus_trigger(&mut self) -> Result<(), Err> {
        match self.st.acq.as_mut() {
            Some(a) if a.waiting_bus => {
                a.waiting_bus = false;
                Ok(())
            }
            _ => Err(E_TRIGGER_IGNORED),
        }
    }

    fn readings_needed(&self) -> usize {
        (self.st.trig_count as usize * self.st.samp_count as usize).max(1)
    }

    /// How long a measurement of `n` readings may take before it counts as failed.
    fn deadline(&self, n: usize) -> Instant {
        Instant::now() + Duration::from_secs(10) + Duration::from_millis(600 * n as u64).min(Duration::from_secs(600))
    }

    /// The meter runs (a front-panel HOLD would starve a remote measurement).
    fn run_meter(app: &mut App) {
        if app.meter.is_holding() {
            app.run_remote(Action::Run);
        }
    }

    // ------------------------------------------------------------------ the commands

    fn exec(&mut self, app: &mut App, u: &Unit) -> Result<Out, Err> {
        if u.common {
            return self.exec_common(app, u);
        }
        let h = &u.hdr;
        let q = u.query;
        let p = &u.params;
        let m = |pat: &str| hdr_match(pat, h);
        let done = |s: String| Ok(Out::Done(Some(s)));
        let ok = || Ok(Out::Done(None));

        // MEASure:<function>? [range[,resolution]]
        if let Some(rest) = strip(h, "MEASure") {
            if !q {
                return Err(E_UNDEFINED);
            }
            let (f, used) = func_of(rest).ok_or(E_UNDEFINED)?;
            if used != rest.len() {
                return Err(E_UNDEFINED);
            }
            self.configure(app, f, p)?;
            if self.st.trig_src == TrigSrc::Bus {
                return Err(E_DEADLOCK);
            }
            Self::run_meter(app);
            let n = self.readings_needed();
            return Ok(Out::Wait(Wait { kind: WaitKind::Read, n, got: Vec::new(), deadline: self.deadline(n) }));
        }
        // CONFigure:<function> [range[,resolution]] and CONFigure?
        if let Some(rest) = strip(h, "CONFigure") {
            if q && rest.is_empty() {
                return done(self.conf_query(app));
            }
            let (f, used) = func_of(rest).ok_or(E_UNDEFINED)?;
            if q || used != rest.len() {
                return Err(E_UNDEFINED);
            }
            self.configure(app, f, p)?;
            return ok();
        }
        if m("READ") && q {
            if self.st.trig_src == TrigSrc::Bus {
                return Err(E_DEADLOCK);
            }
            Self::run_meter(app);
            let n = self.readings_needed();
            return Ok(Out::Wait(Wait { kind: WaitKind::Read, n, got: Vec::new(), deadline: self.deadline(n) }));
        }
        if m("INITiate[:IMMediate]") && !q {
            if self.st.acq.is_some() {
                return Err(E_INIT_IGNORED);
            }
            Self::run_meter(app);
            let n = self.readings_needed();
            self.st.memory.clear();
            self.st.acq = Some(Acq { n, got: Vec::new(), waiting_bus: self.st.trig_src != TrigSrc::Imm, deadline: self.deadline(n) + Duration::from_secs(3600) });
            return ok();
        }
        if m("FETCh") && q {
            if self.st.acq.is_none() && self.st.memory.is_empty() {
                return Err(E_STALE);
            }
            return Ok(Out::Wait(Wait { kind: WaitKind::Fetch, n: 0, got: Vec::new(), deadline: self.deadline(self.readings_needed()) + Duration::from_secs(3600) }));
        }
        if m("DATA:POINts") && q {
            return done(self.st.memory.len().to_string());
        }
        // TRIGger
        if m("TRIGger:SOURce") {
            if q {
                return done(match self.st.trig_src { TrigSrc::Imm => "IMM", TrigSrc::Bus => "BUS", TrigSrc::Ext => "EXT" }.into());
            }
            let v = one(p)?;
            self.st.trig_src = if word(v, "IMMediate") {
                TrigSrc::Imm
            } else if word(v, "BUS") {
                TrigSrc::Bus
            } else if word(v, "EXTernal") {
                return Err(E_CONFLICT); // no external trigger input on the DM858
            } else {
                return Err(E_ILLEGAL);
            };
            return ok();
        }
        if m("TRIGger:COUNt") {
            if q {
                return done(num(self.st.trig_count as f64));
            }
            self.st.trig_count = count(one(p)?, 50_000)?;
            return ok();
        }
        if m("SAMPle:COUNt") {
            if q {
                return done(num(self.st.samp_count as f64));
            }
            self.st.samp_count = count(one(p)?, 50_000)?;
            return ok();
        }
        if m("TRIGger:DELay:AUTO") {
            if q {
                return done(bool01(self.st.trig_delay.is_none()));
            }
            if boolean(one(p)?)? {
                self.st.trig_delay = None;
            } else {
                self.st.trig_delay = Some(self.st.trig_delay.unwrap_or(0.0));
            }
            return ok();
        }
        if m("TRIGger:DELay") {
            if q {
                return done(num(self.st.trig_delay.unwrap_or(0.0)));
            }
            let v = number(one(p)?, 0.0, 3600.0)?;
            self.st.trig_delay = Some(v);
            return ok();
        }
        // [SENSe:]FUNCtion
        if m("[SENSe:]FUNCtion") {
            if q {
                return done(format!("\"{}\"", func_name(app.meter.settings().function)));
            }
            let s = unquote(one(p)?);
            let toks: Vec<String> = s.split(':').map(|t| t.trim().to_string()).collect();
            let (f, used) = func_of(&toks).ok_or(E_ILLEGAL)?;
            if used != toks.len() {
                return Err(E_ILLEGAL);
            }
            self.select(app, f);
            return ok();
        }
        if m("[SENSe:]DETector:BANDwidth") {
            if q {
                return done(num(self.st.det_band));
            }
            let v = number(one(p)?, 3.0, 200.0)?;
            self.st.det_band = if v < 20.0 { 3.0 } else if v < 200.0 { 20.0 } else { 200.0 };
            return ok();
        }
        if m("[SENSe:]ZERO:AUTO") {
            if q {
                return done(bool01(self.st.zero_auto));
            }
            self.st.zero_auto = once_or_bool(one(p)?)?;
            return ok();
        }
        if m("INPut:IMPedance:AUTO") {
            if q {
                return done(bool01(self.st.imp_auto));
            }
            self.st.imp_auto = boolean(one(p)?)?;
            return ok();
        }
        if m("[SENSe:]CONTinuity:THReshold") {
            if q {
                return done(num(app.cont_threshold));
            }
            let v = number(one(p)?, 0.0, 1000.0)?;
            app.set_cont_threshold(v);
            return ok();
        }
        // [SENSe:]<function>:RANGe / :RANGe:AUTO / :RESolution / :NPLCycles / :APERture
        let body = strip(h, "SENSe").unwrap_or(h);
        if let Some((f, used)) = func_of(body) {
            let rest = &body[used..];
            // FREQuency:VOLTage:RANGe - the frequency input's range
            let rest = if matches!(f, Function::Freq | Function::Period) && rest.first().is_some_and(|t| node_eq("VOLTage", t)) { &rest[1..] } else { rest };
            if hdr_match("RANGe:AUTO", rest) {
                if q {
                    return done(bool01(self.range_of(app, f) == Range::Auto));
                }
                let auto = once_or_bool(one(p)?)?;
                let r = if auto { Range::Auto } else { self.current_index(app, f).map_or(Range::Index(0), Range::Index) };
                self.set_range(app, f, r)?;
                return ok();
            }
            if hdr_match("RANGe[:UPPer]", rest) {
                if q {
                    return done(num(self.range_fs(app, f)));
                }
                let r = parse_range(f, one(p)?)?;
                self.set_range(app, f, r)?;
                return ok();
            }
            if hdr_match("RESolution", rest) {
                if q {
                    return done(num(self.range_fs(app, f) * res_of(app.meter.settings().rate)));
                }
                let fs = self.range_fs(app, f).max(1e-12);
                let rate = parse_resolution(one(p)?, fs)?;
                app.meter.set_rate(rate);
                return ok();
            }
            if hdr_match("NPLCycles", rest) {
                if q {
                    return done(num(nplc_of(app.meter.settings().rate)));
                }
                let v = one(p)?;
                let n = if word(v, "MINimum") { 0.02 } else if word(v, "MAXimum") { 100.0 } else { number(v, 0.02, 100.0)? };
                app.meter.set_rate(if n <= 0.2 { Rate::Fast } else if n <= 2.0 { Rate::Medium } else { Rate::Slow });
                return ok();
            }
            if hdr_match("APERture", rest) {
                if q {
                    return done(num(self.st.aperture));
                }
                let v = number(one(p)?, 0.01, 1.0)?;
                self.st.aperture = if v < 0.1 { 0.01 } else if v < 1.0 { 0.1 } else { 1.0 };
                return ok();
            }
        }
        // CALCulate
        if m("CALCulate:FUNCtion") {
            if q {
                return done(self.st.calc_func.name().into());
            }
            let v = one(p)?;
            self.st.calc_func = if word(v, "NULL") {
                CalcFunc::Null
            } else if word(v, "DB") {
                CalcFunc::Db
            } else if word(v, "DBM") {
                CalcFunc::Dbm
            } else if word(v, "AVERage") {
                CalcFunc::Aver
            } else if word(v, "LIMit") {
                CalcFunc::Lim
            } else {
                return Err(E_ILLEGAL);
            };
            if self.st.calc_on {
                self.apply_calc(app)?;
            }
            return ok();
        }
        if m("CALCulate:STATe") {
            if q {
                return done(bool01(self.st.calc_on));
            }
            self.st.calc_on = boolean(one(p)?)?;
            self.apply_calc(app)?;
            return ok();
        }
        if m("CALCulate:AVERage:MINimum") && q {
            return done(num(app.meter.statistics().1));
        }
        if m("CALCulate:AVERage:MAXimum") && q {
            return done(num(app.meter.statistics().2));
        }
        if m("CALCulate:AVERage:AVERage") && q {
            return done(num(app.meter.statistics().3));
        }
        if m("CALCulate:AVERage:COUNt") && q {
            return done(app.meter.statistics().0.to_string());
        }
        if m("CALCulate:NULL:OFFSet") {
            if q {
                return done(num(app.meter.reference().unwrap_or(0.0)));
            }
            let v = number(one(p)?, -1e9, 1e9)?;
            app.meter.set_reference(v);
            return ok();
        }
        if m("CALCulate:DB:REFerence") {
            if q {
                return done(num(self.st.db_ref_dbm));
            }
            self.st.db_ref_dbm = number(one(p)?, -200.0, 200.0)?;
            if self.st.calc_on && self.st.calc_func == CalcFunc::Db {
                self.apply_calc(app)?;
            }
            return ok();
        }
        if m("CALCulate:DBM:REFerence") {
            if q {
                return done(num(app.meter.dbm_reference_ohm()));
            }
            app.meter.set_dbm_reference_ohm(number(one(p)?, 50.0, 8000.0)?).map_err(|_| E_ILLEGAL)?;
            return ok();
        }
        if m("CALCulate:LIMit:LOWer") {
            if q {
                return done(num(app.limit_lo));
            }
            app.limit_lo = number(one(p)?, -1.2e8, 1.2e8)?;
            return ok();
        }
        if m("CALCulate:LIMit:UPPer") {
            if q {
                return done(num(app.limit_hi));
            }
            app.limit_hi = number(one(p)?, -1.2e8, 1.2e8)?;
            return ok();
        }
        // SYSTem
        if m("SYSTem:ERRor[:NEXT]") && q {
            return done(match self.st.errors.pop_front() {
                Some((c, t)) => format!("{c:+},\"{t}\""),
                None => "+0,\"No error\"".into(),
            });
        }
        if m("SYSTem:VERSion") && q {
            return done("1994.0".into());
        }
        if m("SYSTem:BEEPer:STATe") {
            if q {
                return done(bool01(app.beeper));
            }
            let on = boolean(one(p)?)?;
            if on != app.beeper {
                app.run_remote(Action::Beeper);
            }
            return ok();
        }
        if m("SYSTem:BEEPer[:IMMediate]") && !q {
            app.beep_once();
            return ok();
        }
        if m("SYSTem:LOCal") && !q {
            app.release_remote();
            app.remote_text = None;
            return ok();
        }
        if m("SYSTem:REMote") && !q {
            if app.remote == RemoteMode::Lockout {
                app.remote = RemoteMode::Remote;
            } else {
                app.go_remote(false);
            }
            return ok();
        }
        if m("SYSTem:RWLock") && !q {
            app.go_remote(true);
            return ok();
        }
        if m("SYSTem:LOCK:STATe") && q {
            return done(app.remote.name().to_ascii_uppercase());
        }
        if m("SYSTem:IDN") {
            if q {
                return done(if app.scpi_idn_hp { "34401A" } else { "DM858" }.into());
            }
            let v = one(p)?;
            app.scpi_idn_hp = if v.eq_ignore_ascii_case("34401A") || word(v, "HP") {
                true
            } else if v.eq_ignore_ascii_case("DM858") || word(v, "NATive") {
                false
            } else {
                return Err(E_ILLEGAL);
            };
            app.persist();
            return ok();
        }
        // DISPlay
        if m("DISPlay:TEXT:CLEar") && !q {
            app.remote_text = None;
            return ok();
        }
        if m("DISPlay:TEXT[:DATA]") {
            if q {
                return done(format!("\"{}\"", app.remote_text.clone().unwrap_or_default()));
            }
            let t = unquote(one(p)?);
            app.remote_text = (!t.is_empty()).then(|| t.chars().take(40).collect());
            return ok();
        }
        if m("DISPlay[:STATe]") {
            if q {
                return done(bool01(self.st.display_on));
            }
            self.st.display_on = boolean(one(p)?)?;
            return ok();
        }
        if m("ROUTe:TERMinals") && q {
            return done("FRON".into());
        }
        // OpenDM858 extensions: the history of the trend and the histogram
        if m("DATA:LOG:POINts") && q {
            return done(app.trend.len().to_string());
        }
        if m("DATA:LOG:CLEar") && !q {
            app.run_remote(Action::TrendClear);
            return ok();
        }
        if m("DATA:LOG") && q {
            let len = app.trend.len();
            let n = match p.first() {
                Some(v) => count(v, 200_000)? as usize,
                None => len,
            }
            .min(len);
            let vals: Vec<f64> = (len - n..len).map(|i| app.trend[i] as f64).collect();
            return done(join_readings(&vals));
        }
        Err(E_UNDEFINED)
    }

    fn exec_common(&mut self, app: &mut App, u: &Unit) -> Result<Out, Err> {
        let name = u.hdr.first().map(|s| s.to_ascii_uppercase()).unwrap_or_default();
        let done = |s: String| Ok(Out::Done(Some(s)));
        match (name.as_str(), u.query) {
            ("IDN", true) => {
                let serial = opendm858_hal::dm858::model::serial();
                let serial = if serial.is_empty() { "0" } else { serial };
                let ver = env!("CARGO_PKG_VERSION");
                done(if app.scpi_idn_hp {
                    format!("HEWLETT-PACKARD,34401A,{serial},OpenDM858-{ver}")
                } else {
                    format!("RIGOL TECHNOLOGIES,{},{serial},OpenDM858 {ver} (34401A command set)", opendm858_hal::dm858::model::model().name())
                })
            }
            ("RST", false) => {
                self.reset(app);
                Ok(Out::Done(None))
            }
            ("CLS", false) => {
                self.st.errors.clear();
                self.st.esr = 0;
                Ok(Out::Done(None))
            }
            ("ESE", false) => {
                self.st.ese = number(one(&u.params)?, 0.0, 255.0)?.round() as u8;
                Ok(Out::Done(None))
            }
            ("ESE", true) => done(self.st.ese.to_string()),
            ("ESR", true) => {
                let v = self.st.esr;
                self.st.esr = 0;
                done(v.to_string())
            }
            ("SRE", false) => {
                self.st.sre = number(one(&u.params)?, 0.0, 255.0)?.round() as u8;
                Ok(Out::Done(None))
            }
            ("SRE", true) => done(self.st.sre.to_string()),
            ("STB", true) => {
                self.update_stb();
                done(self.shared.stb.load(Ordering::Relaxed).to_string())
            }
            ("OPC", false) => {
                self.st.esr |= 0x01;
                Ok(Out::Done(None))
            }
            ("OPC", true) => done("1".into()),
            ("WAI", false) => Ok(Out::Done(None)),
            ("TRG", false) => {
                self.bus_trigger()?;
                Ok(Out::Done(None))
            }
            ("TST", true) => done("+0".into()),
            _ => Err(E_UNDEFINED),
        }
    }

    /// *RST: the 34401A's power-on state (DCV, auto range, NPLC 10, immediate trigger, math off).
    fn reset(&mut self, app: &mut App) {
        let keep = (std::mem::take(&mut self.st.errors), self.st.ese, self.st.sre, self.st.esr);
        self.st = State::new();
        (self.st.errors, self.st.ese, self.st.sre, self.st.esr) = keep;
        self.select(app, Function::Dcv);
        let _ = app.meter.set_calculation(Calculation::None);
        let _ = app.meter.set_range(Range::Auto);
        app.meter.set_rate(Rate::Slow);
        app.meter.clear_reference();
        app.meter.clear_stats();
        app.limit_on = false;
        app.remote_text = None;
        Self::run_meter(app);
    }

    /// Selects a function (through the app, so the screen follows) and the range stored for it.
    fn select(&mut self, app: &mut App, f: Function) {
        if app.meter.settings().function != f {
            app.run_remote(Action::Function(f));
        }
        if let Some(r) = self.st.fn_range.remove(&f) {
            let _ = app.meter.set_range(r);
        }
    }

    /// CONFigure/MEASure: the function, then the range and the resolution of the parameters.
    fn configure(&mut self, app: &mut App, f: Function, p: &[String]) -> Result<(), Err> {
        if p.len() > 2 {
            return Err(E_PARAM_NOT_ALLOWED);
        }
        let range = match p.first() {
            Some(v) if !word(v, "DEFault") => Some(parse_range(f, v)?),
            _ => None,
        };
        self.select(app, f);
        // like the 34401A: CONFigure sets a single immediate reading and math off
        self.st.trig_src = TrigSrc::Imm;
        self.st.trig_count = 1;
        self.st.samp_count = 1;
        self.st.trig_delay = None;
        if self.st.calc_on {
            self.st.calc_on = false;
            self.apply_calc(app)?;
        }
        self.set_range(app, f, range.unwrap_or(Range::Auto))?;
        if let Some(res) = p.get(1) {
            if !word(res, "DEFault") {
                let fs = self.range_fs(app, f).max(1e-12);
                app.meter.set_rate(parse_resolution(res, fs)?);
            }
        }
        Ok(())
    }

    fn conf_query(&self, app: &App) -> String {
        let f = app.meter.settings().function;
        if matches!(f, Function::Cont | Function::Diode) {
            return format!("\"{}\"", func_name(f));
        }
        let fs = self.range_fs(app, f);
        format!("\"{} {},{}\"", func_name(f), num(fs), num(fs * res_of(app.meter.settings().rate)))
    }

    fn range_of(&self, app: &App, f: Function) -> Range {
        if app.meter.settings().function == f {
            app.meter.settings().range
        } else {
            self.st.fn_range.get(&f).copied().unwrap_or(Range::Auto)
        }
    }

    /// The range index in use: the set one, or the one autorange chose for the last reading.
    fn current_index(&self, app: &App, f: Function) -> Option<u8> {
        match self.range_of(app, f) {
            Range::Index(i) => Some(i),
            Range::Auto if app.meter.settings().function == f => match app.raw_log.back().map(|(_, r)| r.range) {
                Some(Range::Index(i)) => Some(i),
                _ => Some(0),
            },
            Range::Auto => Some(0),
        }
    }

    /// The full scale of the range in use (what RANGe? and CONFigure? report).
    fn range_fs(&self, app: &App, f: Function) -> f64 {
        match f {
            Function::Cont => 1000.0,
            Function::Diode => 1.0,
            _ => self.current_index(app, f).map_or(0.0, |i| hw_range::full_scale(f.wire(), i as i8)),
        }
    }

    fn set_range(&mut self, app: &mut App, f: Function, r: Range) -> Result<(), Err> {
        if matches!(f, Function::Cont | Function::Diode | Function::Sensor) {
            return Ok(()); // fixed ranges: the 34401A accepts and ignores them as well
        }
        if app.meter.settings().function == f {
            app.meter.set_range(r).map_err(|_| E_RANGE)?;
        } else {
            self.st.fn_range.insert(f, r);
        }
        Ok(())
    }

    /// CALCulate:FUNCtion and :STATe onto the meter: NULL, dB, dBm as its calculation, AVERage as
    /// fresh statistics (the readings stay raw, as on the 34401A), LIMit as the limit test.
    fn apply_calc(&mut self, app: &mut App) -> Result<(), Err> {
        app.limit_on = false;
        if !self.st.calc_on {
            return app.meter.set_calculation(Calculation::None).map_err(|_| E_CONFLICT);
        }
        match self.st.calc_func {
            CalcFunc::Null => {
                if app.meter.reference().is_none() && app.meter.zero().is_err() {
                    app.meter.set_reference(0.0);
                }
                app.meter.set_calculation(Calculation::Rel).map_err(|_| E_CONFLICT)
            }
            CalcFunc::Db => {
                // dB against a reference given in dBm: its voltage on the dBm reference resistance
                let v = (1e-3 * app.meter.dbm_reference_ohm() * 10f64.powf(self.st.db_ref_dbm / 10.0)).sqrt();
                app.meter.set_reference(v);
                app.meter.set_calculation(Calculation::Db).map_err(|_| E_CONFLICT)
            }
            CalcFunc::Dbm => app.meter.set_calculation(Calculation::Dbm).map_err(|_| E_CONFLICT),
            CalcFunc::Aver => {
                app.meter.clear_stats();
                app.meter.set_calculation(Calculation::None).map_err(|_| E_CONFLICT)
            }
            CalcFunc::Lim => {
                app.limit_on = true;
                app.meter.set_calculation(Calculation::None).map_err(|_| E_CONFLICT)
            }
        }
    }
}

// ------------------------------------------------------------------ parsing

/// Splits a program message into units (`;` outside quotes; newlines end messages, as `;`).
fn parse_message(text: &str) -> Result<Vec<Unit>, Err> {
    let mut units = Vec::new();
    for part in split_outside_quotes(text, &[';', '\n', '\r']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        units.push(parse_unit(part)?);
    }
    Ok(units)
}

fn split_outside_quotes(s: &str, seps: &[char]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in s.chars() {
        match quote {
            Some(q) if c == q => {
                quote = None;
                cur.push(c);
            }
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                cur.push(c);
            }
            None if seps.contains(&c) => out.push(std::mem::take(&mut cur)),
            None => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn parse_unit(s: &str) -> Result<Unit, Err> {
    let (head, args) = match s.find(|c: char| c.is_whitespace()) {
        Some(i) => (&s[..i], s[i..].trim()),
        None => (s, ""),
    };
    let common = head.starts_with('*');
    let absolute = head.starts_with(':');
    let mut h = head.trim_start_matches(['*', ':']).to_string();
    let query = h.ends_with('?');
    if query {
        h.pop();
    }
    if h.is_empty() || !h.chars().all(|c| c.is_ascii_alphanumeric() || c == ':' || c == '_') || h.contains("::") {
        return Err(E_SYNTAX);
    }
    let hdr: Vec<String> = h.split(':').map(|t| t.to_string()).collect();
    if hdr.iter().any(|t| t.is_empty()) {
        return Err(E_SYNTAX);
    }
    let params = if args.is_empty() {
        Vec::new()
    } else {
        split_outside_quotes(args, &[',']).into_iter().map(|p| p.trim().to_string()).collect()
    };
    if params.iter().any(|p| p.is_empty()) {
        return Err(E_SYNTAX);
    }
    Ok(Unit { common, absolute, hdr, query, params })
}

/// A header node against its pattern node: the short form (the capitals and digits) or the long one.
fn node_eq(pat: &str, tok: &str) -> bool {
    let short: String = pat.chars().filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit()).collect();
    tok.eq_ignore_ascii_case(&short) || tok.eq_ignore_ascii_case(pat)
}

/// A header against a pattern like `[SENSe:]VOLTage[:DC]:RANGe[:UPPer]` (`[...]` optional nodes).
pub fn hdr_match(pat: &str, hdr: &[String]) -> bool {
    let mut nodes: Vec<(String, bool)> = Vec::new();
    let mut rest = pat;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('[') {
            let end = r.find(']').unwrap_or(r.len());
            for n in r[..end].split(':').filter(|n| !n.is_empty()) {
                nodes.push((n.to_string(), true));
            }
            rest = r.get(end + 1..).unwrap_or("");
        } else if let Some(r) = rest.strip_prefix(':') {
            rest = r;
        } else {
            let end = rest.find([':', '[']).unwrap_or(rest.len());
            nodes.push((rest[..end].to_string(), false));
            rest = &rest[end..];
        }
    }
    fn go(nodes: &[(String, bool)], toks: &[String]) -> bool {
        match nodes.split_first() {
            None => toks.is_empty(),
            Some(((name, opt), more)) => {
                (!toks.is_empty() && node_eq(name, &toks[0]) && go(more, &toks[1..])) || (*opt && go(more, toks))
            }
        }
    }
    go(&nodes, hdr)
}

/// The header after a first node (`MEASure`, `CONFigure`, `SENSe`), or None when it is not that.
fn strip<'a>(h: &'a [String], first: &str) -> Option<&'a [String]> {
    (!h.is_empty() && node_eq(first, &h[0])).then(|| &h[1..])
}

/// Whether a (relative-path) unit would be understood - to decide on the path continuation.
fn is_known(u: &Unit) -> bool {
    let h = &u.hdr;
    let body = strip(h, "SENSe").unwrap_or(h);
    if let Some((f, used)) = func_of(body) {
        let rest = &body[used..];
        let rest = if matches!(f, Function::Freq | Function::Period) && rest.first().is_some_and(|t| node_eq("VOLTage", t)) { &rest[1..] } else { rest };
        if ["RANGe:AUTO", "RANGe[:UPPer]", "RESolution", "NPLCycles", "APERture"].iter().any(|p| hdr_match(p, rest)) {
            return true;
        }
    }
    [
        "TRIGger:SOURce", "TRIGger:COUNt", "TRIGger:DELay", "TRIGger:DELay:AUTO", "SAMPle:COUNt", "CALCulate:FUNCtion",
        "CALCulate:STATe", "CALCulate:AVERage:MINimum", "CALCulate:AVERage:MAXimum", "CALCulate:AVERage:AVERage",
        "CALCulate:AVERage:COUNt", "CALCulate:NULL:OFFSet", "CALCulate:DB:REFerence", "CALCulate:DBM:REFerence",
        "CALCulate:LIMit:LOWer", "CALCulate:LIMit:UPPer", "SYSTem:ERRor[:NEXT]", "SYSTem:BEEPer:STATe",
        "DISPlay:TEXT[:DATA]", "DISPlay:TEXT:CLEar", "DATA:LOG:POINts", "DATA:LOG:CLEar",
    ]
    .iter()
    .any(|p| hdr_match(p, h))
}

/// A function at the start of header nodes: (function, nodes used).
fn func_of(t: &[String]) -> Option<(Function, usize)> {
    let n = |i: usize, p: &str| t.get(i).is_some_and(|x| node_eq(p, x));
    if n(0, "VOLTage") {
        return Some(if n(1, "AC") { (Function::Acv, 2) } else if n(1, "DC") { (Function::Dcv, 2) } else { (Function::Dcv, 1) });
    }
    if n(0, "CURRent") {
        return Some(if n(1, "AC") { (Function::Aci, 2) } else if n(1, "DC") { (Function::Dci, 2) } else { (Function::Dci, 1) });
    }
    let simple = [
        ("RESistance", Function::Ohm2),
        ("FRESistance", Function::Ohm4),
        ("FREQuency", Function::Freq),
        ("PERiod", Function::Period),
        ("CONTinuity", Function::Cont),
        ("DIODe", Function::Diode),
        ("CAPacitance", Function::Cap),
        ("TEMPerature", Function::Sensor),
    ];
    simple.iter().find(|(p, _)| n(0, p)).map(|&(_, f)| (f, 1))
}

/// The 34401A's name of a function (FUNCtion?, CONFigure?).
fn func_name(f: Function) -> &'static str {
    match f {
        Function::Dcv => "VOLT",
        Function::Acv => "VOLT:AC",
        Function::Dci => "CURR",
        Function::Aci => "CURR:AC",
        Function::Ohm2 => "RES",
        Function::Ohm4 => "FRES",
        Function::Freq => "FREQ",
        Function::Period => "PER",
        Function::Cont => "CONT",
        Function::Diode => "DIOD",
        Function::Cap => "CAP",
        Function::Sensor => "TEMP",
    }
}

fn word(v: &str, pat: &str) -> bool {
    node_eq(pat, v.trim())
}

fn one(p: &[String]) -> Result<&str, Err> {
    match p {
        [v] => Ok(v.as_str()),
        [] => Err(E_MISSING),
        _ => Err(E_PARAM_NOT_ALLOWED),
    }
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

fn boolean(v: &str) -> Result<bool, Err> {
    match v.trim().to_ascii_uppercase().as_str() {
        "ON" | "1" => Ok(true),
        "OFF" | "0" => Ok(false),
        _ => Err(E_ILLEGAL),
    }
}

fn once_or_bool(v: &str) -> Result<bool, Err> {
    if word(v, "ONCE") {
        Ok(false)
    } else {
        boolean(v)
    }
}

fn number(v: &str, lo: f64, hi: f64) -> Result<f64, Err> {
    let x = if word(v, "MINimum") {
        lo
    } else if word(v, "MAXimum") {
        hi
    } else {
        opendm858_dmm::scpi::parse_number(v).ok_or(E_DATA_TYPE)?
    };
    if !(lo..=hi).contains(&x) {
        return Err(E_RANGE);
    }
    Ok(x)
}

fn count(v: &str, max: u32) -> Result<u32, Err> {
    let x = number(v, 1.0, max as f64)?;
    Ok(x.round() as u32)
}

/// A range parameter: a value (the smallest range that holds it), MIN, MAX, AUTO or DEF.
fn parse_range(f: Function, v: &str) -> Result<Range, Err> {
    if matches!(f, Function::Cont | Function::Diode | Function::Sensor) || word(v, "AUTO") || word(v, "DEFault") {
        return Ok(Range::Auto);
    }
    let n = hw_range::range_count(f.wire());
    if n == 0 {
        return Ok(Range::Auto);
    }
    if word(v, "MINimum") {
        return Ok(Range::Index(0));
    }
    if word(v, "MAXimum") {
        return Ok(Range::Index((n - 1) as u8));
    }
    let x = opendm858_dmm::scpi::parse_number(v).ok_or(E_DATA_TYPE)?.abs();
    for i in 0..n {
        if hw_range::full_scale(f.wire(), i as i8) >= x * (1.0 - 1e-9) {
            return Ok(Range::Index(i as u8));
        }
    }
    let top = n - 1;
    if x <= hw_range::full_scale(f.wire(), top as i8) * hw_range::overrange(f.wire(), top as i8) {
        return Ok(Range::Index(top as u8));
    }
    Err(E_RANGE)
}

/// A resolution (absolute, in the function's unit) to the rate that delivers it.
fn parse_resolution(v: &str, fs: f64) -> Result<Rate, Err> {
    if word(v, "MINimum") {
        return Ok(Rate::Slow);
    }
    if word(v, "MAXimum") {
        return Ok(Rate::Fast);
    }
    let r = opendm858_dmm::scpi::parse_number(v).ok_or(E_DATA_TYPE)?.abs() / fs;
    Ok(if r <= 3e-6 { Rate::Slow } else if r <= 3e-5 { Rate::Medium } else { Rate::Fast })
}

/// The relative resolution of a rate (Slow 5.5 digits ... Fast 4.5).
fn res_of(r: Rate) -> f64 {
    match r {
        Rate::Slow => 1e-6,
        Rate::Medium => 1e-5,
        Rate::Fast => 1e-4,
    }
}

fn nplc_of(r: Rate) -> f64 {
    match r {
        Rate::Slow => 10.0,
        Rate::Medium => 1.0,
        Rate::Fast => 0.2,
    }
}

fn bool01(b: bool) -> String {
    if b { "1" } else { "0" }.into()
}

/// A number as the 34401A writes it: `+1.23456789E+00`.
pub fn num(v: f64) -> String {
    if !v.is_finite() {
        return if v.is_sign_negative() { "-9.90000000E+37".into() } else { "+9.90000000E+37".into() };
    }
    let s = format!("{:.8E}", v.abs());
    let (m, e) = s.split_once('E').unwrap_or((&s, "0"));
    let e: i32 = e.parse().unwrap_or(0);
    format!("{}{m}E{}{:02}", if v < 0.0 { '-' } else { '+' }, if e < 0 { '-' } else { '+' }, e.abs())
}

/// A reading's value for SCPI: the calculation applied, an overload as +/-9.9E+37.
fn reading_value(r: &Reading) -> f64 {
    if r.overload {
        if r.raw < 0.0 { f64::NEG_INFINITY } else { f64::INFINITY }
    } else {
        r.value
    }
}

fn join_readings(v: &[f64]) -> String {
    v.iter().map(|&x| num(x)).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn engine() -> (Scpi, mpsc::Sender<Msg>, App) {
        let (tx, rx) = mpsc::channel();
        (Scpi::new(rx, Arc::new(Shared { stb: AtomicU8::new(0) })), tx, App::new())
    }

    /// Sends a message and runs the main loop until it is answered (measuring in between).
    fn ask(s: &mut Scpi, tx: &mpsc::Sender<Msg>, app: &mut App, line: &str) -> String {
        let (rtx, rrx) = mpsc::channel();
        tx.send(Msg::Line { text: line.into(), reply: rtx }).unwrap();
        for _ in 0..2000 {
            app.measure_unclocked();
            s.poll(app);
            if let Ok(r) = rrx.try_recv() {
                return r;
            }
        }
        panic!("no answer to {line}");
    }

    #[test]
    fn headers_match_short_long_and_optional_nodes() {
        let h = |s: &str| s.split(':').map(String::from).collect::<Vec<_>>();
        assert!(hdr_match("[SENSe:]VOLTage[:DC]:RANGe[:UPPer]", &h("VOLT:RANG")));
        assert!(hdr_match("[SENSe:]VOLTage[:DC]:RANGe[:UPPer]", &h("SENSE:VOLTAGE:DC:RANGE:UPPER")));
        assert!(!hdr_match("[SENSe:]VOLTage[:DC]:RANGe[:UPPer]", &h("VOL:RANG")));
        assert_eq!(num(1.5), "+1.50000000E+00");
        assert_eq!(num(-0.000123), "-1.23000000E-04");
        assert_eq!(num(f64::INFINITY), "+9.90000000E+37");
    }

    #[test]
    fn the_34401a_basics_answer() {
        let (mut s, tx, mut app) = engine();
        assert!(ask(&mut s, &tx, &mut app, "*IDN?").contains("34401A command set"));
        assert_eq!(app.remote, RemoteMode::Remote, "a command takes the meter remote");
        ask(&mut s, &tx, &mut app, "*RST;*CLS");
        assert_eq!(ask(&mut s, &tx, &mut app, "FUNC?"), "\"VOLT\"");
        // the simulated 99.996 mV on DCV, as a 34401A number
        let v: f64 = ask(&mut s, &tx, &mut app, "READ?").parse().unwrap();
        assert!((v - 0.1).abs() < 0.001, "{v}");
        let v: f64 = ask(&mut s, &tx, &mut app, "MEAS:VOLT:AC? 1").parse().unwrap();
        assert!((v - 0.1).abs() < 0.001, "{v}");
        assert_eq!(ask(&mut s, &tx, &mut app, "FUNC?"), "\"VOLT:AC\"");
        assert_eq!(ask(&mut s, &tx, &mut app, "CONF?"), "\"VOLT:AC +1.00000000E+00,+1.00000000E-06\"");
        assert_eq!(ask(&mut s, &tx, &mut app, "SYST:ERR?"), "+0,\"No error\"");
    }

    #[test]
    fn sample_counts_init_fetch_and_bus_triggers() {
        let (mut s, tx, mut app) = engine();
        ask(&mut s, &tx, &mut app, "CONF:VOLT:DC 10;:SAMP:COUN 3");
        assert_eq!(ask(&mut s, &tx, &mut app, "READ?").split(',').count(), 3);
        ask(&mut s, &tx, &mut app, "TRIG:SOUR BUS;:INIT");
        assert_eq!(ask(&mut s, &tx, &mut app, "READ?"), "", "READ? under BUS is a deadlock error");
        assert!(ask(&mut s, &tx, &mut app, "SYST:ERR?").starts_with("-214"));
        ask(&mut s, &tx, &mut app, "*TRG");
        assert_eq!(ask(&mut s, &tx, &mut app, "FETC?").split(',').count(), 3);
        assert_eq!(ask(&mut s, &tx, &mut app, "DATA:POIN?"), "3");
    }

    #[test]
    fn ranges_paths_and_errors() {
        let (mut s, tx, mut app) = engine();
        ask(&mut s, &tx, &mut app, "VOLT:DC:RANG 5;RANG?");
        assert_eq!(app.meter.settings().range, Range::Index(2), "5 V needs the 10 V range");
        assert_eq!(ask(&mut s, &tx, &mut app, "VOLT:DC:RANG?"), "+1.00000000E+01");
        // path continuation: RANG:AUTO relative to VOLT:DC
        ask(&mut s, &tx, &mut app, "VOLT:DC:NPLC 0.2;RANG:AUTO ON");
        assert_eq!(app.meter.settings().range, Range::Auto);
        assert_eq!(app.meter.settings().rate, Rate::Fast);
        ask(&mut s, &tx, &mut app, "VOLT:DC:RANG 5000");
        assert!(ask(&mut s, &tx, &mut app, "SYST:ERR?").starts_with("-222"));
        ask(&mut s, &tx, &mut app, "FOO:BAR");
        assert!(ask(&mut s, &tx, &mut app, "SYST:ERR?").starts_with("-113"));
        // the execution error (-222, bit 4) and the command error (-113, bit 5) both stand in the ESR
        assert_eq!(ask(&mut s, &tx, &mut app, "*ESR?"), "48");
        assert_eq!(ask(&mut s, &tx, &mut app, "*ESR?"), "0", "*ESR? clears it");
    }

    #[test]
    fn math_remote_lockout_and_the_extensions() {
        let (mut s, tx, mut app) = engine();
        ask(&mut s, &tx, &mut app, "CALC:FUNC NULL;STAT ON");
        assert_eq!(app.meter.calculation(), Calculation::Rel);
        ask(&mut s, &tx, &mut app, "CALC:STAT OFF");
        assert_eq!(app.meter.calculation(), Calculation::None);
        ask(&mut s, &tx, &mut app, "SYST:RWL");
        assert_eq!(app.remote, RemoteMode::Lockout);
        assert!(app.go_local().is_err(), "LOCAL is locked out");
        ask(&mut s, &tx, &mut app, "SYST:LOC");
        assert_eq!(app.remote, RemoteMode::Local);
        ask(&mut s, &tx, &mut app, "DISP:TEXT 'HELLO'");
        assert_eq!(app.remote_text.as_deref(), Some("HELLO"));
        assert_eq!(ask(&mut s, &tx, &mut app, "MEAS:CAP?").is_empty(), false);
        assert_eq!(ask(&mut s, &tx, &mut app, "FUNC?"), "\"CAP\"");
        ask(&mut s, &tx, &mut app, "CONT:THR 25");
        assert_eq!(app.cont_threshold, 25.0);
    }
}
