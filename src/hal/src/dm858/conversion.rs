// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! A reading is a conversion. The HY3131's acquisition registers hold the last conversion until the next one lands,
//! and the app's loop reads them far more often than the chip converts: a conversion takes 25-400 ms, the loop asks
//! every few milliseconds. Taken as they come, one conversion became hundreds of "readings" - counted by TOTAL, the
//! statistics and the trend, and averaged by the display smoothing as if they were new.
//!
//! [`ConversionGate`] lets a read through when the acquisition bytes changed - a new conversion - or, for an input so
//! steady that two conversions read alike, once 1.5 conversion periods passed without a change.
//!
//! The gate serves the driver's own reads (`stock_hw`, polled by `native::polled`): the counters, the capacitance and
//! the sensor. The DC functions, AC and power are counted by the chip's own conversion flags instead (`native.rs`),
//! which also see a conversion that reads like the one before.

use super::timing::{ad1_ticks, rms_ticks, ticks_ns};

/// The AD1 conversion period of an R22 setting in nanoseconds (see [`ad1_ticks`]). Slow, Medium and Fast of the DC
/// timing table (0x17, 0x16, 0x06) come out at 400, 200 and 100 ms.
pub fn conversion_period_ns(r22: u8) -> u64 {
    ticks_ns(ad1_ticks(r22))
}

/// The conversion period of a configuration row: the RMS converter's when the row runs it (ENAD2 in R26, ENRMS in
/// R29), else AD1's.
pub fn row_period_ns(row: &[u8]) -> Option<u64> {
    let reg = |r: u8| row.as_chunks::<2>().0.iter().find(|p| p[0] == r).map(|p| p[1]);
    match (reg(0x26), reg(0x29)) {
        (Some(r26), Some(r29)) if r26 & 0x80 != 0 && r29 & 0x80 != 0 => Some(ticks_ns(rms_ticks(r26, r29))),
        _ => reg(0x22).map(conversion_period_ns),
    }
}

/// The R22 value of a configuration row: (register, value) pairs.
pub fn row_r22(row: &[u8]) -> Option<u8> {
    row.as_chunks::<2>().0.iter().find(|p| p[0] == 0x22).map(|p| p[1])
}

/// Lets each conversion through once.
#[derive(Clone, Debug, Default)]
pub struct ConversionGate {
    /// The acquisition bytes last let through, and when (nanoseconds, the caller's clock).
    last: Option<([u8; 16], u64)>,
}

impl ConversionGate {
    /// Forgets the last conversion: after a configure the first acquisition is new whatever it holds.
    pub fn reset(&mut self) {
        self.last = None;
    }

    /// Whether `bytes`, read at `now_ns`, are a new conversion: they differ from the last ones let through, or those
    /// are 1.5 periods old (`period_ns`: the conversion period).
    pub fn admit(&mut self, bytes: &[u8; 16], now_ns: u64, period_ns: u64) -> bool {
        if let Some((last, at)) = self.last {
            if last == *bytes && now_ns.saturating_sub(at) < period_ns.saturating_mul(3) / 2 {
                return false;
            }
        }
        self.last = Some((*bytes, now_ns));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn the_periods_match_the_timing_table() {
        assert_eq!(conversion_period_ns(0x17) / MS, 400);
        assert_eq!(conversion_period_ns(0x16) / MS, 200);
        assert_eq!(conversion_period_ns(0x06) / MS, 100);
        // the DCV rows' own timing (0x14) and the ohm rows' Medium/Fast (0x13)
        assert_eq!(conversion_period_ns(0x14) / MS, 50);
        assert_eq!(conversion_period_ns(0x13) / MS, 25);
    }

    #[test]
    fn an_ac_row_converts_at_its_rms_converter_s_period() {
        // the ACV rows' AD1 runs at 25 ms, the RMS converter they read at 13.3 ms
        let acv = [0x22, 0x04, 0x26, 0xb0, 0x29, 0xe0];
        assert_eq!(row_period_ns(&acv), Some(13_333_333));
        assert_eq!(row_period_ns(&[0x22, 0x02, 0x26, 0x00, 0x29, 0x00]), Some(6_250_000));
        assert_eq!(row_period_ns(&[0x14, 0x00]), None);
    }

    #[test]
    fn the_row_gives_its_r22() {
        let row = [0x14, 0x70, 0x1e, 0x00, 0x20, 0x72, 0x21, 0xde, 0x22, 0xa4, 0x23, 0x93];
        assert_eq!(row_r22(&row), Some(0xa4));
        assert_eq!(row_r22(&[0x14, 0x00]), None);
    }

    #[test]
    fn a_conversion_read_again_is_not_a_new_reading() {
        let mut g = ConversionGate::default();
        let a = [1u8; 16];
        let mut b = a;
        b[0] = 2;
        assert!(g.admit(&a, 0, 50 * MS), "the first conversion");
        for t in 1..20 {
            assert!(!g.admit(&a, t * MS, 50 * MS), "the same bytes again at {t} ms");
        }
        assert!(g.admit(&b, 30 * MS, 50 * MS), "new bytes are a new conversion");
    }

    #[test]
    fn a_steady_input_still_gives_readings() {
        // two conversions can read alike: after 1.5 periods without a change the same bytes count again
        let mut g = ConversionGate::default();
        let a = [7u8; 16];
        assert!(g.admit(&a, 0, 100 * MS));
        assert!(!g.admit(&a, 149 * MS, 100 * MS));
        assert!(g.admit(&a, 150 * MS, 100 * MS));
        assert!(!g.admit(&a, 160 * MS, 100 * MS));
    }

    #[test]
    fn a_reset_lets_the_next_acquisition_through() {
        let mut g = ConversionGate::default();
        let a = [3u8; 16];
        assert!(g.admit(&a, 0, 100 * MS));
        g.reset();
        assert!(g.admit(&a, MS, 100 * MS));
    }
}
