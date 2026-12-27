// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! ONC RPC version 2 (RFC 5531) as VXI-11 and the portmapper use it: XDR data (RFC 4506), the call and reply
//! messages, and over TCP the record marking that frames them (fragments, the last one flagged).
//!
//! Any credentials are taken (VISA libraries send AUTH_NONE or AUTH_SYS); replies carry AUTH_NONE. A call this server
//! cannot read gets the reply RFC 5531 has for it - GARBAGE_ARGS, PROG_UNAVAIL, PROG_MISMATCH, PROC_UNAVAIL, or
//! RPC_MISMATCH for a version other than 2; bytes that are no call at all get no reply.

use std::io::{self, Read, Write};

/// XDR decoding.
pub struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

/// The arguments ran out or did not fit: GARBAGE_ARGS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Garbage;

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8]) -> Self {
        Self { b, i: 0 }
    }

    pub fn u32(&mut self) -> Result<u32, Garbage> {
        let v = self.b.get(self.i..self.i + 4).ok_or(Garbage)?;
        self.i += 4;
        Ok(u32::from_be_bytes([v[0], v[1], v[2], v[3]]))
    }

    pub fn i32(&mut self) -> Result<i32, Garbage> {
        self.u32().map(|v| v as i32)
    }

    pub fn bool(&mut self) -> Result<bool, Garbage> {
        match self.u32()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Garbage),
        }
    }

    /// Variable-length opaque data (or a string): its length, the bytes, padding to four.
    pub fn opaque(&mut self) -> Result<&'a [u8], Garbage> {
        let n = self.u32()? as usize;
        let v = self.b.get(self.i..self.i.checked_add(n).ok_or(Garbage)?).ok_or(Garbage)?;
        self.i += n;
        self.i = self.i.checked_add((4 - n % 4) % 4).ok_or(Garbage)?;
        if self.i > self.b.len() {
            return Err(Garbage);
        }
        Ok(v)
    }

    /// Opaque data no longer than `max`.
    pub fn opaque_max(&mut self, max: usize) -> Result<&'a [u8], Garbage> {
        let v = self.opaque()?;
        if v.len() > max {
            return Err(Garbage);
        }
        Ok(v)
    }
}

/// XDR encoding.
#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn new() -> Self {
        Self(Vec::with_capacity(64))
    }

    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }

    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.u32(v as u32)
    }

    pub fn bool(&mut self, v: bool) -> &mut Self {
        self.u32(u32::from(v))
    }

    pub fn opaque(&mut self, d: &[u8]) -> &mut Self {
        self.u32(d.len() as u32);
        self.0.extend_from_slice(d);
        self.0.resize(self.0.len() + (4 - d.len() % 4) % 4, 0);
        self
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

const CALL: u32 = 0;
const REPLY: u32 = 1;
const MSG_ACCEPTED: u32 = 0;
const MSG_DENIED: u32 = 1;
const RPC_MISMATCH: u32 = 0;
const AUTH_NONE: u32 = 0;
/// The largest credential or verifier body (RFC 5531 8.2).
const MAX_AUTH: usize = 400;

/// A decoded call.
pub struct Call<'a> {
    pub xid: u32,
    pub prog: u32,
    pub vers: u32,
    pub proc_: u32,
    pub args: Reader<'a>,
}

/// What a program answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The results, XDR-encoded.
    Success(Vec<u8>),
    ProgUnavail,
    ProgMismatch(u32, u32),
    ProcUnavail,
    GarbageArgs,
    SystemErr,
}

/// What a message that is no call to serve comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotServed {
    /// Not a call (a reply, a fragment of nothing): dropped without a reply.
    Drop,
    /// An RPC version other than 2: denied.
    Mismatch(u32),
}

/// Decodes a call message.
pub fn parse_call(msg: &[u8]) -> Result<Call<'_>, NotServed> {
    let mut r = Reader::new(msg);
    let xid = r.u32().map_err(|_| NotServed::Drop)?;
    if r.u32().map_err(|_| NotServed::Drop)? != CALL {
        return Err(NotServed::Drop);
    }
    let rpcvers = r.u32().map_err(|_| NotServed::Drop)?;
    if rpcvers != 2 {
        return Err(NotServed::Mismatch(xid));
    }
    let prog = r.u32().map_err(|_| NotServed::Drop)?;
    let vers = r.u32().map_err(|_| NotServed::Drop)?;
    let proc_ = r.u32().map_err(|_| NotServed::Drop)?;
    // credentials and verifier: any flavor, their bodies passed over
    for _ in 0..2 {
        r.u32().map_err(|_| NotServed::Drop)?;
        r.opaque_max(MAX_AUTH).map_err(|_| NotServed::Drop)?;
    }
    Ok(Call { xid, prog, vers, proc_, args: r })
}

/// The reply message to a call.
pub fn reply(xid: u32, r: &Reply) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(xid).u32(REPLY).u32(MSG_ACCEPTED).u32(AUTH_NONE).u32(0);
    match r {
        Reply::Success(results) => {
            w.u32(0);
            w.0.extend_from_slice(results);
        }
        Reply::ProgUnavail => {
            w.u32(1);
        }
        Reply::ProgMismatch(lo, hi) => {
            w.u32(2).u32(*lo).u32(*hi);
        }
        Reply::ProcUnavail => {
            w.u32(3);
        }
        Reply::GarbageArgs => {
            w.u32(4);
        }
        Reply::SystemErr => {
            w.u32(5);
        }
    }
    w.into_bytes()
}

/// The denial of a call with another RPC version: version 2 is the only one.
pub fn deny_version(xid: u32) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(xid).u32(REPLY).u32(MSG_DENIED).u32(RPC_MISMATCH).u32(2).u32(2);
    w.into_bytes()
}

/// A whole message through `f`: its reply, or none.
pub fn dispatch(msg: &[u8], f: impl FnOnce(&mut Call) -> Reply) -> Option<Vec<u8>> {
    match parse_call(msg) {
        Ok(mut call) => {
            let r = f(&mut call);
            Some(reply(call.xid, &r))
        }
        Err(NotServed::Mismatch(xid)) => Some(deny_version(xid)),
        Err(NotServed::Drop) => None,
    }
}

/// Reads one record over TCP: fragments until the last one, at most `max` bytes in all.
pub fn read_record(s: &mut impl Read, max: usize) -> io::Result<Vec<u8>> {
    let mut rec = Vec::new();
    loop {
        let mut h = [0u8; 4];
        s.read_exact(&mut h)?;
        let h = u32::from_be_bytes(h);
        let len = (h & 0x7fff_ffff) as usize;
        if rec.len() + len > max {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "an RPC record over the limit"));
        }
        let start = rec.len();
        rec.resize(start + len, 0);
        s.read_exact(&mut rec[start..])?;
        if h & 0x8000_0000 != 0 {
            return Ok(rec);
        }
    }
}

/// Writes one record over TCP, as a single last fragment.
pub fn write_record(s: &mut impl Write, msg: &[u8]) -> io::Result<()> {
    let mut out = Vec::with_capacity(msg.len() + 4);
    out.extend_from_slice(&(0x8000_0000u32 | msg.len() as u32).to_be_bytes());
    out.extend_from_slice(msg);
    s.write_all(&out)?;
    s.flush()
}

/// The calls a test or a client makes.
pub mod client {
    use super::*;

    /// A call message with AUTH_NONE.
    pub fn call(xid: u32, prog: u32, vers: u32, proc_: u32, args: &[u8]) -> Vec<u8> {
        let mut w = Writer::new();
        w.u32(xid).u32(CALL).u32(2).u32(prog).u32(vers).u32(proc_).u32(0).u32(0).u32(0).u32(0);
        w.0.extend_from_slice(args);
        w.into_bytes()
    }

    /// The results of an accepted, successful reply to `xid`.
    pub fn results(msg: &[u8], xid: u32) -> Result<Reader<'_>, String> {
        let mut r = Reader::new(msg);
        let g = |_| "short reply".to_string();
        if r.u32().map_err(g)? != xid {
            return Err("another xid".into());
        }
        if r.u32().map_err(g)? != REPLY {
            return Err("not a reply".into());
        }
        if r.u32().map_err(g)? != MSG_ACCEPTED {
            return Err("denied".into());
        }
        r.u32().map_err(g)?;
        r.opaque().map_err(g)?;
        match r.u32().map_err(g)? {
            0 => Ok(r),
            s => Err(format!("accept_stat {s}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdr_round_trips_with_padding() {
        let mut w = Writer::new();
        w.u32(7).i32(-2).bool(true).opaque(b"inst0").opaque(b"");
        let b = w.into_bytes();
        assert_eq!(b.len(), 4 + 4 + 4 + (4 + 8) + 4);
        let mut r = Reader::new(&b);
        assert_eq!(r.u32(), Ok(7));
        assert_eq!(r.i32(), Ok(-2));
        assert_eq!(r.bool(), Ok(true));
        assert_eq!(r.opaque(), Ok(&b"inst0"[..]));
        assert_eq!(r.opaque(), Ok(&b""[..]));
        assert_eq!(r.u32(), Err(Garbage));
    }

    #[test]
    fn an_opaque_longer_than_the_message_is_garbage() {
        let mut w = Writer::new();
        w.u32(1000);
        let b = w.into_bytes();
        assert_eq!(Reader::new(&b).opaque(), Err(Garbage));
        let mut w = Writer::new();
        w.u32(u32::MAX);
        let b = w.into_bytes();
        assert_eq!(Reader::new(&b).opaque(), Err(Garbage));
    }

    /// A GETPORT call as RFC 1833 lays it out, byte by byte.
    #[test]
    fn a_portmapper_call_byte_by_byte() {
        let mut args = Writer::new();
        args.u32(0x0607af).u32(1).u32(6).u32(0);
        let msg = client::call(0x1234_5678, 100_000, 2, 3, &args.into_bytes());
        let expect: [u32; 14] = [0x1234_5678, 0, 2, 100_000, 2, 3, 0, 0, 0, 0, 0x0607af, 1, 6, 0];
        let words: Vec<u32> = msg.chunks(4).map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]])).collect();
        assert_eq!(words, expect);
        let mut call = parse_call(&msg).unwrap();
        assert_eq!((call.xid, call.prog, call.vers, call.proc_), (0x1234_5678, 100_000, 2, 3));
        assert_eq!(call.args.u32(), Ok(0x0607af));
        // its reply: accepted, AUTH_NONE verifier, success, the port
        let mut res = Writer::new();
        res.u32(1024);
        let r = reply(0x1234_5678, &Reply::Success(res.into_bytes()));
        let words: Vec<u32> = r.chunks(4).map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]])).collect();
        assert_eq!(words, [0x1234_5678, 1, 0, 0, 0, 0, 1024]);
        assert_eq!(client::results(&r, 0x1234_5678).unwrap().u32(), Ok(1024));
    }

    #[test]
    fn other_versions_are_denied_and_non_calls_dropped() {
        let mut msg = client::call(9, 100_000, 2, 0, &[]);
        msg[8..12].copy_from_slice(&3u32.to_be_bytes());
        let r = dispatch(&msg, |_| Reply::Success(Vec::new())).unwrap();
        let words: Vec<u32> = r.chunks(4).map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]])).collect();
        assert_eq!(words, [9, 1, 1, 0, 2, 2]);
        assert_eq!(dispatch(&reply(9, &Reply::ProcUnavail), |_| Reply::ProcUnavail), None);
        assert_eq!(dispatch(&[1, 2, 3], |_| Reply::ProcUnavail), None);
    }

    #[test]
    fn records_in_fragments_and_over_the_limit() {
        let mut stream = Vec::new();
        stream.extend_from_slice(&3u32.to_be_bytes());
        stream.extend_from_slice(b"abc");
        stream.extend_from_slice(&(0x8000_0000u32 | 2).to_be_bytes());
        stream.extend_from_slice(b"de");
        assert_eq!(read_record(&mut &stream[..], 100).unwrap(), b"abcde");
        assert!(read_record(&mut &stream[..], 4).is_err());
        let mut out = Vec::new();
        write_record(&mut out, b"xyz").unwrap();
        assert_eq!(out, [0x80, 0, 0, 3, b'x', b'y', b'z']);
    }

    #[test]
    fn random_messages_never_panic() {
        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for _ in 0..20_000 {
            let len = (next() % 96) as usize;
            let mut msg: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            if len >= 8 && next() % 2 == 0 {
                msg[4..8].copy_from_slice(&0u32.to_be_bytes());
            }
            let _ = dispatch(&msg, |c| {
                let _ = c.args.opaque();
                let _ = c.args.u32();
                Reply::GarbageArgs
            });
            let _ = read_record(&mut &msg[..], 64);
        }
    }
}
