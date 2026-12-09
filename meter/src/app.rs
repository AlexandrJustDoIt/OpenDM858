// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter's state and what the front panel and the touch screen can ask it to do.
//!
//! Every input (a key, a tap, a script line) becomes an [`Action`]; [`App::run`] applies it and takes one measurement,
//! as one frame of the stock app does. The front end is the simulator by default, or real hardware on Linux.
//!
//! The 2ND measurement is a second meter with its own simulator. Both see the same simulated input, so the 2ND read-out
//! shows that input in its own function; on a real meter the two functions would share one front end. 2ND is currently
//! only supported with the simulated front end.

use std::path::PathBuf;

use opendm858_dmm::{Calculation, Function, Meter, Range, Rate, Reading, Unit};
use opendm858_hal::dm858::frontend::{AdRaw, FrontEnd, Sim};
use opendm858_hal::dm858::range;

use crate::theme::{Theme, ThemeId};
use crate::keyboard::{KbTarget, Keyboard};
use crate::net::{NetConfig, NetMode};

#[cfg(target_os = "linux")]
use opendm858_hal::dm858::stock_hw::{ActuationPolicy, Noop595, Shift595, StockFrontEnd, Sysfs595};

/// Screens of the meter. `Main` shows the readings; the others replace the body under the top tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Main,
    Browse,
    Functions,
    Math,
    Trigger,
    Second,
    Network,
    About,
}

impl Screen {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Browse => "browse",
            Self::Functions => "functions",
            Self::Math => "math",
            Self::Trigger => "trigger",
            Self::Second => "second",
            Self::Network => "network",
            Self::About => "about",
        }
    }
}

/// The continuity threshold steps in ohm (the stock's short-circuit resistance, default 10 Ω).
pub const CONT_THRESHOLD_STEPS: [f64; 10] = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0];

/// The selectable size of the main value. X-Huge is what the screen drew before the setting existed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueFont {
    Big,
    Huge,
    Xhuge,
    Mega,
}

impl ValueFont {
    pub const ALL: [ValueFont; 4] = [ValueFont::Big, ValueFont::Huge, ValueFont::Xhuge, ValueFont::Mega];

    /// The share of the face's largest size this setting means, in percent: every face keeps its
    /// proportions and the setting stays effective on wide and narrow faces alike. Mega is the
    /// largest proportional size the value field fits and the steps below it are visible ones -
    /// the old 78/93/97/100 ran two pairs almost alike.
    pub fn fill(self) -> i32 {
        match self {
            Self::Big => 55,
            Self::Huge => 70,
            Self::Xhuge => 85,
            Self::Mega => 100,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Big => "Big",
            Self::Huge => "Huge",
            Self::Xhuge => "X-Huge",
            Self::Mega => "Mega",
        }
    }
}

/// Pages in the main menu overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuPage {
    Root,
    Settings,
    Network,
    Display,
    System,
    Limits,
}

impl MenuPage {
    pub const fn title(self) -> &'static str {
        match self {
            Self::Root => "Menu",
            Self::Settings => "Settings",
            Self::Network => "Network",
            Self::Display => "Display",
            Self::System => "System",
            Self::Limits => "Limit",
        }
    }
}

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

/// Measurement front end: simulator or real hardware.
pub enum Front {
    Sim(Sim),
    #[cfg(target_os = "linux")]
    Hw(StockFrontEnd<Box<dyn Shift595>>),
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
        Ok(Front::Hw(hw))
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

/// The 2ND measurement: its own meter and front end, and its last reading (simulated only).
pub struct Second {
    pub meter: Meter,
    pub sim: Sim,
    pub last: Option<Reading>,
}

pub struct App {
    pub meter: Meter,
    pub front: Front,
    pub screen: Screen,
    /// The last reading the meter produced; `None` before the first measurement.
    pub last: Option<Reading>,
    pub second: Option<Second>,
    pub beeper: bool,
    /// Boot OpenDM858 by default (the recovery slot), see Action::BootDefaultToggle.
    pub boot_default: bool,
    /// One line of feedback: an refused action, or a note on an unsupported control.
    pub toast: String,
    /// Last raw HY3131 acquisition (AD1/AD2 debug) read from the front end.
    pub ad: Option<AdRaw>,
    /// Measurements taken so far, shown in the status bar and checked by scripts.
    pub frames: u64,
    pub theme_id: ThemeId,
    pub theme: Theme,
    /// Continuity threshold in ohms (CONT mode beeps when resistance <= threshold).
    pub cont_threshold: f64,
    /// Display brightness in percent (1..100), stock-like scaling applied on set.
    pub brightness: u8,
    /// Whether continuity beeper output is currently commanded on (to toggle only on transitions).
    cont_beep_output: bool,
    /// Last DIODE beep range: 0=none, 1=0.030..0.75V, 2=0.75..2.0V.
    diode_beep_range: u8,
    #[cfg(target_os = "linux")]
    ord_gpio: Option<std::fs::File>,
    /// Cached ord_gpio_ctl beeper state flag (STATE_SET). Driver starts disabled; tracked for stock-like SWITCH-only transitions.
    #[cfg(target_os = "linux")]
    ord_state_enabled: bool,
    /// Ethernet/network configuration (persisted).
    pub net: NetConfig,
    /// Cached network status text for UI display.
    pub net_status: String,
    /// The on-screen keyboard, when it is up.
    pub keyboard: Option<Keyboard>,
    /// Pass/fail limit testing (issue #8): color + beep on out-of-limit.
    pub limit_on: bool,
    pub limit_lo: f64,
    pub limit_hi: f64,
    /// Last limit verdict (true=PASS, false=FAIL, None=inactive/no reading).
    pub limit_pass: Option<bool>,
    limit_beep_output: bool,
    /// Internal (CJ/die) temperature samples (deg C, time) for warm-up/settled indicator.
    pub internal_temps: Vec<(std::time::Instant, f64)>,
    /// Reading stability tracking for "SETTLED" indicator.
    settle_window: Vec<(std::time::Instant, f64)>,
    pub settled: bool,
    /// Main-screen AUTO/range dropdown visible.
    pub range_dropdown: bool,
    /// Main-screen polling rate dropdown visible.
    pub rate_dropdown: bool,
    /// Main-screen sensor-type dropdown visible (Sensor function).
    pub sensor_dropdown: bool,
    /// Display smoothing state: the running average of the readings and the last time the
    /// visible number moved. Bench-meter behaviour - the digits settle instead of flickering
    /// at every sample (the trend and the statistics keep the raw values).
    disp_ema: Option<f64>,
    disp_at: Option<std::time::Instant>,
    /// Update file browser: current directory, its entries (name, is_dir), and the file
    /// chosen for install (shown as a confirmation over the listing).
    /// The range of the last trend sample: a sample taken while the range is changing
    /// (the autorange walk on an open circuit) decodes against the wrong calibration curve
    /// and lands in the chart and the MIN/MAX as an impossible value.
    trend_range: Option<Range>,
    /// OL debounce: an open circuit freezes the trend after a few overloaded samples
    /// (a single one is a contact blip), and the trace resumes when the input returns.
    ol_frames: u32,
    trend_hold: bool,
    /// Samples wait here ~200 ms before the chart draws them: the window where an open
    /// circuit (or a range change) cancels them, so no transition garbage reaches the trend.
    trend_pending: Vec<(std::time::Instant, f32)>,
    /// After a range change / OL / reconnect, hold off trend samples for a moment so the
    /// settling transient (and autorange walk) does not paint unreal min/max on the chart.
    trend_block_until: Option<std::time::Instant>,
    pub browse_dir: String,
    pub browse_entries: Vec<(String, bool)>,
    pub browse_confirm: Option<String>,
    /// The font size of the main value (the Display settings page).
    pub value_font: ValueFont,
    /// Its dropdown visible.
    pub value_font_dropdown: bool,
    /// The face the big value is drawn in (the name of an atlas value face).
    pub value_face: String,
    /// The top bar's value-font combobox is open.
    pub value_face_dropdown: bool,
    /// The theme list is open.
    pub theme_dropdown: bool,
    /// Current menu page, if open.
    pub menu_page: Option<MenuPage>,
    /// Menu back stack.
    pub menu_stack: Vec<MenuPage>,
    /// Recent main-reading values for trend plot (OL/invalid = NaN).
    pub trend: Vec<f32>,
    /// Last time a trend sample was pushed (rate-limits trend scroll speed).
    trend_last_push: Option<std::time::Instant>,
    /// Trend sample interval in ms; 0 = auto (follows measurement rate).
    pub trend_ms: u64,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    /// DCV, auto range, 99.996 mV on the simulated input (the reference picture's value).
    pub fn new() -> Self {
        Self::with_front(Front::sim_default())
    }

    pub fn with_front(front: Front) -> Self {
        let mut app = Self {
            meter: Meter::new(),
            front,
            screen: Screen::Main,
            last: None,
            second: None,
            beeper: false,
            boot_default: boot_default_from_hardware(),
            toast: String::new(),
            ad: None,
            frames: 0,
            theme_id: ThemeId::default(),
            theme: Theme::default(),
            cont_threshold: 10.0,
            limit_on: false,
            limit_lo: 0.0,
            limit_hi: 1.0,
            limit_pass: None,
            limit_beep_output: false,
            internal_temps: Vec::new(),
            settle_window: Vec::new(),
            settled: false,
            brightness: 100,
            cont_beep_output: false,
            diode_beep_range: 0,
            #[cfg(target_os = "linux")]
            ord_gpio: None,
            #[cfg(target_os = "linux")]
            ord_state_enabled: false,
            net: NetConfig::default(),
            net_status: String::new(),
            keyboard: None,
            range_dropdown: false,
            rate_dropdown: false,
            sensor_dropdown: false,
            disp_ema: None,
            disp_at: None,
            trend_range: None,
            ol_frames: 0,
            trend_hold: false,
            trend_pending: Vec::new(),
            trend_block_until: None,
            browse_dir: String::new(),
            browse_entries: Vec::new(),
            browse_confirm: None,
            value_font: ValueFont::Mega,
            value_font_dropdown: false,
            value_face: "Audimat".to_string(),
            value_face_dropdown: false,
            theme_dropdown: false,
            menu_page: None,
            menu_stack: Vec::new(),
            trend: Vec::new(),
            trend_last_push: None,
            trend_ms: 0,
        };
        if !cfg!(test) {
            app.restore_saved_state();
            // the boot choice reflects the flag on the device, not what was saved last time
            app.boot_default = boot_default_from_hardware();
            app.apply_brightness();
            app.refresh_net_status();
        } else {
            app.refresh_net_status();
        }
        app.measure();
        app
    }

    fn state_path() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("OPEN_DM_STATE_PATH") {
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
        for p in ["/data/opendm858/state.txt", "/var/lib/opendm858/state.txt", "/tmp/opendm858-state.txt"] {
            // prefer existing parent or writable-looking locations; saving will also try to create dirs
            if std::path::Path::new(p).exists() || std::path::Path::new(p).parent().map(|d| d.exists()).unwrap_or(false) {
                return Some(PathBuf::from(p));
            }
        }
        // default to /data/opendm858/state.txt; save will be best-effort
        Some(PathBuf::from("/data/opendm858/state.txt"))
    }

    fn restore_saved_state(&mut self) {
        let Some(path) = Self::state_path() else { return };
        let Ok(text) = std::fs::read_to_string(&path) else { return };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                match k.trim() {
                    "function" => {
                        let v = v.trim();
                        if let Some(f) = Function::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(v)) {
                            if self.meter.settings().function != f {
                                self.meter.set_function(f);
                            }
                        }
                    }
                    "theme" => {
                        if let Some(id) = ThemeId::parse(v.trim()) {
                            self.theme_id = id;
                            self.theme = id.theme();
                        }
                    }
                    "cont_threshold" => {
                        if let Ok(v) = v.trim().parse::<f64>() {
                            if v.is_finite() && v > 0.0 {
                                self.cont_threshold = v;
                            }
                        }
                    }
                    "brightness" => {
                        if let Ok(v) = v.trim().parse::<i32>() {
                            self.brightness = v.clamp(1, 100) as u8;
                        }
                    }
                    "trend_ms" => {
                        if let Ok(v) = v.trim().parse::<u64>() {
                            self.trend_ms = match v { 0 | 20 | 50 | 100 | 200 | 400 => v, _ => 0 };
                        }
                    }
                    "rate" => {
                        if let Some(r) = Rate::parse(v) {
                            self.meter.set_rate(r);
                        }
                    }
                    "sensor" => {
                        if let Some(t) = opendm858_hal::dm858::sensor::SensorType::ALL
                            .iter()
                            .find(|t| t.name().eq_ignore_ascii_case(v.trim()))
                        {
                            self.meter.set_sensor_type(*t);
                        }
                    }
                    "value_font" => {
                        if let Some(vf) = ValueFont::ALL.iter().find(|vf| vf.name().eq_ignore_ascii_case(v.trim())) {
                            self.value_font = *vf;
                        }
                    }
                    "value_face" | "digits" => {
                        let fonts = opendm858_render::Fonts::global();
                        if fonts.values.iter().any(|vf| vf.name.eq_ignore_ascii_case(v.trim())) {
                            self.value_face = v.trim().to_string();
                        }
                    }
                    "boot_default" => {
                        self.boot_default = matches!(v.trim(), "1" | "true" | "on" | "yes");
                    }
                    "chop" => {
                        let chop = matches!(v.trim(), "1" | "true" | "on" | "yes");
                        self.meter.set_chop(chop);
                    }
                    "limit_on" => {
                        self.limit_on = matches!(v.trim(), "1" | "true" | "on" | "yes");
                    }
                    "limit_lo" => { if let Ok(v) = v.trim().parse() { self.limit_lo = v; } }
                    "limit_hi" => { if let Ok(v) = v.trim().parse() { self.limit_hi = v; } }
                    _ => {
                        self.net.apply_kv(k.trim(), v);
                    }
                }
            } else {
                // backward compat: bare function name on first line
                if let Some(f) = Function::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(line)) {
                    if self.meter.settings().function != f {
                        self.meter.set_function(f);
                    }
                }
            }
        }
    }

    fn save_state(&self) {
        if cfg!(test) {
            return;
        }
        let Some(path) = Self::state_path() else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut content = format!(
            "function={}\ntheme={}\ncont_threshold={}\nbrightness={}\ntrend_ms={}\nrate={}\nsensor={}\nvalue_font={}\nvalue_face={}\nboot_default={}\nchop={}\nlimit_on={}\nlimit_lo={}\nlimit_hi={}\n",
            self.meter.settings().function.name(),
            self.theme_id.key(),
            self.cont_threshold,
            self.brightness,
            self.trend_ms,
            self.meter.settings().rate.word(),
            self.meter.settings().sensor_type.name(),
            self.value_font.name(),
            self.value_face,
            if self.boot_default { "on" } else { "off" },
            if self.meter.settings().chop { "on" } else { "off" },
            if self.limit_on { "on" } else { "off" },
            self.limit_lo,
            self.limit_hi
        );
        content.push_str(&self.net.save_lines());
        let _ = std::fs::write(path, content);
    }

    pub fn set_theme(&mut self, id: ThemeId) {
        self.theme_id = id;
        self.theme = id.theme();
        self.save_state();
    }

    /// Sets the simulated input of the main (and 2ND, if sim) measurements.
    pub fn set_input(&mut self, v: f64) {
        if let Err(e) = self.front.set_input(v) {
            self.toast = e;
            return;
        }
        if let Some(s) = self.second.as_mut() {
            s.sim.set_input(v);
        }
    }

    /// One frame without the trend interval gate (the `frames` script command): every frame becomes
    /// a trend sample, so scripts and demos fill the trend without waiting out wall time.
    pub fn measure_unclocked(&mut self) {
        self.trend_last_push = None;
        self.measure();
    }

    /// One measurement of each active meter, as one frame of the stock app.
    pub fn measure(&mut self) {
        self.frames += 1;
        match self.meter.measure(&mut self.front) {
            // a phased read has not produced a reading yet - the screen keeps the last one
            Ok(None) => {}
            Ok(Some(r)) => {
                let interval_ms = if self.trend_ms > 0 {
                    self.trend_ms
                } else {
                    match self.meter.settings().rate {
                        Rate::Slow => 800u64,
                        Rate::Medium => 400u64,
                        Rate::Fast => 200u64,
                    }
                };
                // Display smoothing: an EMA per rate plus a move throttle, so "Slow" behaves
                // like a bench meter instead of a nervous 20 Hz readout. Overload always shows
                // immediately; the trend and statistics above keep the raw sample.
                let mut r = r;
                let r_range = r.range;
                let r_overload = r.overload;
                let mut show = true;
                if !cfg!(test) && !r.overload {
                    let cont = self.meter.settings().function == Function::Cont;
                    let (alpha, min_ms) = if cont {
                        // continuity is the buzzer mode: its raw noise at a short is +-0.3 Ohm
                        // (probe thermal EMF), so it smooths hard whatever the rate says
                        (0.05f64, 200u64)
                    } else {
                        match self.meter.settings().rate {
                            Rate::Slow => (0.12f64, 400u64),
                            Rate::Medium => (0.3, 200),
                            Rate::Fast => (1.0, 0),
                        }
                    };
                    let e0 = self.disp_ema.unwrap_or(r.value);
                    // An input step (probe contact, a new resistor) must show at once - the
                    // averaging is for noise, not for hiding a changed value. The step
                    // threshold is 5% of the shown value but at least 0.2% of the range: near
                    // zero (the continuity buzzer!) a purely relative threshold fires on every
                    // noise blip and the filter never smooths at all.
                    let fs = opendm858_hal::dm858::range::full_scale(
                        r.function.wire(),
                        match r.range {
                            Range::Index(i) => i as i8,
                            _ => 0,
                        },
                    );
                    // the continuity input noise is +-0.5 Ohm - below its step floor, so no
                    // noise blip is ever taken for a changed value
                    let floor = if cont { 1.5 } else { fs * 0.002 };
                    let step = (r.value - e0).abs() > (e0.abs() * 0.05).max(floor);
                    let e = e0 + if step { 1.0 } else { alpha } * (r.value - e0);
                    self.disp_ema = Some(e);
                    // Resistance cannot be negative: the decode extrapolates below zero on
                    // probe-contact transients (a -6.2 Ohm spike) and that poisoned MIN/MAX.
                    // REL and the other calculations keep their sign.
                    let ohm = r.calculation.is_none()
                        && matches!(
                            r.function,
                            Function::Ohm2 | Function::Ohm4 | Function::Cont
                        );
                    r.value = if ohm && e < 0.0 { 0.0 } else { e };
                    // A deadband of one count of the 5.5-digit resolution: the slow wander
                    // of a low-ohm measurement (thermal EMFs at the probes - the raw noise
                    // here is +-2 mOhm with a +-3 mOhm drift on a 1 Ohm resistor) does not
                    // nudge the visible digits on every sample; a one-count change passes.
                    let lsb = fs / 50_000.0;
                    if !step {
                        if let Some(prev) = self.last.as_ref() {
                            if (e - prev.value).abs() < lsb {
                                show = false;
                            }
                        }
                    }
                    if step {
                        self.disp_at = Some(std::time::Instant::now());
                    } else if let Some(t) = self.disp_at {
                        if t.elapsed().as_millis() as u64 >= min_ms {
                            self.disp_at = Some(std::time::Instant::now());
                        } else {
                            show = false;
                        }
                    } else {
                        self.disp_at = Some(std::time::Instant::now());
                    }
                }
                if show {
                    self.last = Some(r);
                }
                // the trend draws what the digits show (the smoothed value), not the raw
                // samples - a noisy chart under a frozen number was confusing. On an open
                // circuit the chart freezes (after the debounce, so a contact blip does not
                // stop it) and resumes with the input.
                let now = std::time::Instant::now();
                let was_hold = self.trend_hold;
                if r_overload {
                    self.ol_frames = self.ol_frames.saturating_add(1);
                    if self.ol_frames >= 3 {
                        self.trend_hold = true;
                    }
                    // an open circuit eats the transition samples: the garbage that leads
                    // into the OL must never reach the chart
                    self.trend_pending.clear();
                    // keep extending the settle window so the first real value after
                    // reconnect gets a full 1 s to settle (no garbage on the chart/min/max)
                    self.trend_block_until = Some(now + std::time::Duration::from_secs(1));
                } else {
                    self.ol_frames = 0;
                    self.trend_hold = false;
                    if was_hold {
                        // reconnected after OL: ignore the settling / autorange walk for 1 s
                        self.trend_pending.clear();
                        self.trend_block_until = Some(now + std::time::Duration::from_secs(1));
                    }
                }
                // nothing goes into the trend while the range is being chosen: a sample
                // decoded against the wrong range's calibration is an impossible value.
                // On a range change drop the transition garbage and move to the new range
                // (otherwise a stale trend_range would block all future samples).
                let range_changed = self.trend_range.is_some_and(|rg| rg != r_range);
                if range_changed {
                    self.trend_pending.clear();
                    self.trend_range = Some(r_range);
                    self.trend_block_until = Some(now + std::time::Duration::from_secs(1));
                    self.settle_window.clear();
                    self.settled = false;
                }
                let blocked = self.trend_block_until.is_some_and(|t| now < t);
                let push = self.trend_last_push.map_or(true, |t| now.duration_since(t).as_millis() as u64 >= interval_ms)
                    && !range_changed
                    && !self.trend_hold
                    && !blocked;
                if push {
                    self.trend_range = Some(r_range);
                    let v = match self.last.as_ref() {
                        Some(l) if !l.overload => l.value as f32,
                        _ => f32::NAN,
                    };
                    // the sample waits ~200 ms in the buffer before the chart draws it -
                    // the window where an OL or a range change cancels it
                    self.trend_pending.push((now, v));
                    self.trend_last_push = Some(now);
                }
                // draw what has aged past the delay
                let mut i = 0;
                while i < self.trend_pending.len() {
                    if self.trend_pending[i].0.elapsed().as_millis() >= 200 {
                        let (_, v) = self.trend_pending.remove(i);
                        self.trend.push(v);
                        if self.trend.len() > 600 {
                            let drop = self.trend.len() - 600;
                            self.trend.drain(0..drop);
                        }
                    } else {
                        i += 1;
                    }
                }
                if let Some(t) = r.internal_temp_c {
                    if t.is_finite() {
                        self.internal_temps.push((now, t));
                        if self.internal_temps.len() > 600 { let drop = self.internal_temps.len()-600; self.internal_temps.drain(0..drop); }
                    }
                }
                self.check_continuity();
                self.update_limit();
                self.update_settled(now);
            }
            Ok(None) => {}
            Err(e) => {
                // With hardware, decoded read is not implemented yet (expected). Avoid spamming the generic
                // "not implemented" toast every tick, but surface configure/safety errors when present.
                let hw = !self.front.is_sim();
                if hw && matches!(e, opendm858_hal::dm858::frontend::FrontEndError::NotImplemented) {
                    if let Some(msg) = self.front.hw_last_error() {
                        self.toast = msg.to_string();
                    }
                    // else: read/decode not implemented - keep existing toast/status
                } else {
                    self.toast = e.to_string();
                }
            }
        }
        if let Some(s) = self.second.as_mut() {
            match s.meter.measure(&mut s.sim) {
                Ok(Some(r)) => s.last = Some(r),
                Ok(None) => {}
                Err(e) => self.toast = e.to_string(),
            }
        }
    }

    /// Applies an action and takes a measurement. A refused action leaves the state as it was and says why in `toast`.
    pub fn run(&mut self, a: Action) {
        self.toast.clear();
        if let Err(e) = self.apply(a) {
            self.toast = e;
        }
        self.measure();
    }

    fn apply_brightness(&self) {
        if cfg!(test) {
            return;
        }
        let _ = opendm858_hal::dm858::brightness::set_brightness_percent(self.brightness as i32);
    }

    fn step_brightness(&mut self, dir: i32) {
        let cur = self.brightness as i32;
        let next = (cur + dir * 10).clamp(1, 100) as u8;
        self.brightness = next;
        self.apply_brightness();
        self.save_state();
    }

    fn step_cont_threshold(&mut self, dir: i32) {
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

    #[cfg(target_os = "linux")]
    fn ord_fd(&mut self) -> Option<std::os::unix::io::RawFd> {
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
    fn ord_ioctl_fd(fd: std::os::unix::io::RawFd, cmd: libc::c_ulong, arg: libc::c_ulong) {
        unsafe {
            let _ = libc::ioctl(fd, cmd as _, arg);
        }
    }

    fn continuity_active(&self) -> bool {
        if self.meter.settings().function != Function::Cont {
            return false;
        }
        let Some(r) = self.last.as_ref() else { return false };
        if r.overload || !r.value.is_finite() {
            return false;
        }
        let ohms = r.raw;
        ohms.is_finite() && ohms <= self.cont_threshold
    }

    fn diode_low_continuity(&self) -> bool {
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
            v >= 0.0 && v < 0.040
        } else {
            v >= 0.0 && v < 0.030
        }
    }

    fn diode_good_forward(&self) -> bool {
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
            v >= 0.025 && v < 2.05
        } else {
            v >= 0.030 && v < 2.0
        }
    }

    fn update_continuity_beep(&mut self) {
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

    pub fn internal_temp_c(&self) -> Option<f64> {
        self.internal_temps.last().map(|(_, t)| *t)
    }

    fn update_settled(&mut self, now: std::time::Instant) {
        // "Settled" (issue #1): reading value has been stable over a recent window.
        // Conservative: needs a minimum window and enough samples; OL/NaN clears it.
        const WINDOW_S: u64 = 20;
        const MIN_SAMPLES: usize = 6;
        let Some(r) = self.last.as_ref() else { self.settled = false; self.settle_window.clear(); return; };
        if r.overload || !r.value.is_finite() {
            self.settled = false;
            self.settle_window.clear();
            return;
        }
        self.settle_window.push((now, r.value));
        let cutoff = now.checked_sub(std::time::Duration::from_secs(WINDOW_S)).unwrap_or(now);
        while self.settle_window.first().map(|(t, _)| *t < cutoff).unwrap_or(false) {
            self.settle_window.remove(0);
        }
        if self.settle_window.len() < MIN_SAMPLES {
            self.settled = false;
            return;
        }
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for (_, v) in &self.settle_window { if *v < min { min = *v; } if *v > max { max = *v; } }
        let span = (max - min).abs();
        let base = max.abs().max(min.abs()).max(1e-12);
        // stable if within 0.02% of value or 2e-6 of base (covers small ranges)
        self.settled = span <= base * 0.0002 + 2e-6;
    }

    fn update_limit(&mut self) {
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

    fn check_continuity(&mut self) {
        self.update_continuity_beep();
    }


    pub fn refresh_net_status(&mut self) {
        self.net_status = self.net.status_text();
    }

    fn net_field_mut(&mut self, target: KbTarget) -> Option<&mut String> {
        Some(match target {
            KbTarget::Ip => &mut self.net.ip,
            KbTarget::Mask => &mut self.net.mask,
            KbTarget::Gw => &mut self.net.gw,
            KbTarget::Dns => &mut self.net.dns,
            KbTarget::ContThreshold | KbTarget::LimitLo | KbTarget::LimitHi => return None,
        })
    }

    fn apply(&mut self, a: Action) -> Result<(), String> {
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
                self.settle_window.clear();
                self.settled = false;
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

    fn set_hold(&mut self, hold: bool) {
        for m in [Some(&mut self.meter), self.second.as_mut().map(|s| &mut s.meter)].into_iter().flatten() {
            if hold {
                m.hold();
            } else {
                m.resume();
            }
        }
    }

    fn set_calc(&mut self, c: Calculation) -> Result<(), String> {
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
    fn step_range(&mut self, d: i32) -> Result<(), String> {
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

    /// Number part and unit part of the main read-out, e.g. `("099.996", "mV")`.
    pub fn main_parts(&self) -> (String, String) {
        read_parts(self.last.as_ref(), self.meter.settings().rate)
    }

    /// The main read-out as one string, `100.00 mV`; the form scripts compare against.
    pub fn main_text(&self) -> String {
        join(self.main_parts())
    }

    /// Number part and unit part of the 2ND read-out; empty when 2ND is off.
    pub fn second_parts(&self) -> (String, String) {
        self.second.as_ref().map_or_else(|| (String::new(), String::new()), |s| read_parts(s.last.as_ref(), s.meter.settings().rate))
    }

    /// One line for the REPL: screen, read-outs, range, math, hold and the frame count.
    pub fn status(&self) -> String {
        let s = self.meter.settings();
        format!(
            "[{}] {} | 2ND {} | {} | {} | {} | {} | frame {}",
            self.screen.name(),
            self.main_text(),
            self.second_text(),
            s.function.name(),
            self.range_label(),
            if self.meter.is_holding() { "HOLD" } else { "RUN" },
            self.meter.calculation().name(),
            self.frames
        )
    }

    /// The 2ND read-out as one string, or `off`.
    pub fn second_text(&self) -> String {
        match self.second.as_ref() {
            Some(_) => join(self.second_parts()),
            None => "off".into(),
        }
    }

    pub fn trend_interval_label(&self) -> String {
        match self.trend_ms {
            0 => "Auto".to_string(),
            ms => format!("{ms} ms"),
        }
    }

    /// Label of the active range of the main measurement: `AUTO`, `AUTO 1 V`, or the full scale of a fixed range.
    /// For continuity, shows the continuity threshold.
    pub fn range_label(&self) -> String {
        let s = self.meter.settings();
        if s.function == Function::Cont {
            format!("THR {:.0}Ω", self.cont_threshold)
        } else if s.function == Function::Sensor {
            s.sensor_type.name().to_string()
        } else {
            range_text(&self.meter, self.last.as_ref())
        }
    }

    /// Label of the 2ND range, or empty when 2ND is off.
    pub fn second_range_label(&self) -> String {
        self.second.as_ref().map_or_else(String::new, |s| {
            let ss = s.meter.settings();
            if ss.function == Function::Cont {
                format!("THR {:.0}Ω", self.cont_threshold)
            } else if ss.function == Function::Sensor {
                ss.sensor_type.name().to_string()
            } else {
                range_text(&s.meter, s.last.as_ref())
            }
        })
    }
}

fn join((n, u): (String, String)) -> String {
    if u.is_empty() {
        n
    } else {
        format!("{n} {u}")
    }
}

/// Installs the OpenDM858 update found on the UDISK volume into the recovery slot (p10). The
/// running system lives in RAM (FEL boot or the recovery slot loaded by the stock loader), so
/// writing the slot while running is safe; its previous content is backed up next to the update
/// first. The update is a boot image (mkbootimg.py's output) named `opendm858-update.img`, or a
/// package (`opendm858-update.GEL`, the stock updater's gzip tar) that holds one.
fn install_update() -> Result<String, String> {
    let p10 = blkdev("p10");
    let dirs = ["/udisk", "/mnt/udisk", "/data/media/sdcard", "/tmp"];
    let mut pkg: Option<std::path::PathBuf> = None;
    for d in dirs {
        let p = std::path::Path::new(d).join("opendm858-update.img");
        if p.is_file() {
            return install_update_from(&p, &p10);
        }
        for name in [
            "OpenDM858Update.GEL",
            "opendm858-update.GEL",
            "opendm858-update.gel",
            "opendm858-update.tar.gz",
        ] {
            let p = std::path::Path::new(d).join(name);
            if p.is_file() {
                pkg = Some(p);
                break;
            }
        }
        if pkg.is_some() {
            break;
        }
    }
    let pkg = pkg.ok_or_else(|| "no OpenDM858Update.GEL (or opendm858-update.img) on the UDISK volume".to_string())?;
    install_package(&pkg)
}

/// Install an update package the user picked: a boot image directly, or a GEL (the stock
/// updater's gzip tar) with the image inside.
fn install_package(pkg: &std::path::Path) -> Result<String, String> {
    let p10 = blkdev("p10");
    if pkg.extension().is_some_and(|x| x == "img") {
        return install_update_from(pkg, &p10);
    }
    // unpack the package (the stock updater's gzip tar) and use the image inside it
    let tmp = std::path::PathBuf::from("/tmp/opendm858-update");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("{e}"))?;
    let status = std::process::Command::new("tar")
        .args(["-xzf"])
        .arg(&pkg)
        .args(["-C"])
        .arg(&tmp)
        .status()
        .map_err(|e| format!("tar: {e}"))?;
    if !status.success() {
        return Err(format!("{}: unpack failed", pkg.display()));
    }
    let img = walk_img(&tmp).ok_or("no boot image in the package")?;
    install_update_from(&img, &p10)
}

fn walk_img(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let ok = std::fs::read_dir(&d).ok()?;
        for e in ok.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "img") {
                return Some(p);
            }
        }
    }
    None
}

fn install_update_from(img: &std::path::Path, p10: &str) -> Result<String, String> {
    use std::io::{Read, Write};
    let mut f = std::fs::File::open(img).map_err(|e| format!("{}: {e}", img.display()))?;
    let mut magic = [0u8; 8];
    f.read_exact(&mut magic).map_err(|e| format!("{}: {e}", img.display()))?;
    if &magic != b"ANDROID!" {
        return Err(format!("{}: not a boot image", img.display()));
    }
    let len = f.metadata().map_err(|e| format!("{e}"))?.len();
    // the slot must fit the image: 32 MiB on the stock table
    let slot = std::fs::read_to_string("/sys/class/block/mmcblk0p10/size")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|sectors| sectors * 512)
        .unwrap_or(32 * 1024 * 1024);
    if len > slot {
        return Err(format!("image {len} bytes does not fit the {slot}-byte slot"));
    }
    // keep the slot's previous content inside the meter (one file, overwritten each time):
    // next to the update it sat on the USB stick looking exactly like an update, and picking
    // it "installed" the old system back
    let _ = std::fs::create_dir_all("/data/opendm858");
    let bak = std::path::PathBuf::from("/data/opendm858/opendm858-p10-backup.img");
    if let (Ok(mut src), Ok(mut dst)) = (
        std::fs::File::open(p10),
        std::fs::File::create(&bak),
    ) {
        std::io::copy(&mut src, &mut dst).ok();
    }
    let data = std::fs::read(img).map_err(|e| format!("{}: {e}", img.display()))?;
    let mut dev = std::fs::OpenOptions::new()
        .write(true)
        .open(p10)
        .map_err(|e| format!("{p10}: {e}"))?;
    dev.write_all(&data).map_err(|e| format!("{p10}: {e}"))?;
    dev.sync_all().ok();
    Ok(format!("Update installed: {} ({} bytes, backup {})", img.display(), len, bak.display()))
}

/// The persistent default-boot flag (docs/dm858-boot.md). On: every power-on boots OpenDM858 -
/// the stock loader's normal path fails its image check (the magic of the stock boot image in p6
/// becomes "OPEN858!") and falls through to the recovery slot where OpenDM858 lives, and the
/// misc partition carries the boot-recovery command for the loader that reads it (the OOS switch
/// trick). Off: "ANDROID!" goes back and misc is cleared, so a normal boot gives the stock
/// system again. Both partitions are written directly; nothing else of the stock is touched.
/// The block device of a partition: /dev/mmcblk0pN on our devtmpfs, the Android /dev/block
/// link on the stock.
fn blkdev(part: &str) -> String {
    let plain = format!("/dev/mmcblk0{part}");
    if std::path::Path::new(&plain).exists() {
        plain
    } else {
        format!("/dev/block/mmcblk0{part}")
    }
}

impl App {
    /// Bring up the USB stick if the system has not mounted it, and open the first root
    /// that has something in it.
    fn browse_open(&mut self) {
        self.browse_confirm = None;
        let _ = std::process::Command::new("mkdir").args(["-p", "/mnt/usb"]).status();
        for dev in ["/dev/sda1", "/dev/sda", "/dev/sdb1", "/dev/sdc1"] {
            let _ = std::process::Command::new("mount").args(["-t", "vfat", dev, "/mnt/usb"]).status();
        }
        // the browser is the USB stick: the block-device mounts first, and only a stick
        // that is actually there - the internal UDISK backups are not update files
        let mut roots: Vec<String> = Vec::new();
        if std::path::Path::new("/mnt/usb").is_dir()
            && std::fs::read_dir("/mnt/usb").map(|mut d| d.next().is_some()).unwrap_or(false)
        {
            roots.push("/mnt/usb".to_string());
        }
        for pat in ["/media", "/mnt/media_rw"] {
            if let Ok(rd) = std::fs::read_dir(pat) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() && std::fs::read_dir(&p).map(|mut d| d.next().is_some()).unwrap_or(false) {
                        roots.push(p.display().to_string());
                    }
                }
            }
        }
        if roots.is_empty() {
            self.toast = "USB stick not found".to_string();
            self.browse_dir.clear();
            self.browse_entries.clear();
            return;
        }
        self.browse_dir = roots[0].clone();
        self.browse_reload();
    }

    fn browse_reload(&mut self) {
        let mut ents: Vec<(String, bool)> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.browse_dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                ents.push((name, e.path().is_dir()));
            }
        }
        ents.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        ents.truncate(14);
        self.browse_entries = ents;
    }

    fn browse_up(&mut self) {
        let p = std::path::Path::new(&self.browse_dir);
        if let Some(parent) = p.parent() {
            self.browse_dir = parent.display().to_string();
            self.browse_reload();
        }
    }

    fn browse_pick(&mut self, i: usize) {
        let Some((name, is_dir)) = self.browse_entries.get(i).cloned() else {
            return;
        };
        let path = std::path::Path::new(&self.browse_dir).join(&name);
        if is_dir {
            self.browse_dir = path.display().to_string();
            self.browse_reload();
            return;
        }
        let lower = name.to_lowercase();
        let is_backup = lower.contains("backup") || lower.contains("stock-loader") || lower.starts_with("dm858-");
        if is_backup {
            self.toast = format!("{name}: this is a backup, not an update");
        } else if lower.ends_with(".gel") || lower.ends_with(".img") || lower.ends_with(".tar.gz") {
            self.browse_confirm = Some(name);
        } else {
            self.toast = format!("{name}: not an update file");
        }
    }
}

/// What the flag in misc says right now: the GEL install and `default us` set it, so on the
/// first boot after an install the menu must show OpenDM858, not the saved default of Stock.
fn boot_default_from_hardware() -> bool {
    std::fs::read(blkdev("p9"))
        .map(|b| b.len() >= 14 && &b[..14] == b"boot-recovery")
        .unwrap_or(false)
}

fn set_boot_default(on: bool) -> Result<(), String> {
    use std::io::{Seek, SeekFrom, Write};
    fn write_at(path: &str, off: u64, bytes: &[u8]) -> Result<(), String> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .map_err(|e| format!("{path}: {e}"))?;
        f.seek(SeekFrom::Start(off)).map_err(|e| format!("{path}: {e}"))?;
        f.write_all(bytes).map_err(|e| format!("{path}: {e}"))?;
        f.sync_all().ok();
        Ok(())
    }
    let misc = blkdev("p9");
    let boot = blkdev("p6");
    // The loader swap: our falcon loader boots the recovery slot unconditionally, so the
    // misc/p6 flag alone cannot bring the stock back - sector 16 must hold the stock loader
    // again (and vice versa: `default us` puts ours back from the kept copy).
    let disk = blkdev("");
    fn write_file_at(path: &str, off: u64, data: &[u8]) -> Result<(), String> {
        use std::io::{Seek, SeekFrom, Write};
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .map_err(|e| format!("{path}: {e}"))?;
        f.seek(SeekFrom::Start(off)).map_err(|e| format!("{path}: {e}"))?;
        f.write_all(data).map_err(|e| format!("{path}: {e}"))?;
        f.sync_all().ok();
        Ok(())
    }
    if on {
        // Read/validate the falcon loader BEFORE mutating boot flags, so a missing/bad
        // image cannot leave misc/p6 and sector 16 in a conflicting state.
        let ub = std::fs::read("/data/opendm858/u-boot-sunxi-with-spl.bin")
            .map_err(|_| "no /data/opendm858/u-boot-sunxi-with-spl.bin (loader install keeps one)".to_string())?;
        if ub.len() < 12 || &ub[4..12] != b"eGON.BT0" {
            return Err("the kept U-Boot is not a sunxi SPL image".into());
        }
        // both candidate command offsets: the AOSP field at 0 and the 16 KiB one some stock
        // loaders read (OOS's Rockchip loader did)
        write_at(&misc, 0, b"boot-recovery")?;
        write_at(&misc, 16 * 1024, b"boot-recovery")?;
        write_at(&boot, 0, b"OPEN858!")?;
        write_file_at(&disk, 8 * 1024, &ub)
    } else {
        // Find and validate the stock loader backup BEFORE mutating p6/misc. Otherwise a
        // missing backup would clear misc + mark p6 as stock but leave the falcon loader at
        // sector 16, which ignores misc and keeps booting OpenDM858 while the menu shows "Stock".
        let mut bak: Option<Vec<u8>> = None;
        for p in [
            "/data/media/sdcard/dm858-stock-loader-latest.img",
            "/data/media/sdcard/opendm858-stock-loader.img",
            "/data/opendm858/dm858-stock-loader-latest.img",
            "/data/opendm858/opendm858-stock-loader.img",
        ] {
            if let Ok(v) = std::fs::read(p) {
                bak = Some(v);
                break;
            }
        }
        let bak = bak.ok_or("no stock loader backup (loader restore FILE)")?;
        if bak.len() != 4 * 1024 * 1024
            || bak.get(8196..8204) != Some(b"eGON.BT0")
            || bak.get(8236..8239) != Some(b"4.0")
        {
            return Err("stock loader backup is invalid (wrong size/signature)".into());
        }
        write_at(&boot, 0, b"ANDROID!")?;
        write_at(&misc, 0, &[0u8; 512])?;
        write_at(&misc, 16 * 1024, &[0u8; 512])?;
        // the stock loader goes back to user-area sector 16 from its backup
        write_file_at(&disk, 0, &bak)
    }
}

/// Six digits in three integer and three decimal places, with an SI prefix: `100.00 mV`, `001.234 kΩ`.
/// The Slow rate is the high-resolution one and shows a fourth decimal: `099.9960 mV`.
pub fn read_parts(r: Option<&Reading>, rate: Rate) -> (String, String) {
    let Some(r) = r else {
        return ("---".into(), String::new());
    };
    if r.overload {
        return ("OL".into(), String::new());
    }
    if !r.value.is_finite() {
        return ("---".into(), String::new());
    }
    if matches!(r.calculation, Some("dB" | "dBm")) {
        return (format!("{:.3}", r.value), r.calculation.unwrap_or("").into());
    }
    if r.function == Function::Diode {
        let s = format!("{:.6}", r.value.abs());
        let sign = if r.value.is_sign_negative() { "-" } else { "" };
        return (format!("{sign}{s}"), "V".into());
    }
    let (scaled, prefix) = si_prefix(r.value);
    // three integer places + the decimals of the advertised resolution: Slow is 5.5 digits
    // (six shown), Medium and Fast are 4.5 (five). One digit more (as this was) shows the
    // ADC noise in the extra place and the reading looks much noisier than it is.
    let dec = if rate == Rate::Slow { 3 } else { 2 };
    let width = dec + 4;
    (format!("{scaled:0width$.dec$}"), format!("{prefix}{}", r.unit.symbol()))
}

fn range_text(meter: &Meter, last: Option<&Reading>) -> String {
    let s = meter.settings();
    match s.range {
        Range::Auto => match last.map(|r| r.range) {
            Some(Range::Index(i)) => format!("AUTO {}", full_scale_label(s.function, i)),
            _ => "AUTO".into(),
        },
        Range::Index(i) => full_scale_label(s.function, i),
    }
}

/// Scales a value to `1..1000` with an SI prefix, as the meter's six-digit read-out does. Zero keeps no prefix.
fn si_prefix(v: f64) -> (f64, &'static str) {
    let a = v.abs();
    if a == 0.0 || !a.is_finite() {
        return (v, "");
    }
    const STEPS: [(f64, &str); 7] = [(1e6, "M"), (1e3, "k"), (1.0, ""), (1e-3, "m"), (1e-6, "µ"), (1e-9, "n"), (1e-12, "p")];
    for (factor, prefix) in STEPS {
        if a >= factor {
            return (v / factor, prefix);
        }
    }
    (v / 1e-12, "p")
}

/// Full scale of a fixed range as the stock labels write it: `100 mV`, `1000 V`, `10 kΩ`, `50 MΩ`.
pub fn full_scale_label(f: Function, index: u8) -> String {
    let fs = range::full_scale(f.wire(), index as i8);
    if fs <= 0.0 {
        return match f {
            Function::Diode => "2.1 V".into(),
            Function::Cont => "1 kΩ".into(),
            _ => "AUTO".into(),
        };
    }
    let unit = f.unit();
    let (factor, prefix) = if fs < 1.0 {
        if fs < 1e-3 {
            (1e-6, "µ")
        } else {
            (1e-3, "m")
        }
    } else if unit == Unit::Ohm && fs >= 1e6 {
        (1e6, "M")
    } else if unit == Unit::Ohm && fs >= 1e3 {
        (1e3, "k")
    } else {
        (1.0, "")
    };
    let n = (fs / factor * 1e6).round() / 1e6;
    format!("{n} {prefix}{}", unit.symbol())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(app: &mut App, a: Action) {
        app.run(a);
    }

    #[test]
    fn starts_like_the_reference_picture() {
        let app = App::new();
        assert_eq!(app.main_text(), "100.00 mV");
        assert_eq!(app.range_label(), "AUTO 100 mV");
        assert_eq!(app.screen, Screen::Main);
        assert_eq!(app.second_text(), "off");
    }

    #[test]
    fn full_scale_labels_match_the_stock_ones() {
        assert_eq!(full_scale_label(Function::Dcv, 0), "100 mV");
        assert_eq!(full_scale_label(Function::Dcv, 4), "1000 V");
        assert_eq!(full_scale_label(Function::Dci, 0), "100 µA");
        assert_eq!(full_scale_label(Function::Ohm2, 2), "10 kΩ");
        assert_eq!(full_scale_label(Function::Ohm2, 6), "50 MΩ");
    }

    #[test]
    fn the_network_mode_toggles() {
        let mut app = App::new();
        assert_eq!(app.net.mode, crate::net::NetMode::Static);
        press(&mut app, Action::NetModeToggle);
        assert_eq!(app.net.mode, crate::net::NetMode::Dhcp);
        assert_eq!(app.toast, format!("Network mode: {}", crate::net::NetMode::Dhcp.name()));
        press(&mut app, Action::NetModeToggle);
        assert_eq!(app.net.mode, crate::net::NetMode::Static);
    }

    #[test]
    fn the_keyboard_types_an_ip_address() {
        let mut app = App::new();
        press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::Gw));
        assert!(app.keyboard.is_some());
        press(&mut app, Action::KbClear);
        for c in "10.0.0.1".chars() {
            press(&mut app, Action::KbInput(c));
        }
        press(&mut app, Action::KbOk);
        assert_eq!(app.net.gw, "10.0.0.1");
        assert!(app.keyboard.is_none());
        // an invalid address keeps the keyboard open
        press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::Ip));
        press(&mut app, Action::KbClear);
        press(&mut app, Action::KbInput('9'));
        press(&mut app, Action::KbOk);
        assert!(app.keyboard.is_some());
        assert_eq!(app.toast, "Not an IPv4 address");
    }

    #[test]
    fn the_value_font_size_is_a_setting() {
        let mut app = App::new();
        assert_eq!(app.value_font, ValueFont::Mega);
        press(&mut app, Action::ValueFontDropdown);
        assert!(app.value_font_dropdown);
        press(&mut app, Action::ValueFontSet(ValueFont::Big));
        assert_eq!(app.value_font, ValueFont::Big);
        assert!(!app.value_font_dropdown);
        assert_eq!(app.toast, "Value size: Big");
    }

    #[test]
    fn the_value_font_face_is_a_setting() {
        let mut app = App::new();
        assert_eq!(app.value_face, "Audimat");
        press(&mut app, Action::ValueFaceDropdown);
        assert!(app.value_face_dropdown);
        let name = opendm858_render::Fonts::global().values[1].name.clone();
        press(&mut app, Action::ValueFaceSet(1));
        assert_eq!(app.value_face, name);
        assert!(!app.value_face_dropdown);
        assert_eq!(app.toast, format!("Value font: {name}"));
    }

    #[test]
    fn the_sensor_type_dropdown_replaces_auto_in_the_sensor_function() {
        use opendm858_hal::dm858::sensor::SensorType;
        let mut app = App::new();
        press(&mut app, Action::Function(Function::Sensor));
        press(&mut app, Action::SensorTypeDropdown);
        assert!(app.sensor_dropdown);
        assert!(!app.range_dropdown);
        press(&mut app, Action::SensorTypeSet(SensorType::TcT));
        assert_eq!(app.meter.settings().sensor_type, SensorType::TcT);
        assert!(!app.sensor_dropdown);
        assert_eq!(app.toast, "Sensor: TC T");
    }

    #[test]
    fn the_rate_dropdown_sets_the_hy3131_polling() {
        let mut app = App::new();
        assert_eq!(app.meter.settings().rate, Rate::Medium);
        press(&mut app, Action::RateDropdown);
        assert!(app.rate_dropdown);
        press(&mut app, Action::RateSet(Rate::Fast));
        assert_eq!(app.meter.settings().rate, Rate::Fast);
        assert!(!app.rate_dropdown);
        press(&mut app, Action::Rate);
        assert_eq!(app.meter.settings().rate, Rate::Slow);
        assert_eq!(app.toast, "Rate: Slow");
    }

    #[test]
    fn math_is_refused_in_auto_and_for_current_db() {
        let mut app = App::new();
        press(&mut app, Action::Calc(Calculation::Rel));
        assert_eq!(app.toast, "math is off in AUTO range");
        press(&mut app, Action::Function(Function::Dci));
        press(&mut app, Action::Auto);
        press(&mut app, Action::RangeDown);
        press(&mut app, Action::Calc(Calculation::Db));
        assert_eq!(app.toast, "dB and dBm are for voltage only");
    }

    #[test]
    fn range_keys_step_and_stop_at_the_ends() {
        let mut app = App::new();
        press(&mut app, Action::RangeDown);
        assert_eq!(app.meter.settings().range, Range::Index(0));
        press(&mut app, Action::RangeDown);
        assert_eq!(app.meter.settings().range, Range::Index(0));
        for _ in 0..10 {
            press(&mut app, Action::RangeUp);
        }
        assert_eq!(app.meter.settings().range, Range::Index(4)); // 1000 V, the top DCV range
    }

    #[test]
    fn single_takes_one_reading_and_holds() {
        let mut app = App::new();
        let before = app.frames;
        press(&mut app, Action::Single);
        assert!(app.meter.is_holding());
        let held = app.frames;
        press(&mut app, Action::RunHold);
        assert!(!app.meter.is_holding());
        assert_eq!(held, before + 1);
    }

    #[test]
    fn second_measures_the_same_input_in_its_own_function() {
        let mut app = App::new();
        app.set_input(2.5);
        press(&mut app, Action::Second(Some(Function::Acv)));
        assert_eq!(app.screen, Screen::Main);
        assert_eq!(app.second.as_ref().unwrap().meter.settings().function, Function::Acv);
        assert_eq!(app.second_text(), "002.50 V");
        press(&mut app, Action::Second(None));
        assert_eq!(app.second_text(), "off");
    }

    #[test]
    fn swap_exchanges_the_two_measurements_and_needs_2nd() {
        let mut app = App::new();
        press(&mut app, Action::Swap);
        assert_eq!(app.toast, "2ND is off");
        press(&mut app, Action::Second(Some(Function::Ohm2)));
        let main_before = app.main_text();
        let second_before = app.second_text();
        press(&mut app, Action::Swap);
        assert_eq!(app.main_text(), second_before);
        assert_eq!(app.second_text(), main_before);
    }

    #[test]
    fn hold_applies_to_both_meters() {
        let mut app = App::new();
        press(&mut app, Action::Second(Some(Function::Acv)));
        press(&mut app, Action::RunHold);
        assert!(app.meter.is_holding());
        assert!(app.second.as_ref().unwrap().meter.is_holding());
    }

    #[test]
    fn unsupported_controls_say_so() {
        let mut app = App::new();
        press(&mut app, Action::Unsupported("Display"));
        assert_eq!(app.toast, "Display is not in the debug UI yet");
    }

    #[test]
    fn beeper_toggles_its_state() {
        let mut app = App::new();
        press(&mut app, Action::Beeper);
        assert!(app.beeper);
        press(&mut app, Action::Beeper);
        assert!(!app.beeper);
    }
}
