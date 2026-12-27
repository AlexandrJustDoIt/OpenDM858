// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! How chronyd keeps the clock, for About > Hardware (docs/components/RTC.md). A thread asks `chronyc -c -n
//! tracking` every ten seconds - a process start would cost the UI a frame - and keeps the last answer; the
//! parser and the row are pure functions so the tests do not need a meter. Live runs start the thread; scripts
//! and tests do not, so their pages read the same everywhere.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// chronyc in the image (`src/kernel/sunxi/build-chrony.sh`).
const CHRONYC: &str = "/usr/bin/chronyc";
/// How long an answer may take: chronyc retries for long when chronyd does not answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(3);

/// How the clock stands, from chronyd's tracking report.
#[derive(Clone, Debug, PartialEq)]
pub struct Tracking {
    /// The source chronyd follows: an address, empty while it follows none.
    pub source: String,
    pub stratum: u32,
    /// How far the clock is from NTP time, seconds (positive: the clock is behind).
    pub offset_s: f64,
    /// How far chronyd's estimate of the clock's rate may be off, ppm.
    pub skew_ppm: f64,
    /// True once chronyd follows a source: a stratum and a leap status other than "Not synchronised".
    pub synced: bool,
}

impl Tracking {
    /// Whether chronyd holds the clock to NTP's rate, well enough to time a crystal by: synced, within a millisecond,
    /// its rate known to a ppm (crate::timebase).
    pub fn holds(&self) -> bool {
        self.synced && self.offset_s.abs() < 1e-3 && self.skew_ppm < 1.0
    }
}

/// One answer of `chronyc -c tracking`: reference id, name, stratum, reference time, offset, last offset, RMS
/// offset, frequency, residual frequency, skew, root delay, root dispersion, update interval, leap status.
pub fn parse_tracking(csv: &str) -> Option<Tracking> {
    let line = csv.lines().find(|l| !l.trim().is_empty())?;
    let f: Vec<&str> = line.trim().split(',').collect();
    if f.len() < 14 {
        return None;
    }
    let stratum: u32 = f[2].parse().ok()?;
    let offset_s: f64 = f[4].parse().ok()?;
    let skew_ppm: f64 = f[9].parse().ok()?;
    let synced = stratum > 0 && f[13] != "Not synchronised";
    Some(Tracking { source: f[1].to_string(), stratum, offset_s, skew_ppm, synced })
}

/// The Hardware page's Time sync row: how close to NTP time the clock is, or why it follows no one (the row
/// holds some 19 characters). `chrony`: chronyc is there to ask.
pub fn sync_text(t: Option<&Tracking>, chrony: bool) -> String {
    match t {
        _ if !chrony => "No NTP client".to_string(),
        None => "Waiting for chronyd".to_string(),
        Some(t) if !t.synced => "Not synced (RTC)".to_string(),
        Some(t) => format!("Synced \u{b7} {}", offset_text(t.offset_s)),
    }
}

/// The Time server row: the source the clock follows, empty while it follows none.
pub fn server_text(t: Option<&Tracking>) -> String {
    match t {
        Some(t) if t.synced => t.source.clone(),
        _ => String::new(),
    }
}

/// An offset's size: to a tenth of a millisecond below one, to the millisecond below a second.
fn offset_text(s: f64) -> String {
    let a = s.abs();
    if a < 1e-3 {
        format!("{:.1} ms", a * 1e3)
    } else if a < 1.0 {
        format!("{:.0} ms", a * 1e3)
    } else {
        format!("{:.1} s", a)
    }
}

/// The last thing chronyd said, kept by a thread that asks it every ten seconds.
pub struct TimeSync {
    last: Arc<Mutex<Option<Tracking>>>,
    chrony: bool,
}

impl TimeSync {
    /// Starts the thread where chronyc is installed; elsewhere the row says there is no NTP client.
    pub fn start() -> Self {
        let chrony = Path::new(CHRONYC).exists();
        let last = Arc::new(Mutex::new(None));
        if chrony {
            let slot = Arc::clone(&last);
            let _ = std::thread::Builder::new().name("timesync".into()).spawn(move || loop {
                let answer = ask();
                if let Ok(mut s) = slot.lock() {
                    *s = answer;
                }
                std::thread::sleep(Duration::from_secs(10));
            });
        }
        Self { last, chrony }
    }

    /// Whether chronyd holds the clock to NTP's rate now (its last answer).
    pub fn holds(&self) -> bool {
        self.last.lock().ok().and_then(|s| s.as_ref().map(Tracking::holds)).unwrap_or(false)
    }

    /// The Time sync and Time server rows.
    pub fn rows(&self) -> (String, String) {
        let last = self.last.lock().ok().and_then(|s| s.clone());
        (sync_text(last.as_ref(), self.chrony), server_text(last.as_ref()))
    }
}

/// One `chronyc -c -n tracking`, given up (and killed) when it has not answered within [`ANSWER_WITHIN`].
fn ask() -> Option<Tracking> {
    let mut child = Command::new(CHRONYC)
        .args(["-c", "-n", "tracking"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + ANSWER_WITHIN;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                // the answer is a line, far less than a pipe holds: it is all there once chronyc is done
                let mut out = String::new();
                child.stdout.take()?.read_to_string(&mut out).ok()?;
                return parse_tracking(&out);
            }
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_synced_answer_names_its_source_and_offset() {
        let csv = "A29FC87B,162.159.200.123,3,1796976000.123456789,-0.000212345,0.000011,0.000150,-12.345,0.002,0.040,\
                   0.012345678,0.000987654,64.5,Normal\n";
        let t = parse_tracking(csv).unwrap();
        assert_eq!(
            t,
            Tracking {
                source: "162.159.200.123".into(),
                stratum: 3,
                offset_s: -0.000212345,
                skew_ppm: 0.040,
                synced: true
            }
        );
        assert!(t.holds(), "synced, 0.2 ms off, its rate known to 0.04 ppm");
        assert!(!Tracking { skew_ppm: 19.784, ..t.clone() }.holds(), "a rate still being learnt");
        assert!(!Tracking { offset_s: 0.0973, ..t.clone() }.holds(), "a clock still being slewed");
        assert_eq!(sync_text(Some(&t), true), "Synced \u{b7} 0.2 ms");
        assert_eq!(server_text(Some(&t)), "162.159.200.123");
        let far = Tracking { offset_s: 0.0123, ..t.clone() };
        assert_eq!(sync_text(Some(&far), true), "Synced \u{b7} 12 ms");
        let off = Tracking { offset_s: -1.428, ..t };
        assert_eq!(sync_text(Some(&off), true), "Synced \u{b7} 1.4 s");
    }

    #[test]
    fn an_answer_without_a_source_is_not_synced() {
        let csv = "00000000,,0,0.000000000,0.000000000,0.000000000,0.000000000,0.000,0.000,0.000,1.000000000,\
                   1.000000000,0.0,Not synchronised\n";
        let t = parse_tracking(csv).unwrap();
        assert!(!t.synced && !t.holds());
        assert_eq!(sync_text(Some(&t), true), "Not synced (RTC)");
        assert_eq!(server_text(Some(&t)), "");
    }

    #[test]
    fn no_client_and_no_answer_say_so() {
        assert_eq!(sync_text(None, false), "No NTP client");
        assert_eq!(sync_text(None, true), "Waiting for chronyd");
        assert_eq!(server_text(None), "");
        // every row fits the 19 characters the page's value column holds
        for s in ["No NTP client", "Waiting for chronyd", "Not synced (RTC)", "Synced \u{b7} 999 ms", "255.255.255.255"]
        {
            assert!(s.chars().count() <= 19, "{s}");
        }
        assert_eq!(parse_tracking("506 Cannot talk to daemon\n"), None);
        assert_eq!(parse_tracking(""), None);
    }
}
