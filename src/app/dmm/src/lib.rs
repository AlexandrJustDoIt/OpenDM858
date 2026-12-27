// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Measurement domain of the Rigol DM858.
//!
//! The crate is platform independent: [`Function`], [`Range`] and [`Rate`] mirror the values the stock app sends to its
//! hardware daemon; [`core`] is the measurement core - the acquisition that owns the front end, the readings, their
//! memory and statistics, the user calculations the app offers (`REL`, `dB`, `dBm`, min/max/average) - and the
//! one source of every number the meter shows or answers; [`scpi`] is the language a program drives the meter with
//! (Keysight's Truevolt commands, or the 34401A's).
//!
//! Hardware access is behind `opendm858_hal::dm858::frontend::Converter`, so the whole crate runs and is tested on a
//! PC.

#![forbid(unsafe_code)]

pub mod accuracy;
pub mod core;
pub mod reading;
pub mod scpi;
pub mod settings;
pub mod warmup;

pub use crate::core::math::Calculation;
pub use crate::core::trigger::Source as TriggerSource;
pub use reading::{scpi_number, Reading, Unit};
pub use settings::{Function, InputZ, Range, Rate, Settings};
pub use warmup::{Warmup, WarmupState};
