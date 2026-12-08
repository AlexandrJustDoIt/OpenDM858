// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! What a key, a tap or a script line asks the meter to do ([`Action`]), and [`App::apply`], which does it.

use opendm858_dmm::{Calculation, Function, Meter, Range, Rate, Unit};
use opendm858_hal::dm858::frontend::Sim;
use opendm858_hal::dm858::range;

use crate::keyboard::{KbTarget, Keyboard};
use crate::net::NetMode;
use crate::theme::ThemeId;

use super::update::{install_package, install_update, set_boot_default};
use super::{App, Front, MenuPage, Screen, Second, ValueFont, CONT_THRESHOLD_STEPS};

/// Everything a control can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Function(Function),
    /// `AUTO` range.
    Auto,
    /// Fixed range index for the current function.
    Range(u8),
    RangeUp,
    RangeDown,
    /// Cycles `S` -> `M` -> `F`.
    Rate,
    /// Toggle the HY3131 polling dropdown (Slow/Medium/Fast) of the rate button.
    RateDropdown,
    /// Set the HY3131 polling rate from that dropdown.
    RateSet(Rate),
    /// Toggle the sensor-type dropdown (TC B..T, RTD, thermistor, user) in the Sensor function.
    SensorTypeDropdown,
    /// Set the sensor type from that dropdown.
    SensorTypeSet(opendm858_hal::dm858::sensor::SensorType),
    /// Toggle the value-size dropdown of the Display settings page.
    ValueFontDropdown,
    /// Set the main value's font size from that dropdown.
    ValueFontSet(ValueFont),
    /// Open the value-font combobox of the top bar.
    ValueFaceDropdown,
    /// Set the value font from that combobox (the index into the atlas's value faces).
    ValueFaceSet(usize),
    /// Toggle pass/fail limit testing.
    LimitToggle,
    /// Auto trigger key: toggles between running and holding.
    RunHold,
    /// Auto trigger: run again (the `Auto Trig` menu entry).
    Run,
    Single,
    Calc(Calculation),
    /// Takes the current reading as the `REL`/`dB` reference.
    Zero,
    /// Toggle relative mode: capture current reading as zero reference and enable REL, or disable REL.
    Rel,
    /// 2ND measurement: `None` switches it off, `Some` sets its function (and switches it on).
    Second(Option<Function>),
    /// The switch-over icon of the 2ND display: main and 2ND swap places.
    Swap,
    /// The beeper on or off (the state only; the meter has no beeper driver yet).
    Beeper,
    /// Boot OpenDM858 by default: sets the boot-recovery command in misc and breaks the magic
    /// of the stock boot image in p6 so the loader falls through to the recovery slot (ours);
    /// off restores "ANDROID!" and clears misc, so a normal boot gives the stock system.
    BootDefaultToggle,
    /// Install the OpenDM858 update found on the UDISK volume (opendm858-update.img, or a
    /// *.GEL/zip holding one) into the recovery slot (p10). The running system is in RAM, so
    /// writing the slot is safe; the previous slot content goes to UDISK as a backup.
    InstallUpdate,
    /// Open the file browser (the USB stick) and pick an update package by hand.
    UpdateBrowse,
    /// Enter/choose a browser entry (index into the listing).
    BrowseEntry(usize),
    /// Go to the parent directory in the browser.
    BrowseUp,
    /// Install the chosen update file (after the confirmation).
    BrowseConfirm,
    /// Close the confirmation or the browser.
    BrowseCancel,
    /// Do nothing (a tap on the background of a dialog).
    Nop,
    /// Reboot into whatever the boot flag selects (the new version after an update).
    Reboot,
    /// Shows the version line.
    About,
    /// Read raw HY3131 acquisition data (AD1/AD2) from the front end and update UI.
    ReadAd,
    /// Select a visual theme.
    Theme(ThemeId),
    /// Open the theme list (the Display page).
    ThemeDropdown,
    /// Decrease continuity threshold (Ω).
    ContThresholdDown,
    /// Increase continuity threshold (Ω).
    ContThresholdUp,
    /// Decrease display brightness (percent).
    BrightnessDown,
    /// Increase display brightness (percent).
    /// The brightness slider row: set by tapping it.
    BrightnessSlider,
    /// Set the brightness in percent (0..=100).
    BrightnessSet(u8),
    BrightnessUp,
    /// Cycle trend sample interval (Auto, 20, 50, 100, 200, 400 ms).
    TrendIntervalNext,
    /// Clear the trend and the statistics of the Math page.
    TrendClear,
    /// Toggle network mode between DHCP and Static.
    NetModeToggle,
    /// Toggle SSH server enable/disable.
    NetSshToggle,
    /// Toggle AD1 chopper (DC/ohm offset vs drift tradeoff).
    ChopToggle,
    /// Apply current network settings to the system (and save).
    NetApply,
    /// Refresh network status display.
    NetRefresh,
    /// Open the on-screen keyboard for a network field.
    KbOpen(KbTarget),
    /// Type a character on the keyboard.
    KbInput(char),
    /// Delete the last character of the keyboard buffer.
    KbDel,
    /// Clear the whole keyboard buffer.
    KbClear,
    /// Toggle the shift state of the letter keys.
    KbShift,
    /// Take the typed value and close (an invalid address keeps the keyboard open).
    KbOk,
    /// Discard the typed value and close.
    KbCancel,
    /// Toggle the number pad / QWERTY pages of the keyboard.
    KbToggleLetters,
    /// Toggle AUTO/range dropdown on the main screen.
    RangeDropdown,
    /// Toggle main menu overlay.
    MenuToggle,
    /// Open a menu page (pushes current page to stack).
    MenuOpen(MenuPage),
    /// Go back in menu stack / close menu.
    MenuBack,
    Screen(Screen),
    Back,
    /// A control of the stock panel that this debug UI does not have yet; it says so instead of doing nothing.
    Unsupported(&'static str),
}

impl App {
    pub(super) fn apply(&mut self, a: Action) -> Result<(), String> {
        match a {
            Action::Function(f) => {
                self.meter.set_function(f);
                self.screen = Screen::Main;
                self.trend.clear();
                // a reading carries the unit of the function it was taken in: drop it, or the
                // new function shows the old value with the old unit (ohms on the Sensor screen)
                self.last = None;
                self.disp_ema = None;
                self.disp_at = None;
                self.save_state();
            }
            Action::Auto => {
                self.meter.set_calculation(Calculation::None).map_err(String::from)?;
                self.meter.set_range(Range::Auto).map_err(String::from)?;
                self.range_dropdown = false;
                self.screen = Screen::Main;
            }
            Action::Range(i) => {
                self.meter.set_range(Range::Index(i)).map_err(String::from)?;
                self.range_dropdown = false;
                self.screen = Screen::Main;
            }
            Action::RangeUp => self.step_range(1)?,
            Action::RangeDown => self.step_range(-1)?,
            Action::Rate => {
                let next = match self.meter.settings().rate {
                    Rate::Slow => Rate::Medium,
                    Rate::Medium => Rate::Fast,
                    Rate::Fast => Rate::Slow,
                };
                self.meter.set_rate(next);
                self.save_state();
                self.toast = format!("Rate: {}", next.word());
            }
            Action::RateDropdown => {
                // where the manual fixes the rate (5.2 remarks) there is nothing to pick: those
                // rows run their own timing and the rate writes nothing to the chip
                if let Some(rate) = Rate::fixed_for(self.meter.settings().function) {
                    self.rate_dropdown = false;
                    self.toast = format!("rate is fixed: {}", rate.word());
                    return Ok(());
                }
                self.rate_dropdown = !self.rate_dropdown;
                if self.rate_dropdown {
                    self.range_dropdown = false;
                    self.sensor_dropdown = false;
                }
                self.menu_page = None;
                self.menu_stack.clear();
                self.screen = Screen::Main;
            }
            Action::RateSet(rate) => {
                self.meter.set_rate(rate);
                self.rate_dropdown = false;
                self.save_state();
                self.toast = format!("Rate: {}", rate.word());
            }
            Action::SensorTypeDropdown => {
                self.sensor_dropdown = !self.sensor_dropdown;
                if self.sensor_dropdown {
                    self.range_dropdown = false;
                    self.rate_dropdown = false;
                }
                self.menu_page = None;
                self.menu_stack.clear();
                self.screen = Screen::Main;
            }
            Action::SensorTypeSet(ty) => {
                self.meter.set_sensor_type(ty);
                self.sensor_dropdown = false;
                self.save_state();
                self.toast = format!("Sensor: {}", ty.name());
            }
            Action::ValueFontDropdown => {
                self.value_font_dropdown = !self.value_font_dropdown;
            }
            Action::ValueFontSet(vf) => {
                self.value_font = vf;
                self.value_font_dropdown = false;
                self.save_state();
                self.toast = format!("Value size: {}", vf.name());
            }
            Action::ValueFaceDropdown => {
                self.value_face_dropdown = !self.value_face_dropdown;
            }
            Action::ValueFaceSet(i) => {
                self.value_face_dropdown = false;
                if let Some(vf) = opendm858_render::Fonts::global().values.get(i) {
                    self.value_face = vf.name.clone();
                    self.save_state();
                    self.toast = format!("Value font: {}", vf.name);
                }
            }
            Action::RunHold => {
                let hold = !self.meter.is_holding();
                self.set_hold(hold);
            }
            Action::Run => self.set_hold(false),
            Action::Single => {
                self.meter.single();
                if let Some(s) = self.second.as_mut() {
                    s.meter.single();
                }
            }
            Action::Calc(c) => self.set_calc(c)?,
            Action::LimitToggle => {
                self.limit_on = !self.limit_on;
                if !self.limit_on { self.limit_pass = None; }
                self.save_state();
                self.toast = format!("Limit: {}", if self.limit_on { "on" } else { "off" });
            }
            Action::Zero => self.meter.zero().map_err(String::from)?,
            Action::Rel => {
                if self.meter.calculation() == Calculation::Rel {
                    self.meter.set_calculation(Calculation::None).map_err(String::from)?;
                } else {
                    // capture current reading as reference, then enable REL
                    self.meter.zero().map_err(String::from)?;
                    self.meter.set_calculation(Calculation::Rel).map_err(String::from)?;
                }
            }
            Action::Second(None) => {
                self.second = None;
                self.screen = Screen::Main;
            }
            Action::Second(Some(f)) => {
                if !self.front.is_sim() {
                    return Err("2ND is only supported with the simulated front end".into());
                }
                let input = self.front.input().unwrap_or(0.0);
                match self.second.as_mut() {
                    Some(s) => s.meter.set_function(f),
                    None => {
                        let mut s = Second { meter: Meter::new(), sim: Sim::new(), last: None };
                        s.sim.set_input(input);
                        s.meter.set_function(f);
                        self.second = Some(s);
                    }
                }
                self.screen = Screen::Main;
            }
            Action::Swap => {
                if !self.front.is_sim() {
                    return Err("2ND swap is only supported with the simulated front end".into());
                }
                let s = self.second.as_mut().ok_or("2ND is off")?;
                std::mem::swap(&mut self.meter, &mut s.meter);
                // swap front ends: main must be sim here
                match &mut self.front {
                    Front::Sim(main_sim) => std::mem::swap(main_sim, &mut s.sim),
                    #[cfg(target_os = "linux")]
                    Front::Hw(_) => return Err("2ND swap is only supported with the simulated front end".into()),
                }
                std::mem::swap(&mut self.last, &mut s.last);
            }
            Action::Beeper => {
                self.beeper = !self.beeper;
                // Don't disrupt active continuity beep output. When idle, reflect utility beeper setting in driver state.
                if !self.cont_beep_output {
                    #[cfg(target_os = "linux")]
                    {
                        const ORD_GPIO_IOC_BEEPER_STATE_SET: libc::c_ulong = 0x4004_7804;
                        let en = self.beeper;
                        if let Some(fd) = self.ord_fd() {
                            Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_STATE_SET, if en { 1 } else { 0 });
                            self.ord_state_enabled = en;
                        }
                    }
                }
                // If continuity output is active, keep driver state enabled; utility setting will be applied on next idle transition/toggle.
            }
            Action::BootDefaultToggle => {
                let want = !self.boot_default;
                match set_boot_default(want) {
                    Ok(()) => {
                        self.boot_default = want;
                        self.toast =
                            format!("Boot default: {}", if want { "OpenDM858" } else { "Stock" });
                        self.save_state();
                    }
                    Err(e) => self.toast = format!("Boot default: {e}"),
                }
            }
            Action::InstallUpdate => {
                match install_update() {
                    Ok(msg) => {
                        self.toast = format!("{msg} - rebooting");
                        std::process::Command::new("sync").status().ok();
                        #[cfg(target_os = "linux")]
                        unsafe {
                            libc::reboot(libc::LINUX_REBOOT_CMD_RESTART);
                        }
                    }
                    Err(e) => self.toast = format!("Update: {e}"),
                }
            }
            Action::UpdateBrowse => {
                self.browse_open();
                // the settings dialog would sit on top of the browser and eat every tap
                self.menu_page = None;
                self.menu_stack.clear();
                self.screen = Screen::Browse;
            }
            Action::BrowseUp => self.browse_up(),
            Action::BrowseEntry(i) => self.browse_pick(i),
            Action::BrowseConfirm => {
                if let Some(name) = self.browse_confirm.take() {
                    let path = std::path::Path::new(&self.browse_dir).join(&name);
                    match install_package(&path) {
                        Ok(msg) => {
                            // like the stock updater: install done -> the meter restarts itself
                            self.toast = format!("{msg} - rebooting");
                            std::process::Command::new("sync").status().ok();
                            #[cfg(target_os = "linux")]
                            unsafe {
                                libc::reboot(libc::LINUX_REBOOT_CMD_RESTART);
                            }
                        }
                        Err(e) => {
                            self.toast = format!("Update: {e}");
                            self.screen = Screen::Main;
                        }
                    }
                }
            }
            Action::BrowseCancel => {
                if self.browse_confirm.is_some() {
                    self.browse_confirm = None;
                } else {
                    self.screen = Screen::Main;
                }
            }
            Action::Nop => {}
            Action::Reboot => {
                self.toast = "Rebooting...".into();
                // the toast never shows on screen; sync and go
                std::process::Command::new("sync").status().ok();
                #[cfg(target_os = "linux")]
                unsafe {
                    libc::reboot(libc::LINUX_REBOOT_CMD_RESTART);
                }
            }
            Action::About => {
                // like the update browser: the settings dialog would sit on top of it
                self.menu_page = None;
                self.menu_stack.clear();
                self.screen = Screen::About;
            }
            Action::ReadAd => match self.front.read_ad_raw() {
                Ok(ad) => {
                    self.ad = Some(ad);
                    self.toast = "AD read ok".into();
                }
                Err(e) => {
                    self.ad = None;
                    self.toast = format!("AD read: {e}");
                }
            },
            Action::Theme(id) => {
                self.set_theme(id);
                self.theme_dropdown = false;
                self.screen = Screen::Main;
            }
            Action::ThemeDropdown => {
                self.theme_dropdown = !self.theme_dropdown;
            }
            Action::BrightnessSlider => {}
            Action::BrightnessSet(v) => {
                self.brightness = v.min(100);
                self.save_state();
            }
            Action::ContThresholdDown => {
                self.step_cont_threshold(-1);
                self.toast = format!("CONT threshold: {:.0} Ω", self.cont_threshold);
            }
            Action::ContThresholdUp => {
                self.step_cont_threshold(1);
                self.toast = format!("CONT threshold: {:.0} Ω", self.cont_threshold);
            }
            Action::BrightnessDown => {
                self.step_brightness(-1);
                self.toast = format!("Brightness: {}%", self.brightness);
            }
            Action::BrightnessUp => {
                self.step_brightness(1);
                self.toast = format!("Brightness: {}%", self.brightness);
            }
            Action::TrendClear => {
                self.trend.clear();
                self.trend_pending.clear();
                self.trend_last_push = None;
                self.trend_range = None;
                self.trend_hold = false;
                self.trend_block_until = None;
                self.ol_frames = 0;
                self.toast = "statistics cleared".to_string();
            }
            Action::TrendIntervalNext => {
                self.trend_ms = match self.trend_ms {
                    0 => 20,
                    20 => 50,
                    50 => 100,
                    100 => 200,
                    200 => 400,
                    _ => 0,
                };
                self.save_state();
                self.toast = format!("Trend: {}", self.trend_interval_label());
            }
            Action::NetModeToggle => {
                self.net.mode = match self.net.mode {
                    NetMode::Dhcp => NetMode::Static,
                    NetMode::Static => NetMode::Dhcp,
                };
                self.save_state();
                self.refresh_net_status();
                self.toast = format!("Network mode: {}", self.net.mode.name());
            }
            Action::NetSshToggle => {
                self.net.ssh_enabled = !self.net.ssh_enabled;
                self.save_state();
                self.refresh_net_status();
                self.toast = format!("SSH: {}", if self.net.ssh_enabled { "on" } else { "off" });
            }
            Action::ChopToggle => {
                let on = !self.meter.settings().chop;
                self.meter.set_chop(on);
                self.meter.clear_stats();
                self.save_state();
                self.toast = format!("AD1 chop: {}", if on { "on" } else { "off" });
            }
            Action::NetApply => {
                self.save_state();
                match self.net.apply_runtime() {
                    Ok(iface) => {
                        self.refresh_net_status();
                        self.toast = format!("Network applied on {iface}");
                    }
                    Err(e) => {
                        self.refresh_net_status();
                        self.toast = e;
                    }
                }
            }
            Action::NetRefresh => {
                self.refresh_net_status();
                self.toast = "Network status refreshed".into();
            }
            Action::KbOpen(target) => {
                let cur = match target {
                    KbTarget::ContThreshold => format!("{:.3}", self.cont_threshold),
                    KbTarget::LimitLo => format!("{}", self.limit_lo),
                    KbTarget::LimitHi => format!("{}", self.limit_hi),
                    t => self.net_field_mut(t).cloned().unwrap_or_default(),
                };
                self.keyboard = Some(Keyboard::new(target, cur));
            }
            Action::KbInput(c) => {
                if let Some(kb) = &mut self.keyboard {
                    if kb.shift && c.is_alphabetic() {
                        kb.shift = false;
                    }
                    kb.buf.push(c);
                }
            }
            Action::KbDel => {
                if let Some(kb) = &mut self.keyboard {
                    kb.buf.pop();
                }
            }
            Action::KbClear => {
                if let Some(kb) = &mut self.keyboard {
                    kb.buf.clear();
                }
            }
            Action::KbShift => {
                if let Some(kb) = &mut self.keyboard {
                    kb.shift = !kb.shift;
                }
            }
            Action::KbToggleLetters => {
                if let Some(kb) = &mut self.keyboard {
                    kb.letters = !kb.letters;
                }
            }
            Action::KbOk => {
                if let Some(kb) = self.keyboard.take() {
                    let value = kb.buf.trim().to_string();
                    match kb.target {
                        KbTarget::ContThreshold => match value.parse::<f64>() {
                            Ok(v) if (0.0..=1000.0).contains(&v) => {
                                self.cont_threshold = v;
                                self.save_state();
                                self.toast = format!("CONT threshold: {v:.3} Ω");
                            }
                            _ => {
                                self.keyboard = Some(kb); // out of band keeps the keyboard open
                                self.toast = "0.000 – 1000.000 Ω".into();
                            }
                        },
                        KbTarget::LimitLo => match value.parse::<f64>() {
                            Ok(v) if v.is_finite() => {
                                self.limit_lo = v;
                                self.save_state();
                                self.toast = format!("Limit low: {v}");
                            }
                            _ => {
                                self.keyboard = Some(kb);
                                self.toast = "enter a number".into();
                            }
                        },
                        KbTarget::LimitHi => match value.parse::<f64>() {
                            Ok(v) if v.is_finite() => {
                                self.limit_hi = v;
                                self.save_state();
                                self.toast = format!("Limit high: {v}");
                            }
                            _ => {
                                self.keyboard = Some(kb);
                                self.toast = "enter a number".into();
                            }
                        },
                        t => {
                            if crate::keyboard::valid_ipv4(&value) {
                                let name = t.name();
                                if let Some(field) = self.net_field_mut(t) {
                                    *field = value;
                                }
                                self.save_state();
                                self.refresh_net_status();
                                self.toast = format!("{name}: {}", self.net_field_mut(t).map(|f| f.as_str()).unwrap_or(""));
                            } else {
                                self.keyboard = Some(kb); // an invalid address keeps the keyboard open
                                self.toast = "Not an IPv4 address".into();
                            }
                        }
                    }
                }
            }
            Action::KbCancel => {
                self.keyboard = None;
            }
            Action::RangeDropdown => {
                self.range_dropdown = !self.range_dropdown;
                if self.range_dropdown {
                    self.rate_dropdown = false;
                    self.sensor_dropdown = false;
                }
                self.menu_page = None;
                self.menu_stack.clear();
                self.screen = Screen::Main;
            }
            Action::MenuToggle => {
                if self.menu_page.is_some() {
                    self.menu_page = None;
                    self.menu_stack.clear();
                } else {
                    self.menu_page = Some(MenuPage::Root);
                    self.menu_stack.clear();
                }
                self.range_dropdown = false;
                self.rate_dropdown = false;
                self.sensor_dropdown = false;
                self.value_face_dropdown = false;
                self.theme_dropdown = false;
                self.screen = Screen::Main;
            }
            Action::MenuOpen(p) => {
                if let Some(cur) = self.menu_page {
                    self.menu_stack.push(cur);
                }
                self.menu_page = Some(p);
                self.range_dropdown = false;
                self.screen = Screen::Main;
            }
            Action::MenuBack => {
                if let Some(prev) = self.menu_stack.pop() {
                    self.menu_page = Some(prev);
                } else {
                    self.menu_page = None;
                }
                self.range_dropdown = false;
            }
            Action::Screen(s) => {
                self.range_dropdown = false;
                self.menu_page = None;
                self.menu_stack.clear();
                self.screen = s;
                if s == Screen::Network {
                    self.refresh_net_status();
                }
            }
            Action::Back => {
                if self.range_dropdown {
                    self.range_dropdown = false;
                } else if self.value_face_dropdown {
                    self.value_face_dropdown = false;
                } else if self.theme_dropdown {
                    self.theme_dropdown = false;
                } else if self.menu_page.is_some() {
                    if let Some(prev) = self.menu_stack.pop() {
                        self.menu_page = Some(prev);
                    } else {
                        self.menu_page = None;
                    }
                } else {
                    self.screen = Screen::Main;
                }
            },
            Action::Unsupported(what) => return Err(format!("{what} is not in the debug UI yet")),
        }
        Ok(())
    }

    pub(super) fn set_hold(&mut self, hold: bool) {
        for m in [Some(&mut self.meter), self.second.as_mut().map(|s| &mut s.meter)].into_iter().flatten() {
            if hold {
                m.hold();
            } else {
                m.resume();
            }
        }
    }

    pub(super) fn set_calc(&mut self, c: Calculation) -> Result<(), String> {
        let s = *self.meter.settings();
        if s.range == Range::Auto && c != Calculation::None {
            return Err("math is off in AUTO range".into());
        }
        if matches!(c, Calculation::Db | Calculation::Dbm) && s.function.unit() != Unit::Volt {
            return Err("dB and dBm are for voltage only".into());
        }
        self.meter.set_calculation(c).map_err(String::from)
    }

    /// Moves the fixed range by `d` steps, starting from the range the last reading was taken on in AUTO.
    pub(super) fn step_range(&mut self, d: i32) -> Result<(), String> {
        let f = self.meter.settings().function;
        let count = range::range_count(f.wire()) as i32;
        if count == 0 {
            return Err(format!("{} has no range table yet", f.name()));
        }
        let cur = match self.meter.settings().range {
            Range::Index(i) => i as i32,
            Range::Auto => match self.last.map(|r| r.range) {
                Some(Range::Index(i)) => i as i32,
                _ => 0,
            },
        };
        let next = (cur + d).clamp(0, count - 1) as u8;
        self.meter.set_range(Range::Index(next)).map_err(String::from)
    }

    pub(super) fn apply_brightness(&self) {
        if cfg!(test) {
            return;
        }
        let _ = opendm858_hal::dm858::brightness::set_brightness_percent(self.brightness as i32);
    }

    pub(super) fn step_brightness(&mut self, dir: i32) {
        let cur = self.brightness as i32;
        let next = (cur + dir * 10).clamp(1, 100) as u8;
        self.brightness = next;
        self.apply_brightness();
        self.save_state();
    }

    pub(super) fn step_cont_threshold(&mut self, dir: i32) {
        const STEPS: [f64; 10] = CONT_THRESHOLD_STEPS;
        let cur = self.cont_threshold;
        let mut idx = STEPS
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (cur - **a).abs().partial_cmp(&(cur - **b).abs()).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i as i32)
            .unwrap_or(3);
        idx = (idx + dir).clamp(0, STEPS.len() as i32 - 1);
        self.cont_threshold = STEPS[idx as usize];
        self.save_state();
    }
}
