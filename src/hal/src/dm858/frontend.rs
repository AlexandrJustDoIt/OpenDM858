// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The DM858 measurement front end - the HY3131 converter and the range relays - as the rest of the code sees it: the
//! measurement core's contract, the driver's under it, and the types they share.
//!
//! [`Converter`] is the measurement core's (`opendm858-dmm`): a configure takes a concrete range, and `poll` reports
//! each conversion once with its timing, never blocking. Two speak it: `native::Native`, the meter's HY3131, and
//! `sim::SimConverter`, the simulated meter. [`FrontEnd`] is the driver's, under `Native` - the chip's registers, its
//! rows and a reading at a time (`configure`, then `read` until a value comes) - spoken by the HY3131 driver
//! (`stock_hw::StockFrontEnd`, on the stock's register rows, `docs/dm858-hy3131.md`) and by the tests' doubles.
//! `Native` takes the DC functions, AC and power by the chip's own conversion flags, and the counters, the
//! capacitance and the sensor through the driver's `read` (`native::polled`).
//!
//! What a function, a range and a rate are: [`WireFunction`] (numbered as the stock's protocol), the range index lists
//! in [`super::range`], [`WireRate`].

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
    /// Power from both fast converters at once, the amps on AD2 and the volts on AD3 (docs/components/DCPower.md):
    /// the mean of volts times amps, the means, the volts' RMS.
    DcPower = 12,
    /// The same, AC: real power, and both RMS (the amps' in windows of their own).
    AcPower = 13,
}

impl WireFunction {
    pub const ALL: [Self; 14] = [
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
        Self::DcPower,
        Self::AcPower,
    ];

    /// The power functions: their range is the amps'.
    pub const fn is_power(self) -> bool {
        matches!(self, Self::DcPower | Self::AcPower)
    }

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
            12 => Self::DcPower,
            13 => Self::AcPower,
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

/// The DC volt input of the 100 mV and 1 V ranges: the divider on it (about 10 MOhm; 11.2 MOhm from the 10 V range
/// up, which always have it), or off it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DcvInput {
    /// The divider on the input.
    #[default]
    Divider,
    /// The divider off the input (relay output Q6, the stock's "10G"): more than 10 GOhm.
    High,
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
    /// The DC volt input (ignored by the other functions).
    pub dcv_input: DcvInput,
    /// DC power: the volts at the load - less the drop from Sense HI to COM, which AD1 reads beside the power
    /// converters (ignored by the other functions).
    pub power_sense: bool,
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
    /// The front end reported an overload for the selected range. On frequency and period: the input's volts are over
    /// it (ConvFlags::RANGE_UP).
    pub overload: bool,
    /// Monotonic timestamp in nanoseconds.
    pub timestamp_ns: u64,
    /// Frequency and period: how long the gate ran, or was open for a signal that did not come; None: the timing
    /// table's period.
    pub aperture_ns: Option<u64>,
    /// Duty cycle in percent (0..100) when the counter measures frequency/period; None otherwise.
    pub duty_pct: Option<f64>,
    /// The chip's internal (cold-junction) temperature in degrees C when the front end sampled it - the Sensor
    /// function's cold-junction sequence, the only time AD1 is switched over to the chip's own sensor; None otherwise.
    pub internal_temp_c: Option<f64>,
    /// DC volts on 100 mV: the input's peaks reached where the range's amplifier clips (ConvFlags::PEAKS_OVER).
    pub peaks_over: bool,
    /// AC current: how far from zero it went ([`Conversion::peak`]).
    pub peak: Option<f64>,
    /// AC volts: the input's DC moves too much under the signal for a value (ConvFlags::UNSTEADY).
    pub unsteady: bool,
    /// The count lies past the range's outermost calibration points: the value extends their outer segment.
    pub extrapolated: bool,
    /// The input lies below what the range measures, the value says nothing (ConvFlags::UNDERRANGE): a capacitor too
    /// small for a charge ramp, which runs past AD1's range before the ramp's end. On frequency and period: the input
    /// asks for the range under it (ConvFlags::RANGE_DOWN).
    pub under: bool,
    /// The count the calibration's points decoded into the value, in the files' count space (AD1's code; AC's RMS
    /// root x 100; capacitance's count): what a calibration step averages. None where no points decode the value.
    pub count: Option<f64>,
}

impl RawReading {
    pub const fn from_value(function: WireFunction, range: i8, value: f64, timestamp_ns: u64) -> Self {
        Self {
            function,
            range,
            value,
            overload: false,
            timestamp_ns,
            aperture_ns: None,
            duty_pct: None,
            internal_temp_c: None,
            peaks_over: false,
            peak: None,
            unsteady: false,
            extrapolated: false,
            under: false,
            count: None,
        }
    }
}

/// The HY3131's results as `AcqData`/`ReadData` return them, the registers from 00h up: AD1, the fast converters, the
/// low-pass filter and the RMS converter (docs/dm858-hy3131.md, From the datasheet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdRaw {
    pub bytes: [u8; 16],
    pub len: usize,
}

impl AdRaw {
    pub fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.len.min(self.bytes.len())]
    }

    /// AD1<23:0>, R00-R02 (little-endian).
    pub fn ad1(&self) -> &[u8] {
        self.field(0)
    }

    /// The fast converters' data register, AD2<23:0> at R03-R05: AD2's conversion, or AD3's with SDO23 (R34).
    pub fn ad2(&self) -> &[u8] {
        self.field(3)
    }

    /// The low-pass filter's output, LPF<23:0> at R06-R08.
    pub fn lpf(&self) -> &[u8] {
        self.field(6)
    }

    /// Three bytes from `at`, or what the block holds of them.
    fn field(&self, at: usize) -> &[u8] {
        let s = self.as_slice();
        &s[at.min(s.len())..(at + 3).min(s.len())]
    }
}

/// What a front end can fail with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontEndError {
    /// What this front end cannot do, or not in its present state: an optional capability it lacks (a die sensor, raw
    /// access), writes to the converter while they are off (`--actuate-hy3131`), a function another path reads, a
    /// reading without its calibration curve.
    Unsupported,
    Bus,
    /// A configuration the front end cannot take: autorange (the core resolves it) or a range the function lacks.
    Invalid,
}

impl fmt::Display for FrontEndError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("not supported by the front end"),
            Self::Bus => f.write_str("front-end bus error"),
            Self::Invalid => f.write_str("configuration not valid for the front end"),
        }
    }
}

impl std::error::Error for FrontEndError {}

/// Anything that can measure: the real HY3131, the simulator, or a replay source.
pub trait FrontEnd {
    /// Applies a function/range/rate selection; the range is a concrete one, as the core resolves autorange.
    fn configure(&mut self, config: Config) -> Result<(), FrontEndError>;
    /// Reads one sample with the current configuration.
    /// A reading, or None when a phased read has not produced one yet (the UI keeps the last).
    fn read(&mut self) -> Result<Option<RawReading>, FrontEndError>;
    /// Last configuration the front end accepted.
    fn config(&self) -> Config;

    /// Read raw HY3131 acquisition data (AD1/AD2 debug). Default: not supported.
    fn read_ad_raw(&mut self) -> Result<AdRaw, FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Debug: applies an arbitrary HY3131 row (52 bytes = 26 `{reg, val}` pairs) and a 595 byte.
    /// Default: not supported. The `rawcfg` script command drives hardware experiments with it.
    fn apply_raw(&mut self, _row: [u8; 52], _byte: u8) -> Result<(), FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Debug: writes one HY3131 register (`reg` script command - live counter-start experiments
    /// on the FREQ gate without a reflash). Default: not supported.
    fn write_reg(&mut self, _reg: u8, _val: u8) -> Result<(), FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Debug: a register that stays as set over every row the front end writes (a configure, the die probe's return,
    /// `rawcfg`) until `patch_clear`. Default: not supported.
    fn patch(&mut self, _reg: u8, _val: u8) -> Result<(), FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Debug: a relay (595) byte that stays the same way. Default: not supported.
    fn patch_relays(&mut self, _byte: u8) -> Result<(), FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Debug: the patches gone - each patched register as it was before its first patch, then the row as computed
    /// written again. Default: not supported.
    fn patch_clear(&mut self) -> Result<(), FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Debug: reads one HY3131 register. Default: not supported.
    fn read_reg(&mut self, _reg: u8) -> Result<u8, FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Reads `out.len()` HY3131 registers from `addr` in one transfer. Default: not implemented (no chip to watch; the
    /// old `read` serves).
    fn read_regs(&mut self, _addr: u8, _out: &mut [u8]) -> Result<(), FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Decodes an acquisition block (registers 00h-0Fh as `read_ad_raw` gives them) for the current configuration:
    /// a DC function's value from AD1, an AC one's from the RMS converter; `at_ns` stamps the reading. `None` when
    /// the block holds nothing to decode. Default: not supported.
    fn decode_block(&mut self, _block: &AdRaw, _at_ns: u64) -> Result<Option<RawReading>, FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Debug: the last error the front end met, if it keeps one.
    fn last_error(&self) -> Option<String> {
        None
    }

    /// The calibration the configured readings are decoded with: a checksum of its points; 0 when there is none (a
    /// nominal scale). Default: 1, a front end that needs none.
    fn calibration_id(&self) -> u32 {
        1
    }

    /// Debug: the trace of the last decode, if it keeps one.
    fn last_debug(&self) -> Option<String> {
        None
    }

    /// Starts a reading of the converter chip's own temperature (the HY3131's die sensor) in place of the
    /// measurement: `true` - it runs now, and the reads give nothing until it ended and the measurement settled
    /// again; `false` - none runs, and the reads go on (capacitance's charge ranges need the converter for
    /// themselves). Default: no such sensor.
    fn start_die_probe(&mut self) -> Result<bool, FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// A die-temperature probe is running: the reads give nothing until it ends.
    fn probing(&self) -> bool {
        false
    }

    /// The die temperature the last probe found, once: degrees C.
    fn take_die(&mut self) -> Option<f64> {
        None
    }

    /// Power: both fast converters started on one clock edge, with the amplifiers on AGND (`agnd`, for their zero) or
    /// on the inputs. Default: not supported.
    fn power_start(&mut self, _agnd: bool) -> Result<(), FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Power: the amplifiers moved to AGND or back to the inputs while the converters run on. Default: not
    /// implemented.
    fn power_inputs(&mut self, _agnd: bool) -> Result<(), FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Debug: at the next switch of power's amplifiers to the inputs, `val` written to register `reg` behind the front
    /// end's record of its writes - a write the chip took otherwise than sent: before the read-back that checks the
    /// path, or after it (`late`), for the check of the first conversion. Default: not supported.
    fn power_fault(&mut self, _reg: u8, _val: u8, _late: bool) -> Result<(), FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Power: the upper chain on X times Y (`true`) or X squared. Default: not supported.
    fn power_chain(&mut self, _xy: bool) -> Result<(), FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Power: one update of both converters, read in the gap between two (the RMS converter's flag). Default: not
    /// implemented.
    fn read_power(&mut self) -> Result<PowerBlock, FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// Power: the configured range's scales and zeros. Default: none.
    fn power_scales(&self) -> Option<PowerScales> {
        None
    }
}

// The front end as the measurement core drives it (contract v2): configure it, then poll it for conversions. It never
// blocks and never sleeps; time comes from the caller, so a simulator runs on any clock and a test replays exactly.

/// How a reading combines the conversions of its window, each weighted by its aperture (`T`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combine {
    /// The mean, sum(v T) / sum(T): DC values, and frequencies (events over time, so the mean of gates of any length
    /// is the events over the whole time).
    Mean,
    /// The root of the mean square, sqrt(sum(v^2 T) / sum(T)): RMS values.
    Rms,
    /// The harmonic mean, sum(T) / sum(T / v): periods and capacitance (time over events: the whole time over all
    /// the events).
    Harmonic,
}

/// A configuration's timing as the front end runs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// The converter's period: one conversion, or one counter gate (a gate ends on a whole input cycle, so it can
    /// run longer).
    pub period_ns: u64,
    /// How long after a configure the input needs before a conversion counts: relays, the input's RC, the coupling.
    /// A conversion counts when its aperture began this long after the configure.
    pub settle_ns: u64,
    /// The conversions that count to drop after that as well: the converter's digital filter still holds input from
    /// before.
    pub discard: u16,
    pub combine: Combine,
    /// How long after a configure that moved the input's path the readings may still carry a slow tail of the input
    /// before it - the input filter's dielectric absorption: right to within a few counts, not yet to the
    /// specification. 0 where there is none.
    pub tail_ns: u64,
}

/// What a configure did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Configured {
    /// One more for every configure: each conversion carries the epoch it was taken in.
    pub epoch: u32,
    pub timing: Timing,
    /// The calibration the conversions are decoded with: a checksum of its points, 0 for none (a nominal scale).
    pub cal: u32,
}

/// What a front end says about a conversion, as bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ConvFlags(pub u16);

impl ConvFlags {
    pub const NONE: ConvFlags = ConvFlags(0);
    /// The code was at the converter's rail: the value says only "too much".
    pub const SATURATED: ConvFlags = ConvFlags(1 << 0);
    /// A counter gate without a whole input cycle: no frequency, not 0 Hz.
    pub const NO_SIGNAL: ConvFlags = ConvFlags(1 << 1);
    /// No calibration for the range: the value comes from a nominal scale.
    pub const UNCAL: ConvFlags = ConvFlags(1 << 2);
    /// Outside the calibration points: the value comes from extending the outer segment.
    pub const EXTRAPOLATED: ConvFlags = ConvFlags(1 << 3);
    /// The front end's own overload, for the functions without a range table (continuity, diode, sensor).
    pub const OVERLOAD: ConvFlags = ConvFlags(1 << 4);
    /// The same code as the conversion before: a steady input, or a new conversion a phase tracker could not tell.
    pub const SAME_CODE: ConvFlags = ConvFlags(1 << 5);
    /// DC volts on 100 mV: since the conversion before, the input's peaks reached where the range's x10 amplifier
    /// clips - the HY3131's comparator on its output saw them (stock_hw::peaks_seen) - so the value may be wrong. AC
    /// volts, AC current and power's amps: AD2's samples reached its rail.
    pub const PEAKS_OVER: ConvFlags = ConvFlags(1 << 6);
    /// Power: the load changes in a way the converters' filters hide - at 6 to 12 Hz for DC power, its DC level
    /// moving for AC power - so the value may be more than about 1 % off. AC volts: the input's DC still drains after
    /// a step or an overload, or keeps moving, and what that adds to the value is too much to take off (`drain.rs`).
    pub const UNSTEADY: ConvFlags = ConvFlags(1 << 7);
    /// The input lies below what the range measures (a capacitor too small for a charge ramp): no value, and a smaller
    /// range is the one to take.
    pub const UNDERRANGE: ConvFlags = ConvFlags(1 << 8);
    /// DC power with its volts at the load: Sense HI reads a drop the current path cannot make - unwired, or on
    /// another point - so the volts at the load are not known.
    pub const SENSE_OPEN: ConvFlags = ConvFlags(1 << 9);
    /// Frequency and period, whose value says nothing of their range, the input's volts: the input is over this range,
    /// an overload on one set by hand; and it asks for the range under this one, what was counted stands.
    pub const RANGE_UP: ConvFlags = ConvFlags(1 << 10);
    pub const RANGE_DOWN: ConvFlags = ConvFlags(1 << 11);

    pub const fn contains(self, other: ConvFlags) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn intersects(self, other: ConvFlags) -> bool {
        self.0 & other.0 != 0
    }

    pub fn insert(&mut self, other: ConvFlags) {
        self.0 |= other.0;
    }
}

impl std::ops::BitOr for ConvFlags {
    type Output = ConvFlags;

    fn bitor(self, rhs: ConvFlags) -> ConvFlags {
        ConvFlags(self.0 | rhs.0)
    }
}

/// What a simulator really put in, for tests to check the core against.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Truth {
    /// The value an ideal converter would have read: the input's mean over the aperture.
    pub value: f64,
    /// The configuration had settled before the aperture began: the conversion measured what its epoch says.
    pub settled: bool,
}

/// One conversion: the converter's result, or one counter gate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conversion {
    pub epoch: u32,
    /// Counts the epoch's conversions from 0: a jump means conversions were lost before this one.
    pub index: u64,
    /// When it ended (the caller's clock) and how long it integrated: it began at `t_end_ns - aperture_ns`.
    pub t_end_ns: u64,
    pub aperture_ns: u64,
    /// The value in SI units: volts, amperes, ohms, farads, hertz, seconds; for a thermocouple its EMF in volts.
    pub value: f64,
    /// The converter's raw code, for debugging.
    pub code: i64,
    pub flags: ConvFlags,
    /// A second value: a thermocouple's cold-junction temperature (degrees C), a counter's duty cycle (%).
    pub aux: Option<f32>,
    /// The power functions' parts: the volts and the amps the watts came from.
    pub power: Option<PowerParts>,
    /// AC current and power: how far from zero the current went since the conversion before, amps, its DC and its
    /// peaks together - at least that, what the converter's own offset and noise may add taken off.
    pub peak: Option<f64>,
    /// The count the calibration's points decoded into `value` ([`RawReading::count`]).
    pub count: Option<f64>,
    /// From a simulator only.
    pub truth: Option<Truth>,
}

/// What a power reading's watts came from: the volts and the amps over the same window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PowerParts {
    /// The means: DC volts and amps.
    pub volts: f64,
    pub amps: f64,
    /// The true RMS, AC and DC together; NaN where the conversion did not measure it (the amps' on DC power).
    pub volts_rms: f64,
    pub amps_rms: f64,
}

impl PowerParts {
    /// Parts combined over a block: the means' mean, the RMS's RMS (each over the parts that have it).
    pub fn combine(parts: impl IntoIterator<Item = PowerParts>) -> Option<PowerParts> {
        let (mut n, mut v, mut a) = (0usize, 0.0f64, 0.0f64);
        let (mut nv, mut vv, mut na, mut aa) = (0usize, 0.0f64, 0usize, 0.0f64);
        for p in parts {
            n += 1;
            v += p.volts;
            a += p.amps;
            if p.volts_rms.is_finite() {
                nv += 1;
                vv += p.volts_rms.powi(2);
            }
            if p.amps_rms.is_finite() {
                na += 1;
                aa += p.amps_rms.powi(2);
            }
        }
        let rms = |sum: f64, k: usize| if k == 0 { f64::NAN } else { (sum / k as f64).sqrt() };
        (n > 0).then(|| PowerParts {
            volts: v / n as f64,
            amps: a / n as f64,
            volts_rms: rms(vv, nv),
            amps_rms: rms(aa, na),
        })
    }
}

/// Power: one update of both fast converters, raw - each one's low-pass mean (19-bit counts) and the RMS converter's
/// two chains (38-bit: X times Y or X squared above, Y squared below) - and the peak hold since the last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerBlock {
    pub x: i32,
    pub upper: i64,
    pub y: i32,
    pub yy: i64,
    /// The upper chain held X times Y (`SVXI`), not X squared.
    pub xy: bool,
    /// The peak hold's lowest and highest sample since the last block: AD2's (the amps), or AD3's (the volts).
    pub peak: (i32, i32),
    pub volts_peaks: bool,
    /// DC power with its volts at the load: AD1's latest count on Sense HI against COM.
    pub sense: Option<i32>,
}

/// Power: how the configured range's counts read - amps and volts a count, each one's zero against its converter's
/// own (the amplifiers on AGND), and its rail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PowerScales {
    pub amps_per_count: f64,
    pub volts_per_count: f64,
    /// The true zero less the AGND zero, counts.
    pub amps_offset: f64,
    pub volts_offset: f64,
    /// Where a converter's data word clips, counts.
    pub rail: f64,
    /// The largest volts the path takes.
    pub volts_limit: f64,
    /// How far the amps' samples stray from their mean by themselves (`range::peak_doubt`).
    pub amps_noise: f64,
    /// Both zeros and the volts' scale are the unit's own (the power calibration); otherwise nominal.
    pub calibrated: bool,
    /// DC power with its volts at the load: how AD1 reads Sense HI.
    pub sense: Option<SenseScale>,
}

/// DC power's drop from the load's minus to COM, as AD1 reads it on Sense HI set up as on DC volts' 1 V range: the
/// count at 0 V and the volts a count by that range's calibration, and the least and the most the current path drops
/// an amp - the range's shunt alone, and with room for the fuse, the current lead and their contacts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SenseScale {
    pub zero: f64,
    pub volts_per_count: f64,
    pub ohms: (f64, f64),
}

impl Conversion {
    /// When its aperture began.
    pub const fn t_start_ns(&self) -> u64 {
        self.t_end_ns.saturating_sub(self.aperture_ns)
    }
}

/// What a poll found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Poll {
    /// A conversion not reported before.
    New(Conversion),
    /// Nothing new; the next conversion is due at `due_ns`.
    Pending { due_ns: u64 },
}

/// A debug request: raw access for hardware experiments, through whoever owns the front end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Debug {
    /// The raw acquisition bytes (AD1/AD2).
    ReadAd,
    /// An arbitrary HY3131 row (26 `{reg, val}` pairs) and a 595 byte.
    ApplyRaw([u8; 52], u8),
    WriteReg(u8, u8),
    ReadReg(u8),
    /// A register patched over every row the front end writes, a relay byte the same way, and both cleared.
    Patch(u8, u8),
    PatchRelays(u8),
    PatchClear,
    /// The last error the front end met.
    LastError,
    /// The trace of its last decode.
    LastDebug,
    /// How the chip's crystal times against the caller's clock ([`TimebaseSample`]).
    Timebase,
    /// Power: the means of the recent updates, counts from the converters' zero on AGND - with the inputs open, the
    /// true zero's offset over it (the power calibration's zero); with a known voltage on, the volts' scale.
    PowerCounts,
    /// Power: a register written wrong at the next switch to the inputs ([`FrontEnd::power_fault`]).
    PowerFault {
        reg: u8,
        val: u8,
        late: bool,
    },
}

/// A conversion's end bracketed by two looks on the caller's clock: conversion `index` ended between `lo_ns` and
/// `hi_ns`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndBracket {
    pub index: u64,
    pub lo_ns: u64,
    pub hi_ns: u64,
}

/// How the chip's crystal times against the caller's clock, on a row whose period the crystal alone sets
/// (`timing::exact_period_ticks`): each conversion is `ticks` SYSCLK ticks; `first` is the phase's first bracketed
/// end (the same for as long as the phase holds), `latest` its newest. Two brackets of one phase far apart give the
/// crystal's frequency against that clock - against NTP's while NTP holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimebaseSample {
    pub ticks: u64,
    pub first: EndBracket,
    pub latest: EndBracket,
}

/// The answer to a [`Debug`](enum@Debug) request.
#[derive(Clone, Debug, PartialEq)]
pub enum DebugReply {
    Done,
    Ad(AdRaw),
    Reg(u8),
    Text(Option<String>),
    /// `None`: no row timing the crystal is running, or its span is not measured yet.
    Timebase(Option<TimebaseSample>),
    /// The amps' and the volts' counts over the AGND zero, the updates they are the mean of, and the range; `None`
    /// outside power or before its first updates.
    PowerCounts(Option<PowerCounts>),
}

/// See [`Debug::PowerCounts`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PowerCounts {
    pub amps: f64,
    pub volts: f64,
    pub n: u32,
    pub range: i8,
    /// DC power with its volts at the load: AD1's mean count on Sense HI over the recent updates.
    pub sense: Option<f64>,
}

/// A front end as the measurement core drives it.
///
/// - `configure` takes a concrete range (no autorange: the core resolves it) and starts a new epoch.
/// - `poll` reports each conversion once, in order, and never one from an epoch before the last configure; a
///   conversion the front end could not fetch in time is lost, which the index shows.
/// - Neither blocks: both take the time from the caller.
pub trait Converter {
    fn configure(&mut self, cfg: Config, now_ns: u64) -> Result<Configured, FrontEndError>;
    fn poll(&mut self, now_ns: u64) -> Result<Poll, FrontEndError>;

    /// Reads the converter chip's own temperature (its die sensor) in place of the measurement, between two readings:
    /// `Some` - the measurement paused, and a new epoch starts as after a configure of the same configuration; `None`
    /// - nothing paused: read on the side, or not at all where the function cannot be paused. Default: no such sensor.
    fn probe_die(&mut self, _now_ns: u64) -> Result<Option<Configured>, FrontEndError> {
        Err(FrontEndError::Unsupported)
    }

    /// The die temperature the last probe found, once it has: degrees C.
    fn take_die(&mut self) -> Option<f64> {
        None
    }

    /// Raw access for hardware experiments. Default: not supported.
    fn debug(&mut self, _req: Debug) -> Result<DebugReply, FrontEndError> {
        Err(FrontEndError::Unsupported)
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

    /// Writes again for a lost last bit, at most.
    const LAST_BIT_TRIES: usize = 3;
    /// The log's line for writes that lost their last bit, at most this often.
    const LAST_BIT_LOG: std::time::Duration = std::time::Duration::from_secs(60);

    /// Registers whose bit 0 is a setting (the datasheet's map): INTE, R21 to R33, R36. Elsewhere it is a status
    /// (CTSTA, INTF), a counter's bit (15h-1Dh), a 0 (R20, R34, R35) or a test mode (37h on).
    fn bit0_is_a_setting(reg: u8) -> bool {
        reg == 0x1f || (0x21..=0x33).contains(&reg) || reg == 0x36
    }

    pub struct SpiDev {
        file: File,
        /// the value last written to each register through [`write`](Self::write), for the checks that read them
        /// back
        written: std::cell::RefCell<[Option<u8>; 64]>,
        /// writes that lost their last bit and went again, by register, since the log's last line on them, and when
        /// that was
        lost: std::cell::RefCell<([u32; 64], Option<std::time::Instant>)>,
    }

    impl SpiDev {
        pub fn open(path: &str) -> Result<Self, FrontEndError> {
            let file = OpenOptions::new().read(true).write(true).open(path).map_err(|_| FrontEndError::Bus)?;
            let fd = file.as_raw_fd();
            // SAFETY: each SPI_IOC_WR_* request reads one value of its size (a u8, a u8, a u32) through the pointer, a
            // local valid for the call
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
            Ok(Self {
                file,
                written: std::cell::RefCell::new([None; 64]),
                lost: std::cell::RefCell::new(([0; 64], None)),
            })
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
            // SAFETY: SPI_IOC_MESSAGE(1) reads one spi_ioc_transfer (`tr`, repr(C)); the kernel reads `len` bytes at
            // tx_buf and writes `len` at rx_buf, slices that long (checked above) and borrowed for the call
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
            self.transfer(tx, &mut rx)?;
            if tx[0] & 1 != 0 || tx.len() < 2 {
                return Ok(());
            }
            // a write runs through the registers from its first address
            {
                let mut written = self.written.borrow_mut();
                for (i, &v) in tx[1..].iter().enumerate() {
                    if let Some(slot) = written.get_mut(usize::from(tx[0] >> 1) + i) {
                        *slot = Some(v);
                    }
                }
            }
            // The chip now and then takes a write's last bit as 0 (docs/components/SPI.md): a register written with
            // its bit 0 set is read back, and written again until it holds it.
            let (reg, v) = ((tx[0] >> 1).wrapping_add((tx.len() - 2) as u8), tx[tx.len() - 1]);
            if v & 1 == 1 && bit0_is_a_setting(reg) {
                for tries in 0..=LAST_BIT_TRIES {
                    let mut read = [0u8; 1];
                    self.read_data(reg, &mut read)?;
                    if read[0] & 1 == 1 {
                        break;
                    }
                    if tries == LAST_BIT_TRIES {
                        log::error!("spi: R{reg:02X} keeps its bit 0 at 0 after {} writes of {v:02x}", tries + 1);
                        break;
                    }
                    self.lost_one(reg);
                    self.transfer(&[reg << 1, v], &mut [0u8; 2])?;
                }
            }
            Ok(())
        }

        /// One more write that lost its last bit; the log's line on them - the first at once, then at most one a
        /// minute with those since.
        fn lost_one(&self, reg: u8) {
            let mut lost = self.lost.borrow_mut();
            lost.0[usize::from(reg) & 0x3f] += 1;
            let now = std::time::Instant::now();
            if lost.1.is_some_and(|t| now.duration_since(t) < LAST_BIT_LOG) {
                return;
            }
            let each: Vec<String> =
                lost.0.iter().enumerate().filter(|(_, n)| **n > 0).map(|(r, n)| format!("R{r:02X} {n}")).collect();
            log::warn!("spi: writes that lost their last bit, written again: {}", each.join(", "));
            *lost = ([0; 64], Some(now));
        }

        /// The value last written to register `reg` through [`write`](Self::write), if any.
        pub fn written(&self, reg: u8) -> Option<u8> {
            self.written.borrow().get(usize::from(reg)).copied().flatten()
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

#[cfg(test)]
mod tests {
    use super::*;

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
