// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The program message, as IEEE 488.2 chapter 7 writes it.
//!
//! The transports cut their byte streams into program messages (`opendm858-remote`'s framing). A message is a list of
//! units separated by `;` ([`units`]); a unit is a header - a common one (`*IDN?`) or a compound one (`:VOLT:DC:RANG`)
//! - and its parameters, separated from the header by white space and from each other by commas.
//!
//! The units are parsed one at a time, as they are carried out: a command error ends the message there (IEEE 488.2
//! 6.1.6.1), what came before it was done, nothing after it is. A compound header without a leading colon continues
//! from the path of the one before it in the message (SCPI-99 6.2.4): `TRIG:SOUR BUS;COUN 3` is `TRIG:COUN 3`; a
//! common command leaves the path where it was.

use super::error::{code, Error, Result};

/// The longest program mnemonic, its numeric suffix included (IEEE 488.2 7.6.1.4.1).
pub const MAX_MNEMONIC: usize = 12;
/// The longest suffix after a number and the longest character data (IEEE 488.2 7.7.3.4, 7.7.1.4).
pub const MAX_WORD: usize = 12;
/// The most digits a decimal number may have (IEEE 488.2 7.7.2.4.2 asks for at least 255).
pub const MAX_DIGITS: usize = 255;
/// The largest exponent magnitude taken (IEEE 488.2 7.7.2.4.3: at least 32000; beyond f64 it is an overflow anyway).
pub const MAX_EXPONENT: i64 = 32_000;

/// One node of a compound header: its mnemonic in upper case and its numeric suffix, if it has one (`DNS2`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub mnemonic: String,
    pub suffix: Option<u32>,
}

impl Node {
    pub fn new(mnemonic: &str) -> Self {
        Self { mnemonic: mnemonic.to_ascii_uppercase(), suffix: None }
    }
}

/// A program header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Header {
    /// `*IDN`: the mnemonic without its star, in upper case.
    Common(String),
    /// `VOLT:DC:RANG`: the nodes from the root, the message's current path resolved.
    Compound(Vec<Node>),
}

impl Header {
    /// The header as written in short form, for messages: `*IDN`, `VOLT:DC:RANG`.
    pub fn text(&self) -> String {
        match self {
            Header::Common(m) => format!("*{m}"),
            Header::Compound(nodes) => nodes
                .iter()
                .map(|n| match n.suffix {
                    Some(s) => format!("{}{s}", n.mnemonic),
                    None => n.mnemonic.clone(),
                })
                .collect::<Vec<_>>()
                .join(":"),
        }
    }
}

/// A program data element (IEEE 488.2 7.7).
#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    /// A decimal number and the suffix after it, in upper case: `100 mV` is 100 with `MV`.
    Number { value: f64, suffix: Option<String> },
    /// A non-decimal number: `#H1F`, `#Q17`, `#B101`.
    NonDecimal(u64),
    /// Character data, in upper case: `MIN`, `ON`, `BUS`.
    Chars(String),
    /// A string, its quotes taken off and doubled quotes made single.
    Str(String),
    /// Block data: the bytes of `#<n><length><bytes>` or of `#0<bytes>`.
    Block(Vec<u8>),
    /// An expression: the text between its parentheses.
    Expr(String),
}

impl Param {
    /// What kind of data it is, for messages.
    pub const fn kind(&self) -> &'static str {
        match self {
            Param::Number { .. } | Param::NonDecimal(_) => "numeric",
            Param::Chars(_) => "character",
            Param::Str(_) => "string",
            Param::Block(_) => "block",
            Param::Expr(_) => "expression",
        }
    }
}

/// A program message unit: a header, whether it is a query, and its parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub header: Header,
    pub query: bool,
    pub params: Vec<Param>,
}

/// The units of one program message, parsed as they are reached. After a command error the iterator ends: the rest
/// of the message is not carried out.
pub struct Units<'a> {
    b: &'a [u8],
    i: usize,
    path: Vec<Node>,
    done: bool,
}

/// The units of `message` (one program message, its terminator taken off or not).
pub fn units(message: &[u8]) -> Units<'_> {
    let mut end = message.len();
    // a terminator left on: NL, CR NL
    while end > 0 && matches!(message[end - 1], b'\n' | b'\r') {
        end -= 1;
    }
    Units { b: &message[..end], i: 0, path: Vec::new(), done: false }
}

/// IEEE 488.2 white space: the control characters but newline, and space (7.4.1.2).
const fn is_white(c: u8) -> bool {
    c <= 0x20 && c != b'\n'
}

impl Iterator for Units<'_> {
    type Item = Result<Unit>;

    fn next(&mut self) -> Option<Result<Unit>> {
        if self.done {
            return None;
        }
        loop {
            self.skip_white();
            match self.peek() {
                None => {
                    self.done = true;
                    return None;
                }
                // an empty unit (`;;`, a `;` before the end) is passed over
                Some(b';') => self.i += 1,
                Some(_) => break,
            }
        }
        let unit = self.unit();
        if unit.is_err() {
            self.done = true;
        }
        Some(unit)
    }
}

impl Units<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn peek_at(&self, k: usize) -> Option<u8> {
        self.b.get(self.i + k).copied()
    }

    fn skip_white(&mut self) {
        while self.peek().is_some_and(is_white) {
            self.i += 1;
        }
    }

    fn err(c: i32, detail: &str) -> Error {
        Error::with(c, detail.to_string())
    }

    /// A character the grammar has no place for: an invalid one, or a syntax error.
    fn unexpected(&self, c: u8) -> Error {
        if c >= 0x80 {
            Self::err(code::INVALID_CHARACTER, "")
        } else {
            Self::err(code::SYNTAX, &format!("unexpected '{}'", c as char))
        }
    }

    fn unit(&mut self) -> Result<Unit> {
        let (header, query) = self.header()?;
        let mut params = Vec::new();
        match self.peek() {
            None | Some(b';') => {}
            Some(c) if is_white(c) => {
                self.skip_white();
                if !matches!(self.peek(), None | Some(b';')) {
                    self.params(&mut params)?;
                }
            }
            Some(c) => {
                return Err(if c >= 0x80 {
                    Self::err(code::INVALID_CHARACTER, "")
                } else {
                    Self::err(code::HEADER_SEPARATOR, &format!("'{}' after the header", c as char))
                })
            }
        }
        match self.peek() {
            None => {}
            Some(b';') => self.i += 1,
            Some(c) => return Err(self.unexpected(c)),
        }
        Ok(Unit { header, query, params })
    }

    fn header(&mut self) -> Result<(Header, bool)> {
        if self.peek() == Some(b'*') {
            self.i += 1;
            let start = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                self.i += 1;
            }
            if self.i == start {
                return Err(Self::err(code::COMMAND_HEADER, "a star without a command"));
            }
            if self.i - start > MAX_MNEMONIC {
                return Err(Self::err(code::MNEMONIC_TOO_LONG, ""));
            }
            let m = String::from_utf8_lossy(&self.b[start..self.i]).to_ascii_uppercase();
            let query = self.question();
            return Ok((Header::Common(m), query));
        }
        let absolute = self.peek() == Some(b':');
        if absolute {
            self.i += 1;
        }
        let mut nodes = Vec::new();
        loop {
            nodes.push(self.node()?);
            if self.peek() == Some(b':') {
                self.i += 1;
            } else {
                break;
            }
        }
        let query = self.question();
        let full = if absolute {
            nodes
        } else {
            let mut full = self.path.clone();
            full.extend(nodes);
            full
        };
        self.path = full[..full.len() - 1].to_vec();
        Ok((Header::Compound(full), query))
    }

    fn question(&mut self) -> bool {
        if self.peek() == Some(b'?') {
            self.i += 1;
            true
        } else {
            false
        }
    }

    /// A mnemonic and its numeric suffix: letters first, then letters, digits and underscores; trailing digits are
    /// the suffix.
    fn node(&mut self) -> Result<Node> {
        let start = self.i;
        match self.peek() {
            Some(c) if c.is_ascii_alphabetic() => {}
            Some(c) => return Err(self.unexpected(c)),
            None => return Err(Self::err(code::SYNTAX, "a header ends in a colon")),
        }
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_') {
            self.i += 1;
        }
        let token = &self.b[start..self.i];
        if token.len() > MAX_MNEMONIC {
            return Err(Self::err(code::MNEMONIC_TOO_LONG, ""));
        }
        let letters = token.iter().rposition(|c| !c.is_ascii_digit()).map_or(0, |p| p + 1);
        let mnemonic = String::from_utf8_lossy(&token[..letters]).to_ascii_uppercase();
        let suffix = if letters < token.len() {
            let digits = std::str::from_utf8(&token[letters..]).unwrap_or("");
            Some(digits.parse::<u32>().map_err(|_| Self::err(code::HEADER_SUFFIX, ""))?)
        } else {
            None
        };
        Ok(Node { mnemonic, suffix })
    }

    fn params(&mut self, out: &mut Vec<Param>) -> Result<()> {
        loop {
            out.push(self.param()?);
            self.skip_white();
            match self.peek() {
                Some(b',') => {
                    self.i += 1;
                    self.skip_white();
                    if matches!(self.peek(), None | Some(b';' | b',')) {
                        return Err(Self::err(code::SYNTAX, "a comma without a parameter after it"));
                    }
                }
                None | Some(b';') => return Ok(()),
                Some(c) if c >= 0x80 => return Err(Self::err(code::INVALID_CHARACTER, "")),
                Some(_) => return Err(Self::err(code::INVALID_SEPARATOR, "")),
            }
        }
    }

    fn param(&mut self) -> Result<Param> {
        match self.peek() {
            Some(b'"' | b'\'') => self.string(),
            Some(b'#') => match self.peek_at(1) {
                Some(b'H' | b'h' | b'Q' | b'q' | b'B' | b'b') => self.non_decimal(),
                Some(b'0'..=b'9') => self.block(),
                _ => Err(Self::err(code::INVALID_BLOCK_DATA, "")),
            },
            Some(b'(') => self.expression(),
            Some(b'0'..=b'9' | b'+' | b'-' | b'.') => self.number(),
            Some(c) if c.is_ascii_alphabetic() => self.chars(),
            Some(c) => Err(self.unexpected(c)),
            None => Err(Self::err(code::MISSING_PARAMETER, "")),
        }
    }

    fn string(&mut self) -> Result<Param> {
        let q = self.b[self.i];
        self.i += 1;
        let mut s = Vec::new();
        loop {
            match self.peek() {
                None => return Err(Self::err(code::INVALID_STRING_DATA, "no closing quote")),
                Some(c) if c == q => {
                    if self.peek_at(1) == Some(q) {
                        s.push(q);
                        self.i += 2;
                    } else {
                        self.i += 1;
                        return Ok(Param::Str(String::from_utf8_lossy(&s).into_owned()));
                    }
                }
                Some(c) => {
                    s.push(c);
                    self.i += 1;
                }
            }
        }
    }

    fn non_decimal(&mut self) -> Result<Param> {
        let radix = match self.b[self.i + 1].to_ascii_uppercase() {
            b'H' => 16,
            b'Q' => 8,
            _ => 2,
        };
        self.i += 2;
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric()) {
            self.i += 1;
        }
        let digits = std::str::from_utf8(&self.b[start..self.i]).unwrap_or("");
        if digits.is_empty() {
            return Err(Self::err(code::INVALID_CHARACTER_IN_NUMBER, ""));
        }
        u64::from_str_radix(digits, radix).map(Param::NonDecimal).map_err(|e| {
            if matches!(e.kind(), std::num::IntErrorKind::PosOverflow) {
                Self::err(code::EXPONENT_TOO_LARGE, "")
            } else {
                Self::err(code::INVALID_CHARACTER_IN_NUMBER, "")
            }
        })
    }

    fn block(&mut self) -> Result<Param> {
        let n = (self.b[self.i + 1] - b'0') as usize;
        self.i += 2;
        if n == 0 {
            // indefinite: everything to the end of the message
            let data = self.b[self.i..].to_vec();
            self.i = self.b.len();
            return Ok(Param::Block(data));
        }
        let digits = self.b.get(self.i..self.i + n).ok_or_else(|| Self::err(code::INVALID_BLOCK_DATA, ""))?;
        if !digits.iter().all(u8::is_ascii_digit) {
            return Err(Self::err(code::INVALID_BLOCK_DATA, "the length is not a number"));
        }
        let len: usize = std::str::from_utf8(digits).ok().and_then(|s| s.parse().ok()).unwrap_or(usize::MAX);
        self.i += n;
        let data = self
            .b
            .get(self.i..self.i.saturating_add(len))
            .ok_or_else(|| Self::err(code::INVALID_BLOCK_DATA, "fewer bytes than its length"))?
            .to_vec();
        self.i += len;
        Ok(Param::Block(data))
    }

    fn expression(&mut self) -> Result<Param> {
        let start = self.i + 1;
        let mut depth = 0usize;
        while let Some(c) = self.peek() {
            self.i += 1;
            match c {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        let text = String::from_utf8_lossy(&self.b[start..self.i - 1]).into_owned();
                        return Ok(Param::Expr(text));
                    }
                }
                b'"' | b'\'' => {
                    // a string inside: its parentheses are not the expression's
                    while let Some(d) = self.peek() {
                        self.i += 1;
                        if d == c {
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        Err(Self::err(code::INVALID_EXPRESSION, "no closing parenthesis"))
    }

    fn chars(&mut self) -> Result<Param> {
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_') {
            self.i += 1;
        }
        if self.i - start > MAX_WORD {
            return Err(Self::err(code::CHARACTER_DATA_TOO_LONG, ""));
        }
        Ok(Param::Chars(String::from_utf8_lossy(&self.b[start..self.i]).to_ascii_uppercase()))
    }

    /// A decimal number (IEEE 488.2 7.7.2.2): a mantissa, an exponent with white space allowed around its `E`, then
    /// a suffix, with white space allowed before it.
    fn number(&mut self) -> Result<Param> {
        let start = self.i;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.i += 1;
        }
        let mut digits = 0usize;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
            digits += 1;
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            return Err(Self::err(code::INVALID_CHARACTER_IN_NUMBER, "a number without digits"));
        }
        if digits > MAX_DIGITS {
            return Err(Self::err(code::TOO_MANY_DIGITS, ""));
        }
        let mut text = String::from_utf8_lossy(&self.b[start..self.i]).into_owned();
        // the exponent: [ws] E [ws] [sign] digits - only where digits follow, else the E belongs to a suffix
        let save = self.i;
        self.skip_white();
        if matches!(self.peek(), Some(b'E' | b'e')) {
            self.i += 1;
            self.skip_white();
            let sign = match self.peek() {
                Some(b'-') => {
                    self.i += 1;
                    -1
                }
                Some(b'+') => {
                    self.i += 1;
                    1
                }
                _ => 1,
            };
            let es = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
            }
            if self.i > es {
                let mag: i64 =
                    std::str::from_utf8(&self.b[es..self.i]).ok().and_then(|s| s.parse().ok()).unwrap_or(i64::MAX);
                if mag > MAX_EXPONENT {
                    return Err(Self::err(code::EXPONENT_TOO_LARGE, ""));
                }
                text.push_str(&format!("e{}", sign * mag));
            } else {
                self.i = save;
            }
        } else {
            self.i = save;
        }
        let value: f64 = text.parse().map_err(|_| Self::err(code::NUMERIC_DATA, ""))?;
        if !value.is_finite() {
            return Err(Self::err(code::EXPONENT_TOO_LARGE, "numeric overflow"));
        }
        // a suffix: letters (and the micro and ohm signs as their letters), after white space or none
        let save = self.i;
        self.skip_white();
        let mut suffix = String::new();
        loop {
            match self.peek() {
                Some(c) if c.is_ascii_alphabetic() || c == b'/' || c == b'%' => {
                    suffix.push(c.to_ascii_uppercase() as char);
                    self.i += 1;
                }
                // UTF-8: µ (C2 B5), μ (CE BC), Ω (CE A9)
                Some(0xC2) if self.peek_at(1) == Some(0xB5) => {
                    suffix.push('U');
                    self.i += 2;
                }
                Some(0xCE) if self.peek_at(1) == Some(0xBC) => {
                    suffix.push('U');
                    self.i += 2;
                }
                Some(0xCE) if self.peek_at(1) == Some(0xA9) => {
                    suffix.push_str("OHM");
                    self.i += 2;
                }
                _ => break,
            }
        }
        if suffix.is_empty() {
            self.i = save;
            return Ok(Param::Number { value, suffix: None });
        }
        if suffix.len() > MAX_WORD {
            return Err(Self::err(code::SUFFIX_TOO_LONG, ""));
        }
        Ok(Param::Number { value, suffix: Some(suffix) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(msg: &str) -> Vec<Result<Unit>> {
        units(msg.as_bytes()).collect()
    }

    fn ok(msg: &str) -> Vec<Unit> {
        all(msg).into_iter().map(|u| u.unwrap_or_else(|e| panic!("{msg}: {e}"))).collect()
    }

    fn err(msg: &str) -> i32 {
        let v = all(msg);
        v.into_iter().find_map(|u| u.err()).unwrap_or_else(|| panic!("{msg}: no error")).code
    }

    fn header(u: &Unit) -> String {
        u.header.text()
    }

    fn num(value: f64, suffix: Option<&str>) -> Param {
        Param::Number { value, suffix: suffix.map(str::to_string) }
    }

    #[test]
    fn common_and_compound_headers() {
        let u = ok("*IDN?");
        assert_eq!(u[0].header, Header::Common("IDN".into()));
        assert!(u[0].query);
        let u = ok(":sens:Volt:dc:RANGE 10");
        assert_eq!(header(&u[0]), "SENS:VOLT:DC:RANGE");
        assert!(!u[0].query);
        assert_eq!(u[0].params, vec![num(10.0, None)]);
        let u = ok("SYST:COMM:LAN:DNS2?");
        let Header::Compound(n) = &u[0].header else { panic!() };
        assert_eq!(n[3], Node { mnemonic: "DNS".into(), suffix: Some(2) });
        assert!(u[0].query);
    }

    #[test]
    fn the_path_continues_after_a_semicolon_and_a_colon_starts_from_the_root() {
        let u = ok("TRIG:SOUR BUS;COUN 3;:SAMP:COUN 2;*TRG;COUN?");
        let h: Vec<String> = u.iter().map(header).collect();
        assert_eq!(h, ["TRIG:SOUR", "TRIG:COUN", "SAMP:COUN", "*TRG", "SAMP:COUN"]);
        // the first unit of a message is from the root, with or without a colon
        let u = ok("VOLT:DC:RANG 1;NPLC 10");
        assert_eq!(header(&u[1]), "VOLT:DC:NPLC");
        // a new message starts from the root again
        assert_eq!(header(&ok("COUN 3")[0]), "COUN");
    }

    #[test]
    fn parameters_of_every_kind() {
        let u = ok(
            "CONF:VOLT:DC 10,MIN;DISP:TEXT 'it''s',\"say \"\"hi\"\"\";*ESE #H20;*SRE #B1010;DATA #15hello;X (@101,102)",
        );
        assert_eq!(u[0].params, vec![num(10.0, None), Param::Chars("MIN".into())]);
        assert_eq!(u[1].params, vec![Param::Str("it's".into()), Param::Str("say \"hi\"".into())]);
        assert_eq!(u[2].params, vec![Param::NonDecimal(0x20)]);
        assert_eq!(u[3].params, vec![Param::NonDecimal(0b1010)]);
        assert_eq!(u[4].params, vec![Param::Block(b"hello".to_vec())]);
        assert_eq!(u[5].params, vec![Param::Expr("@101,102".into())]);
    }

    #[test]
    fn numbers_take_exponents_and_suffixes_with_or_without_white_space() {
        let cases: [(&str, f64, Option<&str>); 10] = [
            ("1", 1.0, None),
            ("-2.5", -2.5, None),
            ("+.5", 0.5, None),
            ("1E3", 1000.0, None),
            ("1 e -3", 0.001, None),
            ("100mV", 100.0, Some("MV")),
            ("100 mV", 100.0, Some("MV")),
            ("1.5E-3 A", 0.0015, Some("A")),
            ("10 k", 10.0, Some("K")),
            ("2 µA", 2.0, Some("UA")),
        ];
        for (text, value, suffix) in cases {
            let u = ok(&format!("X {text}"));
            assert_eq!(u[0].params, vec![num(value, suffix)], "{text}");
        }
        // a letter E with no digits after it is a suffix, not an exponent
        assert_eq!(ok("X 3E")[0].params, vec![num(3.0, Some("E"))]);
        assert_eq!(ok("X 5MOhm")[0].params, vec![num(5.0, Some("MOHM"))]);
        assert_eq!(ok("X 5 MΩ")[0].params, vec![num(5.0, Some("MOHM"))]);
    }

    #[test]
    fn malformed_messages_are_the_standard_errors() {
        assert_eq!(err("VOLT:RANG,10"), code::HEADER_SEPARATOR);
        assert_eq!(err("VOLT:RANG 10 20"), code::INVALID_SEPARATOR);
        assert_eq!(err("VOLT:RANG 10,"), code::SYNTAX);
        assert_eq!(err("VOLT::RANG"), code::SYNTAX);
        assert_eq!(err("VOLT:"), code::SYNTAX);
        assert_eq!(err("*"), code::COMMAND_HEADER);
        assert_eq!(err("VOLTAGEVOLTAGE:RANG"), code::MNEMONIC_TOO_LONG);
        assert_eq!(err("DISP:TEXT 'open"), code::INVALID_STRING_DATA);
        assert_eq!(err("X #15abc"), code::INVALID_BLOCK_DATA);
        assert_eq!(err("X #Hzz"), code::INVALID_CHARACTER_IN_NUMBER);
        assert_eq!(err("X 1E99999"), code::EXPONENT_TOO_LARGE);
        assert_eq!(err("X 1E400"), code::EXPONENT_TOO_LARGE);
        assert_eq!(err("X -"), code::INVALID_CHARACTER_IN_NUMBER);
        assert_eq!(err(&format!("X {}", "9".repeat(300))), code::TOO_MANY_DIGITS);
        assert_eq!(err("X 1 VERYLONGSUFFIXX"), code::SUFFIX_TOO_LONG);
        assert_eq!(err("X ABCDEFGHIJKLM"), code::CHARACTER_DATA_TOO_LONG);
        assert_eq!(err("X (unclosed"), code::INVALID_EXPRESSION);
        assert_eq!(err("X é"), code::INVALID_CHARACTER);
        assert_eq!(err("*IDN?x"), code::HEADER_SEPARATOR);
    }

    #[test]
    fn a_command_error_ends_the_message_but_what_came_before_stands() {
        let v = all("*RST;VOLT::RANG 1;*IDN?");
        assert_eq!(v.len(), 2);
        assert!(v[0].is_ok());
        assert_eq!(v[1].as_ref().unwrap_err().code, code::SYNTAX);
    }

    #[test]
    fn empty_units_and_messages_are_passed_over() {
        assert!(ok("").is_empty());
        assert!(ok("  \r\n").is_empty());
        assert_eq!(ok("*RST;;*CLS;").len(), 2);
    }

    #[test]
    fn random_bytes_never_panic() {
        // a simple generator, the same every run
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let alphabet = b"*:;,?#\"'()+-.eE0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcz \t\n\r\x00\xff\xce\xa9HQB";
        for _ in 0..20_000 {
            let len = (next() % 40) as usize;
            let msg: Vec<u8> = (0..len).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
            for u in units(&msg) {
                let _ = u;
            }
        }
    }
}
