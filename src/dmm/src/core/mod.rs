// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The measurement core: the one source of every number the meter shows, logs or answers.
//!
//! One acquisition owns the front end and emits a gap-free stream of [`Reading`]s - each one conversion or one rate
//! block, never duplicated and never silently lost - carrying its time, its aperture, the configuration it was taken in
//! and its status. Nothing outside the core changes a value: the screen, SCPI, the statistics, the trend, the
//! histogram, the CSV export, the limits and the continuity beeper are views of the stream, of the statistics and of
//! the reading memory.
//!
//! The modules, from the ground up: [`reading`] (the record and its status), [`config`] (what a reading was taken in),
//! [`ranges`] (overload and autorange from one table), [`timing`] (the rate windows), [`math`] (the calculations, as
//! views), [`stats`] (the statistics since a clear), [`limits`] (pass/fail and continuity), [`format`](mod@format)
//! (SCPI and the overload and no-data conventions), [`sensor`] (temperature from a sensor's EMF or resistance),
//! [`filter`] (the user's averaging filter), [`trigger`] (the trigger model), [`acquire`] (the acquisition that owns
//! the front end and emits the readings), [`memory`] (the ring of readings, read without locks), [`columns`] (a chart's
//! view of it), [`energy`] (the power functions' energy), [`instrument`] (commands, statistics, the calculation,
//! snapshots, and a stepper on the caller's clock) and [`runtime`] (the instrument on its own thread).

pub mod acquire;
pub mod bar;
pub mod beeper;
pub mod columns;
pub mod config;
pub mod csv;
pub mod curve;
pub mod energy;
pub mod filter;
pub mod format;
pub mod instrument;
pub mod limits;
pub mod math;
pub mod memory;
pub mod ranges;
pub mod reading;
pub mod runtime;
pub mod sensor;
pub mod stats;
pub mod timing;
pub mod trigger;

pub use reading::{Reading, Status};
