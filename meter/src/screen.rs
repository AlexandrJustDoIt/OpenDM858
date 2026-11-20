// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Layout, hit testing and drawing of the 1024 x 600 meter screen.
//!
//! Regions, top to bottom: status line, top tabs (range, rate, math), body (the read-out, or a menu on the other
//! screens), and the bottom bar with the shortcut menus. With 2ND on, the body holds the main read-out above and the
//! 2ND read-out below it. Buttons are data ([`Button`]): the same list draws them and answers a tap, so what is drawn
//! is what is hit.

use crate::app::{full_scale_label, Action, App, Screen};
use oos_dmm::{Calculation, Function, Range, Rate};
use oos_hal::dm858::range as hw_range;
use oos_render::{Canvas, Font, Fonts, Rect, Rgb};

/// The DM858's 7-inch panel: 1024 x 600, the size the stock touch driver reports (`fts_get_dt_coords`).
pub const W: i32 = 1024;
pub const H: i32 = 600;

/// OpenDM palette (ui/src/ui.rs).
const BG: Rgb = oos_render::rgb(0x0a, 0x0a, 0x0b);
const BAR: Rgb = oos_render::rgb(0x15, 0x15, 0x16);
const BTN: Rgb = oos_render::rgb(0x1e, 0x1e, 0x20);
const BTN_BORDER: Rgb = oos_render::rgb(0x34, 0x34, 0x37);
const TEXT: Rgb = oos_render::rgb(0xf2, 0xf2, 0xf2);
const LABEL: Rgb = oos_render::rgb(0xc8, 0xc8, 0xc8);
const DIM: Rgb = oos_render::rgb(0x90, 0x90, 0x92);
const GREEN: Rgb = oos_render::rgb(0x3f, 0xb9, 0x50);
const RED: Rgb = oos_render::rgb(0xf8, 0x51, 0x49);
const AMBER: Rgb = oos_render::rgb(0xe3, 0xb3, 0x41);
const BLUE: Rgb = oos_render::rgb(0x79, 0xa6, 0xff);

const STATUS: Rect = Rect::new(0, 0, W, 36);
const BODY: Rect = Rect::new(16, 96, 992, 404);
/// Main read-out with 2ND on: the upper part of the body.
const MAIN_WITH_2ND: Rect = Rect::new(16, 96, 992, 250);
/// 2ND read-out: the lower part of the body. Tapping it swaps the two measurements.
const SECOND: Rect = Rect::new(16, 354, 992, 146);
const BAR_RECT: Rect = Rect::new(16, 512, 992, 72);
const GAP: i32 = 8;
const RADIUS: i32 = 8;

/// A control on screen: where it is, what it says, what it does.
#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub rect: Rect,
    pub label: String,
    pub action: Action,
    pub active: bool,
}

/// Top tabs: range selector, rate, and the math tab.
pub fn tabs(app: &App) -> Vec<Button> {
    let s = app.meter.settings();
    let row = |x: i32, w: i32| Rect::new(x, 44, w, 40);
    let rate = match s.rate {
        Rate::Slow => "Slow",
        Rate::Medium => "Medium",
        Rate::Fast => "Fast",
    };
    let calc = app.meter.calculation();
    vec![
        Button {
            rect: row(16, 220),
            label: "AUTO".into(),
            action: Action::Screen(Screen::Range),
            active: s.range == Range::Auto || app.screen == Screen::Range,
        },
        Button { rect: row(244, 170), label: rate.into(), action: Action::Rate, active: false },
        Button {
            rect: row(430, 240),
            label: if calc == Calculation::None { "Math".into() } else { calc.name().into() },
            action: Action::Screen(Screen::Math),
            active: calc != Calculation::None,
        },
    ]
}

/// The six bottom cells: shortcut menus and diagnostics.
pub fn bar(app: &App) -> Vec<Button> {
    let cells = [
        ("Measure", Action::Screen(Screen::Functions), app.screen == Screen::Functions),
        ("Display", Action::Screen(Screen::Display), app.screen == Screen::Display),
        ("Math", Action::Screen(Screen::Math), app.screen == Screen::Math),
        ("Trigger", Action::Screen(Screen::Trigger), app.screen == Screen::Trigger),
        ("REL", Action::Rel, app.meter.calculation() == Calculation::Rel),
        ("Utility", Action::Screen(Screen::Utility), app.screen == Screen::Utility),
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

/// Grid of the body on the menu screens. The last cell is `Back` where the menu has one.
fn grid(items: Vec<(String, Action, bool)>, cols: i32, rows: i32) -> Vec<Button> {
    let cw = (BODY.w - (cols - 1) * GAP) / cols;
    let ch = (BODY.h - (rows - 1) * GAP) / rows;
    items
        .into_iter()
        .enumerate()
        .map(|(i, (label, action, active))| {
            let (c, r) = (i as i32 % cols, i as i32 / cols);
            Button {
                rect: Rect::new(BODY.x + c * (cw + GAP), BODY.y + r * (ch + GAP), cw, ch),
                label,
                action,
                active,
            }
        })
        .collect()
}

fn item(label: &str, action: Action, active: bool) -> (String, Action, bool) {
    (label.to_string(), action, active)
}

/// The buttons of the body for the current screen (none on the main screen, which shows the read-out).
pub fn body(app: &App) -> Vec<Button> {
    let s = app.meter.settings();
    let current = s.function;
    match app.screen {
        Screen::Main => Vec::new(),
        Screen::Functions => {
            let mut items: Vec<_> = Function::ALL.iter().map(|&f| item(f.name(), Action::Function(f), f == current)).collect();
            items.push(item("Back", Action::Back, false));
            grid(items, 4, 4)
        }
        Screen::Range => {
            let mut items: Vec<_> = vec![item("AUTO", Action::Auto, s.range == Range::Auto)];
            let count = hw_range::range_count(current.wire());
            for i in 0..count {
                let active = matches!(s.range, Range::Index(r) if r == i as u8);
                items.push(item(&full_scale_label(current, i as u8), Action::Range(i as u8), active));
            }
            items.push(item("Back", Action::Back, false));
            let rows = if items.len() <= 8 { 2 } else { 3 };
            grid(items, 4, rows)
        }
        Screen::Math => {
            let calc = app.meter.calculation();
            let mut items: Vec<_> = Calculation::ALL
                .iter()
                .filter(|&&c| c != Calculation::Pf)
                .map(|&c| item(c.name(), Action::Calc(c), c == calc))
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
                item("About", Action::About, false),
                item("NET", Action::Unsupported("NET"), false),
                item("LXI", Action::Unsupported("LXI"), false),
                item("Settings", Action::Unsupported("Settings"), false),
                item("Test", Action::Unsupported("Test"), false),
                item("Back", Action::Back, false),
            ],
            4,
            2,
        ),
    }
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

fn draw_buttons(cv: &mut Canvas, buttons: &[Button], font: &Font) {
    for b in buttons {
        let (fill, border, text) = if b.active { (BTN, GREEN, TEXT) } else { (BTN, BTN_BORDER, LABEL) };
        cv.round(b.rect, RADIUS, fill, 255);
        cv.round_outline(b.rect, RADIUS, border);
        cv.text_in(font, b.rect, 1, &b.label, text);
    }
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

fn draw_ad(app: &App, cv: &mut Canvas, f: &Fonts) {
    let Some(ad) = app.ad.as_ref() else { return };
    let r = main_rect(app);
    let y = r.y + r.h - 46;
    let ad1 = hex_bytes(ad.ad1());
    let ad2 = hex_bytes(ad.ad2());
    let raw = hex_bytes(ad.as_slice());
    cv.text(&f.s, r.x + 190, y, &format!("AD1: {ad1}"), LABEL);
    cv.text(&f.s, r.x + 190, y + 18, &format!("AD2: {ad2}"), LABEL);
    cv.text(&f.s, r.x + 190, y + 34, &format!("RAW: {raw}"), DIM);
}

pub fn draw(app: &App, cv: &mut Canvas, f: &Fonts) {
    cv.clear(BG);
    draw_status(app, cv, f);
    draw_buttons(cv, &tabs(app), &f.mb);
    match app.screen {
        Screen::Main => {
            draw_read(cv, f, app.meter.settings().function.name(), &app.range_label(), &app.main_parts(), main_rect(app), false);
            if let Some(s) = app.second.as_ref() {
                draw_read(cv, f, s.meter.settings().function.name(), &app.second_range_label(), &app.second_parts(), SECOND, true);
                cv.text(&f.s, SECOND.x + 12, SECOND.y + 14, "2ND", DIM);
            }
            draw_ad(app, cv, f);
        }
        _ => {
            cv.rect(BODY, BTN_BORDER);
            draw_buttons(cv, &body(app), &f.mb);
        }
    }
    draw_buttons(cv, &bar(app), &f.sb);
}

fn draw_status(app: &App, cv: &mut Canvas, f: &Fonts) {
    cv.fill(STATUS, BAR);
    cv.text(&f.sb, 16, 24, "OpenDM", BLUE);
    cv.text(&f.s, 70, 24, "DM858", DIM);
    if !app.toast.is_empty() {
        cv.text(&f.s, 150, 24, &app.toast, AMBER);
    }
    let (state, color) = if app.meter.is_holding() { ("HOLD", AMBER) } else { ("RUN", GREEN) };
    let mut right = format!("{state}   frame {}", app.frames);
    if app.beeper {
        right = format!("BEEP   {right}");
    }
    let w = f.s.width(&right);
    cv.text(&f.s, W - 16 - w, 24, &right, color);
}

/// One read-out: function and range on the left, the number large on the right, the unit at the bottom right.
fn draw_read(cv: &mut Canvas, f: &Fonts, function: &str, range: &str, parts: &(String, String), r: Rect, small: bool) {
    let (num, unit) = parts;
    let func = Rect::new(r.x, r.y, 160, r.h);
    cv.text_in(&f.lb, Rect::new(func.x, func.y, func.w, r.h / 2), 0, function, BLUE);
    cv.text_in(&f.m, Rect::new(func.x, func.y + r.h / 2, func.w, r.h / 2), 0, range, DIM);
    let overload = num == "OL";
    let (number_font, unit_font): (&Font, &Font) = if small { (&f.big, &f.l) } else { (&f.huge, &f.xl) };
    let read = Rect::new(r.x + 160, r.y, r.w - 160 - 120, r.h);
    cv.text_in(number_font, read, 2, num, if overload { RED } else { TEXT });
    let unit_h = if small { 48 } else { 72 };
    cv.text_in(
        unit_font,
        Rect::new(r.x + r.w - 120, r.y + r.h - unit_h, 120, unit_h),
        2,
        unit,
        LABEL,
    );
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
        ] {
            app.screen = s;
            let all: Vec<Button> = tabs(&app).into_iter().chain(body(&app)).chain(second_area(&app)).chain(bar(&app)).collect();
            for b in &all {
                assert!(b.rect.x >= 0 && b.rect.y >= 0 && b.rect.x + b.rect.w <= W && b.rect.y + b.rect.h <= H, "{:?}", b);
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
    fn the_screens_draw() {
        let fonts = Fonts::load();
        let mut cv = Canvas::new(W, H);
        let mut app = App::new();
        draw(&app, &mut cv, &fonts);
        assert!(cv.px.iter().any(|&p| p == TEXT), "read-out drawn");
        app.run(Action::Second(Some(Function::Acv)));
        draw(&app, &mut cv, &fonts);
        app.run(Action::Screen(Screen::Math));
        draw(&app, &mut cv, &fonts);
        assert_eq!(cv.px.len(), (W * H) as usize);
    }
}
