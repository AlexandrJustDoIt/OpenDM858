// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The settings' Calibration section: each range's values - the factory's points, values of the user's own and the
//! places at 130 % - with the user's measurements at each, as many as they take, and what each value reads by
//! ([`opendm858_hal::dm858::calibration`]: the decode reads by the same), kept in a file beside the settings and handed
//! to the decode as they change; the measurement popup that takes and edits a measurement - the meter on the range at
//! Slow, the user's reference on the input, the mean of [`STEP_N`] readings' counts, the reference's exact value and
//! uncertainty; power's steps, each against the meter's own DC volts or DC current ([`PowerJob`]); and the export to
//! the USB stick.

use log::{error, info};
use std::path::{Path, PathBuf};

use opendm858_dmm::core::config::{FilterKind, FilterSpec};
use opendm858_dmm::core::math::Calculation;
use opendm858_dmm::core::Status;
use opendm858_dmm::{Function, Range, Rate, Reading};
use opendm858_hal::dm858::calibration::{self as hal, How, Point, UserCal, UserPoint};
use opendm858_hal::dm858::frontend::{Debug, DebugReply, PowerCounts};
use opendm858_hal::dm858::{range, stock_config};

use super::App;

/// The readings a measured point is the mean of: the calibration's own count, which the spec's scatter term divides by.
pub const STEP_N: usize = hal::MEASURED_READINGS;

/// The functions read by a calibration file, in the section's order (frequency and period are counted against the
/// crystal; the sensor has no file).
pub const FUNCTIONS: [Function; 9] = [
    Function::Dcv,
    Function::Acv,
    Function::Dci,
    Function::Aci,
    Function::Ohm2,
    Function::Ohm4,
    Function::Cap,
    Function::Cont,
    Function::Diode,
];

/// The section's categories, in its order: a function each, resistance's two under `Ohm2` (power is a page of its own
/// after them).
pub const CATEGORIES: [Function; 8] = [
    Function::Dcv,
    Function::Acv,
    Function::Dci,
    Function::Aci,
    Function::Ohm2,
    Function::Cap,
    Function::Cont,
    Function::Diode,
];

/// The category a function's ranges are under: resistance's 4-wire with its 2-wire.
pub const fn category(f: Function) -> Function {
    match f {
        Function::Ohm4 => Function::Ohm2,
        f => f,
    }
}

/// The functions a category holds: its own, or resistance's two.
pub fn category_functions(f: Function) -> &'static [Function] {
    match category(f) {
        Function::Ohm2 => &[Function::Ohm2, Function::Ohm4],
        Function::Dcv => &[Function::Dcv],
        Function::Acv => &[Function::Acv],
        Function::Dci => &[Function::Dci],
        Function::Aci => &[Function::Aci],
        Function::Cap => &[Function::Cap],
        Function::Cont => &[Function::Cont],
        Function::Diode => &[Function::Diode],
        _ => &[],
    }
}

/// A category's name on its row and over its page.
pub const fn category_name(f: Function) -> &'static str {
    match category(f) {
        Function::Ohm2 => "Resistance",
        f => function_name(f),
    }
}

/// The word scripts open a category's page by: `dcv`, `res`.
pub fn category_word(f: Function) -> String {
    match category(f) {
        Function::Ohm2 => "res".into(),
        f => f.name().to_ascii_lowercase(),
    }
}

/// A function's name over its card.
pub const fn function_name(f: Function) -> &'static str {
    match f {
        Function::Dcv => "DC volts",
        Function::Acv => "AC volts",
        Function::Dci => "DC current",
        Function::Aci => "AC current",
        Function::Ohm2 => "Resistance 2-wire",
        Function::Ohm4 => "Resistance 4-wire",
        Function::Cap => "Capacitance",
        Function::Cont => "Continuity",
        Function::Diode => "Diode",
        Function::Period => "Period",
        Function::Freq => "Frequency",
        Function::Sensor => "Temperature",
        Function::DcPower => "DC power",
        Function::AcPower => "AC power",
    }
}

/// The largest value a range's page takes, as a share of its end ([`CalRange::end`]).
pub const MOST: f64 = 1.5;

/// A range with a calibration file: a function and the meter's range index (0 for those with one range).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CalRange {
    pub function: Function,
    pub range: u8,
}

impl CalRange {
    pub const fn new(function: Function, range: u8) -> Self {
        Self { function, range }
    }

    /// A function's ranges, the smallest first.
    fn of(f: Function) -> impl Iterator<Item = Self> {
        (0..range::range_count(f.wire()).max(1) as u8).map(move |r| Self::new(f, r))
    }

    /// The meter's ranges with a file of their own, a function's in turn. Where two read by one file the larger stands
    /// for both: every value of theirs fits on it.
    pub fn all() -> Vec<Self> {
        let mut out: Vec<Self> = Vec::new();
        for at in FUNCTIONS.into_iter().flat_map(Self::of).filter(|at| at.file().is_some()) {
            match out.iter_mut().find(|o| o.file() == at.file()) {
                Some(o) => *o = at,
                None => out.push(at),
            }
        }
        out
    }

    /// Its file: the function and range of `cali_{f}_{r}.cal`.
    pub fn file(self) -> Option<(u8, u8)> {
        hal::file_of(self.function.wire(), self.range as i8)
    }

    /// The full scale its file's references are written for, in the function's plain unit.
    pub fn file_fs(self) -> f64 {
        hal::file_full_scale(self.function.wire(), self.range as i8)
    }

    /// Where its page ends, in the function's plain unit: its file's full scale, but a current range's own. 3 A of DC
    /// current goes past its file's 1 A, and AC current's file past a meter's 3 A.
    pub fn end(self) -> f64 {
        match self.function {
            Function::Dci | Function::Aci => range::full_scale(self.function.wire(), self.range as i8),
            _ => self.file_fs(),
        }
    }

    /// Its factory points and the file's path; none without a file.
    pub fn factory(self) -> Option<(Vec<Point>, String)> {
        let (f, r) = self.file()?;
        hal::factory(f, r)
    }

    /// The factory's largest reference: the range's full scale in the file's unit.
    fn full(self) -> Option<f64> {
        self.factory().map(|(p, _)| hal::full_of(&p)).filter(|f| *f > 0.0)
    }

    /// A reference in the file's unit, in the function's plain unit; and back.
    pub fn to_plain(self, reference: f64) -> f64 {
        self.full().map_or(f64::NAN, |full| reference * self.file_fs() / full)
    }

    pub fn to_file(self, plain: f64) -> f64 {
        self.full().map_or(f64::NAN, |full| plain * full / self.file_fs())
    }

    /// The word scripts use: `dcv-0`.
    pub fn word(self) -> String {
        format!("{}-{}", self.function.name().to_ascii_lowercase(), self.range)
    }

    pub fn parse(word: &str) -> Option<Self> {
        let (f, r) = word.trim().rsplit_once('-')?;
        let function = FUNCTIONS.into_iter().find(|x| x.name().eq_ignore_ascii_case(f))?;
        Some(Self::new(function, r.parse().ok()?))
    }

    /// Its name on the section's row: the full scale of each range that reads by its file (`100 mV`, `1 A and 3 A`).
    pub fn label(self) -> String {
        let units = crate::keyboard::units_of(self.function.unit());
        match self.function {
            Function::Cont => crate::keyboard::si_text(1000.0, units),
            Function::Diode => crate::keyboard::si_text(2.0, units),
            f => Self::of(f)
                .filter(|at| at.file() == self.file())
                .map(|at| crate::keyboard::si_text(range::full_scale(f.wire(), at.range as i8), units))
                .collect::<Vec<_>>()
                .join(" and "),
        }
    }

    /// Its name on its page's title: `DC volts, 100 mV`.
    pub fn title(self) -> String {
        format!("{}, {}", function_name(self.function), self.label())
    }

    /// Its references may be negative (DC volts and current).
    pub fn two_way(self) -> bool {
        matches!(self.function, Function::Dcv | Function::Dci)
    }

    /// The places it offers at 130 % of its full scale: the ranges that show to 140 % set by hand (`range::shown_to`)
    /// - DC volts both ways, AC volts up.
    pub fn places(self) -> &'static [f64] {
        match (self.function, self.range) {
            (Function::Dcv, 0..=2) => &[1.3, -1.3],
            (Function::Acv, 0 | 1) => &[1.3],
            _ => &[],
        }
    }

    /// The meter's range for it.
    pub fn range_setting(self) -> Range {
        if self.function.has_ranges() && range::range_count(self.function.wire()) > 1 {
            Range::Index(self.range)
        } else {
            Range::Auto
        }
    }
}

/// A value of a range's page: a factory point's (its index in the file), one of the user's own (its nominal value in
/// the file's unit, as the float's bits), or a place at 130 % nobody has measured (its index among the range's places).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValueKey {
    Factory(u8),
    Own(u64),
    Place(u8),
}

/// A value of a range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ValueRef {
    pub at: CalRange,
    pub value: ValueKey,
}

/// A measurement of the user's on a range, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MeasRef {
    pub at: CalRange,
    pub id: u32,
}

/// A measurement as its page shows it: its number; the reference's exact value (the plain unit); its count and their
/// spread; how and when it was made; its reference's uncertainty (% of the value and a floor in the plain unit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meas {
    pub id: u32,
    pub reference: f64,
    pub count: f64,
    pub spread: f64,
    pub how: How,
    pub when: u64,
    pub uncertainty: Option<(f64, f64)>,
}

/// A value as its page shows it: which it is, its nominal value (the plain unit), the factory's count at it (a factory
/// point's), the user's measurements at it (the newest first), and what it reads by.
#[derive(Clone, Debug, PartialEq)]
pub struct ValueView {
    pub key: ValueKey,
    pub nominal: f64,
    pub factory: Option<f64>,
    pub mine: Vec<Meas>,
    pub choice: hal::Choice,
}

/// The measurement popup's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopTab {
    Measurement,
    Help,
}

/// Where a measured one is: nothing read yet (the reading now shows), reading, read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopPhase {
    Set,
    Run,
    Done,
}

/// The measurement popup: a new measurement at a value (`added`: at a value of the user's own whose nominal the popup
/// asks for) or one of the user's edited (`edit`, its number). Its fields: how it is made, the reference's exact value
/// (the plain unit), the reference's uncertainty (% of the value and a floor in the plain unit), the count and the
/// readings' spread; whether the count is a reading's (`read`) and was read here (`taken`); where its readings are.
/// The meter is on the range at Slow, its filter and dB off, while it shows ([`App::cal_pop_open`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Popup {
    pub value: ValueRef,
    pub edit: Option<u32>,
    pub added: bool,
    pub tab: PopTab,
    pub how: How,
    pub reference: f64,
    pub pct: Option<f64>,
    pub floor: Option<f64>,
    pub count: Option<f64>,
    pub spread: f64,
    pub read: bool,
    pub taken: bool,
    pub phase: PopPhase,
    pub got: Vec<f64>,
    /// the newest reading taken in: not again
    pub seen: u64,
    /// an edited one's date
    pub when: u64,
    was: (Function, Range, Rate),
    guard: Guard,
}

impl Popup {
    /// The reference's uncertainty is typed, both its terms.
    pub fn ready(&self) -> bool {
        self.pct.is_some() && self.floor.is_some()
    }

    /// OK keeps it: the uncertainty typed, and a count - typed, or read.
    pub fn can_ok(&self) -> bool {
        self.ready() && self.count.is_some() && (self.how == How::Typed || self.phase == PopPhase::Done)
    }
}

/// The measurement popup as it shows ([`App::pop_view`]): its tab; its title (the value) and what it is for; the
/// value's box (a new value's); how it is made and whether it reads now; the boxes' texts (empty: not given) and the
/// line under the uncertainty; the last row - its name, its line, its value large, the readings' share (-1: none), a
/// typed count's box; OK possible; help's wiring and paragraphs.
#[derive(Clone, Debug, PartialEq)]
pub struct PopView {
    pub tab: PopTab,
    pub title: String,
    pub sub: String,
    pub added: bool,
    pub value: String,
    pub typed: bool,
    pub how_note: String,
    pub running: bool,
    pub reference: String,
    pub pct: String,
    pub floor: String,
    pub unc_note: String,
    pub last_name: String,
    pub last_note: String,
    pub last_value: String,
    pub progress: f32,
    pub count: String,
    pub ok: bool,
    pub wiring: super::wiring::Wiring,
    pub help: Vec<String>,
}

/// What a calibration's readings turned off, to put back after: the user's filter, and dB or dBm (where one was on).
/// REL and the statistics never touch the counts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Guard {
    filter: FilterSpec,
    calc: Option<Calculation>,
}

/// Readings a measurement starts its count again on: no measurement where the reading stood (a gap, a range set by
/// hand), the input's path still settling, the filter filling or started again, readings lost.
pub(super) const NOT_STEADY: Status = Status::from_bits(
    Status::GAP.bits()
        | Status::RANGE_SET.bits()
        | Status::SETTLING.bits()
        | Status::FILTER_FILLING.bits()
        | Status::FILTER_RESET.bits()
        | Status::LOST.bits(),
);

/// Power's steps (the section's Power card): the zeros of every amps range and of the volts, every lead out; the volts'
/// scale against DC volts; AD2's reference ratio from 1 A up against DC current. Each takes the counts power's watch
/// gives ([`Debug::PowerCounts`]) - the reference read before them and again after, so a source that moves is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PowerJob {
    Zeros,
    Volts,
    Ratio,
}

impl PowerJob {
    pub const ALL: [PowerJob; 3] = [PowerJob::Zeros, PowerJob::Volts, PowerJob::Ratio];

    /// Its row's name in the section.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Zeros => "Zeros",
            Self::Volts => "Volts\u{2019} scale",
            Self::Ratio => "Amps\u{2019} reference ratio",
        }
    }

    /// Its page's title: `Power, zeros`.
    pub fn title(self) -> String {
        let n = self.name();
        format!("Power, {}{}", n[..1].to_lowercase(), &n[1..])
    }

    /// The word scripts use: `power-zeros`.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Zeros => "power-zeros",
            Self::Volts => "power-volts",
            Self::Ratio => "power-ratio",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|j| j.word().eq_ignore_ascii_case(word.trim()))
    }
}

/// Where a power step is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PowerPhase {
    /// Nothing measuring.
    Idle,
    /// `function`'s readings: the zeros' look at the inputs (nothing on them), or the reference - `after` power's
    /// counts the second time.
    Dc { function: Function, after: bool },
    /// DC power on an amps range, waiting for counts of its own: `since` when they first filled their window.
    Power { range: u8, since: Option<u64> },
}

/// What a power step measured, for SAVE.
#[derive(Clone, Debug, PartialEq)]
pub enum PowerResult {
    /// Each range's amps zero and the volts' (their mean over the ranges): counts over the converters' zero on AGND;
    /// the volts' spread over the ranges.
    Zeros { amps: Vec<(u8, f64)>, volts: f64, volts_spread: f64 },
    /// The reference (DC volts, the reading before power's count), power's count for it over the converters' zero,
    /// and what power read it as by the calibration in use.
    Volts { reference: f64, count: f64, read: f64 },
    /// The reference (DC current's), the range power read it on, the point AD2's ratio comes from, and what power read
    /// it as by the calibration in use.
    Ratio { reference: f64, range: u8, point: Point, read: f64 },
}

impl PowerResult {
    /// AD2's reference ratio the point makes.
    pub fn ratio(&self) -> Option<f64> {
        match self {
            Self::Ratio { point, .. } => Some(point.reference / point.count),
            _ => None,
        }
    }
}

/// Power's step while its page is open: what it measures, where it is, what it took and what came of it - a result to
/// SAVE, or why it was refused - and, while it measures, the meter's function, range, rate and SENSE to go back to.
#[derive(Clone, Debug, PartialEq)]
pub struct PowerStep {
    pub job: PowerJob,
    pub phase: PowerPhase,
    /// the phase's readings: the DC function's values, or power's volts (and `amps`) by the calibration in use
    pub got: Vec<f64>,
    amps: Vec<f64>,
    overloads: usize,
    seen: u64,
    /// when the phase began, on the meter's clock
    since: u64,
    /// the reference before power's counts, and the DC range it was read on
    before: Option<(f64, u8)>,
    /// power's counts taken: range, amps and volts over the converters' zero
    counts: Vec<(u8, f64, f64)>,
    /// what power read meanwhile: volts, amps
    read: Option<(f64, f64)>,
    pub result: Option<PowerResult>,
    pub refused: Option<String>,
    was: Option<(Function, Range, Rate, bool)>,
    guard: Option<Guard>,
}

impl PowerStep {
    fn new(job: PowerJob) -> Self {
        Self {
            job,
            phase: PowerPhase::Idle,
            got: Vec::new(),
            amps: Vec::new(),
            overloads: 0,
            seen: 0,
            since: 0,
            before: None,
            counts: Vec::new(),
            read: None,
            result: None,
            refused: None,
            was: None,
            guard: None,
        }
    }

    /// It measures.
    pub fn running(&self) -> bool {
        self.phase != PowerPhase::Idle
    }

    /// The readings its DC phase takes.
    pub fn wants(&self) -> usize {
        if self.job == PowerJob::Zeros {
            LOOK_N
        } else {
            STEP_N
        }
    }
}

/// The zeros' look at the inputs: this many readings of DC volts on 10 V and of DC current at Medium, and what is
/// nothing on them.
const LOOK_N: usize = 8;
const NOTHING_VOLTS: f64 = 0.05;
const NOTHING_AMPS: f64 = 1e-6;
/// Power's counts: those of a window wholly after they first filled (theirs is 32 updates, 1.7 s).
const COUNTS_N: u32 = 32;
const COUNTS_AFTER_NS: u64 = 1_800_000_000;
/// The volts power's scale is taken at; the least amps AD2's ratio is (a tenth of 1 A).
const SCALE_VOLTS: (f64, f64) = (1.0, 40.0);
const RATIO_AMPS: f64 = 0.1;
/// How far the reference may move between before and after: 0.2 % of it, a source that jumped. The reference is the
/// reading before: DC current right after DC power reads low for a while - 0.15 % at first and still 0.03 % after
/// 13 s, 2 A on one meter - so the reading after only checks.
const STEADY: f64 = 2e-3;
/// AD2's ratio wants the zeros of its ranges taken this long ago at most: power's zero there moves as currents warm
/// the meter - 10 counts, 3 mA on 3 A, over an afternoon on one meter - and the ratio takes a stale zero for gain.
const RATIO_ZEROS_MOST_S: u64 = 15 * 60;
/// A phase that has not finished in this long is given up: a start that never reads, a source taken away.
const PHASE_MOST_NS: u64 = 60_000_000_000;

/// Where the crystal's figure comes from, in a word (the export's table).
pub fn crystal_source_word(source: hal::CrystalSource) -> &'static str {
    match source {
        hal::CrystalSource::Yours => "mine",
        hal::CrystalSource::Timed => "timed",
        hal::CrystalSource::Kept => "kept",
        hal::CrystalSource::Factory => "factory",
        hal::CrystalSource::Nominal => "nominal",
    }
}

/// Power's amps ranges, 100 uA up.
pub fn power_ranges() -> u8 {
    range::range_count(Function::DcPower.wire()) as u8
}

/// The first amps range power runs AD2 at its full reference on (1 A): the ratio's.
fn ratio_range() -> u8 {
    (0..power_ranges()).find(|r| stock_config::power_drops_ad2rg(*r as i8)).unwrap_or(0)
}

/// How long ago, in its largest whole unit: `40 s`, `12 min`, `3 h`, `2 days`.
fn age_text(s: u64) -> String {
    match s {
        0..60 => format!("{s} s"),
        60..3_600 => format!("{} min", s / 60),
        3_600..172_800 => format!("{} h", s / 3_600),
        _ => format!("{} days", s / 86_400),
    }
}

/// An amps range's name: `100 \u{b5}A`.
pub fn power_range_label(r: u8) -> String {
    crate::keyboard::si_text(
        range::full_scale(Function::Dci.wire(), r as i8),
        crate::keyboard::units_of(Function::Dci.unit()),
    )
}

/// The section's state: the user's calibration (as the decode has it), its file, the measurement popup, power's step,
/// the last export's folder.
#[derive(Clone, Debug, Default)]
pub struct Calibration {
    pub user: UserCal,
    /// The calibration the meter reads by, which `user` is handed to (`CoreMeter::calibration`).
    pub in_force: hal::InForce,
    file: Option<PathBuf>,
    pub pop: Option<Popup>,
    pub power: Option<PowerStep>,
    pub exported: Option<String>,
}

impl Calibration {
    /// The user's calibration from its file beside the settings (none there: on, no points), handed to the decode.
    pub fn load(state_file: Option<&Path>, in_force: hal::InForce) -> Self {
        let file = state_file.map(hal::user_file_beside);
        let user = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map_or_else(UserCal::default, |t| UserCal::parse(&t));
        in_force.set_user(user.clone());
        Self { user, in_force, file, pop: None, power: None, exported: None }
    }

    /// Power's point of the user's (hal::POWER_FILE): an amps range's zero, the volts' zero or their scale - in the
    /// place of the one before it.
    pub fn set_power(&mut self, range: u8, point: Point, now: u64) {
        self.user.points.retain(|p| !(p.function == hal::POWER_FILE && p.range == range));
        let id = self.user.next_id();
        let p = UserPoint {
            function: hal::POWER_FILE,
            range,
            over: None,
            at: point.reference,
            point,
            how: How::Measured,
            when: now,
            id,
            spread: 0.0,
            uncertainty: None,
        };
        self.user.points.push(p);
        self.store();
    }

    /// How many of power's points are the user's.
    pub fn power_count(&self) -> usize {
        self.user.points.iter().filter(|p| p.function == hal::POWER_FILE).count()
    }

    /// Power back to its nominal zeros and scales: the user's power points go.
    pub fn power_reset(&mut self) {
        self.user.points.retain(|p| p.function != hal::POWER_FILE);
        self.store();
    }

    /// Hands the user's calibration to the decode and writes its file (where there is one).
    fn store(&mut self) {
        self.in_force.set_user(self.user.clone());
        if let Some(f) = &self.file {
            // (whole or not at all: a power cut while it writes keeps the measurements before, never half of them)
            if let Err(e) = crate::fsio::write_atomic(f, self.user.text().as_bytes()) {
                error!("the calibration was not saved: {}: {e}", f.display());
            }
        }
    }

    /// A range's values as its page shows them, the largest nominal first: the factory's points, the user's own values,
    /// and the places at 130 % nobody has measured (a value of the user's within 5 % of the range from one fills it).
    pub fn values(&self, at: CalRange) -> Vec<ValueView> {
        let (Some((factory, _)), Some((f, r))) = (at.factory(), at.file()) else { return Vec::new() };
        let meas = |v: hal::Value| -> Vec<Meas> {
            self.user
                .at(f, r, v)
                .into_iter()
                .map(|p| Meas {
                    id: p.id,
                    reference: at.to_plain(p.point.reference),
                    count: p.point.count,
                    spread: p.spread,
                    how: p.how,
                    when: p.when,
                    uncertainty: p.uncertainty,
                })
                .collect()
        };
        let mut out: Vec<ValueView> = factory
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let v = hal::Value::Factory(i as u8);
                ValueView {
                    key: ValueKey::Factory(i as u8),
                    nominal: at.to_plain(p.reference),
                    factory: Some(p.count),
                    mine: meas(v),
                    choice: self.user.choice(f, r, v, true),
                }
            })
            .collect();
        let mut own: Vec<f64> = Vec::new();
        for p in self.user.of(f, r) {
            if let hal::Value::Own(a) = p.value() {
                if !own.iter().any(|o| hal::Value::Own(*o) == hal::Value::Own(a)) {
                    own.push(a);
                }
            }
        }
        for a in own {
            let v = hal::Value::Own(a);
            out.push(ValueView {
                key: ValueKey::Own(a.to_bits()),
                nominal: at.to_plain(a),
                factory: None,
                mine: meas(v),
                choice: self.user.choice(f, r, v, false),
            });
        }
        let fs = at.file_fs();
        for (s, share) in at.places().iter().enumerate() {
            let place = share * fs;
            if !out.iter().any(|v| (v.nominal - place).abs() < 0.05 * fs) {
                out.push(ValueView {
                    key: ValueKey::Place(s as u8),
                    nominal: place,
                    factory: None,
                    mine: Vec::new(),
                    choice: hal::Choice::Inactive,
                });
            }
        }
        // (what a file holds past the meter's top range: nothing there can take it)
        out.retain(|v| v.nominal.abs() <= MOST * at.end());
        out.sort_by(|a, b| b.nominal.total_cmp(&a.nominal));
        out
    }

    /// A value's nominal, the plain unit: a factory point's reference, the user's value, a place's 130 %.
    pub fn nominal(&self, v: ValueRef) -> f64 {
        match v.value {
            ValueKey::Factory(i) => {
                v.at.factory()
                    .and_then(|(f, _)| f.get(usize::from(i)).map(|p| v.at.to_plain(p.reference)))
                    .unwrap_or(f64::NAN)
            }
            ValueKey::Own(bits) => v.at.to_plain(f64::from_bits(bits)),
            ValueKey::Place(s) => v.at.places().get(usize::from(s)).map_or(f64::NAN, |share| share * v.at.file_fs()),
        }
    }

    /// The value a nominal (the plain unit) is on a range: one it already has within a millionth of its full scale -
    /// a factory point, a value of the user's, a place - else a new value of the user's own.
    pub fn key_at(&self, at: CalRange, nominal: f64) -> ValueKey {
        let tol = 1e-6 * at.file_fs();
        self.values(at)
            .into_iter()
            .find(|v| (v.nominal - nominal).abs() <= tol)
            .map_or(ValueKey::Own(at.to_file(nominal).to_bits()), |v| v.key)
    }

    /// The value as the user's calibration keys it: a place's is a value of the user's own at 130 %.
    fn hal_value(&self, v: ValueRef) -> Option<hal::Value> {
        match v.value {
            ValueKey::Factory(i) => Some(hal::Value::Factory(i)),
            ValueKey::Own(bits) => Some(hal::Value::Own(f64::from_bits(bits))),
            ValueKey::Place(_) => Some(hal::Value::Own(v.at.to_file(self.nominal(v))))
                .filter(|x| matches!(x, hal::Value::Own(a) if a.is_finite())),
        }
    }

    /// A measurement and the value it is at.
    pub fn meas(&self, m: MeasRef) -> Option<(ValueRef, Meas)> {
        self.values(m.at)
            .into_iter()
            .find_map(|v| v.mine.iter().find(|x| x.id == m.id).map(|x| (ValueRef { at: m.at, value: v.key }, *x)))
    }

    /// A value made to read by `choice` - a measurement of the user's, the factory's point, or nothing (inactive).
    /// Refused where the range would keep fewer than two points.
    pub fn choose(&mut self, v: ValueRef, choice: hal::Choice) -> Result<(), &'static str> {
        let (Some((f, r)), Some(hv), Some(_)) = (v.at.file(), self.hal_value(v), v.at.factory()) else {
            return Err("No calibration file for this range");
        };
        let mut next = self.user.clone();
        next.set_choice(f, r, hv, Some(choice));
        self.take(next, v.at)
    }

    /// `next` as the user's calibration from now on, unless it takes one of the two points from `at` a line needs.
    fn take(&mut self, next: UserCal, at: CalRange) -> Result<(), &'static str> {
        if let (Some((f, r)), Some((factory, _))) = (at.file(), at.factory()) {
            let points = |cal: &UserCal| hal::pick(&factory, f, r, cal).0.len();
            if points(&next) < points(&self.user).min(2) {
                return Err("A range needs two points at least");
            }
        }
        self.user = next;
        self.store();
        Ok(())
    }

    /// A new measurement at a value, made `how` at `now`: the reference's exact value (the plain unit), its count and
    /// the readings' spread, the reference's uncertainty. The value reads by it from now on. Its number.
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        v: ValueRef,
        reference: f64,
        count: f64,
        spread: f64,
        how: How,
        uncertainty: Option<(f64, f64)>,
        now: u64,
    ) -> Option<u32> {
        let (f, r) = v.at.file()?;
        let hv = self.hal_value(v)?;
        let (over, at) = match hv {
            hal::Value::Factory(i) => (Some(i), v.at.factory()?.0.get(usize::from(i))?.reference),
            hal::Value::Own(a) => (None, a),
        };
        let id = self.user.next_id();
        let point = Point { count, reference: v.at.to_file(reference) };
        self.user.points.push(UserPoint {
            function: f,
            range: r,
            over,
            at,
            point,
            how,
            when: now,
            id,
            spread,
            uncertainty,
        });
        self.user.set_choice(f, r, hv, None);
        self.store();
        Some(id)
    }

    /// A measurement changed: the reference's exact value (the plain unit), its count and the readings' spread, how it
    /// was made, the reference's uncertainty; `now` where it was read again - its date the new reading's.
    #[allow(clippy::too_many_arguments)]
    pub fn edit(
        &mut self,
        m: MeasRef,
        reference: f64,
        count: f64,
        spread: f64,
        how: How,
        uncertainty: Option<(f64, f64)>,
        now: Option<u64>,
    ) {
        let to_file = m.at.to_file(reference);
        if let Some(p) = self.user.points.iter_mut().find(|p| p.id == m.id) {
            p.point = Point { count, reference: to_file };
            p.spread = spread;
            p.how = how;
            p.uncertainty = uncertainty;
            if let Some(t) = now {
                p.when = t;
            }
            self.store();
        }
    }

    /// A measurement deleted: a value that read by it goes back to its default (its newest left, else the factory's).
    /// Refused where the range would keep fewer than two points.
    pub fn delete(&mut self, m: MeasRef) -> Result<(), &'static str> {
        let mut next = self.user.clone();
        let Some(k) = next.points.iter().position(|p| p.id == m.id) else { return Ok(()) };
        let p = next.points.remove(k);
        next.uses.retain(|u| !(u.function == p.function && u.range == p.range && u.choice == hal::Choice::Mine(m.id)));
        self.take(next, m.at)
    }

    /// A range back to the factory's: each value with a factory point reads by it, the others by nothing; the user's
    /// measurements stay, to be chosen again.
    pub fn reset(&mut self, at: CalRange) {
        let Some((f, r)) = at.file() else { return };
        for v in self.values(at).into_iter().filter(|v| !matches!(v.key, ValueKey::Place(_))) {
            let choice = if v.factory.is_some() { hal::Choice::Factory } else { hal::Choice::Inactive };
            if let Some(hv) = self.hal_value(ValueRef { at, value: v.key }) {
                self.user.set_choice(f, r, hv, Some(choice));
            }
        }
        self.store();
    }

    /// How many of a range's values read by a measurement of the user's.
    pub fn yours(&self, at: CalRange) -> usize {
        self.values(at).iter().filter(|v| matches!(v.choice, hal::Choice::Mine(_))).count()
    }

    /// How many of a range's values read by nothing (the places nobody has measured aside).
    pub fn inactive(&self, at: CalRange) -> usize {
        self.values(at)
            .iter()
            .filter(|v| v.choice == hal::Choice::Inactive && !matches!(v.key, ValueKey::Place(_)))
            .count()
    }

    /// The date of a range's newest measurement of the user's, seconds since 1970.
    pub fn newest(&self, at: CalRange) -> Option<u64> {
        let (f, r) = at.file()?;
        self.user.of(f, r).map(|p| p.when).max()
    }

    /// The uncertainty a new measurement on a range starts with: that of the newest there with one (most likely the
    /// same reference again).
    pub fn last_uncertainty(&self, at: CalRange) -> Option<(f64, f64)> {
        let (f, r) = at.file()?;
        self.user
            .of(f, r)
            .filter(|p| p.uncertainty.is_some())
            .max_by_key(|p| (p.when, p.id))
            .and_then(|p| p.uncertainty)
    }

    /// The crystal's error as the user measured it, ppb (`None`: back to the meter's own figure).
    pub fn set_crystal(&mut self, ppb: Option<i64>, now: u64) {
        self.user.crystal = ppb.map(|p| (p, now));
        self.store();
    }
}

impl App {
    /// Now, as a calibration edit is stamped: seconds since 1970.
    pub(super) fn cal_now(&self) -> u64 {
        u64::try_from(self.clock.unix_ns() / 1_000_000_000).unwrap_or(0)
    }

    /// The measurement popup on a value: a new measurement (`edit` none; `added`: at a value of the user's own, its
    /// nominal asked for in the popup) or one of the user's edited. The meter goes to the range at Slow, its filter and
    /// dB off; a new one's reference starts at the nominal value, its uncertainty at the newest measurement's there.
    pub(super) fn cal_pop_open(&mut self, value: ValueRef, edit: Option<u32>, added: bool) {
        self.cal_pop_close();
        let at = value.at;
        let existing = edit.and_then(|id| self.cal.meas(MeasRef { at, id })).map(|(_, m)| m);
        let guard = self.cal_guard();
        let s = self.meter.settings();
        let was = (s.function, s.range, s.rate);
        if s.function != at.function {
            self.meter.set_function(at.function);
            self.last = None;
            self.display.reset();
        }
        let _ = self.meter.set_range(at.range_setting());
        self.meter.set_rate(Rate::Slow);
        let unc = existing.map_or_else(|| self.cal.last_uncertainty(at), |m| m.uncertainty);
        let read = existing.is_some_and(|m| m.how == How::Measured);
        self.cal.pop = Some(Popup {
            value,
            edit: existing.map(|m| m.id),
            added,
            tab: PopTab::Measurement,
            how: existing.map_or(How::Measured, |m| m.how),
            reference: existing.map_or_else(|| self.cal.nominal(value), |m| m.reference),
            pct: unc.map(|u| u.0),
            floor: unc.map(|u| u.1),
            count: existing.map(|m| m.count),
            spread: existing.map_or(0.0, |m| m.spread),
            read,
            taken: false,
            phase: if read { PopPhase::Done } else { PopPhase::Set },
            got: Vec::new(),
            seen: 0,
            when: existing.map_or(0, |m| m.when),
            was,
            guard,
        });
        self.push_overlay(super::overlay::Overlay::Measure);
    }

    /// The popup gone (OK, CANCEL, Back, a page left): the meter back to its function, range and rate, its filter and
    /// dB as they were.
    pub(super) fn cal_pop_close(&mut self) {
        let Some(p) = self.cal.pop.take() else { return };
        self.overlays.retain(|o| !matches!(o, super::overlay::Overlay::Measure));
        let (function, range, rate) = p.was;
        if self.meter.settings().function != function {
            self.meter.set_function(function);
            self.last = None;
            self.display.reset();
        }
        let _ = self.meter.set_range(range);
        self.meter.set_rate(rate);
        self.cal_unguard(p.guard);
    }

    /// A calibration's readings as the converter gives them: the user's filter off, and dB or dBm off (they change
    /// the reading's value, which the step shows). What was on, to put back.
    pub(super) fn cal_guard(&mut self) -> Guard {
        let filter = self.meter.filter();
        if filter.kind != FilterKind::Off {
            self.meter.set_filter(FilterSpec { kind: FilterKind::Off, ..filter });
        }
        let calc = self.meter.calculation();
        let calc = matches!(calc, Calculation::Db | Calculation::Dbm).then(|| {
            let _ = self.meter.set_calculation(Calculation::None);
            calc
        });
        Guard { filter, calc }
    }

    /// The filter and dB or dBm back as they were - unless they were changed meanwhile: that change stands.
    pub(super) fn cal_unguard(&mut self, g: Guard) {
        if g.filter.kind != FilterKind::Off && self.meter.filter().kind == FilterKind::Off {
            self.meter.set_filter(g.filter);
        }
        if let Some(c) = g.calc.filter(|_| self.meter.calculation() == Calculation::None) {
            let _ = self.meter.set_calculation(c);
        }
    }

    /// MEASURE: the next [`STEP_N`] steady readings of the range make the count - again as often as wanted; nothing is
    /// kept before OK.
    pub(super) fn cal_pop_measure(&mut self) {
        let seen = self.meter.reading().map_or(0, |r| r.timestamp_ns);
        if let Some(p) = self.cal.pop.as_mut().filter(|p| p.how == How::Measured) {
            p.phase = PopPhase::Run;
            p.got.clear();
            p.seen = seen;
        }
    }

    /// A frame of the popup: while it reads, each new reading of its range once - one that is no measurement (an
    /// overload, a range the meter left, the input still settling) starts the count again. Its overlay gone, the meter
    /// goes back.
    pub(super) fn cal_pop_tick(&mut self) {
        if self.cal.pop.is_some() && !self.overlays.iter().any(|o| matches!(o, super::overlay::Overlay::Measure)) {
            self.cal_pop_close();
            return;
        }
        let Some(r) = self.meter.reading() else { return };
        let Some(p) = self.cal.pop.as_mut() else { return };
        if p.phase != PopPhase::Run || r.timestamp_ns == p.seen {
            return;
        }
        p.seen = r.timestamp_ns;
        let at = p.value.at;
        let ours =
            r.function == at.function && (at.range_setting() == Range::Auto || r.range == Range::Index(at.range));
        // (the converter's count, before the filter and dB: none where no points decode the range)
        let count = r.count.filter(|c| c.is_finite());
        let Some(count) = count.filter(|_| ours && !r.overload && !r.status.intersects(NOT_STEADY)) else {
            p.got.clear();
            return;
        };
        p.got.push(count);
        if p.got.len() < STEP_N {
            return;
        }
        let n = p.got.len() as f64;
        let mean = p.got.iter().sum::<f64>() / n;
        p.spread = (p.got.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
        p.count = Some(mean);
        p.phase = PopPhase::Done;
        p.read = true;
        p.taken = true;
    }

    /// How a measurement is made: Measured (MEASURE reads it) or Typed (its count from a record). Not while it reads.
    pub(super) fn cal_pop_how(&mut self, how: How) {
        if let Some(p) = self.cal.pop.as_mut().filter(|p| p.phase != PopPhase::Run && p.how != how) {
            p.how = how;
            if how == How::Measured {
                p.phase = if p.read { PopPhase::Done } else { PopPhase::Set };
            }
        }
    }

    /// OK: the measurement kept - a new one at its value, the value reading by it from now on, or the one edited
    /// changed (its date the new reading's where it was read again). The popup goes.
    pub(super) fn cal_pop_ok(&mut self) {
        let Some(p) = self.cal.pop.clone().filter(Popup::can_ok) else { return };
        let (Some(count), Some(pct), Some(floor)) = (p.count, p.pct, p.floor) else { return };
        let spread = if p.how == How::Typed { 0.0 } else { p.spread };
        let now = self.cal_now();
        let name = super::settings::cal_ref_text(p.value.at, self.cal.nominal(p.value));
        match p.edit {
            None => {
                self.cal.add(p.value, p.reference, count, spread, p.how, Some((pct, floor)), now);
                self.say(&format!("{name}: your new measurement is in use"));
            }
            Some(id) => {
                self.cal.edit(
                    MeasRef { at: p.value.at, id },
                    p.reference,
                    count,
                    spread,
                    p.how,
                    Some((pct, floor)),
                    p.taken.then_some(now),
                );
                self.say(&format!("{name}: the measurement is changed"));
            }
        }
        self.cal_pop_close();
    }

    /// The popup as it shows, while it is open ([`PopView`]).
    pub fn pop_view(&self) -> Option<PopView> {
        use super::settings::{cal_measured_text, cal_ref_text, count_text};
        let p = self.cal.pop.as_ref()?;
        let at = p.value.at;
        let nominal = self.cal.nominal(p.value);
        let units = crate::keyboard::units_of(at.function.unit());
        let (unit, factor) = crate::keyboard::si_unit(at.file_fs(), units);
        let (w, r) = (at.function.wire(), at.range as i8);
        // how far the factory's line is from the reference at a count: the correction, in the range's unit
        let correction = |count: f64| {
            hal::factory_reads(w, r, count)
                .map_or(String::new(), |f| format!("Correction {:+.4} {unit}", (p.reference - f) / factor))
        };
        let sub = match (p.edit, p.added) {
            (Some(_), _) => {
                let t = super::clock::Civil::local(p.when as i64, self.utc_offset_min);
                format!("Your measurement of {} {} {}, {}", t.day, t.month_short(), t.year, t.hour_minute())
            }
            (None, true) => format!("A new value on {}", at.title()),
            (None, false) => format!("A new measurement on {}", at.title()),
        };
        let (last_name, last_note, last_value, progress) = match (p.how, p.phase) {
            (How::Typed, _) => {
                ("Count", p.count.map_or("The converter\u{2019}s count for it".into(), correction), String::new(), -1.0)
            }
            (How::Measured, PopPhase::Run) => (
                "Measuring",
                format!("{} of {STEP_N} readings", p.got.len()),
                String::new(),
                p.got.len() as f32 / STEP_N as f32,
            ),
            (How::Measured, PopPhase::Done) => {
                let count = p.count.unwrap_or(f64::NAN);
                ("Count", correction(count), format!("{} \u{b1} {}", count_text(count), p.spread.round()), -1.0)
            }
            (How::Measured, PopPhase::Set) => {
                // the newest reading of the range: its count, and what the calibration in use reads it as
                let live = self
                    .newest
                    .as_ref()
                    .filter(|r| r.function == at.function && !r.overload)
                    .and_then(|r| r.count)
                    .filter(|c| c.is_finite());
                let value = live.and_then(|c| hal::value_at(w, r, c, &self.cal.user));
                let note = live.map_or("No reading yet".to_string(), |c| format!("Count {}", count_text(c)));
                ("Reading now", note, value.map_or("\u{2014}".to_string(), |v| cal_measured_text(at, v)), -1.0)
            }
        };
        let truth = cal_measured_text(at, p.reference);
        // (a zero: the input shorted, or nothing on it, as the function's zero is)
        let zero = nominal.abs() < 1e-9 * at.file_fs();
        let wiring = if zero { super::wiring::zero(at) } else { super::wiring::calibrating(at, Some(&truth)) };
        let how_note = match p.how {
            How::Typed => "You type its count, from a record",
            How::Measured if zero => super::wiring::zero_hint(at),
            How::Measured => "The meter reads your reference on the input",
        };
        let mut help = Vec::new();
        if p.added {
            help.push("Value: the point on the range this measurement is for, its card\u{2019}s title.".to_string());
        }
        help.push(format!(
            "How it\u{2019}s made: Measured - MEASURE has the meter read your reference {STEP_N} times, the filter and dB off and unsettled readings skipped, and take their mean count, again as often as you like. Typed - you type the count, from a record."
        ));
        help.push("Reference\u{2019}s exact value: what your reference really gives, from its certificate - a little off the value it is set to. The correction is worked out against it.".to_string());
        help.push("Its uncertainty: your reference\u{2019}s, % of the value plus a floor. Readings by this measurement carry it. A new measurement starts with the newest one\u{2019}s on this range.".to_string());
        help.push("OK keeps the measurement; CANCEL leaves everything as it was.".to_string());
        Some(PopView {
            tab: p.tab,
            title: cal_ref_text(at, nominal),
            sub,
            added: p.added,
            value: cal_ref_text(at, nominal),
            typed: p.how == How::Typed,
            how_note: how_note.into(),
            running: p.phase == PopPhase::Run,
            reference: truth,
            pct: p.pct.map_or(String::new(), |v| format!("{} %", crate::keyboard::si_number(v))),
            floor: p.floor.map_or(String::new(), |v| crate::keyboard::si_text(v, units)),
            unc_note: if p.ready() {
                "Your reference\u{2019}s: % of the value, plus a floor".into()
            } else {
                "Your reference\u{2019}s, from its certificate: needed for OK".into()
            },
            last_name: last_name.into(),
            last_note,
            last_value,
            progress,
            count: p.count.map_or(String::new(), count_text),
            ok: p.can_ok(),
            wiring,
            help,
        })
    }

    /// The export: on the stick, in `OpenDM858/calibration/<date>_<time>`, the factory's files as they are, the user's
    /// file, and every point of every range in a table (`points.csv`). Says where, or why not.
    pub(super) fn cal_export(&mut self) {
        let Some(stick) = self.stick() else {
            self.say("No USB stick");
            return;
        };
        let stamp = self.local().stamp();
        let done = (|| -> std::io::Result<PathBuf> {
            let dir = stick.folder("calibration")?.join(&stamp);
            std::fs::create_dir_all(&dir)?;
            for f in hal::factory_files() {
                if let Some(name) = f.file_name() {
                    std::fs::copy(&f, dir.join(name))?;
                }
            }
            crate::fsio::write_atomic(&dir.join("calibration.txt"), self.cal.user.text().as_bytes())?;
            crate::fsio::write_atomic(&dir.join("points.csv"), self.cal_table().as_bytes())?;
            Ok(dir)
        })();
        match done {
            Ok(_) => {
                let shown = format!("OpenDM858/calibration/{stamp}");
                self.say(&format!("Saved on the stick in {shown}"));
                self.cal.exported = Some(shown);
            }
            Err(e) => self.say(&format!("Not saved on the stick: {e}")),
        }
    }

    /// Every value of every range - its factory point and the user's measurements at it - as the meter reads by them
    /// now: `function,range,value,reference,unit,count,spread,whose,in use,how,when,pct,floor`; the value and the
    /// reference in the function's plain unit, the reference's uncertainty in % and in the plain unit.
    pub(crate) fn cal_table(&self) -> String {
        let mut out =
            String::from("function,range,value,reference,unit,count,spread,whose,in use,how,when,pct,floor\n");
        let yes = |b: bool| if b { "yes" } else { "no" };
        for at in CalRange::all() {
            let unit = at.function.unit().symbol();
            for v in self.cal.values(at) {
                if let Some(count) = v.factory {
                    let used = v.choice == hal::Choice::Factory;
                    out.push_str(&format!(
                        "{},{},{},{},{unit},{count},,factory,{},,,,\n",
                        at.function.name(),
                        at.label(),
                        v.nominal,
                        v.nominal,
                        yes(used)
                    ));
                }
                for m in &v.mine {
                    let used = v.choice == hal::Choice::Mine(m.id);
                    let (pct, floor) =
                        m.uncertainty.map_or((String::new(), String::new()), |(p, f)| (p.to_string(), f.to_string()));
                    out.push_str(&format!(
                        "{},{},{},{},{unit},{},{},mine,{},{},{},{pct},{floor}\n",
                        at.function.name(),
                        at.label(),
                        v.nominal,
                        m.reference,
                        m.count,
                        m.spread,
                        yes(used),
                        m.how.word(),
                        m.when
                    ));
                }
            }
        }
        // the counter's crystal: its error in ppm, and where the figure in use comes from
        let (ppb, source) = self.cal.in_force.crystal();
        let when = self.cal.user.crystal.map_or(String::new(), |c| c.1.to_string());
        out.push_str(&format!(
            "Frequency,crystal,,{},ppm,,,{},yes,,{when},,\n",
            ppb as f64 / 1000.0,
            crystal_source_word(source)
        ));
        out
    }
}

impl App {
    /// Power's step page opened: its step, nothing measuring (one of another page's goes first).
    pub(super) fn power_cal_open(&mut self, job: PowerJob) {
        if self.cal.power.as_ref().is_some_and(|s| s.job == job) {
            return;
        }
        self.power_cal_close();
        self.cal.power = Some(PowerStep::new(job));
    }

    /// Leaves power's step: a measurement under way stops, and the meter goes back to what it was.
    pub(super) fn power_cal_close(&mut self) {
        self.power_cal_restore();
        self.cal.power = None;
    }

    /// The meter on `function`, `range` and `rate`.
    fn power_cal_go(&mut self, function: Function, range: Range, rate: Rate) {
        if self.meter.settings().function != function {
            self.meter.set_function(function);
            self.last = None;
            self.display.reset();
        }
        let _ = self.meter.set_range(range);
        self.meter.set_rate(rate);
    }

    /// The meter back to the function, range, rate and SENSE it had before the step measured, its filter and dB or dBm
    /// too.
    fn power_cal_restore(&mut self) {
        let guard = self.cal.power.as_mut().and_then(|s| s.guard.take());
        let Some((function, range, rate, sense)) = self.cal.power.as_mut().and_then(|s| s.was.take()) else { return };
        self.power_cal_go(function, range, rate);
        if self.meter.settings().power_sense != sense {
            self.meter.set_power_sense(sense);
        }
        if let Some(g) = guard {
            self.cal_unguard(g);
        }
    }

    /// Power reads its calibration as it starts: a power function on starts again.
    pub(super) fn power_cal_reread(&mut self) {
        if self.meter.settings().function.is_power() {
            self.meter.reconfigure();
        }
    }

    /// Why AD2's reference ratio cannot be measured now: a zero of a range from 1 A up not taken, or the oldest of them
    /// taken more than [`RATIO_ZEROS_MOST_S`] ago (whether the user's calibration is on or not: the ratio is measured
    /// against them).
    pub(crate) fn power_ratio_blocked(&self) -> Option<String> {
        let now = u64::try_from(self.clock.unix_ns() / 1_000_000_000).unwrap_or(0);
        let mut oldest = u64::MAX;
        for r in ratio_range()..power_ranges() {
            let Some(p) = self.cal.user.of(hal::POWER_FILE, r).last() else {
                return Some(format!("Take the zeros first: {} has none", power_range_label(r)));
            };
            oldest = oldest.min(p.when);
        }
        let age = now.saturating_sub(oldest);
        (age > RATIO_ZEROS_MOST_S).then(|| format!("Take the zeros again just before: yours are {} old", age_text(age)))
    }

    /// ZERO or MEASURE, and AGAIN: the step from its start - the zeros look at the inputs first, the scales read the
    /// reference with the DC function; AD2's ratio only on fresh zeros. DC power runs without SENSE: Sense HI need not
    /// be wired.
    pub(super) fn power_cal_run(&mut self) {
        let Some(job) = self.cal.power.as_ref().map(|s| s.job) else { return };
        self.power_cal_restore();
        if let Some(why) = (job == PowerJob::Ratio).then(|| self.power_ratio_blocked()).flatten() {
            self.power_cal_refuse(why);
            return;
        }
        let s = self.meter.settings();
        let was = (s.function, s.range, s.rate, s.power_sense);
        let guard = self.cal_guard();
        if was.3 {
            self.meter.set_power_sense(false);
        }
        if let Some(p) = self.cal.power.as_mut() {
            *p = PowerStep { was: Some(was), guard: Some(guard), ..PowerStep::new(job) };
        }
        let function = if job == PowerJob::Ratio { Function::Dci } else { Function::Dcv };
        self.power_cal_phase(PowerPhase::Dc { function, after: false });
    }

    /// The step on to `phase`, the meter set for it: the zeros' look on DC volts' 10 V range (its divider whatever the
    /// input impedance) and DC current by autorange, at Medium; the reference by autorange at Slow, and again on the
    /// range it was read on; DC power on an amps range.
    fn power_cal_phase(&mut self, phase: PowerPhase) {
        let Some((job, before)) = self.cal.power.as_ref().map(|s| (s.job, s.before)) else { return };
        match phase {
            PowerPhase::Idle => {}
            PowerPhase::Dc { function, after } => {
                let ten_volts = (0..range::range_count(Function::Dcv.wire()) as u8)
                    .find(|r| range::full_scale(Function::Dcv.wire(), *r as i8) == 10.0)
                    .map_or(Range::Auto, Range::Index);
                let (range, rate) = match (job, function, after) {
                    (PowerJob::Zeros, Function::Dcv, _) => (ten_volts, Rate::Medium),
                    (PowerJob::Zeros, _, _) => (Range::Auto, Rate::Medium),
                    (_, _, true) => (before.map_or(Range::Auto, |(_, r)| Range::Index(r)), Rate::Slow),
                    _ => (Range::Auto, Rate::Slow),
                };
                self.power_cal_go(function, range, rate);
            }
            PowerPhase::Power { range, .. } => {
                let rate = self.meter.settings().rate;
                self.power_cal_go(Function::DcPower, Range::Index(range), rate);
            }
        }
        let (now, seen) = (self.meter.now_ns(), self.meter.reading().map_or(0, |r| r.timestamp_ns));
        if let Some(s) = self.cal.power.as_mut() {
            s.phase = phase;
            s.got.clear();
            s.amps.clear();
            s.overloads = 0;
            s.since = now;
            s.seen = seen;
        }
    }

    /// A frame of power's step while it measures: each new reading of its phase once; a phase that has not finished in
    /// a minute is given up.
    pub(super) fn power_cal_tick(&mut self) {
        let Some(s) = self.cal.power.as_ref().filter(|s| s.running()) else { return };
        let (phase, seen, since) = (s.phase, s.seen, s.since);
        if self.meter.now_ns().saturating_sub(since) > PHASE_MOST_NS {
            self.power_cal_refuse("No steady readings for a minute: is the input as this page asks?".into());
            return;
        }
        let Some(r) = self.meter.reading().filter(|r| r.timestamp_ns != seen) else { return };
        if let Some(s) = self.cal.power.as_mut() {
            s.seen = r.timestamp_ns;
        }
        match phase {
            PowerPhase::Idle => {}
            PowerPhase::Dc { function, after } => self.power_cal_dc(&r, function, after),
            PowerPhase::Power { range, since } => self.power_cal_power(&r, range, since),
        }
    }

    /// An overload in a phase: the count starts again, and the step is given up after a look's worth in a row - what
    /// the zeros' look saw on an input, or an input the meter cannot read there.
    fn power_cal_overload(&mut self, what: &str) -> bool {
        let Some(s) = self.cal.power.as_mut() else { return false };
        s.got.clear();
        s.amps.clear();
        s.overloads += 1;
        if s.overloads < LOOK_N {
            return false;
        }
        let why = if s.job == PowerJob::Zeros {
            format!("{what} reads an overload: take every lead out")
        } else {
            format!("{what} reads an overload: a smaller reference")
        };
        self.power_cal_refuse(why);
        true
    }

    /// A reading of a DC phase: once it has the readings it wants, their mean - the inputs looked at, or the reference
    /// before or after power's counts. A reading that is not steady - still settling from the switch, the filter
    /// filling, readings lost - starts the count again.
    fn power_cal_dc(&mut self, r: &Reading, function: Function, after: bool) {
        if r.function != function || r.status.intersects(NOT_STEADY) {
            if let Some(s) = self.cal.power.as_mut() {
                s.got.clear();
            }
            return;
        }
        if r.overload {
            self.power_cal_overload(function_name(function));
            return;
        }
        let Some(s) = self.cal.power.as_mut() else { return };
        s.overloads = 0;
        if !r.raw.is_finite() {
            s.got.clear();
            return;
        }
        s.got.push(r.raw);
        if s.got.len() < s.wants() {
            return;
        }
        let mean = s.got.iter().sum::<f64>() / s.got.len() as f64;
        let dc_range = match r.range {
            Range::Index(i) => i,
            Range::Auto => 0,
        };
        let (lo, hi) = s.got.iter().fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        info!(
            "power calibration: {}{} {mean:e} over {} readings ({lo:e} to {hi:e}) on range {dc_range}",
            function_name(function),
            if after { " again" } else { "" },
            s.got.len()
        );
        let (job, before) = (s.job, s.before);
        let top = power_ranges().saturating_sub(1);
        let text = |v: f64| super::settings::signed_text(v, function);
        match (job, function, after) {
            (PowerJob::Zeros, Function::Dcv, _) if mean.abs() > NOTHING_VOLTS => {
                self.power_cal_refuse(format!("DC volts reads {} on V: take every lead out", text(mean)));
            }
            (PowerJob::Zeros, Function::Dcv, _) => {
                self.power_cal_phase(PowerPhase::Dc { function: Function::Dci, after: false });
            }
            (PowerJob::Zeros, _, _) if mean.abs() > NOTHING_AMPS => {
                self.power_cal_refuse(format!("DC current reads {}: take every lead out", text(mean)));
            }
            (PowerJob::Zeros, _, _) => self.power_cal_phase(PowerPhase::Power { range: top, since: None }),
            (PowerJob::Volts, _, false) if !(SCALE_VOLTS.0..=SCALE_VOLTS.1).contains(&mean.abs()) => {
                self.power_cal_refuse(format!("DC volts reads {}: put a steady 1 V to 40 V on V and COM", text(mean)));
            }
            (PowerJob::Ratio, _, false) if mean.abs() < RATIO_AMPS => {
                self.power_cal_refuse(format!(
                    "DC current reads {}: run a steady 0.1 A or more through the current jack",
                    text(mean)
                ));
            }
            (PowerJob::Volts | PowerJob::Ratio, _, false) => {
                let range = if job == PowerJob::Ratio { dc_range.max(ratio_range()).min(top) } else { top };
                if let Some(s) = self.cal.power.as_mut() {
                    s.before = Some((mean, dc_range));
                }
                self.power_cal_phase(PowerPhase::Power { range, since: None });
            }
            (_, _, true) => {
                let Some((b, _)) = before else { return };
                if (mean - b).abs() > STEADY * b.abs() {
                    self.power_cal_refuse(format!(
                        "The source moved {} between the readings before and after: a steadier one, then AGAIN",
                        text(mean - b)
                    ));
                    return;
                }
                self.power_cal_result(b);
            }
        }
    }

    /// A reading of DC power on `range`: once power's counts are new - a window wholly after they first filled - they
    /// are taken, with what power read meanwhile; the zeros go on to the next range down.
    fn power_cal_power(&mut self, r: &Reading, range: u8, since: Option<u64>) {
        if r.function != Function::DcPower
            || r.range != Range::Index(range)
            || r.status.intersects(Status::GAP | Status::RANGE_SET)
        {
            return;
        }
        if r.overload {
            self.power_cal_overload(&format!("DC power on {}", power_range_label(range)));
            return;
        }
        let counts = match self.meter.debug(Debug::PowerCounts) {
            Ok(DebugReply::PowerCounts(Some(c))) if c.range == range as i8 && c.n >= COUNTS_N => c,
            _ => return,
        };
        let Some(s) = self.cal.power.as_mut() else { return };
        s.overloads = 0;
        let Some(t0) = since else {
            s.phase = PowerPhase::Power { range, since: Some(r.timestamp_ns) };
            s.got.clear();
            s.amps.clear();
            return;
        };
        if let Some(p) = r.power {
            s.got.push(p.volts);
            s.amps.push(p.amps);
        }
        if r.timestamp_ns < t0 + COUNTS_AFTER_NS {
            return;
        }
        let PowerCounts { amps, volts, .. } = counts;
        s.counts.push((range, amps, volts));
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
        s.read = Some((mean(&s.got), mean(&s.amps)));
        let (v, a) = (mean(&s.got), mean(&s.amps));
        info!("power calibration: DC power on range {range}: counts {amps:.1} A, {volts:.1} V");
        info!("power calibration: power read {v:e} V, {a:e} A");
        match s.job {
            PowerJob::Zeros if range > 0 => self.power_cal_phase(PowerPhase::Power { range: range - 1, since: None }),
            PowerJob::Zeros => self.power_cal_result(0.0),
            PowerJob::Volts => self.power_cal_phase(PowerPhase::Dc { function: Function::Dcv, after: true }),
            PowerJob::Ratio => self.power_cal_phase(PowerPhase::Dc { function: Function::Dci, after: true }),
        }
    }

    /// What the step measured, from its counts and the reference: the meter goes back, the result waits for SAVE.
    fn power_cal_result(&mut self, reference: f64) {
        let Some(s) = self.cal.power.as_ref() else { return };
        let (job, counts, read) = (s.job, s.counts.clone(), s.read.unwrap_or((f64::NAN, f64::NAN)));
        let result = match job {
            PowerJob::Zeros => {
                let volts: Vec<f64> = counts.iter().map(|c| c.2).collect();
                let (lo, hi) = volts.iter().fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
                PowerResult::Zeros {
                    amps: counts.iter().map(|c| (c.0, c.1)).collect(),
                    volts: volts.iter().sum::<f64>() / volts.len().max(1) as f64,
                    volts_spread: hi - lo,
                }
            }
            PowerJob::Volts => {
                let Some(&(_, _, count)) = counts.last() else { return };
                PowerResult::Volts { reference, count, read: read.0 }
            }
            PowerJob::Ratio => {
                let Some(&(range, amps, _)) = counts.last() else { return };
                let zero = self.cal.user.of(hal::POWER_FILE, range).last().map_or(0.0, |p| p.point.count);
                let Some(per) = hal::power_cal(range as i8, &self.cal.user).map(|c| c.amps_per_count) else {
                    self.power_cal_refuse(format!("No AC current calibration for {}", power_range_label(range)));
                    return;
                };
                let full = range::full_scale(Function::Aci.wire(), range as i8);
                match hal::power_amps_ratio_point(amps - zero, per, reference, full) {
                    Ok(point) => PowerResult::Ratio { reference, range, point, read: read.1 },
                    Err(why) => {
                        self.power_cal_refuse(why);
                        return;
                    }
                }
            }
        };
        self.power_cal_restore();
        if let Some(s) = self.cal.power.as_mut() {
            s.result = Some(result);
            s.phase = PowerPhase::Idle;
        }
    }

    /// The step given up, and why: the meter goes back.
    fn power_cal_refuse(&mut self, why: String) {
        self.power_cal_restore();
        if let Some(s) = self.cal.power.as_mut() {
            s.phase = PowerPhase::Idle;
            s.result = None;
            s.refused = Some(why.clone());
        }
        self.say(&why);
    }

    /// SAVE: the result in the user's calibration - the zeros of every range and the volts', or the volts' scale, or
    /// AD2's ratio - and power, if it runs, starts again to read by it; back to the section.
    pub(super) fn power_cal_save(&mut self) {
        let Some(result) = self.cal.power.as_ref().and_then(|s| s.result.clone()) else { return };
        let now = u64::try_from(self.clock.unix_ns() / 1_000_000_000).unwrap_or(0);
        match result {
            PowerResult::Zeros { amps, volts, .. } => {
                for (range, count) in amps {
                    self.cal.set_power(range, Point { count, reference: 0.0 }, now);
                }
                self.cal.set_power(hal::POWER_VOLTS_ZERO, Point { count: volts, reference: 0.0 }, now);
            }
            PowerResult::Volts { reference, count, .. } => {
                self.cal.set_power(hal::POWER_VOLTS_SCALE, Point { count, reference }, now);
            }
            PowerResult::Ratio { point, .. } => self.cal.set_power(hal::POWER_AMPS_RATIO, point, now),
        }
        self.power_cal_close();
        self.power_cal_reread();
        self.open_settings(super::settings::Page::sub(super::settings::Sub::CalPower));
        self.say("Saved: power reads by it now");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The repository's copy of a unit's files stands in for the meter's.
    pub(crate) fn with_files() {
        hal::set_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../hal/caldata"));
    }

    #[test]
    fn the_ranges_with_a_file_of_their_own() {
        with_files();
        let all = CalRange::all();
        assert!(all.contains(&CalRange::new(Function::Dcv, 0)) && all.contains(&CalRange::new(Function::Diode, 0)));
        assert!(!all.iter().any(|a| matches!(a.function, Function::Freq | Function::Period | Function::Sensor)));
        assert_eq!(CalRange::new(Function::Dcv, 0).label(), "100 mV");
        assert_eq!(CalRange::parse("dcv-0"), Some(CalRange::new(Function::Dcv, 0)));
        assert_eq!(CalRange::new(Function::Ohm2, 1).word(), "2wr-1");
    }

    /// The top current ranges' pages: DC current's 3 A with 1 A, to 3 A; AC current's with 10 A, but to 3 A on a meter
    /// that ends there. These files have none for 10 A: its points are worked out.
    #[test]
    fn the_top_current_ranges_pages() {
        with_files();
        let all = CalRange::all();
        let labels = |f| all.iter().filter(|a| a.function == f).map(|a| a.label()).collect::<Vec<_>>();
        assert_eq!(labels(Function::Dci)[3..], ["100 mA", "1 A and 3 A", "10 A"]);
        assert_eq!(labels(Function::Aci)[3..], ["100 mA", "1 A", "3 A and 10 A"]);
        let shared = all.iter().find(|a| a.label() == "1 A and 3 A").unwrap();
        assert_eq!((shared.range, shared.file_fs(), shared.end()), (5, 1.0, 3.0), "it takes a value at 3 A");
        let nominals = |f, range| {
            let at = CalRange::new(f, range);
            Calibration::default().values(at).iter().map(|v| v.nominal).collect::<Vec<_>>()
        };
        assert_eq!(CalRange::new(Function::Dci, 6).file(), Some((2, hal::WORKED_OUT)));
        assert_eq!(nominals(Function::Dci, 6), [10.0, 7.0, 3.0, 0.0, -3.0, -7.0, -10.0]);
        assert_eq!(nominals(Function::Aci, 6), [10.0, 5.0, 3.0, 1.0, 0.0]);
        assert_eq!(nominals(Function::Aci, 5), [3.0, 1.0, 0.0]);
    }

    /// A range's values: the factory's points and the two 130 % places, the largest first; a measurement at a place
    /// makes it a value of the user's; at a factory point the newest is in use, an older one, the factory's or nothing
    /// may be chosen; a deleted one gives the value back to its default; back to the factory's keeps the measurements.
    #[test]
    fn values_with_their_measurements() {
        use hal::Choice;
        with_files();
        let at = CalRange::new(Function::Dcv, 0);
        let mut c = Calibration::default();
        let v = c.values(at);
        assert_eq!(v.len(), 9, "seven factory points and the two 130 % places");
        assert!(
            matches!(v[0].key, ValueKey::Place(0))
                && (v[0].nominal - 0.13).abs() < 1e-12
                && v[0].choice == Choice::Inactive
        );
        assert!((v[1].nominal - 0.1).abs() < 1e-12 && v[1].choice == Choice::Factory);
        let place = ValueRef { at, value: v[0].key };
        let hundred = ValueRef { at, value: v[1].key };
        c.add(place, 0.1300021, 7_621_412.0, 2.0, How::Measured, Some((0.002, 3e-6)), 5).unwrap();
        let v = c.values(at);
        assert_eq!(v.len(), 9, "the measurement fills the place");
        assert!(matches!(v[0].key, ValueKey::Own(_)) && matches!(v[0].choice, Choice::Mine(_)));
        let old = c.add(hundred, 0.1000012, 5_867_087.0, 3.0, How::Measured, Some((0.005, 5e-6)), 6).unwrap();
        let new = c.add(hundred, 0.0999987, 5_867_070.0, 4.0, How::Typed, Some((0.002, 3e-6)), 7).unwrap();
        let h = c.values(at).into_iter().find(|x| x.key == hundred.value).unwrap();
        assert_eq!(h.mine.iter().map(|m| m.id).collect::<Vec<_>>(), [new, old], "the newest first");
        assert_eq!(h.choice, Choice::Mine(new), "the newest in use");
        assert_eq!(c.yours(at), 2);
        c.choose(hundred, Choice::Mine(old)).unwrap();
        assert_eq!(c.values(at)[1].choice, Choice::Mine(old));
        c.choose(hundred, Choice::Inactive).unwrap();
        assert_eq!(c.inactive(at), 1);
        c.choose(hundred, Choice::Mine(old)).unwrap();
        c.delete(MeasRef { at, id: old }).unwrap();
        assert_eq!(c.values(at)[1].choice, Choice::Mine(new), "its one gone: back to the newest");
        c.reset(at);
        assert_eq!((c.yours(at), c.inactive(at)), (0, 1), "the factory's everywhere, the own value inactive");
        assert_eq!(c.user.points.len(), 2, "the measurements stay");
    }

    /// A line needs two points: neither leaving a value out nor deleting a measurement takes a range's last two.
    #[test]
    fn a_range_keeps_two_points() {
        use hal::Choice;
        with_files();
        let at = CalRange::new(Function::Dcv, 0);
        let mut c = Calibration::default();
        let mut own = |nominal: f64, count: f64| {
            let v = ValueRef { at, value: c.key_at(at, nominal) };
            c.add(v, nominal, count, 1.0, How::Measured, None, 5).unwrap()
        };
        let (low, high) = (own(0.02, 1_173_333.0), own(0.09, 5_280_000.0));
        for v in c.values(at).into_iter().filter(|v| v.factory.is_some()) {
            c.choose(ValueRef { at, value: v.key }, Choice::Inactive).unwrap();
        }
        let reads = |c: &Calibration| hal::value_at(Function::Dcv.wire(), 0, 2_933_333.0, &c.user);
        assert!((reads(&c).unwrap() - 0.05).abs() < 1e-6, "the user's two");
        for id in [low, high] {
            assert!(c.delete(MeasRef { at, id }).is_err(), "one point is no line");
        }
        assert_eq!(c.yours(at), 2, "both still there");
        let hundred = ValueRef { at, value: c.key_at(at, 0.1) };
        c.choose(hundred, Choice::Factory).unwrap();
        c.delete(MeasRef { at, id: low }).unwrap();
        assert!(reads(&c).is_some(), "the other and the factory's");
        // (a file made by hand may leave one: the range has no calibration then, and its readings say so - until it has
        // two again)
        let own = ValueRef { at, value: c.key_at(at, 0.09) };
        c.user.set_choice(0, 0, hal::Value::Own(at.to_file(0.09)), Some(Choice::Inactive));
        assert_eq!((c.yours(at), hal::in_use_by(0, 0, &c.user)), (0, None));
        c.choose(own, Choice::Mine(high)).unwrap();
        assert!(reads(&c).is_some());
    }

    /// The popup on a value: the meter on the range at Slow; MEASURE needs nothing typed and takes 32 readings of the
    /// reference on the input; OK keeps them, in use, and the meter goes back. A reading on a line from that
    /// measurement carries its reference's uncertainty; one between two factory points does not.
    #[test]
    fn the_popup_measures_and_readings_carry_its_uncertainty() {
        use super::super::Action;
        with_files();
        let mut app = App::new();
        let before = (app.meter.settings().function, app.meter.settings().range, app.meter.settings().rate);
        let at = CalRange::new(Function::Dcv, 0);
        let hundred = ValueRef { at, value: app.cal.key_at(at, 0.1) };
        assert!(matches!(hundred.value, ValueKey::Factory(_)), "100 mV is a factory point");
        app.run(Action::CalNew(hundred));
        let set = app.meter.settings();
        assert_eq!((set.function, set.range, set.rate), (Function::Dcv, Range::Index(0), Rate::Slow));
        let p = app.cal.pop.as_ref().expect("the popup is open");
        assert!((p.reference - 0.1).abs() < 1e-12 && p.pct.is_none(), "the nominal; nothing measured on the range yet");
        app.set_input(0.1);
        app.run(Action::PopMeasure);
        for _ in 0..4000 {
            app.measure();
            if app.cal.pop.as_ref().unwrap().phase == PopPhase::Done {
                break;
            }
        }
        let p = app.cal.pop.as_ref().unwrap();
        assert_eq!(p.phase, PopPhase::Done, "32 readings came");
        assert!(!p.can_ok(), "no uncertainty yet: OK waits");
        let want = hal::count_for(Function::Dcv.wire(), 0, 0.1, &UserCal::default()).unwrap();
        assert!((p.count.unwrap() - want).abs() < 1.0, "the factory's line at 100 mV: {:?} for {want}", p.count);
        if let Some(p) = app.cal.pop.as_mut() {
            (p.pct, p.floor) = (Some(0.002), Some(3e-6));
        }
        app.run(Action::PopOk);
        assert!(app.cal.pop.is_none(), "OK: the popup goes");
        assert_eq!(app.cal.yours(at), 1, "the measurement kept, in use");
        let set = app.meter.settings();
        assert_eq!((set.function, set.range, set.rate), before, "the meter as it was");
        // readings on the range: between 70 mV and the user's 100 mV, its reference's terms; between 0 and 70 mV (two
        // factory points), the data sheet's year
        app.run(Action::SettingsToggle);
        app.run(Action::Range(0));
        app.set_input(0.085);
        app.settle();
        let t = app.spec().text();
        assert!(t.ends_with("My calibration + 0.002 % + 3 \u{b5}V"), "{t}");
        app.set_input(0.03);
        app.settle();
        let t = app.spec().text();
        assert!(t.ends_with("1 year"), "between two factory points: {t}");
        // back to the factory's: the year everywhere
        app.cal.reset(at);
        app.set_input(0.085);
        app.settle();
        assert!(app.spec().text().ends_with("1 year"), "the factory's");
    }

    /// The export: the factory's files as they are, the user's file and every point in a table, in a folder of its
    /// date on the stick; none without one.
    #[test]
    fn the_export_puts_all_of_it_on_the_stick() {
        use super::super::usb::Stick;
        with_files();
        let mut app = App::new();
        app.cal_export();
        assert!(app.cal.exported.is_none(), "no stick: nothing");
        let root = std::env::temp_dir().join(format!("opendm858-stick-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        app.usb.put(Some(Stick { root: root.clone(), name: "TEST".into(), free: 1 << 30, total: 1 << 30 })).unwrap();
        let at = CalRange::new(Function::Dcv, 0);
        let place = ValueRef { at, value: app.cal.key_at(at, 0.13) };
        app.cal.add(place, 0.13, 7_622_354.0, 2.0, How::Measured, Some((0.002, 3e-6)), 9);
        app.cal_export();
        let shown = app.cal.exported.clone().expect("exported");
        let dir = root.join(&shown);
        assert!(dir.join("cali_0_0.cal").is_file() && dir.join("cali_8_0.cal").is_file(), "the factory's files");
        assert_eq!(
            std::fs::read(dir.join("cali_0_0.cal")).unwrap(),
            std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../hal/caldata/cali_0_0.cal")).unwrap(),
            "as they are"
        );
        let text = std::fs::read_to_string(dir.join("calibration.txt")).unwrap();
        assert!(text.contains(" 7622354 ") && text.contains(" measured 9 1 2 0.002 0.000003\n"), "{text}");
        let table = std::fs::read_to_string(dir.join("points.csv")).unwrap();
        assert!(table.starts_with("function,range,value,reference,unit,count,spread,whose,in use,how,when,pct,floor\n"));
        assert!(
            table.contains(",V,7622354,2,mine,yes,measured,9,0.002,0.000003\n") && table.contains(",factory,yes,,,,\n"),
            "{table}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// The file beside the settings: written as the points change, read at the start.
    #[test]
    fn the_users_calibration_keeps_in_its_file() {
        with_files();
        let dir = std::env::temp_dir().join(format!("opendm858-cal-{}", std::process::id()));
        let state = dir.join("state.txt");
        let at = CalRange::new(Function::Acv, 1);
        let mut c = Calibration::load(Some(&state), hal::InForce::default());
        let place = ValueRef { at, value: c.key_at(at, 1.3) };
        c.add(place, 1.3, 162_000.0 * 100.0, 0.0, How::Typed, Some((0.01, 1e-4)), 9);
        let back = Calibration::load(Some(&state), hal::InForce::default());
        assert_eq!(back.user, c.user);
        assert_eq!(back.yours(at), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    use opendm858_hal::dm858::sim::{SIM_POWER_RATIO, SIM_POWER_VOLTS_COUNTS, SIM_POWER_VOLTS_ZERO, SIM_POWER_ZEROS};

    /// The meter's function, range, rate and SENSE.
    fn meter_as(app: &App) -> (Function, Range, Rate, bool) {
        let s = app.meter.settings();
        (s.function, s.range, s.rate, s.power_sense)
    }

    /// A power step's page opened and its ZERO or MEASURE pressed, run until it is done or refused (simulated time).
    fn power_step(app: &mut App, job: PowerJob) -> PowerStep {
        use super::super::settings::{Page, Sub};
        use super::super::Action;
        app.run(Action::SettingsOpen(Page::sub(Sub::Power(job))));
        app.run(Action::PowerCalRun);
        let s = app.cal.power.as_ref().expect("the step is open");
        assert!(s.running() || s.refused.is_some(), "{job:?} measures, or says why not");
        for _ in 0..40_000 {
            app.measure();
            if !app.cal.power.as_ref().is_some_and(PowerStep::running) {
                break;
            }
        }
        app.cal.power.clone().expect("the step is open")
    }

    /// Power's zeros: the inputs looked at - a voltage on V, or a current, and it is refused - then DC power on each
    /// range from 10 A down, each range's amps zero and the volts' as power's counts give them (the simulator's
    /// modelled unit); SAVE keeps them and goes back to the section, the meter as it was all along, SENSE too.
    #[test]
    fn power_s_zeros_come_from_every_range_with_nothing_on_the_inputs() {
        use super::super::settings::{Page, Sub};
        use super::super::Action;
        with_files();
        let mut app = App::new();
        app.run(Action::Function(Function::DcPower));
        app.run(Action::Sense);
        let was = meter_as(&app);
        assert!(was.3, "SENSE on");
        for (volts, amps, why) in [(5.0, 0.0, "on V"), (0.0, 39e-6, "DC current reads +39.0000")] {
            app.set_power_input(volts, amps);
            let s = power_step(&mut app, PowerJob::Zeros);
            assert!(s.result.is_none() && s.refused.as_deref().is_some_and(|r| r.contains(why)), "{:?}", s.refused);
            assert_eq!(meter_as(&app), was, "the meter back");
        }
        app.set_power_input(0.0, 0.0);
        let s = power_step(&mut app, PowerJob::Zeros);
        let Some(PowerResult::Zeros { amps, volts, volts_spread }) = s.result.clone() else { panic!("{s:?}") };
        let n = power_ranges();
        assert_eq!(amps.iter().map(|a| a.0).collect::<Vec<_>>(), (0..n).rev().collect::<Vec<_>>(), "10 A down");
        for (range, count) in &amps {
            assert!((count - SIM_POWER_ZEROS[usize::from(*range)]).abs() < 1e-6, "range {range}: {count}");
        }
        assert!((volts - SIM_POWER_VOLTS_ZERO).abs() < 1e-6 && volts_spread.abs() < 1e-6, "{volts} {volts_spread}");
        assert_eq!(meter_as(&app), was, "the meter back while the result waits");
        app.run(Action::PowerCalSave);
        for r in 0..n {
            let p = hal::power_point(&app.cal.user, r).expect("a zero");
            assert_eq!((p.count, p.reference), (SIM_POWER_ZEROS[usize::from(r)], 0.0));
        }
        assert_eq!(hal::power_point(&app.cal.user, hal::POWER_VOLTS_ZERO).map(|p| p.count), Some(SIM_POWER_VOLTS_ZERO));
        assert_eq!(app.cal.power_count(), usize::from(n) + 1);
        assert!(app.cal.power.is_none());
        assert_eq!(app.settings_page(), Some(Page::sub(Sub::CalPower)), "back on Power's page");
        assert_eq!(meter_as(&app), was);
    }

    /// The volts' scale against DC volts: the reference read before and after power's count - its mean the volts - the
    /// count over the converters' zero, so the scale runs from the volts' zero whenever that is taken; a voltage out of
    /// reach is refused.
    #[test]
    fn power_s_volts_scale_comes_from_dc_volts() {
        use super::super::Action;
        with_files();
        let mut app = App::new();
        app.set_power_input(0.5, 0.0);
        let s = power_step(&mut app, PowerJob::Volts);
        assert!(s.refused.as_deref().is_some_and(|r| r.contains("1 V to 40 V")), "{:?}", s.refused);
        app.set_power_input(10.0, 0.0);
        let s = power_step(&mut app, PowerJob::Volts);
        let Some(PowerResult::Volts { reference, count, read }) = s.result.clone() else { panic!("{s:?}") };
        assert!((reference - 10.0).abs() < 1e-9 && (read - 10.0).abs() < 1e-4, "{reference} {read}");
        assert!((count - (10.0 * SIM_POWER_VOLTS_COUNTS + SIM_POWER_VOLTS_ZERO)).abs() < 1e-6, "{count}");
        app.run(Action::PowerCalSave);
        let per = |app: &App| hal::power_volts_per_count(0, &app.cal.user);
        assert!((per(&app) - 10.0 / count).abs() < 1e-15, "no zero yet: the scale through the converters' zero");
        app.cal.set_power(hal::POWER_VOLTS_ZERO, Point { count: SIM_POWER_VOLTS_ZERO, reference: 0.0 }, 1);
        assert!((per(&app) - 1.0 / SIM_POWER_VOLTS_COUNTS).abs() < 1e-15, "the zero taken after: the unit's own");
    }

    /// AD2's reference ratio against DC current: refused without the zeros from 1 A up or with stale ones, and for a
    /// current under 0.1 A; with them the ratio the simulator's unit has, on the range DC current read it on; a current
    /// that jumps between before and after is refused.
    #[test]
    fn power_s_reference_ratio_comes_from_dc_current() {
        use super::super::Action;
        with_files();
        let mut app = App::new();
        app.set_power_input(10.0, 2.0);
        let s = power_step(&mut app, PowerJob::Ratio);
        assert!(s.refused.as_deref().is_some_and(|r| r.contains("zeros first")), "{:?}", s.refused);
        let now = u64::try_from(app.clock.unix_ns() / 1_000_000_000).unwrap();
        let zeros = |app: &mut App, when: u64| {
            for r in 0..power_ranges() {
                app.cal.set_power(r, Point { count: SIM_POWER_ZEROS[usize::from(r)], reference: 0.0 }, when);
            }
        };
        zeros(&mut app, now - 3_600);
        let s = power_step(&mut app, PowerJob::Ratio);
        assert!(
            s.refused.as_deref().is_some_and(|r| r.contains("again just before: yours are 1 h old")),
            "{:?}",
            s.refused
        );
        zeros(&mut app, now);
        app.set_power_input(10.0, 0.05);
        let s = power_step(&mut app, PowerJob::Ratio);
        assert!(s.refused.as_deref().is_some_and(|r| r.contains("0.1 A or more")), "{:?}", s.refused);
        app.set_power_input(10.0, 2.0);
        let s = power_step(&mut app, PowerJob::Ratio);
        let Some(r @ PowerResult::Ratio { reference, range, .. }) = s.result.clone() else { panic!("{s:?}") };
        assert_eq!(range, 5, "the 3 A range, as DC current read 2 A");
        assert!((reference - 2.0).abs() < 1e-9, "{reference}");
        assert!((r.ratio().unwrap() - SIM_POWER_RATIO).abs() < 1e-9, "{:?}", r.ratio());
        app.run(Action::PowerCalSave);
        assert!((hal::power_amps_ratio(&app.cal.user).unwrap() - SIM_POWER_RATIO).abs() < 1e-9);
        // the current jumps by 0.5 % while power counts
        app.set_power_input(10.0, 2.0);
        app.run(Action::SettingsOpen(super::super::settings::Page::sub(super::super::settings::Sub::Power(
            PowerJob::Ratio,
        ))));
        app.run(Action::PowerCalRun);
        for _ in 0..40_000 {
            app.measure();
            let (phase, running) = app.cal.power.as_ref().map_or((PowerPhase::Idle, false), |s| (s.phase, s.running()));
            if matches!(phase, PowerPhase::Power { .. }) {
                app.set_power_input(10.0, 2.01);
            }
            if !running {
                break;
            }
        }
        let s = app.cal.power.as_ref().unwrap();
        assert!(s.refused.as_deref().is_some_and(|r| r.contains("moved")), "{:?}", s.refused);
    }

    /// Leaving a power step's page while it measures stops it and gives the meter back; RESET forgets power's points.
    #[test]
    fn leaving_a_power_step_gives_the_meter_back() {
        use super::super::Action;
        with_files();
        let mut app = App::new();
        let was = meter_as(&app);
        app.set_power_input(10.0, 0.0);
        app.run(Action::SettingsOpen(super::super::settings::Page::sub(super::super::settings::Sub::Power(
            PowerJob::Volts,
        ))));
        app.run(Action::PowerCalRun);
        for _ in 0..200 {
            app.measure();
        }
        assert!(app.cal.power.as_ref().is_some_and(PowerStep::running));
        app.run(Action::SettingsToggle);
        assert!(app.cal.power.is_none());
        assert_eq!(meter_as(&app), was);
        app.cal.set_power(hal::POWER_VOLTS_ZERO, Point { count: 1.0, reference: 0.0 }, 1);
        app.run(Action::PowerCalReset);
        assert_eq!(app.cal.power_count(), 1, "armed by the first tap");
        app.run(Action::PowerCalReset);
        assert_eq!(app.cal.power_count(), 0);
    }
}
