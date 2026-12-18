// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The settings' Calibration section: the factory's points of each range and the user's own, in their places or beside
//! them ([`hal::calibration`]: the decode reads by both while the user's are on), kept in a file beside the settings
//! and handed to the decode as they change; the guided step that measures a point - the meter on the range at Slow,
//! the user's reference on the input, the mean of [`STEP_N`] readings turned back into a count along the lines in
//! use; and the export to the USB stick.

use std::path::{Path, PathBuf};

use opendm858_dmm::core::Status;
use opendm858_dmm::{Function, Range, Rate};
use opendm858_hal::dm858::calibration::{self as hal, How, Point, UserCal, UserPoint};
use opendm858_hal::dm858::{model, range};

use super::App;

/// The readings a measured point is the mean of.
pub const STEP_N: usize = 32;

/// The functions read by a calibration file, in the section's order (frequency and period are counted against the
/// crystal; the sensor has no file).
pub const FUNCTIONS: [Function; 9] =
    [Function::Dcv, Function::Acv, Function::Dci, Function::Aci, Function::Ohm2, Function::Ohm4, Function::Cap, Function::Cont, Function::Diode];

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

/// The section's state: the user's calibration (as the decode has it), its file, the step, the last export's folder.
#[derive(Clone, Debug, Default)]
pub struct Calibration {
    pub user: UserCal,
    file: Option<PathBuf>,
    pub step: Option<Step>,
    pub exported: Option<String>,
}

impl Calibration {
    /// The user's calibration from its file beside the settings (none there: on, no points), handed to the decode.
    pub fn load(state_file: Option<&Path>) -> Self {
        let file = state_file.map(hal::user_file_beside);
        let user = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).map_or_else(UserCal::default, |t| UserCal::parse(&t));
        hal::set_user(user.clone());
        Self { user, file, step: None, exported: None }
    }

    /// Power's point of the user's (hal::POWER_FILE): an amps range's zero, the volts' zero or their scale - in the
    /// place of the one before it.
    pub fn set_power(&mut self, range: u8, point: Point, now: u64) {
        self.user.points.retain(|p| !(p.function == hal::POWER_FILE && p.range == range));
        self.user.points.push(UserPoint { function: hal::POWER_FILE, range, over: None, point, how: How::Measured, when: now });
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
}
