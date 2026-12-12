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
        self.sample_internal_temp();
        // what the update threads finished, and the popup once the screen is free
        self.poll_ota();
        // what the fingers made of the chart belongs to the readings it was made on. When those start over (another
        // function, a clear) or the other read-out's take their place (a swap), the chart shows now again, without
        // cursors, on the span and the scale from before the gestures: a look back would look at readings that are
        // no more, and a span of hours would show the new ones as a line on its edge. REL only moves the values: it
        // ends a manual axis alone
        let key = self.trend_key();
        if self.trend.readings != (key.0, key.1) {
            self.trend.reset();
            self.trend.readings = (key.0, key.1);
        }
        if self.trend.scale == super::TrendScale::Manual && self.trend.manual_for != key {
            self.trend.leave_manual();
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
        }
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
        if let Some(s) = self.second.as_mut() {
            s.meter.advance(FRAME);
            s.meter.refresh();
            s.last = s.meter.reading();
        }
    }
}
