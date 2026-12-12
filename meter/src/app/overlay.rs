// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What is open over the screen: lists, menu pages, the curtain, the keyboard and the install confirmation, as one
//! stack.
//!
//! The top of the stack takes the taps and the Back key; what is below it waits. The screen draws the stack bottom to
//! top, so what is drawn on top is always what a tap reaches. Every rule about opening and closing lives here:
//! - a list from the top bar replaces whatever is open; a list of a menu page opens over that page and replaces a
//!   sibling list, and so does one opened from the curtain (its Theme tile);
//! - each menu page is one entry, so the menu's own back stack is the run of menu pages;
//! - the curtain is one entry, with the pane it shows in the messages' place; it opens over the bare screen, and
//!   the menu opened from it takes its place;
//! - Back closes the top entry, whatever it is (a pane before its curtain); closing the menu or the curtain closes
//!   everything opened over it.

use crate::keyboard::Keyboard;

use super::{App, MenuPage, Pane};

/// A list that drops from a control, picks one value and closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    /// The ranges, from the top bar's AUTO button.
    Range,
    /// The reading rates, from the top bar's rate button.
    Rate,
    /// The sensor types, from the AUTO button in the Sensor function.
    Sensor,
    /// The value faces, from the Display page.
    ValueFace,
    /// The themes, from the Display page.
    Theme,
    /// The WiFi networks the dongle sees, from the WiFi page.
    WifiSsid,
    /// The trend's spans, from the Display page.
    TrendSpan,
    /// The trend's value scales, from the Display page.
    TrendScale,
    /// The filters, from the Display page.
    Filter,
    /// The update channels, from System > Updates.
    UpdateChannel,
}

impl ListKind {
    /// Opened from a menu page (so it stays over the menu), rather than from the top bar.
    pub fn in_menu(self) -> bool {
        matches!(
            self,
            ListKind::ValueFace
                | ListKind::Theme
                | ListKind::WifiSsid
                | ListKind::TrendSpan
                | ListKind::TrendScale
                | ListKind::Filter
                | ListKind::UpdateChannel
        )
    }

    /// The word scripts use: `range`, `rate`, `sensor`, `face`, `theme`, `wifi`, `span`, `scale`, `filter`, `channel`.
    pub fn word(self) -> &'static str {
        match self {
            ListKind::Range => "range",
            ListKind::Rate => "rate",
            ListKind::Sensor => "sensor",
            ListKind::ValueFace => "face",
            ListKind::Theme => "theme",
            ListKind::WifiSsid => "wifi",
            ListKind::TrendSpan => "span",
            ListKind::TrendScale => "scale",
            ListKind::Filter => "filter",
            ListKind::UpdateChannel => "channel",
        }
    }
}

/// One entry of the overlay stack.
#[derive(Clone, Debug)]
pub enum Overlay {
    List(ListKind),
    /// One page of the settings menu; the pages under it are the way back.
    Menu(MenuPage),
    Keyboard(Keyboard),
    /// The update browser's "install this file?" question, with the file's name.
    InstallConfirm(String),
    /// A newer release on GitHub: Later, What's new, Download (`App::ota`).
    UpdateFound,
    /// The curtain, with the pane open in its messages' place.
    Curtain(Option<Pane>),
}

impl Overlay {
    /// The word scripts use: `list:rate`, `menu:display`, `keyboard`, `confirm`.
    pub fn word(&self) -> String {
        match self {
            Overlay::List(k) => format!("list:{}", k.word()),
            Overlay::Menu(p) => format!("menu:{}", format!("{p:?}").to_ascii_lowercase()),
            Overlay::Keyboard(_) => "keyboard".into(),
            Overlay::InstallConfirm(_) => "confirm".into(),
            Overlay::UpdateFound => "update".into(),
            Overlay::Curtain(None) => "curtain".into(),
            Overlay::Curtain(Some(p)) => format!("curtain:{}", p.word()),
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

    /// The menu page on show: the highest one on the stack.
    pub fn menu_page(&self) -> Option<MenuPage> {
        self.overlays.iter().rev().find_map(|o| match o {
            Overlay::Menu(p) => Some(*p),
            _ => None,
        })
    }

    /// The number of menu pages open: more than one gives the page a back button.
    pub fn menu_depth(&self) -> usize {
        self.overlays.iter().filter(|o| matches!(o, Overlay::Menu(_))).count()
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
            self.power_armed = None;
        }
    }

    /// The pane in the curtain's messages' place: `pane`, or the messages again for `None` (closing a list over it).
    pub(super) fn set_curtain_pane(&mut self, pane: Option<Pane>) {
        if let Some(i) = self.overlays.iter().position(|o| matches!(o, Overlay::Curtain(_))) {
            self.overlays.truncate(i + 1);
            self.overlays[i] = Overlay::Curtain(pane);
            self.power_armed = None;
        }
    }

    /// The keyboard, when it is the top entry (nothing ever opens over it).
    pub fn keyboard(&self) -> Option<&Keyboard> {
        match self.overlays.last() {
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

    /// The file the update browser asks about, while it asks.
    pub fn install_confirm(&self) -> Option<&str> {
        self.overlays.iter().rev().find_map(|o| match o {
            Overlay::InstallConfirm(name) => Some(name.as_str()),
            _ => None,
        })
    }

    pub(super) fn push_overlay(&mut self, o: Overlay) {
        self.overlays.push(o);
    }

    /// Closes the top entry, whatever it is - of the curtain its pane first; `false` when nothing was open.
    pub(super) fn pop_overlay(&mut self) -> bool {
        match self.overlays.last() {
            Some(Overlay::Curtain(Some(_))) => self.set_curtain_pane(None),
            Some(Overlay::Curtain(None)) => self.close_curtain(),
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

    /// Opens `kind`: a menu page's list over that page, or over the curtain it was opened from (closing a sibling
    /// list or the keyboard), a top-bar list over the bare screen (closing the menu and everything else).
    pub(super) fn open_list(&mut self, kind: ListKind) {
        if kind.in_menu() {
            let holder = self.overlays.iter().rposition(|o| matches!(o, Overlay::Menu(_) | Overlay::Curtain(_)));
            self.overlays.truncate(holder.map_or(0, |i| i + 1));
        } else {
            self.overlays.clear();
        }
        self.overlays.push(Overlay::List(kind));
    }

    pub(super) fn close_list(&mut self, kind: ListKind) {
        self.overlays.retain(|o| !matches!(o, Overlay::List(k) if *k == kind));
    }

    /// Shows menu page `page`: over the page on show (which becomes the way back), closing whatever was open over it;
    /// with no menu open, over the bare screen.
    pub(super) fn open_menu_page(&mut self, page: MenuPage) {
        match self.top_menu_index() {
            Some(i) => self.overlays.truncate(i + 1),
            None => self.overlays.clear(),
        }
        self.overlays.push(Overlay::Menu(page));
    }

    /// Back to the page under the one on show, closing whatever was open over it; the last page closes the menu.
    pub(super) fn menu_back(&mut self) {
        if let Some(i) = self.top_menu_index() {
            self.overlays.truncate(i);
        }
    }

    /// Closes the menu and everything opened over it.
    pub(super) fn close_menu(&mut self) {
        if let Some(i) = self.overlays.iter().position(|o| matches!(o, Overlay::Menu(_))) {
            self.overlays.truncate(i);
        }
    }

    /// Closes the install question; `false` when it was not open.
    pub(super) fn close_install_confirm(&mut self) -> bool {
        let n = self.overlays.len();
        self.overlays.retain(|o| !matches!(o, Overlay::InstallConfirm(_)));
        self.overlays.len() != n
    }

    fn top_menu_index(&self) -> Option<usize> {
        self.overlays.iter().rposition(|o| matches!(o, Overlay::Menu(_)))
    }
}
