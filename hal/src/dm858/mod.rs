// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! DM858 hardware layer: front panel UART, HY3131 front-end interface, range tables.
//!
//! The DM858 is an Allwinner A40i-H (mainline R40) meter with an HY3131 front end. Unlike the DHO800/DHO900 there is no
//! FPGA; the stock Android app reads measurements from a local daemon and talks to the front-panel MCU itself over
//! `/dev/ttyS3`. What the reverse engineering established is documented in `docs/dm858.md`.
//!
//! This module stays free of board policy: it only encodes frames, describes ranges and defines the [`frontend::FrontEnd`]
//! interface. The measurement engine and SCPI live in `opendm858-dmm` (crate `dmm/`), the network transports in
//! `opendm858-remote` (`remote/`).

pub mod adapter;
pub mod brightness;
pub mod calibration;
pub mod cap;
pub mod conversion;
pub mod frontend;
pub mod model;
pub mod native;
pub mod panel;
pub mod power;
pub mod range;
pub mod sensor;
pub mod sim;
pub mod stock_config;
pub mod tc_forward;
// generated from the NIST tables (see its header), with the curves named as the sensor types are (TcB, ...)
#[allow(non_upper_case_globals)]
pub mod tc_tables;
pub mod thermal;
pub mod timing;
pub mod tmp275;

#[cfg(target_os = "linux")]
pub mod stock_hw;
