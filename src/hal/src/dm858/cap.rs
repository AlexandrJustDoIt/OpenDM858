// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Capacitance as the stock firmware measures it, so that the factory's calibration points (`cali_6_*`) hold for our
//! counts as they hold for its own: the same row, the same gate, the same arithmetic (read from the stock app,
//! `CDataManage::DM_RawData`, and the HY3131 datasheet's counter, section 14).
//!
//! **1 nF to 100 uF: an RC oscillator and the chip's counter.** The counter's gate opens on the oscillator's first
//! edge after `ENCTR` = 1 and runs until CTA, counting SYSCLK from its preset, overflows - then on to the end of the
//! cycle in progress: it holds whole cycles only. CTB counts them, CTC the SYSCLK ticks the oscillator is high, and
//! `CTF` (INTF bit 0) marks the gate's end. The count is the high time a cycle in ticks, times a thousand: CTC x 1000
//! / CTB in integers. The preset C00000h makes the gate 400000h ticks, 0.853 s.
//!
//! **1 mF and 10 mF: a charge ramp on AD1.** The range rests on the discharge row; a reading switches to the range's
//! own row, which charges the capacitor from a current source while AD1 converts its voltage. AD1's result at 100 ms
//! and at 300 ms (1 mF) or 400 ms (10 mF) give the ramp's rise, and the count is 10^10 over it: proportional to the
//! capacitance. Then the discharge row again, as long as the charge took, before the next.

/// The counter's preset on the oscillator ranges: CTA<23:8> = C000h, so the gate is 1000000h - C00000h SYSCLK ticks.
pub const GATE_PRESET: u32 = 0xC0_0000;
/// The gate in SYSCLK ticks, before the cycle in progress at its end.
pub const GATE_TICKS: u64 = 0x100_0000 - GATE_PRESET as u64;

/// The ranges measured by the charge ramp (1 mF and 10 mF); the others run the oscillator.
pub const fn is_ramp(range: i8) -> bool {
    range >= 6
}

/// A gate as one read of CTSTA, CTC, CTB, CTA and INTF (14h to 1Eh) finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Waiting for the oscillator's first edge: CTA still at its preset.
    Waiting,
    /// Counting.
    Running,
    /// Ended on whole cycles: the count.
    Done(i64),
    /// Ended with nothing to tell: CTB overflowed (`CTBOV`), or no whole cycle (the flag of a gate stopped while it
    /// ran - an `ENCTR` = 0 sets `CTF` too).
    Void,
}

/// What a read of 14h-1Eh says of the gate started with [`GATE_PRESET`].
pub fn gate(ctsta: u8, ctc: u32, ctb: u32, cta: u32, intf: u8) -> Gate {
    if intf & 0x01 != 0 {
        if ctsta & 0x01 != 0 || ctb == 0 {
            return Gate::Void;
        }
        return Gate::Done(osc_count(ctc, ctb));
    }
    if cta == GATE_PRESET && ctb == 0 {
        Gate::Waiting
    } else {
        Gate::Running
    }
}

/// The oscillator ranges' count: CTC x 1000 / CTB, in integers as the stock's.
pub fn osc_count(ctc: u32, ctb: u32) -> i64 {
    i64::from(ctc) * 1000 / i64::from(ctb.max(1))
}

/// How long a ramp range charges per reading (and rests discharged after), and when AD1 is first read.
pub const fn ramp_window_ms(range: i8) -> u64 {
    if range == 6 {
        300
    } else {
        400
    }
}
pub const RAMP_FIRST_MS: u64 = 100;

/// AD1's conversion on the ramp rows: R22 A4h, an oversampling of 4096 at 30 SYSCLK ticks a sample - 25 ms.
pub const RAMP_AD1_MS: u64 = 25;

/// The conversions between AD1's two results: the charge's window less its first 100 ms - 8 on 1 mF, 12 on 10 mF. The
/// rise is taken over exactly these, whenever the reads come: the time is the chip's.
pub const fn ramp_span(range: i8) -> u32 {
    ((ramp_window_ms(range) - RAMP_FIRST_MS) / RAMP_AD1_MS) as u32
}

/// AD1's code at its positive rail: the ramp ran past what AD1 converts.
pub const AD1_RAIL: i32 = 0x7F_FFFE;

/// The ramp ranges' count from AD1's two results: 10^10 over the rise, 0 where there is none to divide by - AD1 at
/// its rail (a capacitor too small: the voltage ran out of AD1's range) or no rise at all.
pub fn ramp_count(v1: i32, v2: i32) -> i64 {
    if v2 == AD1_RAIL || v2 == v1 {
        return 0;
    }
    10_000_000_000 / (i64::from(v2) - i64::from(v1))
}

/// The stock's guard on the ramp counts: the counts in a row that agree within 1 % of their average (nine at most)
/// are shown as measured; one 1 % to 20 % off is shown as that average once, and taken as the new value if the next
/// is off too; one more than 20 % off starts the average over (a new capacitor). A count of 0 (no rise) clears it.
#[derive(Clone, Debug, Default)]
pub struct RampHistory {
    counts: Vec<i64>,
    /// the last count was 1 % to 20 % off and the average was shown for it
    doubted: bool,
}

/// How many counts the average holds.
const HISTORY: usize = 9;

impl RampHistory {
    pub fn clear(&mut self) {
        self.counts.clear();
        self.doubted = false;
    }

    /// The count to show for `count`.
    pub fn push(&mut self, count: i64) -> i64 {
        if count == 0 {
            self.clear();
            return 0;
        }
        if self.counts.is_empty() {
            self.counts.push(count);
            return count;
        }
        let avg = self.counts.iter().sum::<i64>() / self.counts.len() as i64;
        let (new, mean) = (count as f64, avg as f64);
        if new > mean * 1.2 || new < mean * 0.8 {
            self.clear();
            return count;
        }
        if new > mean * 1.01 || new < mean * 0.99 {
            if self.doubted {
                self.clear();
                return count;
            }
            self.doubted = true;
            return avg;
        }
        self.doubted = false;
        if self.counts.len() == HISTORY {
            self.counts.remove(0);
        }
        self.counts.push(count);
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gates read on the meter (23 uF on 100 uF, 2026-12-20): 19 whole cycles, CTA 178 thousand past its overflow.
    #[test]
    fn a_gate_reads_as_the_stock_counts_it() {
        assert_eq!(GATE_TICKS, 4_194_304, "0.853 s of the 4.9152 MHz SYSCLK");
        assert_eq!(gate(0x50, 2_158_760, 19, 177_361, 0x01), Gate::Done(113_618_947));
        assert_eq!(osc_count(2_159_433, 19), 113_654_368);
        // before the first edge, while counting, and the flag of a gate stopped while it ran
        assert_eq!(gate(0x10, 0, 0, GATE_PRESET, 0x00), Gate::Waiting);
        assert_eq!(gate(0x50, 812_000, 7, 0xD1_2345, 0x00), Gate::Running);
        assert_eq!(gate(0x10, 0, 0, GATE_PRESET, 0x01), Gate::Void);
        assert_eq!(gate(0x51, 9, 16_000_000, 5, 0x01), Gate::Void, "CTB overflowed");
    }

    /// Ramps read on the meter (23 uF on 1 mF): 4944 at the first charge, 4902 after a few.
    #[test]
    fn a_ramp_counts_ten_to_the_ten_over_its_rise() {
        assert_eq!(ramp_count(-5_193_454, -3_171_126), 4944);
        assert_eq!(ramp_count(-5_149_436, -3_109_746), 4902);
        assert_eq!(ramp_count(-1000, AD1_RAIL), 0, "the rail: no count");
        assert_eq!(ramp_count(12, 12), 0, "no rise");
        assert_eq!((ramp_window_ms(6), ramp_window_ms(7)), (300, 400));
        assert_eq!((ramp_span(6), ramp_span(7)), (8, 12));
        assert!(is_ramp(6) && is_ramp(7) && !is_ramp(5));
        // the ramp rows' AD1 converts every 25 ms: the span is the stock's 200 ms and 300 ms
        for r in [6usize, 7] {
            let r22 = super::super::conversion::row_r22(&super::super::stock_config::T52744_EXT[r]).unwrap();
            assert_eq!(super::super::conversion::conversion_period_ns(r22), RAMP_AD1_MS * 1_000_000, "row {r}");
        }
    }

    #[test]
    fn the_ramp_history_shows_steady_counts_doubts_a_jump_once_and_follows_a_new_capacitor() {
        let mut h = RampHistory::default();
        assert_eq!(h.push(4944), 4944, "the first as measured");
        for c in [4916, 4911, 4906, 4905] {
            assert_eq!(h.push(c), c, "within 1 % of the average: as measured");
        }
        // 5 % off once: the average shown; back within 1 %: as measured
        assert_eq!(h.push(5150), (4944 + 4916 + 4911 + 4906 + 4905) / 5);
        assert_eq!(h.push(4904), 4904);
        // 5 % off twice in a row: the second taken, the average starts over from it
        assert_eq!(h.push(5150), (4944 + 4916 + 4911 + 4906 + 4905 + 4904) / 6);
        assert_eq!(h.push(5152), 5152);
        assert_eq!(h.push(5149), 5149, "the new capacitor's average");
        // more than 20 % off: at once
        assert_eq!(h.push(9000), 9000);
        assert_eq!(h.push(9010), 9010);
        // nothing to divide: cleared
        assert_eq!(h.push(0), 0);
        assert_eq!(h.push(4000), 4000);
        // the average holds nine
        let mut h = RampHistory::default();
        for _ in 0..20 {
            h.push(1000);
        }
        assert_eq!(h.counts.len(), HISTORY);
    }
}
