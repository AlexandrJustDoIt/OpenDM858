// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The settings' Calibration section: the factory's points of each range and the user's own, in their places or beside
//! them ([`hal::calibration`]: the decode reads by both while the user's are on), kept in a file beside the settings
//! and handed to the decode as they change; the guided step that measures a point - the meter on the range at Slow,
//! the user's reference on the input, the mean of [`STEP_N`] readings turned back into a count along the lines in
//! use; power's steps, each against the meter's own DC volts or DC current ([`PowerJob`]); and the export to the USB
//! stick.

use std::path::{Path, PathBuf};

use opendm858_dmm::core::Status;
use opendm858_dmm::{Function, Range, Rate, Reading};
use opendm858_hal::dm858::calibration::{self as hal, How, Point, UserCal, UserPoint};
use opendm858_hal::dm858::frontend::{Debug, DebugReply, PowerCounts};
use opendm858_hal::dm858::{model, range, stock_config};

use super::App;

/// The readings a measured point is the mean of.
pub const STEP_N: usize = 32;

/// The functions read by a calibration file, in the section's order (frequency and period are counted against the
/// crystal; the sensor has no file).
pub const FUNCTIONS: [Function; 9] =
    [Function::Dcv, Function::Acv, Function::Dci, Function::Aci, Function::Ohm2, Function::Ohm4, Function::Cap, Function::Cont, Function::Diode];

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

    /// The meter's ranges with a file of their own, a function's in turn (the two top current ranges read by one file:
    /// the first of them stands for both).
    pub fn all() -> Vec<Self> {
        let mut out: Vec<Self> = Vec::new();
        for f in FUNCTIONS {
            let n = range::range_count(f.wire()).max(1) as u8;
            for r in 0..n {
                let at = Self::new(f, r);
                if at.file().is_some() && !out.iter().any(|o| o.function == f && o.file() == at.file()) {
                    out.push(at);
                }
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
        hal::file_full_scale(self.function.wire(), self.range as i8, model::model())
    }

    /// Its factory points and the file's path; none without a file.
    pub fn factory(self) -> Option<(Vec<Point>, String)> {
        let (f, r) = self.file()?;
        hal::factory(f, r)
    }

    /// The factory's largest reference: the range's full scale in the file's unit.
    fn full(self) -> Option<f64> {
        self.factory().map(|(p, _)| p.iter().map(|q| q.reference.abs()).fold(0.0, f64::max)).filter(|f| *f > 0.0)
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

    /// Its name on the section's row: its full scale (`100 mV`), or the two current ranges that read by the top file.
    pub fn label(self) -> String {
        let units = crate::keyboard::units_of(self.function.unit());
        match self.function {
            Function::Cont => crate::keyboard::si_text(1000.0, units),
            Function::Diode => crate::keyboard::si_text(2.0, units),
            f @ (Function::Dci | Function::Aci) if self.range >= 5 && range::range_count(f.wire()) > 6 => {
                format!("{} and {}", crate::keyboard::si_text(range::full_scale(f.wire(), 5), units), crate::keyboard::si_text(range::full_scale(f.wire(), 6), units))
            }
            f => crate::keyboard::si_text(range::full_scale(f.wire(), self.range as i8), units),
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
            (Function::Dcv, 0 | 1) => &[1.3, -1.3],
            (Function::Acv, 0 | 1) => &[1.3],
            _ => &[],
        }
    }

    /// The meter's range for it.
    pub fn range_setting(self) -> Range {
        if self.function.has_ranges() && range::range_count(self.function.wire()) > 1 { Range::Index(self.range) } else { Range::Auto }
    }
}

/// Where a point of a range's page is: the factory's (its index in the file), one of the user's added beside them (its
/// index among those), or a place at 130 % (its index among the range's places).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointAt {
    Factory(u8),
    Added(u8),
    Place(u8),
}

/// A point of a range's page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PointRef {
    pub at: CalRange,
    pub point: PointAt,
}

/// Whose a point is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Whose {
    Factory,
    /// The user's: how and when; over the factory's point it replaced, where it replaced one.
    Mine { how: How, when: u64, factory: Option<Point> },
    /// A place nobody has measured.
    Nobody,
}

/// A point as its page shows it: its reference in the function's plain unit, its count (none for a place), whose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointView {
    pub point: PointAt,
    pub reference: f64,
    pub count: Option<f64>,
    pub whose: Whose,
}

/// The guided step on a range: the point it measures again (or a new one), the reference's true value (the plain unit),
/// what it has measured, and the meter's function, range and rate to go back to.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub at: CalRange,
    pub point: Option<PointAt>,
    pub truth: Option<f64>,
    pub running: bool,
    pub got: Vec<f64>,
    /// the newest reading taken in: not again
    pub seen: u64,
    pub result: Option<StepResult>,
    was: (Function, Range, Rate),
}

/// What a step measured: the count (the mean of the readings, turned back along the lines in use), its spread in
/// counts, and what the factory's points alone read it as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepResult {
    pub count: f64,
    pub spread: f64,
    pub factory_reads: Option<f64>,
}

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

/// The section's state: the user's calibration (as the decode has it), its file, the step, power's step, the last
/// export's folder.
#[derive(Clone, Debug, Default)]
pub struct Calibration {
    pub user: UserCal,
    file: Option<PathBuf>,
    pub step: Option<Step>,
    pub power: Option<PowerStep>,
    pub exported: Option<String>,
}

impl Calibration {
    /// The user's calibration from its file beside the settings (none there: on, no points), handed to the decode.
    pub fn load(state_file: Option<&Path>) -> Self {
        let file = state_file.map(hal::user_file_beside);
        let user = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).map_or_else(UserCal::default, |t| UserCal::parse(&t));
        hal::set_user(user.clone());
        Self { user, file, step: None, power: None, exported: None }
    }

    /// Power's point of the user's (hal::POWER_FILE): an amps range's zero, the volts' zero or their scale - in the
    /// place of the one before it.
    pub fn set_power(&mut self, range: u8, point: Point, now: u64) {
        self.user.points.retain(|p| !(p.function == hal::POWER_FILE && p.range == range));
        self.user.points.push(UserPoint { function: hal::POWER_FILE, range, over: None, point, how: How::Measured, when: now });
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
        hal::set_user(self.user.clone());
        if let Some(f) = &self.file {
            if let Some(dir) = f.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(f, self.user.text());
        }
    }

    /// The user's points of a range's file.
    fn mine(&self, at: CalRange) -> Vec<(usize, &UserPoint)> {
        let Some((f, r)) = at.file() else { return Vec::new() };
        self.user.points.iter().enumerate().filter(|(_, p)| p.function == f && p.range == r).collect()
    }

    /// How many of a range's points are the user's.
    pub fn mine_count(&self, at: CalRange) -> usize {
        self.mine(at).len()
    }

    /// The meter reads this range by a point of the user's now.
    pub fn in_use(&self, at: CalRange) -> bool {
        self.user.on && self.mine_count(at) > 0
    }

    /// A range's points as its page shows them: the factory's with the user's in their places, the user's added, and
    /// the places nobody has filled (a point of the user's within 5 % of the range from one fills it) - the largest
    /// reference first.
    pub fn points(&self, at: CalRange) -> Vec<PointView> {
        let Some((factory, _)) = at.factory() else { return Vec::new() };
        let mine = self.mine(at);
        let mut out: Vec<PointView> = factory
            .iter()
            .enumerate()
            .map(|(i, p)| match mine.iter().find(|(_, u)| u.over == Some(i as u8)) {
                Some((_, u)) => PointView {
                    point: PointAt::Factory(i as u8),
                    reference: at.to_plain(u.point.reference),
                    count: Some(u.point.count),
                    whose: Whose::Mine { how: u.how, when: u.when, factory: Some(*p) },
                },
                None => PointView { point: PointAt::Factory(i as u8), reference: at.to_plain(p.reference), count: Some(p.count), whose: Whose::Factory },
            })
            .collect();
        for (k, (_, u)) in mine.iter().filter(|(_, u)| u.over.is_none_or(|i| usize::from(i) >= factory.len())).enumerate() {
            out.push(PointView { point: PointAt::Added(k as u8), reference: at.to_plain(u.point.reference), count: Some(u.point.count), whose: Whose::Mine { how: u.how, when: u.when, factory: None } });
        }
        let fs = at.file_fs();
        for (s, share) in at.places().iter().enumerate() {
            let place = share * fs;
            if !out.iter().any(|p| (p.reference - place).abs() < 0.05 * fs) {
                out.push(PointView { point: PointAt::Place(s as u8), reference: place, count: None, whose: Whose::Nobody });
            }
        }
        out.sort_by(|a, b| b.reference.total_cmp(&a.reference));
        out
    }

    pub fn point(&self, p: PointRef) -> Option<PointView> {
        self.points(p.at).into_iter().find(|v| v.point == p.point)
    }

    /// The index in the user's points of the one at `point` (the factory's it replaced, or an added one).
    fn index_of(&self, at: CalRange, point: PointAt) -> Option<usize> {
        let factory_len = at.factory().map_or(0, |(f, _)| f.len());
        let mine = self.mine(at);
        match point {
            PointAt::Factory(i) => mine.iter().find(|(_, u)| u.over == Some(i)).map(|(j, _)| *j),
            PointAt::Added(k) => mine.iter().filter(|(_, u)| u.over.is_none_or(|i| usize::from(i) >= factory_len)).nth(usize::from(k)).map(|(j, _)| *j),
            PointAt::Place(_) => None,
        }
    }

    /// Sets a point: its reference (the plain unit) and its count, made `how` now - in the factory's point's place, in
    /// the place of one of the user's, or added (a place, or a new one).
    pub fn set(&mut self, at: CalRange, point: Option<PointAt>, reference: f64, count: f64, how: How, now: u64) {
        let Some((function, range)) = at.file() else { return };
        let new = UserPoint {
            function,
            range,
            over: match point {
                Some(PointAt::Factory(i)) => Some(i),
                _ => None,
            },
            point: Point { count, reference: at.to_file(reference) },
            how,
            when: now,
        };
        match point.and_then(|p| self.index_of(at, p)) {
            Some(j) => self.user.points[j] = new,
            None => self.user.points.push(new),
        }
        self.store();
    }

    /// A point back to the factory's: the user's in its place goes (an added one goes altogether).
    pub fn undo(&mut self, p: PointRef) {
        if let Some(j) = self.index_of(p.at, p.point) {
            self.user.points.remove(j);
            self.store();
        }
    }

    /// A range back to the factory's points.
    pub fn reset(&mut self, at: CalRange) {
        if let Some((f, r)) = at.file() {
            self.user.points.retain(|p| !(p.function == f && p.range == r));
            self.store();
        }
    }

    pub fn set_on(&mut self, on: bool) {
        self.user.on = on;
        self.store();
    }

    /// The reference's uncertainty, % of its value.
    pub fn set_uncertainty(&mut self, pct: f64) {
        self.user.uncertainty = Some(pct);
        self.store();
    }
}

impl App {
    /// Opens the guided step on `at`, measuring `point` again or a new one (its true value set where it is known): the
    /// meter goes to the range at Slow, the step's page shows.
    pub(super) fn cal_step_open(&mut self, at: CalRange, point: Option<PointAt>, truth: Option<f64>) {
        self.cal_step_close();
        let s = self.meter.settings();
        let was = (s.function, s.range, s.rate);
        if s.function != at.function {
            self.meter.set_function(at.function);
            self.last = None;
            self.display.reset();
        }
        let _ = self.meter.set_range(at.range_setting());
        self.meter.set_rate(Rate::Slow);
        self.cal.step = Some(Step { at, point, truth, running: false, got: Vec::new(), seen: 0, result: None, was });
        self.open_settings(super::settings::Page::sub(super::settings::Sub::CalStep(at)));
    }

    /// Leaves the step: the meter back to its function, range and rate.
    pub(super) fn cal_step_close(&mut self) {
        let Some(step) = self.cal.step.take() else { return };
        let (function, range, rate) = step.was;
        if self.meter.settings().function != function {
            self.meter.set_function(function);
            self.last = None;
            self.display.reset();
        }
        let _ = self.meter.set_range(range);
        self.meter.set_rate(rate);
    }

    /// MEASURE: the next [`STEP_N`] readings of the range make the point - once the reference's true value and its
    /// uncertainty are typed.
    pub(super) fn cal_step_run(&mut self) {
        if self.cal.step.as_ref().is_none_or(|s| s.truth.is_none()) || self.cal.user.uncertainty.is_none() {
            self.say("Type the true value and its uncertainty first");
            return;
        }
        let seen = self.meter.reading().map_or(0, |r| r.timestamp_ns);
        if let Some(s) = self.cal.step.as_mut() {
            s.running = true;
            s.got.clear();
            s.result = None;
            s.seen = seen;
        }
    }

    /// A frame of the step while it measures: each new reading of its range once; a reading that is no measurement
    /// (an overload, a range the meter left) starts the count again.
    pub(super) fn cal_step_tick(&mut self) {
        let Some(r) = self.meter.reading() else { return };
        let Some(s) = self.cal.step.as_mut() else { return };
        if !s.running || r.timestamp_ns == s.seen {
            return;
        }
        s.seen = r.timestamp_ns;
        let ours = r.function == s.at.function && (s.at.range_setting() == Range::Auto || r.range == Range::Index(s.at.range));
        if !ours || r.overload || r.status.intersects(Status::GAP | Status::RANGE_SET) || !r.raw.is_finite() {
            s.got.clear();
            return;
        }
        s.got.push(r.raw);
        if s.got.len() < STEP_N {
            return;
        }
        let n = s.got.len() as f64;
        let mean = s.got.iter().sum::<f64>() / n;
        let sd = (s.got.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
        let (w, ri, m) = (s.at.function.wire(), s.at.range as i8, model::model());
        let count = hal::count_for(w, ri, mean, m, &self.cal.user);
        let spread = count.zip(hal::count_for(w, ri, mean + sd, m, &self.cal.user)).map(|(a, b)| (b - a).abs());
        s.running = false;
        s.result = count.map(|count| StepResult { count, spread: spread.unwrap_or(0.0), factory_reads: hal::factory_reads(w, ri, count, m) });
        if s.result.is_none() {
            self.say("No calibration file for this range: nothing to measure by");
        }
    }

    /// SAVE: the point measured, in its place - the factory's it replaces, the user's it measured again, or added.
    pub(super) fn cal_step_save(&mut self) {
        let Some(s) = self.cal.step.clone() else { return };
        let (Some(truth), Some(res)) = (s.truth, s.result) else { return };
        let point = s.point.filter(|p| !matches!(p, PointAt::Place(_)));
        let now = u64::try_from(self.clock.unix_ns() / 1_000_000_000).unwrap_or(0);
        self.cal.set(s.at, point, truth, res.count, How::Measured, now);
        self.cal_step_close();
        self.open_settings(super::settings::Page::sub(super::settings::Sub::CalRange(s.at)));
        self.say("Point saved: the range reads by it now");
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
            std::fs::write(dir.join("calibration.txt"), self.cal.user.text())?;
            std::fs::write(dir.join("points.csv"), self.cal_table())?;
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

    /// Every point of every range, as the meter reads by them now and whose: `function,range,reference,unit,count,
    /// whose,how,when` - the reference in the function's plain unit.
    pub(crate) fn cal_table(&self) -> String {
        let mut out = String::from("function,range,reference,unit,count,whose,how,when\n");
        for at in CalRange::all() {
            for p in self.cal.points(at) {
                let Some(count) = p.count else { continue };
                let (whose, how, when) = match p.whose {
                    Whose::Factory => ("factory", "", String::new()),
                    Whose::Mine { how, when, .. } => ("mine", how.word(), when.to_string()),
                    Whose::Nobody => continue,
                };
                out.push_str(&format!("{},{},{},{},{count},{whose},{how},{when}\n", at.function.name(), at.label(), p.reference, at.function.unit().symbol()));
            }
        }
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

    /// The meter back to the function, range, rate and SENSE it had before the step measured.
    fn power_cal_restore(&mut self) {
        let Some((function, range, rate, sense)) = self.cal.power.as_mut().and_then(|s| s.was.take()) else { return };
        self.power_cal_go(function, range, rate);
        if self.meter.settings().power_sense != sense {
            self.meter.set_power_sense(sense);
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
    /// reference with the DC function; AD2's ratio only on fresh zeros. DC power runs without SENSE: Sense LO need not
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
        if was.3 {
            self.meter.set_power_sense(false);
        }
        if let Some(p) = self.cal.power.as_mut() {
            *p = PowerStep { was: Some(was), ..PowerStep::new(job) };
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
    /// before or after power's counts. A reading still settling from the switch starts the count again.
    fn power_cal_dc(&mut self, r: &Reading, function: Function, after: bool) {
        if r.function != function || r.status.intersects(Status::GAP | Status::RANGE_SET | Status::SETTLING) {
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
        eprintln!(
            "opendm858: power calibration: {}{} {mean:e} over {} readings ({lo:e} to {hi:e}) on range {dc_range}",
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
            s.got.push(f64::from(p.volts));
            s.amps.push(f64::from(p.amps));
        }
        if r.timestamp_ns < t0 + COUNTS_AFTER_NS {
            return;
        }
        let PowerCounts { amps, volts, .. } = counts;
        s.counts.push((range, amps, volts));
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
        s.read = Some((mean(&s.got), mean(&s.amps)));
        let (v, a) = (mean(&s.got), mean(&s.amps));
        eprintln!("opendm858: power calibration: DC power on range {range}: counts {amps:.1} A, {volts:.1} V");
        eprintln!("opendm858: power calibration: power read {v:e} V, {a:e} A");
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
                let m = model::model();
                let zero = self.cal.user.of(hal::POWER_FILE, range).last().map_or(0.0, |p| p.point.count);
                let Some(per) = hal::power_cal(range as i8, m, &self.cal.user).map(|c| c.amps_per_count) else {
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
        hal::set_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../kernel/sunxi/caldata"));
    }

    #[test]
    fn the_ranges_with_a_file_of_their_own() {
        with_files();
        let all = CalRange::all();
        assert!(all.contains(&CalRange::new(Function::Dcv, 0)) && all.contains(&CalRange::new(Function::Diode, 0)));
        assert!(!all.iter().any(|a| matches!(a.function, Function::Freq | Function::Period | Function::Sensor)));
        let top: Vec<_> = all.iter().filter(|a| a.function == Function::Dci && a.file() == Some((2, 5))).collect();
        assert_eq!(top.len(), 1, "the two top current ranges read by one file: one row");
        assert_eq!(CalRange::new(Function::Dcv, 0).label(), "100 mV");
        assert_eq!(CalRange::parse("dcv-0"), Some(CalRange::new(Function::Dcv, 0)));
        assert_eq!(CalRange::new(Function::Ohm2, 1).word(), "2wr-1");
    }

    /// A range's points: the factory's, the user's in their places and beside them, the places, largest first; back
    /// to the factory's one by one or all.
    #[test]
    fn points_in_their_places() {
        with_files();
        let at = CalRange::new(Function::Dcv, 0);
        let mut c = Calibration::default();
        let p = c.points(at);
        assert_eq!(p.len(), 9, "seven factory points and the two 130 % places");
        assert!(matches!(p[0], PointView { point: PointAt::Place(0), count: None, .. }) && (p[0].reference - 0.13).abs() < 1e-12);
        assert!((p[1].reference - 0.1).abs() < 1e-12 && p[1].whose == Whose::Factory);
        c.set(at, None, 0.1300021, 7_621_412.0, How::Measured, 5);
        let p = c.points(at);
        assert_eq!(p.len(), 9, "the point fills the place");
        assert!(matches!(p[0].whose, Whose::Mine { how: How::Measured, .. }) && (p[0].reference - 0.1300021).abs() < 1e-12);
        let hundred = p[1].point;
        c.set(at, Some(hundred), 0.1, 5_867_800.0, How::Typed, 6);
        let v = c.point(PointRef { at, point: hundred }).unwrap();
        assert!(matches!(v.whose, Whose::Mine { factory: Some(_), .. }) && v.count == Some(5_867_800.0));
        assert_eq!(c.mine_count(at), 2);
        c.undo(PointRef { at, point: hundred });
        assert_eq!(c.point(PointRef { at, point: hundred }).unwrap().whose, Whose::Factory);
        c.reset(at);
        assert_eq!(c.mine_count(at), 0);
    }

    /// The guided step: the meter goes to the range at Slow; MEASURE waits for the reference's uncertainty, then takes
    /// 32 readings of the reference on the input; SAVE makes the point - the range reads by it, its uncertainty says
    /// so - and the meter goes back to what it was.
    #[test]
    fn the_guided_step_measures_a_point() {
        use super::super::settings::{Page, Sub};
        use super::super::Action;
        with_files();
        let mut app = App::new();
        let before = (app.meter.settings().function, app.meter.settings().range, app.meter.settings().rate);
        let at = CalRange::new(Function::Dcv, 0);
        app.run(Action::CalMeasure(PointRef { at, point: PointAt::Place(0) }));
        let s = app.cal.step.as_ref().expect("the step is open");
        assert!((s.truth.unwrap() - 0.13).abs() < 1e-12, "the place's reference: 130 mV");
        let set = app.meter.settings();
        assert_eq!((set.function, set.range, set.rate), (Function::Dcv, Range::Index(0), Rate::Slow));
        assert_eq!(app.settings_page(), Some(Page::sub(Sub::CalStep(at))));
        app.run(Action::CalRun);
        assert!(!app.cal.step.as_ref().unwrap().running, "no uncertainty yet: nothing measured");
        app.cal.set_uncertainty(0.002);
        app.set_input(0.13);
        app.run(Action::CalRun);
        for _ in 0..4000 {
            app.measure();
            if app.cal.step.as_ref().unwrap().result.is_some() {
                break;
            }
        }
        let r = app.cal.step.as_ref().unwrap().result.expect("32 readings came");
        let want = hal::count_for(Function::Dcv.wire(), 0, 0.13, model::model(), &UserCal::default()).unwrap();
        assert!((r.count - want).abs() < 1.0, "the factory's lines at 130 mV: {} for {want}", r.count);
        app.run(Action::CalSave);
        assert_eq!(app.cal.mine_count(at), 1);
        assert!(app.cal.step.is_none());
        assert_eq!(app.settings_page(), Some(Page::sub(Sub::CalRange(at))), "back on the range's page");
        let set = app.meter.settings();
        assert_eq!((set.function, set.range, set.rate), before, "the meter as it was");
        // a reading on the range: the uncertainty on the user's calibration
        app.run(Action::SettingsToggle);
        app.run(Action::Range(0));
        app.set_input(0.05);
        app.settle();
        let t = app.uncertainty().text();
        assert!(t.ends_with("My calibration + 0.002 %"), "{t}");
        app.cal.set_on(false);
        assert!(app.uncertainty().text().ends_with("1 year"), "off: the factory's");
        hal::set_user(UserCal::default());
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
        app.cal.set(at, None, 0.13, 7_622_354.0, How::Measured, 9);
        app.cal_export();
        let shown = app.cal.exported.clone().expect("exported");
        let dir = root.join(&shown);
        assert!(dir.join("cali_0_0.cal").is_file() && dir.join("cali_8_0.cal").is_file(), "the factory's files");
        assert_eq!(std::fs::read(dir.join("cali_0_0.cal")).unwrap(), std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../kernel/sunxi/caldata/cali_0_0.cal")).unwrap(), "as they are");
        assert!(std::fs::read_to_string(dir.join("calibration.txt")).unwrap().contains("point 0 0 - 7622354 130 measured 9"));
        let table = std::fs::read_to_string(dir.join("points.csv")).unwrap();
        assert!(table.starts_with("function,range,reference,unit,count,whose,how,when\n"));
        assert!(table.contains("DCV,100 mV,0.13,V,7622354,mine,measured,9\n") && table.contains(",factory,,\n"), "{table}");
        let _ = std::fs::remove_dir_all(root);
        hal::set_user(UserCal::default());
    }

    /// The file beside the settings: written as the points change, read at the start.
    #[test]
    fn the_users_calibration_keeps_in_its_file() {
        with_files();
        let dir = std::env::temp_dir().join(format!("opendm858-cal-{}", std::process::id()));
        let state = dir.join("state.txt");
        let at = CalRange::new(Function::Acv, 1);
        let mut c = Calibration::load(Some(&state));
        c.set_uncertainty(0.002);
        c.set(at, None, 1.3, 162_000.0 * 100.0, How::Measured, 9);
        let back = Calibration::load(Some(&state));
        assert_eq!(back.user, c.user);
        assert_eq!(back.mine_count(at), 1);
        let _ = std::fs::remove_dir_all(dir);
        hal::set_user(UserCal::default());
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
        hal::set_user(UserCal::default());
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
        let m = model::model();
        let per = |app: &App| hal::power_volts_per_count(0, m, &app.cal.user);
        assert!((per(&app) - 10.0 / count).abs() < 1e-15, "no zero yet: the scale through the converters' zero");
        app.cal.set_power(hal::POWER_VOLTS_ZERO, Point { count: SIM_POWER_VOLTS_ZERO, reference: 0.0 }, 1);
        assert!((per(&app) - 1.0 / SIM_POWER_VOLTS_COUNTS).abs() < 1e-15, "the zero taken after: the unit's own");
        hal::set_user(UserCal::default());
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
        hal::set_user(UserCal::default());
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
        hal::set_user(UserCal::default());
    }
}
