// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rigol's limit on a large current (the DM858's user guide): over 7 A - DC, or an AC current's RMS - for 30 s at a
//! time, then 30 s without. The meter cannot switch the current off: it counts the time and says so.

use std::time::{Duration, Instant};

/// Over this the time counts, until the current is under the second: a reading's scatter does not switch the warning.
const OVER_A: f64 = 7.0;
const UNDER_A: f64 = 6.9;
const AT_A_TIME: Duration = Duration::from_secs(30);

/// The time over 7 A: up while the current is over it, back down while it is not.
#[derive(Clone, Copy, Debug, Default)]
pub struct LargeCurrent {
    over: bool,
    spent: Duration,
    at: Option<Instant>,
}

impl LargeCurrent {
    /// The current that flows at `now`; none where the function reads none.
    pub fn tick(&mut self, amps: Option<f64>, now: Instant) {
        let dt = self.at.replace(now).map_or(Duration::ZERO, |t| now.duration_since(t));
        self.spent = if self.over { (self.spent + dt).min(AT_A_TIME) } else { self.spent.saturating_sub(dt) };
        let a = amps.map_or(0.0, f64::abs);
        self.over = if self.over { a >= UNDER_A } else { a > OVER_A };
    }

    /// What the reading's card says while the current is over 7 A.
    pub fn warning(&self) -> Option<String> {
        let left = (AT_A_TIME - self.spent).as_millis().div_ceil(1000);
        self.over.then(|| match left {
            0 => "Over 7 A: switch off now".to_string(),
            s => format!("Over 7 A: switch off in {s} s"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 30 s over 7 A, counted down; under it the time comes back as fast as it went, so a pause of 10 s gives 10 s.
    #[test]
    fn the_time_over_seven_amps_runs_out_and_comes_back() {
        let t0 = Instant::now();
        let mut c = LargeCurrent::default();
        let mut s = 0.0;
        let mut run = |c: &mut LargeCurrent, amps: Option<f64>, seconds: u32| {
            for _ in 0..seconds * 10 {
                s += 0.1;
                c.tick(amps, t0 + Duration::from_secs_f64(s));
            }
            c.warning()
        };
        assert_eq!(run(&mut c, Some(7.0), 60), None, "7 A may flow for good");
        assert_eq!(run(&mut c, None, 60), None);
        assert_eq!(run(&mut c, Some(-8.0), 1).as_deref(), Some("Over 7 A: switch off in 30 s"), "either way round");
        assert_eq!(run(&mut c, Some(6.95), 9).as_deref(), Some("Over 7 A: switch off in 21 s"), "not yet under it");
        assert_eq!(run(&mut c, Some(9.0), 40).as_deref(), Some("Over 7 A: switch off now"));
        assert_eq!(run(&mut c, Some(1.0), 10), None);
        assert_eq!(run(&mut c, Some(9.0), 1).as_deref(), Some("Over 7 A: switch off in 10 s"));
        assert_eq!(run(&mut c, Some(0.0), 60), None);
        assert_eq!(run(&mut c, Some(9.0), 1).as_deref(), Some("Over 7 A: switch off in 30 s"), "all of it back");
    }
}
