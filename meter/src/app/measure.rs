// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! One frame: the core's state as it stands, and the read-out from it.
//!
//! The core measures on its own (a thread on the meter and in `--live`); in scripts and tests it runs on a clock the
//! frames move on, [`FRAME`] each.

use std::time::Duration;

use opendm858_dmm::core::limits::{Limits, Verdict};
use opendm858_hal::dm858::frontend::{Debug, DebugReply};

use super::App;

/// The time a frame moves a frame-clocked core on: the scripts' frame.
pub const FRAME: Duration = Duration::from_millis(100);

impl App {
    /// The curtain's own time: left alone for a minute it closes; an armed command lets go after three seconds; the
    /// handle held for two unlocks the touch screen.
    fn watch_curtain(&mut self) {
        let now = self.clock.now();
        if self.curtain().is_some() && now.duration_since(self.curtain_touched) >= super::action::CURTAIN_IDLE {
            self.close_curtain();
        }
        // closed, by whatever closed it (a key that went to a page, the settings opened over it): what it listed has
        // been seen, and an armed Power button is let go
        let open = self.curtain().is_some();
        let was_open = std::mem::replace(&mut self.curtain_was_open, open);
        if was_open && !open {
            self.messages_seen();
            self.armed = None;
        }
        self.watch_sheet(was_open);
        if self.armed.is_some_and(|(_, since)| now.duration_since(since) >= super::ARMED) {
            self.armed = None;
        }
        if self.touch_lock && self.lock_hold.is_some_and(|since| now.duration_since(since) >= super::UNLOCK_HOLD) {
            self.touch_lock = false;
            self.lock_hold = None;
            self.toast = "Touch is unlocked".into();
        }
    }

    /// Takes the conversion the bar is to show since the last take (core/bar.rs keeps a contact over the open
    /// conversions after it): at the moment the bar can be drawn, not at every measure.
    pub fn take_bar(&mut self) {
        if let Some(b) = self.meter.take_bar() {
            self.bar = Some(b);
        }
    }

    /// One frame of each active read-out.
    pub fn measure(&mut self) {
        self.frames += 1;
        self.clock.tick();
        // what a program changed, once its burst of changes is over
        self.save_remote_changes(false);
        self.watch_die();
        // what the update threads finished, and the popup once the screen is free
        self.poll_ota();
        // what the fingers made of the chart belongs to the readings it was made on. When those start over (another
        // function, a clear) or the other read-out's take their place (a swap), the chart shows now again, without
        // cursors, on the span from before the gestures and the values as fitted: a look back would look at readings
        // that are no more, and a span of hours would show the new ones as a line on its edge
        let key = self.trend_key();
        if self.trend.readings != key {
            self.trend.reset();
            self.trend.readings = key;
        }
        let now = self.clock.now();
        // the limits as the screen sets them: the core judges each reading by them
        let limits = Limits { on: self.limit_on, lo: self.limit_lo, hi: self.limit_hi };
        if self.meter.snapshot().setup.limits != limits {
            self.meter.set_limits(limits);
        }
        // the continuity threshold: the core's beeper judges every conversion by it
        if self.meter.snapshot().setup.continuity != self.cont_threshold {
            self.meter.set_continuity(self.cont_threshold);
        }
        self.meter.advance(FRAME);
        self.meter.refresh();
        let snap = *self.meter.snapshot();
        self.readings = snap.counters.readings;
        if let Some(e) = snap.fault {
            self.toast = match self.meter.debug(Debug::LastError) {
                Ok(DebugReply::Text(Some(msg))) => msg,
                _ => e.to_string(),
            };
            self.toast_error = true;
            // one that keeps failing is one line of the list, with how often
            self.note(super::Severity::Error, format!("Front end: {}", self.toast), None);
        }
        self.watch_warmup();
        self.cal_step_tick();
        self.power_cal_tick();
        self.poll_files();
        self.watch_curtain();
        self.watch_idle();
        self.hold_conditions();
        self.age_toast();
        // the digits change at most every refresh period, and show the newest reading as measured
        match snap.last.filter(|r| self.meter.is_fresh(r)) {
            Some(r) if cfg!(test) || self.display.take(r.seq, now) => {
                self.last = self.meter.reading();
                self.shown = Some((r.seq, r.t_ns));
            }
            Some(_) => {}
            None => {
                self.last = None;
                self.shown = None;
            }
        }
        self.newest = self.meter.reading();
        self.limit_pass = snap.verdict.filter(|_| self.limit_on).map(|v| v == Verdict::Pass);
        // the limit test's sound: the newest reading of this function and its verdict, and a tune once one has held
        let fresh = snap.last.filter(|r| self.meter.is_fresh(r));
        self.limit_sounds.look(fresh.map(|r| r.seq), fresh.and(self.limit_pass), now);
        // the parts start over with the readings (CLEAR, a new segment); a verdict that has just held is one, counted
        // with its value as shown and the side it failed on
        let generation = self.meter.memory().generation();
        if generation != self.parts_gen {
            self.parts = super::limit_sound::Parts::default();
            self.parts_gen = generation;
        }
        let held = self.limit_sounds.tick(&self.limit_sound, now);
        let judged = self.newest.as_ref().map(|r| r.raw - r.rel.unwrap_or(0.0)).filter(|v| v.is_finite());
        if let (Some(pass), Some(value)) = (held.judged, judged) {
            self.parts.judge(pass, snap.verdict == Some(Verdict::Low), value);
        }
        self.limit_held = self.limit_sounds.held(&self.limit_sound, now);
        if let Some(tune) = held.tune {
            self.play_tune(tune);
        }
        if let Some(s) = self.second.as_mut() {
            s.meter.advance(FRAME);
            s.meter.refresh();
            s.last = s.meter.reading();
        }
    }
}
