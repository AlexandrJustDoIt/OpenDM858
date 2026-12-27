// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter's front end on Linux: the HY3131 over `/dev/spidev*` and the relays' shift register (a 74HC595) over
//! GPIO. A configure writes the selection's row and relay byte ([`stock_config`]); a read decodes what the chip
//! measured, through the meter's calibration.
//!
//! # Safety
//! The chip and the relays are written only where the caller's [`ActuationPolicy`] allows it; its default allows
//! neither. The relays' latch cannot be read back: their state is what was last written (docs/dm858-595-map.md).

#![cfg(target_os = "linux")]

use super::calibration::UserCal;
use log::{debug, info, warn};
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::thread;
use std::time::Duration;

use super::cap;
use super::counter::{self, Fit, Gate, Next, Start, AD2_TOP, CTSTA};
use super::drain::Drain;
use super::frontend::{
    spidev, Config, FrontEnd, FrontEndError, PowerBlock, PowerScales, RawReading, SenseScale, WireFunction, WireRate,
};
use super::model;
use super::power;
use super::range;
use super::stock_config::{self, StockConfig, T52710, T52744_EXT};
use super::timing;
use super::tmp275::Tmp275;

/// 8-bit shift register (SN74AHC595) control: shift MSB-first (b7→b0), Qn=bn, latch after 8 bits.
pub trait Shift595: Send {
    fn write_byte(&mut self, byte: u8) -> Result<(), FrontEndError>;
}

/// Q3, the power relay: pulled in, the current goes through the small shunts of the ranges up to 100 mA, released
/// through R21, the 9 mOhm one (docs/components/FrontEnd.md).
pub const POWER_RELAY: u8 = 0x08;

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

/// AD1's conversion, AD1<23:0> at R00-R02 (signed, little-endian).
fn decode_ad1_count_raw(ad: &super::frontend::AdRaw) -> Option<i32> {
    let s = ad.as_slice();
    if s.len() < 3 {
        return None;
    }
    let raw = (s[0] as u32) | ((s[1] as u32) << 8) | ((s[2] as u32) << 16);
    let v = if raw & 0x0080_0000 != 0 { (raw | 0xFF00_0000) as i32 } else { raw as i32 };
    Some(v)
}

/// AD1 at its rails, either way: too much whatever the calibration's points say (an open input on the ohm ranges reads
/// 7FFFFEh). Short of them the value tells, against the range's end (`decode_points_as`, `decode_resistance`).
fn ad1_overload_raw(raw_count: i32) -> bool {
    raw_count >= 0x007F_F000 || raw_count <= -0x007F_F000
}

#[derive(Clone, Copy, Debug)]
struct CalPoint {
    adc: f64,
    ref_value: f64,
}

/// The comparator's latched output in the counter's status register (CTSTA).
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
/// INTF's RMSF: the RMS converter has a result.
const RMSF: u8 = 0x10;

/// AD2's peak hold as read (PKHMIN then PKHMAX): its lowest and its highest sample.
fn peak_samples(pk: &[u8; 6]) -> (i32, i32) {
    let [a, b, c, d, e, f] = *pk;
    (s24([a, b, c]), s24([d, e, f]))
}

/// Whether AD2's peak hold has a sample at the converter's rail - its samples run from -2^18 to 2^18 - 1: the input's
/// peaks went past what AD2 takes, and the RMS of that window is short of the truth (AC volts at 1 V: a crest factor
/// of 2.5 at full scale read 16 % low, 3 read 30 % low - silently, the RMS converter knows nothing of it).
fn peaks_at_rail(pk: &[u8; 6]) -> bool {
    let (lo, hi) = peak_samples(pk);
    hi >= AD2_TOP || lo < -AD2_TOP
}

/// How far from zero a current went, amps, by AD2's `mean` and how far its samples went from it, `swing`, on AC
/// current's `range`: at least that, what the converter's offset and noise may add taken off (`range::peak_doubt`).
fn current_peak(mean: f64, swing: f64, amps_per_count: f64, range: i8) -> f64 {
    let (offset, noise) = range::peak_doubt(range);
    (mean.abs() * amps_per_count - offset).max(0.0) + (swing * amps_per_count - noise).max(0.0)
}

/// The points a file reads by now (`calibration::in_use_by`: the factory's, with the user's in them while they are on),
/// as the decode takes them, its path, and the factory's largest reference - the range's full scale in the file's unit,
/// which maps a reference to the reading whatever points the user added past it.
fn load_cal_points(func: u8, range: u8, user: &UserCal) -> Option<(Vec<CalPoint>, String, f64)> {
    let u = super::calibration::in_use_by(func, range, user)?;
    Some((u.points.iter().map(|p| CalPoint { adc: p.count, ref_value: p.reference }).collect(), u.path, u.full))
}

/// A file's points as the decode takes them (the tests' fixtures).
#[cfg(test)]
fn parse_cal_points(b: &[u8], func: u8, range: u8) -> Option<Vec<CalPoint>> {
    super::calibration::parse(b, func, range)
        .map(|pts| pts.iter().map(|p| CalPoint { adc: p.count, ref_value: p.reference }).collect())
}

/// The largest reference of points (a fixture's full scale).
#[cfg(test)]
fn full_of(pts: &[CalPoint]) -> f64 {
    pts.iter().map(|p| p.ref_value.abs()).fold(0.0, f64::max)
}

/// Which calibration file a configuration's decode uses ([`super::calibration::file_of`]): `None` for those without one
/// of their own - the counters' frequency is a count against the crystal, a thermocouple reads by DC volts' 100 mV file
/// ([`sensor_as_dcv`]), power by its own scales ([`FrontEnd::power_scales`]).
fn cal_file_of(cfg: &Config) -> Option<(u8, u8)> {
    super::calibration::file_of(cfg.function, cfg.range)
}

/// The full scale the configuration's calibration file writes its references for (the decodes rescale by it): its
/// range's, but the top ohm range's and the top current file's ([`super::calibration::file_full_scale`]).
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
    super::calibration::along(pts.iter().map(|p| (p.adc, p.ref_value)), count)
}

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

/// AD1 on Sense HI in DC power, set up as on DC volts' 1 V range: that range's calibration (the user's points over the
/// factory's) gives the volts a count and the count at 0 V - the nominal 5 947 824 counts a volt of one unit's file
/// without it; the power calibration's `zero`, taken with the power converters running, before either. And what the
/// current path drops an amp on `range`: its shunt at the least, at the most with room for the fuses, the current lead
/// and their contacts.
fn sense_scale(range: i8, m: model::Model, zero: Option<f64>, user: &UserCal) -> SenseScale {
    let at = |v: f64| super::calibration::count_for(WireFunction::Dcv, 1, v, m, user);
    let (dcv_zero, volts_per_count) = match (at(0.0), at(0.5)) {
        (Some(c0), Some(c1)) if c1 != c0 => (c0, 0.5 / (c1 - c0)),
        _ => (0.0, 1.0 / SENSE_COUNTS_NOMINAL),
    };
    let shunt = shunt_ohms(range);
    let ohms = (0.8 * shunt, 1.2 * shunt + SENSE_MARGIN_OHMS);
    SenseScale { zero: zero.unwrap_or(dcv_zero), volts_per_count, ohms }
}

/// AD1's counts a volt on DC volts' 1 V range, one unit's factory file.
const SENSE_COUNTS_NOMINAL: f64 = 5_947_824.0;
/// What the current path may drop past its shunt: the fuses, the current lead and their contacts (57 mOhm measured
/// on one bench from the load's minus to COM on 1 A to 10 A).
const SENSE_MARGIN_OHMS: f64 = 0.5;

/// An amps range's shunt (docs/components/FrontEnd.md): the 330 Ohm, the three 10 Ohm in parallel, R21 from 1 A up.
fn shunt_ohms(range: i8) -> f64 {
    match range {
        ..=1 => 330.0,
        2 | 3 => 10.0 / 3.0,
        _ => 0.009,
    }
}

fn decode_rms_count(ad: &super::frontend::AdRaw) -> Option<f64> {
    let s = ad.as_slice();
    if s.len() < 14 {
        return None;
    }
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

/// AD1's conversion as the configuration's value, in the base unit, and whether it is over the range: DC volts and
/// current, resistance, continuity and the diode, and a thermocouple's EMF as DC volts ([`sensor_as_dcv`]). `None` for
/// the functions decoded elsewhere: AC on the RMS converter (`read_acv_rms`), the counters, the capacitance, power.
fn decode_reading(
    config: Config,
    ad: &super::frontend::AdRaw,
    user: &UserCal,
    dbg: &mut String,
) -> Option<(f64, bool)> {
    let raw1 = decode_ad1_count_raw(ad)?;
    let raw2 = decode_ad2_count_raw(ad).unwrap_or(0);
    let lpf = decode_lpf_count_raw(ad).unwrap_or(0);
    let rms = decode_rms_count(ad).unwrap_or(0.0);
    let raw = match config.function {
        // (AC volts are read from the RMS converter, `read_acv_rms`: none comes here)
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
            decode_resistance(config, count as f64, user, dbg)
        }
        WireFunction::Dcv | WireFunction::Acv | WireFunction::Dci => {
            dbg.push_str(&format!("raw={raw} count={count} "));
            decode_calibrated(config, count as f64, user, dbg)
        }
        WireFunction::Diode => {
            dbg.push_str(&format!("raw={raw} count={count} "));
            decode_diode(config, count as f64, user, dbg)
        }
        _ => {
            dbg.push_str(&format!("raw={raw} count={count} decode=unsupported"));
            None
        }
    }
}

/// 2WR/4WR/continuity resistance decode using stock calibration points when available.
fn decode_resistance(config: Config, count: f64, user: &UserCal, dbg: &mut String) -> Option<(f64, bool)> {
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
    let file_fs = cal_full_scale(&config, model::model());

    // Prefer stock per-range calibration (cali_{func}_{range}.cal) if present.
    if let Some((pts, path, max_ref)) = load_cal_points(func, range, user) {
        if let Some(refv) = interp_cal(count, &pts) {
            if let Some(ohms) = ref_to_ohms(file_fs, refv, max_ref) {
                if !ohms.is_finite() {
                    dbg.push_str(&format!("cal={path} ref={refv:.6} ohms=inf"));
                    return Some((f64::INFINITY, true));
                }
                let overload = ohms.abs() > fs * range::overrange(config.function, config.range);
                dbg.push_str(&format!(
                    "cal={path} ref={refv:.6} max_ref={max_ref:.6} fs={file_fs:.6} ohms={ohms:.6} ov={overload}"
                ));
                return Some((ohms, overload));
            }
        }
        dbg.push_str(&format!("cal={path} interp=fail"));
    } else {
        dbg.push_str(&format!("cal=none func={func} range={range} fs={fs:.6}"));
    }

    // without the calibration file: a nominal scale, and the core flags the reading uncalibrated (`calibration_id`)
    let ohms = match (config.function, range) {
        (WireFunction::Cont, _) => count * (file_fs / 8_388_607.0),
        (_, 0) => count * (1.1 / 221_800.0),
        _ => count * (file_fs / 8_388_607.0),
    };
    if !ohms.is_finite() {
        return Some((f64::INFINITY, true));
    }
    let overload = ohms.abs() > fs * range::overrange(config.function, config.range);
    dbg.push_str(&format!(" fallback ohms={ohms:.6} ov={overload}"));
    Some((ohms, overload))
}

/// The configuration a thermocouple's conversion decodes by: the Sensor row is DC volts' 100 mV row, so its count reads
/// by that range's calibration; any other configuration as it is.
fn sensor_as_dcv(config: Config) -> Config {
    if config.function == WireFunction::Sensor {
        Config { function: WireFunction::Dcv, range: 0, ..config }
    } else {
        config
    }
}

/// A count through its range's calibration points, for DC volts, DC current and capacitance; `None` without the file:
/// capacitance cannot do without, DC volts and current have a nominal scale besides ([`decode_calibrated`]).
fn decode_cal(config: Config, count: f64, user: &UserCal, dbg: &mut String) -> Option<(f64, bool)> {
    let func = config.function as u8;
    let range = config.range as u8;
    let fs = range::full_scale(config.function, config.range);
    if fs <= 0.0 {
        dbg.push_str(&format!("fs=invalid func={func} range={range}"));
        return None;
    }
    let (file_func, file) = cal_file_of(&config)?;
    let (pts, path, full) = load_cal_points(file_func, file, user)?;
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
    // a range set by hand shows to where its converter is measured linear (the DC volt ranges to 10 V past their
    // overrange); autorange keeps to the overrange (the core's ranges)
    let overload = v.abs() > fs * range::shown_to(config.function, config.range);
    dbg.push_str(&format!("cal={path} ref={refv:.6} max_ref={max_ref:.6} fs={fs:.6} v={v:.6} ov={overload}"));
    Some((v, overload))
}

/// The count lies past the configuration's outermost calibration points: its value extends their outer segment.
fn past_the_points(config: &Config, count: f64, user: &UserCal) -> bool {
    cal_file_of(config).and_then(|(f, r)| load_cal_points(f, r, user)).is_some_and(|(pts, _, _)| outside(count, &pts))
}

/// Beyond the calibration: past the outermost points and past the data sheet's overrange - the 120 to 140 % the lower
/// volt ranges show set by hand (`range::shown_to`). Up to the overrange the data sheet's accuracy holds over the
/// points' outer segment carried on, as the stock reads it (the 10 V range's top point is 10 V exactly, so a 10 V input
/// sat on its edge).
fn beyond_calibration(config: &Config, count: f64, value: f64, user: &UserCal) -> bool {
    past_overrange(config, value) && past_the_points(config, count, user)
}

/// The value lies past the range's overrange.
fn past_overrange(config: &Config, value: f64) -> bool {
    value.abs() > range::full_scale(config.function, config.range) * range::overrange(config.function, config.range)
}

/// The count lies outside the points' counts.
fn outside(count: f64, pts: &[CalPoint]) -> bool {
    let (lo, hi) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.adc), hi.max(p.adc)));
    count < lo || count > hi
}

/// DC volts' and DC current's count, AD1's, through the range's calibration points (`cali_{func}_{range}.cal`), and
/// without the file by a nominal scale, which the core flags uncalibrated.
fn decode_calibrated(config: Config, count: f64, user: &UserCal, dbg: &mut String) -> Option<(f64, bool)> {
    if range::full_scale(config.function, config.range) <= 0.0 {
        dbg.push_str(&format!("fs=invalid func={} range={}", config.function as u8, config.range as u8));
        return None;
    }
    if let Some(out) = decode_cal(config, count, user, dbg) {
        return Some(out);
    }
    // without the calibration file: a nominal scale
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
fn decode_diode(config: Config, count: f64, user: &UserCal, dbg: &mut String) -> Option<(f64, bool)> {
    let func = config.function as u8;
    let range = 0u8;
    let fs = 2.0f64;
    if let Some((pts, path, _)) = load_cal_points(func, range, user) {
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
    // without the calibration file: a nominal scale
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
            let mut f = OpenOptions::new().write(true).open(base.join("export")).map_err(|_| FrontEndError::Bus)?;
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
        let mut dir = OpenOptions::new().write(true).open(gpath.join("direction")).map_err(|_| FrontEndError::Bus)?;
        dir.write_all(b"low").map_err(|_| FrontEndError::Bus)?;
        let value = OpenOptions::new().write(true).open(gpath.join("value")).map_err(|_| FrontEndError::Bus)?;
        Ok(Self { value })
    }

    fn set(&mut self, high: bool) -> Result<(), FrontEndError> {
        use std::io::{Seek, SeekFrom};
        self.value.seek(SeekFrom::Start(0)).map_err(|_| FrontEndError::Bus)?;
        self.value.write_all(if high { b"1" } else { b"0" }).map_err(|_| FrontEndError::Bus)?;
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
    /// Allow writing/latching the 595 byte, the relays (`docs/dm858-595-map.md`). The latch cannot be read back: its
    /// state is what was last written.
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

/// The die sensor's code by HYCON's temperature calculation (DS-HY3131 12.4): TCode = (TCode2 - TCode1) / 2 of its two
/// outputs - `lo` at SAD1I 10, `hi` at 11 - which takes the sensor's offset out.
pub fn die_tcode(lo: f64, hi: f64) -> f64 {
    (hi - lo) / 2.0
}

/// The die sensor's own offset, kelvin: its code is proportional to the absolute temperature plus this (HYCON: about
/// -3.15 K).
pub const DIE_TOS_K: f64 = -3.15;

/// The gain, codes a kelvin, that reads `tcode` as `celsius`: HYCON's single-point calibration.
pub fn die_gain(tcode: f64, celsius: f64) -> f64 {
    tcode / (celsius + 273.15 + DIE_TOS_K)
}

/// The die's temperature, degrees C, from its code at `gain`.
pub fn die_celsius(tcode: f64, gain: f64) -> f64 {
    tcode / gain - 273.15 - DIE_TOS_K
}

/// The TMP275 is read at most this often: a 12-bit conversion takes it up to 0.3 s, so oftener reads the same one.
const CJ_EVERY: Duration = Duration::from_millis(250);

/// The ramp ranges' charge cycle (`cap.rs`): resting on the discharge row since, or charging on the range's own row -
/// since when, AD1's conversions seen since, the first one taken (its number and result), when INTF was last looked
/// at, and whether a look came so late after the one before that a conversion may have gone unseen.
#[derive(Clone, Copy, Debug)]
enum CapRamp {
    Resting(std::time::Instant),
    Charging { t0: std::time::Instant, seen: u32, first: Option<(u32, i32)>, looked: std::time::Instant, late: bool },
}

/// Capacitance's oscillator ranges: no edge in this long is no oscillation - more capacitance than the range takes
/// (their longest period, 100 uF at its overrange, is about 0.26 s).
const CAP_NO_EDGE: Duration = Duration::from_millis(600);
/// ... and a gate not ended in this long has a cycle too slow for the range: the stock's eight looks 200 ms apart.
const CAP_GATE_LONGEST: Duration = Duration::from_millis(1600);
/// The ramp ranges: AD1's result not come this long after the charge's window - the cycle starts over.
const CAP_RAMP_LATE: Duration = Duration::from_millis(500);
/// ... and looks at INTF further apart than this may miss one of AD1's 25 ms conversions: that charge is not counted.
const CAP_RAMP_LOOK: Duration = Duration::from_millis(20);

/// The meter's front end. A configure computes the row and the relay byte of the function, the concrete range and the
/// rate, and writes them in the stock's order: the HY3131's 26 register pairs (its `ADCInitial`), then the relay byte
/// if it changed (its `m_595Mode`).
pub struct StockFrontEnd<R: Shift595 = Noop595> {
    spi: spidev::SpiDev,
    /// The calibration the decode reads by: the user's edits and the crystal's figure, as the app has them in force.
    cal: super::calibration::InForce,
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
    /// Power: AD3 runs (a power start), or may: the chip keeps its registers over a start of the program, and one that
    /// ended in power left AD3 on. A row of any other function stops it and clears its registers, which few stock rows
    /// write: left on, it moves DC current's zero (docs/components/DCPower.md, The firmware). And the upper chain on X
    /// times Y.
    ad3_on: bool,
    power_xy: bool,
    /// power: the peak hold watches the volts in this update, not the amps
    volts_peaks: bool,
    /// AC current's samples against their mean
    swing: power::Swing,
    /// Debug: a register written wrong at the next switch to the inputs, before the read-back or after it
    /// (`power_fault`).
    power_fault: Option<(u8, u8, bool)>,
    /// The R22 (AD1 timing) the chip last ran with, when HY3131 was actuated.
    last_r22: Option<u8>,
    /// DC volts on 100 mV: the side the comparator's latch is armed for (true: positive peaks), None before the
    /// first conversion of a configuration (peaks_seen)
    cmp_armed: Option<bool>,
    /// AC volts: the input's DC while it drains (`drain.rs`).
    drain: Drain,
    /// The R20 (counter/enable bits) the chip last ran with, when HY3131 was actuated.
    last_r20: Option<u8>,
    /// The counter (`counter.rs`): when its gate was started - frequency's, period's or that of capacitance's
    /// oscillator ranges.
    counter_at: Option<std::time::Instant>,
    /// Frequency and period: the input as the counter and AD2 see it; when the last gate was over; an RMS result came
    /// since the last look; the looks still to skip after a configure.
    input: counter::Input,
    gate_ticks: Option<u64>,
    counted_at: Option<std::time::Instant>,
    rms_new: bool,
    looks_to_skip: u8,
    /// Capacitance (`cap.rs`): where the ramp ranges' charge cycle is, and the stock's guard on their counts.
    cap_ramp: CapRamp,
    cap_history: cap::RampHistory,
    /// The TMP275 beside the jacks, the thermocouples' cold junction (none without TWI4), and its last reading.
    cj_sensor: Option<Tmp275>,
    cj_last: Option<(std::time::Instant, f64)>,
    /// The die sensor's gain, codes a kelvin, set at the run's first probe (`die_gain`).
    die_gain: Option<f64>,
    /// The die-temperature probe running in place of the measurement, if one is, and the temperature the last one
    /// found until it is taken.
    probe: Option<DieProbe>,
    die: Option<f64>,
    settle_until: Option<std::time::Instant>,
    /// Lets each conversion through once (conversion.rs): the loop reads far faster than the chip converts.
    gate: super::conversion::ConversionGate,
    /// The start of the readings' timestamps.
    epoch: std::time::Instant,
    /// Last compute/apply error message.
    pub last_error: Option<String>,
    /// Last decode debug string.
    pub last_debug: Option<String>,
}

impl StockFrontEnd<Noop595> {
    /// Open SPI device and create a front end with 595 actuation disabled (noop).
    pub fn open(
        spi_path: &str,
        policy: ActuationPolicy,
        cal: super::calibration::InForce,
    ) -> Result<Self, FrontEndError> {
        let spi = spidev::SpiDev::open(spi_path)?;
        Ok(Self::with(spi, Noop595::default(), policy, cal))
    }
}

impl StockFrontEnd<Box<dyn Shift595>> {
    /// Open SPI device with a boxed 595 driver.
    pub fn open_boxed(
        spi_path: &str,
        shift: Box<dyn Shift595>,
        policy: ActuationPolicy,
        cal: super::calibration::InForce,
    ) -> Result<Self, FrontEndError> {
        let spi = spidev::SpiDev::open(spi_path)?;
        Ok(Self::with(spi, shift, policy, cal))
    }
}

impl<R: Shift595> StockFrontEnd<R> {
    pub fn with(spi: spidev::SpiDev, shift: R, policy: ActuationPolicy, cal: super::calibration::InForce) -> Self {
        Self {
            spi,
            cal,
            shift,
            policy,
            config: Config {
                function: WireFunction::Dcv,
                range: 2,
                rate: super::frontend::WireRate::Medium,
                sensor: crate::dm858::sensor::SensorType::TcK,
                chop: true,
                dcv_input: Default::default(),
                power_sense: false,
            },
            m595_mode: None,
            last_stock: None,
            patches: Vec::new(),
            patch_595: None,
            patched_from: Vec::new(),
            ad3_on: true,
            power_xy: true,
            volts_peaks: false,
            swing: power::Swing::default(),
            power_fault: None,
            last_r22: None,
            cmp_armed: None,
            drain: Drain::default(),
            last_r20: None,
            counter_at: None,
            input: counter::Input::new(0),
            gate_ticks: None,
            counted_at: None,
            rms_new: false,
            looks_to_skip: 0,
            cap_ramp: CapRamp::Resting(std::time::Instant::now()),
            cap_history: cap::RampHistory::default(),
            cj_sensor: Tmp275::open(),
            cj_last: None,
            die_gain: None,
            probe: None,
            die: None,
            settle_until: None,
            gate: Default::default(),
            epoch: std::time::Instant::now(),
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
            let mut pairs: Vec<(u8, u8)> = (0..26).map(|i| (stock.hy3131[2 * i], stock.hy3131[2 * i + 1])).collect();
            if self.config.function == WireFunction::Acv {
                // Stock ACV captures show stable R10-R13,R15-R1D not present in T52A58.
                // Missing these can leave HY3131 RMS/control in wrong state.
                let defaults: &[(u8, u8)] = &[
                    (0x10, 0x03),
                    (0x11, 0x00),
                    (0x12, 0x00),
                    (0x13, 0xfc),
                    (0x15, 0x00),
                    (0x16, 0x00),
                    (0x17, 0x00),
                    (0x18, 0x00),
                    (0x19, 0x00),
                    (0x1a, 0x00),
                    (0x1b, 0x00),
                    (0x1c, 0x00),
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
            // A row at the R22 the chip already runs does not restart AD1, and its decimation filter goes on with
            // samples of the old divider tap, conversions the settle's wait drops either way. Such a row enables AD1
            // last: it goes out with ENAD1 (R23 bit 7) clear, and R23 is written after the row.
            let r22 = pairs.iter().find(|(r, _)| *r == 0x22).map(|(_, v)| *v);
            let r23 = pairs.iter().find(|(r, _)| *r == 0x23).map(|(_, v)| *v);
            let r20 = pairs.iter().find(|(r, _)| *r == 0x20).map(|(_, v)| *v);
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
                    if p.0 == 0x26 {
                        p.1 &= !enad2;
                    }
                    if p.0 == 0x34 {
                        p.1 &= !enad3;
                    }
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

impl<R: Shift595> StockFrontEnd<R> {
    /// A new gate of the counter (`counter.rs`), as the stock's `RIGOL_ADC_CountReset` starts one: ENCTR off (which
    /// ends a gate still counting, and flags it), CTA's preset in one write, ENCTR on; then INTF read, so that the flag
    /// is the new gate's.
    fn counter_start(&mut self, preset: u32) {
        let Some(r20) = self.last_r20 else { return };
        let [_, mid, high, _] = preset.to_le_bytes();
        let _ = self.spi.write(&[0x20 << 1, r20 & !0x02]);
        thread::sleep(Duration::from_micros(10));
        let _ = self.spi.write(&[counter::CTA << 1, 0x00, mid, high]);
        let _ = self.spi.write(&[0x20 << 1, r20 | 0x02]);
        let mut intf = [0u8; 1];
        let _ = self.spi.read_data(0x1e, &mut intf);
        self.rms_new |= intf[0] & RMSF != 0;
        self.counter_at = Some(std::time::Instant::now());
    }

    /// Where the gate started with `preset` is, and how long ago that was. Its counts are read once INTF's flag is
    /// seen. (Reading INTF clears it; nothing else reads it on the counter's rows.)
    fn counter_gate(&mut self, preset: u32) -> Result<(Gate, Duration), FrontEndError> {
        let u24 = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], 0]);
        let since = self.counter_at.map_or(Duration::ZERO, |t| t.elapsed());
        let mut b = [0u8; 4];
        self.spi.read_data(counter::CTA, &mut b)?;
        self.rms_new |= b[3] & RMSF != 0;
        let gate = match counter::running(preset, u24(&b), b[3]) {
            Some(gate) => gate,
            None => {
                let mut b = [0u8; 10];
                self.spi.read_data(CTSTA, &mut b)?;
                counter::ended(preset, b[0], u24(&b[1..]), u24(&b[4..]), u24(&b[7..]))
            }
        };
        Ok((gate, since))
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
        warn!(
            "power: the switch to the inputs read {}: written again{}",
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

    /// The peak hold of AD2's samples as it stands (PKHMIN, then PKHMAX), cleared for the next: ENPKH off clears it, on
    /// again it holds.
    fn take_peaks(&mut self) -> Result<[u8; 6], FrontEndError> {
        let mut pk = [0u8; 6];
        self.spi.read_data(PKHMIN, &mut pk)?;
        self.hold_peaks(false)?;
        self.hold_peaks(true)?;
        Ok(pk)
    }

    /// The peak hold off, which clears it, or on.
    fn hold_peaks(&mut self, on: bool) -> Result<(), FrontEndError> {
        let r29 = self.last_stock.as_ref().and_then(|s| stock_config::reg_of(&s.hy3131, 0x29));
        let Some(r29) = r29.map(|v| v & !stock_config::ENPKH) else { return Ok(()) };
        self.spi.write(&[0x29 << 1, if on { r29 | stock_config::ENPKH } else { r29 }])
    }

    /// A look at the counters' input, at an RMS result: AD2's peaks since the last one, and the RMS root.
    fn look(&mut self) -> Result<counter::Look, FrontEndError> {
        let mut rms = [0u8; 8];
        self.spi.read_data(0x09, &mut rms[..5])?;
        rms[4] &= 0x1f;
        let (lo, hi) = peak_samples(&self.take_peaks()?);
        Ok(counter::Look { lo, hi, root: (u64::from_le_bytes(rms) as f64).sqrt() })
    }

    /// Frequency and period: a reading for every gate of the counter (`timing::gate_ticks`), `None` while one runs; 0
    /// where the input had no whole cycle for it.
    ///
    /// The comparator's thresholds follow the input (`counter::Input`). The first gate starts with the first look that
    /// is all of the settled input: two results go by before it, one from before the settling's end and one that was
    /// under way then.
    fn read_counter(&mut self) -> Result<Option<RawReading>, FrontEndError> {
        let ticks = self.gate_ticks.unwrap_or(timing::gate_ticks(self.config.rate));
        let (gate, since) = self.counter_gate(counter::preset(ticks))?;
        self.last_error = None;
        let mut look = None;
        if std::mem::take(&mut self.rms_new) {
            look = Some(self.look()?);
            if self.looks_to_skip > 0 {
                self.looks_to_skip -= 1;
                return Ok(None);
            }
        }
        if self.counter_at.is_none() && look.is_none() {
            return Ok(None);
        }
        let gate = if self.counter_at.is_none() { Gate::Void } else { gate };
        if let (Gate::Done(_), None) = (gate, self.gate_ticks) {
            self.counted_at = Some(std::time::Instant::now());
        }
        self.last_debug = Some(format!("freq {gate:?} {}ms", since.as_millis()));
        let Next { start, tell } = self.input.step(gate, since.as_nanos() as u64, timing::ticks_ns(ticks), look);
        if super::trace() && (look.is_some() || start.is_some() || tell.is_some()) {
            debug!("freq {look:?} {gate:?} {}ms start {start:02x?}", since.as_millis());
        }
        if let Some(Start { r21, ticks }) = start {
            if self.patches.iter().all(|p| p.0 != 0x21) {
                self.spi.write(&[0x21 << 1, r21])?;
            }
            self.gate_ticks = ticks;
            self.counter_start(counter::preset(ticks.unwrap_or(timing::gate_ticks(self.config.rate))));
        }
        let Some((count, fit)) = tell else { return Ok(None) };
        let duty_pct = count.and_then(|c| self.input.duty_pct(&c));
        if super::trace() {
            debug!("freq told {:?} {fit:?} duty {duty_pct:.1?}", count.map_or(gate, Gate::Done));
        }
        let value = match count.map(|c| c.hz(timing::counter_clock_hz(self.cal.crystal().0))) {
            Some(hz) if self.config.function == WireFunction::Period => 1.0 / hz,
            hz => hz.unwrap_or(0.0),
        };
        // (since the start of its gate: a count may have waited for a look)
        let waited = self.counted_at.map_or(0, |t| t.elapsed().as_nanos() as u64);
        let took = count.map_or(since.as_nanos() as u64, |c| timing::ticks_ns(c.ticks.into()) + waited);
        Ok(Some(RawReading {
            overload: fit == Fit::Over,
            under: fit == Fit::Under,
            duty_pct,
            aperture_ns: Some(took),
            ..RawReading::from_value(self.config.function, self.config.range, value, 0)
        }))
    }

    /// Capacitance as the stock measures it (`cap.rs`), so that the factory's points (`cali_6_*`) apply as they are:
    /// on the oscillator ranges a reading for every gate the counter ends, on the ramp ranges one for every charge.
    /// `None` while one is being measured.
    fn read_cap(&mut self) -> Result<Option<RawReading>, FrontEndError> {
        if cap::is_ramp(self.config.range) {
            return self.read_cap_ramp();
        }
        let preset = counter::preset(cap::GATE_TICKS);
        let (gate, since) = self.counter_gate(preset)?;
        let dbg = format!("cap {gate:?} {}ms ", since.as_millis());
        match gate {
            Gate::Done(count) => {
                self.counter_start(preset);
                self.cap_decode(cap::osc_count(count.high, count.cycles), dbg)
            }
            Gate::Void => {
                self.counter_start(preset);
                self.last_debug = Some(format!("{dbg}void"));
                Ok(None)
            }
            Gate::Waiting if since > CAP_NO_EDGE => self.cap_overload(dbg, "no edge"),
            Gate::Running if since > CAP_GATE_LONGEST => self.cap_overload(dbg, "gate not ended"),
            _ => {
                self.last_debug = Some(dbg);
                self.last_error = None;
                Ok(None)
            }
        }
    }

    /// The ramp ranges' cycle: rest on the discharge row as long as a charge takes, charge on the range's own row, and
    /// back. AD1's conversions are counted as they come (INTF looked at on every read, oftener than they come): the
    /// first after 100 ms is the ramp's start, the one `cap::ramp_span` conversions later its end - the stock's 200 ms
    /// or 300 ms, timed by the chip whenever the reads come. A charge with a look too late to have seen every
    /// conversion is not counted.
    fn read_cap_ramp(&mut self) -> Result<Option<RawReading>, FrontEndError> {
        let range = self.config.range;
        let window = Duration::from_millis(cap::ramp_window_ms(range));
        let (t0, mut seen, mut first, looked, mut late) = match self.cap_ramp {
            CapRamp::Resting(since) => {
                if since.elapsed() >= window {
                    let row = T52744_EXT.get(range as usize).ok_or(FrontEndError::Invalid)?;
                    self.cap_row(row)?;
                    let mut intf = [0u8; 1];
                    self.spi.read_data(0x1e, &mut intf)?;
                    let now = std::time::Instant::now();
                    self.cap_ramp = CapRamp::Charging { t0: now, seen: 0, first: None, looked: now, late: false };
                }
                return Ok(None);
            }
            CapRamp::Charging { t0, seen, first, looked, late } => (t0, seen, first, looked, late),
        };
        let now = std::time::Instant::now();
        late |= now.duration_since(looked) > CAP_RAMP_LOOK;
        let mut intf = [0u8; 1];
        self.spi.read_data(0x1e, &mut intf)?;
        if intf[0] & 0x04 != 0 {
            seen += 1;
            let v = self.ad1_count()?;
            match first {
                None if t0.elapsed() >= Duration::from_millis(cap::RAMP_FIRST_MS) => first = Some((seen, v)),
                Some((k1, v1)) if seen == k1 + cap::ramp_span(range) => {
                    self.cap_row(&T52710[0])?;
                    self.cap_ramp = CapRamp::Resting(std::time::Instant::now());
                    if late {
                        self.last_debug =
                            Some("cap ramp: a look came late, a conversion may be unseen: not counted".into());
                        return Ok(None);
                    }
                    let count = cap::ramp_count(v1, v);
                    let shown = self.cap_history.push(count);
                    let dbg = format!("cap ramp v1={v1} v2={v} count={count} ");
                    if count == 0 {
                        // past AD1's range before the ramp's end: smaller than the range measures
                        self.last_debug = Some(format!("{dbg}under the range"));
                        self.last_error = None;
                        return Ok(Some(self.cap_reading(0.0, false, true)));
                    }
                    return self.cap_decode(shown, dbg);
                }
                _ => {}
            }
        }
        if t0.elapsed() > window + CAP_RAMP_LATE {
            // AD1 gave too little: the cycle starts over
            self.cap_row(&T52710[0])?;
            self.cap_ramp = CapRamp::Resting(std::time::Instant::now());
            self.last_debug = Some(format!("cap ramp: {seen} AD1 results in {} ms", t0.elapsed().as_millis()));
            return Ok(None);
        }
        self.cap_ramp = CapRamp::Charging { t0, seen, first, looked: now, late };
        Ok(None)
    }

    /// Capacitance's measurement from its start, as at the stock's configure: the oscillator ranges' gate, or the ramp
    /// ranges resting on the discharge row (the row the configure wrote) before their first charge.
    fn cap_start(&mut self) {
        self.cap_history.clear();
        if cap::is_ramp(self.config.range) {
            self.cap_ramp = CapRamp::Resting(std::time::Instant::now());
        } else {
            self.counter_start(counter::preset(cap::GATE_TICKS));
        }
    }

    /// One of the stock's CAP rows (26 register pairs), written as its `ADCInitial` writes it.
    fn cap_row(&mut self, row: &[u8; 52]) -> Result<(), FrontEndError> {
        let pairs: Vec<(u8, u8)> = row.as_chunks::<2>().0.iter().map(|p| (p[0], p[1])).collect();
        self.spi.adc_initial(&pairs)
    }

    /// A count through the range's factory points.
    fn cap_decode(&mut self, count: i64, mut dbg: String) -> Result<Option<RawReading>, FrontEndError> {
        dbg.push_str(&format!("count={count} "));
        let out = decode_cal(self.config, count as f64, &self.cal.user(), &mut dbg);
        self.last_debug = Some(dbg);
        let Some((value, overload)) = out else {
            self.last_error = Some("cap decode needs its cali_6_* curve".into());
            return Err(FrontEndError::Unsupported);
        };
        self.last_error = None;
        Ok(Some(RawReading { count: Some(count as f64), ..self.cap_reading(value, overload, false) }))
    }

    /// More capacitance than the range takes: an overload, and a gate anew.
    fn cap_overload(&mut self, dbg: String, why: &str) -> Result<Option<RawReading>, FrontEndError> {
        if super::trace() {
            debug!("cap OL ({why}, range {})", self.config.range);
        }
        self.counter_start(counter::preset(cap::GATE_TICKS));
        self.last_debug = Some(format!("{dbg}{why}: overload"));
        self.last_error = None;
        Ok(Some(self.cap_reading(f64::INFINITY, true, false)))
    }

    fn cap_reading(&self, value: f64, overload: bool, under: bool) -> RawReading {
        RawReading {
            function: self.config.function,
            range: self.config.range,
            value,
            overload,
            timestamp_ns: 0,
            aperture_ns: None,
            duty_pct: None,
            internal_temp_c: None,
            peaks_over: false,
            peak: None,
            unsteady: false,
            extrapolated: false,
            under,
            count: None,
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
        let tcode = die_tcode(p.lo, mean);
        let gain = match self.die_gain {
            Some(g) => g,
            None => {
                // HYCON's single point: the TMP275's temperature at the run's first probe - the board the chip sits
                // on, the die's own from a cold start (warmer since a start, the die reads low by what it is above the
                // board); 25 C without the TMP275, as HYCON's example takes
                let at = self.cold_junction().unwrap_or(25.0);
                let g = die_gain(tcode, at);
                info!("die sensor gain {g:.2} codes/K, read as {at:.2} C at its first probe");
                self.die_gain = Some(g);
                g
            }
        };
        let die = die_celsius(tcode, gain);
        self.die = Some(die);
        info!("die {die:.3} C, {} ms (lo {:?} hi {:?})", p.started.elapsed().as_millis(), p.lo_codes, p.codes);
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
        // AD1's first conversions on the row mix the sensor in (DC volts' third one after a probe is still 0.2 mV
        // high on 0.5 V): three of the row's conversions, 100 ms at least
        let period = self.last_stock.as_ref().and_then(|s| super::conversion::row_period_ns(&s.hy3131)).unwrap_or(0);
        let wait = (3 * period).clamp(100_000_000, 200_000_000);
        self.settle_until = Some(std::time::Instant::now() + std::time::Duration::from_nanos(wait));
    }

    /// A thermocouple, as the stock measures it: the Sensor row is DC volts' 100 mV row, so AD1's conversion is the EMF
    /// through that range's calibration (`cali_0_0`, the user's points with it), and the cold junction is the TMP275
    /// beside the jacks (`tmp275`). The value is the cold junction plus the EMF's temperature against 0 C, the junction
    /// in `internal_temp_c`: the polled path (`native::polled`) takes the EMF back from them and the core compensates
    /// where it is exact, in the EMF (`sensor::tc_compensated`). Without the TMP275 a reading has no junction and is no
    /// number.
    fn read_sensor(&mut self) -> Result<Option<RawReading>, FrontEndError> {
        let Some((bytes, at)) = self.new_conversion()? else { return Ok(None) };
        let ad = super::frontend::AdRaw { bytes, len: 16 };
        let mut dbg = String::from("sensor ");
        let emf = decode_reading(sensor_as_dcv(self.config), &ad, &self.cal.user(), &mut dbg);
        let cj = self.cold_junction();
        let ty = self.config.sensor;
        let t = match (emf, cj) {
            (Some((v, false)), Some(cj)) => super::sensor::tc_temp(ty, v * 1e3).map(|t| cj + t),
            _ => None,
        };
        self.last_error = cj.is_none().then(|| "no cold junction: the TMP275 on TWI4 does not answer".to_string());
        self.last_debug = Some(format!(
            "{dbg} {ty:?} emf={} cj={} t={}",
            emf.map_or("-".into(), |(v, ov)| format!("{:.5}mV{}", v * 1e3, if ov { " ov" } else { "" })),
            cj.map_or("-".into(), |c| format!("{c:.3}")),
            t.map_or("-".into(), |t| format!("{t:.3}"))
        ));
        Ok(Some(RawReading {
            function: self.config.function,
            range: self.config.range,
            value: t.unwrap_or(f64::NAN),
            overload: t.is_none(),
            timestamp_ns: at,
            aperture_ns: None,
            duty_pct: None,
            internal_temp_c: cj,
            peaks_over: false,
            peak: None,
            unsteady: false,
            extrapolated: false,
            under: false,
            count: None,
        }))
    }

    /// The cold junction's temperature from the TMP275, degrees C: its last reading when younger than [`CJ_EVERY`];
    /// none without the sensor or when it does not answer.
    fn cold_junction(&mut self) -> Option<f64> {
        let now = std::time::Instant::now();
        if let Some((_, t)) = self.cj_last.filter(|(when, _)| now.duration_since(*when) < CJ_EVERY) {
            return Some(t);
        }
        let t = self.cj_sensor.as_mut()?.celsius()?;
        self.cj_last = Some((now, t));
        Some(t)
    }

    /// The acquisition bytes and their time (ns since `epoch`) when they hold a conversion not read before; `None`
    /// while the chip has not finished the next one.
    fn new_conversion(&mut self) -> Result<Option<([u8; 16], u64)>, FrontEndError> {
        let mut bytes = [0u8; 16];
        self.spi.acq_data(&mut bytes)?;
        let now = self.epoch.elapsed().as_nanos() as u64;
        let period =
            self.last_stock.as_ref().and_then(|s| super::conversion::row_period_ns(&s.hy3131)).unwrap_or(100_000_000);
        Ok(self.gate.admit(&bytes, now, period).then_some((bytes, now)))
    }

    /// A DC, ohm, continuity or diode reading from an acquisition block: AD1's count through the calibration.
    fn decode_dc(&mut self, bytes: [u8; 16], at: u64) -> Result<RawReading, FrontEndError> {
        let ad = super::frontend::AdRaw { bytes, len: 16 };
        let mut dbg = format!("ad={:02x?} ", ad.as_slice());
        match decode_reading(self.config, &ad, &self.cal.user(), &mut dbg) {
            Some((value, overload)) => {
                self.last_error = None;
                self.last_debug = Some(dbg);
                let peaks_over = if self.watches_peaks() { self.peaks_seen(value >= 0.0)? } else { false };
                let extrapolated = matches!(self.config.function, WireFunction::Dcv | WireFunction::Dci)
                    && decode_ad1_count_raw(&ad)
                        .is_some_and(|c| beyond_calibration(&self.config, f64::from(c), value, &self.cal.user()));
                Ok(RawReading {
                    function: self.config.function,
                    range: self.config.range,
                    value,
                    overload,
                    timestamp_ns: at,
                    aperture_ns: None,
                    duty_pct: None,
                    internal_temp_c: None,
                    peaks_over,
                    peak: None,
                    unsteady: false,
                    extrapolated,
                    under: false,
                    // (the count every DC decode takes through its points)
                    count: decode_ad1_count_raw(&ad).map(f64::from).filter(|_| value.is_finite()),
                })
            }
            None => {
                self.last_error = Some(format!("HY3131 decode not implemented: {dbg}"));
                self.last_debug = Some(dbg);
                Err(FrontEndError::Unsupported)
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

    /// AC volts and AC current from the RMS converter's mean square, R09-R0D (bytes 9-13 of the block), 37 bits: its
    /// square root, a hundredfold, is the count the factory's points are written in (`cali_1_*`, `cali_3_*`), on every
    /// range of both.
    fn read_acv_rms(&mut self, bytes: [u8; 16], at: u64) -> Result<RawReading, FrontEndError> {
        let ad = super::frontend::AdRaw { bytes, len: 16 };
        let s = ad.as_slice();
        let rms_raw = (s[9] as u64)
            | ((s[10] as u64) << 8)
            | ((s[11] as u64) << 16)
            | ((s[12] as u64) << 24)
            | (((s[13] & 0x1F) as u64) << 32);
        let root = (rms_raw as f64).sqrt();
        // AC volts: without what the input's DC adds while it drains
        let mean = f64::from(decode_lpf_count_raw(&ad).unwrap_or(0));
        let (sq, steady) = match self.config.function {
            WireFunction::Acv => self.drain.take(root, mean, at, timing::ticks_ns(timing::period_ticks(&self.config))),
            _ => (root, true),
        };
        let ad2 = decode_ad2_count_raw(&ad).unwrap_or(0);
        let ad1 = decode_ad1_count_raw(&ad).unwrap_or(0);
        let fs = range::full_scale(self.config.function, self.config.range);
        let m595 = self.m595_mode.map(|v| format!("{v:02x}")).unwrap_or_else(|| "none".into());
        let s595 = self.last_stock.as_ref().map(|s| format!("{:02x}", s.m595)).unwrap_or_else(|| "none".into());
        let mut dbg = format!(
            "ad={:02x?} ad1={ad1} ad2={ad2} rms_raw={rms_raw} sq={sq:.1} m595={m595} s595={s595} ",
            ad.as_slice()
        );

        // the peak hold of AD2's samples since the last result - at the rail, the input clipped. With the input's DC
        // past the range all of them are, a little short of it, and the high-pass filter leaves nothing
        let pk = self.take_peaks()?;
        dbg.push_str(&format!("pk={pk:02x?} "));
        let peaks_over = peaks_at_rail(&pk) || mean.abs() >= power::MEAN_RAIL;
        let peak = (self.config.function == WireFunction::Aci).then(|| {
            let (r, user) = (self.config.range, self.cal.user());
            let scale = super::calibration::aci_amps_per_count(r, model::model(), &user);
            current_peak(mean, self.swing.take(mean, peak_samples(&pk)), scale, r)
        });

        // Map sqrt(RMS) to cali ADC space: 131072 (2^17) is the full scale of the uncalibrated scale only - AD2 runs
        // to its rail on a sine of about 147 % (range::ceiling); the value says when it is over the range
        const SQ_FS: f64 = 131_072.0;
        let mut value = sq / SQ_FS * fs;
        let mut overload = false;
        let file = cal_file_of(&self.config).unwrap_or((self.config.function as u8, self.config.range.max(0) as u8));
        let mut cal_count = None;
        if let Some((pts, path, max_ref)) = load_cal_points(file.0, file.1, &self.cal.user()) {
            // the full scale the file's references are written for: the model's top range for 3 A and 10 A
            let file_fs = cal_full_scale(&self.config, model::model());
            // every range's root fills the same span, and the points are written in a hundred times it
            let scale = 100.0_f64;
            let count = sq * scale;
            dbg.push_str(&format!("cal={path} count={count:.0} scale={scale:.4} "));
            if let Some(refv) = interp_cal(count, &pts) {
                if let Some(v) = ref_to_ohms(file_fs, refv, max_ref) {
                    value = v;
                    cal_count = Some(count);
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
        if super::trace() {
            let peaks = if peaks_over { ", peaks over" } else { "" };
            let drains = if steady { "" } else { ", unsteady" };
            debug!("rms {rms_raw} at {at} ns: {value} mean {mean} {:?}{peaks}{drains}", peak_samples(&pk));
        }
        self.last_error = None;
        self.last_debug = Some(dbg);
        Ok(RawReading {
            function: self.config.function,
            range: self.config.range,
            value,
            overload,
            timestamp_ns: at,
            aperture_ns: None,
            duty_pct: None,
            internal_temp_c: None,
            peaks_over,
            peak,
            unsteady: !steady,
            extrapolated: false,
            under: false,
            count: cal_count.filter(|_| value.is_finite()),
        })
    }
}

/// How long after a configure [`FrontEnd::read`] has no reading, in ms: the converter restarts with the new row, and a
/// read before its first result returns the previous configuration's value (on DC current above 1.2 A autorange walked
/// back down on one, a relay click a range). It is a deadline, not a sleep: nothing waits here. The functions watched
/// by the chip's flags (`native.rs`) take the timing table's settling (`timing::settle`) in its place.
fn settle_ms(rate: WireRate) -> u64 {
    match rate {
        WireRate::Slow => 450,
        WireRate::Medium => 250,
        WireRate::Fast => 150,
    }
}

/// The same for frequency and period, whatever the rate, coming from `was`: 100 ms, which with the RMS result under way
/// then is 107 ms (`read_counter`). From a function that lets DC through, 500 ms for the input's coupling capacitor to
/// charge.
fn counter_settle_ms(was: WireFunction) -> u64 {
    match was {
        WireFunction::Acv | WireFunction::Freq | WireFunction::Period => 100,
        _ => 500,
    }
}

impl<R: Shift595> FrontEnd for StockFrontEnd<R> {
    fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
        if self.probe.take().is_some() {
            // the row goes out whole; the chip runs the probe's AD1 timing, so a row at that one restarts AD1 (apply)
            self.last_r22 = Some(PROBE_R22);
        }
        let was = std::mem::replace(&mut self.config, config);
        self.cmp_armed = None;
        self.drain = Drain::default();
        self.swing = power::Swing::default();
        match self.compute_for(config) {
            Ok(stock) => {
                self.last_stock = Some(stock.clone());
                self.last_error = None;
                self.apply(&stock)?;
                let mut settle = settle_ms(config.rate);
                match config.function {
                    WireFunction::Cap => self.cap_start(),
                    WireFunction::Freq | WireFunction::Period => {
                        let counted = matches!(was.function, WireFunction::Freq | WireFunction::Period);
                        self.input =
                            if counted { self.input.on(config.range) } else { counter::Input::new(config.range) };
                        self.looks_to_skip = 2;
                        self.counter_at = None;
                        settle = counter_settle_ms(was.function);
                    }
                    _ => {}
                }
                info!("configure range={} rate={}", config.range, config.rate as u8);
                self.settle_until = Some(std::time::Instant::now() + std::time::Duration::from_millis(settle));
                self.gate.reset();
                Ok(())
            }
            Err(stock_config::StockError::AutoRangeUnresolved) => {
                // autorange is the core's, which configures concrete ranges: -1 has no row
                self.last_error = Some("autorange unresolved for stock config".into());
                Err(FrontEndError::Invalid)
            }
            Err(e) => {
                self.last_error = Some(e.to_string());
                Err(FrontEndError::Unsupported)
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
        // the chip was not configured: its registers say nothing of the selection
        if !self.policy.hy3131 {
            return Err(FrontEndError::Unsupported);
        }
        if matches!(self.config.function, WireFunction::Acv | WireFunction::Aci) {
            let Some((bytes, at)) = self.new_conversion()? else { return Ok(None) };
            return self.read_acv_rms(bytes, at).map(Some);
        }
        if self.config.function.is_power() {
            // power reads every update through the native watch (read_power)
            return Err(FrontEndError::Unsupported);
        }
        if matches!(self.config.function, WireFunction::Freq | WireFunction::Period) {
            return self.read_counter();
        }
        if self.config.function == WireFunction::Cap {
            return self.read_cap();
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

    /// The die probe on every function but the capacitance ramp ranges, whose charge AD1 measures (a probe would take
    /// AD1 in the middle of one).
    fn start_die_probe(&mut self) -> Result<bool, FrontEndError> {
        if !self.policy.hy3131 {
            return Err(FrontEndError::Unsupported);
        }
        if self.config.function == WireFunction::Cap && cap::is_ramp(self.config.range) {
            return Ok(false);
        }
        if self.probe.is_some() {
            return Ok(true);
        }
        let Some(stock) = self.last_stock.as_ref() else { return Err(FrontEndError::Invalid) };
        let reg = |r: u8| stock.hy3131.as_chunks::<2>().0.iter().find(|p| p[0] == r).map(|p| p[1]);
        let (Some(r22), Some(r23), Some(r25), Some(r28), Some(r33)) =
            (reg(0x22), reg(0x23), reg(0x25), reg(0x28), reg(0x33))
        else {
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
        start.extend([
            (0x23, PROBE_R23 & !0x80),
            (0x22, PROBE_R22),
            (0x25, r25 & !0x30),
            (0x28, PROBE_R28),
            (0x33, (r33 & !0x03) | 0x02),
            (0x23, PROBE_R23),
        ]);
        if let Err(e) = start.iter().try_for_each(|&(r, v)| self.spi.write(&[r << 1, v])) {
            self.end_die_probe(&row);
            return Err(e);
        }
        let first = now + std::time::Duration::from_nanos(super::conversion::conversion_period_ns(PROBE_R22));
        self.probe = Some(DieProbe {
            row,
            phase: 0,
            next: first,
            codes: Vec::new(),
            lo: 0.0,
            lo_codes: Vec::new(),
            started: now,
        });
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
            return Err(FrontEndError::Unsupported);
        }
        self.spi.read_data(addr, out)
    }

    fn power_start(&mut self, agnd: bool) -> Result<(), FrontEndError> {
        if !self.policy.hy3131 || !self.config.function.is_power() {
            return Err(FrontEndError::Unsupported);
        }
        let Some(stock) = self.last_stock.as_ref() else { return Err(FrontEndError::Invalid) };
        let reg = |r: u8| stock.hy3131.as_chunks::<2>().0.iter().find(|p| p[0] == r).map(|p| p[1]);
        let (Some(r23), Some(r26), Some(r33)) = (reg(0x23), reg(0x26), reg(0x33)) else {
            return Err(FrontEndError::Invalid);
        };
        for (r, v) in stock_config::power_start_writes(r23, r26, r33, agnd, true) {
            self.spi.write(&[r << 1, v])?;
        }
        self.ad3_on = true;
        self.power_xy = true;
        self.volts_peaks = false;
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
            return Err(FrontEndError::Unsupported);
        }
        self.power_fault = Some((reg, val, late));
        Ok(())
    }

    fn power_chain(&mut self, xy: bool) -> Result<(), FrontEndError> {
        if !self.ad3_on {
            return Err(FrontEndError::Invalid);
        }
        self.spi.write(&[0x34 << 1, stock_config::power_r34(xy, self.volts_peaks)])?;
        self.power_xy = xy;
        Ok(())
    }

    /// The peaks first, then AD3's side with SDO23 on and AD2's with it off. The peak hold keeps what the registers
    /// show, so it stands still meanwhile, and watches one converter in an update: the amps' - and in AC power, whose
    /// volts reach their peaks in every one, the volts' in every second.
    fn read_power(&mut self) -> Result<PowerBlock, FrontEndError> {
        if !self.ad3_on {
            return Err(FrontEndError::Invalid);
        }
        let mut pk = [0u8; 6];
        self.spi.read_data(PKHMIN, &mut pk)?;
        self.hold_peaks(false)?;
        let volts_peaks = self.volts_peaks;
        let (mut y, mut x) = ([0u8; 8], [0u8; 8]);
        self.spi.write(&[0x34 << 1, stock_config::power_r34(self.power_xy, true)])?;
        self.spi.read_data(0x06, &mut y)?;
        self.spi.write(&[0x34 << 1, stock_config::power_r34(self.power_xy, false)])?;
        self.spi.read_data(0x06, &mut x)?;
        self.volts_peaks = self.config.function == WireFunction::AcPower && !volts_peaks;
        if self.volts_peaks {
            self.spi.write(&[0x34 << 1, stock_config::power_r34(self.power_xy, true)])?;
        }
        self.hold_peaks(true)?;
        // DC power with its volts at the load: AD1's latest count on Sense HI
        let sense = if self.config.function == WireFunction::DcPower && self.config.power_sense {
            let mut d = [0u8; 3];
            self.spi.read_data(0x00, &mut d)?;
            Some(s24(d))
        } else {
            None
        };
        let w19 = |b: &[u8]| s24([b[0], b[1], b[2]]);
        Ok(PowerBlock {
            x: w19(&x[0..3]),
            upper: s40(&x[3..8]),
            y: w19(&y[0..3]),
            yy: s40(&y[3..8]),
            xy: self.power_xy,
            peak: (w19(&pk[0..3]), w19(&pk[3..6])),
            volts_peaks,
            sense,
        })
    }

    fn power_scales(&self) -> Option<PowerScales> {
        if !self.config.function.is_power() {
            return None;
        }
        let m = model::model();
        let range = self.config.range.max(0);
        let user = self.cal.user();
        let cal = super::calibration::power_cal(range, m, &user);
        let drops = stock_config::power_drops_ad2rg(range);
        let amps_per_count = super::calibration::power_amps_per_count(range, m, &user);
        let volts_per_count = super::calibration::power_volts_per_count(range, m, &user);
        Some(PowerScales {
            amps_per_count,
            volts_per_count,
            amps_offset: cal.and_then(|c| c.amps_offset).unwrap_or(0.0),
            volts_offset: cal.and_then(|c| c.volts_offset).unwrap_or(0.0),
            rail: f64::from(AD2_TOP),
            volts_limit: range::POWER_VOLTS,
            amps_noise: range::peak_doubt(range).1,
            sense: (self.config.function == WireFunction::DcPower && self.config.power_sense)
                .then(|| sense_scale(range, m, cal.and_then(|c| c.sense_zero), &user)),
            calibrated: cal.is_some_and(|c| {
                c.amps_offset.is_some()
                    && c.volts_offset.is_some()
                    && c.volts_scale.is_some()
                    && (!drops || c.amps_ratio.is_some())
            }),
        })
    }

    fn decode_block(
        &mut self,
        block: &super::frontend::AdRaw,
        at_ns: u64,
    ) -> Result<Option<RawReading>, FrontEndError> {
        if !self.policy.hy3131 {
            return Err(FrontEndError::Unsupported);
        }
        match self.config.function {
            WireFunction::Acv | WireFunction::Aci => self.read_acv_rms(block.bytes, at_ns).map(Some),
            WireFunction::Dcv
            | WireFunction::Dci
            | WireFunction::Ohm2
            | WireFunction::Ohm4
            | WireFunction::Cont
            | WireFunction::Diode => self.decode_dc(block.bytes, at_ns).map(Some),
            _ => Err(FrontEndError::Unsupported),
        }
    }

    fn apply_raw(&mut self, row: [u8; 52], byte: u8) -> Result<(), FrontEndError> {
        let stock = stock_config::StockConfig { hy3131: row, m595: byte };
        self.last_stock = Some(stock.clone());
        self.apply(&stock)?;
        self.settle_until =
            Some(std::time::Instant::now() + std::time::Duration::from_millis(settle_ms(self.config.rate)));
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
        if reg == 0x20 {
            self.last_r20 = Some(val);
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
        match cal_file_of(&sensor_as_dcv(self.config)) {
            None => 1,
            Some((f, r)) => load_cal_points(f, r, &self.cal.user()).map_or(0, |(pts, _, _)| cal_id(&pts)),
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
        let path = format!("{}/../../kernel/sunxi/caldata/cali_{func}_{range}.cal", env!("CARGO_MANIFEST_DIR"));
        parse_cal_points(&std::fs::read(path).unwrap(), func, range).unwrap()
    }

    /// The acquisition block as the datasheet lays it out: AD1 at R00-R02, the fast converters' register at R03-R05,
    /// the low-pass filter at R06-R08, each a signed 24-bit little-endian word.
    #[test]
    fn the_block_is_read_at_the_datasheets_places() {
        let mut bytes = [0u8; 16];
        bytes[..9].copy_from_slice(&[0x24, 0xa6, 0x08, 0x05, 0x00, 0xd2, 0xe0, 0x01, 0x00]);
        let ad = super::super::frontend::AdRaw { bytes, len: 16 };
        assert_eq!(
            (ad.ad1(), ad.ad2(), ad.lpf()),
            (&[0x24, 0xa6, 0x08][..], &[0x05, 0x00, 0xd2][..], &[0xe0, 0x01, 0x00][..])
        );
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
        let pts: Vec<CalPoint> = [
            (225.0, 0.0),
            (563_168.0, 3.0),
            (1_313_985.0, 7.0),
            (1_877_502.0, 10.0),
            (-562_905.0, -3.0),
            (-1_313_798.0, -7.0),
            (-1_877_297.0, -10.0),
        ]
        .map(|(adc, ref_value)| CalPoint { adc, ref_value })
        .to_vec();
        let read = |range: i8, amps: f64| {
            let count = 225.0 + amps * 187_727.7;
            decode_points_as(
                cfg(WireFunction::Dci, range),
                count,
                &pts,
                full_of(&pts),
                "t",
                &mut String::new(),
                Model::DM858,
            )
            .unwrap()
        };
        for range in [5, 6] {
            let (v, over) = read(range, 1.0);
            assert!((v - 1.0).abs() < 1e-3 && !over, "range {range}: {v} A for 1 A");
        }
        assert!(read(5, 4.0).1, "4 A is over the 3 A range");
        assert!(!read(6, 4.0).1, "but not the 10 A one");
        // a DM858E's cali_2_5 (the repository's): the fine row calibrated to 3 A, its 3 A range reads it as written
        let file =
            std::fs::read(format!("{}/../../kernel/sunxi/caldata/cali_2_5.cal", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let e = parse_cal_points(&file, 2, 5).unwrap();
        let one = e.iter().find(|p| p.ref_value == 1.0).unwrap().adc;
        let (v, _) =
            decode_points_as(cfg(WireFunction::Dci, 5), one, &e, full_of(&e), "t", &mut String::new(), Model::DM858E)
                .unwrap();
        assert!((v - 1.0).abs() < 1e-9, "{v}");
    }

    /// The die sensor by HYCON's calculation: the two outputs' half difference; one known temperature gives the gain,
    /// and the code follows the absolute temperature less 3.15 K from there - codes measured on a meter (TCode 335 168)
    /// taken as 25 C read 25 C, a kelvin more is the gain's codes more.
    #[test]
    fn the_die_sensor_reads_by_hycons_calculation() {
        let tcode = die_tcode(-328_080.0, 342_256.0);
        assert_eq!(tcode, 335_168.0);
        let g = die_gain(tcode, 25.0);
        assert!((g - 335_168.0 / 295.0).abs() < 1e-9, "{g}");
        assert!((die_celsius(tcode, g) - 25.0).abs() < 1e-9);
        assert!((die_celsius(tcode + g, g) - 26.0).abs() < 1e-9);
        // proportional to the absolute temperature plus the offset: 25 C is 295 K of it, twice the code 590 K
        assert!((die_celsius(2.0 * tcode, g) - (590.0 - 273.15 + 3.15)).abs() < 1e-9);
    }

    /// A thermocouple's conversion decodes as DC volts' 100 mV range; the other functions as they are.
    #[test]
    fn a_thermocouple_reads_by_the_100_mv_calibration() {
        let tc = cfg(WireFunction::Sensor, 0);
        assert_eq!((sensor_as_dcv(tc).function, sensor_as_dcv(tc).range), (WireFunction::Dcv, 0));
        assert_eq!(cal_file_of(&sensor_as_dcv(tc)), Some((0, 0)));
        assert_eq!(sensor_as_dcv(cfg(WireFunction::Ohm2, 3)), cfg(WireFunction::Ohm2, 3));
    }

    /// A point of the user's past full scale (130 mV on 100 mV) adds a segment and rescales nothing: the factory's
    /// largest reference stays the range's full scale.
    #[test]
    fn a_users_point_past_full_scale_rescales_nothing() {
        use super::model::Model;
        let factory = cal_fixture(0, 0);
        let hundred = factory.iter().find(|p| p.ref_value == 100.0).unwrap().adc;
        let mut pts = factory.clone();
        pts.push(CalPoint { adc: 7_621_412.0, ref_value: 130.0021 });
        let read = |count| {
            decode_points_as(
                cfg(WireFunction::Dcv, 0),
                count,
                &pts,
                full_of(&factory),
                "t",
                &mut String::new(),
                Model::DM858,
            )
            .unwrap()
            .0
        };
        assert!(
            (read(hundred) - 0.1).abs() < 1e-12,
            "the factory's 100 mV point still reads 100 mV: {}",
            read(hundred)
        );
        assert!((read(7_621_412.0) - 0.130_002_1).abs() < 1e-12, "the user's reads as its reference");
        assert!(read(6_744_565.0) > 0.115 && read(6_744_565.0) < 0.116, "between them: on the new segment");
        // below the factory's top point every reading is as it was, to the last bit
        let factory_only = |count| {
            decode_points_as(
                cfg(WireFunction::Dcv, 0),
                count,
                &factory,
                full_of(&factory),
                "t",
                &mut String::new(),
                Model::DM858,
            )
            .unwrap()
            .0
        };
        for count in [2_900_000.0, -1_000_000.0, 18_382.0, 5_000_000.0] {
            assert_eq!(read(count).to_bits(), factory_only(count).to_bits(), "{count}");
        }
    }

    fn cfg(function: WireFunction, range: i8) -> Config {
        Config {
            function,
            range,
            rate: WireRate::Medium,
            sensor: super::super::sensor::SensorType::TcK,
            chop: true,
            dcv_input: Default::default(),
            power_sense: false,
        }
    }

    #[test]
    fn the_unit_s_calibration_files_parse() {
        let pts = cal_fixture(4, 0);
        assert_eq!(pts.len(), 4);
        let top = pts.iter().find(|p| p.ref_value == 100.0).unwrap();
        let mut dbg = String::new();
        let (v, ol) = decode_points(cfg(WireFunction::Ohm2, 0), top.adc, &pts, "fixture", &mut dbg).unwrap();
        assert!((v - 100.0).abs() < 1e-9 && !ol, "the 100 ohm point reads 100 ohm: {v}");
        let file = std::fs::read(format!("{}/../../kernel/sunxi/caldata/cali_4_0.cal", env!("CARGO_MANIFEST_DIR")));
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

    /// Only past the overrange is a reading beyond the calibration: 10 V's top point at 10.0007 V and the 1 A range at
    /// 1.103 A are within the data sheet's 120 %; the 1 V range set by hand at 1.3 V is not.
    #[test]
    fn only_past_the_overrange_is_beyond_the_calibration() {
        assert!(!past_overrange(&cfg(WireFunction::Dcv, 2), 10.0007));
        assert!(!past_overrange(&cfg(WireFunction::Dci, 4), 1.103));
        assert!(!past_overrange(&cfg(WireFunction::Dcv, 1), -1.19));
        assert!(past_overrange(&cfg(WireFunction::Dcv, 1), 1.3));
        assert!(past_overrange(&cfg(WireFunction::Dcv, 0), -0.13), "100 mV past its 120 mV");
    }

    /// The top ohm range measures with a tenth of the 10 MOhm range's test current, so an ohm is a tenth of the counts
    /// there: its file's largest reference is 100 MOhm.
    #[test]
    fn the_top_ohm_range_s_file_runs_to_100_megohms() {
        for (func, f) in [(4, WireFunction::Ohm2), (5, WireFunction::Ohm4)] {
            let counts_an_ohm = |range: u8| {
                let pts = cal_fixture(func, range);
                let full = full_of(&pts);
                let top = pts.iter().find(|p| p.ref_value == full).unwrap();
                top.adc / ref_to_ohms(cal_full_scale(&cfg(f, range as i8), model::Model::DM858), full, full).unwrap()
            };
            let ratio = counts_an_ohm(5) / counts_an_ohm(6);
            assert!((9.5..10.5).contains(&ratio), "{f:?}: {ratio}");
        }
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
    fn dc_current_decodes_the_raw_ad1_count() {
        // no cali files on the host: the fallback linear scale; the count is raw (as DCV), not shifted
        let mut bytes = [0u8; 16];
        bytes[..3].copy_from_slice(&1000i32.to_le_bytes()[..3]);
        let ad = AdRaw { bytes, len: 16 };
        let cfg = Config {
            function: WireFunction::Dci,
            range: 0,
            rate: WireRate::Medium,
            sensor: crate::dm858::sensor::SensorType::TcK,
            chop: true,
            dcv_input: Default::default(),
            power_sense: false,
        };
        let (v, ov) = decode_reading(cfg, &ad, &UserCal::default(), &mut String::new()).unwrap();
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
        let cfg = Config {
            function: WireFunction::Dcv,
            range: 1,
            rate: WireRate::Medium,
            sensor: crate::dm858::sensor::SensorType::TcK,
            chop: true,
            dcv_input: Default::default(),
            power_sense: false,
        };
        for (count, sign) in [(0x7f_fff0i32, 1.0), (-0x7f_fff0, -1.0)] {
            let mut bytes = [0u8; 16];
            bytes[..3].copy_from_slice(&count.to_le_bytes()[..3]);
            let (v, ov) =
                decode_reading(cfg, &AdRaw { bytes, len: 16 }, &UserCal::default(), &mut String::new()).unwrap();
            assert!(ov && v.is_infinite() && v.signum() == sign, "{count}: {v}");
        }
    }
}
