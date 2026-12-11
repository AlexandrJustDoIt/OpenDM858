// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The beeper: continuity, diode and limit beeps, through the stock ord_gpio_ctl driver.

use opendm858_dmm::Function;

use super::App;

impl App {
    #[cfg(target_os = "linux")]
    pub(super) fn ord_fd(&mut self) -> Option<std::os::unix::io::RawFd> {
        use std::os::unix::io::AsRawFd;
        if self.ord_gpio.is_none() {
            self.ord_gpio = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open("/dev/ord_gpio_ctl")
                .ok();
        }
        self.ord_gpio.as_ref().map(|f| f.as_raw_fd())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn ord_ioctl_fd(fd: std::os::unix::io::RawFd, cmd: libc::c_ulong, arg: libc::c_ulong) {
        unsafe {
            let _ = libc::ioctl(fd, cmd as _, arg);
        }
    }

    /// Continuity beeps: the raw samples see the probes touch, or the hold of a quick touch runs (`cont_sample`).
    pub(super) fn continuity_active(&self) -> bool {
        self.meter.settings().function == Function::Cont && self.cont_beep_wanted(self.clock.now())
    }

    /// Continuity is beeping now (the screen shows it too: a PC has no buzzer).
    pub fn cont_beeping(&self) -> bool {
        self.continuity_active()
    }

    pub(super) fn diode_low_continuity(&self) -> bool {
        if self.meter.settings().function != Function::Diode {
            return false;
        }
        let Some(r) = self.last.as_ref() else { return false };
        if r.overload || !r.value.is_finite() {
            return false;
        }
        let v = r.raw;
        if !v.is_finite() {
            return false;
        }
        if self.cont_beep_output {
            (0.0..0.040).contains(&v)
        } else {
            (0.0..0.030).contains(&v)
        }
    }

    pub(super) fn diode_good_forward(&self) -> bool {
        if self.meter.settings().function != Function::Diode {
            return false;
        }
        let Some(r) = self.last.as_ref() else { return false };
        if r.overload || !r.value.is_finite() {
            return false;
        }
        let v = r.raw;
        if !v.is_finite() {
            return false;
        }
        if self.diode_beep_range == 1 {
            (0.025..2.05).contains(&v)
        } else {
            (0.030..2.0).contains(&v)
        }
    }

    /// The game's beeper: a note at its pitch (the driver's frequency ioctl: OpenDM858's own, a driver without it
    /// keeps its 2 kHz), or quiet - then back at the stock pitch for the continuity beep and the others.
    pub(super) fn game_beeper(&mut self, note: Option<u32>) {
        #[cfg(target_os = "linux")]
        {
            const ORD_GPIO_IOC_BEEPER_STATE_SET: libc::c_ulong = 0x4004_7804;
            const ORD_GPIO_IOC_BEEPER_SWITCH: libc::c_ulong = 0x4004_7808;
            const ORD_GPIO_IOC_BEEPER_FREQ: libc::c_ulong = 0x4004_7809;
            if let Some(fd) = self.ord_fd() {
                if note.is_some() && !self.ord_state_enabled {
                    Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_STATE_SET, 1);
                    self.ord_state_enabled = true;
                }
                match note {
                    Some(hz) => {
                        Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_FREQ, hz as libc::c_ulong);
                        Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_SWITCH, 1);
                    }
                    None => {
                        Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_SWITCH, 0);
                        Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_FREQ, 0);
                    }
                }
            }
        }
        // the continuity beep starts again from quiet after the game
        self.cont_beep_output = false;
        let _ = note;
    }

    pub(super) fn update_continuity_beep(&mut self) {
        // the game plays on the beeper meanwhile
        if self.game.is_some() {
            return;
        }
        let func = self.meter.settings().function;
        if func == Function::Diode {
            let low = self.diode_low_continuity();
            let good = !low && self.diode_good_forward();

            // <0.030V: continuous beep like CONT.
            if low != self.cont_beep_output {
                self.cont_beep_output = low;
                #[cfg(target_os = "linux")]
                {
                    const ORD_GPIO_IOC_BEEPER_STATE_SET: libc::c_ulong = 0x4004_7804;
                    const ORD_GPIO_IOC_BEEPER_SWITCH: libc::c_ulong = 0x4004_7808;
                    if let Some(fd) = self.ord_fd() {
                        if low && !self.ord_state_enabled {
                            Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_STATE_SET, 1);
                            self.ord_state_enabled = true;
                        }
                        Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_SWITCH, if low { 1 } else { 0 });
                    }
                }
            }

            // 0.030V..2.0V: single short beep on entry.
            if !good {
                self.diode_beep_range = 0;
            } else if self.diode_beep_range == 0 && !low {
                self.diode_beep_range = 1;
                #[cfg(target_os = "linux")]
                {
                    const ORD_GPIO_IOC_BEEPER_STATE_SET: libc::c_ulong = 0x4004_7804;
                    const ORD_GPIO_IOC_BEEPER_TEST: libc::c_ulong = 0x7807;
                    if let Some(fd) = self.ord_fd() {
                        if !self.ord_state_enabled {
                            Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_STATE_SET, 1);
                            self.ord_state_enabled = true;
                        }
                        Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_TEST, 0);
                    }
                }
            }
            return;
        }

        // Leaving DIODE: allow a fresh single beep next time.
        self.diode_beep_range = 0;

        let active = self.continuity_active();
        if active == self.cont_beep_output {
            return;
        }
        self.cont_beep_output = active;
        #[cfg(target_os = "linux")]
        {
            const ORD_GPIO_IOC_BEEPER_STATE_SET: libc::c_ulong = 0x4004_7804;
            const ORD_GPIO_IOC_BEEPER_SWITCH: libc::c_ulong = 0x4004_7808;
            if let Some(fd) = self.ord_fd() {
                if active {
                    // Stock toggles beeper via SWITCH on transitions; ensure driver state is enabled once.
                    if !self.ord_state_enabled {
                        Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_STATE_SET, 1);
                        self.ord_state_enabled = true;
                    }
                    Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_SWITCH, 1);
                } else {
                    // Stock-like: SWITCH-only off transition. Keep state enabled for fast future toggles;
                    // utility beeper setting changes will explicitly update STATE_SET when needed.
                    Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_SWITCH, 0);
                    // let limit re-assert its beep if it is failing
                    self.limit_beep_output = false;
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = active;
            if !active { self.limit_beep_output = false; }
        }
    }

    pub(super) fn update_limit(&mut self) {
        if !self.limit_on {
            self.limit_pass = None;
            if self.limit_beep_output {
                self.limit_beep_output = false;
                if !self.cont_beep_output && self.diode_beep_range == 0 {
                    #[cfg(target_os = "linux")]
                    {
                        const ORD_GPIO_IOC_BEEPER_SWITCH: libc::c_ulong = 0x4004_7808;
                        if let Some(fd) = self.ord_fd() {
                            Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_SWITCH, 0);
                        }
                    }
                }
            }
            return;
        }
        let pass: Option<bool> = match self.last.as_ref() {
            Some(r) if !r.overload && r.value.is_finite() => {
                let v = r.value;
                let (lo, hi) = if self.limit_lo <= self.limit_hi { (self.limit_lo, self.limit_hi) } else { (self.limit_hi, self.limit_lo) };
                Some(v >= lo && v <= hi)
            }
            _ => None,
        };
        let pass_opt = pass;
        self.limit_pass = pass_opt;

        // Beep on FAIL (out of limit), but don't fight continuity/diode beeper.
        let want_beep = matches!(pass_opt, Some(false));
        if want_beep == self.limit_beep_output { return; }
        self.limit_beep_output = want_beep;
        // only drive GPIO when continuity isn't actively beeping
        if self.cont_beep_output || self.diode_beep_range != 0 { return; }
        #[cfg(target_os = "linux")]
        {
            const ORD_GPIO_IOC_BEEPER_STATE_SET: libc::c_ulong = 0x4004_7804;
            const ORD_GPIO_IOC_BEEPER_SWITCH: libc::c_ulong = 0x4004_7808;
            if let Some(fd) = self.ord_fd() {
                if want_beep && !self.ord_state_enabled {
                    Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_STATE_SET, 1);
                    self.ord_state_enabled = true;
                }
                Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_SWITCH, if want_beep { 1 } else { 0 });
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = want_beep;
        }
    }

    pub(super) fn check_continuity(&mut self) {
        self.update_continuity_beep();
    }
}
