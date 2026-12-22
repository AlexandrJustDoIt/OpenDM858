// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! How often the read-out's digits change: at most every [`REFRESH`], so the readings of a fast rate do not flicker
//! past the eye. The digits show readings as measured - averaging is the core's filter, and the trend and the
//! statistics take every reading.

use std::time::{Duration, Instant};

/// The shortest time between two changes of the digits.
pub const REFRESH: Duration = Duration::from_millis(100);

/// Which reading the digits show, and since when.
#[derive(Clone, Debug, Default)]
pub struct Throttle {
    shown: Option<(u64, Instant)>,
}

impl Throttle {
    /// Forgets the reading on show: the next one shows at once.
    pub fn reset(&mut self) {
        self.shown = None;
    }

    /// Whether the newest reading, number `seq`, goes on the digits at `now`: when it is not the one on show and the
    /// refresh period has passed. Asked every frame, so the newest reading shows within a period even when no other
    /// follows it.
    pub fn take(&mut self, seq: u64, now: Instant) -> bool {
        match self.shown {
            Some((s, _)) if s == seq => false,
            Some((_, at)) if now.saturating_duration_since(at) < REFRESH => false,
            _ => {
                self.shown = Some((seq, now));
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digits_change_at_most_every_refresh_period() {
        let t0 = Instant::now();
        let ms = |m: u64| t0 + Duration::from_millis(m);
        let mut t = Throttle::default();
        assert!(t.take(1, ms(0)));
        assert!(!t.take(1, ms(500)), "the same reading again");
        assert!(!t.take(2, ms(25)) && !t.take(3, ms(50)), "readings of a fast rate wait");
        assert!(t.take(4, ms(100)), "the newest, a period on");
        // the last reading before a hold shows within a period, with nothing after it
        assert!(!t.take(5, ms(125)));
        assert!(t.take(5, ms(200)));
        t.reset();
        assert!(t.take(5, ms(201)), "after a reset at once");
    }
}
