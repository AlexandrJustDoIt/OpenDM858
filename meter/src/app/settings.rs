// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The settings: what each of their sections and pages holds, as the screen shows it. Nine sections in the column at
//! the left; the open one's rows at the right, in groups - each group a card under a small title - and two pages that
//! open from a row (the Wi-Fi networks, the hardware). A row is a name, a dim line about it, and what it holds at the
//! card's right edge: a switch, a choice of a few, a value picked from a list that opens under its button, a value
//! typed on a keyboard, a page of its own, a command, or a fact that is only read. `ui/layout.rs` places them and
//! `ui/settings.slint` draws them; a row's control runs its [`Action`].
//!
//! Changes to the network wait for APPLY ([`App::settings_pending`]), so a slip of the finger cuts nothing off.

use super::{Action, App, ListKind, Severity};
use crate::keyboard::KbTarget;
use crate::net::NetMode;

/// A section of the settings: an entry of the column at the left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSection {
    #[default]
    Measurement,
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
    pub const ALL: [SettingsSection; 9] = [
        Self::Measurement,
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
}

impl Sub {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Wifi => "Wi-Fi networks",
            Self::Hardware => "Hardware",
        }
    }

    pub const fn word(self) -> &'static str {
        match self {
            Self::Wifi => "wifi",
            Self::Hardware => "hardware",
        }
    }

    /// The section it is under.
    pub const fn section(self) -> SettingsSection {
        match self {
            Self::Wifi => SettingsSection::Network,
            Self::Hardware => SettingsSection::About,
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
            Some(word) => [Sub::Wifi, Sub::Hardware].into_iter().find(|s| s.word().eq_ignore_ascii_case(word) && s.section() == section).map(Self::sub),
        }
    }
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
    Pick { on: bool, lock: bool, signal: Option<i32>, value: String, action: Action },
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
    /// What a script presses its control by: its name, unless two rows of a page share one. A choice's buttons go
    /// by `label: option`.
    pub label: String,
}

impl Row {
    fn new(name: &str, kind: Kind) -> Self {
        Self { name: name.into(), note: String::new(), kind, off: false, label: name.into() }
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

fn or_none(s: &str) -> String {
    if s.is_empty() { NONE.into() } else { s.into() }
}

/// The groups of `page`, as `app` stands.
pub fn groups(app: &App, page: Page) -> Vec<Group> {
    match page.sub {
        Some(Sub::Wifi) => wifi_page(app),
        Some(Sub::Hardware) => hardware_page(app),
        None => match page.section {
            SettingsSection::Measurement => measurement(app),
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
    crate::keyboard::units_of(app.meter.settings().function.unit())
}

fn measurement(app: &App) -> Vec<Group> {
    let s = app.meter.settings();
    let units = limit_units(app);
    let mut out = vec![
        Group::titled(
            "Reading",
            vec![
                drop("Filter", super::filter_name(&app.meter.filter()), Action::FilterDropdown, ListKind::Filter).note("Smooths the reading"),
                switch("AD1 chop", s.chop, Action::ChopToggle).note("The converter cancels its own offset"),
                cfg_ver_row(app),
            ],
        ),
        Group::titled(
            "Continuity",
            vec![typed("Beeps below", crate::keyboard::si_text(app.cont_threshold, crate::keyboard::THRESHOLD_UNITS), KbTarget::ContThreshold)],
        ),
        Group::titled(
            "Limit test",
            vec![
                switch("Limit test", app.limit_on, Action::LimitToggle).note("PASS or FAIL beside the reading and on the bar graph"),
                typed("Low limit", crate::keyboard::si_text(app.limit_lo, units), KbTarget::LimitLo).off(!app.limit_on),
                typed("High limit", crate::keyboard::si_text(app.limit_hi, units), KbTarget::LimitHi).off(!app.limit_on),
            ],
        ),
        Group::titled(
            "Temperature",
            vec![drop("Sensor type", s.sensor_type.name(), Action::SensorTypeDropdown, ListKind::Sensor)],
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
    vec![Group::titled("Beeper", vec![beeper])]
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
    vec![report, Group::titled("Wired", wired), Group::titled("Wi-Fi", wifi), Group::titled("Remote access", remote)]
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

fn usb(app: &App) -> Vec<Group> {
    match app.stick() {
        Some(s) => vec![Group::titled(
            "Stick",
            vec![
                fact("Name", if s.name.is_empty() { NONE.into() } else { s.name.clone() }),
                fact("Free", s.room_text()),
                fact("Saved here", "screenshots and logs, in OpenDM858"),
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
        vec![command("Install from the USB stick", "BROWSE", Action::UpdateBrowse)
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
        ],
    }]
}

/// What wants attention in each section, by its dot in the column: the clock not set, an update on offer, no network
/// or changes to it that wait for APPLY.
pub fn dots(app: &App) -> [Option<Severity>; 9] {
    let mut out = [None; 9];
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
        assert_eq!(action(updates, "Install from the USB stick"), Some(Action::UpdateBrowse));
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
        let (boards, at) = options(measurement, "Board configuration");
        assert_eq!(boards, [("Auto".to_string(), Action::CfgVer(None)), ("0".to_string(), Action::CfgVer(Some(0))), ("1".to_string(), Action::CfgVer(Some(1)))]);
        assert_eq!(at, Some(0), "the meter's own at first");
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
    fn a_page_goes_by_its_word() {
        for page in all_pages() {
            assert_eq!(Page::parse(&page.word()), Some(page));
        }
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
