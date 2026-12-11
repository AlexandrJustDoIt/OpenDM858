// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter's state and what the front panel and the touch screen can ask it to do.
//!
//! Every input (a key, a tap, a script line) becomes an [`Action`]; [`App::run`] applies it and draws one frame. The
//! readings come from the measurement core ([`CoreMeter`]) over the simulator by default, or real hardware on Linux.
//!
//! The 2ND measurement is a second core with its own simulator. Both see the same simulated input, so the 2ND read-out
//! shows that input in its own function; on a real meter the two functions would share one front end. 2ND is currently
//! only supported with the simulated front end.

use std::path::PathBuf;

use opendm858_dmm::{Reading, Warmup};
use opendm858_hal::dm858::frontend::AdRaw;
use opendm858_hal::dm858::sim::Profile;
use opendm858_hal::dm858::thermal::SocThermal;

use crate::theme::{Theme, ThemeId};
use crate::keyboard::KbTarget;
use crate::net::NetConfig;

mod action;
mod beep;
mod boot;
mod clock;
mod measure;
mod meter;
mod ota;
mod overlay;
mod smooth;
mod state;
mod text;
mod trend;
mod update;
mod warmup;
#[cfg(test)]
mod tests;

pub use action::Action;
pub use clock::Clock;
pub use meter::{filter_name, filter_spec, CoreMeter, FILTERS, SIM_INPUT};
pub(crate) use ota::note_lines;
pub use ota::Busy as OtaBusy;
pub use overlay::{ListKind, Overlay};
pub use text::full_scale_label;
pub use trend::{ChartAt, TrendScale, TrendSpan};
use boot::{boots_opendm858, BootDisk};

/// Screens of the meter. `Main` shows the readings; the others replace the body under the top tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Main,
    Browse,
    Functions,
    Math,
    Trigger,
    Second,
    About,
    /// What's new in the release on offer (System > Updates, or the popup when one is found)
    Notes,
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
            Self::About => "about",
            Self::Notes => "notes",
        }
    }
}

/// The value face the meter ships with: DSEG7 Classic (SIL Open Font License, ui/fonts). Faces a user adds are
/// TrueType or OpenType files in the fonts folder (see `ui::fonts`).
pub const DEFAULT_VALUE_FACE: &str = "DSEG7 Classic";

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
    Network,
    /// WiFi (a USB dongle): on/off, the network to join and its password.
    Wifi,
    Display,
    System,
    /// What the meter says about itself: the CPU, the SoC temperature, memory, storage, uptime, WiFi signal, and the
    /// way to its clock.
    Hardware,
    /// The clock (from Hardware): the time, how chronyd keeps it and from whom, and the counter's crystal.
    Clock,
    /// The wired network: the addressing mode, the addresses, SSH, and the Apply.
    Ethernet,
    Limits,
    /// Updates over the network: the version running, the channel, the look after a start, Check now, the release on
    /// offer and its notes, and the USB stick's browser.
    Updates,
}

impl MenuPage {
    pub const fn title(self) -> &'static str {
        match self {
            Self::Root => "Menu",
            Self::Network => "Network",
            Self::Wifi => "WiFi",
            Self::Display => "Display",
            Self::System => "System",
            Self::Hardware => "Hardware",
            Self::Clock => "Clock",
            Self::Ethernet => "Ethernet",
            Self::Limits => "Limit",
            Self::Updates => "Updates",
        }
    }
}

/// The 2ND measurement: its own core, and its last reading (simulated only).
pub struct Second {
    pub meter: CoreMeter,
    pub last: Option<Reading>,
}

impl Second {
    /// When the reading on show began, if there is one.
    fn shown_t(&self) -> Option<u64> {
        self.last.as_ref().and(self.meter.snapshot().last.map(|r| r.t_ns))
    }
}

pub struct App {
    /// The measurement core, through the calls the screens use.
    pub meter: CoreMeter,
    pub screen: Screen,
    /// The last reading the meter produced; `None` before the first measurement.
    pub last: Option<Reading>,
    /// The core's newest reading at this frame (the digits change at most every refresh period: `last`).
    pub newest: Option<Reading>,
    /// The bargraph's conversion: the core's, taken when the bar can be drawn (`take_bar`; core/bar.rs).
    pub bar: Option<opendm858_dmm::core::bar::Bar>,
    pub second: Option<Second>,
    /// Utility > Beeper as set (the state only: the core's beeper sounds for continuity, a diode and the limits
    /// whatever it says).
    pub beeper: bool,
    /// Boot OpenDM858 by default (the recovery slot), see Action::BootDefaultToggle.
    pub boot_default: bool,
    /// A browser on the network may use the meter (System > Remote control); the screen is served either way, by `live`.
    pub remote_on: bool,
    /// The wired interface as the top bar shows it; refreshed with `refresh_net_status`.
    pub lan_state: crate::net::LinkStatus,
    /// The WiFi dongle's interface; `None` when the meter has none (no second line in the top bar).
    pub wlan_state: Option<crate::net::LinkStatus>,
    /// What the last WiFi scan saw, for the SSID list.
    pub wifi_networks: Vec<String>,
    /// A network (or script) install waiting for its "Install this update?" answer: the file lives outside the
    /// browser, so its full path is kept here instead of the browser's directory.
    pub(super) pending_install: Option<std::path::PathBuf>,
    /// One line of feedback: an refused action, or a note on an unsupported control.
    pub toast: String,
    /// Last raw HY3131 acquisition (AD1/AD2 debug) read from the front end.
    pub ad: Option<AdRaw>,
    /// Frames drawn so far, shown in the status bar and checked by scripts.
    pub frames: u64,
    /// Readings the core made so far.
    pub readings: u64,
    /// The number of the reading on the read-out, and when it began.
    shown: Option<(u64, u64)>,
    pub theme_id: ThemeId,
    pub theme: Theme,
    /// Continuity threshold in ohms (CONT mode beeps when resistance <= threshold); the core judges each conversion
    /// by it.
    pub cont_threshold: f64,
    /// Display brightness in percent (1..100), stock-like scaling applied on set.
    pub brightness: u8,
    /// Ethernet/network configuration (persisted).
    pub net: NetConfig,
    /// Cached network status text for UI display.
    pub net_status: String,
    /// The network worker threads' report channel: Apply and the WiFi scan run off the UI thread
    /// (they take seconds) and answer through here; `poll_net` picks the answers up.
    net_tx: std::sync::mpsc::Sender<crate::net::NetEvent>,
    net_rx: std::sync::mpsc::Receiver<crate::net::NetEvent>,
    /// An Apply is running (the toast says so until the worker answers).
    net_busy: bool,
    /// When the top-bar link lamps were last refreshed (they track the cable and DHCP every 2 s).
    net_refresh_at: std::time::Instant,
    /// updates over the network (`ota`)
    pub ota: ota::Ota,
    /// What System > Hardware shows: the CPU, the SoC temperature, memory, storage, uptime, signal.
    pub sys: crate::sysinfo::SysInfo,
    /// When the Hardware figures were last read (once a second is plenty).
    sys_refresh_at: std::time::Instant,
    /// How chronyd keeps the clock, asked by a thread (`crate::timesync`); live runs start it.
    pub timesync: Option<crate::timesync::TimeSync>,
    /// The HY3131's crystal timed against that clock, for the counter (`crate::timebase`); live runs keep it.
    pub timebase: Option<crate::timebase::Timebase>,
    timebase_at: std::time::Instant,
    /// What is open over the screen, bottom first: lists, menu pages, the keyboard, the install question.
    overlays: Vec<Overlay>,
    /// Pass/fail limit testing (issue #8): color + beep on out-of-limit.
    pub limit_on: bool,
    pub limit_lo: f64,
    pub limit_hi: f64,
    /// Last limit verdict (true=PASS, false=FAIL, None=inactive/no reading).
    pub limit_pass: Option<bool>,
    /// How often the read-out's digits change (smooth.rs): at most every refresh period.
    display: smooth::Throttle,
    /// Update file browser: the current directory and its entries (name, is_dir).
    pub browse_dir: String,
    pub browse_entries: Vec<(String, bool)>,
    /// The font size of the main value (the Display settings page).
    pub value_font: ValueFont,
    /// The face the big value is drawn in: one of `value_faces`.
    pub value_face: String,
    /// The faces the value can be drawn in, by family name: the bundled one first, then those the UI found.
    pub value_faces: Vec<String>,
    /// The span the main read-out's trend chart shows (trend.rs); its readings are the core's memory.
    pub trend: trend::Trend,
    /// The file the settings are read from at start and written to on a change; `None` keeps nothing.
    state_file: Option<PathBuf>,
    /// The time the display smoothing and the trend run on.
    pub clock: Clock,
    /// The internal temperature and its warm-up judgement: the SoC sensor on the meter, the `itemp` command in scripts.
    pub warmup: Warmup,
    /// The SoC thermal zone; `None` with the simulated front end, so a PC's own sensor never reaches the screen.
    soc_thermal: Option<SocThermal>,
    /// The start of the clock the SoC samples are timed on.
    warmup_t0: std::time::Instant,
    /// When the next SoC sample is due; `None` until the first one.
    warmup_next: Option<std::time::Instant>,
    /// The simulated clock of the `itemp` command, in seconds.
    itemp_clock_s: f64,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    /// DCV, auto range, 99.996 mV on the simulated input (the reference picture's value), on a core that moves a
    /// frame at a time.
    pub fn new() -> Self {
        Self::with_meter(CoreMeter::stepped(Profile::Ideal, SIM_INPUT))
    }

    /// A meter on `meter` with the default settings, on the system clock, keeping no settings.
    pub fn with_meter(meter: CoreMeter) -> Self {
        Self::start(meter, None, Clock::System)
    }

    /// A meter on `meter` that reads its settings from `state_file` (if it exists), writes them back there on a
    /// change, and runs on `clock`.
    pub fn start(meter: CoreMeter, state_file: Option<PathBuf>, clock: Clock) -> Self {
        let soc_thermal = if meter.is_sim() {
            None
        } else {
            let sensor = SocThermal::discover();
            match sensor.as_ref() {
                Some(s) => eprintln!("opendm858: internal temperature from {}", s.path().display()),
                None => eprintln!("opendm858: no SoC thermal zone; the warm-up indicator stays off"),
            }
            sensor
        };
        let (net_tx, net_rx) = std::sync::mpsc::channel();
        let mut app = Self {
            meter,
            screen: Screen::Main,
            last: None,
            newest: None,
            bar: None,
            second: None,
            beeper: false,
            boot_default: boots_opendm858(&BootDisk::meter()),
            remote_on: false,
            lan_state: crate::net::LinkStatus::default(),
            wlan_state: None,
            wifi_networks: Vec::new(),
            pending_install: None,
            toast: String::new(),
            ad: None,
            frames: 0,
            readings: 0,
            shown: None,
            theme_id: ThemeId::default(),
            theme: Theme::default(),
            cont_threshold: 10.0,
            limit_on: false,
            limit_lo: 0.0,
            limit_hi: 1.0,
            limit_pass: None,
            brightness: 100,
            net: NetConfig::default(),
            net_status: String::new(),
            net_tx,
            net_rx,
            net_busy: false,
            net_refresh_at: std::time::Instant::now(),
            ota: ota::Ota::default(),
            sys: crate::sysinfo::SysInfo::default(),
            sys_refresh_at: std::time::Instant::now(),
            timesync: None,
            timebase: None,
            timebase_at: std::time::Instant::now(),
            overlays: Vec::new(),
            display: smooth::Throttle::default(),
            browse_dir: String::new(),
            browse_entries: Vec::new(),
            value_font: ValueFont::Mega,
            value_face: DEFAULT_VALUE_FACE.to_string(),
            value_faces: vec![DEFAULT_VALUE_FACE.to_string()],
            trend: trend::Trend::default(),
            state_file,
            warmup: Warmup::new(),
            soc_thermal,
            warmup_t0: clock.now(),
            warmup_next: None,
            itemp_clock_s: 0.0,
            clock,
        };
        if app.state_file.is_some() {
            app.restore_saved_state();
            // the boot choice is what the meter boots at power-on (its loader and flags), not what was saved
            app.boot_default = boots_opendm858(&BootDisk::meter());
        }
        app.apply_brightness();
        app.refresh_net_status();
        app.measure();
        app
    }

    /// The faces the UI can draw the value in. A saved face that is not among them (its file was removed) gives way
    /// to the bundled one for now; the saved setting stays until the next change.
    pub fn set_value_faces(&mut self, faces: Vec<String>) {
        self.value_faces = faces;
        match self.value_faces.iter().find(|f| f.eq_ignore_ascii_case(&self.value_face)) {
            Some(f) => self.value_face = f.clone(),
            None => self.value_face = DEFAULT_VALUE_FACE.to_string(),
        }
    }

    pub fn set_theme(&mut self, id: ThemeId) {
        self.theme_id = id;
        self.theme = id.theme();
        self.save_state();
    }

    /// What a touch on a trend chart `width` columns wide means now.
    /// What the trend subtracts from its readings to show them: the REL reference while REL is on (the trend keeps the
    /// readings themselves, so REL on, off or zeroed keeps the history).
    pub(crate) fn trend_offset(&self) -> f64 {
        if self.meter.calculation() == opendm858_dmm::Calculation::Rel {
            self.meter.reference().unwrap_or(0.0)
        } else {
            0.0
        }
    }

    /// What the trend's readings are as shown: the memory (the other read-out's after a swap), its segment and the
    /// REL offset. A manual axis belongs to one of them.
    pub(crate) fn trend_key(&self) -> (u64, u64, u64) {
        let mem = self.meter.memory();
        (std::sync::Arc::as_ptr(&mem) as u64, mem.span().generation, self.trend_offset().to_bits())
    }

    pub fn chart_at(&self, width: i32) -> ChartAt {
        let mem = self.meter.memory();
        let first_ns = mem.get(mem.span().first).map(|r| r.t_ns);
        ChartAt { now_ns: self.meter.now_ns(), first_ns, width: width.max(2) as usize }
    }

    /// A simulated meter of `profile` in place of this one, with the same input, from its power-on settings (scripts:
    /// `sim profile`).
    pub fn use_simulator(&mut self, profile: Profile) {
        self.meter = CoreMeter::stepped(profile, self.meter.input());
        self.second = None;
        self.last = None;
        self.display.reset();
    }

    /// Sets the simulated noise of the main measurement: each conversion off by `f` of the range's full scale (rms;
    /// the DM858 profile of the simulator).
    pub fn set_noise(&mut self, f: f64) -> Result<(), String> {
        let sim = self.meter.sim().ok_or("noise is only supported with the simulated front end")?;
        sim.set_noise(f);
        Ok(())
    }

    /// Sets the simulated input of the main (and 2ND) measurements: one signal each function reads its own way.
    pub fn set_input(&mut self, v: f64) {
        if let Err(e) = self.meter.set_input(v) {
            self.toast = e.into();
            return;
        }
        if let Some(s) = self.second.as_mut() {
            let _ = s.meter.set_input(v);
        }
    }

    /// Draws frames until each running read-out shows a reading that began after now, ten frames at most: what a
    /// person waits for after a key before reading the display. A holding read-out waits for nothing.
    pub fn settle(&mut self) {
        let main = self.meter.now_ns();
        let second = self.second.as_ref().map(|s| s.meter.now_ns());
        for _ in 0..10 {
            let main_done = self.meter.is_holding() || self.shown.is_some_and(|(_, t)| t >= main);
            let second_done = match (self.second.as_ref(), second) {
                (Some(s), Some(from)) => s.meter.is_holding() || s.shown_t().is_some_and(|t| t >= from),
                _ => true,
            };
            if main_done && second_done {
                return;
            }
            self.measure();
        }
    }

    /// Applies an action and draws a frame. A refused action leaves the state as it was and says why in `toast`. What
    /// starts a new segment of the trend (another function, sensor type or quantity) is the core's to say.
    pub fn run(&mut self, a: Action) {
        self.toast.clear();
        if let Err(e) = self.apply(a) {
            self.toast = e;
        }
        self.poll_net();
        self.measure();
    }

    pub fn refresh_net_status(&mut self) {
        self.net_status = self.net.status_text();
        self.lan_state = self.net.eth_status();
        self.wlan_state = self.net.wlan_status();
    }

    /// Rescans what the WiFi dongle sees for the SSID list. On the meter the scan takes a couple of
    /// seconds, so it runs on a worker thread and the list refreshes itself when the answer arrives
    /// (`poll_net`); the pretend dongle of the previews and the scripts answers at once and stays
    /// synchronous.
    pub fn wifi_scan(&mut self) {
        if crate::net::fake_wlan().is_some() {
            self.wifi_networks = crate::net::scan_wifi_networks();
            self.toast = if self.wifi_networks.is_empty() {
                "no networks found - type the SSID".to_string()
            } else {
                format!("{} networks", self.wifi_networks.len())
            };
            return;
        }
        self.toast = "scanning networks...".into();
        crate::net::spawn_scan(self.net_tx.clone());
    }

    /// Picks up what the network worker threads finished (Apply and the scan run off the UI thread -
    /// they take seconds), and keeps the top-bar link lamps fresh while it is here.
    pub fn poll_net(&mut self) {
        while let Ok(ev) = self.net_rx.try_recv() {
            match ev {
                crate::net::NetEvent::Applied(r) => {
                    self.net_busy = false;
                    self.refresh_net_status();
                    self.toast = match r {
                        Ok(iface) => format!("Network applied on {iface}"),
                        Err(e) => e,
                    };
                }
                crate::net::NetEvent::Scanned(v) => {
                    self.wifi_networks = v;
                    self.toast = if self.wifi_networks.is_empty() {
                        "no networks found - type the SSID".to_string()
                    } else {
                        format!("{} networks", self.wifi_networks.len())
                    };
                }
            }
        }
        // the lamps track the cable and the DHCP lease: refresh them every couple of seconds
        if self.net_refresh_at.elapsed() >= std::time::Duration::from_secs(2) {
            self.net_refresh_at = std::time::Instant::now();
            self.lan_state = self.net.eth_status();
            self.wlan_state = self.net.wlan_status();
        }
        // System > Hardware: its figures are reads of /proc and /sys, once a second is plenty
        if self.sys_refresh_at.elapsed() >= std::time::Duration::from_secs(1) {
            self.sys_refresh_at = std::time::Instant::now();
            self.sys = crate::sysinfo::SysInfo::collect(self.soc_thermal.as_ref());
            if let Some(t) = &self.timesync {
                (self.sys.sync, self.sys.server) = t.rows();
            }
            self.time_the_crystal();
            if let Some(tb) = &self.timebase {
                self.sys.counter = tb.row();
            }
        }
    }

    /// Every ten seconds of a live run: the converter's span on the crystal against the core's clock, taken while
    /// chronyd holds that clock to NTP (`crate::timebase`); a new measurement goes to the counter at once.
    fn time_the_crystal(&mut self) {
        use opendm858_hal::dm858::frontend::{Debug, DebugReply};
        let (Some(tb), Some(ts)) = (self.timebase.as_mut(), self.timesync.as_ref()) else { return };
        if self.timebase_at.elapsed() < std::time::Duration::from_secs(10) {
            return;
        }
        self.timebase_at = std::time::Instant::now();
        let held = ts.holds();
        let sample = match held.then(|| self.meter.debug(Debug::Timebase)) {
            Some(Ok(DebugReply::Timebase(s))) => s,
            _ => None,
        };
        if let Some(ppb) = tb.update(held, sample) {
            opendm858_hal::dm858::timing::set_crystal_ppb(ppb);
            eprintln!("opendm858: the HY3131 crystal timed against NTP: {:+.3} ppm", ppb as f64 / 1000.0);
        }
    }

    fn net_field_mut(&mut self, target: KbTarget) -> Option<&mut String> {
        Some(match target {
            KbTarget::Ip => &mut self.net.ip,
            KbTarget::Mask => &mut self.net.mask,
            KbTarget::Gw => &mut self.net.gw,
            KbTarget::Dns => &mut self.net.dns,
            KbTarget::WifiSsid => &mut self.net.wifi_ssid,
            KbTarget::WifiPsk => &mut self.net.wifi_psk,
            KbTarget::ContThreshold | KbTarget::LimitLo | KbTarget::LimitHi => return None,
        })
    }
}
