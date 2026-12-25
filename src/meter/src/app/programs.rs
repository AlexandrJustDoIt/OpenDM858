// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Programs on the network as the app keeps them: whether they may drive the meter (SCPI on the socket and VXI-11)
//! and in which language, who controls the meter now, the programs connected, what of the servers could not start,
//! what a program asked of the screen (DISPlay OFF, LXI identify), and the meter's name on the network (mDNS, LXI's
//! discovery, set on the Programs page or by a program). `crate::scpi` runs the servers.

use opendm858_dmm::scpi::{Language, RemoteMode};

pub struct Programs {
    /// Programs may drive the meter over the network: the setting, and the language they speak.
    pub on: bool,
    pub language: Language,
    /// Who controls the meter: the panel, or a program (remote.rs).
    pub mode: RemoteMode,
    /// The programs connected: each one's address and how it came (VXI-11, the socket).
    pub peers: Vec<(String, &'static str)>,
    /// What of the servers could not start.
    pub errors: Vec<String>,
    /// LOCAL was pressed: the loop hands the meter back.
    pub(super) local_asked: bool,
    /// A program blanked the read-out (DISPlay OFF), or asks the meter to show it is the one looked for (LXI identify).
    pub display_on: bool,
    pub identify: bool,
    /// The meter announced on the network by name.
    pub mdns: Mdns,
}

/// mDNS: the meter announces itself by a service name - to VISA tools and LXI discovery, and its screen's page to
/// browsers.
pub struct Mdns {
    /// On (as it starts), and the service name asked for (empty: the meter's own).
    pub on: bool,
    pub name: String,
    /// The service name it is announced with: the one asked for, or another after a conflict.
    pub resolved: String,
}

impl Programs {
    pub fn new() -> Self {
        Self {
            on: true,
            language: Language::Truevolt,
            mode: RemoteMode::Local,
            peers: Vec::new(),
            errors: Vec::new(),
            local_asked: false,
            display_on: true,
            identify: false,
            mdns: Mdns { on: true, name: String::new(), resolved: String::new() },
        }
    }
}
