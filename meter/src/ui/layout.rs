// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What the screens show and where: the lists, the menu's rows, the buttons of the screens in the body, the update
//! browser and the keyboard's keys, each with its label, its action and its place in the window (1024 x 600). The
//! Slint UI draws them (`bind.rs`), and a tap on one runs its action. The top bar, the read-outs and the function row
//! are laid out in `ui/*.slint` itself.

use opendm858_dmm::{Calculation, Function, Range, Rate};
use opendm858_hal::dm858::range as hw_range;
use opendm858_hal::dm858::sensor::{fmt_ohm, SensorType, NTC_PRESETS};
use opendm858_render::Rect;

use crate::app::{full_scale_label, Action, App, ListKind, MenuPage, Screen, ValueFont};
use crate::keyboard::KbTarget;
use crate::theme::ThemeId;

pub const W: i32 = 1024;
pub const H: i32 = 600;

const TOP: Rect = Rect::new(0, 0, W, 60);
const BOTTOM: Rect = Rect::new(0, H - 68, W, 68);
const BODY: Rect = Rect::new(12, TOP.h + 8, W - 24, H - TOP.h - BOTTOM.h - 16);
const GAP: i32 = 8;

/// A control: where it is, what it says (a second line after a newline), its value (a menu row's setting), what a
/// tap runs, and whether it is the current choice.
#[derive(Clone, Debug, PartialEq, Eq)]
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

/// The lists of the top bar's range and rate buttons hang under their button and take its place and width there
/// (`DropList` in ui/overlays.slint): their items are placed from the button's left edge (x 0) and as wide as the
/// list, one column.
const TOP_LIST_W: i32 = 120;

fn range_dropdown_items(app: &App) -> Vec<Button> {
    let s = app.meter.settings();
    // the items read like the top bar's buttons, 1.5 times their height
    let (h, mut y) = (54, TOP.h + 2);
    let mut out = Vec::new();
    let mut push = |label: String, action: Action, active: bool| {
        out.push(Button { rect: Rect::new(0, y, TOP_LIST_W, h), label, value: String::new(), action, active });
        y += h + 2;
    };
    if s.function == Function::Cont {
        // continuity has one range: its list is the beep threshold (THR), the usual ones and the one set by hand
        for ohm in crate::app::cont_threshold_list(app.cont_threshold) {
            let cur = (ohm - app.cont_threshold).abs() < 1e-9;
            push(crate::app::ohm_text(ohm), Action::ContThresholdSet((ohm * 1000.0).round() as u32), cur);
        }
        push("Custom".into(), Action::KbOpen(KbTarget::ContThreshold), false);
        return out;
    }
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
            rect: Rect::new(0, TOP.h + 2 + i as i32 * 56, TOP_LIST_W, 54),
            label: rate.word().to_uppercase(),
            value: String::new(),
            action: Action::RateSet(rate),
            active: rate == cur,
        })
        .collect()
}

/// The sensors as the lists offer them: the thermocouples, the RTD, the 1N4148, the popular NTCs, an NTC of one's
/// own (R25 and B on the Sensor settings page) and User - (label, action, active).
fn sensor_choices(app: &App) -> Vec<(String, Action, bool)> {
    let s = app.meter.settings();
    let ty = s.sensor_type;
    let ntc_on = ty == SensorType::Thermistor;
    let mut v: Vec<(String, Action, bool)> = SensorType::ALL
        .iter()
        .filter(|t| t.is_tc() || matches!(t, SensorType::Rtd | SensorType::Diode))
        .map(|&t| (t.name().to_string(), Action::SensorTypeSet(t), t == ty))
        .collect();
    let preset = s.ntc.preset();
    for (i, p) in NTC_PRESETS.iter().enumerate() {
        v.push((p.name.to_string(), Action::NtcPreset(i as u8), ntc_on && preset == Some(p)));
    }
    v.push(("NTC custom...".into(), Action::NtcPreset(255), ntc_on && preset.is_none()));
    v.push((SensorType::User.name().into(), Action::SensorTypeSet(SensorType::User), ty == SensorType::User));
    v
}

/// The sensors under the range button in the Sensor function: twenty-one in two columns of eleven rows (down to
/// y 588 of 600), from the button's left edge, so the list stays inside the screen.
fn sensor_dropdown_items(app: &App) -> Vec<Button> {
    let col_w = 250;
    sensor_choices(app)
        .into_iter()
        .enumerate()
        .map(|(i, (label, action, active))| Button {
            rect: Rect::new((i % 2) as i32 * (col_w + 8), TOP.h + 2 + (i / 2) as i32 * 48, col_w, 46),
            label,
            value: String::new(),
            action,
            active,
        })
        .collect()
}

/// The value faces of the Display page (`App::value_faces`), to the left of the settings window: in as many columns
/// as there is room for beside it, and with lower rows when there are more faces than those columns hold at the
/// full height, so every face stays on the screen.
fn value_face_dropdown_items(app: &App) -> Vec<Button> {
    let dialog = menu_dialog_rect();
    let (w, gap) = (220, 2);
    let n = app.value_faces.len().max(1);
    let fit = ((dialog.h + gap) / (40 + gap)).max(1) as usize;
    let room = (dialog.x / (w + 8)).max(1) as usize;
    let cols = n.div_ceil(fit).min(room);
    let rows = n.div_ceil(cols);
    let h = ((dialog.h + gap) / rows as i32 - gap).clamp(20, 40);
    let x0 = dialog.x - cols as i32 * (w + 8);
    app.value_faces
        .iter()
        .enumerate()
        .map(|(i, face)| Button {
            rect: Rect::new(x0 + (i / rows) as i32 * (w + 8), dialog.y + (i % rows) as i32 * (h + gap), w, h),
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
    let mut rows: Vec<(String, String, Action, bool)> = Vec::new();
    match page {
        MenuPage::Root => {
            rows.push(("2ND Measurement".into(), if app.second.is_some() { "On" } else { "Off" }.into(), Action::Screen(Screen::Second), app.second.is_some()));
            rows.push(("Limit".into(), if app.limit_on { "On" } else { "Off" }.into(), Action::MenuOpen(MenuPage::Limits), app.limit_on));
            rows.push(("Display".into(), format!("{}%  {}", app.brightness, app.theme_id.name()), Action::MenuOpen(MenuPage::Display), false));
            rows.push(("Network".into(), app.net.mode.name().into(), Action::MenuOpen(MenuPage::Network), false));
            rows.push(("System".into(), String::new(), Action::MenuOpen(MenuPage::System), false));
        }
        MenuPage::Network => {
            rows.push(("Ethernet Config".into(), String::new(), Action::MenuOpen(MenuPage::Ethernet), false));
            rows.push(("WiFi Config".into(), if app.net.wifi_on { "On" } else { "Off" }.into(), Action::MenuOpen(MenuPage::Wifi), app.net.wifi_on));
            rows.push(("Refresh Status".into(), String::new(), Action::NetRefresh, false));
            // what *IDN? answers over VXI-11 and the SCPI socket
            rows.push(("SCPI ID".into(), if app.scpi_idn_hp { "HP 34401A" } else { "DM858" }.into(), Action::ScpiIdnToggle, app.scpi_idn_hp));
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
            rows.push(("Value size".into(), app.value_font.name().into(), Action::ValueFontDropdown, false));
            rows.push(("Value font".into(), app.value_face.clone(), Action::ValueFaceDropdown, false));
            rows.push(("Theme".into(), app.theme_id.name().into(), Action::ThemeDropdown, false));
            rows.push(("Bar graph".into(), if app.bargraph { "On" } else { "Off" }.into(), Action::BargraphToggle, app.bargraph));
            rows.push(("Gamma".into(), if app.gamma.on { "On" } else { "Off" }.into(), Action::GammaOpen, app.gamma.on));
        }
        MenuPage::System => {
            rows.push(("AD1 Chop".into(), if app.meter.settings().chop { "On" } else { "Off" }.into(), Action::ChopToggle, app.meter.settings().chop));
            rows.push(("Beeper".into(), if app.beeper { "On" } else { "Off" }.into(), Action::Beeper, app.beeper));
            rows.push(("Boot Default".into(), if app.boot_default { "OpenDM858" } else { "Stock" }.into(), Action::BootDefaultToggle, app.boot_default));
            rows.push(("Continuity Threshold".into(), format!("{:.3} \u{3a9}", app.cont_threshold), Action::KbOpen(KbTarget::ContThreshold), false));
            rows.push(("Remote control".into(), if app.remote_on { "On" } else { "Off" }.into(), Action::RemoteToggle, app.remote_on));
            rows.push(("Reboot".into(), String::new(), Action::Reboot, false));
            rows.push(("Install Update".into(), String::new(), Action::UpdateBrowse, false));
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
        MenuPage::TrendScale => {
            let on = app.trend_scale_active().is_some();
            let (mul, unit) = (app.trend_unit_mul(), app.main_parts().1);
            let end = |v: Option<f64>| v.map_or_else(|| "auto".to_string(), |v| format!("{} {unit}", fmt_num(v / mul)));
            let ends = app.trend_scale_for_function();
            rows.push(("Y scale".into(), if on { "Manual" } else { "Auto" }.into(), Action::TrendScaleToggle, on));
            rows.push(("Max".into(), end(ends.map(|e| e.1)), Action::KbOpen(KbTarget::TrendMax), false));
            rows.push(("Min".into(), end(ends.map(|e| e.0)), Action::KbOpen(KbTarget::TrendMin), false));
        }
        MenuPage::Limits => {
            let status = match app.limit_pass { Some(true) => "PASS", Some(false) => "FAIL", None => "---" };
            rows.push(("Limit test".into(), if app.limit_on { "On" } else { "Off" }.into(), Action::LimitToggle, app.limit_on));
            rows.push(("Low".into(), format!("{}", app.limit_lo), Action::KbOpen(KbTarget::LimitLo), false));
            rows.push(("High".into(), format!("{}", app.limit_hi), Action::KbOpen(KbTarget::LimitHi), false));
            rows.push(("Result".into(), status.into(), Action::Nop, matches!(app.limit_pass, Some(true))));
        }
    }
    // finger-sized rows; a page with more than one column holds gets a second column (the dialog widens to the left)
    let d = menu_dialog_rect_for(rows.len());
    let (h, gap) = (MENU_ROW_H, 4);
    let fit = menu_rows_per_col();
    let cols = rows.len().div_ceil(fit).clamp(1, 2) as i32;
    // the rows shared out evenly: eight are four and four, not seven and one
    let per_col = rows.len().div_ceil(cols as usize).clamp(1, fit);
    let w = (d.w - 28 - (cols - 1) * 10) / cols;
    rows.into_iter()
        .take(per_col * 2)
        .enumerate()
        .map(|(i, (label, value, action, active))| {
            let (c, r) = ((i / per_col) as i32, (i % per_col) as i32);
            let rect = Rect::new(d.x + 14 + c * (w + 10), d.y + 54 + r * (h + gap), w, h);
            Button { rect, label, value, action, active }
        })
        .collect()
}

/// A menu row's height: a finger's.
const MENU_ROW_H: i32 = 52;

/// The rows one column of the menu holds.
fn menu_rows_per_col() -> usize {
    let d = menu_dialog_rect();
    ((d.h - 54 - 12 + 4) / (MENU_ROW_H + 4)).max(1) as usize
}

/// The menu dialog for a page of `n` rows: one column, or two side by side.
pub(crate) fn menu_dialog_rect_for(n: usize) -> Rect {
    let one = menu_dialog_rect();
    if n <= menu_rows_per_col() {
        one
    } else {
        let w = one.w * 2 - 20;
        Rect::new(W - w - 12, one.y, w, one.h)
    }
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

/// The input jack a function measures on: V (voltage and frequency), A (current), or the ohm side.
fn input_jack(f: Function) -> u8 {
    match f {
        Function::Dcv | Function::Acv | Function::Freq | Function::Period => 0,
        Function::Dci | Function::Aci => 1,
        Function::Ohm2 | Function::Ohm4 | Function::Cont | Function::Diode | Function::Cap | Function::Sensor => 2,
    }
}

/// What can be the 2ND function now: nothing on the HY3131 front end (2ND runs on the simulator only), else the
/// functions on the main one's input jack, the main one left out.
pub(crate) fn second_choices(app: &App) -> Vec<Function> {
    let main = app.meter.settings().function;
    if !app.front.is_sim() {
        return Vec::new();
    }
    Function::ALL.into_iter().filter(|&f| f != main && input_jack(f) == input_jack(main)).collect()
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
                    // every new contact beeps at least this long, so a quick touch of the probes is heard
                    let hold = format!("Beep hold\n{}", crate::app::cont_hold_label(app.cont_hold_ms));
                    let items = vec![
                        item("\u{2212}", Action::ContThresholdDown, false),
                        item("+", Action::ContThresholdUp, false),
                        item(&thr, Action::ContThresholdUp, true),
                        item(&hold, Action::ContHoldNext, app.cont_hold_ms > 0),
                        item("Back", Action::Back, false),
                    ];
                    grid(items, 3, 2, BODY)
                }
                Function::Sensor => {
                    // the types (an NTC as one), then the characteristics of an NTC or the diode, and Back
                    let cur = s.sensor_type;
                    let mut items: Vec<Button> = SensorType::ALL
                        .iter()
                        .map(|&ty| {
                            let name = if ty == SensorType::Thermistor { "NTC" } else { ty.name() };
                            item(name, Action::SensorTypeSet(ty), ty == cur)
                        })
                        .collect();
                    let input = app.meter.sensor_input();
                    match cur {
                        SensorType::Thermistor => {
                            let next = s.ntc.preset().and_then(|p| NTC_PRESETS.iter().position(|q| q == p)).map_or(0, |i| (i + 1) % NTC_PRESETS.len());
                            let preset = s.ntc.preset().map_or("custom", |p| p.name);
                            items.push(item(&format!("R25\n{} \u{3a9}", fmt_ohm(s.ntc.r25_ohm)), Action::KbOpen(KbTarget::NtcR25), true));
                            items.push(item(&format!("B constant\n{} K", s.ntc.beta_k), Action::KbOpen(KbTarget::NtcBeta), true));
                            items.push(item(&format!("Preset\n{preset}"), Action::NtcPreset(next as u8), false));
                            let r = input.map_or("---".into(), |r| format!("{} \u{3a9}", fmt_ohm(r.round().clamp(0.0, 4e9) as u32)));
                            items.push(item(&format!("Sensor reads\n{r}"), Action::Nop, false));
                        }
                        SensorType::Diode => {
                            let d = s.diode;
                            items.push(item(
                                &format!("Vf at {:.1} \u{b0}C\n{:.4} V", d.tref_mc as f64 / 1e3, d.vf_uv as f64 / 1e6),
                                Action::KbOpen(KbTarget::DiodeVf),
                                true,
                            ));
                            items.push(item(&format!("Slope\n{:.2} mV/K", d.tc_uv as f64 / 1e3), Action::KbOpen(KbTarget::DiodeTc), true));
                            items.push(item("Calibrate\nenter temp. now", Action::KbOpen(KbTarget::DiodeCal), false));
                            let v = input.map_or("---".into(), |v| format!("{v:.4} V"));
                            items.push(item(&format!("Sensor reads\n{v}"), Action::Nop, false));
                        }
                        _ => {}
                    }
                    items.push(item("Back", Action::Back, false));
                    // under the page's title, which says what the sensor is and how it is read
                    grid(items, 4, 5, Rect::new(BODY.x, BODY.y + 40, BODY.w, BODY.h - 40))
                }
                _ => {
                    let area = Rect::new(BODY.x, BODY.y + BODY.h - 70, BODY.w, 60);
                    grid(vec![item("Back", Action::Back, false)], 1, 1, area)
                }
            }
        }
        Screen::Math => {
            let c = app.meter.calculation();
            let mut items: Vec<Button> = Calculation::ALL.iter().filter(|&&x| x != Calculation::Pf).map(|&x| item(x.name(), Action::Calc(x), x == c)).collect();
            items.push(item("Clear", Action::TrendClear, false));
            items.push(item("ZERO", Action::Zero, false));
            items.push(item("Back", Action::Back, false));
            // the statistics take the top strip, the calculations sit below
            let area = Rect::new(BODY.x, BODY.y + 116, BODY.w, BODY.h - 116);
            grid(items, 4, 3, area)
        }
        Screen::Trigger => {
            let holding = app.meter.is_holding();
            grid(vec![
                item("Auto Trig", Action::Run, !holding),
                item("Single", Action::Single, false),
                item("Hold", Action::RunHold, holding),
                item("Back", Action::Back, false),
            ], 2, 2, BODY)
        }
        Screen::Second => {
            // only what can be the 2ND now: the functions on the main function's input jack (and not the main one)
            let on = app.second.as_ref().map(|s| s.meter.settings().function);
            let mut items = vec![item("Off", Action::Second(None), on.is_none())];
            items.extend(second_choices(app).into_iter().map(|f| item(f.name(), Action::Second(Some(f)), on == Some(f))));
            items.push(item("Back", Action::Back, false));
            let area = Rect::new(BODY.x, BODY.y + 56, BODY.w, BODY.h - 56);
            grid(items, 4, 3, area)
        }
        Screen::About | Screen::Help => {
            let area = Rect::new(BODY.x, BODY.y + BODY.h - 70, BODY.w, 60);
            grid(vec![item("Back", Action::Back, false)], 1, 1, area)
        }
        Screen::Save => {
            let area = Rect::new(BODY.x, BODY.y + BODY.h - 150, BODY.w, 140);
            let items = vec![
                item("History CSV\nall samples", Action::SaveCsvAll, false),
                item("Chart CSV\nthe window on show", Action::SaveCsvView, false),
                item("Screenshot\nPNG of the screen", Action::SaveScreenshot, false),
                item("Back", Action::Back, false),
            ];
            grid(items, 4, 1, area)
        }
        Screen::Browse => Vec::new(),
    }
}

/// The keyboard sheet's rect at the bottom of the screen.
fn keyboard_rect() -> Rect {
    Rect::new(12, H - 330, W - 24, 322)
}

/// The keys of the keyboard sheet, shared by its drawing and its hit test.
pub(crate) fn keyboard_keys(app: &App) -> Vec<Button> {
    let Some(kb) = app.keyboard() else { return Vec::new() };
    let r = keyboard_rect();
    kb.buttons(Rect::new(r.x + 10, r.y + 66, r.w - 20, r.h - 76))
}

/// The value-size dropdown of the Display settings page (public for the tests, like `body`).
pub fn value_font_dropdown_items(app: &App) -> Vec<Button> {
    // the list opens to the left of the settings window, like the font list
    let dialog = menu_dialog_rect();
    let w = 220;
    let x = dialog.x - 8 - w;
    let cur = app.value_font;
    ValueFont::ALL
        .iter()
        .enumerate()
        .map(|(i, &vf)| Button {
            rect: Rect::new(x, dialog.y + i as i32 * 56, w, 54),
            label: vf.name().into(),
            value: String::new(),
            action: Action::ValueFontSet(vf),
            active: vf == cur,
        })
        .collect()
}

/// The networks the dongle sees: the list opens to the left of the settings window, like the Value size one,
/// with slightly smaller type (a network name is longer than "Mega") and a manual-entry row at the end. The
/// scan lists the networks in its own order (strongest first on the meter); the screen holds eight.
pub fn wifi_ssid_items(app: &App) -> Vec<Button> {
    let dialog = menu_dialog_rect();
    let w = 220;
    let x = dialog.x - 8 - w;
    let mut out: Vec<Button> = app
        .wifi_networks
        .iter()
        .take(8)
        .enumerate()
        .map(|(i, ssid)| Button {
            rect: Rect::new(x, dialog.y + i as i32 * 56, w, 54),
            label: ssid.clone(),
            value: String::new(),
            action: Action::WifiSsidSet(i),
            active: *ssid == app.net.wifi_ssid,
        })
        .collect();
    out.push(Button {
        rect: Rect::new(x, dialog.y + out.len() as i32 * 56, w, 54),
        label: "Enter manually\u{2026}".into(),
        value: String::new(),
        action: Action::KbOpen(KbTarget::WifiSsid),
        active: false,
    });
    out
}

/// The theme list of the Display settings page: it opens to the left of the settings window
/// (public for the tests).
pub fn theme_dropdown_items(app: &App) -> Vec<Button> {
    let dialog = menu_dialog_rect();
    let w = 220;
    let x = dialog.x - 8 - w;
    ThemeId::ALL
        .iter()
        .enumerate()
        .map(|(i, &id)| Button {
            rect: Rect::new(x, dialog.y + i as i32 * 56, w, 54),
            label: id.name().into(),
            value: String::new(),
            action: Action::Theme(id),
            active: id == app.theme_id,
        })
        .collect()
}

fn menu_dialog_rect() -> Rect {
    Rect::new(W - 430 - 12, TOP.h + 4, 430, H - TOP.h - BOTTOM.h - 8)
}

/// The items of an open list (public for the tests).
pub fn list_items(app: &App, kind: ListKind) -> Vec<Button> {
    match kind {
        ListKind::Range => range_dropdown_items(app),
        ListKind::Rate => rate_dropdown_items(app),
        ListKind::Sensor => sensor_dropdown_items(app),
        ListKind::ValueSize => value_font_dropdown_items(app),
        ListKind::ValueFace => value_face_dropdown_items(app),
        ListKind::Theme => theme_dropdown_items(app),
        ListKind::WifiSsid => wifi_ssid_items(app),
    }
}

pub(crate) fn parse_range_full_scale(range_label: &str, function: Function) -> Option<f64> {
    let s = range_label.strip_prefix("AUTO ").unwrap_or(range_label).trim();
    if s.is_empty() || s == "AUTO" { return None; }
    // "THR 10\u{3a9}" / "THR 10 \u{3a9}" - no bar scale
    if s.starts_with("THR") { return None; }
    let mut parts = s.split_whitespace();
    let num = parts.next()?;
    let unit = parts.next().unwrap_or("");
    let v: f64 = num.replace(',', ".").parse().ok()?;
    let mul = unit_mul(unit);
    let base = match function {
        Function::Ohm2 | Function::Ohm4 | Function::Cont => "\u{3a9}",
        Function::Dcv | Function::Acv => "V",
        Function::Dci | Function::Aci => "A",
        Function::Cap => "F",
        // the input's amplitude ranges (the data sheet's Range column), not hertz/seconds
        Function::Freq | Function::Period => "V",
        Function::Diode => "V",
        Function::Sensor => "\u{b0}C",
    };
    let _ = base;
    Some(v * mul)
}

pub(crate) fn bar_fraction(value: f64, fs: f64, overload: bool, bipolar: bool) -> Option<f64> {
    if overload || !value.is_finite() || fs <= 0.0 { return None; }
    let f = value / fs;
    Some(if bipolar { f.clamp(-1.0, 1.0) } else { f.clamp(0.0, 1.0) })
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
    let d = menu_dialog_rect();
    let area = Rect::new(d.x + 12, d.y + 56, d.w - 24, d.h - 72);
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

/// The statistics of the trend, or `None` while it holds no reading.
pub(crate) fn trend_stats(app: &App) -> Option<(f64, f64, f64, usize)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut sum = 0.0;
    let mut n = 0usize;
    for &v in &app.trend {
        if v.is_finite() {
            let v = v as f64;
            lo = lo.min(v);
            hi = hi.max(v);
            sum += v;
            n += 1;
        }
    }
    (n > 0).then(|| (lo, hi, sum / n as f64, n))
}

/// What the About page lists: what runs here and how it is set.
pub(crate) fn about_rows(app: &App) -> Vec<(String, String)> {
    let model = opendm858_hal::dm858::model::model();
    let serial = opendm858_hal::dm858::model::serial();
    let mode = if app.front.is_sim() { "simulated front end" } else { "hardware front end" };
    vec![
        ("Firmware".to_string(), format!("OpenDM858 {}", env!("CARGO_PKG_VERSION"))),
        ("Build".to_string(), env!("OPENDM858_GIT").to_string()),
        ("Model".to_string(), format!("{} (MODEL = {})", model.name(), model.stock_code())),
        ("Serial".to_string(), if serial.is_empty() { "\u{2014}".to_string() } else { serial.to_string() }),
        ("Front end".to_string(), mode.to_string()),
        ("Value font".to_string(), app.value_face.clone()),
        ("Theme".to_string(), format!("{} \u{b7} {}", app.theme_id.name(), app.value_font.name())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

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
