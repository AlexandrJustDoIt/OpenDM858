// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! What a key, a tap or a script line asks the meter to do ([`Action`]), and [`App::apply`], which does it.

use opendm858_dmm::{Calculation, Function, Meter, Range, Rate, Unit};
use opendm858_hal::dm858::frontend::Sim;
use opendm858_hal::dm858::range;

use crate::keyboard::{KbPage, KbTarget, Keyboard};
use crate::net::NetMode;
use crate::theme::ThemeId;

use super::boot::{self, BootDisk};
use super::update::{install_package, usb_roots};
use opendm858_hal::dm858::sensor::{DiodeParams, NtcParams, SensorType, NTC_PRESETS};

use super::{App, Front, ListKind, MenuPage, Overlay, Screen, Second, ValueFont, CONT_THRESHOLD_STEPS};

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
    /// An NTC from the list of popular ones (`NTC_PRESETS`); 255: the NTC's own R25 and B (the Sensor settings page).
    NtcPreset(u8),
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
    /// Do nothing (a tap on the background of a dialog).
    Nop,
    /// The controls back from a SCPI client (the REMOTE box, the BACK key in remote).
    GoLocal,
    /// What *IDN? answers: the DM858, or an HP 34401A.
    ScpiIdnToggle,
    /// The next continuity beep hold (Off, 100 ... 500 ms).
    ContHoldNext,
    /// The bar graph under the value on or off.
    BargraphToggle,
    /// PROBE RUSH (RUN held two seconds): start it, the finger at x, a tap (another round after OL), its sound,
    /// and back to the meter.
    GameStart,
    /// The game picked: 0 PROBE RUSH, 1 FULL SCALE.
    GamePick(u8),
    /// FULL SCALE: a shift by columns, a turn, a row down, a drop.
    BlocksShift(i8),
    BlocksRotate,
    BlocksSoft,
    BlocksDrop,
    GameMove(i16),
    GameTap,
    GameSound,
    GameExit,
    /// The grip between the value and the chart moved by that many pixels (down: a bigger value); kept when let go.
    ValueGripDrag(i16),
    ValueGripDone,
    /// Close the top list: a tap outside it.
    Dismiss,
    /// Reboot into whatever the boot flag selects (the new version after an update).
    Reboot,
    /// Switch the meter off (standby, power key red): the panel's power key, pressed once.
    PowerOff,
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
    /// Set the continuity threshold, in milliohm (the THR list of the top bar).
    ContThresholdSet(u32),
    /// The brightness slider row: set by tapping it.
    BrightnessSlider,
    /// Set the brightness in percent (0..=100) and keep it.
    BrightnessSet(u8),
    /// The brightness while a finger moves the slider: shown at once, kept when the finger lifts (`BrightnessSet`).
    BrightnessPreview(u8),
    /// The trend's Y scale: automatic or the user's (its menu page sets the ends).
    TrendScaleToggle,
    /// A tap on the trend or the value: that part over the whole display, or back from it.
    ZoomToggle(super::Zoom),
    /// The display's Gamma row: the calibration screen.
    GammaOpen,
    /// Its DONE (or BACK): close it.
    GammaClose,
    /// The curve on or off.
    GammaToggle,
    /// The curve back to the straight line.
    GammaReset,
    /// A slider (0..9) while a finger moves it: shown at once, kept when the finger lifts (`GammaSet`).
    GammaPreview(u8, u8),
    GammaSet(u8, u8),
    /// A slider's + (true) or - : one panel code the calibration can send further.
    GammaStep(u8, bool),
    /// Cycle trend sample interval (Auto, 20, 50, 100, 200, 400 ms).
    TrendIntervalNext,
    /// Clear the trend and the statistics of the Math page.
    TrendClear,
    /// The chart: zoom by steps (in > 0) for a chart that many pixels wide.
    ChartZoom(i8, u16),
    /// The chart: a drag by that many pixels (to the right: back in time) of a chart that many pixels wide.
    ChartPan(i16, u16),
    /// The chart back to the newest samples.
    ChartLive,
    /// A pinch starts with its anchor at permille of the chart's width, on a chart that many pixels wide.
    ChartPinchStart(u16, u16),
    /// The pinch's scale in permille against its start.
    ChartPinch(u32),
    /// Trend and histogram swap places (the preview in the left column is the other one).
    ChartSwap,
    /// The histogram's next bin count.
    ChartBins,
    /// The chart's Clear: a second tap within 3 s clears the history.
    ChartClear,
    /// SAVE: the whole history as CSV, or the chart's window.
    SaveCsvAll,
    SaveCsvView,
    /// SAVE: the screen as PNG (written by the display loop, after the Save screen has closed).
    SaveScreenshot,
    /// PRESET (SHIFT + 2ND): DCV, auto range, medium rate, math and limits off, running.
    Preset,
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

impl Action {
    /// An action of the gamma screen.
    pub fn is_gamma(self) -> bool {
        matches!(
            self,
            Action::GammaOpen | Action::GammaClose | Action::GammaToggle | Action::GammaReset | Action::GammaPreview(..) | Action::GammaSet(..) | Action::GammaStep(..)
        )
    }

    /// An action of the game's own screen.
    pub fn is_game(self) -> bool {
        matches!(
            self,
            Action::GameStart
                | Action::GamePick(_)
                | Action::BlocksShift(_)
                | Action::BlocksRotate
                | Action::BlocksSoft
                | Action::BlocksDrop
                | Action::GameMove(_)
                | Action::GameTap
                | Action::GameSound
                | Action::GameExit
        )
    }
}

impl App {
    /// The NTC's and the diode's characteristics, on both meters, kept.
    pub(super) fn set_sensor_params(&mut self, ntc: Option<NtcParams>, diode: Option<DiodeParams>) {
        for m in std::iter::once(&mut self.meter).chain(self.second.as_mut().map(|s| &mut s.meter)) {
            if let Some(p) = ntc {
                m.set_ntc(p);
            }
            if let Some(p) = diode {
                m.set_diode(p);
            }
        }
        self.save_state();
    }

    /// A value typed for the NTC or the diode: checked, set, said; an error keeps the keyboard open.
    fn sensor_entry(&mut self, target: KbTarget, value: &str) -> Result<(), String> {
        let num = || value.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        let s = *self.meter.settings();
        match target {
            KbTarget::NtcR25 => {
                let r = crate::keyboard::parse_ohm(value).filter(|r| (10.0..=10e6).contains(r)).ok_or("10 ohm - 10 Mohm (10k, 2.252k, 1M)")?;
                let p = NtcParams { r25_ohm: r.round() as u32, ..s.ntc };
                self.set_sensor_params(Some(p), None);
                self.toast = format!("NTC R25: {} ohm", opendm858_hal::dm858::sensor::fmt_ohm(p.r25_ohm));
            }
            KbTarget::NtcBeta => {
                let b = num().filter(|b| (1000.0..=10_000.0).contains(b)).ok_or("B: 1000 - 10000 K")?;
                let p = NtcParams { beta_k: b.round() as u32, ..s.ntc };
                self.set_sensor_params(Some(p), None);
                self.toast = format!("NTC B: {} K", p.beta_k);
            }
            KbTarget::DiodeVf => {
                let v = num().filter(|v| (0.1..=1.5).contains(v)).ok_or("Vf: 0.1 - 1.5 V")?;
                let p = DiodeParams { vf_uv: (v * 1e6).round() as u32, ..s.diode };
                self.set_sensor_params(None, Some(p));
                self.toast = format!("Diode Vf: {v:.4} V at {:.1} \u{b0}C", p.tref_mc as f64 / 1e3);
            }
            KbTarget::DiodeTc => {
                // the slope falls: a typed 2.0 is -2.0 mV/K
                let v = num().map(|v| -v.abs()).filter(|v| (-10.0..=-0.1).contains(v)).ok_or("slope: -0.1 ... -10 mV/K")?;
                let p = DiodeParams { tc_uv: (v * 1e3).round() as i32, ..s.diode };
                self.set_sensor_params(None, Some(p));
                self.toast = format!("Diode slope: {v:.2} mV/K");
            }
            KbTarget::DiodeCal => {
                let t = num().filter(|t| (-50.0..=150.0).contains(t)).ok_or("-50 ... 150 \u{b0}C")?;
                let vf = self
                    .meter
                    .sensor_input()
                    .filter(|_| s.function == opendm858_dmm::Function::Sensor && s.sensor_type == SensorType::Diode)
                    .ok_or("no diode reading yet - connect the 1N4148 first")?;
                let p = s.diode.calibrated(vf, t);
                self.set_sensor_params(None, Some(p));
                self.toast = format!("Calibrated: {vf:.4} V is {t:.1} \u{b0}C");
            }
            _ => {}
        }
        Ok(())
    }

    /// The sensor in the top bar: `TC K`, `NTC 103AT-2`, `NTC 10k/3950`, `1N4148`.
    pub fn sensor_label(&self) -> String {
        sensor_label(self.meter.settings())
    }

    /// A game's screen is up: the picker, PROBE RUSH or FULL SCALE.
    pub fn in_game(&self) -> bool {
        self.game_pick || self.game.is_some() || self.blocks.is_some()
    }

    fn game_seed() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |d| d.as_nanos() as u64)
    }

    /// A new round of PROBE RUSH (the best score and the sound carried over).
    fn start_game(&mut self) {
        // the game plays on the beeper: a continuity beep would be in its way
        self.game_beeper(None);
        self.game_pick = false;
        self.blocks = None;
        self.game = Some(super::Game::new(Self::game_seed(), self.game_best, self.game_sound));
        self.game_at = None;
    }

    /// A new round of FULL SCALE.
    fn start_blocks(&mut self) {
        self.game_beeper(None);
        self.game_pick = false;
        self.game = None;
        self.blocks = Some(super::Blocks::new(Self::game_seed(), self.blocks_best, self.game_sound));
        self.game_at = None;
    }

    /// The best scores of a game kept: saved when one is beaten.
    fn keep_best(&mut self) {
        let rush = self.game.as_ref().map_or(0, |g| g.best.max(g.score));
        let blocks = self.blocks.as_ref().map_or(0, |b| b.best.max(b.score));
        if rush > self.game_best || blocks > self.blocks_best {
            self.game_best = self.game_best.max(rush);
            self.blocks_best = self.blocks_best.max(blocks);
            self.save_state();
        }
    }

    /// Back to the meter: the best score kept, the beeper quiet.
    pub(super) fn end_game(&mut self) {
        self.keep_best();
        self.game = None;
        self.blocks = None;
        self.game_pick = false;
        self.game_beeper(None);
        self.game_at = None;
    }

    /// One step of the game, on the measuring loop's time, and its beeper.
    pub(super) fn game_tick(&mut self) {
        let now = self.clock.now();
        let dt = self.game_at.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32());
        self.game_at = Some(now);
        let beep = if let Some(g) = self.game.as_mut() {
            g.step(dt);
            g.beeper()
        } else if let Some(b) = self.blocks.as_mut() {
            b.step(dt);
            b.beeper()
        } else {
            None
        };
        if let Some(note) = beep {
            self.game_beeper(note);
        }
        if self.game.as_ref().is_some_and(|g| g.over) || self.blocks.as_ref().is_some_and(|b| b.over) {
            self.keep_best();
        }
    }

    /// Restarts the meter through `/sbin/reboot`: the shutdown stops this app, puts everything on the eMMC and asks the
    /// front-panel MCU to power-cycle the whole meter (kernel/sunxi/meter-power.sh), so whatever starts next - the
    /// stock included - finds the panel as at power-on. Never on a PC.
    fn restart_meter(&mut self) {
        if self.front.is_sim() {
            self.toast = "Reboot: only on the meter, not with the simulated front end".into();
            return;
        }
        match std::process::Command::new("/sbin/reboot").status() {
            Ok(s) if s.success() => {}
            Ok(s) => self.toast = format!("Reboot: /sbin/reboot failed ({s})"),
            Err(e) => self.toast = format!("Reboot: /sbin/reboot: {e}"),
        }
    }

    /// Switches the meter off through `/sbin/poweroff`: the same clean shutdown as the reboot (settings and
    /// everything on the eMMC first), then the front-panel MCU puts the whole meter into standby; one press of the
    /// power key starts it again. Before this the key did nothing and only holding it made the MCU cut the power,
    /// without a shutdown. Never on a PC.
    fn power_off_meter(&mut self) {
        if self.front.is_sim() {
            self.toast = "Power off: only on the meter, not with the simulated front end".into();
            return;
        }
        self.save_state();
        match std::process::Command::new("/sbin/poweroff").status() {
            Ok(s) if s.success() => {}
            Ok(s) => self.toast = format!("Power off: /sbin/poweroff failed ({s})"),
            Err(e) => self.toast = format!("Power off: /sbin/poweroff: {e}"),
        }
    }

    pub(super) fn apply(&mut self, a: Action) -> Result<(), String> {
        match a {
            Action::Function(f) => {
                self.meter.set_function(f);
                self.screen = Screen::Main;
                self.clear_trend();
                // a reading carries the unit of the function it was taken in: drop it, or the
                // new function shows the old value with the old unit (ohms on the Sensor screen)
                self.last = None;
                self.live = None;
                self.disp_ema = None;
                self.disp_at = None;
                self.save_state();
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
                self.toast = match ty {
                    SensorType::Diode => "Sensor: 1N4148 - calibrate it at a known temperature (MEAS)".into(),
                    SensorType::Thermistor => format!("Sensor: NTC {}", self.meter.settings().ntc.label()),
                    _ => format!("Sensor: {}", ty.name()),
                };
            }
            Action::NtcPreset(i) => {
                self.meter.set_sensor_type(SensorType::Thermistor);
                self.close_list(ListKind::Sensor);
                match NTC_PRESETS.get(i as usize) {
                    Some(p) => {
                        self.set_sensor_params(Some(p.params), None);
                        self.toast = format!("Sensor: {} - {}", p.name, p.part);
                    }
                    None => {
                        // its own: R25 and B on the Sensor settings page
                        self.save_state();
                        self.screen = Screen::Functions;
                        self.toast = format!("NTC {} - set its R25 and B here", self.meter.settings().ntc.label());
                    }
                }
            }
            Action::ValueFontDropdown => self.toggle_list(ListKind::ValueSize),
            Action::ValueFontSet(vf) => {
                self.value_font = vf;
                self.value_fill = None;
                self.close_list(ListKind::ValueSize);
                self.save_state();
                self.toast = format!("Value size: {}", vf.name());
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
                        s.meter.set_ntc(self.meter.settings().ntc);
                        s.meter.set_diode(self.meter.settings().diode);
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
                // it writes the eMMC's loader area: never on a PC (a card reader there is /dev/mmcblk0 too)
                if self.front.is_sim() {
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
            Action::GoLocal => {
                self.go_local()?;
                self.toast = "LOCAL: the panel has the controls".into();
            }
            Action::ScpiIdnToggle => {
                self.scpi_idn_hp = !self.scpi_idn_hp;
                self.save_state();
                self.toast = format!("SCPI *IDN?: {}", if self.scpi_idn_hp { "HP 34401A" } else { "DM858" });
            }
            Action::ValueGripDrag(dy) => {
                // the value's band is half the panel (some 230 px): a pixel is half a percent
                // past 100 % the digits only stretch vertically: a pixel is a little more there
                let cur = self.value_fill.unwrap_or(self.value_font.fill() as u16) as i32;
                let step = if cur >= 100 && dy > 0 || cur > 100 { dy as i32 * 3 / 4 } else { dy as i32 / 2 };
                self.value_fill = Some((cur + step).clamp(30, 300) as u16);
            }
            Action::ValueGripDone => {
                self.save_state();
                if let Some(p) = self.value_fill {
                    self.toast = format!("Value size: {p}%");
                }
            }
            Action::GameStart => {
                self.close_overlays();
                self.screen = Screen::Main;
                self.end_game();
                self.game_pick = true;
            }
            Action::GamePick(0) => self.start_game(),
            Action::GamePick(_) => self.start_blocks(),
            Action::BlocksShift(dx) => {
                if let Some(b) = self.blocks.as_mut() {
                    b.shift(dx as i32);
                }
            }
            Action::BlocksRotate => {
                if let Some(b) = self.blocks.as_mut() {
                    b.rotate();
                }
            }
            Action::BlocksSoft => {
                if let Some(b) = self.blocks.as_mut() {
                    b.soft();
                }
            }
            Action::BlocksDrop => {
                if let Some(b) = self.blocks.as_mut() {
                    b.drop();
                }
            }
            Action::GameMove(x) => {
                if let Some(g) = self.game.as_mut() {
                    g.pointer(x as f32);
                }
            }
            Action::GameTap => {
                if self.game.as_ref().is_some_and(|g| g.over) {
                    self.start_game();
                } else if self.blocks.as_ref().is_some_and(|b| b.over) {
                    self.start_blocks();
                }
            }
            Action::GameSound => {
                self.game_sound = !self.game_sound;
                if let Some(g) = self.game.as_mut() {
                    g.sound = self.game_sound;
                }
                if let Some(b) = self.blocks.as_mut() {
                    b.sound = self.game_sound;
                }
                self.game_beeper(None);
                self.save_state();
            }
            Action::GameExit => self.end_game(),
            Action::BargraphToggle => {
                self.bargraph = !self.bargraph;
                self.save_state();
                self.toast = format!("Bar graph: {}", if self.bargraph { "on" } else { "off" });
            }
            Action::ContHoldNext => {
                let i = super::CONT_HOLD_STEPS.iter().position(|&h| h == self.cont_hold_ms).unwrap_or(0);
                self.cont_hold_ms = super::CONT_HOLD_STEPS[(i + 1) % super::CONT_HOLD_STEPS.len()];
                self.save_state();
                self.toast = format!("Beep hold: {}", super::cont_hold_label(self.cont_hold_ms));
            }
            Action::Dismiss => {
                if matches!(self.overlays().last(), Some(Overlay::List(_))) {
                    self.pop_overlay();
                }
            }
            Action::Reboot => {
                self.toast = "Rebooting...".into();
                self.restart_meter();
            }
            Action::PowerOff => {
                self.toast = "Switching off...".into();
                self.power_off_meter();
            }
            Action::About => {
                // like the update browser: the settings dialog would sit on top of it
                self.close_overlays();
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
            Action::TrendScaleToggle => {
                if self.trend_scale_active().is_some() {
                    self.trend_scale_on = false;
                } else {
                    let f = self.meter.settings().function;
                    // the first time for this function: the automatic scale as it is now, to start from
                    if !matches!(self.trend_scale, Some((g, _, _)) if g == f) {
                        let (lo, hi) = self.trend_auto_ends().unwrap_or((0.0, 1.0));
                        self.trend_scale = Some((f, lo, hi));
                    }
                    self.trend_scale_on = true;
                }
                self.save_state();
            }
            Action::ZoomToggle(z) => {
                self.zoom = if self.zoom == z { super::Zoom::None } else { z };
            }
            Action::GammaOpen => {
                self.overlays.clear();
                self.gamma_screen = true;
            }
            Action::GammaClose => {
                self.gamma_screen = false;
                self.save_state();
            }
            Action::GammaToggle => {
                self.gamma.on = !self.gamma.on;
                self.apply_gamma();
                self.save_state();
            }
            Action::GammaReset => {
                self.gamma.points = super::gamma::IDENTITY;
                self.apply_gamma();
                self.save_state();
            }
            Action::GammaPreview(i, v) | Action::GammaSet(i, v) => {
                if (i as usize) < self.gamma.points.len() {
                    // the slider shows the panel code: the curve's point is what comes nearest to it
                    self.gamma.set_shown(i as usize, v);
                    // moving a slider means the curve is wanted: it goes on
                    self.gamma.on = true;
                    self.apply_gamma();
                    if matches!(a, Action::GammaSet(..)) {
                        self.save_state();
                    }
                }
            }
            Action::GammaStep(i, up) => {
                self.gamma.step(i as usize, up);
                self.gamma.on = true;
                self.apply_gamma();
                self.save_state();
            }
            Action::ContThresholdDown => {
                self.step_cont_threshold(-1);
                self.toast = format!("CONT threshold: {:.0} Ω", self.cont_threshold);
            }
            Action::ContThresholdSet(mohm) => {
                self.close_list(ListKind::Range);
                self.set_cont_threshold(mohm as f64 / 1000.0);
                self.toast = format!("CONT threshold: {}", super::ohm_text(self.cont_threshold));
            }
            Action::ContThresholdUp => {
                self.step_cont_threshold(1);
                self.toast = format!("CONT threshold: {:.0} Ω", self.cont_threshold);
            }
            Action::ChartZoom(steps, points) => self.chart_zoom(steps as i32, points as usize),
            Action::ChartPan(dx, points) => self.chart_pan(dx as i32, points as usize),
            Action::ChartLive => self.chart_go_live(),
            Action::ChartPinchStart(frac, points) => self.chart_pinch_start(frac as f32 / 1000.0, points as usize),
            Action::ChartPinch(scale) => self.chart_pinch(scale as f32 / 1000.0),
            Action::ChartSwap => {
                self.chart.view = match self.chart.view {
                    super::ChartView::Trend => super::ChartView::Histogram,
                    super::ChartView::Histogram => super::ChartView::Trend,
                };
                self.save_state();
            }
            Action::ChartBins => {
                let i = super::BIN_STEPS.iter().position(|&b| b == self.chart.bins).unwrap_or(0);
                self.chart.bins = super::BIN_STEPS[(i + 1) % super::BIN_STEPS.len()];
                self.save_state();
            }
            Action::ChartClear => self.chart_clear_tap(),
            Action::SaveCsvAll | Action::SaveCsvView => {
                let msg = self.save_csv(a == Action::SaveCsvView)?;
                self.toast = msg;
            }
            Action::SaveScreenshot => {
                // the shot shows the meter, not this screen
                self.screen = Screen::Main;
                self.shot_request = true;
            }
            Action::Preset => {
                self.meter.set_function(Function::Dcv);
                self.meter.set_calculation(Calculation::None).map_err(String::from)?;
                self.meter.set_range(Range::Auto).map_err(String::from)?;
                self.meter.set_rate(Rate::Medium);
                self.set_hold(false);
                self.second = None;
                self.limit_on = false;
                self.limit_pass = None;
                self.clear_trend();
                self.last = None;
                self.live = None;
                self.screen = Screen::Main;
                self.save_state();
                self.toast = "PRESET: DCV, auto range, medium rate".into();
            }
            Action::TrendClear => {
                self.clear_trend();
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
                self.meter.set_chop(on);
                self.meter.clear_stats();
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
                    KbTarget::NtcR25 => opendm858_hal::dm858::sensor::fmt_ohm(self.meter.settings().ntc.r25_ohm),
                    KbTarget::NtcBeta => self.meter.settings().ntc.beta_k.to_string(),
                    KbTarget::DiodeVf => format!("{:.4}", self.meter.settings().diode.vf_uv as f64 / 1e6),
                    KbTarget::DiodeTc => format!("{:.2}", self.meter.settings().diode.tc_uv as f64 / 1e3),
                    KbTarget::DiodeCal => format!("{:.1}", self.meter.settings().diode.tref_mc as f64 / 1e3),
                    KbTarget::TrendMin | KbTarget::TrendMax => {
                        let mul = self.trend_unit_mul();
                        match (self.trend_scale_for_function(), target) {
                            (Some((lo, _)), KbTarget::TrendMin) => trim_num(lo / mul),
                            (Some((_, hi)), _) => trim_num(hi / mul),
                            _ => String::new(),
                        }
                    }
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
                        KbTarget::TrendMin | KbTarget::TrendMax => {
                            if let Err(e) = self.trend_scale_entry(kb.target, &value) {
                                self.push_overlay(Overlay::Keyboard(kb));
                                self.toast = e;
                            }
                        }
                        KbTarget::NtcR25 | KbTarget::NtcBeta | KbTarget::DiodeVf | KbTarget::DiodeTc | KbTarget::DiodeCal => {
                            if let Err(e) = self.sensor_entry(kb.target, &value) {
                                self.push_overlay(Overlay::Keyboard(kb));
                                self.toast = e;
                            }
                        }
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
                if self.overlays().is_empty() && self.zoom != super::Zoom::None {
                    self.zoom = super::Zoom::None;
                } else if !self.pop_overlay() {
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

    /// The trend's own Y scale (low, high; base units) when it is on and for the function on show.
    pub fn trend_scale_active(&self) -> Option<(f64, f64)> {
        self.trend_scale_on.then(|| self.trend_scale_for_function()).flatten()
    }

    /// The trend's own Y scale of the function on show, on or not.
    pub fn trend_scale_for_function(&self) -> Option<(f64, f64)> {
        let f = self.meter.settings().function;
        self.trend_scale.filter(|&(g, _, _)| g == f).map(|(_, lo, hi)| (lo, hi))
    }

    /// The multiplier of the unit the trend shows (mV: 1e-3), which the scale's ends are typed in.
    pub fn trend_unit_mul(&self) -> f64 {
        crate::ui::layout::unit_mul(&self.main_parts().1)
    }

    /// The ends of the automatic scale of the trend's window, as the screen shows it now.
    fn trend_auto_ends(&self) -> Option<(f64, f64)> {
        let win = self.chart_window(self.chart_points.get().max(2));
        let (min, max) = self.trend[win.0..win.1]
            .iter()
            .filter(|v| v.is_finite())
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
        min.is_finite().then(|| {
            let (lo, hi, _, _) = super::nice_scale(min as f64, max as f64);
            (lo, hi)
        })
    }

    /// The trend's Y min or max typed in (the reading's unit): kept, and the scale on.
    fn trend_scale_entry(&mut self, target: KbTarget, value: &str) -> Result<(), String> {
        let v: f64 = value.trim().parse().map_err(|_| "enter a number".to_string())?;
        if !v.is_finite() {
            return Err("enter a number".into());
        }
        let v = v * self.trend_unit_mul();
        let f = self.meter.settings().function;
        let (lo, hi) = self.trend_scale_for_function().or_else(|| self.trend_auto_ends()).unwrap_or((0.0, 1.0));
        let (lo, hi) = if target == KbTarget::TrendMin { (v, hi) } else { (lo, v) };
        if lo >= hi {
            return Err("min must be below max".into());
        }
        self.trend_scale = Some((f, lo, hi));
        self.trend_scale_on = true;
        self.save_state();
        Ok(())
    }

    /// Loads the gamma table into the display (or switches the unit off).
    pub fn apply_gamma(&self) {
        // only on the meter: its DSI panel is how the TCON is known to be the R40's (on a PC /dev/mem is something else)
        if cfg!(test) || !std::path::Path::new("/sys/class/drm/card1-DSI-1").exists() {
            return;
        }
        if let Err(e) = crate::tcon::set_gamma(self.gamma.active_words().as_ref()) {
            eprintln!("opendm858: gamma: {e}");
        }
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

/// The sensor of these settings as the top bar writes it.
pub fn sensor_label(s: &opendm858_dmm::Settings) -> String {
    match s.sensor_type {
        SensorType::Thermistor => s.ntc.short(),
        t => t.name().to_string(),
    }
}

/// A number as short as it goes: `95`, `0.25`, `-1.5e-7` (no float dust: 12 significant digits).
fn trim_num(v: f64) -> String {
    let s = format!("{:.12}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s == "-0" { "0".into() } else { s }
}
