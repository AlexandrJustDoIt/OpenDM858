// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter model, from the stock's `productconfig.ini` (`MODEL = 8458 - 858`,
//! `MODEL = 8459 - 858E`), read like the calibration files of the same folder. The DM858E's stock
//! limits the current to 3 A in software: its top current range is index 5 ("3 A") and the 10 A
//! range does not exist there. The hardware is the same on both.

use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::OnceLock;

/// The model of the meter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// `MODEL = 8458`: the top current range is 10 A.
    DM858,
    /// `MODEL = 8459`: the top current range is 3 A (the same circuit, limited in software).
    DM858E,
}

impl Model {
    pub const fn name(self) -> &'static str {
        match self {
            Self::DM858 => "DM858",
            Self::DM858E => "DM858E",
        }
    }

    /// The highest current range index the model offers: 6 is the 10 A range, 5 the 3 A one.
    pub const fn top_current(self) -> u8 {
        match self {
            Self::DM858 => 6,
            Self::DM858E => 5,
        }
    }

    /// The `MODEL =` code of the stock's productconfig.ini.
    pub const fn stock_code(self) -> u16 {
        match self {
            Self::DM858 => 8458,
            Self::DM858E => 8459,
        }
    }

    /// The model of a `MODEL = code - name` line of productconfig.ini.
    fn parse_line(line: &str) -> Option<Self> {
        let line = line.trim();
        if !line.get(..5)?.eq_ignore_ascii_case("model") {
            return None;
        }
        let rest = line.get(5..)?.trim_start().strip_prefix('=')?;
        let code: u16 = rest.trim().split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
        match code {
            8458 => Some(Self::DM858),
            8459 => Some(Self::DM858E),
            _ => None,
        }
    }
}

static OVERRIDE: AtomicU8 = AtomicU8::new(0);
static DETECTED: OnceLock<Model> = OnceLock::new();
static SERIAL: OnceLock<String> = OnceLock::new();
static CFG_VER: OnceLock<Option<u32>> = OnceLock::new();
static CFG_VER_SET: AtomicU32 = AtomicU32::new(u32::MAX);

/// The model: the one set by hand when there is no stock file (the simulator and the tests), else
/// the one productconfig.ini names, else the DM858 (10 A) default.
pub fn model() -> Model {
    match OVERRIDE.load(Ordering::Relaxed) {
        1 => Model::DM858,
        2 => Model::DM858E,
        _ => *DETECTED.get_or_init(detect),
    }
}

/// Set the model by hand: the simulator and the tests read no stock file.
pub fn set_model(m: Model) {
    OVERRIDE.store(match m { Model::DM858 => 1, Model::DM858E => 2 }, Ordering::Relaxed);
}

/// The serial number of `[PRODUCT] SN = ...` of productconfig.ini, empty without the stock file.
pub fn serial() -> &'static str {
    SERIAL
        .get_or_init(|| {
            config_text()
                .and_then(|s| s.lines().find_map(|l| value_of(l, "SN")).map(|v| v.to_string()))
                .unwrap_or_default()
        })
        .as_str()
}

/// The board's configuration version: the one set by hand ([`set_cfg_ver`]), else the meter's own
/// ([`stored_cfg_ver`]), else 0 (as the stock starts). It tells which of the stock's two HY3131 rows the DC volt
/// 100 mV and 1 V ranges take (`SYSTem:CFGVER` sets it on the stock, `RIGOL_ADC_SetCfgVer`); the board was
/// calibrated with them.
pub fn cfg_ver() -> u32 {
    match CFG_VER_SET.load(Ordering::Relaxed) {
        u32::MAX => stored_cfg_ver().unwrap_or(0),
        v => v,
    }
}

/// The meter's own configuration version, `CFG_VER = ...` of productconfig.ini; None without the file or the line.
pub fn stored_cfg_ver() -> Option<u32> {
    *CFG_VER.get_or_init(|| {
        config_text().and_then(|s| s.lines().find_map(|l| value_of(l, "CFG_VER")).and_then(|v| v.parse().ok()))
    })
}

/// Sets the configuration version by hand (None: the meter's own again). The front end takes it at its next
/// configuration.
pub fn set_cfg_ver(v: Option<u32>) {
    CFG_VER_SET.store(v.map_or(u32::MAX, |v| v.min(u32::MAX - 1)), Ordering::Relaxed);
}

/// The stock's productconfig.ini, in the folder of the calibration files.
fn config_text() -> Option<String> {
    let bases = [
        "/rigol/data",
        "/mnt/stock/rigol/data",
        "/data",
        "/cal",
        "/opendm858-cal",
    ];
    for base in bases {
        if let Ok(s) = std::fs::read_to_string(Path::new(base).join("productconfig.ini")) {
            return Some(s);
        }
    }
    None
}

fn detect() -> Model {
    config_text()
        .and_then(|s| s.lines().find_map(Model::parse_line))
        .unwrap_or(Model::DM858)
}

/// The value of a `KEY = value` line, matched exactly (so `SN` does not catch `SN2`).
fn value_of<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let line = line.trim();
    let rest = line.get(key.len()..)?;
    if !line.get(..key.len())?.eq_ignore_ascii_case(key) {
        return None;
    }
    Some(rest.trim_start().strip_prefix('=')?.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stock_model_line_decides_the_model() {
        assert_eq!(Model::parse_line("MODEL = 8458 - 858"), Some(Model::DM858));
        assert_eq!(Model::parse_line("MODEL = 8459 - 858E"), Some(Model::DM858E));
        assert_eq!(Model::parse_line("  model=8459"), Some(Model::DM858E));
        assert_eq!(Model::parse_line("SN = 20240101001"), None);
        assert_eq!(Model::parse_line("MODEL = 1234 - other"), None);
    }

    #[test]
    fn the_config_version_is_its_own_key() {
        assert_eq!(value_of("CFG_VER = 1", "CFG_VER"), Some("1"));
        assert_eq!(value_of("cfg_ver=0", "CFG_VER"), Some("0"));
        assert_eq!(value_of("HW_VER = 01.02", "CFG_VER"), None);
        assert_eq!(value_of("CFG_VERSION = 2", "CFG_VER"), None);
    }

    #[test]
    fn the_serial_comes_from_the_product_section() {
        assert_eq!(value_of("SN = 20240101001", "SN"), Some("20240101001"));
        assert_eq!(value_of("  sn=abc123  ", "SN"), Some("abc123"));
        assert_eq!(value_of("SN2 = nope", "SN"), None);
        assert_eq!(value_of("[PRODUCT]", "SN"), None);
    }

    #[test]
    fn the_e_model_has_no_10a_range() {
        use super::super::frontend::WireFunction;
        use super::super::range::range_count;
        assert_eq!(Model::DM858.top_current(), 6);
        assert_eq!(Model::DM858E.top_current(), 5);
        // only the current functions are limited: the E stops at 3 A, everything else is untouched
        set_model(Model::DM858E);
        assert_eq!(range_count(WireFunction::Dci), 6);
        assert_eq!(range_count(WireFunction::Aci), 6);
        assert_eq!(range_count(WireFunction::Dcv), 5);
        assert_eq!(range_count(WireFunction::Cap), 8);
        set_model(Model::DM858);
        assert_eq!(range_count(WireFunction::Dci), 7);
    }
}
