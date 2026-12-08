// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The internal temperature and the warm-up judgement: the SoC sensor on the meter, the `itemp` command in scripts.

use opendm858_dmm::WarmupState;

use super::App;

/// Seconds between two internal-temperature samples, on the meter and in the `itemp` script command.
pub const WARMUP_SAMPLE_S: f64 = 5.0;

impl App {
    /// One internal-temperature sample from the SoC sensor, when one is due; nothing without the sensor.
    pub(super) fn sample_internal_temp(&mut self) {
        let Some(sensor) = self.soc_thermal.as_ref() else { return };
        let now = self.clock.now();
        if self.warmup_next.is_some_and(|t| now < t) {
            return;
        }
        self.warmup_next = Some(now + std::time::Duration::from_secs_f64(WARMUP_SAMPLE_S));
        if let Some(c) = sensor.read_celsius() {
            self.warmup.push(now.duration_since(self.warmup_t0).as_secs_f64(), c);
        }
    }

    /// The `itemp` script command: the simulated internal temperature is `celsius` for the next `minutes`.
    /// That is one sample at the next sample time, then one every [`WARMUP_SAMPLE_S`] until `minutes` have passed.
    /// Refused on the meter, where the temperature is the SoC sensor's, and for more than a day of minutes.
    pub fn feed_internal_temp(&mut self, celsius: f64, minutes: f64) -> Result<(), String> {
        if self.soc_thermal.is_some() {
            return Err("itemp: the meter reads its own SoC sensor".into());
        }
        if !celsius.is_finite() || !(0.0..=24.0 * 60.0).contains(&minutes) {
            return Err("itemp: want a temperature and 0 to 1440 minutes".into());
        }
        // The first sample of a fresh history lands at 0 s, so `itemp 40 10` covers exactly one 10-minute window.
        if self.warmup.state() != WarmupState::Unknown {
            self.itemp_clock_s += WARMUP_SAMPLE_S;
        }
        self.warmup.push(self.itemp_clock_s, celsius);
        for _ in 0..(minutes * 60.0 / WARMUP_SAMPLE_S).round() as u64 {
            self.itemp_clock_s += WARMUP_SAMPLE_S;
            self.warmup.push(self.itemp_clock_s, celsius);
        }
        Ok(())
    }

    /// The internal temperature as the scripts compare it, one decimal (`41.3`), or `none` before the first sample.
    pub fn internal_temp_text(&self) -> String {
        self.warmup.temperature().map_or_else(|| "none".to_string(), |c| format!("{c:.1}"))
    }

    /// One line on the warm-up for the `warmup` command: the state, the temperature and the drift over the history.
    pub fn warmup_text(&self) -> String {
        let w = &self.warmup;
        match (w.temperature(), w.drift_c_per_min()) {
            (Some(c), Some(d)) => format!("warmup {} {c:.1} C drift {d:+.3} C/min over {:.1} min", w.state().word(), w.span_s() / 60.0),
            (Some(c), None) => format!("warmup {} {c:.1} C", w.state().word()),
            _ => format!("warmup {}", w.state().word()),
        }
    }
}
