// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The beeper: continuity, a diode's short and its forward drop, and a reading outside the limits.
//!
//! It hears every conversion the acquisition takes, not the readings made of them: the sound follows the probes
//! within a conversion (6.25 ms in continuity), whatever the rate and however slowly the screen draws. Its times are
//! the core's own: a beep ends on time when no conversion comes, because the core wakes for it.
//!
//! - **Continuity** sounds from the first conversion at or under the threshold, and holds while the conversions stay
//!   under [`RELEASE`] times it: a contact that wanders about the threshold (a light touch is some ohms) sounds on.
//!   It sounds [`MIN_ON_NS`] at least, so a touch as short as one conversion is heard, and it stops on the second
//!   open conversion in a row ([`HOLD_HALF_PERIODS`]) but no sooner than [`HOLD_MIN_NS`] after the last closed one,
//!   so neither a scratchy contact nor a read the system held up makes it stutter.
//! - **Diode:** within 30 mV of zero (until it leaves 40 mV) the same continuous beep; 30 mV to 2 V (until it leaves
//!   25 mV to 2.05 V) one chirp of [`CHIRP_NS`] once two conversions in a row say so, so a conversion caught while
//!   the probes land on a short or leave it does not chirp.
//! - **Limits:** sounds while the newest reading is outside them.

use crate::settings::Function;

/// The shortest beep.
pub const MIN_ON_NS: u64 = 50_000_000;
/// A closed contact holds the beep for this many half conversion periods past the conversion that found it: one open
/// conversion between two closed ones does not break the beep, two in a row end it -
pub const HOLD_HALF_PERIODS: u64 = 5;
/// - and this long at least: a read the system holds up (2 ms at worst on the meter) does not break it either.
pub const HOLD_MIN_NS: u64 = 10_000_000;
/// A good diode's chirp.
pub const CHIRP_NS: u64 = 100_000_000;
/// The continuity threshold to start with, ohms.
pub const CONT_OHM: f64 = 10.0;
/// A sounding contact holds while under this many times the threshold.
pub const RELEASE: f64 = 2.0;
/// Good conversions in a row before a diode chirps.
const GOOD_IN_A_ROW: u8 = 2;
/// The diode function's short: within 30 mV of zero, until it leaves 40 mV.
const SHORT_V: f64 = 0.030;
const SHORT_HELD_V: f64 = 0.040;
/// A good diode's forward drop: 30 mV to 2 V, until it leaves 25 mV to 2.05 V.
const GOOD_V: (f64, f64) = (0.030, 2.0);
const GOOD_HELD_V: (f64, f64) = (0.025, 2.05);

/// The buzzer, told on or off at each change; it runs on the core's thread, so it must not wait.
pub type Sound = Box<dyn FnMut(bool) + Send>;

/// A conversion as the beeper hears it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub function: Function,
    /// the value in SI units; `None` for an overload or no number
    pub value: Option<f64>,
    /// the conversion period
    pub period_ns: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beeper {
    /// the buzzer as last told
    on: bool,
    /// a closed contact sounds until then
    hold_until: u64,
    /// a good diode's chirp sounds until then
    chirp_until: u64,
    /// a diode's short, with its hysteresis
    short: bool,
    /// good diode conversions in a row
    good: u8,
    /// the diode chirped; again only once it left the good band
    chirped: bool,
    /// the newest reading is outside the limits
    limit: bool,
}

impl Beeper {
    /// The buzzer as last told.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// A conversion the acquisition took at `now`, against the continuity threshold `ohm`; the buzzer's change.
    pub fn conversion(&mut self, h: Heard, ohm: f64, now: u64) -> Option<bool> {
        match h.function {
            Function::Cont => {
                let limit = if now < self.hold_until { ohm * RELEASE } else { ohm };
                if h.value.is_some_and(|v| v <= limit) {
                    self.contact(now, h.period_ns);
                }
            }
            Function::Diode => {
                let near = if self.short { SHORT_HELD_V } else { SHORT_V };
                self.short = h.value.is_some_and(|v| v.abs() < near);
                if self.short {
                    self.contact(now, h.period_ns);
                }
                let (lo, hi) = if self.chirped { GOOD_HELD_V } else { GOOD_V };
                if !self.short && h.value.is_some_and(|v| (lo..hi).contains(&v)) {
                    self.good = self.good.saturating_add(1);
                    if self.good >= GOOD_IN_A_ROW && !self.chirped {
                        self.chirped = true;
                        self.chirp_until = now + CHIRP_NS;
                    }
                } else {
                    self.good = 0;
                    self.chirped = false;
                }
            }
            _ => {}
        }
        self.update(now)
    }

    /// A reading outside the limits (`true`) or not; the buzzer's change.
    pub fn limit(&mut self, outside: bool, now: u64) -> Option<bool> {
        self.limit = outside;
        self.update(now)
    }

    /// The time is `now`: a beep whose time is over ends; the buzzer's change.
    pub fn tick(&mut self, now: u64) -> Option<bool> {
        self.update(now)
    }

    /// When the buzzer goes off by itself, if it is on.
    pub fn due(&self) -> Option<u64> {
        (self.on && !self.limit).then(|| self.hold_until.max(self.chirp_until))
    }

    /// Everything forgotten and the buzzer off: another function, a new configuration; the buzzer's change.
    pub fn silence(&mut self) -> Option<bool> {
        let was = self.on;
        *self = Self::default();
        was.then_some(false)
    }

    /// A closed contact found by a conversion at `now`: the beep starts, at least [`MIN_ON_NS`] long, or holds on.
    fn contact(&mut self, now: u64, period_ns: u64) {
        let hold = now + hold_ns(period_ns);
        self.hold_until = if now < self.hold_until { self.hold_until.max(hold) } else { hold.max(now + MIN_ON_NS) };
    }

    fn update(&mut self, now: u64) -> Option<bool> {
        let want = self.limit || now < self.hold_until || now < self.chirp_until;
        (want != self.on).then(|| {
            self.on = want;
            want
        })
    }
}

/// How long a closed contact holds the beep past its conversion, at a conversion period of `period_ns`.
pub fn hold_ns(period_ns: u64) -> u64 {
    (period_ns * HOLD_HALF_PERIODS / 2).max(HOLD_MIN_NS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;
    /// continuity's conversion period
    const P: u64 = 6_250_000;
    /// the diode's
    const PD: u64 = 50_781_250;

    fn cont(v: Option<f64>) -> Heard {
        Heard { function: Function::Cont, value: v, period_ns: P }
    }

    fn diode(v: Option<f64>) -> Heard {
        Heard { function: Function::Diode, value: v, period_ns: PD }
    }

    /// Feeds conversions `period` apart from `t0`, waking between them when the beeper is due, as the core does; the
    /// times the buzzer changed.
    fn run(b: &mut Beeper, t0: u64, period: u64, values: &[Heard]) -> Vec<(u64, bool)> {
        let mut out = Vec::new();
        for (i, h) in values.iter().enumerate() {
            let t = t0 + i as u64 * period;
            if let Some(on) = b.conversion(*h, CONT_OHM, t) {
                out.push((t, on));
            }
            if let Some(d) = b.due().filter(|&d| d < t + period) {
                let on = b.tick(d).expect("a beep ends when it is due");
                out.push((d, on));
            }
        }
        out
    }

    #[test]
    fn a_contact_sounds_on_its_first_conversion() {
        let mut b = Beeper::default();
        assert_eq!(b.conversion(cont(None), CONT_OHM, 0), None);
        assert_eq!(b.conversion(cont(Some(250.0)), CONT_OHM, P), None);
        assert_eq!(b.conversion(cont(Some(3.1)), CONT_OHM, 2 * P), Some(true));
        assert!(b.is_on());
    }

    #[test]
    fn the_threshold_is_inclusive_and_an_overload_never_sounds() {
        let mut b = Beeper::default();
        assert_eq!(b.conversion(cont(Some(10.0)), 10.0, 0), Some(true));
        let mut b = Beeper::default();
        assert_eq!(b.conversion(cont(Some(10.001)), 10.0, 0), None);
        assert_eq!(b.conversion(cont(None), 10.0, P), None);
        // a short reads a little under zero
        assert_eq!(b.conversion(cont(Some(-0.02)), 10.0, 2 * P), Some(true));
    }

    #[test]
    fn a_contact_about_the_threshold_sounds_on_once_started() {
        let mut b = Beeper::default();
        // a light touch: over the threshold, then under it once, then about it
        let out = run(&mut b, 0, P, &[cont(Some(14.0)), cont(Some(12.0)), cont(Some(9.5)), cont(Some(13.0)),
            cont(Some(19.9)), cont(Some(11.0)), cont(Some(16.0)), cont(Some(19.0)), cont(Some(12.5)), cont(Some(15.0)),
            cont(Some(17.0)), cont(Some(20.5)), cont(Some(25.0)), cont(Some(30.0)), cont(Some(30.0)), cont(Some(30.0))]);
        // on at the first under 10 ohms, on while under 20, off a hold after the last
        assert_eq!(out, vec![(2 * P, true), (10 * P + 5 * P / 2, false)]);
        // before it started, under twice the threshold is not enough
        let mut b = Beeper::default();
        assert_eq!(run(&mut b, 0, P, &[cont(Some(19.0)); 8]), vec![]);
    }

    #[test]
    fn a_touch_of_one_conversion_is_heard_for_the_shortest_beep() {
        let mut b = Beeper::default();
        let out = run(&mut b, 0, P, &[cont(Some(1.0)), cont(None), cont(None), cont(None), cont(None), cont(None),
            cont(None), cont(None), cont(None), cont(None)]);
        assert_eq!(out, vec![(0, true), (MIN_ON_NS, false)]);
    }

    #[test]
    fn a_held_contact_stops_on_its_second_open_conversion() {
        let mut b = Beeper::default();
        let mut v = vec![cont(Some(1.0)); 20];
        v.extend([cont(None); 4]);
        let out = run(&mut b, 0, P, &v);
        // the last closed conversion at 19 P: the beep ends two and a half periods later, after the second open one
        assert_eq!(out, vec![(0, true), (19 * P + 5 * P / 2, false)]);
    }

    #[test]
    fn one_open_conversion_in_a_contact_does_not_break_the_beep() {
        let mut b = Beeper::default();
        let c = cont(Some(1.0));
        let o = cont(Some(5000.0));
        let out = run(&mut b, 0, P, &[c, c, c, c, c, c, c, c, c, c, o, c, o, c, c, o, c, c, c, c, o, o, o, o]);
        assert_eq!(out, vec![(0, true), (19 * P + 5 * P / 2, false)]);
    }

    #[test]
    fn a_contact_read_late_by_less_than_half_a_period_holds_the_beep() {
        let mut b = Beeper::default();
        for i in 0..10 {
            b.conversion(cont(Some(1.0)), CONT_OHM, i * P);
        }
        // one open conversion, and the closed one after it read 0.4 periods late
        let late = 9 * P + 12 * P / 5;
        assert_eq!(b.tick(late - 1), None);
        assert_eq!(b.conversion(cont(Some(1.0)), CONT_OHM, late), None);
        assert!(b.is_on());
    }

    #[test]
    fn at_the_fastest_rate_a_held_up_read_does_not_break_the_beep() {
        // continuity's 1.5625 ms: two and a half periods would be 3.9 ms, less than a read the system holds up
        let p = 1_562_500;
        let mut b = Beeper::default();
        let c = Heard { function: Function::Cont, value: Some(1.0), period_ns: p };
        for i in 0..40 {
            b.conversion(c, CONT_OHM, i * p);
        }
        // the next closed conversion read 3 ms late
        let late = 40 * p + 3 * MS;
        assert_eq!(b.tick(late), None);
        assert_eq!(b.conversion(c, CONT_OHM, late), None);
        // and the probes leave: the beep ends 10 ms after the last closed conversion
        assert_eq!(b.due(), Some(late + HOLD_MIN_NS));
        assert_eq!(b.tick(late + HOLD_MIN_NS), Some(false));
    }

    #[test]
    fn the_core_wakes_when_a_beep_ends() {
        let mut b = Beeper::default();
        assert_eq!(b.due(), None);
        b.conversion(cont(Some(1.0)), CONT_OHM, 7 * MS);
        assert_eq!(b.due(), Some(7 * MS + MIN_ON_NS));
        assert_eq!(b.tick(7 * MS + MIN_ON_NS - 1), None);
        assert_eq!(b.tick(7 * MS + MIN_ON_NS), Some(false));
        assert_eq!(b.due(), None);
    }

    #[test]
    fn a_diode_short_beeps_like_continuity_with_its_hysteresis() {
        let mut b = Beeper::default();
        assert_eq!(b.conversion(diode(Some(0.031)), CONT_OHM, 0), None);
        assert_eq!(b.conversion(diode(Some(-0.0004)), CONT_OHM, PD), Some(true));
        // under 40 mV it stays a short
        assert_eq!(b.conversion(diode(Some(0.035)), CONT_OHM, 2 * PD), None);
        assert!(b.is_on());
        assert_eq!(b.conversion(diode(None), CONT_OHM, 3 * PD), None);
        assert_eq!(b.tick(2 * PD + 5 * PD / 2), Some(false));
        // the continuity threshold does not apply to a diode
        let mut b = Beeper::default();
        assert_eq!(b.conversion(diode(Some(0.6)), 1000.0, 0), None);
        // far from zero the other way is no short
        assert_eq!(b.conversion(diode(Some(-1.2)), CONT_OHM, PD), None);
    }

    #[test]
    fn a_good_diode_chirps_once_on_its_second_good_conversion() {
        let mut b = Beeper::default();
        let g = diode(Some(0.62));
        let out = run(&mut b, 0, PD, &[diode(None), g, g, g, g, g, g, diode(None), g, g, g]);
        // once two in a row were good, for the chirp; again after the probes left and came back
        assert_eq!(out, vec![(2 * PD, true), (2 * PD + CHIRP_NS, false), (9 * PD, true), (9 * PD + CHIRP_NS, false)]);
    }

    #[test]
    fn leaving_a_short_does_not_chirp() {
        let mut b = Beeper::default();
        let s = diode(Some(0.001));
        // the conversion caught while the probes leave the short reads in the good band, once
        let out = run(&mut b, 0, PD, &[s, s, s, diode(Some(0.9)), diode(None), diode(None), diode(None)]);
        assert_eq!(out, vec![(0, true), (2 * PD + 5 * PD / 2, false)]);
    }

    #[test]
    fn a_good_diode_holds_its_chirp_in_the_wider_band() {
        let mut b = Beeper::default();
        let out = run(&mut b, 0, PD, &[diode(Some(1.99)), diode(Some(1.99)), diode(Some(2.04)), diode(Some(1.99))]);
        assert_eq!(out, vec![(PD, true), (PD + CHIRP_NS, false)]);
    }

    #[test]
    fn a_reading_outside_the_limits_sounds_until_one_is_inside() {
        let mut b = Beeper::default();
        assert_eq!(b.limit(true, 0), Some(true));
        assert_eq!(b.due(), None);
        assert_eq!(b.tick(10 * CHIRP_NS), None);
        assert_eq!(b.limit(true, 100 * MS), None);
        assert_eq!(b.limit(false, 200 * MS), Some(false));
    }

    #[test]
    fn the_limits_and_a_contact_share_the_buzzer() {
        let mut b = Beeper::default();
        assert_eq!(b.limit(true, 0), Some(true));
        assert_eq!(b.conversion(cont(Some(1.0)), CONT_OHM, P), None);
        assert_eq!(b.limit(false, 2 * P), None);
        assert_eq!(b.tick(P + MIN_ON_NS), Some(false));
    }

    #[test]
    fn silence_forgets_everything() {
        let mut b = Beeper::default();
        b.conversion(cont(Some(1.0)), CONT_OHM, 0);
        b.limit(true, 0);
        assert_eq!(b.silence(), Some(false));
        assert_eq!(b, Beeper::default());
        assert_eq!(b.silence(), None);
    }

    #[test]
    fn other_functions_never_sound() {
        let mut b = Beeper::default();
        for f in [Function::Dcv, Function::Ohm2, Function::Ohm4, Function::Acv, Function::Freq, Function::Cap] {
            assert_eq!(b.conversion(Heard { function: f, value: Some(0.0), period_ns: P }, CONT_OHM, 0), None, "{f:?}");
        }
    }
}
