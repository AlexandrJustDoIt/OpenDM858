// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The settings: what each of their sections and pages holds, as the screen shows it. The sections in the column at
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
    CalRange, MeasRef, PowerJob, PowerPhase, PowerResult, ValueKey, ValueRef, CATEGORIES,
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
    /// How to wire each function, drawn.
    Help,
    About,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 11] = [
        Self::Measurement,
        Self::Calibration,
        Self::Display,
        Self::Sound,
        Self::Network,
        Self::DateTime,
        Self::Usb,
        Self::Updates,
        Self::System,
        Self::Help,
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
            Self::Help => "Help",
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
            Self::Help => "help",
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
            Self::Help => (7, 4),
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
    /// Network's pages: the wire (its addressing and addresses), Wi-Fi (the networks in range, the one chosen),
    /// remote access (a browser, SSH, the meter's name), programs (SCPI for VISA tools).
    Wired,
    Wifi,
    Remote,
    Programs,
    /// The stable versions to go back to (Updates).
    OlderVersions,
    /// What the meter says about its processor, memory, storage and clocks (About).
    Hardware,
    /// A category of the calibration (Calibration): a function's ranges - resistance's 2-wire and 4-wire together,
    /// under `Ohm2` - or power's steps.
    CalFunction(Function),
    CalPower,
    /// Frequency's calibration (Calibration): the counter's crystal.
    CalFrequency,
    /// A range's values and their measurements (Calibration, under its category).
    CalRange(CalRange),
    /// One of power's calibration steps (Calibration, under Power).
    Power(PowerJob),
    /// The USB stick's files: the folder open (USB stick), and a file's own page.
    Files,
    /// How to wire a function (Help).
    HelpWiring(super::wiring::Topic),
    /// The user's sensors (Measurement), and one's own page: what it reads, its curve, its points.
    UserSensors,
    UserSensor(u32),
}

impl Sub {
    pub fn name(self) -> String {
        match self {
            Self::Wired => "Wired".into(),
            Self::Wifi => "Wi-Fi".into(),
            Self::Remote => "Remote access".into(),
            Self::Programs => "Programs".into(),
            Self::OlderVersions => "Older versions".into(),
            Self::Hardware => "Hardware".into(),
            Self::CalFunction(f) => category_name(f).into(),
            Self::CalPower => "Power".into(),
            Self::CalFrequency => "Frequency".into(),
            Self::CalRange(r) => r.title(),
            Self::Power(job) => job.title(),
            // (titled by the folder or the file: App::page_title)
            Self::Files => "Files".into(),
            Self::HelpWiring(t) => t.name().into(),
            Self::UserSensors => "User sensors".into(),
            // (titled by its name: App::page_title)
            Self::UserSensor(_) => "A sensor".into(),
        }
    }

    /// The word scripts use: `wifi`, `dcv` (a category of the calibration), `dcv-0` (a range's), `power`,
    /// `power-zeros`.
    pub fn word(self) -> String {
        match self {
            Self::Wired => "wired".into(),
            Self::Wifi => "wifi".into(),
            Self::Remote => "remote".into(),
            Self::Programs => "programs".into(),
            Self::OlderVersions => "older".into(),
            Self::Hardware => "hardware".into(),
            Self::CalFunction(f) => category_word(f),
            Self::CalPower => "power".into(),
            Self::CalFrequency => "freq".into(),
            Self::CalRange(r) => r.word(),
            Self::Power(job) => job.word().into(),
            Self::Files => "files".into(),
            Self::HelpWiring(t) => t.word().into(),
            Self::UserSensors => "usens".into(),
            Self::UserSensor(id) => format!("usens-{id}"),
        }
    }

    /// The section it is under.
    pub const fn section(self) -> SettingsSection {
        match self {
            Self::Wired | Self::Wifi | Self::Remote | Self::Programs => SettingsSection::Network,
            Self::OlderVersions => SettingsSection::Updates,
            Self::Hardware => SettingsSection::About,
            Self::CalFunction(_) | Self::CalPower | Self::CalFrequency | Self::CalRange(_) | Self::Power(_) => {
                SettingsSection::Calibration
            }
            Self::Files => SettingsSection::Usb,
            Self::HelpWiring(_) => SettingsSection::Help,
            Self::UserSensors | Self::UserSensor(_) => SettingsSection::Measurement,
        }
    }

    /// Its word in the breadcrumb, under the pages over it: a range's its full scale alone (`100 mV`; resistance's with
    /// `2-wire` or `4-wire`, its category holding both); others their name.
    pub fn crumb(self) -> String {
        match self {
            Self::CalRange(r) => match r.function {
                Function::Ohm2 => format!("2-wire {}", r.label()),
                Function::Ohm4 => format!("4-wire {}", r.label()),
                _ => r.label(),
            },
            // (a power step under Power: its own name)
            Self::Power(job) => job.name().to_string(),
            s => s.name(),
        }
    }

    /// The page BACK goes to: a range's category, a power step's Power; else the section.
    pub const fn back(self) -> Option<Sub> {
        match self {
            Self::CalRange(r) => Some(Self::CalFunction(category(r.function))),
            Self::Power(_) => Some(Self::CalPower),
            Self::UserSensor(_) => Some(Self::UserSensors),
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

    /// The breadcrumb: the section, then every page on the way down to this one - each its word and its page.
    pub fn crumbs(self) -> Vec<(String, Page)> {
        let mut chain = Vec::new();
        let mut at = self.sub;
        while let Some(sub) = at {
            chain.push((sub.crumb(), Page::sub(sub)));
            at = sub.back();
        }
        chain.push((self.section.name().to_string(), Page::section(self.section)));
        chain.reverse();
        chain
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
                    _ if word.eq_ignore_ascii_case("freq") => Some(Self::sub(Sub::CalFrequency)),
                    (None, Some(job)) => Some(Self::sub(Sub::Power(job))),
                    (None, None) => {
                        CalRange::parse(word).filter(|r| r.file().is_some()).map(|r| Self::sub(Sub::CalRange(r)))
                    }
                }
            }
            Some(word) if section == SettingsSection::Measurement => match word.strip_prefix("usens-") {
                Some(id) => id.parse().ok().map(|id| Self::sub(Sub::UserSensor(id))),
                None => word.eq_ignore_ascii_case("usens").then(|| Self::sub(Sub::UserSensors)),
            },
            Some(word) if section == SettingsSection::Help => super::wiring::Topic::ALL
                .into_iter()
                .find(|t| t.word().eq_ignore_ascii_case(word))
                .map(|t| Self::sub(Sub::HelpWiring(t))),
            Some(word) => [Sub::Wired, Sub::Wifi, Sub::Remote, Sub::Programs, Sub::OlderVersions, Sub::Hardware]
                .into_iter()
                .find(|s| s.word().eq_ignore_ascii_case(word) && s.section() == section)
                .map(Self::sub),
        }
    }
}

/// The glyph before a list entry's name: none (the USB stick's files have rows of their own, `Kind::FileLine`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    None,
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
    /// A command, in capitals; armed, it waits for its second tap.
    Command { word: String, armed: bool, action: Action },
    /// A fact, only read; `warn` in the warning colour.
    Fact { value: String, warn: bool },
    /// The brightness, as a slider.
    Slider,
    /// A choice of a page of choices (a Wi-Fi network): a button across the card with its lock and its signal, and
    /// a word at its end ("Joined").
    Pick { on: bool, lock: bool, signal: Option<i32>, value: String, action: Action, glyph: Glyph, leads: bool },
    /// A link to a page, as a tile: the whole tile the touch, one line - its name, its note dim beside it, what it
    /// holds at the right, a chevron.
    Link { value: String, action: Action },
    /// A range's calibration as a scale (`App::cal_scale`): its points where they stand, from the low end to the high;
    /// the scale's words under its ends and its middle.
    Scale { low: String, mid: String, high: String },
    /// What goes on the binding posts, drawn (`app::wiring`), and its steps, numbered.
    Wiring(super::wiring::Wiring),
    /// Help's circuit drawings for current and power (ui/circuit.rs): one or two, each over its caption, and the idea
    /// under them.
    Figures(super::help::Figures),
    /// Numbered steps, each wrapped over as many lines as it takes.
    Steps(Vec<String>),
    /// A user's sensor's curve, drawn: its points, the curve among them and past them, the input now.
    UsCurve(u32),
    /// A paragraph, wrapped.
    Prose(String),
    /// A warning in a card of its own: its icon, and its words over as many lines as they take.
    Warn(String),
    /// A value's header on its range's page: the value (the row's name), the names of its lines' columns (`columns`:
    /// none for a value with no measurement), and its "+" - a new measurement.
    CalHead { columns: bool, add: Action },
    /// A line of a value's choice list, a tile: its mark (`sel`: the one the value reads by); its title (when it was
    /// made, `Factory`, `Inactive` - the row's name); the reference, its uncertainty and the count in their columns, or
    /// (`wide`) one text across them; what a tap on it runs (none: nothing - the only choice); its menu (edit, delete).
    CalItem { sel: bool, cols: [String; 3], wide: bool, choose: Option<Action>, menu: Option<Action>, menu_open: bool },
    /// A folder's column heads - Name, Size, Changed - each sorting the list by it; the one it is sorted by bright,
    /// with its arrow.
    FileHead { sort: super::stick_files::Sort },
    /// A thing on the USB stick, a line of its folder's list: its kind's icon (`stick_files::FileKind::icon`), its name
    /// (the row's), its size or how many things it holds, when it changed; a tap opens it - a folder into it, a file's
    /// menu (`open`) - and its dots its menu.
    FileLine { icon: i32, size: String, when: String, open: Option<Action>, menu: Option<Action>, menu_open: bool },
    /// A line of text, the row's name; `dim`: a remark (the folder is empty, how many more there are).
    TextLine { dim: bool },
}

impl Kind {
    /// What a tap on the row's control runs (a choice runs its option's; the slider and a fact run nothing).
    pub fn action(&self) -> Option<Action> {
        match self {
            Kind::Switch { action, .. }
            | Kind::Drop { action, .. }
            | Kind::Typed { action, .. }
            | Kind::Command { action, .. }
            | Kind::Pick { action, .. }
            | Kind::Link { action, .. } => Some(*action),
            Kind::CalHead { add, .. } => Some(*add),
            Kind::CalItem { choose, .. } => *choose,
            Kind::FileLine { open, .. } => *open,
            Kind::FileHead { .. } | Kind::TextLine { .. } => None,
            Kind::Choice { .. } | Kind::Fact { .. } | Kind::Slider => None,
            Kind::Scale { .. } | Kind::Wiring(_) => None,
            Kind::Figures(_) | Kind::Steps(_) | Kind::Prose(_) | Kind::Warn(_) | Kind::UsCurve(_) => None,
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
    /// A command on the title's line, at its right end: what acts on the whole list under it (ADD), so it never
    /// passes for one of the list's rows. Its word and what it runs.
    pub cmd: Option<(String, Action)>,
    pub rows: Vec<Row>,
}

impl Group {
    fn titled(title: &str, rows: Vec<Row>) -> Self {
        Self { title: Some(title.into()), report: None, cmd: None, rows }
    }

    /// A titled group with a command on its title's line.
    fn titled_cmd(title: &str, word: &str, action: Action, rows: Vec<Row>) -> Self {
        Self { title: Some(title.into()), report: None, cmd: Some((word.into(), action)), rows }
    }

    fn report(severity: Severity, text: impl Into<String>) -> Self {
        Self { title: None, report: Some((severity, text.into())), cmd: None, rows: Vec::new() }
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
    Row::new(
        name,
        Kind::Typed { value: value.into(), hint: String::new(), action: Action::KbOpen(target), wide: false },
    )
}

fn typed_hint(name: &str, value: impl Into<String>, hint: &str, target: KbTarget) -> Row {
    Row::new(name, Kind::Typed { value: value.into(), hint: hint.into(), action: Action::KbOpen(target), wide: false })
}

fn command(name: &str, word: &str, action: Action) -> Row {
    Row::new(name, Kind::Command { word: word.into(), armed: false, action })
}

/// A command that waits for its second tap: `CONFIRM` while it does.
fn armed(name: &str, word: &str, action: Action, armed: bool) -> Row {
    Row::new(name, Kind::Command { word: if armed { "TAP AGAIN".into() } else { word.into() }, armed, action })
}

fn fact(name: &str, value: impl Into<String>) -> Row {
    Row::new(name, Kind::Fact { value: value.into(), warn: false })
}

/// What a fact says where there is nothing to say.
const NONE: &str = "\u{2014}";

/// Measurement > Temperature: the sensor type, and what the type takes - an RTD's curve and R0, a thermistor's part
/// (a YSI curve, or a part's or its own R25 and B), the wires of either, a thermocouple's reference junction, the
/// 1N4148's calibration at a known temperature and its slope.
fn temperature_rows(app: &App) -> Vec<Row> {
    use opendm858_hal::dm858::sensor::SensorType;
    let s = app.meter.settings();
    // (a user's sensor by its name)
    let type_name = match (s.sensor_type == SensorType::User).then(|| app.usens.using()).flatten() {
        Some(u) => u.name.clone(),
        None => s.sensor_type.name().to_string(),
    };
    let mut rows = vec![drop("Sensor type", type_name, Action::SensorTypeDropdown, ListKind::Sensor)];
    // the unit temperatures are read in: the read-out, the trend, the limits, the logs and SCPI
    let units = opendm858_dmm::settings::TempUnit::ALL;
    let at = units.iter().position(|u| *u == s.temp_unit);
    rows.push(choice(
        "Unit",
        units.iter().map(|u| (u.unit().symbol().to_string(), Action::TempUnitSet(*u))).collect(),
        at,
    ));
    rows.extend(type_rows(app, s.sensor_type));
    rows
}

/// The Sensor tab's rows (the section under the reading, while SENSOR measures): the category in view's - a
/// thermocouple's type and its junction, an RTD's, a thermistor's, the 1N4148's - as Settings > Measurement has them
/// (design/demo/usens.js `usSensorView`). The user's sensors are tiles of the tab's own.
pub fn sensor_tab_rows(app: &App) -> Vec<Row> {
    use super::usens::SensorCat;
    use opendm858_hal::dm858::sensor::SensorType;
    let ty = app.meter.settings().sensor_type;
    match app.sensor_cat_shown() {
        SensorCat::Tc => {
            let types: Vec<SensorType> = SensorType::ALL.into_iter().filter(|t| t.is_tc()).collect();
            let at = types.iter().position(|t| *t == ty);
            let letters = types
                .iter()
                .map(|t| (t.name().trim_start_matches("TC ").to_string(), Action::SensorTypeSet(*t)))
                .collect();
            let mut rows = vec![choice("Type", letters, at)];
            rows.extend(type_rows(app, if ty.is_tc() { ty } else { app.last_tc }));
            rows
        }
        SensorCat::Rtd => type_rows(app, SensorType::Rtd),
        SensorCat::Thermistor => type_rows(app, SensorType::Thermistor),
        SensorCat::Diode => type_rows(app, SensorType::Diode),
        SensorCat::User => Vec::new(),
    }
}

/// A sensor type's own rows: an RTD's curve, R0 and wires; a thermistor's part (its R25 and B on the beta model) and
/// wires; a thermocouple's junction; the diode's line; a user's sensor's tile to its page.
fn type_rows(app: &App, ty: opendm858_hal::dm858::sensor::SensorType) -> Vec<Row> {
    use crate::keyboard::{si_number, si_text, OHM_UNITS};
    use opendm858_dmm::core::sensor::ntc_preset;
    use opendm858_hal::dm858::sensor::SensorType;
    let s = app.meter.settings();
    let p = app.meter.sensor_params();
    let mut rows = Vec::new();
    // what the sensor reads now, in the Sensor function
    let now = |unit: &str, digits: usize| {
        app.meter.sensor_raw().filter(|_| s.function == opendm858_dmm::Function::Sensor).map(|v| match unit {
            "ohm" => format!("Reads {} now", si_text(v, OHM_UNITS)),
            _ => format!("Reads {v:.digits$} V now"),
        })
    };
    // an RTD's or a thermistor's wires: the sense pair to the sensor too, or not
    let wires = choice(
        "Wires",
        vec![
            ("2-wire".to_string(), Action::SensorWiresSet(false)),
            ("4-wire".to_string(), Action::SensorWiresSet(true)),
        ],
        Some(usize::from(p.four_wire)),
    )
    .note(if p.four_wire { "Sense HI and LO to it as well" } else { "HI and LO only: keep the leads short" });
    match ty {
        SensorType::Rtd => {
            let curve = drop("Curve", p.rtd_curve.name(), Action::RtdCurveDropdown, ListKind::RtdCurve);
            rows.push(curve.note("The alpha it is sold with"));
            rows.push(
                typed("R0", si_text(p.rtd_r0, OHM_UNITS), KbTarget::RtdR0).note(
                    now("ohm", 0).unwrap_or_else(|| "Its resistance at 0 \u{b0}C: a Pt100's is 100 \u{3a9}".into()),
                ),
            );
            rows.push(wires);
        }
        SensorType::Thermistor => {
            let part = match p.ntc_curve {
                Some(curve) => curve.part(),
                None => ntc_preset(p.ntc_r25, p.ntc_beta).map_or("Its own", |t| t.name),
            };
            let list = drop("Thermistor", part, Action::NtcPresetDropdown, ListKind::NtcPreset);
            match p.ntc_curve {
                Some(curve) => {
                    let note = format!("Steinhart-Hart curve, {} at 25 \u{b0}C", si_text(curve.r25(), OHM_UNITS));
                    rows.push(list.note(now("ohm", 0).unwrap_or(note)));
                }
                None => {
                    rows.push(list.note("A part sets R25 and B"));
                    rows.push(
                        typed("R25", si_text(p.ntc_r25, OHM_UNITS), KbTarget::NtcR25)
                            .note(now("ohm", 0).unwrap_or_else(|| "Its resistance at 25 \u{b0}C".into())),
                    );
                    rows.push(typed("B constant", format!("{} K", si_number(p.ntc_beta)), KbTarget::NtcBeta));
                }
            }
            rows.push(wires);
        }
        tc if tc.is_tc() => {
            let junction = choice(
                "Cold junction",
                vec![
                    ("Internal".to_string(), Action::JunctionFixedSet(false)),
                    ("Fixed".to_string(), Action::JunctionFixedSet(true)),
                ],
                Some(usize::from(p.junction_fixed)),
            );
            if p.junction_fixed {
                rows.push(junction.note("A temperature you know: an ice bath, a reference block"));
                let at = format!("{} \u{b0}C", si_number(p.junction_c));
                rows.push(typed("Fixed at", at, KbTarget::JunctionC).note("In \u{b0}C, -20 to 80"));
            } else {
                rows.push(junction.note("Measured beside the jacks"));
            }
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
        // a user's sensor: a tile to its page
        SensorType::User => {
            if let Some(u) = app.usens.using() {
                let note = format!("Yours, {} to {}", super::usens::input_name(u.input), u.unit);
                let open = Action::SettingsOpen(Page::sub(Sub::UserSensor(u.id)));
                rows.push(Row::new(&u.name, Kind::Link { value: "Its page".into(), action: open }).note(note));
            }
        }
        _ => {}
    }
    rows
}

/// Settings > USB stick > Files: a folder of the stick as a file manager lists it - its column heads, then a line for
/// each thing in it (its icon, name, size or count, time and menu) - under how many things it holds and the room left.
fn files_page(app: &App) -> Vec<Group> {
    use super::bytes_text;
    use super::stick_files::{count_text, when_text, FileKind};
    let Some(stick) = app.stick() else {
        return vec![Group::report(Severity::Info, "No USB stick. Put one in to see its files.")];
    };
    let v = &app.files_view;
    let mut out = Vec::new();
    if let Some(e) = &v.error {
        out.push(Group::report(Severity::Warn, format!("This folder cannot be read: {e}")));
    }
    let held = if v.total == 0 { "Empty".to_string() } else { count_text(v.total) };
    let deleting = v.deleting.as_ref().map(|n| format!("; deleting {n}")).unwrap_or_default();
    let now = (app.clock.unix_ns() / 1_000_000_000) as i64;
    let menu_open = app.list_open(ListKind::FileMenu);
    let mut rows = vec![Row::new("Sort", Kind::FileHead { sort: v.sort })];
    for (i, e) in v.list.iter().enumerate() {
        let kind = Kind::FileLine {
            icon: FileKind::of(&e.name, e.dir).icon(),
            size: if e.dir { count_text(e.count) } else { bytes_text(e.size) },
            when: e.modified.map(|t| when_text(t, now, app.utc_offset_min)).unwrap_or_default(),
            open: Some(Action::FilesEnter(i)),
            menu: Some(Action::FilesMenu(i)),
            menu_open: menu_open && v.target.as_deref() == Some(e.name.as_str()),
        };
        rows.push(Row::new(&e.name, kind));
    }
    if v.list.is_empty() {
        rows.push(Row::new("This folder is empty", Kind::TextLine { dim: true }));
    }
    if v.total > v.list.len() {
        rows.push(Row::new(&format!("And {} more, not listed", v.total - v.list.len()), Kind::TextLine { dim: true }));
    }
    out.push(Group::titled(&format!("{held}, {}{deleting}", stick.free_text()), rows));
    out
}

fn or_none(s: &str) -> String {
    if s.is_empty() {
        "Unknown".into()
    } else {
        s.into()
    }
}

/// The groups of `page`, as `app` stands. While a program has the meter the settings are read, not changed - but how
/// the screen looks, the stick's files and what the meter is: every row that changes something is locked, under a
/// report that says why. (A row that only leads to a page of its own stays: the page's rows are locked in turn.)
pub fn groups(app: &App, page: Page) -> Vec<Group> {
    let mut out = groups_as_set(app, page);
    let free = matches!(
        page.section,
        SettingsSection::Display | SettingsSection::Usb | SettingsSection::Help | SettingsSection::About
    );
    if app.program_has_meter() && !free {
        // (a title's command acts as a row does: none while a program has the meter)
        for g in &mut out {
            g.cmd = None;
        }
        for row in out.iter_mut().flat_map(|g| g.rows.iter_mut()) {
            let leads = matches!(row.kind.action(), Some(Action::SettingsOpen(_)));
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
        Some(Sub::Wired) => wired_page(app),
        Some(Sub::Wifi) => wifi_page(app),
        Some(Sub::Remote) => remote_page(app),
        Some(Sub::Programs) => programs_page(app),
        Some(Sub::OlderVersions) => older_versions_page(app),
        Some(Sub::Hardware) => hardware_page(app),
        Some(Sub::CalFunction(f)) => cal_category_page(app, f),
        Some(Sub::CalPower) => power_groups(app),
        Some(Sub::CalFrequency) => cal_frequency_page(app),
        Some(Sub::HelpWiring(t)) => match super::help::of(t) {
            Some(h) => help_page(h),
            None => vec![Group {
                title: None,
                report: None,
                cmd: None,
                rows: vec![Row::new("Wiring", Kind::Wiring(t.wiring()))],
            }],
        },
        Some(Sub::CalRange(r)) => cal_range_page(app, r),
        Some(Sub::UserSensors) => user_sensors_page(app),
        Some(Sub::UserSensor(id)) => user_sensor_page(app, id),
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
            SettingsSection::Help => help(),
            SettingsSection::About => about(app),
        },
    }
}

/// A limit in the unit of the readings it judges, a user's sensor's own among them.
fn limit_text(app: &App, v: f64) -> String {
    match app.user_reading() {
        Some(s) => format!("{} {}", crate::keyboard::si_number(v), s.unit),
        None => crate::keyboard::si_text(v, crate::keyboard::limit_units(app)),
    }
}

/// The limit test's rows, in Settings > Measurement (with a line of explanation each: `notes`) and on the Limits tab:
/// the test and its limits, then its sound - on PASS, on FAIL, the steady time (three presets, or one typed: the
/// fourth button shows it), the notes' length. Nothing to choose while the test is off or the beeper is; the steady
/// time and the length neither while nothing sounds.
pub fn limit_rows(app: &App, notes: bool) -> (Vec<Row>, Vec<Row>) {
    use super::limit_sound::{FailSound, NoteLength, PassSound, STEADY_MS};
    let note = |r: Row, t: &str| if notes { r.note(t) } else { r };
    let (off, ls) = (!app.meter.limits().on, &app.limit.sound);
    let mute = off || !app.beeper;
    let silent = mute || ls.silent();
    // (in Settings the switch is under the group "Limit test", so it says what it does)
    let test = vec![
        note(
            switch(if notes { "Test the reading" } else { "Limit test" }, app.meter.limits().on, Action::LimitToggle),
            "PASS when the reading as shown lies within the limits, both included",
        ),
        typed("Low limit", limit_text(app, app.meter.limits().lo), KbTarget::LimitLo).off(off),
        typed("High limit", limit_text(app, app.meter.limits().hi), KbTarget::LimitHi).off(off),
    ];
    let pass = PassSound::ALL.iter().map(|p| (p.name().to_string(), Action::LimitPass(*p))).collect();
    let fail = FailSound::ALL.iter().map(|f| (f.name().to_string(), Action::LimitFail(*f))).collect();
    let length = NoteLength::ALL.iter().map(|l| (l.name().to_string(), Action::LimitLength(*l))).collect();
    // (the steady time: a preset lit, or the typed one on the fourth button)
    let preset = STEADY_MS.iter().position(|ms| *ms == ls.steady_ms);
    let mut steady: Vec<(String, Action)> = STEADY_MS
        .iter()
        .map(|ms| (format!("{} s", crate::keyboard::si_number(f64::from(*ms) / 1000.0)), Action::LimitSteady(*ms)))
        .collect();
    let typed_one = if preset.is_some() {
        "Custom".to_string()
    } else {
        format!("{} s", crate::keyboard::si_number(f64::from(ls.steady_ms) / 1000.0))
    };
    steady.push((typed_one, Action::KbOpen(KbTarget::LimitSteady)));
    let sound = vec![
        note(
            choice("On PASS", pass, PassSound::ALL.iter().position(|p| *p == ls.pass)).off(mute),
            if off {
                "The limit test is off (Measurement)"
            } else if app.beeper {
                "Two rising notes once PASS has held"
            } else {
                "The beeper is off"
            },
        ),
        note(
            choice("On FAIL", fail, FailSound::ALL.iter().position(|f| *f == ls.fail)).off(mute),
            "A low note once FAIL has held; Repeat: every 2 s",
        ),
        note(
            choice("Steady for", steady, Some(preset.unwrap_or(STEADY_MS.len()))).off(silent),
            "How long a verdict holds before it sounds",
        ),
        choice("Length", length, NoteLength::ALL.iter().position(|l| *l == ls.length)).off(silent),
    ];
    (test, sound)
}

fn measurement(app: &App) -> Vec<Group> {
    let s = app.meter.settings();
    // (the limit test's sound is under Sound)
    let (limit_test, _) = limit_rows(app, true);
    let mut out = vec![
        Group::titled(
            "Reading",
            vec![drop("Filter", super::filter_name(&app.meter.filter()), Action::FilterDropdown, ListKind::Filter)
                .note("Smooths the reading")],
        ),
        Group::titled("DC volts", dc_volts(app)),
        Group::titled(
            "Continuity",
            vec![typed(
                "Beeps below",
                crate::keyboard::si_text(app.meter.continuity(), crate::keyboard::THRESHOLD_UNITS),
                KbTarget::ContThreshold,
            )],
        ),
        Group::titled("Limit test", limit_test),
        Group::titled(
            "dB and dBm",
            vec![
                typed(
                    "dB reference",
                    crate::keyboard::si_text(app.meter.db_ref(), crate::keyboard::DBM_UNITS),
                    KbTarget::DbRef,
                )
                .note("dB shows the reading in dBm less this"),
                typed(
                    "Reference resistance",
                    crate::keyboard::si_text(app.meter.dbm_ohm(), crate::keyboard::OHM_UNITS),
                    KbTarget::DbmOhm,
                )
                .note("dBm and dB take the power in it"),
            ],
        ),
        Group::titled("Temperature", temperature_rows(app)),
        Group::titled(
            "Warm-up",
            vec![switch("Temperature checks after warm-up", app.warmup.checks, Action::WarmupChecksToggle).note(
                if app.warmup.checks {
                    "Every 5 minutes, a short pause in the readings"
                } else {
                    "Only after a function change"
                },
            )],
        ),
    ];
    // the user's sensors, a tile to their page; a second measurement where the front end has one: a tile with what
    // it measures
    let n = app.usens.list.len();
    let kept = match n {
        0 => "None yet".to_string(),
        1 => "1 sensor".to_string(),
        n => format!("{n} sensors"),
    };
    let usens = Action::SettingsOpen(Page::sub(Sub::UserSensors));
    let mut links = vec![
        Row::new("User sensors", Kind::Link { value: kept, action: usens }).note("Curves of your own, to any unit")
    ];
    if app.has_second() {
        let on = app.second.as_ref().map_or("Off".to_string(), |s| s.meter.settings().function.name().to_string());
        links.push(
            Row::new("2nd measurement", Kind::Link { value: on, action: Action::Screen(super::Screen::Second) })
                .note("a second function on its own tab"),
        );
    }
    out.push(Group { title: None, report: None, cmd: None, rows: links });
    // what only an expert changes, last
    out.push(Group::titled(
        "Advanced",
        vec![
            switch("AD1 chop", s.chop, Action::ChopToggle).note("The converter cancels its own offset"),
            cfg_ver_row(app),
            fuses_row(),
        ],
    ));
    out
}

/// Measurement > DC volts: the input impedance of the 100 mV and 1 V ranges, and the board's configuration version.
fn dc_volts(app: &App) -> Vec<Row> {
    use opendm858_dmm::InputZ;
    let s = app.meter.settings();
    let zs = InputZ::ALL.iter().map(|z| (z.name().to_string(), Action::InputZSet(*z))).collect();
    let z_at = InputZ::ALL.iter().position(|z| *z == s.input_z);
    vec![choice("Input impedance", zs, z_at).note("100 mV and 1 V; 10 V and up are 11.2 M\u{3a9}")]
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

/// Measurement > Current fuses: what the two fuses in the current's path are for. The ranges of current and power end
/// there.
fn fuses_row() -> Row {
    let ten = opendm858_hal::dm858::model::ten_amps();
    let options = vec![("3 A".to_string(), Action::Fuses(false)), ("10 A".to_string(), Action::Fuses(true))];
    choice("Current fuses", options, Some(usize::from(ten)))
        .note(format!("Current and power end at {}", if ten { "10 A" } else { "3 A" }))
}

/// The idle times the screen dims after, in minutes (0: never).
pub const DIM_AFTER: [u16; 4] = [0, 1, 5, 15];

fn display(app: &App) -> Vec<Group> {
    let dim = DIM_AFTER
        .iter()
        .map(|&m| (if m == 0 { "Off".to_string() } else { format!("{m} min") }, Action::DimAfter(m)))
        .collect();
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
    let beeper = if app.beeper {
        beeper.note("Continuity, the diode and the limit test")
    } else {
        beeper.note("Off: nothing sounds")
    };
    // the tones, the stock's 2 kHz among them; a tone picked beeps once in it
    let tones = super::BEEPER_TONES
        .iter()
        .map(|&hz| (format!("{} kHz", crate::keyboard::si_number(f64::from(hz) / 1000.0)), Action::BeeperTone(hz)))
        .collect();
    let at = super::BEEPER_TONES.iter().position(|&hz| hz == app.beeper_hz);
    let tone = choice("Tone", tones, at).note("2 kHz is the stock's");
    // (the beeper's card needs no title over its own switch; the limit test's sound under it)
    let (_, limit_sound) = limit_rows(app, true);
    vec![
        Group { title: None, report: None, cmd: None, rows: vec![beeper, tone] },
        Group::titled("Limit test", limit_sound),
    ]
}

/// The wire's address where it has one: a cable in and a lease or a static address on it.
fn lan_ip(app: &App) -> Option<String> {
    let lan = &app.network.lan;
    (lan.up && !lan.ip.is_empty()).then(|| lan.ip.clone())
}

/// Whether a cable is in the wire's socket: its carrier where the wire is known, else whether the link is up.
fn cable_in(app: &App) -> bool {
    app.network.wire.as_ref().map_or(app.network.lan.up, |w| w.carrier)
}

/// Network: a line while the meter is on no network, then a tile per way it is reached - the wire, Wi-Fi, a browser or
/// SSH, programs - each with how it stands, to a page of its own.
fn network(app: &App) -> Vec<Group> {
    let (net, lan_ip, wlan) = (&app.network.config, lan_ip(app), app.network.wifi_link());
    let mut out = Vec::new();
    if lan_ip.is_none() && wlan.is_none() {
        out.push(Group::report(Severity::Warn, "Not connected: plug in a cable, or join a Wi-Fi network"));
    }
    let wired = match lan_ip {
        Some(ip) => format!("{ip}, {}", net.mode.name()),
        None if cable_in(app) => "No address yet".to_string(),
        None => "No cable".to_string(),
    };
    // (joined: the chosen network is the one the stick is on - a network picked and not applied yet is not)
    let wifi = if !net.wifi_on {
        "Off".to_string()
    } else if net.wifi_ssid.is_empty() {
        "On, no network chosen".to_string()
    } else if wlan.is_some() && app.network.config == app.network.applied {
        format!("{}, signal {} of 3", net.wifi_ssid, app.wifi_bars())
    } else {
        format!("{}, not joined", net.wifi_ssid)
    };
    let watching =
        if app.remote_access.viewers > 0 { format!(", {} watching", app.remote_access.viewers) } else { String::new() };
    let remote = format!("{}{watching}", if app.remote_access.control { "Control allowed" } else { "Watching only" });
    let programs = if app.programs.on { format!("On, {}", app.programs.language.name()) } else { "Off".to_string() };
    let socket =
        if app.network.wire.as_ref().is_some_and(|w| w.usb) { "a USB adapter" } else { "the meter\u{2019}s socket" };
    out.push(Group {
        title: None,
        report: None,
        cmd: None,
        rows: vec![
            link_tile("Wired", socket, wired, Sub::Wired),
            link_tile("Wi-Fi", "a USB Wi-Fi stick", wifi, Sub::Wifi),
            link_tile("Remote access", "a browser, SSH", remote, Sub::Remote),
            link_tile("Programs", "SCPI for VISA tools", programs, Sub::Programs),
        ],
    });
    out
}

/// The wire: how it gets its address, and the addresses - typed under Static; under DHCP what the lease gave, where
/// it is known (without a lease, a line: asking, or asking once a cable is in) - then the cable and the MAC address.
fn wired_page(app: &App) -> Vec<Group> {
    let (net, lan_ip) = (&app.network.config, lan_ip(app));
    let dhcp = net.mode == NetMode::Dhcp;
    let wire = app.network.wire.clone().unwrap_or_default();
    let addr = |name: &str, value: &str, held: String, target: KbTarget| {
        if dhcp {
            fact(name, or_none(&held))
        } else {
            typed(name, value, target)
        }
    };
    let modes =
        [NetMode::Dhcp, NetMode::Static].iter().map(|m| (m.name().to_string(), Action::NetModeSet(*m))).collect();
    let mut first = vec![choice("Addressing", modes, Some(dhcp as usize ^ 1))];
    let mut out = Vec::new();
    if dhcp && lan_ip.is_none() {
        out.push(Group { title: None, report: None, cmd: None, rows: first });
        let report = if cable_in(app) {
            "Asking the network for an address"
        } else {
            "No cable: the meter asks for an address once one is plugged in"
        };
        out.push(Group::report(Severity::Info, report));
    } else {
        first.extend([
            addr("Address", &net.ip, lan_ip.clone().unwrap_or_default(), KbTarget::Ip),
            addr("Subnet mask", &net.mask, wire.mask.clone(), KbTarget::Mask),
            addr("Gateway", &net.gw, wire.gateway.clone(), KbTarget::Gw),
            addr("DNS server", &net.dns, wire.dns.clone(), KbTarget::Dns),
        ]);
        out.push(Group { title: None, report: None, cmd: None, rows: first });
    }
    let cable = match &app.network.wire {
        Some(w) if w.carrier => {
            if w.usb {
                "In the USB adapter"
            } else {
                "In the meter\u{2019}s socket"
            }
        }
        Some(_) => "Not plugged in",
        None if app.network.lan.up => "In the meter\u{2019}s socket",
        None => "Not plugged in",
    };
    out.push(Group {
        title: None,
        report: None,
        cmd: None,
        rows: vec![fact("Cable", cable), fact("MAC address", or_none(&wire.mac))],
    });
    out
}

/// Wi-Fi: on or off; then the networks in range, a tile each (its lock where it asks for a password, its signal; the
/// chosen one tinted), LOOK AGAIN and one typed by hand; then the chosen network - its password, its address and
/// signal once joined, FORGET.
fn wifi_page(app: &App) -> Vec<Group> {
    let net = &app.network.config;
    let mut out = Vec::new();
    if app.network.wlan.is_none() {
        out.push(Group::report(Severity::Warn, "No Wi-Fi stick: put one into a USB port"));
    }
    let note = if net.wifi_on { "Through a USB Wi-Fi stick" } else { "Off: the stick is not used" };
    out.push(Group {
        title: None,
        report: None,
        cmd: None,
        rows: vec![switch("Wi-Fi", net.wifi_on, Action::WifiToggle).note(note)],
    });
    if !net.wifi_on {
        return out;
    }
    let joined = app.network.wifi_link().is_some() && app.network.config == app.network.applied;
    let picks: Vec<Row> = app
        .network
        .wifi_networks
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let on = net.wifi_ssid == w.ssid;
            let value = match (on, joined) {
                (true, true) => "Joined",
                (true, false) => "Chosen",
                _ => "",
            };
            let kind = Kind::Pick {
                on,
                lock: w.secured,
                signal: w.dbm.map(super::bars),
                value: value.into(),
                action: Action::WifiSsidSet(i),
                glyph: Glyph::None,
                leads: false,
            };
            Row::new(&w.ssid, kind)
        })
        .collect();
    match picks.len() {
        0 => out.push(Group::report(Severity::Info, "No networks in range")),
        1 => out.push(Group::titled("1 network in range", picks)),
        n => out.push(Group::titled(&format!("{n} networks in range"), picks)),
    }
    // (without a stick there is nothing to look with; a name typed for later still is)
    let mut other = typed_hint("Another network", "", "type its name", KbTarget::WifiSsid);
    if let Kind::Typed { wide, .. } = &mut other.kind {
        *wide = true;
    }
    let scan = command("Look again", "SCAN", Action::WifiScan).label("Scan").off(app.network.wlan.is_none());
    out.push(Group { title: None, report: None, cmd: None, rows: vec![scan, other] });
    if !net.wifi_ssid.is_empty() {
        // a saved password as dots, as many whatever its length
        let password = if net.wifi_psk.is_empty() { String::new() } else { "\u{2022}".repeat(8) };
        let mut rows = vec![typed_hint("Password", password, "none", KbTarget::WifiPsk)];
        match app.network.wifi_link().filter(|_| joined) {
            Some(w) => {
                rows.push(fact("Address", w.ip.clone()));
                rows.push(fact("Signal", format!("{} of 3", app.wifi_bars())));
            }
            None => rows.push(fact("State", "Not joined")),
        }
        rows.push(armed("Forget this network", "FORGET", Action::WifiForget, app.is_armed(super::Armed::Forget)));
        out.push(Group::titled(&net.wifi_ssid, rows));
    }
    out
}

/// Remote access: control from a browser (watching is always allowed), SSH, who watches, and the meter's name on the
/// network.
fn remote_page(app: &App) -> Vec<Group> {
    let viewers = app.remote_access.watching();
    let rows = vec![
        switch("Remote control", app.remote_access.control, Action::RemoteToggle)
            .note("A browser may work the meter; watching is always allowed"),
        switch("SSH", app.network.config.ssh_enabled, Action::NetSshToggle),
        fact("Viewers", viewers),
        // (the name the user gives the meter; blank: its own, shown dim)
        typed_hint(
            "Name on the network",
            app.network.host_name_set.clone(),
            &super::auto_host_name(),
            KbTarget::HostName,
        )
        .note("What routers and browsers call it; blank: its model and serial number"),
    ];
    vec![Group { title: None, report: None, cmd: None, rows }]
}

/// Programs over SCPI: VISA tools find the meter (by name too) and open it at its address.
fn programs_page(app: &App) -> Vec<Group> {
    let ip = lan_ip(app).or_else(|| app.network.wifi_link().map(|w| w.ip.clone())).filter(|_| app.programs.on);
    let rows = vec![
        switch("Remote programs", app.programs.on, Action::ScpiToggle)
            .note("VISA tools may control the meter: SCPI over VXI-11 and port 5025"),
        drop("Commands", app.programs.language.name(), Action::ScpiLanguageDropdown, ListKind::ScpiLanguage)
            .off(!app.programs.on),
        fact("VISA address", ip.as_ref().map_or("No network".to_string(), |ip| format!("TCPIP::{ip}::INSTR"))),
        fact("Socket", ip.as_ref().map_or("No network".to_string(), |ip| format!("TCPIP::{ip}::5025::SOCKET"))),
        fact("Connected", if app.programs.on { app.programs_text() } else { "Off".to_string() }),
        switch("Announce by name", app.programs.mdns.on, Action::MdnsToggle)
            .note(format!("VISA tools and browsers find it as \u{201c}{}\u{201d} (mDNS)", app.service_name())),
    ];
    vec![Group { title: None, report: None, cmd: None, rows }]
}

fn date_time(app: &App) -> Vec<Group> {
    let set = app.clock_is_set();
    let now = app.local();
    let mut out = Vec::new();
    if !set {
        out.push(Group::report(Severity::Warn, "The clock is not set: it lost its time"));
    }
    // (each opens its picker: a month's calendar, a clock's dial - `pickers`)
    let picked = |value: String, action: Action| Kind::Typed { value, hint: "not set".into(), action, wide: false };
    let date = Row::new("Date", picked(if set { now.date() } else { String::new() }, Action::DatePickOpen));
    let date = if set { date.note(now.long_date()) } else { date };
    out.push(Group::titled(
        "Clock",
        vec![
            date,
            Row::new("Time", picked(if set { now.hour_minute() } else { String::new() }, Action::TimePickOpen)),
            typed("Offset from UTC", super::clock::offset_text(app.utc_offset_min), KbTarget::UtcOffset),
        ],
    ));
    out.push(Group::titled(
        "Network time",
        vec![fact("State", app.sys.time_sync()), fact("Server", app.sys.time_server())],
    ));
    out
}

/// A value on its range's page, in the range's unit (the one its full scale is written in): `+100 mV` where the
/// function reads both ways, `0 mV`, `130 mV`, `1 k\u{3a9}`.
pub(crate) fn cal_ref_text(at: CalRange, v: f64) -> String {
    let (unit, factor) = crate::keyboard::si_unit(at.file_fs(), crate::keyboard::units_of(at.function.unit()));
    let t = format!("{} {unit}", crate::keyboard::si_number(v / factor));
    if at.two_way() && v > 0.0 {
        format!("+{t}")
    } else {
        t
    }
}

/// A measured value on its range's page, in the range's unit a digit past the display's five and a half (seven figures
/// at full scale): `+0.999987 V` on 1 V, `+130.0021 mV` on 100 mV (a typed value: [`cal_ref_text`]).
pub(crate) fn cal_measured_text(at: CalRange, v: f64) -> String {
    let (unit, factor) = crate::keyboard::si_unit(at.file_fs(), crate::keyboard::units_of(at.function.unit()));
    let whole = ((at.file_fs() / factor).abs().log10().floor() as i32 + 1).max(1);
    let places = (7 - whole).max(0) as usize;
    let t = format!("{:.*} {unit}", places, v / factor);
    if at.two_way() && v > 0.0 {
        format!("+{t}")
    } else {
        t.replacen('-', "\u{2212}", 1)
    }
}

/// A count: `5.867.719`, its thousands apart by points.
pub(crate) fn count_text(c: f64) -> String {
    let n = c.round() as i64;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(d);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// A sentence's first letter in lower case, to follow another in one line: `Taken 19 Dec` -> `taken 19 Dec`.
fn lower_word(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_lowercase().chain(c).collect())
}

/// A date and time as every screen says it, on the meter's local time: `19 Dec, 14:05` (the year only when it is not
/// this one).
fn cal_when_text(app: &App, when: u64) -> String {
    super::clock::Civil::local(when as i64, app.utc_offset_min).day_text(app.local().year, true)
}

/// A day, as every screen says it: `19 Dec` (the year only when it is not this one).
fn cal_day_text(app: &App, when: u64, _year: bool) -> String {
    super::clock::Civil::local(when as i64, app.utc_offset_min).day_text(app.local().year, false)
}

/// The calibration in a few words, for About: the values on the user's measurements, or the factory's.
fn cal_summary(app: &App) -> String {
    let n: usize = CalRange::all().iter().map(|&at| app.cal.yours(at)).sum();
    if n > 0 {
        format!("Yours on {n} value{}", if n == 1 { "" } else { "s" })
    } else {
        "Factory".into()
    }
}

/// What Check now found, in words: the release itself is the row above it.
fn check_note(o: &super::ota::Ota) -> String {
    let s = o.status();
    if o.release().is_some() && s.ends_with("available") {
        return "Checked: a newer version is on offer".into();
    }
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// A reference's uncertainty as a measurement's line says it: `0.002 % + 3 µV`.
fn cal_unc_text(at: CalRange, u: Option<(f64, f64)>) -> String {
    u.map_or("Not given".to_string(), |(pct, floor)| {
        format!(
            "{} % + {}",
            crate::keyboard::si_number(pct),
            crate::keyboard::si_text(floor, crate::keyboard::units_of(at.function.unit()))
        )
    })
}

/// A link tile: its name, its note beside it, what it holds, the page it opens.
fn link_tile(name: &str, note: &str, value: impl Into<String>, sub: Sub) -> Row {
    Row::new(name, Kind::Link { value: value.into(), action: Action::SettingsOpen(Page::sub(sub)) }).note(note)
}

/// A row that leads to a page of its own: a button across the card, its name and the line under it.
fn link(sub: Sub) -> Kind {
    Kind::Pick {
        on: false,
        lock: false,
        signal: None,
        value: String::new(),
        action: Action::SettingsOpen(Page::sub(sub)),
        glyph: Glyph::None,
        leads: true,
    }
}

/// Measurement > User sensors: NEW first, then a tile each, the one in use saying so.
fn user_sensors_page(app: &App) -> Vec<Group> {
    let n = app.usens.list.len();
    let kept = match n {
        0 => "None kept yet".to_string(),
        1 => "1 sensor kept".to_string(),
        n => format!("{n} sensors kept"),
    };
    let new = command("A new sensor", "NEW", Action::UserSensorNew).note(kept);
    let mut out = vec![Group { title: None, report: None, cmd: None, rows: vec![new] }];
    if n > 0 {
        let rows = app
            .usens
            .list
            .iter()
            .map(|s| {
                let value = if app.usens.in_use == Some(s.id) { "In use" } else { "" };
                let open = Action::SettingsOpen(Page::sub(Sub::UserSensor(s.id)));
                Row::new(&s.name, Kind::Link { value: value.into(), action: open }).note(s.summary())
            })
            .collect();
        out.push(Group { title: None, report: None, cmd: None, rows });
    }
    out
}

/// A user's sensor's page: what it is (its name, what it reads, its unit, DELETE), its curve (drawn, how it runs
/// between the points, a fit's degree, past the points), its points - ADD on their title's line, a tile each.
fn user_sensor_page(app: &App, id: u32) -> Vec<Group> {
    use super::usens::{in_text, input_name, Made};
    let Some(s) = app.usens.get(id) else {
        return vec![Group::report(Severity::Info, "This sensor was deleted")];
    };
    let sensor = vec![
        typed("Name", &s.name, KbTarget::UsName(id)),
        drop("Reads", input_name(s.input), Action::UserSensorInputDropdown(id), ListKind::UserInput(id))
            .note("Its signal on the input, as that function measures it"),
        typed("Unit", &s.unit, KbTarget::UsUnit(id)).note("Shown after the number"),
        armed("Delete this sensor", "DELETE", Action::UserSensorDelete(id), app.is_armed(super::Armed::UsDelete(id))),
    ];
    let degree = s.fit_degree();
    let shapes = vec![
        ("Lines".to_string(), Action::UserSensorFit(id, false)),
        ("Fit".to_string(), Action::UserSensorFit(id, true)),
    ];
    let between = choice("Between the points", shapes, Some(usize::from(s.fit))).note(if s.fit {
        let miss = s.curve().map_or(f64::NAN, |c| c.worst_miss());
        format!("Least squares: misses the points by up to {}", s.out_text(miss))
    } else {
        "Straight from point to point, through each".to_string()
    });
    let mut curve = vec![Row::new("Curve", Kind::UsCurve(id)), between];
    if s.fit {
        let n = s.points.len().saturating_sub(1).clamp(1, 3) as u8;
        let options = (1..=n).map(|d| (d.to_string(), Action::UserSensorDegree(id, d))).collect();
        let note = match degree {
            1 => "A straight line",
            2 => "A gentle curve",
            _ => "A curve that may bend twice",
        };
        curve.push(choice("Degree", options, Some(usize::from(degree) - 1)).note(note));
    }
    curve.push(
        fact("Past the points", if s.fit { "The fit carries on" } else { "The end lines carry on" })
            .note("Readings there are marked extrapolated"),
    );
    let this_year = app.local().year;
    let points = s
        .points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let day = super::clock::Civil::local(p.when, app.utc_offset_min).day_text(this_year, false);
            let note = match p.made {
                Made::Measured { sd } => format!("Measured {day}, \u{b1} {}", in_text(s.input, sd, 2)),
                Made::Typed => format!("Typed {day}"),
            };
            let open = Action::UserPointOpen(id, Some(i));
            Row::new(&s.in_fmt(p.x, 0), Kind::Link { value: s.out_text(p.y), action: open })
                .note(note)
                .label(&format!("Point {}", i + 1))
        })
        .collect();
    vec![
        Group::titled("Sensor", sensor),
        Group::titled("Curve", curve),
        Group::titled_cmd("Points", "ADD", Action::UserPointOpen(id, None), points),
    ]
}

/// Help's own page on current or on power (app::help): the drawings with their captions and the idea, the warning,
/// the steps, the limits and the fuse, the meter's own drop, and for current the way round opening the circuit.
fn help_page(h: super::help::Help) -> Vec<Group> {
    let limit = |(name, value, note): (String, String, String)| fact(&name, value).note(note);
    let untitled = |rows: Vec<Row>| Group { title: None, report: None, cmd: None, rows };
    let mut groups = vec![
        untitled(vec![Row::new("Drawings", Kind::Figures(h.figures))]),
        untitled(vec![Row::new("Warning", Kind::Warn(h.warn))]),
        Group::titled("Step by step", vec![Row::new("Steps", Kind::Steps(h.steps))]),
        Group::titled("Limits and the fuse", h.limits.into_iter().map(limit).collect()),
        Group::titled(
            "The meter\u{2019}s own drop",
            std::iter::once(Row::new("Drop", Kind::Prose(h.drop)))
                .chain(h.drops.into_iter().map(|(name, value)| fact(&name, value)))
                .collect(),
        ),
    ];
    if let Some(w) = h.without {
        groups.push(Group::titled("Without opening the circuit", vec![Row::new("Without", Kind::Prose(w))]));
    }
    groups
}

/// Help: how to wire each function, a row to its page with the posts it takes.
fn help() -> Vec<Group> {
    let rows = super::wiring::Topic::ALL
        .into_iter()
        .map(|t| Row::new(t.name(), link(Sub::HelpWiring(t))).note(t.posts()))
        .collect();
    vec![Group::titled("Connections", rows)]
}

/// Calibration: the one calibration every function reads by.
/// - A line on what the meter reads by: the values on the user's measurements, the ranges they are in, the newest of
///   them, the values inactive - or the factory's everywhere.
/// - A tile to each part of it: a function's ranges (resistance's two together) - its span, and how many of its ranges
///   are the user's - frequency's crystal, power's steps.
/// - The export to the stick.
fn calibration(app: &App) -> Vec<Group> {
    let c = &app.cal;
    let ranges = CalRange::all();
    let (mut values, mut yours_in, mut inactive, mut newest) = (0, 0, 0, None::<u64>);
    for &at in &ranges {
        let n = c.yours(at);
        values += n;
        yours_in += usize::from(n > 0);
        inactive += c.inactive(at);
        newest = newest.max(c.newest(at));
    }
    let pl = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let line = if values > 0 {
        let when = newest.map_or(String::new(), |t| format!(", newest {}", cal_day_text(app, t, true)));
        let off = if inactive > 0 { format!("; {inactive} inactive") } else { String::new() };
        format!("Yours on {} in {}{when}{off}", pl(values, "value"), pl(yours_in, "range"))
    } else if inactive > 0 {
        format!("The factory\u{2019}s calibration; {inactive} inactive")
    } else {
        "Every range reads by the factory\u{2019}s calibration".to_string()
    };
    let mut rows: Vec<Row> = CATEGORIES
        .into_iter()
        .filter_map(|f| {
            let of: Vec<CalRange> = ranges.iter().copied().filter(|r| category(r.function) == f).collect();
            let (first, last) = (of.first()?, of.last()?);
            let span = if of.len() == 1 { first.label() } else { format!("{} to {}", first.label(), last.label()) };
            let note = if f == Function::Ohm2 { format!("2-wire and 4-wire, {span}") } else { span };
            let own = of.iter().filter(|r| c.yours(**r) > 0).count();
            let value = if own > 0 { format!("{own} of {} ranges yours", of.len()) } else { "Factory".to_string() };
            Some(link_tile(category_name(f), &note, value, Sub::CalFunction(f)))
        })
        .collect();
    let (ppb, source) = app.cal.in_force.crystal();
    let crystal = format!("{:+.2} ppm, {}", ppb as f64 / 1000.0, super::calibration::crystal_source_word(source));
    rows.push(link_tile("Frequency", "The counter\u{2019}s crystal", crystal, Sub::CalFrequency));
    let power = if c.power_count() > 0 { "Yours" } else { "Nominal" };
    rows.push(link_tile("Power", "Zeros, volts\u{2019} scale, amps\u{2019} reference ratio", power, Sub::CalPower));
    let stick = app.stick();
    let note = match (&stick, &c.exported) {
        (None, _) => "No USB stick".to_string(),
        (Some(_), Some(e)) => format!("Last: {e}"),
        (Some(_), None) => {
            "The factory\u{2019}s files as they are, yours, and every measurement in a table".to_string()
        }
    };
    vec![
        Group::report(Severity::Info, &line),
        Group::titled("Functions", rows),
        Group::titled(
            "Files",
            vec![command("Export to the USB stick", "EXPORT", Action::CalExport).off(stick.is_none()).note(note)],
        ),
    ]
}

/// Frequency's calibration: the counter's crystal, its error against the nominal 4.9152 MHz.
/// - In use: the figure the counter reads by now, and whose it is.
/// - The meter's own: timed against NTP (this run's, or one kept from an earlier run), and the factory's, from its
///   frequency file.
/// - Yours: a figure the user measured, typed in ppm; it goes before the meter's own until BACK TO AUTOMATIC.
fn cal_frequency_page(app: &App) -> Vec<Group> {
    use opendm858_hal::dm858::calibration::{self as hal, CrystalSource};
    // (timed to some tenths of a ppm; the factory's file and a typed figure to a hundredth)
    let ppm = |ppb: i64, source: CrystalSource| {
        let places = if matches!(source, CrystalSource::Timed | CrystalSource::Kept) { 1 } else { 2 };
        format!("{:+.*} ppm", places, ppb as f64 / 1000.0)
    };
    let (ppb, source) = app.cal.in_force.crystal();
    let from = match source {
        CrystalSource::Yours => "yours",
        CrystalSource::Timed => "timed against NTP",
        CrystalSource::Kept => "timed against NTP on an earlier run",
        CrystalSource::Factory => "the factory\u{2019}s",
        CrystalSource::Nominal => "nominal, nothing to go by",
    };
    let in_use = fact("In use", ppm(ppb, source)).note(format!("What the counter reads by: {from}"));
    let (auto, auto_from) = app.cal.in_force.crystal_auto();
    let timed = match auto_from {
        CrystalSource::Timed => {
            fact("Timed against NTP", ppm(auto, auto_from)).note("This run\u{2019}s, timed again every few minutes")
        }
        CrystalSource::Kept => {
            fact("Timed against NTP", ppm(auto, auto_from)).note("An earlier run\u{2019}s, until this one times it")
        }
        _ => fact("Timed against NTP", "Not yet").note("Timed while the network\u{2019}s time holds the clock"),
    };
    let file = hal::factory(hal::FREQ_FILE.0, hal::FREQ_FILE.1)
        .and_then(|(_, p)| std::path::Path::new(&p).file_name().map(|n| n.to_string_lossy().into_owned()));
    let factory = match (hal::factory_crystal_ppb(), file) {
        (Some(f), Some(file)) => {
            fact("The factory\u{2019}s", ppm(f, CrystalSource::Factory)).note(format!("From {file}"))
        }
        _ => fact("The factory\u{2019}s", "None").note("No frequency file on this meter"),
    };
    let yours = app.cal.user.crystal.map_or(String::new(), |c| ppm(c.0, CrystalSource::Yours));
    let mine = vec![
        typed_hint("Your figure", yours, "not set", KbTarget::CalCrystal)
            .note("A crystal error you measured, + when fast; it goes before the meter\u{2019}s own"),
        command("Back to automatic", "RESET", Action::CalCrystalClear)
            .off(app.cal.user.crystal.is_none())
            .note("Your figure goes: the counter reads by the meter\u{2019}s own"),
    ];
    vec![
        Group { title: None, report: None, cmd: None, rows: vec![in_use] },
        Group::titled("The meter\u{2019}s own", vec![timed, factory]),
        Group::titled("Yours", mine),
    ]
}

/// A category's page: its ranges, a tile each to the range's page with what of it is the user's - how many of its
/// values and the newest measurement's day - resistance's 2-wire and 4-wire each under its title.
fn cal_category_page(app: &App, f: Function) -> Vec<Group> {
    let c = &app.cal;
    let ranges = CalRange::all();
    category_functions(f)
        .iter()
        .filter_map(|&g| {
            let rows: Vec<Row> = ranges
                .iter()
                .filter(|r| r.function == g)
                .map(|&r| {
                    let value = match (c.yours(r), r.factory().is_some()) {
                        (0, false) => "No file".to_string(),
                        (0, true) => "Factory".to_string(),
                        (n, _) => {
                            let when = c
                                .newest(r)
                                .map_or(String::new(), |t| format!(", newest {}", cal_day_text(app, t, false)));
                            format!("{n} of yours{when}")
                        }
                    };
                    Row::new(
                        &r.label(),
                        Kind::Link { value, action: Action::SettingsOpen(Page::sub(Sub::CalRange(r))) },
                    )
                    .label(&r.title())
                })
                .collect();
            let title = match g {
                Function::Ohm2 => Some("2-wire".to_string()),
                Function::Ohm4 => Some("4-wire".to_string()),
                _ => None,
            };
            (!rows.is_empty()).then_some(Group { title, report: None, cmd: None, rows })
        })
        .collect()
}

/// A range's page.
/// - The range as a scale, its points where they stand (the factory's, the inactive, the user's, the places nobody has
///   measured), what reads it under it.
/// - A card per value, the largest first: its header - the value, its lines' columns' names, "+" (a new measurement) -
///   then its choice list: the user's measurements, the newest first (when, the reference's exact value, its
///   uncertainty, the count and the readings' spread; a menu: edit, delete), the factory's point (its file and count),
///   and Inactive (the range reads between its neighbours). A tap makes one the value's. A value nobody has measured
///   has Inactive alone, chosen.
/// - ADD: a value of the user's own; back to the factory's for the whole range.
fn cal_range_page(app: &App, at: CalRange) -> Vec<Group> {
    use opendm858_hal::dm858::calibration::{Choice, How};
    let Some((factory, path)) = at.factory() else {
        return vec![Group::report(Severity::Warn, "No calibration file for this range: it reads on a nominal scale")];
    };
    let file = std::path::Path::new(&path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned());
    let (yours, inactive) = (app.cal.yours(at), app.cal.inactive(at));
    let mut reads = format!("{} factory points from {file}", factory.len());
    if inactive > 0 {
        reads.push_str(&format!(", {inactive} inactive"));
    }
    if yours > 0 {
        reads.push_str(&format!("; {yours} {} yours", if yours == 1 { "value uses" } else { "values use" }));
    }
    let units = crate::keyboard::units_of(at.function.unit());
    let end = crate::keyboard::si_text(1.3 * at.end(), units);
    let (low, high) = if at.two_way() { (format!("\u{2212}{end}"), format!("+{end}")) } else { ("0".to_string(), end) };
    let scale =
        Row::new("", Kind::Scale { low, mid: if at.two_way() { "0".into() } else { String::new() }, high }).note(reads);
    let mut out = vec![Group { title: None, report: None, cmd: None, rows: vec![scale] }];
    let menu_open = |m: MeasRef| app.list_open(ListKind::CalMeas(m));
    for v in app.cal.values(at) {
        let value = ValueRef { at, value: v.key };
        let place = matches!(v.key, ValueKey::Place(_));
        let name = cal_ref_text(at, v.nominal);
        let mut rows =
            vec![Row::new(&name, Kind::CalHead { columns: !place, add: Action::CalNew(value) })
                .label(&format!("{name} +"))];
        // (a script presses a line by its value and what it is - a measurement by its number, its date being the
        // clock's)
        let item =
            |title: &str, sel: bool, cols: [String; 3], wide: bool, choose: Option<Action>, menu: Option<MeasRef>| {
                let kind = Kind::CalItem {
                    sel,
                    cols,
                    wide,
                    choose,
                    menu: menu.map(Action::CalMenu),
                    menu_open: menu.is_some_and(menu_open),
                };
                let what = menu.map_or(title.to_string(), |m| format!("measurement {}", m.id));
                Row::new(title, kind).label(&format!("{name}: {what}"))
            };
        for m in &v.mine {
            let count = match m.how {
                How::Typed => format!("{} typed", count_text(m.count)),
                How::Measured => format!("{} \u{b1} {}", count_text(m.count), m.spread.round()),
            };
            let cols = [cal_measured_text(at, m.reference), cal_unc_text(at, m.uncertainty), count];
            let r = MeasRef { at, id: m.id };
            rows.push(item(
                &cal_when_text(app, m.when),
                v.choice == Choice::Mine(m.id),
                cols,
                false,
                Some(Action::CalChoose(value, Choice::Mine(m.id))),
                Some(r),
            ));
        }
        if let Some(count) = v.factory {
            let cols = [file.clone(), String::new(), count_text(count)];
            rows.push(item(
                "Factory",
                v.choice == Choice::Factory,
                cols,
                false,
                Some(Action::CalChoose(value, Choice::Factory)),
                None,
            ));
        }
        let why = if place {
            "A point here takes the line past full scale"
        } else {
            "The range reads between its neighbours"
        };
        let choose = (!place).then_some(Action::CalChoose(value, Choice::Inactive));
        rows.push(item(
            "Inactive",
            v.choice == Choice::Inactive,
            [why.to_string(), String::new(), String::new()],
            true,
            choose,
            None,
        ));
        out.push(Group { title: None, report: None, cmd: None, rows });
    }
    out.push(Group {
        title: None,
        report: None,
        cmd: None,
        rows: vec![command("Add a value", "ADD", Action::CalAddValue(at))
            .note("A value of your own on this range, then its first measurement")],
    });
    let mine = yours > 0 || inactive > 0;
    let reset =
        armed("Back to the factory\u{2019}s", "RESET", Action::CalReset(at), app.is_armed(super::Armed::CalReset))
            .off(!mine)
            .note(if mine {
                "Every value reads by the factory\u{2019}s point; yours stay listed".to_string()
            } else {
                "Every value reads by the factory\u{2019}s point".to_string()
            });
    out.push(Group::titled("This range", vec![reset]));
    out
}

/// A value in a function's unit, signed, to a ten-thousandth of the unit it is written in: `+10.0012 V`, `-0.0386 mA`.
pub(crate) fn signed_text(v: f64, function: opendm858_dmm::Function) -> String {
    let (unit, factor) = crate::keyboard::si_unit(v, crate::keyboard::units_of(function.unit()));
    format!("{:+.4} {unit}", v / factor)
}

/// The Calibration section's Power page: a tile per step - what the user's calibration has of it - and RESET under
/// them.
fn power_groups(app: &App) -> Vec<Group> {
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
        link_tile(job.name(), note, value, Sub::Power(job)).label(&job.title())
    };
    let mine = c.power_count();
    let steps = vec![
        page(PowerJob::Zeros, zeros, "Of every current range and of the volts, every lead out"),
        page(PowerJob::Volts, volts.into(), "Against DC volts, 1 V to 40 V on HI and LO"),
        page(PowerJob::Ratio, ratio, "1 A to 10 A, against DC current through A"),
    ];
    let reset = armed("Back to nominal", "RESET", Action::PowerCalReset, app.is_armed(super::Armed::PowerReset))
        .label("Power back to nominal")
        .off(mine == 0)
        .note(if mine == 0 {
            "Power reads on its nominal zeros and scales"
        } else {
            "Forgets power\u{2019}s zeros and scales"
        });
    vec![
        Group { title: None, report: None, cmd: None, rows: steps },
        Group { title: None, report: None, cmd: None, rows: vec![reset] },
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
    use opendm858_hal::dm858::calibration as hal;
    let Some(s) = app.cal.power.as_ref().filter(|s| s.job == job) else {
        return vec![Group::report(Severity::Info, "Nothing measured here: the Calibration section opens this page")];
    };
    let mut out = Vec::new();
    if let Some(why) = &s.refused {
        out.push(Group::report(Severity::Warn, why.clone()));
    }
    out.push(Group {
        title: None,
        report: None,
        cmd: None,
        rows: vec![Row::new("Wiring", Kind::Wiring(super::wiring::power_step(job)))],
    });
    let user = &app.cal.user;
    // what power reads by now: the user's figures, with when each was taken, or the nominal ones
    let taken = |place: u8| user.of(hal::POWER_FILE, place).last().map(|p| (p.point, p.when));
    let when = |t: u64| format!("Taken {}", cal_when_text(app, t));
    let mut now = Vec::new();
    match job {
        PowerJob::Zeros => {
            for range in 0..power_ranges() {
                let per = hal::power_amps_per_count(range as i8, user);
                now.push(match taken(range) {
                    Some((p, t)) => {
                        fact(&power_range_label(range), signed_text(p.count * per, Function::Dci)).note(when(t))
                    }
                    None => fact(&power_range_label(range), "Nominal").note("No zero of yours on this range"),
                });
            }
            let per = hal::power_volts_per_count(0, user);
            now.push(match taken(hal::POWER_VOLTS_ZERO) {
                Some((p, t)) => fact("Volts", signed_text(p.count * per, Function::Dcv)).note(when(t)),
                None => fact("Volts", "Nominal").note("No volts zero of yours"),
            });
            if let Some((p, t)) = taken(hal::POWER_SENSE_ZERO) {
                let note = format!("AD1 on Sense HI with no current; {}", lower_word(&when(t)));
                now.push(fact("Volts at the load", format!("{} counts", count_text(p.count))).note(note));
            }
        }
        PowerJob::Volts => {
            let zero = hal::power_point(user, hal::POWER_VOLTS_ZERO).map_or(0.0, |p| p.count);
            now.push(match taken(hal::POWER_VOLTS_SCALE) {
                Some((p, t)) if p.reference != 0.0 => {
                    fact("Counts a volt", format!("{:.1}", (p.count - zero) / p.reference)).note(when(t))
                }
                _ => fact("Counts a volt", format!("{}", hal::POWER_VOLTS_COUNTS)).note("Nominal: no scale of yours"),
            });
        }
        PowerJob::Ratio => {
            now.push(match hal::power_amps_ratio(user).zip(taken(hal::POWER_AMPS_RATIO)) {
                Some((r, (_, t))) => fact("Reference ratio", format!("{r:.4}")).note(when(t)),
                None => fact("Reference ratio", "3").note("The datasheet\u{2019}s: no ratio of yours"),
            });
        }
    }
    out.push(Group::titled("In use", now));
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
            for &(range, count) in amps {
                let per = hal::power_amps_per_count(range as i8, user);
                let was = hal::power_point(user, range).map_or("None before".to_string(), |p| {
                    format!("Was {}", signed_text(p.count * per, Function::Dci))
                });
                m.push(fact(&power_range_label(range), signed_text(count * per, Function::Dci)).note(was));
            }
            let per = hal::power_volts_per_count(0, user);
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
                fact("Name", if s.name.is_empty() { "No name".into() } else { s.name.clone() }),
                fact("Free", s.room_text()),
                fact("Saved here", "Screenshots and logs, in OpenDM858"),
                Row::new("Files", Kind::Link { value: String::new(), action: Action::FilesOpen })
                    .note("rename, delete, install an update"),
                command("Eject", "EJECT", Action::UsbEject).note(if app.is_logging() {
                    "Stops the log that is running"
                } else {
                    "Then it is safe to remove"
                }),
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
        let (size, released) = (super::bytes_text(r.gel.size), app.released(r));
        this.push(
            command(&format!("Version {}", r.version), "DOWNLOAD", Action::UpdateDownload)
                .note(format!("{size}, released {released}; asks before it installs"))
                .label("Download"),
        );
        this.push(
            Row::new("What\u{2019}s new", Kind::Link { value: String::new(), action: Action::UpdateNotes })
                .note(format!("in {}", r.version))
                .label("What's new"),
        );
    }
    out.push(Group::titled("This meter", this));
    let channels =
        crate::ota::Channel::ALL.iter().map(|c| (c.name().to_string(), Action::UpdateChannelSet(*c))).collect();
    let at = crate::ota::Channel::ALL.iter().position(|c| *c == o.channel);
    out.push(Group::titled(
        "Looking for updates",
        vec![
            choice("Channel", channels, at),
            switch("Check at start", o.at_start, Action::UpdateAtStartToggle),
            command("Check now", "CHECK", Action::UpdateCheck).note(check_note(o)),
        ],
    ));
    out.push(Group::titled(
        "Going back",
        vec![link_tile("Older versions", "a stable version from before this one", "", Sub::OlderVersions)],
    ));
    let stick = app.stick().is_some();
    out.push(Group::titled(
        "From a file",
        // (a tile to the stick's files; without a stick they say so)
        vec![Row::new(
            "From the USB stick",
            Kind::Link { value: if stick { String::new() } else { "No stick".into() }, action: Action::FilesOpen },
        )
        .note("an update file on it")],
    ));
    out
}

/// The stable versions before the one running: a tile each, the newest first, to the popup about it. Until a look has
/// found them the row that looks, which says how that went.
fn older_versions_page(app: &App) -> Vec<Group> {
    let rows = match app.ota.older() {
        None => vec![command("Check now", "CHECK", Action::UpdateCheck).note(check_note(&app.ota))],
        Some(older) if older.is_empty() => {
            vec![Row::new("There is no older stable version", Kind::TextLine { dim: true })]
        }
        Some(older) => older
            .iter()
            .map(|r| {
                let size = super::bytes_text(r.gel.size);
                Row::new(
                    &format!("Version {}", r.version),
                    Kind::Link { value: size, action: Action::UpdateShow(r.version) },
                )
                .note(format!("released {}", app.released(r)))
            })
            .collect(),
    };
    vec![Group { title: None, report: None, cmd: None, rows }]
}

fn system(app: &App) -> Vec<Group> {
    let starts = [("OpenDM858", true), ("Stock", false)]
        .iter()
        .map(|(n, b)| (n.to_string(), Action::BootDefaultSet(*b)))
        .collect();
    vec![
        Group::titled(
            "Start",
            vec![choice("Starts with", starts, Some(usize::from(!app.boot_default)))
                .note("The system the meter starts when it is switched on")],
        ),
        Group::titled(
            "Power",
            vec![
                armed("Restart", "RESTART", Action::PowerRestart, app.is_armed(super::Armed::Restart)),
                armed("Shut down", "SHUT DOWN", Action::PowerDown, app.is_armed(super::Armed::ShutDown))
                    .note("To standby; the power key starts it again"),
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
    let board = match model::hw_ver() {
        "" => String::new(),
        v => format!("{v}, configuration {}", model::cfg_ver()),
    };
    let cal = app.meter.snapshot().config.map(|c| c.cal.0).filter(|id| *id != 0);
    let (accuracy, warn) = app.accuracy_state();
    vec![
        Group::titled(
            "This meter",
            vec![
                fact("Model", model::model().name()),
                fact("Serial number", or_none(model::serial())),
                fact("Board", or_none(&board)),
                // (a simulated meter names no build: its pictures stay the same from commit to commit)
                fact(
                    "Firmware",
                    if app.clock.is_sim() {
                        format!("OpenDM858 {}, simulated", env!("CARGO_PKG_VERSION"))
                    } else {
                        format!("OpenDM858 {}, build {}", env!("CARGO_PKG_VERSION"), env!("OPENDM858_GIT"))
                    },
                ),
                fact("Front end", if app.meter.is_sim() { "Simulated" } else { "The meter\u{2019}s HY3131" }),
                Row::new("Accuracy", Kind::Fact { value: accuracy, warn }),
                // (what the meter reads by: the calibration section's own words, and the factory's file id)
                match cal {
                    Some(id) => Row::new(
                        "Calibration",
                        Kind::Link {
                            value: cal_summary(app),
                            action: Action::SettingsOpen(Page::section(SettingsSection::Calibration)),
                        },
                    )
                    .note(format!("factory id {id:08X}"))
                    .label("The calibration in use"),
                    None => Row::new("Calibration", Kind::Fact { value: "None: a nominal scale".into(), warn: true }),
                },
            ],
        ),
        Group {
            title: None,
            report: None,
            cmd: None,
            rows: vec![link_tile("Hardware", "processor, memory, storage, temperatures", "", Sub::Hardware)],
        },
    ]
}

fn hardware_page(app: &App) -> Vec<Group> {
    let s = &app.sys;
    let inside = app.warmup.judgement.temperature().map_or("Not measured yet".to_string(), |c| {
        let drift = match app.warmup.judgement.drift_c_per_min() {
            Some(d) if d.abs() >= 0.05 => {
                format!(", {} {:.1} \u{b0}C a minute", if d > 0.0 { "rising" } else { "falling" }, d.abs())
            }
            Some(_) => ", steady".into(),
            None => String::new(),
        };
        format!("{c:.1} \u{b0}C{drift}")
    });
    vec![Group {
        title: None,
        report: None,
        cmd: None,
        rows: vec![
            fact("Processor", s.cpu()),
            fact("Processor temperature", s.temp()),
            fact("Memory", s.mem()),
            fact("Storage", s.data()),
            fact("Running", app.running_text()),
            fact("Inside", inside),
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
    let lan = app.network.lan.up && !app.network.lan.ip.is_empty();
    if (!lan && app.network.wifi_link().is_none()) || app.settings_pending() {
        out[SettingsSection::Network.index()] = Some(Severity::Warn);
    }
    out
}

impl App {
    /// Changes to the network wait for APPLY: the bar at the pane's foot says so.
    pub fn settings_pending(&self) -> bool {
        self.network.config != self.network.applied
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
    /// own reason (`App::spec`), or that the specification applies.
    pub fn accuracy_state(&self) -> (String, bool) {
        match self.spec().why {
            "Warming up" => ("Warming up".into(), true),
            "Uncalibrated" => ("No calibration".into(), true),
            _ => ("The 1-year spec applies".into(), false),
        }
    }

    /// The network's settings sent to be applied and kept: on the meter by the network's own thread
    /// (`crate::net::spawn_apply`), which answers in `poll_net`; with the simulated front end nothing on the machine is
    /// touched - the settings are only kept.
    pub(super) fn apply_net(&mut self) {
        self.network.applied = self.network.config.clone();
        self.send_net();
    }

    /// The Wi-Fi network forgotten: its name and password gone, Wi-Fi off, at once - and nothing else applied that is
    /// still waiting for APPLY.
    pub(super) fn forget_wifi(&mut self) {
        for net in [&mut self.network.config, &mut self.network.applied] {
            net.wifi_ssid.clear();
            net.wifi_psk.clear();
            net.wifi_on = false;
        }
        self.send_net();
    }

    fn send_net(&mut self) {
        self.save_state();
        if self.meter.is_sim() {
            self.toast = "Network settings kept: the simulated front end applies nothing".into();
            return;
        }
        // wpa_supplicant, udhcpc and dropbear take seconds: off the UI thread
        self.network.busy = true;
        self.toast = "Applying network settings...".into();
        crate::net::spawn_apply(self.network.applied.clone(), self.network.tx.clone());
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

    /// What the fuses are for by hand, 10 A or 3 A (None: as the model was sold). Where the ranges end changes at once:
    /// a range that is gone leaves the choice to AUTO.
    pub(super) fn set_fuses(&mut self, ten_amps: Option<bool>) {
        use opendm858_hal::dm858::model;
        let before = model::ten_amps();
        model::set_ten_amps(ten_amps);
        if model::ten_amps() != before {
            self.meter.reconfigure();
        }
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
        pages.extend([Sub::Wired, Sub::Wifi, Sub::Remote, Sub::Programs].map(Page::sub));
        pages.extend([Sub::OlderVersions, Sub::Hardware].map(Page::sub));
        pages.extend(CATEGORIES.map(|f| Page::sub(Sub::CalFunction(f))));
        pages.push(Page::sub(Sub::CalPower));
        pages.push(Page::sub(Sub::CalFrequency));
        pages.extend(super::super::wiring::Topic::ALL.map(|t| Page::sub(Sub::HelpWiring(t))));
        pages.extend(CalRange::all().into_iter().map(|at| Page::sub(Sub::CalRange(at))));
        pages.extend(PowerJob::ALL.map(|job| Page::sub(Sub::Power(job))));
        pages
    }

    fn rows(app: &App, page: Page) -> Vec<Row> {
        groups(app, page).into_iter().flat_map(|g| g.rows).collect()
    }

    fn row(app: &App, page: Page, name: &str) -> Row {
        rows(app, page)
            .into_iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("no row {name} on {}", page.word()))
    }

    #[test]
    fn every_page_has_rows_and_a_label_each() {
        let mut app = App::new();
        app.network.pin(Some("192.0.2.10"), Some(("lab-net", "192.0.2.11", Some(-62))));
        app.network.wifi_networks = crate::net::fake_networks();
        for page in all_pages() {
            let rows = rows(&app, page);
            // (the USB stick's section has a report alone while there is no stick)
            assert!(!rows.is_empty() || groups(&app, page).iter().any(|g| g.report.is_some()), "{}", page.word());
            // what a script presses: no two controls of a page by one label
            let mut labels: Vec<String> = Vec::new();
            for r in &rows {
                match &r.kind {
                    Kind::Choice { options, .. } => {
                        labels.extend(options.iter().map(|(o, _)| format!("{}: {o}", r.label)))
                    }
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

    /// The breadcrumb: the section, then every page down - a range under its category, by its full scale alone
    /// (resistance's with 2-wire or 4-wire); each word opens its page.
    #[test]
    fn the_breadcrumb_names_every_level() {
        let at = CalRange::new(Function::Dcv, 0);
        let words = |p: Page| p.crumbs().into_iter().map(|(w, _)| w).collect::<Vec<_>>();
        assert_eq!(words(Page::sub(Sub::CalRange(at))), ["Calibration", "DC volts", "100 mV"]);
        assert_eq!(
            words(Page::sub(Sub::CalRange(CalRange::new(Function::Ohm4, 2)))),
            ["Calibration", "Resistance", "4-wire 10 k\u{3a9}"]
        );
        assert_eq!(words(Page::sub(Sub::CalFrequency)), ["Calibration", "Frequency"]);
        let pages: Vec<Page> = Page::sub(Sub::CalRange(at)).crumbs().into_iter().map(|(_, p)| p).collect();
        assert_eq!(
            pages,
            [
                Page::section(SettingsSection::Calibration),
                Page::sub(Sub::CalFunction(Function::Dcv)),
                Page::sub(Sub::CalRange(at))
            ]
        );
    }

    #[test]
    fn every_setting_there_was_has_its_row_and_its_action() {
        let mut app = App::new();
        app.network.pin(Some("192.0.2.10"), None);
        let measurement = Page::section(SettingsSection::Measurement);
        let display = Page::section(SettingsSection::Display);
        let network = Page::section(SettingsSection::Network);
        let action = |page, name| row(&app, page, name).kind.action();
        assert_eq!(action(measurement, "Filter"), Some(Action::FilterDropdown));
        assert_eq!(action(measurement, "AD1 chop"), Some(Action::ChopToggle));
        assert_eq!(action(measurement, "Temperature checks after warm-up"), Some(Action::WarmupChecksToggle));
        assert_eq!(action(measurement, "Beeps below"), Some(Action::KbOpen(KbTarget::ContThreshold)));
        assert_eq!(action(measurement, "Test the reading"), Some(Action::LimitToggle));
        assert_eq!(action(measurement, "Low limit"), Some(Action::KbOpen(KbTarget::LimitLo)));
        assert_eq!(action(measurement, "High limit"), Some(Action::KbOpen(KbTarget::LimitHi)));
        assert_eq!(action(measurement, "Sensor type"), Some(Action::SensorTypeDropdown));
        assert_eq!(action(display, "Theme"), Some(Action::ThemeDropdown));
        assert_eq!(action(display, "Value font"), Some(Action::ValueFaceDropdown));
        assert_eq!(action(display, "Span"), Some(Action::TrendSpanDropdown));
        assert_eq!(row(&app, display, "Brightness").kind, Kind::Slider);
        assert_eq!(action(Page::section(SettingsSection::Sound), "Beeper"), Some(Action::Beeper));
        // Network: a tile to each of its pages, and on them their settings
        for (tile, sub) in
            [("Wired", Sub::Wired), ("Wi-Fi", Sub::Wifi), ("Remote access", Sub::Remote), ("Programs", Sub::Programs)]
        {
            assert_eq!(action(network, tile), Some(Action::SettingsOpen(Page::sub(sub))));
        }
        let (wifi, remote) = (Page::sub(Sub::Wifi), Page::sub(Sub::Remote));
        assert_eq!(action(wifi, "Wi-Fi"), Some(Action::WifiToggle));
        assert_eq!(action(remote, "Remote control"), Some(Action::RemoteToggle));
        assert_eq!(action(remote, "SSH"), Some(Action::NetSshToggle));
        assert_eq!(action(remote, "Name on the network"), Some(Action::KbOpen(KbTarget::HostName)));
        assert_eq!(action(Page::sub(Sub::Programs), "Remote programs"), Some(Action::ScpiToggle));
        let date_time = Page::section(SettingsSection::DateTime);
        assert_eq!(action(date_time, "Date"), Some(Action::DatePickOpen));
        assert_eq!(action(date_time, "Time"), Some(Action::TimePickOpen));
        assert_eq!(action(date_time, "Offset from UTC"), Some(Action::KbOpen(KbTarget::UtcOffset)));
        let updates = Page::section(SettingsSection::Updates);
        assert_eq!(action(updates, "Check at start"), Some(Action::UpdateAtStartToggle));
        assert_eq!(action(updates, "Check now"), Some(Action::UpdateCheck));
        assert_eq!(action(updates, "Older versions"), Some(Action::SettingsOpen(Page::sub(Sub::OlderVersions))));
        assert_eq!(action(updates, "From the USB stick"), Some(Action::FilesOpen));
        let system = Page::section(SettingsSection::System);
        assert_eq!(action(system, "Restart"), Some(Action::PowerRestart));
        assert_eq!(action(system, "Shut down"), Some(Action::PowerDown));
        assert_eq!(
            action(Page::section(SettingsSection::About), "Hardware"),
            Some(Action::SettingsOpen(Page::sub(Sub::Hardware)))
        );
        // the choices: each option runs its own setting
        let options = |page, name| match row(&app, page, name).kind {
            Kind::Choice { options, at } => (options, at),
            k => panic!("{name} is {k:?}"),
        };
        let (modes, at) = options(Page::sub(Sub::Wired), "Addressing");
        assert_eq!(
            modes,
            [
                ("DHCP".to_string(), Action::NetModeSet(NetMode::Dhcp)),
                ("Static".to_string(), Action::NetModeSet(NetMode::Static))
            ]
        );
        assert_eq!(at, Some(0));
        let (channels, at) = options(updates, "Channel");
        assert_eq!(channels.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["Stable", "Early"]);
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
        assert_eq!(
            boards,
            [
                ("Auto".to_string(), Action::CfgVer(None)),
                ("0".to_string(), Action::CfgVer(Some(0))),
                ("1".to_string(), Action::CfgVer(Some(1)))
            ]
        );
        assert_eq!(at, Some(0), "the meter's own at first");
    }

    /// Measurement > Temperature shows what the sensor type takes: an RTD's curve, R0 and wires; a thermistor's part,
    /// R25 and B (none for a YSI part's curve) and wires; the 1N4148's calibration and slope; a thermocouple its
    /// reference junction.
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
        let choice = |app: &App, name: &str| match row(app, measurement, name).kind {
            Kind::Choice { options, at } => (options.into_iter().map(|o| o.1).collect::<Vec<_>>(), at),
            k => panic!("{name} is {k:?}"),
        };
        // a thermocouple: its reference junction, the TMP275's or one typed
        app.run(Action::SensorTypeSet(SensorType::TcK));
        assert!(!names(&app).iter().any(|n| n == "R25" || n == "Calibrate" || n == "Wires"));
        let junction = choice(&app, "Cold junction");
        assert_eq!(junction, (vec![Action::JunctionFixedSet(false), Action::JunctionFixedSet(true)], Some(0)));
        assert!(!names(&app).iter().any(|n| n == "Fixed at"), "the TMP275's: nothing to type");
        app.run(Action::JunctionFixedSet(true));
        assert_eq!(row(&app, measurement, "Fixed at").kind.action(), Some(Action::KbOpen(KbTarget::JunctionC)));
        assert_eq!(value(&app, "Fixed at"), "20 \u{b0}C", "SCPI's default");
        // an RTD: its curve, R0 and wires
        app.run(Action::SensorTypeSet(SensorType::Rtd));
        assert_eq!(row(&app, measurement, "Curve").kind.action(), Some(Action::RtdCurveDropdown));
        assert_eq!(value(&app, "Curve"), "385 (IEC 60751)");
        assert_eq!(value(&app, "R0"), "100 \u{3a9}");
        assert_eq!(choice(&app, "Wires"), (vec![Action::SensorWiresSet(false), Action::SensorWiresSet(true)], Some(0)));
        assert!(!names(&app).iter().any(|n| n == "Cold junction"));
        app.run(Action::SensorTypeSet(SensorType::Thermistor));
        assert_eq!(row(&app, measurement, "Thermistor").kind.action(), Some(Action::NtcPresetDropdown));
        assert_eq!(value(&app, "Thermistor"), "10k 3950", "the default R25 and B are the generic probe's");
        assert_eq!((value(&app, "R25"), value(&app, "B constant")), ("10 k\u{3a9}".to_string(), "3950 K".to_string()));
        assert_eq!(choice(&app, "Wires").1, Some(0));
        // a YSI part: its own curve, no R25 and B to type
        app.run(Action::NtcCurveSet(opendm858_hal::dm858::sensor::ThermistorCurve::Ysi44006));
        assert_eq!(value(&app, "Thermistor"), "YSI 44006");
        assert!(!names(&app).iter().any(|n| n == "R25" || n == "B constant"));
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
        assert!(row(&app, measurement, "Low limit").off && row(&app, measurement, "High limit").off, "the test is off");
        app.run(Action::LimitToggle);
        assert!(!row(&app, measurement, "Low limit").off);
        // Wi-Fi off: its page has the switch alone; on, with a network chosen, that network's rows
        let wifi = Page::sub(Sub::Wifi);
        let names = |app: &App| rows(app, wifi).into_iter().map(|r| r.name).collect::<Vec<_>>();
        assert!(!names(&app).iter().any(|n| n == "Password" || n == "Look again"), "Wi-Fi is off: {:?}", names(&app));
        app.network.config.wifi_on = true;
        assert!(!names(&app).iter().any(|n| n == "Forget this network"), "no network to forget");
        app.network.config.wifi_ssid = "lab-net".into();
        assert!(!row(&app, wifi, "Forget this network").off);
        let updates = Page::section(SettingsSection::Updates);
        assert!(
            matches!(row(&app, updates, "From the USB stick").kind, Kind::Link { ref value, .. } if value == "No stick"),
            "no stick"
        );
        assert!(row(&app, wifi, "Look again").off, "no Wi-Fi stick to look with");
        app.network.pin(None, Some(("lab-net", "192.0.2.11", Some(-62))));
        assert!(!row(&app, wifi, "Look again").off);
    }

    /// The Network section's tiles say what is so: a cable in without a lease is not "No cable", and a network picked
    /// but not applied is not the one joined.
    #[test]
    fn the_network_tiles_say_what_is_so() {
        let value = |app: &App, name: &str| match row(app, Page::section(SettingsSection::Network), name).kind {
            Kind::Link { value, .. } => value,
            k => panic!("{name}: {k:?}"),
        };
        let mut app = App::new();
        app.network.lan = crate::net::LinkStatus { up: false, ip: String::new() };
        app.network.wire = Some(crate::net::WireFacts::default());
        assert_eq!(value(&app, "Wired"), "No cable");
        app.network.wire = Some(crate::net::WireFacts { carrier: true, ..Default::default() });
        assert_eq!(value(&app, "Wired"), "No address yet");
        let reports: Vec<String> =
            groups(&app, Page::sub(Sub::Wired)).into_iter().filter_map(|g| g.report.map(|r| r.1)).collect();
        assert_eq!(reports, ["Asking the network for an address"]);
        app.network.pin(None, Some(("lab-net", "192.0.2.11", Some(-62))));
        assert_eq!(value(&app, "Wi-Fi"), "lab-net, signal 2 of 3");
        app.network.config.wifi_ssid = "Home".into();
        assert_eq!(value(&app, "Wi-Fi"), "Home, not joined", "picked, not applied");
    }

    #[test]
    fn the_addresses_are_typed_under_static_and_read_under_dhcp() {
        let mut app = App::new();
        app.network.pin(Some("192.0.2.10"), None);
        let wired = Page::sub(Sub::Wired);
        assert_eq!(row(&app, wired, "Address").kind, Kind::Fact { value: "192.0.2.10".into(), warn: false });
        app.run(Action::NetModeSet(NetMode::Static));
        assert_eq!(row(&app, wired, "Address").kind.action(), Some(Action::KbOpen(KbTarget::Ip)));
        assert_eq!(row(&app, wired, "Gateway").kind.action(), Some(Action::KbOpen(KbTarget::Gw)));
        // the section's tile says where the address is
        let tile = row(&app, Page::section(SettingsSection::Network), "Wired");
        assert!(matches!(tile.kind, Kind::Link { ref value, .. } if value == "192.0.2.10, Static"), "{tile:?}");
    }

    #[test]
    fn the_calibration_goes_category_then_range() {
        let app = App::new();
        // the section: what the meter reads by, the categories as tiles (resistance's two as one, frequency and
        // power last), the files
        let section = groups(&app, Page::section(SettingsSection::Calibration));
        let titles: Vec<_> = section.iter().map(|g| g.title.clone().unwrap_or_default()).collect();
        assert_eq!(titles, ["", "Functions", "Files"]);
        assert!(section[0]
            .report
            .as_ref()
            .is_some_and(|r| r.1 == "Every range reads by the factory\u{2019}s calibration"));
        let names: Vec<_> = section[1].rows.iter().map(|r| r.name.clone()).collect();
        let want = ["DC volts", "AC volts", "DC current", "AC current", "Resistance", "Capacitance", "Continuity"];
        assert_eq!(names, [&want[..], &["Diode", "Frequency", "Power"]].concat());
        assert!(section[1].rows.iter().all(|r| matches!(r.kind, Kind::Link { .. })));
        // a category's page: its ranges, each to its own page; resistance's under 2-wire and 4-wire
        let dcv = groups(&app, Page::sub(Sub::CalFunction(Function::Dcv)));
        assert_eq!(dcv.len(), 1);
        assert!(dcv[0].rows.iter().all(|r| matches!(&r.kind, Kind::Link { action: Action::SettingsOpen(p), .. }
            if matches!(p.sub, Some(Sub::CalRange(at)) if at.function == Function::Dcv))));
        let res = groups(&app, Page::sub(Sub::CalFunction(Function::Ohm2)));
        let titles: Vec<_> = res.iter().map(|g| g.title.clone().unwrap_or_default()).collect();
        assert_eq!(titles, ["2-wire", "4-wire"]);
        // BACK: a range to its category (4-wire's to resistance), a power step to Power
        let at = CalRange::new(Function::Ohm4, 0);
        assert_eq!(Sub::CalRange(at).back(), Some(Sub::CalFunction(Function::Ohm2)));
        assert_eq!(Sub::Power(PowerJob::Zeros).back(), Some(Sub::CalPower));
        assert_eq!(Sub::CalFunction(Function::Ohm2).back(), None);
        assert_eq!(Sub::CalPower.back(), None);
    }

    #[test]
    fn a_page_goes_by_its_word() {
        for page in all_pages() {
            let want = Some(page);
            assert_eq!(Page::parse(&page.word()), want, "{}", page.word());
        }
        assert_eq!(
            Page::parse("calibration/dcv-0"),
            Some(Page::sub(Sub::CalRange(CalRange::new(opendm858_dmm::settings::Function::Dcv, 0))))
        );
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
        app.network.pin(None, None);
        let d = dots(&app);
        assert_eq!(d[SettingsSection::Network.index()], Some(Severity::Warn));
        app.network.pin(Some("192.0.2.10"), None);
        assert_eq!(dots(&app)[SettingsSection::Network.index()], None);
        // changes that wait for APPLY are something there
        app.run(Action::NetModeSet(NetMode::Static));
        assert_eq!(dots(&app)[SettingsSection::Network.index()], Some(Severity::Warn));
    }
}
