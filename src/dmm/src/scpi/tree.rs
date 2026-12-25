// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Commands as Keysight's references write them - `[SENSe:]VOLTage[:DC]:NULL[:STATe]` - and the table a header is
//! looked up in.
//!
//! A pattern's nodes are matched by their short form (the upper-case letters: `VOLT`) or their long form
//! (`VOLTAGE`) and nothing between, in any case; nodes in square brackets may be left out. A node may carry a numeric
//! suffix: fixed (`DATA2`) or free (`DNS#`, any number, 1 when left out). Common commands are patterns of their own
//! (`*IDN`).

use super::error::{code, Error, Result};
use super::lex::{Header, Node};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SuffixRule {
    None,
    Fixed(u32),
    Free,
}

#[derive(Clone, Debug)]
struct PNode {
    short: String,
    long: String,
    optional: bool,
    suffix: SuffixRule,
}

/// A compiled command pattern.
#[derive(Clone, Debug)]
pub struct Pattern {
    text: String,
    /// A common command's mnemonic (without the star), or the compound nodes.
    common: Option<String>,
    nodes: Vec<PNode>,
}

/// How a header fits a pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    /// It fits; the free suffix it gave, if the pattern has one.
    Yes(Option<u32>),
    /// It fits but for a numeric suffix the pattern does not take (-114).
    BadSuffix,
    No,
}

fn compile_node(text: &str, optional: bool) -> PNode {
    let (name, suffix) = if let Some(name) = text.strip_suffix('#') {
        (name, SuffixRule::Free)
    } else {
        let letters = text.trim_end_matches(|c: char| c.is_ascii_digit());
        if letters.len() < text.len() {
            (letters, SuffixRule::Fixed(text[letters.len()..].parse().expect("a fixed suffix")))
        } else {
            (text, SuffixRule::None)
        }
    };
    assert!(!name.is_empty() && name.chars().all(|c| c.is_ascii_alphabetic()), "bad pattern node {text:?}");
    let short: String = name.chars().filter(|c| c.is_ascii_uppercase()).collect();
    assert!(!short.is_empty(), "pattern node {text:?} has no short form");
    PNode { short, long: name.to_ascii_uppercase(), optional, suffix }
}

impl Pattern {
    /// Compiles a pattern; a malformed one is a programming error.
    pub fn new(text: &str) -> Self {
        if let Some(name) = text.strip_prefix('*') {
            assert!(name.chars().all(|c| c.is_ascii_alphabetic()), "bad common pattern {text:?}");
            return Self { text: text.to_string(), common: Some(name.to_ascii_uppercase()), nodes: Vec::new() };
        }
        let mut nodes = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            if let Some(r) = rest.strip_prefix('[') {
                let end = r.find(']').unwrap_or_else(|| panic!("unclosed [ in {text:?}"));
                for n in r[..end].split(':').filter(|n| !n.is_empty()) {
                    nodes.push(compile_node(n, true));
                }
                rest = &r[end + 1..];
            } else if let Some(r) = rest.strip_prefix(':') {
                rest = r;
            } else {
                let end = rest.find([':', '[']).unwrap_or(rest.len());
                nodes.push(compile_node(&rest[..end], false));
                rest = &rest[end..];
            }
        }
        assert!(nodes.iter().any(|n| !n.optional), "pattern {text:?} has no required node");
        assert!(
            nodes.iter().filter(|n| n.suffix == SuffixRule::Free).count() <= 1,
            "pattern {text:?} has more than one free suffix"
        );
        Self { text: text.to_string(), common: None, nodes }
    }

    /// The pattern as written.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The shortest header that fits: the required nodes in short form (`VOLT:NULL`, `*IDN`).
    pub fn short_form(&self) -> String {
        if let Some(c) = &self.common {
            return format!("*{c}");
        }
        self.nodes
            .iter()
            .filter(|n| !n.optional)
            .map(|n| match n.suffix {
                SuffixRule::Fixed(s) => format!("{}{s}", n.short),
                _ => n.short.clone(),
            })
            .collect::<Vec<_>>()
            .join(":")
    }

    /// The longest header that fits: every node in long form (`SENSE:VOLTAGE:DC:NULL:STATE`).
    pub fn long_form(&self) -> String {
        if let Some(c) = &self.common {
            return format!("*{c}");
        }
        self.nodes
            .iter()
            .map(|n| match n.suffix {
                SuffixRule::Fixed(s) => format!("{}{s}", n.long),
                _ => n.long.clone(),
            })
            .collect::<Vec<_>>()
            .join(":")
    }

    /// How `header` fits.
    pub fn matches(&self, header: &Header) -> Match {
        match (header, &self.common) {
            (Header::Common(m), Some(c)) => {
                if m == c {
                    Match::Yes(None)
                } else {
                    Match::No
                }
            }
            (Header::Compound(nodes), None) => {
                let mut bad_suffix = false;
                match fit(&self.nodes, nodes, &mut bad_suffix) {
                    Some(s) => Match::Yes(s),
                    None if bad_suffix => Match::BadSuffix,
                    None => Match::No,
                }
            }
            _ => Match::No,
        }
    }
}

/// Whether `h` fits `p`, and the free suffix it carries. A node whose name fits but whose suffix does not is
/// remembered, for -114.
fn fit(p: &[PNode], h: &[Node], bad_suffix: &mut bool) -> Option<Option<u32>> {
    let Some((first, rest)) = p.split_first() else {
        return h.is_empty().then_some(None);
    };
    if let Some((node, hrest)) = h.split_first() {
        if node.mnemonic == first.short || node.mnemonic == first.long {
            let suffix = match (first.suffix, node.suffix) {
                (SuffixRule::None, None) => Some(None),
                (SuffixRule::Fixed(s), Some(t)) if s == t => Some(None),
                (SuffixRule::Free, t) => Some(Some(t.unwrap_or(1))),
                _ => None,
            };
            match suffix {
                Some(own) => {
                    if let Some(found) = fit(rest, hrest, bad_suffix) {
                        return Some(own.or(found));
                    }
                }
                None => *bad_suffix = true,
            }
        }
    }
    if first.optional {
        fit(rest, h, bad_suffix)
    } else {
        None
    }
}

/// A command: its pattern, what it does as a command and as a query (handlers of type `H`), and what it is.
pub struct Entry<H> {
    pub pattern: Pattern,
    /// Its parameters as the reference writes them, for the command reference (`{<range>|MIN|MAX|DEF}`).
    pub params: &'static str,
    pub help: std::borrow::Cow<'static, str>,
    pub set: Option<H>,
    pub query: Option<H>,
}

/// A language: its commands.
pub struct Table<H> {
    entries: Vec<Entry<H>>,
}

impl<H> Default for Table<H> {
    fn default() -> Self {
        Self { entries: Vec::new() }
    }
}

impl<H> Table<H> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a command.
    pub fn add(
        &mut self,
        pattern: &str,
        params: &'static str,
        help: impl Into<std::borrow::Cow<'static, str>>,
        set: Option<H>,
        query: Option<H>,
    ) {
        assert!(set.is_some() || query.is_some(), "{pattern} does nothing");
        self.entries.push(Entry { pattern: Pattern::new(pattern), params, help: help.into(), set, query });
    }

    pub fn entries(&self) -> &[Entry<H>] {
        &self.entries
    }

    /// The handler for `header` as a command or a query, and the free suffix the header gave. A header no command fits
    /// is -113; one that fits but for a suffix, -114; a command used as a query it is not (or the other way), -113.
    pub fn find(&self, header: &Header, query: bool) -> Result<(&H, Option<u32>)> {
        let mut bad_suffix = false;
        for e in &self.entries {
            match e.pattern.matches(header) {
                Match::Yes(suffix) => {
                    let h = if query { e.query.as_ref() } else { e.set.as_ref() };
                    if let Some(h) = h {
                        return Ok((h, suffix));
                    }
                }
                Match::BadSuffix => bad_suffix = true,
                Match::No => {}
            }
        }
        Err(Error::with(
            if bad_suffix { code::HEADER_SUFFIX } else { code::UNDEFINED_HEADER },
            format!("{}{}", header.text(), if query { "?" } else { "" }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scpi::lex::units;
    use crate::scpi::param::Args;

    type Handler = Box<dyn Fn(&mut u32, &Args) -> Result<&'static str> + Send + Sync>;

    fn header(text: &str) -> Header {
        units(text.as_bytes()).next().unwrap().unwrap().header
    }

    fn fits(pattern: &str, text: &str) -> Match {
        Pattern::new(pattern).matches(&header(text))
    }

    #[test]
    fn short_long_and_optional_nodes() {
        let p = "[SENSe:]VOLTage[:DC]:NULL[:STATe]";
        for h in
            ["VOLT:NULL", "volt:dc:null", "SENS:VOLT:NULL:STAT", "sense:voltage:dc:null:state", "VOLT:DC:NULL:STATE"]
        {
            assert_eq!(fits(p, h), Match::Yes(None), "{h}");
        }
        for h in ["VOL:NULL", "VOLTAG:NULL", "VOLT:AC:NULL", "VOLT", "VOLT:NULL:STAT:X", "SENS:NULL"] {
            assert_eq!(fits(p, h), Match::No, "{h}");
        }
        assert_eq!(Pattern::new(p).short_form(), "VOLT:NULL");
        assert_eq!(Pattern::new(p).long_form(), "SENSE:VOLTAGE:DC:NULL:STATE");
    }

    #[test]
    fn optional_nodes_are_tried_both_ways() {
        // DC may be left out, so VOLT:RANG fits the DC pattern and not the AC one
        assert_eq!(fits("[SENSe:]VOLTage[:DC]:RANGe", "VOLT:RANG"), Match::Yes(None));
        assert_eq!(fits("[SENSe:]VOLTage:AC:RANGe", "VOLT:RANG"), Match::No);
        // an optional node in the middle that shares nothing with the next
        assert_eq!(fits("CONFigure[:VOLTage][:DC]", "CONF"), Match::Yes(None));
        assert_eq!(fits("CONFigure[:VOLTage][:DC]", "CONF:DC"), Match::Yes(None));
        assert_eq!(fits("CONFigure[:VOLTage][:DC]", "CONF:VOLT"), Match::Yes(None));
    }

    #[test]
    fn numeric_suffixes() {
        assert_eq!(fits("[SENSe:]DATA2", "DATA2?"), Match::Yes(None));
        assert_eq!(fits("[SENSe:]DATA2", "DATA?"), Match::BadSuffix);
        assert_eq!(fits("[SENSe:]DATA2", "DATA3?"), Match::BadSuffix);
        let p = "SYSTem:COMMunicate:LAN:DNS#";
        assert_eq!(fits(p, "SYST:COMM:LAN:DNS"), Match::Yes(Some(1)));
        assert_eq!(fits(p, "SYST:COMM:LAN:DNS2"), Match::Yes(Some(2)));
        // a suffix where the pattern takes none
        assert_eq!(fits("TRIGger:COUNt", "TRIG2:COUN"), Match::BadSuffix);
    }

    #[test]
    fn common_commands() {
        assert_eq!(fits("*IDN", "*IDN?"), Match::Yes(None));
        assert_eq!(fits("*IDN", "*idn?"), Match::Yes(None));
        assert_eq!(fits("*IDN", "IDN?"), Match::No);
        assert_eq!(fits("*RST", "*IDN"), Match::No);
    }

    #[test]
    fn the_table_finds_a_command_or_a_query_and_says_why_not() {
        let mut t: Table<Handler> = Table::new();
        t.add("TRIGger:COUNt", "{<count>}", "", Some(Box::new(|_, _| Ok("set"))), Some(Box::new(|_, _| Ok("query"))));
        t.add("INITiate[:IMMediate]", "", "", Some(Box::new(|_, _| Ok("init"))), None);
        t.add(
            "SYSTem:COMMunicate:LAN:DNS#",
            "",
            "",
            None,
            Some(Box::new(|_, a| Ok(if a.suffix == Some(2) { "two" } else { "one" }))),
        );
        let mut c = 0u32;
        let run = |c: &mut u32, text: &str| -> Result<&'static str> {
            let u = units(text.as_bytes()).next().unwrap().unwrap();
            let (h, suffix) = t.find(&u.header, u.query)?;
            let mut a = Args::new(&u.params, u.query);
            a.suffix = suffix;
            h(c, &a)
        };
        assert_eq!(run(&mut c, "TRIG:COUN 2").unwrap(), "set");
        assert_eq!(run(&mut c, "trigger:count?").unwrap(), "query");
        assert_eq!(run(&mut c, "INIT").unwrap(), "init");
        assert_eq!(run(&mut c, "INIT:IMM").unwrap(), "init");
        assert_eq!(run(&mut c, "SYST:COMM:LAN:DNS2?").unwrap(), "two");
        assert_eq!(run(&mut c, "SYST:COMM:LAN:DNS?").unwrap(), "one");
        assert_eq!(run(&mut c, "INIT?").unwrap_err().code, code::UNDEFINED_HEADER);
        assert_eq!(run(&mut c, "TRIG:CNT 2").unwrap_err().code, code::UNDEFINED_HEADER);
        assert_eq!(run(&mut c, "TRIG3:COUN 2").unwrap_err().code, code::HEADER_SUFFIX);
        assert_eq!(run(&mut c, "TRIG:CNT 2").unwrap_err().response(), "-113,\"Undefined header; TRIG:CNT\"");
    }
}
