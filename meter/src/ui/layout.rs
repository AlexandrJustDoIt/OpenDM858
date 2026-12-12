// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What the screens show and where: the lists, the menu's rows, the buttons of the screens in the body, the update
//! browser and the keyboard's keys, each with its label, its action and its place in the window (1024 x 600). The
//! Slint UI draws them (`bind.rs`), and a tap on one runs its action. The top bar, the read-outs and the function row
//! are laid out in `ui/*.slint` itself.

use opendm858_dmm::{Calculation, Function, Range, Rate};
use opendm858_hal::dm858::range as hw_range;
use opendm858_hal::dm858::sensor::SensorType;
use opendm858_render::Rect;

use crate::app::{full_scale_label, Action, App, ListKind, MenuPage, Pane, Screen, TrendSpan};
use crate::keyboard::KbTarget;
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

fn range_dropdown_items(app: &App) -> Vec<Button> {
    let s = app.meter.settings();
    let (h, mut y) = (LIST_ROW, LIST_TOP);
    let mut out = Vec::new();
    let mut push = |label: String, action: Action, active: bool| {
        out.push(Button { rect: Rect::new(0, y, TOP_LIST_W, h), label, value: String::new(), action, active });
        y += h + GAP;
    };
    push("AUTO".into(), Action::Auto, s.range == Range::Auto);
    for i in 0..hw_range::range_count(s.function.wire()) as u8 {
        push(full_scale_label(s.function, i), Action::Range(i), s.range == Range::Index(i));
    }
    out
}

/// The reading rates, under the rate button.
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

/// The sensor types (TC B..T, RTD, thermistor, user) under the range button in the Sensor function: eleven types in
/// two columns of six rows, from the button's left edge, so the list stays well inside the screen.
fn sensor_dropdown_items(app: &App) -> Vec<Button> {
    let cur = app.meter.settings().sensor_type;
    let col_w = 200;
    SensorType::ALL
        .iter()
        .enumerate()
        .map(|(i, &ty)| Button {
            rect: Rect::new((i % 2) as i32 * (col_w + GAP), LIST_TOP + (i / 2) as i32 * (LIST_ROW + GAP), col_w, LIST_ROW),
            label: ty.name().into(),
            value: String::new(),
            action: Action::SensorTypeSet(ty),
            active: ty == cur,
        })
        .collect()
}

/// The value faces of the Display page (`App::value_faces`), to the left of the settings window as the other lists of
/// the menu: in as many columns as there is room for beside it, and with lower rows, closer together, when there are
/// more faces than those columns hold at the full height, so every face stays on the screen.
fn value_face_dropdown_items(app: &App) -> Vec<Button> {
    let dialog = menu_dialog_rect();
    let (w, top, room) = (MENU_LIST_W, dialog.y + GAP, dialog.h - 2 * GAP);
    let n = app.value_faces.len().max(1);
    let fit = ((room + GAP) / (ROW + GAP)).max(1) as usize;
    let beside = ((dialog.x - 2 * GAP) / (w + GAP)).max(1) as usize;
    let cols = n.div_ceil(fit).min(beside);
    let rows = n.div_ceil(cols);
    let (h, gap) = if rows <= fit { (ROW, GAP) } else { (((room + 2) / rows as i32 - 2).clamp(20, ROW), 2) };
    let x0 = dialog.x - GAP - cols as i32 * (w + GAP);
    app.value_faces
        .iter()
        .enumerate()
        .map(|(i, face)| Button {
            rect: Rect::new(x0 + (i / rows) as i32 * (w + GAP), top + (i % rows) as i32 * (h + gap), w, h),
            label: face.clone(),
            value: String::new(),
            action: Action::ValueFaceSet(i),
            active: *face == app.value_face,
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

/// The bottom function row: one button per mode (mode glyphs, diode and continuity separate, as are
/// frequency and the temperature sensor).
pub(crate) const FN_ROW: [Function; 12] = [
    Function::Dcv,
    Function::Acv,
    Function::Dci,
    Function::Aci,
    Function::Ohm2,
    Function::Ohm4,
    Function::Cap,
    Function::Cont,
    Function::Diode,
    Function::Period,
    Function::Freq,
    Function::Sensor,
];

pub(crate) fn menu_items(app: &App) -> Vec<Button> {
    let Some(page) = app.menu_page() else { return Vec::new() };
    let d = menu_dialog_rect();
    let x = d.x + PAD;
    let w = d.w - 2 * PAD;
    let mut y = d.y + MENU_HEAD;
    let h = ROW;
    let gap = GAP;
    let mut rows: Vec<(String, String, Action, bool)> = Vec::new();
    match page {
        MenuPage::Root => {
            rows.push(("2ND Measurement".into(), if app.second.is_some() { "On" } else { "Off" }.into(), Action::Screen(Screen::Second), app.second.is_some()));
            rows.push(("Limit".into(), if app.limit_on { "On" } else { "Off" }.into(), Action::MenuOpen(MenuPage::Limits), app.limit_on));
            rows.push(("Display".into(), format!("{}%  {}", app.brightness, app.theme_id.name()), Action::MenuOpen(MenuPage::Display), false));
            // the address the meter is reached at - the wired one, else Wi-Fi's - or how it would get one
            let wlan = app.wifi_link();
            let address = match (app.lan_state.up, wlan) {
                (true, _) => app.lan_state.value().to_string(),
                (false, Some(w)) => w.value().to_string(),
                (false, None) => app.net.mode.name().to_string(),
            };
            rows.push(("Network".into(), address, Action::MenuOpen(MenuPage::Network), false));
            rows.push(("System".into(), String::new(), Action::MenuOpen(MenuPage::System), false));
        }
        MenuPage::Network => {
            rows.push(("Ethernet Config".into(), String::new(), Action::MenuOpen(MenuPage::Ethernet), false));
            rows.push(("WiFi Config".into(), if app.net.wifi_on { "On" } else { "Off" }.into(), Action::MenuOpen(MenuPage::Wifi), app.net.wifi_on));
            rows.push(("Refresh Status".into(), String::new(), Action::NetRefresh, false));
        }
        MenuPage::Wifi => {
            rows.push(("WiFi".into(), if app.net.wifi_on { "On" } else { "Off" }.into(), Action::WifiToggle, app.net.wifi_on));
            rows.push((
                "SSID".into(),
                if app.net.wifi_ssid.is_empty() { "\u{2014}".to_string() } else { app.net.wifi_ssid.clone() },
                Action::WifiSsidDropdown,
                false,
            ));
            rows.push((
                "Password".into(),
                if app.net.wifi_psk.is_empty() { "\u{2014}".to_string() } else { "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}".to_string() },
                Action::KbOpen(KbTarget::WifiPsk),
                false,
            ));
            rows.push((
                "WLAN IP".into(),
                app.wlan_state.as_ref().map(|w| w.value().to_string()).unwrap_or_else(|| "no dongle".into()),
                Action::NetRefresh,
                false,
            ));
            rows.push(("Apply".into(), String::new(), Action::NetApply, false));
        }
        MenuPage::Display => {
            rows.push(("Brightness".into(), format!("{}%", app.brightness), Action::BrightnessSlider, false));
            rows.push(("Value font".into(), app.value_face.clone(), Action::ValueFaceDropdown, false));
            rows.push(("Theme".into(), app.theme_id.name().into(), Action::ThemeDropdown, false));
            rows.push(("Trend span".into(), app.trend.span.label().into(), Action::TrendSpanDropdown, false));
            rows.push(("Trend scale".into(), app.trend.scale.name().into(), Action::TrendScaleDropdown, false));
            rows.push(("Filter".into(), crate::app::filter_name(&app.meter.filter()), Action::FilterDropdown, false));
        }
        MenuPage::System => {
            rows.push(("AD1 Chop".into(), if app.meter.settings().chop { "On" } else { "Off" }.into(), Action::ChopToggle, app.meter.settings().chop));
            rows.push(("Beeper".into(), if app.beeper { "On" } else { "Off" }.into(), Action::Beeper, app.beeper));
            rows.push(("Boot Default".into(), if app.boot_default { "OpenDM858" } else { "Stock" }.into(), Action::BootDefaultToggle, app.boot_default));
            rows.push(("Continuity Threshold".into(), format!("{:.3} \u{3a9}", app.cont_threshold), Action::KbOpen(KbTarget::ContThreshold), false));
            rows.push(("Remote control".into(), if app.remote_on { "On" } else { "Off" }.into(), Action::RemoteToggle, app.remote_on));
            rows.push(("Reboot".into(), String::new(), Action::Reboot, false));
            let offer = app.ota.release().map_or(String::new(), |r| format!("{} available", r.version));
            rows.push(("Updates".into(), offer, Action::MenuOpen(MenuPage::Updates), false));
            rows.push(("Hardware".into(), String::new(), Action::MenuOpen(MenuPage::Hardware), false));
            rows.push(("About".into(), String::new(), Action::About, false));
        }
        MenuPage::Hardware => {
            let s = &app.sys;
            rows.push(("CPU".into(), s.cpu(), Action::Nop, false));
            rows.push(("SoC temperature".into(), s.temp(), Action::Nop, false));
            rows.push(("Memory".into(), s.mem(), Action::Nop, false));
            rows.push(("Storage /data".into(), s.data(), Action::Nop, false));
            rows.push(("Uptime".into(), s.uptime(), Action::Nop, false));
            rows.push(("WiFi signal".into(), s.wifi(), Action::Nop, false));
            let clock = if app.clock_is_set() { app.local().time() } else { "not set".to_string() };
            rows.push(("Clock".into(), clock, Action::MenuOpen(MenuPage::Clock), false));
        }
        MenuPage::Clock => {
            // the meter's own time: a row each for the date and the time, which a tap sets by hand (a meter that is
            // never on a network), and its offset from UTC
            let s = &app.sys;
            let (set, now) = (app.clock_is_set(), app.local());
            let or_unset = |text: String| if set { text } else { "not set".to_string() };
            rows.push(("Date".into(), or_unset(format!("{}, {}", now.date(), now.long_date().split(' ').next().unwrap_or(""))), Action::KbOpen(KbTarget::Date), false));
            rows.push(("Time".into(), or_unset(now.time()), Action::KbOpen(KbTarget::Time), false));
            rows.push(("UTC offset".into(), crate::app::offset_text(app.utc_offset_min), Action::KbOpen(KbTarget::UtcOffset), false));
            rows.push(("Time sync".into(), s.time_sync(), Action::Nop, false));
            rows.push(("Time server".into(), s.time_server(), Action::Nop, false));
            rows.push(("Counter clock".into(), s.counter_clock(), Action::Nop, false));
        }
        MenuPage::Updates => {
            let o = &app.ota;
            rows.push(("Installed".into(), crate::ota::Version::running().to_string(), Action::Nop, false));
            rows.push(("Channel".into(), o.channel.name().into(), Action::UpdateChannelDropdown, false));
            rows.push(("Check at start".into(), if o.at_start { "On" } else { "Off" }.into(), Action::UpdateAtStartToggle, o.at_start));
            rows.push(("Check now".into(), o.status(), Action::UpdateCheck, false));
            if let Some(r) = o.release() {
                let size = format!("{:.1} MB", r.gel.size as f64 / 1e6);
                rows.push((format!("Download {}", r.version), size, Action::UpdateDownload, true));
                rows.push(("What's new".into(), r.date.clone(), Action::UpdateNotes, false));
            }
            rows.push(("From USB stick".into(), String::new(), Action::UpdateBrowse, false));
        }
        MenuPage::Ethernet => {
            // the wired network: the same row style as WiFi Config
            rows.push(("Mode".into(), app.net.mode.name().into(), Action::NetModeToggle, false));
            rows.push(("IP address".into(), app.net.ip.clone(), Action::KbOpen(KbTarget::Ip), false));
            rows.push(("Subnet mask".into(), app.net.mask.clone(), Action::KbOpen(KbTarget::Mask), false));
            rows.push(("Gateway".into(), app.net.gw.clone(), Action::KbOpen(KbTarget::Gw), false));
            rows.push(("DNS server".into(), app.net.dns.clone(), Action::KbOpen(KbTarget::Dns), false));
            rows.push(("SSH".into(), if app.net.ssh_enabled { "On" } else { "Off" }.into(), Action::NetSshToggle, app.net.ssh_enabled));
            rows.push(("Apply".into(), String::new(), Action::NetApply, false));
            rows.push(("LAN IP".into(), app.lan_state.value().to_string(), Action::NetRefresh, false));
        }
        MenuPage::Limits => {
            let status = match app.limit_pass { Some(true) => "PASS", Some(false) => "FAIL", None => "---" };
            rows.push(("Limit test".into(), if app.limit_on { "On" } else { "Off" }.into(), Action::LimitToggle, app.limit_on));
            rows.push(("Low".into(), format!("{}", app.limit_lo), Action::KbOpen(KbTarget::LimitLo), false));
            rows.push(("High".into(), format!("{}", app.limit_hi), Action::KbOpen(KbTarget::LimitHi), false));
            rows.push(("Result".into(), status.into(), Action::Nop, matches!(app.limit_pass, Some(true))));
        }
    }
    // a page longer than the dialog scrolls (ui/overlays.slint)
    let mut out = Vec::new();
    for (label, value, action, active) in rows {
        out.push(Button { rect: Rect::new(x, y, w, h), label, value, action, active });
        y += h + gap;
    }
    out
}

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
                    let thr = format!("THR\n{:.0}\u{3a9}", app.cont_threshold);
                    let items = vec![
                        item("\u{2212}", Action::ContThresholdDown, false),
                        item("+", Action::ContThresholdUp, false),
                        item(&thr, Action::ContThresholdUp, true),
                        item("Back", Action::Back, false),
                    ];
                    grid(items, 2, 2, page_area(TITLE))
                }
                Function::Sensor => {
                    let cur = s.sensor_type;
                    let mut items: Vec<Button> =
                        SensorType::ALL.iter().map(|&ty| item(ty.name(), Action::SensorTypeSet(ty), ty == cur)).collect();
                    items.push(item("Back", Action::Back, false));
                    grid(items, 4, 4, page_area(TITLE))
                }
                _ => grid(vec![item("Back", Action::Back, false)], 1, 1, PAGE_FOOT),
            }
        }
        Screen::Math => {
            let c = app.meter.calculation();
            let mut items: Vec<Button> = Calculation::ALL.iter().filter(|&&x| x != Calculation::Pf).map(|&x| item(x.name(), Action::Calc(x), x == c)).collect();
            items.push(item("Clear", Action::TrendClear, false));
            items.push(item("ZERO", Action::Zero, false));
            items.push(item("Back", Action::Back, false));
            // the statistics take the top strip, the calculations sit below
            grid(items, 4, 3, page_area(116))
        }
        Screen::Trigger => {
            let holding = app.meter.is_holding();
            grid(vec![
                item("Auto Trig", Action::Run, !holding),
                item("Single", Action::Single, false),
                item("Hold", Action::RunHold, holding),
                item("Back", Action::Back, false),
            ], 2, 2, page_area(TITLE))
        }
        Screen::Second => {
            let on = app.second.as_ref().map(|s| s.meter.settings().function);
            let mut items = vec![item("Off", Action::Second(None), on.is_none())];
            items.extend(Function::ALL.iter().map(|&f| item(f.name(), Action::Second(Some(f)), on == Some(f))));
            items.push(item("Back", Action::Back, false));
            grid(items, 4, 4, page_area(TITLE))
        }
        Screen::About => grid(vec![item("Back", Action::Back, false)], 1, 1, PAGE_FOOT),
        // the notes page has its own Back (ui/pages.slint)
        Screen::Browse | Screen::Notes => Vec::new(),
    }
}

/// The popup of a newer release (ui/overlays.slint `UpdateDialog`): a box in the middle of the screen.
pub(crate) const UPDATE_DIALOG: Rect = Rect::new((W - 600) / 2, 140, 600, 270);

/// The popup's buttons along its bottom: Later, What's new, Download - Later alone while it downloads.
pub fn update_popup_items(app: &App) -> Vec<Button> {
    let d = UPDATE_DIALOG;
    let area = Rect::new(d.x + 20, d.y + d.h - 20 - 54, d.w - 40, 54);
    let items = if matches!(app.ota.busy, crate::app::OtaBusy::Downloading(..)) {
        vec![item("Later", Action::UpdateLater, false)]
    } else {
        vec![
            item("Later", Action::UpdateLater, false),
            item("What's new", Action::UpdateNotes, false),
            item("Download", Action::UpdateDownload, true),
        ]
    };
    let n = items.len() as i32;
    grid(items, n, 1, area)
}

/// The keyboard sheet along the bottom of the screen (ui/pages.slint `KeyboardSheet`): inside its padding the line it
/// types into, a button high, then the keys - five rows of them a button high each on the letters' page.
const KEYBOARD: Rect = Rect::new(4, H - 4 - 336, W - 8, 336);

/// The keys of the keyboard sheet, shared by its drawing and its hit test.
pub(crate) fn keyboard_keys(app: &App) -> Vec<Button> {
    let Some(kb) = app.keyboard() else { return Vec::new() };
    let r = KEYBOARD;
    let top = PAD + ROW + GAP;
    kb.buttons(Rect::new(r.x + PAD, r.y + top, r.w - 2 * PAD, r.h - top - PAD))
}

/// The networks the dongle sees, as a list of the menu, with a manual-entry row at the end. The scan lists the
/// networks in its own order (strongest first on the meter); more than the screen holds scroll.
pub fn wifi_ssid_items(app: &App) -> Vec<Button> {
    let mut entries: Vec<(String, Action, bool)> = app
        .wifi_networks
        .iter()
        .enumerate()
        .map(|(i, ssid)| (ssid.clone(), Action::WifiSsidSet(i), *ssid == app.net.wifi_ssid))
        .collect();
    entries.push(("Enter manually\u{2026}".into(), Action::KbOpen(KbTarget::WifiSsid), false));
    menu_list(entries)
}

/// How wide a list of the menu is.
const MENU_LIST_W: i32 = 220;

/// A list opened from a menu page: its rows left of the menu's dialog, from the dialog's top, in a panel that reaches
/// 8 px around them and ends 8 px before the dialog (`DropList` in ui/overlays.slint).
fn menu_list(entries: Vec<(String, Action, bool)>) -> Vec<Button> {
    let dialog = menu_dialog_rect();
    let x = dialog.x - 2 * GAP - MENU_LIST_W;
    entries
        .into_iter()
        .enumerate()
        .map(|(i, (label, action, active))| Button {
            rect: Rect::new(x, dialog.y + GAP + i as i32 * (ROW + GAP), MENU_LIST_W, ROW),
            label,
            value: String::new(),
            action,
            active,
        })
        .collect()
}

/// The theme list: of the Display settings page, or of the curtain's Theme tile - there over the messages' place,
/// from its left edge and its top (public for the tests).
pub fn theme_dropdown_items(app: &App) -> Vec<Button> {
    let mut rows = menu_list(ThemeId::ALL.iter().map(|&id| (id.name().to_string(), Action::Theme(id), id == app.theme_id)).collect());
    if app.curtain().is_some() {
        for (i, b) in rows.iter_mut().enumerate() {
            b.rect = Rect::new(CURTAIN_RIGHT + GAP, CURTAIN_ROWS + GAP + i as i32 * (ROW + GAP), MENU_LIST_W, ROW);
        }
    }
    rows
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

/// What stands in the way of the specification, in a word: the reading card's own (`App::uncertainty`), or that it
/// applies.
fn accuracy_state(app: &App) -> (String, bool) {
    match app.uncertainty().why {
        "Warming up" => ("Warming up".into(), true),
        "Uncalibrated" => ("No calibration".into(), true),
        _ => ("1-year spec applies".into(), false),
    }
}

/// `n viewers`, as a person says it.
fn viewers(n: usize) -> String {
    format!("{n} viewer{}", if n == 1 { "" } else { "s" })
}

/// The curtain's twelve tiles: the six switches, then the six status tiles, each row by row.
pub fn curtain_tiles(app: &App) -> Vec<Tile> {
    let pane = app.curtain_shown().flatten();
    let stick = app.stick();
    let tile = |icon, name, state: String, action| Tile { icon, name, state, on: false, open: false, opens: false, warn: false, off: false, action };
    let status = |icon, name, state: String, p: Pane| Tile { open: pane == Some(p), opens: true, ..tile(icon, name, state, Action::CurtainPane(p)) };
    let no_stick = || "No USB stick".to_string();
    let remote = match (&app.remote_controller, app.remote_on) {
        (_, false) => "Blocked".to_string(),
        (Some(who), true) => format!("{who} in control"),
        (None, true) => format!("Allowed, {}", viewers(app.remote_viewers)),
    };
    let (accuracy, warn) = accuracy_state(app);
    let lan = &app.lan_state;
    let wlan = app.wifi_link();
    let network = match (lan.up && !lan.ip.is_empty(), wlan) {
        (true, Some(_)) => format!("{}\nWi-Fi {}", lan.ip, app.net.wifi_ssid),
        (true, None) => lan.ip.clone(),
        (false, Some(w)) => format!("Wi-Fi {}\n{}", app.net.wifi_ssid, w.ip),
        (false, None) => "Not connected".to_string(),
    };
    let running = crate::ota::Version::running();
    let software = match (app.ota.release(), app.ota.status().as_str()) {
        (Some(r), _) => format!("{} is on offer", r.version),
        (None, "up to date") => format!("{running}, up to date"),
        (None, _) => running.to_string(),
    };
    vec![
        Tile { on: app.beeper, ..tile((0, 2), "Beeper", if app.beeper { "On" } else { "Off" }.into(), Action::Beeper) },
        // (locked, the panel's fingers do not reach it: the remote page's do, and unlock)
        Tile {
            on: app.touch_lock,
            ..tile((1, 2), "Touch lock", if app.touch_lock { "On" } else { "Off" }.into(), if app.touch_lock { Action::TouchUnlock } else { Action::TouchLock })
        },
        Tile { off: stick.is_none(), ..tile((2, 2), "Screenshot", if stick.is_some() { "To the USB stick".into() } else { no_stick() }, Action::Screenshot) },
        Tile {
            on: app.is_logging(),
            off: stick.is_none() && !app.is_logging(),
            ..tile((3, 2), "Logging", app.log_text().unwrap_or_else(|| if stick.is_some() { "Off".into() } else { no_stick() }), Action::LogToggle)
        },
        Tile { opens: true, ..tile((4, 2), "Theme", app.theme_id.name().to_string(), Action::ThemeDropdown) },
        Tile { on: app.remote_on, ..tile((5, 2), "Remote control", remote, Action::RemoteToggle) },
        Tile { warn, ..status((7, 2), "Accuracy", accuracy, Pane::Accuracy) },
        status(if wlan.is_some() && !lan.up { (1, 3) } else { (8, 2) }, "Network", network, Pane::Network),
        status((9, 2), "USB stick", stick.as_ref().map_or("None".into(), |s| s.free_text()), Pane::Usb),
        status((10, 2), "Software", software, Pane::Software),
        status((11, 2), "Power", format!("On for {}", app.running_text()), Pane::Power),
        Tile { opens: true, ..tile((0, 3), "All settings", "Menu".into(), Action::MenuToggle) },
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

/// The address the remote page is at: the wire's, else Wi-Fi's.
pub fn remote_address(app: &App) -> Option<String> {
    let up = |l: &crate::net::LinkStatus| (l.up && !l.ip.is_empty()).then(|| l.ip.clone());
    up(&app.lan_state).or_else(|| app.wifi_link().and_then(up))
}

/// What a pane of the curtain shows.
pub fn curtain_pane(app: &App, pane: Pane) -> PaneView {
    let fact = |name: &str, value: String| (name.to_string(), value, false);
    let mut v = PaneView::default();
    match pane {
        Pane::Accuracy => {
            let (state, warn) = accuracy_state(app);
            v.facts.push(("State".into(), if warn { state } else { "The 1-year spec applies".into() }, warn));
            let model = match opendm858_hal::dm858::model::model() {
                opendm858_hal::dm858::model::Model::DM858 => "DM858",
                opendm858_hal::dm858::model::Model::DM858E => "DM858E",
            };
            v.facts.push(fact("Spec in use", format!("{model} data sheet, 1 year, 23 \u{b1} 5 \u{b0}C")));
            let w = &app.warmup;
            if let Some(c) = w.temperature() {
                let drift = match w.drift_c_per_min() {
                    Some(d) if d.abs() >= 0.05 => format!(", {} {:.1} \u{b0}C a minute", if d > 0.0 { "rising" } else { "falling" }, d.abs()),
                    Some(_) => ", steady".into(),
                    None => String::new(),
                };
                v.facts.push(fact("Inside", format!("{c:.1} \u{b0}C{drift}")));
            }
            v.facts.push(fact("Running", app.running_text()));
            let cal = app.meter.snapshot().config.map(|c| c.cal.0).filter(|id| *id != 0);
            v.facts.push(match cal {
                Some(id) => fact("Calibration", format!("the meter's own, id {id:08X}")),
                None => ("Calibration".into(), "none: a nominal scale".into(), true),
            });
        }
        Pane::Network => {
            let lan = &app.lan_state;
            let wlan = app.wifi_link();
            match remote_address(app) {
                Some(ip) => {
                    v.facts.push(fact("LAN", if lan.up && !lan.ip.is_empty() { lan.ip.clone() } else { "no cable".into() }));
                    // Wi-Fi: its network, its address under it, and the signal as the rail's arcs count it - on a
                    // line of its own: beside a name of any length it was cut off
                    v.facts.push(fact("Wi-Fi", wlan.map_or("off".into(), |_| app.net.wifi_ssid.clone())));
                    if let Some(w) = wlan {
                        v.facts.push(fact("", w.ip.clone()));
                        if app.wifi_dbm().is_some() {
                            v.facts.push(fact("Signal", format!("{} of 3", app.wifi_bars())));
                        }
                    }
                    v.facts.push(fact("Remote page", format!("http://{ip}")));
                    let watching = match (&app.remote_controller, app.remote_on) {
                        (Some(who), true) => format!("{}, {who} in control", app.remote_viewers),
                        _ => app.remote_viewers.to_string(),
                    };
                    v.facts.push(fact("Viewers", watching));
                    v.qr = Some(format!("http://{ip}"));
                }
                None => v.note = "No network. Plug in a cable, or join a Wi-Fi network.".into(),
            }
            v.commands.push(("SETTINGS".into(), Action::MenuOpen(MenuPage::Network), false));
        }
        Pane::Usb => match app.stick() {
            Some(s) => {
                v.facts.push(fact("Name", if s.name.is_empty() { "none".into() } else { s.name.clone() }));
                v.facts.push(fact("Free", s.room_text()));
                v.facts.push(fact("Saved here", "screenshots and logs, in OpenDM858".into()));
                v.commands.push(("EJECT".into(), Action::UsbEject, false));
            }
            None => v.note = "No USB stick. Screenshots and logs are saved to one: put a stick in to take them.".into(),
        },
        Pane::Software => {
            let running = crate::ota::Version::running();
            v.facts.push(fact("Running", format!("OpenDM858 {running}")));
            v.facts.push(fact("Newest", match app.ota.release() {
                Some(r) => format!("{}, on offer", r.version),
                None => app.ota.status(),
            }));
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
            let armed = app.power_armed.map(|(down, _)| down);
            v.commands.push((if armed == Some(false) { "CONFIRM RESTART" } else { "RESTART" }.into(), Action::PowerRestart, armed == Some(false)));
            v.commands.push((if armed == Some(true) { "CONFIRM SHUT DOWN" } else { "SHUT DOWN" }.into(), Action::PowerDown, armed == Some(true)));
        }
    }
    v
}

/// The settings dialog (ui/overlays.slint `MenuDialog`): the body's right end, as high as the body. Its head - the
/// page's name between the way back and Close - is a button high inside 8 px; its rows are buttons 8 px apart.
pub(crate) const MENU_HEAD: i32 = GAP + ROW + GAP;
pub(crate) const MENU_PITCH: i32 = ROW + GAP;

fn menu_dialog_rect() -> Rect {
    Rect::new(BODY.x + BODY.w - 430, BODY.y, 430, BODY.h)
}

/// The room the menu's rows have in the dialog: its Flickable (ui/overlays.slint).
pub(crate) fn menu_rows_area() -> Rect {
    let d = menu_dialog_rect();
    Rect::new(d.x, d.y + MENU_HEAD, d.w, d.h - MENU_HEAD - GAP)
}

/// The update browser's listing: where its entries are, as its Flickable (ui/pages.slint). A folder with more than
/// it holds scrolls.
pub(crate) fn browse_area() -> Rect {
    let d = menu_dialog_rect();
    Rect::new(d.x + PAD, d.y + MENU_HEAD, d.w - 2 * PAD, d.h - MENU_HEAD - PAD)
}

/// The items of an open list (public for the tests).
pub fn list_items(app: &App, kind: ListKind) -> Vec<Button> {
    match kind {
        ListKind::Range => range_dropdown_items(app),
        ListKind::Rate => rate_dropdown_items(app),
        ListKind::Sensor => sensor_dropdown_items(app),
        ListKind::ValueFace => value_face_dropdown_items(app),
        ListKind::Theme => theme_dropdown_items(app),
        ListKind::WifiSsid => wifi_ssid_items(app),
        ListKind::TrendSpan => menu_list(
            TrendSpan::ALL.iter().map(|&s| (s.label().to_string(), Action::TrendSpanSet(s), s == app.trend.span)).collect(),
        ),
        ListKind::TrendScale => menu_list(
            crate::app::TrendScale::ALL
                .iter()
                .map(|&s| (s.name().to_string(), Action::TrendScaleSet(s), s == app.trend.scale))
                .collect(),
        ),
        ListKind::UpdateChannel => menu_list(
            crate::ota::Channel::ALL
                .iter()
                .map(|&c| (c.name().to_string(), Action::UpdateChannelSet(c), c == app.ota.channel))
                .collect(),
        ),
        ListKind::Filter => {
            let on = crate::app::filter_name(&app.meter.filter());
            menu_list(
                crate::app::FILTERS
                    .iter()
                    .enumerate()
                    .map(|(i, (name, _, _))| (name.to_string(), Action::FilterSet(i as u8), *name == on))
                    .collect(),
            )
        }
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
        while s.ends_with('0') { s.pop(); }
        if s.ends_with('.') { s.pop(); }
    }
    format!("{sign}{s}")
}

/// The multiplier of a unit's SI prefix ("mV" -> 1e-3): display units to base units.
pub(crate) fn unit_mul(unit: &str) -> f64 {
    if unit.starts_with('M') { 1e6 }
    else if unit.starts_with('k') { 1e3 }
    else if unit.starts_with('m') { 1e-3 }
    else if unit.starts_with('\u{b5}') || unit.starts_with('u') { 1e-6 }
    else if unit.starts_with('n') { 1e-9 }
    else if unit.starts_with('p') { 1e-12 }
    else { 1.0 }
}

pub(crate) fn fmt_seconds(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 { return "---".to_string(); }
    let (scaled, prefix) = if v >= 1.0 { (v, "") }
        else if v >= 1e-3 { (v * 1e3, "m") }
        else if v >= 1e-6 { (v * 1e6, "\u{b5}") }
        else if v >= 1e-9 { (v * 1e9, "n") }
        else { (v * 1e12, "p") };
    let digits = if scaled >= 100.0 { 2 } else if scaled >= 10.0 { 3 } else { 4 };
    format!("{scaled:.digits$} {prefix}s")
}

/// The update file browser listing: the current directory of the USB stick. The first cell
/// goes up, the last closes; tapping an update file asks for confirmation.
pub fn browse_items(app: &App) -> Vec<Button> {
    let area = browse_area();
    // names are long (opendm858-p10-stock-recovery-19700101-003445.img): keep the head and
    // the extension so the cells stay readable instead of overlapping
    let fit = |name: &str| -> String {
        const MAX: usize = 22;
        if name.chars().count() <= MAX {
            name.to_string()
        } else {
            let head: String = name.chars().take(MAX - 7).collect();
            let tail: String = name.chars().skip(name.chars().count() - 6).collect();
            format!("{head}\u{2026}{tail}")
        }
    };
    let mut items = vec![item("..", Action::BrowseUp, false)];
    for (i, (name, is_dir)) in app.browse_entries.iter().enumerate() {
        let label = if *is_dir { format!("{}/", fit(name)) } else { fit(name) };
        items.push(item(&label, Action::BrowseEntry(i), false));
    }
    items.push(item("Close", Action::BrowseCancel, false));
    grid(items, 2, 8, area)
}

/// Install / cancel over the listing.
pub fn browse_confirm_items() -> Vec<Button> {
    let d = menu_dialog_rect();
    let area = Rect::new(d.x + 40, d.y + d.h / 2 + 10, d.w - 80, 52);
    grid(vec![
        item("Install", Action::BrowseConfirm, true),
        item("Cancel", Action::BrowseCancel, false),
    ], 2, 1, area)
}

/// The core's statistics since the last clear, as the read-out shows values (REL subtracted); `None` while there is no
/// reading.
pub(crate) fn trend_stats(app: &App) -> Option<opendm858_dmm::core::stats::Welford> {
    let s = app.meter.statistics().shifted(app.trend_offset()).welford();
    (s.n > 0).then_some(s)
}

/// What the About page lists: what runs here and how it is set.
pub(crate) fn about_rows(app: &App) -> Vec<(String, String)> {
    let model = opendm858_hal::dm858::model::model();
    let serial = opendm858_hal::dm858::model::serial();
    let mode = if app.meter.is_sim() { "simulated front end" } else { "hardware front end" };
    vec![
        ("Firmware".to_string(), format!("OpenDM858 {}", env!("CARGO_PKG_VERSION"))),
        ("Build".to_string(), env!("OPENDM858_GIT").to_string()),
        ("Model".to_string(), format!("{} (MODEL = {})", model.name(), model.stock_code())),
        ("Serial".to_string(), if serial.is_empty() { "\u{2014}".to_string() } else { serial.to_string() }),
        ("Front end".to_string(), mode.to_string()),
        ("Value font".to_string(), app.value_face.clone()),
        ("Theme".to_string(), app.theme_id.name().to_string()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Network pane's Wi-Fi rows: the network's name alone on its line, whatever its length (the signal beside it
    /// pushed a real name off the pane), then the address, then the signal - and no signal row while none is known.
    #[test]
    fn the_network_pane_gives_the_signal_its_own_line() {
        let rows = |app: &App| -> Vec<(String, String)> {
            curtain_pane(app, crate::app::Pane::Network).facts.into_iter().map(|(name, value, _)| (name, value)).collect()
        };
        let row = |name: &str, value: &str| (name.to_string(), value.to_string());
        let mut app = App::new();
        app.pin_net(Some("192.0.2.10"), Some(("a-rather-long-network-name-5G", "192.0.2.11", Some(-62))));
        let got = rows(&app);
        let at = got.iter().position(|r| r.0 == "Wi-Fi").expect("a Wi-Fi row");
        assert_eq!(got[at..at + 3], [row("Wi-Fi", "a-rather-long-network-name-5G"), row("", "192.0.2.11"), row("Signal", "2 of 3")]);
        // a dongle that reports no signal: the two rows, and nothing made up
        app.pin_net(Some("192.0.2.10"), Some(("lab-net", "192.0.2.11", None)));
        let got = rows(&app);
        assert!(got.contains(&row("Wi-Fi", "lab-net")) && !got.iter().any(|r| r.0 == "Signal"), "{got:?}");
        // Wi-Fi off: one row saying so
        app.pin_net(Some("192.0.2.10"), None);
        let got = rows(&app);
        assert!(got.contains(&row("Wi-Fi", "off")) && !got.iter().any(|r| r.0 == "Signal"), "{got:?}");
    }

    #[test]
    fn every_value_face_stays_on_the_screen() {
        let mut app = App::new();
        for n in [1, 11, 12, 22, 40] {
            app.set_value_faces((0..n).map(|i| format!("Face {i}")).collect());
            let items = list_items(&app, ListKind::ValueFace);
            assert_eq!(items.len(), n);
            for b in &items {
                let r = b.rect;
                assert!(r.x >= 0 && r.y >= TOP.h && r.x + r.w <= W && r.y + r.h <= H - BOTTOM.h, "{n} faces: {b:?}");
            }
            for (i, a) in items.iter().enumerate() {
                assert!(items[i + 1..].iter().all(|b| !overlap(a.rect, b.rect)), "{n} faces: {} overlaps", a.label);
            }
        }
    }

    fn overlap(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }
}
