// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! SCPI: the language a program drives the meter with, over the network.
//!
//! The layers, each tested on its own:
//! - [`lex`]: the program message of IEEE 488.2 chapter 7 - where messages end, their units, headers and parameters;
//! - [`param`]: parameters as a command takes them - numbers in units, booleans, choices, strings;
//! - [`tree`]: commands written as Keysight's references write them, and the table a header is looked up in;
//! - [`status`]: the IEEE 488.2 status model with each session's error queue and registers;
//! - [`format`](mod@format): responses as Keysight's meters write them;
//! - [`error`]: the standard errors;
//! - [`exec`]: the executor - every session's messages through one parser, the queries that wait for readings;
//! - [`model`]: what SCPI keeps beside the meter: each function's settings, the trigger, the reading memory;
//! - [`instrument`]: what SCPI needs from the meter, which its owner provides;
//! - [`truevolt`] and [`hp34401a`]: the two languages' commands, [`common`] what they share;
//! - [`reference`](mod@reference): `docs/scpi.md`'s command reference, written from the tables.
//!
//! The language follows Keysight's Truevolt meters (34460A/61A/65A/70A), which the DM858's own guide copies; the
//! classic 34401A is the other language a meter can speak.

pub mod common;
pub mod error;
pub mod exec;
pub mod format;
pub mod hp34401a;
pub mod instrument;
pub mod lex;
pub mod model;
pub mod param;
pub mod reference;
pub mod status;
pub mod tree;
pub mod truevolt;

pub use error::{Error, Result};
pub use exec::{Executor, Input, Output, SessionId};
pub use instrument::{Change, Identity, ImageFormat, Instrument, Lan, Owned, RemoteMode, TempUnit};
pub use model::Language;

#[cfg(test)]
mod tests;
