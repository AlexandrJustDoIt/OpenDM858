// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! SCPI for the DM858, for the three command sets the stock app offers.
//!
//! The app's `ScpiCmdEnum` has `SCPI_CMD_RIGOL = 0`, `SCPI_CMD_AGILENT = 1`, `SCPI_CMD_FLUKE = 2`; the AGILENT set is
//! the 34401A language and the FLUKE set is the Fluke 45 language.
//!
//! This module is a parser and a request table only. It does not own the meter; the daemon executes [`Request`] against
//! [`crate::Meter`] and formats the answer. Keeping it separate makes every accepted command a unit test on the host.
//!
//! The implemented subset is what a meter needs to be useful over the wire: identification, reset, error queue,
//! function/range/rate selection, autorange, digits, trigger source and count, sample count, `READ?`/`FETCh?`, the
//! calculation selection, the relative reference, display and beeper, and the internal and cold-junction
//! temperatures (`SYST:TEMP?`, `SYST:TEMP:CJ?`) so a logger can record a reading together with the temperature.
//! Commands that are not in the subset are rejected with an error instead of being ignored, so a client notices.

use crate::core::math;
use crate::{Calculation, TriggerSource};
use crate::settings::{Function, Range, Rate};
use opendm858_hal::dm858::range as hal_range;

/// The SCPI language a client speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandSet {
    /// Rigol DM series.
    Rigol,
    /// Agilent/Keysight 34401A.
    Agilent,
    /// Fluke 45.
    Fluke,
}

impl CommandSet {
    /// The stock app's `ScpiCmdEnum` value.
    pub const fn app_value(self) -> u8 {
        match self {
            Self::Rigol => 0,
            Self::Agilent => 1,
            Self::Fluke => 2,
        }
    }

    pub const fn from_app_value(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Rigol),
            1 => Some(Self::Agilent),
            2 => Some(Self::Fluke),
            _ => None,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "RIGOL" | "DM858" => Some(Self::Rigol),
            "AGILENT" | "34401A" => Some(Self::Agilent),
            "FLUKE" | "FLUKE45" | "45" => Some(Self::Fluke),
            _ => None,
        }
    }
}

/// One parsed command or query.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Identify,
    Reset,
    ClearStatus,
    OperationComplete,
    Error,

    SetFunction(Function),
    GetFunction,
    /// `CONF...`: select a function and optionally a range, without taking a reading.
    Configure(Function, Option<Range>),
    /// `MEAS...?`: select the function/range and take (a block of) readings.
    Measure { function: Option<Function>, range: Option<Range> },

    SetRange { function: Option<Function>, range: Range },
    /// Engineering value for the current function, e.g. `RANG 10` = the 10 V range.
    SetRangeValue(f64),
    /// Lowest or highest range of the current function.
    SetRangeExtreme(Extreme),
    GetRange(Option<Function>),
    SetAutoRange(bool),
    GetAutoRange,

    SetRate(Rate),
    GetRate,
    SetDigits(u8),
    GetDigits,
    /// `CONFigure?`: the function, its range and the read-out's resolution, as the stock answers them.
    GetConfiguration,
    /// `[SENSe:]<function>:NPLC?`: the rate as the stock's integration time in power-line cycles.
    GetNplc,

    SetTriggerSource(TriggerSource),
    GetTriggerSource,
    /// `TRIG:COUN`: triggers before the model idles; `None` is `INF`.
    SetTriggerCount(Option<u32>),
    GetTriggerCount,
    /// `TRIG:DEL`: seconds from a trigger to its first reading.
    SetTriggerDelay(f64),
    GetTriggerDelay,
    /// `SAMP:COUN`: readings per trigger.
    SetSampleCount(u32),
    GetSampleCount,
    /// `INIT`: arms the trigger model; `FETC?` returns what it takes.
    Init,
    /// `ABOR`: stops the trigger model.
    Abort,

    Read,
    Fetch,
    Trigger,

    /// `CALC:FUNC`: one of the stock's calculations, REL among them - the one or the other: REL with no calculation
    /// beside it, or a calculation with REL off.
    SetCalculation { calc: Calculation, rel: bool },
    GetCalculation,
    /// `CALC:REL:STAT`: REL on, zeroed on the last reading (the front-panel REL key), or off - beside the calculation.
    SetRel(bool),
    GetRel,
    /// `CALC:REL:REF`: `Some` sets the reference, `None` clears it.
    SetReference(Option<f64>),
    GetReference,
    /// `CALC:SCAL:DB:REF`: dB's reference, a power in dBm (MIN, MAX and DEF its ends and its start).
    SetDbReference(f64),
    GetDbReference,
    /// `CALC:SCAL:DBM:REF`: the reference resistance of dBm and dB, ohm.
    SetDbmReference(f64),
    GetDbmReference,

    /// `CALC:AVER[:STAT] ON|OFF`: the statistics on or off (off at power-on, as on the stock DM858).
    SetStatistics(bool),
    GetStatistics,
    /// `CALC:AVER:ALL?`: the average, the standard deviation, the minimum and the maximum (the DM858's order).
    StatisticsAll,
    /// `CALC:AVER:AVER?`, `:COUN?`, `:MAX?`, `:MIN?`, `:SDEV?`.
    StatisticsAverage,
    StatisticsCount,
    StatisticsMaximum,
    StatisticsMinimum,
    StatisticsDeviation,
    /// `CALC:AVER:CLE[:IMM]`: clears the statistics (not the readings).
    ClearStatistics,

    SetDisplay(bool),
    GetDisplay,
    SetBeep(bool),
    GetBeep,

    /// `SYST:TEMP?`: the internal (SoC) temperature in degrees C - logged with the readings for tempco work.
    GetInternalTemp,
    /// `SYST:TEMP:CJ?`: the chip's cold-junction temperature, from the Sensor function's sequence.
    GetColdJunctionTemp,
}

impl Request {
    /// True when the client expects an answer.
    pub const fn is_query(&self) -> bool {
        matches!(
            self,
            Self::Identify
                | Self::OperationComplete
                | Self::Error
                | Self::GetFunction
                | Self::Measure { .. }
                | Self::GetRange(_)
                | Self::GetAutoRange
                | Self::GetRate
                | Self::GetDigits
                | Self::GetConfiguration
                | Self::GetNplc
                | Self::GetTriggerSource
                | Self::GetSampleCount
                | Self::GetTriggerCount
                | Self::GetTriggerDelay
                | Self::Read
                | Self::Fetch
                | Self::GetCalculation
                | Self::GetReference
                | Self::GetStatistics
                | Self::StatisticsAll
                | Self::StatisticsAverage
                | Self::StatisticsCount
                | Self::StatisticsMaximum
                | Self::StatisticsMinimum
                | Self::StatisticsDeviation
                | Self::GetDisplay
                | Self::GetBeep
                | Self::GetInternalTemp
                | Self::GetColdJunctionTemp
        )
    }
}

/// Lowest or highest selectable range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extreme {
    Min,
    Max,
}

/// What a rejected command line is rejected for: the SCPI error code it is answered with. A known command with a
/// value it does not take is never an "Undefined header" (oos #516, IEEE 488.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The line or its form is wrong: a known command used as it does not go (-100, "Command error").
    Command,
    /// The command set does not know the header (-113, "Undefined header").
    UndefinedHeader,
    /// The header is known, its value is missing or not taken (-224, "Illegal parameter value").
    IllegalParameter,
}

impl ErrorKind {
    /// The SCPI error code, as in `:SYSTem:ERRor?`.
    pub fn code(self) -> i32 {
        match self {
            ErrorKind::Command => -100,
            ErrorKind::UndefinedHeader => -113,
            ErrorKind::IllegalParameter => -224,
        }
    }
}

/// A rejected command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScpiError {
    pub kind: ErrorKind,
    pub message: String,
}

impl ScpiError {
    /// A line or form that is wrong in itself (-100).
    fn new(message: impl Into<String>) -> Self {
        Self { kind: ErrorKind::Command, message: message.into() }
    }

    /// A header the command set does not know (-113).
    fn unknown(message: impl Into<String>) -> Self {
        Self { kind: ErrorKind::UndefinedHeader, message: message.into() }
    }

    /// A known header with a value it does not take (-224).
    fn illegal(message: impl Into<String>) -> Self {
        Self { kind: ErrorKind::IllegalParameter, message: message.into() }
    }

    /// The SCPI error code, as in `:SYSTem:ERRor?`.
    pub fn code(&self) -> i32 {
        self.kind.code()
    }
}

impl std::fmt::Display for ScpiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ScpiError {}

pub type Result<T> = std::result::Result<T, ScpiError>;

/// Parses one SCPI line (which may contain `;`-separated commands) for a command set.
pub fn parse_line(set: CommandSet, line: &str) -> Result<Vec<Request>> {
    let mut out = Vec::new();
    for part in line.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        out.push(parse_part(set, part)?);
    }
    if out.is_empty() {
        return Err(ScpiError::new("empty command"));
    }
    Ok(out)
}

fn parse_part(set: CommandSet, part: &str) -> Result<Request> {
    let part = part.trim();
    if let Some(rest) = part.strip_prefix('*') {
        return parse_common_short(rest);
    }

    let (cmd, args) = split_command(part);
    let cmd = normalize_command(&cmd);

    if set == CommandSet::Fluke {
        if let Some(r) = parse_fluke(&cmd, args)? {
            return Ok(r);
        }
    }
    if let Some(r) = parse_common(&cmd, args)? {
        return Ok(r);
    }
    Err(ScpiError::unknown(format!("unknown command: {part}")))
}

/// `*IDN?` and friends. The argument is the text after the `*`.
fn parse_common_short(rest: &str) -> Result<Request> {
    let up = rest.trim().to_ascii_uppercase();
    match up.as_str() {
        "IDN?" => Ok(Request::Identify),
        "RST" => Ok(Request::Reset),
        "CLS" => Ok(Request::ClearStatus),
        "OPC?" => Ok(Request::OperationComplete),
        "TRG" => Ok(Request::Trigger),
        _ => Err(ScpiError::unknown(format!("unknown common command: *{rest}"))),
    }
}

/// Commands shared by the Rigol and 34401A sets. Returns `Ok(None)` when the command is not one of them.
fn parse_common(cmd: &str, args: Option<&str>) -> Result<Option<Request>> {
    // Function selection without a path: FUNC / FUNC? / FUNCTION.
    if cmd == "FUNC" || cmd == "FUNCTION" {
        return Ok(Some(Request::SetFunction(parse_function(require(args)?)?)));
    }
    if cmd == "FUNC?" || cmd == "FUNCTION?" {
        return Ok(Some(Request::GetFunction));
    }

    if cmd == "CONF?" || cmd == "CONFIGURE?" {
        return Ok(Some(Request::GetConfiguration));
    }

    // CONFigure<path> [range]
    if let Some(rest) = cmd.strip_prefix("CONFIGURE").or_else(|| cmd.strip_prefix("CONF")) {
        let rest = rest.strip_prefix(':').unwrap_or(rest);
        let f = parse_function(rest)?;
        let range = match args {
            Some(a) => Some(parse_range(f, a)?),
            None => None,
        };
        return Ok(Some(Request::Configure(f, range)));
    }

    // MEASure<path>?
    if let Some(rest) = cmd.strip_prefix("MEASURE").or_else(|| cmd.strip_prefix("MEAS")) {
        if !rest.ends_with('?') {
            return Err(ScpiError::new("MEASure needs '?'; use CONFigure to set up without a reading"));
        }
        let rest = rest.trim_end_matches('?').trim_start_matches(':');
        let r = if rest.is_empty() {
            Request::Measure { function: None, range: None }
        } else {
            let f = parse_function(rest)?;
            Request::Measure { function: Some(f), range: None }
        };
        return Ok(Some(r));
    }

    // <FUNC>:RANGe and <FUNC>:RANGe:AUTO, with or without a question mark.
    if let Some((function, rest)) = split_function_suffix(cmd) {
        let f = Some(parse_function(function)?);
        if rest.is_empty() {
            return match args {
                None => Ok(Some(Request::GetRange(f))),
                Some(a) => Ok(Some(Request::SetRange { function: f, range: parse_range_for(f, a)? })),
            };
        }
        if rest == "AUTO" {
            return if cmd.ends_with('?') {
                Ok(Some(Request::GetAutoRange))
            } else {
                Ok(Some(Request::SetAutoRange(parse_bool(require(args)?)?)))
            };
        }
        return Err(ScpiError::unknown(format!("unsupported range path: {cmd}")));
    }

    // [SENSe:]<function>:NPLC: the stock's rate, as integration time in power-line cycles (DCV, DCI and the ohm
    // functions): 0.4, 5 and 20 are Fast, Medium and Slow.
    if let Some(function) = split_nplc(cmd) {
        let f = parse_function(function)?;
        if !matches!(f, Function::Dcv | Function::Dci | Function::Ohm2 | Function::Ohm4) {
            return Err(ScpiError::illegal("NPLC is for DCV, DCI, RES and FRES"));
        }
        return if cmd.ends_with('?') {
            Ok(Some(Request::GetNplc))
        } else {
            Ok(Some(Request::SetRate(parse_nplc(require(args)?)?)))
        };
    }

    // Generic range: RANG / RANGE / RANG:AUTO.
    if cmd == "RANG" || cmd == "RANGE" {
        return match args {
            None => Ok(Some(Request::GetRange(None))),
            Some(a) => Ok(Some(parse_generic_range(a)?)),
        };
    }
    if cmd == "RANG?" || cmd == "RANGE?" {
        return Ok(Some(Request::GetRange(None)));
    }
    if cmd == "RANG:AUTO" || cmd == "RANGE:AUTO" {
        return Ok(Some(Request::SetAutoRange(parse_bool(require(args)?)?)));
    }
    if cmd == "RANG:AUTO?" || cmd == "RANGE:AUTO?" {
        return Ok(Some(Request::GetAutoRange));
    }

    // Rate, digits, trigger, sample count.
    match cmd {
        "RATE" | "RATE:DC" => {
            return match args {
                None => Ok(Some(Request::GetRate)),
                Some(a) => Ok(Some(Request::SetRate(Rate::parse(a).ok_or_else(|| bad("rate", a))?))),
            }
        }
        "RATE?" | "RATE:DC?" => return Ok(Some(Request::GetRate)),
        "DIG" | "DIGIT" | "DIGITS" => {
            return match args {
                None => Ok(Some(Request::GetDigits)),
                Some(a) => Ok(Some(Request::SetDigits(parse_digits(a)?))),
            }
        }
        "DIG?" | "DIGIT?" | "DIGITS?" => return Ok(Some(Request::GetDigits)),
        "TRIG:SOUR" | "TRIG:SOURCE" => {
            return match args {
                None => Ok(Some(Request::GetTriggerSource)),
                Some(a) => Ok(Some(Request::SetTriggerSource(
                    TriggerSource::parse(a).ok_or_else(|| bad("trigger source", a))?,
                ))),
            }
        }
        "TRIG:SOUR?" | "TRIG:SOURCE?" => return Ok(Some(Request::GetTriggerSource)),
        "TRIG:COUN" | "TRIG:COUNT" => {
            return match args {
                None => Err(ScpiError::illegal("missing trigger count")),
                Some(a) if matches!(a.trim().to_ascii_uppercase().as_str(), "INF" | "INFINITY") => {
                    Ok(Some(Request::SetTriggerCount(None)))
                }
                Some(a) => Ok(Some(Request::SetTriggerCount(Some(parse_u32(a)?)))),
            }
        }
        "TRIG:COUN?" | "TRIG:COUNT?" => return Ok(Some(Request::GetTriggerCount)),
        "TRIG:DEL" | "TRIG:DELAY" => {
            return match args {
                None => Ok(Some(Request::GetTriggerDelay)),
                Some(a) => match parse_number(a) {
                    Some(s) if (0.0..=3600.0).contains(&s) => Ok(Some(Request::SetTriggerDelay(s))),
                    _ => Err(bad("trigger delay", a)),
                },
            }
        }
        "TRIG:DEL?" | "TRIG:DELAY?" => return Ok(Some(Request::GetTriggerDelay)),
        "INIT" | "INIT:IMM" | "INITIATE" | "INITIATE:IMMEDIATE" => return Ok(Some(Request::Init)),
        "ABOR" | "ABORT" => return Ok(Some(Request::Abort)),
        "SAMP:COUN" | "SAMPLE:COUN" => {
            return match args {
                None => Ok(Some(Request::GetSampleCount)),
                Some(a) => Ok(Some(Request::SetSampleCount(parse_u32(a)?))),
            }
        }
        "SAMP:COUN?" | "SAMPLE:COUN?" => return Ok(Some(Request::GetSampleCount)),
        "READ?" => return Ok(Some(Request::Read)),
        "FETC?" | "FETCH?" => return Ok(Some(Request::Fetch)),
        "CALC:FUNC" | "CALCULATE:FUNCTION" => {
            return match args {
                None => Ok(Some(Request::GetCalculation)),
                // the stock's REL is one of its calculations: REL on, none of the others
                Some(a) if a.trim().trim_matches('"').eq_ignore_ascii_case("REL") => {
                    Ok(Some(Request::SetCalculation { calc: Calculation::None, rel: true }))
                }
                Some(a) => Ok(Some(Request::SetCalculation {
                    calc: Calculation::parse(a).ok_or_else(|| bad("calculation", a))?,
                    rel: false,
                })),
            }
        }
        "CALC:FUNC?" | "CALCULATE:FUNCTION?" => return Ok(Some(Request::GetCalculation)),
        "CALC:REL:STAT" | "CALC:REL:STATE" => {
            return match args {
                None => Ok(Some(Request::GetRel)),
                Some(a) => Ok(Some(Request::SetRel(parse_bool(a)?))),
            }
        }
        "CALC:REL:STAT?" | "CALC:REL:STATE?" => return Ok(Some(Request::GetRel)),
        "CALC:SCAL:DB:REF" | "CALCULATE:SCALE:DB:REFERENCE" => {
            return match args {
                None => Ok(Some(Request::GetDbReference)),
                Some(a) => Ok(Some(Request::SetDbReference(parse_bounded(
                    a,
                    "dB reference",
                    (math::DB_REF_MIN, math::DB_REF_MAX),
                    math::DB_REFERENCE_DBM,
                )?))),
            }
        }
        "CALC:SCAL:DB:REF?" | "CALCULATE:SCALE:DB:REFERENCE?" => return Ok(Some(Request::GetDbReference)),
        "CALC:SCAL:DBM:REF" | "CALCULATE:SCALE:DBM:REFERENCE" => {
            return match args {
                None => Ok(Some(Request::GetDbmReference)),
                Some(a) => Ok(Some(Request::SetDbmReference(parse_bounded(
                    a,
                    "dBm reference resistance",
                    (math::DBM_OHM_MIN, math::DBM_OHM_MAX),
                    math::DBM_REFERENCE_OHM,
                )?))),
            }
        }
        "CALC:SCAL:DBM:REF?" | "CALCULATE:SCALE:DBM:REFERENCE?" => return Ok(Some(Request::GetDbmReference)),
        "CALC:REL:REF" => {
            return match args {
                None => Ok(Some(Request::GetReference)),
                Some(a) => Ok(Some(Request::SetReference(Some(parse_number(a).ok_or_else(|| bad("reference", a))?)))),
            }
        }
        "CALC:REL:REF?" => return Ok(Some(Request::GetReference)),
        "CALC:AVER" | "CALC:AVER:STAT" | "CALCULATE:AVERAGE" | "CALCULATE:AVERAGE:STATE" => {
            return match args {
                None => Ok(Some(Request::GetStatistics)),
                Some(a) => Ok(Some(Request::SetStatistics(parse_bool(a)?))),
            }
        }
        "CALC:AVER?" | "CALC:AVER:STAT?" | "CALCULATE:AVERAGE?" | "CALCULATE:AVERAGE:STATE?" => {
            return Ok(Some(Request::GetStatistics))
        }
        "CALC:AVER:ALL?" | "CALCULATE:AVERAGE:ALL?" => return Ok(Some(Request::StatisticsAll)),
        "CALC:AVER:AVER?" | "CALCULATE:AVERAGE:AVERAGE?" => return Ok(Some(Request::StatisticsAverage)),
        "CALC:AVER:COUN?" | "CALCULATE:AVERAGE:COUNT?" => return Ok(Some(Request::StatisticsCount)),
        "CALC:AVER:MAX?" | "CALCULATE:AVERAGE:MAXIMUM?" => return Ok(Some(Request::StatisticsMaximum)),
        "CALC:AVER:MIN?" | "CALCULATE:AVERAGE:MINIMUM?" => return Ok(Some(Request::StatisticsMinimum)),
        "CALC:AVER:SDEV?" | "CALCULATE:AVERAGE:SDEVIATION?" => return Ok(Some(Request::StatisticsDeviation)),
        "CALC:AVER:CLE" | "CALC:AVER:CLE:IMM" | "CALCULATE:AVERAGE:CLEAR" | "CALCULATE:AVERAGE:CLEAR:IMMEDIATE" => {
            return Ok(Some(Request::ClearStatistics))
        }
        "DISP" | "DISP:ENAB" | "DISPLAY" | "DISPLAY:ENABLE" => {
            return match args {
                None => Ok(Some(Request::GetDisplay)),
                Some(a) => Ok(Some(Request::SetDisplay(parse_bool(a)?))),
            }
        }
        "DISP?" | "DISP:ENAB?" | "DISPLAY?" | "DISPLAY:ENABLE?" => return Ok(Some(Request::GetDisplay)),
        "SYST:BEEP" | "SYST:BEEP:STAT" | "SYSTEM:BEEP" => {
            return match args {
                None => Ok(Some(Request::GetBeep)),
                Some(a) => Ok(Some(Request::SetBeep(parse_bool(a)?))),
            }
        }
        "SYST:BEEP?" | "SYST:BEEP:STAT?" | "SYSTEM:BEEP?" => return Ok(Some(Request::GetBeep)),
        "SYST:TEMP?" | "SYST:TEMPERATURE?" | "SYSTEM:TEMP?" | "SYSTEM:TEMPERATURE?" => {
            return Ok(Some(Request::GetInternalTemp))
        }
        "SYST:TEMP:CJ?" | "SYST:TEMP:COLDJUNCTION?" | "SYST:TEMPERATURE:COLDJUNCTION?"
        | "SYSTEM:TEMP:CJ?" | "SYSTEM:TEMPERATURE:COLDJUNCTION?" => return Ok(Some(Request::GetColdJunctionTemp)),
        "SYST:ERR?" | "SYST:ERROR?" | "SYSTEM:ERR?" | "SYSTEM:ERROR?" => return Ok(Some(Request::Error)),
        _ => {}
    }
    Ok(None)
}

/// Fluke 45 commands. Returns `Ok(None)` when the line is not a Fluke command.
fn parse_fluke(cmd: &str, args: Option<&str>) -> Result<Option<Request>> {
    let f = match cmd {
        "VDC" => Some(Function::Dcv),
        "VAC" => Some(Function::Acv),
        "ADC" => Some(Function::Dci),
        "AAC" => Some(Function::Aci),
        "OHM" | "OHMS" => Some(Function::Ohm2),
        "OHM4" | "OHMS4" => Some(Function::Ohm4),
        "CAP" | "CAPACITANCE" => Some(Function::Cap),
        "CONT" | "CONTINUITY" => Some(Function::Cont),
        "DIOD" | "DIODE" => Some(Function::Diode),
        "FREQ" | "FREQUENCY" => Some(Function::Freq),
        "PER" | "PERIOD" => Some(Function::Period),
        "TEMP" | "TEMPERATURE" => Some(Function::Sensor),
        _ => None,
    };
    if let Some(f) = f {
        return match args {
            None => Ok(Some(Request::SetFunction(f))),
            Some(_) => Err(ScpiError::new(format!("{cmd} takes no argument"))),
        };
    }
    match cmd {
        "RANGE" => match args {
            None => Ok(Some(Request::GetRange(None))),
            Some(a) => Ok(Some(Request::SetRange { function: None, range: parse_fluke_range(a)? })),
        },
        "RANGE?" => Ok(Some(Request::GetRange(None))),
        "AUTO" | "AUTORANGE" => Ok(Some(Request::SetAutoRange(true))),
        "RATE" => match args {
            None => Ok(Some(Request::GetRate)),
            Some(a) => Ok(Some(Request::SetRate(Rate::parse(a).ok_or_else(|| bad("rate", a))?))),
        },
        "RATE?" => Ok(Some(Request::GetRate)),
        "VAL?" | "VAL1?" | "VALUE?" => Ok(Some(Request::Read)),
        "VAL2?" => Err(ScpiError::new("the second display (VAL2?) is not implemented")),
        "ERR?" | "ERROR?" => Ok(Some(Request::Error)),
        _ => Ok(None),
    }
}

/// Splits a command line into the command path and its argument text.
fn split_command(part: &str) -> (String, Option<&str>) {
    match part.find(char::is_whitespace) {
        Some(i) => (part[..i].to_string(), Some(part[i..].trim())),
        None => (part.to_string(), None),
    }
}

/// Upper-cases a command path and drops leading colons.
fn normalize_command(cmd: &str) -> String {
    cmd.trim().trim_start_matches(':').to_ascii_uppercase()
}

/// Matches `<function>:RANG` / `<function>:RANGE` (optionally `:AUTO` or a trailing `?`). Returns the function path and
/// `""` or `"AUTO"`. The bare `RANG` form has no colon and is handled separately.
fn split_function_suffix(cmd: &str) -> Option<(&str, &str)> {
    let core = cmd.strip_suffix('?').unwrap_or(cmd);
    for base in [":RANG:AUTO", ":RANGE:AUTO"] {
        if let Some(prefix) = core.strip_suffix(base) {
            if !prefix.is_empty() {
                return Some((prefix, "AUTO"));
            }
        }
    }
    for base in [":RANG", ":RANGE"] {
        if let Some(prefix) = core.strip_suffix(base) {
            if !prefix.is_empty() {
                return Some((prefix, ""));
            }
        }
    }
    None
}

/// Matches `[SENSe:]<function>:NPLC[ycles]` (optionally with `?`) and returns the function path.
fn split_nplc(cmd: &str) -> Option<&str> {
    let core = cmd.strip_suffix('?').unwrap_or(cmd);
    let core = core.strip_prefix("SENSE:").or_else(|| core.strip_prefix("SENS:")).unwrap_or(core);
    let function = core.strip_suffix(":NPLCYCLES").or_else(|| core.strip_suffix(":NPLC"))?;
    (!function.is_empty()).then_some(function)
}

/// An NPLC argument: power-line cycles, or MIN (Fast), MAX and DEF (Slow, the stock's default).
fn parse_nplc(s: &str) -> Result<Rate> {
    match s.trim().to_ascii_uppercase().as_str() {
        "MIN" | "MINIMUM" => Ok(Rate::Fast),
        "MAX" | "MAXIMUM" | "DEF" | "DEFAULT" => Ok(Rate::Slow),
        v => v.parse::<f64>().ok().filter(|p| p.is_finite() && *p > 0.0).map(Rate::from_nplc).ok_or_else(|| bad("NPLC", s)),
    }
}

fn require(args: Option<&str>) -> Result<&str> {
    args.ok_or_else(|| ScpiError::illegal("missing argument"))
}

fn bad(what: &str, value: &str) -> ScpiError {
    ScpiError::illegal(format!("bad {what}: {value}"))
}

/// A number, or MIN, MAX or DEF for the ends of its `range` and its `default` (whether a number lies in the range is
/// for the instrument to say).
fn parse_bounded(s: &str, what: &str, range: (f64, f64), default: f64) -> Result<f64> {
    match s.trim().trim_matches('"').to_ascii_uppercase().as_str() {
        "MIN" | "MINIMUM" => Ok(range.0),
        "MAX" | "MAXIMUM" => Ok(range.1),
        "DEF" | "DEFAULT" => Ok(default),
        _ => parse_number(s).ok_or_else(|| bad(what, s)),
    }
}

fn parse_bool(s: &str) -> Result<bool> {
    match s.trim().trim_matches('"').to_ascii_uppercase().as_str() {
        "1" | "ON" | "TRUE" | "ENAB" | "ENABLE" => Ok(true),
        "0" | "OFF" | "FALSE" | "DIS" | "DISABLE" => Ok(false),
        _ => Err(bad("boolean", s)),
    }
}

fn parse_u32(s: &str) -> Result<u32> {
    s.trim().parse::<u32>().map_err(|_| bad("integer", s))
}

fn parse_digits(s: &str) -> Result<u8> {
    let v = parse_u32(s)?;
    if !(4..=u32::from(crate::core::format::DECIMALS)).contains(&v) {
        return Err(ScpiError::illegal("digits must be 4..=8"));
    }
    Ok(v as u8)
}

/// Recognises a function name in the spellings used by the three command sets.
pub fn parse_function(s: &str) -> Result<Function> {
    let n: String = s
        .trim()
        .trim_matches('"')
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':')
        .collect::<String>()
        .to_ascii_uppercase();
    let f = match n.as_str() {
        "DCV" | "VDC" | "VOLTDC" | "VOLTAGEDC" | "VOLT" | "VOLTAGE" => Function::Dcv,
        "ACV" | "VAC" | "VOLTAC" | "VOLTAGEAC" => Function::Acv,
        "DCI" | "ADC" | "CURRDC" | "CURRENTDC" | "CURR" | "CURRENT" => Function::Dci,
        "ACI" | "AAC" | "CURRAC" | "CURRENTAC" => Function::Aci,
        "RES" | "RES2" | "OHM" | "OHM2" | "2WR" | "TWOWIRE" | "RESISTANCE" => Function::Ohm2,
        "RES4" | "OHM4" | "4WR" | "FOURWIRE" | "FRES" | "FRESISTANCE" => Function::Ohm4,
        "CAP" | "CAPACITANCE" => Function::Cap,
        "CONT" | "CONTINUITY" => Function::Cont,
        "DIOD" | "DIODE" => Function::Diode,
        "PER" | "PERIOD" => Function::Period,
        "FREQ" | "FREQUENCY" => Function::Freq,
        "SENS" | "SENSOR" | "TEMP" | "TEMPERATURE" => Function::Sensor,
        _ => return Err(bad("function", s)),
    };
    Ok(f)
}

/// Parses a range argument: `AUTO`, `MIN`, `MAX`, `DEF`, a range index (Fluke), or an engineering value.
fn parse_range(function: Function, s: &str) -> Result<Range> {
    let up = s.trim().trim_matches('"').to_ascii_uppercase();
    match up.as_str() {
        "AUTO" | "AUT" | "DEF" | "DEFAULT" => return Ok(Range::Auto),
        "MIN" => return Ok(Range::Index(0)),
        "MAX" => {
            let n = hal_range::range_count(function.wire());
            if n == 0 {
                return Err(ScpiError::illegal("no range table for this function"));
            }
            return Ok(Range::Index((n - 1) as u8));
        }
        _ => {}
    }
    let value = parse_number(s).ok_or_else(|| bad("range", s))?;
    let index = hal_range::table(function.wire())
        .and_then(|t| t.iter().position(|&fs| value.abs() <= fs))
        .ok_or_else(|| ScpiError::illegal(format!("no range of {} covers {s}", function.name())))?;
    Ok(Range::Index(index as u8))
}

fn parse_range_for(function: Option<Function>, s: &str) -> Result<Range> {
    match function {
        Some(f) => parse_range(f, s),
        None => match parse_generic_range(s)? {
            Request::SetRange { range, .. } => Ok(range),
            _ => Err(ScpiError::illegal("range needs an engineering value here")),
        },
    }
}

/// Range argument of the generic `RANG` form, where the current function is not part of the command.
fn parse_generic_range(s: &str) -> Result<Request> {
    let up = s.trim().trim_matches('"').to_ascii_uppercase();
    match up.as_str() {
        "AUTO" | "AUT" | "DEF" | "DEFAULT" => return Ok(Request::SetRange { function: None, range: Range::Auto }),
        "MIN" => return Ok(Request::SetRangeExtreme(Extreme::Min)),
        "MAX" => return Ok(Request::SetRangeExtreme(Extreme::Max)),
        _ => {}
    }
    let value = parse_number(s).ok_or_else(|| bad("range", s))?;
    if value <= 0.0 {
        return Err(ScpiError::illegal("range value must be positive"));
    }
    Ok(Request::SetRangeValue(value))
}

/// Fluke 45 range numbers are 1-based indices on the front panel; the app's indices are 0-based.
fn parse_fluke_range(s: &str) -> Result<Range> {
    let up = s.trim().to_ascii_uppercase();
    if up == "AUTO" {
        return Ok(Range::Auto);
    }
    let n = parse_u32(s)?;
    if n == 0 {
        return Err(ScpiError::illegal("Fluke range numbers start at 1"));
    }
    Ok(Range::Index((n - 1).min(255) as u8))
}

/// Parses a decimal number with an SI multiplier and an optional unit suffix: `10`, `1.5e-3`, `100mV`, `10k`, `1MOHM`.
pub fn parse_number(s: &str) -> Option<f64> {
    let s = s.trim().trim_matches('"');
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        let start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > start {
            i = j;
        }
    }
    let value: f64 = s[..i].parse().ok()?;
    let suffix = &s[i..];
    let multiplier = match suffix.chars().next() {
        Some('p') | Some('P') if !suffix.starts_with("PA") => 1e-12,
        Some('n') | Some('N') => 1e-9,
        Some('u') | Some('U') | Some('µ') | Some('μ') => 1e-6,
        Some('m') => 1e-3,
        Some('k') | Some('K') => 1e3,
        Some('M') => 1e6,
        Some('G') | Some('g') => 1e9,
        Some('T') => 1e12,
        _ => 1.0,
    };
    Some(value * multiplier)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(set: CommandSet, line: &str) -> Request {
        let mut v = parse_line(set, line).unwrap();
        assert_eq!(v.len(), 1, "{line}");
        v.remove(0)
    }

    #[test]
    fn the_stocks_configuration_query_and_nplc_rates_parse() {
        let a = CommandSet::Agilent;
        assert_eq!(one(a, "CONF?"), Request::GetConfiguration);
        assert_eq!(one(a, ":CONFIGURE?"), Request::GetConfiguration);
        assert_eq!(one(a, "VOLT:DC:NPLC 20"), Request::SetRate(Rate::Slow));
        assert_eq!(one(a, ":SENS:CURR:DC:NPLC 5"), Request::SetRate(Rate::Medium));
        assert_eq!(one(a, "SENSE:RES:NPLC 0.4"), Request::SetRate(Rate::Fast));
        assert_eq!(one(a, "FRES:NPLCYCLES MAX"), Request::SetRate(Rate::Slow));
        assert_eq!(one(a, "VOLT:NPLC MIN"), Request::SetRate(Rate::Fast));
        assert_eq!(one(a, "VOLT:DC:NPLC 1"), Request::SetRate(Rate::Medium), "between rounds up");
        assert_eq!(one(a, "VOLT:DC:NPLC 10"), Request::SetRate(Rate::Slow));
        assert_eq!(one(a, "FRES:NPLC?"), Request::GetNplc);
        assert!(parse_line(a, "VOLT:AC:NPLC 5").is_err(), "the stock has no NPLC on AC");
        assert!(parse_line(a, "VOLT:DC:NPLC fast").is_err());
        assert!(parse_line(a, "VOLT:DC:NPLC -1").is_err());
    }

    #[test]
    fn command_set_numbers_match_the_app() {
        assert_eq!(CommandSet::Rigol.app_value(), 0);
        assert_eq!(CommandSet::Agilent.app_value(), 1);
        assert_eq!(CommandSet::Fluke.app_value(), 2);
        for set in [CommandSet::Rigol, CommandSet::Agilent, CommandSet::Fluke] {
            assert_eq!(CommandSet::from_app_value(set.app_value()), Some(set));
        }
    }

    #[test]
    fn temperature_queries_work_in_every_set() {
        for set in [CommandSet::Rigol, CommandSet::Agilent, CommandSet::Fluke] {
            assert_eq!(one(set, "SYST:TEMP?"), Request::GetInternalTemp);
            assert_eq!(one(set, ":SYSTEM:TEMPERATURE?"), Request::GetInternalTemp);
            assert_eq!(one(set, "SYST:TEMP:CJ?"), Request::GetColdJunctionTemp);
            assert_eq!(one(set, "SYSTEM:TEMPERATURE:COLDJUNCTION?"), Request::GetColdJunctionTemp);
        }
    }

    #[test]
    fn common_commands() {
        for set in [CommandSet::Rigol, CommandSet::Agilent, CommandSet::Fluke] {
            assert_eq!(one(set, "*IDN?"), Request::Identify);
            assert_eq!(one(set, "*RST"), Request::Reset);
            assert_eq!(one(set, "*CLS"), Request::ClearStatus);
            assert_eq!(one(set, "*OPC?"), Request::OperationComplete);
        }
    }

    #[test]
    fn rigol_function_and_range() {
        assert_eq!(one(CommandSet::Rigol, ":FUNC DCV"), Request::SetFunction(Function::Dcv));
        assert_eq!(one(CommandSet::Rigol, ":FUNC?"), Request::GetFunction);
        assert_eq!(
            one(CommandSet::Rigol, ":FUNC RES4"),
            Request::SetFunction(Function::Ohm4)
        );
        assert_eq!(
            one(CommandSet::Rigol, ":RANG 10"),
            Request::SetRangeValue(10.0)
        );
        assert_eq!(
            one(CommandSet::Rigol, ":RANG MIN"),
            Request::SetRangeExtreme(Extreme::Min)
        );
        assert_eq!(
            one(CommandSet::Rigol, ":RANG MAX"),
            Request::SetRangeExtreme(Extreme::Max)
        );
        assert_eq!(
            one(CommandSet::Rigol, ":RANG AUTO"),
            Request::SetRange { function: None, range: Range::Auto }
        );
        assert_eq!(
            one(CommandSet::Rigol, ":RANG:AUTO ON"),
            Request::SetAutoRange(true)
        );
        assert_eq!(one(CommandSet::Rigol, ":RANG:AUTO?"), Request::GetAutoRange);
        assert_eq!(
            one(CommandSet::Rigol, ":VOLT:DC:RANG 0.5"),
            Request::SetRange { function: Some(Function::Dcv), range: Range::Index(1) }
        );
        assert_eq!(
            one(CommandSet::Rigol, ":VOLT:DC:RANG?"),
            Request::GetRange(Some(Function::Dcv))
        );
        assert_eq!(one(CommandSet::Rigol, ":RATE S"), Request::SetRate(Rate::Slow));
        assert_eq!(one(CommandSet::Rigol, ":RATE?"), Request::GetRate);
        assert_eq!(one(CommandSet::Rigol, ":SAMP:COUN 10"), Request::SetSampleCount(10));
        assert_eq!(one(CommandSet::Rigol, ":READ?"), Request::Read);
        assert_eq!(one(CommandSet::Rigol, ":FETC?"), Request::Fetch);
    }

    #[test]
    fn agilent_style() {
        assert_eq!(
            one(CommandSet::Agilent, "FUNC \"VOLT:DC\""),
            Request::SetFunction(Function::Dcv)
        );
        assert_eq!(one(CommandSet::Agilent, "FUNC?"), Request::GetFunction);
        assert_eq!(
            one(CommandSet::Agilent, "MEAS:VOLT:DC?"),
            Request::Measure { function: Some(Function::Dcv), range: None }
        );
        assert_eq!(
            one(CommandSet::Agilent, "CONF:VOLT:DC 10"),
            Request::Configure(Function::Dcv, Some(Range::Index(2)))
        );
        assert_eq!(
            one(CommandSet::Agilent, "VOLT:DC:RANG:AUTO ON"),
            Request::SetAutoRange(true)
        );
        assert_eq!(
            one(CommandSet::Agilent, "TRIG:SOUR IMM"),
            Request::SetTriggerSource(TriggerSource::Immediate)
        );
        assert_eq!(one(CommandSet::Agilent, "TRIG:COUN 5"), Request::SetTriggerCount(Some(5)));
        assert_eq!(one(CommandSet::Agilent, "TRIG:COUN INF"), Request::SetTriggerCount(None));
        assert_eq!(one(CommandSet::Agilent, "SAMP:COUN 3"), Request::SetSampleCount(3));
        assert_eq!(one(CommandSet::Rigol, ":TRIG:DEL 0.5"), Request::SetTriggerDelay(0.5));
        assert_eq!(one(CommandSet::Rigol, ":INIT"), Request::Init);
        assert_eq!(one(CommandSet::Agilent, "ABOR"), Request::Abort);
        assert_eq!(one(CommandSet::Agilent, "SYST:ERR?"), Request::Error);
    }

    #[test]
    fn fluke_style() {
        assert_eq!(one(CommandSet::Fluke, "VDC"), Request::SetFunction(Function::Dcv));
        assert_eq!(one(CommandSet::Fluke, "OHM4"), Request::SetFunction(Function::Ohm4));
        assert_eq!(
            one(CommandSet::Fluke, "RANGE 3"),
            Request::SetRange { function: None, range: Range::Index(2) }
        );
        assert_eq!(one(CommandSet::Fluke, "RANGE?"), Request::GetRange(None));
        assert_eq!(one(CommandSet::Fluke, "RATE F"), Request::SetRate(Rate::Fast));
        assert_eq!(one(CommandSet::Fluke, "VAL?"), Request::Read);
        assert_eq!(one(CommandSet::Fluke, "ERR?"), Request::Error);
        assert_eq!(one(CommandSet::Fluke, "*IDN?"), Request::Identify);
    }

    #[test]
    fn calculation_and_reference() {
        assert_eq!(
            one(CommandSet::Rigol, ":CALC:FUNC DB"),
            Request::SetCalculation { calc: Calculation::Db, rel: false }
        );
        assert_eq!(
            one(CommandSet::Rigol, ":CALC:FUNC AVERAGE"),
            Request::SetCalculation { calc: Calculation::Average, rel: false }
        );
        assert_eq!(
            one(CommandSet::Rigol, ":CALC:FUNC REL"),
            Request::SetCalculation { calc: Calculation::None, rel: true }
        );
        assert_eq!(one(CommandSet::Rigol, ":CALC:REL:STAT ON"), Request::SetRel(true));
        assert_eq!(one(CommandSet::Rigol, ":CALC:REL:STAT OFF"), Request::SetRel(false));
        assert_eq!(one(CommandSet::Rigol, ":CALC:REL:STAT?"), Request::GetRel);
        assert_eq!(
            one(CommandSet::Rigol, ":CALC:REL:REF 1.25"),
            Request::SetReference(Some(1.25))
        );
    }

    /// The DM858's dB reference and dBm reference resistance (Programming Guide 3.9.14 and 3.9.15), long and short.
    #[test]
    fn the_decibel_references() {
        assert_eq!(one(CommandSet::Rigol, ":CALCulate:SCALe:DB:REFerence 10"), Request::SetDbReference(10.0));
        assert_eq!(one(CommandSet::Rigol, "CALC:SCAL:DB:REF -12.5"), Request::SetDbReference(-12.5));
        assert_eq!(one(CommandSet::Rigol, "CALC:SCAL:DB:REF MIN"), Request::SetDbReference(-120.0));
        assert_eq!(one(CommandSet::Rigol, "CALC:SCAL:DB:REF MAXimum"), Request::SetDbReference(120.0));
        assert_eq!(one(CommandSet::Rigol, "CALC:SCAL:DB:REF DEF"), Request::SetDbReference(0.0));
        assert_eq!(one(CommandSet::Rigol, ":CALCulate:SCALe:DB:REFerence?"), Request::GetDbReference);
        assert_eq!(one(CommandSet::Rigol, "CALC:SCAL:DBM:REF 100"), Request::SetDbmReference(100.0));
        assert_eq!(one(CommandSet::Rigol, "CALC:SCAL:DBM:REF MIN"), Request::SetDbmReference(2.0));
        assert_eq!(one(CommandSet::Rigol, "CALC:SCAL:DBM:REF MAX"), Request::SetDbmReference(8000.0));
        assert_eq!(one(CommandSet::Rigol, "CALC:SCAL:DBM:REF DEFault"), Request::SetDbmReference(600.0));
        assert_eq!(one(CommandSet::Rigol, ":CALCulate:SCALe:DBM:REFerence?"), Request::GetDbmReference);
        let e = parse_line(CommandSet::Rigol, "CALC:SCAL:DBM:REF lots").unwrap_err();
        assert_eq!(e.code(), -224, "{e}");
    }

    #[test]
    fn chained_commands() {
        let v = parse_line(CommandSet::Rigol, ":FUNC DCV;:RANG 10;:READ?").unwrap();
        assert_eq!(v.len(), 3);
        assert_eq!(v[0], Request::SetFunction(Function::Dcv));
        assert!(v[2].is_query());
    }

    #[test]
    fn unknown_headers_are_113_and_bad_values_224() {
        // A header the command set does not know is -113 "Undefined header".
        assert_eq!(parse_line(CommandSet::Rigol, ":NOPE").unwrap_err().code(), -113);
        assert_eq!(parse_line(CommandSet::Rigol, "*NOPE").unwrap_err().code(), -113);
        // A known header with a value it does not take is -224 "Illegal parameter value".
        assert_eq!(parse_line(CommandSet::Rigol, ":FUNC NOPE").unwrap_err().code(), -224);
        assert_eq!(parse_line(CommandSet::Rigol, ":VOLT:DC:RANG 1e99").unwrap_err().code(), -224);
        assert_eq!(parse_line(CommandSet::Rigol, ":DIG 2").unwrap_err().code(), -224);
        assert_eq!(parse_line(CommandSet::Rigol, ":TRIG:COUN").unwrap_err().code(), -224);
        // The form of a known command is -100 "Command error".
        assert_eq!(parse_line(CommandSet::Rigol, "").unwrap_err().code(), -100);
        assert_eq!(parse_line(CommandSet::Rigol, ":MEAS:DCV").unwrap_err().code(), -100);
        // A value it takes is no error.
        assert!(parse_line(CommandSet::Rigol, ":RANG 1e99").is_ok());
    }

    #[test]
    fn engineering_numbers() {
        assert_eq!(parse_number("10"), Some(10.0));
        assert_eq!(parse_number("-1.5e-3"), Some(-1.5e-3));
        assert_eq!(parse_number("100mV"), Some(0.1));
        assert_eq!(parse_number("10k"), Some(10_000.0));
        assert_eq!(parse_number("1MOHM"), Some(1e6));
        assert_eq!(parse_number("2.2uF"), Some(2.2e-6));
        assert_eq!(parse_number("750 V"), Some(750.0));
        assert_eq!(parse_number("abc"), None);
        assert_eq!(parse_number(""), None);
    }

    #[test]
    fn function_aliases() {
        for (s, f) in [
            ("VOLT:DC", Function::Dcv),
            ("VDC", Function::Dcv),
            ("VOLT", Function::Dcv),
            ("CURR:AC", Function::Aci),
            ("OHM4", Function::Ohm4),
            ("FRES", Function::Ohm4),
            ("TEMP", Function::Sensor),
        ] {
            assert_eq!(parse_function(s).unwrap(), f, "{s}");
        }
        assert!(parse_function("NOPE").is_err());
    }
}
