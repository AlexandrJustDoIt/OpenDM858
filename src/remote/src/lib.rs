// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Remote control over the network: the transports that carry SCPI to the meter.
//!
//! - [`socket`]: the raw SCPI socket (port 5025);
//! - [`vxi11`]: VXI-11, what a VISA library opens as `TCPIP::<address>::INSTR`, with [`portmap`], the portmapper
//!   (port 111) that tells clients where it is and answers VXI-11 discovery;
//! - [`mdns`]: the meter announced on the network (DNS-SD over mDNS), for VISA tools and LXI discovery;
//! - [`hub`]: where the transports' threads meet the loop that runs SCPI;
//! - [`framing`] and [`rpc`]: where a message ends, and ONC RPC.
//!
//! None of it knows what a measurement is: messages go into the [`hub::Hub`] and responses come out. The servers
//! run on threads of their own; [`Servers::stop`] closes the listeners and every connection.


pub mod framing;
pub mod hub;
pub mod mdns;
pub mod portmap;
pub mod rpc;
pub mod socket;
pub mod vxi11;

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::sync::Arc;
use std::thread::JoinHandle;

pub use hub::{Event, Hub, Kind, Peer, SessionId};
pub use socket::Limits;

/// Which servers run, on which ports (0: any free one, for tests).
#[derive(Clone, Debug)]
pub struct Config {
    pub bind: IpAddr,
    /// The raw socket's port, or none.
    pub socket: Option<u16>,
    /// VXI-11: the portmapper's, the core channel's and the abort channel's ports, or none.
    pub vxi11: Option<portmap::Ports>,
    pub limits: Limits,
}

impl Config {
    /// The meter's: the socket on 5025, the portmapper on 111, VXI-11's channels on 1024 and 1025, every address.
    pub fn meter() -> Self {
        Self {
            bind: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            socket: Some(5025),
            vxi11: Some(portmap::Ports { portmap: 111, core: 1024, abort: 1025 }),
            limits: Limits::default(),
        }
    }
}

/// The ports the servers listen on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bound {
    pub socket: Option<u16>,
    pub vxi11: Option<portmap::Ports>,
}

/// The servers running.
pub struct Servers {
    ctl: Arc<socket::Control>,
    threads: Vec<JoinHandle<()>>,
    pub bound: Bound,
    /// What could not start (a port taken, a port only root may have).
    pub errors: Vec<String>,
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> Option<JoinHandle<()>> {
    std::thread::Builder::new().name(name.into()).spawn(f).ok()
}

impl Servers {
    /// Starts the servers `cfg` asks for, on `hub`.
    pub fn start(hub: Arc<Hub>, cfg: &Config) -> Self {
        let ctl = socket::Control::new();
        let mut s = Self { ctl: Arc::clone(&ctl), threads: Vec::new(), bound: Bound::default(), errors: Vec::new() };
        if let Some(port) = cfg.socket {
            match TcpListener::bind(SocketAddr::new(cfg.bind, port)) {
                Ok(l) => {
                    s.bound.socket = l.local_addr().ok().map(|a| a.port());
                    let (hub, ctl2, limits) = (Arc::clone(&hub), Arc::clone(&ctl), cfg.limits);
                    s.threads.extend(spawn("scpi-socket", move || {
                        let c = Arc::clone(&ctl2);
                        socket::accept_loop(l, ctl2, move |stream, addr| {
                            socket::client(stream, addr, Arc::clone(&hub), Arc::clone(&c), limits)
                        })
                    }));
                }
                Err(e) => s.errors.push(format!("SCPI socket, port {port}: {e}")),
            }
        }
        if let Some(want) = cfg.vxi11 {
            s.start_vxi11(&hub, cfg, want);
        }
        s
    }

    fn start_vxi11(&mut self, hub: &Arc<Hub>, cfg: &Config, want: portmap::Ports) {
        let bind = |port: u16| TcpListener::bind(SocketAddr::new(cfg.bind, port));
        let (core, abort) = match (bind(want.core), bind(want.abort)) {
            (Ok(c), Ok(a)) => (c, a),
            (Err(e), _) | (_, Err(e)) => {
                self.errors.push(format!("VXI-11, ports {} and {}: {e}", want.core, want.abort));
                return;
            }
        };
        let port = |l: &TcpListener| l.local_addr().map(|a| a.port()).unwrap_or(0);
        let (core_port, abort_port) = (port(&core), port(&abort));
        let pm_tcp = bind(want.portmap);
        let pm_port = pm_tcp.as_ref().ok().map_or(0, port);
        let pm_udp = UdpSocket::bind(SocketAddr::new(cfg.bind, if pm_port != 0 { pm_port } else { want.portmap }));
        let ports = portmap::Ports { portmap: pm_port, core: core_port, abort: abort_port };
        let dev = vxi11::Device::new(Arc::clone(hub), abort_port, cfg.limits);
        let ctl = &self.ctl;
        {
            let (dev, ctl) = (Arc::clone(&dev), Arc::clone(ctl));
            self.threads.extend(spawn("vxi11-core", move || {
                let c = Arc::clone(&ctl);
                socket::accept_loop(core, ctl, move |s, a| {
                    vxi11::core_connection(s, a, Arc::clone(&dev), Arc::clone(&c))
                })
            }));
        }
        {
            let (dev, ctl) = (Arc::clone(&dev), Arc::clone(ctl));
            self.threads.extend(spawn("vxi11-abort", move || {
                let c = Arc::clone(&ctl);
                socket::accept_loop(abort, ctl, move |s, _| {
                    vxi11::abort_connection(s, Arc::clone(&dev), Arc::clone(&c))
                })
            }));
        }
        match pm_tcp {
            Ok(l) => {
                let ctl = Arc::clone(ctl);
                self.threads.extend(spawn("portmap-tcp", move || {
                    let c = Arc::clone(&ctl);
                    socket::accept_loop(l, ctl, move |s, _| portmap::tcp_connection(s, ports, Arc::clone(&c)))
                }));
            }
            Err(e) => self.errors.push(format!("portmapper TCP, port {}: {e}", want.portmap)),
        }
        match pm_udp {
            Ok(u) => {
                let ctl = Arc::clone(ctl);
                self.threads.extend(spawn("portmap-udp", move || portmap::udp_loop(u, ports, ctl)));
            }
            Err(e) => self.errors.push(format!("portmapper UDP, port {}: {e}", want.portmap)),
        }
        self.bound.vxi11 = Some(ports);
    }

    /// Stops the servers: the listeners close, every connection ends, and the threads are joined.
    pub fn stop(self) {
        self.ctl.stop.store(true, std::sync::atomic::Ordering::Release);
        self.ctl.shutdown_all();
        for t in self.threads {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests;
