// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! VXI-11 (VMEbus Extensions for Instrumentation, TCP/IP Instrument Protocol, 1.0): the core channel a VISA library
//! opens as `TCPIP::<address>::inst0::INSTR`, and the abort channel.
//!
//! A link (`create_link`) is a session of its own. Its writes collect until the END flag (or a newline) ends a
//! message; a message that comes while the link's last response is unread drops that response (-410, Query
//! INTERRUPTED). A read waits up to its io_timeout for a response and returns at most `requestSize` bytes, up to the
//! termination character when the client set one, with END at a response's end; a read with nothing to read and
//! nothing running returns at once with an I/O timeout and -420 (Query UNTERMINATED). `device_readstb` answers at
//! once with the link's Status Byte. A write or a trigger from a client that sends faster than the meter works waits up
//! to its io_timeout until the link's messages have run, and takes nothing if they have not. `device_clear` clears the
//! link alone and returns when the meter has. A lock (`device_lock`, `create_link`'s lockDevice) keeps the other links
//! out: their calls wait up to their lock_timeout when they ask to wait, else they fail at once (11). `device_abort` on
//! the abort channel ends a call that waits. Service requests and `device_docmd` are not supported (8): a client polls
//! `*STB?` instead. A connection that closes ends its links, and a lock they held is released.

use std::collections::HashMap;
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::framing::{Piece, Splitter};
use crate::hub::{Hub, Kind, SessionId, Wait};
use crate::rpc::{self, Call, Garbage, Reply, Writer};
use crate::socket::{tune, Control, Limits};

pub const PROG_CORE: u32 = 0x0607af;
pub const PROG_ABORT: u32 = 0x0607b0;
pub const VERSION: u32 = 1;

/// The core channel's procedures.
pub mod proc_ {
    pub const CREATE_LINK: u32 = 10;
    pub const DEVICE_WRITE: u32 = 11;
    pub const DEVICE_READ: u32 = 12;
    pub const DEVICE_READSTB: u32 = 13;
    pub const DEVICE_TRIGGER: u32 = 14;
    pub const DEVICE_CLEAR: u32 = 15;
    pub const DEVICE_REMOTE: u32 = 16;
    pub const DEVICE_LOCAL: u32 = 17;
    pub const DEVICE_LOCK: u32 = 18;
    pub const DEVICE_UNLOCK: u32 = 19;
    pub const DEVICE_ENABLE_SRQ: u32 = 20;
    pub const DEVICE_DOCMD: u32 = 22;
    pub const DESTROY_LINK: u32 = 23;
    pub const CREATE_INTR_CHAN: u32 = 25;
    pub const DESTROY_INTR_CHAN: u32 = 26;
    /// The abort channel's one procedure.
    pub const DEVICE_ABORT: u32 = 1;
}

/// The errors a VXI-11 call answers with.
pub mod err {
    pub const NONE: u32 = 0;
    pub const NOT_ACCESSIBLE: u32 = 3;
    pub const INVALID_LINK: u32 = 4;
    pub const PARAMETER: u32 = 5;
    pub const NO_CHANNEL: u32 = 6;
    pub const NOT_SUPPORTED: u32 = 8;
    pub const OUT_OF_RESOURCES: u32 = 9;
    pub const LOCKED: u32 = 11;
    pub const NO_LOCK: u32 = 12;
    pub const IO_TIMEOUT: u32 = 15;
    pub const ABORT: u32 = 23;
}

/// Device_Flags.
pub mod flag {
    pub const WAITLOCK: u32 = 0x01;
    pub const END: u32 = 0x08;
    pub const TERMCHRSET: u32 = 0x80;
}

/// The reasons a read ended.
pub mod reason {
    pub const REQCNT: u32 = 0x01;
    pub const CHR: u32 = 0x02;
    pub const END: u32 = 0x04;
}

/// The longest RPC record a client may send: a write of the largest data, and room.
const MAX_RECORD: usize = 2 << 20;
/// The most links at once.
const MAX_LINKS: usize = 16;

/// What the links of every connection share.
pub(crate) struct Device {
    hub: Arc<Hub>,
    /// The link holding the lock.
    lock: Mutex<Option<u32>>,
    lock_cv: Condvar,
    /// Every link open, by its id: its session.
    links: Mutex<HashMap<u32, SessionId>>,
    next_lid: AtomicU32,
    pub abort_port: u16,
    limits: Limits,
}

impl Device {
    pub fn new(hub: Arc<Hub>, abort_port: u16, limits: Limits) -> Arc<Self> {
        Arc::new(Self {
            hub,
            lock: Mutex::new(None),
            lock_cv: Condvar::new(),
            links: Mutex::new(HashMap::new()),
            next_lid: AtomicU32::new(1),
            abort_port,
            limits,
        })
    }

    /// Takes the lock for `lid`: at once, or waiting up to `timeout_ms` when `wait`. Held by `lid` already: fine.
    fn acquire(&self, lid: u32, wait: bool, timeout_ms: u32) -> u32 {
        let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
        let mut owner = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match *owner {
                None => {
                    *owner = Some(lid);
                    return err::NONE;
                }
                Some(o) if o == lid => return err::NONE,
                Some(_) => {}
            }
            let now = Instant::now();
            if !wait || now >= deadline {
                return err::LOCKED;
            }
            owner = self.lock_cv.wait_timeout(owner, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Whether `lid` may go on: the lock is free or its own; held by another, waiting when `flags` say so.
    fn may(&self, lid: u32, flags: u32, timeout_ms: u32) -> u32 {
        let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
        let mut owner = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match *owner {
                None => return err::NONE,
                Some(o) if o == lid => return err::NONE,
                Some(_) => {}
            }
            let now = Instant::now();
            if flags & flag::WAITLOCK == 0 || now >= deadline {
                return err::LOCKED;
            }
            owner = self.lock_cv.wait_timeout(owner, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Gives the lock back if `lid` holds it.
    fn release(&self, lid: u32) -> bool {
        let mut owner = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if *owner == Some(lid) {
            *owner = None;
            self.lock_cv.notify_all();
            true
        } else {
            false
        }
    }

    /// Ends a link: its lock, its session.
    fn destroy(&self, lid: u32) {
        self.release(lid);
        if let Some(s) = self.links.lock().unwrap_or_else(|e| e.into_inner()).remove(&lid) {
            self.hub.close(s);
        }
    }

    fn session(&self, lid: u32) -> Option<SessionId> {
        self.links.lock().unwrap_or_else(|e| e.into_inner()).get(&lid).copied()
    }
}

/// A link of a connection.
struct Link {
    session: SessionId,
    split: Splitter,
}

fn error_only(e: u32) -> Reply {
    let mut w = Writer::new();
    w.u32(e);
    Reply::Success(w.into_bytes())
}

/// Waits until the session has room for what its client sends, as long as the client gives the call: the call's error.
fn room(dev: &Device, s: SessionId, io_timeout: u32) -> u32 {
    let deadline = Instant::now() + Duration::from_millis(u64::from(io_timeout));
    match dev.hub.wait_room(s, dev.limits.max_waiting, deadline, dev.hub.aborts(s)) {
        Ok(()) => err::NONE,
        Err(Wait::Aborted) => err::ABORT,
        Err(Wait::Closed) => err::INVALID_LINK,
        Err(_) => err::IO_TIMEOUT,
    }
}

/// One connection of the core channel: call after call, its links ending with it.
pub(crate) fn core_connection(mut stream: TcpStream, addr: SocketAddr, dev: Arc<Device>, ctl: Arc<Control>) {
    let Some(token) = ctl.register(&stream, 2, dev.limits.max_clients) else {
        let _ = stream.shutdown(Shutdown::Both);
        return;
    };
    tune(&stream);
    let address = addr.ip().to_string();
    let mut links: HashMap<u32, Link> = HashMap::new();
    while let Ok(rec) = rpc::read_record(&mut stream, MAX_RECORD) {
        let reply = rpc::dispatch(&rec, |call| core_call(call, &dev, &mut links, &address));
        match reply {
            Some(r) => {
                if rpc::write_record(&mut stream, &r).is_err() {
                    break;
                }
            }
            None => break,
        }
    }
    for lid in links.keys() {
        dev.destroy(*lid);
    }
    let _ = stream.shutdown(Shutdown::Both);
    ctl.unregister(token);
}

/// One call of the core channel.
fn core_call(call: &mut Call, dev: &Device, links: &mut HashMap<u32, Link>, address: &str) -> Reply {
    if call.prog != PROG_CORE {
        return Reply::ProgUnavail;
    }
    if call.vers != VERSION {
        return Reply::ProgMismatch(VERSION, VERSION);
    }
    match run(call, dev, links, address) {
        Ok(r) => r,
        Err(Garbage) => Reply::GarbageArgs,
    }
}

fn run(call: &mut Call, dev: &Device, links: &mut HashMap<u32, Link>, address: &str) -> Result<Reply, Garbage> {
    let a = &mut call.args;
    let hub = &dev.hub;
    Ok(match call.proc_ {
        0 => Reply::Success(Vec::new()),
        proc_::CREATE_LINK => {
            let _client = a.i32()?;
            let lock_device = a.bool()?;
            let lock_timeout = a.u32()?;
            let device = a.opaque_max(256)?;
            let name = String::from_utf8_lossy(device).trim().trim_end_matches('\0').to_ascii_lowercase();
            let mut w = Writer::new();
            let refuse = |w: &mut Writer, e: u32| {
                w.u32(e).u32(0).u32(0).u32(0);
            };
            if name != "inst0" {
                refuse(&mut w, err::NOT_ACCESSIBLE);
                return Ok(Reply::Success(w.into_bytes()));
            }
            if dev.links.lock().unwrap_or_else(|e| e.into_inner()).len() >= MAX_LINKS {
                refuse(&mut w, err::OUT_OF_RESOURCES);
                return Ok(Reply::Success(w.into_bytes()));
            }
            let lid = dev.next_lid.fetch_add(1, Ordering::Relaxed);
            if lock_device && dev.acquire(lid, true, lock_timeout) != err::NONE {
                refuse(&mut w, err::LOCKED);
                return Ok(Reply::Success(w.into_bytes()));
            }
            let session = hub.open(Kind::Vxi11, address);
            dev.links.lock().unwrap_or_else(|e| e.into_inner()).insert(lid, session);
            links.insert(lid, Link { session, split: Splitter::new(dev.limits.max_message) });
            w.u32(err::NONE).u32(lid).u32(u32::from(dev.abort_port)).u32(dev.limits.max_message as u32);
            Reply::Success(w.into_bytes())
        }
        proc_::DEVICE_WRITE => {
            let lid = a.u32()?;
            let io_timeout = a.u32()?;
            let lock_timeout = a.u32()?;
            let flags = a.u32()?;
            let data = a.opaque()?;
            let mut w = Writer::new();
            let Some(link) = links.get_mut(&lid) else {
                w.u32(err::INVALID_LINK).u32(0);
                return Ok(Reply::Success(w.into_bytes()));
            };
            let mut e = dev.may(lid, flags, lock_timeout);
            if e == err::NONE {
                e = room(dev, link.session, io_timeout);
            }
            if e != err::NONE {
                w.u32(e).u32(0);
                return Ok(Reply::Success(w.into_bytes()));
            }
            let mut pieces = Vec::new();
            link.split.feed(data, flags & flag::END != 0, &mut pieces);
            for p in pieces {
                match p {
                    Piece::Message(m) if m.iter().all(|c| c.is_ascii_whitespace()) => {}
                    Piece::Message(m) => {
                        // a new message while the last response is unread: that response is dropped
                        let interrupted = hub.discard_output(link.session);
                        hub.message(link.session, m, interrupted);
                    }
                    Piece::Overflow => hub.overflow(link.session),
                }
            }
            w.u32(err::NONE).u32(data.len() as u32);
            Reply::Success(w.into_bytes())
        }
        proc_::DEVICE_READ => {
            let lid = a.u32()?;
            let request = a.u32()?;
            let io_timeout = a.u32()?;
            let lock_timeout = a.u32()?;
            let flags = a.u32()?;
            let term = a.u32()?;
            let mut w = Writer::new();
            let answer = |w: &mut Writer, e: u32, why: u32, data: &[u8]| {
                w.u32(e).u32(why).opaque(data);
            };
            let Some(link) = links.get(&lid) else {
                answer(&mut w, err::INVALID_LINK, 0, &[]);
                return Ok(Reply::Success(w.into_bytes()));
            };
            let e = dev.may(lid, flags, lock_timeout);
            if e != err::NONE {
                answer(&mut w, e, 0, &[]);
                return Ok(Reply::Success(w.into_bytes()));
            }
            let s = link.session;
            let aborts = hub.aborts(s);
            let deadline = Instant::now() + Duration::from_millis(u64::from(io_timeout));
            match hub.wait_output(s, deadline, aborts) {
                Wait::Data => {
                    let max = (request.max(1) as usize).min(MAX_RECORD / 2);
                    let termc = (flags & flag::TERMCHRSET != 0).then_some(term as u8);
                    let c = hub.read(s, max, termc);
                    let mut why = 0;
                    if c.end {
                        why |= reason::END;
                    }
                    if c.term {
                        why |= reason::CHR;
                    }
                    if c.data.len() >= max && why == 0 {
                        why |= reason::REQCNT;
                    }
                    answer(&mut w, err::NONE, why, &c.data);
                }
                Wait::Nothing => {
                    hub.unterminated(s);
                    answer(&mut w, err::IO_TIMEOUT, 0, &[]);
                }
                Wait::Timeout => answer(&mut w, err::IO_TIMEOUT, 0, &[]),
                Wait::Aborted => answer(&mut w, err::ABORT, 0, &[]),
                Wait::Closed => answer(&mut w, err::INVALID_LINK, 0, &[]),
            }
            Reply::Success(w.into_bytes())
        }
        proc_::DEVICE_READSTB => {
            let (lid, flags, lock_timeout, _io) = (a.u32()?, a.u32()?, a.u32()?, a.u32()?);
            let mut w = Writer::new();
            let Some(link) = links.get(&lid) else {
                w.u32(err::INVALID_LINK).u32(0);
                return Ok(Reply::Success(w.into_bytes()));
            };
            let e = dev.may(lid, flags, lock_timeout);
            if e != err::NONE {
                w.u32(e).u32(0);
            } else {
                w.u32(err::NONE).u32(u32::from(hub.stb(link.session)));
            }
            Reply::Success(w.into_bytes())
        }
        p @ (proc_::DEVICE_TRIGGER | proc_::DEVICE_CLEAR | proc_::DEVICE_REMOTE | proc_::DEVICE_LOCAL) => {
            let (lid, flags, lock_timeout, io_timeout) = (a.u32()?, a.u32()?, a.u32()?, a.u32()?);
            let Some(link) = links.get_mut(&lid) else { return Ok(error_only(err::INVALID_LINK)) };
            let e = dev.may(lid, flags, lock_timeout);
            if e != err::NONE {
                return Ok(error_only(e));
            }
            let s = link.session;
            match p {
                proc_::DEVICE_TRIGGER => {
                    let e = room(dev, s, io_timeout);
                    if e != err::NONE {
                        return Ok(error_only(e));
                    }
                    hub.trigger(s);
                }
                proc_::DEVICE_CLEAR => {
                    link.split.clear();
                    let gen = hub.clear(s);
                    let wait = Duration::from_millis(u64::from(io_timeout.max(1000)));
                    if !hub.wait_cleared(s, gen, Instant::now() + wait) {
                        return Ok(error_only(err::IO_TIMEOUT));
                    }
                }
                proc_::DEVICE_REMOTE => hub.remote(s),
                _ => hub.local(s),
            }
            error_only(err::NONE)
        }
        proc_::DEVICE_LOCK => {
            let (lid, flags, lock_timeout) = (a.u32()?, a.u32()?, a.u32()?);
            if !links.contains_key(&lid) {
                return Ok(error_only(err::INVALID_LINK));
            }
            error_only(dev.acquire(lid, flags & flag::WAITLOCK != 0, lock_timeout))
        }
        proc_::DEVICE_UNLOCK => {
            let lid = a.u32()?;
            if !links.contains_key(&lid) {
                return Ok(error_only(err::INVALID_LINK));
            }
            error_only(if dev.release(lid) { err::NONE } else { err::NO_LOCK })
        }
        proc_::DEVICE_ENABLE_SRQ => {
            let lid = a.u32()?;
            let _enable = a.bool()?;
            let _handle = a.opaque_max(40)?;
            error_only(if links.contains_key(&lid) { err::NOT_SUPPORTED } else { err::INVALID_LINK })
        }
        proc_::DEVICE_DOCMD => {
            let lid = a.u32()?;
            let _ = (a.u32()?, a.u32()?, a.u32()?, a.i32()?, a.bool()?, a.i32()?);
            let _data = a.opaque()?;
            let mut w = Writer::new();
            w.u32(if links.contains_key(&lid) { err::NOT_SUPPORTED } else { err::INVALID_LINK }).opaque(&[]);
            Reply::Success(w.into_bytes())
        }
        proc_::DESTROY_LINK => {
            let lid = a.u32()?;
            if links.remove(&lid).is_none() {
                return Ok(error_only(err::INVALID_LINK));
            }
            dev.destroy(lid);
            error_only(err::NONE)
        }
        proc_::CREATE_INTR_CHAN => {
            let _ = (a.u32()?, a.u32()?, a.u32()?, a.u32()?, a.u32()?);
            error_only(err::NOT_SUPPORTED)
        }
        proc_::DESTROY_INTR_CHAN => error_only(err::NO_CHANNEL),
        _ => Reply::ProcUnavail,
    })
}

/// One connection of the abort channel.
pub(crate) fn abort_connection(mut stream: TcpStream, dev: Arc<Device>, ctl: Arc<Control>) {
    let Some(token) = ctl.register(&stream, 3, dev.limits.max_clients) else {
        let _ = stream.shutdown(Shutdown::Both);
        return;
    };
    tune(&stream);
    while let Ok(rec) = rpc::read_record(&mut stream, 4096) {
        let reply = rpc::dispatch(&rec, |call| {
            if call.prog != PROG_ABORT {
                return Reply::ProgUnavail;
            }
            if call.vers != VERSION {
                return Reply::ProgMismatch(VERSION, VERSION);
            }
            match call.proc_ {
                0 => Reply::Success(Vec::new()),
                proc_::DEVICE_ABORT => match call.args.u32() {
                    Ok(lid) => match dev.session(lid) {
                        Some(s) => {
                            dev.hub.abort(s);
                            error_only(err::NONE)
                        }
                        None => error_only(err::INVALID_LINK),
                    },
                    Err(_) => Reply::GarbageArgs,
                },
                _ => Reply::ProcUnavail,
            }
        });
        match reply {
            Some(r) => {
                if rpc::write_record(&mut stream, &r).is_err() {
                    break;
                }
            }
            None => break,
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
    ctl.unregister(token);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_is_one_links_and_waits_when_asked() {
        let dev = Device::new(Hub::new(), 1025, Limits::default());
        assert_eq!(dev.acquire(1, false, 0), err::NONE);
        assert_eq!(dev.acquire(1, false, 0), err::NONE, "its own again");
        assert_eq!(dev.acquire(2, false, 0), err::LOCKED);
        assert_eq!(dev.may(2, 0, 0), err::LOCKED);
        assert_eq!(dev.may(1, 0, 0), err::NONE);
        let t0 = Instant::now();
        assert_eq!(dev.may(2, flag::WAITLOCK, 60), err::LOCKED);
        assert!(t0.elapsed() >= Duration::from_millis(50), "it waited");
        // released while another waits: the waiter has it
        let d = Arc::clone(&dev);
        let waiter = std::thread::spawn(move || d.acquire(2, true, 2000));
        std::thread::sleep(Duration::from_millis(30));
        assert!(dev.release(1));
        assert_eq!(waiter.join().unwrap(), err::NONE);
        assert!(!dev.release(1), "1 holds nothing");
        dev.destroy(2);
        assert_eq!(dev.acquire(3, false, 0), err::NONE, "a link destroyed gives its lock back");
    }
}
