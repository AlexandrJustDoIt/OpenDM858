// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! What a key, a tap or a script line asks the meter to do ([`Action`]), and [`App::apply`], which does it.

use opendm858_dmm::{Calculation, Function, Range, Rate, Unit};
use opendm858_hal::dm858::frontend::{Debug, DebugReply};
use opendm858_hal::dm858::range;

use crate::keyboard::{KbPage, KbTarget, Keyboard};
use crate::net::NetMode;
use crate::theme::ThemeId;

use super::boot::{self, BootDisk};
use super::update::{install_package, usb_roots};
use super::{App, ListKind, MenuPage, Overlay, Screen, Second, Section, TrendScale, TrendSpan, CONT_THRESHOLD_STEPS};

/// Everything a control can do.
#[derive(Clone, Copy, Debug, PartialEq)]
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
    /// The beeper on or off (the curtain's switch, Utility > Beeper): off, nothing sounds.
    Beeper,
    /// Boot OpenDM858 by default: sets the boot-recovery command in misc and breaks the magic
    /// of the stock boot image in p6 so the loader falls through to the recovery slot (ours);
    /// off restores "ANDROID!" and clears misc, so a normal boot gives the stock system.
    BootDefaultToggle,
    /// Let a browser on the network use the meter - touches, commands, uploads (System > Remote control); the
    /// screen itself is served either way. The server runs in `live`; on the PC and in scripts this only keeps the
    /// setting.
    RemoteToggle,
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
    /// The curtain: opened or shut by its handle.
    CurtainToggle,
    /// A finger on the curtain's handle, at this line of the screen: it came down, it is there now, and it left -
    /// lifted (`true`) or lost. The sheet follows it (`sheet.rs`).
    CurtainPullStart(i16),
    CurtainPull(i16),
    CurtainPullEnd(bool),
    /// A status tile of the curtain: its details open in the messages' place, or go when they are open.
    CurtainPane(super::Pane),
    /// A pane's CLOSE: the messages again.
    CurtainPaneClose,
    /// The messages' CLEAR ALL: the events go, what holds stays.
    MessagesClear,
    /// The curtain's Touch lock: the touch screen takes nothing but a hold on the handle.
    TouchLock,
    /// The handle was held for two seconds: touch works again.
    TouchUnlock,
    /// The curtain's Screenshot: the screen without the curtain, to the USB stick.
    Screenshot,
    /// The curtain's Logging, and its message's STOP: every reading to a file on the stick, until stopped.
    LogToggle,
    /// TAKE BACK, of the message that a browser has the controls: remote control is blocked.
    RemoteTakeBack,
    /// The USB stick's EJECT.
    UsbEject,
    /// The Power pane's buttons: a first tap arms one for three seconds, a second does it.
    PowerRestart,
    PowerDown,
    /// Do nothing (a tap on the background of a dialog).
    Nop,
    /// Close the top list: a tap outside it.
    Dismiss,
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
    /// The brightness slider row: set by tapping it.
    BrightnessSlider,
    /// Set the brightness in percent (0..=100) and keep it.
    BrightnessSet(u8),
    /// The brightness while a finger moves the slider: shown at once, kept when the finger lifts (`BrightnessSet`).
    BrightnessPreview(u8),
    /// The trend's spans, from the Display page.
    TrendSpanDropdown,
    /// Show this span of time in the trend, and keep it.
    TrendSpanSet(TrendSpan),
    /// Clear the trend and the statistics of the Math page.
    TrendClear,
    /// A tab of the section under the reading: the view it shows.
    Section(Section),
    /// A tap on the trend chart, `x` pixels from its left on a chart `width` wide: it stops there with a cursor.
    TrendTap { x: i32, width: i32 },
    /// A drag on the trend chart, `dx` pixels to the right on a chart `width` wide: it looks further back.
    TrendPan { dx: i32, width: i32 },
    /// The trend follows the readings again.
    TrendLive,
    /// Two fingers across the trend: `steps` spans shorter (apart) or longer, about column `x` of a chart `width` wide.
    TrendSpanStep { steps: i32, x: i32, width: i32 },
    /// Two fingers up and down the trend: its value axis from `lo` to `hi` (as shown), until a reset or another scale.
    TrendAxis { lo: f64, hi: f64 },
    /// System > Updates: a look for a newer release now.
    UpdateCheck,
    /// System > Updates: the channel list, and a channel from it (then a look on it).
    UpdateChannelDropdown,
    UpdateChannelSet(crate::ota::Channel),
    /// System > Updates: the look after each start on or off.
    UpdateAtStartToggle,
    /// The popup or System > Updates: the release on offer downloaded and checked, then the install question.
    UpdateDownload,
    /// The popup: away until the next start.
    UpdateLater,
    /// The popup or System > Updates: the release's notes; and back from them.
    UpdateNotes,
    NotesBack,
    /// The trend's value scales, from the Display page.
    TrendScaleDropdown,
    TrendScaleSet(TrendScale),
    /// The filters, from the Display page; one of `FILTERS`.
    FilterDropdown,
    FilterSet(u8),
    /// Toggle network mode between DHCP and Static.
    NetModeToggle,
    /// Toggle SSH server enable/disable.
    NetSshToggle,
    /// Toggle WiFi (a USB dongle) on and off; the network to join is set in the WiFi page, connected with Apply.
    WifiToggle,
    /// Open the list of networks the dongle sees (scans first); its last row types the SSID by hand.
    WifiSsidDropdown,
    /// Set the SSID from that list (an index into the scan).
    WifiSsidSet(usize),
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
    /// Switch the keyboard to a page: the number pad (123), QWERTY (ABC) or the symbols pad (Sym).
    KbPage(KbPage),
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

/// How long a button of the Power pane stays armed after its first tap.
pub const ARMED: std::time::Duration = std::time::Duration::from_secs(3);
/// How long the curtain stays open when nothing on it is touched.
pub const CURTAIN_IDLE: std::time::Duration = std::time::Duration::from_secs(60);
/// How long the handle is held to unlock the touch screen.
/// What a locked touch screen says to a finger, and when it locks.
pub const LOCKED: &str = "Touch is locked: hold the handle for 2 s to unlock";
pub const UNLOCK_HOLD: std::time::Duration = std::time::Duration::from_secs(2);

impl App {
    /// Restarts the meter through `/sbin/reboot`: the shutdown stops this app, puts everything on the eMMC and asks the
    /// front-panel MCU to power-cycle the whole meter (kernel/sunxi/meter-power.sh), so whatever starts next - the
    /// stock included - finds the panel as at power-on. Never on a PC.
    fn restart_meter(&mut self) {
        self.leave("Reboot", "/sbin/reboot");
    }

    /// Shuts the meter down through `/sbin/poweroff`: as a restart, but the MCU is asked to switch the meter off (its
    /// power key starts it again).
    fn shut_down_meter(&mut self) {
        self.leave("Shut down", "/sbin/poweroff");
    }

    /// Runs the command that ends this system (a log that runs is closed first: the shutdown would cut it).
    fn leave(&mut self, what: &str, command: &str) {
        if self.meter.is_sim() {
            self.toast = format!("{what}: only on the meter, not with the simulated front end");
            return;
        }
        if self.is_logging() {
            let _ = self.toggle_log();
        }
        match std::process::Command::new(command).status() {
            Ok(s) if s.success() => {}
            Ok(s) => self.toast = format!("{what}: {command} failed ({s})"),
            Err(e) => self.toast = format!("{what}: {command}: {e}"),
        }
    }

    /// A button of the Power pane: armed by a first tap, done by a second within [`ARMED`]; a tap on the other one
    /// arms that instead.
    fn power(&mut self, down: bool) {
        let now = self.clock.now();
        match self.power_armed {
            Some((armed, since)) if armed == down && now.duration_since(since) < ARMED => {
                self.power_armed = None;
                if down {
                    self.toast = "Shutting down...".into();
                    self.shut_down_meter();
                } else {
                    self.toast = "Rebooting...".into();
                    self.restart_meter();
                }
            }
            _ => self.power_armed = Some((down, now)),
        }
    }

    pub(super) fn apply(&mut self, a: Action) -> Result<(), String> {
        match a {
            Action::Function(f) => {
                // pressing the function the meter is in changes nothing: the trend and the read-out stay
                if f != self.meter.settings().function {
                    self.meter.set_function(f);
                    // a reading carries the unit of the function it was taken in: drop it, or the
                    // new function shows the old value with the old unit (ohms on the Sensor screen)
                    self.last = None;
                    self.display.reset();
                    self.save_state();
                }
                self.screen = Screen::Main;
            }
            Action::Auto => {
                self.meter.set_calculation(Calculation::None).map_err(String::from)?;
                self.meter.set_range(Range::Auto).map_err(String::from)?;
                self.close_list(ListKind::Range);
                self.screen = Screen::Main;
            }
            Action::Range(i) => {
                self.meter.set_range(Range::Index(i)).map_err(String::from)?;
                self.close_list(ListKind::Range);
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
                    self.close_list(ListKind::Rate);
                    self.toast = format!("rate is fixed: {}", rate.word());
                    return Ok(());
                }
                self.toggle_list(ListKind::Rate);
                self.screen = Screen::Main;
            }
            Action::RateSet(rate) => {
                self.meter.set_rate(rate);
                self.close_list(ListKind::Rate);
                self.save_state();
                self.toast = format!("Rate: {}", rate.word());
            }
            Action::SensorTypeDropdown => {
                self.toggle_list(ListKind::Sensor);
                self.screen = Screen::Main;
            }
            Action::SensorTypeSet(ty) => {
                self.meter.set_sensor_type(ty);
                self.close_list(ListKind::Sensor);
                self.save_state();
                self.toast = format!("Sensor: {}", ty.name());
            }
            Action::ValueFaceDropdown => self.toggle_list(ListKind::ValueFace),
            Action::ValueFaceSet(i) => {
                self.close_list(ListKind::ValueFace);
                if let Some(face) = self.value_faces.get(i).cloned() {
                    self.toast = format!("Value font: {face}");
                    self.value_face = face;
                    self.save_state();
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
                if !self.meter.is_sim() {
                    return Err("2ND is only supported with the simulated front end".into());
                }
                match self.second.as_mut() {
                    Some(s) => s.meter.set_function(f),
                    None => {
                        let mut s = Second { meter: self.meter.sibling()?, last: None };
                        s.meter.set_function(f);
                        self.second = Some(s);
                    }
                }
                // switched on to be read: its tab opens
                self.trend.live();
                self.section = Section::Second;
                self.screen = Screen::Main;
            }
            Action::Swap => {
                if !self.meter.is_sim() {
                    return Err("2ND swap is only supported with the simulated front end".into());
                }
                let s = self.second.as_mut().ok_or("2ND is off")?;
                // each read-out has its core: the swap trades them, with their trends
                std::mem::swap(&mut self.meter, &mut s.meter);
                std::mem::swap(&mut self.last, &mut s.last);
                self.display.reset();
            }
            Action::Beeper => {
                self.beeper = !self.beeper;
                self.meter.set_beeper(self.beeper);
                self.save_state();
            }
            Action::BootDefaultToggle => {
                // it writes the eMMC's loader area: never on a PC (a card reader there is /dev/mmcblk0 too)
                if self.meter.is_sim() {
                    return Err("Boot default: only on the meter, not with the simulated front end".into());
                }
                let want = !self.boot_default;
                match boot::switch(&BootDisk::meter(), want, &usb_roots) {
                    Ok(what) => {
                        self.boot_default = want;
                        self.toast = format!("Boot default: {what} - from the next start (System > Reboot)");
                        self.save_state();
                    }
                    Err(e) => self.toast = format!("Boot default: {e}"),
                }
            }
            Action::RemoteToggle => {
                self.remote_on = !self.remote_on;
                self.save_state();
                self.toast = if self.remote_on {
                    match self.net.ip.as_str() {
                        ip if !ip.is_empty() && ip != "0.0.0.0" => {
                            format!("Remote control: on - http://{ip}/ (no password)")
                        }
                        _ => "Remote control: on - no network".to_string(),
                    }
                } else {
                    "Remote control: off - the screen stays viewable".to_string()
                };
            }
            Action::UpdateBrowse => {
                // the settings dialog would sit on top of the browser and eat every tap
                self.close_overlays();
                self.browse_open();
                self.screen = Screen::Browse;
            }
            Action::BrowseUp => self.browse_up(),
            Action::BrowseEntry(i) => self.browse_pick(i),
            Action::BrowseConfirm => {
                if let Some(name) = self.install_confirm().map(str::to_string) {
                    self.close_install_confirm();
                    // a network (or script) install brings its own path; the browser's file is under its directory
                    let path = match self.pending_install.take() {
                        Some(p) => p,
                        None => std::path::Path::new(&self.browse_dir).join(&name),
                    };
                    match install_package(&path) {
                        Ok(msg) => {
                            // like the stock updater: install done -> the meter restarts itself
                            self.toast = format!("{msg} - rebooting");
                            self.restart_meter();
                        }
                        Err(e) => {
                            self.toast = format!("Update: {e}");
                            self.screen = Screen::Main;
                        }
                    }
                }
            }
            Action::BrowseCancel => {
                self.pending_install = None;
                if !self.close_install_confirm() {
                    self.screen = Screen::Main;
                }
            }
            Action::Nop => {}
            Action::Dismiss => {
                if matches!(self.overlays().last(), Some(Overlay::List(_))) {
                    self.pop_overlay();
                }
            }
            Action::CurtainToggle => {
                if self.curtain().is_some() {
                    self.close_curtain();
                } else {
                    self.open_curtain();
                    self.screen = Screen::Main;
                }
            }
            Action::CurtainPullStart(y) => self.pull_start(i32::from(y)),
            Action::CurtainPull(y) => self.pull_to(i32::from(y)),
            Action::CurtainPullEnd(lifted) => self.pull_end(lifted),
            Action::CurtainPane(pane) => {
                let open = self.curtain().flatten();
                self.set_curtain_pane((open != Some(pane)).then_some(pane));
            }
            Action::CurtainPaneClose => self.set_curtain_pane(None),
            Action::MessagesClear => self.clear_messages(),
            Action::TouchLock => {
                self.touch_lock = true;
                self.lock_hold = None;
                self.close_curtain();
                self.toast = LOCKED.into();
            }
            Action::TouchUnlock => {
                self.touch_lock = false;
                self.lock_hold = None;
                self.toast = "Touch is unlocked".into();
            }
            Action::Screenshot => self.ask_shot()?,
            Action::LogToggle => self.toggle_log()?,
            Action::RemoteTakeBack => {
                self.remote_on = false;
                self.save_state();
                self.note(super::Severity::Info, "Control is back at the meter: remote control is blocked", Some(super::Pane::Network));
            }
            Action::UsbEject => self.eject_stick()?,
            Action::PowerRestart => self.power(false),
            Action::PowerDown => self.power(true),
            Action::Reboot => {
                self.toast = "Rebooting...".into();
                self.restart_meter();
            }
            Action::About => {
                // like the update browser: the settings dialog would sit on top of it
                self.close_overlays();
                self.screen = Screen::About;
            }
            Action::ReadAd => match self.meter.debug(Debug::ReadAd) {
                Ok(DebugReply::Ad(ad)) => {
                    self.ad = Some(ad);
                    self.toast = "AD read ok".into();
                }
                Ok(_) => self.toast = "AD read: no answer".into(),
                Err(e) => {
                    self.ad = None;
                    self.toast = format!("AD read: {e}");
                }
            },
            Action::Theme(id) => {
                self.set_theme(id);
                self.close_list(ListKind::Theme);
                self.screen = Screen::Main;
            }
            Action::ThemeDropdown => self.toggle_list(ListKind::Theme),
            Action::BrightnessSlider => {}
            Action::BrightnessSet(v) => {
                self.brightness = v.min(100);
                self.apply_brightness();
                self.save_state();
            }
            Action::BrightnessPreview(v) => {
                self.brightness = v.min(100);
                self.apply_brightness();
            }
            Action::ContThresholdDown => {
                self.step_cont_threshold(-1);
                self.toast = format!("CONT threshold: {:.0} Ω", self.cont_threshold);
            }
            Action::ContThresholdUp => {
                self.step_cont_threshold(1);
                self.toast = format!("CONT threshold: {:.0} Ω", self.cont_threshold);
            }
            Action::TrendClear => {
                // the trend and MIN/MAX/AVERAGE/TOTAL are one set of statistics to the user: the core's
                self.meter.clear();
                self.trend.live();
                self.toast = "statistics cleared".to_string();
            }
            Action::TrendTap { x, width } => {
                let at = self.chart_at(width);
                self.trend.tap(x, &at);
            }
            Action::TrendPan { dx, width } => {
                let at = self.chart_at(width);
                self.trend.pan(dx, &at);
            }
            Action::TrendLive => self.trend.live(),
            // gestures are a view: nothing is saved while the fingers move (the eMMC is not written 60 times a second)
            Action::TrendSpanStep { steps, x, width } => {
                let at = self.chart_at(width);
                self.trend.step_span(steps, x, &at);
            }
            Action::TrendAxis { lo, hi } => {
                let key = self.trend_key();
                self.trend.set_manual(lo, hi, key);
            }
            Action::Section(section) => {
                if section == Section::Second && !self.meter.is_sim() {
                    return Err("2ND is only supported with the simulated front end".into());
                }
                // live in every view: no paused chart or cursor waits behind another tab
                self.trend.live();
                self.section = section;
                self.save_state();
            }
            Action::TrendScaleDropdown => self.toggle_list(ListKind::TrendScale),
            Action::UpdateCheck => self.update_check(),
            Action::UpdateChannelDropdown => self.toggle_list(ListKind::UpdateChannel),
            Action::UpdateChannelSet(c) => {
                self.ota.channel = c;
                self.ota.found = None;
                self.close_list(ListKind::UpdateChannel);
                self.save_state();
                self.update_check();
            }
            Action::UpdateAtStartToggle => {
                self.ota.at_start = !self.ota.at_start;
                self.save_state();
            }
            Action::UpdateDownload => self.update_download(),
            Action::UpdateLater => self.update_later(),
            Action::UpdateNotes => self.update_notes(),
            Action::NotesBack => self.notes_back(),
            Action::TrendScaleSet(scale) => {
                self.trend.set_scale(scale);
                self.close_list(ListKind::TrendScale);
                self.save_state();
                self.toast = format!("Trend scale: {}", scale.name());
            }
            Action::FilterDropdown => self.toggle_list(ListKind::Filter),
            Action::FilterSet(i) => {
                let f = super::filter_spec(i as usize);
                self.meter.set_filter(f);
                self.close_list(ListKind::Filter);
                self.save_state();
                self.toast = format!("Filter: {}", super::filter_name(&f));
            }
            Action::TrendSpanDropdown => self.toggle_list(ListKind::TrendSpan),
            Action::TrendSpanSet(span) => {
                self.trend.set_span(span, self.meter.now_ns());
                // a span picked from the list stays: a reset keeps it
                self.trend.before_span = None;
                self.close_list(ListKind::TrendSpan);
                self.save_state();
                self.toast = format!("Trend span: {}", span.label());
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
            Action::WifiToggle => {
                self.net.wifi_on = !self.net.wifi_on;
                self.save_state();
                self.toast = if self.net.wifi_on {
                    "WiFi: on - set the SSID, then Apply".to_string()
                } else {
                    "WiFi: off".to_string()
                };
            }
            Action::WifiSsidDropdown => {
                self.wifi_scan();
                self.toggle_list(ListKind::WifiSsid);
            }
            Action::WifiSsidSet(i) => {
                self.close_list(ListKind::WifiSsid);
                if let Some(ssid) = self.wifi_networks.get(i).cloned() {
                    self.net.wifi_ssid = ssid;
                    self.save_state();
                    self.toast = format!("WiFi SSID: {}", self.net.wifi_ssid);
                }
            }
            Action::ChopToggle => {
                let on = !self.meter.settings().chop;
                // the chopper moves the offset: the core starts a new segment of readings and statistics
                self.meter.set_chop(on);
                self.save_state();
                self.toast = format!("AD1 chop: {}", if on { "on" } else { "off" });
            }
            Action::NetApply => {
                self.save_state();
                // wpa_supplicant, udhcpc and dropbear take seconds: run them off the UI thread and
                // pick the answer up in `poll_net` - the interface must not freeze while they work
                self.net_busy = true;
                self.toast = "Applying network settings...".into();
                crate::net::spawn_apply(self.net.clone(), self.net_tx.clone());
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
                    // the clock's fields as they stand: a digit or two changed sets them (a clock that lost its time
                    // would offer 1970: empty then)
                    KbTarget::Date if self.clock_is_set() => self.local().date(),
                    KbTarget::Time if self.clock_is_set() => self.local().hour_minute(),
                    KbTarget::Date | KbTarget::Time => String::new(),
                    KbTarget::UtcOffset => super::clock::offset_text(self.utc_offset_min),
                    t => self.net_field_mut(t).cloned().unwrap_or_default(),
                };
                self.push_overlay(Overlay::Keyboard(Keyboard::new(target, cur)));
            }
            Action::KbInput(c) => {
                if let Some(kb) = self.keyboard_mut() {
                    if kb.shift && c.is_alphabetic() {
                        kb.shift = false;
                    }
                    kb.buf.push(c);
                }
            }
            Action::KbDel => {
                if let Some(kb) = self.keyboard_mut() {
                    kb.buf.pop();
                }
            }
            Action::KbClear => {
                if let Some(kb) = self.keyboard_mut() {
                    kb.buf.clear();
                }
            }
            Action::KbShift => {
                if let Some(kb) = self.keyboard_mut() {
                    kb.shift = !kb.shift;
                }
            }
            Action::KbPage(page) => {
                if let Some(kb) = self.keyboard_mut() {
                    kb.page = page;
                    kb.shift = false;
                }
            }
            Action::KbOk => {
                if let Some(kb) = self.take_keyboard() {
                    let value = kb.buf.trim().to_string();
                    match kb.target {
                        KbTarget::ContThreshold => match value.parse::<f64>() {
                            Ok(v) if (0.0..=1000.0).contains(&v) => {
                                self.cont_threshold = v;
                                self.save_state();
                                self.toast = format!("CONT threshold: {v:.3} Ω");
                            }
                            _ => {
                                self.push_overlay(Overlay::Keyboard(kb)); // out of band keeps the keyboard open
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
                                self.push_overlay(Overlay::Keyboard(kb));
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
                                self.push_overlay(Overlay::Keyboard(kb));
                                self.toast = "enter a number".into();
                            }
                        },
                        KbTarget::WifiSsid => {
                            self.net.wifi_ssid = value;
                            self.save_state();
                            self.toast = format!("WiFi SSID: {}", self.net.wifi_ssid);
                        }
                        KbTarget::WifiPsk => {
                            self.net.wifi_psk = value;
                            self.save_state();
                            self.toast = if self.net.wifi_psk.is_empty() {
                                "WiFi password: cleared".to_string()
                            } else {
                                format!("WiFi password: {} characters", self.net.wifi_psk.len())
                            };
                        }
                        // the clock: the date keeps the time of day, the time keeps the date
                        KbTarget::Date => match super::clock::parse_date(&value) {
                            Some((year, month, day)) => {
                                let at = super::Civil { year, month, day, ..self.local() };
                                self.set_clock(at)?;
                                self.toast = format!("Date: {}", at.date());
                            }
                            None => {
                                self.push_overlay(Overlay::Keyboard(kb));
                                self.toast = "a date as 2026-01-15".into();
                            }
                        },
                        KbTarget::Time => match super::clock::parse_time(&value) {
                            Some((hour, minute, second)) => {
                                // a clock that lost its date gets the first day this time of day can be on: the day
                                // this firmware was made, or the one after (1970 it is not)
                                let (off, floor) = (self.utc_offset_min, self.clock_floor());
                                let day = if self.clock_is_set() { self.local() } else { super::Civil::local(floor, off) };
                                let mut at = super::Civil { hour, minute, second, ..day };
                                if at.unix_s(off) < floor {
                                    at = super::Civil::local(at.unix_s(off) + 86_400, off);
                                }
                                self.set_clock(at)?;
                                self.toast = format!("Time: {}", at.hour_minute());
                            }
                            None => {
                                self.push_overlay(Overlay::Keyboard(kb));
                                self.toast = "a time as 14:05".into();
                            }
                        },
                        KbTarget::UtcOffset => match super::clock::parse_offset(&value) {
                            Some(min) => {
                                self.utc_offset_min = min;
                                self.save_state();
                                self.toast = format!("UTC offset: {}", super::clock::offset_text(min));
                            }
                            None => {
                                self.push_overlay(Overlay::Keyboard(kb));
                                self.toast = "hours from UTC as +2 or -5:30".into();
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
                                self.push_overlay(Overlay::Keyboard(kb)); // an invalid address keeps the keyboard open
                                self.toast = "Not an IPv4 address".into();
                            }
                        }
                    }
                }
            }
            Action::KbCancel => {
                self.take_keyboard();
            }
            Action::RangeDropdown => {
                self.toggle_list(ListKind::Range);
                self.screen = Screen::Main;
            }
            Action::MenuToggle => {
                if self.menu_page().is_some() {
                    self.close_menu();
                } else {
                    self.close_overlays();
                    self.open_menu_page(MenuPage::Root);
                }
                self.screen = Screen::Main;
            }
            Action::MenuOpen(p) => {
                self.open_menu_page(p);
                self.screen = Screen::Main;
            }
            Action::MenuBack => self.menu_back(),
            Action::Screen(s) => {
                self.close_overlays();
                self.screen = s;
            }
            Action::Back => {
                if !self.pop_overlay() {
                    self.screen = Screen::Main;
                }
            }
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
