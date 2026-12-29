// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The on-screen keyboards, one for each kind of value: a number with a unit on a pad of digits and the quantity's
//! units ([`KbKind::Si`]); an address on a pad of digits and points; a date, a time or an offset as digits into their
//! pattern; a name or a password on the letters, a sheet across the screen's foot. Each says what it types into and
//! the values it takes, shows what is typed, and ends with CANCEL and OK; the first key replaces what stood there
//! (shown dim until then), and OK refuses a value the field cannot hold, saying why, and stays open. `ui/pages.slint`
//! draws them; [`Keyboard::layout`] places them.

use crate::app::{Action, App};
use opendm858_dmm::core::math;
use opendm858_dmm::core::ranges::limit_to;
use opendm858_render::Rect;

/// What the keyboard types into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KbTarget {
    Ip,
    Mask,
    Gw,
    Dns,
    /// The continuity threshold, 0 to 1 kilohm.
    ContThreshold,
    /// dB's reference, a power in dBm.
    DbRef,
    /// The thermistor's R25 and B.
    NtcR25,
    NtcBeta,
    /// The RTD's resistance at 0 C.
    RtdR0,
    /// A thermocouple's fixed reference junction, in C.
    JunctionC,
    /// The 1N4148's temperature now, for its line's point; its slope.
    DiodeCal,
    DiodeSlope,
    /// The reference resistance of dBm and dB.
    DbmOhm,
    /// The limit test's low and high limit, in the function's unit.
    LimitLo,
    LimitHi,
    /// How long a verdict of the limit test holds before it sounds, 0.1 to 10 s.
    LimitSteady,
    /// A Wi-Fi network's name (typed when it is not in range), and its password (WPA-PSK passphrase).
    WifiSsid,
    /// A new name for a file or a folder of the USB stick (Files: RENAME).
    FileName,
    /// The meter's name on the network (DHCP, `<name>.local`, what VISA tools list): blank for its own,
    /// `DM858-<serial>`.
    HostName,
    WifiPsk,
    /// The date, `2026-01-15`.
    Date,
    /// The time of day, `14:05`.
    Time,
    /// The meter's offset from UTC, `+02:00`.
    UtcOffset,
    /// Calibration > Frequency: the crystal's error as the user measured it, ppm.
    CalCrystal,
    /// The measurement popup's boxes: a new value's nominal, the reference's exact value, its uncertainty (% of the
    /// value, the floor), a typed count.
    PopValue,
    PopRef,
    PopPct,
    PopFloor,
    PopCount,
    /// A user's sensor's name and unit (its page), and a point's input and output (its popup).
    UsName(u32),
    UsUnit(u32),
    UsIn,
    UsOut,
}

impl KbTarget {
    /// What the keyboard says it types into.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ip => "Address",
            Self::Mask => "Subnet mask",
            Self::Gw => "Gateway",
            Self::Dns => "DNS server",
            Self::ContThreshold => "Beeps below",
            Self::DbRef => "dB reference",
            Self::NtcR25 => "R25",
            Self::NtcBeta => "B constant",
            Self::RtdR0 => "R0",
            Self::JunctionC => "Fixed junction",
            Self::DiodeCal => "Its temperature now",
            Self::DiodeSlope => "Slope",
            Self::DbmOhm => "Reference resistance",
            Self::LimitLo => "Low limit",
            Self::LimitHi => "High limit",
            Self::LimitSteady => "Steady for",
            Self::WifiSsid => "Network name",
            Self::WifiPsk => "Wi-Fi password",
            Self::FileName => "New name",
            Self::HostName => "Name on the network",
            Self::Date => "Date",
            Self::Time => "Time",
            Self::UtcOffset => "Offset from UTC",
            Self::CalCrystal => "The crystal\u{2019}s error, ppm (+ when fast)",
            Self::PopValue => "Value",
            Self::PopRef => "Reference\u{2019}s exact value",
            Self::PopPct => "Its uncertainty, % of the value",
            Self::PopFloor => "Its uncertainty, the floor",
            Self::PopCount => "Count",
            Self::UsName(_) => "Sensor name",
            Self::UsUnit(_) => "Unit",
            Self::UsIn => "Input",
            Self::UsOut => "Output",
        }
    }
}

/// How a value is typed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KbKind {
    /// A number in one of `units` (largest first, each with its factor to the plain unit), from `min` to `max` in the
    /// plain unit; with a sign key where it may be negative.
    Si { units: &'static [(&'static str, f64)], min: f64, max: f64, negative: bool },
    /// Digits and points: an IPv4 address.
    Number,
    /// Digits into `pattern` (`_` a digit); with a sign key before them where `sign`.
    Mask { pattern: &'static str, sign: bool },
    /// The letters: a network's name (1 to 32 characters), its password (none, or 8 to 63), a file's new name.
    Text { password: bool },
}

/// A user's sensor's value, a point's output or a limit: any number, in the sensor's own unit.
const ANY_NUMBER: KbKind = KbKind::Si { units: PLAIN_UNITS, min: -1e9, max: 1e9, negative: true };

/// The letters' pages: the letters and the digits, and the symbols a password may carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KbPage {
    Letters,
    Symbols,
}

/// A key of the keyboard on the screen: where it is, what it shows, what a script presses it by, what a tap runs;
/// lit (the unit picked, SHIFT on, OK), and its text's size.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub rect: Rect,
    pub text: String,
    pub label: String,
    pub action: Action,
    pub on: bool,
    pub size: f32,
}

/// Where the keyboard is: its panel, the box that shows what is typed, and its keys.
#[derive(Clone, Debug, PartialEq)]
pub struct KbLayout {
    pub panel: Rect,
    pub display: Rect,
    pub keys: Vec<Key>,
}

/// A keyboard on screen: what it types into and how; what is typed and what stood there; the unit and the sign
/// picked; why OK was refused; the letters' state.
#[derive(Clone, Debug)]
pub struct Keyboard {
    pub target: KbTarget,
    pub kind: KbKind,
    /// What is typed: a number's digits and point, a pattern's digits, the characters of a text.
    pub buf: String,
    /// What stood there, as it is typed: shown dim, and taken as it is, until the first key replaces it.
    pub was: String,
    pub fresh: bool,
    /// The unit picked: an index into the kind's units.
    pub unit: usize,
    pub negative: bool,
    /// The sign's key was touched: a new number keeps the sign it set.
    pub signed: bool,
    pub error: String,
    pub shift: bool,
    pub page: KbPage,
    /// What it says it types into: the target's name, or more (`Output, bar`); a unit of the user's after the number
    /// (none of the kind's); what the line under the box says in place of the span.
    pub title: String,
    pub unit_word: Option<String>,
    pub hint_over: Option<String>,
}

/// What a keyboard's OK gives the field: a number in the plain unit, or text.
#[derive(Clone, Debug, PartialEq)]
pub enum KbValue {
    Number(f64),
    Text(String),
}

/// The keys of the pads: a function key's width of the screen's grid, and a pad's key height.
/// A number pad's keys, 100 x 72 px, and its parts: the title row 24 px, the box that shows what is typed 64 px, CANCEL
/// and OK 52 px. It stands on the screen's centre, wherever it opens from.
const KEY_W: f32 = 100.0;
const KEY_H: i32 = 72;
const HEAD_H: i32 = 24;
const DISPLAY_H: i32 = 64;
const ACTION_H: i32 = 52;
/// The screen the pad is centred on.
const SCREEN: Rect = Rect::new(0, 0, 1024, 600);
const GAP: i32 = 8;
const PAD: i32 = 16;
const ROW: i32 = 44;

impl Keyboard {
    /// The keyboard for `target`, with what `app` has in it now.
    pub fn open(target: KbTarget, app: &App) -> Self {
        let kind = Self::kind_of(target, app);
        let mut kb = Self {
            target,
            kind,
            buf: String::new(),
            was: String::new(),
            fresh: false,
            unit: 0,
            negative: false,
            signed: false,
            error: String::new(),
            shift: false,
            page: KbPage::Letters,
            title: target.name().to_string(),
            unit_word: None,
            hint_over: None,
        };
        let clock = |text: String| text.chars().filter(char::is_ascii_digit).collect::<String>();
        let was = match target {
            KbTarget::ContThreshold => return kb.with_number(app.meter.continuity()),
            KbTarget::DbRef => return kb.with_number(app.meter.db_ref()),
            KbTarget::NtcR25 => return kb.with_number(app.meter.sensor_params().ntc_r25),
            KbTarget::NtcBeta => return kb.with_number(app.meter.sensor_params().ntc_beta),
            KbTarget::RtdR0 => return kb.with_number(app.meter.sensor_params().rtd_r0),
            KbTarget::JunctionC => return kb.with_number(app.meter.sensor_params().junction_c),
            KbTarget::DiodeSlope => return kb.with_number(app.meter.sensor_params().diode.slope),
            // the temperature it reads now, to set right
            KbTarget::DiodeCal => {
                let now = app.meter.reading().map(|r| r.value).filter(|v| v.is_finite());
                return now.map_or(kb.clone(), |t| kb.with_number(t));
            }
            KbTarget::DbmOhm => return kb.with_number(app.meter.dbm_ohm()),
            // (a value not set yet: an empty box)
            KbTarget::CalCrystal => {
                return app.cal.user.crystal.map_or(kb.clone(), |c| kb.with_number(c.0 as f64 / 1000.0))
            }
            // the popup's fields as they stand (one not given yet: an empty box)
            KbTarget::PopValue | KbTarget::PopRef | KbTarget::PopPct | KbTarget::PopFloor | KbTarget::PopCount => {
                let Some(p) = app.cal.pop.as_ref() else { return kb.clone() };
                let now = match target {
                    KbTarget::PopValue => Some(app.cal.nominal(p.value)),
                    KbTarget::PopRef => Some(p.reference),
                    KbTarget::PopPct => p.pct,
                    KbTarget::PopFloor => p.floor,
                    _ => p.count.map(f64::round),
                };
                return now.filter(|v| v.is_finite()).map_or(kb.clone(), |v| kb.with_number(v));
            }
            // a user's sensor's fields: its name and unit as they are; the popup's input and output as they stand,
            // named with the function and the unit
            KbTarget::UsName(id) => app.usens.get(id).map(|s| s.name.clone()).unwrap_or_default(),
            KbTarget::UsUnit(id) => app.usens.get(id).map(|s| s.unit.clone()).unwrap_or_default(),
            KbTarget::UsIn | KbTarget::UsOut => {
                let Some((s, p)) = app.us_pop.as_ref().and_then(|p| Some((app.usens.get(p.id)?, p))) else {
                    return kb.clone();
                };
                if target == KbTarget::UsIn {
                    kb.title = format!("Input, {}", crate::app::usens::input_words(s.input));
                    return p.x.map_or(kb.clone(), |x| kb.with_number(x));
                }
                kb.title = format!("Output, {}", s.unit);
                kb.unit_word = Some(s.unit.clone());
                kb.hint_over = Some(format!("in {}", s.unit));
                return p.y.map_or(kb.clone(), |y| kb.with_number(y));
            }
            KbTarget::LimitLo | KbTarget::LimitHi => {
                if let Some(s) = app.user_reading() {
                    kb.unit_word = Some(s.unit.clone());
                    kb.hint_over = Some(format!("in {}", s.unit));
                }
                let l = app.meter.limits();
                return kb.with_number(if target == KbTarget::LimitLo { l.lo } else { l.hi });
            }
            KbTarget::LimitSteady => return kb.with_number(f64::from(app.limit.sound.steady_ms) / 1000.0),
            KbTarget::Ip => app.network.config.ip.clone(),
            KbTarget::Mask => app.network.config.mask.clone(),
            KbTarget::Gw => app.network.config.gw.clone(),
            KbTarget::Dns => app.network.config.dns.clone(),
            KbTarget::WifiSsid => String::new(),
            KbTarget::HostName => app.network.host_name_set.clone(),
            // (what it is called now, to change)
            KbTarget::FileName => app
                .files_target()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_default(),
            KbTarget::WifiPsk => app.network.config.wifi_psk.clone(),
            // a clock that lost its time offers no 1970: nothing then
            KbTarget::Date if app.clock_is_set() => clock(app.local().date()),
            KbTarget::Time if app.clock_is_set() => clock(app.local().hour_minute()),
            KbTarget::Date | KbTarget::Time => String::new(),
            KbTarget::UtcOffset => {
                kb.negative = app.utc_offset_min < 0;
                clock(crate::app::offset_text(app.utc_offset_min))
            }
        };
        kb.fresh = !was.is_empty();
        kb.was = was;
        kb
    }

    /// A number keyboard on `v`: its number in the unit that writes it ([`si_unit`]), and that unit picked.
    fn with_number(mut self, v: f64) -> Self {
        if let KbKind::Si { units, .. } = self.kind {
            let (unit, factor) = si_unit(v, units);
            self.unit = units.iter().position(|u| u.0 == unit).unwrap_or(0);
            self.was = si_number(v.abs() / factor);
            self.negative = v < 0.0;
            self.fresh = true;
        }
        self
    }

    /// How `target` is typed: a limit in the unit of the reading it judges, to a fifth past the largest one (below zero
    /// only where a reading can be).
    pub fn kind_of(target: KbTarget, app: &App) -> KbKind {
        use opendm858_dmm::Function;
        use opendm858_hal::dm858::sensor::SensorType;
        match target {
            KbTarget::ContThreshold => KbKind::Si { units: THRESHOLD_UNITS, min: 0.0, max: 1000.0, negative: false },
            KbTarget::LimitSteady => {
                let (lo, hi) = crate::app::limit_sound::STEADY_RANGE_MS;
                KbKind::Si {
                    units: SECOND_UNITS,
                    min: f64::from(lo) / 1000.0,
                    max: f64::from(hi) / 1000.0,
                    negative: false,
                }
            }
            KbTarget::DbRef => {
                KbKind::Si { units: DBM_UNITS, min: math::DB_REF_MIN, max: math::DB_REF_MAX, negative: true }
            }
            KbTarget::NtcR25 => KbKind::Si { units: OHM_UNITS, min: 100.0, max: 1e6, negative: false },
            KbTarget::NtcBeta => KbKind::Si { units: KELVIN_UNITS, min: 1000.0, max: 10_000.0, negative: false },
            // (SCPI's span for R0: a Pt100, Pt500 and Pt1000 and between)
            KbTarget::RtdR0 => KbKind::Si { units: OHM_UNITS, min: 49.0, max: 2100.0, negative: false },
            KbTarget::JunctionC => {
                use opendm858_dmm::core::sensor::JUNCTION_SPAN_C;
                KbKind::Si { units: CELSIUS_UNITS, min: JUNCTION_SPAN_C.0, max: JUNCTION_SPAN_C.1, negative: true }
            }
            KbTarget::DiodeCal => KbKind::Si { units: CELSIUS_UNITS, min: -55.0, max: 150.0, negative: true },
            KbTarget::DiodeSlope => KbKind::Si { units: SLOPE_UNITS, min: -0.01, max: -0.0001, negative: true },
            KbTarget::DbmOhm => {
                KbKind::Si { units: OHM_UNITS, min: math::DBM_OHM_MIN, max: math::DBM_OHM_MAX, negative: false }
            }
            KbTarget::PopPct => KbKind::Si { units: PERCENT_UNITS, min: 0.0, max: 1.0, negative: false },
            // (a crystal some tens of ppm off at most: the calibration's sanity bound)
            KbTarget::CalCrystal => KbKind::Si { units: PPM_UNITS, min: -99.0, max: 99.0, negative: true },
            // a floor up to a tenth of the range's full scale
            KbTarget::PopFloor => {
                let at = app.cal.pop.as_ref().map(|p| p.value.at);
                let (f, fs) = at.map_or((Function::Dcv, 1.0), |a| (a.function, a.file_fs()));
                KbKind::Si { units: units_of(f.unit()), min: 0.0, max: 0.1 * fs, negative: false }
            }
            KbTarget::PopCount => {
                KbKind::Si { units: COUNT_UNITS, min: -8_388_608.0, max: 8_388_607.0, negative: true }
            }
            // a value or a reference on its range: to half as much again past its full scale, below zero where the
            // range reads both ways
            KbTarget::PopValue | KbTarget::PopRef => {
                let at = app.cal.pop.as_ref().map(|p| p.value.at);
                let (f, fs, two) = at.map_or((Function::Dcv, 1.0, true), |a| (a.function, a.end(), a.two_way()));
                let max = super::app::calibration::MOST * fs;
                KbKind::Si { units: units_of(f.unit()), min: if two { -max } else { 0.0 }, max, negative: two }
            }
            KbTarget::LimitLo | KbTarget::LimitHi => {
                let units = limit_units(app);
                // decibels: any level in dBm less any reference
                if units == DB_UNITS || units == DBM_UNITS {
                    let max = math::DB_REF_MAX - math::DB_REF_MIN;
                    return KbKind::Si { units, min: -max, max, negative: true };
                }
                let s = app.meter.settings();
                let (min, max) = match s.function {
                    // a user's sensor's: any number; a temperature: from absolute zero to a fifth past the hottest
                    // thermocouple's top, in the unit shown
                    Function::Sensor if s.sensor_type == SensorType::User => return ANY_NUMBER,
                    Function::Sensor => (s.temp_unit.from_celsius(-273.15), s.temp_unit.from_celsius(1.2 * 1820.0)),
                    f @ (Function::Dcv | Function::Dci | Function::DcPower) => (-limit_to(f), limit_to(f)),
                    f => (0.0, limit_to(f)),
                };
                // (REL's difference goes either way)
                let min = if app.meter.rel() { -max } else { min };
                KbKind::Si { units, min, max, negative: min < 0.0 }
            }
            KbTarget::Ip | KbTarget::Mask | KbTarget::Gw | KbTarget::Dns => KbKind::Number,
            KbTarget::Date => KbKind::Mask { pattern: "____-__-__", sign: false },
            KbTarget::Time => KbKind::Mask { pattern: "__:__", sign: false },
            KbTarget::UtcOffset => KbKind::Mask { pattern: "__:__", sign: true },
            KbTarget::WifiSsid | KbTarget::FileName | KbTarget::HostName => KbKind::Text { password: false },
            KbTarget::UsName(_) | KbTarget::UsUnit(_) => KbKind::Text { password: false },
            // a point's input on its function: to a fifth past its top range, below zero for DC; its output any number
            KbTarget::UsIn => {
                let f = app.us_pop.as_ref().and_then(|p| app.usens.get(p.id)).map_or(Function::Dcv, |s| s.input);
                let (negative, max) = (matches!(f, Function::Dcv | Function::Dci), limit_to(f));
                KbKind::Si { units: units_of(f.unit()), min: if negative { -max } else { 0.0 }, max, negative }
            }
            KbTarget::UsOut => ANY_NUMBER,
            KbTarget::WifiPsk => KbKind::Text { password: true },
        }
    }

    /// What the keyboard says the field takes.
    pub fn hint(&self) -> String {
        if let Some(h) = &self.hint_over {
            return h.clone();
        }
        match (self.kind, self.target) {
            (_, KbTarget::UsName(_)) => {
                format!("up to {} characters; not one another sensor has", crate::app::usens::NAME_MAX)
            }
            (_, KbTarget::UsUnit(_)) => format!("up to {} characters: bar, %RH, kg", crate::app::usens::UNIT_MAX),
            (KbKind::Si { units, min, max, .. }, _) => format!("{} to {}", si_text(min, units), si_text(max, units)),
            (KbKind::Number, _) => "four numbers from 0 to 255".into(),
            (_, KbTarget::Date) => "year, month, day".into(),
            (_, KbTarget::Time) => "hours and minutes, 24-hour clock".into(),
            (_, KbTarget::UtcOffset) => "hours and minutes ahead of UTC (+) or behind it (-)".into(),
            (KbKind::Text { password: true }, _) => "8 to 63 characters; none for an open network".into(),
            (_, KbTarget::HostName) => "letters, digits and -, up to 63; none for its own".into(),
            _ => "up to 32 characters".into(),
        }
    }

    /// The most characters it types: a pattern's digits, an address's, a number's, a text's.
    fn room(&self) -> usize {
        match self.kind {
            KbKind::Mask { pattern, .. } => pattern.chars().filter(|c| *c == '_').count(),
            KbKind::Number => 15,
            KbKind::Si { .. } => 12,
            KbKind::Text { password: true } => 63,
            KbKind::Text { password: false } if self.target == KbTarget::HostName => 63,
            KbKind::Text { password: false } if matches!(self.target, KbTarget::UsName(_)) => {
                crate::app::usens::NAME_MAX
            }
            KbKind::Text { password: false } if matches!(self.target, KbTarget::UsUnit(_)) => {
                crate::app::usens::UNIT_MAX
            }
            KbKind::Text { password: false } => 32,
        }
    }

    /// What is typed, as the field would take it: what stood there while nothing is typed.
    fn typed(&self) -> &str {
        if self.fresh {
            &self.was
        } else {
            &self.buf
        }
    }

    /// The first key of a new value: what stood there goes (a new number drops the old one's sign, unless the sign's
    /// key set one), and so does a refusal's reason.
    fn start(&mut self) {
        if self.fresh {
            self.buf.clear();
            self.fresh = false;
            if matches!(self.kind, KbKind::Si { .. }) && !self.signed {
                self.negative = false;
            }
        }
        self.error.clear();
    }

    /// A character typed: a digit, a point, a sign, a letter. A pattern takes its digits, and a separator there
    /// finishes the part being typed (`5:30` is `05:30`). What the kind has no use for is not typed.
    pub fn input(&mut self, c: char) {
        let room = self.room();
        match self.kind {
            KbKind::Si { negative, .. } => match c {
                '0'..='9' => {
                    self.start();
                    if self.buf.len() < room {
                        self.buf.push(c);
                    }
                }
                '.' | ',' => self.point(),
                '-' | '+' if negative => {
                    self.negative = c == '-';
                    self.signed = true;
                    self.error.clear();
                }
                _ => {}
            },
            KbKind::Number => {
                if c.is_ascii_digit() || c == '.' {
                    self.start();
                    if self.buf.len() < room {
                        self.buf.push(c);
                    }
                }
            }
            KbKind::Mask { pattern, sign } => match c {
                '0'..='9' => {
                    self.start();
                    if self.buf.len() < room {
                        self.buf.push(c);
                    }
                }
                '-' | '+' if sign && (self.fresh || self.buf.is_empty()) => {
                    self.start();
                    self.negative = c == '-';
                    self.signed = true;
                }
                ':' | '-' | '/' | '.' => {
                    self.start();
                    // the part being typed: its digits so far, and how many it has in the pattern
                    let parts: Vec<usize> =
                        pattern.split(|c: char| c != '_').filter(|p| !p.is_empty()).map(str::len).collect();
                    let mut before = 0;
                    for len in parts {
                        let typed = self.buf.len() - before.min(self.buf.len());
                        if self.buf.len() <= before + len {
                            if typed > 0 && typed < len {
                                let at = before;
                                for _ in typed..len {
                                    self.buf.insert(at, '0');
                                }
                            }
                            break;
                        }
                        before += len;
                    }
                }
                _ => {}
            },
            KbKind::Text { .. } => {
                if !c.is_control() {
                    self.start();
                    if self.buf.chars().count() < room {
                        self.buf.push(c);
                    }
                    if c.is_alphabetic() {
                        self.shift = false;
                    }
                }
            }
        }
    }

    /// The point key: a number's one point (a `0` before it when it comes first); an address's points.
    pub fn point(&mut self) {
        self.start();
        match self.kind {
            KbKind::Number => {
                if self.buf.len() < self.room() {
                    self.buf.push('.');
                }
            }
            KbKind::Si { .. } if !self.buf.contains('.') => {
                if self.buf.is_empty() {
                    self.buf.push('0');
                }
                self.buf.push('.');
            }
            _ => {}
        }
    }

    /// The backspace: the last character; what stood there, all of it.
    pub fn delete(&mut self) {
        if self.fresh {
            self.start();
        } else {
            self.buf.pop();
        }
        self.error.clear();
    }

    /// The sign key: the other sign.
    pub fn flip_sign(&mut self) {
        self.negative = !self.negative;
        self.signed = true;
        self.error.clear();
    }

    /// A unit's key: the unit picked, the number kept (what stood there becomes what is typed).
    pub fn pick_unit(&mut self, unit: u8) {
        if let KbKind::Si { units, .. } = self.kind {
            if usize::from(unit) < units.len() {
                if self.fresh {
                    self.buf = self.was.clone();
                    self.fresh = false;
                }
                self.unit = usize::from(unit);
                self.error.clear();
            }
        }
    }

    /// The pattern with what is typed in it: the part typed, and the rest still to type (its `_` for the digits).
    pub fn filled(&self) -> (String, String) {
        let KbKind::Mask { pattern, sign } = self.kind else { return (self.typed().to_string(), String::new()) };
        let digits: Vec<char> = self.typed().chars().collect();
        let (mut done, mut rest) = (String::new(), String::new());
        if sign {
            done.push(if self.negative { '-' } else { '+' });
        }
        let mut i = 0;
        for c in pattern.chars() {
            let filled = i < digits.len();
            let target = if filled { &mut done } else { &mut rest };
            if c == '_' {
                target.push(if filled { digits[i] } else { '_' });
                i += 1;
            } else {
                // a separator belongs to what is typed once a digit after it is
                if i < digits.len() {
                    done.push(c)
                } else {
                    rest.push(c)
                }
            }
        }
        (done, rest)
    }

    /// What OK gives the field, or why it cannot: a number in the field's range, an address, a whole date, time or
    /// offset that is one, a name or a password of a length a network takes.
    pub fn check(&self) -> Result<KbValue, String> {
        let t = self.typed();
        match self.kind {
            KbKind::Si { units, min, max, .. } => {
                let factor = units.get(self.unit).map_or(1.0, |u| u.1);
                let v = t.parse::<f64>().map(|x| if self.negative { -x } else { x } * factor).unwrap_or(f64::NAN);
                if !v.is_finite() {
                    Err("type a number".into())
                } else if v < min - max.abs() * 1e-12 {
                    Err(format!("at least {}", si_text(min, units)))
                } else if v > max + max.abs() * 1e-12 {
                    Err(format!("at most {}", si_text(max, units)))
                } else {
                    Ok(KbValue::Number(v))
                }
            }
            KbKind::Number if !valid_ipv4(t) => Err(self.hint()),
            KbKind::Number if self.target == KbTarget::Mask && !valid_mask(t) => {
                Err("no such mask: 255.255.255.0 is the usual one".into())
            }
            KbKind::Number => Ok(KbValue::Text(t.to_string())),
            KbKind::Mask { .. } => {
                if t.len() < self.room() {
                    return Err(self.hint());
                }
                let text = self.filled().0;
                let ok = match self.target {
                    KbTarget::Date => crate::app::parse_date(&text).is_some(),
                    KbTarget::Time => crate::app::parse_time(&text).is_some(),
                    _ => crate::app::parse_offset(&text).is_some(),
                };
                let what = match self.target {
                    KbTarget::Date => "date",
                    KbTarget::Time => "time",
                    _ => "offset",
                };
                if ok {
                    Ok(KbValue::Text(text))
                } else {
                    Err(format!("no such {what}"))
                }
            }
            // (a host name: blank gives the meter its own back)
            KbKind::Text { .. } if self.target == KbTarget::HostName => {
                if t.is_empty() || crate::app::valid_host_name(t) {
                    Ok(KbValue::Text(t.to_string()))
                } else {
                    Err(self.hint())
                }
            }
            KbKind::Text { password } => {
                let n = t.chars().count();
                if (password && (n == 0 || (8..=63).contains(&n))) || (!password && (1..=32).contains(&n)) {
                    Ok(KbValue::Text(t.to_string()))
                } else {
                    Err(self.hint())
                }
            }
        }
    }

    /// The keyboard on the screen: a pad on the screen's centre for a number, an address, a date, a time or an
    /// offset - a title row, the box that shows what is typed, three columns of digits (the last row with the sign and
    /// the point where they are typed) and a column of units beside them, CANCEL and OK across its foot; the letters a
    /// sheet across the screen's foot - the line typed into, four rows of ten, and SHIFT, the symbols, the space,
    /// CANCEL and OK.
    pub fn layout(&self) -> KbLayout {
        if let KbKind::Text { .. } = self.kind {
            return self.sheet();
        }
        let units: &[(&str, f64)] = match self.kind {
            KbKind::Si { units, .. } if units.len() > 1 => units,
            _ => &[],
        };
        let kw = KEY_W;
        let w = 3.0 * kw + 2.0 * GAP as f32 + if units.is_empty() { 0.0 } else { 2.0 * GAP as f32 + kw };
        let pw = (w + 2.0 * PAD as f32).round() as i32;
        let ph = PAD + HEAD_H + GAP + DISPLAY_H + 12 + 4 * KEY_H + 3 * GAP + 12 + ACTION_H + PAD;
        let panel = Rect::new(SCREEN.x + (SCREEN.w - pw) / 2, SCREEN.y + (SCREEN.h - ph) / 2, pw, ph);
        let ox = (panel.x + PAD) as f32;
        let display = Rect::new(panel.x + PAD, panel.y + PAD + HEAD_H + GAP, pw - 2 * PAD, DISPLAY_H);
        let oy = display.y + DISPLAY_H + 12;
        let key = |c: usize, r: i32| {
            let x = (ox + c as f32 * (kw + GAP as f32)).round() as i32;
            let x1 = (ox + c as f32 * (kw + GAP as f32) + kw).round() as i32;
            Rect::new(x, oy + r * (KEY_H + GAP), x1 - x, KEY_H)
        };
        let mut keys = Vec::new();
        let mut push = |rect: Rect, text: &str, label: &str, action: Action, on: bool, size: f32| {
            keys.push(Key { rect, text: text.into(), label: label.into(), action, on, size });
        };
        for (r, row) in [['1', '2', '3'], ['4', '5', '6'], ['7', '8', '9']].iter().enumerate() {
            for (c, d) in row.iter().enumerate() {
                push(key(c, r as i32), &d.to_string(), &d.to_string(), Action::KbInput(*d), false, 28.0);
            }
        }
        let signed = matches!(self.kind, KbKind::Si { negative: true, .. } | KbKind::Mask { sign: true, .. });
        if signed {
            push(key(0, 3), "\u{b1}", "Sign", Action::KbSign, false, 28.0);
        }
        push(key(1, 3), "0", "0", Action::KbInput('0'), false, 28.0);
        if matches!(self.kind, KbKind::Si { .. } | KbKind::Number) {
            push(key(2, 3), ".", "Point", Action::KbPoint, false, 28.0);
        }
        for (i, (unit, _)) in units.iter().enumerate() {
            let x = (ox + 3.0 * (kw + GAP as f32) + GAP as f32).round() as i32;
            let x1 = (ox + 3.0 * (kw + GAP as f32) + GAP as f32 + kw).round() as i32;
            push(
                Rect::new(x, oy + i as i32 * (KEY_H + GAP), x1 - x, KEY_H),
                unit,
                unit,
                Action::KbUnit(i as u8),
                i == self.unit,
                20.0,
            );
        }
        let foot = oy + 4 * KEY_H + 3 * GAP + 12;
        let half = (display.w - GAP) / 2;
        push(Rect::new(display.x, foot, half, ACTION_H), "CANCEL", "Cancel", Action::KbCancel, false, 16.0);
        push(Rect::new(display.x + display.w - half, foot, half, ACTION_H), "OK", "OK", Action::KbOk, true, 16.0);
        push(
            Rect::new(display.x + display.w - 2 - 56, display.y + 6, 56, DISPLAY_H - 12),
            "",
            "Delete",
            Action::KbDel,
            false,
            16.0,
        );
        KbLayout { panel, display, keys }
    }

    /// The letters' sheet across the screen's foot.
    fn sheet(&self) -> KbLayout {
        let panel = Rect::new(4, 600 - 4 - 336, 1016, 336);
        let display = Rect::new(panel.x + PAD, panel.y + PAD, panel.w - 2 * PAD, ROW);
        let mut keys = Vec::new();
        let kw = (display.w - 9 * GAP) as f32 / 10.0;
        let y0 = display.y + ROW + GAP;
        let rows: [&str; 4] = match self.page {
            KbPage::Letters => ["1234567890", "qwertyuiop", "asdfghjkl.", "zxcvbnm@-_"],
            KbPage::Symbols => ["1234567890", "!#$%^&*()+", "=[]{}\\|:;\"", "'<>,?/`~"],
        };
        for (r, row) in rows.iter().enumerate() {
            for (c, ch) in row.chars().enumerate() {
                let ch = if self.shift && self.page == KbPage::Letters { ch.to_ascii_uppercase() } else { ch };
                let x = (display.x as f32 + c as f32 * (kw + GAP as f32)).round() as i32;
                let x1 = (display.x as f32 + c as f32 * (kw + GAP as f32) + kw).round() as i32;
                keys.push(Key {
                    rect: Rect::new(x, y0 + r as i32 * (ROW + GAP), x1 - x, ROW),
                    text: ch.to_string(),
                    label: ch.to_string(),
                    action: Action::KbInput(ch),
                    on: false,
                    size: 18.0,
                });
            }
        }
        // the last row: SHIFT, the other page, the space, CANCEL, OK - the space three of them wide
        let unit = (display.w - 4 * GAP) as f32 / 7.0;
        let symbols = self.page == KbPage::Symbols;
        let last: [(&str, &str, Action, bool, f32); 5] = [
            ("SHIFT", "Shift", Action::KbShift, self.shift, 1.0),
            (
                if symbols { "ABC" } else { "#+=" },
                if symbols { "Letters" } else { "Symbols" },
                Action::KbPage(if symbols { KbPage::Letters } else { KbPage::Symbols }),
                false,
                1.0,
            ),
            ("space", "Space", Action::KbInput(' '), false, 3.0),
            ("CANCEL", "Cancel", Action::KbCancel, false, 1.0),
            ("OK", "OK", Action::KbOk, true, 1.0),
        ];
        let mut x = display.x as f32;
        for (text, label, action, on, span) in last {
            let w = span * unit + (span - 1.0) * GAP as f32;
            keys.push(Key {
                rect: Rect::new(x.round() as i32, y0 + 4 * (ROW + GAP), (x + w).round() as i32 - x.round() as i32, ROW),
                text: text.into(),
                label: label.into(),
                action,
                on,
                size: 14.0,
            });
            x += w + GAP as f32;
        }
        keys.push(Key {
            rect: Rect::new(display.x + display.w - 44, display.y + 2, 44, 40),
            text: String::new(),
            label: "Delete".into(),
            action: Action::KbDel,
            on: false,
            size: 14.0,
        });
        KbLayout { panel, display, keys }
    }
}

/// The units a value of `unit` is typed in, largest first, each with its factor to the plain unit. A temperature has
/// no prefixes; a value without a unit is typed as a plain number.
pub fn units_of(unit: opendm858_dmm::Unit) -> &'static [(&'static str, f64)] {
    use opendm858_dmm::Unit;
    match unit {
        Unit::Volt => &[("V", 1.0), ("mV", 1e-3), ("\u{b5}V", 1e-6)],
        Unit::Amp => &[("A", 1.0), ("mA", 1e-3), ("\u{b5}A", 1e-6)],
        Unit::Ohm => &[("M\u{3a9}", 1e6), ("k\u{3a9}", 1e3), ("\u{3a9}", 1.0), ("m\u{3a9}", 1e-3)],
        Unit::Farad => &[("mF", 1e-3), ("\u{b5}F", 1e-6), ("nF", 1e-9), ("pF", 1e-12)],
        Unit::Hertz => &[("MHz", 1e6), ("kHz", 1e3), ("Hz", 1.0)],
        Unit::Second => &[("s", 1.0), ("ms", 1e-3), ("\u{b5}s", 1e-6)],
        Unit::DegreeCelsius => &[("\u{b0}C", 1.0)],
        Unit::DegreeFahrenheit => &[("\u{b0}F", 1.0)],
        Unit::Kelvin => &[("K", 1.0)],
        Unit::Watt => &[("W", 1.0), ("mW", 1e-3), ("\u{b5}W", 1e-6)],
        Unit::None => &[("", 1.0)],
    }
}

/// The units a limit is typed and shown in: those of the reading it judges, decibels while dB is on.
pub fn limit_units(app: &App) -> &'static [(&'static str, f64)] {
    use opendm858_dmm::Calculation;
    match app.meter.calculation() {
        Calculation::Db => DB_UNITS,
        Calculation::Dbm => DBM_UNITS,
        _ => units_of(app.meter.settings().unit()),
    }
}

/// The continuity threshold's units: it is at most a kilohm.
pub const THRESHOLD_UNITS: &[(&str, f64)] = &[("k\u{3a9}", 1e3), ("\u{3a9}", 1.0), ("m\u{3a9}", 1e-3)];
/// A reference's uncertainty, in % of its value.
pub const PERCENT_UNITS: &[(&str, f64)] = &[("%", 1.0)];
/// A crystal's error.
pub const PPM_UNITS: &[(&str, f64)] = &[("ppm", 1.0)];
/// A level against dB's reference.
pub const DB_UNITS: &[(&str, f64)] = &[("dB", 1.0)];
/// A power, as dB's reference.
pub const DBM_UNITS: &[(&str, f64)] = &[("dBm", 1.0)];
/// dBm's reference resistance, a thermistor's R25.
pub const OHM_UNITS: &[(&str, f64)] = &[("k\u{3a9}", 1e3), ("\u{3a9}", 1.0)];
/// A thermistor's B constant.
pub const KELVIN_UNITS: &[(&str, f64)] = &[("K", 1.0)];
/// A temperature.
pub const CELSIUS_UNITS: &[(&str, f64)] = &[("\u{b0}C", 1.0)];
/// A diode's slope, typed in millivolts per kelvin.
pub const SLOPE_UNITS: &[(&str, f64)] = &[("mV/K", 1e-3)];
/// A number in a unit of the user's own (a user's sensor's output): no unit key, the unit written after it.
pub const PLAIN_UNITS: &[(&str, f64)] = &[("", 1.0)];
/// A converter's count, as a calibration file holds it.
pub const COUNT_UNITS: &[(&str, f64)] = &[("counts", 1.0)];
/// A time: the limit test's steady time.
pub const SECOND_UNITS: &[(&str, f64)] = &[("s", 1.0), ("ms", 1e-3)];

/// A number to six significant digits, without the zeros that end it (and without a point after it).
pub fn si_number(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return "0".into();
    }
    let dec = (5 - x.abs().log10().floor() as i32).clamp(0, 12) as usize;
    let mut s = format!("{x:.dec$}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        "0".into()
    } else {
        s
    }
}

/// The unit of `units` a value is written in: the largest that keeps its number at 1 or more (zero in the plain
/// unit, or the first there is), and the smallest for one too small for any.
pub fn si_unit(v: f64, units: &[(&'static str, f64)]) -> (&'static str, f64) {
    let plain = units.iter().find(|u| u.1 == 1.0).or(units.first()).copied().unwrap_or(("", 1.0));
    if v == 0.0 || !v.is_finite() {
        return plain;
    }
    units.iter().find(|u| v.abs() / u.1 >= 1.0 - 1e-12).or(units.last()).copied().unwrap_or(plain)
}

/// A value in the unit [`si_unit`] picks: `-1.5 mV`, `10 Ω`, `0 V`.
pub fn si_text(v: f64, units: &[(&'static str, f64)]) -> String {
    let (unit, factor) = si_unit(v, units);
    let number = si_number(v / factor);
    if unit.is_empty() {
        number
    } else {
        format!("{number} {unit}")
    }
}

/// An IPv4 address: four decimal bytes with dots.
pub fn valid_ipv4(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u8>().is_ok())
}

/// Whether `t`, an address, is a subnet mask: ones, then zeros.
fn valid_mask(t: &str) -> bool {
    let mask = t.parse::<std::net::Ipv4Addr>().map_or(0, u32::from);
    mask != 0 && mask.leading_ones() + mask.trailing_zeros() == 32
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::app::App;

    fn overlap(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }

    /// Every keyboard's keys: inside its panel and on the screen, apart from one another, 8 px at least between two
    /// side by side, and every key a finger's size; a number pad on the screen's centre, its digits 100 x 72 px.
    #[test]
    fn every_keyboard_has_its_keys_inside_it_and_apart() {
        let mut app = App::new();
        app.meter.set_limits(opendm858_dmm::core::limits::Limits { on: true, ..app.meter.limits() });
        let targets = [
            KbTarget::ContThreshold,
            KbTarget::DbRef,
            KbTarget::DbmOhm,
            KbTarget::NtcR25,
            KbTarget::NtcBeta,
            KbTarget::DiodeCal,
            KbTarget::DiodeSlope,
            KbTarget::LimitLo,
            KbTarget::LimitSteady,
            KbTarget::Ip,
            KbTarget::Date,
            KbTarget::Time,
            KbTarget::UtcOffset,
            KbTarget::WifiSsid,
            KbTarget::WifiPsk,
        ];
        for f in [
            opendm858_dmm::Function::Dcv,
            opendm858_dmm::Function::Ohm2,
            opendm858_dmm::Function::Cap,
            opendm858_dmm::Function::Sensor,
        ] {
            app.run(Action::Function(f));
            for t in targets {
                let mut kb = Keyboard::open(t, &app);
                for page in [KbPage::Letters, KbPage::Symbols] {
                    kb.page = page;
                    let l = kb.layout();
                    assert!(
                        l.panel.x >= 0
                            && l.panel.y >= 0
                            && l.panel.x + l.panel.w <= 1024
                            && l.panel.y + l.panel.h <= 600,
                        "{t:?}: {:?}",
                        l.panel
                    );
                    if !matches!(kb.kind, KbKind::Text { .. }) {
                        let (cx, cy) = (l.panel.x + l.panel.w / 2, l.panel.y + l.panel.h / 2);
                        assert!((cx - 512).abs() <= 1 && (cy - 300).abs() <= 1, "{t:?}: off the centre, {:?}", l.panel);
                        let five = l.keys.iter().find(|k| k.label == "5").expect("a 5");
                        assert_eq!((five.rect.w, five.rect.h), (100, 72), "{t:?}");
                    }
                    for (i, a) in l.keys.iter().enumerate() {
                        let inside = a.rect.x >= l.panel.x
                            && a.rect.y >= l.panel.y
                            && a.rect.x + a.rect.w <= l.panel.x + l.panel.w
                            && a.rect.y + a.rect.h <= l.panel.y + l.panel.h;
                        assert!(inside, "{t:?}: {} outside {:?}", a.label, l.panel);
                        assert!(a.rect.w >= 44 && a.rect.h >= 40, "{t:?}: {} is {:?}", a.label, a.rect);
                        for b in &l.keys[i + 1..] {
                            assert!(!overlap(a.rect, b.rect), "{t:?}: {} and {} overlap", a.label, b.label);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_password_keyboard_offers_every_letter_digit_and_symbol() {
        let app = App::new();
        let mut kb = Keyboard::open(KbTarget::WifiPsk, &app);
        let mut keys: Vec<String> = Vec::new();
        for page in [KbPage::Letters, KbPage::Symbols] {
            for shift in [false, true] {
                kb.page = page;
                kb.shift = shift;
                keys.extend(kb.layout().keys.into_iter().map(|k| {
                    if k.label == "Space" {
                        " ".to_string()
                    } else {
                        k.label
                    }
                }));
            }
        }
        for c in "AaZz09!@#$%^&*()_-+=[]{}\\|:;\"'<> ,.?/`~".chars() {
            assert!(keys.iter().any(|l| l == &c.to_string()), "no key for {c:?}");
        }
    }

    /// Types `keys` into a fresh keyboard for `target` and asks OK.
    fn typed(app: &App, target: KbTarget, keys: &[Action]) -> (Keyboard, Result<KbValue, String>) {
        let mut kb = Keyboard::open(target, app);
        for k in keys {
            match *k {
                Action::KbInput(c) => kb.input(c),
                Action::KbPoint => kb.point(),
                Action::KbDel => kb.delete(),
                Action::KbSign => kb.flip_sign(),
                Action::KbUnit(u) => kb.pick_unit(u),
                other => panic!("{other:?} is no key"),
            }
        }
        let got = kb.check();
        (kb, got)
    }

    fn digits(s: &str) -> Vec<Action> {
        s.chars().map(|c| if c == '.' { Action::KbPoint } else { Action::KbInput(c) }).collect()
    }

    #[test]
    fn a_number_is_typed_in_the_unit_picked_and_kept_inside_its_range() {
        let mut app = App::new();
        // what stands there is taken as it is, and the first key replaces it
        assert_eq!(typed(&app, KbTarget::ContThreshold, &[]).1, Ok(KbValue::Number(10.0)));
        assert_eq!(typed(&app, KbTarget::ContThreshold, &digits("25")).1, Ok(KbValue::Number(25.0)));
        // a unit's key keeps the number and picks the unit: 10 ohm becomes 10 milliohm; a number then in that unit
        let (kb, got) = typed(&app, KbTarget::ContThreshold, &[Action::KbUnit(2)]);
        assert_eq!((kb.buf.as_str(), got), ("10", Ok(KbValue::Number(0.01))));
        let mut keys = digits("1.5");
        keys.push(Action::KbUnit(0));
        assert_eq!(
            typed(&app, KbTarget::ContThreshold, &keys).1,
            Err("at most 1 k\u{3a9}".to_string()),
            "1.5 kilohm: past the top"
        );
        keys = digits("1");
        keys.push(Action::KbUnit(0));
        assert_eq!(typed(&app, KbTarget::ContThreshold, &keys).1, Ok(KbValue::Number(1000.0)), "1 kilohm: the top end");
        // one point, a 0 before one that comes first; the backspace
        assert_eq!(typed(&app, KbTarget::ContThreshold, &digits(".5.")).0.buf, "0.5");
        assert_eq!(
            typed(&app, KbTarget::ContThreshold, &[Action::KbInput('7'), Action::KbInput('8'), Action::KbDel]).1,
            Ok(KbValue::Number(7.0))
        );
        // the backspace on what stood there takes all of it; OK then has nothing to take
        assert_eq!(typed(&app, KbTarget::ContThreshold, &[Action::KbDel]).1, Err("type a number".into()));
        // no sign where a value cannot be negative
        assert_eq!(
            typed(&app, KbTarget::ContThreshold, &[Action::KbInput('-'), Action::KbInput('3')]).1,
            Ok(KbValue::Number(3.0))
        );
        // a limit of DC volts: both signs, a fifth past the top range
        app.meter.set_limits(opendm858_dmm::core::limits::Limits { lo: -0.0015, ..app.meter.limits() });
        let (kb, got) = typed(&app, KbTarget::LimitLo, &[]);
        assert_eq!((kb.was.as_str(), kb.negative, got), ("1.5", true, Ok(KbValue::Number(-0.0015))));
        assert_eq!(kb.hint(), "-1200 V to 1200 V");
        // a new number drops the old one's sign; the sign's key after it sets one; alone it flips what stood there
        assert_eq!(typed(&app, KbTarget::LimitLo, &digits("2")).1, Ok(KbValue::Number(0.002)));
        let mut keys = digits("2");
        keys.push(Action::KbSign);
        assert_eq!(typed(&app, KbTarget::LimitLo, &keys).1, Ok(KbValue::Number(-0.002)));
        assert_eq!(typed(&app, KbTarget::LimitLo, &[Action::KbSign]).1, Ok(KbValue::Number(0.0015)));
        // the sign's key first: the new number keeps the sign it set (from -1.5 mV that is plus, from 1.5 mV minus)
        let mut keys = vec![Action::KbSign];
        keys.extend(digits("2"));
        assert_eq!(typed(&app, KbTarget::LimitLo, &keys).1, Ok(KbValue::Number(0.002)));
        app.meter.set_limits(opendm858_dmm::core::limits::Limits { lo: 0.0015, ..app.meter.limits() });
        assert_eq!(typed(&app, KbTarget::LimitLo, &keys).1, Ok(KbValue::Number(-0.002)));
        let mut keys = digits("1201");
        keys.push(Action::KbUnit(0));
        assert_eq!(typed(&app, KbTarget::LimitLo, &keys).1, Err("at most 1200 V".into()));
        let mut keys = vec![Action::KbSign];
        keys.extend(digits("1201"));
        keys.push(Action::KbUnit(0));
        assert_eq!(typed(&app, KbTarget::LimitLo, &keys).1, Err("at least -1200 V".into()));
        // capacitance: its own units, never below zero
        app.run(Action::Function(opendm858_dmm::Function::Cap));
        app.meter.set_limits(opendm858_dmm::core::limits::Limits { hi: 4.7e-9, ..app.meter.limits() });
        let (kb, _) = typed(&app, KbTarget::LimitHi, &[]);
        assert_eq!((kb.was.as_str(), kb.unit), ("4.7", 2), "4.7 nF");
        let mut keys = digits("22");
        keys.push(Action::KbUnit(1));
        assert_eq!(typed(&app, KbTarget::LimitHi, &keys).1, Ok(KbValue::Number(22e-6)));
        assert_eq!(Keyboard::open(KbTarget::LimitLo, &app).hint(), "0 mF to 12 mF");
    }

    #[test]
    fn a_pattern_takes_its_digits_and_only_a_real_date_time_or_offset() {
        let app = App::new();
        let text = |r: Result<KbValue, String>| match r {
            Ok(KbValue::Text(t)) => Ok(t),
            other => Err(format!("{other:?}")),
        };
        assert_eq!(text(typed(&app, KbTarget::Date, &digits("20260315")).1), Ok("2026-03-15".into()));
        assert_eq!(typed(&app, KbTarget::Date, &digits("20260230")).1, Err("no such date".into()), "30 February");
        assert_eq!(typed(&app, KbTarget::Date, &digits("202603")).1, Err("year, month, day".into()), "not all of it");
        assert_eq!(text(typed(&app, KbTarget::Time, &digits("0930")).1), Ok("09:30".into()));
        assert_eq!(typed(&app, KbTarget::Time, &digits("2500")).1, Err("no such time".into()));
        // a separator finishes the part being typed: 5:30 is 05:30, and the offset's sign comes first
        let keys: Vec<Action> = "-5:30".chars().map(Action::KbInput).collect();
        assert_eq!(text(typed(&app, KbTarget::UtcOffset, &keys).1), Ok("-05:30".into()));
        assert_eq!(typed(&app, KbTarget::UtcOffset, &digits("1500")).1, Err("no such offset".into()), "15 hours");
        let mut keys = vec![Action::KbSign];
        keys.extend(digits("0200"));
        assert_eq!(text(typed(&app, KbTarget::UtcOffset, &keys).1), Ok("-02:00".into()));
        // more digits than the pattern has: no more are typed
        let (kb, _) = typed(&app, KbTarget::Time, &digits("123456"));
        assert_eq!(kb.filled(), ("12:34".into(), String::new()));
        let (kb, _) = typed(&app, KbTarget::Date, &digits("2026"));
        assert_eq!(kb.filled(), ("2026".into(), "-__-__".into()));
    }

    #[test]
    fn an_address_is_four_bytes_and_a_name_or_password_a_length_a_network_takes() {
        let app = App::new();
        assert_eq!(typed(&app, KbTarget::Ip, &digits("192.0.2.300")).1, Err("four numbers from 0 to 255".into()));
        assert_eq!(typed(&app, KbTarget::Ip, &digits("192.0.2.30")).1, Ok(KbValue::Text("192.0.2.30".into())));
        assert_eq!(
            typed(&app, KbTarget::Ip, &[]).1,
            Ok(KbValue::Text(app.network.config.ip.clone())),
            "what stood there"
        );
        // a mask is ones, then zeros
        for (mask, is_one) in [("255.255.252.0", true), ("255.255.0.255", false), ("0.0.0.0", false)] {
            assert_eq!(typed(&app, KbTarget::Mask, &digits(mask)).1.is_ok(), is_one, "{mask}");
        }
        let letters = |s: &str| s.chars().map(Action::KbInput).collect::<Vec<_>>();
        assert_eq!(typed(&app, KbTarget::WifiSsid, &[]).1, Err("up to 32 characters".into()));
        assert_eq!(typed(&app, KbTarget::WifiSsid, &letters("lab-net")).1, Ok(KbValue::Text("lab-net".into())));
        // the meter's name: blank gives it its own back; a name a host may not have is refused
        assert_eq!(typed(&app, KbTarget::HostName, &[]).1, Ok(KbValue::Text(String::new())));
        assert_eq!(typed(&app, KbTarget::HostName, &letters("bench-dmm")).1, Ok(KbValue::Text("bench-dmm".into())));
        assert!(typed(&app, KbTarget::HostName, &letters("bench-")).1.is_err());
        assert_eq!(
            typed(&app, KbTarget::WifiPsk, &letters("short")).1,
            Err("8 to 63 characters; none for an open network".into())
        );
        assert_eq!(typed(&app, KbTarget::WifiPsk, &[]).1, Ok(KbValue::Text(String::new())), "none: an open network");
        assert_eq!(typed(&app, KbTarget::WifiPsk, &letters("secret123")).1, Ok(KbValue::Text("secret123".into())));
        // a letter after SHIFT is a capital, and SHIFT lets go after it
        let mut kb = Keyboard::open(KbTarget::WifiSsid, &app);
        kb.shift = true;
        let l = kb.layout();
        assert!(l.keys.iter().any(|k| k.label == "Q"));
        kb.input('Q');
        kb.input('x');
        assert_eq!((kb.buf.as_str(), kb.shift), ("Qx", false));
    }

    #[test]
    fn a_value_is_written_in_the_largest_unit_that_keeps_it_at_one_or_more() {
        use opendm858_dmm::Unit;
        let volts = units_of(Unit::Volt);
        assert_eq!(si_text(0.099_996, volts), "99.996 mV");
        assert_eq!(si_text(1.0, volts), "1 V");
        assert_eq!(si_text(-0.0015, volts), "-1.5 mV");
        assert_eq!(si_text(1200.0, volts), "1200 V");
        assert_eq!(si_text(0.0, volts), "0 V");
        // smaller than the smallest unit holds at one: the smallest unit all the same
        assert_eq!(si_text(2e-8, volts), "0.02 \u{b5}V");
        assert_eq!(si_text(10.0, THRESHOLD_UNITS), "10 \u{3a9}");
        assert_eq!(si_text(1000.0, THRESHOLD_UNITS), "1 k\u{3a9}");
        assert_eq!(si_text(0.25, THRESHOLD_UNITS), "250 m\u{3a9}");
        assert_eq!(si_text(4.7e-9, units_of(Unit::Farad)), "4.7 nF");
        assert_eq!(si_text(23.5, units_of(Unit::DegreeCelsius)), "23.5 \u{b0}C");
        // six significant digits, and no float dust
        assert_eq!(si_number(1.2 * 1000.0), "1200");
        assert_eq!(si_number(0.1 + 0.2), "0.3");
        assert_eq!(si_number(123.456789), "123.457");
        assert_eq!(si_number(-0.000_000_1), "-0.0000001");
        // what rounds to nothing has no sign
        assert_eq!(si_number(-1e-14), "0");
    }

    #[test]
    fn an_ipv4_address_is_four_decimal_bytes() {
        assert!(valid_ipv4("192.168.50.1"));
        assert!(valid_ipv4("255.255.255.0"));
        assert!(!valid_ipv4("256.0.0.1"));
        assert!(!valid_ipv4("192.168.50"));
        assert!(!valid_ipv4("192.168.50.1.2"));
        assert!(!valid_ipv4("192.168.50.a"));
        assert!(!valid_ipv4(""));
    }
}
