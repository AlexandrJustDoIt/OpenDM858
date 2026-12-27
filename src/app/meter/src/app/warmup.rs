// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The front end's temperature and the warm-up judgement: the converter chip's die sensor, which the core reads
//! between two readings (a die probe) as often as the judgement asks - every 15 s while warming; once settled no more,
//! but once after each function change, unless Measurement > Temperature checks after warm-up has them every 5
//! minutes - and the `itemp` command in scripts. On the meter the history is kept in a file in RAM, so a restart of the
//! program on a warm meter is warm at once, while a power cycle starts over.

use log::info;
use std::time::{Duration, Instant};

use opendm858_dmm::settings::Function;
use opendm858_dmm::{Warmup, WarmupState};

use super::App;

/// Seconds between two samples of the `itemp` script command.
pub const WARMUP_SAMPLE_S: f64 = 5.0;
/// How often the core reads the front end's temperature: while warming, and once settled with the checks on.
pub const PROBE_WARMING: Duration = Duration::from_secs(15);
pub const PROBE_SETTLED: Duration = Duration::from_secs(300);
/// The history in RAM on the meter: kept over a restart of the program, gone with a power cycle.
const HISTORY_FILE: &str = "/tmp/opendm858-warmup.txt";
/// A kept history of a meter still warming whose newest sample is older than this is one that was off or idle
/// meanwhile: it starts over. A settled one resumes whatever its age - the file is in RAM, so the meter ran on.
const RESUME_S: f64 = 600.0;

/// The meter's time since it booted, in seconds (`/proc/uptime`): a clock that runs on over a restart of the program.
fn uptime_s() -> Option<f64> {
    std::fs::read_to_string("/proc/uptime").ok()?.split_whitespace().next()?.parse().ok()
}

/// What a kept history resumes with at `now` (the meter's seconds since boot): since when it was settled and the
/// samples of the settled window - a settled one whatever its age, its newest sample at least; a warming one while its
/// newest sample is recent. `None`: it starts over. A kept history: since when it was settled (none: warming), and its
/// samples `(seconds, degrees C)`, oldest first.
type History = (Option<f64>, Vec<(f64, f64)>);

fn resume(text: &str, now: f64) -> Option<History> {
    let mut lines = text.lines();
    let at = lines.next()?.strip_prefix("settled ")?.parse::<f64>().ok();
    let all: Vec<(f64, f64)> = lines
        .filter_map(|l| {
            let (t, c) = l.split_once(' ')?;
            Some((t.parse().ok()?, c.parse().ok()?))
        })
        .filter(|&(t, _): &(f64, f64)| t <= now)
        .collect();
    let newest = *all.last()?;
    if at.is_none() && now - newest.0 > RESUME_S {
        return None;
    }
    let mut samples: Vec<(f64, f64)> =
        all.into_iter().filter(|&(t, _)| now - t <= opendm858_dmm::warmup::SETTLED_WINDOW_S).collect();
    if samples.is_empty() {
        samples.push(newest);
    }
    Some((at, samples))
}

/// The warm-up as the app keeps it: the judgement over the die samples, and when the core probes the die.
pub struct WarmupWatch {
    /// The front end's temperature and its warm-up judgement: the converter chip's die sensor on the meter (the core
    /// probes it), the `itemp` command in scripts.
    pub judgement: Warmup,
    /// The judgement as it was at the last frame: its end is an event.
    pub(super) was: WarmupState,
    /// The start of the clock the die samples are timed on off the meter (on it: the time since it booted).
    t0: Instant,
    /// The last die sample taken in, and how often the core probes now (none: not, once settled), the function a
    /// probe was last asked for.
    die_seen: Option<u32>,
    die_every: Option<Duration>,
    die_fn: Option<Function>,
    /// Measurement > Temperature checks after warm-up: once settled, the front end's temperature is read every 5
    /// minutes; off (as it starts), only once after each function change.
    pub checks: bool,
    /// The simulated clock of the `itemp` command, in seconds.
    itemp_clock_s: f64,
}

impl WarmupWatch {
    /// Nothing known yet; the samples' clock off the meter starts at `t0`.
    pub fn new(t0: Instant) -> Self {
        Self {
            judgement: Warmup::new(),
            was: WarmupState::Unknown,
            t0,
            die_seen: None,
            die_every: None,
            die_fn: None,
            checks: false,
            itemp_clock_s: 0.0,
        }
    }

    /// Where the warm-up stands: unknown, warming or settled.
    pub fn state(&self) -> WarmupState {
        self.judgement.state()
    }
}

impl App {
    /// The front end's temperature from the core's die probes: each new one into the warm-up judgement (and its file
    /// on the meter), and the probes as the judgement and the setting want them - every 15 s while warming; once
    /// settled every 5 minutes with the checks on, else none but one after each function change.
    pub(super) fn watch_die(&mut self) {
        if let Some(d) = self.meter.snapshot().die.filter(|d| Some(d.seq) != self.warmup.die_seen) {
            self.warmup.die_seen = Some(d.seq);
            let t = self.warmup_clock_s();
            self.warmup.judgement.push(t, d.celsius);
            self.save_warmup();
        }
        let every = match self.warmup.state() {
            WarmupState::Settled if self.warmup.checks => Some(PROBE_SETTLED),
            WarmupState::Settled => None,
            _ => Some(PROBE_WARMING),
        };
        if self.warmup.die_every != every {
            self.warmup.die_every = every;
            self.meter.set_die_every(every);
        }
        let f = self.meter.settings().function;
        if every.is_none() && self.warmup.die_fn.is_some_and(|was| was != f) {
            self.meter.probe_die_once();
        }
        self.warmup.die_fn = Some(f);
    }

    /// The front end's temperature as the Accuracy pane gives it: with its drift while it is read often, with its age
    /// once it was read a while ago (settled, the checks off).
    pub fn front_end_text(&self) -> Option<String> {
        let c = self.warmup.judgement.temperature()?;
        let age_s = self.warmup.judgement.newest_s().map_or(0.0, |t| self.warmup_clock_s() - t);
        if age_s >= 60.0 {
            let ago = if age_s < 3600.0 {
                format!("{} min", (age_s / 60.0) as u64)
            } else {
                format!("{} h", (age_s / 3600.0) as u64)
            };
            return Some(format!("{c:.1} \u{b0}C, {ago} ago"));
        }
        let drift = match self.warmup.judgement.drift_c_per_min() {
            Some(d) if d.abs() >= 0.05 => {
                format!(", {} {:.1} \u{b0}C a minute", if d > 0.0 { "rising" } else { "falling" }, d.abs())
            }
            Some(_) => ", steady".into(),
            None => String::new(),
        };
        Some(format!("{c:.1} \u{b0}C{drift}"))
    }

    /// The seconds a die sample is timed on: the time since the meter booted on the meter, the app's clock off it.
    fn warmup_clock_s(&self) -> f64 {
        if !self.meter.is_sim() {
            if let Some(t) = uptime_s() {
                return t;
            }
        }
        self.clock.now().duration_since(self.warmup.t0).as_secs_f64()
    }

    /// The history into its file, on the meter: `settled SECONDS` (or `-`), then a sample a line.
    fn save_warmup(&self) {
        if self.meter.is_sim() {
            return;
        }
        let (at, samples) = self.warmup.judgement.saved();
        let mut text = format!("settled {}\n", at.map_or("-".to_string(), |t| format!("{t:.1}")));
        for (t, c) in samples {
            text.push_str(&format!("{t:.1} {c:.4}\n"));
        }
        let _ = std::fs::write(HISTORY_FILE, text);
    }

    /// The history from its file, on the meter: the program restarted on a meter that kept running.
    pub(super) fn load_warmup(&mut self) {
        if self.meter.is_sim() {
            return;
        }
        let (Ok(text), Some(now)) = (std::fs::read_to_string(HISTORY_FILE), uptime_s()) else { return };
        if let Some((at, samples)) = resume(&text, now) {
            self.warmup.judgement.restore(at, samples);
            info!("warm-up resumed, {}", self.warmup.state().word());
        }
    }

    /// The `itemp` script command: the simulated internal temperature is `celsius` for the next `minutes`.
    /// That is one sample at the next sample time, then one every [`WARMUP_SAMPLE_S`] until `minutes` have passed.
    /// Refused on the meter, where the temperature is the converter's own, and for more than a day of minutes.
    pub fn feed_internal_temp(&mut self, celsius: f64, minutes: f64) -> Result<(), String> {
        if !self.meter.is_sim() {
            return Err("itemp: the meter reads its own front end's temperature".into());
        }
        if !celsius.is_finite() || !(0.0..=24.0 * 60.0).contains(&minutes) {
            return Err("itemp: want a temperature and 0 to 1440 minutes".into());
        }
        // The first sample of a fresh history lands at 0 s, so `itemp 40 10` covers exactly one 10-minute window.
        if self.warmup.state() != WarmupState::Unknown {
            self.warmup.itemp_clock_s += WARMUP_SAMPLE_S;
        }
        self.warmup.judgement.push(self.warmup.itemp_clock_s, celsius);
        for _ in 0..(minutes * 60.0 / WARMUP_SAMPLE_S).round() as u64 {
            self.warmup.itemp_clock_s += WARMUP_SAMPLE_S;
            self.warmup.judgement.push(self.warmup.itemp_clock_s, celsius);
        }
        Ok(())
    }

    /// The internal temperature as the scripts compare it, one decimal (`41.3`), or `none` before the first sample.
    pub fn internal_temp_text(&self) -> String {
        self.warmup.judgement.temperature().map_or_else(|| "none".to_string(), |c| format!("{c:.1}"))
    }

    /// One line on the warm-up for the `warmup` command: the state, the temperature and the drift over the history.
    pub fn warmup_text(&self) -> String {
        let w = &self.warmup.judgement;
        match (w.temperature(), w.drift_c_per_min()) {
            (Some(c), Some(d)) => {
                format!("warmup {} {c:.1} C drift {d:+.3} C/min over {:.1} min", w.state().word(), w.span_s() / 60.0)
            }
            (Some(c), None) => format!("warmup {} {c:.1} C", w.state().word()),
            _ => format!("warmup {}", w.state().word()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opendm858_dmm::core::Status;

    /// The warm-up reads the front end's temperature from the core's die probes: the first at once, the next 15 s on
    /// while warming; the readings go on past each probe, the one after it marked GAP.
    #[test]
    fn the_warmup_reads_the_front_ends_temperature() {
        // (a front end without a die sensor is asked once: this one has it from the start)
        let meter =
            super::super::CoreMeter::stepped(opendm858_hal::dm858::sim::Profile::Ideal, super::super::SIM_INPUT);
        meter.set_sim_die(Some(35.5)).unwrap();
        let mut app = App::with_meter(meter);
        for _ in 0..30 {
            app.measure();
        }
        assert_eq!(
            (app.warmup.state(), app.warmup.judgement.temperature()),
            (WarmupState::Warming, Some(35.5)),
            "the first probe at once"
        );
        assert_eq!(app.warmup.die_every, Some(PROBE_WARMING));
        let seen = app.warmup.die_seen;
        let readings = app.readings;
        let frames = (PROBE_WARMING.as_secs_f64() / super::super::measure::FRAME.as_secs_f64()) as usize + 30;
        app.meter.set_sim_die(Some(35.6)).unwrap();
        let mut gaps = 0;
        let mut last = None;
        for _ in 0..frames {
            app.measure();
            if let Some(r) = app.meter.reading().filter(|r| Some(r.timestamp_ns) != last) {
                last = Some(r.timestamp_ns);
                gaps += usize::from(r.status.contains(Status::GAP));
            }
        }
        assert_eq!(app.warmup.die_seen, seen.map(|s| s + 1), "the next 15 s on");
        assert!(
            (app.warmup.judgement.temperature().unwrap() - 35.55).abs() < 1e-9,
            "both within the half minute shown"
        );
        assert!(app.readings > readings + 100 && gaps == 1, "readings go on, one GAP after the probe: {gaps}");
    }

    /// Once settled the probes stop - but for one after a function change - unless the checks after warm-up are on:
    /// then one every 5 minutes. The Accuracy pane says how old the temperature is once it was read a while ago.
    #[test]
    fn once_settled_the_probes_stop_unless_the_checks_are_on() {
        use opendm858_dmm::settings::Function;
        let meter =
            super::super::CoreMeter::stepped(opendm858_hal::dm858::sim::Profile::Ideal, super::super::SIM_INPUT);
        meter.set_sim_die(Some(35.0)).unwrap();
        let mut app = App::with_meter(meter);
        let probes = |app: &App| app.meter.snapshot().counters.probes;
        let frames = |app: &mut App, n: usize| (0..n).for_each(|_| app.measure());
        frames(&mut app, 30);
        assert!(probes(&app) >= 1, "warming: at once");
        // settled: a quiet history of the last minutes
        let now = app.warmup_clock_s();
        app.warmup.judgement.restore(Some(now - 10.0), (0..14).map(|k| (now - 200.0 + 15.0 * f64::from(k), 35.0)));
        frames(&mut app, 5);
        assert_eq!((app.warmup.state(), app.warmup.die_every), (WarmupState::Settled, None), "the checks off: none");
        let n = probes(&app);
        frames(&mut app, 400);
        assert_eq!(probes(&app), n, "40 s on: none");
        app.run(super::super::Action::Function(Function::Acv));
        frames(&mut app, 60);
        assert_eq!(probes(&app), n + 1, "one after the function change");
        frames(&mut app, 400);
        assert_eq!(probes(&app), n + 1, "once");
        app.run(super::super::Action::WarmupChecksToggle);
        frames(&mut app, 5);
        assert_eq!(app.warmup.die_every, Some(PROBE_SETTLED));
        let m = probes(&app);
        frames(&mut app, 2950);
        assert_eq!(probes(&app), m, "not before 5 minutes");
        frames(&mut app, 100);
        assert_eq!(probes(&app), m + 1, "every 5 minutes");
        // the pane: steady while fresh, its age once old
        assert!(app.front_end_text().unwrap().starts_with("35.0 \u{b0}C"));
        let t = app.warmup.judgement.newest_s().unwrap();
        app.warmup.judgement.restore(Some(t - 1000.0), [(t - 1000.0, 35.0), (t - 700.0, 35.2)]);
        assert_eq!(app.front_end_text().unwrap(), "35.2 \u{b0}C, 11 min ago");
    }

    /// A kept history: a settled one resumes whatever its age (its newest sample at least), a warming one only while
    /// recent; samples older than the settled window stay behind.
    #[test]
    fn a_settled_history_resumes_whatever_its_age() {
        let text = "settled 1000.0\n900.0 40.0000\n1000.0 40.1000\n1300.0 40.0500\n";
        assert_eq!(resume(text, 1400.0), Some((Some(1000.0), vec![(900.0, 40.0), (1000.0, 40.1), (1300.0, 40.05)])));
        assert_eq!(resume(text, 8500.0), Some((Some(1000.0), vec![(1300.0, 40.05)])), "two hours on: settled still");
        let warming = "settled -\n900.0 40.0000\n1000.0 41.0000\n";
        assert!(resume(warming, 1500.0).is_some(), "recent");
        assert_eq!(resume(warming, 1700.0), None, "a warming history ten minutes old starts over");
        assert_eq!(resume("", 10.0), None);
    }

    /// The scripts' simulated temperature is refused on the meter; off it, the warm-up takes it.
    #[test]
    fn itemp_feeds_the_simulated_meter_only() {
        let mut app = App::new();
        app.feed_internal_temp(30.0, 5.0).unwrap();
        assert_eq!(app.warmup.state(), WarmupState::Settled, "five flat minutes");
    }
}
