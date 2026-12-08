// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The Slint callbacks into the App's actions: each pushes its action to a queue the view runs right after the
//! touch, one to one with what the hand-drawn screen's `hit` returns for the same control.

use std::cell::RefCell;
use std::rc::Rc;

use slint::ComponentHandle;

use super::{MainWindow, Meter as UiMeter};
use crate::app::{Action, Screen};
use crate::screen;

/// The actions behind what is on screen, as last bound: a callback with an index picks one.
pub(super) struct Tables {
    /// The range button: the range list, or the sensor list in SENSOR.
    pub(super) range: Action,
    pub(super) list: Vec<Action>,
    pub(super) menu: Vec<Action>,
}

impl Default for Tables {
    fn default() -> Self {
        Self { range: Action::RangeDropdown, list: Vec::new(), menu: Vec::new() }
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
    g.on_trend_interval_next(fixed(Action::TrendIntervalNext));
    g.on_swap(fixed(Action::Swap));
    g.on_back(fixed(Action::Back));
    g.on_dismiss(fixed(Action::Dismiss));
    g.on_menu_back_clicked(fixed(Action::MenuBack));
    g.on_menu_close(fixed(Action::MenuToggle));

    let (q, t) = (queue.clone(), tables.clone());
    g.on_range_button(move || q.borrow_mut().push(t.borrow().range));
    let q = queue.clone();
    g.on_function(move |i| {
        if let Some(&f) = usize::try_from(i).ok().and_then(|i| screen::FN_ROW.get(i)) {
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
}
