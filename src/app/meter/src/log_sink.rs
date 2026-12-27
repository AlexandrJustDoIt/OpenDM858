// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Where the log's lines go. Every crate logs through the standard `log` crate's macros; this is the meter's sink, a
//! line a record on stderr, which the boot sends to the console and to /tmp/opendm858.log -
//! `opendm858:   1234.567 WARN  the message`: the seconds since the app started (the clock may not be set yet, this
//! one always runs), how to take it, then the words.
//!
//! - **ERROR**: something was lost or did not happen (a setting not saved, the display gone, a frame to the panel's
//!   controller not sent).
//! - **WARN**: something did not go as it should and the meter carries on (an update check that failed, a stick that
//!   dropped off).
//! - **INFO**: what the meter did (a server started, the wire moved, an update found).
//! - **DEBUG**: a trace asked for (`OPEN_DM_FE_TRACE`, `OPEN_DM_NATIVE_STATS`, `OPEN_DM_POWER_DEBUG`).
//!
//! Our crates (`opendm858*`) are written from DEBUG up - their traces sit behind switches of their own - and the
//! libraries under them (TLS, HTTP, mDNS) from WARN up, each named by its crate. Command-line answers (`--script`,
//! `--update-check`) are not log lines: they stay on stdout.

use std::sync::OnceLock;
use std::time::Instant;

use log::{Level, LevelFilter, Log, Metadata, Record};

static START: OnceLock<Instant> = OnceLock::new();
static SINK: Sink = Sink;

/// The meter's sink for the `log` crate.
struct Sink;

impl Log for Sink {
    fn enabled(&self, m: &Metadata<'_>) -> bool {
        m.level() <= if ours(m.target()) { Level::Debug } else { Level::Warn }
    }

    fn log(&self, r: &Record<'_>) {
        if self.enabled(r.metadata()) {
            let at = START.get_or_init(Instant::now).elapsed().as_secs_f64();
            eprintln!("{}", text(r.level(), r.target(), at, *r.args()));
        }
    }

    fn flush(&self) {}
}

/// Whether a record's target is one of our crates (a module path: `opendm858_hal::dm858::native`).
fn ours(target: &str) -> bool {
    target.starts_with("opendm858")
}

/// Starts the log's clock and installs the sink: called first thing in `main`. A second call keeps the sink there is.
pub fn start() {
    START.get_or_init(Instant::now);
    if log::set_logger(&SINK).is_ok() {
        log::set_max_level(LevelFilter::Debug);
    }
}

/// The line as it is written, without the newline; a library's named by its crate.
fn text(level: Level, target: &str, at: f64, args: std::fmt::Arguments<'_>) -> String {
    let word = level.as_str();
    if ours(target) {
        format!("opendm858: {at:10.3} {word:<5} {args}")
    } else {
        let lib = target.split("::").next().unwrap_or(target);
        format!("opendm858: {at:10.3} {word:<5} {lib}: {args}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_when_how_and_what() {
        let ours = "opendm858::net";
        assert_eq!(
            text(Level::Warn, ours, 12.3456, format_args!("the wire on {}: {}", "eth1", "down")),
            "opendm858:     12.346 WARN  the wire on eth1: down"
        );
        assert_eq!(text(Level::Info, ours, 0.0, format_args!("x")), "opendm858:      0.000 INFO  x");
        // a library's line says whose it is
        assert_eq!(text(Level::Warn, "rustls::conn", 1.0, format_args!("y")), "opendm858:      1.000 WARN  rustls: y");
    }

    #[test]
    fn our_crates_are_written_from_debug_up_the_libraries_from_warn_up() {
        let m = |level, target| Metadata::builder().level(level).target(target).build();
        assert!(Sink.enabled(&m(Level::Debug, "opendm858_hal::dm858::native")));
        assert!(!Sink.enabled(&m(Level::Trace, "opendm858::app")));
        assert!(Sink.enabled(&m(Level::Warn, "mdns_sd::service_daemon")));
        assert!(!Sink.enabled(&m(Level::Info, "mdns_sd::service_daemon")));
    }
}
