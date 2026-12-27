// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The calibration the meter reads by: the one place every function's corrections come from. A meter's is an
//! [`InForce`], which the app changes and the front end decodes by.
//! - A range's points ([`InForce::in_use`], [`in_use_by`]): the factory's - the stock's files
//!   `cali_{function}_{range}.cal`, read once and never written - with the user's edits in them: points of the user's
//!   in the place of the factory's or beside them, and factory points the user left out. Its scale stays the
//!   factory's: the file's largest reference is the range's full scale, so a point past it (130 mV on 100 mV) adds a
//!   segment and rescales nothing.
//! - Power's zeros and scales ([`power_cal`]): AC current's points for the amps, the user's power points for the rest.
//! - The counter's crystal ([`InForce::crystal`]): the user's own figure, else what the meter found without them -
//!   timed against NTP, kept from an earlier timing, or the factory's frequency calibration - else nominal.
//!
//! The user's edits live in a file of their own ([`UserCal`]): their measurements, at the factory's points or at values
//! of their own, as many at a value as they take - and for each value what it reads by. There is no second calibration
//! to switch to.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use super::frontend::WireFunction;
use super::range::{full_scale, on_ten_amps, stock_index};
use super::timing::SYSCLK_HZ;

/// A point: the converter's count, and the reference it reads as - in the range's own unit (mV on 100 mV, kOhm on
/// 1 kOhm), the factory file's largest at the range's full scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub count: f64,
    pub reference: f64,
}

/// How a measurement of the user's came about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// MEASURE: the reference on the input, the mean of readings.
    Measured,
    /// Typed by hand: its count, from a record.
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

/// A value of a range's file a measurement is at: one of the factory's points (its index in the file), or one of the
/// user's own (its nominal value, in the file's unit).
#[derive(Clone, Copy, Debug)]
pub enum Value {
    Factory(u8),
    Own(f64),
}

impl PartialEq for Value {
    /// The same factory point, or values of the user's within a billionth of each other.
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (Self::Factory(i), Self::Factory(j)) => i == j,
            (Self::Own(a), Self::Own(b)) => (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(f64::MIN_POSITIVE),
            _ => false,
        }
    }
}

/// A measurement of the user's at a value of a function's and range's file.
/// - `over`: the factory point it is at (its index in the file); none for a value of the user's own, `at` (its nominal
///   value, the file's unit - for a factory point's, that point's reference).
/// - `point`: the converter's count, and the reference's exact value it reads as (the file's unit).
/// - How and when it was made (seconds since 1970); `id`, its number among the user's, by which a choice names it.
/// - `spread`: the standard deviation of the readings it is the mean of, in counts (0 typed).
/// - `uncertainty`: the reference's, as its certificate gives it - % of the value, and a floor in the function's plain
///   unit; none where not given.
#[derive(Clone, Debug, PartialEq)]
pub struct UserPoint {
    pub function: u8,
    pub range: u8,
    pub over: Option<u8>,
    pub at: f64,
    pub point: Point,
    pub how: How,
    pub when: u64,
    pub id: u32,
    pub spread: f64,
    pub uncertainty: Option<(f64, f64)>,
}

impl UserPoint {
    /// The value it is at.
    pub fn value(&self) -> Value {
        self.over.map_or(Value::Own(self.at), Value::Factory)
    }
}

/// What a value reads by: a measurement of the user's (its id), the factory's point, or nothing - inactive: the range
/// reads between its neighbours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Mine(u32),
    Factory,
    Inactive,
}

/// The user's choice of what a value of a function's and range's file reads by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Use {
    pub function: u8,
    pub range: u8,
    pub value: Value,
    pub choice: Choice,
}

/// The user's calibration: their choices of what values read by (a value without one reads by its newest measurement,
/// else the factory's point, else nothing - [`UserCal::choice`]), their measurements, and the crystal's error as the
/// user typed it (ppb, and when, in seconds since 1970).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserCal {
    pub uses: Vec<Use>,
    pub points: Vec<UserPoint>,
    pub crystal: Option<(i64, u64)>,
}

impl UserCal {
    /// The user's measurements of a function's and range's file.
    pub fn of(&self, function: u8, range: u8) -> impl Iterator<Item = &UserPoint> {
        self.points.iter().filter(move |p| p.function == function && p.range == range)
    }

    /// The user's measurements at a value, the newest first.
    pub fn at(&self, function: u8, range: u8, value: Value) -> Vec<&UserPoint> {
        let mut v: Vec<&UserPoint> = self.of(function, range).filter(|p| p.value() == value).collect();
        v.sort_by(|a, b| b.when.cmp(&a.when).then(b.id.cmp(&a.id)));
        v
    }

    /// The user's choice for a value; none: it reads by the default ([`UserCal::choice`]).
    pub fn chosen(&self, function: u8, range: u8, value: Value) -> Option<Choice> {
        self.uses.iter().find(|u| u.function == function && u.range == range && u.value == value).map(|u| u.choice)
    }

    /// What a value reads by: the user's choice while it stands - a measurement still there, the factory's point where
    /// the value is one (`factory`), nothing - else its newest measurement, else the factory's point, else nothing.
    pub fn choice(&self, function: u8, range: u8, value: Value, factory: bool) -> Choice {
        let mine = self.at(function, range, value);
        match self.chosen(function, range, value) {
            Some(Choice::Mine(id)) if mine.iter().any(|p| p.id == id) => return Choice::Mine(id),
            Some(Choice::Factory) if factory => return Choice::Factory,
            Some(Choice::Inactive) => return Choice::Inactive,
            _ => {}
        }
        mine.first().map_or(if factory { Choice::Factory } else { Choice::Inactive }, |p| Choice::Mine(p.id))
    }

    /// A value's choice set, or (none) back to the default.
    pub fn set_choice(&mut self, function: u8, range: u8, value: Value, choice: Option<Choice>) {
        self.uses.retain(|u| !(u.function == function && u.range == range && u.value == value));
        if let Some(choice) = choice {
            self.uses.push(Use { function, range, value, choice });
        }
    }

    /// The number a new measurement takes: one past the largest.
    pub fn next_id(&self) -> u32 {
        self.points.iter().map(|p| p.id).max().unwrap_or(0) + 1
    }

    /// From its file, a line each:
    /// - `crystal` ppb when;
    /// - `use` function range over at choice - a value's choice: the factory point's index (`over`) or `-` and the
    ///   user's value (`at`), then a measurement's id, `factory` or `inactive`;
    /// - `point` function range over at count reference how when id spread pct floor - a measurement: `over` a factory
    ///   point's index or `-`, `pct` and `floor` `-` where not given. A point line may stop after `when` (its value its
    ///   reference, no uncertainty, a number of its own);
    /// - `off` function range index - that factory point inactive;
    /// - `uncertainty` function range pct floor - the range's measurements without one of their own take it; with
    ///   nothing but a pct, all that are left without one do;
    /// - `on no` - none of the measurements in use: a factory point's value reads by the factory's, one of the user's
    ///   own is inactive; power's, which have no choice, are left out.
    ///
    /// Lines it does not know, and broken ones, are left out.
    pub fn parse(text: &str) -> Self {
        let mut cal = Self::default();
        let mut ranges: Vec<(u8, u8, f64, f64)> = Vec::new();
        let (mut all, mut off) = (None, false);
        let num = |v: &str| v.parse::<f64>().ok().filter(|x| x.is_finite());
        let size = |v: &str| num(v).filter(|x| *x >= 0.0);
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let w: Vec<&str> = line.split_whitespace().collect();
            match w.as_slice() {
                ["crystal", ppb, when] => {
                    if let Ok(ppb) = ppb.parse::<i64>() {
                        cal.crystal = Some((ppb, when.parse().unwrap_or(0)));
                    }
                }
                ["use", f, r, over, at, choice] => {
                    let u = (|| {
                        let value =
                            if *over == "-" { Value::Own(num(at)?) } else { Value::Factory(over.parse().ok()?) };
                        let choice = match *choice {
                            "factory" => Choice::Factory,
                            "inactive" => Choice::Inactive,
                            id => Choice::Mine(id.parse().ok()?),
                        };
                        Some(Use { function: f.parse().ok()?, range: r.parse().ok()?, value, choice })
                    })();
                    cal.uses.extend(u);
                }
                ["point", f, r, over, rest @ ..] if rest.len() == 4 || rest.len() == 9 => {
                    let p = (|| {
                        let (at, rest) = if rest.len() == 9 { (Some(num(rest[0])?), &rest[1..]) } else { (None, rest) };
                        let point = Point { count: num(rest[0])?, reference: num(rest[1])? };
                        let (id, spread, uncertainty) = match rest {
                            [_, _, _, _, id, spread, pct, floor] => {
                                (id.parse().ok()?, size(spread).unwrap_or(0.0), size(pct).zip(size(floor)))
                            }
                            _ => (0, 0.0, None),
                        };
                        Some(UserPoint {
                            function: f.parse().ok()?,
                            range: r.parse().ok()?,
                            over: if *over == "-" { None } else { Some(over.parse().ok()?) },
                            at: at.unwrap_or(point.reference),
                            point,
                            how: if rest[2] == "typed" { How::Typed } else { How::Measured },
                            when: rest[3].parse().unwrap_or(0),
                            id,
                            spread,
                            uncertainty,
                        })
                    })();
                    cal.points.extend(p);
                }
                ["off", f, r, i] => {
                    if let (Ok(function), Ok(range), Ok(i)) = (f.parse(), r.parse(), i.parse()) {
                        cal.uses.push(Use { function, range, value: Value::Factory(i), choice: Choice::Inactive });
                    }
                }
                ["uncertainty", f, r, pct, floor] => {
                    if let (Ok(f), Ok(r), Some(pct), Some(floor)) = (f.parse(), r.parse(), size(pct), size(floor)) {
                        ranges.push((f, r, pct, floor));
                    }
                }
                ["uncertainty", pct] => all = size(pct),
                ["on", v] => off = *v == "no",
                _ => {}
            }
        }
        // a measurement without a number takes the next free one; a range's uncertainty goes to its measurements
        // without one of their own
        for (next, p) in (cal.next_id()..).zip(cal.points.iter_mut().filter(|p| p.id == 0)) {
            p.id = next;
        }
        for (f, r, pct, floor) in ranges {
            for p in cal.points.iter_mut().filter(|p| p.function == f && p.range == r && p.uncertainty.is_none()) {
                p.uncertainty = Some((pct, floor));
            }
        }
        for p in cal.points.iter_mut().filter(|p| p.uncertainty.is_none()) {
            p.uncertainty = all.map(|pct| (pct, 0.0));
        }
        if off {
            cal.points.retain(|p| p.function != POWER_FILE);
            for p in cal.points.clone() {
                let choice = if p.over.is_some() { Choice::Factory } else { Choice::Inactive };
                cal.set_choice(p.function, p.range, p.value(), Some(choice));
            }
        }
        cal
    }

    /// As its file holds it ([`UserCal::parse`]).
    pub fn text(&self) -> String {
        let mut out = String::from("# The user's calibration (OpenDM858): measurements beside the factory's points, which are never written.\n");
        if let Some((ppb, when)) = self.crystal {
            out.push_str(&format!("crystal {ppb} {when}\n"));
        }
        for u in &self.uses {
            let (over, at) = match u.value {
                Value::Factory(i) => (i.to_string(), "-".to_string()),
                Value::Own(a) => ("-".to_string(), a.to_string()),
            };
            let choice = match u.choice {
                Choice::Mine(id) => id.to_string(),
                Choice::Factory => "factory".to_string(),
                Choice::Inactive => "inactive".to_string(),
            };
            out.push_str(&format!("use {} {} {over} {at} {choice}\n", u.function, u.range));
        }
        for p in &self.points {
            let over = p.over.map_or("-".to_string(), |i| i.to_string());
            let (pct, floor) =
                p.uncertainty.map_or(("-".to_string(), "-".to_string()), |(a, b)| (a.to_string(), b.to_string()));
            out.push_str(&format!(
                "point {} {} {over} {} {} {} {} {} {} {} {pct} {floor}\n",
                p.function,
                p.range,
                p.at,
                p.point.count,
                p.point.reference,
                p.how.word(),
                p.when,
                p.id,
                p.spread
            ));
        }
        out
    }
}

/// How many readings a measured point is the mean of - the calibration step takes them (the app's MEASURE). A point's
/// `spread` is their standard deviation, so its mean's is `spread / sqrt(MEASURED_READINGS)`.
pub const MEASURED_READINGS: usize = 32;

/// What a measurement of the user's adds to the spec of a reading read by it, beside the data sheet's terms: its
/// reference's uncertainty as the certificate gives it - % of the value and a floor in the function's plain unit - and
/// the scatter of the mean it read, the standard deviation of that mean in counts (none for one typed in).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Own {
    pub pct: f64,
    pub floor: f64,
    pub scatter: f64,
}

/// What [`pick`] gives: the points, what the user's measurement behind each adds ([`Own`]; none for the factory's),
/// and whether any value reads otherwise than the factory's point.
pub type Picked = (Vec<Point>, Vec<Option<Own>>, bool);

/// The points a range reads by, from its factory's (`factory`, of `function`'s and `range`'s file) and the user's
/// calibration: each factory point's value by its choice - the factory's, a measurement of the user's, or nothing -
/// then each value of the user's own by its. Beside each point the uncertainty of the reference behind it where it is
/// a measurement of the user's (0 not given), none for the factory's; and whether any value reads otherwise than the
/// factory's point.
pub fn pick(factory: &[Point], function: u8, range: u8, cal: &UserCal) -> Picked {
    let (mut points, mut own, mut mine) = (Vec::new(), Vec::new(), false);
    let take = |id: u32, points: &mut Vec<Point>, own: &mut Vec<Option<Own>>| {
        if let Some(u) = cal.points.iter().find(|u| u.id == id) {
            points.push(u.point);
            let (pct, floor) = u.uncertainty.unwrap_or((0.0, 0.0));
            let scatter = if u.how == How::Measured { u.spread / (MEASURED_READINGS as f64).sqrt() } else { 0.0 };
            own.push(Some(Own { pct, floor, scatter }));
        }
    };
    for (i, p) in factory.iter().enumerate() {
        match cal.choice(function, range, Value::Factory(i as u8), true) {
            Choice::Factory => {
                points.push(*p);
                own.push(None);
            }
            Choice::Mine(id) => {
                take(id, &mut points, &mut own);
                mine = true;
            }
            Choice::Inactive => mine = true,
        }
    }
    // the user's own values, each once (one at a factory index the file has not is a value of its own too)
    let mut done: Vec<Value> = Vec::new();
    for u in cal.of(function, range) {
        let v = u.value();
        if matches!(v, Value::Factory(i) if usize::from(i) < factory.len()) || done.contains(&v) {
            continue;
        }
        done.push(v);
        if let Choice::Mine(id) = cal.choice(function, range, v, false) {
            take(id, &mut points, &mut own);
            mine = true;
        }
    }
    (points, own, mine)
}

/// The points of a calibration file for `function` and `range`: records of 24 bytes (u32 function, u32 range, f64
/// count, f64 reference, little-endian); `None` with fewer than two.
pub fn parse(b: &[u8], function: u8, range: u8) -> Option<Vec<Point>> {
    let mut pts = Vec::new();
    for rec in b.as_chunks::<24>().0 {
        let u32_at = |o: usize| u32::from_le_bytes([rec[o], rec[o + 1], rec[o + 2], rec[o + 3]]);
        let f64_at = |o: usize| f64::from_le_bytes(rec[o..o + 8].try_into().unwrap_or([0; 8]));
        let (count, reference) = (f64_at(8), f64_at(16));
        if u32_at(0) == u32::from(function)
            && u32_at(4) == u32::from(range)
            && count.is_finite()
            && reference.is_finite()
        {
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
/// `src/kernel/sunxi/caldata`). Once: the files are read once.
pub fn set_dir(dir: impl Into<PathBuf>) {
    let _ = DIR.set(dir.into());
}

fn bases() -> impl Iterator<Item = PathBuf> {
    DIR.get().cloned().into_iter().chain(BASES.iter().map(PathBuf::from))
}

/// The factory's points of a function's and range's file, and the file's path; none for a missing file or one with
/// fewer than two. A current function's [`WORKED_OUT`] has no file: its points come from the ranges below it. Read once:
/// the decode asks hundreds of times a second, and the files do not change while the app runs.
pub fn factory(function: u8, range: u8) -> Option<(Vec<Point>, String)> {
    type Cache = HashMap<(u8, u8), Option<(Vec<Point>, String)>>;
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&(function, range)) {
        return hit.clone();
    }
    let loaded = match (function, range) {
        (DCI | ACI, WORKED_OUT) => worked_out(function),
        _ => read_file(function, range),
    };
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert((function, range), loaded.clone());
    loaded
}

fn read_file(function: u8, range: u8) -> Option<(Vec<Point>, String)> {
    let name = format!("cali_{function}_{range}.cal");
    bases().find_map(|base| {
        let p = base.join(&name);
        let b = std::fs::read(&p).ok()?;
        parse(&b, function, range).map(|pts| (pts, p.to_string_lossy().into_owned()))
    })
}

const DCI: u8 = WireFunction::Dci as u8;
const ACI: u8 = WireFunction::Aci as u8;

/// The number DC and AC current's 10 A points go by where they are worked out ([`ten_amps`]): the stock has no such
/// file. The user's points of the range go by it too, apart from those by the factory's own file (5).
pub const WORKED_OUT: u8 = 6;

/// [`ten_amps`] of a function's files, for the references of the stock's 10 A files, and what they come from.
fn worked_out(function: u8) -> Option<(Vec<Point>, String)> {
    const DC: [f64; 7] = [0.0, 3.0, 7.0, 10.0, -3.0, -7.0, -10.0];
    const AC: [f64; 5] = [0.0, 1.0, 3.0, 5.0, 10.0];
    let [ten_ma, hundred_ma, one_a] = [2, 3, 4].map(|r| factory(function, r).map_or(Vec::new(), |(points, _)| points));
    let at: &[f64] = if function == DCI { &DC } else { &AC };
    Some((ten_amps(&ten_ma, &hundred_ma, &one_a, at)?, format!("cali_{function}_2 to {function}_4")))
}

/// The 10 A range's points at the references `at`, amps, from those of the ranges below it. The big shunt (1 A and up)
/// and the small one (10 and 100 mA) are each read two ways, through the amplifier and straight to the converter: 1 A is
/// 10 mA on the big shunt, 10 A is 100 mA on it. So 1 A against 10 mA gives the current on the small shunt that counts
/// as one on the big shunt does, and 100 mA's line its count straight to the converter. Within 0.15 % of the factory's
/// own 10 A points where a meter has them (docs/dm858-hy3131.md, Calibration files and the decode).
fn ten_amps(ten_ma: &[Point], hundred_ma: &[Point], one_a: &[Point], at: &[f64]) -> Option<Vec<Point>> {
    let span = |points: &[Point]| Some(full_of(points) * slope_of(points)?);
    // what 1 A on the big shunt is on the small one, in 100 mA's unit
    let one = span(one_a)? / span(ten_ma)? * 0.1 * full_of(hundred_ma);
    at.iter().map(|&a| Some(Point { count: count_at(hundred_ma, a * one)?, reference: a })).collect()
}

/// The largest reference of a file's points: its range's full scale in the file's unit.
pub fn full_of(points: &[Point]) -> f64 {
    points.iter().map(|p| p.reference.abs()).fold(0.0, f64::max)
}

/// The counts one of the file's units is: the points' line through zero, least squares. An offset drops out of points
/// both ways round.
fn slope_of(points: &[Point]) -> Option<f64> {
    let (cr, rr) =
        points.iter().fold((0.0, 0.0), |(cr, rr), p| (cr + p.count * p.reference, rr + p.reference * p.reference));
    (cr > 0.0 && rr > 0.0).then(|| cr / rr)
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

/// Where the crystal's figure in use comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrystalSource {
    /// The user's own, typed.
    Yours,
    /// Timed against NTP in this run.
    Timed,
    /// Timed against NTP in an earlier run, kept.
    Kept,
    /// The factory's frequency calibration ([`factory_crystal_ppb`]).
    Factory,
    /// Nothing to go by: the nominal 4.9152 MHz.
    Nominal,
}

impl CrystalSource {
    const ALL: [Self; 5] = [Self::Yours, Self::Timed, Self::Kept, Self::Factory, Self::Nominal];

    fn of(i: u8) -> Self {
        Self::ALL.get(usize::from(i)).copied().unwrap_or(Self::Nominal)
    }
}

/// The calibration a meter reads by, in force now: the user's edits over the factory's files, and the crystal's
/// figure - shared by the app, which changes it, and the front end, which decodes by it on the core's thread. One a
/// meter: two meters in a process (tests, a simulator beside the meter) do not read each other's.
#[derive(Clone, Debug, Default)]
pub struct InForce(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    user: RwLock<Arc<UserCal>>,
    /// The crystal's figure the counter goes by, ppb, and its source; the meter's own (no user's), ppb, and its
    /// source. Atomics: the counter reads the figure for every frequency, and it changes only on an edit or a timing.
    crystal: AtomicI64,
    crystal_source: AtomicU8,
    auto: AtomicI64,
    auto_source: AtomicU8,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            user: RwLock::default(),
            crystal: AtomicI64::new(0),
            crystal_source: AtomicU8::new(CrystalSource::Nominal as u8),
            auto: AtomicI64::new(0),
            auto_source: AtomicU8::new(CrystalSource::Nominal as u8),
        }
    }
}

impl InForce {
    /// The user's edits from now on (the app's, read from its file and changed in the settings).
    pub fn set_user(&self, cal: UserCal) {
        let crystal = cal.crystal;
        *self.0.user.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(cal);
        self.publish_crystal(crystal.map(|c| c.0));
    }

    /// The user's edits as the meter reads by them now.
    pub fn user(&self) -> Arc<UserCal> {
        Arc::clone(&self.0.user.read().unwrap_or_else(|e| e.into_inner()))
    }

    /// The points `function`'s and `range`'s file reads by now: the factory's, with the user's edits in them.
    pub fn in_use(&self, function: u8, range: u8) -> Option<InUse> {
        in_use_by(function, range, &self.user())
    }

    /// The crystal as the meter found it without the user (the app's timebase): timed against NTP, kept from an
    /// earlier timing, or the factory's; the user's own figure, where there is one, still goes first.
    pub fn set_crystal_auto(&self, ppb: i64, source: CrystalSource) {
        self.0.auto.store(ppb, Ordering::Relaxed);
        self.0.auto_source.store(source as u8, Ordering::Relaxed);
        self.publish_crystal(self.user().crystal.map(|c| c.0));
    }

    fn publish_crystal(&self, yours: Option<i64>) {
        let (ppb, source) = match yours {
            Some(p) => (p, CrystalSource::Yours),
            None => self.crystal_auto(),
        };
        self.0.crystal.store(ppb, Ordering::Relaxed);
        self.0.crystal_source.store(source as u8, Ordering::Relaxed);
    }

    /// How far the crystal runs from its nominal 4.9152 MHz, ppb (positive: fast), as the counter goes by it, and
    /// where that comes from: the user's own figure, else the meter's ([`InForce::crystal_auto`]).
    pub fn crystal(&self) -> (i64, CrystalSource) {
        (self.0.crystal.load(Ordering::Relaxed), CrystalSource::of(self.0.crystal_source.load(Ordering::Relaxed)))
    }

    /// The crystal as the meter found it without the user ([`InForce::set_crystal_auto`]); nominal until the app
    /// tells it.
    pub fn crystal_auto(&self) -> (i64, CrystalSource) {
        (self.0.auto.load(Ordering::Relaxed), CrystalSource::of(self.0.auto_source.load(Ordering::Relaxed)))
    }
}

/// The points a function's and range's file reads by now, beside each what the user's measurement behind it adds
/// ([`Own`]; none for the factory's); its path, the factory's largest reference (the range's full scale in the file's
/// unit, which maps a reference to the reading), and whether any value reads otherwise than the factory's point.
#[derive(Clone, Debug, PartialEq)]
pub struct InUse {
    pub points: Vec<Point>,
    pub own: Vec<Option<Own>>,
    pub path: String,
    pub full: f64,
    pub mine: bool,
}

/// The points `function`'s and `range`'s file reads by with the user's calibration `cal`: the factory's, with the
/// user's edits in them ([`InForce::in_use`] for the meter's).
pub fn in_use_by(function: u8, range: u8, cal: &UserCal) -> Option<InUse> {
    let (factory, path) = factory(function, range)?;
    let full = full_of(&factory);
    let (points, own, mine) = pick(&factory, function, range, cal);
    Some(InUse { points, own, path, full, mine })
}

/// The file a configuration reads by: none for those without one of their own (frequency and period are counts against
/// the crystal - whose figure the factory's frequency file gives, [`factory_crystal_ppb`]; a thermocouple's EMF reads
/// by DC volts' 100 mV file, `stock_hw`). The file is the stock's for the range (`range::stock_index`): DC current's
/// 3 A reads by 1 A's. What is measured on the stock's 10 A range reads by its file, 5, where that goes to 10 A; one
/// that ends at 3 A may be of the row through the amplifier, and the points are worked out ([`WORKED_OUT`]).
pub fn file_of(function: WireFunction, range: i8) -> Option<(u8, u8)> {
    match function {
        // power reads AC current's file for its amps and the user's power points (power_cal) for the rest
        WireFunction::Freq
        | WireFunction::Period
        | WireFunction::Sensor
        | WireFunction::DcPower
        | WireFunction::AcPower => None,
        WireFunction::Cont | WireFunction::Diode => Some((function as u8, 0)),
        f => {
            let (f, r) = (f as u8, stock_index(f, range));
            let goes_there = || factory(f, r).is_some_and(|(points, _)| full_of(&points) == TEN_AMPS);
            Some((f, if on_ten_amps(function, range) && !goes_there() { WORKED_OUT } else { r }))
        }
    }
}

/// The full scale of the stock's 10 A range, in its files' unit too.
const TEN_AMPS: f64 = 10.0;

/// The full scale a configuration's file writes its references for: the stock's range's ([`file_of`]). The top ohm
/// range's is 100 MOhm: the stock runs that range to there, where the data sheet rates it to 50.
pub fn file_full_scale(function: WireFunction, range: i8) -> f64 {
    match function {
        WireFunction::Cont => 1000.0,
        WireFunction::Diode => 2.0,
        WireFunction::Ohm2 | WireFunction::Ohm4 if range == 6 => 1e8,
        f if on_ten_amps(f, range) => TEN_AMPS,
        f => full_scale(f, stock_index(f, range) as i8),
    }
}

/// How many points [`along`] sorts on the stack: every range's line has far fewer. The decode runs on the core's thread
/// with every reading, where a heap allocation can wait on another thread's (musl's allocator has one lock).
const ALONG_ON_STACK: usize = 16;

/// `y` at `x` on the straight lines through points `(x, y)`: the two `x` lies between, or past the outermost the line
/// through the outer two carried on - the decode's rule.
pub(crate) fn along(pts: impl ExactSizeIterator<Item = (f64, f64)>, x: f64) -> Option<f64> {
    if pts.len() > ALONG_ON_STACK {
        return along_sorted(&mut pts.collect::<Vec<_>>(), x);
    }
    let mut buf = [(0.0, 0.0); ALONG_ON_STACK];
    let n = pts.len();
    for (slot, p) in buf.iter_mut().zip(pts) {
        *slot = p;
    }
    along_sorted(&mut buf[..n], x)
}

fn along_sorted(pts: &mut [(f64, f64)], x: f64) -> Option<f64> {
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
    along(points.iter().map(|p| (p.count, p.reference)), count)
}

/// The count `points` read as `reference`: the same lines the other way.
pub fn count_at(points: &[Point], reference: f64) -> Option<f64> {
    along(points.iter().map(|p| (p.reference, p.count)), reference)
}

/// The count a reading of `value` (the function's plain unit) is on `function`'s `range` by the points the user's
/// calibration `cal` puts in use: the decode the other way - the reading back to the file's unit, then along the
/// lines. The guided step makes a point of the mean of readings so.
pub fn count_for(function: WireFunction, range: i8, value: f64, cal: &UserCal) -> Option<f64> {
    let (f, r) = file_of(function, range)?;
    let u = in_use_by(f, r, cal)?;
    count_at(&u.points, value * u.full / file_full_scale(function, range))
}

/// What a count reads as on `function`'s `range` by the points the user's calibration `cal` puts in use, in the
/// function's plain unit: the decode, as a calibration step shows the count it measured.
pub fn value_at(function: WireFunction, range: i8, count: f64, cal: &UserCal) -> Option<f64> {
    let (f, r) = file_of(function, range)?;
    let u = in_use_by(f, r, cal)?;
    Some(reference_at(&u.points, count)? * file_full_scale(function, range) / u.full)
}

/// What the user's measurements behind a reading of `value` (the function's plain unit) on `function`'s `range` add to
/// its spec, by the user's calibration `cal`: their references' uncertainty and their own scatter, as % of the value
/// and a floor in the plain unit ([`own_at`]); none where the reading stands between two factory points - the data
/// sheet's year holds there - and on a range without a file.
pub fn own_uncertainty(function: WireFunction, range: i8, value: f64, cal: &UserCal) -> Option<(f64, f64)> {
    let (f, r) = file_of(function, range)?;
    let u = in_use_by(f, r, cal)?;
    let plain_per_file = file_full_scale(function, range) / u.full;
    own_at(&u.points, &u.own, value / plain_per_file, plain_per_file)
}

/// What a reading at `x` (the file's unit) carries on `points`, `own` beside each: the decode reads it on the line
/// between two points - the two it lies between, or the outer two past them. Each measurement of the user's of the two
/// adds its reference's % and its floor, the floor with its scatter along that line in it (counts to the file's unit by
/// the line's slope, to the plain unit by `plain_per_file`); the larger % and the larger floor of the two (one: its
/// own); none where both are the factory's.
pub fn own_at(points: &[Point], own: &[Option<Own>], x: f64, plain_per_file: f64) -> Option<(f64, f64)> {
    if points.len() < 2 || own.len() != points.len() || !x.is_finite() || own.iter().all(Option::is_none) {
        return None;
    }
    let mut by: Vec<usize> = (0..points.len()).collect();
    by.sort_by(|a, b| points[*a].reference.total_cmp(&points[*b].reference));
    let k = by.windows(2).position(|w| x <= points[w[1]].reference).unwrap_or(by.len() - 2);
    let (a, b) = (points[by[k]], points[by[k + 1]]);
    let per_count = if (b.count - a.count).abs() < f64::EPSILON {
        0.0
    } else {
        ((b.reference - a.reference) / (b.count - a.count)).abs()
    };
    [by[k], by[k + 1]]
        .iter()
        .filter_map(|&i| own[i])
        .map(|o| (o.pct, o.floor + o.scatter * per_count * plain_per_file))
        .reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)))
}

/// What the factory's points alone read a count as on `function`'s `range`, in the function's plain unit.
pub fn factory_reads(function: WireFunction, range: i8, count: f64) -> Option<f64> {
    let (f, r) = file_of(function, range)?;
    let (pts, _) = factory(f, r)?;
    Some(reference_at(&pts, count)? * file_full_scale(function, range) / full_of(&pts))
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
/// DC power with its volts at the load: AD1's count on Sense HI with no current, the power converters running.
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
    /// DC power with its volts at the load: AD1's count on Sense HI with no current
    pub sense_zero: Option<f64>,
}

pub fn power_cal(range: i8, cal: &UserCal) -> Option<PowerCal> {
    let (f, r) = file_of(WireFunction::Aci, range)?;
    let u = in_use_by(f, r, cal)?;
    if u.full <= 0.0 {
        return None;
    }
    let amps_per_count = 100.0 * file_full_scale(WireFunction::Aci, range) / (u.full * slope_of(&u.points)?);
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

/// A power point of the user's: the newest at `place`.
pub fn power_point(cal: &UserCal, place: u8) -> Option<Point> {
    cal.of(POWER_FILE, place).last().map(|p| p.point)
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

/// AC current's amps a count of AD2 on `range`: its calibration's, else its nominal 100 000 counts at full scale.
pub fn aci_amps_per_count(range: i8, cal: &UserCal) -> f64 {
    power_cal(range, cal).map_or(full_scale(WireFunction::Aci, range) / 100_000.0, |c| c.amps_per_count)
}

/// Power's amps a count on `range`, as the stock front end reads them: AC current's scale for the range
/// ([`aci_amps_per_count`]) and from 1 A up, where power runs AD2's reference at 1 and AC current's row a third, times
/// the reference's ratio: the unit's own, else the datasheet's.
pub fn power_amps_per_count(range: i8, cal: &UserCal) -> f64 {
    let pc = power_cal(range, cal);
    let ratio = if super::stock_config::power_drops_ad2rg(range) {
        pc.and_then(|c| c.amps_ratio).unwrap_or(super::stock_config::AD2_REF_RATIO)
    } else {
        1.0
    };
    ratio * aci_amps_per_count(range, cal)
}

/// Power's volts a count, as the stock front end reads them: the unit's own scale, else [`POWER_VOLTS_COUNTS`].
pub fn power_volts_per_count(range: i8, cal: &UserCal) -> f64 {
    power_cal(range, cal).and_then(|c| c.volts_scale).map_or(1.0 / POWER_VOLTS_COUNTS, |(count, v)| v / count)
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
        cal.points.clear();
        assert_eq!(power_amps_ratio(&cal), None, "no point");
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
        let flat =
            UserCal { points: vec![pt(POWER_VOLTS_SCALE, 240.0, 10.0), pt(POWER_VOLTS_ZERO, 240.0, 0.0)], ..cal };
        assert_eq!(power_volts_scale(&flat), None, "a scale at its own zero is none");
    }

    fn up(over: Option<u8>, count: f64, reference: f64) -> UserPoint {
        let point = Point { count, reference };
        UserPoint {
            function: 0,
            range: 0,
            over,
            at: reference,
            point,
            how: How::Measured,
            when: 1,
            id: 0,
            spread: 0.0,
            uncertainty: None,
        }
    }

    /// A measurement of the user's: at a factory point (`over`) or a value of their own (`at`), made `when`, its id.
    fn meas(over: Option<u8>, at: f64, count: f64, when: u64, id: u32, unc: Option<(f64, f64)>) -> UserPoint {
        UserPoint { at, when, id, uncertainty: unc, ..up(over, count, at) }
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

    /// What a range reads by: each factory point's value its newest measurement of the user's, unless a choice says
    /// otherwise - an older one, the factory's, nothing; a value of the user's own beside them; a choice of a
    /// measurement that is gone goes back to the default.
    #[test]
    fn each_value_reads_by_its_choice() {
        let factory = [Point { count: 0.0, reference: 0.0 }, Point { count: 100.0, reference: 1.0 }];
        let (old, new) = (
            meas(Some(1), 1.0, 101.0, 10, 1, Some((0.005, 5e-6))),
            meas(Some(1), 1.0, 102.0, 20, 2, Some((0.002, 3e-6))),
        );
        let own = meas(None, 1.3, 130.0, 30, 3, None);
        let mut cal = UserCal { points: vec![old, new, own], ..UserCal::default() };
        let pts = |cal: &UserCal| pick(&factory, 0, 0, cal);
        let (p, u, mine) = pts(&cal);
        assert_eq!(p.iter().map(|q| q.count).collect::<Vec<_>>(), [0.0, 102.0, 130.0], "the newest, and the own value");
        let terms: Vec<_> = u.iter().map(|o| o.map(|o| (o.pct, o.floor))).collect();
        assert_eq!(terms, [None, Some((0.002, 3e-6)), Some((0.0, 0.0))], "the uncertainty behind each; 0 not given");
        assert!(mine);
        cal.set_choice(0, 0, Value::Factory(1), Some(Choice::Mine(1)));
        assert_eq!(pts(&cal).0[1].count, 101.0, "the older one chosen");
        cal.set_choice(0, 0, Value::Factory(1), Some(Choice::Factory));
        assert_eq!(pts(&cal).0[1], factory[1], "the factory's chosen");
        cal.set_choice(0, 0, Value::Factory(1), Some(Choice::Inactive));
        cal.set_choice(0, 0, Value::Own(1.3), Some(Choice::Inactive));
        assert_eq!(pts(&cal).0, [factory[0]], "inactive: no point");
        cal.set_choice(0, 0, Value::Factory(1), Some(Choice::Mine(9)));
        assert_eq!(pts(&cal).0[1].count, 102.0, "a choice of one that is gone: the newest");
        assert_eq!(
            pick(&factory, 0, 0, &UserCal::default()),
            (factory.to_vec(), vec![None, None], false),
            "none: the factory's"
        );
    }

    /// A reading carries the uncertainty of the user's references behind the line it is read on: between a factory
    /// point and one of the user's, theirs; between two of the user's, the larger of each term; between two factory
    /// points, none - and past the outer points, the outer line's.
    #[test]
    fn a_reading_carries_the_references_behind_its_line() {
        let pt = |reference: f64| Point { count: reference * 1000.0, reference };
        let points = [pt(-100.0), pt(0.0), pt(70.0), pt(100.0)];
        let mine = |pct: f64, floor: f64| Some(Own { pct, floor, scatter: 0.0 });
        let own = [None, mine(0.005, 5e-6), None, mine(0.002, 3e-6)];
        assert_eq!(own_at(&points, &own, 85.0, 1.0), Some((0.002, 3e-6)), "70 (factory) to 100 (mine)");
        assert_eq!(own_at(&points, &own, 30.0, 1.0), Some((0.005, 5e-6)), "0 (mine) to 70 (factory)");
        assert_eq!(own_at(&points, &own, -50.0, 1.0), Some((0.005, 5e-6)), "-100 (factory) to 0 (mine)");
        assert_eq!(own_at(&points, &own, 120.0, 1.0), Some((0.002, 3e-6)), "past 100: the outer line");
        let both = [None, mine(0.005, 1e-6), mine(0.001, 4e-6), None];
        assert_eq!(own_at(&points, &both, 50.0, 1.0), Some((0.005, 4e-6)), "two of mine: each term's larger");
        assert_eq!(own_at(&points, &[None; 4], 50.0, 1.0), None, "the factory's alone");
        assert_eq!(own_at(&points[..1], &own[..1], 0.0, 1.0), None, "one point is no line");
    }

    /// A measured point's scatter - the standard deviation of the mean it read - adds to its floor: counts to the
    /// file's unit by the slope of the line the reading is read on, then to the plain unit.
    #[test]
    fn a_measured_points_scatter_adds_to_its_floor() {
        // 1000 counts a file unit; 0.1 plain unit a file unit (a range whose file writes its full scale as 100 for 10)
        let pt = |reference: f64| Point { count: reference * 1000.0, reference };
        let points = [pt(0.0), pt(100.0)];
        let own = [None, Some(Own { pct: 0.002, floor: 3e-6, scatter: 4.0 })];
        let (pct, floor) = own_at(&points, &own, 50.0, 0.1).unwrap();
        assert_eq!(pct, 0.002);
        assert!((floor - (3e-6 + 4.0 / 1000.0 * 0.1)).abs() < 1e-15, "{floor}");
    }

    /// The scatter a measured point carries is its readings' spread over the root of how many it averaged; one typed
    /// in carries none.
    #[test]
    fn the_scatter_is_the_spread_of_the_mean() {
        let factory = [Point { count: 0.0, reference: 0.0 }, Point { count: 100_000.0, reference: 100.0 }];
        let measured = UserPoint {
            function: 0,
            range: 0,
            over: Some(1),
            at: 100.0,
            point: Point { count: 100_010.0, reference: 100.0 },
            how: How::Measured,
            when: 1,
            id: 1,
            spread: 8.0,
            uncertainty: Some((0.002, 3e-6)),
        };
        let mut cal = UserCal { points: vec![measured.clone()], ..UserCal::default() };
        cal.set_choice(0, 0, Value::Factory(1), Some(Choice::Mine(1)));
        let (_, own, _) = pick(&factory, 0, 0, &cal);
        let o = own[1].unwrap();
        assert!((o.scatter - 8.0 / (MEASURED_READINGS as f64).sqrt()).abs() < 1e-12, "{o:?}");
        cal.points[0].how = How::Typed;
        assert_eq!(pick(&factory, 0, 0, &cal).1[1].unwrap().scatter, 0.0, "typed: none");
    }

    /// The file round-trips; a point line that stops after its time, an `off`, an `uncertainty` and an `on` line read
    /// as what they say; lines it does not know, and broken ones, are left out.
    #[test]
    fn the_users_file_reads_back() {
        let uses = vec![
            Use { function: 0, range: 0, value: Value::Factory(3), choice: Choice::Inactive },
            Use { function: 0, range: 0, value: Value::Factory(1), choice: Choice::Mine(2) },
            Use { function: 0, range: 1, value: Value::Own(130.0), choice: Choice::Factory },
        ];
        let points = vec![
            meas(None, 130.0, 7_621_412.0, 9, 1, Some((0.002, 3e-6))),
            UserPoint {
                how: How::Typed,
                spread: 3.5,
                point: Point { count: -5.5, reference: -100.0012 },
                ..meas(Some(1), -100.0, 0.0, 8, 2, None)
            },
        ];
        let cal = UserCal { uses, points, crystal: Some((37_070, 9)) };
        assert_eq!(UserCal::parse(&cal.text()), cal);
        let short = UserCal::parse(
            "point 0 1 2 5 0.3 typed 7\npoint 0 1 - 9 1.3 measured 8\noff 0 1 4\nuncertainty 0 1 0.01 2e-6\n",
        );
        assert_eq!(
            short.points.iter().map(|p| (p.id, p.at, p.uncertainty)).collect::<Vec<_>>(),
            [(1, 0.3, Some((0.01, 2e-6))), (2, 1.3, Some((0.01, 2e-6)))]
        );
        assert_eq!(short.uses, [Use { function: 0, range: 1, value: Value::Factory(4), choice: Choice::Inactive }]);
        // one uncertainty for all, and none of the measurements in use: each value as without them
        let points = "uncertainty 0.002\npoint 0 1 2 5 0.3 typed 7\npoint 0 1 - 9 1.3 measured 8\n\
                      point 12 15 - 4 0 measured 9\n";
        let on = UserCal::parse(&format!("on yes\n{points}"));
        assert!(on.points.iter().all(|p| p.uncertainty == Some((0.002, 0.0))) && on.uses.is_empty());
        assert_eq!(on.choice(0, 1, Value::Factory(2), true), Choice::Mine(1));
        assert!(power_point(&on, POWER_VOLTS_ZERO).is_some());
        let off = UserCal::parse(&format!("on no\n{points}"));
        assert_eq!(off.choice(0, 1, Value::Factory(2), true), Choice::Factory);
        assert_eq!(off.choice(0, 1, Value::Own(1.3), false), Choice::Inactive);
        assert!(power_point(&off, POWER_VOLTS_ZERO).is_none(), "power's have no choice to be off by");
        assert_eq!((off.points.len(), UserCal::parse(&off.text())), (2, off), "kept, to be chosen again");
        let odd = UserCal::parse("on no\npoint 0 0 - x 1 measured 0\nwhat now\nuncertainty -1\nuse 0 0 - x 3\n");
        assert!(odd.points.is_empty() && odd.uses.is_empty());
        assert_eq!(UserCal::parse(""), UserCal::default(), "no file: nothing in it");
    }

    /// The records of a file: those of its function and range, two at least.
    #[test]
    fn a_file_parses() {
        let rec = |f: u32, r: u32, c: f64, v: f64| {
            [f.to_le_bytes().as_slice(), &r.to_le_bytes(), &c.to_le_bytes(), &v.to_le_bytes()].concat()
        };
        let b = [rec(0, 0, 1.0, 0.0), rec(0, 0, 2.0, 100.0), rec(0, 1, 3.0, 1.0)].concat();
        assert_eq!(parse(&b, 0, 0).unwrap().len(), 2);
        assert!(parse(&b, 0, 1).is_none(), "one point is no calibration");
    }

    /// Along the lines both ways, the outer ones carried on; the count back from a reference is the count.
    #[test]
    fn along_the_lines_both_ways() {
        let pts = [
            Point { count: 18_382.0, reference: 0.0 },
            Point { count: 5_867_719.0, reference: 100.0 },
            Point { count: -5_831_003.0, reference: -100.0 },
        ];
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

    /// The stack's points and the heap's (past [`ALONG_ON_STACK`]) read alike: the rule sorted and walked as always,
    /// whatever order the points come in and wherever `x` lies.
    #[test]
    fn along_reads_the_same_on_the_stack_and_on_the_heap() {
        let reference = |mut v: Vec<(f64, f64)>, x: f64| {
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            let i = v.windows(2).position(|w| x <= w[1].0).unwrap_or(v.len() - 2);
            let (a, b) = (v[i], v[i + 1]);
            if (b.0 - a.0).abs() < f64::EPSILON {
                a.1
            } else {
                a.1 + (x - a.0) / (b.0 - a.0) * (b.1 - a.1)
            }
        };
        for n in [2usize, 3, 16, 17, 40] {
            // out of order, with one x twice
            let v: Vec<(f64, f64)> =
                (0..n).map(|i| (((i * 7) % n) as f64 * 10.0 - 50.0, (i * i) as f64 * 0.5)).collect();
            let mut v = v;
            v.push(v[0]);
            for k in -30..=30 {
                let x = k as f64 * 13.7;
                assert_eq!(along(v.iter().copied(), x), Some(reference(v.clone(), x)), "{n} points at {x}");
            }
        }
    }

    /// The files' mapping: frequency, period and the sensor read by none; DC current's 3 A by 1 A's; without a factory
    /// file that goes to 10 A, 10 A and AC current's 3 A by the points worked out. The top ohm range's file is written
    /// for 100 MOhm.
    #[test]
    fn the_files_ranges_read_by() {
        use WireFunction::{Aci, Cont, Dci, Dcv, Freq, Ohm2, Ohm4};
        assert_eq!(file_of(Freq, 0), None);
        assert_eq!(file_of(Dcv, 1), Some((0, 1)));
        assert_eq!(file_of(Cont, 3), Some((7, 0)));
        assert_eq!([4, 5, 6].map(|r| file_of(Dci, r)), [Some((2, 4)), Some((2, 4)), Some((2, WORKED_OUT))]);
        assert_eq!([4, 5, 6].map(|r| file_of(Aci, r)), [Some((3, 4)), Some((3, WORKED_OUT)), Some((3, WORKED_OUT))]);
        assert_eq!([4, 5, 6].map(|r| file_full_scale(Dci, r)), [1.0, 1.0, 10.0]);
        assert_eq!([4, 5, 6].map(|r| file_full_scale(Aci, r)), [1.0, 10.0, 10.0]);
        assert_eq!(file_full_scale(Dcv, 0), 0.1);
        for f in [Ohm2, Ohm4] {
            assert_eq!([5, 6].map(|r| file_full_scale(f, r)), [1e7, 1e8]);
        }
    }

    /// 10 A's points come out of the three ranges' below it. The board is made up: a small and a big shunt, each read
    /// through an amplifier and straight to the converter, both ways with an offset of their own.
    #[test]
    fn ten_amps_come_out_of_the_ranges_below() {
        const SMALL: f64 = 3.3;
        const BIG: f64 = 0.009;
        let points = |ohms: f64, amplified: bool, amps: &[f64], units_an_ampere: f64| -> Vec<Point> {
            let (offset, a_volt) = if amplified { (-2000.0, 1.8e8) } else { (150.0, 1.8e7) };
            amps.iter().map(|a| Point { count: offset + a * ohms * a_volt, reference: a * units_an_ampere }).collect()
        };
        let ten_ma = points(SMALL, true, &[0.0, 0.01, -0.01], 1000.0);
        let hundred_ma = points(SMALL, false, &[0.0, 0.1, -0.1], 1000.0);
        let one_a = points(BIG, true, &[0.0, 1.0, -1.0], 1.0);
        let at = [0.0, 3.0, 10.0, -10.0];
        let out = ten_amps(&ten_ma, &hundred_ma, &one_a, &at).unwrap();
        for (p, on_the_board) in out.iter().zip(points(BIG, false, &at, 1.0)) {
            assert_eq!(p.reference, on_the_board.reference);
            assert!((p.count - on_the_board.count).abs() < 1e-3, "{p:?} for {on_the_board:?}");
        }
        assert_eq!(ten_amps(&[], &hundred_ma, &one_a, &at), None);
    }

    #[test]
    fn the_users_file_sits_beside_the_settings() {
        assert_eq!(
            user_file_beside(Path::new("/data/opendm858/state.txt")),
            PathBuf::from("/data/opendm858/calibration.txt")
        );
    }
}
