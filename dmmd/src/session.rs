// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The DM858 daemon: one [`Meter`] and one front end, shared by the SCPI server, the measurement loop and panel input.
//!
//! Runs against the simulated front end on a PC, or a real [`StockFrontEnd`] on the target (Linux) when built with
//! hardware support.

use std::collections::VecDeque;

use opendm858_dmm::engine::Calculation;
use opendm858_dmm::scpi::{self, CommandSet, Extreme, Request};
use opendm858_dmm::{scpi_number, Function, Meter, Range, Rate, Reading};
use opendm858_hal::dm858::frontend::{AdRaw, Config, FrontEnd, FrontEndError, RawReading, Sim};
use opendm858_hal::dm858::range as hal_range;
use opendm858_hal::dm858::thermal::SocThermal;

#[cfg(target_os = "linux")]
use opendm858_hal::dm858::stock_hw::{ActuationPolicy, Noop595, Shift595, StockFrontEnd, Sysfs595};

/// What the daemon answers to `*IDN?`. The serial and firmware strings are placeholders until a unit is probed.
pub const IDN: &str = "RIGOL TECHNOLOGIES,DM858,DM858000000000,0.1.0-oos";

/// Measurement front end: simulator or real hardware.
pub enum Front {
    Sim(Sim),
    // boxed: the hardware front end is many times the simulator's size
    #[cfg(target_os = "linux")]
    Hw(Box<StockFrontEnd<Box<dyn Shift595>>>),
}

impl Front {
    pub fn sim(input: f64) -> Self {
        let mut s = Sim::new();
        s.set_input(input);
        Front::Sim(s)
    }

    #[cfg(target_os = "linux")]
    pub fn hardware(
        spi_path: &str,
        actuate_hy3131: bool,
        actuate_595: bool,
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
        Ok(Front::Hw(Box::new(hw)))
    }

    pub fn is_sim(&self) -> bool {
        matches!(self, Front::Sim(_))
    }

    pub fn set_input(&mut self, v: f64) -> Result<(), String> {
        match self {
            Front::Sim(s) => {
                s.set_input(v);
                Ok(())
            }
            #[cfg(target_os = "linux")]
            Front::Hw(_) => Err("input is only supported with the simulated front end".into()),
        }
    }

    #[cfg(test)]
    pub fn input(&self) -> Option<f64> {
        match self {
            Front::Sim(s) => Some(s.input()),
            #[cfg(target_os = "linux")]
            Front::Hw(_) => None,
        }
    }

    pub fn read_ad_raw(&mut self) -> Result<AdRaw, FrontEndError> {
        match self {
            Front::Sim(s) => s.read_ad_raw(),
            #[cfg(target_os = "linux")]
            Front::Hw(h) => h.read_ad_raw(),
        }
    }

    pub fn hw_last_error(&self) -> Option<&str> {
        #[cfg(target_os = "linux")]
        {
            match self {
                Front::Hw(h) => h.last_error.as_deref(),
                _ => None,
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }

    #[cfg(target_os = "linux")]
    pub fn hw_info(&self) -> Option<String> {
        match self {
            Front::Hw(h) => {
                let p = h.policy();
                let mut s = format!("hy3131={}, 595={}", p.hy3131, p.shift595);
                if let Some(st) = h.last_stock.as_ref() {
                    s.push_str(&format!(", m_595=0x{:02x}", st.m595));
                }
                if let Some(e) = h.last_error.as_ref() {
                    s.push_str(&format!(", last_error={e}"));
                }
                Some(s)
            }
            _ => None,
        }
    }
}

impl FrontEnd for Front {
    fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
        match self {
            Front::Sim(s) => s.configure(config),
            #[cfg(target_os = "linux")]
            Front::Hw(h) => h.configure(config),
        }
    }

    fn read(&mut self) -> Result<Option<RawReading>, FrontEndError> {
        match self {
            Front::Sim(s) => s.read(),
            #[cfg(target_os = "linux")]
            Front::Hw(h) => h.read(),
        }
    }

    fn config(&self) -> Config {
        match self {
            Front::Sim(s) => s.config(),
            #[cfg(target_os = "linux")]
            Front::Hw(h) => h.config(),
        }
    }

    fn read_ad_raw(&mut self) -> Result<AdRaw, FrontEndError> {
        Front::read_ad_raw(self)
    }
}

/// Shared daemon state.
pub struct Session {
    pub meter: Meter,
    pub front: Front,
    pub command_set: CommandSet,
    /// The display is on by default; `DISP OFF` stops the measurement-loop printout.
    pub display: bool,
    pub beep: bool,
    /// The SoC temperature sensor for `SYST:TEMP?` (`None` where the kernel exposes no zone); replaceable in tests.
    pub thermal: Option<SocThermal>,
    errors: VecDeque<(i32, String)>,
}

impl Session {
    pub fn new(command_set: CommandSet, input: f64) -> Self {
        Self::with_front(command_set, Front::sim(input))
    }

    pub fn with_front(command_set: CommandSet, front: Front) -> Self {
        Self {
            meter: Meter::new(),
            front,
            command_set,
            display: true,
            beep: true,
            thermal: SocThermal::discover(),
            errors: VecDeque::new(),
        }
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
                Err(message) => {
                    self.push_error(-222, &message);
                    if query {
                        out.push(format!("-222,\"{}\"", escape(&message)));
                    }
                }
            }
        }
        out
    }

    fn execute(&mut self, request: Request) -> Result<Option<String>, String> {
        match request {
            Request::Identify => Ok(Some(IDN.into())),
            Request::Reset => {
                self.meter = Meter::new();
                self.display = true;
                self.beep = true;
                self.errors.clear();
                Ok(None)
            }
            Request::ClearStatus => {
                self.errors.clear();
                Ok(None)
            }
            Request::OperationComplete => Ok(Some("1".into())),
            Request::Error => {
                let (code, text) = self.errors.pop_front().unwrap_or((0, "No error".into()));
                Ok(Some(format!("{code},\"{}\"", escape(&text))))
            }

            Request::SetFunction(f) => {
                self.meter.set_function(f);
                Ok(None)
            }
            Request::GetFunction => Ok(Some(function_name(self.command_set, self.meter.settings().function))),
            Request::Configure(f, range) => {
                self.meter.set_function(f);
                if let Some(range) = range {
                    self.meter.set_range(range)?;
                }
                Ok(None)
            }
            Request::Measure { function, range } => {
                if let Some(f) = function {
                    self.meter.set_function(f);
                }
                if let Some(r) = range {
                    self.meter.set_range(r)?;
                }
                Ok(Some(self.read_block()?))
            }

            Request::SetRange { function, range } => {
                if let Some(f) = function {
                    self.meter.set_function(f);
                }
                self.meter.set_range(range)?;
                Ok(None)
            }
            Request::SetRangeValue(value) => {
                let f = self.meter.settings().function;
                let index = resolve_range(f, value)?;
                self.meter.set_range(Range::Index(index))?;
                Ok(None)
            }
            Request::SetRangeExtreme(extreme) => {
                let f = self.meter.settings().function;
                let count = hal_range::range_count(f.wire());
                if count == 0 {
                    return Err(format!("no range table for {}", f.name()));
                }
                let index = match extreme {
                    Extreme::Min => 0,
                    Extreme::Max => (count - 1) as u8,
                };
                self.meter.set_range(Range::Index(index))?;
                Ok(None)
            }
            Request::GetRange(_) => {
                // The prototype keeps one range setting, not one per function; the function path is accepted but the
                // current setting is what a query returns.
                let range = self.meter.settings().range;
                Ok(Some(match range {
                    Range::Auto => "AUTO".into(),
                    Range::Index(i) => {
                        let fs = hal_range::full_scale(self.meter.settings().function.wire(), i as i8);
                        if fs > 0.0 {
                            scpi_number(fs, 6)
                        } else {
                            i.to_string()
                        }
                    }
                }))
            }
            Request::SetAutoRange(on) => {
                let range = if on { Range::Auto } else { Range::Index(0) };
                self.meter.set_range(range)?;
                Ok(None)
            }
            Request::GetAutoRange => {
                Ok(Some(if self.meter.settings().range == Range::Auto { "1" } else { "0" }.into()))
            }

            Request::SetRate(rate) => {
                self.meter.set_rate(rate);
                Ok(None)
            }
            Request::GetRate => Ok(Some(self.meter.settings().rate.name().to_string())),
            Request::SetDigits(digits) => {
                self.meter.set_digits(digits);
                Ok(None)
            }
            Request::GetDigits => Ok(Some(self.meter.settings().digits.to_string())),

            Request::SetTriggerSource(source) => {
                self.meter.set_trigger_source(source);
                Ok(None)
            }
            Request::GetTriggerSource => Ok(Some(self.meter.trigger_source().name().into())),
            Request::SetSampleCount(n) => {
                self.meter.set_sample_count(n)?;
                Ok(None)
            }
            Request::GetSampleCount => Ok(Some(self.meter.sample_count().to_string())),

            Request::Read => Ok(Some(self.read_block()?)),
            Request::Fetch => match self.meter.last() {
                Some(r) => Ok(Some(r.scpi(self.meter.settings().digits))),
                None => Err("no reading yet".into()),
            },
            Request::Trigger => {
                let _ = self.meter.measure(&mut self.front).map_err(|e| e.to_string())?;
                Ok(None)
            }

            Request::SetCalculation(c) => {
                self.meter.set_calculation(c)?;
                Ok(None)
            }
            Request::GetCalculation => Ok(Some(self.meter.calculation().name().into())),
            Request::SetReference(reference) => {
                match reference {
                    Some(v) => self.meter.set_reference(v),
                    None => self.meter.clear_reference(),
                }
                Ok(None)
            }
            Request::Zero => {
                self.meter.zero()?;
                Ok(None)
            }
            Request::GetReference => {
                Ok(Some(scpi_number(self.meter.reference().unwrap_or(0.0), 6)))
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
                None => Err("no internal temperature sensor".into()),
            },
            Request::GetColdJunctionTemp => match self.meter.last().and_then(|r| r.internal_temp_c) {
                Some(c) => Ok(Some(scpi_number(c, 2))),
                None => Err("no cold-junction data (Sensor function only)".into()),
            },
        }
    }

    /// Takes one block of readings and formats it as SCPI.
    fn read_block(&mut self) -> Result<String, String> {
        let readings = self.meter.measure_block(&mut self.front).map_err(|e| e.to_string())?;
        if readings.is_empty() {
            return Err("meter is holding".into());
        }
        let digits = self.meter.settings().digits;
        Ok(readings.iter().map(|r| r.scpi(digits)).collect::<Vec<_>>().join(","))
    }

    /// One tick of the measurement loop; `None` while holding or with the display off.
    /// On hardware front ends, decoded reads may be unavailable (NotImplemented) while configuration is still applied.
    pub fn tick(&mut self) -> Option<String> {
        if !self.display {
            return None;
        }
        match self.meter.measure(&mut self.front) {
            Ok(Some(reading)) => Some(self.status_line(&reading)),
            Ok(None) => None,
            Err(FrontEndError::NotImplemented) if !self.front.is_sim() => {
                // Config may have been applied; report state instead of a decoded reading.
                let s = self.meter.settings();
                let range = match s.range {
                    Range::Auto => "auto".to_string(),
                    Range::Index(i) => format!("#{i}"),
                };
                if let Some(e) = self.front.hw_last_error() {
                    Some(format!("[{}] config error: {e}  {range}  {}", s.function.name(), s.rate.name()))
                } else {
                    Some(format!("[{}] (no decoded read)  {range}  {}", s.function.name(), s.rate.name()))
                }
            }
            Err(_) => None,
        }
    }

    /// The line the prototype prints for a reading: function, value, range, rate, calculation.
    pub fn status_line(&self, reading: &Reading) -> String {
        let s = self.meter.settings();
        let range = match s.range {
            Range::Auto => "auto".to_string(),
            Range::Index(i) => format!("#{i}"),
        };
        let calc = match self.meter.calculation() {
            Calculation::None => String::new(),
            c => format!("  {}", c.name()),
        };
        format!("[{}] {:>12}  {range:>4}  {}{calc}", s.function.name(), reading.display(), s.rate.name())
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
        let result: Result<Option<String>, String> = match lower.as_str() {
            "dcv" | "acv" | "dci" | "aci" | "ohm" | "ohm2" | "ohm4" | "cap" | "cont" | "diode" | "period"
            | "freq" | "sensor" | "2wr" | "4wr" | "temp" => scpi::parse_function(cmd)
                .map(|f| {
                    self.meter.set_function(f);
                    None
                })
                .map_err(|e| e.to_string()),
            "range" => {
                if arg.eq_ignore_ascii_case("auto") {
                    self.meter.set_range(Range::Auto).map(|_| None).map_err(str::to_string)
                } else {
                    arg.parse::<u8>()
                        .map_err(|_| "range expects an index or auto".to_string())
                        .and_then(|i| self.meter.set_range(Range::Index(i)).map(|_| None).map_err(str::to_string))
                }
            }
            "auto" => {
                let next = if self.meter.settings().range == Range::Auto {
                    Range::Index(0)
                } else {
                    Range::Auto
                };
                self.meter.set_range(next).map(|_| None).map_err(str::to_string)
            }
            "rate" => Rate::parse(arg)
                .map(|r| {
                    self.meter.set_rate(r);
                    None
                })
                .ok_or_else(|| "rate expects S, M or F".to_string()),
            "digits" => arg
                .parse::<u8>()
                .map(|d| {
                    self.meter.set_digits(d);
                    None
                })
                .map_err(|_| "digits expects a number".to_string()),
            "run" | "resume" => {
                self.meter.resume();
                Ok(None)
            }
            "hold" => {
                self.meter.hold();
                Ok(None)
            }
            "single" => {
                self.meter.single();
                Ok(None)
            }
            "rel" | "zero" => match self.meter.zero() {
                Ok(_) => Ok(None),
                Err(e) => Err(e.into()),
            },
            "reloff" => {
                self.meter.clear_reference();
                Ok(None)
            }
            "calc" => Calculation::parse(arg)
                .ok_or_else(|| format!("calc expects one of NONE REL DB DBM MIN MAX AVERAGE TOTAL; got {arg}"))
                .and_then(|c| self.meter.set_calculation(c).map(|_| None).map_err(str::to_string)),
            "input" => arg
                .parse::<f64>()
                .map_err(|_| "input expects a number".to_string())
                .and_then(|v| self.front.set_input(v).map(|_| None)),
            "display" => {
                self.display = !self.display;
                Ok(None)
            }
            "adraw" => match self.front.read_ad_raw() {
                Ok(ad) => {
                    let hex = ad.as_slice().iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
                    Ok(Some(format!("AD: {hex}")))
                }
                Err(e) => Err(format!("adraw: {e}")),
            },
            "hw" => {
                #[cfg(target_os = "linux")]
                {
                    if let Some(info) = self.front.hw_info() {
                        Ok(Some(info))
                    } else {
                        Ok(Some("simulated front end".into()))
                    }
                }
                #[cfg(not(target_os = "linux"))]
                {
                    Ok(Some(if self.front.is_sim() { "simulated front end".into() } else { "hardware".into() }))
                }
            }
            "help" => Ok(Some(
                "keys: dcv acv dci aci 2wr 4wr cap cont diode period freq sensor | \
                 range <n|auto> auto rate <S|M|F> digits <n> | run hold single | rel reloff calc <name> | \
                 input <value> display adraw hw quit"
                    .into(),
            )),
            _ => Err(format!("unknown panel command: {cmd}")),
        };
        match result {
            Ok(Some(text)) => text,
            Ok(None) => String::new(),
            Err(e) => format!("error: {e}"),
        }
    }

    fn push_error(&mut self, code: i32, text: &str) {
        if self.errors.len() >= 32 {
            self.errors.pop_front();
        }
        self.errors.push_back((code, text.to_string()));
    }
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

fn bool_num(b: bool) -> String {
    if b { "1" } else { "0" }.into()
}

/// SCPI strings are double-quoted; an embedded quote is doubled.
fn escape(s: &str) -> String {
    s.replace('"', "\"\"")
}

impl Default for Session {
    fn default() -> Self {
        Self::new(CommandSet::Rigol, 1.234_567)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identify_and_reset() {
        let mut s = Session::default();
        assert_eq!(s.execute_line("*IDN?"), vec![IDN.to_string()]);
        assert_eq!(s.execute_line("*OPC?"), vec!["1".to_string()]);
        assert_eq!(s.execute_line("*CLS"), Vec::<String>::new());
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
        assert_eq!(
            s.execute_line("SYST:TEMP?"),
            vec!["-222,\"no internal temperature sensor\"".to_string()]
        );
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
        assert!(out[0].contains('E'), "{}", out[0]);
        assert!(!out[0].starts_with('-'), "{}", out[0]);
    }

    #[test]
    fn function_and_range_round_trip() {
        let mut s = Session::default();
        s.execute_line(":FUNC ACV");
        assert_eq!(s.execute_line(":FUNC?"), vec!["ACV".to_string()]);
        s.execute_line(":RANG 10");
        assert_eq!(s.meter.settings().range, Range::Index(2));
        s.execute_line(":RANG:AUTO ON");
        assert_eq!(s.execute_line(":RANG?"), vec!["AUTO".to_string()]);
        assert_eq!(s.execute_line(":RANG:AUTO?"), vec!["1".to_string()]);
    }

    #[test]
    fn engineering_range_value_is_resolved() {
        let mut s = Session::default();
        s.execute_line(":RANG 0.5");
        assert_eq!(s.meter.settings().range, Range::Index(1));
        s.execute_line(":RANG 800");
        assert_eq!(s.meter.settings().range, Range::Index(4)); // 1000 V
    }

    #[test]
    fn function_qualified_range_switches_the_function() {
        let mut s = Session::default();
        s.execute_line(":FUNC ACV");
        s.execute_line(":VOLT:DC:RANG 0.5");
        assert_eq!(s.meter.settings().function, Function::Dcv);
        assert_eq!(s.meter.settings().range, Range::Index(1));
    }

    #[test]
    fn fluke_commands_reach_the_meter() {
        let mut s = Session::new(CommandSet::Fluke, 2.5);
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
    fn holding_blocks_reads() {
        let mut s = Session::default();
        s.execute_line(":READ?");
        s.panel_command("hold");
        let out = s.execute_line(":READ?");
        assert!(out[0].starts_with("-222"), "{}", out[0]);
        s.panel_command("run");
        assert!(!s.execute_line(":READ?")[0].starts_with('-'));
    }

    #[test]
    fn rel_uses_last_reading() {
        let mut s = Session::default();
        s.front.set_input(5.0).unwrap();
        s.execute_line(":READ?");
        s.execute_line(":CALC:REL:STAT ON");
        assert_eq!(s.meter.reference(), Some(5.0));
        s.execute_line(":CALC:FUNC REL");
        let out = s.execute_line(":READ?");
        assert!(out[0].starts_with("0.0"), "{}", out[0]);
    }

    #[test]
    fn panel_keys_select_functions() {
        let mut s = Session::default();
        s.panel_command("4wr");
        assert_eq!(s.meter.settings().function, Function::Ohm4);
        s.panel_command("rate f");
        assert_eq!(s.meter.settings().rate, Rate::Fast);
        s.panel_command("range auto");
        assert_eq!(s.meter.settings().range, Range::Auto);
        s.panel_command("input 12.5");
        assert_eq!(s.front.input(), Some(12.5));
    }
}
