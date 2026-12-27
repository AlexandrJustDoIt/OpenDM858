// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! AC volts: what the input's DC adds to an RMS result while it drains.
//!
//! A capacitor keeps the DC under the signal off AD2. A step of that DC, or an overload that charged the capacitor,
//! drains over a second or so, and the HY3131's high-pass filter lets part of it through: it takes the low-pass mean
//! of the result before off AD2's samples, and what drained since that mean's time stays in the mean square. The means
//! come with the results, so that part can be computed and taken off (docs/dm858-hy3131.md, The filters of the RMS
//! converter).

/// The RMS root of a signal at full scale, about, on every range (on 750 V: of 1000 V).
const FULL: f64 = 125_000.0;

/// The low-pass means of the newest results, the newest first, and when that one came.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drain {
    means: [f64; 5],
    known: usize,
    at: u64,
}

impl Drain {
    /// Takes the result that came `at` ns, its root and its low-pass mean (counts), one every `period` ns: the root of
    /// the signal alone, and whether it makes a reading. It needs five results in a row.
    pub fn take(&mut self, root: f64, mean: f64, at: u64, period: u64) -> (f64, bool) {
        if at > self.at + period * 3 / 2 {
            self.known = 0;
        }
        self.at = at;
        self.means.rotate_right(1);
        self.means[0] = mean;
        self.known = (self.known + 1).min(self.means.len());
        if self.known < self.means.len() {
            return (root, false);
        }
        // Both filters average over a period four times over (a sinc^4). So a mean is that of the input two periods
        // back, and a mean square holds the last four periods at 1, 11, 11 and 1 parts of 24. How far the input lay
        // in each, the newest first, from the mean taken off it - the steps between the means, for a smooth drain:
        let [l0, l1, l2, l3, l4] = self.means;
        let (s0, s1, s2, s3) = (l0 - l1, l1 - l2, l2 - l3, l3 - l4);
        let left = [2.5 * s0, 1.5 * s0 + s1, 0.5 * s0 + s1 + s2, 0.5 * s1 + s2 + s3].map(|d| d * d);
        let drained = (left[0] + 11.0 * left[1] + 11.0 * left[2] + left[3]) / 24.0;
        let signal = (root * root - drained).max(0.0).sqrt();
        // How far off that may be: a fifth of the part, more where the steps are not smooth, and the beat of the signal
        // with the steps themselves. The mean taken off moves once a period, and the third harmonic of that lies at
        // 56 Hz with sqrt(2) / 3 pi of a step. No reading where this makes more than the data sheet's 0.2 % of reading
        // + 0.1 % of range
        let [r0, r1, r2] = [s0 - s1, s1 - s2, s2 - s3].map(|d| d * d);
        let rough = (11.0 * (r0 + r1) + r2) / 24.0;
        let beat = 0.15 * signal * s1.abs().max(s2.abs());
        let off = (signal * signal + 0.2 * drained + rough + beat).sqrt() - signal;
        (signal, off <= 0.002 * signal + 0.001 * FULL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{SQRT_2, TAU};

    const PERIOD: u64 = 53_333_333;
    /// A period in s, and the samples the model takes in it.
    const T: f64 = 1.0 / 18.75;
    const SAMPLES: usize = 96;

    /// Four averages over a period, one after the other, from nothing before the start.
    fn filter(mut x: Vec<f64>) -> Vec<f64> {
        for _ in 0..4 {
            let mut sum = 0.0;
            x = (0..x.len())
                .map(|i| {
                    sum += x[i] - if i >= SAMPLES { x[i - SAMPLES] } else { 0.0 };
                    sum / SAMPLES as f64
                })
                .collect();
        }
        x
    }

    /// The HY3131's first `n` results over `input` (counts, a function of the time in s): root and mean of each.
    fn results(input: impl Fn(f64) -> f64, n: usize) -> Vec<(f64, f64)> {
        let x: Vec<f64> = (0..n * SAMPLES).map(|i| input((i as f64 + 0.5) * T / SAMPLES as f64)).collect();
        let at_the_ends = |x: Vec<f64>| x.into_iter().skip(SAMPLES - 1).step_by(SAMPLES).collect::<Vec<f64>>();
        let means = at_the_ends(filter(x.clone()));
        let taken = |i: usize| (i / SAMPLES).checked_sub(1).map_or(0.0, |k| means[k]);
        let squares = at_the_ends(filter(x.iter().enumerate().map(|(i, x)| (x - taken(i)).powi(2)).collect()));
        squares.iter().zip(&means).map(|(q, m)| (q.max(0.0).sqrt(), m.round())).collect()
    }

    /// What `Drain` makes of them: the roots, and whether each makes a reading.
    fn taken(results: &[(f64, f64)]) -> Vec<(f64, bool)> {
        let mut d = Drain::default();
        (1..).zip(results).map(|(i, &(root, mean))| d.take(root, mean, i * PERIOD, PERIOD)).collect()
    }

    fn sine(hz: f64, rms: f64) -> impl Fn(f64) -> f64 {
        sine_from(0.7, hz, rms)
    }

    fn sine_from(phase: f64, hz: f64, rms: f64) -> impl Fn(f64) -> f64 {
        move |t| rms * SQRT_2 * (TAU * hz * t + phase).sin()
    }

    /// The data sheet's tolerance on a signal of `rms` counts.
    fn tolerance(rms: f64) -> f64 {
        0.002 * rms + 0.001 * FULL
    }

    /// The model against the chip, measured with a generator: how far the means move and the root, of the signal's
    /// (the coupling capacitor, not in the model, takes 1 to 2 % at 4 Hz).
    #[test]
    fn the_model_filters_as_the_chip_does() {
        for (hz, moves, root) in [(4.3, 0.693, 1.561), (7.3, 0.346, 0.760), (9.1, 0.186, 0.975), (11.3, 0.063, 1.027)] {
            let r = results(sine(hz, 1e5), 200);
            let mean = |f: &dyn Fn(&(f64, f64)) -> f64| r[8..].iter().map(f).sum::<f64>() / (r.len() - 8) as f64 / 1e5;
            let (m, q) = (mean(&|x| x.0), mean(&|x| x.1 * x.1 / 1e5).sqrt());
            assert!((q - moves).abs() < 0.015 && (m - root).abs() < 0.05 * root, "{hz} Hz: {q:.4}, {m:.4}");
        }
    }

    #[test]
    fn a_steady_signal_reads_as_it_is() {
        for hz in [20.0, 25.0, 45.0, 50.0, 60.0, 1000.0] {
            for (rms, dc) in [(FULL, 0.0), (FULL, 80_000.0), (0.05 * FULL, -3_000.0)] {
                let signal = sine(hz, rms);
                let r = taken(&results(|t| dc + signal(t), 40));
                assert!(r[..4].iter().all(|x| !x.1), "five results first");
                // (the start's own step is in the first of them)
                for (i, (root, good)) in r.iter().enumerate().skip(8) {
                    assert!(*good && (root - rms).abs() < tolerance(rms), "{hz} Hz, {rms} on {dc}, {i}: {root}");
                }
            }
        }
    }

    #[test]
    fn a_drain_is_taken_off_and_too_much_of_it_is_no_reading() {
        // what an overload leaves, twice the signal, gone with 0.35 s; and a DC five times the signal. 57 Hz beats with
        // the steps of the mean, so from every phase
        for (rms, dc) in [(FULL, 2.0 * FULL), (0.5 * FULL, 2.0 * FULL), (0.1 * FULL, 0.5 * FULL)] {
            for phase in 0..8 {
                let signal = sine_from(f64::from(phase) * TAU / 8.0, 57.0, rms);
                let raw = results(|t| signal(t) + dc * (-t / 0.35).exp(), 60);
                let r = taken(&raw);
                let first = r.iter().position(|x| x.1).unwrap();
                assert!((8..30).contains(&first), "{rms} on {dc}, phase {phase}, the first reading: {first}");
                for (i, (root, _)) in r.iter().enumerate().filter(|(_, x)| x.1) {
                    let raw = raw[i].0;
                    assert!(
                        (root - rms).abs() < tolerance(rms),
                        "{rms} on {dc}, phase {phase}, {i}: {root}, raw {raw}"
                    );
                }
                assert!(r[45..].iter().all(|x| x.1));
            }
        }
    }

    #[test]
    fn a_step_of_the_dc_makes_no_wrong_reading() {
        // at every place in a result's time; that result itself may hold a little of it, as of any change
        for part in 0..10 {
            let (at, signal) = ((12.0 + f64::from(part) / 10.0) * T, sine(57.0, 0.1 * FULL));
            let input = |t: f64| signal(t) + if t < at { 0.0 } else { 0.5 * FULL * (-(t - at) / 0.35).exp() };
            let r = taken(&results(input, 60));
            assert!(r[11].1 && r[13..18].iter().all(|x| !x.1), "part {part}: {r:?}");
            for (i, (root, _)) in r.iter().enumerate().skip(13).filter(|(_, x)| x.1) {
                assert!((root - 0.1 * FULL).abs() < tolerance(0.1 * FULL), "part {part}, {i}: {root}");
            }
        }
    }

    #[test]
    fn a_result_not_seen_starts_it_over() {
        let mut d = Drain::default();
        let good: Vec<(u64, bool)> =
            (1..=20).filter(|i| *i != 10).map(|i| (i, d.take(50_000.0, 0.0, i * PERIOD, PERIOD).1)).collect();
        let none: Vec<u64> = good.iter().filter(|(_, g)| !g).map(|(i, _)| *i).collect();
        assert_eq!(none, [1, 2, 3, 4, 11, 12, 13, 14]);
    }
}
