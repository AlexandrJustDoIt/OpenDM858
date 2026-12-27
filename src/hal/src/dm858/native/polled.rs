// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The functions the driver reads by itself, polled: the counters, the capacitance and the sensor, any function of a
//! driver without the chip's flags, and a die probe. [`Native`](super::Native) watches the flags for the rest; these
//! keep the driver's `read`, which gates and settles by itself and gives each result as a reading.
//!
//! Each reading `read` gives is one conversion, stamped with the caller's time as it ends; the timing table gives
//! its period and how a reading combines them. The driver settles and gates by itself, so a configure asks for no
//! settling beyond one discarded conversion - none of the counters, whose first gate starts with the input settled. It
//! cannot tell a lost conversion, so none is reported; a missing calibration it does tell (the core flags those
//! readings uncalibrated). Its overload on a ranged function means the converter's rail (the core judges the value
//! itself); on continuity and diode it is the verdict; on the counters it says that the input is over the range. A
//! counter's 0 Hz is no signal. A thermocouple's temperature, which the driver works out by adding temperatures, goes
//! back to the EMF and the cold junction it came from.

use crate::dm858::frontend::{
    Combine, Config, Configured, ConvFlags, Conversion, Debug, DebugReply, FrontEnd, FrontEndError, Poll, RawReading,
    Timing, WireFunction,
};
use crate::dm858::range;
use crate::dm858::sensor::tc_emf;
use crate::dm858::timing;

/// How soon to look again when the driver has nothing (it tells no due time): half a conversion period, so each
/// conversion is seen, within these bounds - every look is an SPI read and a decode.
const POLL_MIN_NS: u64 = 1_000_000;
const POLL_MAX_NS: u64 = 10_000_000;
/// How soon to look again while a die probe runs.
const PROBE_POLL_NS: u64 = 2_000_000;

/// The driver and what its readings are part of: the configuration, its epoch, the conversions counted in it.
pub(super) struct Polled<F> {
    fe: F,
    cfg: Option<Config>,
    epoch: u32,
    index: u64,
    timing: Timing,
    /// the value of the last conversion handed over (its bits), and when
    last: Option<(u64, u64)>,
}

impl<F: FrontEnd> Polled<F> {
    pub(super) fn new(fe: F) -> Self {
        Self {
            fe,
            cfg: None,
            epoch: 0,
            index: 0,
            timing: Timing { period_ns: 1, settle_ns: 0, discard: 1, combine: Combine::Mean, tail_ns: 0 },
            last: None,
        }
    }

    /// When to look again: soon while a die probe runs (it reads a conversion of its own every 6.25 ms).
    fn due(&self, now_ns: u64) -> u64 {
        if self.fe.probing() {
            return now_ns + PROBE_POLL_NS;
        }
        now_ns + (self.timing.period_ns / 2).clamp(POLL_MIN_NS, POLL_MAX_NS)
    }

    /// Whether a value the driver gives now is a new conversion. The DC reads are new when the chip's bytes
    /// changed, and frequency, period and capacitance give a value only for a gate or a charge just measured; the AC
    /// reads change bytes all the time (the fast converter runs) - for those a value is new when it changed, or when it
    /// stood longer than a conversion can (1.5 periods, as the DC gate has it).
    fn is_new(&self, f: WireFunction, value: f64, now_ns: u64) -> bool {
        let Some((bits, at)) = self.last else { return true };
        if !matches!(f, WireFunction::Acv | WireFunction::Aci) {
            return true;
        }
        value.to_bits() != bits || now_ns.saturating_sub(at) >= self.timing.period_ns.saturating_mul(3) / 2
    }

    pub(super) fn inner(&self) -> &F {
        &self.fe
    }

    pub(super) fn inner_mut(&mut self) -> &mut F {
        &mut self.fe
    }
}

/// What a reading of the driver says as a conversion's value, flags and second value. Its overload on a ranged function is
/// the converter's rail (the core judges the value itself); on continuity and diode it is the verdict. A counter's 0
/// Hz is no signal. A thermocouple's temperature, which the driver works out by adding temperatures, goes back to
/// the EMF and the cold junction it came from.
pub(super) fn convert(cfg: &Config, raw: &RawReading) -> (f64, ConvFlags, Option<f32>) {
    let f = cfg.function;
    let counter = matches!(f, WireFunction::Freq | WireFunction::Period);
    let mut flags = ConvFlags::NONE;
    let mut value = raw.value;
    let mut aux = None;
    if raw.overload {
        flags.insert(match range::range_count(f) {
            _ if counter => ConvFlags::RANGE_UP,
            0 => ConvFlags::OVERLOAD,
            _ => ConvFlags::SATURATED,
        });
    }
    if raw.peaks_over {
        flags.insert(ConvFlags::PEAKS_OVER);
    }
    if raw.unsteady {
        flags.insert(ConvFlags::UNSTEADY);
    }
    if raw.extrapolated {
        flags.insert(ConvFlags::EXTRAPOLATED);
    }
    if raw.under {
        flags.insert(if counter { ConvFlags::RANGE_DOWN } else { ConvFlags::UNDERRANGE });
    }
    if counter {
        if raw.value.is_nan() || raw.value <= 0.0 {
            // (an input over the range is one, counted or not)
            if !raw.overload {
                flags.insert(ConvFlags::NO_SIGNAL);
            }
            value = f64::NAN;
        }
        aux = raw.duty_pct.map(|d| d as f32);
    }
    if f == WireFunction::Sensor && cfg.sensor.is_tc() {
        let cj = raw.internal_temp_c;
        value = cj.and_then(|cj| tc_emf(cfg.sensor, raw.value - cj)).map_or(f64::NAN, |mv| mv * 1e-3);
        aux = cj.map(|c| c as f32);
    }
    (value, flags, aux)
}

/// What [`Native`](super::Native) asks of the polled path, as the core asks a converter (`Converter`).
impl<F: FrontEnd> Polled<F> {
    pub(super) fn configure(&mut self, cfg: Config, _now_ns: u64) -> Result<Configured, FrontEndError> {
        if cfg.range < 0 {
            return Err(FrontEndError::Invalid);
        }
        self.fe.configure(cfg)?;
        self.cfg = Some(cfg);
        self.epoch += 1;
        self.index = 0;
        self.last = None;
        let counter = matches!(cfg.function, WireFunction::Freq | WireFunction::Period);
        self.timing = Timing { settle_ns: 0, discard: u16::from(!counter), ..timing::timing(&cfg) };
        Ok(Configured { epoch: self.epoch, timing: self.timing, cal: self.fe.calibration_id() })
    }

    pub(super) fn poll(&mut self, now_ns: u64) -> Result<Poll, FrontEndError> {
        let Some(cfg) = self.cfg else { return Ok(Poll::Pending { due_ns: now_ns + POLL_MAX_NS }) };
        let Some(raw) = self.fe.read()? else { return Ok(Poll::Pending { due_ns: self.due(now_ns) }) };
        let f = cfg.function;
        if !self.is_new(f, raw.value, now_ns) {
            return Ok(Poll::Pending { due_ns: self.due(now_ns) });
        }
        self.last = Some((raw.value.to_bits(), now_ns));
        let (value, flags, aux) = convert(&cfg, &raw);
        let c = Conversion {
            epoch: self.epoch,
            index: self.index,
            t_end_ns: now_ns,
            aperture_ns: raw.aperture_ns.unwrap_or(self.timing.period_ns),
            value,
            code: 0,
            flags,
            aux,
            power: None,
            peak: raw.peak,
            count: raw.count,
            truth: None,
        };
        self.index += 1;
        Ok(Poll::New(c))
    }

    /// A die probe pauses the driver's reads (it settles again by itself after), so the measurement after it
    /// is a new epoch with the configure's one discarded conversion; where the driver starts none, nothing pauses.
    pub(super) fn probe_die(&mut self, _now_ns: u64) -> Result<Option<Configured>, FrontEndError> {
        if self.cfg.is_none() {
            return Err(FrontEndError::Invalid);
        }
        if !self.fe.start_die_probe()? {
            return Ok(None);
        }
        self.epoch += 1;
        self.index = 0;
        self.last = None;
        Ok(Some(Configured { epoch: self.epoch, timing: self.timing, cal: self.fe.calibration_id() }))
    }

    pub(super) fn take_die(&mut self) -> Option<f64> {
        self.fe.take_die()
    }

    pub(super) fn debug(&mut self, req: Debug) -> Result<DebugReply, FrontEndError> {
        Ok(match req {
            Debug::ReadAd => DebugReply::Ad(self.fe.read_ad_raw()?),
            Debug::ApplyRaw(row, byte) => {
                self.fe.apply_raw(row, byte)?;
                DebugReply::Done
            }
            Debug::WriteReg(r, v) => {
                self.fe.write_reg(r, v)?;
                DebugReply::Done
            }
            Debug::ReadReg(r) => DebugReply::Reg(self.fe.read_reg(r)?),
            Debug::Patch(r, v) => {
                self.fe.patch(r, v)?;
                DebugReply::Done
            }
            Debug::PatchRelays(b) => {
                self.fe.patch_relays(b)?;
                DebugReply::Done
            }
            Debug::PatchClear => {
                self.fe.patch_clear()?;
                DebugReply::Done
            }
            Debug::PowerFault { reg, val, late } => {
                self.fe.power_fault(reg, val, late)?;
                DebugReply::Done
            }
            Debug::LastError => DebugReply::Text(self.fe.last_error()),
            Debug::LastDebug => DebugReply::Text(self.fe.last_debug()),
            // the driver reads by a fixed cadence: it times nothing
            Debug::Timebase => DebugReply::Timebase(None),
            Debug::PowerCounts => DebugReply::PowerCounts(None),
        })
    }
}

/// A driver that reads a fixed input as the stock front end would give it - the value, its overload on its range, the
/// factory's count for it - and nothing more: no flags to watch, no converter, no noise. What the tests of the polled
/// path drive, and Native's for a driver it cannot watch.
#[cfg(test)]
pub(super) struct Fixed {
    config: Config,
    input: f64,
    reads: u64,
}

#[cfg(test)]
impl Fixed {
    pub(super) fn new() -> Self {
        Self {
            config: Config {
                function: WireFunction::Dcv,
                range: 2,
                rate: crate::dm858::frontend::WireRate::Medium,
                sensor: crate::dm858::sensor::SensorType::TcK,
                chop: true,
                dcv_input: Default::default(),
                power_sense: false,
            },
            input: 1.234_567,
            reads: 0,
        }
    }

    /// The input in display units (volts, amps, ohms, farads, hertz, degrees).
    pub(super) fn set_input(&mut self, value: f64) {
        self.input = value;
    }
}

#[cfg(test)]
impl FrontEnd for Fixed {
    fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
        self.config = config;
        Ok(())
    }

    fn read(&mut self) -> Result<Option<RawReading>, FrontEndError> {
        self.reads += 1;
        let (f, r) = (self.config.function, self.config.range);
        let fs = range::full_scale(f, r);
        // the data sheet's 20 % over the range, but on the top ranges (range::overrange); a counter's value is hertz
        // or seconds, counted, never over its range (the range is the input's amplitude)
        let counted = matches!(f, WireFunction::Freq | WireFunction::Period);
        let overload = !counted && fs > 0.0 && self.input.abs() > fs * range::overrange(f, r);
        let model = crate::dm858::model::model();
        let count = crate::dm858::calibration::count_for(f, r, self.input, model, &Default::default());
        Ok(Some(RawReading {
            function: f,
            range: r,
            value: self.input,
            overload,
            timestamp_ns: self.reads * 1_000_000,
            aperture_ns: None,
            duty_pct: None,
            internal_temp_c: None,
            peaks_over: false,
            peak: None,
            unsteady: false,
            extrapolated: false,
            under: false,
            count,
        }))
    }

    fn config(&self) -> Config {
        self.config
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dm858::frontend::WireRate;
    use crate::dm858::sensor::SensorType;

    fn cfg(function: WireFunction, range: i8) -> Config {
        Config {
            function,
            range,
            rate: WireRate::Medium,
            sensor: SensorType::TcK,
            chop: true,
            dcv_input: Default::default(),
            power_sense: false,
        }
    }

    #[test]
    fn each_reading_is_one_conversion() {
        let mut sim = Fixed::new();
        sim.set_input(1.5);
        let mut a = Polled::new(sim);
        assert!(matches!(a.poll(0), Ok(Poll::Pending { .. })), "nothing before a configure");
        let c = a.configure(cfg(WireFunction::Dcv, 2), 0).unwrap();
        assert_eq!((c.epoch, c.timing.settle_ns, c.timing.discard), (1, 0, 1));
        for k in 0..3 {
            let Ok(Poll::New(x)) = a.poll(10 + k) else { panic!("a conversion") };
            assert_eq!((x.epoch, x.index, x.t_end_ns, x.value), (1, k, 10 + k, 1.5));
        }
        assert_eq!(a.configure(cfg(WireFunction::Dcv, -1), 0), Err(FrontEndError::Invalid), "the core autoranges");
    }

    /// A driver with one reading to give.
    struct Gate(RawReading);

    impl FrontEnd for Gate {
        fn configure(&mut self, _: Config) -> Result<(), FrontEndError> {
            Ok(())
        }

        fn read(&mut self) -> Result<Option<RawReading>, FrontEndError> {
            Ok(Some(self.0))
        }

        fn config(&self) -> Config {
            cfg(self.0.function, self.0.range)
        }
    }

    #[test]
    fn a_counter_asks_for_its_range_and_says_how_long_it_counted() {
        let took = Some(109_000_000);
        let of = |hz, overload, under| {
            let raw = RawReading::from_value(WireFunction::Freq, 1, hz, 0);
            let mut a = Polled::new(Gate(RawReading { overload, under, aperture_ns: took, ..raw }));
            let c = a.configure(cfg(WireFunction::Freq, 1), 0).unwrap();
            assert_eq!((c.timing.settle_ns, c.timing.discard), (0, 0), "its first gate is of the settled input");
            let Ok(Poll::New(c)) = a.poll(500_000_000) else { panic!("a conversion") };
            assert_eq!(c.t_start_ns(), 391_000_000);
            (c.value, c.flags)
        };
        assert_eq!(of(50.0, false, false), (50.0, ConvFlags::NONE));
        assert_eq!(of(50.0, true, false), (50.0, ConvFlags::RANGE_UP));
        assert_eq!(of(50.0, false, true), (50.0, ConvFlags::RANGE_DOWN));
        let (value, flags) = of(0.0, false, true);
        assert!(value.is_nan() && flags == ConvFlags::NO_SIGNAL | ConvFlags::RANGE_DOWN);
        let (value, flags) = of(0.0, true, false);
        assert!(value.is_nan() && flags == ConvFlags::RANGE_UP, "over the range, told without a count");
    }

    /// A driver with a die probe: it reads nothing for `pause` reads after one starts, then has the
    /// temperature; in Sensor the temperature comes with the readings.
    struct Probed {
        sim: Fixed,
        pause: u32,
        left: u32,
        found: Option<f64>,
    }

    impl FrontEnd for Probed {
        fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
            self.sim.configure(config)
        }
        fn read(&mut self) -> Result<Option<RawReading>, FrontEndError> {
            if self.left > 0 {
                self.left -= 1;
                if self.left == 0 {
                    self.found = Some(30.25);
                }
                return Ok(None);
            }
            self.sim.read()
        }
        fn config(&self) -> Config {
            self.sim.config()
        }
        fn start_die_probe(&mut self) -> Result<bool, FrontEndError> {
            if self.sim.config().function == WireFunction::Sensor {
                self.found = Some(29.0);
                return Ok(false);
            }
            self.left = self.pause;
            Ok(true)
        }
        fn probing(&self) -> bool {
            self.left > 0
        }
        fn take_die(&mut self) -> Option<f64> {
            self.found.take()
        }
    }

    /// A probe of the driver is a new epoch the core settles as after a configure, and it is looked at soon
    /// while it runs; in Sensor it pauses nothing.
    #[test]
    fn a_die_probe_is_a_new_epoch() {
        let mut sim = Fixed::new();
        sim.set_input(1.5);
        let mut a = Polled::new(Probed { sim, pause: 3, left: 0, found: None });
        assert_eq!(a.probe_die(0), Err(FrontEndError::Invalid), "nothing configured");
        let c = a.configure(cfg(WireFunction::Dcv, 2), 0).unwrap();
        let Ok(Poll::New(_)) = a.poll(1) else { panic!("a conversion") };
        let p = a.probe_die(2).unwrap().expect("a pause");
        assert_eq!((p.epoch, p.timing), (c.epoch + 1, c.timing));
        for t in 3..5 {
            assert_eq!(
                a.poll(t),
                Ok(Poll::Pending { due_ns: t + PROBE_POLL_NS }),
                "nothing while it runs, looked at soon"
            );
        }
        assert_eq!(a.take_die(), None, "not before it ends");
        assert!(matches!(a.poll(5), Ok(Poll::Pending { .. })), "the read that ends it");
        assert_eq!(a.take_die(), Some(30.25));
        let Ok(Poll::New(x)) = a.poll(7) else { panic!("conversions again") };
        assert_eq!((x.epoch, x.index), (p.epoch, 0));
        a.configure(cfg(WireFunction::Sensor, 0), 10).unwrap();
        assert_eq!(a.probe_die(11), Ok(None), "Sensor: no pause");
        assert_eq!(a.take_die(), Some(29.0));
    }

    #[test]
    fn an_overload_is_the_rail_on_a_ranged_function() {
        let mut sim = Fixed::new();
        sim.set_input(5.0);
        let mut a = Polled::new(sim);
        a.configure(cfg(WireFunction::Dcv, 1), 0).unwrap();
        let Ok(Poll::New(x)) = a.poll(1) else { panic!() };
        assert_eq!(x.flags, ConvFlags::SATURATED);
    }

    /// The fixed driver with a word on its calibration.
    struct Uncal(Fixed, u32);

    impl FrontEnd for Uncal {
        fn configure(&mut self, config: Config) -> Result<(), FrontEndError> {
            self.0.configure(config)
        }

        fn read(&mut self) -> Result<Option<crate::dm858::frontend::RawReading>, FrontEndError> {
            self.0.read()
        }

        fn config(&self) -> Config {
            self.0.config()
        }

        fn calibration_id(&self) -> u32 {
            self.1
        }
    }

    #[test]
    fn a_missing_calibration_reaches_the_core() {
        let mut a = Polled::new(Uncal(Fixed::new(), 0));
        assert_eq!(a.configure(cfg(WireFunction::Dcv, 2), 0).unwrap().cal, 0);
        let mut a = Polled::new(Uncal(Fixed::new(), 0x1234));
        assert_eq!(a.configure(cfg(WireFunction::Dcv, 2), 0).unwrap().cal, 0x1234);
    }

    #[test]
    fn an_rms_value_read_again_is_one_conversion() {
        // ACV: the same RMS value again within 1.5 periods is no new conversion; after them it is
        let mut sim = Fixed::new();
        sim.set_input(1.0);
        let mut a = Polled::new(sim);
        a.configure(cfg(WireFunction::Acv, 2), 0).unwrap();
        assert!(matches!(a.poll(0), Ok(Poll::New(_))));
        assert!(matches!(a.poll(10_000_000), Ok(Poll::Pending { .. })));
        assert!(matches!(a.poll(81_000_000), Ok(Poll::New(_))));
        // DCV: the chip's bytes tell, every read the driver gives is new; and so is every gate of the counter, the
        // same frequency or not
        for f in [WireFunction::Dcv, WireFunction::Freq] {
            let mut a = Polled::new(Fixed::new());
            a.configure(cfg(f, 0), 0).unwrap();
            assert!(matches!(a.poll(0), Ok(Poll::New(_))) && matches!(a.poll(1), Ok(Poll::New(_))), "{f:?}");
        }
    }

    #[test]
    fn zero_hertz_is_no_signal() {
        let mut sim = Fixed::new();
        sim.set_input(0.0);
        let mut a = Polled::new(sim);
        a.configure(cfg(WireFunction::Freq, 0), 0).unwrap();
        let Ok(Poll::New(x)) = a.poll(1) else { panic!() };
        assert!(x.flags.contains(ConvFlags::NO_SIGNAL) && x.value.is_nan());
        // the comparator's peaks on a reading: the conversion's mark
        let peaks = RawReading { peaks_over: true, ..RawReading::from_value(WireFunction::Dcv, 0, 0.05, 0) };
        let (_, flags, _) = convert(&cfg(WireFunction::Dcv, 0), &peaks);
        assert!(flags.contains(ConvFlags::PEAKS_OVER) && !flags.contains(ConvFlags::SATURATED));
    }
}
