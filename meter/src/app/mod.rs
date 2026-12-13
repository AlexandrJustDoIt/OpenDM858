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

use opendm858_dmm::{Meter, Range, Reading, Warmup};
use opendm858_hal::dm858::frontend::{AdRaw, Sim};
use opendm858_hal::dm858::thermal::SocThermal;

use crate::theme::{Theme, ThemeId};
use crate::keyboard::KbTarget;
use crate::net::NetConfig;

mod action;
mod beep;
mod boot;
mod chart;
mod clock;
mod control;
mod front;
mod blocks;
mod game;
pub mod gamma;
mod history;
mod measure;
mod overlay;
mod state;
mod text;
mod update;
mod warmup;
#[cfg(test)]
mod tests;

pub use action::Action;
pub use history::save_dir;
pub use chart::{manual_scale, nice_scale, fmt_duration, Chart, ChartView, Histogram, BIN_STEPS};
pub use clock::Clock;
pub use control::{cont_hold_label, cont_threshold_list, ohm_text, RemoteMode, CONT_HOLD_STEPS};
pub use front::Front;
pub use blocks::Blocks;
/// FULL SCALE's geometry and pieces, for the screen.
pub mod blocks_geo {
    pub use super::blocks::{cells, color, CELL, WELL_X, WELL_Y};
}
pub use gamma::Gamma;
pub use game::{Game, Sym, FIELD_H, FIELD_W, ITEM, TIP_Y};
pub use overlay::{ListKind, Overlay};
pub use text::full_scale_label;
use boot::{boots_opendm858, BootDisk};

/// A part of the main screen shown over the whole display: the trend, or the value with its bar graph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zoom {
    #[default]
    None,
    Trend,
    Value,
}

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
    /// The SAVE key: the history and the chart's window as CSV, a screenshot.
    Save,
    /// The HELP key: what the keys and the chart's gestures do.
    Help,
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
            Self::Save => "save",
            Self::Help => "help",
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
    /// What the meter says about itself: the CPU, the SoC temperature, memory, storage, uptime, WiFi signal.
    Hardware,
    /// The wired network: the addressing mode, the addresses, SSH, and the Apply.
    Ethernet,
    Limits,
    /// The trend's Y scale: automatic or the user's low and high end.
    TrendScale,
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
            Self::Ethernet => "Ethernet",
            Self::Limits => "Limit",
            Self::TrendScale => "Trend Y scale",
        }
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
    /// The last reading as measured, before the digits' averaging: the bar graph and the chart follow it.
    pub live: Option<Reading>,
    pub second: Option<Second>,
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
    /// The toast on show and since when: it goes after `TOAST_TIME`.
    toast_shown: Option<(String, std::time::Instant)>,
    /// Last raw HY3131 acquisition (AD1/AD2 debug) read from the front end.
    pub ad: Option<AdRaw>,
    /// Measurements taken so far, shown in the status bar and checked by scripts.
    pub frames: u64,
    pub theme_id: ThemeId,
    pub theme: Theme,
    /// Continuity threshold in ohms (CONT mode beeps when resistance <= threshold).
    pub cont_threshold: f64,
    /// The continuity detector: the probes touch now (every raw sample, before the display smoothing, so a touch
    /// of a few ms is seen).
    cont_contact: bool,
    /// The beep of the last contact lasts at least until then (the beep hold).
    cont_until: Option<std::time::Instant>,
    /// The continuity beep hold in ms (one of `CONT_HOLD_STEPS`; 0 = the stock behaviour).
    pub cont_hold_ms: u32,
    /// Who controls the meter: the panel, or a SCPI client (VXI-11, the socket).
    pub remote: RemoteMode,
    /// What a SCPI client shows on the screen (DISPlay:TEXT).
    pub remote_text: Option<String>,
    /// *IDN? answers as an HP 34401A (for programs that look for one) instead of the DM858.
    pub scpi_idn_hp: bool,
    /// The SCPI engine runs an action past the remote lock.
    remote_bypass: bool,
    /// The raw readings for SCPI, numbered (`raw_seq` is the last number).
    pub raw_log: std::collections::VecDeque<(u64, Reading)>,
    pub raw_seq: u64,
    /// Display brightness in percent (1..100), stock-like scaling applied on set.
    pub brightness: u8,
    /// The display's gamma curve (src/app/gamma.rs), and its calibration screen on show.
    pub gamma: Gamma,
    pub gamma_screen: bool,
    /// The trend or the value over the whole display (a tap on it; its close button, a tap or BACK end it).
    pub zoom: Zoom,
    /// The trend's own Y scale: the function it is for, its low and high end (base units), and whether it is on.
    /// Another function scales automatically until this one is back.
    pub trend_scale: Option<(opendm858_dmm::Function, f64, f64)>,
    pub trend_scale_on: bool,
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
    /// The network worker threads' report channel: Apply and the WiFi scan run off the UI thread
    /// (they take seconds) and answer through here; `poll_net` picks the answers up.
    net_tx: std::sync::mpsc::Sender<crate::net::NetEvent>,
    net_rx: std::sync::mpsc::Receiver<crate::net::NetEvent>,
    /// An Apply is running (the toast says so until the worker answers).
    net_busy: bool,
    /// When the top-bar link lamps were last refreshed (they track the cable and DHCP every 2 s).
    net_refresh_at: std::time::Instant,
    /// What System > Hardware shows: the CPU, the SoC temperature, memory, storage, uptime, signal.
    pub sys: crate::sysinfo::SysInfo,
    /// When the Hardware figures were last read (once a second is plenty).
    sys_refresh_at: std::time::Instant,
    /// What is open over the screen, bottom first: lists, menu pages, the keyboard, the install question.
    overlays: Vec<Overlay>,
    /// Pass/fail limit testing (issue #8): color + beep on out-of-limit.
    pub limit_on: bool,
    pub limit_lo: f64,
    pub limit_hi: f64,
    /// Last limit verdict (true=PASS, false=FAIL, None=inactive/no reading).
    pub limit_pass: Option<bool>,
    limit_beep_output: bool,
    /// Display smoothing state: the running average of the readings and the last time the
    /// visible number moved. Bench-meter behaviour - the digits settle instead of flickering
    /// at every sample (the trend and the statistics keep the raw values).
    disp_ema: Option<f64>,
    /// The raw samples summed since the digits last moved (the rate's averaging outside continuity).
    disp_sum: f64,
    disp_n: u32,
    /// A sample far from the shown value (and its code), waiting for the next conversion to confirm it as a step.
    step_seen: Option<(f64, u64)>,
    /// When the last reading was taken (a repeat of its code within `REPEAT_WINDOW` is the same conversion).
    raw_at: Option<std::time::Instant>,
    /// Overloaded samples in a row (OL shows from the second).
    ol_run: u32,
    disp_at: Option<std::time::Instant>,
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
    /// Update file browser: the current directory and its entries (name, is_dir).
    pub browse_dir: String,
    pub browse_entries: Vec<(String, bool)>,
    /// The font size of the main value (the Display settings page).
    pub value_font: ValueFont,
    /// The face the big value is drawn in: one of `value_faces`.
    pub value_face: String,
    /// The faces the value can be drawn in, by family name: the bundled one first, then those the UI found.
    pub value_faces: Vec<String>,
    /// The history of the main reading the chart shows (OL/invalid = NaN), up to `HISTORY_CAP` samples ...
    pub trend: Vec<f32>,
    /// ... and when each was taken, in seconds after `trend_t0`.
    pub trend_t: Vec<f32>,
    trend_t0: Option<std::time::Instant>,
    /// How many samples have dropped off the front of `trend` since it was last cleared: `trend[i]` is sample
    /// number `trend_base + i`. The chart's columns hang on these numbers, so they stay put while the window moves.
    pub trend_base: u64,
    /// The chart: trend or histogram, its window of the history, its bins.
    pub chart: Chart,
    /// The chart's width in pixel columns as last drawn (the window a CSV of the chart takes).
    pub chart_points: std::cell::Cell<usize>,
    /// A screenshot is wanted: the display loop writes the next frame (`take_shot`).
    pub shot_request: bool,
    /// Where the last SAVE went.
    pub last_save: Option<String>,
    /// The bar graph under the value (Display > Bar graph); off gives its room to the chart.
    pub bargraph: bool,
    /// PROBE RUSH, the easter egg (RUN held two seconds): the game while it runs, its best score and its sound.
    pub game: Option<Game>,
    pub game_best: u32,
    pub game_sound: bool,
    /// FULL SCALE, the other game, and its best score; `game_pick`: the screen to pick one (RUN held two seconds).
    pub blocks: Option<Blocks>,
    pub blocks_best: u32,
    pub game_pick: bool,
    game_at: Option<std::time::Instant>,
    /// The value's size set with the grip between the value and the chart, in percent of the largest that fits
    /// (30..100; above 100 the digits stretch vertically, up to 300); `None`: the Value size setting's step.
    pub value_fill: Option<u16>,
    /// Last time a trend sample was pushed (rate-limits trend scroll speed).
    trend_last_push: Option<std::time::Instant>,
    /// Trend sample interval in ms; 0 = auto (follows measurement rate).
    pub trend_ms: u64,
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
    /// DCV, auto range, 99.996 mV on the simulated input (the reference picture's value).
    pub fn new() -> Self {
        Self::with_front(Front::sim_default())
    }

    /// A meter on `front` with the default settings, on the system clock, keeping no settings.
    pub fn with_front(front: Front) -> Self {
        Self::start(front, None, Clock::System)
    }

    /// A meter on `front` that reads its settings from `state_file` (if it exists), writes them back there on a
    /// change, and runs on `clock`.
    pub fn start(front: Front, state_file: Option<PathBuf>, clock: Clock) -> Self {
        let soc_thermal = if front.is_sim() {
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
            meter: Meter::new(),
            front,
            screen: Screen::Main,
            last: None,
            live: None,
            second: None,
            beeper: false,
            boot_default: boots_opendm858(&BootDisk::meter()),
            // the web page may use the meter unless switched off (System > Remote control)
            remote_on: true,
            lan_state: crate::net::LinkStatus::default(),
            wlan_state: None,
            wifi_networks: Vec::new(),
            pending_install: None,
            toast: String::new(),
            toast_shown: None,
            ad: None,
            frames: 0,
            theme_id: ThemeId::default(),
            theme: Theme::default(),
            cont_threshold: 10.0,
            cont_contact: false,
            cont_until: None,
            cont_hold_ms: 200,
            remote: RemoteMode::Local,
            remote_text: None,
            scpi_idn_hp: false,
            remote_bypass: false,
            raw_log: control::raw_log(),
            raw_seq: 0,
            limit_on: false,
            limit_lo: 0.0,
            limit_hi: 1.0,
            limit_pass: None,
            limit_beep_output: false,
            brightness: 100,
            gamma: Gamma::default(),
            gamma_screen: false,
            zoom: Zoom::None,
            trend_scale: None,
            trend_scale_on: false,
            cont_beep_output: false,
            diode_beep_range: 0,
            #[cfg(target_os = "linux")]
            ord_gpio: None,
            #[cfg(target_os = "linux")]
            ord_state_enabled: false,
            net: NetConfig::default(),
            net_status: String::new(),
            net_tx,
            net_rx,
            net_busy: false,
            net_refresh_at: std::time::Instant::now(),
            sys: crate::sysinfo::SysInfo::default(),
            sys_refresh_at: std::time::Instant::now(),
            overlays: Vec::new(),
            disp_ema: None,
            disp_sum: 0.0,
            disp_n: 0,
            step_seen: None,
            raw_at: None,
            ol_run: 0,
            disp_at: None,
            trend_range: None,
            ol_frames: 0,
            trend_hold: false,
            trend_pending: Vec::new(),
            trend_block_until: None,
            browse_dir: String::new(),
            browse_entries: Vec::new(),
            value_font: ValueFont::Mega,
            value_face: DEFAULT_VALUE_FACE.to_string(),
            value_faces: vec![DEFAULT_VALUE_FACE.to_string()],
            trend: Vec::new(),
            trend_t: Vec::new(),
            trend_t0: None,
            trend_base: 0,
            chart: Chart::default(),
            chart_points: std::cell::Cell::new(600),
            shot_request: false,
            last_save: None,
            bargraph: true,
            game: None,
            game_best: 0,
            game_sound: true,
            blocks: None,
            blocks_best: 0,
            game_pick: false,
            game_at: None,
            value_fill: None,
            trend_last_push: None,
            trend_ms: 0,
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
        app.apply_gamma();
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

    /// Applies an action and takes a measurement. A refused action leaves the state as it was and says why in `toast`.
    pub fn run(&mut self, a: Action) {
        self.toast.clear();
        // a toast an action sets (again) gets its full time
        self.toast_shown = None;
        // the game covers the screen: BACK ends it, another key ends it and does its own job
        if self.in_game() && !a.is_game() && a != Action::Nop {
            self.end_game();
            if matches!(a, Action::Back | Action::GoLocal) {
                self.measure();
                return;
            }
        }
        // the gamma screen covers the screen too: BACK closes it, another key closes it and does its own job
        if self.gamma_screen && !a.is_gamma() && a != Action::Nop {
            self.gamma_screen = false;
            if matches!(a, Action::Back | Action::GoLocal) {
                self.measure();
                return;
            }
        }
        // a SCPI client controls the meter: the panel's and the screen's actions wait for LOCAL
        let Some(a) = self.remote_filter(a) else {
            self.poll_net();
            self.measure();
            return;
        };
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
            _ => return None,
        })
    }
}
