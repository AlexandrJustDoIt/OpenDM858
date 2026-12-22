// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Remote control by programs: SCPI over the network, turned from the meter's loop.
//!
//! The servers (`opendm858-remote`: the raw socket on 5025, VXI-11 with its portmapper) run on threads of their own
//! and hand what clients send to a hub; each turn of the loop gives it to the executor (`opendm858_dmm::scpi`), which
//! acts on the app as its own controls do, and hands the responses back. The servers run while the setting has them
//! on (Settings > Network); the language is the setting's too.

use log::{error, info, warn};
use std::sync::Arc;

use opendm858_dmm::scpi::{Executor, Input, Output};
use opendm858_remote::mdns::{Announce, Mdns};
use opendm858_remote::{Config, Event, Hub, Servers};

use crate::app::{App, Remote};

/// The SCPI servers and their executor, and the meter's announcement on the network.
pub struct Scpi {
    hub: Arc<Hub>,
    servers: Option<Servers>,
    exec: Executor,
    /// The servers to run; `None`: SCPI is off on the command line.
    cfg: Option<Config>,
    /// The web page's port, where mDNS may announce the meter (the meter's own loop); `None`: no announcing (a PC).
    web: Option<u16>,
    mdns: Option<Mdns>,
    mdns_at: std::time::Instant,
}

impl Scpi {
    /// `web`: the screen's web page's port, for mDNS to announce (none: mDNS stays off).
    pub fn new(cfg: Option<Config>, app: &App, web: Option<u16>) -> Self {
        Self {
            hub: Hub::new(),
            servers: None,
            exec: Executor::new(app.programs.language),
            cfg,
            web,
            mdns: None,
            mdns_at: std::time::Instant::now(),
        }
    }

    /// What mDNS should announce now; `None`: nothing (off, or no host name yet).
    fn announce(&self, app: &App) -> Option<Announce> {
        let web = self.web?;
        if !app.programs.mdns.on || app.network.host_name.is_empty() {
            return None;
        }
        let id = app.identity();
        let bound = self.servers.as_ref().map(|s| s.bound).unwrap_or_default();
        Some(Announce {
            name: app.service_name(),
            host: app.network.host_name.clone(),
            http: Some(web),
            vxi11: bound.vxi11.map(|p| p.portmap),
            socket: bound.socket,
            txt: vec![
                ("Manufacturer".into(), id.manufacturer),
                ("Model".into(), id.model),
                ("SerialNumber".into(), id.serial),
                ("FirmwareVersion".into(), id.firmware),
            ],
        })
    }

    /// mDNS as the settings and the servers have it: started, changed or stopped (looked at every two seconds).
    fn follow_mdns(&mut self, app: &mut App) {
        if self.mdns_at.elapsed() < std::time::Duration::from_secs(2) {
            return;
        }
        self.mdns_at = std::time::Instant::now();
        let want = self.announce(app);
        if self.mdns.as_ref().map(|m| &m.announced) != want.as_ref() {
            if let Some(m) = self.mdns.take() {
                m.stop();
            }
            if let Some(a) = want {
                match Mdns::start(&a) {
                    Ok(m) => self.mdns = Some(m),
                    Err(e) => warn!("{e}"),
                }
            }
        }
        let resolved = self.mdns.as_mut().map_or_else(String::new, |m| m.resolved().to_string());
        if resolved != app.programs.mdns.resolved {
            app.programs.mdns.resolved = resolved;
        }
    }

    fn start(&mut self, app: &mut App) {
        let Some(cfg) = self.cfg.as_ref() else { return };
        let s = Servers::start(Arc::clone(&self.hub), cfg);
        for e in &s.errors {
            error!("SCPI: {e}");
        }
        if let Some(p) = s.bound.socket {
            info!("SCPI on port {p}");
        }
        if let Some(v) = s.bound.vxi11 {
            info!("VXI-11 on port {} (portmapper {}, abort {})", v.core, v.portmap, v.abort);
        }
        app.programs.errors = s.errors.clone();
        self.servers = Some(s);
    }

    /// One turn: the setting followed, what the clients sent run, the responses handed back.
    pub fn turn(&mut self, app: &mut App, frame: Option<(&[u32], usize)>) {
        if app.programs.on != self.servers.is_some() {
            if app.programs.on {
                self.start(app);
            } else if let Some(s) = self.servers.take() {
                // the connections end: their sessions close, and the meter is the panel's again
                s.stop();
                app.programs.errors.clear();
            }
        }
        if self.exec.language() != app.programs.language {
            self.exec.set_language(app.programs.language);
        }
        self.follow_mdns(app);
        let events = self.hub.take_events();
        let comings = events.iter().any(|(_, e)| matches!(e, Event::Opened | Event::Closed));
        let local = app.take_local_ask();
        if events.is_empty() && !local && !self.exec.busy() && self.exec.sessions() == 0 {
            return;
        }
        // who is connected, before the events: the last one gone hands the meter back, and says so as it is now
        if comings {
            app.programs.peers = self
                .hub
                .peers()
                .into_iter()
                .map(|p| {
                    (p.address, if p.kind == opendm858_remote::hub::Kind::Vxi11 { "VXI-11" } else { "the socket" })
                })
                .collect();
        }
        {
            let mut inst = Remote { app: &mut *app, frame };
            for (s, e) in events {
                let input = match e {
                    Event::Opened => Input::Opened,
                    Event::Message { bytes, interrupted } => Input::Message { bytes, interrupted },
                    Event::Overflow => Input::Overflow,
                    Event::Trigger => Input::Trigger,
                    Event::Clear => Input::Clear,
                    Event::Remote => Input::Remote,
                    Event::Local => Input::Local,
                    Event::Unterminated => Input::Unterminated,
                    Event::Closed => Input::Closed,
                };
                self.exec.input(s, input, &mut inst);
            }
            if local && !self.exec.local(&mut inst) {
                inst.app.toast = "LOCAL is locked out by the program".into();
            }
            self.exec.poll(&mut inst);
        }
        for o in self.exec.outputs() {
            match o {
                Output::Done { session, response } => self.hub.done(session, response),
                Output::Cleared(s) => self.hub.cleared(s),
            }
        }
        for id in self.hub.ids() {
            self.hub.set_stb(id, self.exec.stb(id));
        }
    }
}

/// The servers the command line asks for: `scpi` is the socket's address (`off`: no SCPI at all), `vxi11` the
/// portmapper's port (`off`: no VXI-11); `meter` gives the meter's defaults - every address, 5025, and VXI-11 on 111
/// - where a PC's are this machine only, and no VXI-11 (port 111 is root's).
pub fn config(scpi: Option<&str>, vxi11: Option<&str>, meter: bool) -> Option<Config> {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    let mut cfg = Config::meter();
    if !meter {
        cfg.bind = IpAddr::V4(Ipv4Addr::LOCALHOST);
        cfg.vxi11 = None;
    }
    match scpi.map(str::trim) {
        Some("off") => return None,
        Some(a) => match a.parse::<SocketAddr>() {
            Ok(addr) => {
                cfg.bind = addr.ip();
                cfg.socket = Some(addr.port());
            }
            Err(_) => warn!("--scpi {a}: not an address (host:port)"),
        },
        None => {}
    }
    match vxi11.map(str::trim) {
        Some("off") => cfg.vxi11 = None,
        Some(p) => match p.parse::<u16>() {
            // a port of its own for the portmapper: the channels take any free ones it tells
            Ok(port) => cfg.vxi11 = Some(opendm858_remote::portmap::Ports { portmap: port, core: 0, abort: 0 }),
            Err(_) => warn!("--vxi11 {p}: not a port"),
        },
        None => {}
    }
    Some(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_picks_the_servers() {
        let m = config(None, None, true).unwrap();
        assert_eq!(m.socket, Some(5025));
        assert_eq!(m.vxi11.unwrap().portmap, 111);
        assert!(m.bind.is_unspecified());
        let pc = config(None, None, false).unwrap();
        assert!(pc.bind.is_loopback());
        assert!(pc.vxi11.is_none());
        let pc = config(Some("0.0.0.0:5555"), Some("1111"), false).unwrap();
        assert_eq!(pc.socket, Some(5555));
        assert_eq!(pc.vxi11.unwrap().portmap, 1111);
        assert!(config(Some("off"), None, true).is_none());
        assert!(config(None, Some("off"), true).unwrap().vxi11.is_none());
    }
}
