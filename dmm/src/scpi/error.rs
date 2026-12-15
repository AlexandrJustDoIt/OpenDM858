// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! SCPI errors: the standard codes with the texts Keysight's Truevolt meters give them, and the bit each class sets in
//! the Standard Event Status Register.
//!
//! `SYSTem:ERRor?` writes an error as its signed code and its quoted text: `-113,"Undefined header"`. Where a detail
//! helps, it follows the standard text after "; ", as Keysight does: `-221,"Settings conflict; trigger source is BUS"`.

use std::borrow::Cow;
use std::fmt;

/// The codes, by the standard's names (SCPI-99 21.8, IEEE 488.2 11.5), and the device-specific ones in use.
pub mod code {
    pub const NO_ERROR: i32 = 0;

    // command errors: the message itself is wrong (IEEE 488.2 11.5.1.1.4: CME)
    pub const COMMAND: i32 = -100;
    pub const INVALID_CHARACTER: i32 = -101;
    pub const SYNTAX: i32 = -102;
    pub const INVALID_SEPARATOR: i32 = -103;
    pub const DATA_TYPE: i32 = -104;
    pub const GET_NOT_ALLOWED: i32 = -105;
    pub const PARAMETER_NOT_ALLOWED: i32 = -108;
    pub const MISSING_PARAMETER: i32 = -109;
    pub const COMMAND_HEADER: i32 = -110;
    pub const HEADER_SEPARATOR: i32 = -111;
    pub const MNEMONIC_TOO_LONG: i32 = -112;
    pub const UNDEFINED_HEADER: i32 = -113;
    pub const HEADER_SUFFIX: i32 = -114;
    pub const NUMERIC_DATA: i32 = -120;
    pub const INVALID_CHARACTER_IN_NUMBER: i32 = -121;
    pub const EXPONENT_TOO_LARGE: i32 = -123;
    pub const TOO_MANY_DIGITS: i32 = -124;
    pub const NUMERIC_DATA_NOT_ALLOWED: i32 = -128;
    pub const SUFFIX: i32 = -130;
    pub const INVALID_SUFFIX: i32 = -131;
    pub const SUFFIX_TOO_LONG: i32 = -134;
    pub const SUFFIX_NOT_ALLOWED: i32 = -138;
    pub const CHARACTER_DATA: i32 = -140;
    pub const INVALID_CHARACTER_DATA: i32 = -141;
    pub const CHARACTER_DATA_TOO_LONG: i32 = -144;
    pub const CHARACTER_DATA_NOT_ALLOWED: i32 = -148;
    pub const STRING_DATA: i32 = -150;
    pub const INVALID_STRING_DATA: i32 = -151;
    pub const STRING_DATA_NOT_ALLOWED: i32 = -158;
    pub const BLOCK_DATA: i32 = -160;
    pub const INVALID_BLOCK_DATA: i32 = -161;
    pub const BLOCK_DATA_NOT_ALLOWED: i32 = -168;
    pub const EXPRESSION: i32 = -170;
    pub const INVALID_EXPRESSION: i32 = -171;
    pub const EXPRESSION_DATA_NOT_ALLOWED: i32 = -178;

    // execution errors: a well-formed command the meter cannot carry out now (EXE)
    pub const EXECUTION: i32 = -200;
    pub const COMMAND_PROTECTED: i32 = -203;
    pub const TRIGGER: i32 = -210;
    pub const TRIGGER_IGNORED: i32 = -211;
    pub const INIT_IGNORED: i32 = -213;
    pub const TRIGGER_DEADLOCK: i32 = -214;
    pub const PARAMETER: i32 = -220;
    pub const SETTINGS_CONFLICT: i32 = -221;
    pub const DATA_OUT_OF_RANGE: i32 = -222;
    pub const TOO_MUCH_DATA: i32 = -223;
    pub const ILLEGAL_PARAMETER_VALUE: i32 = -224;
    pub const OUT_OF_MEMORY: i32 = -225;
    pub const DATA_STALE: i32 = -230;
    pub const DATA_QUESTIONABLE: i32 = -231;
    pub const HARDWARE: i32 = -240;
    pub const HARDWARE_MISSING: i32 = -241;
    pub const MASS_STORAGE: i32 = -250;

    // device-specific errors (DDE)
    pub const DEVICE_SPECIFIC: i32 = -300;
    pub const SYSTEM: i32 = -310;
    pub const QUEUE_OVERFLOW: i32 = -350;

    // query errors: the message exchange went wrong (QYE)
    pub const QUERY: i32 = -400;
    pub const QUERY_INTERRUPTED: i32 = -410;
    pub const QUERY_UNTERMINATED: i32 = -420;
    pub const QUERY_DEADLOCKED: i32 = -430;
    pub const QUERY_UNTERMINATED_AFTER_INDEFINITE: i32 = -440;

    // the meter's own (Keysight's numbers where it has the same error)
    pub const UNSUPPORTED_TRANSDUCER: i32 = 251;
    pub const NOT_WHILE_MEASURING: i32 = 263;
    pub const RESOLUTION_WITH_AUTO_RANGE: i32 = 311;
    pub const LOCKED_BY_ANOTHER_SESSION: i32 = 514;
}

/// The text a code has on its own.
pub const fn standard_text(c: i32) -> &'static str {
    use code::*;
    match c {
        NO_ERROR => "No error",
        COMMAND => "Command error",
        INVALID_CHARACTER => "Invalid character",
        SYNTAX => "Syntax error",
        INVALID_SEPARATOR => "Invalid separator",
        DATA_TYPE => "Data type error",
        GET_NOT_ALLOWED => "GET not allowed",
        PARAMETER_NOT_ALLOWED => "Parameter not allowed",
        MISSING_PARAMETER => "Missing parameter",
        COMMAND_HEADER => "Command header error",
        HEADER_SEPARATOR => "Header separator error",
        MNEMONIC_TOO_LONG => "Program mnemonic too long",
        UNDEFINED_HEADER => "Undefined header",
        HEADER_SUFFIX => "Header suffix out of range",
        NUMERIC_DATA => "Numeric data error",
        INVALID_CHARACTER_IN_NUMBER => "Invalid character in number",
        EXPONENT_TOO_LARGE => "Exponent too large",
        TOO_MANY_DIGITS => "Too many digits",
        NUMERIC_DATA_NOT_ALLOWED => "Numeric data not allowed",
        SUFFIX => "Suffix error",
        INVALID_SUFFIX => "Invalid suffix",
        SUFFIX_TOO_LONG => "Suffix too long",
        SUFFIX_NOT_ALLOWED => "Suffix not allowed",
        CHARACTER_DATA => "Character data error",
        INVALID_CHARACTER_DATA => "Invalid character data",
        CHARACTER_DATA_TOO_LONG => "Character data too long",
        CHARACTER_DATA_NOT_ALLOWED => "Character data not allowed",
        STRING_DATA => "String data error",
        INVALID_STRING_DATA => "Invalid string data",
        STRING_DATA_NOT_ALLOWED => "String data not allowed",
        BLOCK_DATA => "Block data error",
        INVALID_BLOCK_DATA => "Invalid block data",
        BLOCK_DATA_NOT_ALLOWED => "Block data not allowed",
        EXPRESSION => "Expression error",
        INVALID_EXPRESSION => "Invalid expression",
        EXPRESSION_DATA_NOT_ALLOWED => "Expression data not allowed",
        EXECUTION => "Execution error",
        COMMAND_PROTECTED => "Command protected",
        TRIGGER => "Trigger error",
        TRIGGER_IGNORED => "Trigger ignored",
        INIT_IGNORED => "Init ignored",
        TRIGGER_DEADLOCK => "Trigger deadlock",
        PARAMETER => "Parameter error",
        SETTINGS_CONFLICT => "Settings conflict",
        DATA_OUT_OF_RANGE => "Data out of range",
        TOO_MUCH_DATA => "Too much data",
        ILLEGAL_PARAMETER_VALUE => "Illegal parameter value",
        OUT_OF_MEMORY => "Out of memory",
        DATA_STALE => "Data corrupt or stale",
        DATA_QUESTIONABLE => "Data questionable",
        HARDWARE => "Hardware error",
        HARDWARE_MISSING => "Hardware missing",
        MASS_STORAGE => "Mass storage error",
        DEVICE_SPECIFIC => "Device-specific error",
        SYSTEM => "System error",
        QUEUE_OVERFLOW => "Queue overflow",
        QUERY => "Query error",
        QUERY_INTERRUPTED => "Query INTERRUPTED",
        QUERY_UNTERMINATED => "Query UNTERMINATED",
        QUERY_DEADLOCKED => "Query DEADLOCKED",
        QUERY_UNTERMINATED_AFTER_INDEFINITE => "Query UNTERMINATED after indefinite response",
        UNSUPPORTED_TRANSDUCER => "Unsupported temperature transducer type",
        NOT_WHILE_MEASURING => "Not able to execute while instrument is measuring",
        RESOLUTION_WITH_AUTO_RANGE => "Not able to specify resolution with Auto range",
        LOCKED_BY_ANOTHER_SESSION => "Not allowed; Instrument locked by another I/O session",
        -199..=-101 => "Command error",
        -299..=-201 => "Execution error",
        -399..=-301 => "Device-specific error",
        -499..=-401 => "Query error",
        _ => "Device-specific error",
    }
}

/// The Standard Event Status Register's bits (IEEE 488.2 11.5.1).
pub mod esr {
    /// Operation complete: `*OPC` found everything before it done.
    pub const OPC: u8 = 1 << 0;
    /// Request control (not used on a LAN meter).
    pub const RQC: u8 = 1 << 1;
    /// Query error: the message exchange went wrong (-4xx).
    pub const QYE: u8 = 1 << 2;
    /// Device-specific error (-3xx and the meter's own positive codes).
    pub const DDE: u8 = 1 << 3;
    /// Execution error (-2xx).
    pub const EXE: u8 = 1 << 4;
    /// Command error (-1xx).
    pub const CME: u8 = 1 << 5;
    /// User request (not used).
    pub const URQ: u8 = 1 << 6;
    /// Power on.
    pub const PON: u8 = 1 << 7;
}

/// An error as `SYSTem:ERRor?` reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub code: i32,
    detail: Option<Cow<'static, str>>,
}

/// The longest text `SYSTem:ERRor?` gives (Keysight: up to 80 characters; SCPI allows 255).
const MAX_TEXT: usize = 120;

impl Error {
    /// The code with its standard text alone.
    pub const fn new(code: i32) -> Self {
        Self { code, detail: None }
    }

    /// The code, its standard text and a detail after "; ".
    pub fn with(code: i32, detail: impl Into<Cow<'static, str>>) -> Self {
        let detail = detail.into();
        Self { code, detail: (!detail.is_empty()).then_some(detail) }
    }

    /// The detail, if one was given.
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// The text as `SYSTem:ERRor?` gives it: the standard text, then the detail. Quotes are kept out (the response
    /// quotes the whole) and the length is bounded.
    pub fn text(&self) -> String {
        let mut t = match &self.detail {
            Some(d) => format!("{}; {d}", standard_text(self.code)),
            None => standard_text(self.code).to_string(),
        };
        t.retain(|c| c != '"' && c != '\n' && c != '\r' && c.is_ascii());
        if t.len() > MAX_TEXT {
            t.truncate(MAX_TEXT);
        }
        t
    }

    /// The `SYSTem:ERRor?` answer: `-113,"Undefined header"`, `+0,"No error"`.
    pub fn response(&self) -> String {
        format!("{:+},\"{}\"", self.code, self.text())
    }

    /// The Standard Event Status bit the error sets (none for "No error").
    pub const fn esr_bit(&self) -> u8 {
        match self.code {
            0 => 0,
            -199..=-100 => esr::CME,
            -299..=-200 => esr::EXE,
            -499..=-400 => esr::QYE,
            _ => esr::DDE,
        }
    }

    /// A command error: the rest of the program message is skipped (IEEE 488.2 6.1.6.1).
    pub const fn is_command_error(&self) -> bool {
        matches!(self.code, -199..=-100)
    }
}

impl From<i32> for Error {
    fn from(code: i32) -> Self {
        Self::new(code)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},\"{}\"", self.code, self.text())
    }
}

impl std::error::Error for Error {}

/// A result of the SCPI layer.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responses_are_signed_and_quoted_as_keysight_writes_them() {
        assert_eq!(Error::new(code::NO_ERROR).response(), "+0,\"No error\"");
        assert_eq!(Error::new(code::UNDEFINED_HEADER).response(), "-113,\"Undefined header\"");
        assert_eq!(
            Error::with(code::SETTINGS_CONFLICT, "trigger source is BUS").response(),
            "-221,\"Settings conflict; trigger source is BUS\""
        );
        assert_eq!(
            Error::new(code::LOCKED_BY_ANOTHER_SESSION).response(),
            "+514,\"Not allowed; Instrument locked by another I/O session\""
        );
    }

    #[test]
    fn each_class_sets_its_event_bit() {
        assert_eq!(Error::new(code::NO_ERROR).esr_bit(), 0);
        assert_eq!(Error::new(code::SYNTAX).esr_bit(), esr::CME);
        assert_eq!(Error::new(code::DATA_OUT_OF_RANGE).esr_bit(), esr::EXE);
        assert_eq!(Error::new(code::QUEUE_OVERFLOW).esr_bit(), esr::DDE);
        assert_eq!(Error::new(code::QUERY_INTERRUPTED).esr_bit(), esr::QYE);
        assert_eq!(Error::new(code::NOT_WHILE_MEASURING).esr_bit(), esr::DDE);
        assert!(Error::new(code::UNDEFINED_HEADER).is_command_error());
        assert!(!Error::new(code::DATA_STALE).is_command_error());
    }

    #[test]
    fn a_detail_cannot_break_the_response() {
        let e = Error::with(code::EXECUTION, "a \"quoted\"\nline that goes on and on and on and on and on and on and on and on and on and on and on and on");
        let r = e.response();
        assert_eq!(r.matches('"').count(), 2, "{r}");
        assert!(!r.contains('\n'));
        assert!(e.text().len() <= MAX_TEXT);
    }

    #[test]
    fn an_unlisted_code_has_its_class_text() {
        assert_eq!(standard_text(-109), "Missing parameter");
        assert_eq!(standard_text(-199), "Command error");
        assert_eq!(standard_text(-260), "Execution error");
        assert_eq!(standard_text(-480), "Query error");
    }
}
