// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Warm-up tracking: watches the instrument's internal temperature and says when it has stopped drifting.
//!
//! A bench meter is only in spec once it has warmed up, and a fixed warm-up time is wrong after a restart on a meter that is already warm.
//! The tracker therefore judges the drift itself, as the slope of a least-squares line through the last [`WINDOW_S`] of samples.
//! It reports settled once that window is full and the slope is below [`SETTLE_C_PER_MIN`], and warming again only above [`UNSETTLE_C_PER_MIN`].
//! The thresholds are provisional until a cold start of the unit is logged against the drift of a reading.
//!
//! Time comes in from the caller as seconds, so the tracker runs the same on the meter, in scripts and in tests.

use std::collections::VecDeque;

/// The span of history the drift is judged over, in seconds.
pub const WINDOW_S: f64 = 600.0;
/// Drift below this, over a full window, counts as settled (degrees C per minute).
pub const SETTLE_C_PER_MIN: f64 = 0.05;
/// Once settled, drift above this counts as warming again (degrees C per minute).
pub const UNSETTLE_C_PER_MIN: f64 = 0.15;
/// The span the shown temperature is averaged over, in seconds.
pub const SHOW_AVG_S: f64 = 30.0;

/// What the tracker concludes from the temperature history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WarmupState {
    /// No temperature sample yet.
    Unknown,
    /// Still drifting, or not enough history yet to tell that it is not.
    Warming,
    /// The drift over a full window is below the settle threshold.
    Settled,
}

impl WarmupState {
    /// The word scripts and logs use: `unknown`, `warming` or `settled`.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Warming => "warming",
            Self::Settled => "settled",
        }
    }
}

/// The temperature history and the settled latch.
#[derive(Clone, Debug, Default)]
pub struct Warmup {
    /// `(seconds, degrees C)`, oldest first.
    samples: VecDeque<(f64, f64)>,
    settled: bool,
}

impl Warmup {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a sample taken at `t_s` seconds on the caller's monotonic clock.
    /// A sample older than the newest one means that clock restarted, and the history starts over.
    /// Non-finite values are ignored.
    pub fn push(&mut self, t_s: f64, celsius: f64) {
        if !t_s.is_finite() || !celsius.is_finite() {
            return;
        }
        if self.samples.back().is_some_and(|&(t, _)| t_s < t) {
            self.reset();
        }
        self.samples.push_back((t_s, celsius));
        //? The oldest sample retires only while the rest still spans the window, so a full window always covers at least WINDOW_S.
        while self.samples.len() > 2 && t_s - self.samples[1].0 >= WINDOW_S {
            self.samples.pop_front();
        }
        let drift = self.drift_c_per_min().map(f64::abs);
        //? The two thresholds are a hysteresis: a load step on the SoC nudges the slope, and the indicator should not flicker with it.
        self.settled = match drift {
            Some(d) if self.settled => d <= UNSETTLE_C_PER_MIN,
            Some(d) => self.window_full() && d <= SETTLE_C_PER_MIN,
            None => false,
        };
    }

    /// Forgets the history; the state is [`WarmupState::Unknown`] until the next sample.
    pub fn reset(&mut self) {
        self.samples.clear();
        self.settled = false;
    }

    pub fn state(&self) -> WarmupState {
        if self.samples.is_empty() {
            WarmupState::Unknown
        } else if self.settled {
            WarmupState::Settled
        } else {
            WarmupState::Warming
        }
    }

    /// The temperature to show: the mean of the samples of the last [`SHOW_AVG_S`], so the last digit does not flicker.
    pub fn temperature(&self) -> Option<f64> {
        let &(newest, _) = self.samples.back()?;
        let recent = self.samples.iter().filter(|(t, _)| newest - t <= SHOW_AVG_S);
        let (sum, n) = recent.fold((0.0, 0usize), |(s, n), (_, c)| (s + c, n + 1));
        Some(sum / n as f64)
    }

    /// The slope of the least-squares line through the history, in degrees C per minute.
    /// `None` with fewer than two samples or no time between them.
    pub fn drift_c_per_min(&self) -> Option<f64> {
        if self.samples.len() < 2 {
            return None;
        }
        let n = self.samples.len() as f64;
        let t0 = self.samples[0].0;
        //? Times are taken relative to the first sample, so hours of uptime do not cost the sums their precision.
        let (st, sc) = self.samples.iter().fold((0.0, 0.0), |(st, sc), (t, c)| (st + (t - t0), sc + c));
        let (tm, cm) = (st / n, sc / n);
        let (num, den) = self.samples.iter().fold((0.0, 0.0), |(num, den), (t, c)| {
            let dt = t - t0 - tm;
            (num + dt * (c - cm), den + dt * dt)
        });
        if den <= 0.0 {
            return None;
        }
        Some(num / den * 60.0)
    }

    /// The time the history covers, in seconds.
    pub fn span_s(&self) -> f64 {
        match (self.samples.front(), self.samples.back()) {
            (Some(a), Some(b)) => b.0 - a.0,
            _ => 0.0,
        }
    }

    /// The history covers a whole [`WINDOW_S`], so the drift can be judged.
    pub fn window_full(&self) -> bool {
        self.span_s() >= WINDOW_S
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples every `step` seconds from `from` up to and including `to`, the temperature given by `f(t)`.
    fn feed(w: &mut Warmup, from: f64, to: f64, step: f64, f: impl Fn(f64) -> f64) {
        let mut t = from;
        while t <= to + 1e-9 {
            w.push(t, f(t));
            t += step;
        }
    }

    #[test]
    fn without_samples_nothing_is_known() {
        let w = Warmup::new();
        assert_eq!(w.state(), WarmupState::Unknown);
        assert_eq!(w.temperature(), None);
        assert_eq!(w.drift_c_per_min(), None);
    }

    #[test]
    fn a_rising_temperature_is_warming_and_its_drift_is_measured() {
        let mut w = Warmup::new();
        // 0.5 C per minute for 20 minutes
        feed(&mut w, 0.0, 1200.0, 5.0, |t| 25.0 + t / 120.0);
        assert_eq!(w.state(), WarmupState::Warming);
        assert!((w.drift_c_per_min().unwrap() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_flat_temperature_settles_only_once_the_window_is_full() {
        let mut w = Warmup::new();
        feed(&mut w, 0.0, 300.0, 5.0, |_| 40.0);
        assert_eq!(w.state(), WarmupState::Warming);
        feed(&mut w, 305.0, WINDOW_S, 5.0, |_| 40.0);
        assert_eq!(w.state(), WarmupState::Settled);
    }

    #[test]
    fn the_plateau_after_a_warm_up_settles() {
        let mut w = Warmup::new();
        // a ramp to 40 C over 15 minutes, then flat
        let temp = |t: f64| if t < 900.0 { 25.0 + t / 60.0 } else { 40.0 };
        feed(&mut w, 0.0, 900.0, 5.0, temp);
        assert_eq!(w.state(), WarmupState::Warming);
        // five minutes into the plateau the window still holds the end of the ramp
        feed(&mut w, 905.0, 1200.0, 5.0, temp);
        assert_eq!(w.state(), WarmupState::Warming);
        // a whole window of plateau
        feed(&mut w, 1205.0, 1500.0, 5.0, temp);
        assert_eq!(w.state(), WarmupState::Settled);
        assert_eq!(w.temperature(), Some(40.0));
    }

    #[test]
    fn quantization_noise_does_not_keep_it_warming() {
        let mut w = Warmup::new();
        // the sensor's steps: alternating 0.1 C around a flat temperature
        feed(&mut w, 0.0, 700.0, 5.0, |t| if (t / 5.0) as i64 % 2 == 0 { 40.0 } else { 40.1 });
        assert_eq!(w.state(), WarmupState::Settled);
    }

    #[test]
    fn settled_holds_through_a_small_drift_and_ends_on_a_real_one() {
        let mut w = Warmup::new();
        feed(&mut w, 0.0, 700.0, 5.0, |_| 40.0);
        assert_eq!(w.state(), WarmupState::Settled);
        // 0.1 C per minute: above the settle threshold, below the one that ends it
        feed(&mut w, 705.0, 1400.0, 5.0, |t| 40.0 + (t - 700.0) / 600.0);
        assert_eq!(w.state(), WarmupState::Settled);
        // 0.3 C per minute: warming again
        feed(&mut w, 1405.0, 2100.0, 5.0, |t| 41.1667 + (t - 1400.0) / 200.0);
        assert_eq!(w.state(), WarmupState::Warming);
    }

    #[test]
    fn a_clock_that_goes_back_starts_the_history_over() {
        let mut w = Warmup::new();
        feed(&mut w, 0.0, 700.0, 5.0, |_| 40.0);
        assert_eq!(w.state(), WarmupState::Settled);
        w.push(10.0, 30.0);
        assert_eq!(w.state(), WarmupState::Warming);
        assert_eq!(w.span_s(), 0.0);
        assert_eq!(w.temperature(), Some(30.0));
    }

    #[test]
    fn the_shown_temperature_is_the_mean_of_the_last_half_minute() {
        let mut w = Warmup::new();
        w.push(0.0, 30.0);
        w.push(40.0, 40.0);
        w.push(50.0, 41.0);
        w.push(60.0, 42.0);
        // 30 C is 60 s old and drops out of the mean
        assert_eq!(w.temperature(), Some(41.0));
    }

    #[test]
    fn non_finite_samples_are_ignored() {
        let mut w = Warmup::new();
        w.push(0.0, f64::NAN);
        w.push(f64::INFINITY, 40.0);
        assert_eq!(w.state(), WarmupState::Unknown);
    }
}
