// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! A front end of the first contract ([`FrontEnd`]) under the measurement core ([`Converter`]), until the HY3131 front
//! end speaks the new one itself.
//!
//! Each reading `read` gives is one conversion, stamped with the caller's time as it ends; the timing table gives
//! its period and how a reading combines them. The old front end settles and gates by itself, so a configure asks
//! for no settling beyond one discarded conversion. It cannot tell a lost conversion, so none is reported; a missing
//! calibration it does tell (the core flags those readings uncalibrated). Its overload on a ranged function means
//! the converter's rail (the core judges the value itself); on continuity and diode it is the verdict. A counter's 0
//! Hz is no signal. A thermocouple's temperature, which the old front end works out by adding temperatures, goes
//! back to the EMF and the cold junction it came from.

use super::frontend::{
    Config, Configured, ConvFlags, Conversion, Converter, Debug, DebugReply, FrontEnd, FrontEndError, Poll, RawReading,
    Timing, WireFunction,
};
use super::range;
use super::sensor::tc_emf;
use super::timing;

/// How soon to look again when the old front end has nothing (it tells no due time): half a conversion period, so each
/// conversion is seen, within these bounds - every look is an SPI read and a decode.
const POLL_MIN_NS: u64 = 1_000_000;
const POLL_MAX_NS: u64 = 10_000_000;
/// How long a counter's published value may stand unchanged before it counts again: the old front end publishes at
/// least this often.
const COUNTER_REPEAT_NS: u64 = 2_000_000_000;
/// The old front end's sensor cycle, one temperature: the cold junction's two codes and then the thermocouple's, each
/// after its mux settles (700 + 700 + 800 ms).
const SENSOR_CYCLE_NS: u64 = 2_200_000_000;

pub struct Legacy<F> {
    fe: F,
    cfg: Option<Config>,
    epoch: u32,
    index: u64,
    timing: Timing,
    /// the value of the last conversion handed over (its bits), and when
    last: Option<(u64, u64)>,
}

impl<F: FrontEnd> Legacy<F> {
    pub fn new(fe: F) -> Self {
        Self {
            fe,
            cfg: None,
            epoch: 0,
            index: 0,
            timing: Timing { period_ns: 1, settle_ns: 0, discard: 1, combine: super::frontend::Combine::Mean },
            last: None,
        }
    }

    /// When to look again.
    fn due(&self, now_ns: u64) -> u64 {
        now_ns + (self.timing.period_ns / 2).clamp(POLL_MIN_NS, POLL_MAX_NS)
    }

    /// Whether a value the old front end gives now is a new conversion. The DC reads are new when the chip's bytes
    /// changed; the AC reads change bytes all the time (the fast converter runs), and a counter's or the capacitance's
    /// published value stands between publications - for those a value is new when it changed, or when it stood
    /// longer than a conversion can (1.5 periods for AC, as the DC gate has it; 2 s for a counter).
    fn is_new(&self, f: WireFunction, value: f64, now_ns: u64) -> bool {
        let Some((bits, at)) = self.last else { return true };
        let repeat = match f {
            WireFunction::Acv | WireFunction::Aci => self.timing.period_ns.saturating_mul(3) / 2,
            WireFunction::Freq | WireFunction::Period | WireFunction::Cap => COUNTER_REPEAT_NS,
            _ => return true,
        };
        value.to_bits() != bits || now_ns.saturating_sub(at) >= repeat
    }

    pub fn inner(&self) -> &F {
        &self.fe
    }

    pub fn inner_mut(&mut self) -> &mut F {
        &mut self.fe
    }
}

/// What an old reading says as a conversion's value, flags and second value. Its overload on a ranged function is
/// the converter's rail (the core judges the value itself); on continuity and diode it is the verdict. A counter's 0
/// Hz is no signal. A thermocouple's temperature, which the old front end works out by adding temperatures, goes back
/// to the EMF and the cold junction it came from.
pub(super) fn convert(cfg: &Config, raw: &RawReading) -> (f64, ConvFlags, Option<f32>) {
    let f = cfg.function;
    let counter = matches!(f, WireFunction::Freq | WireFunction::Period);
    let mut flags = ConvFlags::NONE;
    let mut value = raw.value;
    let mut aux = None;
    if raw.overload {
        let ranged = range::range_count(f) > 0 && !counter;
        flags.insert(if ranged { ConvFlags::SATURATED } else { ConvFlags::OVERLOAD });
    }
    if raw.peaks_over {
        flags.insert(ConvFlags::PEAKS_OVER);
    }
    if raw.extrapolated {
        flags.insert(ConvFlags::EXTRAPOLATED);
    }
    if counter {
        if raw.value.is_nan() || raw.value <= 0.0 {
            flags.insert(ConvFlags::NO_SIGNAL);
            value = f64::NAN;
        }
        aux = raw.duty_pct.map(|d| d as f32);
    }
    if f == WireFunction::Sensor && cfg.sensor.is_tc() {
        let cj = raw.internal_temp_c;
        value = cj
            .and_then(|cj| tc_emf(cfg.sensor, raw.value - cj))
            .map_or(f64::NAN, |mv| mv * 1e-3);
        aux = cj.map(|c| c as f32);
    }
    (value, flags, aux)
}

impl<F: FrontEnd> Converter for Legacy<F> {
    fn configure(&mut self, cfg: Config, _now_ns: u64) -> Result<Configured, FrontEndError> {
        if cfg.range < 0 {
            return Err(FrontEndError::Invalid);
        }
        self.fe.configure(cfg)?;
        self.cfg = Some(cfg);
        self.epoch += 1;
        self.index = 0;
        self.last = None;
        self.timing = Timing { settle_ns: 0, discard: 1, ..timing::timing(&cfg) };
        if cfg.function == WireFunction::Sensor {
            // one temperature a cycle: a reading of its own
            self.timing.period_ns = SENSOR_CYCLE_NS;
        }
        Ok(Configured { epoch: self.epoch, timing: self.timing, cal: self.fe.calibration_id() })
    }

    fn poll(&mut self, now_ns: u64) -> Result<Poll, FrontEndError> {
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
            aperture_ns: self.timing.period_ns,
            value,
            code: 0,
            flags,
            aux,
            truth: None,
        };
        self.index += 1;
        Ok(Poll::New(c))
    }

    fn debug(&mut self, req: Debug) -> Result<DebugReply, FrontEndError> {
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
            Debug::LastError => DebugReply::Text(self.fe.last_error()),
            Debug::LastDebug => DebugReply::Text(self.fe.last_debug()),
            // the old front end reads by a fixed cadence: it times nothing
            Debug::Timebase => DebugReply::Timebase(None),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dm858::frontend::{Sim, WireRate};
    use crate::dm858::sensor::SensorType;

    fn cfg(function: WireFunction, range: i8) -> Config {
        Config { function, range, rate: WireRate::Medium, sensor: SensorType::TcK, chop: true, dcv_input: Default::default() }
    }

    #[test]
    fn each_old_reading_is_one_conversion() {
        let mut sim = Sim::new();
        sim.set_input(1.5);
        let mut a = Legacy::new(sim);
        assert!(matches!(a.poll(0), Ok(Poll::Pending { .. })), "nothing before a configure");
        let c = a.configure(cfg(WireFunction::Dcv, 2), 0).unwrap();
        assert_eq!((c.epoch, c.timing.settle_ns, c.timing.discard), (1, 0, 1));
        for k in 0..3 {
            let Ok(Poll::New(x)) = a.poll(10 + k) else { panic!("a conversion") };
            assert_eq!((x.epoch, x.index, x.t_end_ns, x.value), (1, k, 10 + k, 1.5));
        }
        assert_eq!(a.configure(cfg(WireFunction::Dcv, -1), 0), Err(FrontEndError::Invalid), "the core autoranges");
    }

    #[test]
    fn an_old_overload_is_the_rail_on_a_ranged_function() {
        let mut sim = Sim::new();
        sim.set_input(5.0);
        let mut a = Legacy::new(sim);
        a.configure(cfg(WireFunction::Dcv, 1), 0).unwrap();
        let Ok(Poll::New(x)) = a.poll(1) else { panic!() };
        assert_eq!(x.flags, ConvFlags::SATURATED);
    }

    /// The old simulator with a front end's word on its calibration.
    struct Uncal(Sim, u32);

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
        let mut a = Legacy::new(Uncal(Sim::new(), 0));
        assert_eq!(a.configure(cfg(WireFunction::Dcv, 2), 0).unwrap().cal, 0);
        let mut a = Legacy::new(Uncal(Sim::new(), 0x1234));
        assert_eq!(a.configure(cfg(WireFunction::Dcv, 2), 0).unwrap().cal, 0x1234);
    }

    #[test]
    fn a_value_held_between_publications_is_one_conversion() {
        // the old simulator gives the same value on every read, like a counter between its publications
        let mut sim = Sim::new();
        sim.set_input(50.0);
        let mut a = Legacy::new(sim);
        a.configure(cfg(WireFunction::Freq, 0), 0).unwrap();
        let mut got = 0;
        for t in 0..1000u64 {
            if let Ok(Poll::New(_)) = a.poll(t * 1_000_000) {
                got += 1;
            }
        }
        assert_eq!(got, 1, "a second of reads, one publication");
        assert!(matches!(a.poll(2_100_000_000), Ok(Poll::New(_))), "a steady signal counts again after 2 s");
        // ACV: the same RMS value again within 1.5 periods is no new conversion; after them it is
        let mut sim = Sim::new();
        sim.set_input(1.0);
        let mut a = Legacy::new(sim);
        a.configure(cfg(WireFunction::Acv, 2), 0).unwrap();
        assert!(matches!(a.poll(0), Ok(Poll::New(_))));
        assert!(matches!(a.poll(10_000_000), Ok(Poll::Pending { .. })));
        assert!(matches!(a.poll(81_000_000), Ok(Poll::New(_))));
        // DCV: the chip's bytes tell, every read the old front end gives is new
        let mut a = Legacy::new(Sim::new());
        a.configure(cfg(WireFunction::Dcv, 2), 0).unwrap();
        assert!(matches!(a.poll(0), Ok(Poll::New(_))) && matches!(a.poll(1), Ok(Poll::New(_))));
    }

    #[test]
    fn zero_hertz_is_no_signal() {
        let mut sim = Sim::new();
        sim.set_input(0.0);
        let mut a = Legacy::new(sim);
        a.configure(cfg(WireFunction::Freq, 0), 0).unwrap();
        let Ok(Poll::New(x)) = a.poll(1) else { panic!() };
        assert!(x.flags.contains(ConvFlags::NO_SIGNAL) && x.value.is_nan());
        // the comparator's peaks on a reading: the conversion's mark
        let peaks = RawReading { peaks_over: true, ..RawReading::from_value(WireFunction::Dcv, 0, 0.05, 0) };
        let (_, flags, _) = convert(&cfg(WireFunction::Dcv, 0), &peaks);
        assert!(flags.contains(ConvFlags::PEAKS_OVER) && !flags.contains(ConvFlags::SATURATED));
    }
}
