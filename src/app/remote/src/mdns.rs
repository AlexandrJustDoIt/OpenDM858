// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter announced on the network: DNS-SD over mDNS (RFC 6762, RFC 6763), through `mdns-sd`.
//!
//! VISA tools and LXI discovery browse for `_lxi._tcp`, `_vxi-11._tcp` and `_scpi-raw._tcp`; a browser finds the
//! screen's page as `_http._tcp`. Each service carries the LXI text keys - the maker, the model, the serial number, the
//! firmware - and the meter answers for its host name (`<host>.local`) at its addresses, which follow the network
//! (a DHCP lease, a Wi-Fi network, a USB adapter). A service name another device has already is changed by the
//! library; [`Mdns::resolved`] says the one in use.

use mdns_sd::{DaemonEvent, ServiceDaemon, ServiceInfo};

/// What to announce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announce {
    /// The service instance name (`OpenDM858 DM858 ...`).
    pub name: String,
    /// The host name, without `.local`.
    pub host: String,
    /// The web page's port, the portmapper's (VXI-11), the raw socket's: those that run.
    pub http: Option<u16>,
    pub vxi11: Option<u16>,
    pub socket: Option<u16>,
    /// The LXI text keys: `Manufacturer`, `Model`, `SerialNumber`, `FirmwareVersion`.
    pub txt: Vec<(String, String)>,
}

/// The announcer running.
pub struct Mdns {
    daemon: ServiceDaemon,
    events: mdns_sd::Receiver<DaemonEvent>,
    resolved: String,
    pub announced: Announce,
}

/// A DNS label carries at most 63 bytes; the name is cut on a character's boundary.
fn label(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if out.len() + c.len_utf8() > 63 {
            break;
        }
        out.push(c);
    }
    out
}

impl Mdns {
    /// Starts announcing `a`.
    pub fn start(a: &Announce) -> Result<Self, String> {
        let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS: {e}"))?;
        let events = daemon.monitor().map_err(|e| format!("mDNS: {e}"))?;
        let name = label(&a.name);
        let host = format!("{}.local.", a.host.trim_end_matches(".local").trim_end_matches('.'));
        let mut txt: Vec<(String, String)> = vec![("txtvers".into(), "1".into())];
        txt.extend(a.txt.iter().cloned());
        let services = [
            ("_lxi._tcp.local.", a.http),
            ("_http._tcp.local.", a.http),
            ("_vxi-11._tcp.local.", a.vxi11),
            ("_scpi-raw._tcp.local.", a.socket),
        ];
        for (ty, port) in services {
            let Some(port) = port else { continue };
            let mut props = txt.clone();
            if ty.starts_with("_http") || ty.starts_with("_lxi") {
                props.push(("path".into(), "/".into()));
            }
            let info = ServiceInfo::new(ty, &name, &host, "", port, &props[..])
                .map_err(|e| format!("mDNS {ty}: {e}"))?
                .enable_addr_auto();
            daemon.register(info).map_err(|e| format!("mDNS {ty}: {e}"))?;
        }
        Ok(Self { daemon, events, resolved: name, announced: a.clone() })
    }

    /// The service name in use: the one asked for, or the library's change of it after a conflict.
    pub fn resolved(&mut self) -> &str {
        loop {
            match self.events.try_recv() {
                Ok(DaemonEvent::NameChange(c)) => {
                    // the instance name is the first label of the changed full name
                    if let Some(first) = c.new_name.split("._").next() {
                        self.resolved = first.replace("\\.", ".").to_string();
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        &self.resolved
    }

    /// Stops announcing: the services are withdrawn (goodbye packets) and the daemon's thread ends.
    pub fn stop(self) {
        let _ = self.daemon.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_cut_to_a_dns_label() {
        assert_eq!(label("OpenDM858 DM858 X"), "OpenDM858 DM858 X");
        let long = "é".repeat(40);
        let l = label(&long);
        assert!(l.len() <= 63 && l.len() == 62, "{}", l.len());
        assert!(long.starts_with(&l));
    }
}
