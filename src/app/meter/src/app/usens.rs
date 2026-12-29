// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The user's own sensors (design/demo/usens.js): a name, the function its signal is read in - DC volts, DC current,
//! resistance on two or four wires, frequency - the unit it reads in, how its curve runs (lines from point to point,
//! or a least-squares fit) and its points, each measured (the mean of [`MEASURE_N`] readings, with their deviation) or
//! typed. As many are kept as are made, in a file of their own beside the settings (`sensors.txt`). The core reads
//! through the one in use (`opendm858_dmm::core::curve`); the texts the screen shows of them are made here.

use opendm858_dmm::core::curve::{Shape, UserCurve, INPUTS, MAX_DEGREE};
use opendm858_dmm::Function;

/// A point's MEASURE: the mean of this many readings, as the calibration's popup takes them.
pub const MEASURE_N: usize = 32;
/// The longest a sensor's name and unit may be.
pub const NAME_MAX: usize = 24;
pub const UNIT_MAX: usize = 8;

/// How a point was made: measured - the mean of readings, and their standard deviation - or typed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Made {
    Measured { sd: f64 },
    Typed,
}

/// A point of a sensor's curve: what its function reads (`x`, in the function's unit), what the sensor stands for
/// there (`y`, in the sensor's), how and when (seconds since 1970) it was made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
    pub made: Made,
    pub when: i64,
}

/// A user's sensor.
#[derive(Clone, Debug, PartialEq)]
pub struct UserSensor {
    pub id: u32,
    pub name: String,
    /// The function its signal is read in: one of `INPUTS`.
    pub input: Function,
    pub unit: String,
    /// A fit (of `degree`) between the points, or lines; the degree is kept while it runs on lines.
    pub fit: bool,
    pub degree: u8,
    /// In order of their inputs.
    pub points: Vec<Point>,
}

/// The function's name in a list, its short name on a tile, and in a sentence ("what DC current reads").
pub fn input_name(f: Function) -> &'static str {
    match f {
        Function::Dci => "DC current",
        Function::Ohm2 => "Resistance 2-wire",
        Function::Ohm4 => "Resistance 4-wire",
        Function::Freq => "Frequency",
        _ => "DC volts",
    }
}

pub fn input_short(f: Function) -> &'static str {
    match f {
        Function::Dci => "DCI",
        Function::Ohm2 => "2WR",
        Function::Ohm4 => "4WR",
        Function::Freq => "FREQ",
        _ => "DCV",
    }
}

pub fn input_words(f: Function) -> &'static str {
    match f {
        Function::Dci => "DC current",
        Function::Ohm2 => "2-wire resistance",
        Function::Ohm4 => "4-wire resistance",
        Function::Freq => "frequency",
        _ => "DC volts",
    }
}

/// The word the file keeps.
fn input_word(f: Function) -> &'static str {
    match f {
        Function::Dci => "dci",
        Function::Ohm2 => "2w",
        Function::Ohm4 => "4w",
        Function::Freq => "freq",
        _ => "dcv",
    }
}

fn input_of(word: &str) -> Option<Function> {
    INPUTS.into_iter().find(|f| input_word(*f) == word)
}

/// The units a function's input is written in, largest first.
pub fn input_units(f: Function) -> &'static [(&'static str, f64)] {
    crate::keyboard::units_of(f.unit())
}

/// `x` in the unit that keeps it at 1 or more, to `figs` significant figures (never in exponent form):
/// `12.031 mA`.
pub fn in_text(f: Function, x: f64, figs: usize) -> String {
    if !x.is_finite() {
        return "\u{2014}".into();
    }
    let (unit, k) = crate::keyboard::si_unit(x, input_units(f));
    let v = x.abs() / k;
    // (where `toPrecision` would write an exponent - far below the unit, or past the figures - the whole number)
    let e = if v > 0.0 { v.log10().floor() as i32 } else { 0 };
    let dec = if e < -7 || e >= figs as i32 { 0 } else { (figs as i32 - 1 - e).max(0) as usize };
    format!("{}{v:.dec$} {unit}", if x < 0.0 { "-" } else { "" })
}

impl UserSensor {
    /// A new sensor: on DC volts in volts, its two points reading 1:1 until they are set.
    pub fn new(id: u32, when: i64) -> Self {
        let pt = |v: f64| Point { x: v, y: v, made: Made::Typed, when };
        Self {
            id,
            name: format!("Sensor {id}"),
            input: Function::Dcv,
            unit: "V".into(),
            fit: false,
            degree: 2,
            points: vec![pt(0.0), pt(1.0)],
        }
    }

    /// The degree its fit takes: the one set, below the points' count.
    pub fn fit_degree(&self) -> u8 {
        self.degree.clamp(1, MAX_DEGREE).min(self.points.len().saturating_sub(1).max(1) as u8)
    }

    /// The curve the core reads through; `None` while its points make none.
    pub fn curve(&self) -> Option<UserCurve> {
        let pts: Vec<(f64, f64)> = self.points.iter().map(|p| (p.x, p.y)).collect();
        let shape = if self.fit { Shape::Fit(self.fit_degree()) } else { Shape::Lines };
        UserCurve::new(self.input, &pts, shape).ok()
    }

    /// Its points in order of their inputs.
    pub fn sort(&mut self) {
        self.points.sort_by(|a, b| a.x.total_cmp(&b.x));
    }

    /// The full scale it reads on: its points' largest output, up to the next power of ten.
    pub fn full_scale(&self) -> f64 {
        let big = self.points.iter().map(|p| p.y.abs()).fold(1e-9, f64::max);
        10f64.powf((big.log10() - 1e-9).ceil())
    }

    /// Its output's decimals: 4 1/2 digits on its full scale.
    pub fn decimals(&self) -> usize {
        let whole = format!("{}", (self.full_scale() + 1e-9).floor()).len();
        5usize.saturating_sub(whole)
    }

    /// Its output's integer places on the read-out: its full scale's.
    pub fn integers(&self) -> usize {
        format!("{}", (self.full_scale() + 1e-9).floor()).len()
    }

    /// An output in its unit and places: `7.500 bar`; a dash for none.
    pub fn out_text(&self, y: f64) -> String {
        if !y.is_finite() {
            return format!("\u{2014} {}", self.unit);
        }
        let dec = self.decimals();
        format!("{}{:.dec$} {}", if y < 0.0 { "-" } else { "" }, y.abs(), self.unit)
    }

    /// An input in the unit that keeps its largest point's at 1 or more, five figures there (`extra` more: a
    /// measured mean), so its inputs line up in its list: `12.0307 mA`.
    pub fn in_fmt(&self, x: f64, extra: usize) -> String {
        if !x.is_finite() {
            return "\u{2014}".into();
        }
        let big = self.points.iter().map(|p| p.x.abs()).fold(1e-30, f64::max);
        let (unit, k) = crate::keyboard::si_unit(big, input_units(self.input));
        let whole = format!("{}", (big / k + 1e-9).floor()).len();
        let dec = 5usize.saturating_sub(whole) + extra;
        format!("{}{:.dec$} {unit}", if x < 0.0 { "-" } else { "" }, x.abs() / k)
    }

    /// What its curve is now, as the card says it: `Lines through 5 points`, `Fit of degree 2, 5 points`.
    pub fn curve_text(&self) -> String {
        let n = self.points.len();
        if self.fit {
            format!("Fit of degree {}, {n} points", self.fit_degree())
        } else {
            format!("Lines through {n} points")
        }
    }

    /// What it is, under its name in a list: `DC current to bar, 5 points`.
    pub fn summary(&self) -> String {
        format!("{} to {}, {} points", input_name(self.input), self.unit, self.points.len())
    }

    /// Another point than `but` at the input `x`: lines would have no slope between them.
    pub fn clashes(&self, x: f64, but: Option<usize>) -> bool {
        self.points.iter().enumerate().any(|(i, p)| Some(i) != but && (p.x - x).abs() <= 1e-9 * p.x.abs().max(1e-12))
    }
}

/// The user's sensors, the one the Sensor function reads by (`None`: a built-in type) and the one last used.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserSensors {
    pub list: Vec<UserSensor>,
    pub in_use: Option<u32>,
    pub last: Option<u32>,
    next: u32,
}

impl UserSensors {
    pub fn get(&self, id: u32) -> Option<&UserSensor> {
        self.list.iter().find(|s| s.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut UserSensor> {
        self.list.iter_mut().find(|s| s.id == id)
    }

    /// The one the Sensor function reads by, while one does.
    pub fn using(&self) -> Option<&UserSensor> {
        self.in_use.and_then(|id| self.get(id))
    }

    /// A new sensor, kept at the list's end; its id.
    pub fn add(&mut self, when: i64) -> u32 {
        let id = self.next.max(self.list.iter().map(|s| s.id).max().unwrap_or(0) + 1);
        self.next = id + 1;
        self.list.push(UserSensor::new(id, when));
        id
    }

    /// Takes a sensor out; none is in use or last used then if it was.
    pub fn remove(&mut self, id: u32) -> Option<UserSensor> {
        let at = self.list.iter().position(|s| s.id == id)?;
        if self.in_use == Some(id) {
            self.in_use = None;
        }
        if self.last == Some(id) {
            self.last = None;
        }
        Some(self.list.remove(at))
    }

    /// A name no other sensor has (case aside): `true` if `name` is free for `id`.
    pub fn name_free(&self, name: &str, id: u32) -> bool {
        !self.list.iter().any(|s| s.id != id && s.name.eq_ignore_ascii_case(name.trim()))
    }

    /// The file's text: a header, the one in use and the one last used, then a block per sensor.
    pub fn text(&self) -> String {
        let mut t = String::from("# OpenDM858: the user's sensors (Settings > Measurement > User sensors)\n");
        if let Some(id) = self.in_use {
            t += &format!("in_use={id}\n");
        }
        if let Some(id) = self.last {
            t += &format!("last={id}\n");
        }
        for s in &self.list {
            t += &format!(
                "\n[sensor {}]\nname={}\nreads={}\nunit={}\ncurve={}\ndegree={}\n",
                s.id,
                s.name,
                input_word(s.input),
                s.unit,
                if s.fit { "fit" } else { "lines" },
                s.degree
            );
            for p in &s.points {
                let made = match p.made {
                    Made::Measured { sd } => format!("measured {sd:e}"),
                    Made::Typed => "typed -".into(),
                };
                t += &format!("point={:e} {:e} {made} {}\n", p.x, p.y, p.when);
            }
        }
        t
    }

    /// The sensors in `text` (as [`Self::text`] writes it); what it cannot read is left out.
    pub fn parse(text: &str) -> Self {
        let mut out = Self::default();
        let mut cur: Option<UserSensor> = None;
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(id) = line.strip_prefix("[sensor ").and_then(|r| r.strip_suffix(']')) {
                out.list.extend(cur.take());
                cur = id.trim().parse().ok().map(|id| UserSensor { points: Vec::new(), ..UserSensor::new(id, 0) });
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match (cur.as_mut(), k.trim()) {
                (None, "in_use") => out.in_use = v.parse().ok(),
                (None, "last") => out.last = v.parse().ok(),
                (Some(s), "name") if !v.is_empty() => s.name = v.chars().take(NAME_MAX).collect(),
                (Some(s), "reads") => s.input = input_of(v).unwrap_or(s.input),
                (Some(s), "unit") if !v.is_empty() => s.unit = v.chars().take(UNIT_MAX).collect(),
                (Some(s), "curve") => s.fit = v == "fit",
                (Some(s), "degree") => s.degree = v.parse::<u8>().map_or(s.degree, |d| d.clamp(1, MAX_DEGREE)),
                (Some(s), "point") => s.points.extend(point_of(v)),
                _ => {}
            }
        }
        out.list.extend(cur);
        // one sensor an id
        let mut seen = std::collections::HashSet::new();
        out.list.retain(|s| seen.insert(s.id));
        for s in &mut out.list {
            s.sort();
        }
        out.in_use = out.in_use.filter(|id| out.get(*id).is_some());
        out.last = out.last.filter(|id| out.get(*id).is_some());
        out.next = out.list.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        out
    }
}

/// A point's line: `x y measured sd when` or `x y typed - when`.
fn point_of(v: &str) -> Option<Point> {
    let w: Vec<&str> = v.split_whitespace().collect();
    let [x, y, how, sd, when] = w[..] else { return None };
    let (x, y) = (x.parse::<f64>().ok()?, y.parse::<f64>().ok()?);
    let made = match how {
        "measured" => Made::Measured { sd: sd.parse::<f64>().ok().filter(|s| s.is_finite() && *s >= 0.0)? },
        "typed" => Made::Typed,
        _ => return None,
    };
    (x.is_finite() && y.is_finite()).then_some(Point { x, y, made, when: when.parse().unwrap_or(0) })
}

/// The Sensor tab's categories (design/demo/usens.js `US_CATS`): what SENSOR reads by - a thermocouple, an RTD, a
/// thermistor, the 1N4148, or one of the user's sensors (their words are the tab's, ui/section.slint `SensorView`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensorCat {
    Tc,
    Rtd,
    Thermistor,
    Diode,
    User,
}

impl SensorCat {
    pub const ALL: [SensorCat; 5] = [Self::Tc, Self::Rtd, Self::Thermistor, Self::Diode, Self::User];

    /// The category of a sensor type.
    pub fn of(ty: opendm858_hal::dm858::sensor::SensorType) -> Self {
        use opendm858_hal::dm858::sensor::SensorType;
        match ty {
            SensorType::Rtd => Self::Rtd,
            SensorType::Thermistor => Self::Thermistor,
            SensorType::Diode => Self::Diode,
            SensorType::User => Self::User,
            _ => Self::Tc,
        }
    }
}

/// The point popup's tab: the point's fields, or how to make one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointTab {
    Point,
    Help,
}

/// Where a measured point is: nothing read yet (the reading now shows), reading, read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointPhase {
    Set,
    Run,
    Done,
}

/// A point's popup (design/demo/usens.js `usPopHtml`): a new point (`index` none) or one of the list; how it is
/// made; its input, its deviation when measured, its output; the readings MEASURE has taken so far. While it shows,
/// the meter reads the sensor's function (autoranged, its filter and dB off) and goes back after.
#[derive(Clone, Debug, PartialEq)]
pub struct PointPop {
    pub id: u32,
    pub index: Option<usize>,
    pub tab: PointTab,
    pub measured: bool,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub sd: Option<f64>,
    pub phase: PointPhase,
    pub got: Vec<f64>,
    /// the newest reading taken in: not again
    pub seen: u64,
    /// an edited point's date, kept while its input is
    pub when: i64,
    /// DELETE waits for its second tap
    pub armed: bool,
    was: (Function, opendm858_dmm::Range, opendm858_dmm::Rate),
    guard: super::calibration::Guard,
}

impl PointPop {
    /// OK keeps it: an input and an output, read if measured, and no other point at its input.
    pub fn can_ok(&self, s: &UserSensor) -> bool {
        let read = !self.measured || self.phase == PointPhase::Done;
        matches!((self.x, self.y), (Some(x), Some(_)) if read && !s.clashes(x, self.index))
    }
}

/// The point popup as it shows ([`super::App::us_pop_view`]): its tab; its title and what it is for; how the point is
/// made and what that means; the input's row - its name, its line (in the warning's colour when another point has
/// that input), its value, a box (typed) or not, the readings' share while MEASURE reads (-1: none); the output's
/// line and box; DELETE possible and waiting for its second tap; OK possible; MEASURE shown and reading. Its Help:
/// on DC current the amps Help with the sensor in the drawings and its 4-20 mA loop, else the function's wiring; the
/// fields' paragraphs.
#[derive(Clone, Debug, PartialEq)]
pub struct PointView {
    pub help: bool,
    pub title: String,
    pub sub: String,
    pub measured: bool,
    pub running: bool,
    pub how_note: String,
    pub in_name: String,
    pub in_note: String,
    pub in_warn: bool,
    pub in_value: String,
    pub in_box: bool,
    pub progress: f32,
    pub out_note: String,
    pub out_value: String,
    pub can_delete: bool,
    pub armed: bool,
    pub ok: bool,
    pub amps: Option<super::help::Help>,
    pub wiring: Option<super::wiring::Wiring>,
    pub fields: Vec<String>,
    /// the sensor's name, which the amps Help's drawings name the load by
    pub name: String,
}

impl super::App {
    /// Now, as a point is stamped: seconds since 1970.
    fn us_now(&self) -> i64 {
        i64::try_from(self.clock.unix_ns() / 1_000_000_000).unwrap_or(0)
    }

    /// A sensor changed: its points in order, kept, and read through again if it is the one in use.
    pub(super) fn us_changed(&mut self, id: u32) {
        if let Some(s) = self.usens.get_mut(id) {
            s.sort();
        }
        if self.usens.in_use == Some(id) {
            self.send_user_curve();
        }
        self.save_usens();
    }

    /// NEW: a sensor of the user's, its page open.
    pub(super) fn us_new(&mut self) {
        let id = self.usens.add(self.us_now());
        self.save_usens();
        self.open_settings(super::Page::sub(super::settings::Sub::UserSensor(id)));
        self.say("A new sensor: its two points read 1:1 until you set them");
    }

    /// DELETE (its second tap): the sensor gone; SENSOR reads a thermocouple again if it read by it.
    pub(super) fn us_delete(&mut self, id: u32) {
        if !self.arm(super::Armed::UsDelete(id)) {
            return;
        }
        let in_use = self.usens.in_use == Some(id);
        let Some(s) = self.usens.remove(id) else { return };
        if in_use {
            self.meter.set_user_curve(None);
            self.meter.set_sensor_type(opendm858_hal::dm858::sensor::SensorType::TcK);
            self.save_state();
        }
        self.save_usens();
        self.open_settings(super::Page::sub(super::settings::Sub::UserSensors));
        self.say(&format!("{} deleted", s.name));
    }

    /// Its function: the points keep their numbers, which the user checks.
    pub(super) fn us_input(&mut self, id: u32, f: Function) {
        let Some(s) = self.usens.get_mut(id).filter(|s| s.input != f && INPUTS.contains(&f)) else { return };
        s.input = f;
        let words = format!("{} reads {} now: its points keep their numbers, check them", s.name, input_words(f));
        self.us_changed(id);
        self.say(&words);
    }

    pub(super) fn us_fit(&mut self, id: u32, fit: bool) {
        if let Some(s) = self.usens.get_mut(id) {
            s.fit = fit;
            self.us_changed(id);
        }
    }

    pub(super) fn us_degree(&mut self, id: u32, degree: u8) {
        if let Some(s) = self.usens.get_mut(id) {
            s.degree = degree.clamp(1, MAX_DEGREE);
            self.us_changed(id);
        }
    }

    /// A name or a unit typed: a name no other sensor has, of 1 to [`NAME_MAX`] characters; a unit of 1 to
    /// [`UNIT_MAX`].
    pub(super) fn us_text(&mut self, id: u32, name: bool, text: &str) -> Result<(), String> {
        let t = text.trim();
        if t.is_empty() {
            return Err("it needs at least one character".into());
        }
        if name && !self.usens.name_free(t, id) {
            return Err("another sensor has this name".into());
        }
        let Some(s) = self.usens.get_mut(id) else { return Ok(()) };
        if name {
            s.name = t.chars().take(NAME_MAX).collect();
        } else {
            s.unit = t.chars().take(UNIT_MAX).collect();
        }
        self.us_changed(id);
        Ok(())
    }

    /// The Sensor tab's category on show: the one picked, else the type's in use.
    pub fn sensor_cat_shown(&self) -> SensorCat {
        self.sensor_cat.unwrap_or_else(|| SensorCat::of(self.meter.settings().sensor_type))
    }

    /// A category picked in the Sensor tab: what SENSOR reads by from now on - the thermocouple last used, the RTD,
    /// the thermistor, the 1N4148, or the user's sensor last used (else the first; with none, only the tiles' place
    /// shows, empty).
    pub(super) fn sensor_category(&mut self, c: SensorCat) {
        use opendm858_hal::dm858::sensor::SensorType;
        match c {
            SensorCat::User => {
                let last = self.usens.last.filter(|id| self.usens.get(*id).is_some());
                match last.or(self.usens.list.first().map(|s| s.id)) {
                    Some(id) => self.use_user_sensor(id),
                    None => self.sensor_cat = Some(SensorCat::User),
                }
            }
            c => {
                let ty = match c {
                    SensorCat::Rtd => SensorType::Rtd,
                    SensorCat::Thermistor => SensorType::Thermistor,
                    SensorCat::Diode => SensorType::Diode,
                    _ if self.meter.settings().sensor_type.is_tc() => self.meter.settings().sensor_type,
                    _ => self.last_tc,
                };
                let _ = self.apply(super::Action::SensorTypeSet(ty));
                self.toast.clear();
            }
        }
    }

    /// EDIT (the Sensor tab): the user's sensor in use - else the one last used - on its page in Settings.
    pub(super) fn sensor_edit(&mut self) {
        if let Some(id) = self.usens.in_use.or(self.usens.last).filter(|id| self.usens.get(*id).is_some()) {
            self.open_settings(super::Page::sub(super::settings::Sub::UserSensor(id)));
        }
    }

    /// A point's popup: a new one starts measured, the next one of the list opens as it was made. The meter reads
    /// the sensor's function while it shows.
    pub(super) fn us_pop_open(&mut self, id: u32, index: Option<usize>) {
        self.us_pop_close();
        let Some(s) = self.usens.get(id) else { return };
        let point = index.and_then(|i| s.points.get(i)).copied();
        let input = s.input;
        let guard = self.cal_guard();
        let m = self.meter.settings();
        let was = (m.function, m.range, m.rate);
        if m.function != input {
            self.meter.set_function(input);
            self.last = None;
            self.display.reset();
        }
        let _ = self.meter.set_range(opendm858_dmm::Range::Auto);
        let measured = point.is_none_or(|p| matches!(p.made, Made::Measured { .. }));
        self.us_pop = Some(PointPop {
            id,
            index: point.and(index),
            tab: PointTab::Point,
            measured,
            x: point.map(|p| p.x),
            y: point.map(|p| p.y),
            sd: point.and_then(|p| match p.made {
                Made::Measured { sd } => Some(sd),
                Made::Typed => None,
            }),
            phase: if point.is_some() && measured { PointPhase::Done } else { PointPhase::Set },
            got: Vec::new(),
            seen: 0,
            when: point.map_or(0, |p| p.when),
            armed: false,
            was,
            guard,
        });
        self.push_overlay(super::overlay::Overlay::UserPoint);
    }

    /// The popup gone (OK, CANCEL, a page left): the meter back to its function, range and rate.
    pub(super) fn us_pop_close(&mut self) {
        let Some(p) = self.us_pop.take() else { return };
        self.overlays.retain(|o| !matches!(o, super::overlay::Overlay::UserPoint));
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

    /// Measured or typed; not while it reads.
    pub(super) fn us_pop_how(&mut self, measured: bool) {
        if let Some(p) = self.us_pop.as_mut().filter(|p| p.phase != PointPhase::Run && p.measured != measured) {
            p.measured = measured;
            p.armed = false;
            if measured {
                p.phase = if p.sd.is_some() { PointPhase::Done } else { PointPhase::Set };
            }
        }
    }

    /// MEASURE: the next [`MEASURE_N`] steady readings' mean is its input, their deviation with it - again as often as
    /// wanted.
    pub(super) fn us_pop_measure(&mut self) {
        let seen = self.meter.reading().map_or(0, |r| r.timestamp_ns);
        if let Some(p) = self.us_pop.as_mut().filter(|p| p.measured) {
            p.phase = PointPhase::Run;
            p.got.clear();
            p.seen = seen;
            p.armed = false;
        }
    }

    /// A frame of the popup: while it reads, each new reading once - one that is no measurement (an overload, another
    /// function, the input settling) starts the count again. Its overlay gone, the meter goes back.
    pub(super) fn us_pop_tick(&mut self) {
        if self.us_pop.is_some() && !self.overlays.iter().any(|o| matches!(o, super::overlay::Overlay::UserPoint)) {
            self.us_pop_close();
            return;
        }
        let Some(r) = self.meter.reading() else { return };
        let input = self.us_pop.as_ref().and_then(|p| self.usens.get(p.id)).map(|s| s.input);
        let Some(p) = self.us_pop.as_mut() else { return };
        if p.phase != PointPhase::Run || r.timestamp_ns == p.seen {
            return;
        }
        p.seen = r.timestamp_ns;
        let steady = Some(r.function) == input
            && !r.overload
            && r.raw.is_finite()
            && !r.status.intersects(super::calibration::NOT_STEADY);
        if !steady {
            p.got.clear();
            return;
        }
        p.got.push(r.raw);
        if p.got.len() < MEASURE_N {
            return;
        }
        let n = p.got.len() as f64;
        let mean = p.got.iter().sum::<f64>() / n;
        p.sd = Some((p.got.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt());
        p.x = Some(mean);
        p.phase = PointPhase::Done;
        p.got.clear();
    }

    /// OK: the point kept (a new one added, one of the list changed), in order of the inputs.
    pub(super) fn us_pop_ok(&mut self) {
        let now = self.us_now();
        let Some(p) = self.us_pop.clone() else { return };
        let Some(s) = self.usens.get_mut(p.id) else { return };
        let (Some(x), Some(y)) = (p.x, p.y) else { return };
        if !p.can_ok(s) {
            return;
        }
        let made = match (p.measured, p.sd) {
            (true, Some(sd)) => Made::Measured { sd },
            _ => Made::Typed,
        };
        // an edited point keeps its date while its input is the one it had
        let kept = p.index.and_then(|i| s.points.get(i)).is_some_and(|q| q.x == x && q.made == made);
        let point = Point { x, y, made, when: if kept { p.when } else { now } };
        let words = match p.index {
            Some(i) if i < s.points.len() => {
                s.points[i] = point;
                format!("{}: the point is changed", s.name)
            }
            _ => {
                s.points.push(point);
                format!("{}: a point at {} added", s.name, in_text(s.input, x, 5))
            }
        };
        let id = p.id;
        self.us_pop_close();
        self.us_changed(id);
        self.say(&words);
    }

    /// DELETE (its second tap): the point gone - not one of the last two, which a curve needs.
    pub(super) fn us_pop_delete(&mut self) {
        let Some(p) = self.us_pop.as_mut() else { return };
        let Some(i) = p.index else { return };
        if !p.armed {
            p.armed = true;
            return;
        }
        let id = p.id;
        let Some(s) = self.usens.get_mut(id).filter(|s| s.points.len() > 2 && i < s.points.len()) else { return };
        s.points.remove(i);
        let words = format!("{}: the point is deleted", s.name);
        self.us_pop_close();
        self.us_changed(id);
        self.say(&words);
    }

    /// The point popup as it shows, while it does.
    pub fn us_pop_view(&self) -> Option<PointView> {
        use super::wiring::Topic;
        let p = self.us_pop.as_ref()?;
        let s = self.usens.get(p.id)?;
        let n = s.points.len();
        let title = match (p.x, p.y, p.index) {
            (Some(x), Some(y), _) => format!("{} \u{2192} {}", s.in_fmt(x, 0), s.out_text(y)),
            (_, _, None) => "A new point".to_string(),
            (_, _, Some(i)) => format!("Point {}", i + 1),
        };
        let sub = match p.index {
            None => format!("A new point on {}", s.name),
            Some(i) => format!("Point {} of {n} on {}", i + 1, s.name),
        };
        let clash = p.x.is_some_and(|x| s.clashes(x, p.index));
        let words = input_words(s.input);
        let (in_name, in_note, in_value, in_box, progress) = match (p.measured, p.phase) {
            (false, _) => {
                let note =
                    if clash { "Another point has this input".into() } else { format!("What {words} reads for it") };
                ("Input", note, p.x.map_or(String::new(), |x| s.in_fmt(x, 0)), true, -1.0)
            }
            (true, PointPhase::Set) => {
                let live = self
                    .newest
                    .as_ref()
                    .filter(|r| r.function == s.input && !r.overload && r.raw.is_finite())
                    .map_or("\u{2014}".to_string(), |r| s.in_fmt(r.raw, 0));
                ("Reading now", format!("MEASURE takes the mean of {MEASURE_N}"), live, false, -1.0)
            }
            (true, PointPhase::Run) => {
                let got = p.got.len();
                (
                    "Measuring",
                    format!("{got} of {MEASURE_N} readings"),
                    String::new(),
                    false,
                    got as f32 / MEASURE_N as f32,
                )
            }
            (true, PointPhase::Done) => {
                let note = if clash {
                    "Another point has this input".into()
                } else {
                    "The mean, \u{b1} the readings\u{2019} deviation".to_string()
                };
                let value = match (p.x, p.sd) {
                    (Some(x), Some(sd)) => format!("{} \u{b1} {}", s.in_fmt(x, 1), in_text(s.input, sd, 2)),
                    (Some(x), None) => s.in_fmt(x, 1),
                    _ => "\u{2014}".to_string(),
                };
                ("Input", note, value, false, -1.0)
            }
        };
        let topic = match s.input {
            Function::Ohm2 => Topic::Ohm2,
            Function::Ohm4 => Topic::Ohm4,
            Function::Freq => Topic::Freq,
            Function::Dci => Topic::Dci,
            _ => Topic::Dcv,
        };
        let amps = (s.input == Function::Dci).then(|| super::help::current(Topic::Dci, &s.name, "the sensor", true));
        let fields = vec![
            format!(
                "How it\u{2019}s made: Measured - put the sensor where it gives the output you know, then MEASURE has the \
                 meter read its signal {MEASURE_N} times and take their mean. Typed - from its data sheet or a certificate."
            ),
            format!("Input: what {words} reads for the point."),
            format!("Output: what the sensor stands for there, in {}.", s.unit),
            "Between the points the curve runs as its page sets it; past the first and the last it carries on, and the \
             reading says it is extrapolated."
                .to_string(),
        ];
        Some(PointView {
            help: p.tab == PointTab::Help,
            title,
            sub,
            measured: p.measured,
            running: p.phase == PointPhase::Run,
            how_note: if p.measured {
                "The meter reads the sensor on the input".into()
            } else {
                "From its data sheet or a certificate".into()
            },
            in_name: in_name.into(),
            in_note,
            in_warn: clash,
            in_value,
            in_box,
            progress,
            out_note: format!("What the sensor stands for there, in {}", s.unit),
            out_value: p.y.map_or(String::new(), |y| s.out_text(y)),
            can_delete: p.index.is_some() && n > 2,
            armed: p.armed,
            ok: p.can_ok(s),
            amps,
            wiring: (s.input != Function::Dci).then(|| topic.wiring()),
            fields,
            name: s.name.clone(),
        })
    }

    /// A point's input or output typed in its popup.
    pub(super) fn us_pop_take(&mut self, input: bool, v: f64) {
        if let Some(p) = self.us_pop.as_mut() {
            p.armed = false;
            if input {
                p.x = Some(v);
                p.sd = None;
            } else {
                p.y = Some(v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressure() -> UserSensor {
        let pt = |x: f64, y: f64, sd: f64| Point { x, y, made: Made::Measured { sd }, when: 1_766_000_000 };
        UserSensor {
            id: 1,
            name: "Pressure".into(),
            input: Function::Dci,
            unit: "bar".into(),
            fit: false,
            degree: 2,
            points: vec![
                pt(0.0040003, 0.0, 2.1e-7),
                pt(0.0080118, 2.5, 2.4e-7),
                pt(0.0120307, 5.0, 2.2e-7),
                pt(0.0160182, 7.5, 2.6e-7),
                pt(0.0199871, 10.0, 2.3e-7),
            ],
        }
    }

    #[test]
    fn the_texts_are_the_demos() {
        let s = pressure();
        assert_eq!(s.full_scale(), 10.0);
        assert_eq!(s.decimals(), 3);
        assert_eq!(s.out_text(7.5), "7.500 bar");
        assert_eq!(s.out_text(-0.25), "-0.250 bar");
        assert_eq!(s.in_fmt(0.0120307, 0), "12.031 mA");
        assert_eq!(s.in_fmt(0.0120307, 1), "12.0307 mA");
        assert_eq!(in_text(Function::Dci, 2.2e-7, 2), "0.22 \u{b5}A");
        assert_eq!(in_text(Function::Ohm2, 10_000.0, 5), "10.000 k\u{3a9}");
        assert_eq!(in_text(Function::Dci, 2.6e-15, 2), "0 \u{b5}A", "far below the unit: none of its places");
        assert_eq!(s.curve_text(), "Lines through 5 points");
        assert_eq!(s.summary(), "DC current to bar, 5 points");
        let fit = UserSensor { fit: true, ..s.clone() };
        assert_eq!(fit.curve_text(), "Fit of degree 2, 5 points");
        // a humidity probe to 92 %RH: on 100, two decimals
        let rh = UserSensor { unit: "%RH".into(), points: vec![s.points[0], Point { y: 92.0, ..s.points[1] }], ..s };
        assert_eq!((rh.full_scale(), rh.decimals(), rh.integers()), (100.0, 2, 3));
    }

    #[test]
    fn the_file_keeps_every_sensor_as_it_was() {
        let mut all = UserSensors::default();
        let a = all.add(5);
        let b = all.add(6);
        *all.get_mut(a).unwrap() = UserSensor { id: a, ..pressure() };
        let s = all.get_mut(b).unwrap();
        s.name = "Humidity".into();
        s.fit = true;
        s.degree = 3;
        all.in_use = Some(a);
        all.last = Some(a);
        let back = UserSensors::parse(&all.text());
        assert_eq!(back.list, all.list);
        assert_eq!((back.in_use, back.last), (Some(a), Some(a)));
        // what it cannot read is left out; a new one takes the next id
        let mut back = UserSensors::parse(
            "in_use=9\n[sensor 3]\nname=X\nreads=nope\npoint=1 2 typed - 0\npoint=junk\npoint=3 4 measured -1 0\n",
        );
        assert_eq!(back.in_use, None, "no sensor 9");
        assert_eq!(back.list.len(), 1);
        assert_eq!(back.list[0].input, Function::Dcv);
        assert_eq!(back.list[0].points.len(), 1);
        assert_eq!(back.add(0), 4);
    }

    #[test]
    fn a_new_sensor_reads_one_to_one_and_points_clash_on_one_input() {
        let s = UserSensor::new(7, 0);
        assert_eq!(s.name, "Sensor 7");
        assert_eq!(s.curve().unwrap().output(0.5), Some(0.5));
        let p = pressure();
        assert!(p.clashes(0.0120307, None));
        assert!(!p.clashes(0.0120307, Some(2)), "itself");
        assert!(!p.clashes(0.013, None));
    }

    #[test]
    fn the_fit_takes_a_degree_its_points_allow() {
        let mut s = UserSensor::new(1, 0);
        s.fit = true;
        s.degree = 3;
        assert_eq!(s.fit_degree(), 1, "two points: a line");
        assert_eq!(s.curve().unwrap().shape(), Shape::Fit(1));
    }

    /// Its readings are no temperatures: the limits are any numbers, typed and shown in its unit, and the unit of
    /// temperatures leaves them as they are.
    #[test]
    fn the_limits_are_in_the_sensors_own_unit() {
        use crate::app::{settings, Action};
        use crate::keyboard::KbTarget;
        use opendm858_dmm::{core::limits::Limits, settings::TempUnit};
        let mut app = crate::app::App::new();
        app.usens.list.push(pressure());
        app.use_user_sensor(1);
        app.meter.set_limits(Limits { on: true, lo: 4.0, hi: 6.0 });
        app.run(Action::KbOpen(KbTarget::LimitHi));
        let kb = app.keyboard().expect("the keypad");
        assert_eq!((kb.hint(), kb.unit_word.as_deref()), ("in bar".to_string(), Some("bar")));
        "5000".chars().for_each(|c| app.run(Action::KbInput(c)));
        app.run(Action::KbOk);
        app.run(Action::TempUnitSet(TempUnit::F));
        assert_eq!((app.meter.limits().lo, app.meter.limits().hi), (4.0, 5000.0));
        let typed = |r: settings::Row| match r.kind {
            settings::Kind::Typed { value, .. } => Some(value),
            _ => None,
        };
        let texts: Vec<String> = settings::limit_rows(&app, false).0.into_iter().filter_map(typed).collect();
        assert_eq!(texts, ["4 bar", "5000 bar"]);
    }

    /// The sensor in use gives the core its unit with its input: the readings carry it - their files' unit column,
    /// SCPI - and a new unit is theirs from the next reading.
    #[test]
    fn the_sensor_in_use_gives_its_unit_to_the_readings() {
        let mut app = crate::app::App::new();
        app.usens.list.push(pressure());
        app.use_user_sensor(1);
        app.settle();
        assert_eq!(app.meter.sensor_params().user_unit.as_str(), "bar");
        let cfg = |app: &crate::app::App| app.meter.snapshot().config.and_then(|c| c.user_unit().map(str::to_string));
        assert_eq!(cfg(&app).as_deref(), Some("bar"));
        app.us_text(1, false, "kPa").unwrap();
        app.settle();
        assert_eq!(cfg(&app).as_deref(), Some("kPa"));
        let mut out = Vec::new();
        let stamps = opendm858_dmm::core::csv::Stamps { epoch_unix_ns: 0, offset_min: 0 };
        opendm858_dmm::core::csv::write(&mut out, &app.meter.memory(), stamps).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.lines().nth(1).is_some_and(|l| l.contains(",kPa,SENSOR,")), "{text}");
    }

    #[test]
    fn names_are_one_each() {
        let mut all = UserSensors::default();
        let a = all.add(0);
        let b = all.add(0);
        assert!(!all.name_free("sensor 1", b));
        assert!(all.name_free("Sensor 1", a), "its own");
        assert!(all.remove(a).is_some());
        assert!(all.name_free("Sensor 1", b));
    }
}
