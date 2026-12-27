// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Where a program message ends (IEEE 488.2 7.5): at a newline outside block data, and at the end of a VXI-11 write
//! that carries the END flag. The raw socket's stream and a VXI-11 link's writes go through a [`Splitter`] each.

/// What a [`Splitter`] hands on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// A whole program message, its terminator taken off.
    Message(Vec<u8>),
    /// A message longer than the input buffer: it was dropped up to its terminator (-223, "Too much data").
    Overflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Normal,
    /// Inside a string opened by this quote.
    Quoted(u8),
    /// After `#`: the block's kind comes next.
    Hash,
    /// Reading the `n` digits of a block's length; `got` so far, `len` their value.
    Length {
        n: u8,
        got: u8,
        len: usize,
    },
    /// A block's bytes, this many left.
    Data(usize),
    /// An indefinite block (`#0`): to the terminator.
    Indefinite,
    /// Past the buffer's limit: the message is dropped up to its terminator.
    Dropping,
}

/// Cuts a byte stream into program messages (IEEE 488.2 7.5): at a newline outside block data, and at the end of a
/// write that carries END (VXI-11's END flag). Strings are followed so a `#` in one starts no block. A message
/// longer than `limit` is dropped.
pub struct Splitter {
    buf: Vec<u8>,
    state: State,
    limit: usize,
}

impl Splitter {
    pub fn new(limit: usize) -> Self {
        Self { buf: Vec::new(), state: State::Normal, limit }
    }

    /// Bytes held of a message not yet ended.
    pub fn pending(&self) -> usize {
        self.buf.len()
    }

    /// Drops what is held (a device clear).
    pub fn clear(&mut self) {
        self.buf.clear();
        self.state = State::Normal;
    }

    /// Takes `bytes`; `end` says the write ends with them (VXI-11's END). The messages they complete go to `out`.
    pub fn feed(&mut self, bytes: &[u8], end: bool, out: &mut Vec<Piece>) {
        for &c in bytes {
            if self.state == State::Dropping {
                if c == b'\n' {
                    self.state = State::Normal;
                    out.push(Piece::Overflow);
                }
                continue;
            }
            match self.state {
                // a newline ends the message inside a string too: a quote left open must not swallow the lines
                // after it (only a block, whose length is given, carries newlines)
                State::Normal | State::Indefinite | State::Quoted(_) if c == b'\n' => {
                    out.push(Piece::Message(std::mem::take(&mut self.buf)));
                    self.state = State::Normal;
                    continue;
                }
                State::Normal => {
                    if c == b'"' || c == b'\'' {
                        self.state = State::Quoted(c);
                    } else if c == b'#' {
                        self.state = State::Hash;
                    }
                }
                State::Quoted(q) => {
                    // a doubled quote closes and opens again: the same either way
                    if c == q {
                        self.state = State::Normal;
                    }
                }
                State::Hash => {
                    self.state = match c {
                        b'0' => State::Indefinite,
                        b'1'..=b'9' => State::Length { n: c - b'0', got: 0, len: 0 },
                        b'\n' => {
                            out.push(Piece::Message(std::mem::take(&mut self.buf)));
                            self.state = State::Normal;
                            continue;
                        }
                        _ => State::Normal,
                    };
                }
                State::Length { n, got, len } => {
                    if c.is_ascii_digit() {
                        let len = len.saturating_mul(10).saturating_add((c - b'0') as usize);
                        self.state = if got + 1 == n {
                            if len == 0 {
                                State::Normal
                            } else {
                                State::Data(len)
                            }
                        } else {
                            State::Length { n, got: got + 1, len }
                        };
                    } else if c == b'\n' {
                        out.push(Piece::Message(std::mem::take(&mut self.buf)));
                        self.state = State::Normal;
                        continue;
                    } else {
                        // not a block after all: the parser will say so
                        self.state = State::Normal;
                    }
                }
                State::Data(left) => {
                    self.state = if left <= 1 { State::Normal } else { State::Data(left - 1) };
                }
                State::Indefinite | State::Dropping => {}
            }
            if self.buf.len() >= self.limit {
                self.buf.clear();
                self.state = State::Dropping;
                continue;
            }
            self.buf.push(c);
        }
        if end {
            match self.state {
                State::Dropping => out.push(Piece::Overflow),
                _ if !self.buf.is_empty() => out.push(Piece::Message(std::mem::take(&mut self.buf))),
                _ => {}
            }
            self.state = State::Normal;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_splitter_cuts_at_newlines_but_not_inside_blocks() {
        let mut s = Splitter::new(1024);
        let mut out = Vec::new();
        s.feed(b"*IDN?\nDISP:TEXT '#9'\nDATA #13x\ny\n*RST", false, &mut out);
        assert_eq!(
            out,
            vec![
                Piece::Message(b"*IDN?".to_vec()),
                Piece::Message(b"DISP:TEXT '#9'".to_vec()),
                Piece::Message(b"DATA #13x\ny".to_vec()),
            ]
        );
        assert_eq!(s.pending(), 4);
        out.clear();
        // the rest arrives with END: it is a message of its own
        s.feed(b";*CLS", true, &mut out);
        assert_eq!(out, vec![Piece::Message(b"*RST;*CLS".to_vec())]);
        // in pieces, a block's length across feeds
        out.clear();
        for chunk in [&b"X #2"[..], b"1", b"0abcde\nfghij", b"\n"] {
            s.feed(chunk, false, &mut out);
        }
        assert_eq!(out, vec![Piece::Message(b"X #210abcde\nfghij".to_vec())]);
    }

    #[test]
    fn a_quote_left_open_does_not_swallow_the_next_lines() {
        let mut s = Splitter::new(1024);
        let mut out = Vec::new();
        s.feed(b"DISP:TEXT 'open\n*IDN?\n", false, &mut out);
        assert_eq!(out, vec![Piece::Message(b"DISP:TEXT 'open".to_vec()), Piece::Message(b"*IDN?".to_vec())]);
    }

    #[test]
    fn the_splitter_drops_a_message_too_long_and_says_so() {
        let mut s = Splitter::new(8);
        let mut out = Vec::new();
        s.feed(b"0123456789abc\n*IDN?\n", false, &mut out);
        assert_eq!(out, vec![Piece::Overflow, Piece::Message(b"*IDN?".to_vec())]);
        out.clear();
        s.feed(b"0123456789", true, &mut out);
        assert_eq!(out, vec![Piece::Overflow]);
    }

    #[test]
    fn random_bytes_never_panic() {
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let alphabet = b"*:;,?#\"'()+-.eE0123456789ABCabc \t\n\r\x00\xff";
        for _ in 0..20_000 {
            let len = (next() % 40) as usize;
            let msg: Vec<u8> = (0..len).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
            let mut s = Splitter::new(16);
            let mut out = Vec::new();
            s.feed(&msg, next() % 2 == 0, &mut out);
            assert!(s.pending() <= 16);
        }
    }
}
