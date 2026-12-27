// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The DM858's timing per configuration: the converter's period, how long a configure needs to settle, and how a
//! reading combines conversions.
//!
//! The periods follow from the stock register rows (docs/dm858-hy3131.md, "From the datasheet"): AD1 converts every
//! OSR1 x 30 SYSCLK ticks, twice that chopped (AD1CHOP = 1x), by the datasheet's formula; the RMS converter every
//! OSR2 x OSR4 ticks, as measured ([`rms_ticks`]). A test holds the table to the rows. Capacitance has a gate and
//! charges of its own (`cap.rs`). Frequency and period have no rate on the stock, whose gate is always 0.853 s: here
//! the counter's gate (`counter.rs`) is the rate's averaging window ([`gate_ticks`]).
//!
//! The settle times are measured on DC volts and generous for the relays and the input's RC on the rest ([`settle`]).

use super::cap;
use super::frontend::{Combine, Config, Timing, WireFunction, WireRate};

/// The HY3131's clock: the 4.9152 MHz crystal every rate and count derives from.
pub const SYSCLK_HZ: u64 = 4_915_200;

/// The counter's clock, Hz, for a crystal `crystal_ppb` parts per billion off its nominal 4.9152 MHz (positive: fast):
/// the figure the meter's calibration has in force ([`super::calibration::InForce::crystal`]: the user's, the meter's
/// timing against NTP, the factory's, or nominal; docs/components/RTC.md). The counter counts its ticks over a gate
/// (CTA), so a frequency is the input's periods (CTB) over CTA times this.
pub fn counter_clock_hz(crystal_ppb: i64) -> f64 {
    SYSCLK_HZ as f64 * (1.0 + crystal_ppb as f64 * 1e-9)
}

const MS: u64 = 1_000_000;

/// SYSCLK ticks in nanoseconds, rounded.
pub const fn ticks_ns(ticks: u64) -> u64 {
    ((ticks as u128 * 1_000_000_000 + SYSCLK_HZ as u128 / 2) / SYSCLK_HZ as u128) as u64
}

/// AD1's period in ticks for an R22 (AD1OS\[7:5\] AD1CHOP\[4:3\] AD1OSR\[2:0\]): OSR1 = 256 x 2^AD1OSR at SYSCLK / 30,
/// twice as long when AD1CHOP = 1x chops the input (01 inverts the offset and does not chop).
pub const fn ad1_ticks(r22: u8) -> u64 {
    let osr = 256u64 << (r22 & 0x07);
    let chop = if r22 & 0x10 != 0 { 2 } else { 1 };
    osr * 30 * chop
}

/// The RMS converter's period in ticks for an R26 (ENAD2, ENCHOPAD2, AD2RG, SAD2CLK, AD2OSR\[2:0\]) and an R29 (ENRMS,
/// ENLPF, LPFBW\[5:3\]): OSR2 = 32 x 2^AD2OSR (1024 at most) times OSR4 = 128 x 2^LPFBW SYSCLK ticks. Measured on the
/// meter: R29 = F0h gives a new RMS result 18.75 times a second, E0h 75 - twice the rate the datasheet's formula gives
/// for AD2 at SYSCLK / 2 - and AD2's chopper, on in AC volts' rows (R26 = B0h) and off in AC current's (80h), does not
/// halve it. Every stock AC row runs AD2 at SYSCLK / 2 (`SAD2CLK` = 0): / 4 is not measured.
pub const fn rms_ticks(r26: u8, r29: u8) -> u64 {
    let code = if r26 & 0x07 > 5 { 5 } else { r26 & 0x07 };
    let osr2 = 32u64 << code;
    let osr4 = 128u64 << ((r29 >> 3) & 0x07);
    osr2 * osr4
}

/// Frequency's and period's gate: the rate's averaging window, 25, 100 or 400 ms. The counter runs on to the end of the
/// input's cycle in progress.
pub const fn gate_ticks(rate: WireRate) -> u64 {
    match rate {
        WireRate::Fast => SYSCLK_HZ / 40,
        WireRate::Medium => SYSCLK_HZ / 10,
        WireRate::Slow => SYSCLK_HZ * 2 / 5,
    }
}

/// The R22 a configuration's AD1 runs (the scan rate's on the ohm rows, AD1CHOP cleared with the chopper off);
/// `None` for the AC rows and the counters.
fn ad1_r22(cfg: &Config) -> Option<u8> {
    use WireFunction as F;
    let chop = |r22: u8| if cfg.chop { r22 } else { r22 & !0x18 };
    Some(match cfg.function {
        F::Dcv | F::Sensor => 0x02,
        F::Dci => chop(0x13),
        F::Ohm2 | F::Ohm4 => chop(if cfg.rate == WireRate::Slow { 0x16 } else { 0x13 }),
        F::Diode => 0x14,
        // the stock row's: AD1 over 256, the chip's fastest, a result every 1.5625 ms - the beeper judges each one
        F::Cont => 0x00,
        F::Acv | F::Aci | F::DcPower | F::AcPower | F::Freq | F::Period | F::Cap => return None,
    })
}

/// A configuration's period in SYSCLK ticks: the R22 the DC and ohm rows run, the RMS converter of the AC rows, or a
/// counter gate - capacitance's own (`cap.rs`): the counter's 0.853 s on the oscillator ranges, a charge and the rest
/// after it on the ramp ranges.
pub fn period_ticks(cfg: &Config) -> u64 {
    use WireFunction as F;
    if let Some(r22) = ad1_r22(cfg) {
        return ad1_ticks(r22);
    }
    match cfg.function {
        // power runs on AC current's row
        F::Acv | F::Aci | F::DcPower | F::AcPower => rms_ticks(0x80, 0xf0),
        F::Cap if cap::is_ramp(cfg.range) => SYSCLK_HZ * 2 * cap::ramp_window_ms(cfg.range) / 1000,
        F::Cap => cap::GATE_TICKS,
        _ => gate_ticks(cfg.rate),
    }
}

/// A configuration's period in SYSCLK ticks where the datasheet's formula gives it exactly: an unchopped AD1 row
/// (OSR1 x 30 ticks - DCV, the sensor, continuity, DCI and the ohms with the chopper off). `None` where a measured part
/// is in it (the chopper's settling, the RMS converter's rate) or no AD1 runs: those cannot time the crystal.
pub fn exact_period_ticks(cfg: &Config) -> Option<u64> {
    ad1_r22(cfg).filter(|r22| r22 & 0x10 == 0).map(ad1_ticks)
}

/// What the chopper adds to each AD1 conversion: 128 AD1 clocks (0.78 ms). Measured on the meter: the chopped rows
/// give a result every 25.787 ms (R22 = 13h) and 50.777 ms (14h) where the formula gives 25 and 50.
pub const CHOP_SETTLE_TICKS: u64 = 128 * 30;

/// A configuration's period as the chip runs it: the table's, and the chopper's settling on the chopped AD1 rows.
/// The table keeps the formula's period, which the rate's blocks count on; a reader that times the chip's results by
/// its own clock takes this one.
pub fn running_period_ns(cfg: &Config) -> u64 {
    let chopped = ad1_r22(cfg).is_some_and(|r22| r22 & 0x10 != 0);
    ticks_ns(period_ticks(cfg) + if chopped { CHOP_SETTLE_TICKS } else { 0 })
}

/// The settling a configure needs and the conversions to discard after it: at least one, as the first
/// conversion after a switch may have begun before it - but a counter's gate, which starts when the front end has seen
/// the input settled.
pub fn settle(cfg: &Config) -> (u64, u16) {
    use WireFunction as F;
    match cfg.function {
        // DC volts from 10 V up reads through the input divider's taps into the converter's input filter. 10 V's tap
        // charges it through about 1 MOhm, a 35 ms time constant (measured at Fast: the error halves every 25 ms):
        // after the 50 ms the other rows take, 10 V's first reading read 0.5 V high on 1 V coming from the 1 V range
        // (Medium), and 0.94 V low on 9 V coming from 100 V (Fast). 400 ms takes that below a count. The 100 V and
        // 1000 V taps are stiffer; their 150 ms takes the steep start off the tail every tap then keeps - the filter's
        // dielectric absorption, about a thousandth of the step on it, millivolts fading over a second
        F::Dcv => match cfg.range {
            2 => (400 * MS, 2),
            3 | 4 => (150 * MS, 2),
            _ => (50 * MS, 2),
        },
        F::Dci | F::Diode | F::Sensor => (50 * MS, 2),
        // the high ohm ranges charge the cable's capacitance through megohms
        F::Ohm2 | F::Ohm4 => match cfg.range {
            5 => (150 * MS, 2),
            6 => (400 * MS, 2),
            _ => (50 * MS, 2),
        },
        // continuity answers fast; its reading is a go/no-go
        F::Cont => (10 * MS, 2),
        // the relays, the amplifier and the RMS converter's filters: within 0.1 % after 200 ms (measured). What the
        // input's coupling capacitor drains for longer the front end takes off (`drain.rs`)
        F::Acv => (200 * MS, 1),
        F::Aci => (500 * MS, 1),
        // the converters' start, their zero on AGND and the inputs' settling run in the front end (native::PowerWatch)
        // before its first conversion
        F::DcPower | F::AcPower => (0, 1),
        // three looks at the input (counter::LOOK_NS); from a function that lets DC through the front end takes longer
        F::Freq | F::Period => (160 * MS, 0),
        F::Cap => (0, 1),
    }
}

/// The tail a configure leaves after its settling (`Timing::tail_ns`): the input filter's dielectric absorption, about
/// a thousandth of the step on the filter. On DC volts' divider ranges it takes the readings into the specification
/// within about 2 s - measured from 1 V to 10 V on 1 V at Slow: +2.5 mV at 0.9 s, +0.8 mV at 1.7 s (the figure there),
/// +0.5 mV at 2.1 s. The ranges straight to the converter settle within theirs. DC current's shunts give the filter
/// 0.3 V at most, 27 mV at 3 A, so what DC volts had on it shows on every range: after 10 V, 10 A reads 0.15 % of the
/// range high at first, 0.01 % after 1.2 s and 0.004 % after 2 s, 3 A a third of it, the ranges up to 100 mA a tenth.
pub fn tail(cfg: &Config) -> u64 {
    match (cfg.function, cfg.range) {
        (WireFunction::Dcv, 2..=4) | (WireFunction::Dci, _) => 2000 * MS,
        _ => 0,
    }
}

/// How a function's reading combines its conversions.
pub const fn combine(f: WireFunction) -> Combine {
    match f {
        WireFunction::Acv | WireFunction::Aci => Combine::Rms,
        // a period's average is the time over the cycles; capacitance's count is proportional to the capacitance
        WireFunction::Period => Combine::Harmonic,
        _ => Combine::Mean,
    }
}

/// A configuration's timing on the DM858.
pub fn timing(cfg: &Config) -> Timing {
    let (settle_ns, discard) = settle(cfg);
    let combine = combine(cfg.function);
    Timing { period_ns: ticks_ns(period_ticks(cfg)), settle_ns, discard, combine, tail_ns: tail(cfg) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dm858::range;
    use crate::dm858::sensor::SensorType;
    use crate::dm858::stock_config;

    const RATES: [WireRate; 3] = [WireRate::Slow, WireRate::Medium, WireRate::Fast];

    #[test]
    fn only_the_unchopped_ad1_rows_time_the_crystal_exactly() {
        let cfg = |function, chop| Config {
            function,
            range: 2,
            rate: WireRate::Medium,
            sensor: SensorType::TcK,
            chop,
            dcv_input: Default::default(),
            power_sense: false,
        };
        // DCV: AD1 over 1024, 30 ticks a sample, nothing measured in it
        assert_eq!(exact_period_ticks(&cfg(WireFunction::Dcv, true)), Some(30_720));
        assert_eq!(ticks_ns(30_720), 6_250_000);
        // the chopper's settling is measured, not the formula's: not exact; the chopper off, it is
        assert_eq!(exact_period_ticks(&cfg(WireFunction::Ohm2, true)), None);
        assert_eq!(exact_period_ticks(&cfg(WireFunction::Ohm2, false)), Some(256 * 8 * 30));
        for f in [WireFunction::Acv, WireFunction::Aci, WireFunction::Freq, WireFunction::Period, WireFunction::Cap] {
            assert_eq!(exact_period_ticks(&cfg(f, true)), None, "{f:?}");
        }
    }

    /// DC volts waits for the divider's taps: 10 V's, through about 1 MOhm, 400 ms; 100 V's and 1000 V's 150 ms; the
    /// ranges straight to the converter the 50 ms of the other rows - whatever the rate.
    #[test]
    fn dc_volts_settles_by_the_divider_tap() {
        let dcv = |range, rate| Config {
            function: WireFunction::Dcv,
            range,
            rate,
            sensor: SensorType::TcK,
            chop: false,
            dcv_input: Default::default(),
            power_sense: false,
        };
        for rate in [WireRate::Slow, WireRate::Medium, WireRate::Fast] {
            let at = |r| settle(&dcv(r, rate));
            assert_eq!(
                [at(0), at(1), at(2), at(3), at(4)],
                [(50 * MS, 2), (50 * MS, 2), (400 * MS, 2), (150 * MS, 2), (150 * MS, 2)]
            );
            // and the divider's ranges keep a tail after it
            let tails: Vec<u64> = (0..5).map(|r| timing(&dcv(r, rate)).tail_ns).collect();
            assert_eq!(tails, [0, 0, 2000 * MS, 2000 * MS, 2000 * MS]);
        }
        let dci = Config { function: WireFunction::Dci, ..dcv(2, WireRate::Medium) };
        assert_eq!((settle(&dci), tail(&dci)), ((50 * MS, 2), 2000 * MS), "DC current: no divider, but the tail");
    }

    #[test]
    fn the_counter_takes_the_nominal_crystal_until_told() {
        // 4.9152 MHz, to a thousandth of a hertz, and a crystal 25 ppm fast a hundred and twenty-three hertz up
        assert!((counter_clock_hz(0) - 4_915_200.0).abs() < 1e-3, "{}", counter_clock_hz(0));
        assert!((counter_clock_hz(25_000) - 4_915_322.88).abs() < 1e-3, "{}", counter_clock_hz(25_000));
        assert_eq!(super::super::calibration::InForce::default().crystal().0, 0, "nominal until told");
    }

    fn configs() -> Vec<Config> {
        let mut v = Vec::new();
        for f in WireFunction::ALL {
            for r in 0..range::range_count(f).max(1) {
                for rate in RATES {
                    for chop in [true, false] {
                        v.push(Config {
                            function: f,
                            range: r as i8,
                            rate,
                            sensor: SensorType::TcK,
                            chop,
                            dcv_input: Default::default(),
                            power_sense: false,
                        });
                    }
                }
            }
        }
        v
    }

    fn reg(row: &[u8; 52], r: u8) -> u8 {
        (0..26).find(|&p| row[2 * p] == r).map(|p| row[2 * p + 1]).unwrap_or_else(|| panic!("no R{r:02x}"))
    }

    #[test]
    fn the_table_runs_what_the_rows_say() {
        for cfg in configs() {
            let row = stock_config::row_for(&cfg).unwrap_or_else(|e| panic!("{cfg:?}: {e:?}")).hy3131;
            let from_row = match cfg.function {
                WireFunction::Acv | WireFunction::Aci | WireFunction::DcPower | WireFunction::AcPower => {
                    assert!(reg(&row, 0x29) & 0x80 != 0, "{cfg:?}: the row runs no RMS converter");
                    rms_ticks(reg(&row, 0x26), reg(&row, 0x29))
                }
                WireFunction::Freq | WireFunction::Period | WireFunction::Cap => continue,
                _ => ad1_ticks(reg(&row, 0x22)),
            };
            assert_eq!(period_ticks(&cfg), from_row, "{cfg:?}");
        }
    }

    #[test]
    fn the_periods_are_the_datasheet_s() {
        let cfg = |function, rate| Config {
            function,
            range: 1,
            rate,
            sensor: SensorType::TcK,
            chop: true,
            dcv_input: Default::default(),
            power_sense: false,
        };
        let ms = |c: Config| timing(&c).period_ns as f64 / 1e6;
        assert_eq!(ms(cfg(WireFunction::Dcv, WireRate::Medium)), 6.25);
        assert_eq!(ms(cfg(WireFunction::Ohm2, WireRate::Slow)), 200.0);
        assert_eq!(ms(cfg(WireFunction::Ohm2, WireRate::Fast)), 25.0);
        assert_eq!(ms(Config { chop: false, ..cfg(WireFunction::Ohm2, WireRate::Fast) }), 12.5);
        // continuity at the stock row's AD1 rate, the chip's fastest
        assert_eq!(ms(cfg(WireFunction::Cont, WireRate::Medium)), 1.5625);
        // the chopped rows as the chip runs them: the formula's period and 128 AD1 clocks
        assert_eq!(running_period_ns(&cfg(WireFunction::Ohm2, WireRate::Fast)), 25_781_250);
        assert_eq!(running_period_ns(&cfg(WireFunction::Diode, WireRate::Medium)), 50_781_250);
        assert_eq!(running_period_ns(&cfg(WireFunction::Dcv, WireRate::Medium)), 6_250_000);
        assert_eq!(running_period_ns(&Config { chop: false, ..cfg(WireFunction::Ohm2, WireRate::Fast) }), 12_500_000);
        // the RMS results as the meter gives them: 32 x 8192 ticks, 18.75 a second
        assert_eq!(timing(&cfg(WireFunction::Acv, WireRate::Medium)).period_ns, 53_333_333);
        assert_eq!(timing(&cfg(WireFunction::Aci, WireRate::Medium)).period_ns, 53_333_333);
        assert_eq!(ad1_ticks(0x0e), ad1_ticks(0x06), "AD1CHOP = 01 does not chop");
        for (rate, gate) in [(WireRate::Fast, 25.0), (WireRate::Medium, 100.0), (WireRate::Slow, 400.0)] {
            assert_eq!(ms(cfg(WireFunction::Freq, rate)), gate);
        }
    }

    #[test]
    fn a_configure_never_trusts_its_first_conversion() {
        for cfg in configs() {
            let t = timing(&cfg);
            let counter = matches!(cfg.function, WireFunction::Freq | WireFunction::Period);
            assert!(t.discard >= 1 || counter, "{cfg:?}");
            assert!(t.period_ns > 0);
        }
    }
}
