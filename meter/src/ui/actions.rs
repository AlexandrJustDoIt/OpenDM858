// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The Slint callbacks into the App's actions: each pushes its action to a queue the view runs right after the
//! touch: a control's action, or the one its place in a list or in the settings (`layout`) has.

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
    /// The settings' rows: each one's control (none where it can do nothing now), and a choice's options.
    pub(super) settings_rows: Vec<Option<Action>>,
    pub(super) settings_options: Vec<Vec<Action>>,
    /// The buttons of the screen in the body.
    pub(super) page: Vec<Action>,
    /// The update browser's entries, and its Install and Cancel while it asks.
    pub(super) browse: Vec<Action>,
    pub(super) confirm: Vec<Action>,
    pub(super) update: Vec<Action>,
    /// The keyboard's keys.
    pub(super) keys: Vec<Action>,
    /// The curtain: its twelve tiles; its head's command; each message's pane and command; the open pane's commands.
    pub(super) tiles: Vec<Action>,
    pub(super) curtain_head: Action,
    pub(super) messages: Vec<(Option<Action>, Option<Action>)>,
    pub(super) pane_commands: Vec<Action>,
}

impl Default for Tables {
    fn default() -> Self {
        Self {
            range: Action::RangeDropdown,
            list: Vec::new(),
            settings_rows: Vec::new(),
            settings_options: Vec::new(),
            page: Vec::new(),
            browse: Vec::new(),
            confirm: Vec::new(),
            update: Vec::new(),
            keys: Vec::new(),
            tiles: Vec::new(),
            curtain_head: Action::Nop,
            messages: Vec::new(),
            pane_commands: Vec::new(),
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
    g.on_limits(fixed(Action::SettingsOpen(crate::app::Page::section(crate::app::SettingsSection::Measurement))));
    g.on_single(fixed(Action::Single));
    g.on_rate_button(fixed(Action::RateDropdown));
    g.on_rel(fixed(Action::Rel));
    g.on_math(fixed(Action::Screen(Screen::Math)));
    g.on_trigger(fixed(Action::Screen(Screen::Trigger)));
    g.on_menu_button(fixed(Action::SettingsToggle));
    g.on_trend_clear(fixed(Action::TrendClear));
    g.on_trend_live(fixed(Action::TrendLive));
    g.on_second_pick(fixed(Action::Screen(Screen::Second)));
    let q = queue.clone();
    g.on_section_pick(move |i| {
        if let Some(&section) = usize::try_from(i).ok().and_then(|i| crate::app::Section::ALL.get(i)) {
            q.borrow_mut().push(Action::Section(section));
        }
    });
    let q = queue.clone();
    g.on_trend_tap(move |x, width| q.borrow_mut().push(Action::TrendTap { x, width }));
    let q = queue.clone();
    g.on_trend_pan(move |dx, width| q.borrow_mut().push(Action::TrendPan { dx, width }));
    g.on_swap(fixed(Action::Swap));
    g.on_dismiss(fixed(Action::Dismiss));
    g.on_settings_back(fixed(Action::SettingsBack));
    g.on_settings_close(fixed(Action::SettingsToggle));
    g.on_settings_apply(fixed(Action::NetApply));
    g.on_settings_discard(fixed(Action::NetDiscard));
    let q = queue.clone();
    g.on_settings_section(move |i| {
        if let Some(&s) = usize::try_from(i).ok().and_then(|i| crate::app::SettingsSection::ALL.get(i)) {
            q.borrow_mut().push(Action::SettingsOpen(crate::app::Page::section(s)));
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_settings_row(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().settings_rows.get(i).copied().flatten());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_settings_option(move |i, j| {
        let at = |n: i32| usize::try_from(n).ok();
        let a = at(i).zip(at(j)).and_then(|(i, j)| t.borrow().settings_options.get(i).and_then(|o| o.get(j)).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    g.on_nop(fixed(Action::Nop));
    let q = queue.clone();
    g.on_brightness_drag(move |pct| q.borrow_mut().push(Action::BrightnessPreview(pct.clamp(0, 100) as u8)));
    let q = queue.clone();
    g.on_brightness_set(move |pct| q.borrow_mut().push(Action::BrightnessSet(pct.clamp(0, 100) as u8)));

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
    g.on_update_item(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().update.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    g.on_notes_back(fixed(Action::NotesBack));
    g.on_kb_cancel(fixed(Action::KbCancel));
    // the curtain
    g.on_curtain_handle(fixed(Action::CurtainToggle));
    let (q, t) = (queue.clone(), tables.clone());
    g.on_curtain_tile(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().tiles.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_curtain_head(move || q.borrow_mut().push(t.borrow().curtain_head));
    let (q, t) = (queue.clone(), tables.clone());
    g.on_curtain_message(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().messages.get(i).and_then(|m| m.0));
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_curtain_command(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().messages.get(i).and_then(|m| m.1));
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_curtain_pane_command(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().pane_commands.get(i).copied());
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
