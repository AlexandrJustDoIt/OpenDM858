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

use opendm858_dmm::{Function, Reading, Warmup};
use opendm858_hal::dm858::frontend::AdRaw;
use opendm858_hal::dm858::sim::Profile;
use opendm858_hal::dm858::thermal::SocThermal;

use crate::theme::{Theme, ThemeId};
use crate::keyboard::KbTarget;
use crate::net::NetConfig;

mod action;
mod beep;
mod boot;
pub mod calibration;
mod clock;
mod files;
pub mod limit_sound;
mod logger;
mod measure;
mod messages;
mod meter;
mod ota;
mod overlay;
pub mod pickers;
mod remote;
pub mod settings;
mod sheet;
mod smooth;
mod state;
pub mod stick_files;
mod text;
mod trend;
mod update;
mod usb;
mod warmup;
pub mod wiring;
#[cfg(test)]
mod tests;

pub use action::{Action, ARMED, LOCKED, UNLOCK_HOLD};
pub use usb::{Stick, Usb};
pub use clock::{offset_text, parse_date, parse_offset, parse_time, weekday_of, Civil, Clock};
pub(crate) use clock::{DAYS, MONTHS};
pub use messages::{Mark, Pane, Severity};
pub use meter::{filter_name, filter_spec, CoreMeter, FILTERS, SIM_INPUT};
pub(crate) use ota::note_lines;
pub use ota::Busy as OtaBusy;
pub use overlay::{ListKind, Overlay};
pub use remote::{auto_host_name, valid_host_name, Remote};
pub use settings::{Page, SettingsSection};
pub use sheet::SHEET;
pub use text::{busy_glyph, duration_text, full_scale_label, is_overload, places, range_prefix, Places, BUSY_STEP};
pub use trend::{ChartAt, TrendScale, TrendSpan};
use boot::{boots_opendm858, BootDisk};

/// Screens of the meter. `Main` shows the readings; the others replace the body under the top tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Main,
    Functions,
    Second,
    /// What's new in the release on offer (System > Updates, or the popup when one is found)
    Notes,
}

impl Screen {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Functions => "functions",
            Self::Second => "second",
            Self::Notes => "notes",
        }
    }
}

/// What the section under the reading shows: one of five views on one frame, picked by its tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    /// The readings over time.
    #[default]
    Trend,
    /// The readings since the last clear, counted by value.
    Histogram,
    /// Their statistics, as numbers.
    Statistics,
    /// The 2ND measurement, where the front end has one.
    Second,
    /// The power functions' energy since its reset.
    Energy,
    /// The limit test: its verdict, where the reading stands in the window, the parts it judged since the last
    /// clear, the test and its limits.
    Limits,
}

impl Section {
    /// In the order of the screen's views (ui/section.slint numbers them so).
    pub const ALL: [Section; 6] =
        [Section::Trend, Section::Histogram, Section::Statistics, Section::Second, Section::Energy, Section::Limits];

    /// The word scripts and the settings file use.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Trend => "trend",
            Self::Histogram => "histogram",
            Self::Statistics => "statistics",
            Self::Second => "second",
            Self::Energy => "energy",
            Self::Limits => "limits",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.word().eq_ignore_ascii_case(word.trim()))
    }
}

/// The value face the meter ships with: DSEG7 Classic (SIL Open Font License, ui/fonts). Faces a user adds are
/// TrueType or OpenType files in the fonts folder (see `ui::fonts`).
pub const DEFAULT_VALUE_FACE: &str = "DSEG7 Classic";

/// The continuity threshold steps in ohm (the stock's short-circuit resistance, default 10 Ω).
pub const CONT_THRESHOLD_STEPS: [f64; 10] = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0];

/// A command of the settings that waits for its second tap ([`ARMED`]): the meter's restart, its shut-down, forgetting
/// the Wi-Fi network, the settings' reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Armed {
    /// Settings > USB stick > Files: DELETE of a file or a folder.
    FilesDelete,
    Restart,
    ShutDown,
    Forget,
    Reset,
    /// Calibration: a range back to the factory's points.
    CalReset,
    /// Calibration: a measurement of the user's deleted.
    CalDelete(calibration::MeasRef),
    /// Calibration: power back to its nominal zeros and scales.
    PowerReset,
}

/// How dim the screen goes when it is left alone (Display > Dim when idle), in percent of the backlight at most.
pub const DIM_LEVEL: u8 = 10;

/// A Wi-Fi signal in the rail's arcs: three from -55 dBm, two from -70, one from -80, none below.
pub fn bars(dbm: i32) -> i32 {
    match dbm {
        d if d >= -55 => 3,
        d if d >= -70 => 2,
        d if d >= -80 => 1,
        _ => 0,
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

/// The beeper's tones to pick from (Sound > Tone), in Hz; the stock's is 2 kHz.
pub const BEEPER_TONES: [u32; 4] = [1000, 2000, 3000, 4000];
pub const STOCK_TONE_HZ: u32 = 2000;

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
    /// The beeper's switch (the curtain's, Utility > Beeper), kept in the settings: off, nothing sounds - continuity, a
    /// diode and the limits are judged all the same.
    pub beeper: bool,
    /// Sound > Tone: the beeper's tone in Hz, the stock's 2 kHz as it starts ([`BEEPER_TONES`]).
    pub beeper_hz: u32,
    /// Display > Bar graph: the bar graph under the reading; off, the trend takes its room.
    pub bar_on: bool,
    /// Settings > USB stick > Files: the folder open, the file whose page is open, the folder's entries.
    pub files_view: stick_files::FilesView,
    /// Boot OpenDM858 by default (the recovery slot), see Action::BootDefaultToggle.
    pub boot_default: bool,
    /// A browser on the network may use the meter (Remote control: the curtain's tile, Settings > Network); the
    /// screen is served either way, by `live`.
    pub remote_on: bool,
    /// Programs may drive the meter over the network (SCPI on the socket and VXI-11): the setting, and the language.
    pub scpi_on: bool,
    pub scpi_language: opendm858_dmm::scpi::Language,
    /// Who controls the meter: the panel, or a program (remote.rs).
    pub remote_mode: opendm858_dmm::scpi::RemoteMode,
    /// The programs connected (their addresses), and what of the servers could not start.
    /// The programs connected: each one's address and how it came (VXI-11, the socket).
    pub scpi_peers: Vec<(String, &'static str)>,
    pub scpi_errors: Vec<String>,
    /// LOCAL was pressed: the loop hands the meter back.
    pub(super) local_asked: bool,
    /// A program blanked the read-out (DISPlay OFF), or asks the meter to show it is the one looked for (LXI identify).
    pub display_on: bool,
    pub identify: bool,
    /// mDNS: the meter announces itself on the network; the service name asked for (empty: the meter's own).
    pub mdns_on: bool,
    pub mdns_name: String,
    /// The service name mDNS announces the meter with: the one asked for, or another after a conflict.
    pub mdns_resolved: String,
    /// The remote control's changes come in bursts: they are saved once they stop (and on LOCAL).
    pub(super) save_after: Option<std::time::Instant>,
    /// The wired interface as the top bar shows it; refreshed with `refresh_net_status`.
    pub lan_state: crate::net::LinkStatus,
    /// The WiFi dongle's interface; `None` when the meter has none (no second line in the top bar).
    pub wlan_state: Option<crate::net::LinkStatus>,
    /// What the last Wi-Fi scan saw, for the page of networks.
    pub wifi_networks: Vec<crate::net::WifiNet>,
    /// An install waiting for its "Install this update?" answer - a file picked in Files, an upload, a script's: the
    /// file's full path.
    pub(super) pending_install: Option<std::path::PathBuf>,
    /// One line of feedback: an refused action, or a note on an unsupported control. It goes by itself
    /// (`messages.rs`): `toast_seen` is the line on show and since when, `toast_error` that it says something failed.
    pub toast: String,
    toast_seen: (String, std::time::Instant),
    toast_error: bool,
    /// What the meter has to say: the events of the curtain's list, and what was seen of it (`messages.rs`).
    messages: messages::Messages,
    /// The warm-up as it was at the last frame: its end is an event.
    warm_was: opendm858_dmm::WarmupState,
    /// The meter's time zone: minutes east of UTC (the Clock page). Times on the screen and in files are local.
    pub utc_offset_min: i32,
    /// The USB stick, as a thread on the meter watches for it (`usb.rs`); a folder a script put in its place.
    pub usb: Usb,
    /// What is written to the stick and what its workers answer (`files.rs`).
    files: files::Files,
    /// The touch screen is locked (the curtain's Touch lock): it takes nothing but a hold on the handle, which
    /// `lock_hold` times from when the finger came down on it.
    pub touch_lock: bool,
    pub lock_hold: Option<std::time::Instant>,
    /// The power menu was cancelled: the front panel's controller is to be told, which stops the switch-off a press
    /// of the power key started ([`App::take_power_cancel`]).
    power_cancel: bool,
    /// The curtain was open at the last frame (`watch_curtain` sees it open and close).
    curtain_was_open: bool,
    /// The curtain's sheet between shut and open (`sheet.rs`), and whether it moves there or is there in one step:
    /// it moves on the running meter.
    sheet: sheet::Sheet,
    pub animate: bool,
    /// How long a step of the read-out's busy pattern stands (`busy_step`): 100 ms, or the live display's own
    /// number of frames closest to it, so that every step stands as long as the others
    pub busy_step_ns: u64,
    /// The command that waits for its second tap - the Power pane's or the settings' - and since when.
    pub armed: Option<(Armed, std::time::Instant)>,
    /// When the open curtain was last touched: left alone it closes.
    curtain_touched: std::time::Instant,
    /// The browsers watching the screen now, and the address of the one using the meter, as `live` hears it from the
    /// remote page's server.
    pub remote_viewers: usize,
    pub remote_controller: Option<String>,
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
    /// Measurement > dB reference (dBm) and Reference resistance (ohm): dB is the reading in dBm less the reference,
    /// both at the resistance - the DM858's, which start at 0 dBm and 600 ohm.
    pub db_ref: f64,
    pub dbm_ohm: f64,
    /// Display brightness in percent (1..100), stock-like scaling applied on set.
    pub brightness: u8,
    /// The network's settings as they are being set, and as they were last applied (what the settings file keeps): the
    /// two differ while changes wait for APPLY.
    pub net: NetConfig,
    pub net_applied: NetConfig,
    /// The wire's facts on the meter (where the cable is, its hardware address, what DHCP gave it), and the meter's
    /// name on the network: read with the Hardware figures; none on a simulated clock (a script's pictures are the
    /// same on every machine).
    pub wire: Option<crate::net::WireFacts>,
    pub host_name: String,
    /// The name the user gave the meter on the network (Settings > Network); blank: its own, `DM858-<serial>`.
    pub host_name_set: String,
    /// The settings: the section they open on (the last one shown).
    pub settings_last: SettingsSection,
    /// Display > Dim when idle: after this many minutes without a touch or a key the backlight goes down to
    /// [`DIM_LEVEL`] (0: never); since when nothing was touched; and whether it is down now.
    pub dim_after: u16,
    /// Measurement > Board configuration: the configuration version set by hand (the stock's `CFGVER`, which rows the
    /// DC volt 100 mV and 1 V ranges take), None for the meter's own.
    pub cfg_ver: Option<u32>,
    idle_since: std::time::Instant,
    /// When the keyboard last had a key (or opened): its caret blinks from then ([`App::caret_on`]).
    caret_since: std::time::Instant,
    pub dimmed: bool,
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
    /// The links are a script's (`net`): the host's own are not looked at. With them Wi-Fi's signal, in dBm.
    net_pinned: bool,
    wifi_dbm_pinned: Option<i32>,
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
    /// The limit test: on, and its limits in the function's unit (PASS or FAIL on the rail and the bar graph).
    pub limit_on: bool,
    pub limit_lo: f64,
    pub limit_hi: f64,
    /// Last limit verdict (true=PASS, false=FAIL, None=inactive/no reading).
    pub limit_pass: Option<bool>,
    /// The limit test's sound as the settings set it (`limit_sound.rs`), and where it stands.
    pub limit_sound: limit_sound::LimitSound,
    limit_sounds: limit_sound::LimitSounds,
    /// The verdict on show has held for the steady time (the Limits tab's lamp fills); the parts judged since the
    /// readings started over, and the memory generation they belong to.
    pub limit_held: bool,
    pub parts: limit_sound::Parts,
    parts_gen: u64,
    /// The last tune the limit test played, and how many it has played: what the scripts check.
    pub last_tune: Option<limit_sound::Tune>,
    pub tunes_played: u32,
    /// How often the read-out's digits change (smooth.rs): at most every refresh period.
    display: smooth::Throttle,
    /// The face the big value is drawn in: one of `value_faces`.
    pub value_face: String,
    /// The faces the value can be drawn in, by family name: the bundled one first, then those the UI found.
    pub value_faces: Vec<String>,
    /// The span the main read-out's trend chart shows (trend.rs); its readings are the core's memory.
    pub trend: trend::Trend,
    /// The view the section under the reading shows (`section_shown`: the one it can show).
    pub section: Section,
    /// The resistance and counter keys' function while the meter measures another: the variant last measured (2-wire
    /// or 4-wire, frequency or period), which a tap on the key measures again.
    pub ohm_key: Function,
    pub counter_key: Function,
    /// The file the settings are read from at start and written to on a change; `None` keeps nothing.
    state_file: Option<PathBuf>,
    /// The settings' Calibration section: the user's points (in a file beside the settings), the guided step.
    pub cal: calibration::Calibration,
    /// The time the display smoothing and the trend run on.
    pub clock: Clock,
    /// The front end's temperature and its warm-up judgement: the converter chip's die sensor on the meter (the core
    /// probes it), the `itemp` command in scripts.
    pub warmup: Warmup,
    /// The SoC thermal zone, for the system's page; `None` with the simulated front end, so a PC's own sensor never
    /// reaches the screen.
    soc_thermal: Option<SocThermal>,
    /// The start of the clock the die samples are timed on off the meter (on it: the time since it booted).
    warmup_t0: std::time::Instant,
    /// The last die sample taken in, and how often the core probes now (none: not, once settled), the function a
    /// probe was last asked for.
    die_seen: Option<u32>,
    die_every: Option<std::time::Duration>,
    die_fn: Option<opendm858_dmm::settings::Function>,
    /// Measurement > Temperature checks after warm-up: once settled, the front end's temperature is read every 5
    /// minutes; off (as it starts), only once after each function change.
    pub warmup_checks: bool,
    /// The simulated clock of the `itemp` command, in seconds.
    itemp_clock_s: f64,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    /// The reading card's band under the digits is there: for the bar graph while it is on, and for what a counter
    /// shows in its place (a duty cycle, a pulse width) whatever the setting. Without it the card ends under the
    /// digits and the section takes the room.
    pub fn card_band(&self) -> bool {
        use opendm858_dmm::Function;
        self.bar_on || matches!(self.meter.settings().function, Function::Freq | Function::Period)
    }
}

/// What a control a program's REMOTE locks says when it is touched.
pub const PROGRAM_LOCKED: &str = "A program controls the meter: LOCAL gives it back";

impl App {
    /// A program has the meter (REMOTE, or REMOTE with LOCAL locked out): the panel is for looking.
    pub fn program_has_meter(&self) -> bool {
        self.remote_mode != opendm858_dmm::scpi::RemoteMode::Local
    }

    /// Why `a` does nothing now, while a program has the meter; `None`: it may run.
    fn remote_refuses(&self, a: Action) -> Option<&'static str> {
        use opendm858_dmm::scpi::RemoteMode;
        match self.remote_mode {
            RemoteMode::Local => None,
            RemoteMode::Lockout if a == Action::Local => Some("The program has locked LOCAL out: only it can give the meter back"),
            _ if a.free_while_remote() => None,
            _ => Some(PROGRAM_LOCKED),
        }
    }

    /// Who has the meter, in words: a program's address and how it came, or how many are connected.
    pub fn program_words(&self) -> (String, String) {
        let lockout = self.remote_mode == opendm858_dmm::scpi::RemoteMode::Lockout;
        let panel = if lockout { "it has locked LOCAL out too" } else { "the panel is locked" };
        match self.scpi_peers.as_slice() {
            [(at, via)] => (format!("A program at {at} controls the meter"), format!("over {via}; {panel}")),
            [] => ("A program controls the meter".into(), panel.into()),
            more => (format!("{} programs are connected", more.len()), format!("one controls the meter; {panel}")),
        }
    }

    /// The programs connected, as the settings and the Network pane say it.
    pub fn programs_text(&self) -> String {
        match self.scpi_peers.as_slice() {
            [] => "none".into(),
            [(at, _)] if self.program_has_meter() => format!("1, {at}, in control"),
            [(at, _)] => format!("1, {at}"),
            more => format!("{}{}", more.len(), if self.program_has_meter() { ", one in control" } else { "" }),
        }
    }
}

impl App {
    /// The unit temperatures are read and shown in (the settings' Unit, SCPI's UNIT:TEMP). The core reads in it from
    /// now on and starts the readings again; the limits, temperatures while the Sensor function is on, keep their
    /// meaning in it.
    pub fn set_temp_unit(&mut self, u: opendm858_dmm::settings::TempUnit) {
        let was = self.meter.settings().temp_unit;
        if u == was {
            return;
        }
        if self.meter.settings().function == opendm858_dmm::settings::Function::Sensor {
            self.limit_lo = u.from(was, self.limit_lo);
            self.limit_hi = u.from(was, self.limit_hi);
        }
        self.meter.set_temp_unit(u);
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
        // the tests read the repository's copy of a unit's calibration files: set before any test reads one, as the
        // files are read once
        #[cfg(test)]
        calibration::tests::with_files();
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
            beeper: true,
            beeper_hz: STOCK_TONE_HZ,
            bar_on: true,
            files_view: stick_files::FilesView::default(),
            boot_default: boots_opendm858(&BootDisk::meter()),
            remote_on: false,
            scpi_on: true,
            scpi_language: opendm858_dmm::scpi::Language::Truevolt,
            remote_mode: opendm858_dmm::scpi::RemoteMode::Local,
            scpi_peers: Vec::new(),
            scpi_errors: Vec::new(),
            local_asked: false,
            display_on: true,
            identify: false,
            mdns_on: true,
            mdns_name: String::new(),
            mdns_resolved: String::new(),
            save_after: None,
            lan_state: crate::net::LinkStatus::default(),
            wlan_state: None,
            wifi_networks: Vec::new(),
            pending_install: None,
            toast: String::new(),
            toast_seen: (String::new(), clock.now()),
            toast_error: false,
            messages: messages::Messages::new(clock.now()),
            warm_was: opendm858_dmm::WarmupState::Unknown,
            utc_offset_min: 0,
            usb: Usb::default(),
            files: files::Files::new(),
            touch_lock: false,
            lock_hold: None,
            power_cancel: false,
            curtain_was_open: false,
            sheet: sheet::Sheet::new(),
            animate: false,
            busy_step_ns: text::BUSY_STEP.as_nanos() as u64,
            armed: None,
            curtain_touched: clock.now(),
            remote_viewers: 0,
            remote_controller: None,
            ad: None,
            frames: 0,
            readings: 0,
            shown: None,
            theme_id: ThemeId::default(),
            theme: Theme::default(),
            cont_threshold: 10.0,
            db_ref: opendm858_dmm::core::math::DB_REFERENCE_DBM,
            dbm_ohm: opendm858_dmm::core::math::DBM_REFERENCE_OHM,
            limit_on: false,
            limit_lo: 0.0,
            limit_hi: 1.0,
            limit_pass: None,
            limit_sound: limit_sound::LimitSound::default(),
            limit_sounds: limit_sound::LimitSounds::default(),
            limit_held: false,
            parts: limit_sound::Parts::default(),
            parts_gen: 0,
            last_tune: None,
            tunes_played: 0,
            brightness: 100,
            net: NetConfig::default(),
            net_applied: NetConfig::default(),
            wire: None,
            host_name: String::new(),
            host_name_set: String::new(),
            settings_last: SettingsSection::default(),
            dim_after: 0,
            cfg_ver: None,
            idle_since: clock.now(),
            caret_since: clock.now(),
            dimmed: false,
            net_status: String::new(),
            net_tx,
            net_rx,
            net_busy: false,
            net_refresh_at: std::time::Instant::now(),
            net_pinned: false,
            wifi_dbm_pinned: None,
            ota: ota::Ota::default(),
            sys: crate::sysinfo::SysInfo::default(),
            sys_refresh_at: std::time::Instant::now(),
            timesync: None,
            timebase: None,
            timebase_at: std::time::Instant::now(),
            overlays: Vec::new(),
            display: smooth::Throttle::default(),
            value_face: DEFAULT_VALUE_FACE.to_string(),
            value_faces: vec![DEFAULT_VALUE_FACE.to_string()],
            trend: trend::Trend::default(),
            section: Section::default(),
            ohm_key: Function::Ohm2,
            counter_key: Function::Freq,
            cal: calibration::Calibration::load(state_file.as_deref()),
            state_file,
            warmup: Warmup::new(),
            soc_thermal,
            warmup_t0: clock.now(),
            die_seen: None,
            die_every: None,
            die_fn: None,
            warmup_checks: false,
            itemp_clock_s: 0.0,
            clock,
        };
        if app.state_file.is_some() {
            app.restore_saved_state();
            // the boot choice is what the meter boots at power-on (its loader and flags), not what was saved
            app.boot_default = boots_opendm858(&BootDisk::meter());
        }
        // what the settings file has is what the start applied
        app.net_applied = app.net.clone();
        app.apply_brightness();
        app.refresh_net_status();
        // a restart of the program on a meter that kept running: warm as it was
        app.load_warmup();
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
        if self.meter.rel() {
            self.meter.reference().unwrap_or(0.0)
        } else {
            0.0
        }
    }

    /// What the trend's readings are: the memory (the other read-out's after a swap) and its segment. What the
    /// fingers made of the chart belongs to them.
    pub(crate) fn trend_key(&self) -> (u64, u64) {
        let mem = self.meter.memory();
        (std::sync::Arc::as_ptr(&mem) as u64, mem.span().generation)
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

    /// The simulated input of the power functions: volts on the V jack, amps through the current jack.
    pub fn set_power_input(&mut self, volts: f64, amps: f64) {
        if let Err(e) = self.meter.set_power_input(volts, amps) {
            self.toast = e.into();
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

    /// Says `words` in the toast, as a new line with its own time on show (also when they were on show already).
    pub fn say(&mut self, words: &str) {
        self.toast = words.into();
        self.toast_seen.0.clear();
        self.toast_error = false;
    }

    /// Applies an action and draws a frame. A refused action leaves the state as it was and says why in `toast`. What
    /// starts a new segment of the trend (another function, sensor type or quantity) is the core's to say.
    pub fn run(&mut self, a: Action) {
        // a key or a tap: the screen is bright again (a touch that only woke it never got here)
        self.woken();
        // (the line on show is forgotten with it: the same words said again are a new line, with its own time)
        self.toast.clear();
        self.toast_seen.0.clear();
        self.toast_error = false;
        if let Some(why) = self.remote_refuses(a) {
            self.toast = why.into();
        } else if let Err(e) = self.apply(a) {
            self.toast = e;
            self.toast_error = true;
        }
        self.curtain_touched = self.clock.now();
        self.poll_net();
        self.measure();
    }

    pub fn refresh_net_status(&mut self) {
        self.net_status = self.net.status_text();
        if !self.net_pinned {
            self.lan_state = self.net.eth_status();
            self.wlan_state = self.net.wlan_status();
        }
    }

    /// The links as a script says them (`net`): the wire's address and Wi-Fi's network, address and signal (dBm),
    /// each there or not. They stay so: the machine the script runs on has links of its own, which are not the
    /// meter's.
    pub fn pin_net(&mut self, lan: Option<&str>, wifi: Option<(&str, &str, Option<i32>)>) {
        let link = |ip: &str| crate::net::LinkStatus { up: true, ip: ip.to_string() };
        self.net_pinned = true;
        self.lan_state = lan.map(link).unwrap_or_default();
        self.wlan_state = wifi.map(|(_, ip, _)| link(ip));
        self.wifi_dbm_pinned = wifi.and_then(|w| w.2);
        self.net.wifi_on = wifi.is_some();
        if let Some((ssid, ..)) = wifi {
            self.net.wifi_ssid = ssid.to_string();
        }
        // as the links are, so are the settings that made them
        self.net_applied = self.net.clone();
    }

    /// Wi-Fi's link while Wi-Fi is on, a dongle is in and it has joined a network: what the rail's glyph and the
    /// curtain show.
    pub fn wifi_link(&self) -> Option<&crate::net::LinkStatus> {
        self.wlan_state.as_ref().filter(|w| self.net.wifi_on && w.up)
    }

    /// Wi-Fi's signal, in dBm, when it is known.
    pub fn wifi_dbm(&self) -> Option<i32> {
        if self.net_pinned {
            self.wifi_dbm_pinned
        } else {
            self.sys.wifi_dbm
        }
    }

    /// Wi-Fi's signal as the rail's arcs: three from -55 dBm, two from -70, one from -80, none below or unknown.
    pub fn wifi_bars(&self) -> i32 {
        self.wifi_dbm().map_or(0, bars)
    }

    /// Rescans what the WiFi dongle sees for the SSID list. On the meter the scan takes a couple of
    /// seconds, so it runs on a worker thread and the list refreshes itself when the answer arrives
    /// (`poll_net`); the pretend dongle of the previews and the scripts answers at once and stays
    /// synchronous.
    pub fn wifi_scan(&mut self) {
        if crate::net::fake_wlan().is_some() || self.net_pinned {
            self.wifi_networks = if self.wlan_state.is_some() { crate::net::fake_networks() } else { Vec::new() };
            // the network joined is in range too, where its signal puts it
            let joined = &self.net.wifi_ssid;
            if self.wlan_state.as_ref().is_some_and(|w| w.up) && !joined.is_empty() && !self.wifi_networks.iter().any(|n| &n.ssid == joined) {
                let dbm = self.wifi_dbm();
                let at = self.wifi_networks.iter().position(|n| n.dbm < dbm).unwrap_or(self.wifi_networks.len());
                self.wifi_networks.insert(at, crate::net::WifiNet { ssid: joined.clone(), dbm, secured: !self.net.wifi_psk.is_empty() });
            }
            return;
        }
        self.toast = "Looking for networks...".into();
        crate::net::spawn_scan(self.net_tx.clone());
    }

    /// The wire follows the cable from here on (the meter only): between the meter's own socket and a USB Ethernet
    /// adapter's, whichever has the cable in. Each move is an event in the curtain's list (`poll_net`).
    pub fn watch_wire(&self) {
        crate::net::watch_wire(&self.net, self.net_tx.clone());
    }

    /// The Wi-Fi stick is watched from here on (the meter only): one that keeps dropping off USB - a hub without
    /// power of its own - stops Wi-Fi, with a message, rather than loop (`poll_net`).
    pub fn watch_wifi(&self) {
        crate::net::watch_wifi(self.net_tx.clone());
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
                crate::net::NetEvent::Wire { usb } => {
                    self.refresh_net_status();
                    let text = if usb { "Network cable: on the USB adapter" } else { "Network cable: on the meter's socket" };
                    self.note(Severity::Info, text, Some(Pane::Network));
                }
                crate::net::NetEvent::WifiStopped => {
                    self.refresh_net_status();
                    self.note(Severity::Warn, "Wi-Fi stopped: its USB stick kept dropping off", Some(Pane::Network));
                }
                crate::net::NetEvent::Scanned(v) => {
                    self.wifi_networks = v;
                    if self.toast.starts_with("Looking for") {
                        self.toast.clear();
                    }
                }
            }
        }
        // the lamps track the cable and the DHCP lease: refresh them every couple of seconds
        if self.net_refresh_at.elapsed() >= std::time::Duration::from_secs(2) && !self.net_pinned {
            self.net_refresh_at = std::time::Instant::now();
            self.lan_state = self.net.eth_status();
            self.wlan_state = self.net.wlan_status();
        }
        // System > Hardware: its figures are reads of /proc and /sys, once a second is plenty
        if self.sys_refresh_at.elapsed() >= std::time::Duration::from_secs(1) {
            self.sys_refresh_at = std::time::Instant::now();
            self.sys = crate::sysinfo::SysInfo::collect(self.soc_thermal.as_ref());
            if !self.clock.is_sim() && !self.net_pinned {
                self.wire = crate::net::wire_facts();
                self.host_name = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_string();
                // (the name given in Settings, here before the boot's own one knew it, or back to the meter's own)
                let want = self.wanted_host_name();
                if self.host_name != want && std::fs::write("/proc/sys/kernel/hostname", &want).is_ok() {
                    self.host_name = want;
                }
            }
            if let Some(t) = &self.timesync {
                (self.sys.sync, self.sys.server) = t.rows();
            }
            self.time_the_crystal();
        }
    }

    /// Every ten seconds of a live run: the converter's span on the crystal against the core's clock, taken while
    /// chronyd holds that clock to NTP (`crate::timebase`); a new measurement goes into the calibration at once.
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
            tb.publish();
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
            KbTarget::FileName | KbTarget::HostName => return None,
            KbTarget::ContThreshold | KbTarget::DbRef | KbTarget::DbmOhm | KbTarget::LimitLo | KbTarget::LimitHi => return None,
            KbTarget::LimitSteady => return None,
            KbTarget::NtcR25 | KbTarget::NtcBeta | KbTarget::DiodeCal | KbTarget::DiodeSlope => return None,
            KbTarget::Date | KbTarget::Time | KbTarget::UtcOffset => return None,
            KbTarget::PopValue | KbTarget::PopRef | KbTarget::PopPct | KbTarget::PopFloor | KbTarget::PopCount => return None,
            KbTarget::CalCrystal => return None,
        })
    }

    /// How long the meter has been on, as the curtain says it: the system's uptime; on a simulated clock the time
    /// that clock has moved, so a script's pictures say the same in every run.
    pub fn running_text(&self) -> String {
        match self.clock {
            Clock::System => self.sys.uptime(),
            Clock::Sim { elapsed, .. } => crate::sysinfo::SysInfo { uptime_s: elapsed.as_secs(), ..Default::default() }.uptime(),
        }
    }

    /// The view the section shows: the one picked, where it can be - the 2ND's needs a 2ND measurement (the simulated
    /// front end's), the energy's a power function; else the trend.
    pub fn section_shown(&self) -> Section {
        match self.section {
            Section::Second if !self.meter.is_sim() => Section::Trend,
            Section::Energy if !self.meter.settings().function.is_power() => Section::Trend,
            s => s,
        }
    }

    /// The function a key of the bottom row measures: its own, or for the resistance and counter keys (`Ohm2` and
    /// `Freq` in `ui::layout::FN_ROW`) the variant measuring now, else the one last measured.
    pub fn key_function(&self, key: Function) -> Function {
        let now = self.meter.settings().function;
        match key {
            Function::Ohm2 | Function::Ohm4 if matches!(now, Function::Ohm2 | Function::Ohm4) => now,
            Function::Ohm2 | Function::Ohm4 => self.ohm_key,
            Function::Freq | Function::Period if matches!(now, Function::Freq | Function::Period) => now,
            Function::Freq | Function::Period => self.counter_key,
            f => f,
        }
    }

    /// The function's key of the bottom row: the variants share theirs.
    pub fn key_of(f: Function) -> Function {
        match f {
            Function::Ohm4 => Function::Ohm2,
            Function::Period => Function::Freq,
            f => f,
        }
    }

    /// A shared key's variant measured now, by whatever chose it (the key, the card, a program, the settings file): the
    /// one the key measures again from another function.
    pub(super) fn remember_key(&mut self, f: Function) {
        match f {
            Function::Ohm2 | Function::Ohm4 => self.ohm_key = f,
            Function::Freq | Function::Period => self.counter_key = f,
            _ => {}
        }
    }

    /// The function to measure, and the variant its key remembers.
    pub(super) fn measure_function(&mut self, f: Function) {
        self.remember_key(f);
        if f != self.meter.settings().function {
            self.meter.set_function(f);
            // a reading carries the unit of the function it was taken in: drop it, or the
            // new function shows the old value with the old unit (ohms on the Sensor screen)
            self.last = None;
            self.display.reset();
            self.save_state();
        }
    }

    /// The wall clock now, in the meter's own time (its offset from UTC, the Clock page).
    pub fn local(&self) -> clock::Civil {
        clock::Civil::local((self.clock.unix_ns().div_euclid(1_000_000_000)) as i64, self.utc_offset_min)
    }

    /// The earliest the wall clock can be right: when this firmware was made (a simulated clock's own start), in
    /// seconds since 1970.
    pub(super) fn clock_floor(&self) -> i64 {
        if self.clock.is_sim() { clock::SIM_EPOCH_S } else { env!("OPENDM858_BUILT").parse().unwrap_or(0) }
    }

    /// Whether the clock has a time: a meter whose RTC lost power starts in 1970, long before this firmware was made.
    pub fn clock_is_set(&self) -> bool {
        self.clock.is_set(self.clock_floor())
    }

    /// Sets the wall clock to the local time `at`: the system's and its RTC on the meter, a script's simulated one.
    /// Not a PC's own clock, which is not the meter's to set.
    pub(super) fn set_clock(&mut self, at: clock::Civil) -> Result<(), String> {
        let unix_s = at.unix_s(self.utc_offset_min);
        if !self.clock.set_sim_wall(i128::from(unix_s) * 1_000_000_000) {
            if self.meter.is_sim() {
                return Err("The clock: only on the meter, not with the simulated front end".into());
            }
            clock::set_system_clock(unix_s)?;
        }
        self.note(Severity::Info, format!("The clock was set: {} {}", at.date(), at.hour_minute()), None);
        Ok(())
    }
}
