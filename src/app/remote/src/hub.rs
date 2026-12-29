// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The hub between the transports' threads and the loop that runs SCPI.
//!
//! A transport opens a session for each client (a socket connection, a VXI-11 link), hands the hub what the client
//! sent - whole program messages, bus triggers, device clears - and takes the responses back out. The loop takes the
//! events ([`Hub::take_events`]), runs them, and gives back each message's end with its response
//! ([`Hub::done`]), each clear's end ([`Hub::cleared`]) and each session's Status Byte ([`Hub::set_stb`]).
//!
//! A session counts the messages it handed on that are not done: a VXI-11 read waits while some are, and knows there
//! is nothing to wait for when none are.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Instant;

pub type SessionId = u64;

/// What a client did, for the loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Opened,
    /// A program message; `interrupted`: the session's last response was still unread and was dropped (-410).
    Message {
        bytes: Vec<u8>,
        interrupted: bool,
    },
    /// A message too long for the input buffer (-223).
    Overflow,
    Trigger,
    Clear,
    Remote,
    Local,
    /// A read with nothing to read and nothing coming (-420).
    Unterminated,
    Closed,
}

/// The transport a session is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The raw SCPI socket (port 5025).
    Socket,
    /// A VXI-11 link.
    Vxi11,
}

/// A session as the meter shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub id: SessionId,
    pub kind: Kind,
    pub address: String,
}

/// What a wait for output came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// There is output to read.
    Data,
    /// Nothing to read and nothing coming: no message of the session is running.
    Nothing,
    Timeout,
    /// An abort (VXI-11's device_abort) came.
    Aborted,
    /// The session is gone.
    Closed,
}

/// What a read took.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chunk {
    pub data: Vec<u8>,
    /// The end of a response message was reached.
    pub end: bool,
    /// The termination character was reached.
    pub term: bool,
}

struct Session {
    kind: Kind,
    address: String,
    /// Response messages not yet read; the first one read up to `taken`.
    output: VecDeque<Vec<u8>>,
    taken: usize,
    backlog: usize,
    /// Messages and triggers handed on and not done.
    outstanding: u32,
    stb: u8,
    /// Clears done so far, and aborts asked for so far.
    cleared: u64,
    aborts: u64,
}

struct Inner {
    events: VecDeque<(SessionId, Event)>,
    sessions: HashMap<SessionId, Session>,
    next: SessionId,
}

/// The hub.
pub struct Hub {
    inner: Mutex<Inner>,
    changed: Condvar,
}

impl Hub {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(Inner { events: VecDeque::new(), sessions: HashMap::new(), next: 1 }),
            changed: Condvar::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn push(&self, s: SessionId, e: Event) {
        let mut g = self.lock();
        if g.sessions.contains_key(&s) {
            g.events.push_back((s, e));
        }
    }

    // ------------------------------------------------------------------------------------------- the transports

    /// A new session.
    pub fn open(&self, kind: Kind, address: &str) -> SessionId {
        let mut g = self.lock();
        let id = g.next;
        g.next += 1;
        g.sessions.insert(
            id,
            Session {
                kind,
                address: address.to_string(),
                output: VecDeque::new(),
                taken: 0,
                backlog: 0,
                outstanding: 0,
                stb: 0,
                cleared: 0,
                aborts: 0,
            },
        );
        g.events.push_back((id, Event::Opened));
        id
    }

    /// The session ends: the loop hears of it, its output goes.
    pub fn close(&self, s: SessionId) {
        let mut g = self.lock();
        if g.sessions.remove(&s).is_some() {
            g.events.push_back((s, Event::Closed));
        }
        self.changed.notify_all();
    }

    /// A program message.
    pub fn message(&self, s: SessionId, bytes: Vec<u8>, interrupted: bool) {
        self.handed_on(s, Event::Message { bytes, interrupted });
    }

    /// A message too long for the input buffer.
    pub fn overflow(&self, s: SessionId) {
        self.handed_on(s, Event::Overflow);
    }

    /// A bus trigger, in order with the messages.
    pub fn trigger(&self, s: SessionId) {
        self.handed_on(s, Event::Trigger);
    }

    fn handed_on(&self, s: SessionId, e: Event) {
        let mut g = self.lock();
        if let Some(sess) = g.sessions.get_mut(&s) {
            sess.outstanding += 1;
            g.events.push_back((s, e));
        }
    }

    /// A device clear: the output goes; the clear's end is waited for with [`Hub::wait_cleared`] on the number this
    /// returns.
    pub fn clear(&self, s: SessionId) -> u64 {
        let mut g = self.lock();
        let Some(sess) = g.sessions.get_mut(&s) else { return 0 };
        sess.output.clear();
        sess.taken = 0;
        sess.backlog = 0;
        let gen = sess.cleared;
        g.events.push_back((s, Event::Clear));
        gen
    }

    pub fn remote(&self, s: SessionId) {
        self.push(s, Event::Remote);
    }

    pub fn local(&self, s: SessionId) {
        self.push(s, Event::Local);
    }

    pub fn unterminated(&self, s: SessionId) {
        self.push(s, Event::Unterminated);
    }

    /// An abort for the session: a wait it is in ends ([`Wait::Aborted`]).
    pub fn abort(&self, s: SessionId) {
        if let Some(sess) = self.lock().sessions.get_mut(&s) {
            sess.aborts += 1;
        }
        self.changed.notify_all();
    }

    /// Aborts asked for so far: a wait that starts with this number ends at the next one.
    pub fn aborts(&self, s: SessionId) -> u64 {
        self.lock().sessions.get(&s).map_or(0, |x| x.aborts)
    }

    /// Waits until there is output, nothing is coming, `deadline` passes or an abort comes.
    pub fn wait_output(&self, s: SessionId, deadline: Instant, aborts: u64) -> Wait {
        let mut g = self.lock();
        loop {
            let Some(sess) = g.sessions.get(&s) else { return Wait::Closed };
            if sess.aborts != aborts {
                return Wait::Aborted;
            }
            if sess.backlog > 0 {
                return Wait::Data;
            }
            if sess.outstanding == 0 {
                return Wait::Nothing;
            }
            let now = Instant::now();
            if now >= deadline {
                return Wait::Timeout;
            }
            g = self.changed.wait_timeout(g, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Waits until there is output or the session is gone, whatever runs or not: a socket's writer, which has
    /// nothing to do but send.
    pub fn wait_data(&self, s: SessionId, deadline: Instant) -> Wait {
        let mut g = self.lock();
        loop {
            match g.sessions.get(&s) {
                None => return Wait::Closed,
                Some(sess) if sess.backlog > 0 => return Wait::Data,
                Some(_) => {}
            }
            let now = Instant::now();
            if now >= deadline {
                return Wait::Timeout;
            }
            g = self.changed.wait_timeout(g, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Waits until the session has room for what its client sends next: at most `max` of its messages handed on and not
    /// done. The error is what came instead.
    pub fn wait_room(&self, s: SessionId, max: u32, deadline: Instant, aborts: u64) -> Result<(), Wait> {
        let mut g = self.lock();
        loop {
            let Some(sess) = g.sessions.get(&s) else { return Err(Wait::Closed) };
            if sess.aborts != aborts {
                return Err(Wait::Aborted);
            }
            if sess.outstanding <= max {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(Wait::Timeout);
            }
            g = self.changed.wait_timeout(g, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Waits until the clear numbered `gen` is done (or `deadline` passes: false).
    pub fn wait_cleared(&self, s: SessionId, gen: u64, deadline: Instant) -> bool {
        let mut g = self.lock();
        loop {
            match g.sessions.get(&s) {
                None => return false,
                Some(sess) if sess.cleared > gen => return true,
                Some(_) => {}
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            g = self.changed.wait_timeout(g, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Reads output: at most `max` bytes of the first response, up to and with `term` when it is given.
    pub fn read(&self, s: SessionId, max: usize, term: Option<u8>) -> Chunk {
        let mut g = self.lock();
        let Some(sess) = g.sessions.get_mut(&s) else { return Chunk::default() };
        let Some(front) = sess.output.front() else { return Chunk::default() };
        let rest = &front[sess.taken..];
        let mut n = rest.len().min(max.max(1));
        let mut hit = false;
        if let Some(t) = term {
            if let Some(p) = rest[..n].iter().position(|&c| c == t) {
                n = p + 1;
                hit = true;
            }
        }
        let data = rest[..n].to_vec();
        sess.taken += n;
        sess.backlog -= n;
        let end = sess.taken == front.len();
        if end {
            sess.output.pop_front();
            sess.taken = 0;
        }
        Chunk { data, end, term: hit }
    }

    /// Drops the output not read; whether there was any.
    pub fn discard_output(&self, s: SessionId) -> bool {
        let mut g = self.lock();
        let Some(sess) = g.sessions.get_mut(&s) else { return false };
        let had = sess.backlog > 0;
        sess.output.clear();
        sess.taken = 0;
        sess.backlog = 0;
        had
    }

    /// Bytes of output not read.
    pub fn backlog(&self, s: SessionId) -> usize {
        self.lock().sessions.get(&s).map_or(0, |x| x.backlog)
    }

    /// Messages handed on and not done.
    pub fn outstanding(&self, s: SessionId) -> u32 {
        self.lock().sessions.get(&s).map_or(0, |x| x.outstanding)
    }

    /// Whether a client that ended its side of the connection has its answers: everything it sent is done, its output
    /// taken. A session opened after it that has work ends its turn, too: a script started anew gets the meter at once.
    pub fn answered(&self, s: SessionId) -> bool {
        let g = self.lock();
        g.sessions.get(&s).is_none_or(|x| x.outstanding == 0 && x.backlog == 0)
            || g.sessions.iter().any(|(&id, x)| id > s && x.outstanding > 0)
    }

    /// The Status Byte: the loop's, with the session's own message-available bit.
    pub fn stb(&self, s: SessionId) -> u8 {
        self.lock().sessions.get(&s).map_or(0, |x| x.stb | if x.backlog > 0 { 0x10 } else { 0 })
    }

    // ------------------------------------------------------------------------------------------- the loop

    /// What the clients did since the last call.
    pub fn take_events(&self) -> Vec<(SessionId, Event)> {
        self.lock().events.drain(..).collect()
    }

    /// A message or a trigger is done, with its response if it has one.
    pub fn done(&self, s: SessionId, response: Option<Vec<u8>>) {
        let mut g = self.lock();
        if let Some(sess) = g.sessions.get_mut(&s) {
            sess.outstanding = sess.outstanding.saturating_sub(1);
            if let Some(r) = response.filter(|r| !r.is_empty()) {
                sess.backlog += r.len();
                sess.output.push_back(r);
            }
        }
        self.changed.notify_all();
    }

    /// A device clear is done: nothing of the session is running.
    pub fn cleared(&self, s: SessionId) {
        let mut g = self.lock();
        if let Some(sess) = g.sessions.get_mut(&s) {
            sess.outstanding = 0;
            sess.cleared += 1;
        }
        self.changed.notify_all();
    }

    /// The session's Status Byte as the loop has it (without the message-available bit).
    pub fn set_stb(&self, s: SessionId, stb: u8) {
        if let Some(sess) = self.lock().sessions.get_mut(&s) {
            sess.stb = stb & !0x10;
        }
    }

    pub fn ids(&self) -> Vec<SessionId> {
        let mut v: Vec<SessionId> = self.lock().sessions.keys().copied().collect();
        v.sort_unstable();
        v
    }

    /// The sessions open, for the meter to show.
    pub fn peers(&self) -> Vec<Peer> {
        let g = self.lock();
        let mut v: Vec<Peer> =
            g.sessions.iter().map(|(&id, s)| Peer { id, kind: s.kind, address: s.address.clone() }).collect();
        v.sort_by_key(|p| p.id);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn soon() -> Instant {
        Instant::now() + Duration::from_millis(50)
    }

    #[test]
    fn messages_go_out_and_responses_come_back() {
        let hub = Hub::new();
        let s = hub.open(Kind::Vxi11, "10.0.0.5");
        hub.message(s, b"*IDN?".to_vec(), false);
        assert_eq!(hub.outstanding(s), 1);
        assert_eq!(
            hub.take_events(),
            vec![(s, Event::Opened), (s, Event::Message { bytes: b"*IDN?".to_vec(), interrupted: false })]
        );
        assert_eq!(hub.wait_output(s, soon(), 0), Wait::Timeout);
        hub.done(s, Some(b"ID\n".to_vec()));
        assert_eq!(hub.outstanding(s), 0);
        assert_eq!(hub.stb(s), 0x10);
        assert_eq!(hub.wait_output(s, soon(), 0), Wait::Data);
        assert_eq!(hub.read(s, 100, None), Chunk { data: b"ID\n".to_vec(), end: true, term: false });
        assert_eq!(hub.stb(s), 0);
        assert_eq!(hub.wait_output(s, soon(), 0), Wait::Nothing);
    }

    #[test]
    fn reads_in_pieces_and_up_to_a_termination_character() {
        let hub = Hub::new();
        let s = hub.open(Kind::Vxi11, "");
        hub.message(s, b"X?".to_vec(), false);
        hub.done(s, Some(b"1,2;3\n".to_vec()));
        assert_eq!(hub.read(s, 2, None), Chunk { data: b"1,".to_vec(), end: false, term: false });
        assert_eq!(hub.read(s, 10, Some(b';')), Chunk { data: b"2;".to_vec(), end: false, term: true });
        assert_eq!(hub.read(s, 10, None), Chunk { data: b"3\n".to_vec(), end: true, term: false });
    }

    #[test]
    fn a_writer_waits_for_data_and_does_not_spin() {
        let hub = Hub::new();
        let s = hub.open(Kind::Socket, "");
        // nothing running, nothing to send: the wait sleeps to its deadline
        let t = Instant::now();
        assert_eq!(hub.wait_data(s, t + Duration::from_millis(60)), Wait::Timeout);
        assert!(t.elapsed() >= Duration::from_millis(55));
        hub.message(s, b"X?".to_vec(), false);
        hub.done(s, Some(b"1\n".to_vec()));
        assert_eq!(hub.wait_data(s, soon()), Wait::Data);
        hub.close(s);
        assert_eq!(hub.wait_data(s, soon()), Wait::Closed);
    }

    #[test]
    fn a_clear_drops_the_output_and_waits_for_the_loop() {
        let hub = Hub::new();
        let s = hub.open(Kind::Vxi11, "");
        hub.message(s, b"READ?".to_vec(), false);
        hub.done(s, Some(b"old\n".to_vec()));
        hub.message(s, b"READ?".to_vec(), false);
        let gen = hub.clear(s);
        assert_eq!(hub.backlog(s), 0);
        assert!(!hub.wait_cleared(s, gen, soon()));
        hub.cleared(s);
        assert!(hub.wait_cleared(s, gen, soon()));
        assert_eq!(hub.outstanding(s), 0);
    }

    #[test]
    fn an_abort_ends_a_wait_and_a_close_ends_the_session() {
        let hub = Hub::new();
        let s = hub.open(Kind::Vxi11, "");
        hub.message(s, b"READ?".to_vec(), false);
        let a = hub.aborts(s);
        let h = Arc::clone(&hub);
        let t = std::thread::spawn(move || h.wait_output(s, Instant::now() + Duration::from_secs(10), a));
        std::thread::sleep(Duration::from_millis(30));
        hub.abort(s);
        assert_eq!(t.join().unwrap(), Wait::Aborted);
        hub.close(s);
        assert_eq!(hub.wait_output(s, soon(), hub.aborts(s)), Wait::Closed);
        assert!(hub.take_events().contains(&(s, Event::Closed)));
        // the loop's answers for a gone session are dropped
        hub.done(s, Some(b"late\n".to_vec()));
        assert!(hub.ids().is_empty());
    }

    #[test]
    fn the_status_byte_has_the_sessions_own_message_available() {
        let hub = Hub::new();
        let a = hub.open(Kind::Socket, "a");
        let b = hub.open(Kind::Socket, "b");
        hub.set_stb(a, 0x24 | 0x10);
        hub.set_stb(b, 0x04);
        hub.message(a, b"X?".to_vec(), false);
        hub.done(a, Some(b"1\n".to_vec()));
        assert_eq!(hub.stb(a), 0x34);
        assert_eq!(hub.stb(b), 0x04);
        assert_eq!(hub.peers().len(), 2);
    }
}
