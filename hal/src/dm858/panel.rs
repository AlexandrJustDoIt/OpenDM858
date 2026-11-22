// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! DM858 front-panel MCU protocol on `/dev/ttyS3`, reconstructed from the stock app
//! (`com.rigol.keyboard.KeyboardManage`).
//!
//! Every frame is six bytes and both directions use the same layout:
//!
//! ```text
//!   FA | group | code | event | crc | AF
//!        \_____________/   ^
//!          CRC7/MMC over these three bytes (poly 0x09, init 0, shifted right at the end)
//! ```
//!
//! The stock app scans the UART stream for `FA`, checks the tail and the CRC, then dispatches on `group`:
//! `1` = key scan code, `3` = power status, `4` = system answer. Send groups are `1` = LED mode 1 (bit mask),
//! `2` = LED mode 2 (per-LED), `3` = power command, `4` = system command. All facts below come from the smali of
//! `PanelKeyCodeParam` and `KeyboardManage`; see `docs/dm858.md`.

/// Frame head.
pub const HEAD: u8 = 0xfa;
/// Frame tail.
pub const TAIL: u8 = 0xaf;
/// Length of one frame.
pub const FRAME_LEN: usize = 6;
/// UART baud rate of the panel link (the stock app passes `0x16e360` = 1_500_000).
pub const BAUD: u32 = 1_500_000;
/// Key value the panel reports for "no key".
pub const INVALID_KEY: u8 = 0xfe;

/// CRC-7/MMC over a byte slice (poly 0x09, init 0), shifted right once, as in `KeyboardManage.crc7_mmc`.
pub fn crc7(bytes: &[u8]) -> u8 {
    let mut c: u8 = 0;
    for &b in bytes {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x12 } else { c << 1 };
        }
    }
    c >> 1
}

/// A panel frame as the three payload bytes (`group`, `code`, `event`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub group: u8,
    pub code: u8,
    pub event: u8,
}

impl Frame {
    pub const fn new(group: u8, code: u8, event: u8) -> Self {
        Self { group, code, event }
    }

    /// The CRC byte of this frame.
    pub fn crc(&self) -> u8 {
        crc7(&[self.group, self.code, self.event])
    }

    /// The six bytes to write to `/dev/ttyS3`.
    pub fn encode(&self) -> [u8; FRAME_LEN] {
        [HEAD, self.group, self.code, self.event, self.crc(), TAIL]
    }
}

/// Why a byte stream did not contain a valid frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// Fewer than six bytes were available.
    Truncated,
    /// No `FA` head byte in the buffer.
    NoHead,
    /// The byte at index 5 is not `AF`.
    BadTail,
    /// The CRC byte does not match the payload.
    BadCrc,
}

/// Splits a UART buffer into frames.
///
/// Mirrors the stock parser: skips bytes until `FA`, then requires a full frame with a valid tail and CRC. On error the
/// caller keeps the bytes after the rejected head and tries again, so a corrupted frame costs one byte of resync.
pub struct FrameParser {
    buf: Vec<u8>,
}

impl Default for FrameParser {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameParser {
    pub const fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Next valid frame, or the reason the current buffer cannot produce one. Bytes consumed by a valid frame are
    /// removed; on error the offending head (or leading garbage) is dropped.
    pub fn next(&mut self) -> Result<Option<Frame>, FrameError> {
        loop {
            let Some(head) = self.buf.iter().position(|&b| b == HEAD) else {
                // Everything is garbage; keep nothing.
                self.buf.clear();
                return Ok(None);
            };
            if head > 0 {
                self.buf.drain(..head);
            }
            if self.buf.len() < FRAME_LEN {
                return Ok(None);
            }
            let f = Frame::new(self.buf[1], self.buf[2], self.buf[3]);
            if self.buf[5] != TAIL {
                self.buf.drain(..1);
                return Err(FrameError::BadTail);
            }
            if self.buf[4] != f.crc() {
                self.buf.drain(..1);
                return Err(FrameError::BadCrc);
            }
            self.buf.drain(..FRAME_LEN);
            return Ok(Some(f));
        }
    }
}

/// Send groups (`UartSendCodeGroupEnum`).
pub mod send_group {
    pub const LED_MODE1: u8 = 1;
    pub const LED_MODE2: u8 = 2;
    pub const POWER_CMD: u8 = 3;
    pub const SYSTEM_CMD: u8 = 4;
}

/// Receive groups (`UartGetCodeGroupEnum`). Note that the values are not contiguous: there is no group 2.
pub mod get_group {
    pub const KEYCODE: u8 = 1;
    pub const PDPOWER: u8 = 3;
    pub const SYSTEM: u8 = 4;
}

/// Panel keys (`PanelKeyCodeParam.KEY_*`), the low byte of the reported scan code.
pub mod key {
    pub const DCV: u8 = 1;
    pub const DCI: u8 = 2;
    pub const TWO_WIRE: u8 = 3;
    pub const CONT: u8 = 4;
    pub const SECOND: u8 = 5;
    pub const ACV: u8 = 6;
    pub const ACI: u8 = 7;
    pub const CAP: u8 = 8;
    pub const FREQ: u8 = 9;
    pub const SHIFT: u8 = 0x0a;
    /// `KEY_BACK`, also `KEY_DOWN` in the stock constants.
    pub const BACK: u8 = 0x0b;
    pub const OK: u8 = 0x0c;
    pub const TRIG: u8 = 0x0d;
    pub const UTILITY: u8 = 0x0e;
    pub const MATH: u8 = 0x0f;
    pub const SAVE: u8 = 0x10;
    pub const MEAS: u8 = 0x11;
    pub const HELP: u8 = 0x12;
    pub const RUN_HOLD: u8 = 0x13;
    pub const SINGLE: u8 = 0x14;
    pub const UP: u8 = 0x15;
    pub const LEFT: u8 = 0x16;
    pub const RIGHT: u8 = 0x17;
    pub const DOWN: u8 = 0x18;
    pub const AUTO: u8 = 0x19;
    pub const POWER: u8 = 0xff;
}

/// `SystemManageEnum` of send group `SYSTEM_CMD`.
pub mod system_cmd {
    pub const SET_UPGRADE: u8 = 1;
    pub const GET_UPGRADE: u8 = 2;
    pub const GET_VERSION: u8 = 3;
    pub const SET_POWERMODE_OFF: u8 = 4;
    pub const SET_POWERMODE_ON: u8 = 5;
    pub const GET_PDSTATUS: u8 = 6;
    pub const SET_POWERNORMAL: u8 = 7;
}

/// `PowerManageEnum` of send group `POWER_CMD`.
pub mod power_cmd {
    pub const INFORM: u8 = 0;
    pub const DOWN: u8 = 1;
    pub const CANCEL: u8 = 2;
    pub const RESTART: u8 = 3;
}

/// Panel LED ids (`PanelLedEnum`), used with [`Frame`] group `LED_MODE2`, code = id, event = on/off.
/// Confirmed on DM858 hardware: current panel mode uses 1-based IDs.
/// 0=no LED, 1=DCV,2=DCI,3=2WR,4=CONT,5=2ND,6=ACV,7=ACI,8=CAP,9=FREQ,
/// 10=RUN/HOLD,11=SINGLE,12=SHIFT,13=4WR,14=DIODE,15=PERIOD. SENSOR/PRESET LED not observed.
pub mod led {
    pub const DCV: u8 = 1;
    pub const DCI: u8 = 2;
    pub const TWO_WIRE: u8 = 3;
    pub const CONT: u8 = 4;
    pub const SECOND: u8 = 5;
    pub const ACV: u8 = 6;
    pub const ACI: u8 = 7;
    pub const CAP: u8 = 8;
    pub const FREQ: u8 = 9;
    pub const RUN_HOLD: u8 = 10;
    pub const SINGLE: u8 = 11;
    pub const SHIFT: u8 = 12;
    pub const FOUR_WIRE: u8 = 13;
    pub const DIODE: u8 = 14;
    pub const PERIOD: u8 = 15;
    pub const SENSOR: u8 = 0; // no visible LED observed; keep for protocol completeness
}

/// After a key frame (`group == KEYCODE`) the stock app adds `0x4000_0000` to the 16-bit scan code and splits it again
/// with `getPanelKey`/`KEY_STATUS`. This is the low byte (key id) of that 16-bit code.
pub fn key_id(frame: Frame) -> Option<u8> {
    (frame.group == get_group::KEYCODE).then_some(frame.code)
}

/// Key status: the high byte of the scan code (`KEY_STATUS` masks `0xff00`). The stock code only compares it, so the
/// exact meaning ("pressed"/"released") is not proven yet; it is passed through unchanged.
pub fn key_status(frame: Frame) -> Option<u8> {
    (frame.group == get_group::KEYCODE).then_some(frame.event)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_stock_send_path() {
        // The stock send path builds `FA data[0..3] crc AF` with crc7_mmc(data, 0, 3).
        let f = Frame::new(1, 2, 3);
        assert_eq!(f.encode(), [0xfa, 0x01, 0x02, 0x03, f.crc(), 0xaf]);
        // Independent bit-by-bit reference.
        fn reference(bytes: &[u8]) -> u8 {
            let mut crc = 0u8;
            for &b in bytes {
                crc ^= b;
                for _ in 0..8 {
                    crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x12 } else { crc << 1 };
                }
            }
            crc >> 1
        }
        assert_eq!(f.crc(), reference(&[1, 2, 3]));
    }

    #[test]
    fn round_trip() {
        let f = Frame::new(send_group::SYSTEM_CMD, system_cmd::GET_VERSION, 0);
        let mut p = FrameParser::new();
        p.push(&f.encode());
        assert_eq!(p.next(), Ok(Some(f)));
        assert_eq!(p.next(), Ok(None));
    }

    #[test]
    fn resyncs_after_garbage_and_bad_crc() {
        let good = Frame::new(1, key::DCV, 1).encode();
        let mut p = FrameParser::new();
        p.push(&[0x00, 0x11, 0x22]);
        p.push(&good);
        assert_eq!(p.next(), Ok(Some(Frame::new(1, key::DCV, 1))));

        let mut bad = Frame::new(get_group::KEYCODE, key::ACV, 0).encode();
        bad[4] ^= 0xff;
        p.push(&bad);
        p.push(&good);
        assert_eq!(p.next(), Err(FrameError::BadCrc));
        assert_eq!(p.next(), Ok(Some(Frame::new(1, key::DCV, 1))));
    }

    #[test]
    fn resyncs_after_bad_tail() {
        let mut bad = Frame::new(get_group::KEYCODE, key::ACV, 0).encode();
        bad[5] = 0x00;
        let good = Frame::new(get_group::KEYCODE, key::DCV, 0).encode();
        let mut p = FrameParser::new();
        p.push(&bad);
        p.push(&good);
        assert_eq!(p.next(), Err(FrameError::BadTail));
        assert_eq!(p.next(), Ok(Some(Frame::new(get_group::KEYCODE, key::DCV, 0))));
    }

    #[test]
    fn key_id_and_status() {
        let f = Frame::new(get_group::KEYCODE, key::RUN_HOLD, 0x01);
        assert_eq!(key_id(f), Some(key::RUN_HOLD));
        assert_eq!(key_status(f), Some(0x01));
        assert_eq!(key_id(Frame::new(get_group::SYSTEM, 1, 2)), None);
    }
}
