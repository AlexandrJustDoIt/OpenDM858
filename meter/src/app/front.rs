// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The front end the meter measures with: the simulator or the stock hardware.

use opendm858_hal::dm858::frontend::{AdRaw, FrontEnd, Sim};

#[cfg(target_os = "linux")]
use opendm858_hal::dm858::stock_hw::{ActuationPolicy, Noop595, Shift595, StockFrontEnd, Sysfs595};

/// Measurement front end: simulator or real hardware.
pub enum Front {
    Sim(Sim),
    // boxed: the hardware front end is many times the simulator's size
    #[cfg(target_os = "linux")]
    Hw(Box<StockFrontEnd<Box<dyn Shift595>>>),
}

impl Front {
    pub fn sim_default() -> Self {
        let mut sim = Sim::new();
        sim.set_input(0.099_996);
        Front::Sim(sim)
    }

    #[cfg(target_os = "linux")]
    pub fn hardware(spi_path: &str, actuate_hy3131: bool, actuate_595: bool) -> Result<Self, String> {
        let policy = ActuationPolicy { hy3131: actuate_hy3131, shift595: actuate_595 };
        let shift: Box<dyn Shift595> = if actuate_595 {
            match Sysfs595::new_default() {
                Ok(s) => Box::new(s),
                Err(e) => return Err(format!("cannot init 595 sysfs GPIO (PE8/9/10): {e}")),
            }
        } else {
            Box::new(Noop595::default())
        };
        let hw = StockFrontEnd::open_boxed(spi_path, shift, policy)
            .map_err(|e| format!("cannot open SPI {spi_path}: {e}"))?;
        Ok(Front::Hw(Box::new(hw)))
    }

    pub fn is_sim(&self) -> bool {
        matches!(self, Front::Sim(_))
    }

    pub fn set_input(&mut self, v: f64) -> Result<(), String> {
        match self {
            Front::Sim(s) => {
                s.set_input(v);
                Ok(())
            }
            #[cfg(target_os = "linux")]
            Front::Hw(_) => Err("input is only supported with the simulated front end".into()),
        }
    }

    pub fn input(&self) -> Option<f64> {
        match self {
            Front::Sim(s) => Some(s.input()),
            #[cfg(target_os = "linux")]
            Front::Hw(_) => None,
        }
    }

    pub fn read_ad_raw(&mut self) -> Result<AdRaw, opendm858_hal::dm858::frontend::FrontEndError> {
        match self {
            Front::Sim(s) => s.read_ad_raw(),
            #[cfg(target_os = "linux")]
            Front::Hw(h) => h.read_ad_raw(),
        }
    }

    /// Debug: applies an arbitrary HY3131 row + 595 byte (`rawcfg` experiments).
    pub fn apply_raw(&mut self, row: [u8; 52], byte: u8) -> Result<(), opendm858_hal::dm858::frontend::FrontEndError> {
        match self {
            Front::Sim(s) => s.apply_raw(row, byte),
            #[cfg(target_os = "linux")]
            Front::Hw(h) => h.apply_raw(row, byte),
        }
    }

    /// Debug: one HY3131 register write/read (`reg` experiments).
    pub fn write_reg(&mut self, reg: u8, val: u8) -> Result<(), opendm858_hal::dm858::frontend::FrontEndError> {
        match self {
            Front::Sim(s) => s.write_reg(reg, val),
            #[cfg(target_os = "linux")]
            Front::Hw(h) => h.write_reg(reg, val),
        }
    }

    pub fn read_reg(&mut self, reg: u8) -> Result<u8, opendm858_hal::dm858::frontend::FrontEndError> {
        match self {
            Front::Sim(s) => s.read_reg(reg),
            #[cfg(target_os = "linux")]
            Front::Hw(h) => h.read_reg(reg),
        }
    }

    pub fn hw_last_error(&self) -> Option<&str> {
        #[cfg(target_os = "linux")]
        {
            match self {
                Front::Hw(h) => h.last_error.as_deref(),
                _ => None,
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }

    pub fn hw_last_debug(&self) -> Option<&str> {
        #[cfg(target_os = "linux")]
        {
            match self {
                Front::Hw(h) => h.last_debug.as_deref(),
                _ => None,
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }
}

impl FrontEnd for Front {
    fn configure(&mut self, config: opendm858_hal::dm858::frontend::Config) -> Result<(), opendm858_hal::dm858::frontend::FrontEndError> {
        match self {
            Front::Sim(s) => s.configure(config),
            #[cfg(target_os = "linux")]
            Front::Hw(h) => h.configure(config),
        }
    }

    fn read(&mut self) -> Result<Option<opendm858_hal::dm858::frontend::RawReading>, opendm858_hal::dm858::frontend::FrontEndError> {
        match self {
            Front::Sim(s) => s.read(),
            #[cfg(target_os = "linux")]
            Front::Hw(h) => h.read(),
        }
    }

    fn config(&self) -> opendm858_hal::dm858::frontend::Config {
        match self {
            Front::Sim(s) => s.config(),
            #[cfg(target_os = "linux")]
            Front::Hw(h) => h.config(),
        }
    }

    fn read_ad_raw(&mut self) -> Result<AdRaw, opendm858_hal::dm858::frontend::FrontEndError> {
        Front::read_ad_raw(self)
    }
}
