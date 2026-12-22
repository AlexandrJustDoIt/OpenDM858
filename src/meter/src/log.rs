// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter's log: a line a message on stderr, which the boot sends to the console and to /tmp/opendm858.log -
//! `opendm858:   1234.567 WARN the message`: the seconds since the app started (the clock may not be set yet, this
//! one always runs), how to take it, then the words.
//!
//! - **ERROR**: something was lost or did not happen (a setting not saved, the display gone, a frame to the panel's
//!   controller not sent).
//! - **WARN**: something did not go as it should and the meter carries on (an update check that failed, a stick that
//!   dropped off).
//! - **INFO**: what the meter did (a server started, the wire moved, an update found).
//!
//! The macros are named as the `log` crate's, so the meter could hand its lines to that crate one day by changing
//! where they come from. Command-line answers (`--script`, `--update-check`) are not log lines: they stay on stdout.

use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();

/// How a log line is to be taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Error,
    Warn,
    Info,
}

impl Level {
    fn word(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
        }
    }
}

/// Starts the log's clock: the first line's time counts from here (called first thing in `main`).
pub fn start() {
    START.get_or_init(Instant::now);
}

/// The line as it is written, without the newline.
fn text(level: Level, at: f64, args: std::fmt::Arguments<'_>) -> String {
    format!("opendm858: {at:10.3} {:<5} {args}", level.word())
}

/// Writes a line (the macros below call this).
pub fn line(level: Level, args: std::fmt::Arguments<'_>) {
    let at = START.get_or_init(Instant::now).elapsed().as_secs_f64();
    eprintln!("{}", text(level, at, args));
}

/// Something was lost or did not happen.
macro_rules! error {
    ($($arg:tt)*) => { $crate::log::line($crate::log::Level::Error, format_args!($($arg)*)) };
}

/// Something did not go as it should, and the meter carries on.
macro_rules! warn {
    ($($arg:tt)*) => { $crate::log::line($crate::log::Level::Warn, format_args!($($arg)*)) };
}

/// What the meter did.
macro_rules! info {
    ($($arg:tt)*) => { $crate::log::line($crate::log::Level::Info, format_args!($($arg)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_when_how_and_what() {
        assert_eq!(
            text(Level::Warn, 12.3456, format_args!("the wire on {}: {}", "eth1", "down")),
            "opendm858:     12.346 WARN  the wire on eth1: down"
        );
        assert_eq!(text(Level::Info, 0.0, format_args!("x")), "opendm858:      0.000 INFO  x");
    }
}
