// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! One measurement per frame: the reading, the 2ND reading, the trend and what follows from a reading.

use opendm858_dmm::{Function, Range, Rate};

use super::App;

impl App {
    /// One frame without the trend interval gate (the `frames` script command): every frame becomes
    /// a trend sample, so scripts and demos fill the trend without waiting out wall time.
    pub fn measure_unclocked(&mut self) {
        self.trend_last_push = None;
        self.measure();
    }

    /// One measurement of each active meter, as one frame of the stock app.
    pub fn measure(&mut self) {
        self.frames += 1;
        self.clock.tick();
        self.sample_internal_temp();
        match self.meter.measure(&mut self.front) {
            // a phased read has not produced a reading yet - the screen keeps the last one
            Ok(None) => {}
            Ok(Some(r)) => {
                // SCPI reads the raw readings; continuity sees every raw sample before the display smoothing
                // below, which must not delay or swallow a quick touch of the probes
                self.log_raw(r);
                let now_c = self.clock.now();
                if r.function == Function::Cont {
                    self.cont_sample(r.raw, r.overload, now_c);
                }
                let interval_ms = if self.trend_ms > 0 {
                    self.trend_ms
                } else {
                    match self.meter.settings().rate {
                        Rate::Slow => 800u64,
                        Rate::Medium => 400u64,
                        Rate::Fast => 200u64,
                    }
                };
                // Display smoothing: an EMA per rate plus a move throttle, so "Slow" behaves
                // like a bench meter instead of a nervous 20 Hz readout. Overload always shows
                // immediately; the trend and statistics above keep the raw sample.
                let mut r = r;
                let r_range = r.range;
                let r_overload = r.overload;
                let mut show = true;
                if !cfg!(test) && !r.overload {
                    let cont = self.meter.settings().function == Function::Cont;
                    let (alpha, min_ms) = if cont {
                        // continuity is the buzzer mode: its raw noise at a short is +-0.3 Ohm
                        // (probe thermal EMF), so it smooths hard whatever the rate says
                        (0.05f64, 200u64)
                    } else {
                        match self.meter.settings().rate {
                            Rate::Slow => (0.12f64, 400u64),
                            Rate::Medium => (0.3, 200),
                            Rate::Fast => (1.0, 0),
                        }
                    };
                    let e0 = self.disp_ema.unwrap_or(r.value);
                    // An input step (probe contact, a new resistor) must show at once - the
                    // averaging is for noise, not for hiding a changed value. The step
                    // threshold is 5% of the shown value but at least 0.2% of the range: near
                    // zero (the continuity buzzer!) a purely relative threshold fires on every
                    // noise blip and the filter never smooths at all.
                    let fs = opendm858_hal::dm858::range::full_scale(
                        r.function.wire(),
                        match r.range {
                            Range::Index(i) => i as i8,
                            _ => 0,
                        },
                    );
                    // the continuity input noise is +-0.5 Ohm - below its step floor, so no
                    // noise blip is ever taken for a changed value
                    let floor = if cont { 1.5 } else { fs * 0.002 };
                    let step = (r.value - e0).abs() > (e0.abs() * 0.05).max(floor);
                    let e = e0 + if step { 1.0 } else { alpha } * (r.value - e0);
                    self.disp_ema = Some(e);
                    // Resistance cannot be negative: the decode extrapolates below zero on
                    // probe-contact transients (a -6.2 Ohm spike) and that poisoned MIN/MAX.
                    // REL and the other calculations keep their sign.
                    let ohm = r.calculation.is_none()
                        && matches!(
                            r.function,
                            Function::Ohm2 | Function::Ohm4 | Function::Cont
                        );
                    r.value = if ohm && e < 0.0 { 0.0 } else { e };
                    // A deadband of one count of the 5.5-digit resolution: the slow wander
                    // of a low-ohm measurement (thermal EMFs at the probes - the raw noise
                    // here is +-2 mOhm with a +-3 mOhm drift on a 1 Ohm resistor) does not
                    // nudge the visible digits on every sample; a one-count change passes.
                    let lsb = fs / 50_000.0;
                    if !step {
                        if let Some(prev) = self.last.as_ref() {
                            if (e - prev.value).abs() < lsb {
                                show = false;
                            }
                        }
                    }
                    let now = self.clock.now();
                    if step {
                        self.disp_at = Some(now);
                    } else if let Some(t) = self.disp_at {
                        if now.duration_since(t).as_millis() as u64 >= min_ms {
                            self.disp_at = Some(now);
                        } else {
                            show = false;
                        }
                    } else {
                        self.disp_at = Some(now);
                    }
                }
                // a quick touch keeps its reading on screen while its beep holds, not the OL of the probes apart
                if r.function == Function::Cont && r_overload && self.cont_holding(now_c) {
                    show = false;
                }
                if show {
                    self.last = Some(r);
                }
                // the trend draws what the digits show (the smoothed value), not the raw
                // samples - a noisy chart under a frozen number was confusing. On an open
                // circuit the chart freezes (after the debounce, so a contact blip does not
                // stop it) and resumes with the input.
                let now = self.clock.now();
                let was_hold = self.trend_hold;
                if r_overload {
                    self.ol_frames = self.ol_frames.saturating_add(1);
                    if self.ol_frames >= 3 {
                        self.trend_hold = true;
                    }
                    // an open circuit eats the transition samples: the garbage that leads
                    // into the OL must never reach the chart
                    self.trend_pending.clear();
                    // keep extending the settle window so the first real value after
                    // reconnect gets a full 1 s to settle (no garbage on the chart/min/max)
                    self.trend_block_until = Some(now + std::time::Duration::from_secs(1));
                } else {
                    self.ol_frames = 0;
                    self.trend_hold = false;
                    if was_hold {
                        // reconnected after OL: ignore the settling / autorange walk for 1 s
                        self.trend_pending.clear();
                        self.trend_block_until = Some(now + std::time::Duration::from_secs(1));
                    }
                }
                // nothing goes into the trend while the range is being chosen: a sample
                // decoded against the wrong range's calibration is an impossible value.
                // On a range change drop the transition garbage and move to the new range
                // (otherwise a stale trend_range would block all future samples).
                let range_changed = self.trend_range.is_some_and(|rg| rg != r_range);
                if range_changed {
                    self.trend_pending.clear();
                    self.trend_range = Some(r_range);
                    self.trend_block_until = Some(now + std::time::Duration::from_secs(1));
                }
                let blocked = self.trend_block_until.is_some_and(|t| now < t);
                let push = self.trend_last_push.is_none_or(|t| now.duration_since(t).as_millis() as u64 >= interval_ms)
                    && !range_changed
                    && !self.trend_hold
                    && !blocked;
                if push {
                    self.trend_range = Some(r_range);
                    let v = match self.last.as_ref() {
                        Some(l) if !l.overload => l.value as f32,
                        _ => f32::NAN,
                    };
                    // the sample waits ~200 ms in the buffer before the chart draws it -
                    // the window where an OL or a range change cancels it
                    self.trend_pending.push((now, v));
                    self.trend_last_push = Some(now);
                }
                // draw what has aged past the delay
                let mut i = 0;
                while i < self.trend_pending.len() {
                    if now.duration_since(self.trend_pending[i].0).as_millis() >= 200 {
                        let (_, v) = self.trend_pending.remove(i);
                        self.trend.push(v);
                        if self.trend.len() > 600 {
                            let drop = self.trend.len() - 600;
                            self.trend.drain(0..drop);
                        }
                    } else {
                        i += 1;
                    }
                }
                self.check_continuity();
                self.update_limit();
            }
            Err(e) => {
                // With hardware, decoded read is not implemented yet (expected). Avoid spamming the generic
                // "not implemented" toast every tick, but surface configure/safety errors when present.
                let hw = !self.front.is_sim();
                if hw && matches!(e, opendm858_hal::dm858::frontend::FrontEndError::NotImplemented) {
                    if let Some(msg) = self.front.hw_last_error() {
                        self.toast = msg.to_string();
                    }
                    // else: read/decode not implemented - keep existing toast/status
                } else {
                    self.toast = e.to_string();
                }
            }
        }
        if let Some(s) = self.second.as_mut() {
            match s.meter.measure(&mut s.sim) {
                Ok(Some(r)) => s.last = Some(r),
                Ok(None) => {}
                Err(e) => self.toast = e.to_string(),
            }
        }
    }
}
