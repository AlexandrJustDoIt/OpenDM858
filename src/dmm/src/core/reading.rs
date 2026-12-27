// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The reading record: what was measured, when, in which configuration, and how it came out.

use super::config::ConfigKey;
use opendm858_hal::dm858::frontend::PowerParts;

/// What a reading's status says, as bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Status(u32);

impl Status {
    /// Nothing to say: a measurement.
    pub const NONE: Status = Status(0);
    /// Beyond the range's overload point. `value` keeps the signed value as converted (infinite when saturated).
    pub const OVERLOAD: Status = Status(1 << 0);
    /// The converter's code was at its rail: the value says only "too much".
    pub const SATURATED: Status = Status(1 << 1);
    /// A counter saw no edge in its gate: there is no frequency to report (not 0 Hz).
    pub const NO_SIGNAL: Status = Status(1 << 2);
    /// No calibration for the range: the value comes from a nominal scale.
    pub const UNCAL: Status = Status(1 << 3);
    /// Outside the calibration points: the value comes from extending the outer segment.
    pub const EXTRAPOLATED: Status = Status(1 << 4);
    /// The filter has not yet averaged its full count.
    pub const FILTER_FILLING: Status = Status(1 << 5);
    /// The filter started over at this reading (it left the window, or the configuration changed).
    pub const FILTER_RESET: Status = Status(1 << 6);
    /// Not contiguous with the reading before: a configuration change, a hold or a trigger wait came between.
    pub const GAP: Status = Status(1 << 7);
    /// Conversions were missed before this reading.
    pub const LOST: Status = Status(1 << 8);
    /// Below the lower limit.
    pub const LIMIT_LO: Status = Status(1 << 9);
    /// Above the upper limit.
    pub const LIMIT_HI: Status = Status(1 << 10);
    /// The first reading on a range that was set by hand, whether the front end was put on it at once (a fixed
    /// range) or by the search that followed (autorange switched on): the readings before it were taken on another.
    /// A range that autorange takes while it measures follows the signal, and marks nothing.
    pub const RANGE_SET: Status = Status(1 << 11);
    /// DC volts, 100 mV range: the HY3131's comparator saw the input's peaks reach +-162 mV within the reading, near
    /// where the range's x10 amplifier clips (from about 185 mV) - before the converter averages, so the value could
    /// be silently wrong (mains hum on a high-impedance source, a ripple). The reading is an OVERLOAD too; this says
    /// why. A smaller swing is averaged as any reading. AC volts, AC current and the power functions' amps: a wave
    /// whose crest AD2 clips. Frequency and period: an input over the range, whose count can be wrong.
    pub const PEAKS_OVER: Status = Status(1 << 12);
    /// DC volts from 10 V up and DC current, within about 2 s of the range or the function being switched to
    /// (`Timing::tail_ns`): the input filter's dielectric absorption may still hold a few counts of the input it had
    /// before. The reading is right to within them, not yet to the specification.
    pub const SETTLING: Status = Status(1 << 13);
    /// Power: the load changes in a way the converters' filters hide - at 6 to 12 Hz - so the value may be more than
    /// about 1 % off (hal::dm858::power). The reading is an OVERLOAD too; this says why.
    pub const UNSTEADY: Status = Status(1 << 14);
    /// The input lies below what the range measures (a capacitor too small for a charge ramp): no value. The reading
    /// is an OVERLOAD too, in that it has no number; this says which way.
    pub const UNDERRANGE: Status = Status(1 << 15);
    /// DC power with its volts at the load: Sense HI reads a drop the current path cannot make - unwired, or on
    /// another point - so the volts at the load are not known. The reading is an OVERLOAD too; this says why.
    pub const SENSE_OPEN: Status = Status(1 << 16);
    /// Within the limit test's limits: its PASS. Only while the test is on, so a reading the test never judged says
    /// nothing either way.
    pub const LIMIT_PASS: Status = Status(1 << 17);
    /// Current and power on a range set by hand with too much current for it: measured on a range that takes it, the
    /// range's own shunt out of its way (`Acquisition::watch_current`). The reading is an OVERLOAD too, of the range
    /// set, and PEAKS_OVER where only the current's peaks are too much for it; its value, or the amps of its parts, is
    /// the current that flows.
    pub const OFF_RANGE: Status = Status(1 << 18);

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn from_bits(bits: u32) -> Status {
        Status(bits)
    }

    /// Every bit of `other` is set.
    pub const fn contains(self, other: Status) -> bool {
        self.0 & other.0 == other.0
    }

    /// Some bit of `other` is set.
    pub const fn intersects(self, other: Status) -> bool {
        self.0 & other.0 != 0
    }

    pub fn insert(&mut self, other: Status) {
        self.0 |= other.0;
    }

    pub fn remove(&mut self, other: Status) {
        self.0 &= !other.0;
    }

    /// The reading carries a value the statistics count: no overload, no saturation, a signal.
    pub const fn is_measurement(self) -> bool {
        !self.intersects(Status(Self::OVERLOAD.0 | Self::SATURATED.0 | Self::NO_SIGNAL.0))
    }
}

impl std::ops::BitOr for Status {
    type Output = Status;

    fn bitor(self, rhs: Status) -> Status {
        Status(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for Status {
    fn bitor_assign(&mut self, rhs: Status) {
        self.0 |= rhs.0;
    }
}

/// One reading of the core. It is never changed once emitted: everything that follows from it - what the read-out
/// shows, the statistics, a limit verdict - is computed from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    /// The reading's number in its session: one more for every reading, no gaps.
    pub seq: u64,
    /// When its aperture began, in the core's monotonic nanoseconds.
    pub t_ns: u64,
    /// From its first conversion's start to its last one's end: the time it integrated when they follow each other
    /// (a thermocouple's cold-junction phase may fall between).
    pub aperture_ns: u64,
    /// The conversions it combines.
    pub n: u16,
    /// The configuration it was taken in (see [`super::config::ConfigTable`]).
    pub cfg: ConfigKey,
    /// The value in SI units (volts, amperes, ohms, farads, hertz, seconds, degrees Celsius), or in dB for a decibel
    /// quantity. Calibrated, averaged over the block and the filter, never clamped or zeroed.
    pub value: f64,
    pub status: Status,
    /// A second value the reading came with: the cold-junction temperature of a thermocouple, a counter's duty cycle.
    pub aux: Option<f32>,
    /// The power functions' volts and amps over the block (their means' mean, their RMS's RMS).
    pub power: Option<PowerParts>,
}

impl Reading {
    /// The reading counts in the statistics.
    pub const fn is_measurement(&self) -> bool {
        self.status.is_measurement()
    }

    /// When its last conversion ended.
    pub const fn end_ns(&self) -> u64 {
        self.t_ns + self.aperture_ns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_bits_combine() {
        let mut s = Status::OVERLOAD | Status::GAP;
        assert!(s.contains(Status::OVERLOAD) && s.contains(Status::GAP) && !s.contains(Status::LOST));
        assert!(!s.is_measurement());
        s.remove(Status::OVERLOAD);
        assert!(s.is_measurement(), "a gap mark does not stop a reading from counting");
        assert!(!Status::NO_SIGNAL.is_measurement() && !Status::SATURATED.is_measurement());
        assert!((Status::UNCAL | Status::EXTRAPOLATED).is_measurement(), "flagged, but still a value");
        assert_eq!(Status::from_bits(s.bits()), s);
    }
}
