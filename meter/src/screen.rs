// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Layout, hit testing and drawing of the 1024 x 600 meter screen.
//!
//! Stock-like arrangement: status, top tabs, body (read-out or menu), and a compact bottom bar.

use crate::app::{full_scale_label, Action, App, Screen};
use crate::theme::{Theme, ThemeId};
use oos_dmm::{Calculation, Function, Range, Rate};
use oos_hal::dm858::range as hw_range;
use oos_render::{Canvas, Font, Fonts, Rect, Rgb};

/// The DM858's 7-inch panel: 1024 x 600.
pub const W: i32 = 1024;
pub const H: i32 = 600;

const YELLOW: Rgb = oos_render::rgb(0xf2, 0xf0, 0x20);

const STATUS: Rect = Rect::new(0, 0, W, 36);
const BODY: Rect = Rect::new(16, 92, 992, 424);
/// Main read-out with 2ND on: upper part of the body.
const MAIN_WITH_2ND: Rect = Rect::new(16, 92, 992, 270);
/// 2ND read-out: lower part of the body.
const SECOND: Rect = Rect::new(16, 370, 992, 146);
/// Compact bottom bar (increased ~1/3 from previous compact size).
const BAR_RECT: Rect = Rect::new(16, 544, 992, 48);
const GAP: i32 = 8;

/// A drawn, tappable control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub rect: Rect,
    pub label: String,
    pub action: Action,
    pub active: bool,
}

fn item(label: &str, action: Action, active: bool) -> Button {
    Button { rect: Rect::new(0, 0, 0, 0), label: label.to_string(), action, active }
}

/// Top tabs (stock-like): range selector, rate, and math.
pub fn tabs(app: &App) -> Vec<Button> {
    let s = app.meter.settings();
    let c = app.meter.calculation();
    let rate = match s.rate {
        Rate::Slow => "Slow",
        Rate::Medium => "Medium",
        Rate::Fast => "Fast",
    };
    let range = if s.function == Function::Cont {
        format!("THR {:.0}Ω", app.cont_threshold)
    } else if s.function == Function::Diode {
        "2 V".to_string()
    } else {
        match s.range {
            Range::Auto => "AUTO".to_string(),
            Range::Index(i) => full_scale_label(s.function, i),
        }
    };
    let auto = s.range == Range::Auto;
    let y = 42;
    let h = 40;
    let row = |x: i32, w: i32| Rect::new(x, y, w, h);
    vec![
        Button { rect: row(16, 220), label: range, action: Action::Screen(Screen::Range), active: auto || s.function == Function::Cont || app.screen == Screen::Range },
        Button { rect: row(244, 170), label: rate.into(), action: Action::Rate, active: false },
        Button {
            rect: row(422, 220),
            label: if c == Calculation::None { "Math".into() } else { c.name().into() },
            action: Action::Screen(Screen::Math),
            active: c != Calculation::None || app.screen == Screen::Math,
        },
    ]
}

/// Bottom bar (stock-like, compact): 6 shortcut cells.
pub fn bar(app: &App) -> Vec<Button> {
    let s = app.screen;
    let cells = [
        ("Measure", Action::Screen(Screen::Functions), s == Screen::Functions),
        ("Display", Action::Screen(Screen::Display), s == Screen::Display),
        ("Math", Action::Screen(Screen::Math), s == Screen::Math),
        ("Trigger", Action::Screen(Screen::Trigger), s == Screen::Trigger),
        ("REL", Action::Rel, app.meter.calculation() == Calculation::Rel),
        ("Utility", Action::Screen(Screen::Utility), s == Screen::Utility),
    ];
    let cw = (BAR_RECT.w - 5 * GAP) / 6;
    cells
        .into_iter()
        .enumerate()
        .map(|(i, (label, action, active))| Button {
            rect: Rect::new(BAR_RECT.x + i as i32 * (cw + GAP), BAR_RECT.y, cw, BAR_RECT.h),
            label: label.into(),
            action,
            active,
        })
        .collect()
}

/// Lays `items` into a `cols` x `rows` grid filling the body.
fn grid(mut items: Vec<Button>, cols: i32, rows: i32) -> Vec<Button> {
    let cw = (BODY.w - (cols - 1) * GAP) / cols;
    let ch = (BODY.h - (rows - 1) * GAP) / rows;
    for (i, b) in items.iter_mut().enumerate() {
        let c = i as i32 % cols;
        let r = i as i32 / cols;
        b.rect = Rect::new(BODY.x + c * (cw + GAP), BODY.y + r * (ch + GAP), cw, ch);
    }
    items
}

/// Body of the active screen.
pub fn body(app: &App) -> Vec<Button> {
    match app.screen {
        Screen::Main => Vec::new(),
        Screen::Functions => {
            let cur = app.meter.settings().function;
            let mut items: Vec<Button> = Function::ALL
                .iter()
                .map(|&f| item(f.name(), Action::Function(f), f == cur))
                .collect();
            items.push(item("Back", Action::Back, false));
            grid(items, 4, 4)
        }
        Screen::Range => {
            let s = app.meter.settings();
            if s.function == Function::Cont {
                let thr = format!("THR {:.0} Ω", app.cont_threshold);
                let items = vec![
                    item("−", Action::ContThresholdDown, false),
                    item("+", Action::ContThresholdUp, false),
                    item(&thr, Action::ContThresholdUp, true),
                    item("Back", Action::Back, false),
                ];
                grid(items, 2, 2)
            } else {
                let count = hw_range::range_count(s.function.wire()) as u8;
                let mut items = vec![item("AUTO", Action::Auto, s.range == Range::Auto)];
                for i in 0..count {
                    let label = full_scale_label(s.function, i);
                    let active = s.range == Range::Index(i);
                    items.push(item(&label, Action::Range(i), active));
                }
                items.push(item("Back", Action::Back, false));
                let cols = if items.len() <= 4 { 2 } else if items.len() <= 6 { 3 } else { 4 };
                let rows = ((items.len() as i32) + cols - 1) / cols;
                grid(items, cols, rows.max(2))
            }
        }
        Screen::Math => {
            let c = app.meter.calculation();
            let mut items: Vec<Button> = Calculation::ALL
                .iter()
                .filter(|&&x| x != Calculation::Pf)
                .map(|&x| item(x.name(), Action::Calc(x), x == c))
                .collect();
            items.push(item("ZERO", Action::Zero, false));
            items.push(item("Back", Action::Back, false));
            grid(items, 4, 3)
        }
        Screen::Trigger => {
            let holding = app.meter.is_holding();
            grid(
                vec![
                    item("Auto Trig", Action::Run, !holding),
                    item("Single", Action::Single, false),
                    item("Hold", Action::RunHold, holding),
                    item("Back", Action::Back, false),
                ],
                2,
                2,
            )
        }
        Screen::Second => {
            let on = app.second.as_ref().map(|s| s.meter.settings().function);
            let mut items = vec![item("Off", Action::Second(None), on.is_none())];
            items.extend(Function::ALL.iter().map(|&f| item(f.name(), Action::Second(Some(f)), on == Some(f))));
            items.push(item("Back", Action::Back, false));
            grid(items, 4, 4)
        }
        Screen::Display => {
            let b = format!("Bright {}%", app.brightness);
            grid(
                vec![
                    item("Bright −", Action::BrightnessDown, false),
                    item(&b, Action::BrightnessUp, false),
                    item("Bright +", Action::BrightnessUp, false),
                    item("2ND", Action::Screen(Screen::Second), app.second.is_some()),
                    item("Themes", Action::Screen(Screen::Themes), false),
                    item("Back", Action::Back, false),
                ],
                3,
                2,
            )
        },
        Screen::Utility => grid(
            vec![
                item("Beeper", Action::Beeper, app.beeper),
                item("Read AD", Action::ReadAd, false),
                item("Themes", Action::Screen(Screen::Themes), false),
                item("About", Action::About, false),
                item("NET", Action::Screen(Screen::Network), app.screen == Screen::Network),
                item("LXI", Action::Unsupported("LXI"), false),
                item("Settings", Action::Unsupported("Settings"), false),
                item("Test", Action::Unsupported("Test"), false),
                item("Back", Action::Back, false),
            ],
            3,
            3,
        ),
        Screen::Themes => theme_buttons(app),
        Screen::Network => network_buttons(app),
    }
}

fn network_buttons(app: &App) -> Vec<Button> {
    let top_h = 156;
    let area = Rect::new(BODY.x, BODY.y + top_h, BODY.w, BODY.h - top_h);
    let cols = 4;
    let rows = 4;
    let cw = (area.w - (cols - 1) * GAP) / cols;
    let ch = (area.h - (rows - 1) * GAP) / rows;
    let mut out = Vec::new();
    let mut push_at = |idx: i32, label: String, action: Action, active: bool| {
        let c = idx % cols;
        let r = idx / cols;
        out.push(Button {
            rect: Rect::new(area.x + c * (cw + GAP), area.y + r * (ch + GAP), cw, ch),
            label,
            action,
            active,
        });
    };

    push_at(0, format!("Mode: {}", app.net.mode.name()), Action::NetModeToggle, false);
    push_at(1, format!("SSH: {}", if app.net.ssh_enabled { "On" } else { "Off" }), Action::NetSshToggle, app.net.ssh_enabled);
    push_at(2, "Apply".to_string(), Action::NetApply, false);
    push_at(3, "Refresh".to_string(), Action::NetRefresh, false);

    push_at(4, "IP".to_string(), Action::NetField(0), app.net_edit_field == 0);
    push_at(5, "Mask".to_string(), Action::NetField(1), app.net_edit_field == 1);
    push_at(6, "GW".to_string(), Action::NetField(2), app.net_edit_field == 2);
    push_at(7, "DNS".to_string(), Action::NetField(3), app.net_edit_field == 3);

    push_at(8, "Oct 1".to_string(), Action::NetOctetSel(0), app.net_edit_octet == 0);
    push_at(9, "Oct 2".to_string(), Action::NetOctetSel(1), app.net_edit_octet == 1);
    push_at(10, "Oct 3".to_string(), Action::NetOctetSel(2), app.net_edit_octet == 2);
    push_at(11, "Oct 4".to_string(), Action::NetOctetSel(3), app.net_edit_octet == 3);

    push_at(12, "-10".to_string(), Action::NetOctetStep(-10), false);
    push_at(13, "-1".to_string(), Action::NetOctetStep(-1), false);
    push_at(14, "+1".to_string(), Action::NetOctetStep(1), false);
    push_at(15, "Back".to_string(), Action::Back, false);
    out
}

fn theme_buttons(app: &App) -> Vec<Button> {
    let cols = 3;
    let rows = 2;
    let cw = (BODY.w - (cols - 1) * GAP) / cols;
    let ch = (BODY.h - (rows - 1) * GAP) / rows;
    let mut out = Vec::new();
    for (i, &id) in ThemeId::ALL.iter().enumerate() {
        let c = i as i32 % cols;
        let r = i as i32 / cols;
        out.push(Button {
            rect: Rect::new(BODY.x + c * (cw + GAP), BODY.y + r * (ch + GAP), cw, ch),
            label: id.name().to_string(),
            action: Action::Theme(id),
            active: id == app.theme_id,
        });
    }
    out.push(Button {
        rect: Rect::new(BODY.x + 2 * (cw + GAP), BODY.y + 1 * (ch + GAP), cw, ch),
        label: "Back".to_string(),
        action: Action::Back,
        active: false,
    });
    out
}

/// Where the main read-out is: the whole body, or its upper part while 2ND is on.
fn main_rect(app: &App) -> Rect {
    if app.second.is_some() {
        MAIN_WITH_2ND
    } else {
        BODY
    }
}

/// The 2ND area as a tap target: swaps the two measurements. Only on the main screen with 2ND on.
fn second_area(app: &App) -> Option<Button> {
    (app.screen == Screen::Main && app.second.is_some()).then(|| Button {
        rect: SECOND,
        label: String::new(),
        action: Action::Swap,
        active: false,
    })
}

/// The action under a tap, if any.
pub fn hit(app: &App, x: i32, y: i32) -> Option<Action> {
    tabs(app)
        .into_iter()
        .chain(body(app))
        .chain(second_area(app))
        .chain(bar(app))
        .find(|b| b.rect.contains(x, y))
        .map(|b| b.action)
}

fn draw_buttons(cv: &mut Canvas, buttons: &[Button], font: &Font, t: &Theme) {
    for b in buttons {
        draw_button(cv, b, font, t);
    }
}

fn draw_button(cv: &mut Canvas, b: &Button, font: &Font, t: &Theme) {
    let (fill, border, text) = if b.active {
        (t.btn_active, t.btn_active_border, t.text)
    } else {
        (t.btn, t.btn_border, t.label)
    };
    cv.round(b.rect, t.radius.min(6), fill, 255);
    cv.round_outline(b.rect, t.radius.min(6), border);
    cv.text_in(font, b.rect, 1, &b.label, text);
}

/// Draws the whole screen into `cv`.
fn hex_bytes(bytes: &[u8]) -> String {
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

fn draw_ad(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    let Some(ad) = app.ad.as_ref() else { return };
    let r = main_rect(app);
    let y = r.y + r.h - 50;
    let ad1 = hex_bytes(ad.ad1());
    let ad2 = hex_bytes(ad.ad2());
    let raw = hex_bytes(ad.as_slice());
    cv.text(&f.s, r.x + 180, y, &format!("AD1: {ad1}"), t.dim);
    cv.text(&f.s, r.x + 180, y + 16, &format!("AD2: {ad2}"), t.dim);
    cv.text(&f.s, r.x + 180, y + 32, &format!("RAW: {raw}"), t.dim);
}

pub fn draw(app: &App, cv: &mut Canvas, f: &Fonts) {
    let t = &app.theme;
    cv.clear(t.bg);
    draw_status(app, cv, f, t);
    draw_buttons(cv, &tabs(app), &f.mb, t);
    match app.screen {
        Screen::Main => {
            draw_read_panel(
                cv,
                f,
                app.meter.settings().function.name(),
                &app.range_label(),
                &app.main_parts(),
                main_rect(app),
                false,
                t,
            );
            if let Some(s) = app.second.as_ref() {
                draw_read_panel(
                    cv,
                    f,
                    s.meter.settings().function.name(),
                    &app.second_range_label(),
                    &app.second_parts(),
                    SECOND,
                    true,
                    t,
                );
                cv.text(&f.s, SECOND.x + 12, SECOND.y + 14, "2ND", t.dim);
            }
            draw_ad(app, cv, f, t);
        }
        Screen::Themes => {
            draw_theme_picker(app, cv, f, t);
        }
        Screen::Network => {
            draw_network(app, cv, f, t);
        }
        _ => {
            cv.rect(BODY, t.panel_border);
            draw_buttons(cv, &body(app), &f.mb, t);
        }
    }
    draw_buttons(cv, &bar(app), &f.sb, t);
}

fn draw_status(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    cv.fill(STATUS, t.bar);
    cv.line(0, STATUS.h - 1, W, STATUS.h - 1, t.panel_border);
    cv.text(&f.sb, 16, 24, "OpenDM", t.accent);
    cv.text(&f.s, 92, 24, "DM858", t.dim);
    cv.text(&f.s, 150, 24, app.theme_id.name(), t.label);

    if !app.toast.is_empty() {
        cv.text(&f.s, 250, 24, &app.toast, t.warn);
    }

    let (state, color) = if app.meter.is_holding() { ("HOLD", t.warn) } else { ("RUN", t.ok) };
    let mut right = format!("{state}   frame {}", app.frames);
    if app.beeper {
        right = format!("BEEP   {right}");
    }
    let w = f.s.width(&right);
    cv.text(&f.s, W - 16 - w, 24, &right, color);
}

/// One read-out panel (stock-like): function/range on left, dominant yellow value, unit at top-right.
fn draw_read_panel(
    cv: &mut Canvas,
    f: &Fonts,
    function: &str,
    range: &str,
    parts: &(String, String),
    r: Rect,
    small: bool,
    t: &Theme,
) {
    // Contrasting (yellow) window border as requested
    cv.rect(r, YELLOW);

    let (num, unit) = parts;
    let overload = num == "OL";
    let value_color = if overload { t.danger } else { YELLOW };

    if small {
        let left_w = 150;
        let left = Rect::new(r.x, r.y, left_w, r.h);
        let cx = left.x + 6;
        let cw = left.w - 12;
        let mid = left.y + left.h / 2;
        cv.text_in(&f.lb, Rect::new(cx, mid - 34, cw, 34), 1, function, YELLOW);
        cv.text_in(&f.m, Rect::new(cx, mid + 2, cw, 28), 1, range, YELLOW);

        let read = Rect::new(r.x + left_w, r.y + 4, r.w - left_w - 120, r.h - 8);
        cv.text_in(&f.big, read, 2, num, value_color);

        if !unit.is_empty() {
            let ur = Rect::new(r.x + r.w - 110, r.y + 6, 100, 36);
            cv.text_in(&f.l, ur, 2, unit, YELLOW);
        }
        return;
    }

    // Left info column: current mode and range centered, stacked, yellow
    let left_w = 180;
    let left = Rect::new(r.x, r.y, left_w, r.h);
    let cx = left.x + 8;
    let cw = left.w - 16;
    let mid = left.y + left.h / 2;
    cv.text_in(&f.xl, Rect::new(cx, mid - 56, cw, 56), 1, function, YELLOW);
    cv.text_in(&f.l, Rect::new(cx, mid + 2, cw, 40), 1, range, YELLOW);

    // Reading area (dominant), shifted a bit from the right edge
    let read = Rect::new(r.x + left_w, r.y, r.w - left_w - 48, r.h);
    cv.text_in(&f.xhuge, read, 2, num, value_color);

    // Unit in top-right corner of the value window (stock-like)
    if !unit.is_empty() {
        let ur = Rect::new(r.x + r.w - 170, r.y + 8, 160, 48);
        cv.text_in(&f.xl, ur, 2, unit, YELLOW);
    }
}


fn draw_network(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    cv.round(BODY, t.radius.max(8), t.panel, 255);
    cv.round_outline(BODY, t.radius.max(8), t.panel_border);
    cv.text(&f.mb, BODY.x + 14, BODY.y + 28, "Network / Ethernet", t.text);

    let info = Rect::new(BODY.x + 14, BODY.y + 40, BODY.w - 28, 120);
    // status lines
    let mut y = info.y + 18;
    for line in app.net_status.lines().take(4) {
        cv.text(&f.s, info.x, y, line, t.label);
        y += 18;
    }

    // editable config summary
    let field_name = match app.net_edit_field { 0 => "IP", 1 => "Mask", 2 => "GW", _ => "DNS" };
    let cfg = format!(
        "Cfg [{} oct {}]: IP={}  Mask={}  GW={}  DNS={}",
        field_name,
        app.net_edit_octet + 1,
        app.net.ip, app.net.mask, app.net.gw, app.net.dns
    );
    cv.text(&f.s, info.x, BODY.y + 136, &cfg, t.dim);

    // buttons (positioned by body())
    draw_buttons(cv, &body(app), &f.mb, t);
}

fn draw_theme_picker(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    cv.round(BODY, t.radius.max(8), t.panel, 255);
    cv.round_outline(BODY, t.radius.max(8), t.panel_border);
    cv.text(&f.mb, BODY.x + 14, BODY.y + 28, "Themes", t.text);
    cv.text(&f.s, BODY.x + 92, BODY.y + 27, "Select visual style", t.dim);

    let inner = Rect::new(BODY.x + 12, BODY.y + 42, BODY.w - 24, BODY.h - 54);
    let cols = 3;
    let rows = 2;
    let cw = (inner.w - (cols - 1) * GAP) / cols;
    let ch = (inner.h - (rows - 1) * GAP) / rows;

    for (i, &id) in ThemeId::ALL.iter().enumerate() {
        let c = i as i32 % cols;
        let r = i as i32 / cols;
        let rect = Rect::new(inner.x + c * (cw + GAP), inner.y + r * (ch + GAP), cw, ch);
        let th = id.theme();
        let active = id == app.theme_id;
        let border = if active { t.accent } else { t.panel_border };

        cv.round(rect, t.radius.max(8), th.bg, 255);
        cv.round_outline(rect, t.radius.max(8), border);
        if active {
            cv.round_outline(Rect::new(rect.x + 1, rect.y + 1, rect.w - 2, rect.h - 2), t.radius.max(6), border);
        }

        let pr = rect.inset(10);
        let top_h = 20;
        cv.round(Rect::new(pr.x, pr.y, pr.w, top_h), 5, th.bar, 255);
        cv.text(&f.s, pr.x + 8, pr.y + 14, id.name(), th.text);

        let read_h = pr.h - top_h - 30 - 10;
        if read_h > 24 {
            let rr = Rect::new(pr.x, pr.y + top_h + 6, pr.w, read_h);
            cv.round(rr, 6, th.panel, 255);
            cv.round_outline(rr, 6, th.panel_border);
            cv.text(&f.mb, rr.x + 12, rr.y + rr.h / 2 + 6, "-12.345", th.reading);
            cv.text(&f.s, rr.x + rr.w - 34, rr.y + rr.h - 8, "V", th.unit);
        }

        let by = pr.y + pr.h - 24;
        let bw = (pr.w - 8) / 3;
        for j in 0..3 {
            let br = Rect::new(pr.x + j * (bw + 4), by, bw, 22);
            let bc = if j == 0 { th.btn_active_border } else { th.btn_border };
            cv.round(br, 5, th.btn, 255);
            cv.round_outline(br, 5, bc);
        }
    }

    // draw a visual Back control in the last card area (hit target is the card cell)
    let hit_back = Rect::new(inner.x + 2 * (cw + GAP), inner.y + 1 * (ch + GAP), cw, ch);
    let bdraw = Button {
        rect: Rect::new(hit_back.x + 10, hit_back.y + hit_back.h - 40, hit_back.w - 20, 30),
        label: "Back".to_string(),
        action: Action::Back,
        active: false,
    };
    draw_button(cv, &bdraw, &f.mb, t);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_on_a_tab_or_a_bar_cell_hits_that_control() {
        let app = App::new();
        let auto = tabs(&app)[0].rect;
        assert_eq!(hit(&app, auto.x + 5, auto.y + 5), Some(Action::Screen(Screen::Range)));
        let trig = bar(&app)[3].rect;
        assert_eq!(hit(&app, trig.x + 5, trig.y + 5), Some(Action::Screen(Screen::Trigger)));
        assert_eq!(hit(&app, 400, 200), None, "the read-out itself does nothing");
    }

    #[test]
    fn menus_hit_their_own_buttons_and_back_returns() {
        let mut app = App::new();
        app.run(Action::Screen(Screen::Functions));
        let cells = body(&app);
        assert_eq!(cells.len(), 13);
        let freq = cells.iter().find(|b| b.label == "FREQ").unwrap().rect;
        assert_eq!(hit(&app, freq.x + 3, freq.y + 3), Some(Action::Function(Function::Freq)));
        let back = cells.last().unwrap().rect;
        assert_eq!(hit(&app, back.x + 3, back.y + 3), Some(Action::Back));
    }

    #[test]
    fn tapping_the_2nd_area_swaps_only_with_2nd_on() {
        let mut app = App::new();
        assert_eq!(hit(&app, 400, 420), None);
        app.run(Action::Second(Some(Function::Acv)));
        assert_eq!(hit(&app, 400, 420), Some(Action::Swap));
        app.run(Action::Screen(Screen::Display));
        let second = body(&app).iter().find(|b| b.label == "2ND").unwrap().rect;
        assert_eq!(hit(&app, second.x + 3, second.y + 3), Some(Action::Screen(Screen::Second)));
    }

    #[test]
    fn buttons_stay_on_the_screen_and_do_not_overlap() {
        let mut app = App::new();
        app.run(Action::Second(Some(Function::Ohm2)));
        for s in [
            Screen::Main,
            Screen::Functions,
            Screen::Range,
            Screen::Math,
            Screen::Trigger,
            Screen::Second,
            Screen::Display,
            Screen::Utility,
            Screen::Themes,
            Screen::Network,
        ] {
            app.screen = s;
            let all: Vec<Button> = tabs(&app)
                .into_iter()
                .chain(body(&app))
                .chain(second_area(&app))
                .chain(bar(&app))
                .collect();
            for b in &all {
                assert!(
                    b.rect.x >= 0 && b.rect.y >= 0 && b.rect.x + b.rect.w <= W && b.rect.y + b.rect.h <= H,
                    "out of bounds: {:?} on {:?}",
                    b,
                    s
                );
            }
            for (i, a) in all.iter().enumerate() {
                for b in &all[i + 1..] {
                    let ov = a.rect.x < b.rect.x + b.rect.w
                        && b.rect.x < a.rect.x + a.rect.w
                        && a.rect.y < b.rect.y + b.rect.h
                        && b.rect.y < a.rect.y + a.rect.h;
                    assert!(!ov, "{:?} overlaps {:?} on {:?}", a.label, b.label, s);
                }
            }
        }
    }

    #[test]
    fn range_menu_offers_auto_and_fixed_ranges() {
        let mut app = App::new();
        app.run(Action::Screen(Screen::Range));
        let cells = body(&app);
        assert!(cells.iter().any(|b| b.label == "AUTO" && b.action == Action::Auto));
        assert!(cells.iter().any(|b| b.label == "100 mV" && b.action == Action::Range(0)));
        assert!(cells.iter().any(|b| b.label == "Back" && b.action == Action::Back));
        let mv100 = cells.iter().find(|b| b.label == "100 mV").unwrap().rect;
        assert_eq!(hit(&app, mv100.x + 3, mv100.y + 3), Some(Action::Range(0)));
    }

    #[test]
    fn theme_selection_works() {
        let mut app = App::new();
        app.run(Action::Screen(Screen::Themes));
        let cells = body(&app);
        assert!(cells.iter().any(|b| b.label == "Noir" && b.action == Action::Theme(ThemeId::Noir)));
        app.run(Action::Theme(ThemeId::Noir));
        assert_eq!(app.theme_id, ThemeId::Noir);
        assert_eq!(app.screen, Screen::Main);
    }

    #[test]
    fn the_screens_draw() {
        let fonts = Fonts::load();
        let mut cv = Canvas::new(W, H);
        let mut app = App::new();
        draw(&app, &mut cv, &fonts);
        assert!(cv.px.iter().any(|&p| p == YELLOW), "read-out drawn in yellow");
        app.run(Action::Second(Some(Function::Acv)));
        draw(&app, &mut cv, &fonts);
        app.run(Action::Screen(Screen::Math));
        draw(&app, &mut cv, &fonts);
        app.screen = Screen::Themes;
        draw(&app, &mut cv, &fonts);
        for id in ThemeId::ALL {
            app.theme_id = id;
            app.theme = id.theme();
            app.screen = Screen::Main;
            draw(&app, &mut cv, &fonts);
        }
        assert_eq!(cv.px.len(), (W * H) as usize);
    }
}
