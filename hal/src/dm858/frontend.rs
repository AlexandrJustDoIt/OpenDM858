// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The DM858 measurement front end: HY3131 plus the range relays.
//!
//! The stock system does not expose this chip to the app; the app asks a local Android daemon (TCP 9999/9998) for
//! readings. So the register map is **not** known from the reverse engineering yet. This module therefore defines the
//! interface and a deterministic simulator, and keeps every unverified hardware assumption in [`Hy3131`] behind
//! [`Bus`]. No register values are guessed here.
//!
//! What is known from the app:
//! * twelve measurement functions, see [`WireFunction`];
//! * the range index lists in [`super::range`];
//! * three rates (`S`, `M`, `F`) and autorange (`range = -1`);
//! * readings arrive as a numeric value plus a range index; the app applies its own calibration and calculation.
//!
//! An implementation for the real meter has to fill in `Hy3131::configure`/`read` against the HY3131 datasheet and the
//! relay schematic, then prove it on a unit. Until then a build without `--sim` must refuse to start.

use std::fmt;

/// Measurement function as the stock protocol numbers it (`TYPE_*` in `ProtoData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WireFunction {
    Dcv = 0,
    Acv = 1,
    Dci = 2,
    Aci = 3,
    Ohm2 = 4,
    Ohm4 = 5,
    Cap = 6,
    Cont = 7,
    Diode = 8,
    Period = 9,
    Freq = 10,
    Sensor = 11,
}

impl WireFunction {
    pub const ALL: [Self; 12] = [
        Self::Dcv,
        Self::Acv,
        Self::Dci,
        Self::Aci,
        Self::Ohm2,
        Self::Ohm4,
        Self::Cap,
        Self::Cont,
        Self::Diode,
        Self::Period,
        Self::Freq,
        Self::Sensor,
    ];

    pub const fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::Dcv,
            1 => Self::Acv,
            2 => Self::Dci,
            3 => Self::Aci,
            4 => Self::Ohm2,
            5 => Self::Ohm4,
            6 => Self::Cap,
            7 => Self::Cont,
            8 => Self::Diode,
            9 => Self::Period,
            10 => Self::Freq,
            11 => Self::Sensor,
            _ => return None,
        })
    }
}

/// Sample rate as the stock protocol numbers it (`RATE_S/M/F`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WireRate {
    Slow = 0,
    Medium = 1,
    Fast = 2,
}

/// One configuration request for the front end. `range` is the stock index, `-1` for autorange.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub function: WireFunction,
    pub range: i8,
    pub rate: WireRate,
}

/// A raw reading.
///
/// The value is in the display unit of the function (volts, amps, ohms, farads, hertz, degrees) after the front end's
/// own scaling. On the real meter this is where the HY3131 count-to-unit conversion will happen; the domain crate then
/// applies calibration and user calculations. Keeping the unit here means the simulator can produce useful values
/// without inventing a count scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawReading {
    pub function: WireFunction,
    pub range: i8,
    pub value: f64,
    /// The front end reported an overload for the selected range.
    pub overload: bool,
    /// Monotonic timestamp in nanoseconds.
    pub timestamp_ns: u64,
}

impl RawReading {
    pub const fn from_value(function: WireFunction, range: i8, value: f64, timestamp_ns: u64) -> Self {
        Self { function, range, value, overload: false, timestamp_ns }
    }
}

/// What a front end can fail with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontEndError {
    /// The real register map or relay mapping is not implemented for this build.
    NotImplemented,
    Bus,
}

impl fmt::Display for FrontEndError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotImplemented => f.write_str("front end not implemented; use the simulator"),
            Self::Bus => f.write_str("front-end bus error"),
        }
    }
}

impl std::error::Error for FrontEndError {}

/// Anything that can measure: the real HY3131, the simulator, or a replay source.
pub trait FrontEnd {
    /// Applies a function/range/rate selection. Autorange is resolved inside the front end or by the engine.
    fn configure(&mut self, config: Config) -> Result<(), FrontEndError>;
    /// Reads one sample with the current configuration.
    fn read(&mut self) -> Result<RawReading, FrontEndError>;
    /// Last configuration the front end accepted.
    fn config(&self) -> Config;
}

/// Byte-level access to the HY3131, for a future SPI or GPIO implementation.
pub trait Bus {
    fn write(&mut self, reg: u8, value: u8) -> Result<(), FrontEndError>;
    fn read(&mut self, reg: u8) -> Result<u8, FrontEndError>;
}

/// The real DM858 front end.
///
/// Deliberately unimplemented: the HY3131 register map, the relay lines and the ADC scaling are unknown. Keeping the
/// type lets the rest of the code be written and tested against [`FrontEnd`]; `new` exists so a hardware build fails
/// with [`FrontEndError::NotImplemented`] instead of silently pretending to measure.
pub struct Hy3131<B: Bus> {
    #[allow(dead_code)]
    bus: B,
    config: Config,
}

impl<B: Bus> Hy3131<B> {
    pub fn new(bus: B) -> Self {
        Self { bus, config: Config { function: WireFunction::Dcv, range: 2, rate: WireRate::Medium } }
    }
}

impl<B: Bus> FrontEnd for Hy3131<B> {
    fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
        self.config = config;
        Err(FrontEndError::NotImplemented)
    }

    fn read(&mut self) -> Result<RawReading, FrontEndError> {
        Err(FrontEndError::NotImplemented)
    }

    fn config(&self) -> Config {
        self.config
    }
}

/// A deterministic simulated front end. It does not try to model the HY3131; it produces the values the domain engine
/// and the SCPI server need to be exercised on a PC.
#[derive(Clone, Debug)]
pub struct Sim {
    config: Config,
    /// Simulated input in display units at range 0, e.g. 1.25 V for DCV.
    input: f64,
    /// Samples already produced, for the deterministic noise sequence.
    n: u64,
    /// Add ±`noise` of full scale to each sample.
    pub noise: f64,
}

impl Default for Sim {
    fn default() -> Self {
        Self::new()
    }
}

impl Sim {
    pub fn new() -> Self {
        Self {
            config: Config { function: WireFunction::Dcv, range: 2, rate: WireRate::Medium },
            input: 1.234_567,
            n: 0,
            noise: 0.0,
        }
    }

    /// Sets the simulated input in display units (volts, amps, ohms, farads, hertz, degrees).
    pub fn set_input(&mut self, value: f64) {
        self.input = value;
    }

    pub fn input(&self) -> f64 {
        self.input
    }

    /// Full-scale value of the selected range, in display units.
    pub fn full_scale(&self) -> f64 {
        super::range::full_scale(self.config.function, self.config.range)
    }

    /// A deterministic pseudo-random number in `[-1, 1)`.
    fn jitter(&mut self) -> f64 {
        // xorshift64*, kept in the sample counter so the same sequence is easy to reproduce in a test.
        let mut x = self.n.wrapping_add(0x9e37_79b9_7f4a_7c15);
        x ^= x >> 30;
        x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x ^= x >> 27;
        x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^= x >> 31;
        (x as i64 as f64) / (i64::MAX as f64)
    }
}

impl FrontEnd for Sim {
    fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
        self.config = config;
        Ok(())
    }

    fn read(&mut self) -> Result<RawReading, FrontEndError> {
        self.n += 1;
        let fs = self.full_scale();
        let noise = self.noise * fs * self.jitter();
        let value = self.input + noise;
        let overload = fs > 0.0 && value.abs() > fs;
        Ok(RawReading {
            function: self.config.function,
            range: self.config.range,
            value,
            overload,
            timestamp_ns: self.n * 1_000_000,
        })
    }

    fn config(&self) -> Config {
        self.config
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim_is_deterministic_and_reports_overload() {
        let mut s = Sim::new();
        s.set_input(2.0);
        s.configure(Config { function: WireFunction::Dcv, range: 1, rate: WireRate::Fast }).unwrap();
        assert_eq!(s.full_scale(), 1.0);
        let r = s.read().unwrap();
        assert!(r.overload);
        assert_eq!(r.function, WireFunction::Dcv);
        assert_eq!(r.range, 1);

        s.set_input(0.5);
        assert!(!s.read().unwrap().overload);
    }

    #[test]
    fn sim_noise_is_reproducible() {
        let mut a = Sim::new();
        a.noise = 0.01;
        let mut b = Sim::new();
        b.noise = 0.01;
        for _ in 0..10 {
            assert_eq!(a.read().unwrap().value, b.read().unwrap().value);
        }
    }

    #[test]
    fn hardware_front_end_refuses_until_implemented() {
        struct NullBus;
        impl Bus for NullBus {
            fn write(&mut self, _: u8, _: u8) -> Result<(), FrontEndError> {
                Ok(())
            }
            fn read(&mut self, _: u8) -> Result<u8, FrontEndError> {
                Ok(0)
            }
        }
        let mut h = Hy3131::new(NullBus);
        let cfg = Config { function: WireFunction::Dcv, range: 2, rate: WireRate::Medium };
        assert_eq!(h.configure(cfg), Err(FrontEndError::NotImplemented));
        assert_eq!(h.read(), Err(FrontEndError::NotImplemented));
    }
}
