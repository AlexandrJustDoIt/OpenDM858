// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Browsers on the network as the app keeps them (Settings > Network > Remote access): whether one may use the meter,
//! and who watches and who uses it now, as `live` hears it from the remote page's server (`crate::serve`). The screen
//! is served either way; only control is the setting's.

pub struct RemoteAccess {
    /// A browser on the network may use the meter (Remote control: the curtain's tile, Settings > Network).
    pub control: bool,
    /// The browsers watching the screen now, and the address of the one using the meter.
    pub viewers: usize,
    pub controller: Option<String>,
}

impl RemoteAccess {
    pub fn new() -> Self {
        Self { control: false, viewers: 0, controller: None }
    }

    /// Who watches, as the Remote access page and the curtain's list say it: `2`, or `2, 192.0.2.50 in control`
    /// while a browser uses the meter.
    pub fn watching(&self) -> String {
        match (&self.controller, self.control) {
            (Some(who), true) => format!("{}, {who} in control", self.viewers),
            _ => self.viewers.to_string(),
        }
    }
}
