// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The network as the app keeps it: the settings as they are being set and as they were last applied, the links the
//! top bar shows, the wire's facts, the Wi-Fi networks in range, the meter's name, and the channel the network's
//! worker threads answer on (`crate::net` does the work: interfaces, DHCP, Wi-Fi, the watchers).

use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use crate::keyboard::KbTarget;
use crate::net::{LinkStatus, NetConfig, NetEvent, WifiNet, WireFacts};

pub struct Network {
    /// The settings as they are being set, and as they were last applied (what the settings file keeps): the two
    /// differ while changes wait for APPLY.
    pub config: NetConfig,
    pub applied: NetConfig,
    /// The wired interface as the top bar shows it; refreshed with [`Network::refresh`].
    pub lan: LinkStatus,
    /// The USB Wi-Fi stick's interface; `None` when the meter has none (no second line in the top bar).
    pub wlan: Option<LinkStatus>,
    /// What the last Wi-Fi scan saw, for the page of networks.
    pub wifi_networks: Vec<WifiNet>,
    /// The wire's facts on the meter (where the cable is, its hardware address, what DHCP gave it), and the meter's
    /// name on the network: read with the Hardware figures; none on a simulated clock (a script's pictures are the
    /// same on every machine).
    pub wire: Option<WireFacts>,
    pub host_name: String,
    /// The name the user gave the meter on the network (Settings > Network); blank: its own, `DM858-<serial>`.
    pub host_name_set: String,
    /// The status text the curtain shows.
    pub status: String,
    /// The worker threads' report channel: Apply and the Wi-Fi scan run off the UI thread (they take seconds) and
    /// answer through here; `App::poll_net` picks the answers up.
    pub(super) tx: Sender<NetEvent>,
    pub(super) rx: Receiver<NetEvent>,
    /// An Apply is running (the toast says so until the worker answers).
    pub(super) busy: bool,
    /// When the top bar's link lamps were last refreshed (they track the cable and DHCP every 2 s).
    pub(super) refresh_at: Instant,
    /// The links are a script's (`net`): the host's own are not looked at. With them Wi-Fi's signal, in dBm.
    pub(super) pinned: bool,
    wifi_dbm_pinned: Option<i32>,
}

impl Network {
    pub fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self {
            config: NetConfig::default(),
            applied: NetConfig::default(),
            lan: LinkStatus::default(),
            wlan: None,
            wifi_networks: Vec::new(),
            wire: None,
            host_name: String::new(),
            host_name_set: String::new(),
            status: String::new(),
            tx,
            rx,
            busy: false,
            refresh_at: Instant::now(),
            pinned: false,
            wifi_dbm_pinned: None,
        }
    }

    /// The status text, and the links but where a script pinned them.
    pub fn refresh(&mut self) {
        self.status = self.config.status_text();
        if !self.pinned {
            self.lan = self.config.eth_status();
            self.wlan = self.config.wlan_status();
        }
    }

    /// The links as a script says them (`net`): the wire's address and Wi-Fi's network, address and signal (dBm),
    /// each there or not. They stay so: the machine the script runs on has links of its own, which are not the
    /// meter's.
    pub fn pin(&mut self, lan: Option<&str>, wifi: Option<(&str, &str, Option<i32>)>) {
        let link = |ip: &str| LinkStatus { up: true, ip: ip.to_string() };
        self.pinned = true;
        self.lan = lan.map(link).unwrap_or_default();
        self.wlan = wifi.map(|(_, ip, _)| link(ip));
        self.wifi_dbm_pinned = wifi.and_then(|w| w.2);
        self.config.wifi_on = wifi.is_some();
        if let Some((ssid, ..)) = wifi {
            self.config.wifi_ssid = ssid.to_string();
        }
        // as the links are, so are the settings that made them
        self.applied = self.config.clone();
    }

    /// Wi-Fi's link while Wi-Fi is on, a USB Wi-Fi stick is in and it has joined a network: what the rail's glyph and
    /// the curtain show.
    pub fn wifi_link(&self) -> Option<&LinkStatus> {
        self.wlan.as_ref().filter(|w| self.config.wifi_on && w.up)
    }

    /// The meter's address on the network now: the wire's while it is up with one, else Wi-Fi's while it has joined a
    /// network ([`Network::wifi_link`]). Not the settings' address - with DHCP that is only the template a switch to
    /// Static starts from.
    pub fn address(&self) -> Option<&str> {
        fn up(l: &LinkStatus) -> Option<&str> {
            (l.up && !l.ip.is_empty()).then_some(l.ip.as_str())
        }
        up(&self.lan).or_else(|| self.wifi_link().and_then(up))
    }

    /// Wi-Fi's signal, in dBm, when it is known: the pinned one of a script, else what the system reads (`sys`).
    pub fn wifi_dbm(&self, sys: Option<i32>) -> Option<i32> {
        if self.pinned {
            self.wifi_dbm_pinned
        } else {
            sys
        }
    }

    /// The setting a keyboard types into, where it is one of the network's.
    pub fn field_mut(&mut self, target: KbTarget) -> Option<&mut String> {
        let c = &mut self.config;
        Some(match target {
            KbTarget::Ip => &mut c.ip,
            KbTarget::Mask => &mut c.mask,
            KbTarget::Gw => &mut c.gw,
            KbTarget::Dns => &mut c.dns,
            KbTarget::WifiSsid => &mut c.wifi_ssid,
            KbTarget::WifiPsk => &mut c.wifi_psk,
            // (every target named: a new one is a decision here)
            KbTarget::FileName | KbTarget::HostName => return None,
            KbTarget::ContThreshold | KbTarget::DbRef | KbTarget::DbmOhm | KbTarget::LimitLo | KbTarget::LimitHi => {
                return None
            }
            KbTarget::LimitSteady => return None,
            KbTarget::NtcR25 | KbTarget::NtcBeta | KbTarget::DiodeCal | KbTarget::DiodeSlope => return None,
            KbTarget::RtdR0 | KbTarget::JunctionC => return None,
            KbTarget::Date | KbTarget::Time | KbTarget::UtcOffset => return None,
            KbTarget::PopValue | KbTarget::PopRef | KbTarget::PopPct | KbTarget::PopFloor | KbTarget::PopCount => {
                return None
            }
            KbTarget::CalCrystal => return None,
            KbTarget::UsName(_) | KbTarget::UsUnit(_) | KbTarget::UsIn | KbTarget::UsOut => return None,
        })
    }
}
