// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Layout for the DM858 1024x600 meter screen.
//!
//! Top bar: run state, AUTO/range dropdown, top buttons, LAN/status.
//! Body: main measurement readout or dialogs.
//! Bottom: compact menu/quick bar.

use crate::app::{full_scale_label, Action, App, ListKind, MenuPage, Overlay, Screen, ValueFont};
use crate::keyboard::KbTarget;
use crate::theme::{Theme, ThemeId};
use opendm858_dmm::{Calculation, Function, Range, Rate, WarmupState};
use opendm858_hal::dm858::range as hw_range;
use opendm858_hal::dm858::sensor::SensorType;
use opendm858_render::{rgb, Canvas, Font, Fonts, Rect, Rgb};

pub const W: i32 = 1024;
pub const H: i32 = 600;

const TOP: Rect = Rect::new(0, 0, W, 46);
const BOTTOM: Rect = Rect::new(0, H - 68, W, 68);
const BODY: Rect = Rect::new(12, TOP.h + 8, W - 24, H - TOP.h - BOTTOM.h - 16);
const MAIN_WITH_2ND: Rect = Rect::new(12, TOP.h + 8, W - 24, 290);
const SECOND: Rect = Rect::new(12, TOP.h + 8 + 298, W - 24, BODY.h - 298);
const GAP: i32 = 8;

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

fn mix(a: Rgb, b: Rgb, t: u8) -> Rgb {
    let t = t as u32;
    let ar = (a >> 16) & 255;
    let ag = (a >> 8) & 255;
    let ab = a & 255;
    let br = (b >> 16) & 255;
    let bg = (b >> 8) & 255;
    let bb = b & 255;
    let inv = 255 - t;
    rgb(
        (ar * inv + br * t) / 255,
        (ag * inv + bg * t) / 255,
        (ab * inv + bb * t) / 255,
    )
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

fn run_pill_rect(app: &App, f: &Font) -> Rect {
    let txt = if app.meter.is_holding() { "HOLD" } else { "RUN" };
    let w = (f.width(txt) + 48).max(82);
    Rect::new(8, 5, w, 36)
}

fn single_btn_rect(app: &App, f: &Font) -> Rect {
    let run = run_pill_rect(app, f);
    Rect::new(run.x + run.w + 6, 5, 74, 36)
}

fn auto_btn_rect(app: &App, f: &Font) -> Rect {
    let s = app.meter.settings();
    let label = if s.function == Function::Cont {
        format!("THR\n{:.0}Ω", app.cont_threshold)
    } else if s.function == Function::Diode {
        "2.1 V".to_string()
    } else if s.function == Function::Sensor {
        s.sensor_type.name().to_string()
    } else {
        match s.range {
            Range::Auto => "AUTO".to_string(),
            Range::Index(i) => full_scale_label(s.function, i),
        }
    };
    let single = single_btn_rect(app, f);
    let w = label
        .lines()
        .map(|l| f.width(l) + 40)
        .max()
        .unwrap_or(96)
        .max(96);
    Rect::new(single.x + single.w + 6, 5, w, 36)
}

/// The HY3131 polling rate button right of the AUTO button (its dropdown picks Slow/Medium/Fast).
pub fn rate_btn_rect(app: &App, f: &Font) -> Rect {
    let label = app.meter.settings().rate.word();
    let w = (f.width(label) + 46).max(110);
    let ar = auto_btn_rect(app, f);
    Rect::new(ar.x + ar.w + 12, 5, w, 36)
}

/// The internal-temperature chip in the gap between the rate button and the top buttons: the warm-up state over the temperature.
/// Returns its rect and its two lines; `None` before the first sample, or when a wide range label leaves the gap too narrow.
fn warmup_chip(app: &App, f: &Fonts) -> Option<(Rect, &'static str, String)> {
    let c = app.warmup.temperature()?;
    let label = if app.warmup.state() == WarmupState::Settled { "SETTLED" } else { "WARMUP" };
    let value = format!("{c:.1} \u{b0}C");
    let w = 30 + f.s.width(label).max(f.sb.width(&value)) + 12;
    let rr = rate_btn_rect(app, &f.mb);
    let left = rr.x + rr.w + 12;
    let right = top_buttons(app).first().map_or(W, |b| b.rect.x) - 12;
    (right - left >= w).then(|| (Rect::new(left, 5, w, 36), label, value))
}

pub fn top_buttons(app: &App) -> Vec<Button> {
    let s = app.screen;
    let items: Vec<(String, Action, bool)> = vec![
        ("REL".into(), Action::Rel, app.meter.calculation() == Calculation::Rel),
        ("Math".into(), Action::Screen(Screen::Math), s == Screen::Math),
        ("Trigger".into(), Action::Screen(Screen::Trigger), s == Screen::Trigger),
    ];
    let bw = 90;
    let bh = 36;
    let right = W - 12 - 40 - 8; // menu icon + gap
    let status_w = 140;
    let mut x = right - status_w - items.len() as i32 * (bw + 6);
    let mut out = Vec::new();
    for (label, action, active) in items {
        out.push(Button { rect: Rect::new(x, 5, bw, bh), label, value: String::new(), action, active });
        x += bw + 6;
    }
    out
}

fn menu_icon_rect() -> Rect {
    Rect::new(W - 12 - 40, 5, 40, 36)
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

/// The bottom function bar: one button per mode, the way they sit on the keys.
pub(crate) fn bottom_bar(app: &App) -> Vec<Button> {
    let cur = app.meter.settings().function;
    let x0 = 10;
    let avail = W - 20;
    let gap = 6;
    let n = FN_ROW.len() as i32;
    let cw = (avail - (n - 1) * gap) / n;
    FN_ROW
        .iter()
        .enumerate()
        .map(|(i, &f)| Button {
            rect: Rect::new(x0 + i as i32 * (cw + gap), BOTTOM.y + 4, cw, BOTTOM.h - 8),
            label: f.name().into(),
            value: String::new(),
            action: Action::Function(f),
            active: f == cur,
        })
        .collect()
}

fn range_dropdown_items(app: &App) -> Vec<Button> {
    let s = app.meter.settings();
    let auto_r = auto_btn_rect(app, &opendm858_render::Fonts::global().mb);
    // The dropdown items read like the top bar's buttons: the same width as the button that
    // opens the list, 1.5x its height, with a correspondingly larger bold label.
    let w = auto_r.w;
    let x = auto_r.x;
    let mut y = TOP.h + 2;
    let h = 54;
    let mut out = Vec::new();
    let mut push = |label: String, action: Action, active: bool, y: &mut i32, out: &mut Vec<Button>| {
        out.push(Button { rect: Rect::new(x, *y, w, h), label, value: String::new(), action, active });
        *y += h + 2;
    };
    push("AUTO".into(), Action::Auto, s.range == Range::Auto, &mut y, &mut out);
    let count = hw_range::range_count(s.function.wire()) as u8;
    for i in 0..count {
        let label = full_scale_label(s.function, i);
        let active = s.range == Range::Index(i);
        push(label, Action::Range(i), active, &mut y, &mut out);
    }
    out
}

/// The HY3131 polling rate dropdown of the rate button (public for the tests, like `body`).
pub fn rate_dropdown_items(app: &App) -> Vec<Button> {
    let cur = app.meter.settings().rate;
    let rr = rate_btn_rect(app, &opendm858_render::Fonts::global().mb);
    let mut out = Vec::new();
    for (i, rate) in [Rate::Slow, Rate::Medium, Rate::Fast].into_iter().enumerate() {
        out.push(Button {
            rect: Rect::new(rr.x, TOP.h + 2 + i as i32 * 56, rr.w, 54),
            label: rate.word().into(),
            value: String::new(),
            action: Action::RateSet(rate),
            active: rate == cur,
        });
    }
    out
}

/// The sensor-type dropdown of the AUTO button in the Sensor function: TC B..T, RTD, thermistor,
/// user (the manual's type list; public for the tests, like `body`). Eleven types go two columns
/// by six rows so the list stays well inside the 600 px screen.
pub fn sensor_dropdown_items(app: &App) -> Vec<Button> {
    let cur = app.meter.settings().sensor_type;
    let ar = auto_btn_rect(app, &opendm858_render::Fonts::global().mb);
    let col_w = 200;
    SensorType::ALL
        .iter()
        .enumerate()
        .map(|(i, &ty)| Button {
            rect: Rect::new(
                ar.x + (i % 2) as i32 * (col_w + 8),
                TOP.h + 2 + (i / 2) as i32 * 48,
                col_w,
                46,
            ),
            label: ty.name().into(),
            value: String::new(),
            action: Action::SensorTypeSet(ty),
            active: ty == cur,
        })
        .collect()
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

/// The value-font dropdown of the Display settings page: it opens to the left of the settings
/// window, in as many columns as it takes to keep every face on the screen (public for the tests).
pub fn value_face_dropdown_items(app: &App) -> Vec<Button> {
    let dialog = menu_dialog_rect();
    let (w, h, gap) = (220, 40, 2);
    let fonts = opendm858_render::Fonts::global();
    let n = fonts.values.len().max(1);
    let fit = ((dialog.h + gap) / (h + gap)).max(1) as usize;
    let cols = n.div_ceil(fit);
    let rows = n.div_ceil(cols);
    let x0 = dialog.x - cols as i32 * (w + 8);
    fonts
        .values
        .iter()
        .enumerate()
        .map(|(i, vf)| Button {
            rect: Rect::new(
                x0 + (i / rows) as i32 * (w + 8),
                dialog.y + (i % rows) as i32 * (h + gap),
                w,
                h,
            ),
            label: vf.name.clone(),
            value: String::new(),
            action: Action::ValueFaceSet(i),
            active: vf.name == app.value_face,
        })
        .collect()
}

fn menu_dialog_rect() -> Rect {
    Rect::new(W - 430 - 12, TOP.h + 4, 430, H - TOP.h - BOTTOM.h - 8)
}

fn menu_close_rect() -> Rect {
    let d = menu_dialog_rect();
    Rect::new(d.x + d.w - 44, d.y + 7, 32, 32)
}

fn menu_back_rect() -> Rect {
    let d = menu_dialog_rect();
    Rect::new(d.x + 12, d.y + 7, 32, 32)
}

pub(crate) fn menu_items(app: &App) -> Vec<Button> {
    let Some(page) = app.menu_page() else { return Vec::new() };
    let d = menu_dialog_rect();
    let x = d.x + 14;
    let w = d.w - 28;
    let mut y = d.y + 54;
    let h = 40;
    let gap = 4;
    let mut rows: Vec<(String, String, Action, bool)> = Vec::new();
    match page {
        MenuPage::Root => {
            rows.push(("2ND Measurement".into(), if app.second.is_some() { "On" } else { "Off" }.into(), Action::Screen(Screen::Second), app.second.is_some()));
            rows.push(("Limit".into(), if app.limit_on { "On" } else { "Off" }.into(), Action::MenuOpen(MenuPage::Limits), app.limit_on));
            rows.push(("Display".into(), format!("{}%  {}", app.brightness, app.theme_id.name()), Action::MenuOpen(MenuPage::Display), false));
            rows.push(("Network".into(), app.net.mode.name().into(), Action::MenuOpen(MenuPage::Network), false));
            rows.push(("System".into(), String::new(), Action::MenuOpen(MenuPage::System), false));
        }
        MenuPage::Settings => {
            rows.push(("Beeper".into(), if app.beeper { "On" } else { "Off" }.into(), Action::Beeper, app.beeper));
            rows.push(("Continuity Threshold".into(), format!("{:.0} Ω", app.cont_threshold), Action::Screen(Screen::Functions), false));
            rows.push(("Read AD".into(), String::new(), Action::ReadAd, false));
            rows.push(("Network".into(), String::new(), Action::MenuOpen(MenuPage::Network), false));
            rows.push(("Display".into(), String::new(), Action::MenuOpen(MenuPage::Display), false));
            rows.push(("LXI".into(), "N/A".into(), Action::Unsupported("LXI"), false));
            rows.push(("Test / Cal".into(), "N/A".into(), Action::Unsupported("Test"), false));
            rows.push(("System".into(), String::new(), Action::MenuOpen(MenuPage::System), false));
        }
        MenuPage::Network => {
            rows.push(("Ethernet Config".into(), String::new(), Action::Screen(Screen::Network), app.screen == Screen::Network));
            rows.push(("Mode".into(), app.net.mode.name().into(), Action::NetModeToggle, false));
            rows.push(("SSH".into(), if app.net.ssh_enabled { "On" } else { "Off" }.into(), Action::NetSshToggle, app.net.ssh_enabled));
            rows.push(("Apply".into(), String::new(), Action::NetApply, false));
            rows.push(("Refresh Status".into(), String::new(), Action::NetRefresh, false));
            rows.push(("IP".into(), app.net.ip.clone(), Action::Screen(Screen::Network), false));
        }
        MenuPage::Display => {
            rows.push(("Brightness".into(), format!("{}%", app.brightness), Action::BrightnessSlider, false));
            rows.push(("Value size".into(), app.value_font.name().into(), Action::ValueFontDropdown, false));
            rows.push(("Value font".into(), app.value_face.clone(), Action::ValueFaceDropdown, false));
            rows.push(("Theme".into(), app.theme_id.name().into(), Action::ThemeDropdown, false));
        }
        MenuPage::System => {
            rows.push(("Beeper".into(), if app.beeper { "On" } else { "Off" }.into(), Action::Beeper, app.beeper));
            rows.push(("AD1 Chop".into(), if app.meter.settings().chop { "On" } else { "Off" }.into(), Action::ChopToggle, app.meter.settings().chop));
            rows.push(("Boot Default".into(), if app.boot_default { "OpenDM858" } else { "Stock" }.into(), Action::BootDefaultToggle, app.boot_default));
            rows.push(("Install Update".into(), String::new(), Action::UpdateBrowse, false));
            rows.push(("Reboot".into(), String::new(), Action::Reboot, false));
            rows.push(("Continuity Threshold".into(), format!("{:.3} Ω", app.cont_threshold), Action::KbOpen(KbTarget::ContThreshold), false));
            rows.push(("About".into(), String::new(), Action::About, false));
            rows.push(("Read AD".into(), String::new(), Action::ReadAd, false));
        }
        MenuPage::Limits => {
            let status = match app.limit_pass { Some(true) => "PASS", Some(false) => "FAIL", None => "---" };
            rows.push(("Limit test".into(), if app.limit_on { "On" } else { "Off" }.into(), Action::LimitToggle, app.limit_on));
            rows.push(("Low".into(), format!("{}", app.limit_lo), Action::KbOpen(KbTarget::LimitLo), false));
            rows.push(("High".into(), format!("{}", app.limit_hi), Action::KbOpen(KbTarget::LimitHi), false));
            rows.push(("Result".into(), status.into(), Action::Nop, matches!(app.limit_pass, Some(true))));
        }
    }
    let mut out = Vec::new();
    for (label, value, action, active) in rows {
        if y + h > d.y + d.h - 12 { break; }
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
                    let thr = format!("THR\n{:.0}Ω", app.cont_threshold);
                    let items = vec![
                        item("−", Action::ContThresholdDown, false),
                        item("+", Action::ContThresholdUp, false),
                        item(&thr, Action::ContThresholdUp, true),
                        item("Back", Action::Back, false),
                    ];
                    grid(items, 2, 2, BODY)
                }
                Function::Sensor => {
                    let cur = s.sensor_type;
                    let mut items: Vec<Button> =
                        SensorType::ALL.iter().map(|&ty| item(ty.name(), Action::SensorTypeSet(ty), ty == cur)).collect();
                    items.push(item("Back", Action::Back, false));
                    grid(items, 4, 4, BODY)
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
            let on = app.second.as_ref().map(|s| s.meter.settings().function);
            let mut items = vec![item("Off", Action::Second(None), on.is_none())];
            items.extend(Function::ALL.iter().map(|&f| item(f.name(), Action::Second(Some(f)), on == Some(f))));
            items.push(item("Back", Action::Back, false));
            grid(items, 4, 4, BODY)
        }
        Screen::About => {
            let area = Rect::new(BODY.x, BODY.y + BODY.h - 70, BODY.w, 60);
            grid(vec![item("Back", Action::Back, false)], 1, 1, area)
        }
        Screen::Network => network_buttons(app),
        Screen::Browse => Vec::new(),
    }
}

fn network_buttons(app: &App) -> Vec<Button> {
    let top_h = 156;
    let area = Rect::new(BODY.x, BODY.y + top_h, BODY.w, BODY.h - top_h);
    let cols = 4;
    let rows = 3;
    let cw = (area.w - (cols - 1) * GAP) / cols;
    let ch = (area.h - (rows - 1) * GAP) / rows;
    let mut out = Vec::new();
    let mut push_at = |idx: i32, label: String, action: Action, active: bool| {
        let c = idx % cols;
        let r = idx / cols;
        out.push(Button {
            rect: Rect::new(area.x + c * (cw + GAP), area.y + r * (ch + GAP), cw, ch),
            label, value: String::new(), action, active,
        });
    };
    push_at(0, format!("Mode: {}", app.net.mode.name()), Action::NetModeToggle, false);
    push_at(1, format!("SSH: {}", if app.net.ssh_enabled { "On" } else { "Off" }), Action::NetSshToggle, app.net.ssh_enabled);
    push_at(2, "Apply".to_string(), Action::NetApply, false);
    push_at(3, "Refresh".to_string(), Action::NetRefresh, false);
    // each field opens the on-screen keyboard with its value
    push_at(4, format!("IP\n{}", app.net.ip), Action::KbOpen(KbTarget::Ip), false);
    push_at(5, format!("Mask\n{}", app.net.mask), Action::KbOpen(KbTarget::Mask), false);
    push_at(6, format!("GW\n{}", app.net.gw), Action::KbOpen(KbTarget::Gw), false);
    push_at(7, format!("DNS\n{}", app.net.dns), Action::KbOpen(KbTarget::Dns), false);
    push_at(8, "Back".to_string(), Action::Back, false);
    out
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

/// The on-screen keyboard: the entry line with what is typed (a blinking caret), then the keys.
fn draw_keyboard(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    let Some(kb) = app.keyboard() else { return };
    cv.blend(Rect::new(0, 0, W, H), rgb(0, 0, 0), 120);
    let r = keyboard_rect();
    cv.round(r, 8, t.panel, 255);
    cv.round_outline(r, 8, t.accent);
    let entry = Rect::new(r.x + 10, r.y + 10, r.w - 20, 46);
    cv.round(entry, 6, t.bar, 255);
    cv.round_outline(entry, 6, t.panel_border);
    cv.text(&f.mb, entry.x + 12, entry.y + 30, &format!("{}:", kb.target.name()), t.dim);
    let caret = if app.frames / 15 % 2 == 0 { "|" } else { " " };
    cv.text(&f.mb, entry.x + 190, entry.y + 30, &format!("{}{}", kb.buf, caret), t.text);
    draw_buttons(cv, &keyboard_keys(app), &f.mb, t);
}

fn main_rect(app: &App) -> Rect {
    if app.second.is_some() { MAIN_WITH_2ND } else { BODY }
}

fn second_area(app: &App) -> Option<Button> {
    (app.screen == Screen::Main && app.second.is_some()).then(|| Button {
        rect: SECOND,
        label: String::new(),
        value: String::new(), action: Action::Swap,
        active: false,
    })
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
    }
}

/// A tap while a menu page is on top: its rows, its back and close buttons; a tap outside the dialog closes the menu.
fn menu_hit(app: &App, x: i32, y: i32) -> Option<Action> {
    if let Some(b) = menu_items(app).into_iter().find(|b| b.rect.contains(x, y)) {
        // the brightness row is a slider: only its track (and a finger's width around it) sets the value
        if b.action == Action::BrightnessSlider {
            let track = brightness_track(b.rect);
            let grab = Rect::new(track.x - 12, b.rect.y, track.w + 24, b.rect.h);
            return grab.contains(x, y).then(|| {
                let pct = ((x - track.x) * 100 / track.w.max(1)).clamp(0, 100) as u8;
                Action::BrightnessSet(pct)
            });
        }
        return Some(b.action);
    }
    if menu_close_rect().contains(x, y) {
        return Some(Action::MenuToggle);
    }
    if menu_back_rect().contains(x, y) && app.menu_depth() > 1 {
        return Some(Action::MenuBack);
    }
    if menu_dialog_rect().contains(x, y) {
        return None;
    }
    Some(Action::MenuToggle)
}

/// The controls a tap can reach by their labels, the topmost first, for the scripts' `press`: a list's items, a menu
/// page's rows with Back and Close, the keyboard's keys; else the top bar, the trend's interval chip, the body, the
/// 2ND panel and the function row. A two-line label reads as one line.
pub fn labelled(app: &App) -> Vec<(String, Rect)> {
    let named = |buttons: Vec<Button>| buttons.into_iter().map(|b| (b.label.replace('\n', " "), b.rect)).collect::<Vec<_>>();
    match app.overlays().last() {
        Some(Overlay::Keyboard(_)) => return named(keyboard_keys(app)),
        Some(Overlay::InstallConfirm(_)) => return named(browse_confirm_items()),
        Some(Overlay::List(kind)) => return named(list_items(app, *kind)),
        Some(Overlay::Menu(_)) => {
            let mut out = named(menu_items(app));
            if app.menu_depth() > 1 {
                out.push(("Back".into(), menu_back_rect()));
            }
            out.push(("Close".into(), menu_close_rect()));
            return out;
        }
        None => {}
    }
    if app.screen == Screen::Browse {
        return named(browse_items(app));
    }
    let f = opendm858_render::Fonts::global();
    let s = app.meter.settings();
    let range = match s.function {
        Function::Cont => format!("THR {:.0}\u{3a9}", app.cont_threshold),
        Function::Diode => "2.1 V".to_string(),
        Function::Sensor => s.sensor_type.name().to_string(),
        _ => match s.range {
            Range::Auto => "AUTO".to_string(),
            Range::Index(i) => full_scale_label(s.function, i),
        },
    };
    let run = if app.meter.is_holding() { "HOLD" } else { "RUN" };
    let mut out = vec![
        ("Menu".to_string(), menu_icon_rect()),
        (run.to_string(), run_pill_rect(app, &f.mb)),
        ("Single".to_string(), single_btn_rect(app, &f.mb)),
        (range, auto_btn_rect(app, &f.mb)),
        (s.rate.word().to_string(), rate_btn_rect(app, &f.mb)),
    ];
    out.extend(named(top_buttons(app)));
    if app.screen == Screen::Main {
        let (num, _) = app.main_parts();
        let (_, _, trend_r) = read_bands(main_rect(app), app, f, &num);
        out.push((app.trend_interval_label(), trend_chip_rect_in(trend_r)));
    }
    out.extend(named(body(app)));
    if let Some(b) = second_area(app) {
        out.push(("2ND".into(), b.rect));
    }
    out.extend(bottom_bar(app).into_iter().map(|b| (b.label, b.rect)));
    out
}

pub fn hit(app: &App, x: i32, y: i32) -> Option<Action> {
    // the top of the overlay stack takes the tap: it is also what is drawn on top
    match app.overlays().last() {
        // the keyboard takes every tap on its keys
        Some(Overlay::Keyboard(_)) => {
            return keyboard_keys(app).into_iter().find(|b| b.rect.contains(x, y)).map(|b| b.action);
        }
        // only the buttons act, so the install question cannot be dismissed by accident
        Some(Overlay::InstallConfirm(_)) => {
            return browse_confirm_items()
                .into_iter()
                .find(|b| b.rect.contains(x, y))
                .map(|b| b.action)
                .or(Some(Action::Nop));
        }
        // a list takes a tap on an item; any other tap, on its own button too, closes it
        Some(Overlay::List(kind)) => {
            return list_items(app, *kind)
                .into_iter()
                .find(|b| b.rect.contains(x, y))
                .map(|b| b.action)
                .or(Some(Action::Dismiss));
        }
        Some(Overlay::Menu(_)) => return menu_hit(app, x, y),
        None => {}
    }
    // the update file browser takes every tap on its screen
    if app.screen == Screen::Browse {
        // taps on the background do nothing: only the buttons act, so the browser cannot be dismissed by accident
        return browse_items(app)
            .into_iter()
            .find(|b| b.rect.contains(x, y))
            .map(|b| b.action)
            .or(Some(Action::Nop));
    }

    if menu_icon_rect().contains(x, y) {
        return Some(Action::MenuToggle);
    }
    let f = opendm858_render::Fonts::global();
    // the RUN/HOLD pill toggles HOLD, like the front panel's Run/Hold key
    if run_pill_rect(app, &f.mb).contains(x, y) {
        return Some(Action::RunHold);
    }
    let single = single_btn_rect(app, &f.mb);
    if single.contains(x, y) {
        return Some(Action::Single);
    }
    if auto_btn_rect(app, &f.mb).contains(x, y) {
        // in the Sensor function the AUTO button is the sensor-type selector
        return Some(if app.meter.settings().function == Function::Sensor {
            Action::SensorTypeDropdown
        } else {
            Action::RangeDropdown
        });
    }
    if rate_btn_rect(app, &f.mb).contains(x, y) {
        return Some(Action::RateDropdown);
    }
    for b in top_buttons(app) {
        if b.rect.contains(x, y) { return Some(b.action); }
    }
    // the trend interval chip on the main screen
    if app.screen == Screen::Main {
        let (num, _) = app.main_parts();
        let (_, _, trend_r) = read_bands(main_rect(app), app, f, &num);
        let chip = trend_chip_rect_in(trend_r);
        if chip.contains(x, y) {
            return Some(Action::TrendIntervalNext);
        }
    }
    for b in body(app) {
        if b.rect.contains(x, y) { return Some(b.action); }
    }
    if let Some(b) = second_area(app) {
        if b.rect.contains(x, y) { return Some(b.action); }
    }
    for b in bottom_bar(app) {
        if b.rect.contains(x, y) { return Some(b.action); }
    }
    None
}

fn draw_btn(cv: &mut Canvas, r: Rect, fill: Rgb, border: Rgb) {
    // framed button: 2px border
    cv.round(r, 5, border, 255);
    cv.round(r.inset(2), 3, fill, 255);
}

fn draw_button(cv: &mut Canvas, b: &Button, font: &Font, t: &Theme) {
    let (fill, border, text) = if b.active {
        (t.btn_active, t.btn_active_border, t.text)
    } else {
        (t.btn, t.btn_border, t.text)
    };
    draw_btn(cv, b.rect, fill, border);
    if let Some((a, bline)) = b.label.split_once('\n') {
        let h = b.rect.h / 2;
        let top = Rect::new(b.rect.x, b.rect.y + 1, b.rect.w, h);
        let bot = Rect::new(b.rect.x, b.rect.y + h - 1, b.rect.w, h);
        cv.text_in(font, top, 1, a, text);
        cv.text_in(font, bot, 1, bline, text);
    } else {
        cv.text_in(font, b.rect, 1, &b.label, text);
    }
}

fn draw_buttons(cv: &mut Canvas, buttons: &[Button], font: &Font, t: &Theme) {
    for b in buttons {
        draw_button(cv, b, font, t);
    }
}

fn draw_top(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    cv.fill(TOP, t.bar);
    cv.hline(TOP.x, (TOP.x + TOP.w) - 1, (TOP.y + TOP.h) - 1, t.panel_border);

    // Run/HOLD pill
    let (txt, col) = if app.meter.is_holding() { ("HOLD", t.warn) } else { ("RUN", t.ok) };
    let pr = run_pill_rect(app, &f.mb);
    draw_btn(cv, pr, mix(t.bar, col, 28), mix(t.btn_border, col, 120));
    cv.circle(pr.x + 14, pr.y + 18, 4, col);
    cv.text_in(&f.mb, Rect::new(pr.x + 26, pr.y, pr.w - 28, pr.h), 0, txt, t.text);

    // Single
    let single = single_btn_rect(app, &f.mb);
    draw_btn(cv, single, t.btn, t.btn_border);
    cv.text_in(&f.mb, single, 1, "Single", t.text);

    // AUTO/range button
    let s = app.meter.settings();
    let range_label = if s.function == Function::Cont {
        format!("THR\n{:.0}Ω", app.cont_threshold)
    } else if s.function == Function::Diode {
        "2.1 V".to_string()
    } else if s.function == Function::Sensor {
        s.sensor_type.name().to_string()
    } else {
        match s.range {
            Range::Auto => "AUTO".to_string(),
            Range::Index(i) => full_scale_label(s.function, i),
        }
    };
    let ar = auto_btn_rect(app, &f.mb);
    // styled like the pressed bottom buttons: accent-blue fill, white label and chevron
    draw_btn(cv, ar, t.btn_on, t.btn_on_border);
    let text_r = Rect::new(ar.x + 10, ar.y, ar.w - 26, ar.h);
    if let Some((a, bline)) = range_label.split_once('\n') {
        let h = text_r.h / 2;
        cv.text_in(&f.mb, Rect::new(text_r.x, text_r.y + 1, text_r.w, h), 0, a, t.btn_on_fg);
        cv.text_in(&f.mb, Rect::new(text_r.x, text_r.y + h - 1, text_r.w, h), 0, bline, t.btn_on_fg);
    } else {
        cv.text_in(&f.mb, text_r, 0, &range_label, t.btn_on_fg);
    }
    // dropdown chevron
    let cx = (ar.x + ar.w) - 14;
    let cy = ar.y + 19;
    cv.triangle([(cx - 4, cy - 2), (cx + 4, cy - 2), (cx, cy + 3)], t.btn_on_fg);

    // HY3131 polling rate button (Slow/Medium/Fast), styled like AUTO, with its dropdown. Where
    // the manual fixes the rate (cont, diode, sensor, freq/period, cap) it is locked and dimmed.
    let rr = rate_btn_rect(app, &f.mb);
    let r_active = app.list_open(ListKind::Rate);
    let fixed = Rate::fixed_for(app.meter.settings().function);
    let r_border = if r_active { t.btn_active_border } else { t.btn_border };
    let r_fill = if r_active { t.btn_active } else { t.btn };
    draw_btn(cv, rr, r_fill, r_border);
    let rate_word = fixed.unwrap_or(app.meter.settings().rate).word();
    let r_text = if fixed.is_some() { t.dim } else { t.text };
    cv.text_in(&f.mb, Rect::new(rr.x + 10, rr.y, rr.w - 26, rr.h), 0, rate_word, r_text);
    let rx = (rr.x + rr.w) - 14;
    let ry = rr.y + 19;
    cv.triangle([(rx - 4, ry - 2), (rx + 4, ry - 2), (rx, ry + 3)], if r_active { t.accent } else { t.dim });

    // internal temperature and warm-up state, styled like the LAN box: amber while warming, green once settled
    if let Some((wr, label, value)) = warmup_chip(app, f) {
        let settled = app.warmup.state() == WarmupState::Settled;
        draw_btn(cv, wr, t.bar, t.btn_border);
        cv.circle(wr.x + 14, wr.y + wr.h / 2, 6, if settled { t.ok } else { t.warn });
        cv.text(&f.s, wr.x + 30, wr.y + 15, label, t.dim);
        cv.text(&f.sb, wr.x + 30, wr.y + 30, &value, t.text);
    }

    // top buttons
    draw_buttons(cv, &top_buttons(app), &f.mb, t);

    // LAN/status box (2-line)
    let mr = menu_icon_rect();
    let status_w = 140;
    let sr = Rect::new(mr.x - 8 - status_w, 5, status_w, 36);
    let menu_open = app.menu_page() == Some(MenuPage::Network);
    draw_btn(cv, sr, t.bar, if menu_open { t.accent } else { t.btn_border });
    let lan_ip = app.net.ip.clone();
    let lan_on = app.net_status.to_ascii_lowercase().contains("link: up") || app.net_status.contains(lan_ip.as_str());
    let dot = if lan_on { t.ok } else { t.dim };
    cv.circle(sr.x + 14, sr.y + sr.h / 2, 6, dot);
    cv.text(&f.s, sr.x + 30, sr.y + 15, "LAN", t.dim);
    let ip = if lan_on && !lan_ip.is_empty() { lan_ip } else { "not connected".to_string() };
    cv.text(&f.sb, sr.x + 30, sr.y + 30, &ip, if lan_on { t.text } else { t.dim });

    // Menu icon (hamburger), top-right
    let menu_active = app.menu_page().is_some();
    let m_border = if menu_active { t.btn_active_border } else { t.btn_border };
    let m_fill = if menu_active { t.btn_active } else { t.btn };
    draw_btn(cv, mr, m_fill, m_border);
    let mcol = t.text;
    for k in 0..3 {
        cv.fill(Rect::new(mr.x + 10, mr.y + 11 + k * 6, mr.w - 20, 2), mcol);
    }
}

/// The mode glyphs (0x04 DC, 0x05 AC, 0x07 continuity, 0x08 diode), drawn as vectors.
/// A line of `w` px thickness (the glyphs are drawn bold).
fn thick(cv: &mut Canvas, x1: i32, y1: i32, x2: i32, y2: i32, w: i32, col: Rgb) {
    let o0 = -(w - 1) / 2;
    for o in 0..w {
        if (x2 - x1).abs() >= (y2 - y1).abs() {
            cv.line(x1, y1 + o0 + o, x2, y2 + o0 + o, col);
        } else {
            cv.line(x1 + o0 + o, y1, x2 + o0 + o, y2, col);
        }
    }
}

/// DC: a solid line over a dashed one (⎓).
fn sym_dc(cv: &mut Canvas, x: i32, y: i32, w: i32, col: Rgb) {
    thick(cv, x, y, x + w, y, 3, col);
    let seg = w / 3;
    let mut cx = x;
    while cx < x + w {
        thick(cv, cx, y + 9, (cx + seg - 4).min(x + w), y + 9, 3, col);
        cx += seg;
    }
}

/// AC: one period of a sine (∿).
fn sym_ac(cv: &mut Canvas, x: i32, y: i32, w: i32, col: Rgb) {
    let mid = y + 5;
    let mut prev: Option<(i32, i32)> = None;
    for i in 0..=w {
        let phase = i as f32 * std::f32::consts::TAU / w as f32;
        let yy = mid - (phase.sin() * 5.5).round() as i32;
        if let Some((px, py)) = prev {
            thick(cv, px, py, x + i, yy, 3, col);
        }
        prev = Some((x + i, yy));
    }
}

/// Capacitor: two parallel plates with leads.
fn sym_cap(cv: &mut Canvas, cx: i32, cy: i32, col: Rgb) {
    thick(cv, cx - 17, cy, cx - 5, cy, 3, col);
    thick(cv, cx + 5, cy, cx + 17, cy, 3, col);
    cv.fill(Rect::new(cx - 7, cy - 13, 4, 27), col);
    cv.fill(Rect::new(cx + 3, cy - 13, 4, 27), col);
}

/// Diode: a triangle into a bar, with leads.
fn sym_diode(cv: &mut Canvas, cx: i32, cy: i32, col: Rgb) {
    thick(cv, cx - 19, cy, cx - 7, cy, 3, col);
    thick(cv, cx + 8, cy, cx + 19, cy, 3, col);
    cv.triangle([(cx - 7, cy - 12), (cx - 7, cy + 12), (cx + 6, cy)], col);
    cv.fill(Rect::new(cx + 5, cy - 12, 4, 25), col);
}

/// Continuity: a radio dot with five waves from it.
fn sym_cont(cv: &mut Canvas, cx: i32, cy: i32, col: Rgb) {
    let (dx, dy) = (cx - 11, cy);
    cv.circle(dx, dy, 3, col);
    for r in [5, 9, 13, 17, 21] {
        let mut prev: Option<(i32, i32)> = None;
        for a in (-55..=55).step_by(5) {
            let rad = a as f32 * std::f32::consts::PI / 180.0;
            let px = dx + (rad.cos() * r as f32).round() as i32;
            let py = dy + (rad.sin() * r as f32).round() as i32;
            if let Some((qx, qy)) = prev {
                thick(cv, qx, qy, px, py, 2, col);
            }
            prev = Some((px, py));
        }
    }
}

/// The face of a bottom function button: the mode icon centred (the mode glyphs, as vectors).
fn draw_fn_face(cv: &mut Canvas, f: &Fonts, r: Rect, func: Function, col: Rgb) {
    let cx = r.x + r.w / 2;
    let cy = r.y + r.h / 2;
    match func {
        Function::Dcv | Function::Acv | Function::Dci | Function::Aci => {
            let letter = match func {
                Function::Dcv | Function::Acv => "V",
                _ => "A",
            };
            let lw = f.lb.width(letter);
            let total = lw + 5 + 24;
            let x0 = cx - total / 2;
            cv.text_in(&f.lb, Rect::new(x0, r.y, lw, r.h), 1, letter, col);
            if matches!(func, Function::Dcv | Function::Dci) {
                sym_dc(cv, x0 + lw + 5, cy - 5, 24, col);
            } else {
                sym_ac(cv, x0 + lw + 5, cy - 6, 24, col);
            }
        }
        Function::Ohm2 | Function::Ohm4 => {
            // Ω with its wire count
            let d = if func == Function::Ohm2 { "2" } else { "4" };
            let dw = f.mb.width(d);
            let ow = f.lb.width("Ω");
            let total = dw + 2 + ow;
            let x0 = cx - total / 2;
            cv.text_in(&f.mb, Rect::new(x0, r.y, dw, r.h), 1, d, col);
            cv.text_in(&f.lb, Rect::new(x0 + dw + 2, r.y, ow, r.h), 1, "Ω", col);
        }
        Function::Cap => sym_cap(cv, cx, cy, col),
        Function::Cont => sym_cont(cv, cx, cy, col),
        Function::Diode => sym_diode(cv, cx, cy, col),
        Function::Period | Function::Freq | Function::Sensor => {
            let s = match func {
                Function::Period => "T",
                Function::Freq => "Hz",
                _ => "°C",
            };
            let w = f.lb.width(s);
            cv.text_in(&f.lb, Rect::new(cx - w / 2, r.y, w, r.h), 1, s, col);
        }
    }
}

fn draw_bottom(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    cv.fill(BOTTOM, t.bar);
    cv.hline(BOTTOM.x, (BOTTOM.x + BOTTOM.w) - 1, BOTTOM.y, t.panel_border);
    for b in &bottom_bar(app) {
        // framed like the top bar's buttons
        let (fill, border) = if b.active { (t.btn_on, t.btn_on_border) } else { (t.btn, t.btn_border) };
        let col = if b.active { t.btn_on_fg } else { t.text };
        draw_btn(cv, b.rect, fill, border);
        if let Action::Function(func) = b.action {
            draw_fn_face(cv, f, b.rect, func, col);
        } else {
            cv.text_in(&f.mb, b.rect, 1, &b.label, col);
        }
    }
}

pub(crate) fn parse_range_full_scale(range_label: &str, function: Function) -> Option<f64> {
    let s = range_label.strip_prefix("AUTO ").unwrap_or(range_label).trim();
    if s.is_empty() || s == "AUTO" { return None; }
    // "THR 10Ω" / "THR 10 Ω" - no bar scale
    if s.starts_with("THR") { return None; }
    let mut parts = s.split_whitespace();
    let num = parts.next()?;
    let unit = parts.next().unwrap_or("");
    let v: f64 = num.replace(',', ".").parse().ok()?;
    let mul = unit_mul(unit);
    let base = match function {
        Function::Ohm2 | Function::Ohm4 | Function::Cont => "Ω",
        Function::Dcv | Function::Acv => "V",
        Function::Dci | Function::Aci => "A",
        Function::Cap => "F",
        Function::Freq => "Hz",
        Function::Period => "s",
        Function::Diode => "V",
        Function::Sensor => "°C",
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
    else if unit.starts_with('µ') || unit.starts_with('u') { 1e-6 }
    else if unit.starts_with('n') { 1e-9 }
    else if unit.starts_with('p') { 1e-12 }
    else { 1.0 }
}

fn draw_bargraph(cv: &mut Canvas, f: &Fonts, r: Rect, frac: Option<f64>, bipolar: bool, fs: Option<f64>, unit: &str, t: &Theme) {
    let bg = mix(t.panel, t.bg, 80);
    cv.round(r, 4, bg, 255);
    cv.round_outline(r, 4, t.panel_border);
    let label_h = 16i32;
    let bar_area_h = (r.h - label_h - 6).max(12);
    let pad = 4;
    let inner = Rect::new(r.x + pad, r.y + pad, r.w - pad * 2, bar_area_h - pad);
    if inner.w <= 0 || inner.h <= 0 { return; }
    let segs = 50i32;
    let gap = 2i32;
    let seg_w = ((inner.w - gap * (segs - 1)) / segs).max(2);
    let total_w = seg_w * segs + gap * (segs - 1);
    let x0 = inner.x + (inner.w - total_w) / 2;
    let ol = frac.is_none();
    let fill_color = if ol { t.danger } else { t.bar_fill };
    let off = mix(t.panel_border, t.dim, 60);

    let (lit_a, lit_b) = if ol {
        (0, segs)
    } else if let Some(fv) = frac {
        if bipolar {
            let half = segs / 2;
            let k = ((fv.abs() * half as f64) + 0.5) as i32;
            let k = k.clamp(0, half);
            if fv >= 0.0 { (half, half + k) } else { (half - k, half) }
        } else {
            let k = ((fv.abs() * segs as f64) + 0.5) as i32;
            (0, k.clamp(0, segs))
        }
    } else {
        (0, 0)
    };

    for i in 0..segs {
        let x = x0 + i * (seg_w + gap);
        let major = i % 5 == 0 || i == segs - 1 || (bipolar && i == segs / 2 - 1);
        let dy = if major { 0 } else { (inner.h / 4).max(1) };
        let sr = Rect::new(x, inner.y + dy, seg_w, inner.h - dy);
        let lit = i >= lit_a && i < lit_b;
        cv.fill(sr, if lit { fill_color } else { off });
    }
    if bipolar {
        let cx = x0 + (segs / 2) * (seg_w + gap) - gap / 2;
        cv.vline(cx, r.y + 1, r.y + bar_area_h - 1, t.text);
    }

    // scale labels: min / mid / max
    let ly = r.y + bar_area_h + 1;
    let wu = |s: &str| if unit.is_empty() { s.to_string() } else { format!("{s} {unit}") };
    let (lmin, lmid, lmax) = if let Some(fs) = fs {
        if bipolar {
            (wu(&fmt_num(-fs)), wu("0"), wu(&fmt_num(fs)))
        } else {
            (wu("0"), wu(&fmt_num(fs / 2.0)), wu(&fmt_num(fs)))
        }
    } else {
        ("-".to_string(), "-".to_string(), "-".to_string())
    };
    let lab_color = t.label;
    cv.text(&f.sb, x0, ly + 12, &lmin, lab_color);
    let mid_w = f.sb.width(&lmid);
    cv.text(&f.sb, (x0 + total_w / 2 - mid_w / 2).max(x0), ly + 12, &lmid, lab_color);
    let max_w = f.sb.width(&lmax);
    cv.text(&f.sb, (x0 + total_w - max_w).max(x0), ly + 12, &lmax, lab_color);
}

/// The trend's inner grid rect: the left scale column is 58 px, the right read-outs 92.
fn trend_grid_rect(r: Rect) -> Rect {
    let left_w = 58i32;
    let right_w = 92i32;
    let pad_y = 6i32;
    Rect::new(r.x + left_w, r.y + pad_y, r.w - left_w - right_w - 4, r.h - pad_y * 2)
}

/// The trend interval chip on the trend's left, between the max and mid scale labels.
/// Tapping it cycles the interval.
fn trend_chip_rect_in(r: Rect) -> Rect {
    let gr = trend_grid_rect(r);
    let top = gr.y + 24; // under the max label
    let bot = gr.y + gr.h / 2 + 3; // above the mid label
    let y = if bot - top > 20 { top + (bot - top - 20) / 2 } else { top };
    Rect::new(r.x + 3, y, 54, 20)
}

fn draw_trend(cv: &mut Canvas, f: &Fonts, r: Rect, trend: &[f32], rel_ref: Option<f64>, t: &Theme, interval: &str, disp: f64) {
    let bg = mix(t.panel, t.bg, 70);
    cv.round(r, 4, bg, 255);
    cv.round_outline(r, 4, t.panel_border);
    let gr = trend_grid_rect(r);
    if gr.w <= 4 || gr.h <= 4 { return; }
    // the interval chip between the max and mid labels, always present
    let chip = trend_chip_rect_in(r);
    cv.round(chip, 4, t.btn, 255);
    cv.text_in(&f.sb, chip, 1, interval, t.text);
    // grid
    let grid = mix(t.panel_border, t.dim, 60);
    for i in 1..4 {
        let y = gr.y + gr.h * i / 4;
        cv.dashed_hline(gr.x, gr.x + gr.w, y, 4, 4, grid);
    }
    for i in 1..8 {
        let x = gr.x + gr.w * i / 8;
        cv.dashed_vline(x, gr.y, gr.y + gr.h, 4, 4, grid);
    }

    if trend.is_empty() {
        cv.text(&f.s, gr.x + 6, gr.y + 14, "no trend data", t.dim);
        return;
    }
    let n = gr.w.max(2) as usize;
    let start = trend.len().saturating_sub(n);
    let slice = &trend[start..];
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    let mut vmin = f32::INFINITY;
    let mut vmax = f32::NEG_INFINITY;
    for &v in slice {
        if v.is_finite() { lo = lo.min(v); hi = hi.max(v); vmin = vmin.min(v); vmax = vmax.max(v); }
    }
    if !lo.is_finite() || !hi.is_finite() {
        cv.text(&f.s, gr.x + 6, gr.y + 14, "OL / no data", t.dim);
        return;
    }
    if (hi - lo).abs() < 1e-12 {
        // a flat trace: a sliver around the value, not an arbitrary 2-unit band
        let m = (lo.abs() * 0.05).max(1e-6);
        lo -= m;
        hi += m;
    }
    let span0 = hi - lo;
    let pad_span = span0 * 0.08;
    lo -= pad_span; hi += pad_span;
    let span = hi - lo;

    // left scale labels (top=max, bottom=min of scale), in the big value's display units
    let scale_col = t.label;
    cv.text(&f.sb, r.x + 4, gr.y + 10, &fmt_num(hi as f64 * disp), scale_col);
    cv.text(&f.sb, r.x + 4, gr.y + gr.h, &fmt_num(lo as f64 * disp), scale_col);
    let mid = (hi as f64 + lo as f64) / 2.0;
    cv.text(&f.sb, r.x + 4, gr.y + gr.h / 2 + 5, &fmt_num(mid * disp), scale_col);

    // right side: observed min/max and REL
    let rx = gr.x + gr.w + 6;
    let val_col = t.reading;
    cv.text(&f.sb, rx, gr.y + 10, "MAX", t.label);
    cv.text(&f.mb, rx, gr.y + 28, &fmt_num(vmax as f64 * disp), val_col);
    cv.text(&f.sb, rx, gr.y + gr.h / 2 + 2, "MIN", t.label);
    cv.text(&f.mb, rx, gr.y + gr.h / 2 + 20, &fmt_num(vmin as f64 * disp), val_col);
    let rel_y = gr.y + gr.h - 8;
    let rel_txt = match rel_ref {
        Some(rf) => fmt_num(rf * disp),
        None => "---".to_string(),
    };
    cv.text(&f.sb, rx, rel_y - 18, "REL", t.label);
    cv.text(&f.mb, rx, rel_y, &rel_txt, if rel_ref.is_some() { t.accent } else { t.dim });

    let color = t.plot;
    let mut prev: Option<(i32, i32)> = None;
    for (i, &v) in slice.iter().enumerate() {
        let x = gr.x + i as i32;
        if x >= gr.x + gr.w { break; }
        if !v.is_finite() { prev = None; continue; }
        let yf = (hi - v) / span;
        let y = gr.y + (yf * (gr.h - 1) as f32).round() as i32;
        let y = y.clamp(gr.y, gr.y + gr.h - 1);
        if let Some((px, py)) = prev {
            thick(cv, px, py, x, y, 2, color);
        } else {
            cv.fill(Rect::new(x, y - 1, 2, 3), color);
        }
        prev = Some((x, y));
    }
}

/// The two lines of a range label in the left column: a label that fits the column stays on one
/// line; a label-like head splits at its first space ("THR 10Ω" -> "THR" / "10Ω"); a number keeps
/// its unit ("100 mV" stays whole and the caller shrinks its font with `fit_font`), so the FULL
/// SCALE caption never lands between a value and its unit. Nothing crosses the column edge.
fn range_lines(font: &Font, range: &str, cw: i32) -> (String, String) {
    if let Some(rest) = range.strip_prefix("AUTO ") {
        return ("AUTO".to_string(), rest.to_string());
    }
    if font.width(range) <= cw {
        return (range.to_string(), String::new());
    }
    match range.split_once(' ') {
        Some((a, b)) if !a.chars().next().is_some_and(|c| c.is_ascii_digit()) => {
            (a.to_string(), b.to_string())
        }
        _ => (range.to_string(), String::new()),
    }
}

/// The first font of the list whose `s` fits `w` (the last one when none does).
fn fit_font<'a>(fonts: &[&'a Font], s: &str, w: i32) -> &'a Font {
    fonts.iter().copied().find(|f| f.width(s) <= w).unwrap_or_else(|| fonts[fonts.len() - 1])
}

/// The width reserved on both sides of the value band for the unit at its right edge. A constant,
/// so the digits' size never changes with the unit of the mode (Hz, °C, mΩ all draw alike).
const UNIT_RESERVE: i32 = 121;

/// The scales the big value is drawn at. Everything is constant per face and setting: `fill`% of
/// the tallest size that fits the band and never wider than the widest normal reading
/// ("8888.88") budgets, so the digits keep one size whatever the reading says - a proportional
/// face used to be re-fit to each string's width and the display breathed bigger/smaller with
/// every digit change. Over the width budget (Mega) the digits stretch tall and condense instead,
/// the stock's display style. Returns (num_x, den_x, num_y, den_y, the drawn width, the drawn
/// cap height).
fn value_metrics(base: &Font, max_w: i32, band_h: i32, fill: i32, s: &str) -> (i32, i32, i32, i32, i32, i32) {
    let cap = (base.size * 72 / 100).max(1);
    // One scale for both directions keeps the face's proportions - separate x/y stretches looked
    // squashed. The scale is `fill`% of the largest proportional size that fits the band and the
    // width budget (seven tabular slots - the widest normal reading - inside the field), so it
    // never depends on the reading's string: a proportional face's digits differ in width and
    // fitting each string stretched and squeezed the display with every digit change.
    let budget = (tab_step(base) * 7).max(1);
    let fit = (band_h.max(1) as f64 / cap as f64).min(max_w.max(1) as f64 / budget as f64);
    let k = fit * fill as f64 / 100.0;
    let tw = base.width(s).max(1);
    let n = (k * 1024.0).round().max(1.0) as i32;
    // The height is constant whatever the reading says; only a string over the width budget
    // condenses horizontally - the stock's display style. The width is the tabular grid (a
    // fixed advance per character), not the string's rendered width: a proportional face's
    // "9.99" is narrower than "10.00", and measuring each string made the digits breathe
    // wider and narrower with every flicker across a decade. With slots the width only
    // changes when the reading gains a digit.
    let slots = (s.chars().count().max(7) as f64) * tab_step(base) as f64;
    let xs = (((max_w.max(1) as f64) * 1024.0) / slots).round().min(n as f64).max(1.0) as i32;
    (xs, 1024, n, 1024, (slots * xs as f64 / 1024.0).round() as i32, (cap as f64 * k).round() as i32)
}

pub(crate) fn fmt_seconds(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 { return "---".to_string(); }
    let (scaled, prefix) = if v >= 1.0 { (v, "") }
        else if v >= 1e-3 { (v * 1e3, "m") }
        else if v >= 1e-6 { (v * 1e6, "µ") }
        else if v >= 1e-9 { (v * 1e9, "n") }
        else { (v * 1e12, "p") };
    let digits = if scaled >= 100.0 { 2 } else if scaled >= 10.0 { 3 } else { 4 };
    format!("{scaled:.digits$} {prefix}s")
}

/// The right side of a read panel in three bands: the big value hugs the top (with a small pad
/// above and below its glyphs), the bargraph sticks to it and the trend takes whatever height is
/// left — so the trend grows when a font draws shorter. The same math in the hit tests.
fn read_bands(r: Rect, app: &App, f: &Fonts, num: &str) -> (Rect, Rect, Rect) {
    let left_w = 230;
    let rx = r.x + left_w + 10;
    let rw = r.w - left_w - 20;
    let base = value_face(f, app);
    let (_nx, _dx, _ny, _dy, _sw, scap) = value_metrics(base, rw - UNIT_RESERVE, r.h / 2, app.value_font.fill(), num);
    let top_pad = 32;
    let gap = 40;
    let bar_label_h = 18;
    let bar_h = if r.h < 340 { 26 } else { 28 };
    let value_r = Rect::new(rx, r.y + top_pad, rw, scap);
    let bar_r = Rect::new(rx, value_r.y + value_r.h + gap, rw, bar_h + bar_label_h);
    let trend_y = bar_r.y + bar_r.h + 8;
    let trend_h = (r.y + r.h - 10 - trend_y).max(40);
    (value_r, bar_r, Rect::new(rx, trend_y, rw, trend_h))
}

/// The face the big value is drawn in: the combobox's choice, Stock when the name is unknown.
fn value_face<'a>(f: &'a Fonts, app: &App) -> &'a Font {
    &f.values.iter().find(|vf| vf.name == app.value_face).unwrap_or(&f.values[0]).font
}

/// The big value in its face at `value_metrics`' scale: centred over the bargraph below and
/// hugging the top of its band. Returns the baseline.
/// The advance budgeted per value character: the widest digit or sign. The value draws on a
/// tabular grid of these, so a reading's digits hold their positions whatever the reading says -
/// a proportional face centres each string by its own width and the display walked left and
/// right with every digit change.
fn tab_step(base: &Font) -> i32 {
    "0123456789.-+".chars().map(|c| base.glyph(c).adv).max().unwrap_or(1).max(1)
}

fn value_fill(cv: &mut Canvas, base: &Font, r: Rect, s: &str, c: Rgb, m: (i32, i32, i32, i32, i32, i32)) -> i32 {
    let (nx, dx, ny, dy, _sw, scap) = m;
    let step = tab_step(base) as f64;
    let kx = nx as f64 / dx as f64;
    // the fixed field (8 slots) sits centred in the band; the string centres inside it. The
    // decimal point holds no slot of its own - it rides at the bottom right of the previous
    // digit like the seven-segment original, so the decimals do not sit half a slot off.
    let slots: f64 = s.chars().map(|c| if c == '.' { 0.5 } else { 1.0 }).sum();
    let budget = step * 8.0;
    let x0 = r.x as f64 + (r.w as f64 - budget * kx) / 2.0 + (budget - slots * step) * kx / 2.0;
    let mut slot = 0.0f64;
    for ch in s.chars() {
        if ch == '.' {
            // the decimal point takes half a slot with air on both sides - a full slot parked
            // the decimals off to the right, a bare overlay glued them to the point
            let x = (x0 + slot * step * kx + step * kx * 0.15).round() as i32;
            cv.text_scaled_xy(base, x, r.y + scap, ".", c, nx, dx, ny, dy);
            slot += 0.5;
        } else {
            let x = (x0 + slot * step * kx).round() as i32;
            cv.text_scaled_xy(base, x, r.y + scap, &ch.to_string(), c, nx, dx, ny, dy);
            slot += 1.0;
        }
    }
    r.y + scap
}

fn draw_read_panel(cv: &mut Canvas, f: &Fonts, function: &str, range: &str, parts: &(String, String), r: Rect, small: bool, t: &Theme, app: &App) {
    cv.round(r, t.radius.max(8), t.panel, 255);
    cv.round_outline(r, t.radius.max(8), t.panel_border);
    let (num, unit) = parts;
    let overload = num == "OL";
    let limit_fail = app.limit_on && matches!(app.limit_pass, Some(false));
    let limit_pass = app.limit_on && matches!(app.limit_pass, Some(true));
    let value_color = if overload || limit_fail { t.danger } else if limit_pass { t.accent } else { t.value };
    let func = app.meter.settings().function;

    let yellow = t.reading;
    if small {
        let left_w = 190;
        let left = Rect::new(r.x, r.y, left_w, r.h);
        cv.vline(left.x + left_w, left.y + 10, left.y + left.h - 10, t.panel_border);
        let cx = left.x + 14;
        let cw = left.w - 24;
        if overload {
            // the big display keeps the bench-meter "OL"; the column spells it out
            cv.text_in(&f.mb, Rect::new(cx, left.y + 10, cw, 22), 0, "OVERLOAD", t.danger);
        }
        let mid = left.y + r.h / 2;
        let fr = Rect::new(cx, mid - 40, cw, 32);
        cv.text_in(&f.lb, fr, 0, function, yellow);
        cv.text_in(&f.lb, Rect::new(cx + 1, mid - 40, cw, 32), 0, function, yellow);
        let (line2, line3) = range_lines(&f.lb, range, cw);
        let f2 = fit_font(&[&f.lb, &f.mb, &f.m, &f.s], &line2, cw);
        let r2 = Rect::new(cx, mid - 8, cw, 28);
        cv.text_in(f2, r2, 0, &line2, yellow);
        cv.text_in(f2, Rect::new(cx + 1, mid - 8, cw, 28), 0, &line2, yellow);
        if !line3.is_empty() {
            let r3 = Rect::new(cx, mid + 18, cw, 28);
            cv.text_in(&f.lb, r3, 0, &line3, yellow);
            cv.text_in(&f.lb, Rect::new(cx + 1, mid + 18, cw, 28), 0, &line3, yellow);
        }
        let read = Rect::new(r.x + left_w + 8, r.y + 4, r.w - left_w - 120, r.h - 8);
        let baseline = cv.text_in(&f.big, read, 2, num, value_color);
        if !unit.is_empty() {
            // the unit shares the value's baseline, at the right edge of the value band
            let uw = f.xl.width(unit);
            let ux = r.x + r.w - 8 - uw;
            cv.text(&f.xl, ux + 1, baseline, unit, yellow);
            cv.text(&f.xl, ux, baseline, unit, yellow);
        }
        return;
    }

    let left_w = 230;
    let left = Rect::new(r.x, r.y, left_w, r.h);
    cv.vline(left.x + left_w, left.y + 14, left.y + left.h - 14, t.panel_border);
    let cx = left.x + 16;
    let cw = left.w - 28;
    let mid = left.y + r.h / 2;
    if overload {
        // the big display keeps the bench-meter "OL"; the column spells it out
        cv.text_in(&f.lb, Rect::new(cx, left.y + 18, cw, 32), 0, "OVERLOAD", t.danger);
    }
    // Left: mode/range
    let fr = Rect::new(cx, mid - 72, cw, 56);
    cv.text_in(&f.xl, fr, 0, function, yellow);
    cv.text_in(&f.xl, Rect::new(cx + 1, mid - 72, cw, 56), 0, function, yellow);

    let (line2, line3) = range_lines(&f.big, range, cw);
    let f2 = fit_font(&[&f.big, &f.xl, &f.lb, &f.mb], &line2, cw);
    let r2 = Rect::new(cx, mid - 18, cw, 68);
    cv.text_in(f2, r2, 0, &line2, yellow);
    cv.text_in(f2, Rect::new(cx + 1, mid - 18, cw, 68), 0, &line2, yellow);
    if !line3.is_empty() {
        let r3 = Rect::new(cx, mid + 46, cw, 56);
        cv.text_in(&f.xl, r3, 0, &line3, yellow);
        cv.text_in(&f.xl, Rect::new(cx + 1, mid + 46, cw, 56), 0, &line3, yellow);
    }

    // bottom-left: the range mode and the reading resolution of the current rate (the digits the
    // manual gives). Both captions stay gray: the blue belongs to the chart and the bargraph.
    let mode_caption = if range.starts_with("AUTO") { "AUTO RANGE" } else { "MANUAL RANGE" };
    cv.text_in(&f.s, Rect::new(cx, r.y + r.h - 74, cw, 18), 0, mode_caption, t.dim);
    let halves = app.meter.settings().rate.resolution_halves(func);
    let digits = format!("{:.1} digits", halves as f64 / 2.0);
    cv.text_in(&f.s, Rect::new(cx, r.y + r.h - 50, cw, 18), 0, "RESOLUTION", t.dim);
    cv.text_in(&f.lb, Rect::new(cx, r.y + r.h - 32, cw, 28), 0, &digits, t.label);

    // Right area: the value hugs the top, the bargraph sticks to it, the trend takes the rest
    let (value_r, bar_r, trend_r) = read_bands(r, app, f, num);
    let rw = value_r.w;

    // the digits draw in their face, centred over the bargraph and clear of the unit at the right
    let base = value_face(f, app);
    let m = value_metrics(base, rw - UNIT_RESERVE, r.h / 2, app.value_font.fill(), num);
    let baseline = value_fill(cv, base, value_r, num, value_color, m);
    if !unit.is_empty() {
        // the unit shares the value's baseline, at the right edge of the value band, drawn a
        // touch smaller than the raw face so the Mega value does not run into it
        let (un, ud) = (7, 10);
        let uw = f.big.width(unit) * un / ud;
        let ux = r.x + r.w - 8 - uw;
        cv.text_scaled(&f.big, ux + 1, baseline, unit, yellow, un, ud);
        cv.text_scaled(&f.big, ux, baseline, unit, yellow, un, ud);
    }

    let bipolar = matches!(func, Function::Dcv | Function::Dci);
    let fs_base = parse_range_full_scale(range, func);
    let (frac, ol) = if let Some(last) = app.last.as_ref() {
        let fsv = fs_base.unwrap_or_else(|| last.value.abs().max(1.0));
        (bar_fraction(last.value, fsv, last.overload, bipolar), last.overload)
    } else {
        (None, false)
    };
    let range_clean = range.strip_prefix("AUTO ").unwrap_or(range);
    let mut rp = range_clean.split_whitespace();
    let fs_display = rp.next().and_then(|n| n.replace(',', ".").parse::<f64>().ok());
    let bar_unit = rp.next().unwrap_or("");
    draw_bargraph(cv, f, bar_r, if ol { None } else { frac }, bipolar, fs_display, bar_unit, t);

    let rel_ref = app.meter.reference();
    // the trend reads in the big value's display units: "99.996" sits under "099.996 mV"
    let disp = 1.0 / unit_mul(unit);
    draw_trend(cv, f, trend_r, &app.trend, rel_ref, t, &app.trend_interval_label(), disp);

    // FREQ/PERIOD: the counter also yields duty cycle and pulse width (and the reciprocal).
    // Show them in the gap between the value and the bargraph.
    if matches!(func, Function::Freq | Function::Period) {
        if let Some(last) = app.last.as_ref() {
            if let Some(duty) = last.duty_pct {
                let info_y = value_r.y + value_r.h + 24;
                let duty_txt = format!("Duty {duty:.1} %");
                cv.text(&f.lb, bar_r.x, info_y, &duty_txt, t.label);
                let period_s = if func == Function::Freq {
                    if last.raw > 0.0 { 1.0 / last.raw } else { 0.0 }
                } else {
                    if last.raw > 0.0 { last.raw } else { 0.0 }
                };
                let width = if period_s > 0.0 { format!("Width {}", fmt_seconds(period_s * duty / 100.0)) } else { "Width ---".to_string() };
                cv.text(&f.lb, bar_r.x + 200, info_y, &width, t.label);
                let other = if func == Function::Freq {
                    if period_s > 0.0 { format!("Period {}", fmt_seconds(period_s)) } else { "Period ---".to_string() }
                } else {
                    if period_s > 0.0 {
                        let hz = 1.0 / period_s;
                        let (scaled, prefix) = if hz >= 1e6 { (hz/1e6, "M") } else if hz >= 1e3 { (hz/1e3, "k") } else { (hz, "") };
                        let digits = if scaled >= 100.0 { 2 } else if scaled >= 10.0 { 3 } else { 4 };
                        format!("Freq {scaled:.digits$} {prefix}Hz")
                    } else { "Freq ---".to_string() }
                };
                cv.text(&f.mb, bar_r.x + 430, info_y, &other, t.dim);
            }
        }
    }
}

fn draw_ad(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    let Some(ad) = app.ad.as_ref() else { return };
    let r = main_rect(app);
    let y = r.y + r.h - 52;
    let ad1 = hex_bytes(ad.ad1());
    let ad2 = hex_bytes(ad.ad2());
    let raw = hex_bytes(ad.as_slice());
    cv.text(&f.s, r.x + 20, y, &format!("AD1: {ad1}"), t.dim);
    cv.text(&f.s, r.x + 20, y + 16, &format!("AD2: {ad2}"), t.dim);
    cv.text(&f.s, r.x + 20, y + 32, &format!("RAW: {raw}"), t.dim);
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
            format!("{head}…{tail}")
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

fn draw_browse(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    cv.blend(Rect::new(0, 0, W, H), rgb(0, 0, 0), 140);
    let d = menu_dialog_rect();
    cv.round(d, 8, t.panel, 255);
    cv.round_outline(d, 8, t.panel_border);
    let hdr = Rect::new(d.x, d.y + 6, d.w, 30);
    cv.text_in(&f.mb, hdr, 1, "Install update", t.text);
    let path = Rect::new(d.x + 12, d.y + 32, d.w - 24, 22);
    if app.browse_dir.is_empty() {
        cv.text_in(&f.sb, path, 1, "insert a USB stick with OpenDM858Update.GEL", t.dim);
    } else {
        cv.text_in(&f.sb, path, 1, &app.browse_dir, t.dim);
    }
    for b in browse_items(app) {
        let (fill, border) = if b.active { (t.btn_active, t.btn_active_border) } else { (t.btn, t.btn_border) };
        draw_btn(cv, b.rect, fill, border);
        cv.text_in(&f.lb, b.rect, 1, &b.label, t.text);
    }
    if let Some(name) = app.install_confirm() {
        let c = Rect::new(d.x + 30, d.y + d.h / 2 - 110, d.w - 60, 180);
        cv.round(c, 8, t.panel, 255);
        cv.round_outline(c, 8, t.accent);
        cv.text_in(&f.mb, Rect::new(c.x + 8, c.y + 10, c.w - 16, 36), 1, "Install this update?", t.text);
        cv.text_in(&f.lb, Rect::new(c.x + 8, c.y + 50, c.w - 16, 28), 1, name, t.text);
        for b in browse_confirm_items() {
            draw_btn(cv, b.rect, t.btn_active, t.btn_active_border);
            cv.text_in(&f.lb, b.rect, 1, &b.label, t.text);
        }
    }
}

fn draw_dialog(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme, title: &str) {
    cv.round(BODY, t.radius.max(8), t.panel, 255);
    cv.round_outline(BODY, t.radius.max(8), t.panel_border);
    cv.text(&f.mb, BODY.x + 14, BODY.y + 28, title, t.text);
    draw_buttons(cv, &body(app), &f.mb, t);
}

/// The settings of the current function: the continuity threshold, the sensor type; nothing to set
/// on the plain measuring functions.
fn draw_func_settings(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    let func = app.meter.settings().function;
    let title = match func {
        Function::Cont => "Continuity settings",
        Function::Sensor => "Sensor settings",
        other => other.name(),
    };
    cv.round(BODY, t.radius.max(8), t.panel, 255);
    cv.round_outline(BODY, t.radius.max(8), t.panel_border);
    cv.text(&f.mb, BODY.x + 14, BODY.y + 28, title, t.text);
    if !matches!(func, Function::Cont | Function::Sensor) {
        cv.text(&f.m, BODY.x + 14, BODY.y + 58, "no settings for this function", t.dim);
    }
    draw_buttons(cv, &body(app), &f.mb, t);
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

/// The Math page: MAX/MIN/AVG/P-P of the trend over the calculations and the clear button.
fn draw_math(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    cv.round(BODY, t.radius.max(8), t.panel, 255);
    cv.round_outline(BODY, t.radius.max(8), t.panel_border);
    cv.text(&f.mb, BODY.x + 14, BODY.y + 28, "Math", t.text);
    let (_num, unit) = app.main_parts();
    let disp = if unit.is_empty() { 1.0 } else { 1.0 / unit_mul(&unit) };
    let u = if unit.is_empty() { String::new() } else { format!(" {unit}") };
    match trend_stats(app) {
        Some((lo, hi, avg, n)) => {
            let l1 = format!("MAX {}{u}    MIN {}{u}", fmt_num(hi * disp), fmt_num(lo * disp));
            let l2 = format!("AVG {}{u}    P-P {}{u}    n {}", fmt_num(avg * disp), fmt_num((hi - lo) * disp), n);
            cv.text(&f.l, BODY.x + 14, BODY.y + 64, &l1, t.reading);
            cv.text(&f.l, BODY.x + 14, BODY.y + 94, &l2, t.label);
        }
        None => {
            cv.text(&f.m, BODY.x + 14, BODY.y + 70, "no statistics yet", t.dim);
        }
    }
    draw_buttons(cv, &body(app), &f.mb, t);
}

/// What the About page lists: what runs here and how it is set.
pub(crate) fn about_rows(app: &App) -> Vec<(String, String)> {
    let model = opendm858_hal::dm858::model::model();
    let serial = opendm858_hal::dm858::model::serial();
    let mode = if app.front.is_sim() { "simulated front end" } else { "hardware front end" };
    vec![
        ("Firmware".to_string(), format!("OpenDM858 {}", env!("CARGO_PKG_VERSION"))),
        ("Model".to_string(), format!("{} (MODEL = {})", model.name(), model.stock_code())),
        ("Serial".to_string(), if serial.is_empty() { "\u{2014}".to_string() } else { serial.to_string() }),
        ("Front end".to_string(), mode.to_string()),
        ("Value font".to_string(), app.value_face.clone()),
        ("Theme".to_string(), format!("{} \u{b7} {}", app.theme_id.name(), app.value_font.name())),
    ]
}

/// The About page: what runs here and how it is set.
fn draw_about(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    cv.round(BODY, t.radius.max(8), t.panel, 255);
    cv.round_outline(BODY, t.radius.max(8), t.panel_border);
    cv.text(&f.mb, BODY.x + 14, BODY.y + 28, "About", t.text);
    let mut y = BODY.y + 68;
    for (k, v) in about_rows(app) {
        cv.text(&f.m, BODY.x + 14, y, &k, t.dim);
        cv.text(&f.mb, BODY.x + 220, y, &v, t.text);
        y += 38;
    }
    draw_buttons(cv, &body(app), &f.mb, t);
}

fn draw_network(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    cv.round(BODY, t.radius.max(8), t.panel, 255);
    cv.round_outline(BODY, t.radius.max(8), t.panel_border);
    cv.text(&f.mb, BODY.x + 14, BODY.y + 28, "Network / Ethernet", t.text);

    let mut y = BODY.y + 50;
    for line in app.net_status.lines().take(4) {
        cv.text(&f.s, BODY.x + 14, y, line, t.label);
        y += 18;
    }
    draw_buttons(cv, &body(app), &f.mb, t);
}

/// The slider track of the brightness row (the tap target shares it).
fn brightness_track(r: Rect) -> Rect {
    Rect::new(r.x + 170, r.y + r.h / 2 - 5, r.w - 170 - 96, 10)
}

/// The brightness row: the label, a slider track with its thumb and the percent (0..=100).
fn draw_brightness_slider(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme, r: Rect) {
    draw_btn(cv, r, t.btn, t.btn_border);
    cv.text_in(&f.mb, Rect::new(r.x + 12, r.y, 150, r.h), 0, "Brightness", t.text);
    let track = brightness_track(r);
    cv.round(track, 5, t.bar, 255);
    let fill_w = track.w * app.brightness as i32 / 100;
    if fill_w > 0 {
        cv.round(Rect::new(track.x, track.y, fill_w, track.h), 5, t.accent, 255);
    }
    let tx = track.x + fill_w;
    cv.circle(tx, track.y + track.h / 2, 10, t.btn_border);
    cv.circle(tx, track.y + track.h / 2, 7, t.text);
    cv.text_in(&f.mb, Rect::new(r.x + r.w - 88, r.y, 76, r.h), 2, &format!("{}%", app.brightness), t.text);
}

/// A dropdown list under its button: the items in a framed panel.
fn draw_dropdown_panel(items: &[Button], cv: &mut Canvas, f: &Fonts, t: &Theme) {
    if items.is_empty() {
        return;
    }
    let mut x0 = items[0].rect.x;
    let mut x1 = items[0].rect.x + items[0].rect.w;
    let mut y0 = items[0].rect.y;
    let mut y1 = items[0].rect.y + items[0].rect.h;
    for b in items {
        x0 = x0.min(b.rect.x);
        x1 = x1.max(b.rect.x + b.rect.w);
        y0 = y0.min(b.rect.y);
        y1 = y1.max(b.rect.y + b.rect.h);
    }
    let bg = Rect::new(x0 - 4, y0 - 4, (x1 - x0) + 8, (y1 - y0) + 8);
    cv.round(bg, 8, t.panel, 255);
    cv.round_outline(bg, 8, t.accent);
    for b in items {
        let (fill, border) = if b.active { (t.btn_active, t.btn_active_border) } else { (t.btn, t.btn_border) };
        draw_btn(cv, b.rect, fill, border);
        cv.text_in(&f.lb, b.rect, 1, &b.label, t.text);
    }
}

/// The menu dialog with `page`, the page on show.
fn draw_menu(app: &App, page: MenuPage, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    cv.blend(Rect::new(0, 0, W, H), rgb(0, 0, 0), 140);
    let d = menu_dialog_rect();
    // panel
    cv.round(d, 8, t.panel, 255);
    cv.round_outline(d, 8, t.panel_border);
    // header
    let hdr = Rect::new(d.x, d.y, d.w, 46);
    cv.round(hdr, 8, t.bar, 255);
    cv.fill(Rect::new(d.x, d.y + 8, d.w, 38), t.bar);
    cv.hline(d.x + 1, d.x + d.w - 2, d.y + 45, t.panel_border);

    if app.menu_depth() > 1 {
        let br = menu_back_rect();
        draw_btn(cv, br, t.btn, t.btn_border);
        cv.text_in(&f.mb, br, 1, "<", t.text);
    }
    let cr = menu_close_rect();
    draw_btn(cv, cr, t.btn, t.btn_border);
    cv.text_in(&f.mb, cr, 1, "x", t.text);

    let title_x = if app.menu_depth() > 1 { d.x + 52 } else { d.x + 16 };
    cv.text(&f.mb, title_x, d.y + 30, page.title(), t.text);

    let items = menu_items(app);
    for b in &items {
        if b.action == Action::BrightnessSlider {
            draw_brightness_slider(app, cv, f, t, b.rect);
            continue;
        }
        let active = b.active;
        let is_nav = matches!(b.action, Action::MenuOpen(_));
        let (fill, border) = if active { (t.btn_active, t.btn_active_border) } else { (t.btn, t.btn_border) };
        draw_btn(cv, b.rect, fill, border);
        cv.text_in(&f.mb, Rect::new(b.rect.x + 12, b.rect.y, b.rect.w - 150, b.rect.h), 0, &b.label, t.text);
        let right_x = b.rect.x + b.rect.w - 26;
        if is_nav {
            if !b.value.is_empty() {
                cv.text_in(&f.s, Rect::new(b.rect.x + b.rect.w - 150, b.rect.y, 116, b.rect.h), 2, &b.value, t.dim);
            }
            cv.text_in(&f.mb, Rect::new(right_x, b.rect.y, 16, b.rect.h), 1, ">", t.dim);
        } else if !b.value.is_empty() {
            cv.text_in(&f.s, Rect::new(b.rect.x + b.rect.w - 136, b.rect.y, 124, b.rect.h), 2, &b.value, t.dim);
        }
    }
}

pub fn draw(app: &App, cv: &mut Canvas, f: &Fonts) {
    let t = &app.theme;
    cv.clear(t.bg);
    draw_top(app, cv, f, t);

    match app.screen {
        Screen::Main => {
            draw_read_panel(cv, f, app.meter.settings().function.name(), &app.range_label(), &app.main_parts(), main_rect(app), false, t, app);
            if let Some(s) = app.second.as_ref() {
                draw_read_panel(cv, f, s.meter.settings().function.name(), &app.second_range_label(), &app.second_parts(), SECOND, true, t, app);
                cv.text(&f.s, SECOND.x + 12, SECOND.y + 14, "2ND", t.dim);
            }
            draw_ad(app, cv, f, t);
        }
        Screen::Functions => draw_func_settings(app, cv, f, t),
        Screen::Network => draw_network(app, cv, f, t),
        Screen::Math => draw_math(app, cv, f, t),
        Screen::Trigger => draw_dialog(app, cv, f, t, "Trigger"),
        Screen::Second => draw_dialog(app, cv, f, t, "2ND Measurement"),
        Screen::About => draw_about(app, cv, f, t),
        Screen::Browse => draw_browse(app, cv, f, t),
    }

    draw_bottom(app, cv, f, t);

    // the overlays bottom to top, so what is drawn on top is what a tap reaches
    let overlays = app.overlays();
    for (i, o) in overlays.iter().enumerate() {
        match o {
            Overlay::List(kind) => draw_dropdown_panel(&list_items(app, *kind), cv, f, t),
            // a page with another page over it is the way back, not on show
            Overlay::Menu(page) => {
                if !overlays[i + 1..].iter().any(|o| matches!(o, Overlay::Menu(_))) {
                    draw_menu(app, *page, cv, f, t);
                }
            }
            Overlay::Keyboard(_) => draw_keyboard(app, cv, f, t),
            // the browser draws its question inside its own dialog
            Overlay::InstallConfirm(_) => {}
        }
    }

    if !app.toast.is_empty() {
        let tw = f.s.width(&app.toast) + 28;
        let tr = Rect::new(W / 2 - tw / 2, TOP.h + 8, tw, 28);
        cv.round(tr, 6, mix(t.bar, t.warn, 40), 255);
        cv.round_outline(tr, 6, t.warn);
        cv.text_in(&f.s, tr, 1, &app.toast, t.warn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_warmup_chip_fits_between_the_rate_button_and_the_top_buttons() {
        let f = opendm858_render::Fonts::global();
        let mut app = App::new();
        // no sample yet: no chip, and the top bar looks as it always did
        assert!(warmup_chip(&app, f).is_none());
        app.feed_internal_temp(-12.5, 0.0).unwrap();
        let fits = |app: &App, what: &str| {
            let (r, ..) = warmup_chip(app, f).unwrap_or_else(|| panic!("{what}: no room for the chip"));
            let rr = rate_btn_rect(app, &f.mb);
            let rel = top_buttons(app)[0].rect;
            assert!(r.x >= rr.x + rr.w + 12 && r.x + r.w <= rel.x - 12, "{what}: chip {r:?} between {rr:?} and {rel:?}");
        };
        for func in Function::ALL {
            app.run(Action::Function(func));
            fits(&app, func.name());
        }
        // the sensor type is the range button's label in the Sensor function, the widest labels the button shows
        app.run(Action::Function(Function::Sensor));
        for ty in SensorType::ALL {
            app.run(Action::SensorTypeSet(ty));
            fits(&app, ty.name());
        }
    }

    #[test]
    fn range_labels_stay_inside_their_column() {
        let f = opendm858_render::Fonts::global();
        let cw = 202; // the left column of the big read panel
        // AUTO splits as it always did
        assert_eq!(range_lines(&f.big, "AUTO 100 mV", cw), ("AUTO".into(), "100 mV".into()));
        // "THR 10Ω" split at its space: it crossed the column edge on one line (the CONT bug)
        assert_eq!(range_lines(&f.big, "THR 10Ω", cw), ("THR".into(), "10Ω".into()));
        // every label stays inside its column: on one line, split, or in a smaller font
        for label in ["1000 V", "10 kΩ", "TC K", "Thermistor", "2.1 V", "50 MΩ", "100 µA"] {
            let (a, b) = range_lines(&f.big, label, cw);
            let f2 = fit_font(&[&f.big, &f.xl, &f.lb, &f.mb], &a, cw);
            assert!(f2.width(&a) <= cw, "{label}: line1 {a}");
            if !b.is_empty() {
                assert!(f.xl.width(&b) <= cw, "{label}: line2 {b}");
            }
        }
        // an unbreakable label keeps its word and shrinks instead of being cut
        let (a, b) = range_lines(&f.big, "Thermistor", cw);
        assert_eq!(a, "Thermistor");
        assert!(b.is_empty());
    }
}
