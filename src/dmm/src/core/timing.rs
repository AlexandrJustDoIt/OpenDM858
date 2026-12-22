// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The rate as a measurement setting: a reading is the mean of the conversions in a window. Fast is 25 ms, Medium
//! 100 ms, Slow 400 ms. 100 and 400 ms are whole cycles of both 50 Hz (20 ms) and 60 Hz (16.7 ms) mains, so hum
//! picked up by the input averages out (normal-mode rejection) wherever the meter is used; 25 ms is not, and a Fast
//! reading says so. AD1's conversion periods (the DC functions) are 1.5625 ms times a power of two, so a window up to
//! 400 ms holds a whole number of them.

use crate::settings::Rate;

/// A rate's averaging window in nanoseconds.
pub const fn window_ns(rate: Rate) -> u64 {
    match rate {
        Rate::Fast => 25_000_000,
        Rate::Medium => 100_000_000,
        Rate::Slow => 400_000_000,
    }
}

/// A window spans whole cycles of both 50 and 60 Hz mains.
pub const fn rejects_mains(window_ns: u64) -> bool {
    window_ns.is_multiple_of(20_000_000) && (window_ns * 60).is_multiple_of(1_000_000_000)
}

/// The conversions a reading combines: as many as fit the window, at least one (a converter slower than the window
/// gives one reading per conversion).
pub fn block(window_ns: u64, period_ns: u64) -> u16 {
    (window_ns / period_ns.max(1)).clamp(1, u16::MAX as u64) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The HY3131's AD1 periods: SYSCLK / 30 / OSR, OSR 256 ... 32768, twice as long chopped (the datasheet).
    fn ad1_periods() -> Vec<u64> {
        let mut v = Vec::new();
        for code in 0..8u32 {
            let ns = (256u64 << code) * 30 * 1_000_000_000 / 4_915_200;
            v.push(ns);
            v.push(2 * ns);
        }
        v
    }

    #[test]
    fn medium_and_slow_reject_mains_and_fast_does_not() {
        assert!(rejects_mains(window_ns(Rate::Medium)));
        assert!(rejects_mains(window_ns(Rate::Slow)));
        assert!(!rejects_mains(window_ns(Rate::Fast)));
    }

    #[test]
    fn every_window_holds_whole_conversions() {
        for rate in [Rate::Fast, Rate::Medium, Rate::Slow] {
            let w = window_ns(rate);
            for p in ad1_periods() {
                let b = block(w, p) as u64;
                if p <= w {
                    assert_eq!(b * p, w, "{rate:?}: {b} conversions of {p} ns do not fill {w} ns");
                } else {
                    assert_eq!(b, 1, "a converter slower than the window gives one reading a conversion");
                }
            }
        }
        assert_eq!(block(window_ns(Rate::Medium), 6_250_000), 16, "DCV: 16 conversions of 6.25 ms");
    }
}
