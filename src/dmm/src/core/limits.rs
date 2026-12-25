// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What a reading means for the beeper and the pass/fail indicator: the limit verdict (on the value the read-out
//! shows), continuity and the diode test (on the reading itself, never a smoothed one).
//!
//! The limit verdict's decision rule is simple acceptance (ILAC G8:09/2019, a guard band of zero): PASS when the
//! value shown lies within the limits, both included. The measurement's own specification is not taken off the
//! window; a user who wants a margin sets the limits inside the tolerance by it (docs/ui.md, The limit test).

use super::reading::Reading;

/// The limit test: on, and the lower and upper limit (either order).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limits {
    pub on: bool,
    pub lo: f64,
    pub hi: f64,
}

/// A limit verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Low,
    High,
}

impl Limits {
    /// The verdict on a reading shown as `shown`, by simple acceptance (the module's doc): PASS within the limits,
    /// both included; none while off, or for a reading without a value (an overload, no signal, not a number).
    pub fn judge(&self, r: &Reading, shown: f64) -> Option<Verdict> {
        if !self.on || !r.is_measurement() || !shown.is_finite() {
            return None;
        }
        let (lo, hi) = if self.lo <= self.hi { (self.lo, self.hi) } else { (self.hi, self.lo) };
        Some(if shown < lo {
            Verdict::Low
        } else if shown > hi {
            Verdict::High
        } else {
            Verdict::Pass
        })
    }
}

/// Continuity: the beeper sounds while the resistance is at most `threshold_ohm`; an open input never sounds.
pub fn continuity(r: &Reading, threshold_ohm: f64) -> bool {
    r.is_measurement() && r.value <= threshold_ohm
}

/// What the diode test hears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diode {
    /// Below 30 mV: a short, a steady tone as in continuity.
    Short,
    /// 30 mV to 2 V: a junction conducting forward, one short beep on entry.
    Forward,
    /// Anything else, an open input included.
    Open,
}

/// The diode test's reading of a forward voltage.
pub fn diode(r: &Reading) -> Diode {
    if !r.is_measurement() {
        return Diode::Open;
    }
    match r.value {
        v if v < 0.030 => Diode::Short,
        v if v <= 2.0 => Diode::Forward,
        _ => Diode::Open,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::ConfigKey;
    use crate::core::reading::Status;

    fn reading(value: f64, status: Status) -> Reading {
        Reading { seq: 0, t_ns: 0, aperture_ns: 0, n: 1, cfg: ConfigKey(0), value, status, aux: None, power: None }
    }

    #[test]
    fn the_limits_judge_values_only() {
        let l = Limits { on: true, lo: 2.0, hi: 1.0 };
        assert_eq!(l.judge(&reading(1.5, Status::NONE), 1.5), Some(Verdict::Pass), "limits in either order");
        assert_eq!(l.judge(&reading(0.5, Status::NONE), 0.5), Some(Verdict::Low));
        assert_eq!(l.judge(&reading(9.0, Status::NONE), 9.0), Some(Verdict::High));
        assert_eq!(l.judge(&reading(9.0, Status::OVERLOAD), 9.0), None);
        assert_eq!(Limits { on: false, ..l }.judge(&reading(1.5, Status::NONE), 1.5), None);
    }

    #[test]
    fn continuity_and_diode() {
        assert!(continuity(&reading(3.0, Status::NONE), 10.0));
        assert!(!continuity(&reading(30.0, Status::NONE), 10.0));
        assert!(!continuity(&reading(f64::INFINITY, Status::OVERLOAD), 10.0), "an open input never beeps");
        assert_eq!(diode(&reading(0.01, Status::NONE)), Diode::Short);
        assert_eq!(diode(&reading(0.6, Status::NONE)), Diode::Forward);
        assert_eq!(diode(&reading(2.5, Status::OVERLOAD)), Diode::Open);
    }
}
