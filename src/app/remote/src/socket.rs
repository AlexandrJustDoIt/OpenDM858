// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The raw SCPI socket (port 5025, as Keysight's and Rigol's meters have it): program messages in, each ending at a
//! newline; responses out, each ending in one. Each connection is a session of its own, with its own error queue;
//! it ends when the connection does.
//!
//! A connection has a reader, which cuts the stream into messages, and a writer, which sends each response as the
//! meter has it. A client that never reads its responses is cut off once they pile up past a limit. One that sends
//! faster than the meter works has to wait: it is read on once its messages have run. One that ends its side of the
//! connection, as `echo "READ?" | nc -q 1` does, still gets the answers to what it sent.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::framing::{Piece, Splitter};
use crate::hub::{Hub, Kind, Wait};

/// What the servers allow.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Connections at once, sockets and VXI-11 apart.
    pub max_clients: usize,
    /// The longest program message.
    pub max_message: usize,
    /// Messages handed on and not run, before a client has to wait: what it sends next stays on its side of the
    /// connection, where it would fill the meter's memory.
    pub max_waiting: u32,
    /// Responses not read, bytes, before a socket client is cut off.
    pub max_backlog: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_clients: 8, max_message: 64 * 1024, max_waiting: 1000, max_backlog: 16 << 20 }
    }
}

/// What the servers share: the stop flag and the open connections, to end them on a stop.
pub(crate) struct Control {
    pub stop: AtomicBool,
    conns: Mutex<Vec<(u64, TcpStream)>>,
    next: AtomicU64,
}

impl Control {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { stop: AtomicBool::new(false), conns: Mutex::new(Vec::new()), next: AtomicU64::new(1) })
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// Registers a connection of `group` (one count per transport); `None` when `max` of them are open.
    pub fn register(&self, s: &TcpStream, group: u64, max: usize) -> Option<u64> {
        let mut c = self.conns.lock().unwrap_or_else(|e| e.into_inner());
        if c.iter().filter(|(t, _)| t >> 48 == group).count() >= max {
            return None;
        }
        let token = (group << 48) | self.next.fetch_add(1, Ordering::Relaxed);
        c.push((token, s.try_clone().ok()?));
        Some(token)
    }

    pub fn unregister(&self, token: u64) {
        self.conns.lock().unwrap_or_else(|e| e.into_inner()).retain(|(t, _)| *t != token);
    }

    /// Ends every connection.
    pub fn shutdown_all(&self) {
        for (_, s) in self.conns.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}

/// Low latency for the short answers, and keepalive, so a client that vanished (a cable pulled) is found out and its
/// session - and a lock it held - ends.
pub(crate) fn tune(s: &TcpStream) {
    let _ = s.set_nodelay(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let fd = s.as_raw_fd();
        // SAFETY: setsockopt reads one int (its length given) through the pointer, a local valid for the call
        let set = |level: libc::c_int, name: libc::c_int, v: libc::c_int| unsafe {
            libc::setsockopt(
                fd,
                level,
                name,
                &v as *const libc::c_int as *const libc::c_void,
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );
        };
        set(libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1);
        set(libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, 60);
        set(libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, 10);
        set(libc::IPPROTO_TCP, libc::TCP_KEEPCNT, 6);
    }
}

/// Whether the client has ended its side of the connection, whatever of it is still unread.
fn ended(s: &TcpStream) -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let mut look = libc::pollfd { fd: s.as_raw_fd(), events: libc::POLLRDHUP, revents: 0 };
        // SAFETY: poll reads and writes the one entry it is told of, a local valid for the call
        unsafe { libc::poll(&mut look, 1, 0) > 0 }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = s;
        false
    }
}

/// Accepts connections until the stop; `on_client` runs each on a thread of its own.
pub(crate) fn accept_loop(
    listener: TcpListener,
    ctl: Arc<Control>,
    on_client: impl Fn(TcpStream, SocketAddr) + Send + Sync + 'static,
) {
    let on_client = Arc::new(on_client);
    if listener.set_nonblocking(true).is_err() {
        return;
    }
    while !ctl.stopped() {
        match listener.accept() {
            Ok((s, addr)) => {
                let _ = s.set_nonblocking(false);
                let f = Arc::clone(&on_client);
                let _ = std::thread::Builder::new().name("scpi-client".into()).spawn(move || f(s, addr));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Longest a client that ended its side of the connection gets for its last queries to end and be answered.
const LAST_ANSWERS: Duration = Duration::from_secs(10);

/// How often the end of a client that waits for room is looked for.
const LOOK: Duration = Duration::from_millis(50);

/// One socket client.
pub(crate) fn client(stream: TcpStream, addr: SocketAddr, hub: Arc<Hub>, ctl: Arc<Control>, limits: Limits) {
    let Some(token) = ctl.register(&stream, 1, limits.max_clients) else {
        // one too many: closed at once
        let _ = stream.shutdown(Shutdown::Both);
        return;
    };
    tune(&stream);
    let s = hub.open(Kind::Socket, &addr.ip().to_string());
    // nothing is sent on it: it ends with the writer, whose last answer is out by then
    let (writing, written) = mpsc::channel::<()>();
    let writer = match stream.try_clone() {
        Ok(mut out) => {
            let hub = Arc::clone(&hub);
            let ctl = Arc::clone(&ctl);
            std::thread::Builder::new()
                .name("scpi-writer".into())
                .spawn(move || {
                    let _writing = writing;
                    loop {
                        match hub.wait_data(s, Instant::now() + Duration::from_millis(200)) {
                            Wait::Data => {
                                let c = hub.read(s, usize::MAX, None);
                                if out.write_all(&c.data).is_err() {
                                    let _ = out.shutdown(Shutdown::Both);
                                    return;
                                }
                            }
                            Wait::Closed => return,
                            _ if ctl.stopped() => return,
                            _ => {}
                        }
                    }
                })
                .ok()
        }
        Err(_) => {
            drop(writing);
            None
        }
    };
    let mut input = stream;
    let mut split = Splitter::new(limits.max_message);
    let mut buf = [0u8; 4096];
    let mut pieces = Vec::new();
    // the last moment for the answers to a client that has ended its side of the connection
    let mut until: Option<Instant> = None;
    'client: loop {
        let n = match input.read(&mut buf) {
            Ok(0) => {
                until.get_or_insert_with(|| Instant::now() + LAST_ANSWERS);
                break;
            }
            Err(_) => {
                until = None;
                break;
            }
            Ok(n) => n,
        };
        split.feed(&buf[..n], false, &mut pieces);
        for p in pieces.drain(..) {
            match p {
                Piece::Message(m) if m.iter().all(|c| c.is_ascii_whitespace()) => {}
                Piece::Message(m) => hub.message(s, m, false),
                Piece::Overflow => hub.overflow(s),
            }
        }
        if hub.backlog(s) > limits.max_backlog {
            until = None;
            break;
        }
        while hub.wait_room(s, limits.max_waiting, Instant::now() + LOOK, 0).is_err() {
            if until.is_none() && ended(&input) {
                until = Some(Instant::now() + LAST_ANSWERS);
            }
            if ctl.stopped() || until.is_some_and(|t| Instant::now() >= t || hub.answered(s)) {
                break 'client;
            }
        }
    }
    let left = || until.map_or(Duration::ZERO, |t| t.saturating_duration_since(Instant::now()));
    while !(left().is_zero() || hub.answered(s) || ctl.stopped()) {
        if written.recv_timeout(Duration::from_millis(20)) == Err(RecvTimeoutError::Disconnected) {
            break;
        }
    }
    hub.close(s);
    let _ = written.recv_timeout(left());
    let _ = input.shutdown(Shutdown::Both);
    if let Some(w) = writer {
        let _ = w.join();
    }
    ctl.unregister(token);
}
