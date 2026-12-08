// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The time the meter runs on: the system clock, or a simulated one for the test scripts.
//!
//! The display smoothing and the trend work in milliseconds. On the system clock a script's result would depend on how
//! fast the machine runs it; on the simulated clock every measurement takes the same fixed step, and every run gives
//! the same readings and the same pictures.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub enum Clock {
    /// The system's monotonic clock: the running meter and the REPL.
    System,
    /// Time that moves by `step` at each measurement ([`Clock::tick`]): the test scripts.
    Sim { start: Instant, elapsed: Duration, step: Duration },
}

impl Clock {
    /// A simulated clock that starts now and moves by `step` at each measurement.
    pub fn sim(step: Duration) -> Self {
        Clock::Sim { start: Instant::now(), elapsed: Duration::ZERO, step }
    }

    pub fn now(&self) -> Instant {
        match self {
            Clock::System => Instant::now(),
            Clock::Sim { start, elapsed, .. } => *start + *elapsed,
        }
    }

    /// One measurement's time: a simulated clock moves forward by its step; the system clock moves by itself.
    pub fn tick(&mut self) {
        if let Clock::Sim { elapsed, step, .. } = self {
            *elapsed += *step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_simulated_clock_moves_one_step_per_tick() {
        let mut c = Clock::sim(Duration::from_millis(100));
        let t0 = c.now();
        assert_eq!(c.now(), t0);
        c.tick();
        c.tick();
        assert_eq!(c.now().duration_since(t0), Duration::from_millis(200));
    }
}
