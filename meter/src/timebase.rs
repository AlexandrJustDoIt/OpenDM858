// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The HY3131's crystal timed against NTP, for the counter (docs/components/RTC.md). A frequency is the input's
//! periods over the crystal's ticks, so the counter is as right as the crystal's frequency is known: as the factory's
//! frequency calibration found it (`calibration::factory_crystal_ppb`) until the meter has timed it itself, nominal on
//! a meter without that file. The converter brackets conversion ends on the core's clock
//! (`Debug::Timebase`) on a row the crystal alone times (DCV, the meter's default); while chronyd holds that clock to
//! NTP's rate, a span of minutes gives the crystal to well under a ppm. A measurement counts only when its whole span
//! lies in such a time; the latest is used - it follows the crystal's temperature - and kept beside the settings, so
//! the next boot starts from it.

use std::path::{Path, PathBuf};

use opendm858_hal::dm858::frontend::{EndBracket, TimebaseSample};
use opendm858_hal::dm858::{calibration, timing};

/// A measurement is used once its brackets bound the crystal this tightly: half the bounds' width, ppb.
const GOOD_TO_PPB: f64 = 500.0;
/// A new measurement replaces the one in use when it differs by this much, ppb (or is the run's first): the newest
/// bracket wobbles the value by some 0.05 ppm from one look to the next.
const APPLY_STEP_PPB: i64 = 100;
/// The kept value is written again only when the crystal has moved this far, ppb: the eMMC is not a log.
const STORE_STEP_PPB: i64 = 300;

/// How far the crystal ran from its nominal 4.9152 MHz between two bracketed conversion ends `ticks` apart each, ppb
/// (positive: fast), and half the width of the bounds the brackets give, ppb.
pub fn crystal_error(ticks: u64, from: EndBracket, to: EndBracket) -> Option<(f64, f64)> {
    let n = to.index.checked_sub(from.index).filter(|&n| n > 0)?;
    let shortest = to.lo_ns.checked_sub(from.hi_ns).filter(|&s| s > 0)?;
    let longest = to.hi_ns.checked_sub(from.lo_ns)?;
    let nominal_s = ticks as f64 * n as f64 / timing::SYSCLK_HZ as f64;
    // a crystal running fast gets through its ticks in less than the nominal time
    let fast = |span_ns: u64| (nominal_s / (span_ns as f64 * 1e-9) - 1.0) * 1e9;
    let (lo, hi) = (fast(longest), fast(shortest));
    Some(((lo + hi) / 2.0, (hi - lo) / 2.0))
}

/// Where the crystal's value in use came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// nothing to go by: the nominal 4.9152 MHz (a meter without the factory's frequency file)
    Nominal,
    /// the factory's frequency calibration: never timed here
    Factory,
    /// measured on an earlier run and kept
    Kept,
    /// measured on this run
    Measured,
}

/// The crystal's error in use and the measurement that keeps it.
#[derive(Debug)]
pub struct Timebase {
    ppb: i64,
    source: Source,
    /// the crystal as the factory's frequency calibration found it, ppb
    factory: Option<i64>,
    /// The measurement's start while chronyd holds the clock: the converter's phase (its first bracket, which a new
    /// phase changes) and the latest bracket of the first sample in the hold. A sample of the same phase measures from
    /// it, so every span lies in the hold.
    start: Option<(EndBracket, EndBracket)>,
    /// the file the value is kept in (`None`: in memory only), and the value last written there
    path: Option<PathBuf>,
    stored: Option<i64>,
}

impl Timebase {
    /// The value kept at `path` by an earlier run, else the factory's figure (`factory`, ppb), else the nominal.
    pub fn load(path: Option<PathBuf>, factory: Option<i64>) -> Self {
        let kept = path.as_deref().and_then(read_kept);
        let (ppb, source) = match (kept, factory) {
            (Some(k), _) => (k, Source::Kept),
            (None, Some(f)) => (f, Source::Factory),
            (None, None) => (0, Source::Nominal),
        };
        Self { ppb, source, factory, start: None, path, stored: kept }
    }

    /// A live run's: the value kept beside the settings file, else the factory's, put to the counter at once.
    pub fn start(settings: &Path) -> Self {
        let factory = calibration::factory_crystal_ppb();
        if let Some(f) = factory {
            eprintln!(
                "opendm858: the factory's frequency calibration puts the HY3131 crystal at {:+.3} ppm",
                f as f64 / 1000.0
            );
        }
        let tb = Self::load(Some(settings.with_file_name("timebase.txt")), factory);
        timing::set_crystal_ppb(tb.ppb());
        tb
    }

    /// The crystal's error in use, ppb.
    pub fn ppb(&self) -> i64 {
        self.ppb
    }

    #[cfg(test)]
    pub fn source(&self) -> Source {
        self.source
    }

    /// One look: whether chronyd holds the clock to NTP now, and the converter's sample. Returns the crystal's error
    /// to use when a measurement changed it.
    pub fn update(&mut self, held: bool, sample: Option<TimebaseSample>) -> Option<i64> {
        if !held {
            self.start = None;
            return None;
        }
        let s = sample?;
        let from = match self.start {
            Some((phase, from)) if phase == s.first => from,
            // the hold's first sample, or a new phase: measure from its latest bracket on
            _ => {
                self.start = Some((s.first, s.latest));
                return None;
            }
        };
        let (ppb, half) = crystal_error(s.ticks, from, s.latest)?;
        if half > GOOD_TO_PPB {
            return None;
        }
        let ppb = ppb.round() as i64;
        if self.source == Source::Measured && (ppb - self.ppb).abs() < APPLY_STEP_PPB {
            return None;
        }
        self.ppb = ppb;
        self.source = Source::Measured;
        if self.stored.is_none_or(|k| (k - ppb).abs() >= STORE_STEP_PPB) {
            if let Some(p) = &self.path {
                match write_kept(p, ppb) {
                    Ok(()) => self.stored = Some(ppb),
                    // a read-only /data (a test boot): the value lives in memory
                    Err(_) => self.path = None,
                }
            }
        }
        Some(ppb)
    }

    /// The Hardware page's Counter clock row: the crystal's error and where it came from (19 characters at most).
    pub fn row(&self) -> String {
        let ppm = self.ppb as f64 / 1000.0;
        match self.source {
            Source::Measured => format!("{ppm:+.1} ppm"),
            Source::Kept => format!("{ppm:+.1} ppm (kept)"),
            Source::Factory => format!("{ppm:+.1} ppm (factory)"),
            Source::Nominal => format!("{ppm:+.1} ppm (nominal)"),
        }
    }

    /// The Hardware page's Clock at calibration row: the crystal as the factory's frequency calibration found it, empty
    /// without the file.
    pub fn factory_row(&self) -> String {
        self.factory.map_or(String::new(), |f| format!("{:+.1} ppm", f as f64 / 1000.0))
    }
}

/// The value an earlier run kept: a `crystal_ppb=` line.
fn read_kept(path: &Path) -> Option<i64> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines().find_map(|l| l.strip_prefix("crystal_ppb=")).and_then(|v| v.trim().parse().ok())
}

/// Keeps a value: written whole to a new file, renamed over the old one.
fn write_kept(path: &Path, ppb: i64) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, format!("crystal_ppb={ppb}\n"))?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000_000;

    /// A crystal `base` ppm fast that runs `ppm` fast from conversion `change` on (it warmed up).
    #[derive(Clone, Copy)]
    struct Crystal {
        base: f64,
        change: u64,
        ppm: f64,
    }

    impl Crystal {
        fn steady(ppm: f64) -> Self {
            Self { base: ppm, change: u64::MAX, ppm }
        }

        /// DCV's conversion `index`, its end bracketed 0.195 ms either side.
        fn end(&self, index: u64) -> EndBracket {
            let t = |n: u64, p: f64| (n as f64 * 6_250_000.0 / (1.0 + p * 1e-6)) as u64;
            let ns = if index <= self.change {
                t(index, self.base)
            } else {
                t(self.change, self.base) + t(index - self.change, self.ppm)
            };
            let ns = ns + 10 * S;
            EndBracket { index, lo_ns: ns - 195_000, hi_ns: ns + 195_000 }
        }

        /// A sample of the phase begun at conversion `first`, its latest end `seconds` later.
        fn sample(&self, first: u64, seconds: u64) -> TimebaseSample {
            TimebaseSample { ticks: 30_720, first: self.end(first), latest: self.end(first + seconds * 160) }
        }
    }

    #[test]
    fn two_brackets_give_the_crystals_error_and_its_bounds() {
        let c = Crystal::steady(16.3);
        let (ppb, half) = crystal_error(30_720, c.end(0), c.end(96_000)).unwrap();
        assert!((ppb - 16_300.0).abs() < 1.0, "{ppb}");
        assert!((half - 650.0).abs() < 1.0, "0.39 ms brackets ten minutes apart: {half} ppb");
        let c = Crystal::steady(-42.0);
        let (ppb, _) = crystal_error(30_720, c.end(0), c.end(96_000)).unwrap();
        assert!((ppb + 42_000.0).abs() < 1.0, "{ppb}");
        assert_eq!(crystal_error(30_720, c.end(5), c.end(5)), None, "no conversions between");
    }

    #[test]
    fn a_measurement_starts_in_the_hold_and_survives_a_lapse() {
        // 20 ppm fast, warming to 20.3 ppm at conversion 320 000 (2000 s in)
        let c = Crystal { base: 20.0, change: 320_000, ppm: 20.3 };
        let mut tb = Timebase::load(None, None);
        assert_eq!((tb.ppb(), tb.source(), tb.row()), (0, Source::Nominal, "+0.0 ppm (nominal)".into()));
        assert_eq!(tb.factory_row(), "", "no factory file");
        // not held: nothing; held: the first sample only sets where the measurement starts
        assert_eq!(tb.update(false, Some(c.sample(0, 600))), None);
        assert_eq!(tb.update(true, Some(c.sample(0, 600))), None);
        // two minutes on: bounds of 3 ppm, not good enough; fifteen minutes on: used
        assert_eq!(tb.update(true, Some(c.sample(0, 720))), None);
        assert_eq!(tb.update(true, Some(c.sample(0, 1500))), Some(20_000));
        assert_eq!((tb.source(), tb.row()), (Source::Measured, "+20.0 ppm".to_string()));
        // more of the same: nothing to change
        assert_eq!(tb.update(true, Some(c.sample(0, 1800))), None);
        // chronyd lets go a moment: the measurement starts again in the next hold, on the same phase, and follows the
        // warmer crystal
        assert_eq!(tb.update(false, None), None);
        assert_eq!(tb.update(true, Some(c.sample(0, 2000))), None);
        assert_eq!(tb.update(true, Some(c.sample(0, 2900))), Some(20_300));
        // a new phase (another function and back): starts again from its first sample
        assert_eq!(tb.update(true, Some(c.sample(500_000, 60))), None);
        assert_eq!(tb.ppb(), 20_300, "the last good one stays in use");
    }

    #[test]
    fn the_value_is_kept_and_written_again_only_when_it_moved() {
        let dir = std::env::temp_dir().join(format!("opendm858-timebase-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("timebase.txt");
        // 12.5 ppm fast, 12.6 from conversion 145 600 (910 s in)
        let c = Crystal { base: 12.5, change: 145_600, ppm: 12.6 };
        let mut tb = Timebase::load(Some(path.clone()), Some(37_070));
        assert_eq!((tb.ppb(), tb.source(), tb.row()), (37_070, Source::Factory, "+37.1 ppm (factory)".to_string()));
        assert_eq!(tb.update(true, Some(c.sample(0, 10))), None);
        assert_eq!(tb.update(true, Some(c.sample(0, 910))), Some(12_500));
        assert_eq!(read_kept(&path), Some(12_500));
        // a tenth of a ppm later, after a lapse that restarts the span at the change: in use, not written
        assert_eq!(tb.update(false, None), None);
        assert_eq!(tb.update(true, Some(c.sample(0, 910))), None);
        assert_eq!(tb.update(true, Some(c.sample(0, 1910))), Some(12_600));
        assert_eq!(read_kept(&path), Some(12_500));
        // the next run starts from the kept one; the factory's figure stays on its own row
        let next = Timebase::load(Some(path.clone()), Some(37_070));
        assert_eq!((next.ppb(), next.source(), next.row()), (12_500, Source::Kept, "+12.5 ppm (kept)".to_string()));
        assert_eq!(next.factory_row(), "+37.1 ppm");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
