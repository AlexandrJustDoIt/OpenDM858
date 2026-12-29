// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The servers over loopback, with a stand-in for the meter's loop and a small VXI-11 client.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::hub::{Event, Hub};
use crate::portmap::{Ports, PROG_PORTMAP};
use crate::rpc::{self, client, Writer};
use crate::vxi11::{err, flag, proc_, reason, PROG_ABORT, PROG_CORE};
use crate::{Config, Limits, Servers};

/// The stand-in for the meter's loop: a message ending in `?` is answered `<message>=>ok`, `SLOW?` after a while,
/// `HANG?` never; a clear is done at once. Every event is kept.
struct Loop {
    hub: Arc<Hub>,
    events: Arc<Mutex<Vec<(u64, Event)>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Loop {
    fn start(hub: Arc<Hub>) -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (h, ev, st) = (Arc::clone(&hub), Arc::clone(&events), Arc::clone(&stop));
        let thread = std::thread::spawn(move || {
            while !st.load(Ordering::Relaxed) {
                for (s, e) in h.take_events() {
                    match &e {
                        Event::Message { bytes, .. } => {
                            // trailing white space (a carriage return before the newline) as the lexer takes it
                            let text = String::from_utf8_lossy(bytes).trim_end().to_string();
                            if text == "SLOW?" {
                                std::thread::sleep(Duration::from_millis(300));
                            }
                            if text == "HANG?" {
                            } else if text.ends_with('?') {
                                h.done(s, Some(format!("{text}=>ok\n").into_bytes()));
                            } else {
                                h.done(s, None);
                            }
                        }
                        Event::Overflow | Event::Trigger => h.done(s, None),
                        Event::Clear => h.cleared(s),
                        _ => {}
                    }
                    h.set_stb(s, 0x04);
                    ev.lock().unwrap().push((s, e));
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        Self { hub, events, stop, thread: Some(thread) }
    }

    fn saw(&self, f: impl Fn(&Event) -> bool) -> bool {
        self.events.lock().unwrap().iter().any(|(_, e)| f(e))
    }

    /// The messages that ran, in order.
    fn ran(&self) -> Vec<String> {
        let text = |e: &Event| match e {
            Event::Message { bytes, .. } => Some(String::from_utf8_lossy(bytes).into_owned()),
            _ => None,
        };
        self.events.lock().unwrap().iter().filter_map(|(_, e)| text(e)).collect()
    }
}

impl Drop for Loop {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let _ = &self.hub;
    }
}

fn servers(limits: Limits) -> (Servers, Arc<Hub>, Loop) {
    let (s, hub) = no_loop(limits);
    let l = Loop::start(Arc::clone(&hub));
    (s, hub, l)
}

/// The servers alone: nothing runs what the clients send, until a [`Loop`] starts.
fn no_loop(limits: Limits) -> (Servers, Arc<Hub>) {
    let hub = Hub::new();
    let cfg = Config {
        bind: Ipv4Addr::LOCALHOST.into(),
        socket: Some(0),
        vxi11: Some(Ports { portmap: 0, core: 0, abort: 0 }),
        limits,
    };
    let s = Servers::start(Arc::clone(&hub), &cfg);
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    (s, hub)
}

/// A VXI-11 client.
struct Vx {
    s: TcpStream,
    xid: u32,
}

impl Vx {
    fn connect(port: u16) -> Self {
        let s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Self { s, xid: 1 }
    }

    fn call(&mut self, prog: u32, proc_: u32, args: Writer) -> Vec<u8> {
        self.xid += 1;
        let msg = client::call(self.xid, prog, 1, proc_, &args.into_bytes());
        rpc::write_record(&mut self.s, &msg).unwrap();
        rpc::read_record(&mut self.s, 1 << 20).unwrap()
    }

    fn results(&mut self, prog: u32, proc_: u32, args: Writer) -> Vec<u32> {
        let xid = self.xid + 1;
        let r = self.call(prog, proc_, args);
        let mut rd = client::results(&r, xid).unwrap();
        let mut v = Vec::new();
        while let Ok(x) = rd.u32() {
            v.push(x);
        }
        v
    }

    fn create_link(&mut self, lock: bool, lock_timeout: u32, name: &str) -> (u32, u32) {
        let mut a = Writer::new();
        a.i32(7).bool(lock).u32(lock_timeout).opaque(name.as_bytes());
        let v = self.results(PROG_CORE, proc_::CREATE_LINK, a);
        (v[0], v[1])
    }

    fn write(&mut self, lid: u32, flags: u32, lock_timeout: u32, data: &[u8]) -> (u32, u32) {
        let mut a = Writer::new();
        a.u32(lid).u32(1000).u32(lock_timeout).u32(flags).opaque(data);
        let v = self.results(PROG_CORE, proc_::DEVICE_WRITE, a);
        (v[0], v[1])
    }

    fn read(&mut self, lid: u32, request: u32, io_timeout: u32, flags: u32, term: u8) -> (u32, u32, Vec<u8>) {
        let mut a = Writer::new();
        a.u32(lid).u32(request).u32(io_timeout).u32(0).u32(flags).u32(u32::from(term));
        let xid = self.xid + 1;
        let r = self.call(PROG_CORE, proc_::DEVICE_READ, a);
        let mut rd = client::results(&r, xid).unwrap();
        (rd.u32().unwrap(), rd.u32().unwrap(), rd.opaque().unwrap().to_vec())
    }

    fn generic(&mut self, proc_: u32, lid: u32, flags: u32, lock_timeout: u32) -> Vec<u32> {
        let mut a = Writer::new();
        a.u32(lid).u32(flags).u32(lock_timeout).u32(1000);
        self.results(PROG_CORE, proc_, a)
    }

    fn lock(&mut self, lid: u32, flags: u32, lock_timeout: u32) -> u32 {
        let mut a = Writer::new();
        a.u32(lid).u32(flags).u32(lock_timeout);
        self.results(PROG_CORE, proc_::DEVICE_LOCK, a)[0]
    }

    fn lid_call(&mut self, proc_: u32, lid: u32) -> u32 {
        let mut a = Writer::new();
        a.u32(lid);
        self.results(PROG_CORE, proc_, a)[0]
    }
}

fn wait_until(f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_socket_answers_line_by_line() {
    let (s, _hub, l) = servers(Limits::default());
    let port = s.bound.socket.unwrap();
    let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    c.write_all(b"*IDN?\n\nA;B?\r\nNOANSWER\nC?\n").unwrap();
    let mut r = BufReader::new(c.try_clone().unwrap());
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    assert_eq!(line, "*IDN?=>ok\n");
    line.clear();
    r.read_line(&mut line).unwrap();
    assert_eq!(line, "A;B?=>ok\n");
    line.clear();
    r.read_line(&mut line).unwrap();
    assert_eq!(line, "C?=>ok\n");
    drop(r);
    drop(c);
    wait_until(|| l.saw(|e| *e == Event::Closed));
    s.stop();
}

/// A client that ends its side after its last message, as `nc` does at the end of its input: it gets every answer, then
/// the connection ends.
#[test]
fn a_client_that_ends_its_input_is_answered_first() {
    let (s, _hub, l) = servers(Limits::default());
    let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, s.bound.socket.unwrap())).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    c.write_all(b"SLOW?\nCONF\nB?\n").unwrap();
    c.shutdown(Shutdown::Write).unwrap();
    let mut all = String::new();
    c.read_to_string(&mut all).unwrap();
    assert_eq!(all, "SLOW?=>ok\nB?=>ok\n");
    wait_until(|| l.saw(|e| *e == Event::Closed));
    s.stop();
}

/// ... but a query of such a client that does not end gives way to a client that comes after it: a script started anew
/// gets the meter at once.
#[test]
fn a_newer_client_ends_the_wait_of_one_gone() {
    let (s, _hub, l) = servers(Limits::default());
    let port = s.bound.socket.unwrap();
    let mut gone = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    gone.write_all(b"HANG?\n").unwrap();
    wait_until(|| l.saw(|e| matches!(e, Event::Message { .. })));
    drop(gone);
    std::thread::sleep(Duration::from_millis(200));
    assert!(!l.saw(|e| *e == Event::Closed), "its answer may still be read");
    let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    c.write_all(b"HANG?\n").unwrap();
    wait_until(|| l.saw(|e| *e == Event::Closed));
    s.stop();
}

/// A client that sends faster than the meter works has to wait: what it sends next stays on its side of the
/// connection, not in the meter's memory. Nothing is lost, and all of it runs in order.
#[test]
fn a_client_that_sends_too_fast_waits() {
    let limits = Limits { max_waiting: 8, ..Limits::default() };
    let (s, hub) = no_loop(limits);
    let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, s.bound.socket.unwrap())).unwrap();
    const N: usize = 200_000;
    let sender = std::thread::spawn(move || {
        for i in 0..N {
            c.write_all(format!("{i}\n").as_bytes()).unwrap();
        }
        c
    });
    wait_until(|| hub.ids().first().is_some_and(|&id| hub.outstanding(id) > 8));
    std::thread::sleep(Duration::from_millis(300));
    // what one read of the connection took, over the limit at most
    let waiting = hub.outstanding(hub.ids()[0]);
    assert!(waiting <= 8 + 4096 / 2, "{waiting} messages wait");
    let l = Loop::start(Arc::clone(&hub));
    let c = sender.join().unwrap();
    wait_until(|| l.events.lock().unwrap().len() > N);
    assert!(l.ran().iter().map(|m| m.parse::<usize>().unwrap()).eq(0..N), "all of them, in order");
    drop(c);
    s.stop();
}

/// ... and one that went while it waited keeps nobody from the meter: a script started anew gets it at once.
#[test]
fn one_gone_while_it_waited_gives_way() {
    let (s, _hub, l) = servers(Limits { max_waiting: 2, ..Limits::default() });
    let port = s.bound.socket.unwrap();
    let mut gone = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    gone.write_all("HANG?\n".repeat(20).as_bytes()).unwrap();
    wait_until(|| l.ran().len() == 20);
    drop(gone);
    std::thread::sleep(Duration::from_millis(200));
    assert!(!l.saw(|e| *e == Event::Closed), "its answers may still be read");
    let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    c.write_all(b"HANG?\n").unwrap();
    wait_until(|| l.saw(|e| *e == Event::Closed));
    s.stop();
}

#[test]
fn the_socket_takes_so_many_clients() {
    let (s, hub, _l) = servers(Limits { max_clients: 2, ..Limits::default() });
    let port = s.bound.socket.unwrap();
    let a = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let b = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    wait_until(|| hub.peers().len() == 2);
    let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut buf = [0u8; 8];
    assert_eq!(c.read(&mut buf).unwrap_or(0), 0, "the third is closed at once");
    drop((a, b));
    s.stop();
}

#[test]
fn the_portmapper_tells_where_vxi11_is_over_udp_and_tcp() {
    let (s, _hub, _l) = servers(Limits::default());
    let p = s.bound.vxi11.unwrap();
    let mut a = Writer::new();
    a.u32(PROG_CORE).u32(1).u32(6).u32(0);
    let msg = client::call(77, PROG_PORTMAP, 2, 3, &a.into_bytes());
    let u = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    u.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    u.send_to(&msg, (Ipv4Addr::LOCALHOST, p.portmap)).unwrap();
    let mut buf = [0u8; 256];
    let n = u.recv(&mut buf).unwrap();
    assert_eq!(client::results(&buf[..n], 77).unwrap().u32(), Ok(u32::from(p.core)));
    let mut t = TcpStream::connect((Ipv4Addr::LOCALHOST, p.portmap)).unwrap();
    t.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    rpc::write_record(&mut t, &msg).unwrap();
    let r = rpc::read_record(&mut t, 4096).unwrap();
    assert_eq!(client::results(&r, 77).unwrap().u32(), Ok(u32::from(p.core)));
    s.stop();
}

#[test]
fn a_vxi11_link_writes_reads_and_polls() {
    let (s, hub, l) = servers(Limits::default());
    let p = s.bound.vxi11.unwrap();
    let mut v = Vx::connect(p.core);
    assert_eq!(v.create_link(false, 0, "inst1").0, err::NOT_ACCESSIBLE);
    let (e, lid) = v.create_link(false, 0, "INST0");
    assert_eq!(e, err::NONE);
    assert_eq!(v.write(lid, flag::END, 0, b"MEAS?"), (err::NONE, 5));
    wait_until(|| hub.backlog(hub.ids()[0]) > 0);
    let stb = v.generic(proc_::DEVICE_READSTB, lid, 0, 0);
    assert_eq!(stb, vec![err::NONE, 0x14], "the loop's EAV and this link's MAV");
    assert_eq!(v.read(lid, 1000, 2000, 0, 0), (err::NONE, reason::END, b"MEAS?=>ok\n".to_vec()));
    // in pieces, then to a termination character
    v.write(lid, flag::END, 0, b"A,B?");
    assert_eq!(v.read(lid, 3, 2000, 0, 0), (err::NONE, reason::REQCNT, b"A,B".to_vec()));
    assert_eq!(v.read(lid, 100, 2000, flag::TERMCHRSET, b'o'), (err::NONE, reason::CHR, b"?=>o".to_vec()));
    assert_eq!(v.read(lid, 100, 2000, 0, 0), (err::NONE, reason::END, b"k\n".to_vec()));
    // nothing to read, nothing running: at once, and the loop hears of it
    let t = Instant::now();
    assert_eq!(v.read(lid, 100, 5000, 0, 0).0, err::IO_TIMEOUT);
    assert!(t.elapsed() < Duration::from_secs(1));
    wait_until(|| l.saw(|e| *e == Event::Unterminated));
    // a write across two calls, the END on the second
    v.write(lid, 0, 0, b"SPLIT");
    v.write(lid, flag::END, 0, b"?");
    assert_eq!(v.read(lid, 100, 2000, 0, 0).2, b"SPLIT?=>ok\n");
    assert_eq!(v.lid_call(proc_::DESTROY_LINK, lid), err::NONE);
    assert_eq!(v.lid_call(proc_::DESTROY_LINK, lid), err::INVALID_LINK);
    s.stop();
}

#[test]
fn a_new_message_interrupts_an_unread_response() {
    let (s, hub, l) = servers(Limits::default());
    let p = s.bound.vxi11.unwrap();
    let mut v = Vx::connect(p.core);
    let (_, lid) = v.create_link(false, 0, "inst0");
    v.write(lid, flag::END, 0, b"FIRST?");
    wait_until(|| hub.ids().first().is_some_and(|&id| hub.backlog(id) > 0));
    v.write(lid, flag::END, 0, b"SECOND?");
    assert_eq!(v.read(lid, 100, 2000, 0, 0).2, b"SECOND?=>ok\n");
    assert!(l.saw(|e| matches!(e, Event::Message { bytes, interrupted: true } if bytes == b"SECOND?")));
    s.stop();
}

#[test]
fn a_lock_keeps_the_other_links_out() {
    let (s, _hub, _l) = servers(Limits::default());
    let p = s.bound.vxi11.unwrap();
    let mut a = Vx::connect(p.core);
    let mut b = Vx::connect(p.core);
    let (_, la) = a.create_link(false, 0, "inst0");
    let (_, lb) = b.create_link(false, 0, "inst0");
    assert_eq!(a.lock(la, 0, 0), err::NONE);
    assert_eq!(b.write(lb, flag::END, 0, b"X?").0, err::LOCKED);
    let t = Instant::now();
    assert_eq!(b.write(lb, flag::END | flag::WAITLOCK, 150, b"X?").0, err::LOCKED);
    assert!(t.elapsed() >= Duration::from_millis(140), "it waited its lock_timeout");
    assert_eq!(b.lid_call(proc_::DEVICE_UNLOCK, lb), err::NO_LOCK);
    let mut c = Vx::connect(p.core);
    assert_eq!(c.create_link(true, 50, "inst0").0, err::LOCKED);
    // the lock goes with the connection that held it
    drop(a);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(b.write(lb, flag::END | flag::WAITLOCK, 2000, b"X?").0, err::NONE);
    assert_eq!(b.lock(lb, 0, 0), err::NONE);
    assert_eq!(b.lid_call(proc_::DEVICE_UNLOCK, lb), err::NONE);
    s.stop();
}

#[test]
fn an_abort_ends_a_read_that_waits() {
    let (s, _hub, _l) = servers(Limits::default());
    let p = s.bound.vxi11.unwrap();
    let mut v = Vx::connect(p.core);
    let (_, lid) = v.create_link(false, 0, "inst0");
    v.write(lid, flag::END, 0, b"HANG?");
    let reader = std::thread::spawn(move || {
        let t = Instant::now();
        let r = v.read(lid, 100, 20_000, 0, 0);
        (r.0, t.elapsed())
    });
    std::thread::sleep(Duration::from_millis(150));
    let mut ab = Vx::connect(p.abort);
    let mut a = Writer::new();
    a.u32(lid);
    assert_eq!(ab.results(PROG_ABORT, proc_::DEVICE_ABORT, a), vec![err::NONE]);
    let (e, took) = reader.join().unwrap();
    assert_eq!(e, err::ABORT);
    assert!(took < Duration::from_secs(5));
    s.stop();
}

/// A VXI-11 write waits for its room as long as the client said it would, and takes nothing if there is none.
#[test]
fn a_write_waits_for_room_up_to_its_timeout() {
    let (s, hub) = no_loop(Limits { max_waiting: 2, ..Limits::default() });
    let p = s.bound.vxi11.unwrap();
    let mut v = Vx::connect(p.core);
    let (_, lid) = v.create_link(false, 0, "inst0");
    for m in [b"A", b"B", b"C"] {
        assert_eq!(v.write(lid, flag::END, 0, m), (err::NONE, 1));
    }
    let t = Instant::now();
    assert_eq!(v.write(lid, flag::END, 0, b"D"), (err::IO_TIMEOUT, 0));
    assert_eq!(v.generic(proc_::DEVICE_TRIGGER, lid, 0, 0), vec![err::IO_TIMEOUT]);
    assert!(t.elapsed() >= Duration::from_millis(1900), "each waited its io_timeout");
    let l = Loop::start(Arc::clone(&hub));
    wait_until(|| l.ran().len() == 3);
    assert_eq!(v.write(lid, flag::END, 0, b"D"), (err::NONE, 1));
    assert_eq!(v.generic(proc_::DEVICE_TRIGGER, lid, 0, 0), vec![err::NONE]);
    wait_until(|| l.saw(|e| *e == Event::Trigger));
    assert_eq!(l.ran(), ["A", "B", "C", "D"]);
    s.stop();
}

#[test]
fn a_clear_returns_when_the_meter_has_cleared() {
    let (s, _hub, l) = servers(Limits::default());
    let p = s.bound.vxi11.unwrap();
    let mut v = Vx::connect(p.core);
    let (_, lid) = v.create_link(false, 0, "inst0");
    v.write(lid, flag::END, 0, b"HANG?");
    v.write(lid, 0, 0, b"PARTIAL");
    assert_eq!(v.generic(proc_::DEVICE_CLEAR, lid, 0, 0), vec![err::NONE]);
    assert!(l.saw(|e| *e == Event::Clear));
    // the partial message went with the clear
    v.write(lid, flag::END, 0, b"Q?");
    assert_eq!(v.read(lid, 100, 2000, 0, 0).2, b"Q?=>ok\n");
    assert_eq!(v.generic(proc_::DEVICE_TRIGGER, lid, 0, 0), vec![err::NONE]);
    wait_until(|| l.saw(|e| *e == Event::Trigger));
    assert_eq!(v.generic(proc_::DEVICE_REMOTE, lid, 0, 0), vec![err::NONE]);
    assert_eq!(v.generic(proc_::DEVICE_LOCAL, lid, 0, 0), vec![err::NONE]);
    let mut a = Writer::new();
    a.u32(lid).bool(true).opaque(b"handle");
    assert_eq!(v.results(PROG_CORE, proc_::DEVICE_ENABLE_SRQ, a), vec![err::NOT_SUPPORTED]);
    s.stop();
}

#[test]
fn garbage_ends_a_connection_and_the_server_goes_on() {
    let (s, _hub, _l) = servers(Limits::default());
    let p = s.bound.vxi11.unwrap();
    let mut g = TcpStream::connect((Ipv4Addr::LOCALHOST, p.core)).unwrap();
    g.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    // a record claiming more than the limit
    g.write_all(&0xffff_ffffu32.to_be_bytes()).unwrap();
    let mut buf = [0u8; 4];
    assert_eq!(g.read(&mut buf).unwrap_or(0), 0);
    // a call to another program, and bad arguments
    let mut v = Vx::connect(p.core);
    let xid = v.xid + 1;
    let r = v.call(42, 0, Writer::new());
    assert!(client::results(&r, xid).is_err());
    let xid = v.xid + 1;
    let mut a = Writer::new();
    a.u32(1);
    let r = v.call(PROG_CORE, proc_::DEVICE_WRITE, a);
    assert!(client::results(&r, xid).is_err(), "GARBAGE_ARGS");
    assert_eq!(v.create_link(false, 0, "inst0").0, err::NONE);
    s.stop();
}

#[test]
fn stopping_ends_every_connection() {
    let (s, _hub, _l) = servers(Limits::default());
    let port = s.bound.socket.unwrap();
    let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    c.write_all(b"X?\n").unwrap();
    let mut buf = [0u8; 64];
    assert!(c.read(&mut buf).unwrap() > 0);
    s.stop();
    let mut rest = Vec::new();
    let _ = c.read_to_end(&mut rest);
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err(), "the listener is gone");
}
