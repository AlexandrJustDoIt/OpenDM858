// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The Slint callbacks into the App's actions: each pushes its action to a queue the view runs right after the
//! touch: a control's action, or the one its place in a list or a menu (`layout`) has.

use std::cell::RefCell;
use std::rc::Rc;

use slint::ComponentHandle;

use super::{MainWindow, Meter as UiMeter};
use crate::app::{Action, Screen};
use super::layout;

/// The actions behind what is on screen, as last bound: a callback with an index picks one.
pub(super) struct Tables {
    /// The range button: the range list, or the sensor list in SENSOR.
    pub(super) range: Action,
    pub(super) list: Vec<Action>,
    pub(super) menu: Vec<Action>,
    /// The buttons of the screen in the body.
    pub(super) page: Vec<Action>,
    /// The update browser's entries, and its Install and Cancel while it asks.
    pub(super) browse: Vec<Action>,
    pub(super) confirm: Vec<Action>,
    /// The keyboard's keys.
    pub(super) keys: Vec<Action>,
}

impl Default for Tables {
    fn default() -> Self {
        Self {
            range: Action::RangeDropdown,
            list: Vec::new(),
            menu: Vec::new(),
            page: Vec::new(),
            browse: Vec::new(),
            confirm: Vec::new(),
            keys: Vec::new(),
        }
    }
}

/// Connects the callbacks of `ui`: each pushes its action to `queue`.
pub(super) fn connect(ui: &MainWindow, tables: &Rc<RefCell<Tables>>, queue: &Rc<RefCell<Vec<Action>>>) {
    let g = ui.global::<UiMeter>();
    let fixed = |a: Action| {
        let q = queue.clone();
        move || q.borrow_mut().push(a)
    };
    g.on_run_hold(fixed(Action::RunHold));
    g.on_single(fixed(Action::Single));
    g.on_rate_button(fixed(Action::RateDropdown));
    g.on_rel(fixed(Action::Rel));
    g.on_math(fixed(Action::Screen(Screen::Math)));
    g.on_trigger(fixed(Action::Screen(Screen::Trigger)));
    g.on_menu_button(fixed(Action::MenuToggle));
    g.on_go_local(fixed(Action::GoLocal));
    g.on_game_start(fixed(Action::GameStart));
    g.on_game_tap(fixed(Action::GameTap));
    g.on_game_sound_toggle(fixed(Action::GameSound));
    g.on_game_exit(fixed(Action::GameExit));
    g.on_blocks_rotate(fixed(Action::BlocksRotate));
    g.on_blocks_soft(fixed(Action::BlocksSoft));
    g.on_blocks_drop(fixed(Action::BlocksDrop));
    let q = queue.clone();
    g.on_game_pick(move |n| q.borrow_mut().push(Action::GamePick(n.clamp(0, 1) as u8)));
    let q = queue.clone();
    g.on_blocks_shift(move |dx| q.borrow_mut().push(Action::BlocksShift(dx.clamp(-9, 9) as i8)));
    let q = queue.clone();
    g.on_game_move(move |x| q.borrow_mut().push(Action::GameMove(x.clamp(0, 1023) as i16)));
    g.on_trend_interval_next(fixed(Action::TrendIntervalNext));
    g.on_chart_live(fixed(Action::ChartLive));
    g.on_grip_done(fixed(Action::ValueGripDone));
    let q = queue.clone();
    g.on_grip_drag(move |dy| q.borrow_mut().push(Action::ValueGripDrag(dy.clamp(-400, 400) as i16)));
    g.on_chart_swap(fixed(Action::ChartSwap));
    g.on_chart_bins(fixed(Action::ChartBins));
    g.on_chart_clear(fixed(Action::ChartClear));
    // zoom and drag work in the chart's pixels: its width comes with them
    let (q, w) = (queue.clone(), ui.as_weak());
    g.on_chart_zoom(move |steps| {
        let points = w.upgrade().map_or(600, |u| u.get_trend_points()).clamp(2, u16::MAX as i32) as u16;
        q.borrow_mut().push(Action::ChartZoom(steps.clamp(-8, 8) as i8, points));
    });
    let (q, w) = (queue.clone(), ui.as_weak());
    g.on_chart_pan(move |dx| {
        let points = w.upgrade().map_or(600, |u| u.get_trend_points()).clamp(2, u16::MAX as i32) as u16;
        q.borrow_mut().push(Action::ChartPan(dx.clamp(-2000, 2000) as i16, points));
    });
    g.on_swap(fixed(Action::Swap));
    g.on_back(fixed(Action::Back));
    g.on_dismiss(fixed(Action::Dismiss));
    g.on_menu_back_clicked(fixed(Action::MenuBack));
    g.on_menu_close(fixed(Action::MenuToggle));
    g.on_nop(fixed(Action::Nop));
    let q = queue.clone();
    g.on_brightness_drag(move |pct| q.borrow_mut().push(Action::BrightnessPreview(pct.clamp(0, 100) as u8)));
    let q = queue.clone();
    g.on_brightness_set(move |pct| q.borrow_mut().push(Action::BrightnessSet(pct.clamp(0, 100) as u8)));

    g.on_trend_yscale(fixed(Action::MenuOpen(crate::app::MenuPage::TrendScale)));
    g.on_zoom_trend(fixed(Action::ZoomToggle(crate::app::Zoom::Trend)));
    g.on_zoom_value(fixed(Action::ZoomToggle(crate::app::Zoom::Value)));
    g.on_zoom_off(fixed(Action::ZoomToggle(crate::app::Zoom::None)));
    let q = queue.clone();
    g.on_gamma_drag(move |i, v| q.borrow_mut().push(Action::GammaPreview(i.clamp(0, 8) as u8, v.clamp(0, 255) as u8)));
    let q = queue.clone();
    g.on_gamma_set(move |i, v| q.borrow_mut().push(Action::GammaSet(i.clamp(0, 8) as u8, v.clamp(0, 255) as u8)));
    let q = queue.clone();
    g.on_gamma_step(move |i, up| q.borrow_mut().push(Action::GammaStep(i.clamp(0, 8) as u8, up)));
    g.on_gamma_toggle(fixed(Action::GammaToggle));
    g.on_gamma_reset(fixed(Action::GammaReset));
    g.on_gamma_close(fixed(Action::GammaClose));

    let (q, t) = (queue.clone(), tables.clone());
    g.on_range_button(move || q.borrow_mut().push(t.borrow().range));
    let q = queue.clone();
    g.on_function(move |i| {
        if let Some(&f) = usize::try_from(i).ok().and_then(|i| layout::FN_ROW.get(i)) {
            q.borrow_mut().push(Action::Function(f));
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_list_pick(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().list.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_menu_row(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().menu.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_page_item(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().page.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_browse_item(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().browse.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_browse_confirm_item(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().confirm.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_kb_key(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().keys.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
}
