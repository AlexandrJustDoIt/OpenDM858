// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Warm-up tracking: watches the temperature of the measurement's front end - the converter chip's own, its die
//! sensor - and says when it has stopped drifting.
//!
//! A bench meter is only in spec once it has warmed up, and a fixed warm-up time is wrong after a restart on a meter
//! that is already warm. The tracker therefore judges the drift itself, as the slope of a least-squares line through
//! the samples of a window: [`WINDOW_S`] while warming - settled once a full one drifts less than
//! [`SETTLE_C_PER_MIN`] - and [`SETTLED_WINDOW_S`] once settled, when the samples come every few minutes - warming
//! again above [`UNSETTLE_C_PER_MIN`]. The thresholds are provisional until a cold start of the unit is logged.
//!
//! Time comes in from the caller as seconds, so the tracker runs the same on the meter, in scripts and in tests; the
//! history can be carried over a restart of the program ([`Warmup::saved`], [`Warmup::restore`]).

use std::collections::VecDeque;

/// The span the drift is judged over while warming, in seconds.
pub const WINDOW_S: f64 = 180.0;
/// The span it is judged over once settled, in seconds: the history kept.
pub const SETTLED_WINDOW_S: f64 = 900.0;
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

/// The temperature history and since when it is settled.
#[derive(Clone, Debug, Default)]
pub struct Warmup {
    /// `(seconds, degrees C)`, oldest first.
    samples: VecDeque<(f64, f64)>,
    /// since when it is settled (the caller's seconds); none while warming
    settled_at: Option<f64>,
}

/// What the samples since it settled must hold before they are judged: three at least, over ten minutes. A function
/// change moves the die's temperature by itself - the AC rows heat the chip by about 1 K within a minute - and a step
/// then flat over that span is under UNSETTLE_C_PER_MIN, where a real drift is not.
const SETTLED_JUDGED_S: f64 = 600.0;
const SETTLED_JUDGED_N: usize = 3;

/// The slope of the least-squares line through `pts`, in degrees C per minute; `None` with fewer than two points or no
/// time between them.
fn slope(pts: &[(f64, f64)]) -> Option<f64> {
    if pts.len() < 2 {
        return None;
    }
    let n = pts.len() as f64;
    let t0 = pts[0].0;
    //? Times are taken relative to the first sample, so hours of uptime do not cost the sums their precision.
    let (st, sc) = pts.iter().fold((0.0, 0.0), |(st, sc), (t, c)| (st + (t - t0), sc + c));
    let (tm, cm) = (st / n, sc / n);
    let (num, den) = pts.iter().fold((0.0, 0.0), |(num, den), (t, c)| {
        let dt = t - t0 - tm;
        (num + dt * (c - cm), den + dt * dt)
    });
    (den > 0.0).then(|| num / den * 60.0)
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
        //? The oldest sample retires only while the rest still spans the settled window, so that window is always
        //? covered.
        while self.samples.len() > 2 && t_s - self.samples[1].0 >= SETTLED_WINDOW_S {
            self.samples.pop_front();
        }
        //? Settling wants a quiet full window; warming again a real drift in what came since it settled - not the
        //? tail of the warm-up still in the longer window.
        self.settled_at = match self.settled_at {
            Some(at) => {
                let since: Vec<(f64, f64)> =
                    self.samples.iter().copied().filter(|&(t, _)| t >= at && t_s - t <= SETTLED_WINDOW_S).collect();
                let judged =
                    since.len() >= SETTLED_JUDGED_N && since[since.len() - 1].0 - since[0].0 >= SETTLED_JUDGED_S;
                match slope(&since) {
                    Some(d) if judged && d.abs() > UNSETTLE_C_PER_MIN => None,
                    _ => Some(at),
                }
            }
            None => self.drift_over(WINDOW_S).filter(|d| d.abs() <= SETTLE_C_PER_MIN).map(|_| t_s),
        };
    }

    /// Forgets the history; the state is [`WarmupState::Unknown`] until the next sample.
    pub fn reset(&mut self) {
        self.samples.clear();
        self.settled_at = None;
    }

    pub fn state(&self) -> WarmupState {
        if self.samples.is_empty() {
            WarmupState::Unknown
        } else if self.settled_at.is_some() {
            WarmupState::Settled
        } else {
            WarmupState::Warming
        }
    }

    /// The history and the verdict, to carry over a restart of the program: since when it is settled (none: warming),
    /// and the samples oldest first.
    pub fn saved(&self) -> (Option<f64>, Vec<(f64, f64)>) {
        (self.settled_at, self.samples.iter().copied().collect())
    }

    /// A history carried over: since when it was settled, and the samples (oldest first, on the clock the next ones
    /// come on). Samples out of order or not finite end it there.
    pub fn restore(&mut self, settled_at: Option<f64>, samples: impl IntoIterator<Item = (f64, f64)>) {
        self.reset();
        for (t, c) in samples {
            if !t.is_finite() || !c.is_finite() || self.samples.back().is_some_and(|&(last, _)| t < last) {
                break;
            }
            self.samples.push_back((t, c));
        }
        self.settled_at = settled_at.filter(|t| t.is_finite() && !self.samples.is_empty());
    }

    /// The temperature to show: the mean of the samples of the last [`SHOW_AVG_S`], so the last digit does not flicker.
    pub fn temperature(&self) -> Option<f64> {
        let &(newest, _) = self.samples.back()?;
        let recent = self.samples.iter().filter(|(t, _)| newest - t <= SHOW_AVG_S);
        let (sum, n) = recent.fold((0.0, 0usize), |(s, n), (_, c)| (s + c, n + 1));
        Some(sum / n as f64)
    }

    /// The drift to show, in degrees C per minute: over the last [`WINDOW_S`] once the history covers it, else over
    /// the whole history; `None` with fewer than two samples or no time between them.
    pub fn drift_c_per_min(&self) -> Option<f64> {
        self.drift_over(WINDOW_S).or_else(|| slope(&self.samples.iter().copied().collect::<Vec<_>>()))
    }

    /// The drift over the last `w` seconds - the samples from the newest one at least `w` older than the newest on;
    /// `None` while the history is shorter than `w`.
    fn drift_over(&self, w: f64) -> Option<f64> {
        let &(newest, _) = self.samples.back()?;
        let from = self.samples.iter().rposition(|&(t, _)| newest - t >= w)?;
        slope(&self.samples.iter().skip(from).copied().collect::<Vec<_>>())
    }

    /// When the newest sample was taken, on the caller's clock.
    pub fn newest_s(&self) -> Option<f64> {
        self.samples.back().map(|&(t, _)| t)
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
        feed(&mut w, 0.0, WINDOW_S - 5.0, 5.0, |_| 40.0);
        assert_eq!(w.state(), WarmupState::Warming);
        feed(&mut w, WINDOW_S, WINDOW_S, 5.0, |_| 40.0);
        assert_eq!(w.state(), WarmupState::Settled);
    }

    #[test]
    fn the_plateau_after_a_warm_up_settles() {
        let mut w = Warmup::new();
        // a ramp to 40 C over 15 minutes, then flat
        let temp = |t: f64| if t < 900.0 { 25.0 + t / 60.0 } else { 40.0 };
        feed(&mut w, 0.0, 900.0, 5.0, temp);
        assert_eq!(w.state(), WarmupState::Warming);
        // a minute and a half into the plateau the window still holds the end of the ramp
        feed(&mut w, 905.0, 990.0, 5.0, temp);
        assert_eq!(w.state(), WarmupState::Warming);
        // a whole window of plateau
        feed(&mut w, 995.0, 900.0 + WINDOW_S, 5.0, temp);
        assert_eq!(w.state(), WarmupState::Settled);
        assert_eq!(w.temperature(), Some(40.0));
    }

    /// A fast warm-up - 8 K with a time constant of 8 minutes, sampled every 15 s, every 5 minutes once settled as
    /// the meter does - settles, and the warm-up's tail, still rising a little, does not undo it.
    #[test]
    fn the_tail_of_a_warm_up_does_not_undo_settling() {
        let mut w = Warmup::new();
        let temp = |t: f64| 40.0 - 8.0 * (-t / 480.0).exp();
        let mut t = 0.0;
        while w.state() != WarmupState::Settled {
            w.push(t, temp(t));
            t += 15.0;
            assert!(t < 3600.0, "settles within an hour");
        }
        // the drift where it settled: under the threshold over the last window
        assert!(temp(t) - temp(t - WINDOW_S) < SETTLE_C_PER_MIN * WINDOW_S / 60.0 + 0.01);
        for _ in 0..12 {
            t += 300.0;
            w.push(t, temp(t));
            assert_eq!(w.state(), WarmupState::Settled, "at {t} s");
        }
    }

    /// Settled, the samples come every 5 minutes: a function's own heating of the chip - a 1 K step - leaves it
    /// settled; a drift that goes on does not.
    #[test]
    fn a_step_leaves_it_settled_and_a_drift_does_not() {
        let mut w = Warmup::new();
        feed(&mut w, 0.0, WINDOW_S, 15.0, |_| 40.0);
        assert_eq!(w.state(), WarmupState::Settled);
        let mut t = WINDOW_S;
        for k in 1..=6 {
            t += 300.0;
            w.push(t, if k >= 2 { 41.0 } else { 40.0 });
            assert_eq!(w.state(), WarmupState::Settled, "a step at 10 min, then flat: {k}");
        }
        for k in 1..=4 {
            t += 300.0;
            w.push(t, 41.0 + 0.3 * 5.0 * f64::from(k));
            if k >= 3 {
                assert_eq!(w.state(), WarmupState::Warming, "0.3 C a minute for {} min", 5 * k);
            }
        }
    }

    /// The history goes over a restart of the program: the state, the temperature, and the next sample judged with
    /// it; samples out of order end it.
    #[test]
    fn the_history_carries_over_a_restart() {
        let mut w = Warmup::new();
        feed(&mut w, 0.0, 400.0, 5.0, |_| 40.0);
        assert_eq!(w.state(), WarmupState::Settled);
        let (at, samples) = w.saved();
        let mut back = Warmup::new();
        back.restore(at, samples.clone());
        assert_eq!((back.state(), back.temperature()), (WarmupState::Settled, Some(40.0)));
        back.push(700.0, 40.02);
        assert_eq!(back.state(), WarmupState::Settled);
        let mut broken = Warmup::new();
        broken.restore(None, [(10.0, 30.0), (5.0, 31.0), (20.0, 32.0)]);
        assert_eq!((broken.state(), broken.span_s()), (WarmupState::Warming, 0.0));
        broken.restore(Some(1.0), []);
        assert_eq!(broken.state(), WarmupState::Unknown, "nothing to be settled on");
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
