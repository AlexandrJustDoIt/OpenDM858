// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What the screens show and where: the lists, the settings' rows, the buttons of the screens in the body and of the
//! install question, the curtain's tiles and panes, each with its label, its action and its place in the window
//! (1024 x 600). The Slint UI draws them (`bind/`), and a tap on one runs its action. The rail, the read-outs, the
//! section and the function keys are laid out in `ui/*.slint` itself.

use opendm858_dmm::{Calculation, Function, Range, Rate};
use opendm858_hal::dm858::range as hw_range;
use opendm858_hal::dm858::sensor::SensorType;
use opendm858_render::Rect;

use crate::app::settings::{self, Kind, Row};
use crate::app::{full_scale_label, Action, App, ListKind, Page, Pane, Screen, SettingsSection, Severity, TrendSpan};
use crate::theme::ThemeId;

pub const W: i32 = 1024;
pub const H: i32 = 600;

/// The rail along the top (its buttons end at 38) and the function keys along the bottom; a screen in the body sits
/// between them, 8 px from each and 4 px from the edges (ui/grid.slint).
pub(crate) const TOP: Rect = Rect::new(0, 0, W, 38);
const BOTTOM: Rect = Rect::new(0, H - 68, W, 68);
const BODY: Rect = Rect::new(4, TOP.h + 8, W - 8, H - TOP.h - BOTTOM.h - 16);
/// Between two things; inside a card's edge; a button of the content, which is also a row of a list or a menu.
const GAP: i32 = 8;
const PAD: i32 = 16;
const ROW: i32 = 44;
/// A screen's buttons: inside its card, under the room `top` leaves for its title and text.
const fn page_area(top: i32) -> Rect {
    Rect::new(BODY.x + PAD, BODY.y + top, BODY.w - 2 * PAD, BODY.h - top - PAD)
}
/// The room of a screen's title.
const TITLE: i32 = 44;
/// A screen's lone button along its card's bottom.
const PAGE_FOOT: Rect = Rect::new(BODY.x + PAD, BODY.y + BODY.h - PAD - ROW, BODY.w - 2 * PAD, ROW);

/// A control: where it is, what it says (a second line after a newline), its value (a menu row's setting), what a
/// tap runs, and whether it is the current choice.
#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub rect: Rect,
    pub label: String,
    pub value: String,
    pub action: Action,
    pub active: bool,
}

fn item(label: &str, action: Action, active: bool) -> Button {
    Button { rect: Rect::new(0, 0, 0, 0), label: label.to_string(), value: String::new(), action, active }
}

/// The lists of the rail's range and rate buttons hang under their button, from its left edge and two buttons wide
/// (`DropList` in ui/overlays.slint): their items are placed from that edge (x 0) and as wide as the list, one
/// column of rows as tall as a button of the content, 8 px apart, in a panel that reaches 8 px around them.
const TOP_LIST_W: i32 = 205;
const LIST_ROW: i32 = ROW;
const LIST_TOP: i32 = TOP.h + 16;
/// Where a list's rows end at the latest, so its panel ends with the body: a longer list scrolls.
pub(crate) const LIST_END: i32 = BODY.y + BODY.h - GAP;

/// The ranges under the range button (the power functions' are the amps').
fn range_dropdown_items(app: &App) -> Vec<Button> {
    let s = app.meter.settings();
    let (h, mut y) = (LIST_ROW, LIST_TOP);
    let mut out = Vec::new();
    let mut push = |label: String, value: String, action: Action, active: bool| {
        out.push(Button { rect: Rect::new(0, y, TOP_LIST_W, h), label, value, action, active });
        y += h + GAP;
    };
    push("AUTO".into(), String::new(), Action::Auto, s.range == Range::Auto);
    for i in 0..hw_range::range_count(s.function.wire()) as u8 {
        push(full_scale_label(s.function, i), String::new(), Action::Range(i), s.range == Range::Index(i));
    }
    out
}

/// The reading rates, under the rate button.
/// The calculations the read-out shows, under the MATH button - REL is the rail's, a switch of its own beside them: two
/// columns of the rail's buttons' width, so the list stays over MATH and LIMITS inside the screen and ends above the
/// function keys.
fn math_dropdown_items(app: &App) -> Vec<Button> {
    let cur = app.meter.calculation();
    let col = (TOP_LIST_W - GAP) / 2;
    let picks: Vec<(String, Action, bool)> = Calculation::ALL
        .iter()
        .filter(|&&c| c != Calculation::Pf)
        .map(|&c| (c.name().to_string(), Action::Calc(c), c == cur))
        .collect();
    picks
        .into_iter()
        .enumerate()
        .map(|(i, (label, action, active))| Button {
            rect: Rect::new((i % 2) as i32 * (col + GAP), LIST_TOP + (i / 2) as i32 * (LIST_ROW + GAP), col, LIST_ROW),
            label,
            value: String::new(),
            action,
            active,
        })
        .collect()
}

fn rate_dropdown_items(app: &App) -> Vec<Button> {
    let cur = app.meter.settings().rate;
    [Rate::Slow, Rate::Medium, Rate::Fast]
        .into_iter()
        .enumerate()
        .map(|(i, rate)| Button {
            rect: Rect::new(0, LIST_TOP + i as i32 * (LIST_ROW + GAP), TOP_LIST_W, LIST_ROW),
            label: rate.word().to_uppercase(),
            value: String::new(),
            action: Action::RateSet(rate),
            active: rate == cur,
        })
        .collect()
}

/// What the Sensor function may read by: the meter's types (TC B..T, RTD, thermistor, the 1N4148), then the user's
/// sensors by their names - each its name, a line under it, what picks it, and whether it is the one in use.
pub(crate) fn sensor_choices(app: &App) -> Vec<(String, String, Action, bool)> {
    use crate::app::usens::input_short;
    let cur = app.meter.settings().sensor_type;
    let theirs = SensorType::ALL.into_iter().filter(|t| *t != SensorType::User).map(|t| {
        let note = if t.is_tc() { "Thermocouple" } else { "" };
        (t.name().to_string(), note.to_string(), Action::SensorTypeSet(t), t == cur)
    });
    let mine = app.usens.list.iter().map(|s| {
        let on = cur == SensorType::User && app.usens.in_use == Some(s.id);
        (s.name.clone(), format!("Yours: {} to {}", input_short(s.input), s.unit), Action::UserSensorUse(s.id), on)
    });
    theirs.chain(mine).collect()
}

/// The sensor types under the range button in the Sensor function, the user's sensors after them: two columns from
/// the button's left edge, so the list stays well inside the screen.
fn sensor_dropdown_items(app: &App) -> Vec<Button> {
    let col_w = 200;
    sensor_choices(app)
        .into_iter()
        .enumerate()
        .map(|(i, (label, _, action, active))| Button {
            rect: Rect::new(
                (i % 2) as i32 * (col_w + GAP),
                LIST_TOP + (i / 2) as i32 * (LIST_ROW + GAP),
                col_w,
                LIST_ROW,
            ),
            label,
            value: String::new(),
            action,
            active,
        })
        .collect()
}

pub(crate) fn hex_bytes(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// The bottom function row: DC and AC volts, current and power, then the front panel's others. Resistance and the
/// counter are a key each for two functions (2-wire and 4-wire, frequency and period): their key measures the variant
/// `App::key_function` gives, and the reading card switches between the two.
pub(crate) const FN_ROW: [Function; 12] = [
    Function::Dcv,
    Function::Acv,
    Function::Dci,
    Function::Aci,
    Function::DcPower,
    Function::AcPower,
    Function::Ohm2,
    Function::Cap,
    Function::Cont,
    Function::Diode,
    Function::Freq,
    Function::Sensor,
];

fn grid(mut items: Vec<Button>, cols: i32, rows: i32, area: Rect) -> Vec<Button> {
    let cw = (area.w - (cols - 1) * GAP) / cols;
    let ch = (area.h - (rows - 1) * GAP) / rows;
    for (i, b) in items.iter_mut().enumerate() {
        let c = i as i32 % cols;
        let r = i as i32 / cols;
        b.rect = Rect::new(area.x + c * (cw + GAP), area.y + r * (ch + GAP), cw, ch);
    }
    items
}

pub fn body(app: &App) -> Vec<Button> {
    match app.screen {
        Screen::Main => Vec::new(),
        Screen::Functions => {
            // what the function needs beyond its range: the threshold, the sensor type
            let s = app.meter.settings();
            match s.function {
                Function::Cont => {
                    let thr = format!("THR\n{:.0}\u{3a9}", app.meter.continuity());
                    let items = vec![
                        item("\u{2212}", Action::ContThresholdDown, false),
                        item("+", Action::ContThresholdUp, false),
                        item(&thr, Action::ContThresholdUp, true),
                        item("Back", Action::Back, false),
                    ];
                    grid(items, 2, 2, page_area(TITLE))
                }
                Function::Sensor => {
                    let mut items: Vec<Button> =
                        sensor_choices(app).into_iter().map(|(name, _, a, on)| item(&name, a, on)).collect();
                    items.push(item("Back", Action::Back, false));
                    grid(items, 4, 4, page_area(TITLE))
                }
                _ => grid(vec![item("Back", Action::Back, false)], 1, 1, PAGE_FOOT),
            }
        }
        Screen::Second => {
            let on = app.second.as_ref().map(|s| s.meter.settings().function);
            let mut items = vec![item("Off", Action::Second(None), on.is_none())];
            // power takes both converters and its own start: not a second measurement
            items.extend(
                Function::ALL
                    .iter()
                    .filter(|f| !f.is_power())
                    .map(|&f| item(f.name(), Action::Second(Some(f)), on == Some(f))),
            );
            items.push(item("Back", Action::Back, false));
            grid(items, 4, 4, page_area(TITLE))
        }
    }
}

/// The update popup's notes (ui/overlays.slint `UpdatePopup`, the measurement popup's box: 800 x 552 on the screen's
/// centre, its tab strip 44 px, its body 24 px in): their room in the box, under the title and over the foot's
/// buttons, 8 px left at its right for the scroll mark.
pub(crate) const UPDATE_NOTES: Rect =
    Rect::new(24, 44 + 22 + 32 + 8, 800 - 2 * 24 - 8, 552 - 24 - 52 - 12 - (44 + 22 + 32 + 8));

/// A line of the release's notes in their room: its text, its top, and its kind - 0 a paragraph's, 1 an item's first
/// (its bullet beside it), 2 a heading's, 3 an item's next ones.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteLine {
    pub text: String,
    pub y: i32,
    pub kind: i32,
}

/// How a kind of block of the notes is set, as the design's: its size, line, weight, its margins above and under it
/// (a gap is the larger of the two that meet; none over the first block), and how far in it is.
struct NoteStyle {
    size: f32,
    line: i32,
    medium: bool,
    above: i32,
    under: i32,
    indent: i32,
}

const fn note_style(kind: crate::app::NoteKind) -> NoteStyle {
    use crate::app::NoteKind;
    match kind {
        NoteKind::Heading => NoteStyle { size: 16.0, line: 22, medium: true, above: 14, under: 6, indent: 0 },
        NoteKind::Item => NoteStyle { size: 14.0, line: 20, medium: false, above: 0, under: 4, indent: NOTE_INDENT },
        NoteKind::Text => NoteStyle { size: 14.0, line: 20, medium: false, above: 0, under: 8, indent: 0 },
    }
}

/// How far a list's items are in: their bullets in that room.
pub(crate) const NOTE_INDENT: i32 = 20;

/// The notes as lines `width` pixels wide at the most (a word longer than that on a line of its own), each placed
/// under the last; and how high they are, all of them.
pub fn note_layout(blocks: &[(crate::app::NoteKind, String)], width: i32) -> (Vec<NoteLine>, i32) {
    use crate::app::NoteKind;
    let (mut lines, mut y, mut under) = (Vec::new(), 0, 0);
    for (i, (kind, text)) in blocks.iter().enumerate() {
        let st = note_style(*kind);
        if i > 0 {
            y += under.max(st.above);
        }
        let room = (width - st.indent) as f32;
        let mut wrapped: Vec<String> = Vec::new();
        for word in text.split_whitespace() {
            match wrapped.last_mut() {
                Some(line) if super::glyphs::text_width(&format!("{line} {word}"), st.size, st.medium) <= room => {
                    line.push(' ');
                    line.push_str(word);
                }
                _ => wrapped.push(word.to_string()),
            }
        }
        for (n, text) in wrapped.into_iter().enumerate() {
            let kind = match kind {
                NoteKind::Heading => 2,
                NoteKind::Item if n == 0 => 1,
                NoteKind::Item => 3,
                NoteKind::Text => 0,
            };
            lines.push(NoteLine { text, y, kind });
            y += st.line;
        }
        under = st.under;
    }
    (lines, y)
}

/// The keyboard on the screen (ui/pages.slint `KeyboardSheet`): a pad on the screen's centre, or the letters' sheet
/// across the screen's foot (`Keyboard::layout`).
pub(crate) fn keyboard(app: &App) -> Option<crate::keyboard::KbLayout> {
    app.keyboard().map(|kb| kb.layout())
}

/// How wide a list is that opens from neither the rail nor the settings: the curtain's theme list.
const LIST_W: i32 = 220;

/// A list opened from the curtain (its Theme tile): over the messages' place, from its left edge and its top; or, from
/// nowhere in particular, along the screen's right edge under the rail (a script's).
fn side_list(app: &App, entries: Vec<(String, Action, bool)>) -> Vec<Button> {
    let (x, y) = if app.curtain().is_some() {
        (CURTAIN_RIGHT + GAP, CURTAIN_ROWS + GAP)
    } else {
        (W - 2 * GAP - LIST_W, LIST_TOP)
    };
    entries
        .into_iter()
        .enumerate()
        .map(|(i, (label, action, active))| Button {
            rect: Rect::new(x, y + i as i32 * (ROW + GAP), LIST_W, ROW),
            label,
            value: String::new(),
            action,
            active,
        })
        .collect()
}

/// The theme list of the curtain's Theme tile (public for the tests).
pub fn theme_dropdown_items(app: &App) -> Vec<Button> {
    side_list(
        app,
        ThemeId::ALL.iter().map(|&id| (id.name().to_string(), Action::Theme(id), id == app.theme_id)).collect(),
    )
}

/// The curtain (ui/curtain.slint): the handle in the middle of the rail, between its two groups of buttons, from the
/// screen's top to the rail's foot; where its right half starts, and where the rows under its head do.
pub(crate) const HANDLE: Rect = Rect::new(431, 0, 162, TOP.h);
/// The lines the sheet's lower edge passes on its way down (`Meter.curtain-stage`): the rail's foot; the foot of its
/// own brightness row, which is past the reading card's; its own, all the way down.
pub(crate) const CURTAIN_STAGES: [i32; 3] = [TOP.h, CURTAIN_ROWS + 2 * (84 + GAP) + PAD - GAP + ROW, crate::app::SHEET];
/// The sheet's own handle: along its lower edge, a finger tall, with `reveal` lines of the sheet in sight.
pub(crate) fn sheet_handle(reveal: i32) -> Rect {
    Rect::new(0, reveal - ROW, W, ROW)
}
const CURTAIN_RIGHT: i32 = 516;
const CURTAIN_ROWS: i32 = TOP.h + PAD;
/// Where the rows of a list over the curtain end at the latest: its panel ends with the curtain's tiles.
pub(crate) const CURTAIN_LIST_END: i32 = CURTAIN_STAGES[1] + PAD + 2 * 84 + GAP - GAP;

/// A tile of the curtain: its icon (the sheet's column and row), its name, its state in a line or two, and what a tap
/// runs. `on`: a switch that is on; `open`: its pane is; `opens`: it opens something; `warn`: its state is a warning;
/// `off`: it can do nothing now (no stick).
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub icon: (i32, i32),
    pub name: &'static str,
    pub state: String,
    pub on: bool,
    pub open: bool,
    pub opens: bool,
    pub warn: bool,
    pub off: bool,
    pub action: Action,
}

/// `n viewers`, as a person says it.
fn viewers(n: usize) -> String {
    format!("{n} viewer{}", if n == 1 { "" } else { "s" })
}

/// The curtain's twelve tiles: the six switches, then the six status tiles, each row by row.
pub fn curtain_tiles(app: &App) -> Vec<Tile> {
    let pane = app.curtain_shown().flatten();
    let stick = app.stick();
    let tile = |icon, name, state: String, action| Tile {
        icon,
        name,
        state,
        on: false,
        open: false,
        opens: false,
        warn: false,
        off: false,
        action,
    };
    let status = |icon, name, state: String, p: Pane| Tile {
        open: pane == Some(p),
        opens: true,
        ..tile(icon, name, state, Action::CurtainPane(p))
    };
    let no_stick = || "No USB stick".to_string();
    let remote = match (&app.remote_access.controller, app.remote_access.control) {
        (_, false) => "Blocked".to_string(),
        (Some(who), true) => format!("{who} in control"),
        (None, true) => format!("Allowed, {}", viewers(app.remote_access.viewers)),
    };
    let (accuracy, warn) = app.accuracy_state();
    let lan = &app.network.lan;
    let wlan = app.network.wifi_link();
    let network = match (lan.up && !lan.ip.is_empty(), wlan) {
        (true, Some(_)) => format!("{}\nWi-Fi {}", lan.ip, app.network.config.wifi_ssid),
        (true, None) => lan.ip.clone(),
        (false, Some(w)) => format!("Wi-Fi {}\n{}", app.network.config.wifi_ssid, w.ip),
        (false, None) => "Not connected".to_string(),
    };
    let running = crate::ota::Version::running();
    let software = match (app.ota.release(), app.ota.status().as_str()) {
        (Some(r), _) => format!("{} is on offer", r.version),
        (None, "up to date") => format!("{running}, up to date"),
        (None, _) => running.to_string(),
    };
    vec![
        // (a program sets the beeper too: while it has the meter the switch is locked)
        Tile {
            on: app.beeper,
            off: app.program_has_meter(),
            ..tile((0, 2), "Beeper", if app.beeper { "On" } else { "Off" }.into(), Action::Beeper)
        },
        // (locked, the panel's fingers do not reach it: the remote page's do, and unlock)
        Tile {
            on: app.touch_lock,
            ..tile(
                (1, 2),
                "Touch lock",
                if app.touch_lock { "On" } else { "Off" }.into(),
                if app.touch_lock { Action::TouchUnlock } else { Action::TouchLock },
            )
        },
        Tile {
            off: stick.is_none(),
            ..tile(
                (2, 2),
                "Screenshot",
                if stick.is_some() { "To the USB stick".into() } else { no_stick() },
                Action::Screenshot,
            )
        },
        Tile {
            on: app.is_logging(),
            off: stick.is_none() && !app.is_logging(),
            ..tile(
                (3, 2),
                "Logging",
                app.log_text().unwrap_or_else(|| if stick.is_some() { "Off".into() } else { no_stick() }),
                Action::LogToggle,
            )
        },
        Tile { opens: true, ..tile((4, 2), "Theme", app.theme_id.name().to_string(), Action::ThemeDropdown) },
        Tile { on: app.remote_access.control, ..tile((5, 2), "Remote control", remote, Action::RemoteToggle) },
        Tile { warn, ..status((7, 2), "Accuracy", accuracy, Pane::Accuracy) },
        status(if wlan.is_some() && !lan.up { (1, 3) } else { (8, 2) }, "Network", network, Pane::Network),
        status((9, 2), "USB stick", stick.as_ref().map_or("None".into(), |s| s.free_text()), Pane::Usb),
        status((10, 2), "Software", software, Pane::Software),
        status((11, 2), "Power", format!("On for {}", app.running_text()), Pane::Power),
        // the section it opens on: the one shown last
        Tile {
            opens: true,
            ..tile(
                (0, 3),
                "All settings",
                app.settings_last.name().into(),
                Action::SettingsOpen(Page::section(app.settings_last)),
            )
        },
    ]
}

/// A pane of the curtain: its facts (a name, its value, whether that is a warning), a note under them, its commands
/// (the word, what it runs, whether it is armed) and the text its QR code holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaneView {
    pub facts: Vec<(String, String, bool)>,
    pub note: String,
    pub commands: Vec<(String, Action, bool)>,
    pub qr: Option<String>,
}

/// What a pane of the curtain shows.
pub fn curtain_pane(app: &App, pane: Pane) -> PaneView {
    let fact = |name: &str, value: String| (name.to_string(), value, false);
    let mut v = PaneView::default();
    match pane {
        Pane::Accuracy => {
            let (state, warn) = app.accuracy_state();
            v.facts.push(("State".into(), state, warn));
            let model = match opendm858_hal::dm858::model::model() {
                opendm858_hal::dm858::model::Model::DM858 => "DM858",
                opendm858_hal::dm858::model::Model::DM858E => "DM858E",
            };
            v.facts.push(fact("Spec in use", format!("{model} data sheet, 1 year, 23 \u{b1} 5 \u{b0}C")));
            if let Some(t) = app.front_end_text() {
                v.facts.push(fact("Front end", t));
            }
            v.facts.push(fact("Running", app.running_text()));
            let cal = app.meter.snapshot().config.map(|c| c.cal.0).filter(|id| *id != 0);
            v.facts.push(match cal {
                Some(id) => fact("Calibration", format!("the meter's own, id {id:08X}")),
                None => ("Calibration".into(), "none: a nominal scale".into(), true),
            });
        }
        Pane::Network => {
            let lan = &app.network.lan;
            let wlan = app.network.wifi_link();
            match app.network.address().map(String::from) {
                Some(ip) => {
                    v.facts.push(fact(
                        "LAN",
                        if lan.up && !lan.ip.is_empty() { lan.ip.clone() } else { "no cable".into() },
                    ));
                    // Wi-Fi: its network, its address under it, and the signal as the rail's arcs count it - on a
                    // line of its own: beside a name of any length it was cut off
                    v.facts.push(fact("Wi-Fi", wlan.map_or("off".into(), |_| app.network.config.wifi_ssid.clone())));
                    if let Some(w) = wlan {
                        v.facts.push(fact("", w.ip.clone()));
                        if app.wifi_dbm().is_some() {
                            v.facts.push(fact("Signal", format!("{} of 3", app.wifi_bars())));
                        }
                    }
                    v.facts.push(fact("Remote page", format!("http://{ip}")));
                    let watching = app.remote_access.watching();
                    v.facts.push(fact("Viewers", watching));
                    v.facts.push(fact(
                        "VISA address",
                        if app.programs.on { format!("TCPIP::{ip}::INSTR") } else { "programs are blocked".into() },
                    ));
                    v.facts.push(fact("Programs", app.programs_text()));
                    v.qr = Some(format!("http://{ip}"));
                }
                None => v.note = "No network. Plug in a cable, or join a Wi-Fi network.".into(),
            }
            v.commands.push(("SETTINGS".into(), Action::SettingsOpen(Page::section(SettingsSection::Network)), false));
        }
        Pane::Usb => match app.stick() {
            Some(s) => {
                v.facts.push(fact("Name", if s.name.is_empty() { "none".into() } else { s.name.clone() }));
                v.facts.push(fact("Free", s.room_text()));
                v.facts.push(fact("Saved here", "screenshots and logs, in OpenDM858".into()));
                v.commands.push(("FILES".into(), Action::FilesOpen, false));
                v.commands.push(("EJECT".into(), Action::UsbEject, false));
            }
            None => v.note = "No USB stick. Screenshots and logs are saved to one: put a stick in to take them.".into(),
        },
        Pane::Software => {
            let running = crate::ota::Version::running();
            v.facts.push(fact("Running", format!("OpenDM858 {running}")));
            v.facts.push(fact(
                "Newest",
                match app.ota.release() {
                    Some(r) => format!("{}, on offer", r.version),
                    None => app.ota.status(),
                },
            ));
            v.facts.push(fact("Channel", app.ota.channel.name().into()));
            if app.ota.release().is_some() {
                v.commands.push(("WHAT'S NEW".into(), Action::UpdateNotes, false));
                v.commands.push(("DOWNLOAD".into(), Action::UpdateDownload, false));
            } else {
                v.commands.push(("CHECK NOW".into(), Action::UpdateCheck, false));
            }
        }
        Pane::Power => {
            v.facts.push(fact("Running", app.running_text()));
            v.note = "Shut down leaves the meter in standby; its power key starts it again.".into();
            let (restart, down) = (app.is_armed(crate::app::Armed::Restart), app.is_armed(crate::app::Armed::ShutDown));
            v.commands.push((
                if restart { "CONFIRM RESTART" } else { "RESTART" }.into(),
                Action::PowerRestart,
                restart,
            ));
            v.commands.push((if down { "CONFIRM SHUT DOWN" } else { "SHUT DOWN" }.into(), Action::PowerDown, down));
        }
    }
    v
}

/// The install question's dialog (ui/pages.slint `BrowseDialog`): the body's right end, as high as the body.
fn dialog_rect() -> Rect {
    Rect::new(BODY.x + BODY.w - 430, BODY.y, 430, BODY.h)
}

/// The items of an open list that is not the settings' (public for the tests): under the rail's buttons, over the
/// curtain's messages.
pub fn list_items(app: &App, kind: ListKind) -> Vec<Button> {
    match kind {
        ListKind::Range => range_dropdown_items(app),
        ListKind::Rate => rate_dropdown_items(app),
        ListKind::Math => math_dropdown_items(app),
        ListKind::Sensor => sensor_dropdown_items(app),
        ListKind::Theme => theme_dropdown_items(app),
        other => side_list(app, picks(app, other).into_iter().map(|p| (p.name, p.action, p.on)).collect()),
    }
}

/// One number format for the whole read panel: 5 significant digits, trailing zeros trimmed, so
/// the trend's labels read like the big value ("99.996" under "099.996 mV").
pub(crate) fn fmt_num(v: f64) -> String {
    let a = v.abs();
    let sign = if v < -1e-12 { "-" } else { "" };
    if a == 0.0 || !a.is_finite() {
        return format!("{sign}0");
    }
    if a < 1e-4 {
        return format!("{sign}{a:.2e}");
    }
    let dec = (5.0 - a.log10().floor()).clamp(0.0, 5.0) as usize;
    let mut s = format!("{a:.dec$}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    format!("{sign}{s}")
}

/// The multiplier of a unit's SI prefix ("mV" -> 1e-3): display units to base units.
pub(crate) fn unit_mul(unit: &str) -> f64 {
    if unit.starts_with('M') {
        1e6
    } else if unit.starts_with('k') {
        1e3
    } else if unit.starts_with('m') {
        1e-3
    } else if unit.starts_with('\u{b5}') || unit.starts_with('u') {
        1e-6
    } else if unit.starts_with('n') {
        1e-9
    } else if unit.starts_with('p') {
        1e-12
    } else {
        1.0
    }
}

/// Install and Cancel under the install question.
pub fn browse_confirm_items() -> Vec<Button> {
    let d = dialog_rect();
    let area = Rect::new(d.x + 40, d.y + d.h / 2 + 10, d.w - 80, 52);
    grid(vec![item("Install", Action::BrowseConfirm, true), item("Cancel", Action::BrowseCancel, false)], 2, 1, area)
}

/// The settings (ui/settings.slint): their pane on the screen - from the fourth key column's left to 4 px from the
/// screen's right edge, under the rail's row down to 4 px from its foot, less the pending bar's row and a gap while
/// that shows - and the column of sections at its left.
pub(crate) const PANE: Rect = Rect::new(260, TOP.h + GAP, W - 4 - 260, H - 4 - TOP.h - GAP);
/// The bar that says changes wait for APPLY: a row high, 8 px under the pane.
const PENDING_ROOM: i32 = ROW_ONE + GAP;
/// A row's control ends this far in from the pane's right edge (a card's padding): on the screen at 1004.
pub(crate) const INSET: i32 = PAD;
/// A row, at Android's list sizes: one line 56 px, a name with a line under it 72 px ([`row_h`]).
pub(crate) const ROW_ONE: i32 = 56;
/// A user's sensor's curve, drawn on its page: the chart's height, and the room over it in its row (design/demo/usens.js
/// `usCurveRow`, its CSS `.uscurve`: 8 px over, 4 under).
pub(crate) const US_CURVE_H: i32 = 188;
pub(crate) const US_CURVE_TOP: i32 = 8;
pub(crate) const ROW_TWO: i32 = 72;
/// A row's control - a button, a box, a choice's keys - 40 px tall, centred in its row; a switch 52 x 32.
const CONTROL_H: i32 = 40;
/// A card's padding above its first row and under its last.
const CARD_PAD: i32 = 8;
/// A card of tiles (the calibration's): a 4 px frame of the card round them, 4 px between them; a tile 48 px.
const TILE_FRAME: i32 = 4;
const TILE_H: i32 = 48;
const TILE_TWO: i32 = 64;
/// A dropdown list's choices: tiles this far apart, the panel's frame as wide.
pub const LIST_GAP: i32 = TILE_FRAME;
/// The stick's files: a folder's column heads, a line of its list.
const FILE_HEAD_H: i32 = 40;
const FILE_LINE_H: i32 = 52;
/// A group's title: 16 px under the card before it, its text 18 px high, 8 px over its own card.
const TITLE_ABOVE: i32 = 16;
const TITLE_H: i32 = 18;
const TITLE_BELOW: i32 = 8;
/// A card that reports: a row high.
const REPORT_H: i32 = ROW_ONE;

/// How high a row of the settings is: a line under its name makes it two.
pub fn row_h(row: &Row) -> i32 {
    match &row.kind {
        // a range's scale with its words; a wiring, drawn; a step's result, large
        Kind::Scale { .. } => 104,
        Kind::Wiring(w) => super::wiring::row_h(w),
        Kind::Link { .. } | Kind::CalHead { .. } | Kind::CalItem { .. } => TILE_H,
        // a list's choice: a tile, 64 px with a line under its name
        Kind::Pick { .. } if row.note.is_empty() => TILE_H,
        Kind::Pick { .. } => TILE_TWO,
        // the stick's files: the column heads, a line of the list, a remark
        Kind::FileHead { .. } => FILE_HEAD_H,
        Kind::FileLine { .. } => FILE_LINE_H,
        Kind::TextLine { .. } => 28,
        // Help's: the drawings, the steps, a paragraph, a warning - as tall as their words wrap
        Kind::Figures(_) | Kind::Steps(_) | Kind::Prose(_) | Kind::Warn(_) => {
            super::help::set(&row.kind, 0).map_or(0, |s| s.h)
        }
        // a user's sensor's curve: its chart, and 8 px over it and 4 under
        Kind::UsCurve(_) => US_CURVE_TOP + US_CURVE_H + 4,
        _ if row.note.is_empty() => ROW_ONE,
        _ => ROW_TWO,
    }
}

/// The widths of the settings' controls, on the screen's grid: a key of the function row, two, three and four of them
/// with the gaps between, a rail button.
const KEY_W: f32 = (W as f32 - 2.0 * 4.0 - 11.0 * 8.0) / 12.0;
pub(crate) const W2: f32 = 2.0 * KEY_W + 8.0;
pub(crate) const W3: f32 = 3.0 * KEY_W + 16.0;
pub(crate) const W4: f32 = 4.0 * KEY_W + 24.0;
pub(crate) const RAIL_W: f32 = (5.0 * KEY_W + 8.0) / 4.0;

/// The room the pane's rows have on the screen while changes wait for APPLY or not.
pub(crate) fn pane_room(pending: bool) -> Rect {
    Rect::new(PANE.x, PANE.y, PANE.w, PANE.h - if pending { PENDING_ROOM } else { 0 })
}

/// A row of the settings, its top from the pane's content top, and its height ([`row_h`]).
#[derive(Clone, Debug, PartialEq)]
pub struct RowView {
    pub row: Row,
    pub y: i32,
    pub h: i32,
}

impl RowView {
    /// Where its control is on the screen, the pane not scrolled, centred in the row (a choice's and a fact's width are
    /// their text's: not known here).
    pub fn control(&self) -> Option<Rect> {
        let right = (PANE.x + PANE.w - INSET) as f32;
        let at = |w: f32, h: i32| {
            let x = (right - w).round() as i32;
            Some(Rect::new(x, PANE.y + self.y + (self.h - h) / 2, right as i32 - x, h))
        };
        match &self.row.kind {
            Kind::Switch { .. } => at(52.0, 32),
            Kind::Drop { .. } => at(W2, CONTROL_H),
            Kind::Typed { wide, .. } => at(if *wide { W3 } else { W2 }, CONTROL_H),
            Kind::Command { .. } => at(RAIL_W, CONTROL_H),
            Kind::Slider => at(W4, self.h),
            Kind::Pick { .. } => Some(Rect::new(PANE.x + TILE_FRAME, PANE.y + self.y, PANE.w - 2 * TILE_FRAME, self.h)),
            // a tile: all of it, 4 px in from the card's edges; a value's "+" and a line's menu: a 40 px round button
            Kind::Link { .. } => Some(Rect::new(PANE.x + TILE_FRAME, PANE.y + self.y, PANE.w - 2 * TILE_FRAME, self.h)),
            Kind::CalHead { .. } => at(40.0, 40),
            Kind::CalItem { menu: Some(_), .. } => at(40.0, 40),
            Kind::CalItem { .. } => {
                Some(Rect::new(PANE.x + TILE_FRAME, PANE.y + self.y, PANE.w - 2 * TILE_FRAME, self.h))
            }
            // a line of the stick's files: its menu's dots, 40 px round at its right end
            Kind::FileLine { menu: Some(_), .. } => at(40.0, 40),
            Kind::FileLine { .. } | Kind::FileHead { .. } | Kind::TextLine { .. } => None,
            Kind::Choice { .. } | Kind::Fact { .. } => None,
            Kind::Scale { .. } | Kind::Wiring(_) => None,
            Kind::Figures(_) | Kind::Steps(_) | Kind::Prose(_) | Kind::Warn(_) | Kind::UsCurve(_) => None,
        }
    }
}

/// A card of the settings' pane, from its content top; one that reports carries its mark and its text.
#[derive(Clone, Debug, PartialEq)]
pub struct CardView {
    pub y: i32,
    pub h: i32,
    pub report: Option<(Severity, String)>,
}

/// What the settings' pane shows: its cards, the groups' titles (their text's top), the rows, and how high all of it
/// is; whether the bar that says changes to the network wait for APPLY shows (on the Network section and its page).
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsView {
    pub cards: Vec<CardView>,
    pub titles: Vec<TitleView>,
    pub rows: Vec<RowView>,
    pub content: i32,
    pub pending: bool,
}

/// A group's title: its line's top from the pane's content top and its height, its words, and the command at its
/// right end (its word, what it runs).
#[derive(Clone, Debug, PartialEq)]
pub struct TitleView {
    pub y: i32,
    pub h: i32,
    pub text: String,
    pub cmd: Option<(String, Action)>,
}

/// The settings on `page`, laid out: each group a card of its rows ([`row_h`] high each, 8 px of the card above the
/// first and under the last; a pick, a button, with 8 px under it) under its title, 8 px from the next card; a card
/// that reports is a row high.
pub fn settings_view(app: &App, page: Page) -> SettingsView {
    let pending = app.settings_pending() && page.section == SettingsSection::Network;
    let mut view = SettingsView { cards: Vec::new(), titles: Vec::new(), rows: Vec::new(), content: 0, pending };
    let mut y = 0;
    for g in settings::groups(app, page) {
        if let Some(text) = g.title {
            match g.cmd {
                // (y is 8 px under the card before: the title goes 16 px under it)
                None => {
                    let at = if y == 0 { 0 } else { y - GAP + TITLE_ABOVE };
                    view.titles.push(TitleView { y: at, h: TITLE_H, text, cmd: None });
                    y = at + TITLE_H + TITLE_BELOW;
                }
                // with a command at its right end: a line as high as the command, right under the card before, the
                // title on its middle (design/demo/demo.css `.sgt.sgtc`)
                Some(cmd) => {
                    view.titles.push(TitleView { y, h: CONTROL_H, text, cmd: Some(cmd) });
                    y += CONTROL_H + TITLE_BELOW;
                }
            }
        }
        if let Some(report) = g.report {
            view.cards.push(CardView { y, h: REPORT_H, report: Some(report) });
            y += REPORT_H + GAP;
            continue;
        }
        let top = y;
        // (a card of tiles - the calibration's, links, a list's choices - and of value headers: framed, its rows 4 px
        // apart)
        let tiles = !g.rows.is_empty()
            && g.rows.iter().all(|r| {
                matches!(r.kind, Kind::Link { .. } | Kind::CalHead { .. } | Kind::CalItem { .. } | Kind::Pick { .. })
            });
        let pad = if tiles { TILE_FRAME } else { CARD_PAD };
        y += pad;
        let n = g.rows.len();
        for (i, row) in g.rows.into_iter().enumerate() {
            let h = row_h(&row);
            let pitch = if tiles && i + 1 < n { h + TILE_FRAME } else { h };
            view.rows.push(RowView { row, y, h });
            y += pitch;
        }
        y += pad;
        view.cards.push(CardView { y: top, h: y - top, report: None });
        y += GAP;
    }
    view.content = (y - GAP).max(0);
    view
}

/// A choice of a list of the settings: its name, a dim line under it, a value face's family to draw its sample in, a
/// theme's colours (its ground, its reading, its lit button, its text), whether it is the current one, and what a
/// tap runs.
#[derive(Clone, Debug, PartialEq)]
pub struct PickView {
    pub name: String,
    pub note: String,
    pub face: String,
    pub swatch: Option<[u32; 4]>,
    pub on: bool,
    pub action: Action,
}

/// The choices of a list.
pub fn picks(app: &App, kind: ListKind) -> Vec<PickView> {
    let pick = |name: &str, note: &str, on: bool, action: Action| PickView {
        name: name.into(),
        note: note.into(),
        face: String::new(),
        swatch: None,
        on,
        action,
    };
    match kind {
        // the functions a user's sensor may read its signal in, each with the unit its points' inputs are in
        ListKind::UserInput(id) => {
            use crate::app::usens::input_name;
            let now = app.usens.get(id).map(|s| s.input);
            opendm858_dmm::core::curve::INPUTS
                .into_iter()
                .map(|f| {
                    let note = format!("in {}", f.unit().symbol());
                    pick(input_name(f), &note, Some(f) == now, Action::UserSensorInputSet(id, f))
                })
                .collect()
        }
        // an entry of the stick's folder, what its menu holds: install an update, rename it, delete it - two taps
        ListKind::FileMenu => {
            let Some(e) = app.files_target_entry() else { return Vec::new() };
            let armed = app.is_armed(crate::app::Armed::FilesDelete);
            let deep = app.files_view.target_deep;
            let gone = if e.dir {
                if deep == 0 {
                    "It is empty".to_string()
                } else {
                    format!("With the {} in it", crate::app::stick_files::count_text(deep))
                }
            } else {
                "From the stick, for good".to_string()
            };
            let mut v = Vec::new();
            if !e.dir && crate::app::stick_files::is_update(&e.name) {
                v.push(pick("Install", "Asks first; the meter restarts with it", false, Action::FilesInstall));
            }
            v.push(pick("Rename", "", false, Action::FilesRename));
            v.push(pick(if armed { "Tap again to delete" } else { "Delete" }, &gone, false, Action::FilesDelete));
            v
        }
        // a measurement of the user's, what its menu holds: edit it (the popup), delete it - two taps
        ListKind::CalMeas(m) => {
            let armed = app.is_armed(crate::app::Armed::CalDelete(m));
            vec![
                pick("Edit", "Its exact value, uncertainty or count", false, Action::CalEdit(m)),
                pick(
                    if armed { "Tap again to delete it" } else { "Delete it" },
                    "This measurement only",
                    false,
                    Action::CalDelete(m),
                ),
            ]
        }
        ListKind::ScpiLanguage => {
            let notes = ["the 34460A, 34461A, 34465A and 34470A", "the classic meter"];
            opendm858_dmm::scpi::Language::ALL
                .iter()
                .zip(notes)
                .map(|(l, note)| pick(l.name(), note, *l == app.programs.language, Action::ScpiLanguageSet(*l)))
                .collect()
        }
        ListKind::Filter => {
            let on = crate::app::filter_name(&app.meter.filter());
            let notes = [
                "by the reading rate",
                "every reading as measured",
                "the mean of the last 10",
                "the mean of the last 50",
                "one reading from every 10",
            ];
            crate::app::FILTERS
                .iter()
                .enumerate()
                .map(|(i, (name, _, _))| {
                    pick(name, notes.get(i).copied().unwrap_or(""), *name == on, Action::FilterSet(i as u8))
                })
                .collect()
        }
        ListKind::Theme => ThemeId::ALL
            .iter()
            .map(|&id| {
                let t = id.theme();
                PickView {
                    swatch: Some([t.bg, t.value, t.btn_on, t.text]),
                    ..pick(id.name(), "", id == app.theme_id, Action::Theme(id))
                }
            })
            .collect(),
        ListKind::ValueFace => app
            .value_faces
            .iter()
            .enumerate()
            .map(|(i, face)| {
                let note = if face == crate::app::DEFAULT_VALUE_FACE {
                    format!("{face}, seven segments")
                } else {
                    face.clone()
                };
                PickView { face: face.clone(), ..pick(face, &note, *face == app.value_face, Action::ValueFaceSet(i)) }
            })
            .collect(),
        ListKind::TrendSpan => {
            // (a span two fingers left between the presets is none of them)
            let on = |s: TrendSpan| s == app.trend.span && app.trend.free.is_none();
            TrendSpan::ALL.iter().map(|&s| pick(s.label(), "", on(s), Action::TrendSpanSet(s))).collect()
        }
        ListKind::Sensor => {
            sensor_choices(app).into_iter().map(|(name, note, a, on)| pick(&name, &note, on, a)).collect()
        }
        ListKind::NtcPreset => {
            use opendm858_dmm::core::sensor::NTC_PRESETS;
            use opendm858_hal::dm858::sensor::ThermistorCurve;
            let p = app.meter.sensor_params();
            // (megohms too: the series reaches 1 Mohm; the keyboards' units stop at kilohms)
            const OHMS: &[(&str, f64)] = &[("M\u{3a9}", 1e6), ("k\u{3a9}", 1e3), ("\u{3a9}", 1.0)];
            let r25 = |r: f64| crate::keyboard::si_text(r, OHMS);
            // YSI's 44000 series on their Steinhart-Hart curves, a +/-0.1 C twin named with its part, the beta that
            // tells the two 10 kohm parts apart; then parts on the beta model
            let ysi = ThermistorCurve::ALL.into_iter().map(|c| {
                let name = c.twin().map_or_else(|| c.part().to_string(), |t| format!("{} / {t}", c.part()));
                let note = format!("{}, B0/50 {} K", r25(c.r25()), c.beta());
                pick(&name, &note, p.ntc_curve == Some(c), Action::NtcCurveSet(c))
            });
            let beta = NTC_PRESETS.iter().enumerate().map(|(i, t)| {
                let note = format!("{}: {}, {} K", t.part, r25(t.r25), t.beta);
                let on = p.ntc_curve.is_none() && t.r25 == p.ntc_r25 && t.beta == p.ntc_beta;
                pick(t.name, &note, on, Action::NtcPresetSet(i as u8))
            });
            ysi.chain(beta).collect()
        }
        ListKind::RtdCurve => {
            use opendm858_hal::dm858::sensor::RtdCurve;
            let now = app.meter.sensor_params().rtd_curve;
            RtdCurve::ALL
                .into_iter()
                .map(|c| {
                    let note = format!("Alpha {}, -200 to {} \u{b0}C", c.alpha(), c.max_c());
                    pick(c.name(), &note, c == now, Action::RtdCurveSet(c))
                })
                .collect()
        }
        ListKind::Range | ListKind::Rate | ListKind::Math => Vec::new(),
    }
}

/// A list of the settings, placed: its rows' room on the screen (x, y, w, h), how high they are together, the choices,
/// and how high each is (a row's sizes: two lines where they carry a note or a face's name).
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsList {
    pub at: Rect,
    pub content: i32,
    pub picks: Vec<PickView>,
    pub pick_h: i32,
}

/// Where the rows of a list end at the latest, and start at the earliest: its panel, `LIST_GAP` around them, stays off
/// the rail's row and inside the screen's 4 px edge.
const SETTINGS_LIST_TOP: i32 = TOP.h + GAP + LIST_GAP;
const SETTINGS_LIST_END: i32 = H - 4 - LIST_GAP;

/// The list `kind` of the settings on show, its pane scrolled `scroll` (its content's offset, 0 or less): under the
/// button that opened it, its rows' right edge on the button's and their panel 8 px under it - two keys wide, three for
/// the themes, the faces and the filters. Where it does not fit under the button and does over it, over it; where it
/// fits neither way, on the side with more room, scrolling.
pub fn settings_list(app: &App, kind: ListKind, scroll: i32) -> Option<SettingsList> {
    let page = app.settings_page()?;
    let view = settings_view(app, page);
    // (under its row's button: a dropdown's, or a measurement's menu)
    let button = view
        .rows
        .iter()
        .find(|r| match &r.row.kind {
            Kind::Drop { list, .. } => *list == kind,
            Kind::CalItem { menu: Some(Action::CalMenu(m)), .. } => ListKind::CalMeas(*m) == kind,
            Kind::FileLine { menu_open: true, .. } => kind == ListKind::FileMenu,
            _ => false,
        })?
        .control()?;
    let (top, bottom) = (button.y + scroll, button.y + scroll + button.h);
    let w = if matches!(
        kind,
        ListKind::Theme
            | ListKind::ValueFace
            | ListKind::Filter
            | ListKind::NtcPreset
            | ListKind::RtdCurve
            | ListKind::ScpiLanguage
            | ListKind::CalMeas(_)
            | ListKind::FileMenu
    ) {
        W3
    } else {
        W2
    }
    .round() as i32;
    let picks = picks(app, kind);
    let pick_h = if picks.iter().any(|p| !p.note.is_empty()) { TILE_TWO } else { TILE_H };
    let full = (picks.len() as i32 * (pick_h + LIST_GAP) - LIST_GAP).max(0);
    // (the rows from the button: 8 px to the panel, its frame)
    let off = GAP + LIST_GAP;
    let below = SETTINGS_LIST_END - (bottom + off);
    let above = top - off - SETTINGS_LIST_TOP;
    let (y, h) = if full <= below {
        (bottom + off, full)
    } else if full <= above {
        (top - off - full, full)
    } else if below >= above {
        (bottom + off, below)
    } else {
        (top - off - above, above)
    };
    Some(SettingsList { at: Rect::new(button.x + button.w - w, y, w, h), content: full, picks, pick_h })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Network pane's Wi-Fi rows: the network's name alone on its line, whatever its length (the signal beside it
    /// pushed a real name off the pane), then the address, then the signal - and no signal row while none is known.
    #[test]
    fn the_network_pane_gives_the_signal_its_own_line() {
        let rows = |app: &App| -> Vec<(String, String)> {
            curtain_pane(app, crate::app::Pane::Network)
                .facts
                .into_iter()
                .map(|(name, value, _)| (name, value))
                .collect()
        };
        let row = |name: &str, value: &str| (name.to_string(), value.to_string());
        let mut app = App::new();
        app.network.pin(Some("192.0.2.10"), Some(("a-rather-long-network-name-5G", "192.0.2.11", Some(-62))));
        let got = rows(&app);
        let at = got.iter().position(|r| r.0 == "Wi-Fi").expect("a Wi-Fi row");
        assert_eq!(
            got[at..at + 3],
            [row("Wi-Fi", "a-rather-long-network-name-5G"), row("", "192.0.2.11"), row("Signal", "2 of 3")]
        );
        // a dongle that reports no signal: the two rows, and nothing made up
        app.network.pin(Some("192.0.2.10"), Some(("lab-net", "192.0.2.11", None)));
        let got = rows(&app);
        assert!(got.contains(&row("Wi-Fi", "lab-net")) && !got.iter().any(|r| r.0 == "Signal"), "{got:?}");
        // Wi-Fi off: one row saying so
        app.network.pin(Some("192.0.2.10"), None);
        let got = rows(&app);
        assert!(got.contains(&row("Wi-Fi", "off")) && !got.iter().any(|r| r.0 == "Signal"), "{got:?}");
    }

    /// The settings' pages as the eye checks them: names at 276, every control ending at 1004 inside its card, rows a
    /// button high, cards 8 px apart, and every row inside the content the pane scrolls through.
    #[test]
    fn the_settings_rows_line_up_in_their_cards() {
        use crate::app::{settings::Sub, SettingsSection};
        let mut app = App::new();
        app.network.pin(Some("192.0.2.10"), Some(("lab-net", "192.0.2.11", Some(-62))));
        app.network.wifi_networks = crate::net::fake_networks();
        app.network.config.wifi_on = true;
        let mut pages: Vec<Page> = SettingsSection::ALL.iter().map(|s| Page::section(*s)).collect();
        pages.extend([Sub::Wired, Sub::Wifi, Sub::Remote, Sub::Programs, Sub::Hardware].map(Page::sub));
        for page in pages {
            app.run(Action::SettingsOpen(page));
            let v = settings_view(&app, page);
            // 8 px between cards, 42 across a title (16 over it, its 18, 8 under it)
            for w in v.cards.windows(2) {
                let gap = w[1].y - (w[0].y + w[0].h);
                assert!(
                    gap == GAP || gap == TITLE_ABOVE + TITLE_H + TITLE_BELOW,
                    "{}: cards {gap} px apart",
                    page.word()
                );
            }
            for r in &v.rows {
                // (tiles and value headers: 48 px, a list's choice with a line under its name 64; a tile's touch is
                // the tile, to its own edge)
                let tile = matches!(
                    r.row.kind,
                    Kind::Link { .. } | Kind::CalHead { .. } | Kind::CalItem { .. } | Kind::Pick { .. }
                );
                let h = if matches!(r.row.kind, Kind::Pick { .. }) && !r.row.note.is_empty() {
                    TILE_TWO
                } else if tile {
                    TILE_H
                } else if r.row.note.is_empty() {
                    56
                } else {
                    72
                };
                assert_eq!(r.h, h, "{}: {}", page.word(), r.row.name);
                let card = v
                    .cards
                    .iter()
                    .find(|c| c.y <= r.y && r.y + r.h <= c.y + c.h)
                    .unwrap_or_else(|| panic!("{}: {} is in no card", page.word(), r.row.name));
                assert!(card.report.is_none());
                if let Some(c) = r.control() {
                    let end = if matches!(
                        r.row.kind,
                        Kind::Link { .. } | Kind::CalItem { menu: None, .. } | Kind::Pick { .. }
                    ) {
                        PANE.x + PANE.w - TILE_FRAME
                    } else {
                        1004
                    };
                    assert_eq!(c.x + c.w, end, "{}: {} ends at {}", page.word(), r.row.name, c.x + c.w);
                    assert!(
                        c.y >= PANE.y + card.y && c.y + c.h <= PANE.y + card.y + card.h,
                        "{}: {} out of its card",
                        page.word(),
                        r.row.name
                    );
                    // centred in the row
                    assert_eq!(
                        (c.y - (PANE.y + r.y)) * 2 + c.h,
                        r.h,
                        "{}: {} off its row's middle",
                        page.word(),
                        r.row.name
                    );
                }
                assert!(r.y + r.h <= v.content, "{}: {} past the content", page.word(), r.row.name);
            }
            let last = v.cards.last().unwrap();
            assert_eq!(last.y + last.h, v.content, "{}", page.word());
        }
    }

    /// The release's notes in the update popup: no line wider than its room (an item's less its indent), an item's
    /// next lines under its first's words, the gaps the design has between blocks.
    #[test]
    fn the_notes_wrap_in_their_room() {
        use crate::app::NoteKind;
        let long = "a word or two that goes on ".repeat(12);
        let blocks = vec![
            (NoteKind::Heading, "Calibration".to_string()),
            (NoteKind::Item, long.clone()),
            (NoteKind::Item, "short".to_string()),
            (NoteKind::Heading, "Fixes".to_string()),
            (NoteKind::Text, long),
        ];
        let (lines, height) = note_layout(&blocks, UPDATE_NOTES.w);
        for l in &lines {
            let (size, medium, indent) = match l.kind {
                2 => (16.0, true, 0),
                1 | 3 => (14.0, false, NOTE_INDENT),
                _ => (14.0, false, 0),
            };
            assert!(
                super::super::glyphs::text_width(&l.text, size, medium) <= (UPDATE_NOTES.w - indent) as f32,
                "{l:?}"
            );
        }
        let kinds: Vec<i32> = lines.iter().map(|l| l.kind).collect();
        assert_eq!(&kinds[..3], [2, 1, 3], "a heading, then an item that goes on to a second line");
        // under a heading 6 px; between items 4; over a heading 14
        assert_eq!(lines[1].y, 22 + 6);
        let short = lines.iter().find(|l| l.text == "short").unwrap();
        let fixes = lines.iter().find(|l| l.text == "Fixes").unwrap();
        assert_eq!(fixes.y, short.y + 20 + 14);
        assert_eq!(height, lines.last().unwrap().y + 20);
    }

    #[test]
    fn a_list_of_the_settings_hangs_under_its_button_or_over_it_and_stays_on_the_screen() {
        use crate::app::SettingsSection;
        let mut app = App::new();
        // the filter's five, two lines each, under its button: rows from 12 px under it (the panel 8 px, its frame 4),
        // their right edge on the button's, tiles 64 px high and 4 apart
        app.run(Action::SettingsOpen(Page::section(SettingsSection::Measurement)));
        let measurement = settings_view(&app, Page::section(SettingsSection::Measurement));
        let b = measurement.rows.iter().find(|r| r.row.name == "Filter").and_then(RowView::control).unwrap();
        let filter = settings_list(&app, ListKind::Filter, 0).unwrap();
        assert_eq!((filter.at.y, filter.at.x + filter.at.w), (b.y + b.h + 12, b.x + b.w));
        assert_eq!((filter.pick_h, filter.content, filter.at.h), (64, 5 * 68 - 4, 5 * 68 - 4));
        app.run(Action::SettingsOpen(Page::section(SettingsSection::Display)));
        // one line each where they carry no note: the spans
        assert_eq!(settings_list(&app, ListKind::TrendSpan, 0).unwrap().pick_h, 48);
        // the fourteen themes fit neither under nor over their button: on the side with more room, scrolling, and
        // never past the screen's foot or over the rail's row
        let themes = settings_list(&app, ListKind::Theme, 0).unwrap();
        assert!(themes.content > themes.at.h, "they scroll");
        assert!(themes.at.y >= 54 && themes.at.y + themes.at.h <= 592, "{:?}", themes.at);
        assert_eq!(themes.at.w, W3.round() as i32);
        // a list follows the pane's scroll
        app.set_value_faces((0..3).map(|i| format!("Face {i}")).collect());
        let faces = settings_list(&app, ListKind::ValueFace, 0).unwrap();
        let faces_scrolled = settings_list(&app, ListKind::ValueFace, -40).unwrap();
        assert_eq!(faces_scrolled.at.y, faces.at.y - 40, "it follows the pane's scroll");
        // many faces: every one on the screen, by scrolling
        for n in [1, 11, 40] {
            app.set_value_faces((0..n).map(|i| format!("Face {i}")).collect());
            let l = settings_list(&app, ListKind::ValueFace, 0).unwrap();
            assert_eq!(l.picks.len(), n);
            assert!(l.at.y >= 54 && l.at.y + l.at.h <= 592, "{n} faces: {:?}", l.at);
            assert_eq!(l.content, n as i32 * 68 - 4, "a face's sample over its name: two lines");
        }
        // not open: no list
        app.run(Action::SettingsToggle);
        assert_eq!(settings_list(&app, ListKind::Theme, 0), None);
    }
}
