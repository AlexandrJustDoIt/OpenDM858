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
    /// The sensor type when `function` is Sensor (ignored otherwise).
    pub sensor: crate::dm858::sensor::SensorType,
    /// AD1 input chopper enable (R22 bits 4:3). `true` = stock chopped mode.
    pub chop: bool,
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
    /// Duty cycle in percent (0..100) when the counter measures frequency/period; None otherwise.
    pub duty_pct: Option<f64>,
    /// The chip's internal (cold-junction) temperature in degrees C when the front end sampled it - the Sensor
    /// function's cold-junction sequence, the only time AD1 is switched over to the chip's own sensor; None otherwise.
    pub internal_temp_c: Option<f64>,
}

impl RawReading {
    pub const fn from_value(function: WireFunction, range: i8, value: f64, timestamp_ns: u64) -> Self {
        Self { function, range, value, overload: false, timestamp_ns, duty_pct: None, internal_temp_c: None }
    }
}

/// Raw HY3131 acquisition data (unpacked bytes as returned by `AcqData`/`ReadData`).
///
/// `AD1`/`AD2` field meanings and scaling are not yet fully validated; this carries the raw bytes
/// for debug/UI display and best-effort labeled slices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdRaw {
    pub bytes: [u8; 16],
    pub len: usize,
}

impl AdRaw {
    pub fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.len.min(self.bytes.len())]
    }

    /// Best-effort AD1 slice (first 4 unpacked bytes), for debug display.
    pub fn ad1(&self) -> &[u8] {
        let s = self.as_slice();
        &s[..s.len().min(4)]
    }

    /// Best-effort AD2 slice (next 4 unpacked bytes), for debug display.
    pub fn ad2(&self) -> &[u8] {
        let s = self.as_slice();
        if s.len() <= 4 { &[] } else { &s[4..s.len().min(8)] }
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
    /// A reading, or None when a phased read has not produced one yet (the UI keeps the last).
    fn read(&mut self) -> Result<Option<RawReading>, FrontEndError>;
    /// Last configuration the front end accepted.
    fn config(&self) -> Config;

    /// Read raw HY3131 acquisition data (AD1/AD2 debug). Default: not implemented.
    fn read_ad_raw(&mut self) -> Result<AdRaw, FrontEndError> {
        Err(FrontEndError::NotImplemented)
    }

    /// Debug: applies an arbitrary HY3131 row (52 bytes = 26 `{reg, val}` pairs) and a 595 byte.
    /// Default: not implemented. The `rawcfg` script command drives hardware experiments with it.
    fn apply_raw(&mut self, _row: [u8; 52], _byte: u8) -> Result<(), FrontEndError> {
        Err(FrontEndError::NotImplemented)
    }

    /// Debug: writes one HY3131 register (`reg` script command - live counter-start experiments
    /// on the FREQ gate without a reflash). Default: not implemented.
    fn write_reg(&mut self, _reg: u8, _val: u8) -> Result<(), FrontEndError> {
        Err(FrontEndError::NotImplemented)
    }

    /// Debug: reads one HY3131 register. Default: not implemented.
    fn read_reg(&mut self, _reg: u8) -> Result<u8, FrontEndError> {
        Err(FrontEndError::NotImplemented)
    }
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
        Self { bus, config: Config { function: WireFunction::Dcv, range: 2, rate: WireRate::Medium, sensor: crate::dm858::sensor::SensorType::TcK, chop: true } }
    }
}

impl<B: Bus> FrontEnd for Hy3131<B> {
    fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
        self.config = config;
        Err(FrontEndError::NotImplemented)
    }

    fn read(&mut self) -> Result<Option<RawReading>, FrontEndError> {
        Err(FrontEndError::NotImplemented)
    }

    fn config(&self) -> Config {
        self.config
    }
}

/// Low-level SPI access to the HY3131 on `/dev/spidev3.0` (stock: mode 0, 8-bit, 1 MHz).
///
/// Protocol (reversed from the stock `blueDamsel` daemon, see `docs/dm858-hy3131.md`):
/// - Read: full-duplex `len + 2` bytes, TX = `[ (cmd<<1)|1, 0xff, 0xff, ... ]`. The RX bit stream is unpacked as
///   `out[i] = (rx[i+1] << 1) | (rx[i+2] >> 7)` for `i in 0..len`.
/// - WriteAcc (0x30): read 1 byte from cmd 0x30, merge bit 7 into the value, write `[0x60, merged]`.
/// - ADCInitial: for each `{reg,value}` pair write `[reg<<1, value]`.
#[cfg(target_os = "linux")]
pub mod spidev {
    use super::FrontEndError;
    use std::fs::{File, OpenOptions};
    use std::os::unix::io::AsRawFd;

    const SPI_IOC_WR_MODE: libc::c_ulong = 0x4001_6b01;
    const SPI_IOC_WR_BITS_PER_WORD: libc::c_ulong = 0x4001_6b03;
    const SPI_IOC_WR_MAX_SPEED_HZ: libc::c_ulong = 0x4004_6b04;
    const SPI_IOC_MESSAGE_1: libc::c_ulong = 0x4020_6b00;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SpiIocTransfer {
        tx_buf: u64,
        rx_buf: u64,
        len: u32,
        speed_hz: u32,
        delay_usecs: u16,
        bits_per_word: u8,
        cs_change: u8,
        tx_nbits: u8,
        rx_nbits: u8,
        word_delay_usecs: u8,
        pad: u8,
    }

    pub struct SpiDev {
        file: File,
    }

    impl SpiDev {
        pub fn open(path: &str) -> Result<Self, FrontEndError> {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
                .map_err(|_| FrontEndError::Bus)?;
            let fd = file.as_raw_fd();
            unsafe {
                let mode: u8 = 0;
                let bits: u8 = 8;
                let speed: u32 = 1_000_000;
                if libc::ioctl(fd, SPI_IOC_WR_MODE as _, &mode as *const u8) < 0 {
                    return Err(FrontEndError::Bus);
                }
                if libc::ioctl(fd, SPI_IOC_WR_BITS_PER_WORD as _, &bits as *const u8) < 0 {
                    return Err(FrontEndError::Bus);
                }
                if libc::ioctl(fd, SPI_IOC_WR_MAX_SPEED_HZ as _, &speed as *const u32) < 0 {
                    return Err(FrontEndError::Bus);
                }
            }
            Ok(Self { file })
        }

        pub fn transfer(&self, tx: &[u8], rx: &mut [u8]) -> Result<(), FrontEndError> {
            if tx.len() != rx.len() || tx.is_empty() {
                return Err(FrontEndError::Bus);
            }
            let mut tr = SpiIocTransfer {
                tx_buf: tx.as_ptr() as u64,
                rx_buf: rx.as_mut_ptr() as u64,
                len: tx.len() as u32,
                ..Default::default()
            };
            let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), SPI_IOC_MESSAGE_1 as _, &mut tr) };
            if rc < 0 {
                Err(FrontEndError::Bus)
            } else {
                Ok(())
            }
        }

        pub fn write(&self, tx: &[u8]) -> Result<(), FrontEndError> {
            if tx.is_empty() {
                return Err(FrontEndError::Bus);
            }
            let mut rx = vec![0u8; tx.len()];
            self.transfer(tx, &mut rx)
        }

        /// HY3131 `RIGOL_ADC_ReadData`: read `len` unpacked bytes for `cmd`.
        pub fn read_data(&self, cmd: u8, out: &mut [u8]) -> Result<(), FrontEndError> {
            let len = out.len();
            if len == 0 {
                return Ok(());
            }
            let n = len + 2;
            let mut tx = vec![0xffu8; n];
            tx[0] = (cmd << 1) | 1;
            let mut rx = vec![0u8; n];
            self.transfer(&tx, &mut rx)?;
            unpack_read_data(&rx, out);
            Ok(())
        }

        /// HY3131 `RIGOL_ADC_AcqData`: read acquisition data (cmd 0x00).
        pub fn acq_data(&self, out: &mut [u8]) -> Result<(), FrontEndError> {
            self.read_data(0x00, out)
        }

        /// HY3131 `RIGOL_ADC_WriteAcc` (cmd 0x30).
        pub fn write_acc(&self, value: u8) -> Result<(), FrontEndError> {
            let mut acc = [0u8; 1];
            self.read_data(0x30, &mut acc)?;
            let merged = (acc[0] & 0x80) | (value & 0x7f);
            self.write(&[0x60, merged])
        }

        /// HY3131 `RIGOL_ADC_ADCInitial`: write register/value pairs (`[reg, value]` each).
        pub fn adc_initial(&self, pairs: &[(u8, u8)]) -> Result<(), FrontEndError> {
            for &(reg, val) in pairs {
                self.write(&[reg << 1, val])?;
            }
            Ok(())
        }
    }

    /// Unpack HY3131 read bitstream: `out[i] = (rx[i+1] << 1) | (rx[i+2] >> 7)`.
    pub fn unpack_read_data(rx: &[u8], out: &mut [u8]) {
        let len = out.len();
        if len == 0 || rx.len() < len + 2 {
            return;
        }
        let mut prev = rx[1];
        for i in 0..len {
            let cur = rx[i + 2];
            out[i] = (prev << 1) | (cur >> 7);
            prev = cur;
        }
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
            config: Config { function: WireFunction::Dcv, range: 2, rate: WireRate::Medium, sensor: crate::dm858::sensor::SensorType::TcK, chop: true },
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

    fn read(&mut self) -> Result<Option<RawReading>, FrontEndError> {
        self.n += 1;
        let fs = self.full_scale();
        let noise = self.noise * fs * self.jitter();
        let value = self.input + noise;
        // Data Sheet: 20% over range except the top ranges (range::overrange). Frequency and period are counted,
        // not measured against their range: the range is the input's amplitude (the data sheet's Range column,
        // "100 mV to 750 V") while the value is hertz/seconds - it cannot exceed it. The simulator models the
        // counter's value only, so a frequency never overloads. Continuity has no range table; its fixed range is
        // 1 kOhm (the manual), so an open circuit reads OL.
        let counted = matches!(self.config.function, WireFunction::Freq | WireFunction::Period);
        let overload = if self.config.function == WireFunction::Cont {
            value.abs() > 1200.0
        } else {
            !counted && fs > 0.0 && value.abs() > fs * super::range::overrange(self.config.function, self.config.range)
        };
        Ok(Some(RawReading {
            function: self.config.function,
            range: self.config.range,
            value,
            overload,
            timestamp_ns: self.n * 1_000_000,
            duty_pct: None,
            internal_temp_c: None,
        }))
    }

    fn config(&self) -> Config {
        self.config
    }

    fn read_ad_raw(&mut self) -> Result<AdRaw, FrontEndError> {
        // Deterministic synthetic "acquisition" bytes for UI/debug in simulator.
        let mut bytes = [0u8; 16];
        let v = self.input.to_bits();
        bytes[0..8].copy_from_slice(&v.to_le_bytes());
        let j = self.jitter().to_bits();
        bytes[8..16].copy_from_slice(&j.to_le_bytes());
        Ok(AdRaw { bytes, len: 16 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim_is_deterministic_and_reports_overload() {
        let mut s = Sim::new();
        s.set_input(2.0);
        s.configure(Config { function: WireFunction::Dcv, range: 1, rate: WireRate::Fast, sensor: crate::dm858::sensor::SensorType::TcK, chop: true }).unwrap();
        assert_eq!(s.full_scale(), 1.0);
        let r = s.read().unwrap().unwrap();
        assert!(r.overload);
        assert_eq!(r.function, WireFunction::Dcv);
        assert_eq!(r.range, 1);

        s.set_input(0.5);
        assert!(!s.read().unwrap().unwrap().overload);
    }

    #[test]
    fn sim_noise_is_reproducible() {
        let mut a = Sim::new();
        a.noise = 0.01;
        let mut b = Sim::new();
        b.noise = 0.01;
        for _ in 0..10 {
            assert_eq!(a.read().unwrap().unwrap().value, b.read().unwrap().unwrap().value);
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
        let cfg = Config { function: WireFunction::Dcv, range: 2, rate: WireRate::Medium, sensor: crate::dm858::sensor::SensorType::TcK, chop: true };
        assert_eq!(h.configure(cfg), Err(FrontEndError::NotImplemented));
        assert!(matches!(h.read(), Err(FrontEndError::NotImplemented)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn unpack_read_data_matches_bitstream() {
        // out[i] = (rx[i+1] << 1) | (rx[i+2] >> 7)
        let rx = [0x00, 0b1010_1010, 0b1100_0011, 0b0000_1111];
        let mut out = [0u8; 2];
        spidev::unpack_read_data(&rx, &mut out);
        // (1010_1010 << 1) | (1100_0011 >> 7) and (1100_0011 << 1) | (0000_1111 >> 7)
        assert_eq!(out, [0b0101_0101, 0b1000_0110]);
    }
}
