// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The calibration a reading is decoded by: the factory's points of each function and range - the stock's files
//! `cali_{function}_{range}.cal`, read once - and the user's own points, in the place of the factory's or beside them,
//! kept in a file of their own (the factory's files are never written). With the user's switched on, a range reads by
//! the factory's points with the user's in them. Its scale stays the factory's: the file's largest reference is the
//! range's full scale, so a point past it (130 mV on 100 mV) adds a segment and rescales nothing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use super::frontend::WireFunction;
use super::model::Model;
use super::timing::SYSCLK_HZ;

/// A point: the converter's count, and the reference it reads as - in the range's own unit (mV on 100 mV, kOhm on
/// 1 kOhm), the factory file's largest at the range's full scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub count: f64,
    pub reference: f64,
}

/// How a point of the user's came about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// The guided step: the reference on the input, the mean of readings.
    Measured,
    /// Typed by hand: its reference or its count (from a certificate).
    Typed,
}

impl How {
    pub const fn word(self) -> &'static str {
        match self {
            Self::Measured => "measured",
            Self::Typed => "typed",
        }
    }
}

/// A point of the user's in a function's and range's file: in the place of the factory's point `over` (its index in
/// the file), or beside them; when it was made, in seconds since 1970.
#[derive(Clone, Debug, PartialEq)]
pub struct UserPoint {
    pub function: u8,
    pub range: u8,
    pub over: Option<u8>,
    pub point: Point,
    pub how: How,
    pub when: u64,
}

/// The user's calibration: whether the meter reads by it, the uncertainty of the user's reference (% of its value,
/// asked once, at the first point), and the points.
#[derive(Clone, Debug, PartialEq)]
pub struct UserCal {
    pub on: bool,
    pub uncertainty: Option<f64>,
    pub points: Vec<UserPoint>,
}

impl Default for UserCal {
    fn default() -> Self {
        Self { on: true, uncertainty: None, points: Vec::new() }
    }
}

impl UserCal {
    /// The user's points of a function's and range's file.
    pub fn of(&self, function: u8, range: u8) -> impl Iterator<Item = &UserPoint> {
        self.points.iter().filter(move |p| p.function == function && p.range == range)
    }

    /// From its file: a line `on yes`/`on no`, `uncertainty 0.002` (%), and a line a point - `point` function range
    /// over count reference how when, the over a factory point's index or `-`. Lines it does not know are left out.
    pub fn parse(text: &str) -> Self {
        let mut cal = Self::default();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let w: Vec<&str> = line.split_whitespace().collect();
            match w.as_slice() {
                ["on", v] => cal.on = *v == "yes",
                ["uncertainty", v] => cal.uncertainty = v.parse().ok().filter(|u: &f64| u.is_finite() && *u >= 0.0),
                ["point", f, r, over, count, reference, how, when] => {
                    let point = (|| {
                        Some(UserPoint {
                            function: f.parse().ok()?,
                            range: r.parse().ok()?,
                            over: if *over == "-" { None } else { Some(over.parse().ok()?) },
                            point: Point { count: count.parse().ok().filter(|c: &f64| c.is_finite())?, reference: reference.parse().ok().filter(|v: &f64| v.is_finite())? },
                            how: if *how == "typed" { How::Typed } else { How::Measured },
                            when: when.parse().unwrap_or(0),
                        })
                    })();
                    cal.points.extend(point);
                }
                _ => {}
            }
        }
        cal
    }

    /// As its file holds it ([`UserCal::parse`]).
    pub fn text(&self) -> String {
        let mut out = String::from("# The user's calibration (OpenDM858): points over the factory's, which are never written.\n");
        out.push_str(&format!("on {}\n", if self.on { "yes" } else { "no" }));
        if let Some(u) = self.uncertainty {
            out.push_str(&format!("uncertainty {u}\n"));
        }
        for p in &self.points {
            let over = p.over.map_or("-".to_string(), |i| i.to_string());
            out.push_str(&format!("point {} {} {over} {} {} {} {}\n", p.function, p.range, p.point.count, p.point.reference, p.how.word(), p.when));
        }
        out
    }
}

/// The factory's points with the user's: each of the user's in the place of the one it is over, the others added.
pub fn merge(factory: &[Point], user: &[&UserPoint]) -> Vec<Point> {
    let mut out: Vec<Point> =
        factory.iter().enumerate().map(|(i, p)| user.iter().find(|u| u.over == Some(i as u8)).map_or(*p, |u| u.point)).collect();
    out.extend(user.iter().filter(|u| u.over.is_none_or(|i| usize::from(i) >= factory.len())).map(|u| u.point));
    out
}

/// The points of a calibration file for `function` and `range`: records of 24 bytes (u32 function, u32 range, f64
/// count, f64 reference, little-endian); `None` with fewer than two.
pub fn parse(b: &[u8], function: u8, range: u8) -> Option<Vec<Point>> {
    let mut pts = Vec::new();
    for rec in b.as_chunks::<24>().0 {
        let u32_at = |o: usize| u32::from_le_bytes([rec[o], rec[o + 1], rec[o + 2], rec[o + 3]]);
        let f64_at = |o: usize| f64::from_le_bytes(rec[o..o + 8].try_into().unwrap_or([0; 8]));
        let (count, reference) = (f64_at(8), f64_at(16));
        if u32_at(0) == u32::from(function) && u32_at(4) == u32::from(range) && count.is_finite() && reference.is_finite() {
            pts.push(Point { count, reference });
        }
    }
    (pts.len() >= 2).then_some(pts)
}

/// Where the factory's files are looked for, first to last, after a folder the app may name ([`set_dir`]): ours (the
/// unit's own files, copied from the stock's partition at boot - they are unique to each meter, so nothing baked into
/// the image is trusted), then the stock's.
const BASES: [&str; 5] = ["/data/opendm858/cal", "/rigol/data", "/mnt/stock/rigol/data", "/data", "/cal"];

static DIR: OnceLock<PathBuf> = OnceLock::new();

/// A folder searched first for the factory's files: the scripts' and the tests' copy (the repository's
/// `kernel/sunxi/caldata`). Once: the files are read once.
pub fn set_dir(dir: impl Into<PathBuf>) {
    let _ = DIR.set(dir.into());
}

fn bases() -> impl Iterator<Item = PathBuf> {
    DIR.get().cloned().into_iter().chain(BASES.iter().map(PathBuf::from))
}

/// The factory's points of a function's and range's file, and the file's path; none for a missing file or one with
/// fewer than two. Read once: the decode asks hundreds of times a second, and the files do not change while the app
/// runs.
pub fn factory(function: u8, range: u8) -> Option<(Vec<Point>, String)> {
    type Cache = HashMap<(u8, u8), Option<(Vec<Point>, String)>>;
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&(function, range)) {
        return hit.clone();
    }
    let name = format!("cali_{function}_{range}.cal");
    let loaded = bases().find_map(|base| {
        let p = base.join(&name);
        let b = std::fs::read(&p).ok()?;
        parse(&b, function, range).map(|pts| (pts, p.to_string_lossy().into_owned()))
    });
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert((function, range), loaded.clone());
    loaded
}

/// The factory's file for frequency. The stock counts a frequency as the counter's whole cycles over its gate's ticks
/// times [`FREQ_COUNT_SCALE`] (`CDataManage::DM_FreqData`: CTB x 9 000 000 000 / (CTA + 4 194 304), the gate from
/// preset C00000h) and turns the count into hertz along these points, which the factory took against reference
/// frequencies from 20 Hz to 100 kHz. The counter's cycles over ticks are the frequency over the crystal's, so the
/// points hold the crystal as the factory measured it.
pub const FREQ_FILE: (u8, u8) = (10, 0);

/// The stock's frequency count over the counter's cycles a tick: a count is CTB / ticks x this, a frequency CTB / ticks
/// x the crystal's.
pub const FREQ_COUNT_SCALE: f64 = 9e9;

/// Crystals are made to some tens of ppm: a figure this far from the nominal, ppb, is a file read wrong.
const CRYSTAL_SANE_PPB: f64 = 99_000.0;

/// How far the HY3131's crystal ran from its nominal 4.9152 MHz when the factory calibrated frequency, ppb (positive:
/// fast); none for a meter without the file ([`FREQ_FILE`]).
pub fn factory_crystal_ppb() -> Option<i64> {
    crystal_ppb_of(&factory(FREQ_FILE.0, FREQ_FILE.1)?.0)
}

/// The crystal frequency points give, as ppb off the nominal: each point says [`FREQ_COUNT_SCALE`] x reference / count;
/// their line through zero, least squares, weighs each by its count squared - the high frequencies, whose counts
/// resolve to a hundredth of a ppm, against the 20 Hz point's 27 ppm a count. None without a point to go by, or for one
/// no crystal reads as.
fn crystal_ppb_of(points: &[Point]) -> Option<i64> {
    let (rc, cc) = points
        .iter()
        .filter(|p| p.count > 0.0 && p.reference > 0.0)
        .fold((0.0, 0.0), |(rc, cc), p| (rc + p.reference * p.count, cc + p.count * p.count));
    if cc <= 0.0 {
        return None;
    }
    let ppb = (FREQ_COUNT_SCALE * rc / cc / SYSCLK_HZ as f64 - 1.0) * 1e9;
    (ppb.abs() < CRYSTAL_SANE_PPB).then(|| ppb.round() as i64)
}

/// The factory's files as the folder they come from holds them (`cali*`: the points and the stock's own records of
/// its calibration), for the export to copy as they are; none where there is no such folder.
pub fn factory_files() -> Vec<PathBuf> {
    let Some(dir) = bases().find(|b| b.join("cali_0_0.cal").is_file()) else { return Vec::new() };
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("cali")))
        .collect();
    files.sort();
    files
}

static USER: RwLock<Option<Arc<UserCal>>> = RwLock::new(None);

/// The user's calibration from now on (the app's, read from its file and changed in the settings).
pub fn set_user(cal: UserCal) {
    *USER.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(cal));
}

/// The user's calibration as the meter reads by it now.
pub fn user() -> Arc<UserCal> {
    USER.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// The points a function's and range's file reads by now, its path, the factory's largest reference (the range's full
/// scale in the file's unit, which maps a reference to the reading), and whether any of the points is the user's.
#[derive(Clone, Debug, PartialEq)]
pub struct InUse {
    pub points: Vec<Point>,
    pub path: String,
    pub full: f64,
    pub mine: bool,
}

/// The points `function`'s and `range`'s file reads by: the factory's, with the user's in them while those are on.
pub fn in_use(function: u8, range: u8) -> Option<InUse> {
    in_use_by(function, range, &user())
}

/// [`in_use`] by the user's calibration `cal`.
pub fn in_use_by(function: u8, range: u8, cal: &UserCal) -> Option<InUse> {
    let (factory, path) = factory(function, range)?;
    let full = factory.iter().map(|p| p.reference.abs()).fold(0.0, f64::max);
    let mine: Vec<&UserPoint> = if cal.on { cal.of(function, range).collect() } else { Vec::new() };
    let points = if mine.is_empty() { factory } else { merge(&factory, &mine) };
    Some(InUse { points, path, full, mine: !mine.is_empty() })
}

/// The file a configuration reads by: none for those decoded without one (frequency and period are counts against the
/// crystal - whose figure the factory's frequency file gives, [`factory_crystal_ppb`]; the sensor's constants are
/// provisional). The two top current ranges, 3 A and 10 A, share the stock's top
/// file, index 5 - neither model has a sixth: the DM858E's is its 3 A calibration (the fine row), the DM858's its
/// 10 A one (the coarse row).
pub fn file_of(function: WireFunction, range: i8) -> Option<(u8, u8)> {
    match function {
        // power reads AC current's file for its amps and the user's power points (power_cal) for the rest
        WireFunction::Freq | WireFunction::Period | WireFunction::Sensor | WireFunction::DcPower | WireFunction::AcPower => None,
        WireFunction::Cont | WireFunction::Diode => Some((function as u8, 0)),
        f @ (WireFunction::Dci | WireFunction::Aci) if range >= 5 => Some((f as u8, 5)),
        f => Some((f as u8, range.max(0) as u8)),
    }
}

/// The full scale a configuration's file writes its references for: its range's, but the top current file's is the
/// model's top range - 10 A on the DM858, 3 A on the DM858E - for whichever of the two ranges reads through it.
pub fn file_full_scale(function: WireFunction, range: i8, m: Model) -> f64 {
    match function {
        WireFunction::Cont => 1000.0,
        WireFunction::Diode => 2.0,
        f @ (WireFunction::Dci | WireFunction::Aci) if range >= 5 => super::range::full_scale(f, m.top_current() as i8),
        f => super::range::full_scale(f, range),
    }
}

/// `y` at `x` on the straight lines through points `(x, y)`: the two `x` lies between, or past the outermost the line
/// through the outer two carried on - the decode's rule.
fn along(mut pts: Vec<(f64, f64)>, x: f64) -> Option<f64> {
    if pts.len() < 2 || !x.is_finite() {
        return None;
    }
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let i = pts.windows(2).position(|w| x <= w[1].0).unwrap_or(pts.len() - 2);
    let (a, b) = (pts[i], pts[i + 1]);
    if (b.0 - a.0).abs() < f64::EPSILON {
        return Some(a.1);
    }
    Some(a.1 + (x - a.0) / (b.0 - a.0) * (b.1 - a.1))
}

/// What a count reads as on `points`, in the file's unit.
pub fn reference_at(points: &[Point], count: f64) -> Option<f64> {
    along(points.iter().map(|p| (p.count, p.reference)).collect(), count)
}

/// The count `points` read as `reference`: the same lines the other way.
pub fn count_at(points: &[Point], reference: f64) -> Option<f64> {
    along(points.iter().map(|p| (p.reference, p.count)).collect(), reference)
}

/// The count a reading of `value` (the function's plain unit) is on `function`'s `range` by the points the user's
/// calibration `cal` puts in use: the decode the other way - the reading back to the file's unit, then along the
/// lines. The guided step makes a point of the mean of readings so.
pub fn count_for(function: WireFunction, range: i8, value: f64, m: Model, cal: &UserCal) -> Option<f64> {
    let (f, r) = file_of(function, range)?;
    let u = in_use_by(f, r, cal)?;
    count_at(&u.points, value * u.full / file_full_scale(function, range, m))
}

/// What the factory's points alone read a count as on `function`'s `range`, in the function's plain unit.
pub fn factory_reads(function: WireFunction, range: i8, count: f64, m: Model) -> Option<f64> {
    let (f, r) = file_of(function, range)?;
    let (pts, _) = factory(f, r)?;
    let full = pts.iter().map(|p| p.reference.abs()).fold(0.0, f64::max);
    Some(reference_at(&pts, count)? * file_full_scale(function, range, m) / full)
}

/// Power's points in the user's calibration, under a function number no stock file has: per amps range the true zero
/// against the converter's own (a point at reference 0, the count the amplifier on AGND reads less than its input
/// open), and on places of their own the same for the volts, the volts' scale (a count over the converter's zero and
/// the volts it is: the scale runs from the volts' true zero to it, so a zero taken later moves it along) and AD2's
/// reference ratio where power runs that reference at 1 (`power_amps_ratio_point`).
pub const POWER_FILE: u8 = 12;
pub const POWER_AMPS_RATIO: u8 = 13;
pub const POWER_VOLTS_SCALE: u8 = 14;
pub const POWER_VOLTS_ZERO: u8 = 15;
/// DC power with its volts at the load: AD1's count on Sense LO with no current, the power converters running.
pub const POWER_SENSE_ZERO: u8 = 16;

/// Power's scales and zeros for an amps range as the calibrations give them: the amps a count by AC current's file
/// for the range (its points' slope through the origin; that file's counts are the RMS converter's root times 100),
/// the user's power points. `None` without AC current's file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PowerCal {
    pub amps_per_count: f64,
    /// counts: the true zero less the AGND zero
    pub amps_offset: Option<f64>,
    pub volts_offset: Option<f64>,
    /// a count (from the volts' true zero) and the volts it read
    pub volts_scale: Option<(f64, f64)>,
    /// AD2's reference ratio, the unit's own: its counts at a third of the reference for one at the full reference
    pub amps_ratio: Option<f64>,
    /// DC power with its volts at the load: AD1's count on Sense LO with no current
    pub sense_zero: Option<f64>,
}

pub fn power_cal(range: i8, m: Model, cal: &UserCal) -> Option<PowerCal> {
    let (f, r) = file_of(WireFunction::Aci, range)?;
    let u = in_use_by(f, r, cal)?;
    let (cr, rr) = u.points.iter().filter(|p| p.reference > 0.0).fold((0.0, 0.0), |(a, b), p| (a + p.count * p.reference, b + p.reference * p.reference));
    if cr <= 0.0 || rr <= 0.0 || u.full <= 0.0 {
        return None;
    }
    let slope = cr / rr;
    let amps_per_count = 100.0 * file_full_scale(WireFunction::Aci, range, m) / (u.full * slope);
    let mine = |r: u8| power_point(cal, r);
    Some(PowerCal {
        amps_per_count,
        amps_offset: mine(range.max(0) as u8).map(|p| p.count),
        volts_offset: mine(POWER_VOLTS_ZERO).map(|p| p.count),
        volts_scale: power_volts_scale(cal),
        amps_ratio: power_amps_ratio(cal),
        sense_zero: mine(POWER_SENSE_ZERO).map(|p| p.count),
    })
}

/// A power point of the user's, while the user's calibration is on: the newest at `place`.
pub fn power_point(cal: &UserCal, place: u8) -> Option<Point> {
    if cal.on {
        cal.of(POWER_FILE, place).last().map(|p| p.point)
    } else {
        None
    }
}

/// The volts' scale by the user's points: a count from the volts' true zero - the scale's point over the converter's
/// zero, less the volts' zero where it is taken - and the volts it is.
pub fn power_volts_scale(cal: &UserCal) -> Option<(f64, f64)> {
    let zero = power_point(cal, POWER_VOLTS_ZERO).map_or(0.0, |p| p.count);
    power_point(cal, POWER_VOLTS_SCALE)
        .map(|p| (p.count - zero, p.reference))
        .filter(|(count, volts)| *count != 0.0 && volts.is_finite())
}

/// Power's volts without the unit's own scale: counts a volt on the 10 kOhm tap, nominal (measured on one meter against
/// AD1: 12446 at AD3's input gain 2, so half that at its 1).
pub const POWER_VOLTS_COUNTS: f64 = 6_223.0;

/// Power's amps a count on `range`, as the stock front end reads them: AC current's scale for the range - its
/// calibration's, else its nominal 100 000 counts at full scale - and from 1 A up, where power runs AD2's reference at
/// 1 and AC current's row a third, times the reference's ratio: the unit's own, else the datasheet's.
pub fn power_amps_per_count(range: i8, m: Model, cal: &UserCal) -> f64 {
    let pc = power_cal(range, m, cal);
    let ratio = if super::stock_config::power_drops_ad2rg(range) {
        pc.and_then(|c| c.amps_ratio).unwrap_or(super::stock_config::AD2_REF_RATIO)
    } else {
        1.0
    };
    ratio * pc.map_or(super::range::full_scale(WireFunction::Aci, range) / 100_000.0, |c| c.amps_per_count)
}

/// Power's volts a count, as the stock front end reads them: the unit's own scale, else [`POWER_VOLTS_COUNTS`].
pub fn power_volts_per_count(range: i8, m: Model, cal: &UserCal) -> f64 {
    power_cal(range, m, cal).and_then(|c| c.volts_scale).map_or(1.0 / POWER_VOLTS_COUNTS, |(count, v)| v / count)
}

/// AD2's reference ratio by the user's point (`power_amps_ratio_point`): the amps over the amps by AC current's scale.
pub fn power_amps_ratio(cal: &UserCal) -> Option<f64> {
    let p = power_point(cal, POWER_AMPS_RATIO)?;
    (p.count != 0.0 && p.reference.is_finite()).then(|| p.reference / p.count)
}

/// The point that gives AD2's reference ratio, taken where power runs that reference at 1 with `amps` flowing (as DC
/// current reads them): `over`, the counts over the range's true zero, times `amps_per_count`, AC current's scale at
/// a third of the reference, against `amps` - the ratio is the second over the first. Refused under a tenth of the
/// range's `full_scale`, and for a ratio outside 2.7 to 3.3 (the datasheet's 3): a wrong value, or the zero not taken.
pub fn power_amps_ratio_point(over: f64, amps_per_count: f64, amps: f64, full_scale: f64) -> Result<Point, String> {
    if amps.is_nan() || amps.abs() < full_scale / 10.0 {
        return Err(format!("Run at least {} A through the current jack", full_scale / 10.0));
    }
    let nominal = over * amps_per_count;
    let ratio = amps / nominal;
    if !(2.7..=3.3).contains(&ratio) {
        return Err(format!("That makes AD2's reference ratio {ratio:.4}, not near 3: is the range's zero taken?"));
    }
    Ok(Point { count: nominal, reference: amps })
}

/// The user's calibration file beside the app's settings (`state.txt` -> `calibration.txt`).
pub fn user_file_beside(state: &Path) -> PathBuf {
    state.with_file_name("calibration.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AD2's reference ratio from 1 A up: a point of the amps by AC current's scale and the amps they are - the unit
    /// measured, 2.0042 A on 3 A over 6778.8 counts less a zero of 202.0 at AC current's 0.1001 mA a count - read back
    /// as their ratio; under a tenth of the range, or a ratio far from 3, it is refused.
    #[test]
    fn power_takes_ad2_s_reference_ratio_from_its_point() {
        let (over, per) = (6778.8 - 202.0, 1.001e-4);
        let p = power_amps_ratio_point(over, per, 2.0042, 3.0).unwrap();
        let point = UserPoint { function: POWER_FILE, range: POWER_AMPS_RATIO, point: p, ..up(None, 0.0, 0.0) };
        let mut cal = UserCal { points: vec![point], ..UserCal::default() };
        let ratio = power_amps_ratio(&cal).unwrap();
        assert!((ratio - 2.0042 / (over * per)).abs() < 1e-12 && (3.0..3.1).contains(&ratio), "{ratio}");
        cal.on = false;
        assert_eq!(power_amps_ratio(&cal), None, "the user's calibration off");
        assert_eq!(power_amps_ratio(&UserCal::default()), None, "no point");
        assert!(power_amps_ratio_point(1000.0, per, 0.29, 3.0).is_err(), "under a tenth of the range");
        assert!(power_amps_ratio_point(over * 3.0, per, 2.0042, 3.0).is_err(), "near 1: the old scale's counts");
    }

    /// The volts' scale is a point over the converter's zero: alone it is the scale as it stands, and a volts' zero
    /// taken later moves it along - the count from the true zero to the volts it was measured at.
    #[test]
    fn power_s_volts_scale_runs_from_the_volts_zero() {
        let pt = |place, count, reference| UserPoint {
            function: POWER_FILE,
            range: place,
            point: Point { count, reference },
            ..up(None, 0.0, 0.0)
        };
        let mut cal = UserCal { points: vec![pt(POWER_VOLTS_SCALE, 62_470.0, 10.0)], ..UserCal::default() };
        assert_eq!(power_volts_scale(&cal), Some((62_470.0, 10.0)));
        cal.points.push(pt(POWER_VOLTS_ZERO, 240.0, 0.0));
        assert_eq!(power_volts_scale(&cal), Some((62_230.0, 10.0)), "from the zero");
        cal.on = false;
        assert_eq!(power_volts_scale(&cal), None, "the user's calibration off");
        let flat =
            UserCal { points: vec![pt(POWER_VOLTS_SCALE, 240.0, 10.0), pt(POWER_VOLTS_ZERO, 240.0, 0.0)], ..cal };
        assert_eq!(power_volts_scale(&UserCal { on: true, ..flat }), None, "a scale at its own zero is none");
    }

    fn up(over: Option<u8>, count: f64, reference: f64) -> UserPoint {
        UserPoint { function: 0, range: 0, over, point: Point { count, reference }, how: How::Measured, when: 1 }
    }

    /// The frequency file's points give the crystal they were counted with: points as the stock writes them (whole
    /// counts) for a crystal 25 ppm fast read back as it to a hundredth of a ppm; the 20 Hz point's coarse count hardly
    /// moves it; points no crystal reads as, or none, give none.
    #[test]
    fn the_frequency_points_give_the_crystal() {
        let hz = SYSCLK_HZ as f64 * (1.0 + 25e-6);
        let at = |f: f64| Point { count: (f * FREQ_COUNT_SCALE / hz).round(), reference: f };
        let pts: Vec<Point> = [1_000.0, 100_000.0, 20.0, 20_000.0, 50_000.0].map(at).to_vec();
        let ppb = crystal_ppb_of(&pts).unwrap();
        assert!((ppb - 25_000).abs() <= 10, "{ppb}");
        // the 20 Hz point alone is 27 ppm a count
        let coarse = crystal_ppb_of(&[at(20.0)]).unwrap();
        assert!((coarse - 25_000).abs() > 1_000, "{coarse}");
        // a count a thousand times too small is no crystal; nothing to go by is none
        assert_eq!(crystal_ppb_of(&[Point { count: 1_831.0, reference: 1_000.0 }]), None);
        assert_eq!(crystal_ppb_of(&[Point { count: 0.0, reference: 0.0 }]), None);
    }

    /// The user's points go in the place of the factory's they are over, the others beside them.
    #[test]
    fn the_users_points_take_their_places() {
        let factory = [Point { count: 0.0, reference: 0.0 }, Point { count: 100.0, reference: 1.0 }];
        let (a, b) = (up(Some(1), 101.0, 1.0), up(None, 130.0, 1.3));
        let m = merge(&factory, &[&a, &b]);
        assert_eq!(m, [factory[0], Point { count: 101.0, reference: 1.0 }, Point { count: 130.0, reference: 1.3 }]);
        assert_eq!(merge(&factory, &[]), factory, "none: the factory's");
        let stray = up(Some(9), 5.0, 0.05);
        assert_eq!(merge(&factory, &[&stray]).len(), 3, "over a point the file has not: beside them");
    }

    /// The file round-trips; lines it does not know, and broken points, are left out.
    #[test]
    fn the_users_file_reads_back() {
        let cal = UserCal { on: false, uncertainty: Some(0.002), points: vec![up(None, 7_621_412.0, 130.0021), UserPoint { how: How::Typed, over: Some(1), ..up(Some(1), -5.5, -100.0) }] };
        assert_eq!(UserCal::parse(&cal.text()), cal);
        let odd = UserCal::parse("on yes\npoint 0 0 - x 1 measured 0\nwhat now\nuncertainty -1\npoint 0 1 2 5 0.3 typed 7\n");
        assert!(odd.on && odd.uncertainty.is_none() && odd.points.len() == 1 && odd.points[0].over == Some(2));
        assert_eq!(UserCal::parse(""), UserCal::default(), "no file: on, nothing in it");
    }

    /// The records of a file: those of its function and range, two at least.
    #[test]
    fn a_file_parses() {
        let rec = |f: u32, r: u32, c: f64, v: f64| [f.to_le_bytes().as_slice(), &r.to_le_bytes(), &c.to_le_bytes(), &v.to_le_bytes()].concat();
        let b = [rec(0, 0, 1.0, 0.0), rec(0, 0, 2.0, 100.0), rec(0, 1, 3.0, 1.0)].concat();
        assert_eq!(parse(&b, 0, 0).unwrap().len(), 2);
        assert!(parse(&b, 0, 1).is_none(), "one point is no calibration");
    }

    /// Along the lines both ways, the outer ones carried on; the count back from a reference is the count.
    #[test]
    fn along_the_lines_both_ways() {
        let pts = [Point { count: 18_382.0, reference: 0.0 }, Point { count: 5_867_719.0, reference: 100.0 }, Point { count: -5_831_003.0, reference: -100.0 }];
        assert_eq!(reference_at(&pts, 18_382.0), Some(0.0));
        let fifty = reference_at(&pts, 2_943_050.5).unwrap();
        assert!((fifty - 50.0).abs() < 1e-9, "{fifty}");
        let past = reference_at(&pts, 7_621_412.0).unwrap();
        assert!(past > 129.9 && past < 130.1, "past the last point: its line goes on, {past}");
        for r in [-130.0, -40.0, 0.0, 12.5, 100.0, 130.0] {
            let c = count_at(&pts, r).unwrap();
            assert!((reference_at(&pts, c).unwrap() - r).abs() < 1e-9, "{r}");
        }
        assert_eq!(reference_at(&pts[..1], 1.0), None, "one point is no line");
    }

    /// The files' mapping: frequency, period and the sensor read by none; the top current ranges by file 5; the
    /// top current file written for the model's top range.
    #[test]
    fn the_files_ranges_read_by() {
        assert_eq!(file_of(WireFunction::Freq, 0), None);
        assert_eq!(file_of(WireFunction::Dcv, 1), Some((0, 1)));
        assert_eq!(file_of(WireFunction::Dci, 6), Some((2, 5)));
        assert_eq!(file_of(WireFunction::Cont, 3), Some((7, 0)));
        assert_eq!(file_full_scale(WireFunction::Dci, 6, Model::DM858E), 3.0);
        assert_eq!(file_full_scale(WireFunction::Dci, 5, Model::DM858), 10.0);
        assert_eq!(file_full_scale(WireFunction::Dcv, 0, Model::DM858), 0.1);
    }

    #[test]
    fn the_users_file_sits_beside_the_settings() {
        assert_eq!(user_file_beside(Path::new("/data/opendm858/state.txt")), PathBuf::from("/data/opendm858/calibration.txt"));
    }
}
