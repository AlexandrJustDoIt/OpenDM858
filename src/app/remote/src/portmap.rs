// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The portmapper (RFC 1833, program 100000 version 2) on TCP and UDP: a VXI-11 client asks it for the core channel's
//! port (GETPORT), and VXI-11 discovery broadcasts that question to every instrument on the network over UDP.
//! It knows only this meter's programs; SET and UNSET are refused, CALLIT is not answered.

use std::net::UdpSocket;
use std::sync::Arc;
use std::time::Duration;

use crate::rpc::{self, Call, Reply, Writer};
use crate::socket::Control;
use crate::vxi11::{PROG_ABORT, PROG_CORE, VERSION};

pub const PROG_PORTMAP: u32 = 100_000;
const IPPROTO_TCP: u32 = 6;
const IPPROTO_UDP: u32 = 17;

const NULL: u32 = 0;
const SET: u32 = 1;
const UNSET: u32 = 2;
const GETPORT: u32 = 3;
const DUMP: u32 = 4;
const CALLIT: u32 = 5;

/// The ports this meter's programs are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ports {
    pub portmap: u16,
    pub core: u16,
    pub abort: u16,
}

impl Ports {
    fn mappings(&self) -> [(u32, u32, u32, u32); 4] {
        [
            (PROG_PORTMAP, 2, IPPROTO_TCP, u32::from(self.portmap)),
            (PROG_PORTMAP, 2, IPPROTO_UDP, u32::from(self.portmap)),
            (PROG_CORE, VERSION, IPPROTO_TCP, u32::from(self.core)),
            (PROG_ABORT, VERSION, IPPROTO_TCP, u32::from(self.abort)),
        ]
    }
}

/// One portmapper call.
pub fn call(call: &mut Call, ports: &Ports) -> Reply {
    if call.prog != PROG_PORTMAP {
        return Reply::ProgUnavail;
    }
    if call.vers != 2 {
        return Reply::ProgMismatch(2, 2);
    }
    let mut w = Writer::new();
    match call.proc_ {
        NULL => {}
        SET | UNSET => {
            let a = &mut call.args;
            if (a.u32(), a.u32(), a.u32(), a.u32()).3.is_err() {
                return Reply::GarbageArgs;
            }
            w.bool(false);
        }
        GETPORT => {
            let a = &mut call.args;
            let (Ok(prog), Ok(vers), Ok(prot), Ok(_port)) = (a.u32(), a.u32(), a.u32(), a.u32()) else {
                return Reply::GarbageArgs;
            };
            let port = ports.mappings().iter().find(|m| m.0 == prog && m.1 == vers && m.2 == prot).map_or(0, |m| m.3);
            w.u32(port);
        }
        DUMP => {
            for (prog, vers, prot, port) in ports.mappings() {
                w.bool(true).u32(prog).u32(vers).u32(prot).u32(port);
            }
            w.bool(false);
        }
        _ => return Reply::ProcUnavail,
    }
    Reply::Success(w.into_bytes())
}

/// The UDP side: a datagram a call; CALLIT and what is no call go unanswered.
pub(crate) fn udp_loop(sock: UdpSocket, ports: Ports, ctl: Arc<Control>) {
    let _ = sock.set_read_timeout(Some(Duration::from_millis(200)));
    let mut buf = [0u8; 1500];
    while !ctl.stopped() {
        let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
        let msg = &buf[..n];
        if rpc::parse_call(msg).is_ok_and(|c| c.prog == PROG_PORTMAP && c.proc_ == CALLIT) {
            continue;
        }
        if let Some(r) = rpc::dispatch(msg, |c| call(c, &ports)) {
            let _ = sock.send_to(&r, from);
        }
    }
}

/// One TCP connection: call after call.
pub(crate) fn tcp_connection(mut stream: std::net::TcpStream, ports: Ports, ctl: Arc<Control>) {
    let Some(token) = ctl.register(&stream, 4, 8) else {
        let _ = stream.shutdown(std::net::Shutdown::Both);
        return;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    while let Ok(rec) = rpc::read_record(&mut stream, 4096) {
        match rpc::dispatch(&rec, |c| call(c, &ports)) {
            Some(r) => {
                if rpc::write_record(&mut stream, &r).is_err() {
                    break;
                }
            }
            None => break,
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
    ctl.unregister(token);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::client;

    const PORTS: Ports = Ports { portmap: 111, core: 1024, abort: 1025 };

    fn getport(prog: u32, vers: u32, prot: u32) -> u32 {
        let mut a = Writer::new();
        a.u32(prog).u32(vers).u32(prot).u32(0);
        let msg = client::call(5, PROG_PORTMAP, 2, GETPORT, &a.into_bytes());
        let r = rpc::dispatch(&msg, |c| call(c, &PORTS)).unwrap();
        client::results(&r, 5).unwrap().u32().unwrap()
    }

    #[test]
    fn getport_knows_the_meters_programs() {
        assert_eq!(getport(PROG_CORE, 1, IPPROTO_TCP), 1024);
        assert_eq!(getport(PROG_ABORT, 1, IPPROTO_TCP), 1025);
        assert_eq!(getport(PROG_PORTMAP, 2, IPPROTO_UDP), 111);
        assert_eq!(getport(PROG_CORE, 1, IPPROTO_UDP), 0, "VXI-11 is TCP only");
        assert_eq!(getport(PROG_CORE, 2, IPPROTO_TCP), 0);
        assert_eq!(getport(100_003, 3, IPPROTO_TCP), 0, "no NFS here");
    }

    #[test]
    fn dump_lists_them() {
        let msg = client::call(6, PROG_PORTMAP, 2, DUMP, &[]);
        let r = rpc::dispatch(&msg, |c| call(c, &PORTS)).unwrap();
        let mut res = client::results(&r, 6).unwrap();
        let mut n = 0;
        while res.bool().unwrap() {
            let (prog, _vers, _prot, port) =
                (res.u32().unwrap(), res.u32().unwrap(), res.u32().unwrap(), res.u32().unwrap());
            assert!(port != 0 && [PROG_PORTMAP, PROG_CORE, PROG_ABORT].contains(&prog));
            n += 1;
        }
        assert_eq!(n, 4);
    }

    #[test]
    fn set_is_refused_and_unknowns_answered_as_such() {
        let mut a = Writer::new();
        a.u32(1).u32(1).u32(6).u32(99);
        let msg = client::call(7, PROG_PORTMAP, 2, SET, &a.into_bytes());
        let r = rpc::dispatch(&msg, |c| call(c, &PORTS)).unwrap();
        assert_eq!(client::results(&r, 7).unwrap().bool(), Ok(false));
        let msg = client::call(8, PROG_PORTMAP, 3, NULL, &[]);
        assert!(client::results(&rpc::dispatch(&msg, |c| call(c, &PORTS)).unwrap(), 8).is_err());
        let msg = client::call(9, 42, 2, NULL, &[]);
        assert!(client::results(&rpc::dispatch(&msg, |c| call(c, &PORTS)).unwrap(), 9).is_err());
    }
}
