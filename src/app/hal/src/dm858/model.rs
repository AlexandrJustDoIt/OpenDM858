// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter by the stock's `productconfig.ini`, in the folder of its calibration files: the model it was sold as
//! (`MODEL = 8458 - 858`, `MODEL = 8459 - 858E`), its serial number, its board. The current's path is the same on both
//! models but for the fuses, and an owner may have changed those: where the current ranges end follows the fuses
//! ([`ten_amps`]), nothing else in the measuring asks for the model.

use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::OnceLock;

/// The model of the meter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// `MODEL = 8458`: sold with fuses for 10 A.
    DM858,
    /// `MODEL = 8459`: sold with fuses for 3 A.
    DM858E,
}

impl Model {
    pub const fn name(self) -> &'static str {
        match self {
            Self::DM858 => "DM858",
            Self::DM858E => "DM858E",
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
static DETECTED: OnceLock<Option<Model>> = OnceLock::new();
static SERIAL: OnceLock<String> = OnceLock::new();
static HW_VER: OnceLock<String> = OnceLock::new();
static CFG_VER: OnceLock<Option<u32>> = OnceLock::new();
static CFG_VER_SET: AtomicU32 = AtomicU32::new(u32::MAX);
static TEN_AMPS_SET: AtomicU8 = AtomicU8::new(0);

/// The model: the one set by hand ([`set_model`]), else the one productconfig.ini names ([`stored_model`]), else the
/// DM858, which is what the simulated meter stands in for.
pub fn model() -> Model {
    match OVERRIDE.load(Ordering::Relaxed) {
        1 => Model::DM858,
        2 => Model::DM858E,
        _ => stored_model().unwrap_or(Model::DM858),
    }
}

/// The model productconfig.ini names; None without the file or the line.
pub fn stored_model() -> Option<Model> {
    *DETECTED.get_or_init(|| config_text().and_then(|s| s.lines().find_map(Model::parse_line)))
}

/// Set the model by hand: the simulator and the tests read no stock file.
pub fn set_model(m: Model) {
    OVERRIDE.store(
        match m {
            Model::DM858 => 1,
            Model::DM858E => 2,
        },
        Ordering::Relaxed,
    );
}

/// Whether the fuses in the meter are for 10 A, where the ranges of current and power then end; else they end at 3 A. As
/// set by hand ([`set_ten_amps`]), else as the model was sold.
pub fn ten_amps() -> bool {
    ten_amps_set().unwrap_or(model() == Model::DM858)
}

/// The fuses as set by hand: for 10 A or not; None: not set.
pub fn ten_amps_set() -> Option<bool> {
    match TEN_AMPS_SET.load(Ordering::Relaxed) {
        0 => None,
        v => Some(v == 2),
    }
}

/// Sets the fuses by hand (None: as the model was sold again). The front end takes it at its next configuration.
pub fn set_ten_amps(v: Option<bool>) {
    TEN_AMPS_SET.store(v.map_or(0, |ten| 1 + u8::from(ten)), Ordering::Relaxed);
}

/// The serial number of `[PRODUCT] SN = ...` of productconfig.ini, empty without the stock file.
pub fn serial() -> &'static str {
    SERIAL.get_or_init(|| stored("SN")).as_str()
}

/// The board's hardware version, `HW_VER = ...` of productconfig.ini, empty without the stock file. The stock never
/// asks for it either: it only tells one build of the board from another.
pub fn hw_ver() -> &'static str {
    HW_VER.get_or_init(|| stored("HW_VER")).as_str()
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
    let bases = ["/rigol/data", "/mnt/stock/rigol/data", "/data", "/cal", "/opendm858-cal"];
    for base in bases {
        if let Ok(s) = std::fs::read_to_string(Path::new(base).join("productconfig.ini")) {
            return Some(s);
        }
    }
    None
}

/// The value of `key` in productconfig.ini, empty without the file or the line.
fn stored(key: &str) -> String {
    config_text().and_then(|s| s.lines().find_map(|l| value_of(l, key)).map(str::to_string)).unwrap_or_default()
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
}
