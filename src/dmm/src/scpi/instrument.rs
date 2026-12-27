// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What SCPI needs from the meter it drives.
//!
//! The executor reads the measurement core (its snapshot, its reading memory) and runs the trigger model on it
//! directly; every setting the meter's owner also keeps - the function, the range, the math, the beeper, the units -
//! goes through [`Instrument::apply`], so the owner changes it the way its own controls do and the screen, the saved
//! settings and SCPI never disagree.

use crate::core::config::FilterSpec;
use crate::core::limits::Limits;
use crate::core::math::Calculation;
use crate::core::runtime::Core;
use crate::core::sensor::SensorParams;
pub use crate::settings::TempUnit;
use crate::settings::{Function, InputZ, Range, Rate};
use opendm858_hal::dm858::sensor::SensorType;

use super::error::Result;

/// A setting SCPI changes, through the meter's owner.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// The function; the same one again changes nothing. Autorange on, math and REL off, as the panel's key.
    Function(Function),
    Range(Range),
    Rate(Rate),
    /// The counter's gate, frequency's and period's rate.
    Gate(Rate),
    /// REL on (on the reading on show, or on a value given just before) or off.
    Rel(bool),
    /// REL's value as given, used when REL goes on; `None`: the reading on show.
    Reference(Option<f64>),
    Calc(Calculation),
    /// dB's reference in dBm, and the reference resistance of dB and dBm.
    DbRef(f64),
    DbmOhm(f64),
    Limits(Limits),
    Filter(FilterSpec),
    InputZ(InputZ),
    /// The converter's input chopper: autozero.
    Chop(bool),
    Sensor(SensorType),
    SensorParams(SensorParams),
    Beeper(bool),
    TempUnit(TempUnit),
    /// The read-out on (`DISPlay ON`) or blanked.
    Display(bool),
    /// LXI identify: the meter shows that it is the one being looked for.
    Identify(bool),
    /// mDNS on or off, and its service name.
    Mdns(bool),
    MdnsName(String),
}

/// Settings the meter's owner keeps that the core does not know.
#[derive(Clone, Debug, PartialEq)]
pub struct Owned {
    pub beeper: bool,
    pub display: bool,
    /// The mains frequency, Hz (one power-line cycle is its period).
    pub line_hz: f64,
    pub identify: bool,
    pub mdns: bool,
    /// The mDNS service name asked for, and the one in use (another may have had it).
    pub mdns_name: String,
    pub mdns_resolved: String,
    /// The mDNS host name in use (`dm858-1234.local`).
    pub mdns_host: String,
}

impl Default for Owned {
    fn default() -> Self {
        Self {
            beeper: true,
            display: true,
            line_hz: 50.0,
            identify: false,
            mdns: true,
            mdns_name: String::new(),
            mdns_resolved: String::new(),
            mdns_host: String::new(),
        }
    }
}

/// What `*IDN?` says, field by field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub manufacturer: String,
    pub model: String,
    pub serial: String,
    pub firmware: String,
}

/// The network as the meter has it now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lan {
    pub hostname: String,
    pub domain: String,
    pub ip: String,
    pub mask: String,
    pub gateway: String,
    pub dns: Vec<String>,
    pub mac: String,
    pub dhcp: bool,
}

/// Who controls the meter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RemoteMode {
    /// The front panel and the touch screen.
    #[default]
    Local,
    /// A program: the panel is locked but for LOCAL.
    Remote,
    /// A program that locked LOCAL out too.
    Lockout,
}

/// A screen image format for `HCOPy:SDUMp:DATA?`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageFormat {
    #[default]
    Png,
    Bmp,
}

/// The meter, as SCPI drives it.
pub trait Instrument {
    /// The measurement core.
    fn core(&self) -> &dyn Core;
    /// Changes a setting the way the meter's own controls do; refused with a SCPI error.
    fn apply(&mut self, change: Change) -> Result<()>;
    /// The owner's settings.
    fn owned(&self) -> Owned;
    /// One beep (`SYSTem:BEEPer`).
    fn beep(&mut self);
    /// The screen as an image.
    fn screen(&mut self, format: ImageFormat) -> Result<Vec<u8>>;
    fn identity(&self) -> Identity;
    fn lan(&self) -> Lan;
    /// Who controls the meter now: the owner shows it and locks the panel.
    fn set_remote(&mut self, mode: RemoteMode);
    /// The date and time now, local: `(year, month, day, hour, minute, second)`.
    fn now(&self) -> (i32, u32, u32, u32, u32, f64);
    /// Sets the clock (`SYSTem:DATE`, `SYSTem:TIME`).
    fn set_now(&mut self, date: Option<(i32, u32, u32)>, time: Option<(u32, u32, f64)>) -> Result<()>;
    /// Seconds since the meter started.
    fn uptime_s(&self) -> u64;
}
