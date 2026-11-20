// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Layout, hit testing and drawing of the 1024 x 600 meter screen.
//!
//! Regions, top to bottom: status line, top tabs (range, rate, math), body (the read-out, or a menu on the other
//! screens), and the bottom bar with the shortcut menus. With 2ND on, the body holds the main read-out above and the
//! 2ND read-out below it. Buttons are data ([`Button`]): the same list draws them and answers a tap, so what is drawn
//! is what is hit.

use crate::app::{full_scale_label, Action, App, Screen};
use crate::theme::{Theme, ThemeId};
use oos_dmm::{Calculation, Function, Range, Rate};
use oos_hal::dm858::range as hw_range;
use oos_render::{Canvas, Font, Fonts, Rect};

/// The DM858's 7-inch panel: 1024 x 600, the size the stock touch driver reports (`fts_get_dt_coords`).
pub const W: i32 = 1024;
pub const H: i32 = 600;

const STATUS: Rect = Rect::new(0, 0, W, 38);
const BODY: Rect = Rect::new(10, 96, 1004, 396);
/// Main read-out with 2ND on: the upper part of the body.
const MAIN_WITH_2ND: Rect = Rect::new(10, 96, 1004, 250);
/// 2ND read-out: the lower part of the body.
const SECOND: Rect = Rect::new(10, 350, 1004, 142);
/// Gap between cells, and the inset of the bottom bar from the body and the edge.
const GAP: i32 = 6;

/// A drawn, tappable control. `label` is empty for an area that carries no text, such as the 2ND read-out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub rect: Rect,
    pub label: String,
    pub action: Action,
    /// Drawn in the active accent colour (a held state, or the current choice).
    pub active: bool,
}

fn item(label: &str, action: Action, active: bool) -> Button {
    Button { rect: Rect::new(0, 0, 0, 0), label: label.to_string(), action, active }
}

/// Top tabs: range selector, rate, and the math tab.
pub fn tabs(app: &App) -> Vec<Button> {
    let s = app.meter.settings();
    let c = app.meter.calculation();
    let holding = app.meter.is_holding();
    let rate = match s.rate {
        Rate::Slow => "Slow",
        Rate::Medium => "Medium",
        Rate::Fast => "Fast",
    };
    let range = match s.range {
        Range::Auto => "AUTO".to_string(),
        Range::Index(i) => full_scale_label(s.function, i),
    };
    let auto = s.range == Range::Auto;
    let y = 42;
    let h = 46;
    let row = |x: i32, w: i32| Rect::new(x, y, w, h);
    vec![
        Button { rect: row(10, 170), label: range, action: Action::Screen(Screen::Range), active: auto },
        Button { rect: row(186, 122), label: rate.into(), action: Action::Rate, active: false },
        Button { rect: row(314, 116), label: "Math".into(), action: Action::Screen(Screen::Math), active: c != Calculation::None },
        Button { rect: row(436, 96), label: "REL".into(), action: Action::Rel, active: c == Calculation::Rel },
        Button { rect: row(538, 108), label: "Run/Hold".into(), action: Action::RunHold, active: holding },
        Button { rect: row(652, 96), label: "Single".into(), action: Action::Single, active: false },
    ]
}

/// Bottom bar: the menus the stock meter exposes. "2ND" opens the dual-measurement screen; "Utility" opens the rest.
pub fn bar(app: &App) -> Vec<Button> {
    let n = 5;
    let x0 = 10;
    let w_total = W - 20;
    let w = (w_total - (n - 1) * GAP) / n;
    let y = 500;
    let h = H - y - 8;
    let cell = |i: i32| Rect::new(x0 + i * (w + GAP), y, w, h);
    let s = app.screen;
    [
        ("Measure", Action::Screen(Screen::Functions), s == Screen::Functions),
        ("2ND", Action::Screen(Screen::Second), s == Screen::Second || app.second.is_some()),
        ("Display", Action::Screen(Screen::Display), s == Screen::Display),
        ("Trigger", Action::Screen(Screen::Trigger), s == Screen::Trigger),
        ("Utility", Action::Screen(Screen::Utility), s == Screen::Utility),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (label, action, active))| Button { rect: cell(i as i32), label: label.to_string(), action, active })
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

/// Body of the active screen: the menus or the theme picker as buttons.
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
        Screen::Display => grid(
            vec![
                item("2ND", Action::Screen(Screen::Second), app.second.is_some()),
                item("Themes", Action::Screen(Screen::Themes), false),
                item("Graph", Action::Unsupported("Graph"), false),
                item("Back", Action::Back, false),
            ],
            2,
            2,
        ),
        Screen::Utility => grid(
            vec![
                item("Beeper", Action::Beeper, app.beeper),
                item("Read AD", Action::ReadAd, false),
                item("Themes", Action::Screen(Screen::Themes), false),
                item("About", Action::About, false),
                item("NET", Action::Unsupported("NET"), false),
                item("LXI", Action::Unsupported("LXI"), false),
                item("Settings", Action::Unsupported("Settings"), false),
                item("Test", Action::Unsupported("Test"), false),
                item("Back", Action::Back, false),
            ],
            3,
            3,
        ),
        Screen::Themes => theme_buttons(app),
    }
}

fn theme_buttons(app: &App) -> Vec<Button> {
    // Visual theme picker: preview cards + back button.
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
    // 5 themes fill 5 of 6 cells; put Back in last cell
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
    cv.round(b.rect, t.radius, fill, 255);
    cv.round_outline(b.rect, t.radius, border);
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
    let y = r.y + r.h - 52;
    let ad1 = hex_bytes(ad.ad1());
    let ad2 = hex_bytes(ad.ad2());
    let raw = hex_bytes(ad.as_slice());
    // keep diagnostics subtle and out of the main reading area
    cv.text(&f.s, r.x + 16, y, &format!("AD1: {ad1}"), t.dim);
    cv.text(&f.s, r.x + 16, y + 16, &format!("AD2: {ad2}"), t.dim);
    cv.text(&f.s, r.x + 16, y + 32, &format!("RAW: {raw}"), t.dim);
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
                let tag = Rect::new(SECOND.x + 12, SECOND.y + 10, 54, 26);
                cv.round(tag, t.radius.min(6), t.accent, 255);
                cv.text_in(&f.sb, tag, 1, "2ND", t.bg);
            }
            draw_ad(app, cv, f, t);
        }
        Screen::Themes => {
            draw_theme_picker(app, cv, f, t);
        }
        _ => {
            cv.round(BODY, t.radius.max(6), t.panel, 255);
            cv.round_outline(BODY, t.radius.max(6), t.panel_border);
            draw_buttons(cv, &body(app), &f.mb, t);
        }
    }
    draw_buttons(cv, &bar(app), &f.sb, t);
}

fn draw_status(app: &App, cv: &mut Canvas, f: &Fonts, t: &Theme) {
    cv.fill(STATUS, t.bar);
    cv.line(0, STATUS.h - 1, W, STATUS.h - 1, t.panel_border);
    cv.text(&f.sb, 14, 26, "OpenDM", t.accent);
    cv.text(&f.s, 92, 26, "DM858", t.dim);
    cv.text(&f.s, 154, 26, app.theme_id.name(), t.label);

    if !app.toast.is_empty() {
        // toast centered-ish to stay visible without overlapping state
        let tw = f.s.width(&app.toast).min(420);
        let tx = 280;
        cv.text(&f.s, tx, 26, &app.toast, t.warn);
        let _ = tw;
    }

    let (state, color) = if app.meter.is_holding() { ("HOLD", t.warn) } else { ("RUN", t.ok) };
    let mut right = format!("{state}   frame {}", app.frames);
    if app.beeper {
        right = format!("BEEP   {right}");
    }
    let w = f.s.width(&right);
    cv.text(&f.s, W - 14 - w, 26, &right, color);
}

/// One read-out panel: function/range on the left, the number large/dominant, the unit on the right.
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
    cv.round(r, t.radius.max(if small { 6 } else { 8 }), t.panel, 255);
    cv.round_outline(r, t.radius.max(if small { 6 } else { 8 }), t.panel_border);

    let (num, unit) = parts;
    let overload = num == "OL";
    let reading_color = if overload { t.danger } else { t.reading };

    if small {
        let pad = 10;
        let badge = Rect::new(r.x + pad, r.y + pad, 120, 30);
        cv.round(badge, t.radius.min(6), t.btn_active, 255);
        cv.round_outline(badge, t.radius.min(6), t.accent);
        cv.text_in(&f.mb, badge, 1, function, t.accent);
        cv.text(&f.s, r.x + pad, r.y + 56, range, t.dim);

        let read = Rect::new(r.x + 140, r.y + 2, r.w - 240, r.h - 4);
        cv.text_in(&f.big, read, 2, num, reading_color);
        let unit_rect = Rect::new(r.x + r.w - 90, r.y + r.h - 44, 80, 36);
        cv.text_in(&f.l, unit_rect, 2, unit, t.unit);
        return;
    }

    // Main readout: dominant number like New Main Styles, with function/range on left and unit on right.
    let left_w = 170;
    let right_w = 150;
    let pad = 16;

    // function badge
    let badge = Rect::new(r.x + pad, r.y + pad, left_w - pad, 46);
    cv.round(badge, t.radius.min(8), t.btn_active, 255);
    cv.round_outline(badge, t.radius.min(8), t.accent);
    cv.text_in(&f.lb, badge, 1, function, t.accent);

    // range / context
    cv.text(&f.m, r.x + pad, r.y + pad + 76, range, t.label);

    // subtle vertical divider to separate info from reading (keeps layout clean)
    let div_x = r.x + left_w;
    cv.line(div_x, r.y + 12, div_x, r.y + r.h - 12, t.panel_border);

    // reading area
    let read = Rect::new(div_x + 8, r.y + 8, r.w - left_w - right_w - 16, r.h - 16);
    cv.text_in(&f.huge, read, 2, num, reading_color);

    // unit block on the right
    let unit_rect = Rect::new(r.x + r.w - right_w, r.y + r.h / 2 - 10, right_w - pad, 70);
    cv.text_in(&f.xl, unit_rect, 2, unit, t.unit);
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

        // card bg uses the theme's own palette to preview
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

    // Back button in last slot (hit target is the whole cell per theme_buttons)
    let hit_back = Rect::new(inner.x + 2 * (cw + GAP), inner.y + 1 * (ch + GAP), cw, ch);
    let bdraw = Button {
        rect: Rect::new(hit_back.x + 8, hit_back.y + hit_back.h - 42, hit_back.w - 16, 34),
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
        assert!(cv.px.iter().any(|&p| p == app.theme.reading), "read-out drawn");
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
