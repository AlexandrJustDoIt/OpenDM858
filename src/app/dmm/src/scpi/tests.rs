// Copyright (C) 2026 Julian Decker
// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The executor end to end, as a transport drives it, on the simulated meter on a virtual clock.

use std::sync::Arc;
use std::time::Duration;

use crate::core::acquire::Setup;
use crate::core::instrument::{Command, Stepper};
use crate::core::memory::Memory;
use crate::core::runtime::{Core, SteppedCore};
use crate::core::trigger::State as TriggerState;
use crate::settings::{Function, Range};
use opendm858_hal::dm858::frontend::WireFunction;
use opendm858_hal::dm858::sim::{Profile, SimConverter, SimRemote};

use super::error::{code, Error, Result};
use super::exec::{refused, Executor, Input, Output, SessionId};
use super::instrument::{Change, Identity, ImageFormat, Instrument, Lan, Owned, RemoteMode};
use super::model::Language;
use super::tree::Pattern;

/// The meter as the tests have it: the simulated front end, every input at the same value.
struct TestMeter {
    core: Arc<SteppedCore<SimConverter>>,
    sim: SimRemote,
    owned: Owned,
    mode: RemoteMode,
    modes: Vec<RemoteMode>,
    beeps: u32,
}

impl TestMeter {
    fn new(input: f64) -> Self {
        let mut sim = SimConverter::new(Profile::Ideal, 1);
        for f in WireFunction::ALL {
            sim.set_input(f, input, 0);
        }
        let remote = sim.remote();
        let stepper = Stepper::new(sim, Setup::default(), Arc::new(Memory::new(1 << 16))).expect("the simulator");
        Self {
            core: Arc::new(SteppedCore::new(stepper)),
            sim: remote,
            owned: Owned::default(),
            mode: RemoteMode::Local,
            modes: Vec::new(),
            beeps: 0,
        }
    }
}

impl Instrument for TestMeter {
    fn core(&self) -> &dyn Core {
        &*self.core
    }

    fn apply(&mut self, c: Change) -> Result<()> {
        let cmd = match c {
            Change::Function(f) => Command::Function(f),
            Change::Range(r) => Command::Range(r),
            Change::Rate(r) => Command::Rate(r),
            Change::Gate(r) => Command::Gate(r),
            Change::Rel(on) => Command::Rel(on),
            Change::Reference(v) => Command::Reference(v),
            Change::Calc(c) => Command::Calc(c),
            Change::DbRef(v) => Command::DbRef(v),
            Change::DbmOhm(v) => Command::DbmOhm(v),
            Change::Limits(l) => Command::Limits(l),
            Change::Filter(f) => Command::Filter(f),
            Change::InputZ(z) => Command::InputZ(z),
            Change::Chop(on) => Command::Chop(on),
            Change::Sensor(t) => Command::Sensor(t),
            Change::SensorParams(p) => Command::SensorParams(p),
            Change::Beeper(on) => {
                self.owned.beeper = on;
                return Ok(());
            }
            Change::TempUnit(u) => Command::TempUnit(u),
            Change::Display(on) => {
                self.owned.display = on;
                return Ok(());
            }
            Change::Identify(on) => {
                self.owned.identify = on;
                return Ok(());
            }
            Change::Mdns(on) => {
                self.owned.mdns = on;
                return Ok(());
            }
            Change::MdnsName(n) => {
                self.owned.mdns_name = n.clone();
                self.owned.mdns_resolved = n;
                return Ok(());
            }
        };
        self.core.call(cmd).map_err(refused)
    }

    fn owned(&self) -> Owned {
        self.owned.clone()
    }

    fn beep(&mut self) {
        self.beeps += 1;
    }

    fn screen(&mut self, format: ImageFormat) -> Result<Vec<u8>> {
        Ok(match format {
            ImageFormat::Png => b"\x89PNG fake".to_vec(),
            ImageFormat::Bmp => b"BM fake".to_vec(),
        })
    }

    fn identity(&self) -> Identity {
        Identity {
            manufacturer: "RIGOL TECHNOLOGIES".into(),
            model: "DM858".into(),
            serial: "SER0001".into(),
            firmware: "OpenDM858 test".into(),
        }
    }

    fn lan(&self) -> Lan {
        Lan {
            hostname: "meter".into(),
            ip: "10.0.0.2".into(),
            mask: "255.255.255.0".into(),
            gateway: "10.0.0.1".into(),
            dns: vec!["10.0.0.1".into()],
            mac: "00:00:5E:00:53:01".into(),
            dhcp: true,
            ..Lan::default()
        }
    }

    fn set_remote(&mut self, mode: RemoteMode) {
        self.mode = mode;
        self.modes.push(mode);
    }

    fn now(&self) -> (i32, u32, u32, u32, u32, f64) {
        (2026, 12, 15, 12, 30, 15.0)
    }

    fn set_now(&mut self, _date: Option<(i32, u32, u32)>, _time: Option<(u32, u32, f64)>) -> Result<()> {
        Err(Error::with(code::COMMAND_PROTECTED, "the clock is set on the meter"))
    }

    fn uptime_s(&self) -> u64 {
        93_784
    }
}

/// The executor and the meter, driven as a transport would.
struct Rig {
    exec: Executor,
    meter: TestMeter,
    out: Vec<Output>,
}

impl Rig {
    fn new(lang: Language) -> Self {
        Self::with_input(lang, 1.234_567)
    }

    fn with_input(lang: Language, input: f64) -> Self {
        Self { exec: Executor::new(lang), meter: TestMeter::new(input), out: Vec::new() }
    }

    fn input(&mut self, s: SessionId, i: Input) {
        self.exec.input(s, i, &mut self.meter);
    }

    fn send(&mut self, s: SessionId, msg: &str) {
        self.input(s, Input::Message { bytes: msg.as_bytes().to_vec(), interrupted: false });
    }

    /// Polls, the clock running, until the executor is idle (or the time is up).
    fn run(&mut self) {
        for _ in 0..40_000 {
            self.exec.poll(&mut self.meter);
            self.out.extend(self.exec.outputs());
            if !self.exec.busy() {
                return;
            }
            self.meter.core.advance(Duration::from_millis(5));
        }
        panic!("the executor never finished");
    }

    /// Polls `n` times, the clock running.
    fn tick(&mut self, n: usize) {
        for _ in 0..n {
            self.exec.poll(&mut self.meter);
            self.out.extend(self.exec.outputs());
            self.meter.core.advance(Duration::from_millis(5));
        }
    }

    /// The next output for a session.
    fn take(&mut self, s: SessionId) -> Option<Output> {
        let i = self.out.iter().position(|o| match o {
            Output::Done { session, .. } => *session == s,
            Output::Cleared(c) => *c == s,
        })?;
        Some(self.out.remove(i))
    }

    /// A message and its response (`None`: it has none), the terminator taken off.
    fn ask(&mut self, s: SessionId, msg: &str) -> Option<String> {
        self.send(s, msg);
        self.run();
        match self.take(s) {
            Some(Output::Done { response, .. }) => response.map(|r| {
                let mut t = String::from_utf8_lossy(&r).into_owned();
                assert_eq!(t.pop(), Some('\n'), "a response ends in a newline");
                t
            }),
            o => panic!("{msg}: no Done but {o:?}"),
        }
    }

    fn q(&mut self, msg: &str) -> String {
        self.ask(1, msg).unwrap_or_else(|| panic!("{msg}: no answer"))
    }

    fn cmd(&mut self, msg: &str) {
        assert_eq!(self.ask(1, msg), None, "{msg} answered");
    }

    /// The errors a session's queue holds, emptied.
    fn errors(&mut self, s: SessionId) -> Vec<i32> {
        let mut v = Vec::new();
        loop {
            let r = self.ask(s, "SYST:ERR?").expect("an answer");
            let code: i32 = r.split(',').next().unwrap().parse().unwrap();
            if code == 0 {
                return v;
            }
            v.push(code);
        }
    }

    fn num(&mut self, msg: &str) -> f64 {
        let r = self.q(msg);
        r.parse::<f64>().unwrap_or_else(|_| panic!("{msg}: not a number: {r}"))
    }
}

fn numbers(s: &str) -> Vec<f64> {
    s.split(',').map(|x| x.parse::<f64>().unwrap_or_else(|_| panic!("not a number: {x}"))).collect()
}

#[test]
fn identity_and_the_error_queue() {
    let mut r = Rig::new(Language::Truevolt);
    assert_eq!(r.q("*IDN?"), "RIGOL TECHNOLOGIES,DM858,SER0001,OpenDM858 test");
    r.cmd("SYST:IDEN HP34401A");
    assert_eq!(r.q("*IDN?"), "HEWLETT-PACKARD,34401A,SER0001,OpenDM858 test");
    r.cmd("SYST:IDEN DEF");
    assert_eq!(r.q("SYST:ERR?"), "+0,\"No error\"");
    r.cmd("FOO:BAR");
    assert_eq!(r.q("SYST:ERR?"), "-113,\"Undefined header; FOO:BAR\"");
    assert_eq!(r.q("SYST:VERS?"), "1994.0");
}

#[test]
fn a_read_answers_a_reading_of_the_input() {
    let mut r = Rig::new(Language::Truevolt);
    let v = r.num("READ?");
    assert!((v - 1.234_567).abs() < 1e-3, "{v}");
    let v = r.num("MEAS:VOLT:DC? 10");
    assert!((v - 1.234_567).abs() < 1e-3, "{v}");
    assert_eq!(r.q("CONF?"), "\"VOLT +1.00000000E+01,+1.00000000E-04\"");
    assert!(r.errors(1).is_empty());
}

#[test]
fn several_queries_answer_in_one_response() {
    let mut r = Rig::new(Language::Truevolt);
    let a = r.q("*IDN?;SYST:ERR?;:TRIG:COUN?");
    assert_eq!(a, "RIGOL TECHNOLOGIES,DM858,SER0001,OpenDM858 test;+0,\"No error\";+1.00000000E+00");
    // the path rule: COUN after TRIG:SOUR is TRIG:COUN
    r.cmd("TRIG:SOUR BUS;COUN 2");
    assert_eq!(r.q("TRIG:COUN?"), "+2.00000000E+00");
    assert_eq!(r.q("TRIG:SOUR?"), "BUS");
}

#[test]
fn a_command_error_ends_the_message_an_execution_error_only_its_unit() {
    let mut r = Rig::new(Language::Truevolt);
    assert_eq!(r.ask(1, "*IDN?;NOPE;SYST:VERS?").as_deref(), Some("RIGOL TECHNOLOGIES,DM858,SER0001,OpenDM858 test"));
    assert_eq!(r.errors(1), vec![code::UNDEFINED_HEADER]);
    assert_eq!(r.ask(1, "TRIG:SOUR EXT;:SYST:VERS?").as_deref(), Some("1994.0"));
    assert_eq!(r.errors(1), vec![code::HARDWARE_MISSING]);
}

#[test]
fn the_status_byte_and_the_event_registers() {
    let mut r = Rig::new(Language::Truevolt);
    assert_eq!(r.q("*ESR?"), "+128", "power on");
    r.cmd("*ESE 32;*SRE 32");
    r.cmd("BAD");
    // EAV (4), ESB (32), MSS (64)
    assert_eq!(r.q("*STB?"), "+100");
    assert_eq!(r.exec.stb(1), 100);
    assert_eq!(r.q("*ESR?"), "+32");
    r.cmd("*CLS");
    assert_eq!(r.q("*STB?"), "+0");
    assert_eq!(r.q("*ESE?"), "+32", "the enables stay");
    // overflow: twenty kept, the last one says so
    for _ in 0..25 {
        r.cmd("BAD");
    }
    let e = r.errors(1);
    assert_eq!(e.len(), 20);
    assert_eq!(*e.last().unwrap(), code::QUEUE_OVERFLOW);
}

#[test]
fn bus_triggers_and_their_errors() {
    let mut r = Rig::new(Language::Truevolt);
    r.cmd("*TRG");
    assert_eq!(r.errors(1), vec![code::TRIGGER_IGNORED]);
    r.cmd("TRIG:SOUR BUS;:SAMP:COUN 3");
    r.cmd("READ?");
    assert_eq!(r.errors(1), vec![code::TRIGGER_DEADLOCK]);
    r.cmd("INIT");
    r.cmd("INIT");
    assert_eq!(r.errors(1), vec![code::INIT_IGNORED]);
    assert_eq!(r.meter.core.snapshot().trigger, TriggerState::Waiting);
    // FETCh? while the trigger is still to come: it would never answer
    r.cmd("FETC?");
    assert_eq!(r.errors(1), vec![code::TRIGGER_DEADLOCK]);
    r.cmd("*TRG");
    let v = numbers(&r.q("FETC?"));
    assert_eq!(v.len(), 3);
    assert!(v.iter().all(|x| (x - 1.234_567).abs() < 1e-3));
    assert!(r.errors(1).is_empty());
}

#[test]
fn the_condition_register_is_current_when_queried() {
    let mut r = Rig::new(Language::Truevolt);
    r.cmd("TRIG:SOUR BUS;:SAMP:COUN 2;:INIT");
    assert_eq!(r.q("STAT:OPER:COND?"), "+32", "waiting for a trigger");
    // the trigger and the query in one message: the query sees the trigger taken
    assert_eq!(r.q("*TRG;:STAT:OPER:COND?"), "+16", "measuring");
    // a VXI-11 trigger and a query behind it, handed on together
    r.cmd("ABOR;:INIT");
    r.input(1, Input::Trigger);
    r.send(1, "STAT:OPER:COND?");
    r.run();
    assert_eq!(r.take(1), Some(Output::Done { session: 1, response: None }), "the trigger's end");
    assert_eq!(r.take(1), Some(Output::Done { session: 1, response: Some(b"+16\n".to_vec()) }));
}

#[test]
fn the_reading_memory() {
    let mut r = Rig::new(Language::Truevolt);
    r.cmd("FETC?");
    assert_eq!(r.errors(1), vec![code::DATA_STALE]);
    r.cmd("SAMP:COUN 5");
    assert_eq!(numbers(&r.q("READ?")).len(), 5);
    assert_eq!(r.q("DATA:POIN?"), "+5");
    assert_eq!(numbers(&r.q("FETC?")).len(), 5, "FETCh? leaves them");
    let block = r.q("R? 2");
    let (head, body) = block.split_at(4);
    assert_eq!(head, format!("#2{}", body.len()));
    assert_eq!(numbers(body).len(), 2);
    assert_eq!(r.q("DATA:POIN?"), "+3");
    assert_eq!(numbers(&r.q("DATA:REM? 3")).len(), 3);
    assert_eq!(r.q("DATA:POIN?"), "+0");
    r.cmd("DATA:REM? 1");
    assert_eq!(r.errors(1), vec![code::DATA_OUT_OF_RANGE]);
    // with WAIT, it waits for the acquisition
    r.cmd("SAMP:COUN 4;:INIT");
    assert_eq!(numbers(&r.q("DATA:REM? 4,WAIT")).len(), 4);
    assert!(r.errors(1).is_empty());
}

#[test]
fn binary_readings() {
    let mut r = Rig::new(Language::Truevolt);
    r.cmd("FORM REAL;:SAMP:COUN 2");
    assert_eq!(r.q("FORM?"), "REAL,64");
    r.send(1, "READ?");
    r.run();
    let Some(Output::Done { response: Some(b), .. }) = r.take(1) else { panic!() };
    assert_eq!(&b[..4], b"#216");
    let v = f64::from_be_bytes(b[4..12].try_into().unwrap());
    assert!((v - 1.234_567).abs() < 1e-3);
    r.cmd("FORM:BORD SWAP");
    r.send(1, "READ?");
    r.run();
    let Some(Output::Done { response: Some(b), .. }) = r.take(1) else { panic!() };
    let v = f64::from_le_bytes(b[4..12].try_into().unwrap());
    assert!((v - 1.234_567).abs() < 1e-3);
}

#[test]
fn operation_complete() {
    let mut r = Rig::new(Language::Truevolt);
    assert_eq!(r.q("*OPC?"), "1");
    r.q("*ESR?");
    r.cmd("SAMP:COUN 10;:INIT;*OPC");
    // the acquisition runs on its own; the bit is set when it is done
    r.tick(400);
    assert_eq!(r.q("*ESR?"), "+1");
    r.cmd("INIT");
    assert_eq!(r.q("*OPC?"), "1");
    assert_eq!(r.q("DATA:POIN?"), "+10");
    r.cmd("INIT;*WAI");
    assert_eq!(r.q("DATA:POIN?"), "+10");
}

#[test]
fn each_function_keeps_its_own_settings() {
    let mut r = Rig::new(Language::Truevolt);
    r.cmd("VOLT:AC:RANG 10");
    assert_eq!(r.q("FUNC?"), "\"VOLT\"", "the range of another function does not switch to it");
    assert_eq!(r.q("VOLT:AC:RANG:AUTO?"), "0");
    r.cmd("FUNC \"VOLT:AC\"");
    assert_eq!(r.meter.core.snapshot().setup.function, Function::Acv);
    assert_eq!(r.meter.core.snapshot().setup.range, Range::Index(2));
    assert_eq!(r.q("VOLT:AC:RANG?"), "+1.00000000E+01");
    r.cmd("FUNC 'VOLT'");
    assert_eq!(r.q("VOLT:RANG:AUTO?"), "1");
    // a range beyond the last: the last, and says so
    r.cmd("VOLT:RANG 2000");
    assert_eq!(r.q("VOLT:RANG?"), "+1.00000000E+03");
    assert_eq!(r.errors(1), vec![code::DATA_OUT_OF_RANGE]);
    assert_eq!(r.q("VOLT:RANG? MIN"), "+1.00000000E-01");
}

#[test]
fn the_counters_gate_is_the_programs_aperture() {
    let mut r = Rig::with_input(Language::Truevolt, 1000.0);
    r.cmd("CONF:VOLT:DC");
    let nplc = r.num("VOLT:DC:NPLC?");
    r.cmd("CONF:FREQ");
    assert_eq!(r.num("FREQ:APER?"), 0.4, "the meter's own");
    r.cmd("FREQ:APER 0.02");
    assert_eq!(r.num("FREQ:APER?"), 0.025);
    assert!((r.num("READ?") - 1000.0).abs() < 1e-6);
    assert_eq!(r.num("PER:APER?"), 0.4, "period has its own");
    // another function's rate is not the gate, and the gate is there again with the function
    r.cmd("FUNC 'VOLT:DC'");
    assert_eq!(r.num("VOLT:DC:NPLC?"), nplc);
    r.cmd("FUNC 'FREQ'");
    assert_eq!(r.num("FREQ:APER?"), 0.025);
    // chosen for the function that measures not yet
    r.cmd("PER:APER 0.1");
    assert_eq!((r.num("PER:APER?"), r.num("FREQ:APER?")), (0.1, 0.025));
    assert!(r.errors(1).is_empty());
}

#[test]
fn integration_times_round_up_to_the_meters_own() {
    let mut r = Rig::new(Language::Truevolt);
    r.cmd("VOLT:NPLC 1");
    assert_eq!(r.q("VOLT:NPLC?"), "+5.00000000E+00");
    r.cmd("VOLT:NPLC 0.02");
    assert_eq!(r.q("VOLT:NPLC?"), "+4.00000000E-01");
    r.cmd("VOLT:NPLC 100");
    assert_eq!(r.q("VOLT:NPLC?"), "+2.00000000E+01");
    assert_eq!(r.errors(1), vec![code::DATA_OUT_OF_RANGE]);
    r.cmd("CONF:VOLT 10,1E-3");
    assert_eq!(r.q("VOLT:NPLC?"), "+4.00000000E-01");
    r.cmd("CONF:VOLT AUTO,1E-3");
    assert_eq!(r.errors(1), vec![code::RESOLUTION_WITH_AUTO_RANGE]);
}

/// A CONFigure the meter refuses changes nothing: not the function, nor the samples, the null and the limits a program
/// has set.
#[test]
fn a_configure_refused_changes_nothing() {
    let mut r = Rig::new(Language::Truevolt);
    r.cmd("CONF:VOLT 10;:SAMP:COUN 7;:VOLT:NULL:VAL 0.5;:VOLT:NULL ON;:CALC:LIM ON");
    for wrong in ["CONF:VOLT AUTO,1E-3", "CONF:CURR 1 V", "CONF:RES 1E3,FAST", "MEAS:VOLT? 10,X", "CONF:TEMP PT100"] {
        r.cmd(wrong);
        assert!(!r.errors(1).is_empty(), "{wrong}: an error");
        let now = ["CONF?", "SAMP:COUN?", "VOLT:NULL?", "CALC:LIM?"].map(|q| r.q(q));
        assert_eq!(now, ["\"VOLT +1.00000000E+01,+1.00000000E-04\"", "+7", "1", "1"], "{wrong}");
    }
    r.cmd("CONF:VOLT 10");
    assert_eq!(["SAMP:COUN?", "VOLT:NULL?", "CALC:LIM?"].map(|q| r.q(q)), ["+1", "0", "0"], "one it takes");
}

#[test]
fn null_values_come_off_the_readings() {
    let mut r = Rig::new(Language::Truevolt);
    r.cmd("CONF:VOLT 10");
    r.cmd("VOLT:NULL:VAL 0.234567;:VOLT:NULL ON");
    let v = r.num("READ?");
    assert!((v - 1.0).abs() < 1e-3, "{v}");
    assert_eq!(r.q("VOLT:NULL?"), "1");
    assert_eq!(r.q("VOLT:NULL:VAL:AUTO?"), "0");
    r.cmd("VOLT:NULL OFF");
    let v = r.num("READ?");
    assert!((v - 1.234_567).abs() < 1e-3, "{v}");
}

#[test]
fn statistics_of_the_acquisition() {
    let mut r = Rig::new(Language::Truevolt);
    r.cmd("CONF:VOLT 10;:SAMP:COUN 10;:CALC:AVER ON");
    r.q("READ?");
    assert_eq!(r.q("CALC:AVER:COUN?"), "+1.00000000E+01");
    let all = numbers(&r.q("CALC:AVER:ALL?"));
    assert_eq!(all.len(), 4);
    assert!((all[0] - 1.234_567).abs() < 1e-3);
    assert!(all[1] >= 0.0);
}

/// A setting's query answers MIN, MAX and DEF with what the setting is after them.
#[test]
fn a_query_tells_what_min_max_and_def_are() {
    let mut wrong = Vec::new();
    for (lang, table) in
        [(Language::Truevolt, super::truevolt::table()), (Language::Hp34401a, super::hp34401a::table())]
    {
        for e in table.entries().iter().filter(|e| e.set.is_some() && e.query.is_some() && e.params.contains("MIN")) {
            // its path without the nodes that may be left out
            let mut path = String::new();
            let mut left_out = 0;
            for c in e.pattern.text().chars() {
                match c {
                    '[' => left_out += 1,
                    ']' => left_out -= 1,
                    c if left_out == 0 => path.push(c),
                    _ => {}
                }
            }
            for word in ["MIN", "MAX", "DEF"].iter().filter(|w| e.params.contains(**w)) {
                let mut r = Rig::new(lang);
                let told = r.q(&format!("{path}? {word}"));
                r.cmd(&format!("{path} {word}"));
                let set = r.q(&format!("{path}?"));
                if told != set {
                    wrong.push(format!("{path} {word}: told {told}, set {set}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The limits and the null take any value the function reads, in the reading's unit: a frequency's, not its volts';
/// power's watts, not its amps.
#[test]
fn limits_and_nulls_take_what_the_function_reads() {
    for (conf, null, value) in [
        ("CONF:FREQ", "FREQ:NULL:VAL", "+5.00000000E+04"),
        ("CONF:POW", "POW:NULL:VAL", "+2.50000000E+02"),
        ("CONF:VOLT", "VOLT:NULL:VAL", "+1.00000000E+03"),
    ] {
        let mut r = Rig::new(Language::Truevolt);
        r.cmd(conf);
        for setting in ["CALC:LIM:UPP", "CALC:LIM:LOW", null] {
            r.cmd(&format!("{setting} {value}"));
            assert_eq!(r.q(&format!("{setting}?")), value, "{conf}, {setting}");
        }
        assert_eq!(r.errors(1), [0; 0], "{conf}");
    }
}

/// A Truevolt's current terminals are the 10 A range here: 10 takes it, 3 leaves it for AUTO and any other range alone.
#[test]
fn the_ten_amp_terminals_are_the_ten_amp_range() {
    let mut r = Rig::new(Language::Truevolt);
    r.cmd("CONF:CURR 1");
    assert_eq!(r.q("CURR:TERM?"), "+3");
    r.cmd("CURR:TERM 3");
    assert_eq!((r.num("CURR:RANG?"), r.q("CURR:RANG:AUTO?")), (1.0, "0".to_string()));
    r.cmd("CURR:TERM 10");
    assert_eq!((r.q("CURR:TERM?"), r.num("CURR:RANG?")), ("+10".to_string(), 10.0));
    r.cmd("CURR:TERM 3");
    assert_eq!((r.q("CURR:TERM?"), r.q("CURR:RANG:AUTO?")), ("+3".to_string(), "1".to_string()));
    assert_eq!(r.errors(1), [0; 0]);
}

/// Decibels have no side, so an overload's are high whatever the level, as on the screen; the secondary value is the
/// volts they are of.
#[test]
fn an_overload_and_the_secondary_value_in_decibels() {
    let mut r = Rig::with_input(Language::Truevolt, 0.2);
    r.cmd("CONF:VOLT 0.1;:CALC:SCAL:FUNC DB;:CALC:SCAL ON");
    assert_eq!(r.q("READ?"), "+9.90000000E+37");
    assert_eq!(r.q("DATA:LAST?"), "+9.90000000E+37 DB");
    r.cmd("CONF:VOLT 1;:VOLT:SEC \"CALC:DATA\";:CALC:SCAL ON");
    let level = r.num("READ?");
    assert!((level + 11.76).abs() < 0.05, "{level}");
    let volts = r.num("DATA2?");
    assert!((volts - 0.2).abs() < 1e-3, "{volts}");
}

#[test]
fn decibels() {
    let mut r = Rig::with_input(Language::Truevolt, 1.0);
    r.cmd("CONF:VOLT:AC 10;:CALC:SCAL:FUNC DBM;:CALC:SCAL:DBM:REF 600;:CALC:SCAL ON");
    let v = r.num("READ?");
    // 1 V on 600 ohm: 10 log10(1/600 / 1 mW) = 2.218 dBm
    assert!((v - 2.2185).abs() < 0.01, "{v}");
    assert!(r.q("DATA:LAST?").ends_with(" DBM"));
    r.cmd("CALC:SCAL OFF");
    r.cmd("CONF:CURR");
    r.cmd("CALC:SCAL ON");
    assert_eq!(r.errors(1), vec![code::SETTINGS_CONFLICT]);
}

#[test]
fn sessions_queue_behind_one_parser_and_keep_their_own_errors() {
    let mut r = Rig::new(Language::Truevolt);
    r.cmd("SAMP:COUN 20");
    r.input(2, Input::Opened);
    r.send(1, "READ?");
    r.send(2, "*IDN?;BAD");
    r.run();
    // session 1 came first, and answered first
    assert!(matches!(r.out.first(), Some(Output::Done { session: 1, .. })));
    let first = match r.take(1) {
        Some(Output::Done { response: Some(b), .. }) => String::from_utf8_lossy(&b[..b.len() - 1]).into_owned(),
        o => panic!("{o:?}"),
    };
    assert_eq!(numbers(&first).len(), 20);
    assert!(matches!(r.take(2), Some(Output::Done { response: Some(_), .. })));
    assert!(r.errors(1).is_empty());
    assert_eq!(r.errors(2), vec![code::UNDEFINED_HEADER]);
}

#[test]
fn a_device_clear_ends_the_sessions_work() {
    let mut r = Rig::new(Language::Truevolt);
    r.cmd("SAMP:COUN 1000");
    r.send(1, "READ?");
    r.tick(5);
    assert!(r.exec.busy());
    r.input(1, Input::Clear);
    r.tick(1);
    assert_eq!(r.take(1), Some(Output::Cleared(1)));
    assert!(!r.exec.busy());
    assert_eq!(r.meter.core.snapshot().trigger, TriggerState::Idle, "the measurement aborted");
    assert_eq!(r.q("*OPC?"), "1");
}

#[test]
fn a_session_closing_in_a_read_aborts_it_and_the_last_hands_the_meter_back() {
    let mut r = Rig::new(Language::Truevolt);
    r.input(2, Input::Opened);
    r.cmd("SAMP:COUN 1000");
    r.send(1, "READ?");
    r.tick(5);
    r.input(1, Input::Closed);
    r.tick(1);
    assert!(!r.exec.busy());
    assert_eq!(r.meter.mode, RemoteMode::Remote, "session 2 is still there");
    assert_eq!(r.ask(2, "*IDN?").as_deref(), Some("RIGOL TECHNOLOGIES,DM858,SER0001,OpenDM858 test"));
    r.input(2, Input::Closed);
    assert_eq!(r.meter.mode, RemoteMode::Local);
    assert_ne!(r.meter.core.snapshot().trigger, TriggerState::Idle, "running free again");
}

/// A message received whole runs in its turn, even if its client is gone by then (`echo "CONF:VOLT" | nc`); a query that
/// would wait has nobody to answer and ends, and what came after it still runs. The session ends after its last one.
#[test]
fn what_a_session_sent_before_it_closed_still_runs() {
    let mut r = Rig::new(Language::Truevolt);
    r.send(1, "CONF:RES 1000");
    r.input(1, Input::Closed);
    assert_eq!(r.meter.mode, RemoteMode::Remote, "still at work for it");
    r.tick(1);
    assert_eq!(r.meter.core.snapshot().setup.function, Function::Ohm2);
    assert_eq!((r.exec.sessions(), r.meter.mode), (0, RemoteMode::Local));
    // a READ? of a thousand readings in between
    for m in ["SAMP:COUN 1000", "READ?", "CONF:CURR:DC 1"] {
        r.send(2, m);
    }
    r.input(2, Input::Closed);
    r.tick(1);
    assert!(!r.exec.busy());
    assert_eq!(r.meter.core.snapshot().setup.function, Function::Dci);
    assert_eq!((r.exec.sessions(), r.meter.mode), (0, RemoteMode::Local));
    // behind another session's READ?, which goes on
    r.out.clear();
    r.cmd("SAMP:COUN 20");
    r.send(1, "READ?");
    r.send(3, "CONF:DIOD");
    r.input(3, Input::Closed);
    r.tick(1);
    assert_eq!(r.meter.core.snapshot().setup.function, Function::Dci, "in its turn");
    r.run();
    assert!(matches!(r.take(1), Some(Output::Done { response: Some(_), .. })), "session 1 got its readings");
    assert_eq!(r.meter.core.snapshot().setup.function, Function::Diode);
    assert_eq!(r.exec.sessions(), 1);
}

#[test]
fn remote_and_local() {
    let mut r = Rig::new(Language::Truevolt);
    assert_eq!(r.meter.mode, RemoteMode::Local);
    r.q("*IDN?");
    assert_eq!(r.meter.mode, RemoteMode::Remote);
    // an identification leaves the meter running free; CONFigure takes the trigger
    assert_ne!(r.meter.core.snapshot().trigger, TriggerState::Idle);
    r.cmd("CONF:VOLT");
    assert_eq!(r.meter.core.snapshot().trigger, TriggerState::Idle);
    assert!(r.exec.local(&mut r.meter));
    assert_eq!(r.meter.mode, RemoteMode::Local);
    assert_ne!(r.meter.core.snapshot().trigger, TriggerState::Idle, "LOCAL runs it free");
    r.cmd("SYST:LOC");
    assert_eq!(r.meter.mode, RemoteMode::Local);
}

#[test]
fn the_34401a_language() {
    let mut r = Rig::new(Language::Hp34401a);
    assert_eq!(r.q("SYST:VERS?"), "1991.0");
    r.cmd("CONF:VOLT:DC 10");
    r.cmd("CALC:FUNC NULL;STAT ON");
    assert_eq!(r.q("CALC:FUNC?"), "NULL");
    assert_eq!(r.q("CALC:STAT?"), "1");
    r.cmd("CALC:NULL:OFFS 0.234567");
    let v = r.num("READ?");
    assert!((v - 1.0).abs() < 1e-3, "{v}");
    r.cmd("CALC:FUNC AVER;:SAMP:COUN 5");
    r.q("READ?");
    assert_eq!(r.q("CALC:AVER:COUN?"), "+5");
    // the RS-232 lockout: the panel cannot take the meter back
    r.cmd("SYST:RWL");
    assert_eq!(r.meter.mode, RemoteMode::Lockout);
    assert!(!r.exec.local(&mut r.meter));
    r.cmd("SYST:LOC");
    assert_eq!(r.meter.mode, RemoteMode::Local);
    // Truevolt-only commands are not in this language
    r.cmd("CALC:SCAL:FUNC DB");
    assert_eq!(r.errors(1), vec![code::UNDEFINED_HEADER]);
    assert!(r.errors(1).is_empty());
}

#[test]
fn a_query_interrupted_and_a_read_with_nothing_to_read() {
    let mut r = Rig::new(Language::Truevolt);
    r.input(1, Input::Message { bytes: b"*IDN?".to_vec(), interrupted: true });
    r.run();
    r.take(1);
    r.input(1, Input::Unterminated);
    assert_eq!(r.errors(1), vec![code::QUERY_INTERRUPTED, code::QUERY_UNTERMINATED]);
    r.input(1, Input::Overflow);
    r.run();
    assert_eq!(r.take(1), Some(Output::Done { session: 1, response: None }));
    assert_eq!(r.errors(1), vec![code::TOO_MUCH_DATA]);
}

#[test]
fn the_system_answers() {
    let mut r = Rig::new(Language::Truevolt);
    assert_eq!(r.q("SYST:UPT?"), "+1,+2,+3,+4");
    assert_eq!(r.q("SYST:DATE?"), "+2026,+12,+15");
    assert_eq!(r.q("SYST:COMM:LAN:IPAD?"), "\"10.0.0.2\"");
    assert_eq!(r.q("SYST:COMM:LAN:DNS1?"), "\"10.0.0.1\"");
    assert_eq!(r.q("SYST:COMM:LAN:DNS2?"), "\"\"");
    assert_eq!(r.q("SYST:COMM:LAN:MAC?"), "\"00:00:5E:00:53:01\"");
    assert_eq!(r.q("SYST:LFR?"), "+50");
    r.cmd("SYST:BEEP");
    assert_eq!(r.meter.beeps, 1);
    r.cmd("SYST:COMM:LAN:IPAD \"10.0.0.9\"");
    assert_eq!(r.errors(1), vec![code::COMMAND_PROTECTED]);
    let help = r.q("SYST:HELP?");
    assert!(help.starts_with('#'));
    assert!(help.contains(":ABORt/nquery/"));
    assert!(help.contains(":SYSTem:HELP?/qonly/"));
    let shot = r.q("HCOP:SDUM:DATA?");
    assert!(shot.starts_with("#19"), "{shot}");
}

#[test]
fn units_of_temperature() {
    let mut r = Rig::with_input(Language::Truevolt, 25.0);
    r.meter.sim.set_all(25.0);
    r.cmd("CONF:TEMP TC,K");
    assert_eq!(r.q("TEMP:TRAN:TYPE?"), "TC");
    assert_eq!(r.q("TEMP:TRAN:TC:TYPE?"), "K");
    // back to the thermocouple for the readings below (FRTD and FTH: tests::four_wire_sensors)
    r.cmd("TEMP:TRAN:TYPE TC");
    let c = r.num("READ?");
    assert!((c - 25.0).abs() < 1.0, "{c}");
    // the core reads in the unit: the readings, the last one with its unit, the null value set in it
    r.cmd("UNIT:TEMP F");
    assert_eq!(r.q("UNIT:TEMP?"), "F");
    let f = r.num("READ?");
    assert!((f - (c * 1.8 + 32.0)).abs() < 1.0, "{c} C, {f} F");
    assert!(r.q("DATA:LAST?").ends_with(" F"), "{}", r.q("DATA:LAST?"));
    r.cmd("TEMP:NULL:VAL 70");
    r.cmd("TEMP:NULL ON");
    let rel = r.num("READ?");
    assert!((rel - (f - 70.0)).abs() < 1.0, "{rel}");
    // to kelvin: the null value follows, so the reading through it is the same difference
    r.cmd("UNIT:TEMP K");
    assert!((r.num("TEMP:NULL:VAL?") - (273.15 + (70.0 - 32.0) / 1.8)).abs() < 1e-6);
    let k = r.num("READ?");
    assert!((k - rel / 1.8).abs() < 0.6, "{rel} F, {k} K");
    assert!(r.errors(1).is_empty());
}

/// A user's sensor's readings are in its own unit: TYPE? says USER, USER:UNIT? names the unit and DATA:LAST? writes
/// it; they are no temperatures, so the temperature unit leaves them as they are. The meter picks the sensor (here
/// the core is told, as the meter's controls tell it).
#[test]
fn a_users_sensor_has_its_own_unit() {
    use crate::core::curve::{Shape, UnitText, UserCurve};
    use crate::core::sensor::SensorParams;
    use opendm858_hal::dm858::sensor::SensorType;
    let mut r = Rig::new(Language::Truevolt);
    assert_eq!(r.q("TEMP:TRAN:USER:UNIT?"), "\"\"", "no user's sensor");
    let core = Arc::clone(&r.meter.core);
    core.call(Command::Function(Function::Sensor)).unwrap();
    let p = core.snapshot().setup.sensor_params;
    let unit = UnitText::new("bar");
    core.call(Command::SensorParams(SensorParams { user_input: Function::Dcv, user_unit: unit, ..p })).unwrap();
    let curve = UserCurve::new(Function::Dcv, &[(0.0, 0.0), (2.0, 20.0)], Shape::Lines).unwrap();
    core.call(Command::UserCurve(Some(Arc::new(curve)))).unwrap();
    core.call(Command::Sensor(SensorType::User)).unwrap();
    assert_eq!(r.q("TEMP:TRAN:TYPE?"), "USER");
    assert_eq!(r.q("TEMP:TRAN:USER:UNIT?"), "\"bar\"");
    let v = r.num("READ?");
    assert!((v - 12.345_67).abs() < 1e-3, "1.234567 V is 12.34567 bar: {v}");
    let last = r.q("DATA:LAST?");
    assert!(last.ends_with(" bar"), "{last}");
    r.cmd("UNIT:TEMP F");
    assert!((r.num("READ?") - v).abs() < 1e-3, "no temperature: not converted");
    assert!(r.q("DATA:LAST?").ends_with(" bar"));
    // nor its null value, on or off
    for (state, unit, want) in [("ON", "K", v - 2.0), ("OFF", "F", v)] {
        r.cmd("TEMP:NULL:VAL 2");
        r.cmd(&format!("TEMP:NULL {state}"));
        r.cmd(&format!("UNIT:TEMP {unit}"));
        assert_eq!(r.num("TEMP:NULL:VAL?"), 2.0, "{state}");
        assert!((r.num("READ?") - want).abs() < 1e-3, "{state}");
    }
    r.cmd("TEMP:TRAN:USER:UNIT kg");
    assert_eq!(r.errors(1), vec![code::UNDEFINED_HEADER], "the meter's own setting: a query only");
    // a thermocouple again: its readings are temperatures, and the unit names none
    r.cmd("TEMP:TRAN:TYPE TC");
    assert_eq!(r.q("TEMP:TRAN:USER:UNIT?"), "\"\"");
    assert!(r.q("DATA:LAST?").ends_with(" F"));
}

/// Every header of Keysight's quick reference is known: done, or refused with its error - never "undefined".
#[test]
fn every_truevolt_command_is_known() {
    let mut r = Rig::new(Language::Truevolt);
    let list = include_str!("truevolt-commands.txt");
    let mut checked = 0;
    for line in list.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let (pattern, query) = match line.strip_suffix('?') {
            Some(p) => (p, true),
            None => (line, false),
        };
        let p = Pattern::new(pattern);
        for header in [p.long_form(), p.short_form()] {
            let msg = format!("{header}{}", if query { "?" } else { "" });
            r.send(1, &msg);
            r.run();
            r.take(1);
            for e in r.errors(1) {
                assert!(e != code::UNDEFINED_HEADER && e != code::HEADER_SUFFIX, "{msg}: {e}");
            }
            // a command run with no parameters must not have broken anything for the next
            r.cmd("*RST;*CLS");
            checked += 1;
        }
    }
    assert!(checked > 900, "{checked}");
}

#[test]
fn four_wire_sensors_and_the_reference_junction() {
    let mut r = Rig::with_input(Language::Truevolt, 100.0);
    // a 4-wire RTD: FRTD, measured with the sense pair; back to two wires with RTD
    r.cmd("CONF:TEMP FRTD,85");
    assert_eq!(r.q("TEMP:TRAN:TYPE?"), "FRTD");
    assert!(r.q("CONF?").contains("FRTD,85"), "{}", r.q("CONF?"));
    r.cmd("TEMP:TRAN:TYPE RTD");
    assert_eq!(r.q("TEMP:TRAN:TYPE?"), "RTD");
    // its alpha by CONF's type: 92 is the ITS-90 laboratory curve
    r.cmd("CONF:TEMP RTD,92");
    assert!(r.q("CONF?").contains("RTD,92"), "{}", r.q("CONF?"));
    r.cmd("CONF:TEMP RTD,89");
    assert_eq!(r.errors(1), vec![code::ILLEGAL_PARAMETER_VALUE], "no 389 curve");
    // a thermistor on four wires, a YSI curve by its resistance at 25 C
    r.cmd("CONF:TEMP FTH,10000");
    assert_eq!(r.q("TEMP:TRAN:TYPE?"), "FTH");
    assert!(r.q("CONF?").contains("FTH,10000"), "{}", r.q("CONF?"));
    // the thermocouple's reference junction: the meter's own, or a temperature fixed in C
    r.cmd("CONF:TEMP TC,K");
    assert_eq!(r.q("TEMP:TRAN:TC:RJUN:TYPE?"), "INT");
    assert_eq!(r.num("TEMP:TRAN:TC:RJUN?"), 20.0, "Keysight's default");
    r.cmd("TEMP:TRAN:TC:RJUN 0");
    r.cmd("TEMP:TRAN:TC:RJUN:TYPE FIX");
    assert_eq!(r.q("TEMP:TRAN:TC:RJUN:TYPE?"), "FIX");
    assert_eq!(r.num("TEMP:TRAN:TC:RJUN?"), 0.0);
    // the fixed temperature stays while the meter's own junction is used
    r.cmd("TEMP:TRAN:TC:RJUN:TYPE INT");
    assert_eq!(r.num("TEMP:TRAN:TC:RJUN?"), 0.0);
    assert_eq!(r.num("TEMP:TRAN:TC:RJUN? MAX"), 80.0);
    assert!(r.errors(0).is_empty());
}
