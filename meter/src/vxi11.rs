// SPDX-License-Identifier: GPL-2.0-or-later

//! The remote-control transports: VXI-11 (ONC RPC: the portmapper on TCP+UDP 111 - which is what
//! VXI-11 discovery broadcasts to - the core channel and the abort channel) and the raw SCPI socket
//! (port 5025, one line in, one line out). Both hand program messages to the one SCPI engine
//! (`remote.rs`) on the main loop, so they speak the same command set and share its state.
//!
//! VXI-11 core procedures: create_link, device_write, device_read, device_readstb, device_trigger,
//! device_clear, device_remote, device_local, device_lock, device_unlock, destroy_link (and
//! device_enable_srq/create_intr_chan/device_docmd answered "not supported").

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::remote::{Msg, Scpi, Shared};

pub const PROG_PORTMAP: u32 = 100_000;
pub const PROG_CORE: u32 = 0x0607AF;
pub const PROG_ABORT: u32 = 0x0607B0;
const IPPROTO_TCP: u32 = 6;
const IPPROTO_UDP: u32 = 17;

/// Which servers run, on which ports.
#[derive(Clone, Copy, Debug)]
pub struct Ports {
    /// The raw SCPI socket (5025), or none.
    pub socket: Option<u16>,
    /// VXI-11: (portmapper 111, core channel 1024; the abort channel is the next port), or none.
    pub vxi11: Option<(u16, u16)>,
}

/// Starts the servers; the engine they feed runs on the main loop.
pub fn start(ports: Ports) -> Scpi {
    let (tx, rx) = mpsc::channel();
    let shared = Arc::new(Shared { stb: AtomicU8::new(0) });
    let lock = Arc::new(Lock { owner: Mutex::new(None), next: AtomicU32::new(1) });
    if let Some(p) = ports.socket {
        match TcpListener::bind(("0.0.0.0", p)) {
            Ok(l) => {
                eprintln!("opendm858: SCPI socket on port {p}");
                let tx = tx.clone();
                let _ = std::thread::Builder::new().name("scpi-socket".into()).spawn(move || {
                    for c in l.incoming().flatten() {
                        let tx = tx.clone();
                        let _ = std::thread::spawn(move || socket_client(c, tx));
                    }
                });
            }
            Err(e) => eprintln!("opendm858: SCPI socket port {p}: {e}"),
        }
    }
    if let Some((pm, core)) = ports.vxi11 {
        let abort = core.wrapping_add(1);
        // the core channel and the abort channel first: the portmapper announces them
        match TcpListener::bind(("0.0.0.0", core)) {
            Ok(l) => {
                let (tx, shared, lock) = (tx.clone(), Arc::clone(&shared), Arc::clone(&lock));
                let _ = std::thread::Builder::new().name("vxi11-core".into()).spawn(move || {
                    for c in l.incoming().flatten() {
                        let (tx, shared, lock) = (tx.clone(), Arc::clone(&shared), Arc::clone(&lock));
                        let _ = std::thread::spawn(move || core_client(c, tx, shared, lock, abort));
                    }
                });
            }
            Err(e) => eprintln!("opendm858: VXI-11 core port {core}: {e}"),
        }
        if let Ok(l) = TcpListener::bind(("0.0.0.0", abort)) {
            let _ = std::thread::Builder::new().name("vxi11-abort".into()).spawn(move || {
                for c in l.incoming().flatten() {
                    let _ = std::thread::spawn(move || rpc_tcp_loop(c, |call| abort_call(call)));
                }
            });
        }
        match TcpListener::bind(("0.0.0.0", pm)) {
            Ok(l) => {
                let _ = std::thread::Builder::new().name("portmap-tcp".into()).spawn(move || {
                    for c in l.incoming().flatten() {
                        let _ = std::thread::spawn(move || rpc_tcp_loop(c, |call| portmap_call(call, pm, core)));
                    }
                });
            }
            Err(e) => eprintln!("opendm858: portmapper TCP port {pm}: {e}"),
        }
        match UdpSocket::bind(("0.0.0.0", pm)) {
            Ok(u) => {
                let _ = std::thread::Builder::new().name("portmap-udp".into()).spawn(move || {
                    let mut buf = [0u8; 1500];
                    while let Ok((n, from)) = u.recv_from(&mut buf) {
                        if let Some(reply) = rpc_dispatch(&buf[..n], |call| portmap_call(call, pm, core)) {
                            let _ = u.send_to(&reply, from);
                        }
                    }
                });
                eprintln!("opendm858: VXI-11 on port {core} (portmapper {pm} TCP+UDP, abort {abort})");
            }
            Err(e) => eprintln!("opendm858: portmapper UDP port {pm}: {e}"),
        }
    }
    Scpi::new(rx, shared)
}

// ------------------------------------------------------------------ the raw socket

/// One client of the SCPI socket: a line in, the answer line out (nothing for a command).
fn socket_client(c: TcpStream, tx: Sender<Msg>) {
    let mut out = match c.try_clone() {
        Ok(o) => o,
        Err(_) => return,
    };
    let mut r = std::io::BufReader::new(c);
    let mut line = String::new();
    loop {
        line.clear();
        match std::io::BufRead::read_line(&mut r, &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = line.trim_end_matches(['\r', '\n']).to_string();
        if text.trim().is_empty() {
            continue;
        }
        let (rtx, rrx) = mpsc::channel();
        if tx.send(Msg::Line { text, reply: rtx }).is_err() {
            break;
        }
        // a measurement can take a while (SAMP:COUN 1000 ...): wait for the engine
        match rrx.recv() {
            Ok(a) if !a.is_empty() => {
                if out.write_all(format!("{a}\n").as_bytes()).is_err() {
                    break;
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
}

// ------------------------------------------------------------------ ONC RPC

/// XDR reading.
struct Xdr<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Xdr<'a> {
    fn u32(&mut self) -> Option<u32> {
        let v = self.b.get(self.i..self.i + 4)?;
        self.i += 4;
        Some(u32::from_be_bytes([v[0], v[1], v[2], v[3]]))
    }
    fn opaque(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        let v = self.b.get(self.i..self.i + n)?;
        self.i += n + (4 - n % 4) % 4;
        Some(v)
    }
}

fn put(o: &mut Vec<u8>, v: u32) {
    o.extend_from_slice(&v.to_be_bytes());
}

fn put_opaque(o: &mut Vec<u8>, d: &[u8]) {
    put(o, d.len() as u32);
    o.extend_from_slice(d);
    o.extend(std::iter::repeat(0).take((4 - d.len() % 4) % 4));
}

/// A decoded RPC call.
struct Call<'a> {
    prog: u32,
    vers: u32,
    proc_: u32,
    args: Xdr<'a>,
}

/// What a program answers: the results, or a reason the call cannot be served.
enum Answer {
    Ok(Vec<u8>),
    ProgUnavail,
    ProcUnavail,
    ProgMismatch(u32, u32),
    GarbageArgs,
}

/// Parses a call message, runs `f` on it and builds the reply message.
fn rpc_dispatch(msg: &[u8], f: impl FnOnce(&mut Call) -> Answer) -> Option<Vec<u8>> {
    let mut x = Xdr { b: msg, i: 0 };
    let xid = x.u32()?;
    if x.u32()? != 0 {
        return None; // not a CALL
    }
    let rpcvers = x.u32()?;
    let prog = x.u32()?;
    let vers = x.u32()?;
    let proc_ = x.u32()?;
    let _cred_flavor = x.u32()?;
    x.opaque()?;
    let _verf_flavor = x.u32()?;
    x.opaque()?;
    let mut o = Vec::with_capacity(64);
    put(&mut o, xid);
    put(&mut o, 1); // REPLY
    if rpcvers != 2 {
        put(&mut o, 1); // MSG_DENIED
        put(&mut o, 0); // RPC_MISMATCH
        put(&mut o, 2);
        put(&mut o, 2);
        return Some(o);
    }
    put(&mut o, 0); // MSG_ACCEPTED
    put(&mut o, 0); // verifier AUTH_NONE
    put(&mut o, 0);
    let mut call = Call { prog, vers, proc_, args: x };
    match f(&mut call) {
        Answer::Ok(results) => {
            put(&mut o, 0); // SUCCESS
            o.extend_from_slice(&results);
        }
        Answer::ProgUnavail => put(&mut o, 1),
        Answer::ProgMismatch(lo, hi) => {
            put(&mut o, 2);
            put(&mut o, lo);
            put(&mut o, hi);
        }
        Answer::ProcUnavail => put(&mut o, 3),
        Answer::GarbageArgs => put(&mut o, 4),
    }
    Some(o)
}

/// Reads one RPC record (record marking: fragments with a 31-bit length, the last one flagged).
fn read_record(s: &mut TcpStream) -> Option<Vec<u8>> {
    let mut rec = Vec::new();
    loop {
        let mut h = [0u8; 4];
        s.read_exact(&mut h).ok()?;
        let h = u32::from_be_bytes(h);
        let len = (h & 0x7FFF_FFFF) as usize;
        if len > 4 * 1024 * 1024 {
            return None;
        }
        let start = rec.len();
        rec.resize(start + len, 0);
        s.read_exact(&mut rec[start..]).ok()?;
        if h & 0x8000_0000 != 0 {
            return Some(rec);
        }
    }
}

fn write_record(s: &mut TcpStream, msg: &[u8]) -> std::io::Result<()> {
    let mut o = Vec::with_capacity(msg.len() + 4);
    put(&mut o, 0x8000_0000 | msg.len() as u32);
    o.extend_from_slice(msg);
    s.write_all(&o)?;
    s.flush()
}

/// A TCP RPC connection: call after call through `f`.
fn rpc_tcp_loop(mut s: TcpStream, mut f: impl FnMut(&mut Call) -> Answer) {
    while let Some(msg) = read_record(&mut s) {
        match rpc_dispatch(&msg, &mut f) {
            Some(reply) => {
                if write_record(&mut s, &reply).is_err() {
                    break;
                }
            }
            None => break,
        }
    }
}

/// The portmapper (program 100000, version 2): NULL, GETPORT and DUMP - what VXI-11 clients and
/// their discovery (a UDP broadcast of GETPORT) use.
fn portmap_call(call: &mut Call, pm: u16, core: u16) -> Answer {
    if call.prog != PROG_PORTMAP {
        return Answer::ProgUnavail;
    }
    if call.vers != 2 {
        return Answer::ProgMismatch(2, 2);
    }
    match call.proc_ {
        0 => Answer::Ok(Vec::new()),
        3 => {
            let (Some(prog), Some(_vers), Some(prot)) = (call.args.u32(), call.args.u32(), call.args.u32()) else {
                return Answer::GarbageArgs;
            };
            let port = match (prog, prot) {
                (PROG_CORE, IPPROTO_TCP) => core as u32,
                (PROG_ABORT, IPPROTO_TCP) => core as u32 + 1,
                (PROG_PORTMAP, IPPROTO_TCP) | (PROG_PORTMAP, IPPROTO_UDP) => pm as u32,
                _ => 0,
            };
            let mut o = Vec::new();
            put(&mut o, port);
            Answer::Ok(o)
        }
        4 => {
            let mut o = Vec::new();
            for (prog, vers, prot, port) in [
                (PROG_PORTMAP, 2, IPPROTO_TCP, pm as u32),
                (PROG_PORTMAP, 2, IPPROTO_UDP, pm as u32),
                (PROG_CORE, 1, IPPROTO_TCP, core as u32),
                (PROG_ABORT, 1, IPPROTO_TCP, core as u32 + 1),
            ] {
                put(&mut o, 1); // value follows
                for v in [prog, vers, prot, port] {
                    put(&mut o, v);
                }
            }
            put(&mut o, 0);
            Answer::Ok(o)
        }
        _ => Answer::ProcUnavail,
    }
}

/// The abort channel: device_abort answers "no error" (a running query ends with its deadline).
fn abort_call(call: &mut Call) -> Answer {
    if call.prog != PROG_ABORT {
        return Answer::ProgUnavail;
    }
    match call.proc_ {
        0 => Answer::Ok(Vec::new()),
        1 => {
            let mut o = Vec::new();
            put(&mut o, 0);
            Answer::Ok(o)
        }
        _ => Answer::ProcUnavail,
    }
}

// ------------------------------------------------------------------ the VXI-11 core channel

/// The device lock of VXI-11 (device_lock / create_link lockDevice): one link at a time.
struct Lock {
    owner: Mutex<Option<u32>>,
    next: AtomicU32,
}

const ERR_NONE: u32 = 0;
const ERR_NOT_ACCESSIBLE: u32 = 3;
const ERR_INVALID_LINK: u32 = 4;
const ERR_PARAM: u32 = 5;
const ERR_NOT_SUPPORTED: u32 = 8;
const ERR_LOCKED: u32 = 11;
const ERR_NO_LOCK: u32 = 12;
const ERR_TIMEOUT: u32 = 15;

const FLAG_END: u32 = 0x08;
const REASON_REQCNT: u32 = 1;
const REASON_END: u32 = 4;

/// One TCP connection of the core channel and its links.
struct Link {
    lid: u32,
    input: Vec<u8>,
    output: VecDeque<u8>,
    pending: VecDeque<Receiver<String>>,
}

fn core_client(mut s: TcpStream, tx: Sender<Msg>, shared: Arc<Shared>, lock: Arc<Lock>, abort: u16) {
    let mut links: Vec<Link> = Vec::new();
    while let Some(msg) = read_record(&mut s) {
        let reply = rpc_dispatch(&msg, |call| core_call(call, &mut links, &tx, &shared, &lock, abort));
        match reply {
            Some(r) => {
                if write_record(&mut s, &r).is_err() {
                    break;
                }
            }
            None => break,
        }
    }
    // the connection is gone: its links (and their lock) with it
    let mut owner = lock.owner.lock().unwrap_or_else(|e| e.into_inner());
    if owner.is_some_and(|o| links.iter().any(|l| l.lid == o)) {
        *owner = None;
        let _ = tx.send(Msg::Lock(false));
    }
}

fn err_only(e: u32) -> Answer {
    let mut o = Vec::new();
    put(&mut o, e);
    Answer::Ok(o)
}

fn core_call(call: &mut Call, links: &mut Vec<Link>, tx: &Sender<Msg>, shared: &Shared, lock: &Lock, abort: u16) -> Answer {
    if call.prog != PROG_CORE {
        return Answer::ProgUnavail;
    }
    if call.vers != 1 {
        return Answer::ProgMismatch(1, 1);
    }
    let a = &mut call.args;
    match call.proc_ {
        0 => Answer::Ok(Vec::new()),
        // create_link(clientId, lockDevice, lock_timeout, device)
        10 => {
            let (Some(_client), Some(lock_device), Some(_lock_timeout)) = (a.u32(), a.u32(), a.u32()) else {
                return Answer::GarbageArgs;
            };
            let device = a.opaque().map(|d| String::from_utf8_lossy(d).to_ascii_lowercase()).unwrap_or_default();
            let mut o = Vec::new();
            // the meter is inst0 and nothing else (inst1, gpib0,... do not exist)
            if !device_exists(&device) {
                for v in [ERR_NOT_ACCESSIBLE, 0, 0, 0] {
                    put(&mut o, v);
                }
                return Answer::Ok(o);
            }
            let lid = lock.next.fetch_add(1, Ordering::Relaxed);
            if lock_device != 0 {
                let mut owner = lock.owner.lock().unwrap_or_else(|e| e.into_inner());
                if owner.is_some() {
                    for v in [ERR_LOCKED, 0, 0, 0] {
                        put(&mut o, v);
                    }
                    return Answer::Ok(o);
                }
                *owner = Some(lid);
                let _ = tx.send(Msg::Lock(true));
            }
            links.push(Link { lid, input: Vec::new(), output: VecDeque::new(), pending: VecDeque::new() });
            for v in [ERR_NONE, lid, abort as u32, 64 * 1024] {
                put(&mut o, v);
            }
            Answer::Ok(o)
        }
        // device_write(lid, io_timeout, lock_timeout, flags, data)
        11 => {
            let (Some(lid), Some(_io), Some(_lt), Some(flags)) = (a.u32(), a.u32(), a.u32(), a.u32()) else {
                return Answer::GarbageArgs;
            };
            let Some(data) = a.opaque() else { return Answer::GarbageArgs };
            if locked_by_other(lock, lid) {
                return write_reply(ERR_LOCKED, 0);
            }
            let Some(link) = links.iter_mut().find(|l| l.lid == lid) else {
                return write_reply(ERR_INVALID_LINK, 0);
            };
            link.input.extend_from_slice(data);
            let ends = flags & FLAG_END != 0 || data.ends_with(b"\n");
            if ends {
                let text = String::from_utf8_lossy(&link.input).trim().to_string();
                link.input.clear();
                if !text.is_empty() {
                    let (rtx, rrx) = mpsc::channel();
                    let _ = tx.send(Msg::Line { text, reply: rtx });
                    link.pending.push_back(rrx);
                }
            }
            write_reply(ERR_NONE, data.len() as u32)
        }
        // device_read(lid, requestSize, io_timeout, lock_timeout, flags, termChar)
        12 => {
            let (Some(lid), Some(size), Some(io_timeout), Some(_lt), Some(_flags), Some(_term)) =
                (a.u32(), a.u32(), a.u32(), a.u32(), a.u32(), a.u32())
            else {
                return Answer::GarbageArgs;
            };
            let Some(link) = links.iter_mut().find(|l| l.lid == lid) else {
                return read_reply(ERR_INVALID_LINK, 0, &[]);
            };
            // collect answers until there is something to send or the timeout runs out
            let deadline = std::time::Instant::now() + Duration::from_millis(io_timeout.clamp(1, 600_000) as u64);
            while link.output.is_empty() {
                let Some(rx) = link.pending.front() else { break };
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                match rx.recv_timeout(left) {
                    Ok(answer) => {
                        link.pending.pop_front();
                        if !answer.is_empty() {
                            link.output.extend(answer.bytes());
                            link.output.push_back(b'\n');
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        link.pending.pop_front();
                    }
                }
            }
            if link.output.is_empty() {
                return read_reply(ERR_TIMEOUT, 0, &[]);
            }
            let n = (size.max(1) as usize).min(link.output.len());
            let chunk: Vec<u8> = link.output.drain(..n).collect();
            let reason = if link.output.is_empty() { REASON_END } else { REASON_REQCNT };
            read_reply(ERR_NONE, reason, &chunk)
        }
        // device_readstb(lid, flags, lock_timeout, io_timeout)
        13 => {
            let Some(lid) = a.u32() else { return Answer::GarbageArgs };
            let Some(link) = links.iter_mut().find(|l| l.lid == lid) else {
                return stb_reply(ERR_INVALID_LINK, 0);
            };
            // what this link wrote is executed first (the status reflects it, as on an instrument -
            // a short wait; a long measurement still running counts as not yet done)
            let deadline = std::time::Instant::now() + Duration::from_millis(500);
            while let Some(rx) = link.pending.front() {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                match rx.recv_timeout(left) {
                    Ok(answer) => {
                        link.pending.pop_front();
                        if !answer.is_empty() {
                            link.output.extend(answer.bytes());
                            link.output.push_back(b'\n');
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        link.pending.pop_front();
                    }
                }
            }
            let mut stb = shared.stb.load(Ordering::Relaxed);
            if !link.output.is_empty() {
                stb |= 0x10;
            }
            stb_reply(ERR_NONE, stb)
        }
        // device_trigger(lid, ...) = *TRG
        14 => {
            let Some(lid) = a.u32() else { return Answer::GarbageArgs };
            if !links.iter().any(|l| l.lid == lid) {
                return err_only(ERR_INVALID_LINK);
            }
            if locked_by_other(lock, lid) {
                return err_only(ERR_LOCKED);
            }
            let (rtx, rrx) = mpsc::channel();
            let _ = tx.send(Msg::Trigger { reply: rtx });
            let _ = rrx.recv_timeout(Duration::from_secs(5));
            err_only(ERR_NONE)
        }
        // device_clear(lid, ...): the link's buffers and the engine's queue
        15 => {
            let Some(lid) = a.u32() else { return Answer::GarbageArgs };
            let Some(link) = links.iter_mut().find(|l| l.lid == lid) else { return err_only(ERR_INVALID_LINK) };
            link.input.clear();
            link.output.clear();
            link.pending.clear();
            let _ = tx.send(Msg::Clear);
            err_only(ERR_NONE)
        }
        // device_remote / device_local
        16 | 17 => {
            let Some(lid) = a.u32() else { return Answer::GarbageArgs };
            if !links.iter().any(|l| l.lid == lid) {
                return err_only(ERR_INVALID_LINK);
            }
            let _ = tx.send(if call.proc_ == 16 { Msg::Remote } else { Msg::Local });
            err_only(ERR_NONE)
        }
        // device_lock(lid, flags, lock_timeout)
        18 => {
            let Some(lid) = a.u32() else { return Answer::GarbageArgs };
            if !links.iter().any(|l| l.lid == lid) {
                return err_only(ERR_INVALID_LINK);
            }
            let mut owner = lock.owner.lock().unwrap_or_else(|e| e.into_inner());
            match *owner {
                Some(o) if o != lid => err_only(ERR_LOCKED),
                _ => {
                    *owner = Some(lid);
                    let _ = tx.send(Msg::Lock(true));
                    err_only(ERR_NONE)
                }
            }
        }
        // device_unlock(lid)
        19 => {
            let Some(lid) = a.u32() else { return Answer::GarbageArgs };
            let mut owner = lock.owner.lock().unwrap_or_else(|e| e.into_inner());
            if *owner != Some(lid) {
                return err_only(ERR_NO_LOCK);
            }
            *owner = None;
            let _ = tx.send(Msg::Lock(false));
            err_only(ERR_NONE)
        }
        // device_enable_srq, device_docmd, create_intr_chan, destroy_intr_chan
        20 | 22 | 25 | 26 => {
            if call.proc_ == 22 {
                let mut o = Vec::new();
                put(&mut o, ERR_NOT_SUPPORTED);
                put_opaque(&mut o, &[]);
                return Answer::Ok(o);
            }
            err_only(ERR_NOT_SUPPORTED)
        }
        // destroy_link(lid)
        23 => {
            let Some(lid) = a.u32() else { return Answer::GarbageArgs };
            let before = links.len();
            links.retain(|l| l.lid != lid);
            if links.len() == before {
                return err_only(ERR_INVALID_LINK);
            }
            let mut owner = lock.owner.lock().unwrap_or_else(|e| e.into_inner());
            if *owner == Some(lid) {
                *owner = None;
                let _ = tx.send(Msg::Lock(false));
            }
            err_only(ERR_NONE)
        }
        _ => {
            let _ = ERR_PARAM;
            Answer::ProcUnavail
        }
    }
}

/// The one device the meter offers over VXI-11 (the name was lowercased).
fn device_exists(name: &str) -> bool {
    name.trim_end_matches(' ') == "inst0"
}

fn locked_by_other(lock: &Lock, lid: u32) -> bool {
    lock.owner.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|o| o != lid)
}

fn write_reply(err: u32, size: u32) -> Answer {
    let mut o = Vec::new();
    put(&mut o, err);
    put(&mut o, size);
    Answer::Ok(o)
}

fn read_reply(err: u32, reason: u32, data: &[u8]) -> Answer {
    let mut o = Vec::new();
    put(&mut o, err);
    put(&mut o, reason);
    put_opaque(&mut o, data);
    Answer::Ok(o)
}

fn stb_reply(err: u32, stb: u8) -> Answer {
    let mut o = Vec::new();
    put(&mut o, err);
    put(&mut o, stb as u32);
    Answer::Ok(o)
}

#[cfg(test)]
mod tests {
    use super::device_exists;

    #[test]
    fn only_inst0_exists() {
        assert!(device_exists("inst0"));
        for n in ["", "inst", "inst1", "inst2", "inst10", "inst00", "dm858", "gpib0,1", "hislip0"] {
            assert!(!device_exists(n), "{n:?} must not exist");
        }
    }
}
