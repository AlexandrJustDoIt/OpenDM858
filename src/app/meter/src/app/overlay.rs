// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What is open over the screen: lists, the settings, the curtain, the keyboard and the install confirmation, as one
//! stack.
//!
//! The top of the stack takes the taps and the Back key; what is below it waits. The screen draws the stack bottom to
//! top, so what is drawn on top is always what a tap reaches. Every rule about opening and closing lives here:
//! - a list from the rail replaces whatever is open; a list of the settings opens over them and replaces a sibling
//!   list, and so does one opened from the curtain (its Theme tile);
//! - the settings are one entry, with the section or the page they show; they open over the bare screen, the
//!   curtain's place included;
//! - the curtain is one entry, with the pane it shows in the messages' place; it opens over the bare screen;
//! - Back closes the top entry, whatever it is (a pane before its curtain, a page before its section); closing the
//!   settings or the curtain closes everything opened over them.

use crate::keyboard::Keyboard;

use super::{App, Page, Pane};

/// A list that drops from a control, picks one value and closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    /// The ranges, from the rail's AUTO button.
    Range,
    /// The reading rates, from the rail's rate button.
    Rate,
    /// The calculations the read-out shows, from the rail's MATH button (and the panel's MATH key).
    Math,
    /// The sensor types, from the AUTO button in the Sensor function.
    Sensor,
    /// The value faces, from Display > Value font.
    ValueFace,
    /// The themes, from Display > Theme and from the curtain's Theme tile.
    Theme,
    /// The trend's spans, from Display > Span.
    TrendSpan,
    /// The filters, from Measurement > Filter.
    Filter,
    /// The thermistor parts, from Measurement > Thermistor.
    NtcPreset,
    /// The RTD curves, from Measurement > Curve.
    RtdCurve,
    /// The command languages programs speak, from Network > Programs > Commands.
    ScpiLanguage,
    /// What a measurement of the user's can do, from its menu button: edit it, delete it.
    CalMeas(super::calibration::MeasRef),
    /// What can be done to an entry of the stick's folder, from its menu button (or a touch on a file): Install an
    /// update, Rename, Delete (`App::files_view.target`).
    FileMenu,
    /// The functions a user's sensor may read its signal in, from its page's Reads.
    UserInput(u32),
}

impl ListKind {
    /// It may be opened from the settings or the curtain (and then stays over them), rather than from the rail
    /// alone. The sensor types are both: the rail's range button in the Sensor function, and Measurement.
    pub fn in_menu(self) -> bool {
        matches!(
            self,
            ListKind::ValueFace
                | ListKind::Theme
                | ListKind::TrendSpan
                | ListKind::Filter
                | ListKind::NtcPreset
                | ListKind::RtdCurve
                | ListKind::ScpiLanguage
                | ListKind::Sensor
                | ListKind::CalMeas(_)
                | ListKind::FileMenu
                | ListKind::UserInput(_)
        )
    }

    /// The word scripts use: `range`, `rate`, `math`, `sensor`, `face`, `theme`, `span`, `filter`.
    pub fn word(self) -> &'static str {
        match self {
            ListKind::Range => "range",
            ListKind::Rate => "rate",
            ListKind::Math => "math",
            ListKind::Sensor => "sensor",
            ListKind::ValueFace => "face",
            ListKind::Theme => "theme",
            ListKind::TrendSpan => "span",
            ListKind::Filter => "filter",
            ListKind::NtcPreset => "ntc",
            ListKind::RtdCurve => "rtd",
            ListKind::ScpiLanguage => "commands",
            ListKind::CalMeas(_) => "calmeas",
            ListKind::FileMenu => "file",
            ListKind::UserInput(_) => "reads",
        }
    }
}

/// One entry of the overlay stack.
#[derive(Clone, Debug)]
pub enum Overlay {
    List(ListKind),
    /// The settings, on a section or a page under one.
    Settings(Page),
    Keyboard(Keyboard),
    /// The question before an update is installed, with the file's name, or the version's of a download.
    InstallConfirm(String),
    /// The popup about a release on GitHub, by its version: a newer one on offer, or an older one picked (`App::ota`).
    Update(crate::ota::Version),
    /// The curtain, with the pane open in its messages' place.
    Curtain(Option<Pane>),
    /// The front panel's power key was pressed: SHUT DOWN, RESTART or CANCEL, over everything else.
    PowerMenu,
    /// The calibration's measurement popup, over the settings (its keypads over it): `app.cal.pop`.
    Measure,
    /// A user's sensor's point popup, over the settings (its keypads over it): `app.us_pop`.
    UserPoint,
    /// The question before the ranges of current and power go to 10 A, over the settings: are both fuses for it?
    Fuses,
    /// The date's picker and the time's, over the settings (`app::pickers`).
    DatePick(super::pickers::DatePick),
    TimePick(super::pickers::TimePick),
}

impl Overlay {
    /// The word scripts use: `list:rate`, `settings:network`, `settings:network/wifi`, `keyboard`, `confirm`.
    pub fn word(&self) -> String {
        match self {
            Overlay::List(k) => format!("list:{}", k.word()),
            Overlay::Settings(p) => format!("settings:{}", p.word()),
            Overlay::Keyboard(_) => "keyboard".into(),
            Overlay::InstallConfirm(_) => "confirm".into(),
            Overlay::Update(_) => "update".into(),
            Overlay::Curtain(None) => "curtain".into(),
            Overlay::Curtain(Some(p)) => format!("curtain:{}", p.word()),
            Overlay::PowerMenu => "power".into(),
            Overlay::Measure => "measure".into(),
            Overlay::UserPoint => "point".into(),
            Overlay::Fuses => "fuses".into(),
            Overlay::DatePick(_) => "datepick".into(),
            Overlay::TimePick(_) => "timepick".into(),
        }
    }
}

impl App {
    /// The open overlays, bottom first.
    pub fn overlays(&self) -> &[Overlay] {
        &self.overlays
    }

    /// The stack as the scripts compare it: the words bottom first, or `none`.
    pub fn overlay_words(&self) -> String {
        if self.overlays.is_empty() {
            return "none".into();
        }
        self.overlays.iter().map(Overlay::word).collect::<Vec<_>>().join(" ")
    }

    /// What the settings show, while they are open.
    pub fn settings_page(&self) -> Option<Page> {
        self.overlays.iter().find_map(|o| match o {
            Overlay::Settings(p) => Some(*p),
            _ => None,
        })
    }

    pub fn list_open(&self, kind: ListKind) -> bool {
        self.overlays.iter().any(|o| matches!(o, Overlay::List(k) if *k == kind))
    }

    /// The curtain, when it is open: the pane in its messages' place.
    pub fn curtain(&self) -> Option<Option<Pane>> {
        self.overlays.iter().find_map(|o| match o {
            Overlay::Curtain(pane) => Some(*pane),
            _ => None,
        })
    }

    /// Opens the curtain over the bare screen: whatever was open goes. Its messages are looked at from now.
    pub(super) fn open_curtain(&mut self) {
        self.overlays.clear();
        self.overlays.push(Overlay::Curtain(None));
        self.curtain_touched = self.clock.now();
        self.messages_seen();
    }

    /// Closes the curtain and everything opened over it; what it listed has been seen.
    pub(super) fn close_curtain(&mut self) {
        if let Some(i) = self.overlays.iter().position(|o| matches!(o, Overlay::Curtain(_))) {
            self.overlays.truncate(i);
            self.messages_seen();
            self.armed = None;
        }
    }

    /// The pane in the curtain's messages' place: `pane`, or the messages again for `None` (closing a list over it).
    pub(super) fn set_curtain_pane(&mut self, pane: Option<Pane>) {
        if let Some(i) = self.overlays.iter().position(|o| matches!(o, Overlay::Curtain(_))) {
            self.overlays.truncate(i + 1);
            self.overlays[i] = Overlay::Curtain(pane);
            self.armed = None;
        }
    }

    /// The power menu is open.
    pub fn power_menu_open(&self) -> bool {
        self.overlays.iter().any(|o| matches!(o, Overlay::PowerMenu))
    }

    /// The keyboard, when it is the top entry (nothing opens over it but the power menu, under which it stays).
    pub fn keyboard(&self) -> Option<&Keyboard> {
        match self.overlays.iter().rev().find(|o| !matches!(o, Overlay::PowerMenu)) {
            Some(Overlay::Keyboard(kb)) => Some(kb),
            _ => None,
        }
    }

    pub(super) fn keyboard_mut(&mut self) -> Option<&mut Keyboard> {
        match self.overlays.last_mut() {
            Some(Overlay::Keyboard(kb)) => Some(kb),
            _ => None,
        }
    }

    /// Closes the keyboard and hands it over; `None` when it is not open.
    pub(super) fn take_keyboard(&mut self) -> Option<Keyboard> {
        match self.overlays.pop() {
            Some(Overlay::Keyboard(kb)) => Some(kb),
            Some(other) => {
                self.overlays.push(other);
                None
            }
            None => None,
        }
    }

    /// The question about the fuses is open.
    pub fn fuses_open(&self) -> bool {
        self.overlays.iter().any(|o| matches!(o, Overlay::Fuses))
    }

    /// What the install question asks about, a file or a version, while it asks.
    pub fn install_confirm(&self) -> Option<&str> {
        self.overlays.iter().rev().find_map(|o| match o {
            Overlay::InstallConfirm(name) => Some(name.as_str()),
            _ => None,
        })
    }

    pub(super) fn push_overlay(&mut self, o: Overlay) {
        self.overlays.push(o);
    }

    /// Closes the top entry, whatever it is - of the curtain its pane first, of the settings a page before its
    /// section; `false` when nothing was open.
    pub(super) fn pop_overlay(&mut self) -> bool {
        match self.overlays.last() {
            Some(Overlay::Curtain(Some(_))) => self.set_curtain_pane(None),
            Some(Overlay::Curtain(None)) => self.close_curtain(),
            Some(Overlay::Settings(Page { sub: Some(_), .. })) => self.settings_back(),
            Some(Overlay::Settings(_)) => self.close_settings(),
            Some(Overlay::PowerMenu) => self.power_menu(None),
            Some(Overlay::Measure) => self.cal_pop_close(),
            Some(_) => {
                self.overlays.pop();
            }
            None => return false,
        }
        true
    }

    pub(super) fn close_overlays(&mut self) {
        self.overlays.clear();
    }

    /// Opens `kind` if it is closed, closes it if it is open.
    pub(super) fn toggle_list(&mut self, kind: ListKind) {
        if self.list_open(kind) {
            self.close_list(kind);
        } else {
            self.open_list(kind);
        }
    }

    /// Opens `kind`: a list of the settings over them, or over the curtain it was opened from (closing a sibling list
    /// or the keyboard), a list of the rail over the bare screen (closing everything else).
    pub(super) fn open_list(&mut self, kind: ListKind) {
        if kind.in_menu() {
            let holder = self.overlays.iter().rposition(|o| matches!(o, Overlay::Settings(_) | Overlay::Curtain(_)));
            self.overlays.truncate(holder.map_or(0, |i| i + 1));
        } else {
            self.overlays.clear();
        }
        self.overlays.push(Overlay::List(kind));
    }

    pub(super) fn close_list(&mut self, kind: ListKind) {
        self.overlays.retain(|o| !matches!(o, Overlay::List(k) if *k == kind));
    }

    /// Shows the settings on `page`: in place of what they showed, closing whatever was open over them; closed, over
    /// the bare screen (whatever was open goes, the curtain too). An armed command lets go.
    pub(super) fn open_settings(&mut self, page: Page) {
        match self.overlays.iter().position(|o| matches!(o, Overlay::Settings(_))) {
            Some(i) => self.overlays.truncate(i),
            None => self.overlays.clear(),
        }
        // (the measurement popup goes with whatever was over the page, the meter back to what it was; power's step
        // opens with its page)
        self.cal_pop_close();
        match page.sub {
            Some(super::settings::Sub::Power(job)) => self.power_cal_open(job),
            _ => self.power_cal_close(),
        }
        self.overlays.push(Overlay::Settings(page));
        self.settings_last = page.section;
        self.armed = None;
    }

    /// From a page of the settings to the one over it - a range's to its function's - or to its section, closing
    /// whatever was open over it.
    pub(super) fn settings_back(&mut self) {
        if let Some(page) = self.settings_page() {
            match page.sub.and_then(super::settings::Sub::back) {
                Some(up) => self.open_settings(Page::sub(up)),
                None => self.open_settings(Page::section(page.section)),
            }
        }
    }

    /// Closes the settings and everything opened over them; an armed command lets go.
    pub(super) fn close_settings(&mut self) {
        if let Some(i) = self.overlays.iter().position(|o| matches!(o, Overlay::Settings(_))) {
            self.overlays.truncate(i);
            self.armed = None;
        }
        self.cal_pop_close();
        self.power_cal_close();
    }

    /// Closes the install question; `false` when it was not open.
    pub(super) fn close_install_confirm(&mut self) -> bool {
        let n = self.overlays.len();
        self.overlays.retain(|o| !matches!(o, Overlay::InstallConfirm(_)));
        self.overlays.len() != n
    }
}
