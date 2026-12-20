// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Linux hardware front end for DM858: HY3131 over `/dev/spidev*` + 74HC595 bitbang over GPIO,
//! applying stock-recovered HY3131+595 configuration on selection changes.
//!
//! # Safety
//! The 595 map is recovered and working on the unit (DCV, ACV, DIODE, CONT, Ω 2WR verified;
//! `docs/dm858-595-map.md`). All ranges are selectable — the DM858E's 3 A limit was a software
//! restriction of the stock and the hardware is the same. 595 actuation is still **disabled by
//! default** and must be explicitly enabled by the caller: the latch is unreadable, so the state is
//! only what the cache says. HY3131 configuration writes are gated the same way.

#![cfg(target_os = "linux")]

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::thread;
use std::time::Duration;

use super::timing;
use super::frontend::{spidev, Config, FrontEnd, FrontEndError, PowerBlock, PowerScales, RawReading, WireFunction, WireRate};
use super::model;
use super::range;
use super::stock_config::{self, StockConfig};

/// 8-bit shift register (SN74AHC595) control: shift MSB-first (b7→b0), Qn=bn, latch after 8 bits.
pub trait Shift595: Send {
    fn write_byte(&mut self, byte: u8) -> Result<(), FrontEndError>;
}

impl Shift595 for Box<dyn Shift595> {
    fn write_byte(&mut self, byte: u8) -> Result<(), FrontEndError> {
        (**self).write_byte(byte)
    }
}

/// No-op 595 driver (never touches hardware). Used when 595 actuation is disabled.
#[derive(Clone, Debug, Default)]
pub struct Noop595 {
    pub last: Option<u8>,
}

impl Shift595 for Noop595 {
    fn write_byte(&mut self, byte: u8) -> Result<(), FrontEndError> {
        self.last = Some(byte);
        Ok(())
    }
}

/// Best-effort decode of HY3131 AD1 raw count from unpacked acquisition bytes.
///
/// Observed (2WR, 100 Ω range): AD1 bytes [0..3] behave as a little-endian 24-bit code
/// in the lower 3 bytes (e.g. 1.1 Ω -> ~0x0361xx, open -> 0x7ffffe). This mapping is
/// provisional and requires validation/calibration across ranges and modes.
fn decode_ad1_count_raw(ad: &super::frontend::AdRaw) -> Option<i32> {
    let s = ad.as_slice();
    if s.len() < 3 {
        return None;
    }
    let raw = (s[0] as u32) | ((s[1] as u32) << 8) | ((s[2] as u32) << 16);
    let v = if raw & 0x0080_0000 != 0 {
        (raw | 0xFF00_0000) as i32
    } else {
        raw as i32
    };
    Some(v)
}

/// Provisional overload detection for decoded raw AD1 count (near full-scale).
/// With the calibration points loaded the value check in `decode_calibrated` (over fs * overrange)
/// is the real detector; this raw threshold only catches codes at the ADC rails — the ohm amp's
/// open-circuit reads 0x7ffffe. Both polarities, since cali points go to -100 % as well.
fn ad1_overload_raw(raw_count: i32) -> bool {
    raw_count >= 0x007F_F000 || raw_count <= -0x007F_F000
}

#[derive(Clone, Copy, Debug)]
struct CalPoint {
    adc: f64,
    ref_value: f64,
}

/// The HY3131's counter status register and its latched comparator output (ACPO).
const CTSTA: u8 = 0x14;
const ACPO: u8 = 0x40;
/// R20 with the comparator on PB3 (wired to COM: 0 V) and enabled; R21 with the low threshold over 0 V (code 6, the
/// reference ladder's VDSC<11>, two steps over its middle: the latch clears), with the high one under 0 V (code 6
/// high, VDSC<7>, two steps under it: it sets), and with both at the ladder's ends (code 0, VDSC<16> and VDSC<2>:
/// +-162 mV at the input, measured). Codes 7 are pins (PB<7>, PB<6>), not the ladder: after a range change the
/// pin can sit over 0 V for seconds, the latch not set, and a steady 0 V look like peaks (seen on the meter).
const CMP_ON_PB3: u8 = 0xd0;
const CMP_CLEAR: u8 = 0x06;
const CMP_SET: u8 = 0x60;
const CMP_ENDS: u8 = 0x00;

/// AD2's peak hold: PKHMIN (0Eh-10h) and PKHMAX (11h-13h), 19-bit samples sign-extended to 24 bits.
const PKHMIN: u8 = 0x0e;
/// The registers a power start and the switch to the inputs leave set, read back after the switch: the amplifiers'
/// inputs and feedback (R32, R25), the volts' tap (2Ah-2Fh), AD2 and AD3 (R26, R34-R36), the oscillator (R33) - each
/// with the bits the datasheet names. The others read as the chip sets them: R34's bit 0, a 0 in the datasheet, reads
/// 1 while AD3 runs.
const POWER_PATH: [(u8, u8); 11] = [
    (0x25, 0xff),
    (0x26, 0xbf),
    (0x2a, 0xff),
    (0x2d, 0xff),
    (0x2e, 0xff),
    (0x2f, 0xff),
    (0x32, 0xff),
    (0x33, 0xff),
    (0x34, 0xbc),
    (0x35, 0xfc),
    (0x36, 0xff),
];
/// AD2's samples run from -2^18 to 2^18 - 1: one at either end is the input clipped there.
const AD2_TOP: i32 = 0x3_ffff;

/// Whether AD2's peak hold, as read (PKHMIN then PKHMAX), has a sample at the converter's rail: the input's peaks
/// went past what AD2 takes, and the RMS of that window is short of the truth (AC volts at 1 V: a crest factor of 2.5
/// at full scale read 16 % low, 3 read 30 % low - silently, the RMS converter knows nothing of it).
fn peaks_at_rail(pk: &[u8; 6]) -> bool {
    let s24 = |b: &[u8]| {
        let v = i32::from(b[0]) | i32::from(b[1]) << 8 | i32::from(b[2]) << 16;
        if v & 0x80_0000 != 0 { v - (1 << 24) } else { v }
    };
    s24(&pk[3..6]) >= AD2_TOP || s24(&pk[0..3]) < -AD2_TOP
}

/// The points a file reads by now ([`calibration::in_use`]: the factory's, with the user's in them while they are on),
/// as the decode takes them, its path, and the factory's largest reference - the range's full scale in the file's unit,
/// which maps a reference to the reading whatever points the user added past it.
fn load_cal_points(func: u8, range: u8) -> Option<(Vec<CalPoint>, String, f64)> {
    let u = super::calibration::in_use(func, range)?;
    Some((u.points.iter().map(|p| CalPoint { adc: p.count, ref_value: p.reference }).collect(), u.path, u.full))
}

/// A file's points as the decode takes them (the tests' fixtures).
#[cfg(test)]
fn parse_cal_points(b: &[u8], func: u8, range: u8) -> Option<Vec<CalPoint>> {
    super::calibration::parse(b, func, range).map(|pts| pts.iter().map(|p| CalPoint { adc: p.count, ref_value: p.reference }).collect())
}

/// The largest reference of points (a fixture's full scale).
#[cfg(test)]
fn full_of(pts: &[CalPoint]) -> f64 {
    pts.iter().map(|p| p.ref_value.abs()).fold(0.0, f64::max)
}

/// Which calibration file a configuration's decode uses: `None` for those that need none (the counters' frequency is
/// a count against the crystal). The sensor has none yet: its circuit constants are provisional. The two top current
/// ranges, 3 A and 10 A, share the stock's top file, index 5 - neither model has a sixth: the DM858E's is its 3 A
/// calibration (the fine row), the DM858's its 10 A one (the coarse row).
fn cal_file_of(cfg: &Config) -> Option<(u8, u8)> {
    super::calibration::file_of(cfg.function, cfg.range)
}

/// The full scale the configuration's calibration file writes its references for (`decode_points` rescales by it):
/// its range's, but the top current file's is the model's top range ([`super::calibration::file_full_scale`]).
fn cal_full_scale(cfg: &Config, m: model::Model) -> f64 {
    super::calibration::file_full_scale(cfg.function, cfg.range, m)
}

/// A calibration's id: a checksum of its points, never 0.
fn cal_id(pts: &[CalPoint]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for p in pts {
        for b in p.adc.to_bits().to_le_bytes().into_iter().chain(p.ref_value.to_bits().to_le_bytes()) {
            h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
    }
    h.max(1)
}

fn ref_to_ohms(fs: f64, ref_value: f64, max_ref: f64) -> Option<f64> {
    if fs <= 0.0 || max_ref <= 0.0 {
        return None;
    }
    // Calibration refs are stored in display/range-scaled units (e.g. 100Ω range: 0..100,
    // 1kΩ range: 0..1.0, 10kΩ range: 0..10). Map ref -> ohms using the range full-scale.
    Some(ref_value * (fs / max_ref))
}

/// Piecewise-linear interpolation of ADC count to reference value using calibration points.
fn interp_cal(count: f64, pts: &[CalPoint]) -> Option<f64> {
    let pts: Vec<super::calibration::Point> = pts.iter().map(|p| super::calibration::Point { count: p.adc, reference: p.ref_value }).collect();
    super::calibration::reference_at(&pts, count)
}

/// Provisional HY3131 acquisition decode.
///
/// Returns `(value_in_display_units, overload)` when a preliminary decode is available.
/// This is intentionally conservative: unknown modes/ranges return `None`.
/// The fast converters' data register, AD2<23:0> at R03-R05 (signed, little-endian): AD2's conversion, or AD3's with
/// SDO23 set (R34).
fn decode_ad2_count_raw(ad: &super::frontend::AdRaw) -> Option<i32> {
    ad.ad2().try_into().ok().map(s24)
}

/// The low-pass filter's output, LPF<23:0> at R06-R08 (signed, little-endian): the average of AD2's conversions, or
/// AD3's with SDO23.
fn decode_lpf_count_raw(ad: &super::frontend::AdRaw) -> Option<i32> {
    ad.lpf().try_into().ok().map(s24)
}

/// A signed 24-bit little-endian word.
fn s24(b: [u8; 3]) -> i32 {
    let raw = u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16;
    ((raw << 8) as i32) >> 8
}

/// The RMS converter's 38 bits, sign-extended to 40 at R09-R0D (low byte first): signed - the upper chain on X times
/// Y goes negative.
fn s40(b: &[u8]) -> i64 {
    let raw = (0..5).fold(0u64, |acc, i| acc | u64::from(b[i]) << (8 * i));
    ((raw << 24) as i64) >> 24
}

/// Power's volts on the 10 kOhm tap: counts a volt, nominal (measured on one meter against AD1: 12446 at AD3's input
/// gain 2, so half that at its 1), until the unit's own is calibrated.
const POWER_VOLTS_COUNTS: f64 = 6_223.0;

fn decode_rms_count(ad: &super::frontend::AdRaw) -> Option<f64> {
    let s = ad.as_slice();
    if s.len() < 14 { return None; }
    // RMS = R09-R0D (bytes 9-13), 37-bit little-endian value
    let rms = (s[9] as u64)
        | ((s[10] as u64) << 8)
        | ((s[11] as u64) << 16)
        | ((s[12] as u64) << 24)
        | (((s[13] & 0x1F) as u64) << 32);
    Some((rms as f64).sqrt())
}

/// A row's `{reg, val}` pairs with the patches over them: a patched register keeps its place with the patch's value,
/// one the row lacks follows it.
fn overlay(pairs: &mut Vec<(u8, u8)>, patches: &[(u8, u8)]) {
    for &(reg, val) in patches {
        match pairs.iter_mut().find(|p| p.0 == reg) {
            Some(p) => p.1 = val,
            None => pairs.push((reg, val)),
        }
    }
}

fn decode_reading(config: Config, ad: &super::frontend::AdRaw, dbg: &mut String) -> Option<(f64, bool)> {
    let raw1 = decode_ad1_count_raw(ad)?;
    let raw2 = decode_ad2_count_raw(ad).unwrap_or(0);
    let lpf = decode_lpf_count_raw(ad).unwrap_or(0);
    let rms = decode_rms_count(ad).unwrap_or(0.0);
    let raw = match config.function {
        // Temporary stopgap: ACV AD2 causes autorange runaway due to range config issue.
        WireFunction::Acv => raw1,
        _ => raw1,
    };
    let is_overload_raw = match config.function {
        WireFunction::Acv => raw as u32 >= 0x00FF_FF00,
        _ => ad1_overload_raw(raw),
    };
    if is_overload_raw {
        dbg.push_str(&format!("raw={raw} ad1={raw1} rms={rms:.0} count=ov overload"));
        // at the converter's rail: too much, the way it went (the peaks watch arms by the sign)
        return Some((f64::INFINITY.copysign(f64::from(raw)), true));
    }
    let count = match config.function {
        // CONT/DIODE/DCV/DCI cali use raw AD1 count.
        WireFunction::Acv => raw,
        WireFunction::Cont | WireFunction::Diode | WireFunction::Dcv | WireFunction::Dci => raw,
        _ => raw,
    };
    if config.function == WireFunction::Acv {
        dbg.push_str(&format!("ad1={raw1} ad2={raw2} lpf={lpf} rms={rms:.0} "));
    }

    match config.function {
        WireFunction::Ohm2 | WireFunction::Ohm4 | WireFunction::Cont => {
            dbg.push_str(&format!("raw={raw} count={count} "));
            decode_resistance(config, count as f64, dbg)
        }
        WireFunction::Dcv | WireFunction::Acv | WireFunction::Dci => {
            dbg.push_str(&format!("raw={raw} count={count} "));
            decode_calibrated(config, count as f64, dbg)
        }
        WireFunction::Diode => {
            dbg.push_str(&format!("raw={raw} count={count} "));
            decode_diode(config, count as f64, dbg)
        }
        _ => {
            dbg.push_str(&format!("raw={raw} count={count} decode=unsupported"));
            None
        }
    }
}

/// 2WR/4WR/continuity resistance decode using stock calibration points when available.
fn decode_resistance(config: Config, count: f64, dbg: &mut String) -> Option<(f64, bool)> {
    // Continuity: stock config is fixed (range not used) and uses cali_7_0.cal (~0..1000 Ω ref scale).
    let (func, range, fs) = match config.function {
        WireFunction::Cont => (config.function as u8, 0u8, 1000.0f64),
        _ => {
            let r = config.range;
            let fs = range::full_scale(WireFunction::Ohm2, r);
            if fs <= 0.0 {
                return None;
            }
            (config.function as u8, r as u8, fs)
        }
    };

    // Prefer stock per-range calibration (cali_{func}_{range}.cal) if present.
    if let Some((pts, path, max_ref)) = load_cal_points(func, range) {
        if let Some(refv) = interp_cal(count, &pts) {
            if let Some(ohms) = ref_to_ohms(fs, refv, max_ref) {
                if !ohms.is_finite() {
                    dbg.push_str(&format!(
                        "cal={path} ref={refv:.6} ohms=inf"
                    ));
                    return Some((f64::INFINITY, true));
                }
                let overload = ohms.abs() > fs * range::overrange(config.function, config.range);
                dbg.push_str(&format!(
                    "cal={path} ref={refv:.6} max_ref={max_ref:.6} fs={fs:.6} ohms={ohms:.6} ov={overload}"
                ));
                return Some((ohms, overload));
            }
        }
        dbg.push_str(&format!("cal={path} interp=fail"));
    } else {
        dbg.push_str(&format!(
            "cal=none func={func} range={range} fs={fs:.6}"
        ));
    }

    // Fallback provisional scaling when calibration files are unavailable.
    // Note: fallback uses corrected count in stock-cal space; coefficients may need tuning.
    let ohms = match (config.function, range) {
        (WireFunction::Cont, _) => count * (fs / 8_388_607.0),
        (_, 0) => count * (1.1 / 221_800.0),
        _ => count * (fs / 8_388_607.0),
    };
    if !ohms.is_finite() {
        return Some((f64::INFINITY, true));
    }
    let overload = ohms.abs() > fs * range::overrange(config.function, config.range);
    dbg.push_str(&format!(" fallback ohms={ohms:.6} ov={overload}"));
    Some((ohms, overload))
}

/// DCV/ACV decode using stock calibration points when available.
/// The cali interpolation shared by the decodes, without a fallback (for functions whose count is
/// not an AD1 code, like capacitance's comparator period).
fn decode_cal(config: Config, count: f64, dbg: &mut String) -> Option<(f64, bool)> {
    let func = config.function as u8;
    let range = config.range as u8;
    let fs = range::full_scale(config.function, config.range);
    if fs <= 0.0 {
        dbg.push_str(&format!("fs=invalid func={func} range={range}"));
        return None;
    }
    let (file_func, file) = cal_file_of(&config)?;
    let (pts, path, full) = load_cal_points(file_func, file)?;
    decode_points_as(config, count, &pts, full, &path, dbg, model::model())
}

/// A count through calibration points to the value as measured - nothing zeroed or clamped - and the overload.
#[cfg(test)]
fn decode_points(config: Config, count: f64, pts: &[CalPoint], path: &str, dbg: &mut String) -> Option<(f64, bool)> {
    decode_points_as(config, count, pts, full_of(pts), path, dbg, model::model())
}

/// [`decode_points`] for model `m`.
/// `max_ref`: the factory's largest reference, the range's full scale in the file's unit.
#[allow(clippy::too_many_arguments)]
fn decode_points_as(
    config: Config,
    count: f64,
    pts: &[CalPoint],
    max_ref: f64,
    path: &str,
    dbg: &mut String,
    m: model::Model,
) -> Option<(f64, bool)> {
    let fs = range::full_scale(config.function, config.range);
    let refv = interp_cal(count, pts)?;
    let v = ref_to_ohms(cal_full_scale(&config, m), refv, max_ref)?;
    if !v.is_finite() {
        dbg.push_str(&format!("cal={path} ref={refv:.6} v=inf"));
        return Some((f64::INFINITY, true));
    }
    // a range set by hand shows to where its converter is measured linear (the DC volt 100 mV and 1 V ranges past
    // their overrange); autorange keeps to the overrange (the core's ranges)
    let overload = v.abs() > fs * range::shown_to(config.function, config.range);
    dbg.push_str(&format!(
        "cal={path} ref={refv:.6} max_ref={max_ref:.6} fs={fs:.6} v={v:.6} ov={overload}"
    ));
    Some((v, overload))
}

/// Calibration-interpolated AD1 decode, shared by DCV and DCI (DC V and DC A are the
/// same AD1 rows): `cali_{func}_{range}.cal` points map the count to display units. DCV is verified on
/// the unit; for DCI the count space (raw, as DCV uses) is provisional until checked - the debug line
/// shows both raw and count for that.
/// The count lies past the configuration's outermost calibration points: its value extends their outer segment.
fn past_the_points(config: &Config, count: f64) -> bool {
    cal_file_of(config).and_then(|(f, r)| load_cal_points(f, r)).is_some_and(|(pts, _, _)| outside(count, &pts))
}

/// The count lies outside the points' counts.
fn outside(count: f64, pts: &[CalPoint]) -> bool {
    let (lo, hi) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.adc), hi.max(p.adc)));
    count < lo || count > hi
}

fn decode_calibrated(config: Config, count: f64, dbg: &mut String) -> Option<(f64, bool)> {
    if range::full_scale(config.function, config.range) <= 0.0 {
        dbg.push_str(&format!("fs=invalid func={} range={}", config.function as u8, config.range as u8));
        return None;
    }
    if let Some(out) = decode_cal(config, count, dbg) {
        return Some(out);
    }
    // Fallback provisional linear scaling.
    let fs = range::full_scale(config.function, config.range);
    let v = count * (fs / 8_388_607.0);
    if !v.is_finite() {
        return Some((f64::INFINITY, true));
    }
    let overload = v.abs() > fs * range::shown_to(config.function, config.range);
    dbg.push_str(&format!(" fallback v={v:.6} ov={overload}"));
    Some((v, overload))
}

/// Diode decode using stock calibration points (cali_8_0.cal, ref in volts, 0..2V).
fn decode_diode(config: Config, count: f64, dbg: &mut String) -> Option<(f64, bool)> {
    let func = config.function as u8;
    let range = 0u8;
    let fs = 2.0f64;
    if let Some((pts, path, _)) = load_cal_points(func, range) {
        if let Some(v) = interp_cal(count, &pts) {
            if !v.is_finite() {
                dbg.push_str(&format!("cal={path} v=inf"));
                return Some((f64::INFINITY, true));
            }
            let overload = v.abs() > fs * range::overrange(config.function, config.range);
            dbg.push_str(&format!("cal={path} v={v:.6} fs={fs:.6} ov={overload}"));
            return Some((v, overload));
        }
        dbg.push_str(&format!("cal={path} interp=fail"));
    } else {
        dbg.push_str(&format!("cal=none func={func} range={range} fs={fs:.6}"));
    }
    // Fallback: provisional linear scale (uncalibrated).
    let v = count * (fs / 8_388_607.0);
    if !v.is_finite() {
        return Some((f64::INFINITY, true));
    }
    let overload = v.abs() > fs * range::overrange(config.function, config.range);
    dbg.push_str(&format!(" fallback v={v:.6} ov={overload}"));
    Some((v, overload))
}

/// Sysfs GPIO bitbanger for 74HC595 on PE8(RCLK)/PE9(SER)/PE10(SRCLK).
///
/// Uses global GPIO numbers (default PE8=136, PE9=137, PE10=138 on A40i/R40).
/// Exports pins on creation and leaves them exported. Requires write access to sysfs GPIO.
pub struct Sysfs595 {
    rclk: GpioOut,
    ser: GpioOut,
    srclk: GpioOut,
}

struct GpioOut {
    value: File,
}

impl GpioOut {
    fn export(num: u32) -> Result<Self, FrontEndError> {
        let base = Path::new("/sys/class/gpio");
        let gpath = base.join(format!("gpio{num}"));
        if !gpath.exists() {
            let mut f = OpenOptions::new()
                .write(true)
                .open(base.join("export"))
                .map_err(|_| FrontEndError::Bus)?;
            write!(f, "{num}").map_err(|_| FrontEndError::Bus)?;
            // wait for udev/sysfs
            for _ in 0..50 {
                if gpath.join("direction").exists() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        // set direction out, initial low
        let mut dir = OpenOptions::new()
            .write(true)
            .open(gpath.join("direction"))
            .map_err(|_| FrontEndError::Bus)?;
        dir.write_all(b"low").map_err(|_| FrontEndError::Bus)?;
        let value = OpenOptions::new()
            .write(true)
            .open(gpath.join("value"))
            .map_err(|_| FrontEndError::Bus)?;
        Ok(Self { value })
    }

    fn set(&mut self, high: bool) -> Result<(), FrontEndError> {
        use std::io::{Seek, SeekFrom};
        self.value.seek(SeekFrom::Start(0)).map_err(|_| FrontEndError::Bus)?;
        self.value
            .write_all(if high { b"1" } else { b"0" })
            .map_err(|_| FrontEndError::Bus)?;
        Ok(())
    }
}

impl Sysfs595 {
    /// Create using default DM858 GPIO numbers: RCLK=PE8/136, SER=PE9/137, SRCLK=PE10/138.
    pub fn new_default() -> Result<Self, FrontEndError> {
        Self::new(136, 137, 138)
    }

    /// Create using explicit global GPIO numbers for (RCLK, SER, SRCLK).
    pub fn new(rclk: u32, ser: u32, srclk: u32) -> Result<Self, FrontEndError> {
        let rclk = GpioOut::export(rclk)?;
        let ser = GpioOut::export(ser)?;
        let srclk = GpioOut::export(srclk)?;
        let mut s = Self { rclk, ser, srclk };
        // idle low
        s.rclk.set(false)?;
        s.ser.set(false)?;
        s.srclk.set(false)?;
        Ok(s)
    }
}

impl Shift595 for Sysfs595 {
    fn write_byte(&mut self, byte: u8) -> Result<(), FrontEndError> {
        // MSB first, b7 -> b0. Shift on rising edge of SRCLK, latch on rising edge of RCLK.
        self.rclk.set(false)?;
        for bit in (0..8).rev() {
            let v = (byte >> bit) & 1 != 0;
            self.ser.set(v)?;
            // small delay not strictly necessary in userspace but cheap; sysfs writes are slow anyway
            self.srclk.set(true)?;
            self.srclk.set(false)?;
        }
        self.ser.set(false)?;
        self.rclk.set(true)?; // latch
        self.rclk.set(false)?;
        Ok(())
    }
}

/// Safety/actuation policy for [`StockFrontEnd`]. The default allows nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct ActuationPolicy {
    /// Allow writing HY3131 configuration registers over SPI.
    pub hy3131: bool,
    /// Allow writing/latching the 595 byte. **DANGEROUS**: semantics/state unconfirmed.
    pub shift595: bool,
}

impl ActuationPolicy {
    pub fn none() -> Self {
        Self::default()
    }
    /// Enable HY3131 config writes only (595 remains disabled).
    pub fn hy3131_only() -> Self {
        Self { hy3131: true, shift595: false }
    }
    /// Enable both HY3131 and 595 writes. Caller asserts hardware validation/safe state.
    pub fn full() -> Self {
        Self { hy3131: true, shift595: true }
    }
}

/// Real front end using stock-recovered HY3131+595 scheme.
///
/// On `configure`, computes the stock config for the requested (function, concrete range, rate)
/// and applies it in stock order: HY3131 `ADCInitial` (26 pairs) then 595 byte when `m_595Mode`
/// changes. Every range of the DM858 is selectable.
/// The HY3131's die sensor read in place of the measurement (datasheet 12.4): AD1 on the sensor's two outputs in turn
/// (SAD1I 10, then 11), their difference free of the sensor's offset. Whatever the row, AD1 runs the Sensor row's
/// setup for it - timing, input gain, reference - so every function reads the codes the Sensor function's cold
/// junction does. Each switch restarts AD1, whose filter would hold the other input's samples otherwise, and its first
/// conversions after a restart are dropped. The rows that run AD1 off - AC, the counters, the capacitance - stop AD2,
/// AD3 and the RMS block for it (running, they put the codes kelvins off: measured 41 to 49 C for 40) and go back
/// whole after it, as at a configure of the same configuration.
#[derive(Clone, Debug)]
struct DieProbe {
    /// the row's own R22, R23, R25, R28 and R33, put back after; on a row that runs AD1 off the whole row goes back
    row: [u8; 5],
    /// 0: the first output (SAD1I 10), 1: the second (11)
    phase: u8,
    /// when the next code is read
    next: std::time::Instant,
    /// this phase's codes, the first PROBE_DROP not used
    codes: Vec<i32>,
    /// the first phase's mean code and its codes (for the log)
    lo: f64,
    lo_codes: Vec<i32>,
    started: std::time::Instant,
}

/// The die probe's AD1: the Sensor row's timing (a conversion every 6.25 ms), enable byte (the reference's buffer on)
/// and reference (PB<6> against AGND); its input gain is AD1IG 00 in R25.
const PROBE_R22: u8 = 0x02;
const PROBE_R23: u8 = 0x88;
const PROBE_R28: u8 = 0x31;
/// The conversions dropped after each AD1 restart - on the meter only the first is partial (0 or part of the code) -
/// and those averaged.
const PROBE_DROP: usize = 2;
const PROBE_TAKE: usize = 8;

/// The die sensor's codes (`lo` at SAD1I 10, `hi` at 11) as degrees C: the transfer the Sensor function's cold
/// junction reads by, the DM40's and provisional - its absolute value is uncertain by some kelvin, its changes are the
/// sensor's.
pub fn die_celsius(lo: f64, hi: f64) -> f64 {
    (hi - lo) / 640_000.0 * 314.15 - 289.15
}

/// The in-flight sensor mux sequence: R33 0xAE / 0xAC / 0xAF over 700/800 ms phases. The
/// phases run across reads instead of sleeping, so the UI keeps drawing while it settles.
#[derive(Clone, Copy)]
struct SensorSeq {
    phase: u8,
    deadline: std::time::Instant,
    a: i32,
    b: i32,
    b1: i32,
    cj: f32,
}

pub struct StockFrontEnd<R: Shift595 = Noop595> {
    spi: spidev::SpiDev,
    shift: R,
    policy: ActuationPolicy,
    config: Config,
    m595_mode: Option<u8>,
    /// Last computed stock config (for diagnostics), even if not actuated.
    pub last_stock: Option<StockConfig>,
    /// Debug: registers that stay as set over every row this front end writes - a configure, the die probe's
    /// return, `rawcfg` - until cleared; and a relay byte that does the same (`patch` script command).
    patches: Vec<(u8, u8)>,
    patch_595: Option<u8>,
    /// Each patched register's value before its first patch: `patch_clear` writes them back, as a register no row
    /// holds (R34's AD3 switch, R35) would keep its patch otherwise.
    patched_from: Vec<(u8, u8)>,
    /// Power: AD3 runs (a power start) - a row of any other function stops it and clears its registers, which no stock
    /// row but capacitance's writes; and the upper chain on X times Y.
    ad3_on: bool,
    power_xy: bool,
    /// Debug: a register written wrong at the next switch to the inputs, before the read-back or after it
    /// (`power_fault`).
    power_fault: Option<(u8, u8, bool)>,
    /// The R22 (AD1 timing) the chip last ran with, when HY3131 was actuated.
    last_r22: Option<u8>,
    /// The row's counter-input mux (R25): it goes out again between the counter's ENCTR off and
    /// on edges at every window restart - the counter only starts when the mux is written in
    /// that window (write timing races made the FREQ counter start or not at random otherwise).
    last_r25: Option<u8>,
    /// DC volts on 100 mV: the side the comparator's latch is armed for (true: positive peaks), None before the
    /// first conversion of a configuration (peaks_seen)
    cmp_armed: Option<bool>,
    /// The R20 (counter/enable bits) the chip last ran with, when HY3131 was actuated.
    last_r20: Option<u8>,
    /// The oscillator period in gate ticks of the CAP counter: the average over every counted
    /// period since the window start (a DM40-style whole-window average, not a per-sample ratio -
    /// the ratio swings by one whole period and made the display crawl in steps).
    cap_period: f64,
    /// The window the average is taken over: the deltas of the last ~3 s (gate ticks and counted
    /// periods per sample), oldest retires. A long-ago reconfigure cannot bias the reading and a
    /// slow drift still shows.
    cap_win: std::collections::VecDeque<(std::time::Instant, u32, u32)>,
    /// The previous CAP counter sample (cta, ctb, ctc, when it was read): the periods between two
    /// samples add to the sum, so a 24-bit counter wrap cannot corrupt it.
    cap_prev: Option<(u32, u32, u32, std::time::Instant)>,
    /// When the period counter last advanced. The gate ticks (cta) run free even without an
    /// oscillation, so the "no periods at all" case is judged by ctb standing still: a capacitor
    /// far above the range keeps the oscillator from ever completing a period (observed: 92 µF on
    /// the 1 nF range froze ctb and the display held a stale stray reading forever).
    cap_ctb_tick: Option<std::time::Instant>,
    cap_progress_at: Option<std::time::Instant>,
    /// The continuous counters: every valid delta accumulates here across counter restarts, so
    /// the reading is one running average instead of a fresh short window every few seconds.
    /// Reset only when the capacitance really changes (swap detector) or the range does.
    cap_run_cta: u64,
    cap_run_ctb: u64,
    cap_run_start: Option<std::time::Instant>,
    /// The output updates a few times a second and stands in between, like the DM40's.
    cap_next_out: Option<std::time::Instant>,
    /// When the counter was last restarted (its registers preset to 0). A range with no
    /// oscillation at all shows cta=0 ctb=0 from the very first read - after a short grace for
    /// the oscillator to start that is an overload, and saying it at once walks the autorange up
    /// in a few seconds instead of waiting out the no-periods timer on every dead range.
    cap_restart_at: Option<std::time::Instant>,
    /// Publishes in a row whose newest second disagrees with the published period: a swapped
    /// capacitor (220 µF <-> 500 µF on the bench) re-baselines the window instead of blending
    /// the old value in for seconds.
    cap_swap_streak: u32,
    /// The CTA of the previous CAP read: unchanged means the comparator gate is not ticking
    /// (no oscillation on this range) and the period would never accumulate.
    cap_last_cta: u32,
    /// When the CAP counter last advanced: the stall (and its restart) is judged by time, not by
    /// two reads — restarting on every read would stop the counter from ever ticking.
    cap_last_tick: Option<std::time::Instant>,
    /// FREQ/PERIOD gate state: the 53.3 ms gate window (preset 0xFC0000) is harvested after it
    /// has finished and several windows accumulate before a publication (one window at 1 kHz
    /// holds 53 periods, i.e. ±2% of one count of noise).
    freq_restart_at: Option<std::time::Instant>,
    sensor_seq: Option<SensorSeq>,
    /// The die-temperature probe running in place of the measurement, if one is, and the temperature the last one
    /// found until it is taken.
    probe: Option<DieProbe>,
    die: Option<f64>,
    settle_until: Option<std::time::Instant>,
    /// Lets each conversion through once (conversion.rs): the loop reads far faster than the chip converts.
    gate: super::conversion::ConversionGate,
    /// The start of the readings' timestamps.
    epoch: std::time::Instant,
    freq_sum_ctb: u64,
    freq_sum_n: u64,
    freq_sum_start: Option<std::time::Instant>,
    freq_sum_ctc: u64,
    /// The published frequency in Hz (PERIOD is its reciprocal), standing between publications.
    freq_hz: f64,
    /// The last published duty cycle (%).
    freq_duty: f64,
    /// Last compute/apply error message.
    pub last_error: Option<String>,
    /// Last decode debug string.
    pub last_debug: Option<String>,
}

impl StockFrontEnd<Noop595> {
    /// Open SPI device and create a front end with 595 actuation disabled (noop).
    pub fn open(spi_path: &str, policy: ActuationPolicy) -> Result<Self, FrontEndError> {
        let spi = spidev::SpiDev::open(spi_path)?;
        Ok(Self::with(spi, Noop595::default(), policy))
    }
}

impl StockFrontEnd<Box<dyn Shift595>> {
    /// Open SPI device with a boxed 595 driver.
    pub fn open_boxed(
        spi_path: &str,
        shift: Box<dyn Shift595>,
        policy: ActuationPolicy,
    ) -> Result<Self, FrontEndError> {
        let spi = spidev::SpiDev::open(spi_path)?;
        Ok(Self::with(spi, shift, policy))
    }
}

impl<R: Shift595> StockFrontEnd<R> {
    pub fn with(spi: spidev::SpiDev, shift: R, policy: ActuationPolicy) -> Self {
        Self {
            spi,
            shift,
            policy,
            config: Config {
                function: WireFunction::Dcv,
                range: 2,
                rate: super::frontend::WireRate::Medium,
                sensor: crate::dm858::sensor::SensorType::TcK,
                chop: true,
                dcv_input: Default::default(),
            },
            m595_mode: None,
            last_stock: None,
            patches: Vec::new(),
            patch_595: None,
            patched_from: Vec::new(),
            ad3_on: false,
            power_xy: true,
            power_fault: None,
            last_r22: None,
            last_r25: None,
            cmp_armed: None,
            last_r20: None,
            cap_period: 0.0,
            cap_win: std::collections::VecDeque::new(),
            cap_prev: None,
            cap_ctb_tick: None,
            cap_progress_at: None,
            cap_run_cta: 0,
            cap_run_ctb: 0,
            cap_run_start: None,
            cap_next_out: None,
            cap_restart_at: None,
            cap_swap_streak: 0,
            cap_last_cta: 0,
            cap_last_tick: None,
            freq_restart_at: None,
            sensor_seq: None,
            probe: None,
            die: None,
            settle_until: None,
            gate: Default::default(),
            epoch: std::time::Instant::now(),
            freq_sum_ctb: 0,
            freq_sum_n: 0,
            freq_sum_start: None,
            freq_sum_ctc: 0,
            freq_hz: 0.0,
            freq_duty: 0.0,
            last_error: None,
            last_debug: None,
        }
    }

    pub fn policy(&self) -> ActuationPolicy {
        self.policy
    }

    pub fn set_policy(&mut self, policy: ActuationPolicy) {
        self.policy = policy;
    }

    /// Compute stock config for a concrete range. Autorange (-1) is not resolvable here.
    pub fn compute_for(&self, cfg: Config) -> Result<StockConfig, stock_config::StockError> {
        stock_config::row_for(&cfg)
    }

    fn apply(&mut self, stock: &StockConfig) -> Result<(), FrontEndError> {
        if self.policy.hy3131 {
            // ADCInitial: 26 pairs [reg, val] -> write [reg<<1, val]
            let mut pairs: Vec<(u8, u8)> = (0..26)
                .map(|i| (stock.hy3131[2 * i], stock.hy3131[2 * i + 1]))
                .collect();
            if self.config.function == WireFunction::Acv {
                // Stock ACV captures show stable R10-R13,R15-R1D not present in T52A58.
                // Missing these can leave HY3131 RMS/control in wrong state.
                let defaults: &[(u8, u8)] = &[
                    (0x10, 0x03), (0x11, 0x00), (0x12, 0x00), (0x13, 0xfc),
                    (0x15, 0x00), (0x16, 0x00), (0x17, 0x00), (0x18, 0x00),
                    (0x19, 0x00), (0x1a, 0x00), (0x1b, 0x00), (0x1c, 0x00),
                    (0x1d, 0xc0),
                ];
                for &(r, v) in defaults {
                    if !pairs.iter().any(|(pr, _)| *pr == r) {
                        pairs.push((r, v));
                    }
                }
            }
            if self.ad3_on && !self.config.function.is_power() {
                // AD3 off again and its registers as the stock leaves them: with SDO23 on, the AC functions would read
                // AD3's side of the low-pass and RMS registers
                for r in [0x34, 0x35, 0x36] {
                    if !pairs.iter().any(|p| p.0 == r) {
                        pairs.push((r, 0x00));
                    }
                }
                self.ad3_on = false;
            }
            overlay(&mut pairs, &self.patches);
            let r26 = pairs.iter().find(|(r, _)| *r == 0x26).map(|(_, v)| *v);
            let r34 = pairs.iter().find(|(r, _)| *r == 0x34).map(|(_, v)| *v);
            // A row at the R22 the chip already runs does not restart AD1, and its
            // decimation filter keeps samples of the old divider tap (observed case: two quick
            // autorange steps at one OSR read 0.77 V for 1 V). Such a row enables AD1 last: it goes
            // out with ENAD1 (R23 bit 7) clear, and R23 is written after the row.
            let r22 = pairs.iter().find(|(r, _)| *r == 0x22).map(|(_, v)| *v);
            let r23 = pairs.iter().find(|(r, _)| *r == 0x23).map(|(_, v)| *v);
            let r20 = pairs.iter().find(|(r, _)| *r == 0x20).map(|(_, v)| *v);
            let r25 = pairs.iter().find(|(r, _)| *r == 0x25).map(|(_, v)| *v);
            let restart = matches!((r22, r23), (Some(a), Some(b)) if Some(a) == self.last_r22 && b & 0x80 != 0);
            if restart {
                for p in &mut pairs {
                    if p.0 == 0x23 {
                        p.1 &= !0x80;
                    }
                }
            }
            let enad2 = 0x80u8;
            let enad3 = 0x80u8;
            if matches!((r26, r34), (Some(a2), Some(a3)) if a2 & enad2 != 0 && a3 & enad3 != 0) {
                // Enable AD3 before AD2 to avoid RMS beat/bad phase.
                for p in &mut pairs {
                    if p.0 == 0x26 { p.1 &= !enad2; }
                    if p.0 == 0x34 { p.1 &= !enad3; }
                }
                self.spi.adc_initial(&pairs)?;
                self.spi.write(&[0x34 << 1, r34.unwrap()])?;
                self.spi.write(&[0x26 << 1, r26.unwrap()])?;
            } else {
                self.spi.adc_initial(&pairs)?;
            }
            if restart {
                // ENAD1 0 -> 1 restarts AD1 with the row's own timing.
                self.spi.write(&[0x23 << 1, r23.unwrap()])?;
            }
            self.last_r22 = r22;
            self.last_r25 = r25;
            self.last_r20 = r20;
        }
        let m595 = self.patch_595.unwrap_or(stock.m595);
        let need_595 = self.m595_mode != Some(m595);
        if need_595 {
            if self.policy.shift595 {
                self.shift.write_byte(m595)?;
            }
            // Track stock m_595Mode cache semantics when the write would occur (or logically occurs).
            // Even if 595 actuation is disabled, we still track the intended mode so we don't
            // spuriously "intend" to rewrite; callers can inspect last_stock.
            self.m595_mode = Some(m595);
        }
        // No sleep here for the relays and the converter to settle: the core waits the timing table's settle after a
        // configure and discards the conversions before it (`timing::settle`); a sleep would only stall its thread at
        // every range and function change, autorange's steps among them.
        Ok(())
    }
}

/// One HY3131 counter window -> kHz and duty %. The counter is preset to 0 and counts SYSCLK
/// ticks in CTA and the input's completed periods in CTB, so f = CTB / CTA * SYSCLK - the crystal
/// as the meter timed it, or as the factory calibrated it (`timing::counter_clock_hz`). (The datasheet's
/// `CTA + 262144` is the same tick count taken from the alternative 0xFC0000 gate preset - that
/// preset leaves the counter stuck at the preset value on this hardware.)
fn counter_vals(ctc: u32, ctb: u32, cta: u32) -> (f64, f64) {
    let n = (cta & 0xff_ffff) as f64;
    let n = if n <= 0.0 { 1.0 } else { n };
    (ctb as f64 / n * timing::counter_clock_hz() / 1000.0, ctc as f64 / n * 100.0)
}

impl<R: Shift595> StockFrontEnd<R> {
    /// The CAP counter preset is 0 (not the freq gate's 0xfc0000) and
    /// the window runs until CTA passes 8e6 (~1.6 s), accumulating period/tick sums.
    fn cap_ctr_restart(&mut self) {
        self.cap_restart_at = Some(std::time::Instant::now());
        let Some(r20) = self.last_r20 else { return };
        let _ = self.spi.write(&[0x20 << 1, r20 & !0x02]);
        let _ = self.spi.write(&[0x1b << 1, 0x00]);
        let _ = self.spi.write(&[0x1c << 1, 0x00]);
        let _ = self.spi.write(&[0x1d << 1, 0x00]);
        if let Some(r25) = self.last_r25 {
            let _ = self.spi.write(&[0x25 << 1, r25]);
        }
        let _ = self.spi.write(&[0x20 << 1, r20 | 0x02]);
    }

    /// After power's switch to the inputs: each register of its path read back against the value last written to it,
    /// and one that reads otherwise written again (docs/components/DCPower.md, A start that reads wrong) - the SPI
    /// device already writes again a register whose last bit the chip lost; this is for anything else. The log says
    /// which, and whether any still reads wrong after; the check of the first conversion catches what this cannot.
    fn check_power_path(&mut self) -> Result<(), FrontEndError> {
        let wrong = self.power_path_wrong()?;
        if wrong.is_empty() {
            return Ok(());
        }
        for &(r, written, _) in &wrong {
            self.spi.write(&[r << 1, written])?;
        }
        let still = self.power_path_wrong()?;
        let list = |w: &[(u8, u8, u8)]| {
            w.iter()
                .map(|(r, written, read)| format!("R{r:02X} {read:02x} for {written:02x}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        eprintln!(
            "opendm858: power: the switch to the inputs read {}: written again{}",
            list(&wrong),
            if still.is_empty() { String::new() } else { format!(", and read {} after", list(&still)) }
        );
        Ok(())
    }

    /// The registers of power's path whose named bits read otherwise than last written: (register, written, read).
    fn power_path_wrong(&mut self) -> Result<Vec<(u8, u8, u8)>, FrontEndError> {
        let mut wrong = Vec::new();
        for (r, named) in POWER_PATH {
            let Some(written) = self.spi.written(r) else { continue };
            let mut read = [0u8; 1];
            self.spi.read_data(r, &mut read)?;
            if (read[0] ^ written) & named != 0 {
                wrong.push((r, written, read[0]));
            }
        }
        Ok(wrong)
    }

    /// Frequency/period from the HY3131 counter: R15..R1D hold CTC, CTB
    /// and CTA (a u24 each). The counter is preset to 0 (like the CAP window - the datasheet's
    /// 0xFC0000 gate preset leaves the counter stuck at the preset on this hardware, CTA frozen
    /// at 0xFC0000) and restarted after each harvest, so a window covers the time since the
    /// previous one; several windows accumulate before a publication (one window at 1 kHz counts
    /// 53 periods - ±2% of one count of noise) and the published value stands in between,
    /// DM40-style.
    fn read_counter(&mut self, period: bool) -> Result<RawReading, FrontEndError> {
        let now = std::time::Instant::now();
        let mut dbg = String::from("freq ");
        // Harvest only a window that has finished - reading mid-window and restarting would make
        // every window as short as the read cadence and the readings as noisy as one count.
        if self.freq_restart_at.is_none_or(|t| now.duration_since(t) >= std::time::Duration::from_millis(55)) {
            let mut b = [0u8; 9];
            self.spi.read_data(0x15, &mut b)?;
            let u24 = |i: usize| (b[i] as u32) | ((b[i + 1] as u32) << 8) | ((b[i + 2] as u32) << 16);
            let (ctc, ctb, cta) = (u24(0), u24(3), u24(6));
            let (_khz, duty) = counter_vals(ctc, ctb, cta);
            let n = cta as u64;
            println!("opendm858: freq harvest cta={cta} ctb={ctb} ctc={ctc}");
            self.freq_sum_ctb += ctb as u64;
            self.freq_sum_n += n;
            self.freq_sum_ctc += ctc as u64;
            self.freq_sum_start.get_or_insert(now);
            dbg.push_str(&format!("w {ctb}/{n} raw={cta} duty={duty:.0} "));
            self.cap_ctr_restart();
            self.freq_restart_at = Some(now);
            // 200 banked periods = half a count of quantization noise; the span caps keep slow
            // signals publishing too (2 s of a 50 Hz input is still only 100 periods).
            let span = self.freq_sum_start.map_or(std::time::Duration::ZERO, |t| t.elapsed());
            if (self.freq_sum_ctb >= 200 && span >= std::time::Duration::from_millis(300))
                || (self.freq_sum_ctb >= 20 && span >= std::time::Duration::from_millis(600))
                || span >= std::time::Duration::from_secs(2)
            {
                self.freq_hz = if self.freq_sum_n > 0 {
                    self.freq_sum_ctb as f64 / self.freq_sum_n as f64 * timing::counter_clock_hz()
                } else {
                    0.0
                };
                self.freq_duty = if self.freq_sum_n > 0 {
                    (self.freq_sum_ctc as f64 / self.freq_sum_n as f64 * 100.0).clamp(0.0, 100.0)
                } else {
                    0.0
                };
                dbg.push_str(&format!("pub {}p {:.1}s f={:.4} duty={:.1}% ", self.freq_sum_ctb, span.as_secs_f64(), self.freq_hz, self.freq_duty));
                self.freq_sum_ctb = 0;
                self.freq_sum_n = 0;
                self.freq_sum_ctc = 0;
                self.freq_sum_start = None;
            }
        } else {
            dbg.push_str("hold ");
        }
        let value = if self.freq_hz <= 0.0 {
            0.0
        } else if period {
            1.0 / self.freq_hz
        } else {
            self.freq_hz
        };
        self.last_error = None;
        self.last_debug = Some(format!("{dbg}v={value:.6} duty={:.1}%", self.freq_duty));
        Ok(RawReading {
            function: self.config.function,
            range: self.config.range,
            value,
            overload: false,
            timestamp_ns: 0,
            duty_pct: if self.freq_hz > 0.0 { Some(self.freq_duty) } else { None },
            internal_temp_c: None,
            peaks_over: false,
            extrapolated: false,
        })
    }

    /// Capacitance from the comparator period of the cap rows (the rows run an
    /// RC oscillator on the comparator; CTB counts its periods against CTA's 4.9 MHz gate ticks).
    /// The window runs from the preset 0 until CTA passes 8e6 (~1.6 s) and is then restarted
    /// (the freq gate's 0xfc0000 preset does not belong here).
    /// Provisional: the period ratio is taken as the stock's count — the debug line shows cta, ctb,
    /// the live CTA probe and the ratio to settle the scale on the unit.
    fn read_cap(&mut self) -> Result<RawReading, FrontEndError> {
        let mut b = [0u8; 9];
        self.spi.read_data(0x15, &mut b)?;
        let u24 = |i: usize| (b[i] as u32) | ((b[i + 1] as u32) << 8) | ((b[i + 2] as u32) << 16);
        let (ctb, cta) = (u24(3), u24(6));
        let ctc = u24(0);
        let mut dbg = format!("cap cta={cta} ctb={ctb} ctc={ctc} ");
        // DM40-style: one accumulation window per reading. The counter free-runs and every whole
        // period counted between two samples adds to the window sums; the reading is the window's
        // average, published a few times a second, and stands until the next one. A per-sample
        // ratio swings by one whole period over a handful of counted ones - that was the display
        // crawling 80-85-88-90 on a beat with the read cadence, and the autorange chasing it.
        let now = std::time::Instant::now();
        if let Some((p_cta, p_ctb, p_ctc, p_at)) = self.cap_prev {
            if p_at.elapsed() < std::time::Duration::from_secs(2) {
                let d_cta = cta.wrapping_sub(p_cta) & 0xff_ffff;
                let d_ctb = ctb.wrapping_sub(p_ctb) & 0xff_ffff;
                let d_ctc = ctc.wrapping_sub(p_ctc) & 0xff_ffff;
                // d_ctb absurdly large = the counter window restarted between the samples (the
                // registers jumped) - such a delta is garbage and would spike the reading.
                if d_ctb < 0x80_0000 {
                    // The two tick counters run off the same chip clock in a fixed proportion
                    // (CTA ~ 2x CTC on the ramp rows, ~ 1.2x on the oscillator rows), so every
                    // honest delta's ticks are backed by the gate counter. The one that is not
                    // spans the chip's CTA preset at the counter-window end - CTA wraps to 0
                    // while CTC/CTB stay, so it has no periods - and poisons the window: a young
                    // one read 3 mF from it and walked the autorange 6->7->6 for ever. Deltas
                    // with a completed period go in unconditionally (a freezing window's gate
                    // counter lags and would false-trigger here); zero-period deltas go in too
                    // (their ticks are the tail of the period still in flight) unless unbacked -
                    // dropping them all broke the window's telescoping sum and the first
                    // publication after a reconfigure came out at half the true period, which
                    // kept the autorange bouncing between 1 mF and 10 mF on slow capacitors.
                    let backed = d_cta as u64 <= d_ctc as u64 * 5 / 2 + 2000;
                    if d_ctb == 0 && !backed {
                        // The register wrap loses the gap's real ticks, but the CTA clock is
                        // fixed (~4.93 MHz on this chip), so elapsed time restores them: without
                        // this the window sum came out ~3% short of the register reality and the
                        // same capacitor read 334k ticks where the raw counters said 345k.
                        let ticks = (p_at.elapsed().as_secs_f64() * 4_930_000.0).clamp(0.0, 4_000_000.0) as u32;
                        self.cap_win.push_back((now, ticks, 0));
                        self.cap_run_cta += ticks as u64;
                        dbg.push_str(&format!("wrap->{ticks} "));
                    } else {
                        if d_ctb > 0 {
                            self.cap_ctb_tick = Some(now);
                        }
                        self.cap_win.push_back((now, d_cta, d_ctb));
                        self.cap_run_cta += d_cta as u64;
                        self.cap_run_ctb += d_ctb as u64;
                        dbg.push_str(&format!("d {d_cta}/{d_ctb} "));
                    }
                }
            }
        }
        // The HY3131 counter window on the big (ramp) rows ends when CTC passes ~8e6 ticks
        // (~1.7 s) and the chip then stops the whole counter until ENCTR is toggled - observed as
        // cta/ctb/ctc all freezing (46979/199/8305318) with cta already restarted from its
        // preset. The stock restarts its window there ("the window runs ... and is then
        // restarted"); we do the same, dropping the one sample around the restart because a
        // delta across the reset is garbage - it spiked the reading once (the 1.19 mF walk-away).
        // Without the restart the frozen counter read as "no periods" three seconds later, i.e.
        // an overload, and the autorange bounced 6->7->6 for ever.
        // the counters stopped moving for half a second: the chip's window ended and the
        // counter needs its ENCTR toggle. Judged on the last time anything advanced, not on
        // cap_prev (which is refreshed every call and would never look stale).
        let moved = self.cap_prev.is_none_or(|(pa, pb, pc, _)| cta != pa || ctb != pb || ctc != pc);
        if moved {
            self.cap_progress_at = Some(now);
        }
        let frozen = self.cap_progress_at.is_some_and(|t| t.elapsed() > std::time::Duration::from_millis(500));
        let win_end = self.config.range >= 6 && ctc >= 8_000_000;
        if win_end || frozen {
            self.cap_ctr_restart();
            self.cap_prev = None;
            dbg.push_str("window restart ");
        } else {
            self.cap_prev = Some((cta, ctb, ctc, now));
        }
        // The window is the last ~5 s of deltas: their ratio is the ticks/periods average over
        // everything inside (the interior phase terms cancel), so only the two window edges
        // contribute error - one period out of the counted ones. 5 s at the ramp rows' ~65 Hz is
        // ~300 periods (±0.3 %); old samples retire so a slow drift still shows. A slow
        // oscillation keeps its deltas until 24 periods remain - time-based retirement alone left
        // a 1 Hz range with too few periods and the window never matured.
        // The window length is per range: the oscillator rows (nF..100 uF) tick fast and
        // settle in ~1.5 s, the ramp rows are slow - 2.5 s at 1 mF, ~4 s at 10 mF - so the big
        // values keep the long average while the small ones answer in a couple of seconds.
        // The capacitor needs time to charge through the measurement resistor before the
        // period is honest - a short window read the uncharged transient and the value came
        // out low. Three seconds on the small and mid ranges, four at 10 mF.
        // The averaging window must outlive the publish threshold, or the oldest sample is
        // retired before the span reaches it and the value never leaves "window starting".
        let win_age = if self.config.range <= 6 {
            std::time::Duration::from_secs(5)
        } else {
            std::time::Duration::from_secs(6)
        };
        let mut win_ctb_total: u64 = self.cap_win.iter().map(|(_, _, db)| *db as u64).sum();
        while let Some(&(t, _, db)) = self.cap_win.front() {
            let old = t.elapsed() > win_age;
            if old && win_ctb_total - db as u64 >= 24 {
                win_ctb_total -= db as u64;
                self.cap_win.pop_front();
            } else {
                break;
            }
        }
        self.cap_ctb_tick.get_or_insert(now);
        // Nothing has ticked at all since the counter restart: no oscillation on this range - say
        // so at once. Waiting out the no-periods timer on every dead range made walking a big
        // capacitor up through the small ones crawl (500 µF reads nothing but zeros on the 1 nF
        // to 10 µF ranges); the grace lets a live oscillator start ticking first. The no-periods
        // timer stays as the fallback for a counter that ticks without completing a period.
        let dead = cta == 0
            && ctb == 0
            && self
                .cap_restart_at
                .is_some_and(|t| t.elapsed() > std::time::Duration::from_millis(300));
        let no_periods = self.cap_ctb_tick.is_some_and(|t| t.elapsed() > std::time::Duration::from_secs(3));
        if dead || no_periods {
            dbg.push_str("no periods: overload");
            println!("opendm858: cap OL (cta={cta} ctb={ctb} since_period={:?})", self.cap_ctb_tick.map(|t| t.elapsed()));
            self.cap_ctr_restart();
            self.cap_prev = None;
            self.cap_win.clear();
            // open circuit / no signal: drop the accumulated sum so a stale capacitance
            // does not leak back after the OL (the next real measurement starts fresh)
            self.cap_run_cta = 0;
            self.cap_run_ctb = 0;
            self.cap_run_start = None;
            self.cap_period = 0.0;
            self.cap_next_out = None;
            self.cap_ctb_tick = Some(now);
            self.cap_last_tick = Some(now);
            self.cap_progress_at = Some(now);
            self.last_debug = Some(dbg);
            self.last_error = None;
            return Ok(RawReading {
                function: self.config.function,
                range: self.config.range,
                value: f64::INFINITY,
                overload: true,
                timestamp_ns: 0,
            duty_pct: None,
            internal_temp_c: None,
            peaks_over: false,
            extrapolated: false,
            });
        }
        // DM40 rhythm: the reading is the whole periods of the window, published a few times a
        // second and held in between. The first publication waits for eight whole periods (phase
        // noise averages out there) or three periods on the slow RC ranges.
        // Young window noise was the OL/553/490 cycle: the spike read as overload, the autorange
        // walked 6->7->6, each walk restarted the window, and the next young window spiked again.
        // A swapped capacitor (220 µF <-> 500 µF on the bench) steps the period at once: the
        // newest second of deltas disagrees with the published period while the 5 s window would
        // blend old and new for seconds. Three disagreeing publishes in a row (a second of data)
        // re-baselines instead. Judged at publish granularity: a per-delta test never fires on the
        // big ranges (a delta holds 2-3 periods there) and misfires on young windows.
        if self.cap_period > 0.0 {
            let (sec_cta, sec_ctb) = self
                .cap_win
                .iter()
                .filter(|(t, _, _)| t.elapsed() < std::time::Duration::from_secs(1))
                .fold((0.0f64, 0u64), |(a, b), (_, da, db)| (a + *da as f64, b + *db as u64));
            if sec_ctb >= 2 {
                let sec_est = sec_cta / sec_ctb as f64;
                if sec_est > 1.25 * self.cap_period || sec_est < 0.8 * self.cap_period {
                    self.cap_swap_streak += 1;
                    if self.cap_swap_streak >= 3 {
                        self.cap_win.clear();
                        self.cap_period = 0.0;
                        self.cap_run_cta = 0;
                        self.cap_run_ctb = 0;
                        self.cap_run_start = Some(now);
                        dbg.push_str("swapped: re-baselined ");
                    }
                } else {
                    self.cap_swap_streak = 0;
                }
            }
        }
        let win_span = self
            .cap_win
            .front()
            .map_or(std::time::Duration::ZERO, |(t, _, _)| t.elapsed());
        // Eight periods is where the phase-noise average settles (each whole period absorbs its
        // ends' jitter); anything longer only delays the first number after a range change. The
        // small ranges tick fast and settle sooner - the span gates follow the window length.
        // The reading is the running ratio of the continuous sum - it survives the counter
        // restarts, so a fixed capacitor reads one steady number instead of a new one every
        // window. Start the warm-up clock on the first counted period; publish once we have a
        // few periods and the cap has had a moment to charge (the sum keeps averaging after).
        if self.cap_run_start.is_none() && self.cap_run_ctb > 0 {
            self.cap_run_start = Some(now);
        }
        let warm = if self.config.range <= 6 {
            std::time::Duration::from_millis(1500)
        } else {
            std::time::Duration::from_secs(3)
        };
        let warm_ok = self.cap_run_start.is_some_and(|t| now.duration_since(t) >= warm);
        let mature = self.cap_run_ctb >= 4 && warm_ok;
        let due = self.cap_next_out.is_none_or(|t| now >= t);
        if mature && due {
            self.cap_period = self.cap_run_cta as f64 / self.cap_run_ctb as f64;
            self.cap_next_out = Some(now + std::time::Duration::from_millis(300));
            dbg.push_str(&format!("run {}p -> period={:.0} ", self.cap_run_ctb, self.cap_period));
        } else {
            dbg.push_str(&format!("measuring {}p {:.1}s ", self.cap_run_ctb, win_span.as_secs_f64()));
        }
        if self.cap_period <= 0.0 {
            dbg.push_str("window starting");
            self.last_debug = Some(dbg);
            self.last_error = None;
            return Err(FrontEndError::NotImplemented);
        }
        // Count scale: the cali_6_* curves live in the stock's count space and the measured
        // oscillator period has to be mapped into it per range. Rows 0..5 (the T52744 block)
        // share one factor: 512 was fitted on the unit and ×1.025 puts the 100 µF range on the
        // Fluke (92.5 µF vs 90.3 read, 2026-11-26). The ramp rows (6/7, the T52710 base) run one
        // shared oscillator but their two curves sit 14.7x apart in count space (cali_6_6:
        // 206205 counts per mF, cali_6_7: 14001), so each needs its own factor - without it the
        // 10 mF range read the same period as 1 mF and showed the 500 µF capacitor as 5 mF.
        // The ramp rows' period is proportional to the capacitance - three Fluke points (214 µF,
        // 500 µF, 2078 µF, 2026-11-26) sit on one line C = 6.024e-3 x period within the ±1% RC
        // wander (an earlier two-point fit invented a 1029-tick dead time that was just that
        // wander between measurement moments - it read the 2078 µF capacitor 2% low). The
        // scales carry the line into the stock count space: 206.2 stock counts per µF over
        // 166.1 period ticks per µF = 1.2422, and 0.08435 is it in row 7's 14.73x finer space.
        // The oscillator rows (0..5) are a different converter.
        const CAP_SCALE: [f64; 8] = [
            524.6, 524.6, 524.6, 524.6, 524.6, 524.6, // 0..5 oscillator rows (512 × 1.025)
            1.2422,  // 6: 1 mF ramp row
            0.08435, // 7: 10 mF ramp row (14.73x finer count space)
        ];
        let scale = CAP_SCALE
            .get(self.config.range.max(0) as usize)
            .copied()
            .unwrap_or(524.6);
        let count = self.cap_period * scale;
        dbg.push_str(&format!("count={count:.1} period={:.0} ", self.cap_period));
        let out = decode_cal(self.config, count, &mut dbg);
        self.last_debug = Some(dbg);
        match out {
            Some((value, overload)) => {
                self.last_error = None;
                Ok(RawReading {
                    function: self.config.function,
                    range: self.config.range,
                    value,
                    overload,
                    timestamp_ns: 0,
            duty_pct: None,
            internal_temp_c: None,
            peaks_over: false,
            extrapolated: false,
                })
            }
            None => {
                self.last_error = Some("cap decode needs its cali_6_* curve".into());
                Err(FrontEndError::NotImplemented)
            }
        }
    }

    fn ad1_count(&mut self) -> Result<i32, FrontEndError> {
        let mut bytes = [0u8; 16];
        self.spi.acq_data(&mut bytes)?;
        Ok(decode_ad1_count_raw(&super::frontend::AdRaw { bytes, len: 16 }).unwrap_or(0))
    }

    /// The die probe's next step: a code each conversion, the second output after the first's, then the row back and
    /// the temperature kept. A bus error puts the row back whole.
    fn die_probe_step(&mut self) -> Result<(), FrontEndError> {
        let Some(mut p) = self.probe.take() else { return Ok(()) };
        let now = std::time::Instant::now();
        if now < p.next {
            self.probe = Some(p);
            return Ok(());
        }
        let code = match self.ad1_count() {
            Ok(c) => c,
            Err(e) => {
                self.end_die_probe(&p.row);
                return Err(e);
            }
        };
        p.codes.push(code);
        // one code a conversion: never two reads within one
        p.next = now + std::time::Duration::from_nanos(super::conversion::conversion_period_ns(PROBE_R22));
        if p.codes.len() < PROBE_DROP + PROBE_TAKE {
            self.probe = Some(p);
            return Ok(());
        }
        let mean = p.codes[PROBE_DROP..].iter().map(|&c| f64::from(c)).sum::<f64>() / PROBE_TAKE as f64;
        if p.phase == 0 {
            // the second output, AD1 restarted on it
            let switch = [(0x23, PROBE_R23 & !0x80), (0x33, (p.row[4] & !0x03) | 0x03), (0x23, PROBE_R23)];
            if let Err(e) = switch.iter().try_for_each(|&(r, v)| self.spi.write(&[r << 1, v])) {
                self.end_die_probe(&p.row);
                return Err(e);
            }
            p.lo = mean;
            p.lo_codes = std::mem::take(&mut p.codes);
            p.phase = 1;
            self.probe = Some(p);
            return Ok(());
        }
        self.end_die_probe(&p.row);
        let die = die_celsius(p.lo, mean);
        self.die = Some(die);
        eprintln!("opendm858: die {die:.3} C, {} ms (lo {:?} hi {:?})", p.started.elapsed().as_millis(), p.lo_codes, p.codes);
        Ok(())
    }

    /// The row's own AD1 back after a probe - a restart, its filter empty - and the reads wait while it fills. A row
    /// that runs AD1 off goes back whole, as at a configure of the same configuration (AD3 before AD2, the counters'
    /// windows anew, the configure's wait; no relay moves), and so does any row should the bus fail.
    fn end_die_probe(&mut self, row: &[u8; 5]) {
        let [r22, r23, r25, r28, r33] = *row;
        if r23 & 0x80 == 0 {
            let config = self.config;
            self.last_r22 = Some(PROBE_R22);
            let _ = FrontEnd::configure(self, config);
            return;
        }
        // ENAD1 0 -> 1 restarts AD1 with the row's own timing
        let back = [(0x23, r23 & !0x80), (0x22, r22), (0x25, r25), (0x28, r28), (0x33, r33), (0x23, r23)];
        if back.iter().try_for_each(|&(r, v)| self.spi.write(&[r << 1, v])).is_err() {
            let config = self.config;
            self.last_r22 = Some(PROBE_R22);
            let _ = FrontEnd::configure(self, config);
            return;
        }
        self.gate.reset();
        // AD1's first conversions on the row mix the sensor in, and its input settles again (on DC volts the first
        // reading after a probe read 20 uV high on 0.5 V without this wait): three of the row's conversions, 100 ms
        // at least
        let period = self.last_stock.as_ref().and_then(|s| super::conversion::row_period_ns(&s.hy3131)).unwrap_or(0);
        let wait = (3 * period).clamp(100_000_000, 200_000_000);
        self.settle_until = Some(std::time::Instant::now() + std::time::Duration::from_nanos(wait));
    }

    /// Sensor input, the K thermocouple sequenced on the HY3131 (the
    /// sensor mux in R33: 0xAE / 0xAC / 0xAF over 700/800 ms phases): one code of the internal
    /// cold-junction sensor, its second (the CJ from their difference), then the thermocouple EMF.
    /// The circuit constants (the CJ transfer, the mV scale, the -26 offset) are the DM40's and
    /// stand provisionally until the DM858's own are measured (docs/dm858-hy3131.md, the queue).
    fn read_sensor(&mut self) -> Result<Option<RawReading>, FrontEndError> {
        let now = std::time::Instant::now();
        let seq = match self.sensor_seq {
            None => {
                // phase 0: mux to the first cold-junction sensor and let it settle - reading
                // its code straight after the switch (as the first version did) returns a stale
                // code and the cold junction computes to -123 C
                self.spi.write(&[0x33 << 1, 0xaf])?;
                self.sensor_seq = Some(SensorSeq {
                    phase: 0,
                    deadline: now + Duration::from_millis(700),
                    a: 0,
                    b: 0,
                    b1: 0,
                    cj: 0.0,
                });
                return Ok(None);
            }
            Some(seq) => seq,
        };
        if now < seq.deadline {
            return Ok(None); // the mux is still settling; the UI keeps the last reading
        }
        if seq.phase == 0 {
            // phase 1: the first CJ code, then mux 0xAE for its second
            let a = self.ad1_count()?;
            self.spi.write(&[0x33 << 1, 0xae])?;
            self.sensor_seq = Some(SensorSeq {
                phase: 1,
                deadline: now + Duration::from_millis(700),
                a,
                b: 0,
                b1: 0,
                cj: 0.0,
            });
            return Ok(None);
        }
        if seq.phase == 1 {
            // phase 2: second CJ code (their difference is the cold junction), mux 0xAC.
            // The first acq after the settle is read twice for the trace: if the first code
            // is stale the second one shows it.
            let b1 = self.ad1_count()?;
            let b = self.ad1_count()?;
            let cj = die_celsius(b as f64, seq.a as f64) as f32;
            // the cold junction is the die's temperature: a probe in this function takes it
            self.die = Some(cj as f64);
            self.spi.write(&[0x33 << 1, 0xac])?;
            self.sensor_seq = Some(SensorSeq { phase: 2, deadline: now + Duration::from_millis(800), a: seq.a, b, b1, cj });
            return Ok(None);
        }
        // phase 3: the thermocouple EMF, mux 0xAF back to the TC input
        let c = self.ad1_count()?;
        self.spi.write(&[0x33 << 1, 0xaf])?;
        self.sensor_seq = None;
        let vtc_mv = c as f64 * 1.25 / 0.9 * 100.0 / 8_388_606.0;
        let ty = self.config.sensor;
        // Raw and uncalibrated on purpose: the CJ transfer is still the DM40's provisional
        // one, and the per-unit offset/scale belongs to the calibration function (to come),
        // not to a constant baked in here. Until then the temperature reads with the CJ
        // transfer's own error (about +24 C at room against a Fluke).
        let t = match super::sensor::tc_temp(ty, vtc_mv) {
            Some(t) => seq.cj as f64 + t,
            None => f64::NAN,
        };
        let ol = !t.is_finite() || !(-40.0..=1000.0).contains(&t);
        self.last_error = None;
        self.last_debug = Some(format!(
            "sensor {ty:?} a={} b1={} b={} c={} cj={:.2} vtc={:.4}mV t={:.2} ol={ol}",
            seq.a, seq.b1, seq.b, c, seq.cj, vtc_mv, t
        ));
        Ok(Some(RawReading {
            function: self.config.function,
            range: self.config.range,
            value: t,
            overload: ol,
            timestamp_ns: 0,
            duty_pct: None,
            // the cold junction is this reading's own internal temperature - what the two CJ codes above measured
            internal_temp_c: Some(seq.cj as f64),
            peaks_over: false,
            extrapolated: false,
        }))
    }

    /// ACV/ACI over the HY3131 hardware RMS: R09-R0D (bytes 9-13 in acq_data R00..R0F), 37-bit unsigned.
    /// sqrt(RMS) full scale is 262144 (2^18); scaled to the cali ADC space of the
    /// function (cali_1_* / cali_3_*). The scales are verified on the unit for ACV; ACI assumes the
    /// same (its cali points sit in the same count space).
    /// The acquisition bytes and their time (ns since `epoch`) when they hold a conversion not read before; `None`
    /// while the chip has not finished the next one.
    fn new_conversion(&mut self) -> Result<Option<([u8; 16], u64)>, FrontEndError> {
        let mut bytes = [0u8; 16];
        self.spi.acq_data(&mut bytes)?;
        let now = self.epoch.elapsed().as_nanos() as u64;
        let period = self
            .last_stock
            .as_ref()
            .and_then(|s| super::conversion::row_period_ns(&s.hy3131))
            .unwrap_or(100_000_000);
        Ok(self.gate.admit(&bytes, now, period).then_some((bytes, now)))
    }

    /// A DC, ohm, continuity or diode reading from an acquisition block: AD1's count through the calibration.
    fn decode_dc(&mut self, bytes: [u8; 16], at: u64) -> Result<RawReading, FrontEndError> {
        let ad = super::frontend::AdRaw { bytes, len: 16 };
        let mut dbg = format!("ad={:02x?} ", ad.as_slice());
        match decode_reading(self.config, &ad, &mut dbg) {
            Some((value, overload)) => {
                self.last_error = None;
                self.last_debug = Some(dbg);
                let peaks_over = if self.watches_peaks() { self.peaks_seen(value >= 0.0)? } else { false };
                let extrapolated = matches!(self.config.function, WireFunction::Dcv | WireFunction::Dci)
                    && decode_ad1_count_raw(&ad).is_some_and(|c| past_the_points(&self.config, f64::from(c)));
                Ok(RawReading {
                    function: self.config.function,
                    range: self.config.range,
                    value,
                    overload,
                    timestamp_ns: at,
                    duty_pct: None,
                    internal_temp_c: None,
                    peaks_over,
                    extrapolated,
                })
            }
            None => {
                self.last_error = Some(format!("HY3131 decode not implemented: {dbg}"));
                self.last_debug = Some(dbg);
                Err(FrontEndError::NotImplemented)
            }
        }
    }

    /// DC volts on 100 mV: the comparator watches OP1's output there (stock_config::row_for).
    fn watches_peaks(&self) -> bool {
        self.config.function == WireFunction::Dcv && self.config.range == 0
    }

    /// Whether the input's peaks reached where the 100 mV range's x10 amplifier clips since the last look: the
    /// comparator on OP1's output, with both thresholds at their ends (+-162 mV at the input, measured; the amplifier
    /// clips from about 185 mV), sets its latch (CTSTA's ACPO) over the high one and clears it under the low one. One
    /// latch, one side at a time: armed for the side of the conversion's sign - for a positive input its positive
    /// peaks get there first - and again after a peak it saw, or when the sign changes.
    fn peaks_seen(&mut self, positive: bool) -> Result<bool, FrontEndError> {
        let mut ctsta = [0u8; 1];
        self.spi.read_data(CTSTA, &mut ctsta)?;
        let set = ctsta[0] & ACPO != 0;
        let seen = match self.cmp_armed {
            Some(true) => set,
            Some(false) => !set,
            None => false,
        };
        if seen || self.cmp_armed != Some(positive) {
            self.cmp_arm(positive)?;
        }
        Ok(seen)
    }

    /// Arms the comparator's latch for `positive` peaks: its input on PB3 (on COM, 0 V) with the low threshold over
    /// 0 V clears it, the high one under 0 V sets it - whatever the input - then back on OP1's output with both
    /// thresholds at their ends. (The thresholds alone cannot do it over +120 or under -90 mV at the input.)
    fn cmp_arm(&mut self, positive: bool) -> Result<(), FrontEndError> {
        let edge = if positive { CMP_CLEAR } else { CMP_SET };
        for (reg, val) in [(0x20, CMP_ON_PB3), (0x21, edge), (0x20, stock_config::CMP_ON_OP1O), (0x21, CMP_ENDS)] {
            self.spi.write(&[reg << 1, val])?;
        }
        self.cmp_armed = Some(positive);
        Ok(())
    }

    fn read_acv_rms(&mut self, bytes: [u8; 16], at: u64) -> Result<RawReading, FrontEndError> {
        let ad = super::frontend::AdRaw { bytes, len: 16 };
        let s = ad.as_slice();
        let rms_raw = (s[9] as u64)
            | ((s[10] as u64) << 8)
            | ((s[11] as u64) << 16)
            | ((s[12] as u64) << 24)
            | (((s[13] & 0x1F) as u64) << 32);
        let sq = (rms_raw as f64).sqrt();
        let ad2 = decode_ad2_count_raw(&ad).unwrap_or(0);
        let ad1 = decode_ad1_count_raw(&ad).unwrap_or(0);
        let fs = range::full_scale(self.config.function, self.config.range);
        let m595 = self.m595_mode.map(|v| format!("{v:02x}")).unwrap_or_else(|| "none".into());
        let s595 = self.last_stock.as_ref().map(|s| format!("{:02x}", s.m595)).unwrap_or_else(|| "none".into());
        let mut dbg = format!(
            "ad={:02x?} ad1={ad1} ad2={ad2} rms_raw={rms_raw} sq={sq:.1} m595={m595} s595={s595} ",
            ad.as_slice()
        );

        // AC volts: the peak hold of AD2's samples since the last result - at the rail, the input clipped - then
        // cleared for the next (ENPKH off clears it, on again it holds)
        let peaks_over = if self.config.function == WireFunction::Acv {
            let mut pk = [0u8; 6];
            self.spi.read_data(PKHMIN, &mut pk)?;
            let r29 = self.last_stock.as_ref().and_then(|s| (0..26).find(|&i| s.hy3131[2 * i] == 0x29).map(|i| s.hy3131[2 * i + 1]));
            if let Some(r29) = r29 {
                self.spi.write(&[0x29 << 1, r29 & !stock_config::ENPKH])?;
                self.spi.write(&[0x29 << 1, r29 | stock_config::ENPKH])?;
            }
            dbg.push_str(&format!("pk={pk:02x?} "));
            peaks_at_rail(&pk)
        } else {
            false
        };

        // Map sqrt(RMS) to cali ADC space: 131072 (2^17) is the full scale of the uncalibrated scale only - AD2 runs
        // to its rail on a sine of about 147 % (range::ceiling); the value says when it is over the range
        const SQ_FS: f64 = 131_072.0;
        let mut value = sq / SQ_FS * fs;
        let mut overload = false;
        let file = cal_file_of(&self.config).unwrap_or((self.config.function as u8, self.config.range.max(0) as u8));
        if let Some((pts, path, max_ref)) = load_cal_points(file.0, file.1) {
            // the full scale the file's references are written for: the model's top range for 3 A and 10 A
            let file_fs = cal_full_scale(&self.config, model::model());
            // ACV RMS sq is in a common 0..SQ_FS space across ranges; cali adc points are in the
            // same ADC count space. Use fixed scale 100.0 (empirically matches stock/DM across ranges).
            let scale = 100.0_f64;
            let count = sq * scale;
            dbg.push_str(&format!("cal={path} count={count:.0} scale={scale:.4} "));
            if let Some(refv) = interp_cal(count, &pts) {
                if let Some(v) = ref_to_ohms(file_fs, refv, max_ref) {
                    value = v;
                    dbg.push_str(&format!("ref={refv:.6} v={v:.6} "));
                }
            } else {
                dbg.push_str(&format!("noref fs={fs:.6} "));
            }
        } else {
            dbg.push_str(&format!("nocal fs={fs:.6} v={value:.6} "));
        }
        if !value.is_finite() || value.abs() > fs * range::shown_to(self.config.function, self.config.range) {
            overload = true;
        }
        dbg.push_str(&format!("ov={overload} peaks={peaks_over}"));
        self.last_error = None;
        self.last_debug = Some(dbg);
        Ok(RawReading {
            function: self.config.function,
            range: self.config.range,
            value,
            overload,
            timestamp_ns: at,
            duty_pct: None,
            internal_temp_c: None,
            peaks_over,
            extrapolated: false,
        })
    }
}

/// The conversion restarts with the new row (AD1 is enabled last — the stale-filter fix)
/// and its first result lands about one conversion later. Reading before that returns the
/// previous configuration's value, which made autorange walk back down and chatter the relays
/// (observed in DCI above 1.2 A: a relay click per range and no settle on the 3A range). Wait
/// the rate's conversion period (the FR-05 timings: ~400/200/100 ms for S/M/F).
/// The settle time a configure needs. It is kept as a deadline, not a sleep: reads return
/// "not ready" until it passes, so the UI thread is never blocked by an input change.
fn settle_ms(rate: WireRate) -> u64 {
    match rate {
        WireRate::Slow => 450,
        WireRate::Medium => 250,
        WireRate::Fast => 150,
    }
}

impl<R: Shift595> FrontEnd for StockFrontEnd<R> {
    fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
        if self.probe.take().is_some() {
            // the row goes out whole; the chip runs the probe's AD1 timing, so a row at that one restarts AD1 (apply)
            self.last_r22 = Some(PROBE_R22);
        }
        let range_changed = self.config.range != config.range;
        self.config = config;
        self.cmp_armed = None;
        match self.compute_for(config) {
            Ok(stock) => {
                self.last_stock = Some(stock.clone());
                self.last_error = None;
                self.apply(&stock)?;
                // the window survives a same-range reconfigure (the counter restart only costs
                // the phase of the samples around it), but a range change moves the oscillator's
                // timing resistor - the period means a different capacitance there and must go
                if range_changed {
                    self.cap_period = 0.0;
                    self.cap_next_out = None;
                    self.cap_win.clear();
                    self.cap_run_cta = 0;
                    self.cap_run_ctb = 0;
                    self.cap_run_start = None;
                }
                self.cap_prev = None;
                self.cap_swap_streak = 0;
                self.cap_ctb_tick = Some(std::time::Instant::now());
                self.cap_last_cta = 0;
                self.cap_ctr_restart();
                self.cap_last_tick = Some(std::time::Instant::now());
                println!("opendm858: configure range={} rate={}", config.range, config.rate as u8);
                self.settle_until = Some(std::time::Instant::now() + std::time::Duration::from_millis(settle_ms(self.config.rate)));
                self.gate.reset();
                Ok(())
            }
            Err(stock_config::StockError::AutoRangeUnresolved) => {
                // Engine should resolve autorange before calling with concrete index in normal flow,
                // but if it passes -1, we cannot compute stock config. Keep config, report error.
                self.last_error = Some("autorange unresolved for stock config".into());
                Err(FrontEndError::NotImplemented)
            }
            Err(e) => {
                self.last_error = Some(e.to_string());
                Err(FrontEndError::NotImplemented)
            }
        }
    }


    fn read(&mut self) -> Result<Option<RawReading>, FrontEndError> {
        if self.probe.is_some() {
            return self.die_probe_step().map(|()| None);
        }
        // the input is still settling after a configure: no reading yet, try again next frame
        if let Some(t) = self.settle_until {
            if std::time::Instant::now() < t {
                return Ok(None);
            }
            self.settle_until = None;
        }
        // HY3131 acquisition decode is preliminary (format/calibration still being validated).
        if !self.policy.hy3131 {
            return Err(FrontEndError::NotImplemented);
        }
        if matches!(self.config.function, WireFunction::Acv | WireFunction::Aci) {
            let Some((bytes, at)) = self.new_conversion()? else { return Ok(None) };
            return self.read_acv_rms(bytes, at).map(Some);
        }
        if self.config.function.is_power() {
            // power reads every update through the native watch (read_power)
            return Err(FrontEndError::NotImplemented);
        }
        if matches!(self.config.function, WireFunction::Freq | WireFunction::Period) {
            return self.read_counter(self.config.function == WireFunction::Period).map(Some);
        }
        if self.config.function == WireFunction::Cap {
            return self.read_cap().map(Some);
        }
        if self.config.function == WireFunction::Sensor {
            return self.read_sensor();
        }
        let Some((bytes, at)) = self.new_conversion()? else { return Ok(None) };
        self.decode_dc(bytes, at).map(Some)
    }

    fn read_ad_raw(&mut self) -> Result<super::frontend::AdRaw, FrontEndError> {
        let mut bytes = [0u8; 16];
        self.spi.acq_data(&mut bytes)?;
        Ok(super::frontend::AdRaw { bytes, len: 16 })
    }

    /// The die probe on every function but Sensor, whose cold junction is the die's temperature already.
    fn start_die_probe(&mut self) -> Result<bool, FrontEndError> {
        if !self.policy.hy3131 {
            return Err(FrontEndError::NotImplemented);
        }
        if self.config.function == WireFunction::Sensor {
            return Ok(false);
        }
        if self.probe.is_some() {
            return Ok(true);
        }
        let Some(stock) = self.last_stock.as_ref() else { return Err(FrontEndError::Invalid) };
        let reg = |r: u8| stock.hy3131.as_chunks::<2>().0.iter().find(|p| p[0] == r).map(|p| p[1]);
        let (Some(r22), Some(r23), Some(r25), Some(r28), Some(r33)) = (reg(0x22), reg(0x23), reg(0x25), reg(0x28), reg(0x33)) else {
            return Err(FrontEndError::Invalid);
        };
        let row = [r22, r23, r25, r28, r33];
        let now = std::time::Instant::now();
        // a row that runs AD1 off: AD2, AD3 and the RMS block stop for the probe (the row goes back whole after it)
        let mut start: Vec<(u8, u8)> = Vec::new();
        if r23 & 0x80 == 0 {
            for r in [0x26, 0x34, 0x29] {
                if let Some(v) = reg(r) {
                    start.push((r, v & !0x80));
                }
            }
            if self.config.function.is_power() {
                // power's AD3 is not in its row; the watch starts both converters again after the probe
                start.push((0x34, 0x00));
            }
        }
        // AD1 off, the Sensor row's setup on the first output, AD1 on: a restart with an empty filter
        start.extend([(0x23, PROBE_R23 & !0x80), (0x22, PROBE_R22), (0x25, r25 & !0x30), (0x28, PROBE_R28), (0x33, (r33 & !0x03) | 0x02), (0x23, PROBE_R23)]);
        if let Err(e) = start.iter().try_for_each(|&(r, v)| self.spi.write(&[r << 1, v])) {
            self.end_die_probe(&row);
            return Err(e);
        }
        let first = now + std::time::Duration::from_nanos(super::conversion::conversion_period_ns(PROBE_R22));
        self.probe = Some(DieProbe { row, phase: 0, next: first, codes: Vec::new(), lo: 0.0, lo_codes: Vec::new(), started: now });
        Ok(true)
    }

    fn probing(&self) -> bool {
        self.probe.is_some()
    }

    fn take_die(&mut self) -> Option<f64> {
        self.die.take()
    }

    fn read_regs(&mut self, addr: u8, out: &mut [u8]) -> Result<(), FrontEndError> {
        if !self.policy.hy3131 {
            return Err(FrontEndError::NotImplemented);
        }
        self.spi.read_data(addr, out)
    }

    fn power_start(&mut self, agnd: bool) -> Result<(), FrontEndError> {
        if !self.policy.hy3131 || !self.config.function.is_power() {
            return Err(FrontEndError::NotImplemented);
        }
        let Some(stock) = self.last_stock.as_ref() else { return Err(FrontEndError::Invalid) };
        let reg = |r: u8| stock.hy3131.as_chunks::<2>().0.iter().find(|p| p[0] == r).map(|p| p[1]);
        let (Some(r26), Some(r33)) = (reg(0x26), reg(0x33)) else { return Err(FrontEndError::Invalid) };
        for (r, v) in stock_config::power_start_writes(r26, r33, agnd, true) {
            self.spi.write(&[r << 1, v])?;
        }
        self.ad3_on = true;
        self.power_xy = true;
        Ok(())
    }

    fn power_inputs(&mut self, agnd: bool) -> Result<(), FrontEndError> {
        if !self.ad3_on {
            return Err(FrontEndError::Invalid);
        }
        let r32 = if agnd { stock_config::POWER_R32_AGND } else { stock_config::POWER_R32_INPUTS };
        self.spi.write(&[0x32 << 1, r32])?;
        if agnd {
            return Ok(());
        }
        // the switch to the inputs: the path as written, read back (docs/components/DCPower.md, A start that reads
        // wrong); a fault to test it with goes in behind the record of the writes, before the read-back or after it
        let fault = self.power_fault.take();
        let inject = |spi: &spidev::SpiDev, late: bool| match fault {
            Some((r, v, l)) if l == late => spi.transfer(&[r << 1, v], &mut [0u8; 2]),
            _ => Ok(()),
        };
        inject(&self.spi, false)?;
        self.check_power_path()?;
        inject(&self.spi, true)
    }

    fn power_fault(&mut self, reg: u8, val: u8, late: bool) -> Result<(), FrontEndError> {
        if !self.policy.hy3131 {
            return Err(FrontEndError::NotImplemented);
        }
        self.power_fault = Some((reg, val, late));
        Ok(())
    }

    fn power_chain(&mut self, xy: bool) -> Result<(), FrontEndError> {
        if !self.ad3_on {
            return Err(FrontEndError::Invalid);
        }
        self.spi.write(&[0x34 << 1, stock_config::power_r34(xy)])?;
        self.power_xy = xy;
        Ok(())
    }

    /// AD3's side first (SDO23 stays on between reads), then AD2's with SDO23 off for the read; the peak hold - AD2's
    /// samples, whatever SDO23 says (measured) - read and started again.
    fn read_power(&mut self) -> Result<PowerBlock, FrontEndError> {
        if !self.ad3_on {
            return Err(FrontEndError::Invalid);
        }
        let r34 = stock_config::power_r34(self.power_xy);
        let (mut y, mut x, mut pk) = ([0u8; 8], [0u8; 8], [0u8; 6]);
        self.spi.read_data(0x06, &mut y)?;
        self.spi.write(&[0x34 << 1, r34 & !stock_config::SDO23])?;
        let xr = self.spi.read_data(0x06, &mut x);
        self.spi.write(&[0x34 << 1, r34])?;
        xr?;
        self.spi.read_data(PKHMIN, &mut pk)?;
        let r29 = self.last_stock.as_ref().and_then(|s| s.hy3131.as_chunks::<2>().0.iter().find(|p| p[0] == 0x29).map(|p| p[1]));
        if let Some(r29) = r29 {
            self.spi.write(&[0x29 << 1, r29 & !stock_config::ENPKH])?;
            self.spi.write(&[0x29 << 1, r29 | stock_config::ENPKH])?;
        }
        let w19 = |b: &[u8]| s24([b[0], b[1], b[2]]);
        Ok(PowerBlock {
            x: w19(&x[0..3]),
            upper: s40(&x[3..8]),
            y: w19(&y[0..3]),
            yy: s40(&y[3..8]),
            xy: self.power_xy,
            peak: (w19(&pk[0..3]), w19(&pk[3..6])),
        })
    }

    fn power_scales(&self) -> Option<PowerScales> {
        if !self.config.function.is_power() {
            return None;
        }
        let m = model::model();
        let range = self.config.range.max(0);
        let cal = super::calibration::power_cal(range, m, &super::calibration::user());
        // without AC current's file: its nominal 100 000 counts at full scale
        let amps_per_count = cal.map_or(range::full_scale(WireFunction::Aci, range) / 100_000.0, |c| c.amps_per_count);
        let volts_per_count = cal.and_then(|c| c.volts_scale).map_or(1.0 / POWER_VOLTS_COUNTS, |(count, v)| v / count);
        Some(PowerScales {
            amps_per_count,
            volts_per_count,
            amps_offset: cal.and_then(|c| c.amps_offset).unwrap_or(0.0),
            volts_offset: cal.and_then(|c| c.volts_offset).unwrap_or(0.0),
            rail: f64::from(AD2_TOP),
            volts_limit: range::POWER_VOLTS,
            calibrated: cal.is_some_and(|c| c.amps_offset.is_some() && c.volts_offset.is_some() && c.volts_scale.is_some()),
        })
    }

    fn decode_block(&mut self, block: &super::frontend::AdRaw, at_ns: u64) -> Result<Option<RawReading>, FrontEndError> {
        if !self.policy.hy3131 {
            return Err(FrontEndError::NotImplemented);
        }
        match self.config.function {
            WireFunction::Acv | WireFunction::Aci => self.read_acv_rms(block.bytes, at_ns).map(Some),
            WireFunction::Dcv
            | WireFunction::Dci
            | WireFunction::Ohm2
            | WireFunction::Ohm4
            | WireFunction::Cont
            | WireFunction::Diode => self.decode_dc(block.bytes, at_ns).map(Some),
            _ => Err(FrontEndError::NotImplemented),
        }
    }

    fn apply_raw(&mut self, row: [u8; 52], byte: u8) -> Result<(), FrontEndError> {
        let stock = stock_config::StockConfig { hy3131: row, m595: byte };
        self.last_stock = Some(stock.clone());
        self.apply(&stock)?;
        self.settle_until = Some(std::time::Instant::now() + std::time::Duration::from_millis(settle_ms(self.config.rate)));
        self.gate.reset();
        Ok(())
    }

    fn patch(&mut self, reg: u8, val: u8) -> Result<(), FrontEndError> {
        if !self.patched_from.iter().any(|p| p.0 == reg) {
            let before = self.read_reg(reg)?;
            self.patched_from.push((reg, before));
        }
        self.patches.retain(|p| p.0 != reg);
        self.patches.push((reg, val));
        self.write_reg(reg, val)
    }

    fn patch_relays(&mut self, byte: u8) -> Result<(), FrontEndError> {
        self.patch_595 = Some(byte);
        if self.policy.shift595 {
            self.shift.write_byte(byte)?;
        }
        self.m595_mode = Some(byte);
        Ok(())
    }

    fn patch_clear(&mut self) -> Result<(), FrontEndError> {
        self.patches.clear();
        self.patch_595 = None;
        for (reg, val) in std::mem::take(&mut self.patched_from) {
            self.write_reg(reg, val)?;
        }
        match self.last_stock.clone() {
            Some(stock) => self.apply(&stock),
            None => Ok(()),
        }
    }

    fn write_reg(&mut self, reg: u8, val: u8) -> Result<(), FrontEndError> {
        self.spi.write(&[reg << 1, val])?;
        match reg {
            0x20 => self.last_r20 = Some(val),
            0x25 => self.last_r25 = Some(val),
            _ => {}
        }
        Ok(())
    }

    fn read_reg(&mut self, reg: u8) -> Result<u8, FrontEndError> {
        let mut b = [0u8; 1];
        self.spi.read_data(reg, &mut b)?;
        Ok(b[0])
    }

    fn last_error(&self) -> Option<String> {
        self.last_error.clone()
    }

    fn calibration_id(&self) -> u32 {
        if self.config.function == WireFunction::Sensor {
            return 0;
        }
        match cal_file_of(&self.config) {
            None => 1,
            Some((f, r)) => load_cal_points(f, r).map_or(0, |(pts, _, _)| cal_id(&pts)),
        }
    }

    fn last_debug(&self) -> Option<String> {
        self.last_debug.clone()
    }

    fn config(&self) -> Config {
        self.config
    }
}

impl<R: Shift595> fmt::Debug for StockFrontEnd<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StockFrontEnd")
            .field("config", &self.config)
            .field("policy", &self.policy)
            .field("m595_mode", &self.m595_mode)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The calibration files of the unit, kept in the repo.
    fn cal_fixture(func: u8, range: u8) -> Vec<CalPoint> {
        let path = format!("{}/../kernel/sunxi/caldata/cali_{func}_{range}.cal", env!("CARGO_MANIFEST_DIR"));
        parse_cal_points(&std::fs::read(path).unwrap(), func, range).unwrap()
    }

    /// The acquisition block as the datasheet lays it out: AD1 at R00-R02, the fast converters' register at R03-R05,
    /// the low-pass filter at R06-R08, each a signed 24-bit little-endian word.
    #[test]
    fn the_block_is_read_at_the_datasheets_places() {
        let mut bytes = [0u8; 16];
        bytes[..9].copy_from_slice(&[0x24, 0xa6, 0x08, 0x05, 0x00, 0xd2, 0xe0, 0x01, 0x00]);
        let ad = super::super::frontend::AdRaw { bytes, len: 16 };
        assert_eq!((ad.ad1(), ad.ad2(), ad.lpf()), (&[0x24, 0xa6, 0x08][..], &[0x05, 0x00, 0xd2][..], &[0xe0, 0x01, 0x00][..]));
        assert_eq!(decode_ad1_count_raw(&ad), Some(0x08a624));
        // a negative word keeps its sign; a positive one is as it reads
        assert_eq!(decode_ad2_count_raw(&ad), Some(0xd20005 - (1 << 24)));
        assert_eq!(decode_lpf_count_raw(&ad), Some(0x01e0));
        // a short block has no word to give
        let short = super::super::frontend::AdRaw { bytes, len: 5 };
        assert_eq!((decode_ad2_count_raw(&short), short.lpf()), (None, &[][..]));
    }

    /// The patches go over the row: a register the row has keeps its place with the patch's value, one it lacks
    /// follows it, and the newest patch of a register wins (`patch` keeps one per register).
    #[test]
    fn patches_go_over_the_row() {
        let mut pairs = vec![(0x26, 0x80), (0x32, 0x3d), (0x33, 0x28)];
        overlay(&mut pairs, &[(0x32, 0x8d), (0x35, 0x54), (0x34, 0x80)]);
        assert_eq!(pairs, [(0x26, 0x80), (0x32, 0x8d), (0x33, 0x28), (0x35, 0x54), (0x34, 0x80)]);
        let mut pairs = vec![(0x34, 0x80)];
        overlay(&mut pairs, &[]);
        assert_eq!(pairs, [(0x34, 0x80)]);
    }

    #[test]
    fn the_top_current_ranges_read_through_the_models_top_file() {
        use super::model::Model;
        // both read the stock's top file, index 5
        assert_eq!(cal_file_of(&cfg(WireFunction::Dci, 5)), Some((2, 5)));
        assert_eq!(cal_file_of(&cfg(WireFunction::Dci, 6)), Some((2, 5)));
        assert_eq!(cal_file_of(&cfg(WireFunction::Aci, 6)), Some((3, 5)));
        // a DM858's cali_2_5 (a unit's points): the coarse row calibrated to 10 A, some 187,700 counts an ampere
        let pts: Vec<CalPoint> = [(225.0, 0.0), (563_168.0, 3.0), (1_313_985.0, 7.0), (1_877_502.0, 10.0),
            (-562_905.0, -3.0), (-1_313_798.0, -7.0), (-1_877_297.0, -10.0)]
            .map(|(adc, ref_value)| CalPoint { adc, ref_value })
            .to_vec();
        let read = |range: i8, amps: f64| {
            let count = 225.0 + amps * 187_727.7;
            decode_points_as(cfg(WireFunction::Dci, range), count, &pts, full_of(&pts), "t", &mut String::new(), Model::DM858).unwrap()
        };
        for range in [5, 6] {
            let (v, over) = read(range, 1.0);
            assert!((v - 1.0).abs() < 1e-3 && !over, "range {range}: {v} A for 1 A");
        }
        assert!(read(5, 4.0).1, "4 A is over the 3 A range");
        assert!(!read(6, 4.0).1, "but not the 10 A one");
        // a DM858E's cali_2_5 (the repository's): the fine row calibrated to 3 A, its 3 A range reads it as written
        let file = std::fs::read(format!("{}/../kernel/sunxi/caldata/cali_2_5.cal", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let e = parse_cal_points(&file, 2, 5).unwrap();
        let one = e.iter().find(|p| p.ref_value == 1.0).unwrap().adc;
        let (v, _) = decode_points_as(cfg(WireFunction::Dci, 5), one, &e, full_of(&e), "t", &mut String::new(), Model::DM858E).unwrap();
        assert!((v - 1.0).abs() < 1e-9, "{v}");
    }

    /// A point of the user's past full scale (130 mV on 100 mV) adds a segment and rescales nothing: the factory's
    /// largest reference stays the range's full scale.
    /// The die sensor's codes as degrees C: the Sensor function's cold-junction transfer - the codes measured on the
    /// unit warm (a-b about 670000) read 39.9 C on it, and a kelvin is some 2037 codes.
    #[test]
    fn the_die_sensor_reads_by_the_cold_junction_transfer() {
        assert!((die_celsius(-328_080.0, 342_256.0) - 39.890).abs() < 0.001);
        let k = 640_000.0 / 314.15;
        assert!((die_celsius(0.0, 670_000.0 + k) - die_celsius(0.0, 670_000.0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_users_point_past_full_scale_rescales_nothing() {
        use super::model::Model;
        let factory = cal_fixture(0, 0);
        let hundred = factory.iter().find(|p| p.ref_value == 100.0).unwrap().adc;
        let mut pts = factory.clone();
        pts.push(CalPoint { adc: 7_621_412.0, ref_value: 130.0021 });
        let read = |count| decode_points_as(cfg(WireFunction::Dcv, 0), count, &pts, full_of(&factory), "t", &mut String::new(), Model::DM858).unwrap().0;
        assert!((read(hundred) - 0.1).abs() < 1e-12, "the factory's 100 mV point still reads 100 mV: {}", read(hundred));
        assert!((read(7_621_412.0) - 0.130_002_1).abs() < 1e-12, "the user's reads as its reference");
        assert!(read(6_744_565.0) > 0.115 && read(6_744_565.0) < 0.116, "between them: on the new segment");
        // below the factory's top point every reading is as it was, to the last bit
        let factory_only = |count| decode_points_as(cfg(WireFunction::Dcv, 0), count, &factory, full_of(&factory), "t", &mut String::new(), Model::DM858).unwrap().0;
        for count in [2_900_000.0, -1_000_000.0, 18_382.0, 5_000_000.0] {
            assert_eq!(read(count).to_bits(), factory_only(count).to_bits(), "{count}");
        }
    }

    fn cfg(function: WireFunction, range: i8) -> Config {
        Config { function, range, rate: WireRate::Medium, sensor: super::super::sensor::SensorType::TcK, chop: true, dcv_input: Default::default() }
    }

    #[test]
    fn the_unit_s_calibration_files_parse() {
        let pts = cal_fixture(4, 0);
        assert_eq!(pts.len(), 4);
        let top = pts.iter().find(|p| p.ref_value == 100.0).unwrap();
        let mut dbg = String::new();
        let (v, ol) = decode_points(cfg(WireFunction::Ohm2, 0), top.adc, &pts, "fixture", &mut dbg).unwrap();
        assert!((v - 100.0).abs() < 1e-9 && !ol, "the 100 ohm point reads 100 ohm: {v}");
        let file = std::fs::read(format!("{}/../kernel/sunxi/caldata/cali_4_0.cal", env!("CARGO_MANIFEST_DIR")));
        assert!(parse_cal_points(&file.unwrap(), 4, 1).is_none(), "the file holds range 0 only");
        assert_eq!(cal_id(&pts), cal_id(&cal_fixture(4, 0)), "an id is the same for the same points");
        assert_ne!(cal_id(&pts), cal_id(&cal_fixture(4, 1)));
        assert_ne!(cal_id(&pts), 0);
    }

    #[test]
    fn a_reading_near_zero_is_what_was_measured() {
        // DCV 1 V: a count a little below the zero point is a small negative value, not 0
        let pts = cal_fixture(0, 1);
        let zero = pts.iter().min_by(|a, b| a.ref_value.abs().total_cmp(&b.ref_value.abs())).unwrap();
        let below = zero.adc - 200.0;
        let mut dbg = String::new();
        let (v, _) = decode_points(cfg(WireFunction::Dcv, 1), below, &pts, "fixture", &mut dbg).unwrap();
        assert!(v < 0.0 && v > -0.001, "{v}");
        // 2-wire ohms: below the zero point a small negative resistance, as the offset has it
        let pts = cal_fixture(4, 2);
        let zero = pts.iter().min_by(|a, b| a.ref_value.abs().total_cmp(&b.ref_value.abs())).unwrap();
        let mut dbg = String::new();
        let (v, _) = decode_points(cfg(WireFunction::Ohm2, 2), zero.adc - 50.0, &pts, "fixture", &mut dbg).unwrap();
        assert!(v < 0.0, "{v}");
    }

    /// A count past the outermost points - the unit's 100 mV file ends at +-100 mV - is extended, not calibrated.
    #[test]
    fn a_count_past_the_points_is_outside_them() {
        let p = |adc, ref_value| CalPoint { adc, ref_value };
        let pts = [p(10_898.0, 0.0), p(5_876_696.0, 100.0), p(-5_855_673.0, -100.0), p(1_770_408.0, 30.0)];
        assert!(!outside(5_876_696.0, &pts) && !outside(-5_855_673.0, &pts) && !outside(0.0, &pts));
        assert!(outside(5_876_697.0, &pts) && outside(-6_000_000.0, &pts), "110 mV and past");
    }

    #[test]
    fn a_configuration_s_calibration_file() {
        assert_eq!(cal_file_of(&cfg(WireFunction::Dcv, 3)), Some((0, 3)));
        assert_eq!(cal_file_of(&cfg(WireFunction::Cont, 0)), Some((7, 0)));
        assert_eq!(cal_file_of(&cfg(WireFunction::Diode, 0)), Some((8, 0)));
        assert_eq!(cal_file_of(&cfg(WireFunction::Freq, 2)), None, "a count against the crystal needs none");
    }

    use super::super::frontend::{AdRaw, WireFunction, WireRate};

    #[test]
    fn counter_vals_follow_the_hy3131_formula() {
        // counter preset 0: f = CTB / CTA * SYSCLK, nominal in the tests (the app sets the meter's crystal)
        let (khz, duty) = counter_vals(0, 262_144, 262_144);
        assert!((khz - 4915.2).abs() < 0.01);
        assert_eq!(duty, 0.0);
        let (khz, duty) = counter_vals(131_072, 262_144, 524_288);
        assert!((khz - 2457.6).abs() < 0.01);
        assert!((duty - 25.0).abs() < 0.01);
    }

    #[test]
    fn dc_current_decodes_the_raw_ad1_count() {
        // no cali files on the host: the fallback linear scale; the count is raw (as DCV), not shifted
        let mut bytes = [0u8; 16];
        bytes[..3].copy_from_slice(&1000i32.to_le_bytes()[..3]);
        let ad = AdRaw { bytes, len: 16 };
        let cfg = Config { function: WireFunction::Dci, range: 0, rate: WireRate::Medium, sensor: crate::dm858::sensor::SensorType::TcK, chop: true, dcv_input: Default::default() };
        let (v, ov) = decode_reading(cfg, &ad, &mut String::new()).unwrap();
        assert!((v - 1000.0 * 100e-6 / 8_388_607.0).abs() < 1e-12);
        assert!(!ov);
    }

    /// AD2's peak hold: a sample at either rail is a clipped input, anything short of them is not.
    #[test]
    fn ad2_samples_at_the_rail_are_peaks_over() {
        let pk = |min: i32, max: i32| {
            let (a, b) = (min.to_le_bytes(), max.to_le_bytes());
            [a[0], a[1], a[2], b[0], b[1], b[2]]
        };
        assert!(!peaks_at_rail(&pk(-178_000, 178_536)), "a sine at full scale");
        assert!(!peaks_at_rail(&pk(-262_143, 262_142)), "one count short of both");
        assert!(peaks_at_rail(&pk(-36_352, 262_143)), "a pulse's top at the rail");
        assert!(peaks_at_rail(&pk(-262_144, 0)), "the bottom");
        // as a clear leaves them, before a sample (PKHMIN 3FFFFh, PKHMAX 40000h): no peak
        assert!(!peaks_at_rail(&pk(0x3_ffff, -0x4_0000)), "a cleared hold");
    }

    /// A count at the converter's rail is too much the way it went: the comparator's latch is armed by the sign, and
    /// a negative overload must watch the negative peaks.
    #[test]
    fn a_count_at_the_rail_keeps_its_sign() {
        let cfg = Config { function: WireFunction::Dcv, range: 1, rate: WireRate::Medium, sensor: crate::dm858::sensor::SensorType::TcK, chop: true, dcv_input: Default::default() };
        for (count, sign) in [(0x7f_fff0i32, 1.0), (-0x7f_fff0, -1.0)] {
            let mut bytes = [0u8; 16];
            bytes[..3].copy_from_slice(&count.to_le_bytes()[..3]);
            let (v, ov) = decode_reading(cfg, &AdRaw { bytes, len: 16 }, &mut String::new()).unwrap();
            assert!(ov && v.is_infinite() && v.signum() == sign, "{count}: {v}");
        }
    }
}
