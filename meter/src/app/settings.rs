// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The settings: what each of their sections and pages holds, as the screen shows it. Ten sections in the column at
//! the left (it scrolls); the open one's rows at the right, in groups - each group a card under a small title - and
//! the pages that open from a row (the Wi-Fi networks, the hardware, a range's calibration and the step that measures
//! a point of it, power's calibration steps). A row is a name, a dim line about it, and what it holds at the
//! card's right edge: a switch, a choice of a few, a value picked from a list that opens under its button, a value
//! typed on a keyboard, a page of its own, a command, or a fact that is only read. `ui/layout.rs` places them and
//! `ui/settings.slint` draws them; a row's control runs its [`Action`].
//!
//! Changes to the network wait for APPLY ([`App::settings_pending`]), so a slip of the finger cuts nothing off.

use opendm858_dmm::Function;

use super::calibration::{
    category, category_functions, category_name, category_word, function_name, power_range_label, power_ranges,
    CalRange, PointRef, PowerJob, PowerPhase, PowerResult, Whose, CATEGORIES, STEP_N,
};
use super::{Action, App, ListKind, Severity};
use crate::keyboard::KbTarget;
use crate::net::NetMode;

/// A section of the settings: an entry of the column at the left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSection {
    #[default]
    Measurement,
    Calibration,
    Display,
    Sound,
    Network,
    DateTime,
    Usb,
    Updates,
    System,
    About,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 10] = [
        Self::Measurement,
        Self::Calibration,
        Self::Display,
        Self::Sound,
        Self::Network,
        Self::DateTime,
        Self::Usb,
        Self::Updates,
        Self::System,
        Self::About,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Measurement => "Measurement",
            Self::Calibration => "Calibration",
            Self::Display => "Display",
            Self::Sound => "Sound",
            Self::Network => "Network",
            Self::DateTime => "Date & time",
            Self::Usb => "USB stick",
            Self::Updates => "Updates",
            Self::System => "System",
            Self::About => "About",
        }
    }

    /// The word scripts use.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Measurement => "measurement",
            Self::Calibration => "calibration",
            Self::Display => "display",
            Self::Sound => "sound",
            Self::Network => "network",
            Self::DateTime => "time",
            Self::Usb => "usb",
            Self::Updates => "updates",
            Self::System => "system",
            Self::About => "about",
        }
    }

    /// Its icon: the column and the row of the icons' sheet (ui/icons.slint).
    pub const fn icon(self) -> (i32, i32) {
        match self {
            Self::Measurement => (7, 2),
            Self::Calibration => (1, 4),
            Self::Display => (7, 3),
            Self::Sound => (0, 2),
            Self::Network => (8, 2),
            Self::DateTime => (8, 3),
            Self::Usb => (9, 2),
            Self::Updates => (10, 2),
            Self::System => (9, 3),
            Self::About => (10, 3),
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }
}

/// A page under a section, opened from one of its rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sub {
    /// The Wi-Fi networks in range (Network).
    Wifi,
    /// What the meter says about its processor, memory, storage and clocks (About).
    Hardware,
    /// A category of the calibration (Calibration): a function's ranges - resistance's 2-wire and 4-wire together,
    /// under `Ohm2` - or power's steps.
    CalFunction(Function),
    CalPower,
    /// A range's calibration points (Calibration, under its category).
    CalRange(CalRange),
    /// The guided step that measures a point of a range (Calibration, under the range's page).
    CalStep(CalRange),
    /// One of power's calibration steps (Calibration, under Power).
    Power(PowerJob),
    /// The USB stick's files: the folder open (USB stick), and a file's own page.
    Files,
    File,
}

impl Sub {
    pub fn name(self) -> String {
        match self {
            Self::Wifi => "Wi-Fi networks".into(),
            Self::Hardware => "Hardware".into(),
            Self::CalFunction(f) => category_name(f).into(),
            Self::CalPower => "Power".into(),
            Self::CalRange(r) => r.title(),
            Self::CalStep(r) => format!("{}: a point", r.title()),
            Self::Power(job) => job.title(),
            // (titled by the folder or the file: App::page_title)
            Self::Files => "Files".into(),
            Self::File => "File".into(),
        }
    }

    /// The word scripts use: `wifi`, `dcv` (a category of the calibration), `dcv-0` (a range's), `dcv-0/step`,
    /// `power`, `power-zeros`.
    pub fn word(self) -> String {
        match self {
            Self::Wifi => "wifi".into(),
            Self::Hardware => "hardware".into(),
            Self::CalFunction(f) => category_word(f),
            Self::CalPower => "power".into(),
            Self::CalRange(r) => r.word(),
            Self::CalStep(r) => format!("{}/step", r.word()),
            Self::Power(job) => job.word().into(),
            Self::Files => "files".into(),
            Self::File => "file".into(),
        }
    }

    /// The section it is under.
    pub const fn section(self) -> SettingsSection {
        match self {
            Self::Wifi => SettingsSection::Network,
            Self::Hardware => SettingsSection::About,
            Self::CalFunction(_) | Self::CalPower | Self::CalRange(_) | Self::CalStep(_) | Self::Power(_) => {
                SettingsSection::Calibration
            }
            Self::Files | Self::File => SettingsSection::Usb,
        }
    }

    /// The page BACK goes to: a step's range's page, a range's category, a power step's Power; else the section.
    pub const fn back(self) -> Option<Sub> {
        match self {
            Self::CalStep(r) => Some(Self::CalRange(r)),
            Self::CalRange(r) => Some(Self::CalFunction(category(r.function))),
            Self::Power(_) => Some(Self::CalPower),
            _ => None,
        }
    }
}

/// What the settings show: a section, or a page under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub section: SettingsSection,
    pub sub: Option<Sub>,
}

impl Page {
    pub const fn section(section: SettingsSection) -> Self {
        Self { section, sub: None }
    }

    pub const fn sub(sub: Sub) -> Self {
        Self { section: sub.section(), sub: Some(sub) }
    }

    /// The word scripts use: `network`, or `network/wifi` for a page under it.
    pub fn word(self) -> String {
        match self.sub {
            None => self.section.word().to_string(),
            Some(sub) => format!("{}/{}", self.section.word(), sub.word()),
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        let (section, sub) = word.trim().split_once('/').map_or((word.trim(), None), |(a, b)| (a, Some(b)));
        let section = SettingsSection::ALL.into_iter().find(|s| s.word().eq_ignore_ascii_case(section))?;
        match sub {
            None => Some(Self::section(section)),
            // (a category, Power, a power step's page, or a range's - its step opens from a point, not by its word)
            Some(word) if section == SettingsSection::Calibration => {
                let category = CATEGORIES.into_iter().find(|f| category_word(*f).eq_ignore_ascii_case(word));
                match (category, PowerJob::parse(word)) {
                    (Some(f), _) => Some(Self::sub(Sub::CalFunction(f))),
                    _ if word.eq_ignore_ascii_case("power") => Some(Self::sub(Sub::CalPower)),
                    (None, Some(job)) => Some(Self::sub(Sub::Power(job))),
                    (None, None) => {
                        CalRange::parse(word).filter(|r| r.file().is_some()).map(|r| Self::sub(Sub::CalRange(r)))
                    }
                }
            }
            Some(word) => [Sub::Wifi, Sub::Hardware].into_iter().find(|s| s.word().eq_ignore_ascii_case(word) && s.section() == section).map(Self::sub),
        }
    }
}

/// The glyph before a list entry's name: none, a folder's, a file's (the USB stick's files).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    None,
    Folder,
    File,
}

/// What a row holds at the card's right edge.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A switch: a tap flips it.
    Switch { on: bool, action: Action },
    /// A choice of a few, as buttons in the row: each option's word and what picking it runs; the chosen one.
    Choice { options: Vec<(String, Action)>, at: Option<usize> },
    /// A value picked from the list that opens under its button.
    Drop { value: String, action: Action, list: ListKind },
    /// A value typed on the keyboard that suits it: what its box shows (the hint, dim, while it is empty); a long one
    /// takes a wider box.
    Typed { value: String, hint: String, action: Action, wide: bool },
    /// A value with a page of its own; Wi-Fi's signal before it, in arcs (0 to 3), where there is one.
    Page { value: String, signal: Option<i32>, action: Action },
    /// A command, in capitals; armed, it waits for its second tap.
    Command { word: String, armed: bool, action: Action },
    /// A fact, only read; `warn` in the warning colour.
    Fact { value: String, warn: bool },
    /// The brightness, as a slider.
    Slider,
    /// A choice of a page of choices (a Wi-Fi network): a button across the card with its lock and its signal, and
    /// a word at its end ("Joined").
    Pick { on: bool, lock: bool, signal: Option<i32>, value: String, action: Action, glyph: Glyph, leads: bool },
}

impl Kind {
    /// What a tap on the row's control runs (a choice runs its option's; the slider and a fact run nothing).
    pub fn action(&self) -> Option<Action> {
        match self {
            Kind::Switch { action, .. }
            | Kind::Drop { action, .. }
            | Kind::Typed { action, .. }
            | Kind::Page { action, .. }
            | Kind::Command { action, .. }
            | Kind::Pick { action, .. } => Some(*action),
            Kind::Choice { .. } | Kind::Fact { .. } | Kind::Slider => None,
        }
    }
}

/// A row of the settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    /// A dim line under the name; empty: none.
    pub note: String,
    pub kind: Kind,
    /// It can do nothing now: dimmed, and its control takes no tap (the limits while the test is off).
    pub off: bool,
    /// A program has the meter: dimmed like `off`, and a tap anywhere on it says why (`Action::Locked`).
    pub locked: bool,
    /// What a script presses its control by: its name, unless two rows of a page share one. A choice's buttons go
    /// by `label: option`.
    pub label: String,
}

impl Row {
    fn new(name: &str, kind: Kind) -> Self {
        Self { name: name.into(), note: String::new(), kind, off: false, locked: false, label: name.into() }
    }

    fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    fn off(mut self, off: bool) -> Self {
        self.off = off;
        self
    }

    fn label(mut self, label: &str) -> Self {
        self.label = label.into();
        self
    }
}

/// A group of rows: a card of its own under a small title; or a card that reports, alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub title: Option<String>,
    pub report: Option<(Severity, String)>,
    pub rows: Vec<Row>,
}

impl Group {
    fn titled(title: &str, rows: Vec<Row>) -> Self {
        Self { title: Some(title.into()), report: None, rows }
    }

    fn report(severity: Severity, text: impl Into<String>) -> Self {
        Self { title: None, report: Some((severity, text.into())), rows: Vec::new() }
    }
}

fn switch(name: &str, on: bool, action: Action) -> Row {
    Row::new(name, Kind::Switch { on, action })
}

fn choice(name: &str, options: Vec<(String, Action)>, at: Option<usize>) -> Row {
    Row::new(name, Kind::Choice { options, at })
}

fn drop(name: &str, value: impl Into<String>, action: Action, list: ListKind) -> Row {
    Row::new(name, Kind::Drop { value: value.into(), action, list })
}

fn typed(name: &str, value: impl Into<String>, target: KbTarget) -> Row {
    Row::new(name, Kind::Typed { value: value.into(), hint: String::new(), action: Action::KbOpen(target), wide: false })
}

fn typed_hint(name: &str, value: impl Into<String>, hint: &str, target: KbTarget) -> Row {
    Row::new(name, Kind::Typed { value: value.into(), hint: hint.into(), action: Action::KbOpen(target), wide: false })
}

fn command(name: &str, word: &str, action: Action) -> Row {
    Row::new(name, Kind::Command { word: word.into(), armed: false, action })
}

/// A command that waits for its second tap: `CONFIRM` while it does.
fn armed(name: &str, word: &str, action: Action, armed: bool) -> Row {
    Row::new(name, Kind::Command { word: if armed { "CONFIRM".into() } else { word.into() }, armed, action })
}

fn fact(name: &str, value: impl Into<String>) -> Row {
    Row::new(name, Kind::Fact { value: value.into(), warn: false })
}

/// What a fact says where there is nothing to say.
const NONE: &str = "\u{2014}";

/// Measurement > Temperature: the sensor type, and what the type takes - a thermistor's part (or its own R25 and
/// B), the 1N4148's calibration at a known temperature and its slope.
fn temperature_rows(app: &App) -> Vec<Row> {
    use crate::keyboard::{si_number, si_text, OHM_UNITS};
    use opendm858_dmm::core::sensor::ntc_preset;
    use opendm858_hal::dm858::sensor::SensorType;
    let s = app.meter.settings();
    let p = app.meter.sensor_params();
    let mut rows = vec![drop("Sensor type", s.sensor_type.name(), Action::SensorTypeDropdown, ListKind::Sensor)];
    // the unit temperatures are read in: the read-out, the trend, the limits, the logs and SCPI
    let units = opendm858_dmm::settings::TempUnit::ALL;
    let at = units.iter().position(|u| *u == s.temp_unit);
    rows.push(choice("Unit", units.iter().map(|u| (u.unit().symbol().to_string(), Action::TempUnitSet(*u))).collect(), at));
    // what the sensor reads now, in the Sensor function
    let now = |unit: &str, digits: usize| {
        app.meter.sensor_raw().filter(|_| s.function == opendm858_dmm::Function::Sensor).map(|v| match unit {
            "ohm" => format!("Reads {} now", si_text(v, OHM_UNITS)),
            _ => format!("Reads {v:.digits$} V now"),
        })
    };
    match s.sensor_type {
        SensorType::Thermistor => {
            let part = ntc_preset(p.ntc_r25, p.ntc_beta).map_or("Its own", |t| t.name);
            let list = drop("Thermistor", part, Action::NtcPresetDropdown, ListKind::NtcPreset);
            rows.push(list.note("A part sets R25 and B"));
            rows.push(
                typed("R25", si_text(p.ntc_r25, OHM_UNITS), KbTarget::NtcR25)
                    .note(now("ohm", 0).unwrap_or_else(|| "Its resistance at 25 \u{b0}C".into())),
            );
            rows.push(typed("B constant", format!("{} K", si_number(p.ntc_beta)), KbTarget::NtcBeta));
        }
        SensorType::Diode => {
            let d = p.diode;
            let point = format!("{:.4} V at {} \u{b0}C", d.vf, si_number(d.t_ref));
            let note = match now("V", 4) {
                Some(n) => format!("{n}: type its temperature"),
                None => "Type its temperature now".into(),
            };
            rows.push(typed("Calibrate", point, KbTarget::DiodeCal).note(note));
            let slope = format!("{} mV/K", si_number(d.slope * 1e3));
            rows.push(typed("Slope", slope, KbTarget::DiodeSlope).note("A 1N4148: about -2"));
        }
        _ => {}
    }
    rows
}

/// Where the folder open is, from the stick's name down: `KINGSTON / OpenDM858 / logs`.
fn files_where(app: &App) -> String {
    let (Some(stick), dir) = (app.stick(), &app.files_view.dir) else { return NONE.into() };
    let rel = dir.strip_prefix(&stick.root).ok().map(|r| r.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>());
    std::iter::once(stick.title().to_string()).chain(rel.unwrap_or_default()).collect::<Vec<_>>().join(" / ")
}

/// Settings > USB stick > Files: where the folder is and what it holds, its entries as buttons - its folders by name,
/// then its files newest first - and, under the stick's root, RENAME and DELETE of the folder itself.
fn files_page(app: &App) -> Vec<Group> {
    use super::stick_files::{bytes_text, count_text, deep_count, is_update, when_text};
    let Some(stick) = app.stick() else { return vec![Group::report(Severity::Info, "No USB stick. Put one in to see its files.")] };
    let v = &app.files_view;
    let mut out = Vec::new();
    if let Some(e) = &v.error {
        out.push(Group::report(Severity::Warn, format!("This folder cannot be read: {e}")));
    }
    let held = if v.total == 0 { "Empty".to_string() } else { count_text(v.total) };
    let deleting = v.deleting.as_ref().map(|n| format!("; deleting {n}")).unwrap_or_default();
    out.push(Group { title: None, report: None, rows: vec![fact("Folder", files_where(app)).note(format!("{held}; {}{deleting}", stick.free_text()))] });
    let now = (app.clock.unix_ns() / 1_000_000_000) as i64;
    let mut rows: Vec<Row> = v
        .list
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let note = if e.dir {
                count_text(e.count)
            } else {
                let when = e.modified.map(|t| format!(", {}", when_text(t, now, app.utc_offset_min))).unwrap_or_default();
                format!("{}{}{when}", if is_update(&e.name) { "An update, " } else { "" }, bytes_text(e.size))
            };
            let glyph = if e.dir { Glyph::Folder } else { Glyph::File };
            let kind = Kind::Pick { on: false, lock: false, signal: None, value: String::new(), action: Action::FilesEnter(i), glyph, leads: true };
            Row::new(&e.name, kind).note(note)
        })
        .collect();
    if v.total > v.list.len() {
        rows.push(fact("And more", format!("{} not listed", v.total - v.list.len())));
    }
    if !rows.is_empty() {
        out.push(Group { title: None, report: None, rows });
    }
    // the folder itself, under the root: what DELETE takes along is said
    if v.dir != stick.root {
        let n = deep_count(&v.dir);
        let armed_now = app.is_armed(super::Armed::FilesDelete);
        let note = if n == 0 { "It is empty".to_string() } else { format!("With the {} in it", count_text(n)) };
        out.push(Group::titled(
            "This folder",
            vec![
                command("Rename", "RENAME", Action::KbOpen(KbTarget::FileName)).label("Rename the folder"),
                armed("Delete", "DELETE", Action::FilesDelete, armed_now).note(note).label("Delete the folder"),
            ],
        ));
    }
    out
}

/// A file's page: its size, its time and its folder; INSTALL for an update; RENAME and DELETE.
fn file_page(app: &App) -> Vec<Group> {
    use super::stick_files::{bytes_text, is_update, when_text};
    let v = &app.files_view;
    let Some(e) = v.file.as_ref().and_then(|f| v.list.iter().find(|e| &e.name == f && !e.dir)) else {
        return vec![Group::report(Severity::Info, "The file is not there any more.")];
    };
    let now = (app.clock.unix_ns() / 1_000_000_000) as i64;
    let mut out = vec![Group {
        title: None,
        report: None,
        rows: vec![
            fact("Size", bytes_text(e.size)),
            fact("Changed", e.modified.map_or(NONE.to_string(), |t| when_text(t, now, app.utc_offset_min))),
            fact("Folder", files_where(app)),
        ],
    }];
    if is_update(&e.name) {
        let install = command("Install this update", "INSTALL", Action::FilesInstall).note("Asks before it installs; the meter restarts with it");
        out.push(Group::titled("Update", vec![install]));
    }
    let armed_now = app.is_armed(super::Armed::FilesDelete);
    out.push(Group::titled(
        "This file",
        vec![
            command("Rename", "RENAME", Action::KbOpen(KbTarget::FileName)),
            armed("Delete", "DELETE", Action::FilesDelete, armed_now).note("From the stick, for good"),
        ],
    ));
    out
}

fn or_none(s: &str) -> String {
    if s.is_empty() { NONE.into() } else { s.into() }
}

/// The groups of `page`, as `app` stands. While a program has the meter the settings are read, not changed - but how
/// the screen looks, the stick's files and what the meter is: every row that changes something is locked, under a
/// report that says why. (A row that only leads to a page of its own stays: the page's rows are locked in turn.)
pub fn groups(app: &App, page: Page) -> Vec<Group> {
    let mut out = groups_as_set(app, page);
    let free = matches!(page.section, SettingsSection::Display | SettingsSection::Usb | SettingsSection::About);
    if app.program_has_meter() && !free {
        for row in out.iter_mut().flat_map(|g| g.rows.iter_mut()) {
            let leads = matches!(row.kind, Kind::Page { .. }) || matches!(row.kind.action(), Some(Action::SettingsOpen(_)));
            if !matches!(row.kind, Kind::Fact { .. } | Kind::Slider) && !leads {
                row.off = true;
                row.locked = true;
            }
        }
        let why = "A program controls the meter: these settings can be read, not changed. LOCAL gives it back.";
        out.insert(0, Group::report(Severity::Info, why));
    }
    out
}

fn groups_as_set(app: &App, page: Page) -> Vec<Group> {
    match page.sub {
        Some(Sub::Files) => files_page(app),
        Some(Sub::File) => file_page(app),
        Some(Sub::Wifi) => wifi_page(app),
        Some(Sub::Hardware) => hardware_page(app),
        Some(Sub::CalFunction(f)) => cal_category_page(app, f),
        Some(Sub::CalPower) => vec![Group { title: None, report: None, rows: power_rows(app) }],
        Some(Sub::CalRange(r)) => cal_range_page(app, r),
        Some(Sub::CalStep(r)) => cal_step_page(app, r),
        Some(Sub::Power(job)) => power_page(app, job),
        None => match page.section {
            SettingsSection::Measurement => measurement(app),
            SettingsSection::Calibration => calibration(app),
            SettingsSection::Display => display(app),
            SettingsSection::Sound => sound(app),
            SettingsSection::Network => network(app),
            SettingsSection::DateTime => date_time(app),
            SettingsSection::Usb => usb(app),
            SettingsSection::Updates => updates(app),
            SettingsSection::System => system(app),
            SettingsSection::About => about(app),
        },
    }
}

/// The units a limit of the function on show is typed and shown in.
pub fn limit_units(app: &App) -> &'static [(&'static str, f64)] {
    crate::keyboard::units_of(app.meter.settings().unit())
}

/// The limit test's rows, in Settings > Measurement (with a line of explanation each: `notes`) and in the LIMITS panel:
/// the test and its limits, then its sound - on PASS, on FAIL, the steady time (three presets, or one typed: the
/// fourth button shows it), the notes' length. Nothing to choose while the test is off or the beeper is; the steady
/// time and the length neither while nothing sounds.
pub fn limit_rows(app: &App, notes: bool) -> (Vec<Row>, Vec<Row>) {
    use super::limit_sound::{FailSound, NoteLength, PassSound, STEADY_MS};
    let units = limit_units(app);
    let note = |r: Row, t: &str| if notes { r.note(t) } else { r };
    let (off, ls) = (!app.limit_on, &app.limit_sound);
    let mute = off || !app.beeper;
    let silent = mute || ls.silent();
    let test = vec![
        note(
            switch("Limit test", app.limit_on, Action::LimitToggle),
            "PASS or FAIL on the Limits tab and on the bar graph",
        ),
        typed("Low limit", crate::keyboard::si_text(app.limit_lo, units), KbTarget::LimitLo).off(off),
        typed("High limit", crate::keyboard::si_text(app.limit_hi, units), KbTarget::LimitHi).off(off),
    ];
    let pass = PassSound::ALL.iter().map(|p| (p.name().to_string(), Action::LimitPass(*p))).collect();
    let fail = FailSound::ALL.iter().map(|f| (f.name().to_string(), Action::LimitFail(*f))).collect();
    let length = NoteLength::ALL.iter().map(|l| (l.name().to_string(), Action::LimitLength(*l))).collect();
    // (the steady time: a preset lit, or the typed one on the fourth button)
    let preset = STEADY_MS.iter().position(|ms| *ms == ls.steady_ms);
    let mut steady: Vec<(String, Action)> =
        STEADY_MS.iter().map(|ms| (format!("{} s", crate::keyboard::si_number(f64::from(*ms) / 1000.0)), Action::LimitSteady(*ms))).collect();
    let typed_one = if preset.is_some() { "Custom".to_string() } else { format!("{} s", crate::keyboard::si_number(f64::from(ls.steady_ms) / 1000.0)) };
    steady.push((typed_one, Action::KbOpen(KbTarget::LimitSteady)));
    let sound = vec![
        note(
            choice("On PASS", pass, PassSound::ALL.iter().position(|p| *p == ls.pass)).off(mute),
            if app.beeper { "Two rising notes once PASS has held" } else { "The beeper is off (Sound)" },
        ),
        note(choice("On FAIL", fail, FailSound::ALL.iter().position(|f| *f == ls.fail)).off(mute), "A low note once FAIL has held; Repeat: every 2 s"),
        note(choice("Steady for", steady, Some(preset.unwrap_or(STEADY_MS.len()))).off(silent), "How long a verdict holds before it sounds"),
        choice("Length", length, NoteLength::ALL.iter().position(|l| *l == ls.length)).off(silent),
    ];
    (test, sound)
}

fn measurement(app: &App) -> Vec<Group> {
    let s = app.meter.settings();
    let (limit_test, limit_sound) = limit_rows(app, true);
    let mut out = vec![
        Group::titled(
            "Reading",
            vec![
                drop("Filter", super::filter_name(&app.meter.filter()), Action::FilterDropdown, ListKind::Filter).note("Smooths the reading"),
                switch("AD1 chop", s.chop, Action::ChopToggle).note("The converter cancels its own offset"),
            ],
        ),
        Group::titled("DC volts", dc_volts(app)),
        Group::titled(
            "Continuity",
            vec![typed("Beeps below", crate::keyboard::si_text(app.cont_threshold, crate::keyboard::THRESHOLD_UNITS), KbTarget::ContThreshold)],
        ),
        Group::titled("Limit test", limit_test),
        Group::titled("Limit test sound", limit_sound),
        Group::titled(
            "dB and dBm",
            vec![
                typed("dB reference", crate::keyboard::si_text(app.db_ref, crate::keyboard::DBM_UNITS), KbTarget::DbRef)
                    .note("dB shows the reading in dBm less this"),
                typed("Reference resistance", crate::keyboard::si_text(app.dbm_ohm, crate::keyboard::OHM_UNITS), KbTarget::DbmOhm)
                    .note("dBm and dB take the power in it"),
            ],
        ),
        Group::titled("Temperature", temperature_rows(app)),
        Group::titled(
            "Warm-up",
            vec![switch("Temperature checks after warm-up", app.warmup_checks, Action::WarmupChecksToggle).note(if app.warmup_checks {
                "Every 5 minutes, a short pause in the readings"
            } else {
                "Only after a function change"
            })],
        ),
    ];
    // (a second measurement where the front end has one)
    if app.meter.is_sim() {
        let on = app.second.as_ref().map_or("Off".to_string(), |s| s.meter.settings().function.name().to_string());
        out.push(Group::titled(
            "2nd measurement",
            vec![command("2nd measurement", "OPEN", Action::Screen(super::Screen::Second))
                .note(format!("{on}: a second function on the same input, on its own tab"))],
        ));
    }
    out
}

/// Measurement > DC volts: the input impedance of the 100 mV and 1 V ranges, and the board's configuration version.
fn dc_volts(app: &App) -> Vec<Row> {
    use opendm858_dmm::InputZ;
    let s = app.meter.settings();
    let zs = InputZ::ALL.iter().map(|z| (z.name().to_string(), Action::InputZSet(*z))).collect();
    let z_at = InputZ::ALL.iter().position(|z| *z == s.input_z);
    vec![
        choice("Input impedance", zs, z_at).note("100 mV and 1 V; 10 V and up are 11.2 M\u{3a9}"),
        cfg_ver_row(app),
    ]
}

/// The configuration versions a board can be set to by hand (the stock's `SYSTem:CFGVER`).
pub const CFG_VERS: [u32; 2] = [0, 1];

/// Measurement > Board configuration: the meter's own version (Auto) or one by hand. It picks the rows the DC volt
/// 100 mV and 1 V ranges take, as the stock's `CFGVER`; the meter was calibrated with its own.
fn cfg_ver_row(app: &App) -> Row {
    let mut options = vec![("Auto".to_string(), Action::CfgVer(None))];
    options.extend(CFG_VERS.iter().map(|v| (v.to_string(), Action::CfgVer(Some(*v)))));
    let at = match app.cfg_ver {
        None => Some(0),
        Some(v) => CFG_VERS.iter().position(|c| *c == v).map(|i| i + 1),
    };
    let own = match opendm858_hal::dm858::model::stored_cfg_ver() {
        Some(v) => format!("Auto is the meter's own, {v}"),
        None => "Auto is 0: the meter keeps none".to_string(),
    };
    choice("Board configuration", options, at).note(format!("Which rows 100 mV and 1 V DC use. {own}"))
}

/// The idle times the screen dims after, in minutes (0: never).
pub const DIM_AFTER: [u16; 4] = [0, 1, 5, 15];

fn display(app: &App) -> Vec<Group> {
    let dim = DIM_AFTER.iter().map(|&m| (if m == 0 { "Off".to_string() } else { format!("{m} min") }, Action::DimAfter(m))).collect();
    let dim_at = DIM_AFTER.iter().position(|&m| m == app.dim_after);
    let scale = super::TrendScale::ALL.iter().map(|s| (s.name().to_string(), Action::TrendScaleSet(*s))).collect();
    let scale_at = super::TrendScale::ALL.iter().position(|s| *s == app.trend.scale);
    let mut scale_row = choice("Scale", scale, scale_at);
    if app.trend.zoom_y > 1.0 {
        scale_row = scale_row.note("Two fingers magnify it now; a double tap undoes them");
    }
    vec![
        Group::titled(
            "Screen",
            vec![
                Row::new("Brightness", Kind::Slider),
                choice("Dim when idle", dim, dim_at).note("The first touch or key brings it back"),
                drop("Theme", app.theme_id.name(), Action::ThemeDropdown, ListKind::Theme),
                drop("Value font", app.value_face.clone(), Action::ValueFaceDropdown, ListKind::ValueFace),
                switch("Bar graph", app.bar_on, Action::BarToggle).note(if app.bar_on {
                    "Under the reading, with the limits on it"
                } else {
                    "Off: the trend takes its room"
                }),
            ],
        ),
        Group::titled(
            "Trend",
            vec![drop("Span", app.trend.span_label(), Action::TrendSpanDropdown, ListKind::TrendSpan), scale_row],
        ),
    ]
}

fn sound(app: &App) -> Vec<Group> {
    let beeper = switch("Beeper", app.beeper, Action::Beeper);
    let beeper = if app.beeper { beeper.note("Continuity, the diode and the limit test") } else { beeper.note("Off: nothing sounds") };
    // the tones, the stock's 2 kHz among them; a tone picked beeps once in it
    let tones = super::BEEPER_TONES
        .iter()
        .map(|&hz| (format!("{} kHz", crate::keyboard::si_number(f64::from(hz) / 1000.0)), Action::BeeperTone(hz)))
        .collect();
    let at = super::BEEPER_TONES.iter().position(|&hz| hz == app.beeper_hz);
    let tone = choice("Tone", tones, at).note("2 kHz is the stock's");
    vec![Group::titled("Beeper", vec![beeper, tone])]
}

/// Where the wire's address comes from, in words: the meter's own socket or a USB adapter's.
fn wire_place(app: &App) -> &'static str {
    match app.wire.as_ref() {
        Some(w) if w.usb => "on the USB adapter",
        _ => "on the meter\u{2019}s socket",
    }
}

fn network(app: &App) -> Vec<Group> {
    let net = &app.net;
    let lan = &app.lan_state;
    let wlan = app.wifi_link();
    let lan_ip = (lan.up && !lan.ip.is_empty()).then(|| lan.ip.clone());
    let report = match (&lan_ip, wlan) {
        (Some(ip), _) => Group::report(Severity::Info, format!("{ip} {}", wire_place(app))),
        (None, Some(w)) => Group::report(Severity::Info, format!("{} over Wi-Fi", w.ip)),
        (None, None) => Group::report(Severity::Warn, "Not connected: plug in a cable, or join a Wi-Fi network"),
    };
    // the addresses: typed under Static; under DHCP what the lease gave, where it is known
    let dhcp = net.mode == NetMode::Dhcp;
    let wire = app.wire.clone().unwrap_or_default();
    let lease = |value: String| if lan_ip.is_some() { or_none(&value) } else { NONE.to_string() };
    let addr = |name: &str, value: &str, held: String, target: KbTarget| if dhcp { fact(name, lease(held)) } else { typed(name, value, target) };
    let modes = [NetMode::Dhcp, NetMode::Static].iter().map(|m| (m.name().to_string(), Action::NetModeSet(*m))).collect();
    let cable = match &app.wire {
        Some(w) if w.carrier => if w.usb { "in the USB adapter" } else { "in the meter\u{2019}s socket" },
        Some(_) => "none",
        None if lan.up => "in the meter\u{2019}s socket",
        None => "none",
    };
    let wired = vec![
        choice("Addressing", modes, Some(dhcp as usize ^ 1)),
        addr("Address", &net.ip, lan_ip.clone().unwrap_or_default(), KbTarget::Ip),
        addr("Subnet mask", &net.mask, wire.mask.clone(), KbTarget::Mask),
        addr("Gateway", &net.gw, wire.gateway.clone(), KbTarget::Gw),
        addr("DNS server", &net.dns, wire.dns.clone(), KbTarget::Dns),
        fact("Cable", cable),
        fact("MAC address", or_none(&wire.mac)),
    ];
    // Wi-Fi: the network to join is picked on a page of its own
    let joined = wlan.is_some() && !net.wifi_ssid.is_empty();
    let network = if !net.wifi_on {
        NONE.to_string()
    } else if net.wifi_ssid.is_empty() {
        "none chosen".to_string()
    } else {
        net.wifi_ssid.clone()
    };
    // a saved password as dots, as many whatever its length
    let password = if net.wifi_psk.is_empty() { String::new() } else { "\u{2022}".repeat(8) };
    let forget = app.is_armed(super::Armed::Forget);
    let wifi = vec![
        switch("Wi-Fi", net.wifi_on, Action::WifiToggle),
        Row::new("Network", Kind::Page { value: network, signal: joined.then(|| app.wifi_bars()), action: Action::SettingsOpen(Page::sub(Sub::Wifi)) })
            .off(!net.wifi_on)
            .label("Wi-Fi network"),
        typed_hint("Password", password, "none", KbTarget::WifiPsk).off(!net.wifi_on),
        fact("Address", wlan.map_or(NONE.to_string(), |w| w.ip.clone())).label("Wi-Fi address"),
        fact("Signal", if wlan.is_some() && app.wifi_dbm().is_some() { format!("{} of 3", app.wifi_bars()) } else { NONE.to_string() }),
        armed("Forget this network", "FORGET", Action::WifiForget, forget).off(net.wifi_ssid.is_empty()),
    ];
    let viewers = match (&app.remote_controller, app.remote_on) {
        (Some(who), true) => format!("{}, {who} in control", app.remote_viewers),
        _ => app.remote_viewers.to_string(),
    };
    let remote = vec![
        switch("Remote control", app.remote_on, Action::RemoteToggle).note("A browser may work the meter; watching is always allowed"),
        switch("SSH", net.ssh_enabled, Action::NetSshToggle),
        fact("Viewers", viewers),
        fact("Name on the network", or_none(&app.host_name)),
    ];
    // programs over SCPI: VISA tools find the meter (by name too) and open it at its address
    let ip = lan_ip.clone().or_else(|| wlan.map(|w| w.ip.clone())).filter(|_| app.scpi_on);
    let programs = vec![
        switch("Remote programs", app.scpi_on, Action::ScpiToggle).note("VISA tools may control the meter: SCPI over VXI-11 and port 5025"),
        drop("Commands", app.scpi_language.name(), Action::ScpiLanguageDropdown, ListKind::ScpiLanguage).off(!app.scpi_on),
        fact("VISA address", ip.as_ref().map_or(NONE.to_string(), |ip| format!("TCPIP::{ip}::INSTR"))),
        fact("Socket", ip.as_ref().map_or(NONE.to_string(), |ip| format!("TCPIP::{ip}::5025::SOCKET"))),
        fact("Connected", if app.scpi_on { app.programs_text() } else { NONE.to_string() }),
        switch("Announce by name", app.mdns_on, Action::MdnsToggle)
            .note(format!("VISA tools and browsers find it as \u{201c}{}\u{201d} (mDNS)", app.service_name())),
    ];
    vec![
        report,
        Group::titled("Wired", wired),
        Group::titled("Wi-Fi", wifi),
        Group::titled("Remote access", remote),
        Group::titled("Programs", programs),
    ]
}

/// The Wi-Fi networks in range: a scan again, a button each (the lock of one that asks for a password, its signal),
/// and one typed by hand.
fn wifi_page(app: &App) -> Vec<Group> {
    let mut out = Vec::new();
    if app.wlan_state.is_none() {
        out.push(Group::report(Severity::Warn, "No Wi-Fi stick: put one into a USB port"));
    }
    let n = app.wifi_networks.len();
    let count = match n {
        0 => "No networks in range".to_string(),
        1 => "1 network in range".to_string(),
        n => format!("{n} networks in range"),
    };
    // (without a stick there is nothing to scan with; a name typed for later still is)
    let mut rows = vec![command(&count, "SCAN", Action::WifiScan).label("Scan").off(app.wlan_state.is_none())];
    let joined = app.wifi_link().is_some() && app.net == app.net_applied;
    for (i, w) in app.wifi_networks.iter().enumerate() {
        let on = app.net.wifi_on && app.net.wifi_ssid == w.ssid;
        rows.push(Row::new(
            &w.ssid,
            Kind::Pick {
                on,
                lock: w.secured,
                signal: w.dbm.map(super::bars),
                value: if on && joined { "Joined".into() } else { String::new() },
                action: Action::WifiSsidSet(i),
                glyph: Glyph::None,
                leads: false,
            },
        ));
    }
    let mut other = typed_hint("Another network", "", "type its name", KbTarget::WifiSsid);
    if let Kind::Typed { wide, .. } = &mut other.kind {
        *wide = true;
    }
    rows.push(other);
    out.push(Group { title: None, report: None, rows });
    out
}

fn date_time(app: &App) -> Vec<Group> {
    let set = app.clock_is_set();
    let now = app.local();
    let mut out = Vec::new();
    if !set {
        out.push(Group::report(Severity::Warn, "The clock is not set: it lost its time"));
    }
    let date = typed_hint("Date", if set { now.date() } else { String::new() }, "not set", KbTarget::Date);
    let date = if set { date.note(now.long_date()) } else { date };
    out.push(Group::titled(
        "Clock",
        vec![
            date,
            typed_hint("Time", if set { now.hour_minute() } else { String::new() }, "not set", KbTarget::Time),
            typed("Offset from UTC", super::clock::offset_text(app.utc_offset_min), KbTarget::UtcOffset),
        ],
    ));
    out.push(Group::titled("Network time", vec![fact("State", app.sys.time_sync()), fact("Server", app.sys.time_server())]));
    out
}

/// `3 points`, `1 range`
fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// A value on its range's page, in the range's unit (the one its full scale is written in): `+100 mV` where the
/// function reads both ways, `0 mV`, `130 mV`, `1 k\u{3a9}`.
pub(crate) fn cal_ref_text(at: CalRange, v: f64) -> String {
    let (unit, factor) = crate::keyboard::si_unit(at.file_fs(), crate::keyboard::units_of(at.function.unit()));
    let t = format!("{} {unit}", crate::keyboard::si_number(v / factor));
    if at.two_way() && v > 0.0 { format!("+{t}") } else { t }
}

/// A count: `5\u{2009}867\u{2009}719`, its thousands apart.
pub(crate) fn count_text(c: f64) -> String {
    let n = c.round() as i64;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{2009}');
        }
        out.push(d);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// Whose a point is, under its reference: `Factory`, or `Yours, measured 14 Dec, 14:03 - the factory's was 5 867 719`.
fn whose_text(app: &App, w: Whose) -> String {
    match w {
        Whose::Factory => "Factory".into(),
        Whose::Nobody => String::new(),
        Whose::Mine { how, when, factory } => {
            let t = super::clock::Civil::local(when as i64, app.utc_offset_min);
            let was = factory.map_or(String::new(), |f| format!(" \u{2014} the factory\u{2019}s was {}", count_text(f.count)));
            format!("Yours, {} {} {}, {}{was}", how.word(), t.day, t.month_short(), t.hour_minute())
        }
    }
}

/// The reference's uncertainty as its box shows it: `0.002 %`, empty while it is not set.
fn uncertainty_text(app: &App) -> String {
    app.cal.user.uncertainty.map_or(String::new(), |u| format!("{} %", crate::keyboard::si_number(u)))
}

/// Calibration: whether the meter reads by the user's points and the reference's uncertainty; the categories - a
/// function each, resistance's two together, then power - each a row to its page with what of it is the user's; the
/// export to the stick.
fn calibration(app: &App) -> Vec<Group> {
    let c = &app.cal;
    let ranges = CalRange::all();
    // (power's points apart: they are no range's)
    let power = c.power_count() > 0;
    let n = c.user.points.len() - c.power_count();
    let k = ranges.iter().filter(|r| c.mine_count(**r) > 0).count();
    let note = match (c.user.on, n, power) {
        (false, _, false) => "Off: every range reads by the factory\u{2019}s points".to_string(),
        (false, _, true) => {
            "Off: every range reads by the factory\u{2019}s points, power on its nominal scales".to_string()
        }
        (true, 0, false) => "No points of yours yet".to_string(),
        (true, 0, true) => "Yours for power, the factory\u{2019}s for every range".to_string(),
        (true, n, power) => {
            format!(
                "{} of yours, in {}{}",
                plural(n, "point"),
                plural(k, "range"),
                if power { ", and power\u{2019}s" } else { "" }
            )
        }
    };
    let mut out = vec![Group::titled(
        "Use",
        vec![
            switch("Use my calibration", c.user.on, Action::CalUseToggle).note(note),
            typed_hint("Reference uncertainty", uncertainty_text(app), "not set", KbTarget::CalUncertainty)
                .note("Your reference\u{2019}s, added to the data sheet\u{2019}s terms on your points"),
        ],
    )];
    // a category's row: its ranges, the first to the last; the user's points in them, or the factory's, or no file
    let mut rows: Vec<Row> = CATEGORIES
        .into_iter()
        .filter_map(|f| {
            let of: Vec<CalRange> = ranges.iter().copied().filter(|r| category(r.function) == f).collect();
            let (first, last) = (of.first()?, of.last()?);
            let span = if of.len() == 1 { first.label() } else { format!("{} to {}", first.label(), last.label()) };
            let mine: usize = of.iter().map(|r| c.mine_count(*r)).sum();
            let value = match (mine, of.iter().any(|r| r.factory().is_some())) {
                (0, false) => "No file".to_string(),
                (0, true) => "Factory".to_string(),
                (n, _) => format!("{n} of yours"),
            };
            let note = if f == Function::Ohm2 { format!("2-wire and 4-wire, {span}") } else { span };
            let open = Action::SettingsOpen(Page::sub(Sub::CalFunction(f)));
            Some(Row::new(category_name(f), Kind::Page { value, signal: None, action: open }).note(note))
        })
        .collect();
    let mine = c.power_count();
    let open = Action::SettingsOpen(Page::sub(Sub::CalPower));
    let value = if mine == 0 { "Nominal".to_string() } else { format!("{mine} of yours") };
    let note = "Zeros, volts\u{2019} scale, amps\u{2019} reference ratio";
    rows.push(Row::new("Power", Kind::Page { value, signal: None, action: open }).note(note));
    out.push(Group::titled("Functions", rows));
    let stick = app.stick();
    let note = match (&stick, &c.exported) {
        (None, _) => "No USB stick".to_string(),
        (Some(_), Some(e)) => format!("Last: {e}"),
        (Some(_), None) => "The factory\u{2019}s files as they are, yours, and every point in a table".to_string(),
    };
    out.push(Group::titled("Files", vec![command("Export to the USB stick", "EXPORT", Action::CalExport).off(stick.is_none()).note(note)]));
    out
}

/// A category's page: its ranges, a row each to the range's page with what of it is the user's - resistance's 2-wire
/// and 4-wire each under its title.
fn cal_category_page(app: &App, f: Function) -> Vec<Group> {
    let c = &app.cal;
    let functions = category_functions(f);
    let ranges = CalRange::all();
    functions
        .iter()
        .filter_map(|&g| {
            let rows: Vec<Row> = ranges
                .iter()
                .filter(|r| r.function == g)
                .map(|&r| {
                    let mine = c.mine_count(r);
                    let value = match (mine, r.factory().is_some()) {
                        (0, false) => "No file".to_string(),
                        (0, true) => "Factory".to_string(),
                        (n, _) => format!("{n} of yours"),
                    };
                    let open = Action::SettingsOpen(Page::sub(Sub::CalRange(r)));
                    Row::new(&r.label(), Kind::Page { value, signal: None, action: open }).label(&r.title())
                })
                .collect();
            let title = match g {
                Function::Ohm2 => Some("2-wire".to_string()),
                Function::Ohm4 => Some("4-wire".to_string()),
                _ => None,
            };
            (!rows.is_empty()).then_some(Group { title, report: None, rows })
        })
        .collect()
}

/// A range's page: its points, the largest first - the user's in the factory's places or beside them, the 130 % places
/// nobody has measured - then ADD, and back to the factory's for the whole range.
fn cal_range_page(app: &App, at: CalRange) -> Vec<Group> {
    let Some((factory, path)) = at.factory() else {
        return vec![Group::report(Severity::Warn, "No calibration file for this range: it reads on a nominal scale")];
    };
    let file = std::path::Path::new(&path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned());
    let mut rows: Vec<Row> = app
        .cal
        .points(at)
        .into_iter()
        .map(|p| {
            let (name, r) = (cal_ref_text(at, p.reference), PointRef { at, point: p.point });
            match p.count {
                None => command(&name, "MEASURE", Action::CalMeasure(r)).note("No calibration: past the last point, its line goes on"),
                Some(count) => drop(&name, count_text(count), Action::CalPointList(r), ListKind::CalPoint(r)).note(whose_text(app, p.whose)),
            }
        })
        .collect();
    rows.push(command("Add a point", "ADD", Action::CalAdd(at)).note("At any reference on this range"));
    let mine = app.cal.mine_count(at);
    let reset = armed("Back to the factory\u{2019}s", "RESET", Action::CalReset(at), app.is_armed(super::Armed::CalReset))
        .off(mine == 0)
        .note(if mine == 0 { "Every point is the factory\u{2019}s".to_string() } else { format!("Forgets your {} here", if mine == 1 { "point".to_string() } else { plural(mine, "point") }) });
    vec![Group::report(Severity::Info, format!("{} factory points, from {file}", factory.len())), Group::titled("Points", rows), Group::titled("This range", vec![reset])]
}

/// The guided step's page: the reference (its true value and uncertainty), the reading now, MEASURE, and what the
/// point came out as - its count, what the factory's points read it as - with SAVE.
fn cal_step_page(app: &App, at: CalRange) -> Vec<Group> {
    let Some(s) = app.cal.step.as_ref().filter(|s| s.at == at) else {
        return vec![Group::report(Severity::Info, "Nothing measured here: a point's MEASURE opens this page")];
    };
    let units = crate::keyboard::units_of(at.function.unit());
    let truth = s.truth.map(|t| cal_ref_text(at, t));
    let ask = match &truth {
        Some(t) => format!("Put a steady {t} on the input from your reference"),
        None => "Put a steady reference on the input, and type its true value".to_string(),
    };
    let unc_set = app.cal.user.uncertainty.is_some();
    let mut out = vec![
        Group::report(Severity::Info, ask),
        Group::titled(
            "Reference",
            vec![
                typed_hint("True value", truth.clone().unwrap_or_default(), "not set", KbTarget::CalTruth).off(s.running),
                typed_hint("Its uncertainty", uncertainty_text(app), "not set", KbTarget::CalUncertainty)
                    .off(s.running)
                    .note(if unc_set { "" } else { "Asked once: it goes with every point of yours" }),
            ],
        ),
    ];
    let now = app
        .newest
        .as_ref()
        .filter(|r| r.function == at.function && !r.overload && r.raw.is_finite())
        .map_or("\u{2014}".to_string(), |r| cal_ref_text(at, r.raw));
    let mut m = vec![fact("Reading now", now)];
    match (s.running, s.result) {
        (true, _) => m.push(fact("Measuring", format!("{} of {STEP_N}", s.got.len()))),
        (false, None) => m.push(
            command("Measure the point", "MEASURE", Action::CalRun).off(s.truth.is_none() || !unc_set).note(if s.truth.is_none() {
                "Type the true value first".to_string()
            } else if !unc_set {
                "Type its uncertainty first".to_string()
            } else {
                format!(
                    "{STEP_N} readings at Slow, about {:.0} s",
                    STEP_N as f64 * opendm858_dmm::core::timing::window_ns(opendm858_dmm::settings::Rate::Slow) as f64 / 1e9
                )
            }),
        ),
        (false, Some(r)) => {
            m.push(fact("Count", format!("{} \u{b1} {}", count_text(r.count), r.spread.round())));
            if let (Some(f), Some(t)) = (r.factory_reads, s.truth) {
                m.push(fact("The factory\u{2019}s points read it as", cal_ref_text(at, f)));
                // in the true value's unit (the range's at zero), to a ten-thousandth of it, and as a share of it
                // but at zero; none below a billionth of the range
                let (unit, factor) = crate::keyboard::si_unit(if t == 0.0 { at.file_fs() } else { t }, units);
                let off = if (f - t).abs() < 1e-9 * at.file_fs() {
                    "none".to_string()
                } else if t == 0.0 {
                    format!("{:+.4} {unit}", f / factor)
                } else {
                    format!("{:+.4} {unit}, {:.4} %", (f - t) / factor, ((f - t) / t * 100.0).abs())
                };
                m.push(fact("Off by", off));
            }
            let save_note = if s.point.is_some_and(|p| matches!(p, super::calibration::PointAt::Factory(_))) { "In the factory\u{2019}s point\u{2019}s place" } else { "Beside the factory\u{2019}s points" };
            m.push(command("Save the point", "SAVE", Action::CalSave).note(save_note));
            m.push(command("Measure it again", "AGAIN", Action::CalRun));
        }
    }
    out.push(Group::titled("Measurement", m));
    out
}

/// A value in a function's unit, signed, to a ten-thousandth of the unit it is written in: `+10.0012 V`, `-0.0386 mA`.
pub(crate) fn signed_text(v: f64, function: opendm858_dmm::Function) -> String {
    let (unit, factor) = crate::keyboard::si_unit(v, crate::keyboard::units_of(function.unit()));
    format!("{:+.4} {unit}", v / factor)
}

/// The Calibration section's Power page: a row per step - what the user's calibration has of it - and RESET.
fn power_rows(app: &App) -> Vec<Row> {
    use opendm858_hal::dm858::calibration as hal;
    let c = &app.cal;
    let stored = |place: u8| c.user.of(hal::POWER_FILE, place).last().map(|p| p.point);
    let n = power_ranges();
    let zeros = (0..n).filter(|r| stored(*r).is_some()).count();
    let zeros = match zeros {
        0 => "Not taken".to_string(),
        k if k == usize::from(n) => "Yours".to_string(),
        k => format!("{k} of {n} ranges"),
    };
    let volts = if stored(hal::POWER_VOLTS_SCALE).is_some() { "Yours" } else { "Nominal" };
    let ratio = stored(hal::POWER_AMPS_RATIO)
        .filter(|p| p.count != 0.0)
        .map_or("Nominal".to_string(), |p| format!("{:.4}", p.reference / p.count));
    let page = |job: PowerJob, value: String, note: &str| {
        Row::new(
            job.name(),
            Kind::Page { value, signal: None, action: Action::SettingsOpen(Page::sub(Sub::Power(job))) },
        )
        .label(&job.title())
        .note(note)
    };
    let mine = c.power_count();
    vec![
        page(PowerJob::Zeros, zeros, "Of every current range and of the volts, every lead out"),
        page(PowerJob::Volts, volts.into(), "Against DC volts, 1 V to 40 V on V and COM"),
        page(PowerJob::Ratio, ratio, "1 A to 10 A, against DC current through the current jack"),
        armed("Back to nominal", "RESET", Action::PowerCalReset, app.is_armed(super::Armed::PowerReset))
            .label("Power back to nominal")
            .off(mine == 0)
            .note(if mine == 0 {
                "Power reads on its nominal zeros and scales"
            } else {
                "Forgets power\u{2019}s zeros and scales"
            }),
    ]
}

/// Where a power step is, as its page says it while it measures.
fn power_phase_text(s: &super::calibration::PowerStep) -> String {
    match s.phase {
        PowerPhase::Idle => String::new(),
        PowerPhase::Dc { function, .. } if s.job == PowerJob::Zeros => {
            format!("Looking at the {} jack", if function == opendm858_dmm::Function::Dcv { "V" } else { "current" })
        }
        PowerPhase::Dc { function, after } => {
            format!(
                "{}{}: {} of {}",
                function_name(function),
                if after { " again" } else { "" },
                s.got.len(),
                s.wants()
            )
        }
        PowerPhase::Power { range, since } => {
            format!(
                "DC power on {}: {}",
                power_range_label(range),
                if since.is_some() { "counting" } else { "starting" }
            )
        }
    }
}

/// A power step's page: what to put on the inputs, ZERO or MEASURE; while it measures, where it is; then what it found
/// beside what power read by the calibration in use, with SAVE and AGAIN - or why it was refused.
fn power_page(app: &App, job: PowerJob) -> Vec<Group> {
    use opendm858_dmm::Function;
    use opendm858_hal::dm858::{calibration as hal, model};
    let Some(s) = app.cal.power.as_ref().filter(|s| s.job == job) else {
        return vec![Group::report(Severity::Info, "Nothing measured here: the Calibration section opens this page")];
    };
    let ask = match job {
        PowerJob::Zeros => "Take every lead out of the jacks",
        PowerJob::Volts => "Put a steady 1 V to 40 V on V and COM",
        PowerJob::Ratio => "Run a steady 0.1 A to 10 A through the current jack, from a supply into a load",
    };
    let mut out = Vec::new();
    if let Some(why) = &s.refused {
        out.push(Group::report(Severity::Warn, why.clone()));
    }
    out.push(Group::report(Severity::Info, ask));
    let user = &app.cal.user;
    let mut m = Vec::new();
    match &s.result {
        _ if s.running() => m.push(fact("Measuring", power_phase_text(s))),
        None => {
            let (name, word, note) = match job {
                PowerJob::Zeros => (
                    "Take the zeros",
                    "ZERO",
                    "The inputs looked at, then DC power on each range, 10 A down: about a minute",
                ),
                PowerJob::Volts => {
                    ("Measure the scale", "MEASURE", "DC volts, then DC power, then DC volts again: about 40 s")
                }
                PowerJob::Ratio => (
                    "Measure the ratio",
                    "MEASURE",
                    "DC current, then DC power from 1 A up, then DC current again: about 40 s",
                ),
            };
            // (AD2's ratio waits for fresh zeros, and says so)
            let blocked = (job == PowerJob::Ratio).then(|| app.power_ratio_blocked()).flatten();
            m.push(
                command(name, word, Action::PowerCalRun)
                    .off(blocked.is_some())
                    .note(blocked.as_deref().unwrap_or(note)),
            );
        }
        Some(PowerResult::Zeros { amps, volts, volts_spread }) => {
            let model = model::model();
            for &(range, count) in amps {
                let per = hal::power_amps_per_count(range as i8, model, user);
                let was = hal::power_point(user, range).map_or("None before".to_string(), |p| {
                    format!("Was {}", signed_text(p.count * per, Function::Dci))
                });
                m.push(fact(&power_range_label(range), signed_text(count * per, Function::Dci)).note(was));
            }
            let per = hal::power_volts_per_count(0, model, user);
            let was = hal::power_point(user, hal::POWER_VOLTS_ZERO)
                .map_or("None before".to_string(), |p| format!("Was {}", signed_text(p.count * per, Function::Dcv)));
            let spread = signed_text(volts_spread * per, Function::Dcv);
            m.push(
                fact("Volts", signed_text(volts * per, Function::Dcv))
                    .note(format!("{was}; over the ranges within {}", spread.trim_start_matches('+'))),
            );
        }
        Some(PowerResult::Volts { reference, count, read }) => {
            m.push(fact("DC volts read", signed_text(*reference, Function::Dcv)));
            m.push(fact("Power read it as", signed_text(*read, Function::Dcv)));
            m.push(fact("Off by", off_text(*read, *reference, Function::Dcv)));
            let zero = hal::power_point(user, hal::POWER_VOLTS_ZERO).map_or(0.0, |p| p.count);
            m.push(fact("Counts a volt", format!("{:.1}", (count - zero) / reference)).note(format!(
                "Nominal {}{}",
                hal::POWER_VOLTS_COUNTS,
                if hal::power_point(user, hal::POWER_VOLTS_ZERO).is_none() {
                    "; no volts zero yet: take the zeros too"
                } else {
                    ""
                }
            )));
        }
        Some(r @ PowerResult::Ratio { reference, range, read, .. }) => {
            m.push(fact("DC current read", signed_text(*reference, Function::Dci)));
            m.push(
                fact("Power read it as", signed_text(*read, Function::Dci))
                    .note(format!("On {}", power_range_label(*range))),
            );
            m.push(fact("Off by", off_text(*read, *reference, Function::Dci)));
            m.push(
                fact("Reference ratio", format!("{:.4}", r.ratio().unwrap_or(f64::NAN)))
                    .note("The datasheet\u{2019}s is 3"),
            );
        }
    }
    if s.result.is_some() && !s.running() {
        let (save, again) = match job {
            PowerJob::Zeros => ("Save the zeros", "Take them again"),
            PowerJob::Volts => ("Save the scale", "Measure it again"),
            PowerJob::Ratio => ("Save the ratio", "Measure it again"),
        };
        m.push(command(save, "SAVE", Action::PowerCalSave).note("Power reads by it from now on"));
        m.push(command(again, "AGAIN", Action::PowerCalRun));
    }
    out.push(Group::titled("Measurement", m));
    out
}

/// How far `read` is from `truth`: in the unit `truth` is written in and as a share of it.
fn off_text(read: f64, truth: f64, function: opendm858_dmm::Function) -> String {
    if !read.is_finite() || !truth.is_finite() || truth == 0.0 {
        return NONE.into();
    }
    let (unit, factor) = crate::keyboard::si_unit(truth, crate::keyboard::units_of(function.unit()));
    format!("{:+.4} {unit}, {:.4} %", (read - truth) / factor, ((read - truth) / truth * 100.0).abs())
}

fn usb(app: &App) -> Vec<Group> {
    match app.stick() {
        Some(s) => vec![Group::titled(
            "Stick",
            vec![
                fact("Name", if s.name.is_empty() { NONE.into() } else { s.name.clone() }),
                fact("Free", s.room_text()),
                fact("Saved here", "screenshots and logs, in OpenDM858"),
                command("Files", "OPEN", Action::FilesOpen).note("Everything on the stick: rename, delete, install an update"),
                command("Eject", "EJECT", Action::UsbEject).note(if app.is_logging() { "Stops the log that is running" } else { "Then it is safe to remove" }),
            ],
        )],
        None => vec![Group::report(Severity::Info, "No USB stick. Screenshots and logs are saved to one.")],
    }
}

fn updates(app: &App) -> Vec<Group> {
    let o = &app.ota;
    let running = crate::ota::Version::running();
    let mut out = Vec::new();
    let mut this = vec![fact("Installed", format!("OpenDM858 {running}"))];
    if let Some(r) = o.release() {
        out.push(Group::report(Severity::Info, format!("Version {} is on offer", r.version)));
        this.push(
            command(&format!("Version {}", r.version), "DOWNLOAD", Action::UpdateDownload)
                .note(format!("{:.1} MB; asks before it installs", r.gel.size as f64 / 1e6))
                .label("Download"),
        );
        this.push(command(&format!("What\u{2019}s new in {}", r.version), "OPEN", Action::UpdateNotes).note(format!("Released on {}", r.date)).label("What's new"));
    }
    out.push(Group::titled("This meter", this));
    let channels = crate::ota::Channel::ALL
        .iter()
        .map(|c| (if *c == crate::ota::Channel::Rc { "RC".to_string() } else { c.name().to_string() }, Action::UpdateChannelSet(*c)))
        .collect();
    let at = crate::ota::Channel::ALL.iter().position(|c| *c == o.channel);
    out.push(Group::titled(
        "Looking for updates",
        vec![
            choice("Channel", channels, at),
            switch("Check at start", o.at_start, Action::UpdateAtStartToggle),
            command("Check now", "CHECK", Action::UpdateCheck).note(o.status()),
        ],
    ));
    let stick = app.stick().is_some();
    out.push(Group::titled(
        "From a file",
        vec![command("Install from the USB stick", "BROWSE", Action::FilesOpen)
            .note(if stick { "Pick an update file on it" } else { "No USB stick" })
            .off(!stick)],
    ));
    out
}

fn system(app: &App) -> Vec<Group> {
    let starts = [("OpenDM858", true), ("Stock", false)].iter().map(|(n, b)| (n.to_string(), Action::BootDefaultSet(*b))).collect();
    vec![
        Group::titled(
            "Start",
            vec![choice("Starts with", starts, Some(usize::from(!app.boot_default))).note("The system the meter starts when it is switched on")],
        ),
        Group::titled(
            "Power",
            vec![
                armed("Restart", "RESTART", Action::PowerRestart, app.is_armed(super::Armed::Restart)),
                armed("Shut down", "SHUT DOWN", Action::PowerDown, app.is_armed(super::Armed::ShutDown)).note("To standby; the power key starts it again"),
            ],
        ),
        Group::titled(
            "Settings",
            vec![armed("Reset all settings", "RESET", Action::SettingsReset, app.is_armed(super::Armed::Reset))
                .note("As a new install has them, the network too: it is applied at once")],
        ),
    ]
}

fn about(app: &App) -> Vec<Group> {
    use opendm858_hal::dm858::model;
    let serial = model::serial();
    let model = match model::model() {
        model::Model::DM858 => "DM858",
        model::Model::DM858E => "DM858E",
    };
    let cal = app.meter.snapshot().config.map(|c| c.cal.0).filter(|id| *id != 0);
    let (accuracy, warn) = app.accuracy_state();
    vec![
        Group::titled(
            "This meter",
            vec![
                fact("Model", model),
                fact("Serial number", or_none(serial)),
                fact("Firmware", format!("OpenDM858 {}, build {}", env!("CARGO_PKG_VERSION"), env!("OPENDM858_GIT"))),
                fact("Front end", if app.meter.is_sim() { "simulated" } else { "the meter\u{2019}s HY3131" }),
                match cal {
                    Some(id) => fact("Calibration", format!("the meter\u{2019}s own, id {id:08X}")),
                    None => Row::new("Calibration", Kind::Fact { value: "none: a nominal scale".into(), warn: true }),
                },
                Row::new("Accuracy", Kind::Fact { value: accuracy, warn }),
            ],
        ),
        Group::titled(
            "More",
            vec![command("Hardware", "OPEN", Action::SettingsOpen(Page::sub(Sub::Hardware))).note("Processor, memory, storage, temperatures")],
        ),
    ]
}

fn hardware_page(app: &App) -> Vec<Group> {
    let s = &app.sys;
    let inside = app.warmup.temperature().map_or(NONE.to_string(), |c| {
        let drift = match app.warmup.drift_c_per_min() {
            Some(d) if d.abs() >= 0.05 => format!(", {} {:.1} \u{b0}C a minute", if d > 0.0 { "rising" } else { "falling" }, d.abs()),
            Some(_) => ", steady".into(),
            None => String::new(),
        };
        format!("{c:.1} \u{b0}C{drift}")
    });
    vec![Group {
        title: None,
        report: None,
        rows: vec![
            fact("Processor", s.cpu()),
            fact("Processor temperature", s.temp()),
            fact("Memory", s.mem()),
            fact("Storage", s.data()),
            fact("Running", app.running_text()),
            fact("Inside", inside),
            fact("Counter clock", s.counter_clock()),
            fact("Clock at calibration", s.factory_clock()),
        ],
    }]
}

/// What wants attention in each section, by its dot in the column: the clock not set, an update on offer, no network
/// or changes to it that wait for APPLY.
pub fn dots(app: &App) -> [Option<Severity>; SettingsSection::ALL.len()] {
    let mut out = [None; SettingsSection::ALL.len()];
    if !app.clock_is_set() {
        out[SettingsSection::DateTime.index()] = Some(Severity::Warn);
    }
    if app.ota.release().is_some() {
        out[SettingsSection::Updates.index()] = Some(Severity::Info);
    }
    let lan = app.lan_state.up && !app.lan_state.ip.is_empty();
    if (!lan && app.wifi_link().is_none()) || app.settings_pending() {
        out[SettingsSection::Network.index()] = Some(Severity::Warn);
    }
    out
}

impl App {
    /// Changes to the network wait for APPLY: the bar at the pane's foot says so.
    pub fn settings_pending(&self) -> bool {
        self.net != self.net_applied
    }

    /// Whether `what` waits for its second tap.
    pub fn is_armed(&self, what: super::Armed) -> bool {
        self.armed.is_some_and(|(a, _)| a == what)
    }

    /// A command that waits for its second tap: the first arms it (another armed one lets go), a second within
    /// [`super::ARMED`] says go.
    pub(super) fn arm(&mut self, what: super::Armed) -> bool {
        let now = self.clock.now();
        match self.armed {
            Some((a, since)) if a == what && now.duration_since(since) < super::ARMED => {
                self.armed = None;
                true
            }
            _ => {
                self.armed = Some((what, now));
                false
            }
        }
    }

    /// What stands in the way of the specification, in a few words, and whether that is a warning: the reading card's
    /// own reason (`App::uncertainty`), or that the specification applies.
    pub fn accuracy_state(&self) -> (String, bool) {
        match self.uncertainty().why {
            "Warming up" => ("Warming up".into(), true),
            "Uncalibrated" => ("No calibration".into(), true),
            _ => ("1-year spec applies".into(), false),
        }
    }

    /// The network's settings sent to be applied and kept: on the meter by the network's own thread
    /// (`crate::net::spawn_apply`), which answers in `poll_net`; with the simulated front end nothing on the machine is
    /// touched - the settings are only kept.
    pub(super) fn apply_net(&mut self) {
        self.net_applied = self.net.clone();
        self.save_state();
        if self.meter.is_sim() {
            self.toast = "Network settings kept: the simulated front end applies nothing".into();
            return;
        }
        // wpa_supplicant, udhcpc and dropbear take seconds: off the UI thread
        self.net_busy = true;
        self.toast = "Applying network settings...".into();
        crate::net::spawn_apply(self.net.clone(), self.net_tx.clone());
    }

    /// A touch on the screen, which may have been left alone long enough to dim: true when it only woke the screen
    /// (a finger should not press what it could not see), false when it is the screen's.
    pub fn touched(&mut self) -> bool {
        self.idle_since = self.clock.now();
        let woke = std::mem::replace(&mut self.dimmed, false);
        if woke {
            self.apply_brightness();
        }
        woke
    }

    /// A key or a tap that acts (`App::run`): the screen is bright again, and its idle time starts over.
    pub(super) fn woken(&mut self) {
        self.touched();
    }

    /// The board's configuration version by hand (None: the meter's own); the front end takes it at once.
    pub(super) fn set_cfg_ver(&mut self, v: Option<u32>) {
        self.cfg_ver = v;
        opendm858_hal::dm858::model::set_cfg_ver(v);
        self.meter.reconfigure();
    }

    /// Dims the screen once it has been left alone for `dim_after` minutes - never while the keyboard is open.
    pub(super) fn watch_idle(&mut self) {
        if self.dim_after == 0 || self.dimmed || self.keyboard().is_some() {
            return;
        }
        let idle = self.clock.now().duration_since(self.idle_since);
        if idle >= std::time::Duration::from_secs(u64::from(self.dim_after) * 60) {
            self.dimmed = true;
            self.apply_brightness();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_pages() -> Vec<Page> {
        let mut pages: Vec<Page> = SettingsSection::ALL.iter().map(|s| Page::section(*s)).collect();
        pages.push(Page::sub(Sub::Wifi));
        pages.push(Page::sub(Sub::Hardware));
        pages.extend(CATEGORIES.map(|f| Page::sub(Sub::CalFunction(f))));
        pages.push(Page::sub(Sub::CalPower));
        pages.extend(CalRange::all().into_iter().map(|at| Page::sub(Sub::CalRange(at))));
        pages.push(Page::sub(Sub::CalStep(CalRange::new(opendm858_dmm::settings::Function::Dcv, 0))));
        pages.extend(PowerJob::ALL.map(|job| Page::sub(Sub::Power(job))));
        pages
    }

    fn rows(app: &App, page: Page) -> Vec<Row> {
        groups(app, page).into_iter().flat_map(|g| g.rows).collect()
    }

    fn row(app: &App, page: Page, name: &str) -> Row {
        rows(app, page).into_iter().find(|r| r.name == name).unwrap_or_else(|| panic!("no row {name} on {}", page.word()))
    }

    #[test]
    fn every_page_has_rows_and_a_label_each() {
        let mut app = App::new();
        app.pin_net(Some("192.0.2.10"), Some(("lab-net", "192.0.2.11", Some(-62))));
        app.wifi_networks = crate::net::fake_networks();
        for page in all_pages() {
            let rows = rows(&app, page);
            // (the USB stick's section has a report alone while there is no stick)
            assert!(!rows.is_empty() || groups(&app, page).iter().any(|g| g.report.is_some()), "{}", page.word());
            // what a script presses: no two controls of a page by one label
            let mut labels: Vec<String> = Vec::new();
            for r in &rows {
                match &r.kind {
                    Kind::Choice { options, .. } => labels.extend(options.iter().map(|(o, _)| format!("{}: {o}", r.label))),
                    Kind::Fact { .. } | Kind::Slider => {}
                    _ => labels.push(r.label.clone()),
                }
            }
            let mut sorted = labels.clone();
            sorted.sort();
            sorted.dedup();
            assert_eq!(sorted.len(), labels.len(), "{}: {labels:?}", page.word());
            // and none by a section's name: the column's entries go by those
            for s in SettingsSection::ALL {
                assert!(!labels.iter().any(|l| l == s.name()), "{}: a control named {}", page.word(), s.name());
            }
        }
    }

    /// The guided step's result: how far the factory's points are from the reference - in the true value's unit and
    /// as a share of it, in the range's unit alone at zero, none when they agree.
    #[test]
    fn the_step_says_how_far_off_the_factorys_points_are() {
        use super::super::calibration::{PointAt, StepResult};
        let mut app = App::new();
        let at = CalRange::new(opendm858_dmm::settings::Function::Dcv, 0);
        app.run(Action::CalMeasure(PointRef { at, point: PointAt::Place(0) }));
        let page = Page::sub(Sub::CalStep(at));
        let mut off = |truth: f64, reads: f64| {
            let s = app.cal.step.as_mut().expect("the step is open");
            s.truth = Some(truth);
            s.result = Some(StepResult { count: 1.0, spread: 0.0, factory_reads: Some(reads) });
            match row(&app, page, "Off by").kind {
                Kind::Fact { value, .. } => value,
                k => panic!("{k:?}"),
            }
        };
        assert_eq!(off(0.13, 0.1298), "-0.2000 mV, 0.1538 %");
        assert_eq!(off(-0.07, -0.070_01), "-0.0100 mV, 0.0143 %");
        assert_eq!(off(0.0, 3e-6), "+0.0030 mV", "at zero: no share of nothing");
        assert_eq!(off(0.1, 0.1), "none");
        // the labels a script presses, once each
        let labels: Vec<String> = rows(&app, page).into_iter().filter(|r| !matches!(r.kind, Kind::Fact { .. })).map(|r| r.label).collect();
        assert_eq!(labels, ["True value", "Its uncertainty", "Save the point", "Measure it again"]);
    }

    #[test]
    fn every_setting_there_was_has_its_row_and_its_action() {
        let mut app = App::new();
        app.pin_net(Some("192.0.2.10"), None);
        let measurement = Page::section(SettingsSection::Measurement);
        let display = Page::section(SettingsSection::Display);
        let network = Page::section(SettingsSection::Network);
        let action = |page, name| row(&app, page, name).kind.action();
        assert_eq!(action(measurement, "Filter"), Some(Action::FilterDropdown));
        assert_eq!(action(measurement, "AD1 chop"), Some(Action::ChopToggle));
        assert_eq!(action(measurement, "Temperature checks after warm-up"), Some(Action::WarmupChecksToggle));
        assert_eq!(action(measurement, "Beeps below"), Some(Action::KbOpen(KbTarget::ContThreshold)));
        assert_eq!(action(measurement, "Limit test"), Some(Action::LimitToggle));
        assert_eq!(action(measurement, "Low limit"), Some(Action::KbOpen(KbTarget::LimitLo)));
        assert_eq!(action(measurement, "High limit"), Some(Action::KbOpen(KbTarget::LimitHi)));
        assert_eq!(action(measurement, "Sensor type"), Some(Action::SensorTypeDropdown));
        assert_eq!(action(display, "Theme"), Some(Action::ThemeDropdown));
        assert_eq!(action(display, "Value font"), Some(Action::ValueFaceDropdown));
        assert_eq!(action(display, "Span"), Some(Action::TrendSpanDropdown));
        assert_eq!(row(&app, display, "Brightness").kind, Kind::Slider);
        assert_eq!(action(Page::section(SettingsSection::Sound), "Beeper"), Some(Action::Beeper));
        assert_eq!(action(network, "Wi-Fi"), Some(Action::WifiToggle));
        assert_eq!(action(network, "Password"), Some(Action::KbOpen(KbTarget::WifiPsk)));
        assert_eq!(action(network, "Remote control"), Some(Action::RemoteToggle));
        assert_eq!(action(network, "SSH"), Some(Action::NetSshToggle));
        assert_eq!(action(network, "Network"), Some(Action::SettingsOpen(Page::sub(Sub::Wifi))));
        let date_time = Page::section(SettingsSection::DateTime);
        assert_eq!(action(date_time, "Date"), Some(Action::KbOpen(KbTarget::Date)));
        assert_eq!(action(date_time, "Time"), Some(Action::KbOpen(KbTarget::Time)));
        assert_eq!(action(date_time, "Offset from UTC"), Some(Action::KbOpen(KbTarget::UtcOffset)));
        let updates = Page::section(SettingsSection::Updates);
        assert_eq!(action(updates, "Check at start"), Some(Action::UpdateAtStartToggle));
        assert_eq!(action(updates, "Check now"), Some(Action::UpdateCheck));
        assert_eq!(action(updates, "Install from the USB stick"), Some(Action::FilesOpen));
        let system = Page::section(SettingsSection::System);
        assert_eq!(action(system, "Restart"), Some(Action::PowerRestart));
        assert_eq!(action(system, "Shut down"), Some(Action::PowerDown));
        assert_eq!(action(Page::section(SettingsSection::About), "Hardware"), Some(Action::SettingsOpen(Page::sub(Sub::Hardware))));
        // the choices: each option runs its own setting
        let options = |page, name| match row(&app, page, name).kind {
            Kind::Choice { options, at } => (options, at),
            k => panic!("{name} is {k:?}"),
        };
        let (modes, at) = options(network, "Addressing");
        assert_eq!(modes, [("DHCP".to_string(), Action::NetModeSet(NetMode::Dhcp)), ("Static".to_string(), Action::NetModeSet(NetMode::Static))]);
        assert_eq!(at, Some(0));
        let (channels, at) = options(updates, "Channel");
        assert_eq!(channels.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["Stable", "RC", "Beta"]);
        assert_eq!(at, Some(0));
        let (starts, _) = options(system, "Starts with");
        assert_eq!(starts[1].1, Action::BootDefaultSet(false));
        let (scale, at) = options(display, "Scale");
        assert_eq!(scale.len(), 3, "Auto, Range and Hold: two fingers magnify whichever is on");
        assert_eq!(at, Some(0));
        let (zs, at) = options(measurement, "Input impedance");
        assert_eq!(zs.iter().map(|z| z.0.as_str()).collect::<Vec<_>>(), ["10 M\u{3a9}", ">10 G\u{3a9}"]);
        assert_eq!(at, Some(0));
        let (boards, at) = options(measurement, "Board configuration");
        assert_eq!(boards, [("Auto".to_string(), Action::CfgVer(None)), ("0".to_string(), Action::CfgVer(Some(0))), ("1".to_string(), Action::CfgVer(Some(1)))]);
        assert_eq!(at, Some(0), "the meter's own at first");
    }

    /// Measurement > Temperature shows what the sensor type takes: a thermistor's part, R25 and B; the 1N4148's
    /// calibration and slope; a thermocouple nothing more.
    #[test]
    fn the_temperature_rows_follow_the_sensor_type() {
        use opendm858_hal::dm858::sensor::SensorType;
        let mut app = App::new();
        let measurement = Page::section(SettingsSection::Measurement);
        let names = |app: &App| rows(app, measurement).into_iter().map(|r| r.name).collect::<Vec<_>>();
        let value = |app: &App, name: &str| match row(app, measurement, name).kind {
            Kind::Drop { value, .. } | Kind::Typed { value, .. } => value,
            _ => String::new(),
        };
        app.run(Action::SensorTypeSet(SensorType::TcK));
        assert!(!names(&app).iter().any(|n| n == "R25" || n == "Calibrate"), "a thermocouple takes nothing more");
        app.run(Action::SensorTypeSet(SensorType::Thermistor));
        assert_eq!(row(&app, measurement, "Thermistor").kind.action(), Some(Action::NtcPresetDropdown));
        assert_eq!(value(&app, "Thermistor"), "10k 3950", "the default R25 and B are the generic probe's");
        assert_eq!((value(&app, "R25"), value(&app, "B constant")), ("10 k\u{3a9}".to_string(), "3950 K".to_string()));
        app.run(Action::SensorTypeSet(SensorType::Diode));
        assert_eq!(value(&app, "Calibrate"), "0.6200 V at 25 \u{b0}C");
        assert_eq!(value(&app, "Slope"), "-2 mV/K");
        assert!(!names(&app).iter().any(|n| n == "R25"));
    }

    /// Sound > Tone offers the beeper's tones, the stock's 2 kHz marked as it starts.
    #[test]
    fn the_sound_page_offers_the_beeper_tones() {
        let mut app = App::new();
        let sound = Page::section(SettingsSection::Sound);
        let Kind::Choice { options, at } = row(&app, sound, "Tone").kind else { panic!("Tone is a choice") };
        let labels: Vec<&str> = options.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!((labels, at), (vec!["1 kHz", "2 kHz", "3 kHz", "4 kHz"], Some(1)));
        app.run(Action::BeeperTone(4000));
        let Kind::Choice { at, .. } = row(&app, sound, "Tone").kind else { panic!("Tone is a choice") };
        assert_eq!(at, Some(3));
    }

    #[test]
    fn a_row_that_can_do_nothing_now_is_dimmed() {
        let mut app = App::new();
        let measurement = Page::section(SettingsSection::Measurement);
        let network = Page::section(SettingsSection::Network);
        assert!(row(&app, measurement, "Low limit").off && row(&app, measurement, "High limit").off, "the test is off");
        app.run(Action::LimitToggle);
        assert!(!row(&app, measurement, "Low limit").off);
        assert!(row(&app, network, "Network").off && row(&app, network, "Password").off, "Wi-Fi is off");
        assert!(row(&app, network, "Forget this network").off, "no network to forget");
        app.net.wifi_on = true;
        app.net.wifi_ssid = "lab-net".into();
        assert!(!row(&app, network, "Network").off && !row(&app, network, "Forget this network").off);
        let updates = Page::section(SettingsSection::Updates);
        assert!(row(&app, updates, "Install from the USB stick").off, "no stick");
        let wifi = Page::sub(Sub::Wifi);
        assert!(row(&app, wifi, "No networks in range").off, "no Wi-Fi stick to scan with");
        app.pin_net(None, Some(("lab-net", "192.0.2.11", Some(-62))));
        assert!(!row(&app, wifi, "No networks in range").off);
    }

    #[test]
    fn the_addresses_are_typed_under_static_and_read_under_dhcp() {
        let mut app = App::new();
        app.pin_net(Some("192.0.2.10"), None);
        let network = Page::section(SettingsSection::Network);
        assert_eq!(row(&app, network, "Address").kind, Kind::Fact { value: "192.0.2.10".into(), warn: false });
        app.run(Action::NetModeSet(NetMode::Static));
        assert_eq!(row(&app, network, "Address").kind.action(), Some(Action::KbOpen(KbTarget::Ip)));
        assert_eq!(row(&app, network, "Gateway").kind.action(), Some(Action::KbOpen(KbTarget::Gw)));
    }

    #[test]
    fn the_calibration_goes_category_then_range() {
        let app = App::new();
        // the section: Use, the categories (resistance's two as one, power last), the files
        let section = groups(&app, Page::section(SettingsSection::Calibration));
        let titles: Vec<_> = section.iter().map(|g| g.title.clone().unwrap_or_default()).collect();
        assert_eq!(titles, ["Use", "Functions", "Files"]);
        let names: Vec<_> = section[1].rows.iter().map(|r| r.name.clone()).collect();
        let want = ["DC volts", "AC volts", "DC current", "AC current", "Resistance", "Capacitance", "Continuity"];
        assert_eq!(names, [&want[..], &["Diode", "Power"]].concat());
        // a category's page: its ranges, each to its own page; resistance's under 2-wire and 4-wire
        let dcv = groups(&app, Page::sub(Sub::CalFunction(Function::Dcv)));
        assert_eq!(dcv.len(), 1);
        assert!(dcv[0].rows.iter().all(|r| matches!(&r.kind, Kind::Page { action: Action::SettingsOpen(p), .. }
            if matches!(p.sub, Some(Sub::CalRange(at)) if at.function == Function::Dcv))));
        let res = groups(&app, Page::sub(Sub::CalFunction(Function::Ohm2)));
        let titles: Vec<_> = res.iter().map(|g| g.title.clone().unwrap_or_default()).collect();
        assert_eq!(titles, ["2-wire", "4-wire"]);
        // BACK: a step to its range, a range to its category (4-wire's to resistance), a power step to Power
        let at = CalRange::new(Function::Ohm4, 0);
        assert_eq!(Sub::CalStep(at).back(), Some(Sub::CalRange(at)));
        assert_eq!(Sub::CalRange(at).back(), Some(Sub::CalFunction(Function::Ohm2)));
        assert_eq!(Sub::Power(PowerJob::Zeros).back(), Some(Sub::CalPower));
        assert_eq!(Sub::CalFunction(Function::Ohm2).back(), None);
        assert_eq!(Sub::CalPower.back(), None);
    }

    #[test]
    fn a_page_goes_by_its_word() {
        for page in all_pages() {
            // (but the guided step: it opens from a point, which its word does not name)
            let want = if matches!(page.sub, Some(Sub::CalStep(_))) { None } else { Some(page) };
            assert_eq!(Page::parse(&page.word()), want, "{}", page.word());
        }
        assert_eq!(Page::parse("calibration/dcv-0"), Some(Page::sub(Sub::CalRange(CalRange::new(opendm858_dmm::settings::Function::Dcv, 0)))));
        assert_eq!(Page::parse("calibration/freq-0"), None, "no file: no page");
        assert_eq!(Page::parse("calibration/res"), Some(Page::sub(Sub::CalFunction(Function::Ohm2))));
        assert_eq!(Page::parse("calibration/power"), Some(Page::sub(Sub::CalPower)));
        assert_eq!(Page::parse("network/wifi"), Some(Page::sub(Sub::Wifi)));
        assert_eq!(Page::parse("about/wifi"), None, "a page under another section");
        assert_eq!(Page::parse("menu"), None);
    }

    #[test]
    fn the_column_marks_what_wants_attention() {
        let mut app = App::new();
        app.pin_net(None, None);
        let d = dots(&app);
        assert_eq!(d[SettingsSection::Network.index()], Some(Severity::Warn));
        app.pin_net(Some("192.0.2.10"), None);
        assert_eq!(dots(&app)[SettingsSection::Network.index()], None);
        // changes that wait for APPLY are something there
        app.run(Action::NetModeSet(NetMode::Static));
        assert_eq!(dots(&app)[SettingsSection::Network.index()], Some(Severity::Warn));
    }
}
