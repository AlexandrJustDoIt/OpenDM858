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

use log::{error, info, warn};
use std::path::PathBuf;

use opendm858_dmm::{Function, Reading};
use opendm858_hal::dm858::frontend::AdRaw;
use opendm858_hal::dm858::sensor::SensorType;
use opendm858_hal::dm858::sim::Profile;
use opendm858_hal::dm858::thermal::SocThermal;

use crate::theme::{Theme, ThemeId};

mod action;
mod beep;
mod boot;
pub mod calibration;
mod clock;
mod files;
pub mod help;
mod large_current;
pub mod limit_sound;
mod limit_test;
mod logger;
mod measure;
mod messages;
mod meter;
mod network;
mod ota;
mod overlay;
pub mod pickers;
mod programs;
mod remote;
mod remote_access;
pub mod settings;
mod sheet;
mod smooth;
mod state;
pub mod stick_files;
#[cfg(test)]
mod tests;
mod text;
mod trend;
mod update;
mod usb;
pub mod usens;
mod warmup;
pub mod wiring;

pub use action::{Action, ARMED, LOCKED, UNLOCK_HOLD};
use boot::{boots_opendm858, BootDisk};

/// The user's sensors' file, beside the settings'.
const USENS_FILE: &str = "sensors.txt";
pub use clock::{offset_text, parse_date, parse_offset, parse_time, weekday_of, Civil, Clock};
pub(crate) use clock::{DAYS, MONTHS};
pub use messages::{Mark, Pane, Severity};
pub use meter::{filter_name, filter_spec, CoreMeter, FILTERS, SIM_INPUT};
pub use ota::UpdateTab;
pub(crate) use ota::{note_blocks, NoteKind};
pub use overlay::{ListKind, Overlay};
pub use remote::{auto_host_name, valid_host_name, Remote};
pub use settings::{Page, SettingsSection};
pub use sheet::SHEET;
pub use text::{
    busy_glyph, bytes_text, duration_text, full_scale_label, is_overload, places, range_prefix, Places, BUSY_STEP,
};
pub use trend::{ChartAt, TrendScale, TrendSpan};
pub use usb::{Stick, Usb};

/// Screens of the meter. `Main` shows the readings; the others replace the body under the rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Main,
    Functions,
    Second,
}

impl Screen {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Functions => "functions",
            Self::Second => "second",
        }
    }
}

/// What the section under the reading shows: one of its views on one frame, picked by its tab.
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
    /// What SENSOR reads by: the categories, the one picked's settings, the user's sensors (while SENSOR measures).
    Sensor,
}

impl Section {
    /// In the order of the screen's views (ui/section.slint numbers them so).
    pub const ALL: [Section; 7] = [
        Section::Trend,
        Section::Histogram,
        Section::Statistics,
        Section::Second,
        Section::Energy,
        Section::Limits,
        Section::Sensor,
    ];

    /// The word scripts and the settings file use.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Trend => "trend",
            Self::Histogram => "histogram",
            Self::Statistics => "statistics",
            Self::Second => "second",
            Self::Energy => "energy",
            Self::Limits => "limits",
            Self::Sensor => "sensor",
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
    /// Settings > Measurement > User sensors: a sensor deleted.
    UsDelete(u32),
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
    /// The places the counter's figures were in before it.
    held: text::CounterPlaces,
    /// The core's newest reading at this frame (the digits change at most every refresh period: `last`).
    pub newest: Option<Reading>,
    /// The bargraph's conversion: the core's, taken when the bar can be drawn (`take_bar`; core/bar.rs).
    pub bar: Option<opendm858_dmm::core::bar::Bar>,
    pub second: Option<Second>,
    /// The simulated front end offers no 2ND, as the meter's does not (scripts: `second none`; [`App::has_second`]).
    pub second_hidden: bool,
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
    /// Browsers on the network: may one use the meter, who watches and who uses it ([`remote_access::RemoteAccess`]).
    pub remote_access: remote_access::RemoteAccess,
    /// Programs on the network: SCPI's setting and language, who controls the meter, the programs connected
    /// ([`programs::Programs`]).
    pub programs: programs::Programs,
    /// The remote control's changes come in bursts: they are saved once they stop (and on LOCAL).
    pub(super) save_after: Option<std::time::Instant>,
    /// The network: its settings, its links, the wire, Wi-Fi's networks, the meter's name ([`network::Network`]).
    pub network: network::Network,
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
    /// Display brightness in percent (1..100), stock-like scaling applied on set.
    pub brightness: u8,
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
    /// updates over the network (`ota`)
    pub ota: ota::Ota,
    /// What About > Hardware shows: the CPU, the SoC temperature, memory, storage, uptime, signal.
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
    /// The limit test: its limits, verdict, sound, parts and tunes ([`limit_test::LimitTest`]).
    pub limit: limit_test::LimitTest,
    /// The time the current has been over 7 A, where Rigol limits it (large_current.rs).
    large_current: large_current::LargeCurrent,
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
    /// The user's own sensors (in a file beside the settings, `sensors.txt`), and the one the Sensor function reads by.
    pub usens: usens::UserSensors,
    /// A user's sensor's point popup, while it shows (`Overlay::UserPoint`).
    pub us_pop: Option<usens::PointPop>,
    /// The Sensor tab's category picked (none: the type's in use), and the thermocouple last used, which its
    /// category picks again.
    pub sensor_cat: Option<usens::SensorCat>,
    pub last_tc: SensorType,
    /// The time the display smoothing and the trend run on.
    pub clock: Clock,
    /// The front end's warm-up: the judgement over the die samples and when the core probes the die
    /// ([`warmup::WarmupWatch`]).
    pub warmup: warmup::WarmupWatch,
    /// The SoC thermal zone, for the system's page; `None` with the simulated front end, so a PC's own sensor never
    /// reaches the screen.
    soc_thermal: Option<SocThermal>,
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

    /// The bar graph shows the limits: while the test is on, but in decibels - its scale is the volts'.
    pub fn limits_on_bar(&self) -> bool {
        use opendm858_dmm::Calculation;
        self.meter.limits().on && !matches!(self.meter.calculation(), Calculation::Db | Calculation::Dbm)
    }
}

/// What a control a program's REMOTE locks says when it is touched.
pub const PROGRAM_LOCKED: &str = "A program controls the meter: LOCAL gives it back";

impl App {
    /// A program has the meter (REMOTE, or REMOTE with LOCAL locked out): the panel is for looking.
    pub fn program_has_meter(&self) -> bool {
        self.programs.mode != opendm858_dmm::scpi::RemoteMode::Local
    }

    /// Why `a` does nothing now, while a program has the meter; `None`: it may run.
    fn remote_refuses(&self, a: Action) -> Option<&'static str> {
        use opendm858_dmm::scpi::RemoteMode;
        match self.programs.mode {
            RemoteMode::Local => None,
            RemoteMode::Lockout if a == Action::Local => {
                Some("The program has locked LOCAL out: only it can give the meter back")
            }
            _ if a.free_while_remote() => None,
            _ => Some(PROGRAM_LOCKED),
        }
    }

    /// Who has the meter, in words: a program's address and how it came, or how many are connected.
    pub fn program_words(&self) -> (String, String) {
        let lockout = self.programs.mode == opendm858_dmm::scpi::RemoteMode::Lockout;
        let panel = if lockout { "it has locked LOCAL out too" } else { "the panel is locked" };
        match self.programs.peers.as_slice() {
            [(at, via)] => (format!("A program at {at} controls the meter"), format!("over {via}; {panel}")),
            [] => ("A program controls the meter".into(), panel.into()),
            more => (format!("{} programs are connected", more.len()), format!("one controls the meter; {panel}")),
        }
    }

    /// The programs connected, as the settings and the Network pane say it.
    pub fn programs_text(&self) -> String {
        match self.programs.peers.as_slice() {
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
    /// meaning in it. A user's sensor reads in its own unit: nothing of it changes.
    pub fn set_temp_unit(&mut self, u: opendm858_dmm::settings::TempUnit) {
        let s = self.meter.settings();
        let was = s.temp_unit;
        if u == was {
            return;
        }
        if s.function == Function::Sensor && s.sensor_type != SensorType::User {
            let l = self.meter.limits();
            self.meter.set_limits(opendm858_dmm::core::limits::Limits {
                lo: u.from(was, l.lo),
                hi: u.from(was, l.hi),
                ..l
            });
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
                Some(s) => info!("internal temperature from {}", s.path().display()),
                None => warn!("no SoC thermal zone; the warm-up indicator stays off"),
            }
            sensor
        };
        let in_force = meter.calibration().clone();
        let mut app = Self {
            meter,
            network: network::Network::new(),
            screen: Screen::Main,
            last: None,
            held: text::CounterPlaces::default(),
            newest: None,
            bar: None,
            second: None,
            second_hidden: false,
            beeper: true,
            beeper_hz: STOCK_TONE_HZ,
            bar_on: true,
            files_view: stick_files::FilesView::default(),
            boot_default: boots_opendm858(&BootDisk::meter()),
            remote_access: remote_access::RemoteAccess::new(),
            programs: programs::Programs::new(),
            save_after: None,
            pending_install: None,
            toast: String::new(),
            toast_seen: (String::new(), clock.now()),
            toast_error: false,
            messages: messages::Messages::new(clock.now()),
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
            ad: None,
            frames: 0,
            readings: 0,
            shown: None,
            theme_id: ThemeId::default(),
            theme: Theme::default(),
            limit: limit_test::LimitTest::new(),
            large_current: large_current::LargeCurrent::default(),
            brightness: 100,
            settings_last: SettingsSection::default(),
            dim_after: 0,
            cfg_ver: None,
            idle_since: clock.now(),
            caret_since: clock.now(),
            dimmed: false,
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
            cal: calibration::Calibration::load(state_file.as_deref(), in_force),
            usens: state_file
                .as_ref()
                .and_then(|p| std::fs::read_to_string(p.with_file_name(USENS_FILE)).ok())
                .map(|t| usens::UserSensors::parse(&t))
                .unwrap_or_default(),
            us_pop: None,
            sensor_cat: None,
            last_tc: SensorType::TcK,
            state_file,
            warmup: warmup::WarmupWatch::new(clock.now()),
            soc_thermal,
            clock,
        };
        app.meter.set_limits(limit_test::START);
        if app.state_file.is_some() {
            app.restore_saved_state();
            app.restore_user_sensor();
            // the boot choice is what the meter boots at power-on, not what was saved
            app.boot_default = boots_opendm858(&BootDisk::meter());
        }
        // what the settings file has is what the start applied
        app.network.applied = app.network.config.clone();
        app.apply_brightness();
        app.network.refresh();
        // a restart of the program on a meter that kept running: warm as it was
        app.load_warmup();
        app.measure();
        app
    }

    /// The user's sensor the Sensor function reads by now: while it measures with the user's type and one is in use.
    pub fn user_reading(&self) -> Option<&usens::UserSensor> {
        let s = self.meter.settings();
        (s.function == Function::Sensor && s.sensor_type == SensorType::User).then(|| self.usens.using()).flatten()
    }

    /// The Sensor function reads by the user's sensor `id` from now on: its input's function, its curve, and SENSOR
    /// measuring.
    pub fn use_user_sensor(&mut self, id: u32) {
        if self.usens.get(id).is_none() {
            return;
        }
        self.usens.in_use = Some(id);
        self.usens.last = Some(id);
        self.sensor_cat = None;
        self.send_user_curve();
        self.meter.set_sensor_type(SensorType::User);
        if self.meter.settings().function != Function::Sensor {
            self.run(Action::Function(Function::Sensor));
        }
        self.save_usens();
        self.save_state();
    }

    /// The core reads through the sensor in use as it is now: its input's function, its unit (for the readings'
    /// files and SCPI) and its curve (none: OL). Called whenever that sensor changes.
    pub(crate) fn send_user_curve(&mut self) {
        let Some(s) = self.usens.using() else {
            self.meter.set_user_curve(None);
            return;
        };
        let (input, curve) = (s.input, s.curve().map(std::sync::Arc::new));
        let user_unit = opendm858_dmm::core::curve::UnitText::new(&s.unit);
        let p = self.meter.sensor_params();
        self.meter.set_sensor_params(opendm858_dmm::core::sensor::SensorParams { user_input: input, user_unit, ..p });
        self.meter.set_user_curve(curve);
    }

    /// At start: the sensor in use read through again; the user's type without one in use gives way to a
    /// thermocouple.
    fn restore_user_sensor(&mut self) {
        if self.meter.settings().sensor_type != SensorType::User {
            return;
        }
        if self.usens.using().is_some() {
            self.send_user_curve();
        } else {
            self.meter.set_sensor_type(SensorType::TcK);
        }
    }

    /// The user's sensors are kept beside the settings, whole or not at all.
    pub(crate) fn save_usens(&self) {
        let Some(path) = self.state_file.as_ref().map(|p| p.with_file_name(USENS_FILE)) else { return };
        if let Err(e) = crate::fsio::write_atomic(&path, self.usens.text().as_bytes()) {
            error!("the user's sensors were not saved: {}: {e}", path.display());
        }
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
    /// `sim profile`). The user's setup the core holds stays ([`CoreMeter::user_setup`]).
    pub fn use_simulator(&mut self, profile: Profile) {
        let kept = self.meter.user_setup();
        self.meter = CoreMeter::stepped(profile, self.meter.input());
        self.meter.set_user_setup(kept);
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

    /// The simulated input of the power functions: volts on the V jack, amps through the current jack, DC and AC alike.
    pub fn set_power_input(&mut self, volts: f64, amps: f64) {
        self.set_power_currents(volts, amps, amps);
    }

    /// The same with a DC of `dc` and an AC of `ac` amps RMS in the current: AC power reads the RMS of both.
    pub fn set_power_currents(&mut self, volts: f64, dc: f64, ac: f64) {
        if let Err(e) = self.meter.set_power_input(volts, dc, ac) {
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
        self.measure_readings();
    }

    /// Wi-Fi's signal, in dBm, when it is known (a script's, or the system's).
    pub fn wifi_dbm(&self) -> Option<i32> {
        self.network.wifi_dbm(self.sys.wifi_dbm)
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
        if crate::net::fake_wlan().is_some() || self.network.pinned {
            self.network.wifi_networks =
                if self.network.wlan.is_some() { crate::net::fake_networks() } else { Vec::new() };
            // the network joined is in range too, where its signal puts it
            let joined = &self.network.config.wifi_ssid;
            if self.network.wlan.as_ref().is_some_and(|w| w.up)
                && !joined.is_empty()
                && !self.network.wifi_networks.iter().any(|n| &n.ssid == joined)
            {
                let dbm = self.wifi_dbm();
                let at = self
                    .network
                    .wifi_networks
                    .iter()
                    .position(|n| n.dbm < dbm)
                    .unwrap_or(self.network.wifi_networks.len());
                self.network.wifi_networks.insert(
                    at,
                    crate::net::WifiNet {
                        ssid: joined.clone(),
                        dbm,
                        secured: !self.network.config.wifi_psk.is_empty(),
                    },
                );
            }
            return;
        }
        self.toast = "Looking for networks...".into();
        crate::net::spawn_scan(self.network.tx.clone());
    }

    /// The wire follows the cable from here on (the meter only): between the meter's own socket and a USB Ethernet
    /// adapter's, whichever has the cable in. Each move is an event in the curtain's list (`poll_net`).
    pub fn watch_wire(&self) {
        crate::net::watch_wire(&self.network.config, self.network.tx.clone());
    }

    /// The Wi-Fi stick is followed from here on (the meter only): Wi-Fi joins through it now and whenever it is put in,
    /// and one that keeps dropping off USB - a hub without power of its own - stops Wi-Fi, with a message, rather than
    /// loop (`poll_net`).
    pub fn watch_wifi(&self) {
        crate::net::watch_wifi(self.network.tx.clone());
    }

    /// Picks up what the network worker threads finished (Apply and the scan run off the UI thread -
    /// they take seconds), and keeps the top-bar link lamps fresh while it is here.
    pub fn poll_net(&mut self) {
        while let Ok(ev) = self.network.rx.try_recv() {
            match ev {
                crate::net::NetEvent::Applied(r) => {
                    self.network.busy = false;
                    self.network.refresh();
                    self.toast = match r {
                        Ok(()) => "Network settings applied".into(),
                        Err(e) => e,
                    };
                }
                crate::net::NetEvent::Wire { usb } => {
                    self.network.refresh();
                    let text =
                        if usb { "Network cable: on the USB adapter" } else { "Network cable: on the meter's socket" };
                    self.note(Severity::Info, text, Some(Pane::Network));
                }
                crate::net::NetEvent::WifiStopped => {
                    self.network.refresh();
                    self.note(Severity::Warn, "Wi-Fi stopped: its USB stick kept dropping off", Some(Pane::Network));
                }
                crate::net::NetEvent::Scanned(v) => {
                    self.network.wifi_networks = v;
                    if self.toast.starts_with("Looking for") {
                        self.toast.clear();
                    }
                }
            }
        }
        // the lamps track the cable and the DHCP lease: refresh them every couple of seconds
        if self.network.refresh_at.elapsed() >= std::time::Duration::from_secs(2) && !self.network.pinned {
            self.network.refresh_at = std::time::Instant::now();
            self.network.lan = self.network.config.eth_status();
            self.network.wlan = self.network.config.wlan_status();
        }
        // About > Hardware: its figures are reads of /proc and /sys, once a second is plenty (a simulated meter's are
        // a fixed sample, so a script's pictures are the same on every machine)
        if self.sys_refresh_at.elapsed() >= std::time::Duration::from_secs(1) {
            self.sys_refresh_at = std::time::Instant::now();
            self.sys = if self.clock.is_sim() {
                crate::sysinfo::SysInfo::simulated()
            } else {
                crate::sysinfo::SysInfo::collect(self.soc_thermal.as_ref())
            };
            if !self.clock.is_sim() && !self.network.pinned {
                self.network.wire = crate::net::wire_facts();
                self.network.wifi = crate::net::wifi_facts();
                self.network.host_name =
                    std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_string();
                // (the name given in Settings, here before the boot's own one knew it, or back to the meter's own)
                let want = self.wanted_host_name();
                if self.network.host_name != want && std::fs::write("/proc/sys/kernel/hostname", &want).is_ok() {
                    self.network.host_name = want;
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
            tb.publish(&self.cal.in_force);
            info!("the HY3131 crystal timed against NTP: {:+.3} ppm", ppb as f64 / 1000.0);
        }
    }

    /// How long the meter has been on, as the curtain says it: the system's uptime; on a simulated clock the time
    /// that clock has moved, so a script's pictures say the same in every run.
    pub fn running_text(&self) -> String {
        match self.clock {
            Clock::System => self.sys.uptime(),
            Clock::Sim { elapsed, .. } => {
                crate::sysinfo::SysInfo { uptime_s: elapsed.as_secs(), ..Default::default() }.uptime()
            }
        }
    }

    /// The front end can measure a second function on the same input: the simulated one, unless it is to look as the
    /// meter's.
    pub fn has_second(&self) -> bool {
        self.meter.is_sim() && !self.second_hidden
    }

    /// The view the section shows: the one picked, where it can be - the 2ND's needs a 2ND measurement
    /// ([`App::has_second`]), the energy's a power function, the sensor's SENSOR measuring; else the trend.
    pub fn section_shown(&self) -> Section {
        match self.section {
            Section::Second if !self.has_second() => Section::Trend,
            Section::Energy if !self.meter.settings().function.is_power() => Section::Trend,
            Section::Sensor if self.meter.settings().function != Function::Sensor => Section::Trend,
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
        if self.clock.is_sim() {
            clock::SIM_EPOCH_S
        } else {
            env!("OPENDM858_BUILT").parse().unwrap_or(0)
        }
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
