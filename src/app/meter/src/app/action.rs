// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! What a key, a tap or a script line asks the meter to do ([`Action`]), and [`App::apply`], which does it.

use opendm858_dmm::core::limits::Limits;
use opendm858_dmm::{Calculation, Function, Range, Rate, Unit};
use opendm858_hal::dm858::frontend::{Debug, DebugReply};
use opendm858_hal::dm858::range;

use crate::keyboard::{KbPage, KbTarget, KbValue, Keyboard};
use crate::net::NetMode;
use crate::theme::ThemeId;

use super::boot::{self, BootDisk};
use super::update::{install_package, usb_roots};
use super::{
    App, Armed, ListKind, Overlay, Page, Screen, Second, Section, TrendScale, TrendSpan, CONT_THRESHOLD_STEPS,
};

/// Everything a control can do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Function(Function),
    /// A key of the bottom row: its function, or the variant a shared key stands for (`App::key_function`).
    Key(Function),
    /// The reading card's 4W: resistance 2-wire to 4-wire and back.
    FourWire,
    /// The reading card's SENSE: DC power's volts at the load, through Sense HI, or at the jacks.
    Sense,
    /// A tap on the counter's other value at the reading card's foot: the period the reading, or the frequency.
    CounterSwap,
    /// The Energy view's RESET: the power functions' energy starts over.
    EnergyReset,
    /// `AUTO` range.
    Auto,
    /// Fixed range index for the current function.
    Range(u8),
    RangeUp,
    RangeDown,
    /// Cycles `S` -> `M` -> `F`.
    Rate,
    /// Toggle the list of the reading rates (Slow, Medium, Fast) under the rail's rate button.
    RateDropdown,
    /// The calculations' list under the rail's MATH button (and the panel's MATH key).
    MathDropdown,
    /// Set the reading rate from that list.
    RateSet(Rate),
    /// Toggle the sensor-type dropdown (TC B..T, RTD, thermistor, user) in the Sensor function.
    SensorTypeDropdown,
    /// Set the sensor type from that dropdown.
    SensorTypeSet(opendm858_hal::dm858::sensor::SensorType),
    /// Toggle the list of the value's faces (Display > Value font).
    ValueFaceDropdown,
    /// Set the value's face from that list (its place in it).
    ValueFaceSet(usize),
    /// Toggle pass/fail limit testing.
    LimitToggle,
    /// The limit test's sound: on PASS, on FAIL, the steady time (ms), the notes' length. Each is heard as it is
    /// picked, as a Tone is.
    LimitPass(super::limit_sound::PassSound),
    LimitFail(super::limit_sound::FailSound),
    LimitSteady(u32),
    LimitLength(super::limit_sound::NoteLength),
    /// Auto trigger key: toggles between running and holding.
    RunHold,
    /// Auto trigger: run again (the `Auto Trig` menu entry).
    Run,
    Single,
    Calc(Calculation),
    /// SET 0 dB (the reading card, while dB is on): the level on show becomes the dB reference.
    ZeroDb,
    /// Toggle relative mode: capture current reading as zero reference and enable REL, or disable REL.
    Rel,
    /// 2ND measurement: `None` switches it off, `Some` sets its function (and switches it on).
    Second(Option<Function>),
    /// The switch-over icon of the 2ND display: main and 2ND swap places.
    Swap,
    /// The beeper on or off (the curtain's switch, Utility > Beeper): off, nothing sounds.
    Beeper,
    /// Sound > Tone: the beeper's tone in Hz, heard at once.
    BeeperTone(u32),
    /// Boot OpenDM858 by default (`true`): sets the boot-recovery command in misc and breaks the magic of the stock
    /// boot image in p6 so the loader falls through to the recovery slot (ours); `false` restores "ANDROID!" and clears
    /// misc, so a normal boot gives the stock system (System > Starts with).
    BootDefaultSet(bool),
    /// Let a browser on the network use the meter - touches, commands, uploads (Remote control: the curtain's tile,
    /// Settings > Network); the screen itself is served either way. The server runs in `live`; on the PC and in
    /// scripts this only keeps the setting.
    RemoteToggle,
    /// Install the update file picked in Files (the question's YES).
    BrowseConfirm,
    /// Leave the install question unanswered.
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
    /// The Power pane's and the settings' buttons: a first tap arms one for three seconds, a second does it.
    PowerRestart,
    PowerDown,
    /// The front panel's power key: the power menu; pressed again while the menu is open, the meter shuts down.
    PowerKey,
    /// The power menu's SHUT DOWN, RESTART and CANCEL: each at once, the menu having asked. CANCEL (and a tap outside
    /// it, and Back) also tells the front panel's controller, which stops the switch-off the key started.
    PowerMenuDown,
    PowerMenuRestart,
    PowerMenuCancel,
    /// Network > Forget this network: the Wi-Fi network's name and password go, Wi-Fi goes off and that is applied
    /// (armed first).
    WifiForget,
    /// System > Reset all settings: every setting as a new install has it, the network too, applied at once (armed
    /// first).
    SettingsReset,
    /// Display > Dim when idle: after this many minutes alone the screen dims (0: never).
    DimAfter(u16),
    /// Measurement > Board configuration: the configuration version by hand, None for the meter's own.
    CfgVer(Option<u32>),
    /// Measurement > Current fuses: they are for 10 A - it asks first - or for 3 A.
    Fuses(bool),
    /// The question about the fuses: yes, both are for 10 A.
    FusesConfirm,
    /// Calibration > Frequency: the user's crystal figure goes, the counter reads by the meter's own.
    CalCrystalClear,
    /// Calibration > Export to the USB stick.
    CalExport,
    /// A value's "+": the measurement popup for a new measurement at it.
    CalNew(super::calibration::ValueRef),
    /// A range's ADD: the popup for a new value of the user's own and its first measurement.
    CalAddValue(super::calibration::CalRange),
    /// A value made to read by a measurement of the user's, the factory's point, or nothing (inactive).
    CalChoose(super::calibration::ValueRef, opendm858_hal::dm858::calibration::Choice),
    /// A measurement's menu (edit it, delete it), its Edit, and its Delete: two taps.
    CalMenu(super::calibration::MeasRef),
    CalEdit(super::calibration::MeasRef),
    CalDelete(super::calibration::MeasRef),
    /// A range back to the factory's points: armed by a first tap.
    CalReset(super::calibration::CalRange),
    /// The user's sensors (Settings > Measurement > User sensors): a new one, its page open; the one SENSOR reads by;
    /// a sensor's function (its list), its curve's shape and its fit's degree; DELETE (a second tap).
    UserSensorNew,
    UserSensorUse(u32),
    /// The Sensor tab: a category (what SENSOR reads by from now on); EDIT, the user's sensor on its page.
    SensorCategory(super::usens::SensorCat),
    SensorEdit,
    UserSensorInputDropdown(u32),
    UserSensorInputSet(u32, Function),
    UserSensorFit(u32, bool),
    UserSensorDegree(u32, u8),
    UserSensorDelete(u32),
    /// A point's popup: a new point (`None`) or one of the list; its tab (Help or not), how it is made (measured or
    /// not), MEASURE, OK, CANCEL, DELETE (a second tap).
    UserPointOpen(u32, Option<usize>),
    UserPointTab(bool),
    UserPointMeasured(bool),
    UserPointMeasure,
    UserPointOk,
    UserPointCancel,
    UserPointDelete,
    /// The measurement popup: its tab, how it is made, MEASURE, OK, CANCEL.
    PopTab(super::calibration::PopTab),
    PopHow(opendm858_hal::dm858::calibration::How),
    PopMeasure,
    PopOk,
    PopCancel,
    /// A power step's ZERO or MEASURE (and AGAIN), its SAVE; power's calibration back to nominal, armed by a first tap.
    PowerCalRun,
    PowerCalSave,
    PowerCalReset,
    /// Measurement > Input impedance: DC volts' on the 100 mV and 1 V ranges.
    InputZSet(opendm858_dmm::InputZ),
    /// Do nothing (a tap on the background of a dialog).
    Nop,
    /// Close the top list: a tap outside it.
    Dismiss,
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
    /// Set the brightness in percent (0..=100) and keep it.
    BrightnessSet(u8),
    /// The brightness while a finger moves the slider: shown at once, kept when the finger lifts (`BrightnessSet`).
    BrightnessPreview(u8),
    /// The trend's spans, from the Display page.
    TrendSpanDropdown,
    /// Show this span of time in the trend, and keep it.
    TrendSpanSet(TrendSpan),
    /// The section's CLEAR: the readings start over - the trend, the histogram and the statistics.
    TrendClear,
    /// A tab of the section under the reading: the view it shows.
    Section(Section),
    /// A tap on the trend chart, `x` pixels from its left on a chart `width` wide: it stops there with a cursor.
    TrendTap {
        x: i32,
        width: i32,
    },
    /// A drag on the trend chart, `dx` pixels to the right on a chart `width` wide: it looks further back.
    TrendPan {
        dx: i32,
        width: i32,
    },
    /// The trend follows the readings again.
    TrendLive,
    /// Two fingers across the trend: the span becomes `seconds`, about column `x` of a chart `width` wide.
    TrendZoom {
        seconds: f64,
        x: i32,
        width: i32,
    },
    /// Two fingers up and down the trend: its values magnified `zoom` times over their fitted scale, about its middle,
    /// until a reset or another scale.
    TrendValueZoom {
        zoom: f64,
    },
    /// Settings > Updates: a look for a newer release now.
    UpdateCheck,
    /// Updates > Channel: a channel (then a look on it).
    UpdateChannelSet(crate::ota::Channel),
    /// Settings > Updates: the look after each start on or off.
    UpdateAtStartToggle,
    /// The popup, or Settings > Updates for the release on offer: downloaded and checked, then the install question.
    UpdateDownload,
    /// The popup: away until the next start.
    UpdateLater,
    /// The curtain's Software pane or Settings > Updates: the popup, on the notes of the release on offer.
    UpdateNotes,
    /// Updates > Older versions: the popup about one of them.
    UpdateShow(crate::ota::Version),
    /// The popup: one of its tabs - the release, or what is new in it.
    UpdateTab(super::UpdateTab),
    /// Display > Scale: the trend's value scale.
    TrendScaleSet(TrendScale),
    /// The filters' list, from Measurement > Filter (one of `FILTERS`: `FilterSet`).
    FilterDropdown,
    /// Measurement > Thermistor: the parts' list; a part, its R25 and B; a YSI part's curve.
    NtcPresetDropdown,
    NtcPresetSet(u8),
    NtcCurveSet(opendm858_hal::dm858::sensor::ThermistorCurve),
    /// Measurement > RTD: the curves' list; a curve.
    RtdCurveDropdown,
    RtdCurveSet(opendm858_hal::dm858::sensor::RtdCurve),
    /// Measurement > Temperature: an RTD or a thermistor on four wires, or two.
    SensorWiresSet(bool),
    /// Measurement > Temperature: a thermocouple's reference junction fixed, or the TMP275 beside the jacks.
    JunctionFixedSet(bool),
    FilterSet(u8),
    /// Measurement > Temperature > Unit: the unit temperatures are read and shown in.
    TempUnitSet(opendm858_dmm::settings::TempUnit),
    /// Display > Bar graph: on or off.
    BarToggle,
    /// Settings > USB stick > Files: the stick's root (the section's Files, the curtain's FILES, the update section's
    /// BROWSE); a touch on an entry of the folder open (a folder opens, a file's menu does); the menu's Install (an
    /// update), Rename and Delete (it waits for its second tap).
    FilesOpen,
    FilesEnter(usize),
    /// Date & time: the date's picker (a month's calendar), the time's (a clock's dial); a touch on the one open.
    DatePickOpen,
    TimePickOpen,
    Pick(super::pickers::Pick),
    /// A column head of a folder's list: sorts by it (again: the other way).
    FilesSort(super::stick_files::SortBy),
    /// An entry's menu button.
    FilesMenu(usize),
    /// The menu's Rename: the keyboard, with the entry's name.
    FilesRename,
    FilesInstall,
    FilesDelete,
    /// LOCAL: a program has the meter, and the panel takes it back (the rail's LOCAL, the panel's SHIFT, the message's
    /// LOCAL).
    Local,
    /// A control a program's REMOTE locks was touched: the note says why it did nothing.
    Locked,
    /// STOP of the message that a program asks where the meter is (LXI identify).
    IdentifyOff,
    /// Network > Programs: SCPI's servers on or off; the commands they speak (a list under the button); announcing
    /// the meter by name (mDNS).
    ScpiToggle,
    ScpiLanguageDropdown,
    ScpiLanguageSet(opendm858_dmm::scpi::Language),
    MdnsToggle,
    /// Network > Addressing: DHCP or Static (applied with APPLY).
    NetModeSet(NetMode),
    /// Toggle SSH server enable/disable.
    NetSshToggle,
    /// Toggle Wi-Fi (a USB stick) on and off; the network to join is picked on its page, joined with APPLY.
    WifiToggle,
    /// The page of Wi-Fi networks' SCAN: look for networks again.
    WifiScan,
    /// A network of that page (an index into the scan): the one to join; the page goes back to Network.
    WifiSsidSet(usize),
    /// Toggle AD1 chopper (DC/ohm offset vs drift tradeoff).
    ChopToggle,
    /// Measurement > Temperature checks after warm-up: the front end's temperature read every 5 minutes once settled,
    /// or (off, as it starts) only after a function change.
    WarmupChecksToggle,
    /// The settings' pending bar: the network's settings applied to the system and kept; or put back as they were
    /// last applied.
    NetApply,
    NetDiscard,
    /// The keyboard that suits a field (`crate::keyboard`), with what the field holds.
    KbOpen(KbTarget),
    /// A key of the keyboard: a character (a digit, a point, a sign, a letter); the backspace; a number's point; the
    /// sign; a unit, by its place in the pad's column.
    KbInput(char),
    KbDel,
    KbPoint,
    KbSign,
    KbUnit(u8),
    /// The letters: capitals for the next one; the letters' or the symbols' page.
    KbShift,
    KbPage(KbPage),
    /// The value typed, taken if the field can hold it (else the keyboard says why and stays open); or let go.
    KbOk,
    KbCancel,
    /// Toggle AUTO/range dropdown on the main screen.
    RangeDropdown,
    /// The settings: the rail's button and the panel's Utility key open them on the section shown last, or close
    /// them.
    SettingsToggle,
    /// The settings on a section or a page under one (over whatever is open, which goes).
    SettingsOpen(Page),
    /// The settings' BACK: from a page to its section.
    SettingsBack,
    Screen(Screen),
    Back,
    /// A key of the stock's panel with nothing behind it here; it says so instead of doing nothing.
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

impl Action {
    /// What stays free while a program has the meter (REMOTE): looking - the curtain, the views, the settings' pages -,
    /// how the screen looks, screenshots and logs, the stick, the power, and LOCAL. Everything else changes what the
    /// program set or what it reads, and is refused with a note.
    pub fn free_while_remote(&self) -> bool {
        matches!(
            self,
            Action::Local
                | Action::Locked
                | Action::IdentifyOff
                | Action::CurtainToggle
                | Action::CurtainPullStart(_)
                | Action::CurtainPull(_)
                | Action::CurtainPullEnd(_)
                | Action::CurtainPane(_)
                | Action::CurtainPaneClose
                | Action::MessagesClear
                | Action::TouchLock
                | Action::TouchUnlock
                | Action::Screenshot
                | Action::LogToggle
                | Action::UsbEject
                | Action::RemoteToggle
                | Action::RemoteTakeBack
                | Action::PowerRestart
                | Action::PowerDown
                | Action::PowerKey
                | Action::PowerMenuDown
                | Action::PowerMenuRestart
                | Action::PowerMenuCancel
                | Action::Nop
                | Action::Dismiss
                | Action::Unsupported(_)
                | Action::Theme(_)
                | Action::ThemeDropdown
                | Action::BrightnessSet(_)
                | Action::BrightnessPreview(_)
                | Action::DimAfter(_)
                | Action::BarToggle
                | Action::FilesOpen
                | Action::FilesEnter(_)
                | Action::FilesSort(_)
                | Action::FilesMenu(_)
                | Action::ValueFaceDropdown
                | Action::ValueFaceSet(_)
                | Action::TrendSpanDropdown
                | Action::TrendSpanSet(_)
                | Action::TrendScaleSet(_)
                | Action::Section(_)
                | Action::TrendTap { .. }
                | Action::TrendPan { .. }
                | Action::TrendLive
                | Action::TrendZoom { .. }
                | Action::TrendValueZoom { .. }
                | Action::UpdateLater
                | Action::UpdateNotes
                | Action::UpdateShow(_)
                | Action::UpdateTab(_)
                | Action::KbInput(_)
                | Action::KbDel
                | Action::KbPoint
                | Action::KbSign
                | Action::KbUnit(_)
                | Action::KbShift
                | Action::KbPage(_)
                | Action::KbCancel
                | Action::SettingsToggle
                | Action::SettingsOpen(_)
                | Action::SettingsBack
                | Action::Screen(_)
                | Action::Back
        )
    }
}

impl App {
    /// Restarts the meter through `/sbin/reboot`: the shutdown stops this app, puts everything on the eMMC and asks the
    /// front-panel MCU to power-cycle the whole meter (src/initramfs/files/sbin/meter-power), so whatever starts next -
    /// the stock included - finds the panel as at power-on. Never on a PC.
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

    /// A button of the Power pane or of System: armed by a first tap, done by a second within [`ARMED`]; a tap on
    /// another one arms that instead.
    fn power(&mut self, down: bool) {
        if !self.arm(if down { Armed::ShutDown } else { Armed::Restart }) {
            return;
        }
        if down {
            self.toast = "Shutting down...".into();
            self.shut_down_meter();
        } else {
            self.toast = "Rebooting...".into();
            self.restart_meter();
        }
    }

    /// Closes the power menu, then shuts the meter down (`Some(true)`), restarts it, or cancels (`None`): the front
    /// panel's controller is told then, as the power key started it switching the meter off.
    pub(super) fn power_menu(&mut self, down: Option<bool>) {
        self.overlays.retain(|o| !matches!(o, Overlay::PowerMenu));
        match down {
            Some(true) => {
                self.toast = "Shutting down...".into();
                self.shut_down_meter();
            }
            Some(false) => {
                self.toast = "Rebooting...".into();
                self.restart_meter();
            }
            None => self.power_cancel = true,
        }
    }

    /// Whether the power menu was cancelled since the last ask: the live loop then sends the front panel's controller
    /// its CANCEL (`input::panel::PanelInput::cancel_power_off`).
    pub fn take_power_cancel(&mut self) -> bool {
        std::mem::take(&mut self.power_cancel)
    }

    /// Sets the clock's time of day: a clock that lost its date gets the first day this time of day can be on - the
    /// day this firmware was made, or the one after (1970 it is not).
    pub(super) fn set_time_of_day(&mut self, hour: u32, minute: u32, second: u32) -> Result<(), String> {
        let (off, floor) = (self.utc_offset_min, self.clock_floor());
        let day = if self.clock_is_set() { self.local() } else { super::Civil::local(floor, off) };
        let mut at = super::Civil { hour, minute, second, ..day };
        if at.unix_s(off) < floor {
            at = super::Civil::local(at.unix_s(off) + 86_400, off);
        }
        self.set_clock(at)
    }

    pub(super) fn apply(&mut self, a: Action) -> Result<(), String> {
        match a {
            Action::Function(f) => {
                // pressing the function the meter is in changes nothing: the trend and the read-out stay
                self.measure_function(f);
                self.screen = Screen::Main;
            }
            Action::Key(k) => {
                let f = self.key_function(k);
                self.measure_function(f);
                self.screen = Screen::Main;
            }
            Action::FourWire => match self.meter.settings().function {
                Function::Ohm2 => self.measure_function(Function::Ohm4),
                Function::Ohm4 => self.measure_function(Function::Ohm2),
                _ => return Err("4W is resistance's".into()),
            },
            Action::Sense => match self.meter.settings().function {
                Function::DcPower => {
                    let on = !self.meter.settings().power_sense;
                    self.meter.set_power_sense(on);
                    self.save_state();
                }
                _ => return Err("SENSE is DC power's".into()),
            },
            Action::CounterSwap => match self.meter.settings().function {
                Function::Freq => self.measure_function(Function::Period),
                Function::Period => self.measure_function(Function::Freq),
                _ => return Err("Frequency and period swap only while one is measured".into()),
            },
            Action::EnergyReset => self.meter.clear_energy(),
            Action::Auto => {
                // the calculations are off on AUTO; REL, a lens on the readings whatever their range, stays
                if self.meter.calculation() != Calculation::None {
                    self.meter.set_calculation(Calculation::None).map_err(String::from)?;
                }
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
                // as the rate list: where the manual fixes the rate there is nothing to step
                if let Some(rate) = Rate::fixed_for(self.meter.settings().function) {
                    self.toast = format!("rate is fixed: {}", rate.word());
                    return Ok(());
                }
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
                // (a type of the meter's: the user's sensor in use is let go - the one last used is kept)
                if ty != opendm858_hal::dm858::sensor::SensorType::User && self.usens.in_use.take().is_some() {
                    self.meter.set_user_curve(None);
                    self.save_usens();
                }
                self.meter.set_sensor_type(ty);
                if ty.is_tc() {
                    self.last_tc = ty;
                }
                self.sensor_cat = None;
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
            Action::MathDropdown => {
                self.toggle_list(ListKind::Math);
                self.screen = Screen::Main;
            }
            Action::Calc(c) => {
                self.close_list(ListKind::Math);
                self.set_calc(c)?;
            }
            Action::LimitToggle => {
                let on = !self.meter.limits().on;
                self.meter.set_limits(Limits { on, ..self.meter.limits() });
                if !on {
                    self.limit.pass = None;
                }
                self.save_state();
                self.toast = format!("Limit: {}", if on { "on" } else { "off" });
            }
            Action::LimitPass(p) => {
                self.limit.sound.pass = p;
                self.save_state();
                if p == super::limit_sound::PassSound::Chime {
                    self.play_tune(super::limit_sound::Tune::Chime);
                }
            }
            Action::LimitFail(f) => {
                self.limit.sound.fail = f;
                self.save_state();
                if f != super::limit_sound::FailSound::Off {
                    self.play_tune(super::limit_sound::Tune::Fail);
                }
            }
            Action::LimitSteady(ms) => {
                let (lo, hi) = super::limit_sound::STEADY_RANGE_MS;
                self.limit.sound.steady_ms = ms.clamp(lo, hi);
                self.save_state();
            }
            Action::LimitLength(l) => {
                self.limit.sound.length = l;
                self.save_state();
                self.play_tune(self.limit.sound.heard_in_use());
            }
            Action::ZeroDb => {
                // the level on show reads 0 dB: its power is the dB reference, the setting's too
                self.meter.zero_db().map_err(String::from)?;
                self.save_state();
                self.toast = format!("0 dB = {} dBm", crate::keyboard::si_number(self.meter.db_ref()));
            }
            Action::Rel => {
                // REL off, or on zeroed on the reading on show (the core takes it, in volts): beside MIN, MAX and
                // AVERAGE, which then show the relative readings; dB and dBm go off
                let on = !self.meter.rel();
                self.meter.set_rel(on).map_err(String::from)?;
            }
            Action::Second(None) => {
                self.second = None;
                self.screen = Screen::Main;
            }
            Action::Second(Some(f)) => {
                if !self.has_second() {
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
                // each read-out has its core: the swap trades them, with their trends; the user's setup stays the
                // main read-out's
                let kept = self.meter.user_setup();
                std::mem::swap(&mut self.meter, &mut s.meter);
                self.meter.set_user_setup(kept);
                std::mem::swap(&mut self.last, &mut s.last);
                self.display.reset();
            }
            Action::Beeper => {
                self.beeper = !self.beeper;
                self.meter.set_beeper(self.beeper);
                self.save_state();
            }
            Action::BeeperTone(hz) => {
                self.beeper_hz = hz;
                self.meter.set_beeper_tone(hz, true);
                self.save_state();
                self.toast = format!("Beeper tone: {} kHz", crate::keyboard::si_number(f64::from(hz) / 1000.0));
            }
            Action::BootDefaultSet(want) => {
                // it writes the eMMC's loader area: never on a PC (a card reader there is /dev/mmcblk0 too)
                if self.meter.is_sim() {
                    return Err("Boot default: only on the meter, not with the simulated front end".into());
                }
                if want == self.boot_default {
                    return Ok(());
                }
                match boot::switch(&BootDisk::meter(), want, &usb_roots) {
                    Ok(what) => {
                        self.boot_default = want;
                        self.toast = format!("Boot default: {what} - from the next start");
                        self.save_state();
                    }
                    Err(e) => self.toast = format!("Boot default: {e}"),
                }
            }
            Action::RemoteToggle => {
                self.remote_access.control = !self.remote_access.control;
                self.save_state();
                self.toast = if self.remote_access.control {
                    match self.network.address().filter(|ip| *ip != "0.0.0.0") {
                        Some(ip) => format!("Remote control: on - http://{ip}/ (no password)"),
                        None => "Remote control: on - no network".to_string(),
                    }
                } else {
                    "Remote control: off - the screen stays viewable".to_string()
                };
            }
            Action::BrowseConfirm => {
                if let Some(name) = self.install_confirm().map(str::to_string) {
                    self.close_install_confirm();
                    // every install brings its own path: the Files page's file, a network upload's, a script's
                    let Some(path) = self.pending_install.take() else {
                        return Err(format!("{name}: no file to install"));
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
                self.remote_access.control = false;
                self.save_state();
                self.note(
                    super::Severity::Info,
                    "Control is back at the meter: remote control is blocked",
                    Some(super::Pane::Network),
                );
            }
            Action::UsbEject => self.eject_stick()?,
            Action::PowerRestart => self.power(false),
            Action::PowerDown => self.power(true),
            Action::PowerKey if self.power_menu_open() => self.power_menu(Some(true)),
            Action::PowerKey => self.push_overlay(Overlay::PowerMenu),
            Action::PowerMenuDown => self.power_menu(Some(true)),
            Action::PowerMenuRestart => self.power_menu(Some(false)),
            Action::PowerMenuCancel => self.power_menu(None),
            Action::WifiForget => {
                if self.arm(Armed::Forget) {
                    self.network.config.wifi_ssid.clear();
                    self.network.config.wifi_psk.clear();
                    self.network.config.wifi_on = false;
                    self.apply_net();
                    self.say("Wi-Fi network forgotten");
                }
            }
            Action::SettingsReset => {
                if self.arm(Armed::Reset) {
                    self.reset_settings();
                    self.say("Every setting is as a new install has it");
                }
            }
            Action::DimAfter(minutes) => {
                self.dim_after = minutes;
                self.save_state();
            }
            Action::CfgVer(v) => {
                self.set_cfg_ver(v);
                self.save_state();
            }
            Action::Fuses(true) if !opendm858_hal::dm858::model::ten_amps() => self.push_overlay(Overlay::Fuses),
            Action::Fuses(ten_amps) => {
                self.set_fuses(Some(ten_amps));
                self.save_state();
            }
            Action::FusesConfirm => {
                self.overlays.retain(|o| !matches!(o, Overlay::Fuses));
                self.set_fuses(Some(true));
                self.save_state();
            }
            Action::CalCrystalClear => {
                self.cal.set_crystal(None, self.cal_now());
                self.say("The counter reads by the meter\u{2019}s own crystal figure again");
            }
            Action::CalExport => self.cal_export(),
            Action::CalNew(v) => self.cal_pop_open(v, None, false),
            Action::CalAddValue(at) => {
                // (a value nobody has yet: half the range, else a few others)
                let (fs, taken) = (at.end(), self.cal.values(at));
                let free = |x: &f64| !taken.iter().any(|v| (v.nominal - x).abs() < 0.02 * fs);
                let nominal = [0.5, 0.15, 0.85, -0.5]
                    .map(|s| s * fs)
                    .into_iter()
                    .filter(|x| at.two_way() || *x >= 0.0)
                    .find(free)
                    .unwrap_or(0.5 * fs);
                let value = super::calibration::ValueRef { at, value: self.cal.key_at(at, nominal) };
                self.cal_pop_open(value, None, true);
            }
            Action::CalChoose(v, choice) => match self.cal.choose(v, choice) {
                Ok(()) if choice == opendm858_hal::dm858::calibration::Choice::Inactive => {
                    let name = super::settings::cal_ref_text(v.at, self.cal.nominal(v));
                    self.say(&format!("{name} inactive: the range reads between its neighbours"));
                }
                Ok(()) => {}
                Err(why) => self.say(why),
            },
            Action::CalMenu(m) => self.toggle_list(ListKind::CalMeas(m)),
            Action::CalEdit(m) => {
                self.close_list(ListKind::CalMeas(m));
                if let Some((v, _)) = self.cal.meas(m) {
                    self.cal_pop_open(v, Some(m.id), false);
                }
            }
            Action::CalDelete(m) => {
                if self.arm(Armed::CalDelete(m)) {
                    self.close_list(ListKind::CalMeas(m));
                    self.cal.delete(m);
                    self.say("The measurement is deleted");
                }
            }
            Action::PopTab(t) => {
                if let Some(p) = self.cal.pop.as_mut() {
                    p.tab = t;
                }
            }
            Action::PopHow(how) => self.cal_pop_how(how),
            Action::PopMeasure => self.cal_pop_measure(),
            Action::PopOk => self.cal_pop_ok(),
            Action::PopCancel => self.cal_pop_close(),
            Action::UserSensorNew => self.us_new(),
            Action::SensorCategory(c) => self.sensor_category(c),
            Action::SensorEdit => self.sensor_edit(),
            Action::UserSensorUse(id) => {
                self.close_list(ListKind::Sensor);
                self.use_user_sensor(id);
            }
            Action::UserSensorInputDropdown(id) => self.toggle_list(ListKind::UserInput(id)),
            Action::UserSensorInputSet(id, f) => {
                self.close_list(ListKind::UserInput(id));
                self.us_input(id, f);
            }
            Action::UserSensorFit(id, fit) => self.us_fit(id, fit),
            Action::UserSensorDegree(id, d) => self.us_degree(id, d),
            Action::UserSensorDelete(id) => self.us_delete(id),
            Action::UserPointOpen(id, index) => self.us_pop_open(id, index),
            Action::UserPointTab(help) => {
                if let Some(p) = self.us_pop.as_mut() {
                    p.tab = if help { super::usens::PointTab::Help } else { super::usens::PointTab::Point };
                }
            }
            Action::UserPointMeasured(m) => self.us_pop_how(m),
            Action::UserPointMeasure => self.us_pop_measure(),
            Action::UserPointOk => self.us_pop_ok(),
            Action::UserPointCancel => self.us_pop_close(),
            Action::UserPointDelete => self.us_pop_delete(),
            Action::CalReset(at) => {
                if self.arm(Armed::CalReset) {
                    self.cal.reset(at);
                    self.say("This range reads by the factory\u{2019}s points again");
                }
            }
            Action::PowerCalRun => self.power_cal_run(),
            Action::PowerCalSave => self.power_cal_save(),
            Action::PowerCalReset => {
                if self.arm(Armed::PowerReset) {
                    self.cal.power_reset();
                    self.power_cal_reread();
                    self.say("Power reads on its nominal zeros and scales again");
                }
            }
            Action::InputZSet(z) => {
                self.meter.set_input_z(z);
                self.save_state();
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
                self.toast = format!("CONT threshold: {:.0} Ω", self.meter.continuity());
            }
            Action::ContThresholdUp => {
                self.step_cont_threshold(1);
                self.toast = format!("CONT threshold: {:.0} Ω", self.meter.continuity());
            }
            Action::TrendClear => {
                // the trend and MIN/MAX/AVERAGE are one set of statistics to the user: the core's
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
            Action::TrendZoom { seconds, x, width } => {
                let at = self.chart_at(width);
                self.trend.zoom(seconds, x, &at);
            }
            Action::TrendValueZoom { zoom } => self.trend.zoom_values(zoom),
            Action::Section(section) => {
                if section == Section::Second && !self.meter.is_sim() {
                    return Err("2ND is only supported with the simulated front end".into());
                }
                // live in every view: no paused chart or cursor waits behind another tab
                self.trend.live();
                self.section = section;
                self.save_state();
            }
            Action::UpdateCheck => self.update_check(),
            Action::UpdateChannelSet(c) => {
                if c != self.ota.channel {
                    self.ota.channel = c;
                    self.save_state();
                    self.update_check();
                }
            }
            Action::UpdateAtStartToggle => {
                self.ota.at_start = !self.ota.at_start;
                self.save_state();
            }
            Action::UpdateDownload => self.update_download(),
            Action::UpdateLater => self.update_later(),
            Action::UpdateNotes => self.update_notes(),
            Action::UpdateShow(v) => self.update_show(v),
            Action::UpdateTab(t) => self.ota.tab = t,
            Action::TrendScaleSet(scale) => {
                self.trend.set_scale(scale);
                self.save_state();
            }
            Action::FilterDropdown => self.toggle_list(ListKind::Filter),
            Action::NtcPresetDropdown => self.toggle_list(ListKind::NtcPreset),
            Action::NtcPresetSet(i) => {
                if let Some(t) = opendm858_dmm::core::sensor::NTC_PRESETS.get(usize::from(i)) {
                    let mut p = self.meter.sensor_params();
                    (p.ntc_r25, p.ntc_beta, p.ntc_curve) = (t.r25, t.beta, None);
                    self.meter.set_sensor_params(p);
                    self.save_state();
                    self.toast = format!("Thermistor: {}", t.name);
                }
                self.close_list(ListKind::NtcPreset);
            }
            Action::NtcCurveSet(curve) => {
                let mut p = self.meter.sensor_params();
                p.ntc_curve = Some(curve);
                self.meter.set_sensor_params(p);
                self.save_state();
                self.toast = format!("Thermistor: {}", curve.part());
                self.close_list(ListKind::NtcPreset);
            }
            Action::RtdCurveDropdown => self.toggle_list(ListKind::RtdCurve),
            Action::RtdCurveSet(rtd_curve) => {
                let p = self.meter.sensor_params();
                self.meter.set_sensor_params(opendm858_dmm::core::sensor::SensorParams { rtd_curve, ..p });
                self.save_state();
                self.toast = format!("RTD: {}", rtd_curve.name());
                self.close_list(ListKind::RtdCurve);
            }
            Action::SensorWiresSet(four_wire) => {
                let p = self.meter.sensor_params();
                self.meter.set_sensor_params(opendm858_dmm::core::sensor::SensorParams { four_wire, ..p });
                self.save_state();
            }
            Action::JunctionFixedSet(junction_fixed) => {
                let p = self.meter.sensor_params();
                self.meter.set_sensor_params(opendm858_dmm::core::sensor::SensorParams { junction_fixed, ..p });
                self.save_state();
            }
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
            Action::TempUnitSet(u) => {
                self.set_temp_unit(u);
                self.save_state();
            }
            Action::BarToggle => {
                self.bar_on = !self.bar_on;
                self.save_state();
            }
            Action::FilesOpen => self.files_open(),
            Action::FilesEnter(i) => {
                self.close_list(ListKind::FileMenu);
                self.files_enter(i);
            }
            Action::FilesSort(by) => self.files_sort(by),
            Action::DatePickOpen => self.date_pick_open(),
            Action::TimePickOpen => self.time_pick_open(),
            Action::Pick(p) => self.pick(p)?,
            Action::FilesMenu(i) => self.files_menu(i),
            Action::FilesRename => {
                self.close_list(ListKind::FileMenu);
                self.apply(Action::KbOpen(KbTarget::FileName))?;
            }
            Action::FilesInstall => {
                self.close_list(ListKind::FileMenu);
                self.files_install()?;
            }
            Action::FilesDelete => {
                if self.arm(Armed::FilesDelete) {
                    self.files_delete()?;
                }
            }
            Action::Local => self.ask_local(),
            Action::Locked => self.toast = super::PROGRAM_LOCKED.into(),
            Action::IdentifyOff => self.programs.identify = false,
            Action::ScpiToggle => {
                self.programs.on = !self.programs.on;
                self.save_state();
            }
            Action::ScpiLanguageDropdown => self.toggle_list(ListKind::ScpiLanguage),
            Action::ScpiLanguageSet(l) => {
                self.programs.language = l;
                self.close_list(ListKind::ScpiLanguage);
                self.save_state();
                self.toast = format!("Commands: {}", l.name());
            }
            Action::MdnsToggle => {
                self.programs.mdns.on = !self.programs.mdns.on;
                self.save_state();
            }
            // the network's settings wait for APPLY (the settings' pending bar): nothing is kept before it
            Action::NetModeSet(mode) => self.network.config.mode = mode,
            Action::NetSshToggle => self.network.config.ssh_enabled = !self.network.config.ssh_enabled,
            Action::WifiToggle => {
                self.network.config.wifi_on = !self.network.config.wifi_on;
                // switched on with no network chosen: the networks in range, for the page that picks one
                if self.network.config.wifi_on && self.network.wifi_networks.is_empty() {
                    self.wifi_scan();
                }
            }
            Action::WifiScan => self.wifi_scan(),
            Action::WifiSsidSet(i) => {
                if let Some(w) = self.network.wifi_networks.get(i) {
                    if self.network.config.wifi_ssid != w.ssid {
                        // another network: its password is another one too
                        self.network.config.wifi_psk.clear();
                    }
                    self.network.config.wifi_ssid = w.ssid.clone();
                    self.network.config.wifi_on = true;
                }
                // (the page stays: the chosen network's password is on it)
            }
            Action::WarmupChecksToggle => {
                self.warmup.checks = !self.warmup.checks;
                self.save_state();
                self.toast =
                    format!("Temperature checks after warm-up: {}", if self.warmup.checks { "on" } else { "off" });
            }
            Action::ChopToggle => {
                let on = !self.meter.settings().chop;
                // the chopper moves the offset: the core starts a new segment of readings and statistics
                self.meter.set_chop(on);
                self.save_state();
                self.toast = format!("AD1 chop: {}", if on { "on" } else { "off" });
            }
            Action::NetApply => self.apply_net(),
            Action::NetDiscard => self.network.config = self.network.applied.clone(),
            Action::KbOpen(target) => {
                let kb = Keyboard::open(target, self);
                self.push_overlay(Overlay::Keyboard(kb));
                self.caret_since = self.clock.now();
            }
            Action::KbInput(c) => self.with_keyboard(|kb| kb.input(c)),
            Action::KbDel => self.with_keyboard(Keyboard::delete),
            Action::KbPoint => self.with_keyboard(Keyboard::point),
            Action::KbSign => self.with_keyboard(Keyboard::flip_sign),
            Action::KbUnit(u) => self.with_keyboard(|kb| kb.pick_unit(u)),
            Action::KbShift => self.with_keyboard(|kb| kb.shift = !kb.shift),
            Action::KbPage(page) => self.with_keyboard(|kb| {
                kb.page = page;
                kb.shift = false;
            }),
            Action::KbOk => {
                let Some(kb) = self.keyboard() else { return Ok(()) };
                match kb.check() {
                    Err(why) => self.with_keyboard(|kb| kb.error = why),
                    Ok(value) => {
                        let target = kb.target;
                        self.take_keyboard();
                        self.take_value(target, value)?;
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
            Action::SettingsToggle => {
                if self.settings_page().is_some() {
                    self.close_settings();
                } else {
                    self.open_settings(Page::section(self.settings_last));
                }
                self.screen = Screen::Main;
            }
            Action::SettingsOpen(page) => {
                match page.sub {
                    // the networks in range, fresh each time their page opens
                    Some(super::settings::Sub::Wifi) if self.settings_page() != Some(page) => self.wifi_scan(),
                    Some(super::settings::Sub::OlderVersions) => self.update_list(),
                    _ => {}
                }
                self.open_settings(page);
                self.screen = Screen::Main;
            }
            Action::SettingsBack => {
                let on_files = matches!(self.settings_page().and_then(|p| p.sub), Some(super::settings::Sub::Files));
                if !(on_files && self.files_back()) {
                    self.settings_back();
                }
            }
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

    /// A key on the open keyboard: the caret stands still from it, then blinks again.
    fn with_keyboard(&mut self, key: impl FnOnce(&mut Keyboard)) {
        if let Some(kb) = self.keyboard_mut() {
            key(kb);
            self.caret_since = self.clock.now();
        }
    }

    /// The keyboard's caret: shown for 530 ms after a key, then hidden as long, and so on - a text field's calm blink,
    /// in time rather than in frames (the meter draws them as fast as the readings come).
    pub fn caret_on(&self) -> bool {
        const HALF_MS: u128 = 530;
        (self.clock.now().saturating_duration_since(self.caret_since).as_millis() / HALF_MS).is_multiple_of(2)
    }

    /// What a keyboard's OK gives `target`. A threshold, a limit, the network's fields are kept (the network's wait for
    /// APPLY); a date keeps the time of day and a time the date (the clock is set at once); the offset from UTC.
    fn take_value(&mut self, target: KbTarget, value: KbValue) -> Result<(), String> {
        let (number, text) = match value {
            KbValue::Number(v) => (v, String::new()),
            KbValue::Text(t) => (f64::NAN, t),
        };
        match target {
            KbTarget::ContThreshold => {
                self.meter.set_continuity(number);
                self.save_state();
            }
            KbTarget::DbRef => {
                self.meter.set_db_ref(number);
                self.save_state();
            }
            KbTarget::DbmOhm => {
                self.meter.set_dbm_ohm(number);
                self.save_state();
            }
            KbTarget::LimitLo => {
                self.meter.set_limits(Limits { lo: number, ..self.meter.limits() });
                self.save_state();
            }
            KbTarget::NtcR25 | KbTarget::NtcBeta | KbTarget::DiodeSlope | KbTarget::RtdR0 | KbTarget::JunctionC => {
                let mut p = self.meter.sensor_params();
                match target {
                    // a beta model's figure typed: the beta model it is
                    KbTarget::NtcR25 => (p.ntc_r25, p.ntc_curve) = (number, None),
                    KbTarget::NtcBeta => (p.ntc_beta, p.ntc_curve) = (number, None),
                    KbTarget::RtdR0 => p.rtd_r0 = number,
                    KbTarget::JunctionC => p.junction_c = number,
                    _ => p.diode.slope = number,
                }
                self.meter.set_sensor_params(p);
                self.save_state();
            }
            KbTarget::DiodeCal => {
                self.meter.calibrate_diode(number).map_err(String::from)?;
                self.save_state();
                let d = self.meter.sensor_params().diode;
                self.toast = format!("1N4148: {:.4} V at {} \u{b0}C", d.vf, crate::keyboard::si_number(d.t_ref));
            }
            KbTarget::LimitHi => {
                self.meter.set_limits(Limits { hi: number, ..self.meter.limits() });
                self.save_state();
            }
            KbTarget::LimitSteady => {
                let (lo, hi) = super::limit_sound::STEADY_RANGE_MS;
                self.limit.sound.steady_ms = ((number * 1000.0).round() as u32).clamp(lo, hi);
                self.save_state();
            }
            KbTarget::WifiSsid => {
                if self.network.config.wifi_ssid != text {
                    self.network.config.wifi_psk.clear();
                }
                self.network.config.wifi_ssid = text;
                self.network.config.wifi_on = true;
            }
            KbTarget::WifiPsk => self.network.config.wifi_psk = text,
            KbTarget::HostName => self.set_host_name(text),
            KbTarget::FileName => self.files_rename(&text)?,
            KbTarget::Date => {
                let (year, month, day) = super::clock::parse_date(&text).ok_or("no such date")?;
                self.set_clock(super::Civil { year, month, day, ..self.local() })?;
            }
            KbTarget::Time => {
                let (hour, minute, second) = super::clock::parse_time(&text).ok_or("no such time")?;
                self.set_time_of_day(hour, minute, second)?;
            }
            KbTarget::UtcOffset => {
                self.utc_offset_min = super::clock::parse_offset(&text).ok_or("no such offset")?;
                self.save_state();
            }
            KbTarget::CalCrystal => self.cal.set_crystal(Some((number * 1000.0).round() as i64), self.cal_now()),
            KbTarget::UsName(id) => self.us_text(id, true, &text)?,
            KbTarget::UsUnit(id) => self.us_text(id, false, &text)?,
            KbTarget::UsIn => self.us_pop_take(true, number),
            KbTarget::UsOut => self.us_pop_take(false, number),
            // the popup's boxes: a new value's nominal (its exact value moves with it while it is the nominal), the
            // reference's exact value, its uncertainty, a typed count
            KbTarget::PopValue => {
                if let Some(v) = self.cal.pop.as_ref().map(|p| p.value) {
                    let (was, key) = (self.cal.nominal(v), self.cal.key_at(v.at, number));
                    if let Some(p) = self.cal.pop.as_mut() {
                        if p.reference == was {
                            p.reference = number;
                        }
                        p.value.value = key;
                    }
                }
            }
            KbTarget::PopRef | KbTarget::PopPct | KbTarget::PopFloor | KbTarget::PopCount => {
                if let Some(p) = self.cal.pop.as_mut() {
                    match target {
                        KbTarget::PopRef => p.reference = number,
                        KbTarget::PopPct => p.pct = Some(number),
                        KbTarget::PopFloor => p.floor = Some(number),
                        _ => {
                            p.count = Some(number.round());
                            p.read = false;
                        }
                    }
                }
            }
            t => {
                if let Some(field) = self.network.field_mut(t) {
                    *field = text;
                }
            }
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

    /// The backlight as the brightness setting has it, or dimmed while the screen is left alone ([`super::DIM_LEVEL`]).
    pub(super) fn apply_brightness(&self) {
        if cfg!(test) {
            return;
        }
        let pct = if self.dimmed { self.brightness.min(super::DIM_LEVEL) } else { self.brightness };
        let _ = opendm858_hal::dm858::brightness::set_brightness_percent(i32::from(pct));
    }

    pub(super) fn step_cont_threshold(&mut self, dir: i32) {
        const STEPS: [f64; 10] = CONT_THRESHOLD_STEPS;
        let cur = self.meter.continuity();
        let mut idx = STEPS
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                (cur - **a).abs().partial_cmp(&(cur - **b).abs()).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i as i32)
            .unwrap_or(3);
        idx = (idx + dir).clamp(0, STEPS.len() as i32 - 1);
        self.meter.set_continuity(STEPS[idx as usize]);
        self.save_state();
    }
}
