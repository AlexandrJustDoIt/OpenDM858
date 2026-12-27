// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The status model of IEEE 488.2 chapter 11 and SCPI-99 chapter 9, with the bits Keysight's Truevolt meters give
//! their registers.
//!
//! Each I/O session keeps its own error queue, Standard Event Status Register and event registers, as on Keysight's
//! meters: an error goes to the session whose command caused it. The conditions are the instrument's; a rise in one
//! is latched into every session's event register. The Status Byte is put together when asked: the error queue not
//! empty (bit 2), the summaries of the questionable (bit 3) and operation (bit 7) registers and of the standard
//! events (bit 5), the session's message available (bit 4, from its output), and the master summary (bit 6).

use std::collections::VecDeque;

use super::error::{code, esr, Error};

/// The Status Byte's bits.
pub mod stb {
    /// Error/event queue not empty (SCPI-99 9.3).
    pub const EAV: u8 = 1 << 2;
    /// The questionable data summary.
    pub const QUES: u8 = 1 << 3;
    /// Message available: a response waits to be read.
    pub const MAV: u8 = 1 << 4;
    /// The standard event summary.
    pub const ESB: u8 = 1 << 5;
    /// Master summary status / request service.
    pub const MSS: u8 = 1 << 6;
    /// The operation status summary.
    pub const OPER: u8 = 1 << 7;
}

/// The Standard Operation Register's bits (Truevolt).
pub mod oper {
    pub const CALIBRATING: u16 = 1 << 0;
    /// Initiated, and making or about to make a measurement.
    pub const MEASURING: u16 = 1 << 4;
    pub const WAITING_FOR_TRIGGER: u16 = 1 << 5;
    /// The configuration changed since the last INIT, READ? or MEASure? - from the panel or from SCPI.
    pub const CONFIG_CHANGE: u16 = 1 << 8;
    /// DATA:POINts:EVENt:THReshold readings are in the memory.
    pub const MEMORY_THRESHOLD: u16 = 1 << 9;
    /// A session holds the lock.
    pub const LOCKED: u16 = 1 << 10;
    /// Some session has an error in its queue.
    pub const GLOBAL_ERROR: u16 = 1 << 13;
}

/// The Questionable Data Register's bits (Truevolt). The overloads are events only: their condition reads 0.
pub mod ques {
    pub const VOLTAGE_OVERLOAD: u16 = 1 << 0;
    pub const CURRENT_OVERLOAD: u16 = 1 << 1;
    pub const SAMPLE_TIMING: u16 = 1 << 2;
    pub const TEMPERATURE_OVERLOAD: u16 = 1 << 4;
    pub const FREQUENCY_OVERLOAD: u16 = 1 << 5;
    pub const CALIBRATION_CORRUPT: u16 = 1 << 8;
    pub const RESISTANCE_OVERLOAD: u16 = 1 << 9;
    pub const CAPACITANCE_OVERLOAD: u16 = 1 << 10;
    pub const LOWER_LIMIT_FAILED: u16 = 1 << 11;
    pub const UPPER_LIMIT_FAILED: u16 = 1 << 12;
    pub const MEMORY_OVERFLOW: u16 = 1 << 14;
    /// The bits that are only ever events.
    pub const EVENTS_ONLY: u16 = VOLTAGE_OVERLOAD
        | CURRENT_OVERLOAD
        | TEMPERATURE_OVERLOAD
        | FREQUENCY_OVERLOAD
        | RESISTANCE_OVERLOAD
        | CAPACITANCE_OVERLOAD;
}

/// The longest error queue (Keysight: 20).
pub const QUEUE: usize = 20;

/// One session's registers and error queue.
#[derive(Clone, Debug, Default)]
pub struct Registers {
    pub esr: u8,
    pub ese: u8,
    pub sre: u8,
    pub oper_event: u16,
    pub oper_enable: u16,
    pub ques_event: u16,
    pub ques_enable: u16,
    errors: VecDeque<Error>,
}

impl Registers {
    /// A session's registers at power-on: PON set, everything else clear.
    pub fn powered_on() -> Self {
        Self { esr: esr::PON, ..Self::default() }
    }

    /// Queues an error and sets its event bit. A full queue keeps its first errors and its last place says -350 (Queue
    /// overflow); nothing more is kept until it is read.
    pub fn push(&mut self, e: Error) {
        self.esr |= e.esr_bit();
        if self.errors.len() < QUEUE {
            self.errors.push_back(e);
        } else if let Some(last) = self.errors.back_mut() {
            if last.code != code::QUEUE_OVERFLOW {
                *last = Error::new(code::QUEUE_OVERFLOW);
            }
        }
    }

    /// The oldest error, taken off the queue; "No error" when there is none.
    pub fn next_error(&mut self) -> Error {
        self.errors.pop_front().unwrap_or(Error::new(code::NO_ERROR))
    }

    pub fn error_count(&self) -> usize {
        self.errors.len()
    }

    pub fn errors(&self) -> impl Iterator<Item = &Error> {
        self.errors.iter()
    }

    /// `*CLS`: the event registers and the error queue; the enables stay.
    pub fn clear(&mut self) {
        self.esr = 0;
        self.oper_event = 0;
        self.ques_event = 0;
        self.errors.clear();
    }

    /// `STATus:PRESet`: the SCPI enables cleared (the IEEE 488.2 ones stay).
    pub fn preset(&mut self) {
        self.oper_enable = 0;
        self.ques_enable = 0;
    }

    /// `*ESR?`: read and cleared.
    pub fn take_esr(&mut self) -> u8 {
        std::mem::take(&mut self.esr)
    }

    /// Latches conditions that rose into the event registers.
    pub fn latch(&mut self, oper_rose: u16, ques_rose: u16) {
        self.oper_event |= oper_rose;
        self.ques_event |= ques_rose;
    }

    /// The Status Byte with this session's message-available bit.
    pub fn stb(&self, mav: bool) -> u8 {
        let mut b = 0;
        if !self.errors.is_empty() {
            b |= stb::EAV;
        }
        if self.ques_event & self.ques_enable != 0 {
            b |= stb::QUES;
        }
        if mav {
            b |= stb::MAV;
        }
        if self.esr & self.ese != 0 {
            b |= stb::ESB;
        }
        if self.oper_event & self.oper_enable != 0 {
            b |= stb::OPER;
        }
        if b & self.sre & !stb::MSS != 0 {
            b |= stb::MSS;
        }
        b
    }
}

/// The instrument's conditions, and what rose since they were last latched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Conditions {
    pub oper: u16,
    pub ques: u16,
}

impl Conditions {
    /// Sets the conditions to `now`; returns the bits that rose (an events-only bit rises each time it is given).
    pub fn update(&mut self, now: Conditions, events: Conditions) -> Conditions {
        let rose =
            Conditions { oper: (now.oper & !self.oper) | events.oper, ques: (now.ques & !self.ques) | events.ques };
        *self = Conditions { oper: now.oper, ques: now.ques & !ques::EVENTS_ONLY };
        rose
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_set_their_event_bits_and_the_queue_overflows_as_keysight_says() {
        let mut r = Registers::powered_on();
        assert_eq!(r.take_esr(), esr::PON);
        r.push(Error::new(code::UNDEFINED_HEADER));
        r.push(Error::new(code::DATA_OUT_OF_RANGE));
        assert_eq!(r.esr, esr::CME | esr::EXE);
        for _ in 0..30 {
            r.push(Error::new(code::SYNTAX));
        }
        assert_eq!(r.error_count(), QUEUE);
        assert_eq!(r.next_error().code, code::UNDEFINED_HEADER);
        let rest: Vec<i32> = (0..QUEUE - 1).map(|_| r.next_error().code).collect();
        assert_eq!(*rest.last().unwrap(), code::QUEUE_OVERFLOW);
        assert_eq!(r.next_error().response(), "+0,\"No error\"");
        // read empty, it takes errors again
        r.push(Error::new(code::SYNTAX));
        assert_eq!(r.next_error().code, code::SYNTAX);
    }

    #[test]
    fn the_status_byte_sums_what_is_enabled() {
        let mut r = Registers::powered_on();
        r.take_esr();
        assert_eq!(r.stb(false), 0);
        assert_eq!(r.stb(true), stb::MAV);
        r.push(Error::new(code::SYNTAX));
        assert_eq!(r.stb(false), stb::EAV);
        r.ese = esr::CME;
        assert_eq!(r.stb(false), stb::EAV | stb::ESB);
        r.sre = stb::ESB;
        assert_eq!(r.stb(false), stb::EAV | stb::ESB | stb::MSS);
        r.latch(oper::MEASURING, ques::UPPER_LIMIT_FAILED);
        assert_eq!(r.stb(false) & (stb::OPER | stb::QUES), 0, "not enabled");
        r.oper_enable = oper::MEASURING;
        r.ques_enable = ques::UPPER_LIMIT_FAILED;
        assert_eq!(r.stb(false) & (stb::OPER | stb::QUES), stb::OPER | stb::QUES);
        // *CLS clears the events and the queue, the enables stay
        r.clear();
        assert_eq!(r.stb(false), 0);
        assert_eq!((r.ese, r.sre, r.oper_enable), (esr::CME, stb::ESB, oper::MEASURING));
        r.preset();
        assert_eq!((r.oper_enable, r.ques_enable, r.ese), (0, 0, esr::CME));
    }

    #[test]
    fn conditions_latch_their_rises_and_overloads_only_as_events() {
        let mut c = Conditions::default();
        let rose = c.update(Conditions { oper: oper::MEASURING, ques: 0 }, Conditions::default());
        assert_eq!(rose.oper, oper::MEASURING);
        // the same again rises nothing
        let rose = c.update(Conditions { oper: oper::MEASURING, ques: 0 }, Conditions::default());
        assert_eq!(rose, Conditions::default());
        // an overload is an event each time, and never a condition
        let rose = c.update(Conditions { oper: 0, ques: 0 }, Conditions { oper: 0, ques: ques::VOLTAGE_OVERLOAD });
        assert_eq!(rose.ques, ques::VOLTAGE_OVERLOAD);
        assert_eq!(c.ques, 0);
    }
}
