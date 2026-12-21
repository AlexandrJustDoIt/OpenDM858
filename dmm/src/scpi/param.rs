// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Parameters as a command takes them: numbers in their unit (with SI multipliers, MIN, MAX, DEF and the words a
//! command adds, like AUTO or INFinity), booleans, a choice of words, strings.
//!
//! The suffixes follow SCPI with Keysight's reading of the letter M, which is case-blind: `M` is milli (`mV`, `MV`,
//! `ms`), except in `MHZ` and `MOHM`, which are mega; `MA` before a unit is mega (`MAV`), while `MA` for a current is
//! milliamperes. A multiplier alone is taken too (`10k`).

use super::error::{code, Error, Result};
use super::lex::Param;

/// A numeric parameter before it is resolved against the command's limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Value(f64),
    Min,
    Max,
    Def,
    /// A word the command adds (`AUTO`, `INF`, `ONCE`, `UP`): its index in the list it was given.
    Word(usize),
}

/// The multiplier of a suffix for `unit` (`V`, `A`, `OHM`, `HZ`, `S`, `F`, ...; empty for a plain number), or `None`
/// when the suffix is not one.
pub fn multiplier(suffix: &str, unit: &str) -> Option<f64> {
    let s = suffix.to_ascii_uppercase();
    let unit = unit.to_ascii_uppercase();
    // the unit's own mega forms, before M is taken as milli
    if (unit == "HZ" || unit == "OHM") && s == format!("M{unit}") {
        return Some(1e6);
    }
    let with_unit = !unit.is_empty() && s.ends_with(&unit);
    let prefix = if with_unit { &s[..s.len() - unit.len()] } else { s.as_str() };
    // without the unit only the everyday multipliers stand alone (`10k`, `5m`); `A` or `F` alone is no atto or femto
    if !with_unit && !matches!(prefix, "T" | "G" | "MA" | "K" | "M" | "U" | "N" | "P") {
        return None;
    }
    let m = match prefix {
        "" => 1.0,
        "EX" => 1e18,
        "PE" => 1e15,
        "T" => 1e12,
        "G" => 1e9,
        "MA" => 1e6,
        "K" => 1e3,
        "M" => 1e-3,
        "U" => 1e-6,
        "N" => 1e-9,
        "P" => 1e-12,
        "F" => 1e-15,
        "A" => 1e-18,
        _ => return None,
    };
    Some(m)
}

/// Whether `word` (upper case) is the short or the long form of `mnemonic` written as SCPI writes it (`MINimum`).
pub fn word_is(word: &str, mnemonic: &str) -> bool {
    let long = mnemonic.to_ascii_uppercase();
    let short: String = mnemonic.chars().filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit()).collect();
    word.eq_ignore_ascii_case(&long) || (!short.is_empty() && word.eq_ignore_ascii_case(&short))
}

/// The error for data of the wrong kind where `wanted` is taken.
fn wrong_kind(p: &Param) -> Error {
    match p {
        Param::Number { .. } | Param::NonDecimal(_) => Error::new(code::NUMERIC_DATA_NOT_ALLOWED),
        Param::Chars(_) => Error::new(code::CHARACTER_DATA_NOT_ALLOWED),
        Param::Str(_) => Error::new(code::STRING_DATA_NOT_ALLOWED),
        Param::Block(_) => Error::new(code::BLOCK_DATA_NOT_ALLOWED),
        Param::Expr(_) => Error::new(code::EXPRESSION_DATA_NOT_ALLOWED),
    }
}

/// A command's parameters, as its handler reads them.
#[derive(Clone, Copy, Debug)]
pub struct Args<'a> {
    pub params: &'a [Param],
    pub query: bool,
    /// The numeric suffix of the header's suffixed node (`DNS2`), if its pattern has one.
    pub suffix: Option<u32>,
}

impl<'a> Args<'a> {
    pub fn new(params: &'a [Param], query: bool) -> Self {
        Self { params, query, suffix: None }
    }

    pub fn len(&self) -> usize {
        self.params.len()
    }

    pub fn is_empty(&self) -> bool {
        self.params.is_empty()
    }

    /// Between `min` and `max` parameters: -109 for fewer, -108 for more.
    pub fn count(&self, min: usize, max: usize) -> Result<()> {
        if self.params.len() < min {
            Err(Error::new(code::MISSING_PARAMETER))
        } else if self.params.len() > max {
            Err(Error::new(code::PARAMETER_NOT_ALLOWED))
        } else {
            Ok(())
        }
    }

    /// No parameters.
    pub fn none(&self) -> Result<()> {
        self.count(0, 0)
    }

    pub fn get(&self, i: usize) -> Option<&'a Param> {
        self.params.get(i)
    }

    /// Parameter `i`, which must be there.
    pub fn req(&self, i: usize) -> Result<&'a Param> {
        self.params.get(i).ok_or(Error::new(code::MISSING_PARAMETER))
    }

    /// A number in `unit`, or MIN, MAX, DEF or one of `words` (written as SCPI writes them: `AUTO`, `INFinity`).
    pub fn num(&self, i: usize, unit: &str, words: &[&str]) -> Result<Num> {
        num(self.req(i)?, unit, words)
    }

    /// Like [`Args::num`] for an optional parameter.
    pub fn num_opt(&self, i: usize, unit: &str, words: &[&str]) -> Result<Option<Num>> {
        self.get(i).map(|p| num(p, unit, words)).transpose()
    }

    pub fn boolean(&self, i: usize) -> Result<bool> {
        boolean(self.req(i)?)
    }

    /// One of `choices` (each written as SCPI writes it: `IMMediate`).
    pub fn choice<T: Copy>(&self, i: usize, choices: &[(&str, T)]) -> Result<T> {
        choice(self.req(i)?, choices)
    }

    pub fn string(&self, i: usize) -> Result<&'a str> {
        match self.req(i)? {
            Param::Str(s) => Ok(s),
            p => Err(wrong_kind_for_string(p)),
        }
    }

    /// An integer, or MIN, MAX or DEF, within `min..=max` (`def` for DEF): out of the limits it is -222.
    pub fn integer(&self, i: usize, min: i64, max: i64, def: i64) -> Result<i64> {
        integer(self.req(i)?, min, max, def)
    }
}

fn wrong_kind_for_string(p: &Param) -> Error {
    match p {
        Param::Number { .. } | Param::NonDecimal(_) => Error::new(code::NUMERIC_DATA_NOT_ALLOWED),
        Param::Chars(_) => Error::new(code::CHARACTER_DATA_NOT_ALLOWED),
        Param::Block(_) => Error::new(code::BLOCK_DATA_NOT_ALLOWED),
        Param::Expr(_) => Error::new(code::EXPRESSION_DATA_NOT_ALLOWED),
        Param::Str(_) => Error::new(code::DATA_TYPE),
    }
}

/// A number in `unit`, or MIN, MAX, DEF or one of `words`.
pub fn num(p: &Param, unit: &str, words: &[&str]) -> Result<Num> {
    match p {
        Param::Number { value, suffix } => {
            let m = match suffix {
                None => 1.0,
                Some(s) => multiplier(s, unit).ok_or_else(|| Error::with(code::INVALID_SUFFIX, s.clone()))?,
            };
            Ok(Num::Value(value * m))
        }
        Param::NonDecimal(v) => Ok(Num::Value(*v as f64)),
        Param::Chars(w) => {
            if word_is(w, "MINimum") {
                Ok(Num::Min)
            } else if word_is(w, "MAXimum") {
                Ok(Num::Max)
            } else if word_is(w, "DEFault") {
                Ok(Num::Def)
            } else if let Some(k) = words.iter().position(|m| word_is(w, m)) {
                Ok(Num::Word(k))
            } else {
                Err(Error::with(code::ILLEGAL_PARAMETER_VALUE, w.clone()))
            }
        }
        p => Err(wrong_kind(p)),
    }
}

/// A boolean: ON or OFF, or a number rounded to an integer, zero being false (IEEE 488.2 10.1.3, SCPI-99 7.3).
pub fn boolean(p: &Param) -> Result<bool> {
    match p {
        Param::Chars(w) if w == "ON" => Ok(true),
        Param::Chars(w) if w == "OFF" => Ok(false),
        Param::Chars(w) => Err(Error::with(code::ILLEGAL_PARAMETER_VALUE, w.clone())),
        Param::Number { value, suffix: None } => Ok(value.round() != 0.0),
        Param::Number { suffix: Some(_), .. } => Err(Error::new(code::SUFFIX_NOT_ALLOWED)),
        Param::NonDecimal(v) => Ok(*v != 0),
        p => Err(wrong_kind(p)),
    }
}

/// One of `choices`, by its short or long form.
pub fn choice<T: Copy>(p: &Param, choices: &[(&str, T)]) -> Result<T> {
    match p {
        Param::Chars(w) => choices
            .iter()
            .find(|(m, _)| word_is(w, m))
            .map(|&(_, v)| v)
            .ok_or_else(|| Error::with(code::ILLEGAL_PARAMETER_VALUE, w.clone())),
        p => Err(wrong_kind(p)),
    }
}

/// An integer within `min..=max`; MIN, MAX and DEF its ends and `def`. A number is rounded; out of the limits it is
/// -222 (Data out of range).
pub fn integer(p: &Param, min: i64, max: i64, def: i64) -> Result<i64> {
    let v = match num(p, "", &[])? {
        Num::Value(v) => v.round(),
        Num::Min => return Ok(min),
        Num::Max => return Ok(max),
        Num::Def => return Ok(def),
        Num::Word(_) => unreachable!("no words were offered"),
    };
    if v < min as f64 || v > max as f64 {
        return Err(Error::new(code::DATA_OUT_OF_RANGE));
    }
    Ok(v as i64)
}

/// A real value within `min..=max`, MIN, MAX and DEF its ends and `def`. Out of the limits it is clipped to the
/// nearer one and the error says so, as Keysight's meters do (-222, "value clipped to upper limit"); the caller
/// sets the clipped value and queues the error.
pub fn clipped(n: Num, min: f64, max: f64, def: f64) -> (f64, Option<Error>) {
    match n {
        Num::Min => (min, None),
        Num::Max => (max, None),
        Num::Def => (def, None),
        Num::Value(v) if v < min => (min, Some(Error::with(code::DATA_OUT_OF_RANGE, "value clipped to lower limit"))),
        Num::Value(v) if v > max => (max, Some(Error::with(code::DATA_OUT_OF_RANGE, "value clipped to upper limit"))),
        Num::Value(v) => (v, None),
        Num::Word(_) => (def, Some(Error::new(code::ILLEGAL_PARAMETER_VALUE))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scpi::lex::units;

    fn params(text: &str) -> Vec<Param> {
        let mut u = units(format!("X {text}").as_bytes()).collect::<Vec<_>>();
        u.remove(0).unwrap().params
    }

    fn one(text: &str) -> Param {
        params(text).remove(0)
    }

    #[test]
    fn suffixes_follow_keysight_reading_of_m() {
        assert_eq!(multiplier("MV", "V"), Some(1e-3));
        assert_eq!(multiplier("mv", "V"), Some(1e-3));
        assert_eq!(multiplier("MAV", "V"), Some(1e6));
        assert_eq!(multiplier("MHZ", "HZ"), Some(1e6));
        assert_eq!(multiplier("KHZ", "HZ"), Some(1e3));
        assert_eq!(multiplier("MOHM", "OHM"), Some(1e6));
        assert_eq!(multiplier("KOHM", "OHM"), Some(1e3));
        assert_eq!(multiplier("MA", "A"), Some(1e-3));
        assert_eq!(multiplier("UA", "A"), Some(1e-6));
        assert_eq!(multiplier("A", "A"), Some(1.0));
        assert_eq!(multiplier("F", "F"), Some(1.0));
        assert_eq!(multiplier("PF", "F"), Some(1e-12));
        assert_eq!(multiplier("MS", "S"), Some(1e-3));
        assert_eq!(multiplier("K", "OHM"), Some(1e3));
        assert_eq!(multiplier("K", ""), Some(1e3));
        assert_eq!(multiplier("V", "A"), None);
        assert_eq!(multiplier("A", "V"), None);
        assert_eq!(multiplier("F", "V"), None);
        assert_eq!(multiplier("XV", "V"), None);
    }

    #[test]
    fn numbers_with_units_and_the_three_words() {
        assert_eq!(num(&one("100 mV"), "V", &[]).unwrap(), Num::Value(0.1));
        assert_eq!(num(&one("10k"), "OHM", &[]).unwrap(), Num::Value(1e4));
        assert_eq!(num(&one("1 MOHM"), "OHM", &[]).unwrap(), Num::Value(1e6));
        assert_eq!(num(&one("#H10"), "", &[]).unwrap(), Num::Value(16.0));
        assert_eq!(num(&one("min"), "V", &[]).unwrap(), Num::Min);
        assert_eq!(num(&one("MAXIMUM"), "V", &[]).unwrap(), Num::Max);
        assert_eq!(num(&one("DEF"), "V", &[]).unwrap(), Num::Def);
        assert_eq!(num(&one("AUTO"), "V", &["AUTO"]).unwrap(), Num::Word(0));
        assert_eq!(num(&one("INF"), "", &["AUTO", "INFinity"]).unwrap(), Num::Word(1));
        assert_eq!(num(&one("infinity"), "", &["AUTO", "INFinity"]).unwrap(), Num::Word(1));
        assert_eq!(num(&one("10 A"), "V", &[]).unwrap_err().code, code::INVALID_SUFFIX);
        assert_eq!(num(&one("AUTO"), "V", &[]).unwrap_err().code, code::ILLEGAL_PARAMETER_VALUE);
        assert_eq!(num(&one("'10'"), "V", &[]).unwrap_err().code, code::STRING_DATA_NOT_ALLOWED);
    }

    #[test]
    fn booleans_as_the_standard_has_them() {
        assert!(boolean(&one("ON")).unwrap());
        assert!(!boolean(&one("off")).unwrap());
        assert!(boolean(&one("1")).unwrap());
        assert!(!boolean(&one("0")).unwrap());
        assert!(!boolean(&one("0.4")).unwrap());
        assert!(boolean(&one("0.6")).unwrap());
        assert!(boolean(&one("-3")).unwrap());
        assert_eq!(boolean(&one("YES")).unwrap_err().code, code::ILLEGAL_PARAMETER_VALUE);
        assert_eq!(boolean(&one("'ON'")).unwrap_err().code, code::STRING_DATA_NOT_ALLOWED);
        assert_eq!(boolean(&one("1 V")).unwrap_err().code, code::SUFFIX_NOT_ALLOWED);
    }

    #[test]
    fn choices_by_short_or_long_form_only() {
        let c = [("IMMediate", 1), ("BUS", 2), ("EXTernal", 3)];
        assert_eq!(choice(&one("IMM"), &c).unwrap(), 1);
        assert_eq!(choice(&one("immediate"), &c).unwrap(), 1);
        assert_eq!(choice(&one("bus"), &c).unwrap(), 2);
        assert_eq!(choice(&one("EXT"), &c).unwrap(), 3);
        assert_eq!(choice(&one("IMME"), &c).unwrap_err().code, code::ILLEGAL_PARAMETER_VALUE);
        assert_eq!(choice(&one("3"), &c).unwrap_err().code, code::NUMERIC_DATA_NOT_ALLOWED);
    }

    #[test]
    fn integers_and_clipping() {
        assert_eq!(integer(&one("10"), 1, 100, 1).unwrap(), 10);
        assert_eq!(integer(&one("9.6"), 1, 100, 1).unwrap(), 10);
        assert_eq!(integer(&one("MAX"), 1, 100, 1).unwrap(), 100);
        assert_eq!(integer(&one("0"), 1, 100, 1).unwrap_err().code, code::DATA_OUT_OF_RANGE);
        let (v, e) = clipped(Num::Value(5000.0), 0.0, 3600.0, 1.0);
        assert_eq!(v, 3600.0);
        assert_eq!(e.unwrap().response(), "-222,\"Data out of range; value clipped to upper limit\"");
        assert_eq!(clipped(Num::Value(-1.0), 0.0, 3600.0, 1.0).0, 0.0);
        assert_eq!(clipped(Num::Def, 0.0, 3600.0, 1.0), (1.0, None));
    }

    #[test]
    fn counts_of_parameters() {
        let p = params("1,2");
        let a = Args::new(&p, false);
        assert!(a.count(2, 2).is_ok());
        assert_eq!(a.count(3, 3).unwrap_err().code, code::MISSING_PARAMETER);
        assert_eq!(a.count(0, 1).unwrap_err().code, code::PARAMETER_NOT_ALLOWED);
        assert_eq!(Args::new(&[], false).boolean(0).unwrap_err().code, code::MISSING_PARAMETER);
    }
}
